//! Which moments deserve a sound, decided once each: a session that starts
//! waiting on the user (`needs-you`) and a turn that ends (`finished`). No
//! step, tool call or turn its client proved ran no model makes one. Core
//! only decides; the host plays each alert id it has not played yet.
//!
//! One look makes one `needs-you` per session however many requests newly
//! wait in it, and decides them all, so none sounds on its own later.
use super::*;

mod asks;
mod bare;
mod kept;
mod look;
mod open;
mod requests;
mod setting;
mod wait;
pub(crate) use requests::Heard;
pub(crate) use setting::names_a_sound;
use wait::Wait;

pub(crate) struct Tracker {
    primed: bool,
    /// Each waiting session's wait, by `source:session`.
    waits: HashMap<String, Wait>,
    /// Every identity already decided, sounded or not, and when it was
    /// last among the inputs; one gone for a day is forgotten.
    decided: HashMap<String, i64>,
    /// How many waits under each base name were seen to end, and when the
    /// base was last among the inputs (`bare.rs`).
    ends: HashMap<String, (u32, i64)>,
    /// When the look before this one was (`bare.rs`, `forget`).
    last: i64,
    /// Whether an identity was decided or forgotten since the file that
    /// keeps them across a relaunch was last told (`kept.rs`).
    changed: bool,
    kept: Option<kept::Kept>,
    /// The approved requests whose wait the last look saw end, by their
    /// `source:session` and id, until core is told (`take_ended`).
    ended: Vec<(String, String)>,
    revision: u64,
    items: VecDeque<Value>,
}
const KEPT_MS: i64 = 86_400_000;
/// Alerts of earlier looks kept beside the newest look's, as many as the
/// island keeps events; a look's own alerts are never dropped before a
/// snapshot carries them.
const KEPT_ITEMS: usize = 32;

/// The sounds a settings file without its own choice plays.
pub(crate) const NEEDS_YOU_SOUND: &str = "Glass";
pub(crate) const FINISHED_SOUND: &str = "Hero";

/// One alert before it is told: its kind, the session it belongs to, and the
/// identity it is played under once.
pub(super) struct Alert {
    kind: &'static str,
    source: Value,
    session: Value,
    id: String,
}

impl Tracker {
    pub fn new() -> Self {
        Self {
            primed: false,
            waits: HashMap::new(),
            decided: HashMap::new(),
            ends: HashMap::new(),
            last: 0,
            changed: false,
            kept: None,
            ended: Vec::new(),
            revision: 0,
            items: VecDeque::new(),
        }
    }
    /// A tracker that starts with what the one before it decided and
    /// saved in `file`, less what is older than a day at `now`, and saves
    /// there what it decides. A request decided before a relaunch does
    /// not sound after it, whenever its card comes back.
    pub fn kept(file: std::path::PathBuf, now: i64) -> Self {
        let (kept, (decided, ends, open)) = kept::Kept::load(file, now, KEPT_MS);
        let mut tracker = Self {
            decided,
            ends,
            kept: Some(kept),
            ..Self::new()
        };
        tracker.adopt_marks();
        tracker.reopen(open, now);
        tracker
    }
    /// Whether `id` is new, noting it as seen now either way.
    fn first(&mut self, id: &str, now: i64) -> bool {
        let new = self.decided.insert(id.into(), now).is_none();
        self.changed |= new;
        new
    }
    /// The alerts this look adds, from the island's completions and the
    /// sessions' waits; with `sound` off in `settings` it still notes what it
    /// saw, so turning sound on later tells nothing already there.
    pub fn update(
        &mut self,
        island: &Value,
        sessions: &[Value],
        heard: &Heard,
        settings: &Value,
        now: i64,
    ) -> Value {
        self.forget(now, self.last);
        let mut alerts = Vec::new();
        // A subagent's turn ending is a step of another's turn: only a
        // top-level session's turn end is `finished`. The island's
        // completions come from these same rows, which name a child's parent
        // or, where the log names none, say it is one (`liveFacts.subagent`).
        let children: HashSet<(&str, &str)> = sessions
            .iter()
            .filter(|session| {
                !session["parentId"].is_null() || session["liveFacts"]["subagent"] == true
            })
            .filter_map(|session| Some((session["source"].as_str()?, session["id"].as_str()?)))
            .collect();
        for event in island["items"].as_array().into_iter().flatten() {
            if event["kind"] != "completion" {
                continue;
            }
            let (Some(source), Some(session), Some(turn)) = (
                event["source"].as_str(),
                event["sessionId"].as_str(),
                event["turnId"].as_str(),
            ) else {
                continue;
            };
            let id = format!("finished:{source}:{session}:{turn}");
            let quiet = event["noModelOutput"] == true || children.contains(&(source, session));
            if self.first(&id, now) && !quiet {
                alerts.push(Alert {
                    kind: "finished",
                    source: event["source"].clone(),
                    session: event["sessionId"].clone(),
                    id,
                });
            }
        }
        let mut waits = HashMap::new();
        for session in sessions {
            let (Some(source), Some(id)) = (session["source"].as_str(), session["id"].as_str())
            else {
                continue;
            };
            let key = format!("{source}:{id}");
            // What core says is approved now: allowed automatically, with
            // no card, and its answer confirmed delivered. Asked at every
            // look; nothing of an earlier look's answer is used.
            let no_names = Vec::new();
            let allowed = heard.approved.get(&key).unwrap_or(&no_names);
            let now_requests = requests::requests(session, source, id, heard);
            if session["state"] != "waiting" && now_requests.is_empty() {
                continue;
            }
            let previous = self.waits.remove(&key);
            let before = previous.as_ref();
            let mut told = None;
            // The requests its channel says the wait is for, and which of
            // them are approved: by their ids, and by nothing else.
            let named = heard.waits.get(&key).map_or(&[][..], Vec::as_slice);
            let is_approved = |request: &&String| allowed.contains(request);
            let approved: Vec<String> = named.iter().filter(is_approved).cloned().collect();
            let over = before.into_iter().flat_map(|p| &p.approved);
            let over = over.filter(|r| !approved.contains(r));
            self.ended.extend(over.map(|r| (key.clone(), r.clone())));
            // The requests it names that show no card and are not approved:
            // allowed automatically, their answer on its way, failed, or
            // confirmed by nobody. Each waits for the person as its card
            // would, and goes by the name its card would have.
            let carded = |r: &&String| now_requests.iter().any(|q| q.card && q.names.contains(r));
            let is_waiting = |r: &&String| !allowed.contains(r) && !carded(r);
            let waiting: Vec<&String> = named.iter().filter(is_waiting).collect();
            let asks = heard.asks.get(&key).map_or(&[][..], Vec::as_slice);
            let mut owed = Vec::new();
            let names = self.request_names(before, (named, asks), &key, &mut owed, now);
            let asks = self.ask_names(before, (asks, named), &key, &mut owed, now);
            // A wait with no card, for approved requests alone, is theirs:
            // it makes no sound. One that names no request always sounds.
            let silent = now_requests.is_empty() && !named.is_empty() && waiting.is_empty();
            let mut cards = before.map_or_else(Vec::new, |p| p.cards.clone());
            for request in &now_requests {
                // A transcript sighting that goes by an approved request's
                // name is that request, which showed no card: silent while
                // core says so, and not decided, so it sounds if core says
                // so no longer. A card always waits for the person.
                if !request.card && request.names.iter().any(|n| allowed.contains(n)) {
                    continue;
                }
                let names: Vec<String> = request
                    .names
                    .iter()
                    .map(|name| format!("needs-you:{source}:{id}:{name}"))
                    .collect();
                // New only if it goes by no name decided before; all its
                // names are decided now. Every name is checked before any is
                // marked: a card and its own sighting both name their call,
                // and that one call must not count as heard by itself.
                let new = names.iter().all(|name| !self.decided.contains_key(name));
                for name in &names {
                    self.first(name, now);
                    self.touch(name, now);
                }
                if request.card {
                    Wait::add(&mut cards, &names);
                }
                // A wait told without a card, or a heard one whose request
                // waited with no card, is the same wait once its card comes.
                // The look's first new request names the alert.
                let same = |p: &Wait| p.unnamed || p.heard && p.uncarded_as(&key, &names);
                let same = before.is_some_and(same);
                if new && !same {
                    told.get_or_insert(names[0].clone());
                }
            }
            // A request that newly waits with no card is a new wait: it
            // sounds whatever the session's wait sounded for before, and
            // once, under its own name, so its card would not sound again.
            for (_, name) in names.iter().filter(|(r, _)| waiting.contains(&r)) {
                if self.first(name, now) {
                    told.get_or_insert(name.clone());
                }
            }
            // Every ask with no card of its own that is not approved sounds
            // once, though a card sounded in the session's wait before.
            let quiet = |a: &asks::Ask| {
                allowed.contains(&a.request) || (a.ask == a.request && carded(&&a.request))
            };
            let asked = self.sound_asks(&asks, quiet, now);
            told = told.or(asked);
            let no_card = names.iter().filter(|(r, _)| waiting.contains(&r));
            let no_card = no_card.map(|(_, name)| name);
            let asked = asks.iter().filter(|a| !quiet(a)).map(|a| &a.name);
            let uncarded = no_card.chain(asked).cloned().collect();
            // Nothing of its own waits in it: a wait known only as a wait.
            let unnamed =
                now_requests.is_empty() && waiting.is_empty() && asks.is_empty() && !silent;
            // The name a wait with no card had here goes on with the wait.
            let mut lent = before.and_then(|p| p.lent.clone());
            if silent {
                // The approved requests' wait: the one before it is over.
                self.end(lent.take(), now);
            } else if unnamed {
                let (identity, base) = self.bare_name(session, source, id, now);
                lent = base;
                if self.first(&identity, now) && before.is_none_or(|p| p.silent) {
                    told = Some(identity);
                }
            } else if let Some(base) = &lent {
                self.touch(base, now);
            }
            let told = told.or_else(|| owed.first().map(|base| self.named(base, now)));
            let played = told.is_some() && settings["sound"] == true && self.primed;
            let heard = played || before.is_some_and(|p| p.heard);
            if let Some(identity) = told {
                alerts.push(Alert {
                    kind: "needs-you",
                    source: session["source"].clone(),
                    session: session["id"].clone(),
                    id: identity,
                });
            }
            let wait = Wait {
                unnamed,
                named: names,
                asks,
                approved,
                silent,
                lent,
                uncarded,
                cards,
                heard,
            };
            waits.insert(key, wait);
        }
        // A session that waits no more: what its wait was for is over, and
        // so is the name it borrowed.
        for (key, wait) in std::mem::replace(&mut self.waits, waits) {
            self.close(key, wait, now);
        }
        self.forget(now, now);
        self.last = now;
        let open = self.open(now);
        if let Some(kept) = &mut self.kept {
            let changed = std::mem::take(&mut self.changed);
            let saved = (&self.decided, &self.ends, &open);
            kept.keep(saved, changed, now);
        }
        self.tell(alerts, settings, now)
    }
}

#[cfg(test)]
mod tests;

//! A T3 async question returns immediately in the rollout. Only the runtime
//! request records when the human answers it. Read that projection without
//! fetching messages, answers or tool arguments.
use super::*;
use agent_hud_agents::t3code;
use rusqlite::OpenFlags;
use std::time::{Duration, SystemTime};

#[derive(Default)]
pub(crate) struct Feed {
    path: Option<PathBuf>,
    stamp: Option<(Option<SystemTime>, Option<SystemTime>)>,
    cursor: Option<i64>,
    delivered: HashSet<String>,
    waiting: Vec<Value>,
    ended: Vec<Value>,
}

impl AgentHudCore {
    pub fn set_t3_database(&mut self, path: Option<PathBuf>) {
        self.t3 = Feed {
            path,
            ..Default::default()
        };
    }

    pub fn watches_t3(&self) -> bool {
        !self.demo
            && self.t3code_opens
            && self.settings["clientHooks"] == true
            && self.t3.path.is_some()
    }

    pub fn poll_t3(&mut self) -> bool {
        if !self.watches_t3() {
            self.t3.cursor = None;
            self.t3.stamp = None;
            self.t3.waiting.clear();
            return false;
        }
        if self.t3.poll() {
            self.render.last = None;
            self.sessions_revision = self.sessions_revision.wrapping_add(1);
            return true;
        }
        false
    }
}

fn session(source: &str, id: &str, title: String, at: String) -> Option<Value> {
    let target = t3code::target(source, id)?;
    Some(
        json!({"source":source,"id":id,"title":title,"state":"waiting",
        "updatedAt":at,"tokens":0,"cost":null,"model":"","contextPercent":null,
        "parentId":null,"cwd":null,"logPath":null,"navigationTarget":target,
        "navigationLabel":t3code::label(),"liveFacts":{}}),
    )
}

impl Feed {
    fn poll(&mut self) -> bool {
        let Some(path) = &self.path else { return false };
        let modified = |p: &Path| fs::metadata(p).ok()?.modified().ok();
        let stamp = (modified(path), modified(&path.with_extension("sqlite-wal")));
        if stamp.0.is_none() || self.stamp == Some(stamp) {
            return false;
        }
        let Ok(mut db) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
            return false;
        };
        let Ok(()) = db.busy_timeout(Duration::from_millis(20)) else {
            return false;
        };
        let Ok(tx) = db.transaction() else {
            return false;
        };
        let Ok((cursor, waiting, mut ended)) = read(&tx, self.cursor) else {
            return false;
        };
        self.stamp = Some(stamp);
        self.cursor = Some(cursor);
        let window = ended
            .iter()
            .map(|e| e["liveFacts"]["turnId"].to_string())
            .collect();
        ended.retain(|e| {
            !self
                .delivered
                .contains(&e["liveFacts"]["turnId"].to_string())
        });
        self.delivered = window;
        let changed = waiting != self.waiting || !ended.is_empty();
        self.waiting = waiting;
        self.ended.extend(ended);
        changed
    }

    pub(super) fn overlay(
        &self,
        sessions: &mut Vec<Value>,
        cards: &mut Vec<Value>,
        enabled: &HashMap<String, bool>,
    ) {
        for pending in &self.waiting {
            let source = pending["source"].as_str().unwrap_or_default();
            let id = &pending["id"];
            if enabled.get(source) == Some(&false) {
                continue;
            }
            let mut row = pending.clone();
            let request = row.as_object_mut().unwrap().remove("request").unwrap();
            let current = match sessions
                .iter_mut()
                .find(|s| s["id"] == *id && s["source"] == source)
            {
                Some(s) => s,
                None => {
                    sessions.push(row);
                    sessions.last_mut().unwrap()
                }
            };
            current["state"] = json!("waiting");
            current["navigationTarget"] = pending["navigationTarget"].clone();
            current["navigationLabel"] = pending["navigationLabel"].clone();
            let list = &mut current["liveFacts"]["requests"];
            if !list.is_array() {
                *list = json!([]);
            }
            let list = list.as_array_mut().unwrap();
            if !list.iter().any(|item| item["id"] == request["id"]) {
                list.push(
                    json!({"id":request["id"],"kind":request["kind"],"at":request["createdAt"]}),
                );
            }
            if !cards.iter().any(|c| {
                c["sessionId"] == *id
                    && c["source"] == source
                    && c["kind"] == request["kind"]
                    && c["t3"] != true
            }) {
                cards.push(request);
            }
        }
    }

    pub(super) fn take_ended(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.ended)
    }
}

fn read(db: &Connection, cursor: Option<i64>) -> rusqlite::Result<(i64, Vec<Value>, Vec<Value>)> {
    let mut waiting = Vec::new();
    let mut q=db.prepare("SELECT p.provider,json_extract(p.payload_json,'$.nativeThreadRef.nativeId'),t.title,
        r.kind,r.created_at,json_extract(r.payload_json,'$.nativeRequestRef.nativeId')
        FROM orchestration_v2_projection_runtime_requests r
        JOIN orchestration_v2_projection_provider_turns v ON v.provider_turn_id=r.provider_turn_id
        JOIN orchestration_v2_projection_provider_threads p ON p.provider_thread_id=v.provider_thread_id
        JOIN orchestration_v2_projection_threads t ON t.thread_id=r.thread_id
        WHERE r.resolved_at IS NULL AND r.status NOT IN ('resolved','expired','cancelled')
        AND t.deleted_at IS NULL AND t.archived_at IS NULL AND v.status='running'
        AND p.provider IN ('codex','claudeAgent') ORDER BY r.rowid")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let source = if r.get::<_, String>(0)? == "codex" {
            "codex"
        } else {
            "claude"
        };
        let (Some(id), Some(call)) = (
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(5)?,
        ) else {
            continue;
        };
        let question = r.get::<_, String>(3)? == "user_input";
        let at: String = r.get(4)?;
        let Some(mut s) = session(source, &id, r.get(2)?, at.clone()) else {
            continue;
        };
        let call = call.strip_prefix("async:").unwrap_or(&call);
        s["request"] = json!({"id":format!("log:{source}:{id}:{call}"),"source":source,"sessionId":id,
            "title":s["title"],"vendor":"T3 Code","t3":true,"input":"","createdAt":at,
            "toolName":if question {"Question"} else {"Approval"},"kind":if question {"question"} else {"permission"},
            "answersQuestion":false,"allowsAlways":false});
        waiting.push(s);
    }
    // Keep the oldest running turn in the window, including when a later
    // turn finishes first. SQLite rowids avoid scanning years of turns.
    let high: i64 = db.query_row(
        "SELECT coalesce(max(rowid),0) FROM orchestration_v2_projection_provider_turns",
        [],
        |r| r.get(0),
    )?;
    let low = cursor.filter(|c| *c <= high + 1).unwrap_or(0);
    let mut next = high + 1;
    let mut ended = Vec::new();
    let mut q=db.prepare("SELECT v.rowid,v.status,json_extract(p.payload_json,'$.nativeThreadRef.nativeId'),
        json_extract(v.payload_json,'$.nativeTurnRef.nativeId'),v.started_at,v.completed_at,t.title
        FROM orchestration_v2_projection_provider_turns v
        JOIN orchestration_v2_projection_provider_threads p ON p.provider_thread_id=v.provider_thread_id
        JOIN orchestration_v2_projection_threads t ON t.thread_id=v.thread_id
        WHERE v.rowid>=?1 AND (v.status='running' OR (?1>0 AND v.status='completed'))
        AND p.provider='codex' AND v.thread_id NOT LIKE 'thread:%' AND t.deleted_at IS NULL AND t.archived_at IS NULL")?;
    let mut rows = q.query([low])?;
    while let Some(r) = rows.next()? {
        let n: i64 = r.get(0)?;
        if r.get::<_, String>(1)? == "running" {
            next = next.min(n);
            continue;
        }
        let (Some(id), Some(turn), Some(at)) = (
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(5)?,
        ) else {
            continue;
        };
        let Some(mut s) = session("codex", &id, r.get(6)?, at.clone()) else {
            continue;
        };
        s["state"] = json!("idle");
        s["liveFacts"] = json!({"turnId":turn,"turnStartedAt":r.get::<_,String>(4)?,"endedAt":at,"outcome":"completed"});
        ended.push(s);
    }
    Ok((next, waiting, ended))
}

#[cfg(test)]
mod tests;

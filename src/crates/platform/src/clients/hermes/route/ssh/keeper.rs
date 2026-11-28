//! Keeps the link to one far machine open. A thread of its own opens it,
//! watches it, and opens it again when it is lost, waiting longer each
//! time and never giving up: the Mac slept, the network dropped, the far
//! machine restarted. Nothing that follows a gateway waits on a sign-in:
//! whoever needs the link takes the one that is open now, or hears that
//! there is none.
//!
//! A network that drops ends no master: it runs on, and its control
//! socket answers. So the keeper also watches the link's pulse
//! (`pulse.rs`), and gives up a link over which things are asked and
//! nothing at all comes back for `SILENT`, as it does one whose master
//! ended: the link is closed, which ends every socket that ran over it,
//! and opened again.
//!
//! Each link that opens has a number. What was made on one link (a
//! forward, an admitted gateway) is gone with it, and is known by that
//! number not to belong to the next.
use super::super::pulse::Pulse;
use crate::ssh_link::{Failure, Folder, Link, Lost, Settings, Target};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// The first wait before opening again, doubled each time it fails.
const FIRST: Duration = Duration::from_millis(250);
/// The longest wait before opening again.
const LIMIT: Duration = Duration::from_secs(30);
/// The wait before opening again where the host's key is not trusted:
/// only the user can change that, in a file that is not this app's, so
/// it is tried rarely.
const UNTRUSTED: Duration = Duration::from_secs(300);
/// How often the master's process is looked at, which costs nothing.
const GLANCE: Duration = Duration::from_millis(500);
/// How often the master is asked whether it still answers.
const CHECK: Duration = Duration::from_secs(15);
/// How long something asked over the link may wait with nothing at all
/// coming back before the link counts as lost (`pulse.rs`). The master
/// of a link whose network dropped stays up and answers its control
/// socket, and its own keepalive ends it only after a minute (four
/// intervals of 15 s; measured for ticket 84 at 57 to 59 s). A poll
/// runs to its 5 s limit and is asked again a second later, so this is
/// three polls in a row that brought nothing, and the start of a
/// fourth. It is under the half minute a card was seen answerable with
/// the network off, and over the 14 s a slow link was measured to stall
/// for with nothing lost (ticket 40).
pub(crate) const SILENT: Duration = Duration::from_secs(20);

/// What is said of the link as it comes and goes, for the log.
pub(crate) type Says = Arc<dyn Fn(&str) + Send + Sync>;

pub(super) struct Keeper {
    kept: Arc<Kept>,
}

struct Kept {
    folder: Folder,
    target: Target,
    settings: Settings,
    says: Says,
    state: Mutex<State>,
    changed: Condvar,
    /// A test keeps the keeper from looking at its master meanwhile.
    #[cfg(test)]
    blind: std::sync::atomic::AtomicBool,
}

struct State {
    active: bool,
    link: Option<Arc<Link>>,
    /// Counts the links that opened.
    number: u64,
    /// What is asked over the link that is open, and what comes back.
    pulse: Arc<Pulse>,
    /// Why there is no link, once one failed to open or was lost.
    down: Option<Failure>,
}

impl Keeper {
    pub(super) fn start(
        folder: Folder,
        target: Target,
        settings: Settings,
        says: Says,
    ) -> Result<Self, String> {
        let state = State {
            active: true,
            link: None,
            number: 0,
            pulse: Arc::default(),
            down: None,
        };
        let kept = Arc::new(Kept {
            folder,
            target,
            settings,
            says,
            state: Mutex::new(state),
            changed: Condvar::new(),
            #[cfg(test)]
            blind: Default::default(),
        });
        let owned = kept.clone();
        thread::Builder::new()
            .name("Hermes far link".into())
            .spawn(move || owned.keep())
            .map_err(|_| "the link to a far Hermes could not be kept".to_owned())?;
        Ok(Self { kept })
    }

    /// The link that is open now, with its number.
    pub(super) fn link(&self) -> Option<(Arc<Link>, u64)> {
        let state = self.kept.state();
        Some((state.link.clone()?, state.number))
    }

    /// The pulse of the link that is open now.
    pub(super) fn pulse(&self) -> Option<Arc<Pulse>> {
        let state = self.kept.state();
        state.link.as_ref().map(|_| state.pulse.clone())
    }

    /// Whether the keeper looks at its master, for a test that must
    /// see what is asked before it does.
    #[cfg(test)]
    pub(super) fn blind(&self, blind: bool) {
        (self.kept.blind).store(blind, std::sync::atomic::Ordering::Release);
    }

    /// Why there is no link, where one failed to open or was lost.
    pub(super) fn down(&self) -> Option<Failure> {
        let state = self.kept.state();
        state.link.is_none().then_some(state.down).flatten()
    }

    /// Closes the link and opens no other. The master is asked to exit and
    /// confirmed gone before this returns; one that is still signing in is
    /// ended by the thread that started it, which gives up at once.
    pub(super) fn stop(&self) {
        let link = {
            let mut state = self.kept.state();
            state.active = false;
            state.link.take()
        };
        self.kept.changed.notify_all();
        if let Some(link) = link {
            link.close();
        }
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How long to wait after `failure` before opening again, where `wait`
/// is what the growing wait has come to.
fn after(failure: Failure, wait: Duration) -> Duration {
    match failure {
        Failure::Lost(Lost::NotTrusted | Lost::KeyChanged) => wait.max(UNTRUSTED),
        _ => wait,
    }
}

impl Kept {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn active(&self) -> bool {
        self.state().active
    }

    /// Waits `time`, or less once the keeper stops.
    fn pause(&self, time: Duration) {
        let state = self.state();
        let _ = self
            .changed
            .wait_timeout_while(state, time, |state| state.active);
    }

    fn keep(&self) {
        let mut wait = FIRST;
        while self.active() {
            let wanted = || self.active();
            match Link::open_while(&self.folder, &self.target, &self.settings, &wanted) {
                Ok(link) => {
                    let link = Arc::new(link);
                    let Some(pulse) = self.publish(&link) else {
                        link.close();
                        return;
                    };
                    wait = FIRST;
                    let lost = self.watch(&link, &pulse);
                    self.withdraw(&link, lost);
                    link.close();
                }
                Err(failure) => {
                    self.failed(failure);
                    wait = after(failure, wait);
                }
            }
            self.pause(wait);
            wait = (wait * 2).min(LIMIT);
        }
    }

    /// The link is the one to use from now on, with a pulse of its own:
    /// nothing asked over the last link waits on this one. None once
    /// stopped.
    fn publish(&self, link: &Arc<Link>) -> Option<Arc<Pulse>> {
        let mut state = self.state();
        if !state.active {
            return None;
        }
        state.link = Some(link.clone());
        state.number += 1;
        state.pulse = Arc::default();
        state.down = None;
        let (number, pulse) = (state.number, state.pulse.clone());
        drop(state);
        (self.says)(&format!("link up number={number}"));
        self.changed.notify_all();
        Some(pulse)
    }

    /// Looks at the link until it is lost (why) or the keeper stops (None).
    fn watch(&self, link: &Link, pulse: &Pulse) -> Option<Lost> {
        let mut checked = Instant::now();
        loop {
            self.pause(GLANCE);
            if !self.active() {
                return None;
            }
            #[cfg(test)]
            if self.blind.load(std::sync::atomic::Ordering::Acquire) {
                continue;
            }
            if let Err(lost) = link.running() {
                return Some(lost);
            }
            // Its master runs, and nothing comes back over it.
            if let Some(silent) = pulse.silent().filter(|silent| *silent >= SILENT) {
                (self.says)(&format!("link silent ms={}", silent.as_millis()));
                return Some(Lost::TimedOut);
            }
            if checked.elapsed() >= CHECK {
                checked = Instant::now();
                if let Err(lost) = link.alive() {
                    return Some(lost);
                }
            }
        }
    }

    fn withdraw(&self, link: &Arc<Link>, lost: Option<Lost>) {
        let mut state = self.state();
        let same = |held: &Arc<Link>| Arc::ptr_eq(held, link);
        if state.link.as_ref().is_some_and(same) {
            state.link = None;
        }
        if let Some(lost) = lost {
            state.down = Some(Failure::Lost(lost));
            drop(state);
            (self.says)(&format!("link lost why={}", lost.reason()));
        }
        self.changed.notify_all();
    }

    /// No link opened. Said once for each reason, however often it fails.
    fn failed(&self, failure: Failure) {
        let mut state = self.state();
        if !state.active {
            return;
        }
        let news = state.down != Some(failure);
        state.down = Some(failure);
        drop(state);
        if news {
            (self.says)(&format!("link not open why={failure}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh_link::Refused;

    /// Ticket 84: a card is not shown answerable for half a minute
    /// with the network off, and a stall of 14 s, which a slow link
    /// was measured to have with nothing lost, gives no link up. The
    /// master's own keepalive would notice later than this.
    #[test]
    fn a_silent_link_is_given_up_between_a_stall_and_half_a_minute() {
        let pace = crate::clients::hermes::Pace::default();
        // With a card showing, a poll is asked a second after the last
        // ended, and the keeper looks twice a second.
        let (between, stall) = (Duration::from_secs(1), Duration::from_secs(14));
        assert!(SILENT + between + GLANCE < Duration::from_secs(30));
        assert!(
            SILENT >= stall + pace.answer,
            "a stall, and a poll to spare"
        );
        // Three polls in a row ran to their limit before it.
        assert!(SILENT >= pace.answer * 3 + between * 2);
        assert!(SILENT < Settings::system().keepalive_bound());
    }

    #[test]
    fn a_host_that_is_not_trusted_is_tried_again_rarely() {
        for untrusted in [Lost::NotTrusted, Lost::KeyChanged] {
            assert_eq!(after(Failure::Lost(untrusted), FIRST), UNTRUSTED);
            assert_eq!(after(Failure::Lost(untrusted), LIMIT), UNTRUSTED);
        }
        assert!(UNTRUSTED >= LIMIT * 10, "rarely: minutes, not seconds");
        // Every other failure is tried again as it was.
        let others = [
            Failure::Lost(Lost::CannotReach),
            Failure::Lost(Lost::TimedOut),
            Failure::Lost(Lost::SignInRefused),
            Failure::Lost(Lost::Ended),
            Failure::Refused(Refused::Unavailable),
        ];
        for other in others {
            assert_eq!(after(other, FIRST), FIRST, "{other}");
            assert_eq!(after(other, LIMIT), LIMIT, "{other}");
        }
    }
}

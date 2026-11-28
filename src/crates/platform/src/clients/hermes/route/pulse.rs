//! Whether anything comes back over one link to a far machine.
//!
//! A network that drops takes no connection down with it: the `ssh`
//! master stays up, its control socket answers, and every poll runs to
//! its own limit and is asked again. Nothing on this machine fails, so
//! nothing says the far one is out of reach. What does show is that
//! things are asked over the link and nothing at all comes back.
//!
//! So each link has a pulse. Whoever asks something over the link says
//! so, and whoever gets anything back says so: a byte on a forwarded
//! socket, a relay's own word, a reading of the far homes. The pulse
//! keeps the oldest thing asked since anything last came back. How long
//! ago that was is how long the link has been silent, and the link's
//! keeper gives up a link that stays silent too long (`ssh/keeper.rs`).
//!
//! An idle link is never silent: with nothing asked there is nothing to
//! wait for. One answer ends a silence, whoever it was for, so a gateway
//! that hangs behind a link that still carries a relay's word or another
//! gateway's replies does not take the link down.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

pub(crate) struct Pulse {
    began: Instant,
    /// When the oldest thing asked since anything came back was asked,
    /// in milliseconds since `began`, plus one. 0: nothing waits.
    asked: AtomicU64,
    /// When anything last came back, counted the same way. 0: never.
    heard: AtomicU64,
}

impl Default for Pulse {
    fn default() -> Self {
        Self {
            began: Instant::now(),
            asked: AtomicU64::new(0),
            heard: AtomicU64::new(0),
        }
    }
}

impl Pulse {
    fn mark(&self, at: Instant) -> u64 {
        at.saturating_duration_since(self.began).as_millis() as u64 + 1
    }

    /// Something was asked over the link just now.
    pub(crate) fn asked(&self) {
        self.asked_at(Instant::now());
    }

    /// Something asked over the link at `at` has had no answer. It is
    /// the oldest that waits unless an older one does, and it is not
    /// counted where anything came back since `at`.
    pub(crate) fn asked_at(&self, at: Instant) {
        let at = self.mark(at);
        if self.heard.load(Ordering::Acquire) <= at {
            let _ = (self.asked).compare_exchange(0, at, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    /// Something came back over the link just now: nothing waits.
    pub(crate) fn heard(&self) {
        (self.heard).store(self.mark(Instant::now()), Ordering::Release);
        self.asked.store(0, Ordering::Release);
    }

    /// How long something asked has waited with nothing at all coming
    /// back. None while nothing waits.
    pub(crate) fn silent(&self) -> Option<Duration> {
        match self.asked.load(Ordering::Acquire) {
            0 => None,
            asked => {
                let now = self.mark(Instant::now());
                Some(Duration::from_millis(now.saturating_sub(asked)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ago(time: Duration) -> Instant {
        Instant::now() - time
    }

    /// A pulse that began before any moment a test asks at.
    fn old() -> Pulse {
        Pulse {
            began: Instant::now() - Duration::from_secs(3600),
            ..Pulse::default()
        }
    }

    #[test]
    fn a_link_nothing_is_asked_over_is_not_silent() {
        let pulse = old();
        assert_eq!(pulse.silent(), None);
        pulse.heard();
        assert_eq!(pulse.silent(), None, "heard, and nothing asked since");
    }

    #[test]
    fn the_silence_runs_from_the_oldest_thing_asked_since_anything_came_back() {
        let pulse = old();
        pulse.asked_at(ago(Duration::from_secs(30)));
        pulse.asked_at(ago(Duration::from_secs(5)));
        pulse.asked();
        let silent = pulse.silent().expect("something waits");
        assert!(silent >= Duration::from_secs(30), "{silent:?}");
        assert!(silent < Duration::from_secs(32), "{silent:?}");
    }

    #[test]
    fn one_answer_ends_the_silence_whoever_it_was_for() {
        let pulse = old();
        pulse.asked_at(ago(Duration::from_secs(30)));
        pulse.heard();
        assert_eq!(pulse.silent(), None);
        // What is asked afterwards waits from when it was asked.
        pulse.asked();
        assert!(pulse.silent().expect("it waits") < Duration::from_secs(2));
    }

    #[test]
    fn what_was_asked_before_the_last_answer_does_not_wait() {
        let pulse = old();
        pulse.heard();
        // A command that began before that answer and came to nothing
        // says so only now: the link was heard since it began.
        pulse.asked_at(ago(Duration::from_secs(10)));
        assert_eq!(pulse.silent(), None);
    }
}

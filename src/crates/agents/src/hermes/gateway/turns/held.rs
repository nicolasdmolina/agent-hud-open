//! A far turn that may have ended with no model output, held until a list
//! that came after its end says. Hermes runs a scheduled job's turn with
//! no stream of its own: its events are the turn's `message.start` and
//! `message.complete`, whether a model ran or not, and the reply of a job
//! that ran no model is Hermes's `[SILENT]`, which a model can answer
//! too. What tells them apart is the session's store: a turn that ran a
//! model stored its prompt before the first call, and a job that ran
//! none stored nothing. `session.active_list` gives that count, read from
//! the store at every list (`message_count`).
//!
//! The list of the poll that read the end was answered before the end was
//! read, so it can be older than the end. So the end waits for the list
//! of a poll begun after it, and is told with no model output only where
//! that list counts no message of the session. Every other way it is told
//! as any end and sounds: the session is not in that list, the list
//! failed or says no number, the socket is lost, the gateway restarts,
//! the follower ends. A later turn of a session whose end is held waits
//! behind it, so the turns are told in their order.
use super::{Turn, Turns};
use crate::hermes::gateway::{poll::Poll, state::Gateway};

#[derive(Debug)]
pub(in super::super) struct Held {
    turn: Turn,
    /// Whether it may have had no model output, from its events.
    quiet: bool,
    /// The model's count of polls when it was read: a poll numbered above
    /// it was begun after.
    after: u64,
}

impl Turns {
    /// A turn read now, as poll number `polls` came back.
    pub(in super::super) fn tell(&mut self, turn: Turn, quiet: bool, polls: u64) {
        let behind = self
            .held
            .iter()
            .any(|held| held.turn.session == turn.session);
        match quiet || behind {
            true => self.held.push(Held {
                turn,
                quiet,
                after: polls,
            }),
            false => self.told.push(turn),
        }
    }

    /// Every turn held is told as it is, and sounds.
    pub(in super::super) fn release(&mut self) {
        self.told.extend(self.held.drain(..).map(|held| held.turn));
    }
}

impl Gateway {
    /// Before a poll that counts is taken: each turn held from before it
    /// began is told, with no model output where its list counts no
    /// message of the session.
    pub(in super::super) fn decide_held(&mut self, poll: &Poll) {
        let (mut waiting, mut decided) = (Vec::new(), Vec::new());
        for held in std::mem::take(&mut self.turns.held) {
            let late = held.after >= poll.number;
            if late
                || waiting
                    .iter()
                    .any(|w: &Held| w.turn.session == held.turn.session)
            {
                waiting.push(held);
                continue;
            }
            let listed = poll.profiles.get(&held.turn.session.profile) == Some(&Some(true));
            let look = poll.sessions.get(&held.turn.session);
            let none = listed && look.and_then(|look| look.messages) == Some(0);
            let mut turn = held.turn;
            turn.no_model = held.quiet && turn.ended && none;
            decided.push(turn);
        }
        self.turns.told.extend(decided);
        self.turns.held = waiting;
    }

    /// The follower ends: what is held is told as it is.
    pub fn release_turns(&mut self) {
        self.turns.release();
    }
}

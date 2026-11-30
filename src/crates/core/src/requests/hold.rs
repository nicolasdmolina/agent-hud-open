//! How long a request is held: the hold every request gets, and what its
//! running out ends.
//!
//! Upstream 0.7.1 (`5b651b16`) gives a card its client asks in its own
//! window no time of its own: it stays until its adapter settles it. The
//! fork keeps that, and keeps the hold for the cards of a client that can
//! go out of reach (Hermes's gateways, `register_native_held`): while its
//! machine cannot be reached nothing can settle such a card, and the hold
//! is what ends it (spec, "Cards, answers and being out of reach").
use super::{Content, Requests, Ticket, NEVER};
use serde_json::Value;
use std::sync::PoisonError;

impl Requests {
    /// Registers a native request that keeps the wait time, as a hook's
    /// does: the card of a client that can go out of reach. Its hold runs
    /// out whether or not its client can be reached then, and nothing is
    /// sent. Everything else is `register_native`.
    pub fn register_native_held(&self, id: String, view: Value, now_ms: i64) -> Option<Ticket> {
        self.register_native_until(id, view, now_ms, true)
    }
    pub fn expire(&self, now_ms: i64) {
        let (expired, lapsed) = {
            let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
            let mut expired = Vec::new();
            let mut index = 0;
            while index < state.pending.len() {
                if state.pending[index].deadline_ms <= now_ms {
                    let item = state.pending.remove(index).expect("pending index exists");
                    if matches!(&item.content, Content::Native(_)) {
                        state.dismissed.insert(item.id.clone());
                    }
                    expired.push(item);
                } else {
                    index += 1;
                }
            }
            // A request whose hold ran out while its answer was on its way
            // is over like any other: nothing gives it back.
            let hold = state.hold_ms as i64;
            state
                .taken
                .retain(|_, taken| taken.created_ms.saturating_add(hold) > now_ms);
            // A reader's reading of its sessions is believed for so long.
            let lapsed = state.native.lapse(now_ms);
            if !expired.is_empty() || lapsed {
                state.revision = state.revision.wrapping_add(1);
            }
            (expired, lapsed)
        };
        if !expired.is_empty() || lapsed {
            for item in expired {
                let _ = item.sender.send(None);
            }
            self.wake();
        }
    }
    pub fn set_hold_ms(&self, hold_ms: u64) {
        let changed = {
            let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.hold_ms == hold_ms {
                false
            } else {
                state.hold_ms = hold_ms;
                // A card that waits on its client has no time to move.
                for item in &mut state.pending {
                    if item.deadline_ms != NEVER {
                        item.deadline_ms = item.created_ms.saturating_add(hold_ms as i64);
                    }
                }
                true
            }
        };
        if changed {
            self.wake();
        }
    }
}

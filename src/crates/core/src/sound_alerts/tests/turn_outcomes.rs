//! A turn that failed, hit a limit or lost its session (Agent HUD Fork,
//! ticket 93). Upstream 0.7 tells each as a completion of its own in the
//! island (`island_events.rs`, `5b66ad1e`), beside the completion of a turn
//! that finished. For sound each is the end of a turn: `finished`, once
//! for the turn, however many of the island's rows name it. A session
//! that closed with no turn to name ends no turn, and makes no sound.
use super::*;

fn ended(rows: &[(&str, Option<&str>, &str)]) -> Value {
    let items: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(n, (session, turn, outcome))| {
            json!({"id":format!("event:{n}"),"kind":"completion","at":"2027-01-15T08:00:00Z",
                "source":"codex","sessionId":session,"turnId":turn,"outcome":outcome})
        })
        .collect();
    json!({"revision":1,"items":items})
}

#[test]
fn a_turn_that_failed_or_hit_a_limit_sounds_finished_once() {
    for outcome in ["failed", "limited", "closed"] {
        let mut tracker = started();
        let island = ended(&[("s2", Some("turn-1"), outcome)]);
        let alerts = look(&mut tracker, &island, &[], &on(), T + 1);
        assert_eq!(
            alerts,
            [("finished".into(), "s2".into(), "Hero".into())],
            "{outcome}"
        );
        assert!(look(&mut tracker, &island, &[], &on(), T + 2).is_empty());
    }
}

/// The island keeps a row for the turn that finished and another for the
/// same turn's failure: one turn, one sound.
#[test]
fn two_rows_of_one_turn_sound_once() {
    let mut tracker = started();
    let first = ended(&[("s2", Some("turn-1"), "completed")]);
    assert_eq!(look(&mut tracker, &first, &[], &on(), T + 1).len(), 1);
    let both = ended(&[
        ("s2", Some("turn-1"), "completed"),
        ("s2", Some("turn-1"), "closed"),
    ]);
    assert!(look(&mut tracker, &both, &[], &on(), T + 2).is_empty());
    // Seen together at one look, they are one too.
    let mut tracker = started();
    assert_eq!(look(&mut tracker, &both, &[], &on(), T + 1).len(), 1);
}

#[test]
fn a_session_that_closed_with_no_turn_makes_no_sound() {
    let mut tracker = started();
    let island = ended(&[("s2", None, "closed")]);
    assert!(look(&mut tracker, &island, &[], &on(), T + 1).is_empty());
}

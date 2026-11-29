//! A far turn with no model output (ticket 80, `turns/held.rs`), in the
//! shapes the Mini's Hermes gives: a scheduled job's turn is its
//! `message.start` and a `message.complete` whose reply is `[SILENT]`,
//! whether a model ran or not, and only the list's `message_count` tells
//! them apart. Its end is told with no model output only when the list
//! of a poll begun after the end counts no message; anything else sounds.
use super::super::*;
use super::fake::{identified, poll, Hermes};
use super::{far, INSTALL};
use serde_json::{json, Value};

const S: &str = "far-job";

fn verify() -> Profile {
    Profile::named("verify").unwrap()
}

/// A far gateway that has seen the job's session idle, with `messages`
/// in its store.
fn seen(messages: Value) -> (Gateway, Hermes) {
    let mut gateway = Gateway::new(GatewayId::new(far(INSTALL), Profile::Default));
    identified(&mut gateway, "one");
    let mut hermes = Hermes::default();
    hermes.publish(&verify(), S, "session.info", 0, json!({}));
    stored(&mut hermes, messages);
    assert_eq!(told(&mut gateway, &mut hermes, 1_000), []);
    (gateway, hermes)
}

fn stored(hermes: &mut Hermes, messages: Value) {
    hermes.stream(&verify(), S).row = json!({"source": "cron", "message_count": messages});
}

/// The job's turn as the Mini sends it: the claim's start, then the
/// settlement with `text`, and `between` events in the middle.
fn runs(hermes: &mut Hermes, turn: u64, between: &[&str], text: &str) {
    hermes.publish(&verify(), S, "message.start", turn, json!({}));
    for kind in between {
        hermes.publish(&verify(), S, kind, turn, json!({"text": "synthetic"}));
    }
    let body = json!({"text": text, "content": text, "admission_id": "adm-synthetic",
        "outcome": "completed", "status": "complete"});
    hermes.publish(&verify(), S, "message.complete", turn, body);
}

/// One poll: each turn told, as (turn, ended, with no model output).
fn told(gateway: &mut Gateway, hermes: &mut Hermes, now_ms: i64) -> Vec<(u64, bool, bool)> {
    assert!(poll(gateway, hermes, now_ms).is_empty());
    said(&std::mem::take(&mut hermes.told))
}

fn said(turns: &[Turn]) -> Vec<(u64, bool, bool)> {
    let one = |turn: &Turn| (turn.generation, turn.ended, turn.no_model);
    turns.iter().map(one).collect()
}

#[test]
fn a_job_that_ran_no_model_ends_with_no_model_output_after_the_next_list() {
    let (mut g, mut h) = seen(json!(0));
    runs(&mut h, 1, &[], "[SILENT]");
    // Its end waits for a list begun after it.
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    assert_eq!(told(&mut g, &mut h, 3_000), [(1, true, true)]);
    assert_eq!(told(&mut g, &mut h, 4_000), []);
    // The completion carries it, and only a completion.
    let turn = Turn {
        session: g.session(&verify(), S).unwrap(),
        epoch: "e".into(),
        generation: 1,
        ended: true,
        no_model: true,
    };
    assert_eq!(turn.hook_event(5, None).data["noModelOutput"], true);
}

/// Ticket 87's job: a model ran a tool and answered `[SILENT]`.
#[test]
fn a_job_whose_model_answered_silent_sounds() {
    let (mut g, mut h) = seen(json!(0));
    runs(&mut h, 1, &[], "[SILENT]");
    stored(&mut h, json!(4));
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    assert_eq!(told(&mut g, &mut h, 3_000), [(1, true, false)]);
    let turn = Turn {
        session: g.session(&verify(), S).unwrap(),
        epoch: "e".into(),
        generation: 1,
        ended: true,
        no_model: false,
    };
    assert!(turn.hook_event(5, None).data.get("noModelOutput").is_none());
}

/// The list of the poll that read the end said 0; one begun after says 2.
#[test]
fn a_count_from_before_the_end_proves_nothing() {
    let (mut g, mut h) = seen(json!(0));
    runs(&mut h, 1, &[], "[SILENT]");
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    stored(&mut h, json!(2));
    assert_eq!(told(&mut g, &mut h, 3_000), [(1, true, false)]);
}

#[test]
fn a_reply_or_any_model_output_is_told_at_once_and_sounds() {
    for (between, text) in [
        (&[][..], "Synthetic reply"),
        (&["message.delta"][..], "[SILENT]"),
        (&["thinking.delta"][..], ""),
        (&["reasoning.delta"][..], ""),
        (&["tool.start", "tool.complete"][..], "[SILENT]"),
    ] {
        let (mut g, mut h) = seen(json!(0));
        runs(&mut h, 1, between, text);
        let all = [(1, false, false), (1, true, false)];
        assert_eq!(told(&mut g, &mut h, 2_000), all, "{between:?} {text}");
    }
}

#[test]
fn an_uncertain_list_sounds() {
    for (messages, leaves, fails) in [
        (Value::Null, false, false),
        (json!("0"), false, false),
        (json!(0), true, false),
        (json!(0), false, true),
    ] {
        let (mut g, mut h) = seen(messages.clone());
        runs(&mut h, 1, &[], "[SILENT]");
        assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
        if leaves {
            h.streams.remove(&(verify(), S.to_owned()));
        }
        if fails {
            h.failing.push(Step::List(verify()));
        }
        let case = format!("{messages} leaves {leaves} fails {fails}");
        assert_eq!(told(&mut g, &mut h, 3_000), [(1, true, false)], "{case}");
    }
}

#[test]
fn a_held_end_sounds_when_the_socket_is_lost_or_the_follower_ends() {
    for lost in [true, false] {
        let (mut g, mut h) = seen(json!(0));
        runs(&mut h, 1, &[], "[SILENT]");
        assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
        match lost {
            true => {
                g.apply(Input::Lost(Failure::Closed(1006)), 2_500);
            }
            false => g.release_turns(),
        }
        assert_eq!(said(&g.take_turns()), [(1, true, false)], "lost {lost}");
    }
}

/// A reading apart tells the end while a poll is out whose list was
/// answered before the end: that list proves nothing, the next one does.
#[test]
fn a_list_answered_before_an_end_read_apart_proves_nothing() {
    let (mut g, mut h) = seen(json!(0));
    h.publish(&verify(), S, "message.start", 1, json!({}));
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    let mut out = g.poll().unwrap();
    super::fake::ask(&mut out, &mut h);
    // Then the model runs and stores the turn, and it ends.
    stored(&mut h, json!(2));
    let body = json!({"text": "[SILENT]", "outcome": "completed", "status": "complete"});
    h.publish(&verify(), S, "message.complete", 1, body);
    let at = g.session(&verify(), S).unwrap();
    let mut apart = g.poll_apart(&at).expect("a reading apart");
    super::fake::ask(&mut apart, &mut h);
    assert!(g.apply(Input::Polled(apart), 3_000).is_empty());
    assert!(g.apply(Input::Polled(out), 3_500).is_empty());
    assert_eq!(said(&g.take_turns()), []);
    assert_eq!(told(&mut g, &mut h, 4_000), [(1, true, false)]);
}

/// The verifier's probe (B1): the turn's tool call is read in one poll,
/// its `[SILENT]` end in the next. It spoke: told at once, and it sounds.
#[test]
fn output_read_in_an_earlier_poll_than_the_end_is_kept() {
    let (mut g, mut h) = seen(json!(0));
    h.publish(&verify(), S, "message.start", 1, json!({}));
    h.publish(&verify(), S, "tool.start", 1, json!({"name": "terminal"}));
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    let body = json!({"text": "[SILENT]", "outcome": "completed", "status": "complete"});
    h.publish(&verify(), S, "message.complete", 1, body);
    assert_eq!(told(&mut g, &mut h, 3_000), [(1, true, false)]);
    // Kept only until that end: the next quiet turn is a candidate again.
    runs(&mut h, 2, &[], "[SILENT]");
    assert_eq!(told(&mut g, &mut h, 4_000), [(2, false, false)]);
    assert_eq!(told(&mut g, &mut h, 5_000), [(2, true, true)]);
}

/// The next turn waits behind a held end, so the two are told in order:
/// read in the same poll as the end, and read in the next.
#[test]
fn a_later_turn_waits_behind_a_held_end() {
    let (mut g, mut h) = seen(json!(0));
    runs(&mut h, 1, &[], "[SILENT]");
    h.publish(&verify(), S, "message.start", 2, json!({}));
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    assert_eq!(
        told(&mut g, &mut h, 3_000),
        [(1, true, true), (2, false, false)]
    );

    let (mut g, mut h) = seen(json!(0));
    runs(&mut h, 1, &[], "[SILENT]");
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    runs(&mut h, 2, &["message.delta"], "Synthetic reply");
    stored(&mut h, json!(2));
    // Turn 1's list now counts turn 2's messages: no proof for either.
    let all = [(1, true, false), (2, false, false), (2, true, false)];
    assert_eq!(told(&mut g, &mut h, 3_000), all);
}

/// N6 of ticket 80: what is kept of turns that spoke stays small. Turns
/// that spoke and whose end was never read are let go of at the end of
/// a later turn.
#[test]
fn turns_that_spoke_and_never_ended_are_let_go_of_at_a_later_end() {
    let (mut g, mut h) = seen(json!(0));
    let at = g.session(&verify(), S).unwrap();
    let mut now = 2_000;
    for batch in 0..20 {
        for turn in batch * 100 + 1..=batch * 100 + 100 {
            h.publish(&verify(), S, "message.start", turn, json!({}));
            h.publish(
                &verify(),
                S,
                "tool.start",
                turn,
                json!({"name": "terminal"}),
            );
        }
        told(&mut g, &mut h, now);
        now += 1_000;
    }
    assert_eq!(g.spoke(&at), 2_000);
    runs(&mut h, 2_001, &[], "[SILENT]");
    told(&mut g, &mut h, now);
    assert_eq!(g.spoke(&at), 0);
}

/// N7 of ticket 80: a session that leaves the list keeps nothing of the
/// turns that spoke in it.
#[test]
fn a_session_that_leaves_the_list_keeps_no_turn_that_spoke() {
    let (mut g, mut h) = seen(json!(0));
    let at = g.session(&verify(), S).unwrap();
    h.publish(&verify(), S, "message.start", 1, json!({}));
    h.publish(&verify(), S, "tool.start", 1, json!({"name": "terminal"}));
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    assert_eq!(g.spoke(&at), 1);
    h.stream(&verify(), S).unlisted = true;
    assert_eq!(told(&mut g, &mut h, 3_000), []);
    assert_eq!(g.spoke(&at), 0);
}

/// N7 of ticket 80: what a turn said in one stream says nothing of the
/// turn of the same number in the stream that replaced it.
#[test]
fn a_new_stream_keeps_no_turn_that_spoke_in_the_old_one() {
    let (mut g, mut h) = seen(json!(0));
    h.publish(&verify(), S, "message.start", 1, json!({}));
    h.publish(&verify(), S, "tool.start", 1, json!({"name": "terminal"}));
    assert_eq!(told(&mut g, &mut h, 2_000), [(1, false, false)]);
    // Hermes lost the stream's counters: a new epoch, counting from 1.
    h.new_epoch(&verify(), S, "epoch-2");
    assert_eq!(told(&mut g, &mut h, 3_000), []);
    runs(&mut h, 1, &[], "[SILENT]");
    assert_eq!(told(&mut g, &mut h, 4_000), [(1, false, false)]);
    assert_eq!(told(&mut g, &mut h, 5_000), [(1, true, true)]);
}

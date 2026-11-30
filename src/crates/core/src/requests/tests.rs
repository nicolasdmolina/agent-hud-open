//! A native request whose card offers lasting choices of its own, and a
//! native request whose wait runs out.
use super::Requests;
use serde_json::{json, Value};

/// A card that offers allowing for the session and always, each labelled,
/// as a client adapter that knows such choices builds it.
fn scoped(lasting: &[&str]) -> Value {
    let suggestions: Vec<Value> = lasting
        .iter()
        .map(|scope| json!({"type": "scope", "scope": scope, "label": scope}))
        .collect();
    json!({"kind": "permission", "source": "client", "sessionId": "s", "title": "t",
        "allowsAlways": !suggestions.is_empty(), "suggestions": suggestions})
}

fn always(scope: &str) -> Value {
    json!({"kind": "always", "suggestion": {"type": "scope", "scope": scope, "label": scope}})
}

#[test]
fn each_lasting_choice_reaches_the_adapter_as_it_was_chosen() {
    let requests = Requests::default();
    for (n, decision) in [
        json!({"kind": "allow"}),
        always("session"),
        always("always"),
        json!({"kind": "deny"}),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("native:{n}");
        let ticket = requests
            .register_native(id.clone(), scoped(&["session", "always"]), 0)
            .unwrap();
        assert!(requests.checked(&id, &decision, 1).is_ok(), "{decision}");
        requests.answer(&id, &decision, 1).unwrap();
        assert_eq!(ticket.response.recv().unwrap(), Some(decision));
    }
}

#[test]
fn a_card_with_no_lasting_choice_takes_only_allow_and_deny() {
    let requests = Requests::default();
    requests.register_native("native:1".into(), scoped(&[]), 0);
    for decision in [
        always("session"),
        always("always"),
        json!({"kind": "always"}),
    ] {
        assert!(
            requests.checked("native:1", &decision, 1).is_err(),
            "{decision}"
        );
        assert!(
            requests.answer("native:1", &decision, 1).is_err(),
            "{decision}"
        );
    }
    for decision in [json!({"kind": "allow"}), json!({"kind": "deny"})] {
        assert!(
            requests.checked("native:1", &decision, 1).is_ok(),
            "{decision}"
        );
    }
}

/// A card that keeps the wait time (Hermes's, `register_native_held`):
/// when the HUD's wait runs out, the adapter hears no decision: the card
/// goes and the request is left to the client's own windows. The same
/// request read again does not come back until the client settles it.
#[test]
fn a_wait_that_runs_out_answers_nothing() {
    let requests = Requests::default();
    requests.set_hold_ms(1_000);
    let ticket = requests
        .register_native_held("native:1".into(), scoped(&["session", "always"]), 0)
        .unwrap();
    requests.expire(999);
    assert_eq!(requests.views(999).len(), 1);
    requests.expire(1_000);
    assert_eq!(ticket.response.recv().unwrap(), None);
    assert!(requests.views(1_000).is_empty());
    assert!(requests
        .answer("native:1", &json!({"kind": "deny"}), 1_000)
        .is_err());
    assert!(requests
        .register_native_held("native:1".into(), scoped(&["session", "always"]), 1_001)
        .is_none());
    requests.settle_native("native:1");
    assert!(requests
        .register_native_held("native:1".into(), scoped(&["session", "always"]), 1_002)
        .is_some());
}

/// Upstream 0.7.1's test (`5b651b16`), kept beside the fork's: a card the
/// client asks in its own window (Antigravity, Codex Desktop, DeepSeek)
/// outlasts the wait time: it leaves when its adapter settles it.
#[test]
fn a_native_card_stays_past_the_wait_time_until_it_is_settled() {
    let requests = Requests::default();
    requests.set_hold_ms(60_000);
    let question = json!({"source":"antigravity","kind":"question"});
    let ticket = requests.register_native("q".into(), question, 0).unwrap();
    requests.expire(24 * 3_600_000);
    assert_eq!(requests.views(24 * 3_600_000).len(), 1);
    assert!(ticket.response.try_recv().is_err());
    assert_eq!(requests.next_deadline(), None);
    requests.settle_native("q");
    assert!(requests.views(24 * 3_600_000).is_empty());
}

/// Agent HUD Fork (ticket 93): the two kinds of native card side by side.
/// One whose client can go out of reach keeps the wait time; one its client
/// asks in its own window has none. A new wait time moves the first and
/// leaves the second alone, and a decision that could not be sent puts the
/// second back with no time, as it was.
#[test]
fn a_held_card_keeps_the_wait_time_and_a_card_its_client_asks_has_none() {
    let requests = Requests::default();
    let card = || scoped(&["session"]);
    let held = requests.register_native_held("held".into(), card(), 1_000);
    let own = requests.register_native("own".into(), card(), 1_000);
    let own = own.unwrap();
    assert_eq!(held.unwrap().deadline_ms, 601_000);
    assert_eq!(own.deadline_ms, i64::MAX);
    assert_eq!(requests.next_deadline(), Some(601_000));
    requests.set_hold_ms(60_000);
    assert_eq!(requests.deadline("held"), Some(61_000));
    assert_eq!(requests.deadline("own"), Some(i64::MAX));
    // Its decision comes back unsent: the same request, still with no time.
    let allow = json!({"kind": "allow"});
    assert!(requests.answer("own", &allow, 2_000).is_ok());
    let back = requests.put_back("own", own.wait, card(), 3_000);
    assert_eq!(back.unwrap().deadline_ms, i64::MAX);
    // The held one's time runs out; the other stays until it is settled.
    requests.expire(61_000);
    let left = requests.views(61_000);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["id"], "own");
    requests.settle_native("own");
    assert!(requests.views(61_000).is_empty());
}

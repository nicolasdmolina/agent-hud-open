//! A far turn with no model output (ticket 80), in the lab of
//! `machines.rs` with a real core and sound on. The far session is a
//! scheduled job's, in the shapes the Mini's Hermes gives
//! (`evidence/80/mini-findings.md`): its turn is a `message.start` and a
//! `message.complete` whose reply is `[SILENT]`, whether a model ran or
//! not, and the live list's `message_count` says whether its store holds
//! any message.
use super::{
    super::fake::{Fake, Hold},
    fleet, here,
    mirrors::far,
    ssh, until, Fleet, INSTALL,
};
use agent_hud_agents::hermes::AGENT;
use serde_json::json;
use std::sync::{atomic::Ordering, Arc};

const LABEL: &str = "Mac mini";
const JOB: &str = "far-job";

fn followed() -> Option<(Fleet, Fake, String)> {
    let mut fleet = fleet(1)?;
    fleet.reads_mirrors();
    let gateway = fleet.hosts[0].gateway("instance-1", INSTALL[0]);
    fleet.write(&[here(), ssh("mini", LABEL, "m0")]);
    fleet.start();
    let key = fleet.connected(LABEL);
    Some((fleet, gateway, key))
}

fn polled(gateway: &Fake, more: usize) {
    let from = gateway.world().listed.len();
    until("the polls go on", || {
        gateway.world().listed.len() >= from + more
    });
}

/// The job's session, idle, with `messages` in the far store.
fn job(gateway: &Fake, messages: u64) {
    let mut world = gateway.world();
    let stream = world.stream_in("default", JOB);
    stream.epoch = "epoch-1".into();
    stream.row = json!({"title": "Hourly check", "model": "claude-test", "source": "cron",
        "started_at": 1_760_000_000.0, "message_count": messages});
}

/// One run of the job: the claim's start, then the settlement.
fn runs(gateway: &Fake, turn: u64) {
    gateway.tells_of_turn("default", JOB, "message.start", turn);
    let body = json!({"text": "[SILENT]", "content": "[SILENT]", "admission_id": "adm-1",
        "outcome": "completed", "status": "complete"});
    gateway.tells_of_turn_with("default", JOB, "message.complete", turn, body);
}

#[test]
#[ignore = "starts processes: run by the_lab_tests_pass"]
fn a_far_turn_with_no_model_output_plays_no_finished() {
    let Some((mut fleet, gateway, key)) = followed() else {
        return;
    };
    let id = far(&key, JOB);
    job(&gateway, 0);
    fleet.listed(&id);
    polled(&gateway, 2);

    runs(&gateway, 1);
    until("the turn's end is told", || {
        fleet.snapshot();
        fleet.facts.iter().any(|event| event.kind == "completion")
    });
    polled(&gateway, 10);
    let told: Vec<_> = (fleet.facts.iter())
        .filter(|event| event.kind == "completion")
        .collect();
    assert_eq!(told.len(), 1, "{:?}", fleet.facts);
    assert_eq!(told[0].data["noModelOutput"], true, "{:?}", told[0]);
    assert_eq!(fleet.sounds(), (0, 0));
    assert!(fleet.log().contains("no-model-output"), "{}", fleet.log());
    // The island keeps the turn's end, with the fact it was decided by.
    let snapshot = fleet.snapshot();
    let island = snapshot["islandEvents"]["items"].as_array().unwrap();
    let ends: Vec<_> = (island.iter())
        .filter(|event| event["kind"] == "completion")
        .collect();
    assert_eq!(ends.len(), 1, "{island:?}");
    assert_eq!(ends[0]["noModelOutput"], true);

    // The next run is one whose model answered `[SILENT]` (ticket 87's
    // job): its prompt is stored, and its end sounds once.
    job(&gateway, 4);
    runs(&gateway, 2);
    until("the model's turn sounds", || fleet.sounds().1 == 1);
    polled(&gateway, 10);
    assert_eq!(fleet.sounds(), (0, 1));
    let turn = format!("finished:{}:{id}:epoch-1:2", AGENT.id);
    let alerts = fleet.snapshot()["soundAlerts"]["items"].clone();
    assert_eq!(alerts[0]["id"], turn.as_str(), "{alerts}");
}

/// A held end is told, and sounds, when its follower ends before a list
/// came to say (`Follower::end`, `release_turns`).
#[test]
#[ignore = "starts processes: run by the_lab_tests_pass"]
fn a_held_end_sounds_when_its_follower_ends() {
    let Some((mut fleet, gateway, key)) = followed() else {
        return;
    };
    let id = far(&key, JOB);
    job(&gateway, 0);
    fleet.listed(&id);
    polled(&gateway, 2);

    // Every list is held, one after another, from before the job runs:
    // a poll reads its end and holds it, and no poll after it is let
    // through to decide it.
    let hold = |gateway: &Fake| {
        let held = Arc::new(Hold::default());
        gateway.world().hold_next = Some(("session.active_list", held.clone()));
        held
    };
    let mut held = hold(&gateway);
    until("a list is held", || held.entered.load(Ordering::Acquire));
    runs(&gateway, 1);
    while !fleet.log().contains("turn started") {
        let next = hold(&gateway);
        held.released.store(true, Ordering::Release);
        until("the next list is held", || {
            next.entered.load(Ordering::Acquire)
        });
        held = next;
    }
    assert!(!fleet.log().contains("turn ended"), "{}", fleet.log());

    // Client hooks are turned off: the follower ends with its socket
    // still open, and tells what it held.
    fleet.stop();
    until("the held end sounds", || fleet.sounds().1 == 1);
    held.released.store(true, Ordering::Release);
    let told: Vec<_> = (fleet.facts.iter())
        .filter(|event| event.kind == "completion")
        .collect();
    assert_eq!(told.len(), 1, "{:?}", fleet.facts);
    assert!(told[0].data.get("noModelOutput").is_none(), "{:?}", told[0]);
}

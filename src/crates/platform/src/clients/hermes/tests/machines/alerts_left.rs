//! A far turn the polls saw run, ending (ticket 87), in the lab of
//! `machines.rs` with a real core and sound on. A scheduled job on the
//! Mini ran for 18 s in view and played no `finished`: its session was
//! listed as working at every poll, and it can leave the live list as
//! its turn ends, before any poll reads the end. The polls read a
//! session that left on from its place once, so its end sounds once.
use super::{
    super::fake::Fake,
    fleet, here,
    mirrors::{far, works},
    ssh, until, Fleet, INSTALL,
};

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

/// The lists the gateway answered from now on, while `until` holds.
fn polled(gateway: &Fake, more: usize) {
    let from = gateway.world().listed.len();
    until("the polls go on", || {
        gateway.world().listed.len() >= from + more
    });
}

/// The job's turn starts, and the polls list its session as working at
/// least three times.
fn runs_in_view(fleet: &mut Fleet, gateway: &Fake, id: &str) {
    works(gateway, JOB, "Daily check");
    gateway.tells_of_turn("default", JOB, "message.start", 1);
    fleet.listed(id);
    polled(gateway, 3);
    let row = fleet.session_row(id);
    assert_eq!(row["state"], "running", "{row}");
    assert_eq!(fleet.sounds(), (0, 0));
}

/// What core was told of the job's turn ending, after ten more polls.
fn ends(fleet: &mut Fleet, gateway: &Fake) -> usize {
    until("the turn's end sounds", || fleet.sounds().1 == 1);
    polled(gateway, 10);
    assert_eq!(fleet.sounds(), (0, 1));
    fleet.snapshot();
    (fleet.facts.iter())
        .filter(|event| event.kind == "completion")
        .count()
}

impl Fleet {
    fn session_row(&mut self, id: &str) -> serde_json::Value {
        let snapshot = self.snapshot();
        let sessions = snapshot["sessions"].as_array().unwrap();
        let row = sessions.iter().find(|row| row["id"] == id);
        row.cloned().expect("its row")
    }
}

#[test]
#[ignore = "starts processes: run by the_lab_tests_pass"]
fn a_far_turn_seen_working_for_three_polls_sounds_once() {
    let Some((mut fleet, gateway, key)) = followed() else {
        return;
    };
    let id = far(&key, JOB);
    runs_in_view(&mut fleet, &gateway, &id);
    gateway.tells_of_turn("default", JOB, "message.complete", 1);
    assert_eq!(ends(&mut fleet, &gateway), 1, "{:?}", fleet.facts);
}

#[test]
#[ignore = "starts processes: run by the_lab_tests_pass"]
fn a_far_session_that_leaves_the_list_as_its_turn_ends_sounds_once() {
    let Some((mut fleet, gateway, key)) = followed() else {
        return;
    };
    let id = far(&key, JOB);
    runs_in_view(&mut fleet, &gateway, &id);
    // The end and the leaving in one step: no poll lists the session
    // after its end. Hermes still reads its stream.
    gateway.ends_and_leaves("default", JOB, 1);
    assert_eq!(ends(&mut fleet, &gateway), 1, "{:?}", fleet.facts);
    assert!(fleet.log().contains("turn ended"), "{}", fleet.log());
}

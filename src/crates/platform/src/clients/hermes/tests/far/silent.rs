//! A far machine that stops answering while its link stays up (ticket
//! 84): the network dropped, and no connection on this machine failed.
//! The lab's `sshd` is frozen, not killed, so the master runs on, its
//! control socket answers and every poll runs to its limit. Everything
//! is as in the app: the app's own pace, and the app's own keepalive,
//! which by itself ends such a master only after a minute.
use super::{
    super::{fake::Fake, marked, plain},
    far_lab, until, FarLab, Standing,
};
use crate::{
    clients::hermes::{route::ssh::SILENT, Pace},
    ssh_link::Settings,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// A card may not look answerable for this long with the far side gone.
const CARD: Duration = Duration::from_secs(30);
/// With no card and nothing busy, a poll comes every ten seconds: the
/// first one that is asked into the silence can be that much later.
const IDLE: Duration = Duration::from_secs(40);
/// A slow link was measured to stall this long with nothing lost
/// (ticket 40): no shorter silence may count as a lost link.
const STALL: Duration = Duration::from_secs(14);

fn following() -> Option<(FarLab, Fake)> {
    let mut far = far_lab()?;
    let gateway = far.gateway("instance-1");
    let app = Settings::system();
    let settings = Settings {
        alive_interval: app.alive_interval,
        alive_count: app.alive_count,
        ..far.lab.settings()
    };
    // The keepalive is not what notices: it takes longer than any bound.
    assert!(settings.keepalive_bound() > IDLE);
    far.follow_with(Pace::default(), settings);
    far.followed();
    until("the polls run", || {
        !gateway.world().calls("session.active_list").is_empty()
    });
    Some((far, gateway))
}

fn pick(card: &Value, choice: &str) -> Value {
    let key = card["questions"][0]["answerKey"].as_str().unwrap();
    json!({"kind": "answer", "answers": {key: {"selected": [choice]}}})
}

/// How often the one card was registered: each time is a needs-you.
fn shown(far: &FarLab) -> usize {
    let all = far.inner().followers().unwrap();
    let shown = all.set()[0]
        .shows
        .load(std::sync::atomic::Ordering::Acquire);
    shown
}

/// Every new master is sent to a port nobody listens on, so the far
/// machine stays out of reach once its link is given up. Returns the
/// configuration that reaches it.
fn unreachable(far: &FarLab) -> String {
    let config = far.lab.config_text();
    let closed = super::lab::closed_port();
    let nowhere = config.replace(&format!("Port {}", far.lab.port), &format!("Port {closed}"));
    assert_ne!(config, nowhere);
    std::fs::write(far.lab.at("config"), nowhere).unwrap();
    config
}

/// Waits until the link is given up and the machine said to be out of
/// reach, with the master's process never having ended by itself.
fn noticed(far: &FarLab, silent: Instant, within: Duration) -> Duration {
    while !matches!(far.standing(), Standing::CannotReach(_)) {
        let waited = silent.elapsed();
        assert!(
            waited < within,
            "still {:?} after {waited:?}",
            far.standing()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let took = silent.elapsed();
    let log = far.log();
    assert!(log.contains("link silent ms="), "{log}");
    assert!(log.contains("link lost why=timed out"), "{log}");
    took
}

#[test]
#[ignore = "starts processes: run by the_lab_tests_pass"]
fn a_far_side_that_stops_answering_marks_the_waiting_card_within_half_a_minute() {
    let Some((far, gateway)) = following() else {
        return;
    };
    gateway.play("question-answered-here", Some("clarify.request"));
    let before = far.card();
    let id = before["id"].as_str().unwrap().to_owned();
    let config = unreachable(&far);

    far.lab.freeze();
    let silent = Instant::now();
    while !far.cards().iter().all(marked) {
        let waited = silent.elapsed();
        assert!(waited < CARD, "the card looked answerable for {waited:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let marked_after = silent.elapsed();
    assert!(marked_after > STALL, "marked after only {marked_after:?}");
    let reported = noticed(&far, silent, CARD);
    println!("SILENT card: marked {marked_after:?}, cannot reach {reported:?} after the freeze");

    // The same card, changed in place: no new request, no second sound,
    // and it takes no answer while it is marked.
    assert_eq!(far.cards().len(), 1);
    assert_eq!(plain(far.card()), before);
    assert_eq!(shown(&far), 1);
    let refused = far
        .requests
        .answer(&id, &pick(&before, "green"), crate::hooks::now_ms());
    assert!(refused.is_err(), "a marked card took an answer");

    // Reachable again: a new link opens by itself, the first poll finds
    // the request still waiting, and the mark goes. The very same card.
    std::fs::write(far.lab.at("config"), config).unwrap();
    until("the mark clears", || !far.cards().iter().any(marked));
    assert_eq!(far.card(), before, "the same id, creation time and hold");
    assert_eq!(shown(&far), 1, "registered once, so one needs-you");
    assert_eq!(far.log().matches("link up").count(), 2);
    assert_eq!(far.standing(), Standing::Connected(far.followed()));
    far.answer(&id, &pick(&before, "green"));
    assert_eq!(far.delivery(&id)["state"], "confirmed");
    assert_eq!(gateway.world().calls("clarify.respond").len(), 1);
}

#[test]
#[ignore = "starts processes: run by the_lab_tests_pass"]
fn a_far_side_that_stops_answering_with_no_card_is_said_to_be_out_of_reach() {
    let Some((far, gateway)) = following() else {
        return;
    };
    let config = unreachable(&far);
    far.lab.freeze();
    let silent = Instant::now();
    let reported = noticed(&far, silent, IDLE);
    assert!(reported > STALL, "given up after only {reported:?}");
    println!("SILENT no card: cannot reach {reported:?} after the freeze");
    assert!(far.cards().is_empty());

    // Reachable again: the link opens by itself and the polls go on.
    let polled = gateway.world().calls("session.active_list").len();
    std::fs::write(far.lab.at("config"), config).unwrap();
    until("the machine is followed again", || {
        matches!(far.standing(), Standing::Connected(_))
    });
    until("the polls go on", || {
        gateway.world().calls("session.active_list").len() > polled
    });
    assert_eq!(far.log().matches("link up").count(), 2);
}

/// A slow link that stalls and comes back lost nothing: the link is
/// kept, and the card is never marked.
#[test]
#[ignore = "starts processes: run by the_lab_tests_pass"]
fn a_far_side_that_stalls_and_answers_again_keeps_its_link_and_its_card_unmarked() {
    let Some((far, gateway)) = following() else {
        return;
    };
    gateway.play("question-answered-here", Some("clarify.request"));
    let before = far.card();
    let id = before["id"].as_str().unwrap().to_owned();
    let polled = gateway.world().calls("session.active_list").len();

    far.lab.freeze();
    let silent = Instant::now();
    while silent.elapsed() < STALL {
        assert_eq!(far.cards(), vec![before.clone()], "{:?}", silent.elapsed());
        std::thread::sleep(Duration::from_millis(50));
    }
    far.lab.thaw();
    let stalled = silent.elapsed();
    // Past the time the link would have been given up at, had it stayed
    // silent: it is still the one link, and the card was never touched.
    while silent.elapsed() < SILENT + Duration::from_secs(4) {
        assert_eq!(far.cards(), vec![before.clone()], "{:?}", silent.elapsed());
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("SILENT stall: answered again after {stalled:?}, link kept");
    let log = far.log();
    assert!(!log.contains("link silent"), "{log}");
    assert!(!log.contains("link lost"), "{log}");
    assert_eq!(log.matches("link up").count(), 1);
    assert_eq!(far.standing(), Standing::Connected(far.followed()));
    assert!(gateway.world().calls("session.active_list").len() > polled);
    assert_eq!(shown(&far), 1);
    far.answer(&id, &pick(&before, "green"));
    assert_eq!(far.delivery(&id)["state"], "confirmed");
}

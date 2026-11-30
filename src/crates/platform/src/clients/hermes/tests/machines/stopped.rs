//! A stop signal runs the shutdown the app's Quit runs (ticket 90).
//!
//! At Quit the host stops its service, which lets the machines go
//! (`Machines`' `Drop`): every far machine is stopped and its `ssh`
//! master asked to exit and confirmed gone. Stopped by SIGTERM, SIGINT
//! or SIGHUP, the app used to end at once with none of that, and its
//! master ran on. The host now hears those signals
//! (`stop_signals::watch`) and asks for the same exit.
//!
//! Signals are a process's own, so the program told to stop is this test
//! program started again: it follows a far machine as the app does,
//! watches the signals, and on the first lets its machines go and ends
//! by itself. What the host adds, `AppHandle::exit`, is not run here.
use super::{fleet, here, ssh, INSTALL};
use crate::{
    ssh_link::unix::tests::lab::{entries, runs, until as within},
    stop_signals::{unix::STOP, watch},
};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

/// Given to this test program when it is started as the program that is
/// told to stop: the file it writes once it follows its far machine.
const AS_A_PROGRAM: &str = "AGENT_HUD_MACHINES_PROGRAM_TOLD_TO_STOP";
const PROGRAM: &str = "clients::hermes::tests_unix::machines::stopped::a_program_that_follows";

fn after(said: &std::path::Path) -> PathBuf {
    said.with_extension("after")
}

/// Not a test of its own. Run without its variable it does nothing.
#[test]
#[ignore = "in the lab: tests::machines::the_lab_tests_pass runs it"]
fn a_program_that_follows() {
    let Ok(said) = std::env::var(AS_A_PROGRAM) else {
        return;
    };
    let said = PathBuf::from(said);
    for signal in STOP {
        // SAFETY: this program's own signal dispositions, whatever
        // whoever started the tests had ignored.
        unsafe { libc::signal(signal, libc::SIG_DFL) };
    }
    let Some(mut fleet) = fleet(1) else { return };
    let _gateway = fleet.hosts[0].gateway("instance-1", INSTALL[0]);
    fleet.write(&[here(), ssh("a", "Mini", "m0")]);
    fleet.start();
    fleet.connected("Mini");
    // The app's own shutdown, where the signal leads: the machines go.
    let machines = Arc::new(Mutex::new(fleet.machines.take()));
    let (tell, done) = mpsc::channel();
    let stopping = machines.clone();
    watch(move || {
        drop(stopping.lock().unwrap().take());
        let _ = tell.send(());
    })
    .expect("the signals are watched");
    let masters = fleet.masters();
    assert_eq!(masters.len(), 1, "{masters:?}");
    let pid = masters[0].split_whitespace().next().unwrap();
    std::fs::write(&said, format!("{pid} {}", fleet.masters.display())).unwrap();
    done.recv_timeout(Duration::from_secs(300))
        .expect("told to stop");
    let left = format!(
        "masters: {:?}\nfolder: {:?}\n{}",
        fleet.masters(),
        entries(&fleet.masters),
        fleet.log()
    );
    std::fs::write(after(&said), left).unwrap();
}

#[test]
#[ignore = "in the lab: tests::machines::the_lab_tests_pass runs it"]
fn each_stop_signal_stops_the_machines_and_leaves_no_master() {
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        let place = tempfile::tempdir().unwrap();
        let said = place.path().join("said");
        let mut program = Command::new(std::env::current_exe().unwrap())
            .args([PROGRAM, "--exact", "--ignored"])
            .env(AS_A_PROGRAM, &said)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        assert!(
            within(Duration::from_secs(180), || said.exists()),
            "the program never followed its far machine"
        );
        let up = std::fs::read_to_string(&said).unwrap();
        let (pid, folder) = up.split_once(' ').unwrap();
        let master: u32 = pid.parse().unwrap();
        assert!(runs(master), "its master runs");
        // SAFETY: a signal to the program this test started, not yet reaped.
        unsafe { libc::kill(program.id() as libc::pid_t, signal) };
        let since = Instant::now();
        let status = program.wait().unwrap();
        // It left by itself, the master gone before it did.
        assert_eq!(status.code(), Some(0), "signal {signal}: {status:?}");
        assert!(!runs(master), "signal {signal}: the master runs on");
        let left = std::fs::read_to_string(after(&said)).unwrap();
        println!(
            "STOPPED signal {signal}: ended {status:?} after {:?}, master {master} gone; {folder}\n{left}",
            since.elapsed()
        );
        assert!(left.starts_with("masters: []\nfolder: []\n"), "{left}");
        // The log's last words are a Quit's, as the app's own log has
        // them (ticket 40): the machine, its route, the machines, the
        // channel.
        let said: Vec<&str> = left.lines().collect();
        let last: Vec<&str> = said[said.len() - 4..]
            .iter()
            .map(|line| line.split_once(' ').unwrap().1)
            .collect();
        let machine = last[0].strip_suffix(" stopped");
        assert!(machine.is_some_and(|key| key.len() == 16), "{left}");
        assert_eq!(last[1..], ["far m0 stopped", "machines off", "stopped"]);
    }
}

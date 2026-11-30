//! Signals are a process's own, so each test starts this test program
//! again as a small program that watches, and sends that one its signals.
//! They start processes, so they are marked `#[ignore]` and run by
//! `the_program_tests_pass` in a process of their own
//! (`ssh_link/unix/tests/lab.rs` says why). To run them here:
//! `cargo test -p agent-hud-platform --lib stop_signals::unix::tests:: -- --ignored --nocapture`.
use super::{watch, STOP};
use crate::ssh_link::unix::tests::lab;
use std::{
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

/// Given to this test program when it is started as the program that
/// watches: the file it writes once it does.
const AS_A_PROGRAM: &str = "AGENT_HUD_STOP_SIGNALS_PROGRAM";
/// How that program is to behave: `hang` never comes back from its stop,
/// `nohup` starts with SIGHUP ignored, `bare` watches nothing.
const MODE: &str = "AGENT_HUD_STOP_SIGNALS_MODE";
const PROGRAM: &str = "stop_signals::unix::tests::a_program_that_is_told_to_stop";

#[test]
fn the_program_tests_pass() {
    lab::in_a_process_of_their_own("stop_signals::unix::tests::");
}

fn stopped(said: &Path) -> PathBuf {
    said.with_extension("stopped")
}

/// Not a test of its own: the program the tests below start. Run without
/// its variable it does nothing.
#[test]
#[ignore = "a program: stop_signals::unix::tests::the_program_tests_pass runs it"]
fn a_program_that_is_told_to_stop() {
    let Ok(said) = std::env::var(AS_A_PROGRAM) else {
        return;
    };
    let said = PathBuf::from(said);
    let mode = std::env::var(MODE).unwrap_or_default();
    // Whatever whoever started the tests had ignored (a shell ignores
    // SIGINT for what it starts in the background).
    for signal in STOP {
        let nohup = mode == "nohup" && signal == libc::SIGHUP;
        let to = if nohup { libc::SIG_IGN } else { libc::SIG_DFL };
        // SAFETY: this program's own signal dispositions.
        unsafe { libc::signal(signal, to) };
    }
    let (tell, done) = mpsc::channel();
    let (marker, hang) = (stopped(&said), mode == "hang");
    if mode == "bare" {
        std::fs::write(&said, "ready").unwrap();
        std::thread::sleep(Duration::from_secs(120));
        return;
    }
    watch(move || {
        std::fs::write(&marker, "stopped").unwrap();
        if hang {
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        let _ = tell.send(());
    })
    .expect("the signals are watched");
    let again = watch(|| {}).is_err();
    std::fs::write(&said, format!("ready again_refused={again}")).unwrap();
    // The stop ran: the program ends by itself, as the app does.
    done.recv_timeout(Duration::from_secs(120))
        .expect("told to stop");
}

struct Program {
    child: Child,
    said: PathBuf,
    _place: tempfile::TempDir,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn program(mode: &str) -> Program {
    let place = tempfile::tempdir().unwrap();
    let said = place.path().join("said");
    let child = Command::new(std::env::current_exe().unwrap())
        .args([PROGRAM, "--exact", "--ignored"])
        .env(AS_A_PROGRAM, &said)
        .env(MODE, mode)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    assert!(
        lab::until(Duration::from_secs(60), || said.exists()),
        "the program never watched"
    );
    Program {
        child,
        said,
        _place: place,
    }
}

impl Program {
    fn tell(&self, signal: libc::c_int) {
        // SAFETY: a signal to the program this test started, not yet reaped.
        unsafe { libc::kill(self.child.id() as libc::pid_t, signal) };
    }

    fn stops(&self) -> Option<String> {
        std::fs::read_to_string(stopped(&self.said)).ok()
    }

    fn ended(&mut self) -> std::process::ExitStatus {
        let mut status = None;
        assert!(
            lab::until(Duration::from_secs(30), || {
                status = self.child.try_wait().unwrap();
                status.is_some()
            }),
            "the program runs on"
        );
        status.unwrap()
    }
}

#[test]
#[ignore = "starts a program: the_program_tests_pass runs it"]
fn each_stop_signal_runs_the_stop_and_the_program_ends_by_itself() {
    // Named here, and not taken from the code under test.
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        let mut program = program("");
        let ready = std::fs::read_to_string(&program.said).unwrap();
        assert_eq!(ready, "ready again_refused=true");
        assert_eq!(program.stops(), None);
        program.tell(signal);
        let status = program.ended();
        println!(
            "signal {signal}: {status:?}, stop ran {:?}",
            program.stops()
        );
        // It left by itself, having run its stop once: no signal ended it.
        assert_eq!(status.code(), Some(0), "signal {signal}: {status:?}");
        assert_eq!(program.stops().as_deref(), Some("stopped"));
    }
}

/// What the app did before: the signal ends it at once and nothing runs.
#[test]
#[ignore = "starts a program: the_program_tests_pass runs it"]
fn a_program_that_watches_nothing_is_ended_by_the_signal() {
    let mut program = program("bare");
    program.tell(libc::SIGTERM);
    let status = program.ended();
    assert_eq!(status.signal(), Some(libc::SIGTERM));
    assert_eq!(program.stops(), None);
}

#[test]
#[ignore = "starts a program: the_program_tests_pass runs it"]
fn a_second_signal_ends_a_stop_that_hangs() {
    let mut program = program("hang");
    program.tell(libc::SIGTERM);
    assert!(lab::until(Duration::from_secs(30), || program
        .stops()
        .is_some()));
    assert_eq!(program.child.try_wait().unwrap(), None, "its stop hangs");
    program.tell(libc::SIGTERM);
    let status = program.ended();
    println!("second SIGTERM: {status:?}");
    assert_eq!(status.signal(), Some(libc::SIGTERM));
}

#[test]
#[ignore = "starts a program: the_program_tests_pass runs it"]
fn a_signal_ignored_at_the_start_stays_ignored() {
    let mut program = program("nohup");
    program.tell(libc::SIGHUP);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(program.child.try_wait().unwrap(), None);
    assert_eq!(program.stops(), None, "SIGHUP was ignored and stays so");
    program.tell(libc::SIGTERM);
    assert_eq!(program.ended().code(), Some(0));
    assert_eq!(program.stops().as_deref(), Some("stopped"));
}

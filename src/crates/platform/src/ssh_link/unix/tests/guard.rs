//! A master ends with the program that started it, however that program
//! went (ticket 90): killed with SIGKILL, ended at once with nothing
//! closed as a crash ends it, or with its master stopped so that it
//! cannot leave when asked. And a guard signals its
//! own master and nothing else.
//!
//! The program that dies is this test program started again, with a link
//! to the lab of the test that started it. It starts no lab and so has no
//! lab watchdog of its own (`reaper.rs`): nothing but its master's guard
//! ends what it leaves.
use super::{
    super::{guard::Guard, process},
    lab::{entries, runs, until, Lab},
    reaper,
};
use crate::ssh_link::{Folder, Link, Lost, Settings, Swept, Target};
use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// Given to this test program when it is started as the program that
/// dies: the lab's folder.
const AS_A_PROGRAM: &str = "AGENT_HUD_LINK_PROGRAM_THAT_DIES";
const PROGRAM: &str = "ssh_link::unix::tests::guard::a_program_with_a_link";
/// What the program writes once its link is up: its master and guard.
const UP: &str = "program-up";
/// Made by the test when the program is to end at once, closing nothing.
/// (A real crash is not staged: macOS would write a crash report of this
/// test program into the user's own folder each time.)
const CRASH: &str = "program-crash";

/// The lab's settings, for a program that only knows the lab's folder.
fn settings(lab: &std::path::Path) -> Settings {
    Settings {
        config: Some(lab.join("config")),
        connect_timeout: Duration::from_secs(10),
        alive_interval: super::lab::ALIVE.0,
        alive_count: super::lab::ALIVE.1,
        ..Settings::system()
    }
}

fn guard_of(link: &Link) -> u32 {
    link.state()
        .guard
        .as_ref()
        .map(Guard::pid)
        .expect("guarded")
}

/// Not a test of its own: a program with one link, as the app has, which
/// runs until it is killed, or ends at once when told. Run without its
/// variable it does nothing.
#[test]
#[ignore = "in the lab: tests::the_lab_tests_pass runs it"]
fn a_program_with_a_link() {
    let Ok(lab) = std::env::var(AS_A_PROGRAM) else {
        return;
    };
    let lab = PathBuf::from(lab);
    let folder = Folder::open(&lab.join("c s")).expect("the lab's control folder");
    let target = Target::new("lab", None, None, None).unwrap();
    let link = Link::open(&folder, &target, &settings(&lab)).expect("a link");
    let up = format!("{} {}", link.master_pid().unwrap(), guard_of(&link));
    std::fs::write(lab.join(UP), up).unwrap();
    loop {
        if lab.join(CRASH).exists() {
            // SAFETY: this program ends itself; nothing of it runs again.
            unsafe { libc::_exit(70) };
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Program {
    child: Child,
    master: u32,
    guard: u32,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn program(lab: &Lab) -> Program {
    let child = Command::new(std::env::current_exe().unwrap())
        .args([PROGRAM, "--exact", "--ignored"])
        .env(AS_A_PROGRAM, lab.at(""))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    reaper::spawned(child.id());
    let mut program = Program {
        child,
        master: 0,
        guard: 0,
    };
    let mut up = String::new();
    assert!(
        until(Duration::from_secs(60), || {
            up = std::fs::read_to_string(lab.at(UP)).unwrap_or_default();
            up.split(' ').count() == 2
        }),
        "the program's link never came up"
    );
    let mut pids = up.split(' ').map(|pid| pid.parse().unwrap());
    (program.master, program.guard) = (pids.next().unwrap(), pids.next().unwrap());
    // To this test program's watchdog by name: the program can be gone
    // before the watchdog's next look would find what it started, and a
    // guard that failed would then leave its master for good.
    reaper::spawned(program.master);
    reaper::spawned(program.guard);
    program
}

/// The program is gone; its master and the guard must follow within
/// `bound`, with nothing of this test's doing.
fn follows(lab: &Lab, folder: &Folder, program: &Program, since: Instant, bound: Duration) {
    let gone = until(bound, || {
        !runs(program.master) && lab.link_processes(folder).is_empty()
    });
    let took = since.elapsed();
    assert!(
        gone,
        "the master outlived its program by {took:?}: {:?}",
        lab.link_processes(folder)
    );
    assert!(until(Duration::from_secs(3), || !runs(program.guard)));
    println!(
        "GUARD master gone {took:?} after its program; left in the folder: {:?}",
        entries(folder.path())
    );
    // What it left is the next launch's to sweep: no master runs, so
    // nothing is closed, and the folder is empty after it.
    let swept = folder.sweep(&lab.settings());
    println!("GUARD swept after: {swept:?}");
    assert_eq!((swept.closed, swept.left), (0, 0), "{swept:?}");
    assert_eq!(entries(folder.path()), Vec::<String>::new());
}

fn up(lab: &Lab, folder: &Folder) -> Program {
    let program = program(lab);
    assert!(runs(program.master) && runs(program.guard));
    let masters = lab.link_processes(folder);
    assert_eq!(masters.len(), 1, "{masters:?}");
    assert!(masters[0].contains("ControlMaster=yes"));
    program
}

#[test]
#[ignore = "in the lab: tests::the_lab_tests_pass runs it"]
fn a_master_whose_program_is_killed_ends_by_itself() {
    let Some(lab) = Lab::start() else { return };
    let folder = lab.folder();
    let mut program = up(&lab, &folder);
    program.child.kill().unwrap();
    let since = Instant::now();
    program.child.wait().unwrap();
    follows(&lab, &folder, &program, since, Duration::from_secs(5));
}

#[test]
#[ignore = "in the lab: tests::the_lab_tests_pass runs it"]
fn a_master_whose_program_ends_with_nothing_closed_ends_by_itself() {
    let Some(lab) = Lab::start() else { return };
    let folder = lab.folder();
    let mut program = up(&lab, &folder);
    std::fs::write(lab.at(CRASH), "").unwrap();
    let status = program.child.wait().unwrap();
    let since = Instant::now();
    assert_eq!(status.code(), Some(70), "{status:?}");
    follows(&lab, &folder, &program, since, Duration::from_secs(5));
}

/// A master that cannot leave when asked: it is stopped, so SIGTERM
/// waits. The guard's SIGKILL ends it.
#[test]
#[ignore = "in the lab: tests::the_lab_tests_pass runs it"]
fn a_stopped_master_whose_program_is_killed_is_ended_all_the_same() {
    let Some(lab) = Lab::start() else { return };
    let folder = lab.folder();
    let mut program = up(&lab, &folder);
    // SAFETY: a signal to the master of the program this test started.
    unsafe { libc::kill(program.master as libc::pid_t, libc::SIGSTOP) };
    program.child.kill().unwrap();
    let since = Instant::now();
    program.child.wait().unwrap();
    follows(&lab, &folder, &program, since, Duration::from_secs(10));
    assert!(
        since.elapsed() >= Duration::from_secs(2),
        "SIGTERM came first"
    );
}

/// While its program lives a guard does nothing, and `close` ends it
/// after the master. It is never taken for a master: its arguments do
/// not name the control path.
#[test]
#[ignore = "in the lab: tests::the_lab_tests_pass runs it"]
fn closing_a_link_ends_its_guard_and_a_guard_is_no_master() {
    let Some(lab) = Lab::start() else { return };
    let folder = lab.folder();
    let link = Link::open(&folder, &lab.target(), &lab.settings()).expect("a link");
    let (master, guard) = (link.master_pid().unwrap(), guard_of(&link));
    std::thread::sleep(Duration::from_secs(1));
    assert!(runs(master) && runs(guard));
    assert_eq!(link.alive(), Ok(()));
    let named = process::naming(&folder.control_start()).unwrap();
    assert_eq!(named.len(), 1, "{named:?}");
    assert_eq!(named[0].0, master);
    let closed = link.close();
    assert!(closed.gone, "{closed:?}");
    // Reaped by `close` itself: nothing of it is left to wait for.
    assert!(!runs(guard) && !runs(master));
    assert_eq!(entries(folder.path()), Vec::<String>::new());
}

/// At the end of its input a guard ends its own master: not the master
/// of another link, and not a process that only has the pid it was
/// given.
#[test]
#[ignore = "in the lab: tests::the_lab_tests_pass runs it"]
fn a_guard_ends_its_own_master_and_nothing_else() {
    let Some(lab) = Lab::start() else { return };
    let folder = lab.folder();
    let one = Link::open(&folder, &lab.target(), &lab.settings()).expect("a link");
    let other = Link::open(&folder, &lab.target(), &lab.settings()).expect("another");
    // A stranger: some program that was given a pid a master once had.
    let mut stranger = Command::new("/bin/sleep").arg("300").spawn().unwrap();
    reaper::spawned(stranger.id());
    let control = folder.control("00000000");
    let ended = Guard::start(stranger.id(), &control).unwrap().left();
    assert_eq!(ended.and_then(|status| status.code()), Some(0));
    assert_eq!(stranger.try_wait().unwrap(), None, "the stranger runs on");
    // Nor the other link's master, by a pid that is not its own's.
    let mistaken = Guard::start(other.master_pid().unwrap(), &control).unwrap();
    assert_eq!(mistaken.left().and_then(|status| status.code()), Some(0));
    assert_eq!(other.alive(), Ok(()));

    let guard = one.state().guard.take().expect("guarded");
    let since = Instant::now();
    assert_eq!(guard.left().and_then(|status| status.code()), Some(0));
    println!("GUARD its own master ended in {:?}", since.elapsed());
    assert_eq!(one.running(), Err(Lost::Ended));
    assert_eq!(other.alive(), Ok(()));
    assert_eq!(stranger.try_wait().unwrap(), None);
    let _ = stranger.kill();
    let _ = stranger.wait();
    assert!(one.close().gone && other.close().gone);
    assert_eq!(
        folder.sweep(&lab.settings()),
        Swept {
            closed: 0,
            removed: 0,
            left: 0
        }
    );
}

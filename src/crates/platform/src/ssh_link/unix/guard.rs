//! A master's guard: a small shell process that ends the master once this
//! process is gone, however it went (ticket 90).
//!
//! A master is a child of this process, and a child outlives its parent:
//! killed (SIGKILL), crashed, or stopped by a signal before anything was
//! closed, the app used to leave its master running with its forwards
//! until the next launch swept the folder, and for good with no next
//! launch.
//!
//! The guard waits on a pipe only this process holds the other end of,
//! and nothing is ever written to it. The kernel closes that end when
//! this process is gone, by whatever death, and the guard then reads the
//! end of its input. So it needs no signal, no timer and no look at who
//! its parent is, and it does nothing at all while this process lives.
//!
//! Then it ends the master as start-up cleanup does (`process::end`):
//! SIGTERM, two seconds, SIGKILL, each sent only to a process seen just
//! before to be a running `ssh` whose arguments name this link's control
//! path. A master is gone at once on SIGTERM, and one that is stopped or
//! stuck within about three seconds. A reused pid is some other program
//! and is never signalled. The master removes its own socket when it is
//! told to end; its record and log stay for the next launch's sweep,
//! since the guard removes nothing.
//!
//! The control path reaches the guard in its environment and not in its
//! arguments: start-up cleanup and the tests find masters by the control
//! path in a process's arguments, and the guard must never be taken for
//! one.
//!
//! `close` ends the master first and the guard after it, and only then
//! lets the pipe go, so a guard never acts on a link that was closed.
use std::{
    io,
    process::{Child, Command, Stdio},
};

const SHELL: &str = "/bin/sh";
/// The guard's name for the control path, in its environment.
const CONTROL: &str = "AGENT_HUD_LINK_CONTROL";
/// How long the guard waits after each signal, in tenths of a second.
const WAIT_TENTHS: u32 = 20;

/// `$1` is the master's pid. The signals a terminal or a session sends to
/// the whole process group pass the guard by: it ends on the end of its
/// input and on nothing else.
const SCRIPT: &str = r#"trap '' HUP INT TERM PIPE
PATH=/usr/bin:/bin
while IFS= read -r _; do :; done
ours() {
  case "$(ps -ww -o args= -p "$1" 2>/dev/null)" in
    *"ControlPath=$AGENT_HUD_LINK_CONTROL"*) return 0 ;;
  esac
  return 1
}
for signal in TERM KILL; do
  ours "$1" || exit 0
  kill -s "$signal" "$1" 2>/dev/null
  n=0
  while [ "$n" -lt "$2" ] && ours "$1"; do
    sleep 0.1
    n=$((n + 1))
  done
done
"#;

/// A running guard. Dropped, it is killed and reaped before its pipe is
/// let go, so it never reads the end of its input while this process
/// lives.
pub(super) struct Guard(Child);

impl Guard {
    /// Starts the guard of the master `pid` whose control path is
    /// `control`, as the folder spells it.
    pub(super) fn start(pid: u32, control: &str) -> io::Result<Self> {
        let guard = Command::new(SHELL)
            .args(["-c", SCRIPT, "agent-hud-link-guard"])
            .arg(pid.to_string())
            .arg(WAIT_TENTHS.to_string())
            .env(CONTROL, control)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        #[cfg(test)]
        super::tests::reaper::spawned(guard.id());
        Ok(Self(guard))
    }

    #[cfg(test)]
    pub(super) fn pid(&self) -> u32 {
        self.0.id()
    }

    /// Lets the pipe go while the guard runs, as the end of this process
    /// does, and waits for the guard to have done its work.
    #[cfg(test)]
    pub(super) fn left(mut self) -> Option<std::process::ExitStatus> {
        drop(self.0.stdin.take());
        self.0.wait().ok()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        // It ignores SIGTERM; this is the one signal that ends it. The
        // pipe closes after it, when the child is dropped.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

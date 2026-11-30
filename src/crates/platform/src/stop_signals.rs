//! The signals that ask a program to stop, heard and handed on, so the
//! app can leave as its own Quit does (ticket 90).
//!
//! Left to themselves, SIGTERM, SIGINT and SIGHUP end a process at once:
//! nothing of the app's is closed, and an `ssh` master it started runs
//! on. [`watch`] takes them and calls the given `stop` once, on a thread
//! of its own, for the first that comes. The app's `stop` asks for the
//! same exit as the tray's Quit.
//!
//! A second signal of the same kind ends the process at once, as it did
//! before: a shutdown that hangs can still be stopped. A signal that was
//! ignored when the app started stays ignored (`nohup`).
//!
//! SIGKILL and a crash cannot be heard. What must not outlive the app
//! then is ended from outside it (`ssh_link/unix/guard.rs`).
#[cfg(unix)]
pub(crate) mod unix;
#[cfg(unix)]
use unix as host;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as host;

pub use host::watch;

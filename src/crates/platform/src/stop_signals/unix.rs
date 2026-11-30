//! macOS and Linux: a handler that writes the signal's number to a pipe,
//! which is all a handler may safely do, and a thread that reads it.
use std::{
    fs::File,
    io::Read,
    os::fd::{FromRawFd, RawFd},
    sync::atomic::{AtomicBool, AtomicI32, Ordering},
    thread,
};

/// The signals that ask a program to stop.
pub(crate) const STOP: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// The pipe's writing end, for the handler.
static TOLD: AtomicI32 = AtomicI32::new(-1);
static WATCHED: AtomicBool = AtomicBool::new(false);

/// Runs on whichever thread the signal reaches, between any two of its
/// instructions: it only writes one byte, and leaves `errno` as it was.
extern "C" fn told(signal: libc::c_int) {
    let saved = errno::errno();
    let byte = signal as u8;
    // SAFETY: `write` may be called from a signal handler; the pipe does
    // not block, and a full one already holds a signal to be read.
    unsafe {
        libc::write(
            TOLD.load(Ordering::Relaxed),
            std::ptr::from_ref(&byte).cast(),
            1,
        )
    };
    errno::set_errno(saved);
}

fn cloexec_nonblocking(descriptor: RawFd, nonblocking: bool) -> bool {
    // SAFETY: a descriptor made just now; only its flags change.
    unsafe {
        let flags = libc::fcntl(descriptor, libc::F_GETFL);
        libc::fcntl(descriptor, libc::F_SETFD, libc::FD_CLOEXEC) == 0
            && (!nonblocking
                || libc::fcntl(descriptor, libc::F_SETFL, flags | libc::O_NONBLOCK) == 0)
    }
}

/// Calls `stop` once, on a thread of its own, when the first SIGTERM,
/// SIGINT or SIGHUP comes. Once in a process.
pub fn watch(stop: impl FnOnce() + Send + 'static) -> Result<(), String> {
    if WATCHED.swap(true, Ordering::AcqRel) {
        return Err("stop signals are already watched".into());
    }
    let mut ends = [0 as RawFd; 2];
    // SAFETY: `ends` holds two descriptors, which `pipe` fills.
    if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0
        || !cloexec_nonblocking(ends[0], false)
        || !cloexec_nonblocking(ends[1], true)
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: the reading end, made above and owned only here.
    let mut heard = unsafe { File::from_raw_fd(ends[0]) };
    TOLD.store(ends[1], Ordering::Release);
    thread::Builder::new()
        .name("stop signals".into())
        .spawn(move || {
            let mut signal = [0u8; 1];
            loop {
                match heard.read(&mut signal) {
                    Ok(1) => break,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    // The writing end is never closed: nothing to hear.
                    _ => return,
                }
            }
            stop();
        })
        .map_err(|error| error.to_string())?;
    for signal in STOP {
        // SAFETY: plain structs for `sigaction`; the handler above does
        // only what a handler may.
        unsafe {
            let mut now: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, std::ptr::null(), &mut now) != 0
                || now.sa_sigaction == libc::SIG_IGN
            {
                continue;
            }
            let mut ours: libc::sigaction = std::mem::zeroed();
            ours.sa_sigaction = told as extern "C" fn(libc::c_int) as libc::sighandler_t;
            // The next one of its kind ends the process, as it would have.
            ours.sa_flags = libc::SA_RESTART | libc::SA_RESETHAND;
            libc::sigemptyset(&mut ours.sa_mask);
            libc::sigaction(signal, &ours, std::ptr::null_mut());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

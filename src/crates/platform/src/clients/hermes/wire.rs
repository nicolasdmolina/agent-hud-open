//! The TCP stream under one WebSocket, shared with whoever may have to
//! cut it. Cutting is how an answer on its way is stopped from another
//! thread: the stream is shut down, so a write that waits on the gateway
//! ends at once, and from then on nothing more is written through it,
//! neither by a later call nor by the WebSocket flushing what an earlier
//! write left unsent. What the kernel already took of a frame that was
//! cut still reaches the gateway, followed by the end of the stream: a
//! piece of a frame, which is no frame. The stream is not reset: measured
//! on macOS, a gateway that had stopped reading now and then never learnt
//! of a reset at all and kept the dead socket, while it always sees the
//! stream end.
use super::route::pulse::Pulse;
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::{Duration, Instant},
};

pub(super) struct Line {
    tcp: TcpStream,
    cut: AtomicBool,
    /// The pulse of the link the stream runs over, where it runs over
    /// one: told of every write, and of everything read (`pulse.rs`).
    pulse: Option<Arc<Pulse>>,
    /// When the frame being written has to be out: a gateway that reads a
    /// little now and then cannot keep one write going past it.
    out_by: Mutex<Option<Instant>>,
    /// When the bounded frame's first write began, after it was made: a
    /// test measures the write from here (ticket 48).
    #[cfg(test)]
    first_write: Mutex<Option<Instant>>,
    /// When the last bound was set: a send's budget counts from here.
    #[cfg(test)]
    bounded: Mutex<Option<Instant>>,
    /// Each frame whose send failed: when its bound was set, when its
    /// first write began, and when the send gave up. A test reads them
    /// after the socket's close has written a frame of its own (ticket 49).
    #[cfg(test)]
    failed: Mutex<Vec<Failed>>,
}

/// One failed send, for tests: when its bound was set, when its first
/// write began, and when it gave up.
#[cfg(test)]
pub(super) type Failed = (Option<Instant>, Option<Instant>, Instant);

impl Line {
    pub(super) fn new(tcp: TcpStream, pulse: Option<Arc<Pulse>>) -> Arc<Self> {
        Arc::new(Self {
            tcp,
            cut: AtomicBool::new(false),
            pulse,
            out_by: Mutex::new(None),
            #[cfg(test)]
            first_write: Mutex::new(None),
            #[cfg(test)]
            bounded: Mutex::new(None),
            #[cfg(test)]
            failed: Mutex::new(Vec::new()),
        })
    }

    /// Cuts the stream, from any thread. Nothing is written after this.
    pub(super) fn cut(&self) {
        if self.cut.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.tcp.shutdown(Shutdown::Both);
    }

    pub(super) fn is_cut(&self) -> bool {
        self.cut.load(Ordering::Acquire)
    }

    /// Bounds the writes that follow: all of them together end by `time`
    /// from now. None lifts the bound.
    pub(super) fn out_within(&self, time: Option<Duration>) {
        let by = time.map(|time| Instant::now() + time);
        *self.out_by.lock().unwrap_or_else(PoisonError::into_inner) = by;
        #[cfg(test)]
        if by.is_some() {
            *self
                .first_write
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            *self.bounded.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        }
    }

    /// A frame's send failed: noted with when its bound was set and when
    /// its first write began.
    #[cfg(test)]
    pub(super) fn send_failed(&self) {
        let first = self.first_written();
        let bounded = *self.bounded.lock().unwrap_or_else(PoisonError::into_inner);
        let mut failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        failed.push((bounded, first, Instant::now()));
    }

    /// Every failed send so far, in order.
    #[cfg(test)]
    pub(super) fn failed_sends(&self) -> Vec<Failed> {
        self.failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// When the first write under the last bound began.
    #[cfg(test)]
    pub(super) fn first_written(&self) -> Option<Instant> {
        *self
            .first_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn wait_to_read(&self, time: Duration) {
        let _ = self.tcp.set_read_timeout(Some(time));
    }

    /// How long the next write may wait, or the error that ends it.
    fn may_write(&self) -> io::Result<Option<Duration>> {
        if self.is_cut() {
            return Err(ErrorKind::ConnectionAborted.into());
        }
        let by = *self.out_by.lock().unwrap_or_else(PoisonError::into_inner);
        match by.map(|by| by.saturating_duration_since(Instant::now())) {
            Some(left) if left.is_zero() => Err(ErrorKind::TimedOut.into()),
            left => Ok(left),
        }
    }
}

/// The stream as the WebSocket reads and writes it.
pub(super) struct Wire(pub(super) Arc<Line>);

impl Read for Wire {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let read = (&self.0.tcp).read(bytes)?;
        // The end of the stream is this machine's own `ssh` closing it.
        if let Some(pulse) = self.0.pulse.as_ref().filter(|_| read > 0) {
            pulse.heard();
        }
        Ok(read)
    }
}

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        #[cfg(test)]
        self.0
            .first_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(Instant::now);
        if let Some(left) = self.0.may_write()? {
            let _ = self.0.tcp.set_write_timeout(Some(left));
        }
        let written = (&self.0.tcp).write(bytes)?;
        if let Some(pulse) = &self.0.pulse {
            pulse.asked();
        }
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.may_write()?;
        (&self.0.tcp).flush()
    }
}

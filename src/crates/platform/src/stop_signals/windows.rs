//! Windows sends no such signals. The end of the session is heard by the
//! host's hidden window (`host/src/shell/windows/session.rs`), which asks
//! for the same exit. Nothing to do here.

pub fn watch(_stop: impl FnOnce() + Send + 'static) -> Result<(), String> {
    Ok(())
}

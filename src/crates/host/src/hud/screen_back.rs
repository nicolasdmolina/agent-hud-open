//! The screen came back: it was unlocked, or its display woke while
//! unlocked (Agent HUD Fork, ticket 86). Each HUD page then opens again the
//! requests still waiting at its dock's head, as cards, with no new sound
//! (the sound is Core's, once for each request). A page the host reloaded
//! after a loss (recovery.rs) asks once whether it was reloaded and does the
//! same: what waited while the island was gone opens again.
use std::sync::PoisonError;
use tauri::{Emitter, State};

use super::{owner_for_window, HudWindows};

/// What every HUD page hears when the screen comes back.
pub(super) const SCREEN_BACK_EVENT: &str = "hud:screen-back";

/// Tells every HUD page that its screen came back. A host without a lock or
/// display wake notification never calls it.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub(crate) fn screen_back(app: &tauri::AppHandle) {
    eprintln!("Agent HUD screen came back; waiting requests open again");
    if let Err(error) = app.emit(SCREEN_BACK_EVENT, ()) {
        eprintln!("Agent HUD screen back event: {error}");
    }
}

/// Whether the host reloaded the asking HUD page since it last asked.
#[tauri::command]
pub fn hud_page_reloaded(
    window: tauri::WebviewWindow,
    windows: State<'_, HudWindows>,
) -> Result<bool, String> {
    let owner = owner_for_window(&windows.0, &window)?;
    let mut state = owner.state.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(state.page.take_reloaded())
}

/// A debug build's lab trigger: while `AGENTHUD_LAB_SCREEN_BACK` names a
/// file, that file appearing counts as the screen coming back, and is
/// removed. Locking a screen or sleeping a display to test the island would
/// lock the person's own session.
#[cfg(debug_assertions)]
pub(crate) fn watch_lab_trigger(app: &tauri::AppHandle) {
    let Some(path) = std::env::var_os("AGENTHUD_LAB_SCREEN_BACK") else {
        return;
    };
    let app = app.clone();
    let _ = std::thread::Builder::new()
        .name("agenthud-lab-screen-back".into())
        .spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if std::fs::remove_file(&path).is_ok() {
                screen_back(&app);
            }
        });
}

#[cfg(not(debug_assertions))]
pub(crate) fn watch_lab_trigger(_app: &tauri::AppHandle) {}

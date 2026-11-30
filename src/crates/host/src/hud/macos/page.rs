//! Follows a HUD page by asking it a question every few seconds (Agent HUD
//! Fork, ticket 83). WebKit tells an app when a page's process ends, and Tauri
//! loads the page again then; nothing tells it of a page whose process lives
//! and waits for ever. That happens when macOS suspends the app's WebKit
//! graphics process: the page's next canvas read waits on it, the HUD draws
//! nothing and holds no control, and it stays so after the graphics process is
//! back. Only a new page process ends it.
//!
//! A page that reads no canvas then keeps answering and holds its scene, and
//! still draws nothing (ticket 88): its script runs in the page's process,
//! its picture is painted in the graphics process. After 15 s without it
//! WebKit gives the graphics process up and starts no other, as the page's
//! connection to the suspended one never closes; frames go on, with nothing
//! in them. The one lasting sign is that the page's view names no graphics
//! process any more, so that is asked with each question.
use super::super::recovery::PageEvent;
use objc2::{msg_send, runtime::NSObjectProtocol, sel};
use objc2_web_kit::WKWebView;
use std::{
    sync::{mpsc, Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};
use tauri::Manager;

type OnEvent = Arc<dyn Fn(PageEvent) + Send + Sync>;

/// How often the page is asked.
const EVERY: Duration = Duration::from_secs(5);
/// A page with no answer for this long has stopped answering.
const ANSWER_LIMIT: Duration = Duration::from_secs(15);
/// 2 with a HUD scene in the page, 1 without.
const QUESTION: &str = "document.querySelector('.hud-scene') ? 2 : 1";

/// When the page last answered.
struct Answers {
    last: Instant,
}

impl Answers {
    /// Whether the page has gone without an answer for too long.
    fn silent(&self, now: Instant) -> bool {
        now.duration_since(self.last) >= ANSWER_LIMIT
    }
}

/// What the page's answer says: whether it holds a scene, or None for
/// anything that is not an answer (a page with no process answers "").
fn answer(text: &str) -> Option<bool> {
    match text.trim() {
        "2" => Some(true),
        "1" => Some(false),
        _ => None,
    }
}

pub(in crate::hud) fn watch_page(
    window: &tauri::WebviewWindow,
    on_event: OnEvent,
) -> Result<(), String> {
    let window = window.clone();
    thread::Builder::new()
        .name("agenthud-hud-page".into())
        .spawn(move || follow(&window, &on_event))
        .map(|_| ())
        .map_err(|error| format!("Could not start the HUD page watcher: {error}"))
}

fn follow(window: &tauri::WebviewWindow, on_event: &OnEvent) {
    let answers = Arc::new(Mutex::new(Answers {
        last: Instant::now(),
    }));
    loop {
        thread::sleep(EVERY);
        // The window of a disconnected screen is destroyed.
        if window
            .app_handle()
            .get_webview_window(window.label())
            .is_none()
        {
            return;
        }
        if answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .silent(Instant::now())
        {
            on_event(PageEvent::Silent);
        }
        let tell = Arc::clone(on_event);
        let _ = window.with_webview(move |platform| {
            if let Some(graphics) = processes(&platform).and_then(|found| found.1) {
                tell(PageEvent::Graphics(graphics > 0));
            }
        });
        let heard = Arc::clone(&answers);
        let tell = Arc::clone(on_event);
        let asked = window.eval_with_callback(QUESTION, move |text| {
            let Some(drawn) = answer(&text) else {
                return;
            };
            heard.lock().unwrap_or_else(PoisonError::into_inner).last = Instant::now();
            tell(PageEvent::Loaded(true));
            tell(PageEvent::Drawing(drawn));
        });
        if let Err(error) = asked {
            eprintln!("Agent HUD page question: {error}");
        }
    }
}

/// The page's process and its graphics process, as the page's view names
/// them now: 0 for one it has none of, None where this WebKit cannot say.
/// Only on the main thread, which `with_webview` runs on.
fn processes(platform: &tauri::webview::PlatformWebview) -> Option<(Option<i32>, Option<i32>)> {
    let pointer = platform.inner().cast::<WKWebView>();
    if pointer.is_null() {
        return None;
    }
    let view = unsafe { &*pointer };
    let page = view
        .respondsToSelector(sel!(_webProcessIdentifier))
        .then(|| unsafe { msg_send![view, _webProcessIdentifier] });
    let graphics = view
        .respondsToSelector(sel!(_gpuProcessIdentifier))
        .then(|| unsafe { msg_send![view, _gpuProcessIdentifier] });
    Some((page, graphics))
}

unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}
const SIGKILL: i32 = 9;

/// Loads a lost page again by ending its process, and the graphics process
/// it waited on: WebKit starts a new graphics process, Tauri reloads a
/// WKWebView whose process ended, and a page that waits for ever takes no
/// reload. Only WebKit's own, undocumented `_webProcessIdentifier` and
/// `_gpuProcessIdentifier` name them, so they are looked up as the app runs;
/// without the first the page is asked to reload.
pub(in crate::hud) fn reload_page(window: &tauri::WebviewWindow) -> Result<(), String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    window
        .with_webview(move |platform| {
            let _ = sender.send(processes(&platform).unwrap_or_default());
        })
        .map_err(|error| error.to_string())?;
    let (page, graphics) = receiver
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_default();
    let (page, graphics) = (page.unwrap_or(0), graphics.unwrap_or(0));
    if graphics > 0 {
        // A suspended process still takes this signal.
        unsafe { kill(graphics, SIGKILL) };
    }
    if page <= 0 {
        return window.reload().map_err(|error| error.to_string());
    }
    if unsafe { kill(page, SIGKILL) } == 0 {
        Ok(())
    } else {
        Err(format!("could not end the page's process {page}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_silent_only_after_the_answer_limit() {
        let start = Instant::now();
        let mut answers = Answers { last: start };
        assert!(!answers.silent(start + ANSWER_LIMIT - Duration::from_millis(1)));
        assert!(answers.silent(start + ANSWER_LIMIT));
        // An answer starts the wait over.
        answers.last = start + ANSWER_LIMIT;
        assert!(!answers.silent(start + ANSWER_LIMIT + EVERY));
    }

    #[test]
    fn only_the_questions_own_answers_count() {
        assert_eq!(answer("2"), Some(true));
        assert_eq!(answer("1"), Some(false));
        // A page with no process, or an error, is no answer.
        for text in ["", "null", "undefined", "{}"] {
            assert_eq!(answer(text), None);
        }
    }
}

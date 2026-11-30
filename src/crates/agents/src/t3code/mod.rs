//! T3 Code, an app that runs Claude Code and Codex sessions in threads of
//! its own (ticket 94). It is no client of its own: its sessions are
//! Claude Code's and Codex's, read from their logs. What it adds is the
//! way back: such a session opens in T3 Code at its thread.
//!
//! A session is T3 Code's when its log says so: Claude Code writes the
//! entrypoint `t3-code`, and Codex's rollout names the originator `T3 Code`.
//! T3 Code's own database maps each session id (its `nativeThreadRef`) to
//! the thread, read at the click (`thread`).
use crate::sqlite::{rows, DatabaseFailure};
use crate::{Location, PerOs, Support};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

/// T3 Code's bundle, which brings it forward where no thread is found.
pub const BUNDLE: &str = "com.t3tools.t3code";

/// The kind of a T3 Code session's way back.
pub const KIND: &str = "t3code-session";

/// T3 Code's link scheme, which it registers with the system. Its thread
/// link is `t3code://threads/<environment>/<thread>`.
pub static LINK: PerOs<&str> = PerOs {
    macos: Support::Verified("t3code://"),
    windows: Support::Unsupported("T3 Code's thread link is not verified on Windows"),
    linux: Support::Unsupported("T3 Code's thread link is not verified on Linux"),
};

/// T3 Code's state folder: `T3CODE_HOME`, else `~/.t3`, each holding
/// `userdata` (its `environment-id` and `statev2.sqlite`).
pub const STATE: Location = Location::home(&["T3CODE_HOME"], &[".t3"], "userdata");

/// What the way back of a T3 Code session is called, in the app's language.
pub fn label() -> String {
    crate::l10n::tr("Open in T3 Code")
}

/// T3 Code's name for the client that runs a session of `source`, as it
/// writes it in that client's database rows.
fn driver(source: &str) -> Option<&'static str> {
    match source {
        "claude" => Some("claudeAgent"),
        "codex" => Some("codex"),
        _ => None,
    }
}

/// Whether T3 Code ran a session of `source` whose log names `client`
/// (Claude Code's entrypoint, Codex's originator as the log names it).
pub fn runs(source: &str, client: Option<&str>) -> bool {
    matches!(
        (source, client),
        ("claude", Some("t3-code")) | ("codex", Some("T3 Code"))
    )
}

/// The way back of a session T3 Code ran, by the session's own id.
pub fn target(source: &str, id: &str) -> Option<Value> {
    (driver(source).is_some() && crate::claude::transcript::uuid(id))
        .then(|| json!({"kind":KIND,"source":source,"id":id}))
}

/// The thread a T3 Code target names, from T3 Code's state folder: its
/// environment and thread ids. None where the folder, its database or the
/// session's row is not there, the thread was deleted, or a writer held the
/// database past a short wait.
pub fn thread(state: &Path, target: &Value) -> Option<(String, String)> {
    if target["kind"] != KIND {
        return None;
    }
    let driver = driver(target["source"].as_str()?)?;
    let id = target["id"]
        .as_str()
        .filter(|id| crate::claude::transcript::uuid(id))?;
    let environment = std::fs::read_to_string(state.join("environment-id")).ok()?;
    let environment = environment.trim();
    if !crate::claude::transcript::uuid(environment) {
        return None;
    }
    let thread = thread_id(&state.join("statev2.sqlite"), driver, id).ok()??;
    Some((environment.to_owned(), thread))
}

/// The thread whose provider thread ran session `id` under `driver`: the
/// one it is the active provider thread of first, then the latest.
fn thread_id(database: &Path, driver: &str, id: &str) -> Result<Option<String>, DatabaseFailure> {
    const SQL: &str = "SELECT p.thread_id FROM orchestration_v2_projection_provider_threads p \
        JOIN orchestration_v2_projection_threads t ON t.thread_id = p.thread_id \
        WHERE t.deleted_at IS NULL \
        AND json_extract(p.payload_json, '$.nativeThreadRef.driver') = ?1 \
        AND json_extract(p.payload_json, '$.nativeThreadRef.nativeId') = ?2 \
        ORDER BY (t.active_provider_thread_id = p.provider_thread_id) DESC, p.updated_at DESC \
        LIMIT 1";
    let found = rows(database, SQL, &[driver, id], Duration::from_millis(250))?;
    Ok(found
        .into_iter()
        .next()
        .and_then(|row| row.into_iter().next())
        .and_then(|value| value.as_str().map(str::to_owned))
        .filter(|thread| !thread.is_empty() && thread.len() <= 1024))
}

/// T3 Code's link to a thread. Its router reads each path part as one
/// encoded segment, so every byte but the unreserved ones is escaped (a
/// delegated thread's id holds `:` and `%`).
pub fn thread_link(environment: &str, thread: &str) -> String {
    format!(
        "t3code://threads/{}/{}",
        segment(environment),
        segment(thread)
    )
}

fn segment(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests;

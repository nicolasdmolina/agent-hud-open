use super::*;
use rusqlite::Connection;

const SESSION: &str = "b0ebc6d4-b047-47cc-a021-7e8770bb8abd";
const ENVIRONMENT: &str = "87fd3a38-9433-451b-b17e-4a73e9455077";

/// A T3 Code state folder with only the two tables the lookup reads, in
/// WAL mode as T3 Code keeps its own, and its environment id.
fn state(rows: &[(&str, &str, &str, &str, &str, Option<&str>)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("environment-id"),
        format!("{ENVIRONMENT}\n"),
    )
    .unwrap();
    let db = Connection::open(folder.path().join("statev2.sqlite")).unwrap();
    db.pragma_update(None, "journal_mode", "wal").unwrap();
    db.execute_batch(
        "CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT PRIMARY KEY, \
         active_provider_thread_id TEXT, deleted_at TEXT);
         CREATE TABLE orchestration_v2_projection_provider_threads (provider_thread_id TEXT \
         PRIMARY KEY, thread_id TEXT, updated_at TEXT NOT NULL, payload_json TEXT NOT NULL);",
    )
    .unwrap();
    for (provider_thread, thread, driver, native, updated, deleted) in rows {
        db.execute(
            "INSERT OR IGNORE INTO orchestration_v2_projection_threads VALUES (?1, ?2, ?3)",
            rusqlite::params![thread, provider_thread, deleted],
        )
        .unwrap();
        let payload = json!({"nativeThreadRef":{"driver":driver,"nativeId":native}}).to_string();
        db.execute(
            "INSERT INTO orchestration_v2_projection_provider_threads VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![provider_thread, thread, updated, payload],
        )
        .unwrap();
    }
    folder
}

fn claude() -> Value {
    target("claude", SESSION).unwrap()
}

#[test]
fn a_session_is_t3_codes_when_its_log_names_t3_code_as_its_client() {
    assert!(runs("claude", Some("t3-code")));
    assert!(runs("codex", Some("T3 Code")));
    for (source, client) in [
        ("claude", Some("cli")),
        ("claude", Some("claude-desktop")),
        ("claude", Some("sdk-ts")),
        ("claude", None),
        ("claude", Some("T3 Code")),
        ("codex", Some("Desktop")),
        ("codex", Some("t3-code")),
        ("codex", None),
        ("grok-cli", Some("T3 Code")),
    ] {
        assert!(!runs(source, client), "{source} {client:?}");
    }
}

#[test]
fn its_target_names_the_client_and_the_session_and_only_for_a_session_id() {
    assert_eq!(
        claude(),
        json!({"kind":"t3code-session","source":"claude","id":SESSION})
    );
    assert_eq!(target("claude", "not-a-session"), None);
    assert_eq!(target("grok-cli", SESSION), None);
}

#[test]
fn a_thread_link_escapes_every_part_of_a_delegated_threads_id() {
    assert_eq!(
        thread_link(ENVIRONMENT, "5a1d0f40-d1d8-48e9-b5e7-de707b572f95"),
        format!("t3code://threads/{ENVIRONMENT}/5a1d0f40-d1d8-48e9-b5e7-de707b572f95")
    );
    assert_eq!(
        thread_link(ENVIRONMENT, "thread:delegated-task:command%3Amcp/x y"),
        format!("t3code://threads/{ENVIRONMENT}/thread%3Adelegated-task%3Acommand%253Amcp%2Fx%20y")
    );
}

#[test]
fn the_thread_is_the_one_t3_code_ran_the_session_in() {
    let folder = state(&[
        (
            "p1",
            "thread-a",
            "claudeAgent",
            SESSION,
            "2026-11-29T01:00:00Z",
            None,
        ),
        (
            "p2",
            "thread-b",
            "codex",
            SESSION,
            "2026-11-29T02:00:00Z",
            None,
        ),
    ]);
    assert_eq!(
        thread(folder.path(), &claude()),
        Some((ENVIRONMENT.into(), "thread-a".into()))
    );
    assert_eq!(
        thread(folder.path(), &target("codex", SESSION).unwrap()),
        Some((ENVIRONMENT.into(), "thread-b".into()))
    );
}

#[test]
fn a_thread_the_session_is_the_active_run_of_wins_then_the_latest() {
    // p1 is thread-a's active provider thread; p2, newer, is another thread
    // the session was forked into, whose own active run is p3.
    let folder = state(&[
        (
            "p1",
            "thread-a",
            "claudeAgent",
            SESSION,
            "2026-11-29T01:00:00Z",
            None,
        ),
        (
            "p3",
            "thread-b",
            "claudeAgent",
            "other",
            "2026-11-29T03:00:00Z",
            None,
        ),
        (
            "p2",
            "thread-b",
            "claudeAgent",
            SESSION,
            "2026-11-29T02:00:00Z",
            None,
        ),
    ]);
    assert_eq!(thread(folder.path(), &claude()).unwrap().1, "thread-a");
    let folder = state(&[
        (
            "p1",
            "thread-a",
            "claudeAgent",
            SESSION,
            "2026-11-29T01:00:00Z",
            None,
        ),
        (
            "p0",
            "thread-a",
            "claudeAgent",
            "other",
            "2026-11-29T01:00:00Z",
            None,
        ),
        (
            "p2",
            "thread-b",
            "claudeAgent",
            SESSION,
            "2026-11-29T02:00:00Z",
            None,
        ),
        (
            "p9",
            "thread-b",
            "claudeAgent",
            "other",
            "2026-11-29T01:00:00Z",
            None,
        ),
    ]);
    // Neither is the active run of its thread: the latest is.
    let db = Connection::open(folder.path().join("statev2.sqlite")).unwrap();
    db.execute_batch(
        "UPDATE orchestration_v2_projection_threads SET active_provider_thread_id = 'none'",
    )
    .unwrap();
    assert_eq!(thread(folder.path(), &claude()).unwrap().1, "thread-b");
}

#[test]
fn no_thread_for_another_client_a_deleted_thread_or_a_missing_state() {
    let folder = state(&[
        (
            "p1",
            "thread-a",
            "codex",
            SESSION,
            "2026-11-29T01:00:00Z",
            None,
        ),
        (
            "p2",
            "thread-b",
            "claudeAgent",
            SESSION,
            "2026-11-29T02:00:00Z",
            Some("2026-11-29"),
        ),
    ]);
    assert_eq!(thread(folder.path(), &claude()), None);
    let missing = tempfile::tempdir().unwrap();
    assert_eq!(thread(&missing.path().join("userdata"), &claude()), None);
    // A database with no environment id names no link.
    let folder = state(&[(
        "p1",
        "thread-a",
        "claudeAgent",
        SESSION,
        "2026-11-29T01:00:00Z",
        None,
    )]);
    std::fs::write(folder.path().join("environment-id"), "not an id").unwrap();
    assert_eq!(thread(folder.path(), &claude()), None);
    // A target of another kind is not looked up.
    assert_eq!(
        thread(
            folder.path(),
            &json!({"kind":"codex-thread","source":"codex","id":SESSION})
        ),
        None
    );
}

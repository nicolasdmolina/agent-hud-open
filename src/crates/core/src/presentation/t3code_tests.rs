//! A session T3 Code ran returns to T3 Code (ticket 94), where the host can
//! open it; any other session keeps its way back.
use super::tests::{codex_rollout, core, origin, session_id, target, transcript};
use agent_hud_agents::HookEvent;
use serde_json::{json, Value};

fn t3(source: &str, id: &str) -> Value {
    json!({"kind":"t3code-session","source":source,"id":id})
}

fn row(core: &mut crate::AgentHudCore, id: &str) -> Value {
    core.read_projection_sources();
    let snapshot = core.request("snapshot", json!({})).unwrap();
    (snapshot["sessions"].as_array().unwrap().iter())
        .find(|session| session["id"] == id)
        .cloned()
        .expect("the session is listed")
}

#[test]
fn a_claude_code_session_t3_code_ran_opens_in_t3_code_by_name() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let mut core = core(home);
    let ran = session_id();
    transcript(home, &ran, &["t3-code"]);
    let terminal = session_id();
    transcript(home, &terminal, &["cli"]);

    // Where the host cannot open T3 Code, nothing changes: no way back.
    assert_eq!(target(&mut core, &ran), Value::Null);
    assert!(row(&mut core, &ran).get("navigationLabel").is_none());

    core.set_t3code_opens(true);
    let listed = row(&mut core, &ran);
    assert_eq!(listed["navigationTarget"], t3("claude", &ran));
    assert_eq!(listed["navigationLabel"], "Open in T3 Code");
    // The Sessions page's detail says the same.
    let detail = core.request("session_detail", json!({"id":ran})).unwrap();
    assert_eq!(detail["session"]["navigationTarget"], t3("claude", &ran));
    assert_eq!(detail["session"]["navigationLabel"], "Open in T3 Code");
    // A terminal session is as it was.
    let other = row(&mut core, &terminal);
    assert_eq!(other["navigationTarget"], Value::Null);
    assert!(other.get("navigationLabel").is_none());
}

#[test]
fn a_hook_origin_does_not_take_t3_codes_thread_away() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let mut core = core(home);
    core.set_t3code_opens(true);
    let ran = session_id();
    transcript(home, &ran, &["t3-code"]);
    let pane = json!({"kind":"iterm-session","id":"pane"});
    core.ingest_hook_events(vec![origin(&ran, "cli", pane.clone(), -30_000)]);
    assert_eq!(target(&mut core, &ran), t3("claude", &ran));
    // A terminal session's origin still decides its own way back.
    let terminal = session_id();
    transcript(home, &terminal, &["cli"]);
    core.ingest_hook_events(vec![origin(&terminal, "cli", pane.clone(), -30_000)]);
    assert_eq!(target(&mut core, &terminal), pane);
}

#[test]
fn a_codex_thread_t3_code_ran_opens_in_t3_code_not_in_codex() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let mut core = core(home);
    core.provider_roots = vec![(home.join(".codex/sessions"), "codex")];
    let ran = session_id();
    codex_rollout(home, &ran, "vscode", "T3 Code");
    let desktop = session_id();
    codex_rollout(home, &desktop, "vscode", "Codex Desktop");

    // Without T3 Code, as before: another app-server client opens in Codex.
    assert_eq!(
        target(&mut core, &ran),
        json!({"kind":"codex-thread","id":ran})
    );
    core.set_t3code_opens(true);
    let listed = row(&mut core, &ran);
    assert_eq!(listed["navigationTarget"], t3("codex", &ran));
    assert_eq!(listed["navigationLabel"], "Open in T3 Code");
    // Its hooks name no way back; T3 Code's stays.
    core.ingest_hook_events(vec![HookEvent {
        source: "codex".into(),
        ..origin(&ran, "daemon", Value::Null, -30_000)
    }]);
    assert_eq!(target(&mut core, &ran), t3("codex", &ran));
    // Codex Desktop's thread is Codex's.
    assert_eq!(
        target(&mut core, &desktop),
        json!({"kind":"codex-thread","id":desktop})
    );
}

#[test]
fn a_far_machines_session_keeps_its_own_way_back() {
    let temp = tempfile::tempdir().unwrap();
    let mut core = core(temp.path());
    core.set_t3code_opens(true);
    let presentation = core.presentation(chrono::Utc::now().timestamp_millis());
    let id = session_id();
    let mut far = json!({"source":"claude","id":id,"machine":"Mini","navigationTarget":null});
    presentation.overlay(&mut far, None, Some("t3-code"), &Default::default());
    assert_eq!(far["navigationTarget"], Value::Null);
    let mut own = json!({"source":"claude","id":id,"navigationTarget":null});
    presentation.overlay(&mut own, None, Some("t3-code"), &Default::default());
    assert_eq!(own["navigationTarget"], t3("claude", &id));
    assert_eq!(own["navigationLabel"], "Open in T3 Code");
}

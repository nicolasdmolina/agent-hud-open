//! Ways back to a session: the desktop app's index, hook origins and the
//! session's log, and Claude Code's background jobs.
use crate::AgentHudCore;
use agent_hud_agents::HookEvent;
use chrono::Utc;
use serde_json::{json, Value};
use std::{fs, path::Path};

fn write(path: &Path, value: Value) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}
/// A fresh UUID-shaped session ID.
pub(super) fn session_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64;
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        (t >> 32) as u32,
        (t >> 16) as u16,
        n & 0xfff,
        (t >> 4) & 0xfff,
        t & 0xffff_ffff_ffff
    )
}
pub(super) fn core(home: &Path) -> AgentHudCore {
    let mut core = AgentHudCore::new(vec![], home.join("app"));
    core.provider_roots = vec![(home.join(".claude/projects"), "claude")];
    core
}
/// A Claude log whose lines name these clients, a second apart, the last now.
pub(super) fn transcript(home: &Path, id: &str, entrypoints: &[&str]) {
    let now = Utc::now();
    let lines = entrypoints
        .iter()
        .enumerate()
        .map(|(i, entrypoint)| {
            let at = now - chrono::Duration::seconds((entrypoints.len() - 1 - i) as i64);
            json!({"sessionId":id,"timestamp":at.to_rfc3339(),"type":"assistant","entrypoint":entrypoint,
                "message":{"id":format!("m{i}"),"role":"assistant","model":"claude-sonnet-4-6","usage":{"input_tokens":10,"output_tokens":5}}})
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    let path = home
        .join(".claude/projects/work")
        .join(format!("{id}.jsonl"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, lines + "\n").unwrap();
}
fn desktop_tab(home: &Path, id: &str) -> String {
    let local = format!("local_{}", session_id());
    write(
        &home
            .join("Library/Application Support/Claude/claude-code-sessions/org/account")
            .join(format!("{local}.json")),
        json!({"sessionId":local,"cliSessionId":id,"isArchived":false}),
    );
    local
}
pub(super) fn origin(id: &str, host: &str, target: Value, ago_ms: i64) -> HookEvent {
    HookEvent {
        source: "claude".into(),
        session_id: id.into(),
        at_ms: Utc::now().timestamp_millis() - ago_ms,
        kind: "origin".into(),
        data: json!({"hostVerified":true,"host":host,"navigationTarget":target}),
    }
}
pub(super) fn target(core: &mut AgentHudCore, id: &str) -> Value {
    core.read_projection_sources();
    let snapshot = core.request("snapshot", json!({})).unwrap();
    snapshot["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["id"] == id)
        .map(|session| session["navigationTarget"].clone())
        .expect("the session is listed")
}

#[test]
fn a_newer_desktop_log_keeps_the_desktop_target_a_stale_cli_origin_would_clear() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let mut core = core(home);

    // Started in a terminal with hooks on, then resumed in the desktop app.
    let resumed = session_id();
    let local = desktop_tab(home, &resumed);
    transcript(home, &resumed, &["cli", "claude-desktop"]);
    core.ingest_hook_events(vec![origin(&resumed, "cli", Value::Null, 60_000)]);
    assert_eq!(
        target(&mut core, &resumed),
        json!({"kind":"claude-desktop","id":local})
    );

    // The origin is newer than the log: it stands, and names no destination.
    let fresh = session_id();
    desktop_tab(home, &fresh);
    transcript(home, &fresh, &["cli", "claude-desktop"]);
    core.ingest_hook_events(vec![origin(&fresh, "cli", Value::Null, -30_000)]);
    assert_eq!(target(&mut core, &fresh), Value::Null);

    // Desktop origin, later resumed in a terminal: no pane can be guessed.
    let left = session_id();
    desktop_tab(home, &left);
    transcript(home, &left, &["claude-desktop", "cli"]);
    core.ingest_hook_events(vec![origin(
        &left,
        "desktop",
        json!({"kind":"claude-desktop","id":left}),
        60_000,
    )]);
    assert_eq!(target(&mut core, &left), Value::Null);
}

#[test]
fn a_background_job_returns_by_moving_into_the_desktop_app() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let config = home.join(".claude");
    let mut core = core(home);
    let id = session_id();
    let job = id[..8].to_owned();
    transcript(home, &id, &["cli", "cli"]);
    write(
        &config.join("jobs").join(&job).join("state.json"),
        json!({"state":"blocked","sessionId":id,"template":"bg"}),
    );
    write(
        &config.join("sessions/101.json"),
        json!({"pid":101,"sessionId":id,"kind":"bg","status":"idle","entrypoint":"cli"}),
    );
    // The job's own hooks: the command line, no destination.
    core.ingest_hook_events(vec![origin(&id, "cli", Value::Null, 30_000)]);
    assert_eq!(
        target(&mut core, &id),
        json!({"kind":"claude-background-job","id":id,"job":job})
    );

    // Moved: the job's process went, the desktop app took the session in,
    // before the desktop app wrote anything to its log.
    fs::remove_file(config.join("sessions/101.json")).unwrap();
    write(
        &config.join("sessions/202.json"),
        json!({"pid":202,"sessionId":id,"kind":"interactive","entrypoint":"claude-desktop"}),
    );
    let local = desktop_tab(home, &id);
    assert_eq!(
        target(&mut core, &id),
        json!({"kind":"claude-desktop","id":local})
    );

    // A terminal resumed it later: hooks decide, and that one named no pane.
    write(
        &config.join("sessions/303.json"),
        json!({"pid":303,"sessionId":id,"kind":"interactive","entrypoint":"cli"}),
    );
    core.ingest_hook_events(vec![origin(&id, "cli", Value::Null, 0)]);
    assert_eq!(target(&mut core, &id), Value::Null);
}

/// A Codex rollout this client wrote, with one token count, now.
pub(super) fn codex_rollout(home: &Path, id: &str, source: &str, originator: &str) {
    let at = Utc::now().to_rfc3339();
    let lines = [
        json!({"timestamp":at,"type":"session_meta","payload":{"id":id,"timestamp":at,"cwd":"/w/repo","source":source,"originator":originator}}),
        json!({"timestamp":at,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10,"output_tokens":0}}}}),
    ];
    let path = home
        .join(".codex/sessions/2026/10/26")
        .join(format!("rollout-{id}.jsonl"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(path, text).unwrap();
}

#[test]
fn another_app_server_clients_codex_thread_opens_in_codex() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let mut core = core(home);
    core.provider_roots = vec![(home.join(".codex/sessions"), "codex")];

    // A wrapper script's own app-server client: Codex lists its thread.
    let asked = session_id();
    codex_rollout(home, &asked, "vscode", "codex_ask");
    assert_eq!(
        target(&mut core, &asked),
        json!({"kind":"codex-thread","id":asked})
    );

    // Its hooks ran under an app-server outside Codex Desktop, which names
    // no way back; the thread still opens in Codex.
    let hooked = session_id();
    codex_rollout(home, &hooked, "vscode", "codex_ask");
    core.ingest_hook_events(vec![HookEvent {
        source: "codex".into(),
        ..origin(&hooked, "daemon", Value::Null, 30_000)
    }]);
    assert_eq!(
        target(&mut core, &hooked),
        json!({"kind":"codex-thread","id":hooked})
    );

    // The IDE extension's and the CLI's threads belong to their own windows.
    let ide = session_id();
    codex_rollout(home, &ide, "vscode", "codex_vscode");
    assert_eq!(target(&mut core, &ide), Value::Null);
    let cli = session_id();
    codex_rollout(home, &cli, "cli", "codex_cli_rs");
    assert_eq!(target(&mut core, &cli), Value::Null);
}

#[test]
fn a_harness_session_gets_the_discovered_app_fallback_and_loses_it_on_refresh() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let mut core = core(home);
    let source = agent_hud_agents::deepseek::AGENT.id;
    core.provider_roots = vec![(home.join(".dsh/sessions"), source)];
    let header =
        json!({"type":"session","version":4,"id":"main","createdAt":Utc::now().to_rfc3339()});
    let path = home.join(".dsh/sessions/main/session.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("{header}\n")).unwrap();
    let id = "deepseek:main";
    let found = crate::ProviderDiscovery {
        id: source.into(),
        installed: true,
        ..Default::default()
    };
    // A CLI or a sessions folder does not prove a desktop link is available.
    core.set_provider_discovery(vec![found.clone()]);
    assert_eq!(target(&mut core, id), Value::Null);
    let revision = core.sessions_revision;

    let app = json!({"kind":"deepseek-app"});
    core.set_provider_discovery(vec![crate::ProviderDiscovery {
        navigation_target: Some(app.clone()),
        ..found.clone()
    }]);
    let snapshot = core
        .request("snapshot", json!({"changesOnly":true}))
        .unwrap();
    assert_eq!(snapshot["sessions"][0]["navigationTarget"], app);
    // Its link names no way back of its own: it is called as any other.
    assert!(snapshot["sessions"][0].get("navigationLabel").is_none());
    assert!(core.sessions_revision > revision);
    let detail = core.request("session_detail", json!({"id":id})).unwrap();
    assert_eq!(detail["session"]["navigationTarget"], app);
    let page = core.request("sessions", json!({})).unwrap();
    assert_eq!(page["items"][0]["navigationTarget"], app);

    core.set_provider_discovery(vec![found]);
    let snapshot = core
        .request("snapshot", json!({"changesOnly":true}))
        .unwrap();
    assert_eq!(snapshot["sessions"][0]["navigationTarget"], Value::Null);
}

/// A reply alert's way back is its session's, and so is its name: the
/// event Core sends carries Hermes's "Open in Hermes desktop" with the
/// desktop app's link, and no name for a way back called as any other, so
/// the alert can name it when its session has left the list (ticket 65).
#[test]
fn a_reply_alert_carries_the_name_of_the_way_back_its_session_has() {
    let temp = tempfile::tempdir().unwrap();
    let mut core = core(temp.path());
    let hermes = agent_hud_agents::hermes::AGENT.id;
    let app = json!({"kind":"hermes-app"});
    core.set_provider_discovery(vec![crate::ProviderDiscovery {
        id: hermes.into(),
        navigation_target: Some(app.clone()),
        ..Default::default()
    }]);
    let mut tracker = crate::island_events::Tracker::new();
    let at = Utc::now().timestamp_millis() + 1_000;
    let presentation = core.presentation(at);
    let replied = |source: &str, id: &str, target: Value| {
        let facts = json!({"outcome":"completed","endedAt":crate::iso(at),"turnId":"t1"});
        let mut session = json!({"source":source,"id":id,"title":id,
            "navigationTarget":target,"liveFacts":facts});
        presentation.overlay(&mut session, None, None, &Default::default());
        session
    };
    let pane = json!({"kind":"iterm-session","id":"pane"});
    let sessions = [
        replied(hermes, "hermes:far", Value::Null),
        replied(agent_hud_agents::codex::AGENT.id, "codex:own", pane.clone()),
    ];
    let events = tracker.update(&sessions, &[], &[], &[], at);
    let event = |id: &str| {
        (events["items"].as_array().unwrap().iter())
            .find(|event| event["kind"] == "completion" && event["sessionId"] == id)
            .unwrap_or_else(|| panic!("{events}"))
            .clone()
    };
    let far = event("hermes:far");
    assert_eq!(far["navigationTarget"], app);
    assert_eq!(far["navigationLabel"], "Open in Hermes desktop");
    let own = event("codex:own");
    assert_eq!(own["navigationTarget"], pane);
    assert!(own.get("navigationLabel").is_none(), "{own}");
}

#[test]
fn an_app_fallback_preserves_specific_targets_and_belongs_only_to_its_source() {
    let temp = tempfile::tempdir().unwrap();
    let mut core = core(temp.path());
    let source = agent_hud_agents::deepseek::AGENT.id;
    core.set_provider_discovery(vec![crate::ProviderDiscovery {
        id: source.into(),
        navigation_target: Some(json!({"kind":"deepseek-app"})),
        ..Default::default()
    }]);
    let pane = json!({"kind":"iterm-session","id":"pane"});
    let mut session = json!({"source":source,"id":"deepseek:main","navigationTarget":pane});
    let presentation = core.presentation(Utc::now().timestamp_millis());
    presentation.overlay(&mut session, None, None, &Default::default());
    assert_eq!(session["navigationTarget"], pane);

    let mut other = json!({"source":agent_hud_agents::codex::AGENT.id,"id":"other"});
    presentation.overlay(&mut other, None, None, &Default::default());
    assert_eq!(other["navigationTarget"], Value::Null);
}

#[test]
fn a_harness_session_opens_its_own_window_while_other_ids_keep_the_app_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let mut core = core(home);
    let source = agent_hud_agents::deepseek::AGENT.id;
    core.provider_roots = vec![(home.join(".dsh/sessions"), source)];
    let own = "session-1456302e-07b2-4280-a8a6-986236e9094f";
    for id in [own, "main"] {
        let header =
            json!({"type":"session","version":4,"id":id,"createdAt":Utc::now().to_rfc3339()});
        let path = home.join(".dsh/sessions").join(id).join("session.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("{header}\n")).unwrap();
    }
    core.set_provider_discovery(vec![crate::ProviderDiscovery {
        id: source.into(),
        installed: true,
        navigation_target: Some(json!({"kind":"deepseek-app"})),
        ..Default::default()
    }]);
    core.read_projection_sources();
    core.request("snapshot", json!({})).unwrap();
    let page = core.request("sessions", json!({})).unwrap();
    let items = page["items"].as_array().unwrap();
    let target_of = |id: &str| {
        items
            .iter()
            .find(|session| session["id"] == json!(format!("deepseek:{id}")))
            .unwrap()["navigationTarget"]
            .clone()
    };
    assert_eq!(target_of(own), json!({"kind":"deepseek-session","id":own}));
    assert_eq!(target_of("main"), json!({"kind":"deepseek-app"}));
    // Where the desktop app's link does not open, neither session has a
    // way back, as before session links: the log is shown instead.
    core.set_provider_discovery(vec![crate::ProviderDiscovery {
        id: source.into(),
        installed: true,
        ..Default::default()
    }]);
    core.request("snapshot", json!({})).unwrap();
    let page = core.request("sessions", json!({})).unwrap();
    for id in [own, "main"] {
        let session = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|session| session["id"] == json!(format!("deepseek:{id}")))
            .unwrap();
        assert_eq!(session["navigationTarget"], Value::Null, "{id}");
    }
    let detail = core
        .request("session_detail", json!({"id":format!("deepseek:{own}")}))
        .unwrap();
    assert_eq!(detail["session"]["navigationTarget"], Value::Null);
}

#[test]
fn a_session_lists_where_its_first_and_latest_prompts_were_typed() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let mut core = core(home);
    let id = session_id();
    let now = Utc::now();
    let at = |ago_s: i64| now - chrono::Duration::seconds(ago_s);
    let prompt = |ago_s: i64, entrypoint: &str, text: &str, plugin: bool| {
        let mut line = json!({"sessionId":id,"timestamp":at(ago_s).to_rfc3339(),"type":"user","entrypoint":entrypoint,
            "message":{"role":"user","content":text}});
        if plugin {
            line["origin"] = json!({"kind":"plugin","name":"agent-hud"});
        }
        line.to_string()
    };
    let path = home
        .join(".claude/projects/work")
        .join(format!("{id}.jsonl"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        &path,
        [
            prompt(600, "cli", "start in the terminal", false),
            prompt(10, "cli", "sent from the phone", true),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let ms = |ago_s: i64| at(ago_s).timestamp_millis();
    core.ingest_hook_events(vec![
        // The terminal's hook ran at the session's start; its record keeps
        // that first surface when the hook runs again for the phone's prompt.
        HookEvent {
            data: json!({"hostVerified":true,"host":"cli","navigationTarget":null,"surface":"cli:iterm",
                "first":{"surface":"cli:iterm","at":ms(620)}}),
            ..origin(&id, "cli", Value::Null, 0)
        },
        HookEvent {
            source: "claude".into(),
            session_id: id.clone(),
            at_ms: ms(40),
            kind: "delivery".into(),
            data: json!({"surface":"mobile:iphone"}),
        },
    ]);
    core.read_projection_sources();
    let snapshot = core.request("snapshot", json!({})).unwrap();
    let session = snapshot["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["id"] == id)
        .cloned()
        .expect("the session is listed");
    assert_eq!(
        session["origins"],
        json!({"init":"cli:iterm","latest":"mobile:iphone"})
    );
}

/// Verifier round 4: a question a gone process left is not heard again.
#[test]
fn verifier_process_exit_does_not_resurrect_hidden_question_or_sound_twice() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join(".claude");
    let roots = vec![(config.join("projects"), "claude")];
    let id = "11111111-2222-4333-8444-555555555555";
    let file = config.join("sessions/7.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        json!({"pid":std::process::id(),"sessionId":id}).to_string(),
    )
    .unwrap();
    let mut core = crate::AgentHudCore::new(vec![], temp.path().join("app"));
    core.claude_desktop.processes.refresh(&roots, 0);
    let mut sound = crate::sound_alerts::Tracker::new();
    let events = json!({"items":[]});
    let settings = json!({"sound":true});
    sound.update(&events, &[], &Default::default(), &settings, 0);
    // Hook card is seen first, before its transcript sighting is collected.
    let card = json!({"id":"hook:1","kind":"question","at":"1970-01-01T00:16:00Z"});
    let first = json!({"id":id,"source":"claude","state":"waiting","liveFacts":{"requests":[card.clone()]}});
    assert_eq!(
        sound.update(&events, &[first], &Default::default(), &settings, 1)["revision"],
        1
    );
    // Process exits before the transcript's pending question is collected.
    std::fs::remove_file(&file).unwrap();
    core.claude_desktop.processes.refresh(&roots, 1_000_000);
    let mut p = core.presentation(1_000_000);
    p.pending
        .entry("claude".into())
        .or_default()
        .insert(id.into(), vec![card]);
    let mut row = json!({"id":id,"source":"claude","state":"waiting","updatedAt":"1970-01-01T00:16:00Z","liveFacts":{"lastEventAt":"1970-01-01T00:16:00Z","requests":[{"id":format!("log:claude:{id}:a"),"kind":"question"}]}});
    p.overlay(&mut row, None, None, &Default::default());
    assert_eq!(row["state"], "idle");
    assert_eq!(row["liveFacts"]["requests"], json!([]));
    let raw = p.heard.into_inner();
    let heard = crate::sound_alerts::Heard {
        sightings: Some(&raw),
        ..Default::default()
    };
    assert_eq!(sound.update(&events,&[row],&heard,&settings,1_000_001)["revision"],1,"an exited process has no question to answer; its already-sounded question must not sound again");
}

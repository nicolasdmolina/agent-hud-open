//! Core tests that drive `AgentHudCore` through its logs, settings and requests,
//! grouped by what they cover.
use super::*;

mod auto_approved_sound;
mod auto_confirmed_sound;
mod claude_desktop;
mod client_switches;
mod conversation_feed;
mod delivery_notice;
mod forks;
mod hermes_custom_roots;
mod hermes_history;
mod hermes_identity;
mod hermes_live;
mod hermes_mirror;
mod hermes_questions;
mod ingestion;
mod later_wait_sound;
mod machines;
mod message_settings;
mod native_card_codex_as_fork;
mod native_card_rows;
mod no_usage;
mod plan_value;
mod quota_history;
mod sessions;
mod statistics;
mod workbuddy;

#[test]
fn launch_at_login_reads_saved_and_imported_choices_before_any_snapshot() {
    let home = tempfile::tempdir().unwrap();
    let mut core = fixture(home.path());
    assert!(core.launch_at_login_enabled());
    core.seed_initial_preferences(&json!({"launchAtLogin": false}))
        .unwrap();
    assert!(
        !core.launch_at_login_enabled(),
        "an imported choice is immediately available"
    );
    drop(core);

    let mut core = fixture(home.path());
    assert!(
        !core.launch_at_login_enabled(),
        "startup keeps the saved false choice"
    );
    core.apply_setting("launchAtLogin", &json!(true)).unwrap();
    drop(core);
    assert!(fixture(home.path()).launch_at_login_enabled());
}

fn fixture(home: &Path) -> AgentHudCore {
    let mut backend = AgentHudCore::new(vec![], home.join("app"));
    backend.set_claude_projects_supported(true);
    backend.provider_roots = vec![
        (home.join(".claude/projects"), "claude"),
        (home.join(".codex/sessions"), "codex"),
    ];
    backend
}

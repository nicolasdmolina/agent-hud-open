//! A session T3 Code ran opens in T3 Code at its thread (ticket 94): the
//! thread is looked up in T3 Code's own database at the click, read-only.
//! Where no thread is found, T3 Code itself comes forward.
use agent_hud_agents::t3code;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Whether this host can open T3 Code: its link is supported here and the
/// system has an app for it.
pub(crate) fn opens(registered: impl Fn(&str) -> bool) -> bool {
    t3code::LINK
        .on(crate::os::OS)
        .value()
        .is_some_and(|link| registered(link))
}

/// The link that opens the thread `target` names, from T3 Code's state
/// folders under `home`; None where no thread is found.
pub(crate) fn link(home: &Path, target: &Value) -> Option<String> {
    states(home)
        .iter()
        .find_map(|state| t3code::thread(state, target))
        .map(|(environment, thread)| t3code::thread_link(&environment, &thread))
}

pub(crate) fn states(home: &Path) -> Vec<PathBuf> {
    let env = std::env::vars().collect::<crate::os::Environment>();
    crate::os::resolve(home, &env, &t3code::STATE)
}

/// Opens a T3 Code session: at its thread, else T3 Code itself; false where
/// this host cannot open T3 Code, so the caller reveals the log.
pub(crate) fn open(home: &Path, target: &Value) -> Result<bool, String> {
    if !opens(crate::os::registered_url) {
        return Ok(false);
    }
    if let Some(url) = link(home, target) {
        crate::os::open_session_url(&url)?;
        return Ok(true);
    }
    Ok(
        (crate::os::app_running(t3code::BUNDLE) && crate::os::activate_app(t3code::BUNDLE))
            || (crate::os::registered_bundle(t3code::BUNDLE)
                && crate::os::launch_app(t3code::BUNDLE)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SESSION: &str = "b0ebc6d4-b047-47cc-a021-7e8770bb8abd";
    const ENVIRONMENT: &str = "87fd3a38-9433-451b-b17e-4a73e9455077";

    /// T3 Code's state folder under `home`, with one thread the session ran in.
    fn t3_home(home: &Path, thread: &str) {
        let state = home.join(".t3/userdata");
        std::fs::create_dir_all(&state).unwrap(); // plain directory
        std::fs::write(state.join("environment-id"), ENVIRONMENT).unwrap();
        let db = rusqlite::Connection::open(state.join("statev2.sqlite")).unwrap();
        db.execute_batch(
            "CREATE TABLE orchestration_v2_projection_threads (thread_id TEXT, \
             active_provider_thread_id TEXT, deleted_at TEXT);
             CREATE TABLE orchestration_v2_projection_provider_threads (provider_thread_id \
             TEXT, thread_id TEXT, updated_at TEXT, payload_json TEXT);",
        )
        .unwrap();
        let payload = json!({"nativeThreadRef":{"driver":"claudeAgent","nativeId":SESSION}});
        db.execute(
            "INSERT INTO orchestration_v2_projection_threads VALUES (?1, 'p1', NULL)",
            [thread],
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_provider_threads VALUES ('p1', ?1, 'now', ?2)",
            [thread, &payload.to_string()],
        )
        .unwrap();
    }

    #[test]
    fn a_t3_code_session_opens_at_its_thread_found_under_the_home_folder() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let target = agent_hud_agents::t3code::target("claude", SESSION).unwrap();
        assert_eq!(link(&home, &target), None);
        t3_home(&home, "thread:delegated-task:a%3Ab");
        if std::env::var_os("T3CODE_HOME").is_none() {
            assert_eq!(
                link(&home, &target).as_deref(),
                Some(
                    format!("t3code://threads/{ENVIRONMENT}/thread%3Adelegated-task%3Aa%253Ab")
                        .as_str()
                )
            );
        }
        let other = agent_hud_agents::t3code::target("codex", SESSION).unwrap();
        assert_eq!(link(&home, &other), None);
    }

    #[test]
    fn t3_code_opens_only_where_its_link_is_supported_and_has_an_app() {
        let supported = agent_hud_agents::t3code::LINK
            .on(crate::os::OS)
            .value()
            .is_some();
        assert_eq!(opens(|link| link == "t3code://"), supported);
        assert!(!opens(|_| false));
    }
}

//! A session T3 Code ran returns to its thread in T3 Code (ticket 94), over
//! any way back its log or hooks gave, wherever this host can open T3 Code.
use serde_json::{json, Value};

/// Gives `session`, whose log names `client`, T3 Code's way back and name
/// when T3 Code ran it on this machine and `opens` says the host can open
/// T3 Code. Anything else is left as it is.
pub(crate) fn overlay(opens: bool, session: &mut Value, client: Option<&str>) {
    let source = session["source"].as_str().unwrap_or("");
    if !opens || !session["machine"].is_null() || !agent_hud_agents::t3code::runs(source, client) {
        return;
    }
    let id = session["id"].as_str().unwrap_or("");
    if let Some(target) = agent_hud_agents::t3code::target(source, id) {
        session["navigationTarget"] = target;
        session["navigationLabel"] = json!(agent_hud_agents::t3code::label());
    }
}

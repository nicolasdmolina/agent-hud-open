use super::*;
const ID: &str = "01234567-89ab-4cde-8123-456789abcdef";

fn fixture(db: &Connection) {
    db.execute_batch(r#"
    CREATE TABLE orchestration_v2_projection_provider_threads(provider_thread_id,provider,payload_json);
    CREATE TABLE orchestration_v2_projection_threads(thread_id,title,deleted_at,archived_at);
    CREATE TABLE orchestration_v2_projection_provider_turns(provider_thread_id,thread_id,provider_turn_id,status,started_at,completed_at,payload_json);
    CREATE TABLE orchestration_v2_projection_runtime_requests(thread_id,provider_turn_id,status,created_at,resolved_at,kind,payload_json);
    INSERT INTO orchestration_v2_projection_threads VALUES('main','Test',NULL,NULL),('thread:subagent:x','Child',NULL,NULL);
    INSERT INTO orchestration_v2_projection_provider_threads VALUES(1,'codex','{"nativeThreadRef":{"nativeId":"01234567-89ab-4cde-8123-456789abcdef"}}');
    INSERT INTO orchestration_v2_projection_provider_turns VALUES(1,'main',1,'running','2026-12-14T19:13:00Z',NULL,'{"nativeTurnRef":{"nativeId":"first"}}');
    "#).unwrap();
}

#[test]
fn async_wait_survives_tool_return_then_clears_and_finishes_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("statev2.sqlite");
    let db = Connection::open(&path).unwrap();
    fixture(&db);
    let mut feed = Feed {
        path: Some(path),
        ..Feed::default()
    };
    assert!(!feed.poll());
    db.execute_batch(r#"INSERT INTO orchestration_v2_projection_runtime_requests VALUES('main',1,'pending','2026-12-14T19:13:56Z',NULL,'user_input','{"nativeRequestRef":{"nativeId":"async:call_a"}}')"#).unwrap();
    feed.stamp = None;
    assert!(feed.poll());
    let (mut sessions, mut cards) = (vec![], vec![]);
    feed.overlay(&mut sessions, &mut cards, &HashMap::new());
    assert_eq!(cards[0]["id"], format!("log:codex:{ID}:call_a"));
    assert_eq!(sessions[0]["navigationTarget"]["kind"], "t3code-session");
    assert!(!feed.poll());
    db.execute_batch(r#"INSERT INTO orchestration_v2_projection_provider_turns VALUES
    (1,'main',2,'completed','2026-12-14T19:13:00Z','2026-12-14T19:14:00Z','{"nativeTurnRef":{"nativeId":"second"}}'),
    (1,'thread:subagent:x',3,'completed','2026-12-14T19:13:00Z','2026-12-14T19:14:00Z','{"nativeTurnRef":{"nativeId":"child"}}')"#).unwrap();
    feed.stamp = None;
    assert!(feed.poll());
    let events = feed.take_ended();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["liveFacts"]["turnId"], "second");
    feed.stamp = None;
    assert!(!feed.poll());
    db.execute_batch("UPDATE orchestration_v2_projection_runtime_requests SET status='resolved'; UPDATE orchestration_v2_projection_provider_turns SET status='completed',completed_at='2026-12-14T19:15:00Z' WHERE provider_turn_id=1").unwrap();
    feed.stamp = None;
    assert!(feed.poll());
    assert!(feed.waiting.is_empty());
    let events = feed.take_ended();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["liveFacts"]["turnId"], "first");
    assert!(read(&db, None).unwrap().2.is_empty());
}

#[test]
fn ten_thousand_randomized_deliveries() {
    let mut rng = 293u32;
    let mut next = || {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        rng
    };
    let settings = json!({"sound":true});
    let mut expected = 0;
    let mut now = Utc::now().timestamp_millis() + 1000;
    for batch in 0..100 {
        let mut sounds = sound_alerts::Tracker::new();
        let mut island = island_events::Tracker::new();
        let heard = sound_alerts::Heard::default();
        let mut revision = 0;
        sounds.update(&json!({}), &[], &heard, &settings, now);
        for n in 0..100 {
            now += 10;
            let mut feed = Feed::default();
            let mut s = session(
                "codex",
                ID,
                "Test".into(),
                iso(now).as_str().unwrap().to_owned(),
            )
            .unwrap();
            let mut rows = vec![];
            if next() % 3 == 0 {
                s["request"] = json!({"kind":"question","id":format!("log:codex:{ID}:call_{batch}_{n}"),"createdAt":iso(now),"t3":true});
                feed.waiting.push(s);
                feed.overlay(&mut rows, &mut vec![], &HashMap::new());
            } else {
                s["state"] = json!("idle");
                s["liveFacts"] = json!({"outcome":"completed","turnId":format!("turn-{batch}-{n}"),"endedAt":iso(now)});
                rows.push(s);
            }
            revision += 1;
            for _ in 0..1 + next() % 4 {
                let events = island.update(&rows, &[], &[], &[], now);
                let result = sounds.update(&events, &rows, &heard, &settings, now);
                assert_eq!(result["revision"], revision);
            }
            expected += 1;
            sounds.update(&json!({}), &[], &heard, &settings, now + 1);
        }
    }
    assert_eq!(expected, 10000);
}

#[test]
fn a_burst_larger_than_history_is_delivered_before_eviction() {
    let mut island = island_events::Tracker::new();
    let now = Utc::now().timestamp_millis() + 1000;
    let rows:Vec<_>=(0..64).map(|i|json!({"source":"codex","id":ID,"liveFacts":{"turnId":format!("turn-{i}"),"endedAt":iso(now),"outcome":"completed"}})).collect();
    assert_eq!(
        island.update(&rows, &[], &[], &[], now)["items"]
            .as_array()
            .unwrap()
            .len(),
        64
    );
    assert_eq!(
        island.update(&rows, &[], &[], &[], now)["items"]
            .as_array()
            .unwrap()
            .len(),
        32
    );
}

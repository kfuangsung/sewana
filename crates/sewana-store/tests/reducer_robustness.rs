//! Malformed, out-of-order and unknown events never panic and leave a usable thread.

mod common;

use common::ev;
use sewana_core::{Event, ResumeEntry};
use sewana_store::{Change, LogEntry, RunStatus, Store, Thread, ToolCallStatus};

fn started() -> Thread {
    let mut t = Thread::new("t");
    t.apply(&ev(r#"{"type":"RUN_STARTED","threadId":"t","runId":"r1"}"#));
    t
}

#[test]
fn content_for_unknown_message_creates_it_and_records_an_issue() {
    let mut t = started();
    let change = t.apply(&ev(r#"{"type":"TEXT_MESSAGE_CONTENT","messageId":"m9","delta":"hi"}"#));
    assert_eq!(change, Change::Message("m9".into()));
    assert_eq!(t.message("m9").expect("created").content, "hi");
    assert_eq!(t.issues.len(), 1);
}

#[test]
fn stray_ends_and_args_are_issues_not_panics() {
    let mut t = started();
    for line in [
        r#"{"type":"TEXT_MESSAGE_END","messageId":"nope"}"#,
        r#"{"type":"TOOL_CALL_ARGS","toolCallId":"nope","delta":"{}"}"#,
        r#"{"type":"TOOL_CALL_END","toolCallId":"nope"}"#,
        r#"{"type":"STEP_FINISHED","stepName":"never"}"#,
        r#"{"type":"SUBAGENT_FINISHED","subagentRunId":"ghost"}"#,
        r#"{"type":"STATE_DELTA","delta":[{"op":"remove","path":"/missing"}]}"#,
        r#"{"type":"ACTIVITY_DELTA","messageId":"a","activityType":"x","patch":[]}"#,
        r#"{"type":"TEXT_MESSAGE_CHUNK","delta":"orphan"}"#,
    ] {
        assert_eq!(t.apply(&ev(line)), Change::Issue, "{line}");
    }
    assert_eq!(t.issues.len(), 8);
    assert!(t.is_running());
}

#[test]
fn unknown_event_types_are_ignored_but_seen() {
    let mut t = started();
    assert_eq!(t.apply(&ev(r#"{"type":"THINKING_START"}"#)), Change::None);
    assert_eq!(t.capabilities.unknown_types().collect::<Vec<_>>(), vec!["THINKING_START"]);
    assert!(t.issues.is_empty());
}

#[test]
fn new_run_while_running_fails_the_old_one() {
    let mut t = started();
    t.apply(&ev(r#"{"type":"TOOL_CALL_START","toolCallId":"c1","toolCallName":"f"}"#));
    t.apply(&ev(r#"{"type":"RUN_STARTED","threadId":"t","runId":"r2"}"#));
    assert!(matches!(t.runs[0].status, RunStatus::Failed { .. }));
    assert_eq!(t.tool_call("c1").expect("call").status, ToolCallStatus::Abandoned);
    assert!(t.runs[1].is_running());
    assert_eq!(t.issues.len(), 1);
}

#[test]
fn run_error_before_run_started_still_shows_a_failed_run() {
    let mut t = Thread::new("t");
    t.apply(&ev(r#"{"type":"RUN_ERROR","message":"401 Unauthorized","code":"auth"}"#));
    assert_eq!(t.runs.len(), 1);
    assert!(matches!(&t.runs[0].status, RunStatus::Failed { code: Some(c), .. } if c == "auth"));
}

#[test]
fn run_end_closes_streaming_messages_and_steps() {
    let mut t = started();
    t.apply(&ev(r#"{"type":"STEP_STARTED","stepName":"model"}"#));
    t.apply(&ev(r#"{"type":"TEXT_MESSAGE_START","messageId":"m1"}"#));
    t.apply(&ev(r#"{"type":"TEXT_MESSAGE_CONTENT","messageId":"m1","delta":"partial"}"#));
    t.apply(&ev(r#"{"type":"RUN_ERROR","message":"boom"}"#));
    assert!(!t.message("m1").expect("m1").streaming);
    assert!(t.runs[0].steps[0].finished.is_some());
}

#[test]
fn chunks_open_and_close_messages() {
    let mut t = started();
    t.apply(&ev(r#"{"type":"TEXT_MESSAGE_CHUNK","messageId":"a","delta":"Hel"}"#));
    t.apply(&ev(r#"{"type":"TEXT_MESSAGE_CHUNK","delta":"lo"}"#));
    t.apply(&ev(r#"{"type":"TEXT_MESSAGE_CHUNK","messageId":"b","delta":"Next"}"#));
    assert_eq!(t.message("a").expect("a").content, "Hello");
    assert!(!t.message("a").expect("a").streaming);
    t.apply(&ev(r#"{"type":"TOOL_CALL_CHUNK","toolCallId":"c","toolCallName":"f","delta":"{\"x\":"}"#));
    t.apply(&ev(r#"{"type":"TOOL_CALL_CHUNK","delta":"1}"}"#));
    t.apply(&ev(r#"{"type":"RUN_FINISHED","threadId":"t","runId":"r1"}"#));
    let call = t.tool_call("c").expect("c");
    assert_eq!(call.parsed_args(), Some(serde_json::json!({"x": 1})));
    assert_eq!(call.status, ToolCallStatus::Called);
    assert!(!t.message("b").expect("b").streaming);
}

#[test]
fn frontend_tool_calls_await_the_client() {
    let mut t = started();
    t.apply(&ev(r#"{"type":"TOOL_CALL_START","toolCallId":"c","toolCallName":"pick_color"}"#));
    t.apply(&ev(r#"{"type":"TOOL_CALL_END","toolCallId":"c"}"#));
    t.apply(&ev(
        r#"{"type":"RUN_FINISHED","threadId":"t","runId":"r1","outcome":{"type":"success","pendingToolCallIds":["c"]}}"#,
    ));
    assert_eq!(t.tool_call("c").expect("c").status, ToolCallStatus::AwaitingClient);
    assert!(t.capabilities.frontend_tools);
}

#[test]
fn messages_snapshot_replaces_but_keeps_subagent_messages() {
    let mut t = started();
    t.add_user_message("local-u", "hi");
    t.apply(&ev(r#"{"type":"TEXT_MESSAGE_START","messageId":"s1","subagentRunId":"sub"}"#));
    t.apply(&ev(
        r#"{"type":"TEXT_MESSAGE_CONTENT","messageId":"s1","delta":"sub says","subagentRunId":"sub"}"#,
    ));
    t.apply(&ev(
        r#"{"type":"MESSAGES_SNAPSHOT","messages":[{"id":"u","role":"user","content":"hi"},{"id":"a","role":"assistant","content":"done"}]}"#,
    ));
    let ids: Vec<&str> = t.messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["u", "a", "s1"]);
    assert_eq!(t.message("a").expect("a").content, "done");
}

#[test]
fn next_input_carries_conversation_state_and_resume() {
    let mut t = Thread::new("t");
    t.add_user_message("u1", "Delete it");
    for line in [
        r#"{"type":"RUN_STARTED","threadId":"t","runId":"r1"}"#,
        r#"{"type":"TOOL_CALL_START","toolCallId":"c1","toolCallName":"delete_file","parentMessageId":"a1"}"#,
        r#"{"type":"TOOL_CALL_ARGS","toolCallId":"c1","delta":"{\"path\":\"x\"}"}"#,
        r#"{"type":"TOOL_CALL_END","toolCallId":"c1"}"#,
        r#"{"type":"STATE_SNAPSHOT","snapshot":{"n":1}}"#,
        r#"{"type":"RUN_FINISHED","threadId":"t","runId":"r1","outcome":{"type":"interrupt","interrupts":[{"id":"i1","reason":"tool_call","toolCallId":"c1"}]}}"#,
    ] {
        t.apply(&ev(line));
    }
    let input =
        t.resume_input("r2", vec![ResumeEntry::resolved("i1", serde_json::json!({"approved": true}))]);
    let json = serde_json::to_value(&input).expect("serializes");
    assert_eq!(json["threadId"], "t");
    assert_eq!(json["state"], serde_json::json!({"n": 1}));
    assert_eq!(json["resume"][0]["interruptId"], "i1");
    assert_eq!(json["messages"][0], serde_json::json!({"role": "user", "id": "u1", "content": "Delete it"}));
    assert_eq!(json["messages"][1]["toolCalls"][0]["function"]["arguments"], "{\"path\":\"x\"}");
    assert_eq!(json["protocolVersion"], "1.0");
}

#[test]
fn every_prefix_of_every_golden_is_safe() {
    // Cutting a stream anywhere (dropped connection) must never panic.
    for (_, path) in common::goldens() {
        let events = common::events(&path);
        for cut in 0..events.len() {
            let mut t = Thread::new("t");
            for e in &events[..cut] {
                t.apply(e);
            }
            let _ = t.transcript();
            let _ = t.to_messages();
        }
    }
}

#[test]
fn shuffled_events_never_panic() {
    // A cheap deterministic shuffle: reverse and interleave halves.
    for (_, path) in common::goldens() {
        let events = common::events(&path);
        let (a, b) = events.split_at(events.len() / 2);
        let mut mixed: Vec<&Event> = Vec::new();
        for i in 0..a.len().max(b.len()) {
            if let Some(e) = b.get(i) {
                mixed.push(e);
            }
            if let Some(e) = a.get(a.len().saturating_sub(i + 1)) {
                mixed.push(e);
            }
        }
        let mut t = Thread::new("t");
        for e in mixed {
            t.apply(e);
        }
        let _ = t.transcript();
    }
}

#[test]
fn persistence_round_trip() {
    let mut store = Store::open_in_memory().expect("db");
    store.create_thread("t", None, "http://localhost:8000", 1).expect("create");
    let (_, path) = common::goldens().into_iter().find(|(n, _)| n == "langgraph/tool_call").expect("golden");
    let mut entries = vec![(LogEntry::User { id: "u1".into(), text: "Weather?".into() }, Some(10))];
    entries.extend(common::events(&path).into_iter().map(|event| (LogEntry::Event { event }, Some(20))));
    store.append("t", &entries).expect("append");

    let mut live = Thread::new("t");
    for (entry, at) in &entries {
        live.apply_entry(entry, *at);
    }
    let loaded = store.load_thread("t").expect("load");
    assert_eq!(loaded.transcript(), live.transcript());
    assert_eq!(loaded.messages, live.messages);

    let list = store.list_threads(Some("http://localhost:8000")).expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].updated_ms, 20);
    store.rename_thread("t", "Weather").expect("rename");
    assert_eq!(store.list_threads(None).expect("list")[0].title.as_deref(), Some("Weather"));
    store.delete_thread("t").expect("delete");
    assert!(store.load_thread("t").is_err());
    assert!(store.log("t").expect("log").is_empty(), "log rows cascade");
}

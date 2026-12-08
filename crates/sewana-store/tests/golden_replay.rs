//! Phase 1 gate: every golden stream replays into the expected transcript, with no
//! protocol issues.

mod common;

use sewana_store::{RunStatus, Thread, ToolCallStatus};

#[test]
fn golden_streams_replay_into_transcripts() {
    let goldens = common::goldens();
    assert!(!goldens.is_empty(), "no goldens; run scripts/record_golden.py");
    for (name, path) in goldens {
        let mut thread = common::seeded_thread(&name);
        for event in common::events(&path) {
            thread.apply(&event);
        }
        assert!(thread.issues.is_empty(), "{name}: protocol issues {:#?}", thread.issues);
        assert!(!thread.is_running(), "{name}: still running after the stream ended");
        let mut settings = insta::Settings::clone_current();
        settings.set_snapshot_suffix(name.replace('/', "__"));
        settings.set_prepend_module_to_snapshot(false);
        settings.bind(|| insta::assert_snapshot!("transcript", thread.transcript()));
    }
}

fn replay(name: &str) -> Thread {
    let (_, path) = common::goldens().into_iter().find(|(n, _)| n == name).expect("golden exists");
    let mut thread = common::seeded_thread(name);
    for event in common::events(&path) {
        thread.apply(&event);
    }
    thread
}

#[test]
fn tool_call_args_and_results_are_complete() {
    for name in ["langgraph/tool_call", "pydantic_ai/tool_call"] {
        let thread = replay(name);
        let call = thread.tool_calls.first().expect("one tool call");
        assert_eq!(call.name, "get_weather", "{name}");
        assert_eq!(call.parsed_args(), Some(serde_json::json!({"city": "Bangkok"})), "{name}");
        assert_eq!(call.status, ToolCallStatus::Completed, "{name}");
        assert!(call.result.as_deref().is_some_and(|r| r.contains("Bangkok")), "{name}");
        let last = thread.main_messages().last().expect("messages");
        assert_eq!(last.content, "It's sunny and 32°C in Bangkok right now.", "{name}");
    }
}

#[test]
fn state_reaches_the_client() {
    for name in ["langgraph/state", "pydantic_ai/state"] {
        let thread = replay(name);
        assert_eq!(thread.state["items"], serde_json::json!(["eggs", "milk"]), "{name}");
        assert!(thread.capabilities.state(), "{name}");
    }
}

#[test]
fn interrupt_pauses_then_resumes() {
    for name in ["langgraph/interrupt", "pydantic_ai/interrupt"] {
        let thread = replay(name);
        assert_eq!(thread.runs.len(), 2, "{name}");
        assert_eq!(thread.runs[0].status, RunStatus::Interrupted, "{name}");
        assert_eq!(thread.runs[0].interrupts.len(), 1, "{name}");
        assert_eq!(thread.runs[1].status, RunStatus::Succeeded, "{name}");
        assert!(thread.pending_interrupts().is_empty(), "{name}");
        let call = thread.tool_calls.iter().find(|c| c.name == "delete_file").expect("delete_file");
        assert_eq!(call.status, ToolCallStatus::Completed, "{name}");
        assert!(thread.capabilities.interrupts, "{name}");
    }
}

#[test]
fn interrupt_marks_the_call_awaiting_approval() {
    for name in ["langgraph/interrupt", "pydantic_ai/interrupt"] {
        let (_, path) = common::goldens().into_iter().find(|(n, _)| n == name).expect("golden");
        let mut thread = Thread::new("thread-1");
        for event in common::events(&path) {
            thread.apply(&event);
            if event.is_terminal() {
                break; // stop after leg 1
            }
        }
        assert_eq!(thread.pending_interrupts().len(), 1, "{name}");
        let call = thread.tool_calls.iter().find(|c| c.name == "delete_file").expect("delete_file");
        assert_eq!(call.status, ToolCallStatus::AwaitingApproval, "{name}");
    }
}

#[test]
fn deep_agent_subagents_todos_and_files() {
    let thread = replay("deepagents/subagents");
    assert_eq!(thread.subagents.len(), 1);
    let sub = &thread.subagents[0];
    assert_eq!(sub.name, "general-purpose");
    let task = thread.tool_calls.iter().find(|c| c.name == "task").expect("task call");
    assert_eq!(task.spawned_subagent.as_deref(), Some(sub.id.as_str()));
    assert_eq!(thread.subagent_messages(&sub.id).count(), 1);
    let todos = thread.state["todos"].as_array().expect("todos in state");
    assert_eq!(todos.len(), 2);
    assert!(thread.state["files"]["/notes.md"].is_object());
}

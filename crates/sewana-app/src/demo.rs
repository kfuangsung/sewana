//! The built-in demo agent: scripted answers that show what the app does, with no server,
//! no Python, no API key and no AI model. It speaks the same AG-UI events as a real agent, so
//! nothing else in the app knows the difference.

use std::time::Duration;

use gpui_kit::App;
use serde_json::{Value, json};
use sewana_core::{Event, Message, RunAgentInput, UserContent};
use sewana_transport::{RunHandle, RunUpdate, TransportError};

pub const WELCOME: &str = "A scripted demo: no AI model, and nothing leaves your computer. Try one of these.";
pub const SUGGESTIONS: [&str; 3] = [
    "Research Bangkok's canals and write a report",
    "Delete the old report (it asks you first)",
    "Show me tables and code",
];

const REPORT_PATH: &str = "/report.md";
const REPORT: &str = "# Bangkok's canals (khlong)

## Why they matter
- Bangkok was once called the \"Venice of the East\": canals were its streets.
- Most were filled in for roads during the 20th century.

## Today
- Khlong Saen Saep still runs a commuter boat service.
- Thonburi's canals keep floating markets and stilt houses.

*Written in advance for this demo.*
";
const RICH_TEXT: &str = "Answers are **markdown** and render while they stream.

| Feature | Where to look |
| --- | --- |
| Tool calls | Cards in the chat; click one to open it |
| Plan, files, subagents | Tabs on the right, when an agent uses them |
| Timings | The **Timeline** tab |

Code is highlighted and can be selected:

```python
from sewana import serve

serve(my_agent)  # LangGraph, PydanticAI, CrewAI, LlamaIndex, ...
```

> To connect your own agent, press **+** next to *AGENTS*.
";
const FILES: &str = "I'm scripted, so I can't open files. A real agent receives them with your message, and \
needs a model that can read them.";
const INTRO: &str = "I'm the built-in **demo agent**. My answers are scripted, so I only know a few things:

- **Research Bangkok's canals**: a plan, two subagents and a report file
- **Delete the old report**: an action that waits for your approval
- **Show me tables and code**: how answers look

To use a real agent, press **+** next to *AGENTS*, or read the \
[quick start](https://kfuangsung.github.io/sewana/quickstart.html).
";

/// Start a run. It plays out in the background until it ends or its handle is cancelled.
pub fn run(input: RunAgentInput, cx: &App) -> RunHandle {
    let (tx, rx) = async_channel::unbounded();
    let handle = RunHandle::detached(input.run_id.clone(), rx);
    let cancelled = handle.cancel_flag();
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            for (wait, event) in script(&input) {
                if !wait.is_zero() {
                    executor.timer(wait).await;
                }
                if cancelled() {
                    let _ = tx.send(RunUpdate::Failed(TransportError::Cancelled)).await;
                    return;
                }
                if tx.send(RunUpdate::Event(event)).await.is_err() {
                    return;
                }
            }
            let _ = tx.send(RunUpdate::Done).await;
        })
        .detach();
    handle
}

fn script(input: &RunAgentInput) -> Vec<(Duration, Event)> {
    let mut s = Script::new(input);
    s.event(0, json!({"type": "RUN_STARTED", "threadId": input.thread_id, "runId": input.run_id}));
    if let Some(answer) = input.resume.iter().flatten().next() {
        let approved = answer.payload.as_ref().is_some_and(|p| p["approved"] == true);
        s.after_approval(&answer.interrupt_id, approved);
        s.finish(None);
        return s.steps;
    }
    let asked = input.messages.iter().rev().find_map(|m| match m {
        Message::User(user) => Some(&user.content),
        _ => None,
    });
    if let Some(UserContent::Parts(_)) = asked {
        s.say(FILES);
        s.finish(None);
        return s.steps;
    }
    let asked = asked.map(|content| content.text().to_lowercase()).unwrap_or_default();
    let about = |words: &[&str]| words.iter().any(|w| asked.contains(w));
    if about(&["delete", "remove", "approv"]) {
        let interrupt = s.ask_to_delete();
        s.finish(Some(interrupt));
    } else {
        if about(&["table", "code", "markdown"]) {
            s.say(RICH_TEXT);
        } else if about(&["canal", "research", "report", "plan", "subagent"]) {
            s.research();
        } else {
            s.say(INTRO);
        }
        s.finish(None);
    }
    s.steps
}

/// Builds the events of one run, each with the pause before it.
struct Script {
    steps: Vec<(Duration, Event)>,
    thread_id: String,
    run_id: String,
    /// The shared state, carried from run to run by the app.
    state: Value,
    ids: usize,
}

impl Script {
    fn new(input: &RunAgentInput) -> Self {
        let state = if input.state.is_object() { input.state.clone() } else { json!({}) };
        Script {
            steps: Vec::new(),
            thread_id: input.thread_id.clone(),
            run_id: input.run_id.clone(),
            state,
            ids: 0,
        }
    }

    fn id(&mut self, kind: &str) -> String {
        self.ids += 1;
        format!("{kind}-{}-{}", self.run_id, self.ids)
    }

    fn event(&mut self, wait_ms: u64, event: Value) {
        match serde_json::from_value(event) {
            Ok(event) => self.steps.push((Duration::from_millis(wait_ms), event)),
            Err(error) => debug_assert!(false, "bad demo event: {error}"),
        }
    }

    fn finish(&mut self, interrupt: Option<Value>) {
        let mut event = json!({"type": "RUN_FINISHED", "threadId": self.thread_id, "runId": self.run_id});
        if let Some(interrupt) = interrupt {
            event["outcome"] = json!({"type": "interrupt", "interrupts": [interrupt]});
        }
        self.event(50, event);
    }

    /// Stream `text` word by word, optionally as a subagent.
    fn stream(&mut self, text: &str, subagent: Option<&str>) {
        let id = self.id("msg");
        let of = |mut event: Value| {
            if let Some(run) = subagent {
                event["subagentRunId"] = json!(run);
            }
            event
        };
        self.event(350, of(json!({"type": "TEXT_MESSAGE_START", "messageId": id, "role": "assistant"})));
        for word in text.split_inclusive(' ') {
            self.event(22, of(json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": id, "delta": word})));
        }
        self.event(0, of(json!({"type": "TEXT_MESSAGE_END", "messageId": id})));
    }

    fn say(&mut self, text: &str) {
        self.step("model", |s| s.stream(text, None));
    }

    fn step(&mut self, name: &str, body: impl FnOnce(&mut Self)) {
        self.event(0, json!({"type": "STEP_STARTED", "stepName": name}));
        body(self);
        self.event(0, json!({"type": "STEP_FINISHED", "stepName": name}));
    }

    /// The model calls a tool; returns the call's id.
    fn call(&mut self, tool: &str, args: Value) -> String {
        let id = self.id("call");
        self.step("model", |s| {
            s.event(500, json!({"type": "TOOL_CALL_START", "toolCallId": id, "toolCallName": tool}));
            s.event(80, json!({"type": "TOOL_CALL_ARGS", "toolCallId": id, "delta": args.to_string()}));
            s.event(80, json!({"type": "TOOL_CALL_END", "toolCallId": id}));
        });
        id
    }

    fn result(&mut self, call: &str, content: &str) {
        let id = self.id("result");
        self.event(
            350,
            json!({"type": "TOOL_CALL_RESULT", "messageId": id, "toolCallId": call, "role": "tool", "content": content}),
        );
    }

    fn share_state(&mut self) {
        self.event(0, json!({"type": "STATE_SNAPSHOT", "snapshot": self.state}));
    }

    fn plan(&mut self, statuses: [&str; 3]) {
        let tasks = ["Look into the canals' history", "Find out how they are used today", "Write the report"];
        let todos: Vec<Value> =
            tasks.iter().zip(statuses).map(|(t, s)| json!({"content": t, "status": s})).collect();
        let call = self.call("write_todos", json!({"todos": todos}));
        self.state["todos"] = json!(todos);
        self.result(&call, "Updated the plan.");
        self.share_state();
    }

    fn delegate(&mut self, task: &str, answer: &str) {
        let name = "researcher";
        let call = self.call("task", json!({"description": task, "subagent_type": name}));
        let run = self.id("subagent");
        self.event(
            200,
            json!({"type": "SUBAGENT_STARTED", "subagentRunId": run, "name": name, "description": task, "parentToolCallId": call}),
        );
        self.stream(answer, Some(&run));
        self.event(0, json!({"type": "SUBAGENT_FINISHED", "subagentRunId": run, "result": answer}));
        self.result(&call, answer);
    }

    fn research(&mut self) {
        self.plan(["in_progress", "pending", "pending"]);
        self.delegate(
            "Summarise the history of Bangkok's canals.",
            "Canals were Bangkok's main streets in the 19th century, which earned it the name \"Venice of the \
             East\". Most were filled in for roads during the 20th century.",
        );
        self.plan(["completed", "in_progress", "pending"]);
        self.delegate(
            "How are the remaining canals used today?",
            "Khlong Saen Saep runs a commuter boat service, and Thonburi's canals keep floating markets and \
             stilt houses alive.",
        );
        let call = self.call("write_file", json!({"file_path": REPORT_PATH, "content": REPORT}));
        self.state["files"][REPORT_PATH] = json!({"content": REPORT});
        self.result(&call, "Wrote /report.md.");
        self.share_state();
        self.plan(["completed", "completed", "completed"]);
        self.say(
            "Two subagents looked into the canals' **history** and their **use today**.\n\n\
             | Then | Now |\n| --- | --- |\n\
             | The city's main streets | Commuter boats on Khlong Saen Saep |\n\
             | Most filled in for roads | Floating markets in Thonburi |\n\n\
             The report is in the **Files** tab. Next, ask me to *delete the report* to see an approval.\n",
        );
    }

    /// Call a tool that needs approval; returns the interrupt that ends the run.
    fn ask_to_delete(&mut self) -> Value {
        if self.state["files"][REPORT_PATH].is_null() {
            // Asked first: there has to be a report to delete.
            self.state["files"][REPORT_PATH] = json!({"content": REPORT});
            self.share_state();
        }
        let call = self.call("delete_file", json!({"path": REPORT_PATH}));
        // The answer comes back with this id, which says what it is about.
        json!({"id": call, "toolCallId": call, "reason": "tool_call", "message": "Delete /report.md?"})
    }

    fn after_approval(&mut self, call: &str, approved: bool) {
        if approved {
            if let Some(files) = self.state["files"].as_object_mut() {
                files.remove(REPORT_PATH);
            }
            self.result(call, "Deleted /report.md.");
            self.share_state();
            self.say(
                "Done: `/report.md` is gone (it only existed in this demo). Your agents wait like this \
                 whenever they ask for approval.\n",
            );
        } else {
            self.result(call, "The user rejected this.");
            self.say("Understood, I left `/report.md` alone.\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sewana_core::ResumeEntry;
    use sewana_store::Thread;

    /// Play a run on `thread`, as the app would.
    fn play(thread: &mut Thread, input: &RunAgentInput) {
        for (_, event) in script(input) {
            thread.apply_at(&event, None);
        }
        assert!(thread.issues.is_empty(), "{:?}", thread.issues);
        assert!(!thread.is_running());
    }

    fn ask(thread: &mut Thread, text: &str) {
        let run = format!("run-{}", thread.messages.len());
        thread.add_user_message(format!("user-{run}"), text);
        let input = thread.next_input(run, Vec::new(), Vec::new());
        play(thread, &input);
    }

    #[test]
    fn every_suggestion_shows_what_it_promises() {
        let mut thread = Thread::new("t");
        ask(&mut thread, SUGGESTIONS[0]);
        assert!(thread.state["files"][REPORT_PATH].is_object());
        assert!(
            thread.state["todos"].as_array().is_some_and(|t| t.iter().all(|t| t["status"] == "completed"))
        );
        assert!(thread.transcript().contains("Venice of the East"));
        ask(&mut thread, SUGGESTIONS[2]);
        assert!(thread.transcript().contains("from sewana import serve"));
        ask(&mut thread, "What's the meaning of life?");
        assert!(thread.transcript().contains("My answers are scripted"));
    }

    #[test]
    fn files_get_an_honest_answer() {
        let mut thread = Thread::new("t");
        let attachments = vec![sewana_store::Attachment::new("plan.md", b"delete the report").expect("text")];
        thread.add_user_message("u", sewana_store::UserInput { text: String::new(), attachments });
        let input = thread.next_input("r", Vec::new(), Vec::new());
        play(&mut thread, &input);
        assert!(thread.transcript().contains("can't open files"));
        assert!(thread.pending_interrupts().is_empty());
    }

    #[test]
    fn deleting_waits_for_an_answer() {
        for approved in [true, false] {
            let mut thread = Thread::new("t");
            ask(&mut thread, SUGGESTIONS[1]);
            let [interrupt] = thread.pending_interrupts() else {
                panic!("{:?}", thread.pending_interrupts())
            };
            let answer = ResumeEntry::resolved(interrupt.id.clone(), json!({"approved": approved}));
            assert!(thread.state["files"][REPORT_PATH].is_object());
            let input = thread.resume_input("run-answer", vec![answer]);
            play(&mut thread, &input);
            assert!(thread.pending_interrupts().is_empty());
            assert_eq!(thread.state["files"][REPORT_PATH].is_null(), approved);
        }
    }
}

//! A plain-text rendering of a thread: what the user would see, in order.
//!
//! Used for snapshot tests (replaying golden streams) and `sewana tail --transcript`.

use std::fmt::Write as _;

use serde_json::Value;

use crate::thread::{Role, RunStatus, SubagentStatus, Thread, ToolCallStatus};

/// Keys of framework state that duplicate the conversation or carry plumbing.
/// (LangGraph keeps `messages`; CrewAI flows keep `messages` and a `copilotkit` block.)
const HIDDEN_STATE_KEYS: &[&str] = &["messages", "tools", "copilotkit"];

impl Thread {
    pub fn transcript(&self) -> String {
        let mut out = String::new();
        for run in &self.runs {
            let status = match &run.status {
                RunStatus::Running => "running".to_string(),
                RunStatus::Succeeded => "succeeded".to_string(),
                RunStatus::Interrupted => format!("interrupted ({} pending)", run.interrupts.len()),
                RunStatus::Cancelled => "cancelled".to_string(),
                RunStatus::Failed { message, code } => {
                    format!(
                        "failed: {message}{}",
                        code.as_ref().map(|c| format!(" [{c}]")).unwrap_or_default()
                    )
                }
            };
            let steps: Vec<String> = run
                .steps
                .iter()
                .map(|s| match &s.subagent_run_id {
                    Some(sub) => format!("{}@{sub}", s.name),
                    None => s.name.clone(),
                })
                .collect();
            let _ = writeln!(out, "run {}: {status}", run.id);
            if !steps.is_empty() {
                let _ = writeln!(out, "  steps: {}", steps.join(" > "));
            }
            for interrupt in &run.interrupts {
                let _ = writeln!(
                    out,
                    "  interrupt {} ({}){}{}",
                    interrupt.id,
                    interrupt.reason,
                    interrupt.tool_call_id.as_ref().map(|c| format!(" on {c}")).unwrap_or_default(),
                    interrupt.message.as_ref().map(|m| format!(": {m}")).unwrap_or_default(),
                );
            }
        }
        out.push('\n');
        for m in self.main_messages() {
            self.write_message(&mut out, m, "");
        }
        if !self.subagents.is_empty() {
            out.push('\n');
            for s in &self.subagents {
                let status = match &s.status {
                    SubagentStatus::Running => "running".to_string(),
                    SubagentStatus::Succeeded => "succeeded".to_string(),
                    SubagentStatus::Suspended => "suspended".to_string(),
                    SubagentStatus::Failed { message } => format!("failed: {message}"),
                };
                let parent = s.parent_tool_call_id.as_ref().map(|p| format!(" via {p}")).unwrap_or_default();
                let _ = writeln!(out, "subagent {} {}{parent}: {status}", s.id, s.name);
                for m in self.subagent_messages(&s.id) {
                    self.write_message(&mut out, m, "  ");
                }
            }
        }
        let state = visible_state(&self.state);
        if !state.as_object().is_some_and(|o| o.is_empty()) {
            let _ = writeln!(out, "\nstate: {}", serde_json::to_string_pretty(&state).unwrap_or_default());
        }
        if !self.issues.is_empty() {
            out.push('\n');
            for issue in &self.issues {
                let _ = writeln!(out, "issue #{} {}: {}", issue.seq, issue.event_type, issue.message);
            }
        }
        out
    }

    fn write_message(&self, out: &mut String, m: &crate::thread::ChatMessage, pad: &str) {
        if m.role == Role::Assistant && m.is_empty() {
            return;
        }
        let who = match &m.subagent_run_id {
            Some(sub) => format!("{:?}@{sub}", m.role).to_lowercase(),
            None => format!("{:?}", m.role).to_lowercase(),
        };
        let target = m.tool_call_id.as_ref().map(|c| format!(" -> {c}")).unwrap_or_default();
        let text = m.content.trim_end();
        if text.is_empty() {
            let _ = writeln!(out, "{pad}[{who} {}{target}]", m.id);
        } else {
            let _ = writeln!(out, "{pad}[{who} {}{target}] {}", m.id, indent(text));
        }
        if let Some((kind, content)) = &m.activity {
            let _ = writeln!(out, "{pad}  activity {kind}: {content}");
        }
        for id in &m.tool_call_ids {
            let Some(call) = self.tool_call(id) else {
                let _ = writeln!(out, "{pad}  tool call {id} (missing)");
                continue;
            };
            let args =
                call.parsed_args().map_or_else(|| format!("{} (invalid JSON)", call.args), |v| v.to_string());
            let status = match call.status {
                ToolCallStatus::Streaming => "streaming",
                ToolCallStatus::Called => "called",
                ToolCallStatus::AwaitingApproval => "awaiting approval",
                ToolCallStatus::AwaitingClient => "awaiting client",
                ToolCallStatus::Completed => "completed",
                ToolCallStatus::Abandoned => "abandoned",
            };
            let spawned = call.spawned_subagent.as_ref().map(|s| format!(" spawned {s}")).unwrap_or_default();
            let _ = writeln!(out, "{pad}  tool {} {}({args}): {status}{spawned}", call.id, call.name);
        }
    }
}

/// Shared state without the keys that only mirror the conversation.
pub fn visible_state(state: &Value) -> Value {
    match state {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, _)| !HIDDEN_STATE_KEYS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn indent(text: &str) -> String {
    text.replace('\n', "\n    ")
}

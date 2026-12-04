//! What an agent actually does, learned from its events rather than assumed.
//!
//! The UI uses this to hide panels an agent never feeds (no StatePanel for an agent that
//! never sends state), and `docs/capabilities.md` is generated from the golden streams
//! with the same logic.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sewana_core::{Event, RunOutcome};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub text_streaming: bool,
    pub tool_calls: bool,
    pub tool_results: bool,
    pub state_snapshot: bool,
    pub state_delta: bool,
    pub messages_snapshot: bool,
    pub steps: bool,
    /// The agent paused for the user (`RUN_FINISHED` with an interrupt outcome).
    pub interrupts: bool,
    /// The agent asked the client to run a frontend tool.
    pub frontend_tools: bool,
    pub subagents: bool,
    pub reasoning: bool,
    pub activities: bool,
    /// Every event type seen, including ones this client does not know.
    pub seen: BTreeSet<String>,
}

impl Capabilities {
    pub fn observe(&mut self, event: &Event) {
        if !self.seen.contains(event.type_name()) {
            self.seen.insert(event.type_name().to_string());
        }
        match event {
            Event::TextMessageContent(_) | Event::TextMessageChunk(_) => self.text_streaming = true,
            Event::ToolCallStart(_) | Event::ToolCallChunk(_) => self.tool_calls = true,
            Event::ToolCallResult(_) => self.tool_results = true,
            Event::StateSnapshot(_) => self.state_snapshot = true,
            Event::StateDelta(_) => self.state_delta = true,
            Event::MessagesSnapshot(_) => self.messages_snapshot = true,
            Event::StepStarted(_) => self.steps = true,
            Event::RunFinished(e) => match &e.outcome {
                Some(RunOutcome::Interrupt { .. }) => self.interrupts = true,
                Some(RunOutcome::Success { pending_tool_call_ids: Some(ids) }) if !ids.is_empty() => {
                    self.frontend_tools = true;
                }
                _ => {}
            },
            Event::SubagentStarted(_) => self.subagents = true,
            Event::ReasoningMessageContent(_) | Event::ReasoningMessageChunk(_) => self.reasoning = true,
            Event::ActivitySnapshot(_) | Event::ActivityDelta(_) => self.activities = true,
            _ => {}
        }
    }

    /// Shared state of any kind.
    pub fn state(&self) -> bool {
        self.state_snapshot || self.state_delta
    }

    /// Event types outside AG-UI 1.0 as this crate knows it.
    pub fn unknown_types(&self) -> impl Iterator<Item = &str> {
        self.seen.iter().map(String::as_str).filter(|t| !Event::KNOWN_TYPES.contains(t))
    }

    /// Merge what another stream showed (e.g. all runs of an agent).
    pub fn merge(&mut self, other: &Capabilities) {
        self.text_streaming |= other.text_streaming;
        self.tool_calls |= other.tool_calls;
        self.tool_results |= other.tool_results;
        self.state_snapshot |= other.state_snapshot;
        self.state_delta |= other.state_delta;
        self.messages_snapshot |= other.messages_snapshot;
        self.steps |= other.steps;
        self.interrupts |= other.interrupts;
        self.frontend_tools |= other.frontend_tools;
        self.subagents |= other.subagents;
        self.reasoning |= other.reasoning;
        self.activities |= other.activities;
        self.seen.extend(other.seen.iter().cloned());
    }
}

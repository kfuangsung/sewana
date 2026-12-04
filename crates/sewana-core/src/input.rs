//! `RunAgentInput`: what a client sends to start (or resume) a run.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::messages::Message;

/// The body of a run request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunAgentInput {
    pub thread_id: String,
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_run_id: Option<String>,
    /// The client's copy of the shared state.
    #[serde(default)]
    pub state: Value,
    pub messages: Vec<Message>,
    /// Frontend tools the agent may call; the client executes them.
    #[serde(default)]
    pub tools: Vec<Tool>,
    #[serde(default)]
    pub context: Vec<Context>,
    #[serde(default)]
    pub forwarded_props: Value,
    /// Answers to the interrupts that paused the previous run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<Vec<ResumeEntry>>,
}

impl RunAgentInput {
    /// A minimal input for `thread_id` with `messages`; state and props are empty objects.
    pub fn new(thread_id: impl Into<String>, run_id: impl Into<String>, messages: Vec<Message>) -> Self {
        RunAgentInput {
            thread_id: thread_id.into(),
            run_id: run_id.into(),
            protocol_version: Some(crate::PROTOCOL_VERSION.into()),
            parent_run_id: None,
            state: Value::Object(Map::new()),
            messages,
            tools: Vec::new(),
            context: Vec::new(),
            forwarded_props: Value::Object(Map::new()),
            resume: None,
        }
    }
}

/// A tool the client offers the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Map<String, Value>>,
}

/// A piece of context the client shares with the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Context {
    pub description: String,
    pub value: String,
}

/// The user's answer to one interrupt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeEntry {
    pub interrupt_id: String,
    /// `resolved` (answered) or `cancelled` (dismissed).
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Map<String, Value>>,
}

impl ResumeEntry {
    pub fn resolved(interrupt_id: impl Into<String>, payload: Value) -> Self {
        ResumeEntry {
            interrupt_id: interrupt_id.into(),
            status: "resolved".into(),
            payload: Some(payload),
            metadata: None,
        }
    }

    pub fn cancelled(interrupt_id: impl Into<String>) -> Self {
        ResumeEntry {
            interrupt_id: interrupt_id.into(),
            status: "cancelled".into(),
            payload: None,
            metadata: None,
        }
    }
}

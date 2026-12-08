//! AG-UI 1.0 events.
//!
//! Every event is a JSON object with a `"type"` tag in `SCREAMING_SNAKE_CASE` and
//! camelCase fields. [`Event`] covers the whole 1.0 event set; any other `type`
//! (a newer protocol, the retired `THINKING_*` events, a vendor extension)
//! deserializes to [`Event::Unknown`] instead of failing, so a client keeps
//! working when an agent is newer than it is.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::input::RunAgentInput;
use crate::messages::{Message, ToolContent};

/// Fields every event may carry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventMeta {
    /// Milliseconds since the Unix epoch, when the producer set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<i64>,
    /// The framework's original event, when the producer forwards it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_event: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Map<String, Value>>,
}

macro_rules! event_struct {
    (
        $(#[$doc:meta])*
        $name:ident { $( $(#[$fdoc:meta])* $field:ident : $ty:ty ),* $(,)? }
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name {
            $( $(#[$fdoc])* pub $field: $ty, )*
            #[serde(flatten)]
            pub meta: EventMeta,
        }
    };
}

/// Optional field helper: absent and `null` both read as `None`, `None` is not written.
macro_rules! opt {
    ($ty:ty) => { Option<$ty> };
}

event_struct! {
    /// A run began. Always the first event of a run.
    RunStarted {
        thread_id: String,
        run_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        protocol_version: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_run_id: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input: opt!(Box<RunAgentInput>),
    }
}

event_struct! {
    /// A run ended normally. `outcome` says whether it succeeded, is waiting on
    /// the user (interrupt), or was cancelled; older producers omit it.
    RunFinished {
        thread_id: String,
        run_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: opt!(Value),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: opt!(RunOutcome),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: opt!(Vec<TokenUsage>),
    }
}

event_struct! {
    /// A run failed. Terminal, like [`RunFinished`].
    RunError {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: opt!(Vec<TokenUsage>),
    }
}

event_struct! {
    StepStarted {
        step_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    StepFinished {
        step_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    TextMessageStart {
        message_id: String,
        /// `assistant` unless stated otherwise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    TextMessageContent {
        message_id: String,
        delta: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    TextMessageEnd {
        message_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    /// Shorthand for start + content (+ implicit end): every field optional.
    TextMessageChunk {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ToolCallStart {
        tool_call_id: String,
        tool_call_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_message_id: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    /// A fragment of the tool call's JSON arguments.
    ToolCallArgs {
        tool_call_id: String,
        delta: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ToolCallEnd {
        tool_call_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ToolCallChunk {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_call_id: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_call_name: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_message_id: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    /// The tool's output, as a tool message with its own id.
    ToolCallResult {
        message_id: String,
        tool_call_id: String,
        content: ToolContent,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    /// The whole shared state; replaces the client's copy.
    StateSnapshot {
        snapshot: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    /// An RFC 6902 JSON Patch against the shared state.
    StateDelta {
        delta: Vec<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    /// The whole conversation; replaces the client's copy.
    MessagesSnapshot {
        messages: Vec<Message>,
    }
}

event_struct! {
    ActivitySnapshot {
        message_id: String,
        activity_type: String,
        content: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replace: opt!(bool),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ActivityDelta {
        message_id: String,
        activity_type: String,
        patch: Vec<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ReasoningStart {
        message_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ReasoningMessageStart {
        message_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ReasoningMessageContent {
        message_id: String,
        delta: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ReasoningMessageEnd {
        message_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ReasoningMessageChunk {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message_id: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ReasoningEnd {
        message_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    ReasoningEncryptedValue {
        subtype: String,
        entity_id: String,
        encrypted_value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    /// A delegated agent began work, usually inside a parent tool call (`task`).
    SubagentStarted {
        subagent_run_id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_subagent_run_id: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_tool_call_id: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_message_id: opt!(String),
    }
}

event_struct! {
    SubagentFinished {
        subagent_run_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: opt!(Value),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: opt!(SubagentOutcome),
    }
}

event_struct! {
    SubagentError {
        subagent_run_id: String,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: opt!(String),
    }
}

event_struct! {
    /// The framework's own event, passed through untouched.
    Raw {
        event: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: opt!(String),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

event_struct! {
    /// An application-defined event, e.g. `sewana.ready` on the stdio transport.
    Custom {
        name: String,
        #[serde(default)]
        value: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent_run_id: opt!(String),
    }
}

/// How a run ended (`RUN_FINISHED.outcome`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum RunOutcome {
    #[serde(rename_all = "camelCase")]
    Success {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pending_tool_call_ids: Option<Vec<String>>,
    },
    /// The run paused until the user answers every interrupt (resume with `RunAgentInput.resume`).
    Interrupt {
        interrupts: Vec<Interrupt>,
    },
    Cancelled,
    /// An outcome type newer than this client.
    #[serde(other)]
    Other,
}

/// How a subagent ended (`SUBAGENT_FINISHED.outcome`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SubagentOutcome {
    Success,
    #[serde(rename_all = "camelCase")]
    Suspended {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interrupt_ids: Option<Vec<String>>,
    },
    /// An outcome type newer than this client.
    #[serde(other)]
    Other,
}

/// A question the agent needs answered before it can continue (human in the loop).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Interrupt {
    pub id: String,
    /// Why the run paused, e.g. `tool_call` (approval) or `langgraph:interrupt`.
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The tool call waiting on this answer, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// JSON Schema of the answer the agent accepts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_run_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_input_tokens: Option<u64>,
}

macro_rules! events {
    ( $( $variant:ident = $tag:literal ),* $(,)? ) => {
        /// One AG-UI event.
        #[derive(Debug, Clone, PartialEq)]
        pub enum Event {
            $( $variant($variant), )*
            /// An event type this client does not know, kept verbatim.
            Unknown(Value),
        }

        impl Event {
            /// The wire `type` tag.
            pub fn type_name(&self) -> &str {
                match self {
                    $( Event::$variant(_) => $tag, )*
                    Event::Unknown(v) => v.get("type").and_then(Value::as_str).unwrap_or(""),
                }
            }

            /// Every event type this crate understands, as wire tags.
            pub const KNOWN_TYPES: &'static [&'static str] = &[ $( $tag, )* ];
        }

        impl Serialize for Event {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                match self {
                    $(
                        Event::$variant(inner) => {
                            let mut value = serde_json::to_value(inner).map_err(serde::ser::Error::custom)?;
                            if let Value::Object(map) = &mut value {
                                // `type` first reads better in logs and golden files.
                                let mut tagged = Map::with_capacity(map.len() + 1);
                                tagged.insert("type".into(), Value::String($tag.into()));
                                tagged.append(map);
                                return Value::Object(tagged).serialize(serializer);
                            }
                            Err(serde::ser::Error::custom("event did not serialize to an object"))
                        }
                    )*
                    Event::Unknown(value) => value.serialize(serializer),
                }
            }
        }

        impl<'de> Deserialize<'de> for Event {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = Value::deserialize(deserializer)?;
                let Some(tag) = value.get("type").and_then(Value::as_str) else {
                    return Err(D::Error::custom("AG-UI event without a string `type`"));
                };
                match tag {
                    $(
                        $tag => serde_json::from_value(value)
                            .map(Event::$variant)
                            .map_err(|e| D::Error::custom(format!("invalid {}: {e}", $tag))),
                    )*
                    _ => Ok(Event::Unknown(value)),
                }
            }
        }
    };
}

events! {
    RunStarted = "RUN_STARTED",
    RunFinished = "RUN_FINISHED",
    RunError = "RUN_ERROR",
    StepStarted = "STEP_STARTED",
    StepFinished = "STEP_FINISHED",
    TextMessageStart = "TEXT_MESSAGE_START",
    TextMessageContent = "TEXT_MESSAGE_CONTENT",
    TextMessageEnd = "TEXT_MESSAGE_END",
    TextMessageChunk = "TEXT_MESSAGE_CHUNK",
    ToolCallStart = "TOOL_CALL_START",
    ToolCallArgs = "TOOL_CALL_ARGS",
    ToolCallEnd = "TOOL_CALL_END",
    ToolCallChunk = "TOOL_CALL_CHUNK",
    ToolCallResult = "TOOL_CALL_RESULT",
    StateSnapshot = "STATE_SNAPSHOT",
    StateDelta = "STATE_DELTA",
    MessagesSnapshot = "MESSAGES_SNAPSHOT",
    ActivitySnapshot = "ACTIVITY_SNAPSHOT",
    ActivityDelta = "ACTIVITY_DELTA",
    ReasoningStart = "REASONING_START",
    ReasoningMessageStart = "REASONING_MESSAGE_START",
    ReasoningMessageContent = "REASONING_MESSAGE_CONTENT",
    ReasoningMessageEnd = "REASONING_MESSAGE_END",
    ReasoningMessageChunk = "REASONING_MESSAGE_CHUNK",
    ReasoningEnd = "REASONING_END",
    ReasoningEncryptedValue = "REASONING_ENCRYPTED_VALUE",
    SubagentStarted = "SUBAGENT_STARTED",
    SubagentFinished = "SUBAGENT_FINISHED",
    SubagentError = "SUBAGENT_ERROR",
    Raw = "RAW",
    Custom = "CUSTOM",
}

impl Event {
    /// Parse one event from JSON text (an SSE `data:` payload or a stdio line).
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// Compact JSON, the form the wire uses.
    pub fn to_json(&self) -> String {
        // Serializing owned JSON values into a String cannot fail.
        serde_json::to_string(self).unwrap_or_default()
    }

    /// `RUN_FINISHED` or `RUN_ERROR`: nothing follows in this run.
    pub fn is_terminal(&self) -> bool {
        matches!(self, Event::RunFinished(_) | Event::RunError(_))
    }

    /// The subagent this event belongs to, if any.
    pub fn subagent_run_id(&self) -> Option<&str> {
        match self {
            Event::StepStarted(e) => e.subagent_run_id.as_deref(),
            Event::StepFinished(e) => e.subagent_run_id.as_deref(),
            Event::TextMessageStart(e) => e.subagent_run_id.as_deref(),
            Event::TextMessageContent(e) => e.subagent_run_id.as_deref(),
            Event::TextMessageEnd(e) => e.subagent_run_id.as_deref(),
            Event::TextMessageChunk(e) => e.subagent_run_id.as_deref(),
            Event::ToolCallStart(e) => e.subagent_run_id.as_deref(),
            Event::ToolCallArgs(e) => e.subagent_run_id.as_deref(),
            Event::ToolCallEnd(e) => e.subagent_run_id.as_deref(),
            Event::ToolCallChunk(e) => e.subagent_run_id.as_deref(),
            Event::ToolCallResult(e) => e.subagent_run_id.as_deref(),
            Event::StateSnapshot(e) => e.subagent_run_id.as_deref(),
            Event::StateDelta(e) => e.subagent_run_id.as_deref(),
            Event::ActivitySnapshot(e) => e.subagent_run_id.as_deref(),
            Event::ActivityDelta(e) => e.subagent_run_id.as_deref(),
            Event::ReasoningStart(e) => e.subagent_run_id.as_deref(),
            Event::ReasoningMessageStart(e) => e.subagent_run_id.as_deref(),
            Event::ReasoningMessageContent(e) => e.subagent_run_id.as_deref(),
            Event::ReasoningMessageEnd(e) => e.subagent_run_id.as_deref(),
            Event::ReasoningMessageChunk(e) => e.subagent_run_id.as_deref(),
            Event::ReasoningEnd(e) => e.subagent_run_id.as_deref(),
            Event::ReasoningEncryptedValue(e) => e.subagent_run_id.as_deref(),
            Event::SubagentStarted(e) => Some(&e.subagent_run_id),
            Event::SubagentFinished(e) => Some(&e.subagent_run_id),
            Event::SubagentError(e) => Some(&e.subagent_run_id),
            Event::Raw(e) => e.subagent_run_id.as_deref(),
            Event::Custom(e) => e.subagent_run_id.as_deref(),
            Event::RunStarted(_)
            | Event::RunFinished(_)
            | Event::RunError(_)
            | Event::MessagesSnapshot(_)
            | Event::Unknown(_) => None,
        }
    }
}

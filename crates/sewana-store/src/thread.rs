//! The thread model the UI renders: messages, tool calls, runs, steps, subagents and state.
//!
//! A [`Thread`] only changes through [`Thread::apply`] (agent events, see `reducer.rs`) and a
//! few local actions such as [`Thread::add_user_message`]. Every entity carries a
//! `revision` that bumps whenever it changes, so views can cache rendered output.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sewana_core::{
    AssistantMessage, Context, Interrupt, Message, MessageExtra, ReasoningMessage, ResumeEntry,
    RunAgentInput, TextMessage, TokenUsage, Tool, ToolCall, ToolContent, ToolMessage, UserMessage,
};

use crate::{
    attachment::{Attachment, Media, UserInput, user_content},
    capabilities::Capabilities,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    System,
    Developer,
    Tool,
    Reasoning,
    Activity,
}

impl Role {
    pub fn parse(role: Option<&str>) -> Role {
        match role {
            Some("user") => Role::User,
            Some("system") => Role::System,
            Some("developer") => Role::Developer,
            Some("tool") => Role::Tool,
            Some("reasoning") => Role::Reasoning,
            Some("activity") => Role::Activity,
            _ => Role::Assistant,
        }
    }
}

/// A message as the UI sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub role: Role,
    pub content: String,
    /// Files the user sent with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Tool calls this assistant message made, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_call_ids: Vec<String>,
    /// For tool messages: the call this message answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// For activity messages: `(activity_type, content)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity: Option<(String, Value)>,
    /// Still receiving deltas.
    pub streaming: bool,
    /// Set when a subagent, not the main agent, produced this message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent_run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(skip)]
    pub revision: u64,
}

impl ChatMessage {
    pub fn new(id: impl Into<String>, role: Role) -> Self {
        ChatMessage {
            id: id.into(),
            role,
            content: String::new(),
            attachments: Vec::new(),
            name: None,
            tool_call_ids: Vec::new(),
            tool_call_id: None,
            activity: None,
            streaming: false,
            subagent_run_id: None,
            run_id: None,
            revision: 0,
        }
    }

    /// Nothing to show: no text, no files, no tool calls, no activity (PydanticAI opens one before
    /// every tool call).
    pub fn is_empty(&self) -> bool {
        self.content.trim().is_empty()
            && self.attachments.is_empty()
            && self.tool_call_ids.is_empty()
            && self.activity.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallStatus {
    /// Arguments are still streaming.
    Streaming,
    /// Fully called; waiting for the result.
    Called,
    /// Paused: the user must approve or answer before the agent continues.
    AwaitingApproval,
    /// A frontend tool: the client must run it and send the result.
    AwaitingClient,
    Completed,
    /// The run ended (error or cancel) before a result arrived.
    Abandoned,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallState {
    pub id: String,
    pub name: String,
    /// JSON arguments exactly as streamed (may be partial while streaming).
    pub args: String,
    pub status: ToolCallStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent_run_id: Option<String>,
    /// The subagent this call spawned (Deep Agents' `task` tool).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spawned_subagent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub started: Stamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<Stamp>,
    #[serde(skip)]
    pub revision: u64,
    /// Args from before a re-announced start, restored if the agent does not resend them.
    #[serde(skip)]
    pub(crate) args_before_restart: Option<String>,
}

impl ToolCallState {
    /// The arguments as JSON, once they parse.
    pub fn parsed_args(&self) -> Option<Value> {
        if self.args.trim().is_empty() {
            return Some(Value::Object(Map::new()));
        }
        serde_json::from_str(&self.args).ok()
    }

    pub fn is_open(&self) -> bool {
        matches!(
            self.status,
            ToolCallStatus::Streaming | ToolCallStatus::Called | ToolCallStatus::AwaitingApproval
        )
    }
}

/// When something happened: the event's position in the thread, and the wall-clock time
/// the client received it (when known), for timelines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub seq: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Succeeded,
    /// Waiting on the user: see [`RunState::interrupts`].
    Interrupted,
    Cancelled,
    Failed {
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepState {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent_run_id: Option<String>,
    pub started: Stamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<Stamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunState {
    pub id: String,
    pub status: RunStatus,
    pub steps: Vec<StepState>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub interrupts: Vec<Interrupt>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub usage: Vec<TokenUsage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    pub started: Stamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<Stamp>,
}

impl RunState {
    pub fn is_running(&self) -> bool {
        self.status == RunStatus::Running
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SubagentStatus {
    Running,
    Succeeded,
    Suspended,
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubagentState {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_subagent_run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_tool_call_id: Option<String>,
    pub status: SubagentStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Value>,
    pub started: Stamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<Stamp>,
    #[serde(skip)]
    pub revision: u64,
}

/// Something in the stream that broke the protocol. The reducer records it and moves on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub seq: u64,
    pub event_type: String,
    pub message: String,
}

/// One conversation with one agent.
#[derive(Debug, Clone, Default)]
pub struct Thread {
    pub id: String,
    pub messages: Vec<ChatMessage>,
    pub tool_calls: Vec<ToolCallState>,
    pub runs: Vec<RunState>,
    pub subagents: Vec<SubagentState>,
    /// The shared state, as of the last snapshot and deltas.
    pub state: Value,
    pub capabilities: Capabilities,
    pub issues: Vec<Issue>,
    /// Events applied so far.
    pub seq: u64,
    pub(crate) message_index: HashMap<String, usize>,
    pub(crate) tool_index: HashMap<String, usize>,
    pub(crate) subagent_index: HashMap<String, usize>,
    pub(crate) open_text_chunk: Option<String>,
    pub(crate) open_tool_chunk: Option<String>,
    pub(crate) open_reasoning_chunk: Option<String>,
    pub(crate) revision: u64,
}

impl Thread {
    pub fn new(id: impl Into<String>) -> Self {
        Thread { id: id.into(), state: Value::Object(Map::new()), ..Default::default() }
    }

    pub fn message(&self, id: &str) -> Option<&ChatMessage> {
        self.message_index.get(id).map(|&i| &self.messages[i])
    }

    pub fn tool_call(&self, id: &str) -> Option<&ToolCallState> {
        self.tool_index.get(id).map(|&i| &self.tool_calls[i])
    }

    pub fn subagent(&self, id: &str) -> Option<&SubagentState> {
        self.subagent_index.get(id).map(|&i| &self.subagents[i])
    }

    pub fn current_run(&self) -> Option<&RunState> {
        self.runs.last()
    }

    pub fn is_running(&self) -> bool {
        self.runs.last().is_some_and(RunState::is_running)
    }

    /// Interrupts the last run is waiting on (empty unless it ended interrupted).
    pub fn pending_interrupts(&self) -> &[Interrupt] {
        match self.runs.last() {
            Some(run) if run.status == RunStatus::Interrupted => &run.interrupts,
            _ => &[],
        }
    }

    /// Messages of the main conversation (not subagents'), in order.
    pub fn main_messages(&self) -> impl Iterator<Item = &ChatMessage> {
        self.messages.iter().filter(|m| m.subagent_run_id.is_none())
    }

    /// Messages a subagent produced, in order.
    pub fn subagent_messages<'a>(
        &'a self,
        subagent_run_id: &'a str,
    ) -> impl Iterator<Item = &'a ChatMessage> + 'a {
        self.messages.iter().filter(move |m| m.subagent_run_id.as_deref() == Some(subagent_run_id))
    }

    /// Add the user's message locally, before the run that answers it starts.
    pub fn add_user_message(&mut self, id: impl Into<String>, input: impl Into<UserInput>) {
        let input = input.into();
        let mut message = ChatMessage::new(id, Role::User);
        message.content = input.text;
        message.attachments = input.attachments;
        self.push_message(message);
    }

    /// The files in this chat.
    pub fn media(&self) -> Media {
        Media::new(self.messages.iter().map(|m| (m.id.as_str(), m.attachments.as_slice())))
    }

    /// A title for lists: the first user message, or the file it brought, shortened.
    pub fn derived_title(&self) -> Option<String> {
        let first = self.main_messages().find(|m| m.role == Role::User)?;
        let mut line = first.content.lines().next().unwrap_or("").trim();
        if let ("", Some(file)) = (line, first.attachments.first()) {
            line = &file.name;
        }
        if line.is_empty() {
            return None;
        }
        let mut title: String = line.chars().take(60).collect();
        if line.chars().count() > 60 {
            title.push('…');
        }
        Some(title)
    }

    /// The conversation as AG-UI messages, for the next `RunAgentInput`.
    ///
    /// Subagent messages stay out (they belong to the subagent), as do reasoning and activity
    /// messages and empty assistant placeholders.
    pub fn to_messages(&self) -> Vec<Message> {
        let mut out = Vec::with_capacity(self.messages.len());
        for m in self.main_messages() {
            let extra = MessageExtra::default();
            let message = match m.role {
                Role::User => Message::User(UserMessage {
                    id: m.id.clone(),
                    content: user_content(&m.content, &m.attachments),
                    name: m.name.clone(),
                    extra,
                }),
                Role::System => Message::System(TextMessage {
                    id: m.id.clone(),
                    content: m.content.clone(),
                    name: m.name.clone(),
                    extra,
                }),
                Role::Developer => Message::Developer(TextMessage {
                    id: m.id.clone(),
                    content: m.content.clone(),
                    name: m.name.clone(),
                    extra,
                }),
                Role::Assistant => {
                    if m.is_empty() {
                        continue;
                    }
                    let tool_calls: Vec<ToolCall> = m
                        .tool_call_ids
                        .iter()
                        .filter_map(|id| self.tool_call(id))
                        .map(|tc| {
                            let args =
                                if tc.args.trim().is_empty() { "{}".to_string() } else { tc.args.clone() };
                            ToolCall::function(&tc.id, &tc.name, args)
                        })
                        .collect();
                    Message::Assistant(AssistantMessage {
                        id: m.id.clone(),
                        content: (!m.content.is_empty()).then(|| m.content.clone()),
                        name: m.name.clone(),
                        tool_calls: (!tool_calls.is_empty()).then_some(tool_calls),
                        extra,
                    })
                }
                Role::Tool => Message::Tool(ToolMessage {
                    id: m.id.clone(),
                    tool_call_id: m.tool_call_id.clone().unwrap_or_default(),
                    content: ToolContent::Text(m.content.clone()),
                    error: None,
                    extra,
                }),
                Role::Reasoning | Role::Activity => continue,
            };
            out.push(message);
        }
        out
    }

    /// Input for a new run on this thread.
    pub fn next_input(
        &self,
        run_id: impl Into<String>,
        tools: Vec<Tool>,
        context: Vec<Context>,
    ) -> RunAgentInput {
        let mut input = RunAgentInput::new(self.id.clone(), run_id, self.to_messages());
        input.state = self.state.clone();
        self.media().restore(&mut input.state);
        input.tools = tools;
        input.context = context;
        input
    }

    /// Input that answers the pending interrupts and resumes the run.
    pub fn resume_input(&self, run_id: impl Into<String>, answers: Vec<ResumeEntry>) -> RunAgentInput {
        let mut input = self.next_input(run_id, Vec::new(), Vec::new());
        input.resume = Some(answers);
        input
    }

    /// Reasoning text attached to the conversation (shown collapsed).
    pub fn reasoning_messages(&self) -> Vec<ReasoningMessage> {
        self.messages
            .iter()
            .filter(|m| m.role == Role::Reasoning)
            .map(|m| ReasoningMessage {
                id: m.id.clone(),
                content: m.content.clone(),
                extra: MessageExtra::default(),
            })
            .collect()
    }

    // ---- internal mutation helpers used by the reducer -------------------------------------

    pub(crate) fn next_revision(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    pub(crate) fn push_message(&mut self, mut message: ChatMessage) -> usize {
        message.revision = self.next_revision();
        let index = self.messages.len();
        self.message_index.insert(message.id.clone(), index);
        self.messages.push(message);
        index
    }

    pub(crate) fn message_mut(&mut self, id: &str) -> Option<&mut ChatMessage> {
        let revision = self.next_revision();
        let &i = self.message_index.get(id)?;
        let message = &mut self.messages[i];
        message.revision = revision;
        Some(message)
    }

    pub(crate) fn tool_call_mut(&mut self, id: &str) -> Option<&mut ToolCallState> {
        let revision = self.next_revision();
        let &i = self.tool_index.get(id)?;
        let call = &mut self.tool_calls[i];
        call.revision = revision;
        Some(call)
    }

    pub(crate) fn subagent_mut(&mut self, id: &str) -> Option<&mut SubagentState> {
        let revision = self.next_revision();
        let &i = self.subagent_index.get(id)?;
        let sub = &mut self.subagents[i];
        sub.revision = revision;
        Some(sub)
    }

    pub(crate) fn push_tool_call(&mut self, mut call: ToolCallState) {
        call.revision = self.next_revision();
        self.tool_index.insert(call.id.clone(), self.tool_calls.len());
        self.tool_calls.push(call);
    }

    pub(crate) fn push_subagent(&mut self, mut sub: SubagentState) {
        sub.revision = self.next_revision();
        self.subagent_index.insert(sub.id.clone(), self.subagents.len());
        self.subagents.push(sub);
    }

    pub(crate) fn reindex_messages(&mut self) {
        self.message_index = self.messages.iter().enumerate().map(|(i, m)| (m.id.clone(), i)).collect();
    }
}

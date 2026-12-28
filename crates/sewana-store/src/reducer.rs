//! The reducer: `Thread::apply(&Event)`.
//!
//! Pure and total: every event, however malformed or out of order, leaves the thread
//! consistent. Protocol violations become [`Issue`]s instead of panics, and the reducer
//! takes the most useful interpretation (content for an unknown message creates it).

use serde_json::Value;
use sewana_core::{Event, Interrupt, RunOutcome, SubagentOutcome, apply_patch};

use crate::attachment::read_user_content;
use crate::thread::{
    ChatMessage, Issue, Role, RunState, RunStatus, Stamp, StepState, SubagentState, SubagentStatus, Thread,
    ToolCallState, ToolCallStatus,
};

/// What one event changed, so a view can re-render only that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    None,
    /// A message was added or its text changed.
    Message(String),
    /// A tool call was added or changed (args, status, result).
    ToolCall(String),
    /// The whole message list was replaced (`MESSAGES_SNAPSHOT`).
    Messages,
    /// Shared state changed.
    State,
    /// A run started, ended, or changed step.
    Run(String),
    Subagent(String),
    /// An application event (`CUSTOM`) the app may act on.
    Custom(String),
    /// Nothing visible changed, but an [`Issue`] was recorded.
    Issue,
}

impl Thread {
    /// Apply an event received at an unknown time.
    pub fn apply(&mut self, event: &Event) -> Change {
        self.apply_at(event, None)
    }

    /// Apply an event received at `at_ms` (milliseconds since the epoch), for timelines.
    pub fn apply_at(&mut self, event: &Event, at_ms: Option<u64>) -> Change {
        self.seq += 1;
        self.capabilities.observe(event);
        let stamp = Stamp { seq: self.seq, at_ms };
        let issues_before = self.issues.len();
        let change = self.reduce(event, stamp);
        if change == Change::None && self.issues.len() > issues_before { Change::Issue } else { change }
    }

    fn issue(&mut self, event: &Event, message: impl Into<String>) {
        self.issues.push(Issue {
            seq: self.seq,
            event_type: event.type_name().to_string(),
            message: message.into(),
        });
    }

    fn running_run_id(&self) -> Option<String> {
        self.runs.last().filter(|r| r.is_running()).map(|r| r.id.clone())
    }

    fn reduce(&mut self, event: &Event, stamp: Stamp) -> Change {
        match event {
            // ---- runs and steps -------------------------------------------------------------
            Event::RunStarted(e) => {
                if let Some(prev) = self.running_run_id() {
                    self.issue(event, format!("run {} started before run {prev} finished", e.run_id));
                    self.end_run(
                        RunStatus::Failed { message: "superseded by a new run".into(), code: None },
                        stamp,
                    );
                }
                if self.id.is_empty() {
                    self.id = e.thread_id.clone();
                }
                self.runs.push(RunState {
                    id: e.run_id.clone(),
                    status: RunStatus::Running,
                    steps: Vec::new(),
                    interrupts: Vec::new(),
                    usage: Vec::new(),
                    result: None,
                    started: stamp,
                    finished: None,
                });
                // A resumed run answers the interrupts: those calls are running again.
                for call in &mut self.tool_calls {
                    if call.status == ToolCallStatus::AwaitingApproval {
                        call.status = ToolCallStatus::Called;
                    }
                }
                Change::Run(e.run_id.clone())
            }
            Event::RunFinished(e) => {
                if !self.runs.last().is_some_and(|r| r.is_running()) {
                    self.issue(event, "RUN_FINISHED without a running run");
                    return Change::Issue;
                }
                if self.runs.last().is_some_and(|r| r.id != e.run_id) {
                    self.issue(
                        event,
                        format!("RUN_FINISHED for run {} while another run is current", e.run_id),
                    );
                }
                let status = match &e.outcome {
                    Some(RunOutcome::Interrupt { interrupts }) => {
                        self.mark_awaiting_approval(interrupts);
                        RunStatus::Interrupted
                    }
                    Some(RunOutcome::Cancelled) => RunStatus::Cancelled,
                    Some(RunOutcome::Success { pending_tool_call_ids: Some(ids) }) => {
                        for id in ids {
                            if let Some(call) = self.tool_call_mut(id) {
                                call.status = ToolCallStatus::AwaitingClient;
                            }
                        }
                        RunStatus::Succeeded
                    }
                    _ => RunStatus::Succeeded,
                };
                if let Some(run) = self.runs.last_mut() {
                    if let Some(RunOutcome::Interrupt { interrupts }) = &e.outcome {
                        run.interrupts = interrupts.clone();
                    }
                    run.usage = e.usage.clone().unwrap_or_default();
                    run.result = e.result.clone();
                }
                let id = self.end_run(status, stamp);
                Change::Run(id)
            }
            Event::RunError(e) => {
                if !self.runs.last().is_some_and(|r| r.is_running()) {
                    // An error before RUN_STARTED (bad input, auth) still needs a run to show it.
                    self.runs.push(RunState {
                        id: format!("error-{}", self.seq),
                        status: RunStatus::Running,
                        steps: Vec::new(),
                        interrupts: Vec::new(),
                        usage: Vec::new(),
                        result: None,
                        started: stamp,
                        finished: None,
                    });
                }
                if let Some(run) = self.runs.last_mut() {
                    run.usage = e.usage.clone().unwrap_or_default();
                }
                let id = self
                    .end_run(RunStatus::Failed { message: e.message.clone(), code: e.code.clone() }, stamp);
                Change::Run(id)
            }
            Event::StepStarted(e) => {
                let Some(run) = self.runs.last_mut().filter(|r| r.is_running()) else {
                    self.issue(event, "STEP_STARTED outside a run");
                    return Change::Issue;
                };
                run.steps.push(StepState {
                    name: e.step_name.clone(),
                    subagent_run_id: e.subagent_run_id.clone(),
                    started: stamp,
                    finished: None,
                });
                Change::Run(run.id.clone())
            }
            Event::StepFinished(e) => {
                let Some(run) = self.runs.last_mut() else {
                    self.issue(event, "STEP_FINISHED outside a run");
                    return Change::Issue;
                };
                let open = run.steps.iter_mut().rev().find(|s| {
                    s.finished.is_none() && s.name == e.step_name && s.subagent_run_id == e.subagent_run_id
                });
                match open {
                    Some(step) => {
                        step.finished = Some(stamp);
                        Change::Run(run.id.clone())
                    }
                    None => {
                        self.issue(
                            event,
                            format!("STEP_FINISHED for step {:?} that is not open", e.step_name),
                        );
                        Change::Issue
                    }
                }
            }

            // ---- text ----------------------------------------------------------------------
            Event::TextMessageStart(e) => {
                let role = Role::parse(e.role.as_deref());
                self.start_message(&e.message_id, role, e.name.clone(), e.subagent_run_id.clone());
                Change::Message(e.message_id.clone())
            }
            Event::TextMessageContent(e) => {
                if self.message(&e.message_id).is_none() {
                    self.issue(event, format!("content for unknown message {}", e.message_id));
                    self.start_message(&e.message_id, Role::Assistant, None, e.subagent_run_id.clone());
                }
                if let Some(m) = self.message_mut(&e.message_id) {
                    m.content.push_str(&e.delta);
                }
                Change::Message(e.message_id.clone())
            }
            Event::TextMessageEnd(e) => match self.message_mut(&e.message_id) {
                Some(m) => {
                    m.streaming = false;
                    Change::Message(e.message_id.clone())
                }
                None => {
                    self.issue(event, format!("end of unknown message {}", e.message_id));
                    Change::Issue
                }
            },
            Event::TextMessageChunk(e) => {
                let id = match (&e.message_id, &self.open_text_chunk) {
                    (Some(id), _) => id.clone(),
                    (None, Some(open)) => open.clone(),
                    (None, None) => {
                        self.issue(event, "TEXT_MESSAGE_CHUNK without messageId and no open chunk");
                        return Change::Issue;
                    }
                };
                if self.open_text_chunk.as_deref() != Some(&id) {
                    self.close_text_chunk();
                    if self.message(&id).is_none() {
                        let role = Role::parse(e.role.as_deref());
                        self.start_message(&id, role, e.name.clone(), e.subagent_run_id.clone());
                    }
                    self.open_text_chunk = Some(id.clone());
                }
                if let (Some(delta), Some(m)) = (&e.delta, self.message_mut(&id)) {
                    m.content.push_str(delta);
                }
                Change::Message(id)
            }

            // ---- tool calls ----------------------------------------------------------------
            Event::ToolCallStart(e) => {
                self.start_tool_call(
                    &e.tool_call_id,
                    &e.tool_call_name,
                    e.parent_message_id.as_deref(),
                    e.subagent_run_id.clone(),
                    stamp,
                );
                Change::ToolCall(e.tool_call_id.clone())
            }
            Event::ToolCallArgs(e) => match self.tool_call_mut(&e.tool_call_id) {
                Some(call) => {
                    call.args.push_str(&e.delta);
                    Change::ToolCall(e.tool_call_id.clone())
                }
                None => {
                    self.issue(event, format!("args for unknown tool call {}", e.tool_call_id));
                    Change::Issue
                }
            },
            Event::ToolCallEnd(e) => match self.tool_call_mut(&e.tool_call_id) {
                Some(call) => {
                    if call.status == ToolCallStatus::Streaming {
                        call.status = ToolCallStatus::Called;
                    }
                    if let Some(before) = call.args_before_restart.take()
                        && call.args.is_empty()
                    {
                        call.args = before;
                    }
                    Change::ToolCall(e.tool_call_id.clone())
                }
                None => {
                    self.issue(event, format!("end of unknown tool call {}", e.tool_call_id));
                    Change::Issue
                }
            },
            Event::ToolCallChunk(e) => {
                let id = match (&e.tool_call_id, &self.open_tool_chunk) {
                    (Some(id), _) => id.clone(),
                    (None, Some(open)) => open.clone(),
                    (None, None) => {
                        self.issue(event, "TOOL_CALL_CHUNK without toolCallId and no open chunk");
                        return Change::Issue;
                    }
                };
                if self.open_tool_chunk.as_deref() != Some(&id) {
                    self.close_tool_chunk();
                    if self.tool_call(&id).is_none() {
                        let name = e.tool_call_name.clone().unwrap_or_default();
                        self.start_tool_call(
                            &id,
                            &name,
                            e.parent_message_id.as_deref(),
                            e.subagent_run_id.clone(),
                            stamp,
                        );
                    }
                    self.open_tool_chunk = Some(id.clone());
                }
                if let (Some(delta), Some(call)) = (&e.delta, self.tool_call_mut(&id)) {
                    call.args.push_str(delta);
                }
                Change::ToolCall(id)
            }
            Event::ToolCallResult(e) => {
                let text = e.content.text();
                let run_id = self.running_run_id();
                match self.tool_call_mut(&e.tool_call_id) {
                    Some(call) => {
                        call.status = ToolCallStatus::Completed;
                        call.result = Some(text.clone());
                        call.finished = Some(stamp);
                    }
                    None => self.issue(event, format!("result for unknown tool call {}", e.tool_call_id)),
                }
                if self.message(&e.message_id).is_none() {
                    let mut message = ChatMessage::new(&e.message_id, Role::Tool);
                    message.content = text;
                    message.tool_call_id = Some(e.tool_call_id.clone());
                    message.subagent_run_id = e.subagent_run_id.clone();
                    message.run_id = run_id;
                    self.push_message(message);
                }
                Change::ToolCall(e.tool_call_id.clone())
            }

            // ---- state and snapshots -------------------------------------------------------
            Event::StateSnapshot(e) => match &e.subagent_run_id {
                Some(sub) => match self.subagent_mut(sub) {
                    Some(s) => {
                        s.state = Some(e.snapshot.clone());
                        Change::Subagent(sub.clone())
                    }
                    None => {
                        self.issue(event, format!("state for unknown subagent {sub}"));
                        Change::Issue
                    }
                },
                None => {
                    self.state = e.snapshot.clone();
                    Change::State
                }
            },
            Event::StateDelta(e) => {
                let target = match &e.subagent_run_id {
                    Some(sub) => match self.subagent_index.get(sub) {
                        Some(&i) => {
                            self.subagents[i].state.get_or_insert_with(|| Value::Object(Default::default()))
                        }
                        None => {
                            self.issue(event, format!("state delta for unknown subagent {sub}"));
                            return Change::Issue;
                        }
                    },
                    None => &mut self.state,
                };
                match apply_patch(target, &e.delta) {
                    Ok(()) => match &e.subagent_run_id {
                        Some(sub) => Change::Subagent(sub.clone()),
                        None => Change::State,
                    },
                    Err(err) => {
                        self.issue(event, err.to_string());
                        Change::Issue
                    }
                }
            }
            Event::MessagesSnapshot(e) => {
                self.replace_messages(&e.messages, stamp);
                Change::Messages
            }
            Event::ActivitySnapshot(e) => {
                let exists = self.message(&e.message_id).is_some();
                if exists && e.replace == Some(false) {
                    return Change::None;
                }
                if !exists {
                    let mut message = ChatMessage::new(&e.message_id, Role::Activity);
                    message.subagent_run_id = e.subagent_run_id.clone();
                    message.run_id = self.running_run_id();
                    self.push_message(message);
                }
                if let Some(m) = self.message_mut(&e.message_id) {
                    m.activity = Some((e.activity_type.clone(), e.content.clone()));
                }
                Change::Message(e.message_id.clone())
            }
            Event::ActivityDelta(e) => {
                let Some(&i) = self.message_index.get(&e.message_id) else {
                    self.issue(event, format!("activity delta for unknown message {}", e.message_id));
                    return Change::Issue;
                };
                let revision = self.next_revision();
                let message = &mut self.messages[i];
                let (_, content) =
                    message.activity.get_or_insert_with(|| (e.activity_type.clone(), Value::Null));
                let result = apply_patch(content, &e.patch);
                message.revision = revision;
                match result {
                    Ok(()) => Change::Message(e.message_id.clone()),
                    Err(err) => {
                        self.issue(event, err.to_string());
                        Change::Issue
                    }
                }
            }

            // ---- reasoning -----------------------------------------------------------------
            Event::ReasoningStart(_) | Event::ReasoningEnd(_) | Event::ReasoningEncryptedValue(_) => {
                Change::None
            }
            Event::ReasoningMessageStart(e) => {
                self.start_message(&e.message_id, Role::Reasoning, None, e.subagent_run_id.clone());
                Change::Message(e.message_id.clone())
            }
            Event::ReasoningMessageContent(e) => {
                if self.message(&e.message_id).is_none() {
                    self.start_message(&e.message_id, Role::Reasoning, None, e.subagent_run_id.clone());
                }
                if let Some(m) = self.message_mut(&e.message_id) {
                    m.content.push_str(&e.delta);
                }
                Change::Message(e.message_id.clone())
            }
            Event::ReasoningMessageEnd(e) => match self.message_mut(&e.message_id) {
                Some(m) => {
                    m.streaming = false;
                    Change::Message(e.message_id.clone())
                }
                None => {
                    self.issue(event, format!("end of unknown reasoning message {}", e.message_id));
                    Change::Issue
                }
            },
            Event::ReasoningMessageChunk(e) => {
                let id = match (&e.message_id, &self.open_reasoning_chunk) {
                    (Some(id), _) => id.clone(),
                    (None, Some(open)) => open.clone(),
                    (None, None) => {
                        self.issue(event, "REASONING_MESSAGE_CHUNK without messageId and no open chunk");
                        return Change::Issue;
                    }
                };
                if self.message(&id).is_none() {
                    self.start_message(&id, Role::Reasoning, None, e.subagent_run_id.clone());
                }
                self.open_reasoning_chunk = Some(id.clone());
                if let (Some(delta), Some(m)) = (&e.delta, self.message_mut(&id)) {
                    m.content.push_str(delta);
                }
                Change::Message(id)
            }

            // ---- subagents -----------------------------------------------------------------
            Event::SubagentStarted(e) => {
                if self.subagent(&e.subagent_run_id).is_some() {
                    if let Some(s) = self.subagent_mut(&e.subagent_run_id) {
                        s.status = SubagentStatus::Running;
                        s.finished = None;
                    }
                } else {
                    self.push_subagent(SubagentState {
                        id: e.subagent_run_id.clone(),
                        name: e.name.clone(),
                        description: e.description.clone(),
                        parent_subagent_run_id: e.parent_subagent_run_id.clone(),
                        parent_tool_call_id: e.parent_tool_call_id.clone(),
                        status: SubagentStatus::Running,
                        result: None,
                        state: None,
                        started: stamp,
                        finished: None,
                        revision: 0,
                    });
                }
                if let Some(parent) = &e.parent_tool_call_id
                    && let Some(call) = self.tool_call_mut(parent)
                {
                    call.spawned_subagent = Some(e.subagent_run_id.clone());
                }
                Change::Subagent(e.subagent_run_id.clone())
            }
            Event::SubagentFinished(e) => {
                let Some(s) = self.subagent_mut(&e.subagent_run_id) else {
                    self.issue(
                        event,
                        format!("SUBAGENT_FINISHED for unknown subagent {}", e.subagent_run_id),
                    );
                    return Change::Issue;
                };
                s.status = match e.outcome {
                    Some(SubagentOutcome::Suspended { .. }) => SubagentStatus::Suspended,
                    _ => SubagentStatus::Succeeded,
                };
                s.result = e.result.as_ref().map(value_text);
                s.finished = Some(stamp);
                Change::Subagent(e.subagent_run_id.clone())
            }
            Event::SubagentError(e) => {
                let Some(s) = self.subagent_mut(&e.subagent_run_id) else {
                    self.issue(event, format!("SUBAGENT_ERROR for unknown subagent {}", e.subagent_run_id));
                    return Change::Issue;
                };
                s.status = SubagentStatus::Failed { message: e.message.clone() };
                s.finished = Some(stamp);
                Change::Subagent(e.subagent_run_id.clone())
            }

            Event::Custom(e) => Change::Custom(e.name.clone()),
            Event::Raw(_) | Event::Unknown(_) => Change::None,
        }
    }

    // ---- helpers ---------------------------------------------------------------------------

    fn start_message(&mut self, id: &str, role: Role, name: Option<String>, subagent: Option<String>) {
        let run_id = self.running_run_id();
        if let Some(m) = self.message_mut(id) {
            // A repeated start (resumed run) reopens the message.
            m.streaming = true;
            return;
        }
        let mut message = ChatMessage::new(id, role);
        message.name = name;
        message.streaming = true;
        message.subagent_run_id = subagent;
        message.run_id = run_id;
        self.push_message(message);
    }

    fn start_tool_call(
        &mut self,
        id: &str,
        name: &str,
        parent_message_id: Option<&str>,
        subagent: Option<String>,
        stamp: Stamp,
    ) {
        if let Some(call) = self.tool_call_mut(id) {
            // LangGraph re-announces a paused call when the run resumes, args included.
            // Start the args over, but keep the old ones in case none are resent.
            if call.status != ToolCallStatus::Completed {
                call.status = ToolCallStatus::Streaming;
                call.args_before_restart = Some(std::mem::take(&mut call.args));
            }
            if call.name.is_empty() {
                call.name = name.to_string();
            }
            return;
        }
        let run_id = self.running_run_id();
        let parent = match parent_message_id {
            Some(p) => p.to_string(),
            None => format!("tool-parent-{id}"),
        };
        if self.message(&parent).is_none() {
            let mut message = ChatMessage::new(&parent, Role::Assistant);
            message.subagent_run_id = subagent.clone();
            message.run_id = run_id.clone();
            self.push_message(message);
        }
        if let Some(m) = self.message_mut(&parent) {
            m.tool_call_ids.push(id.to_string());
        }
        self.push_tool_call(ToolCallState {
            id: id.to_string(),
            name: name.to_string(),
            args: String::new(),
            status: ToolCallStatus::Streaming,
            result: None,
            parent_message_id: Some(parent),
            subagent_run_id: subagent,
            spawned_subagent: None,
            run_id,
            started: stamp,
            finished: None,
            revision: 0,
            args_before_restart: None,
        });
    }

    fn close_text_chunk(&mut self) {
        if let Some(id) = self.open_text_chunk.take()
            && let Some(m) = self.message_mut(&id)
        {
            m.streaming = false;
        }
    }

    fn close_tool_chunk(&mut self) {
        if let Some(id) = self.open_tool_chunk.take()
            && let Some(call) = self.tool_call_mut(&id)
            && call.status == ToolCallStatus::Streaming
        {
            call.status = ToolCallStatus::Called;
            if let Some(before) = call.args_before_restart.take()
                && call.args.is_empty()
            {
                call.args = before;
            }
        }
    }

    fn mark_awaiting_approval(&mut self, interrupts: &[Interrupt]) {
        let run_id = self.running_run_id();
        for interrupt in interrupts {
            let target = interrupt.tool_call_id.clone().or_else(|| {
                // LangGraph's `interrupt()` names no tool call: it is the open call of this run.
                self.tool_calls
                    .iter()
                    .rev()
                    .find(|c| {
                        c.run_id == run_id && c.is_open() && c.subagent_run_id == interrupt.subagent_run_id
                    })
                    .map(|c| c.id.clone())
            });
            if let Some(id) = target
                && let Some(call) = self.tool_call_mut(&id)
            {
                call.status = ToolCallStatus::AwaitingApproval;
            }
        }
    }

    /// Close the current run: stop streaming, close steps, abandon calls that never finished.
    fn end_run(&mut self, status: RunStatus, stamp: Stamp) -> String {
        self.close_text_chunk();
        self.close_tool_chunk();
        self.open_reasoning_chunk = None;
        let Some(run) = self.runs.last_mut() else { return String::new() };
        let run_id = run.id.clone();
        let failed = matches!(status, RunStatus::Failed { .. } | RunStatus::Cancelled);
        run.status = status;
        run.finished = Some(stamp);
        for step in run.steps.iter_mut().filter(|s| s.finished.is_none()) {
            step.finished = Some(stamp);
        }
        let streaming: Vec<String> =
            self.messages.iter().filter(|m| m.streaming).map(|m| m.id.clone()).collect();
        for id in streaming {
            if let Some(m) = self.message_mut(&id) {
                m.streaming = false;
            }
        }
        let open: Vec<String> = self
            .tool_calls
            .iter()
            .filter(|c| c.run_id.as_deref() == Some(&run_id))
            .filter(|c| matches!(c.status, ToolCallStatus::Streaming | ToolCallStatus::Called))
            .map(|c| c.id.clone())
            .collect();
        for id in open {
            if let Some(call) = self.tool_call_mut(&id) {
                call.status = if failed { ToolCallStatus::Abandoned } else { ToolCallStatus::Called };
                if failed {
                    call.finished = Some(stamp);
                }
            }
        }
        let running_subagents: Vec<String> = self
            .subagents
            .iter()
            .filter(|s| s.status == SubagentStatus::Running)
            .map(|s| s.id.clone())
            .collect();
        if failed {
            for id in running_subagents {
                if let Some(s) = self.subagent_mut(&id) {
                    s.status = SubagentStatus::Failed { message: "the run ended".into() };
                    s.finished = Some(stamp);
                }
            }
        }
        run_id
    }

    /// `MESSAGES_SNAPSHOT`: the agent's view of the conversation replaces ours.
    ///
    /// Subagent messages the snapshot leaves out are kept after the message they followed.
    /// Tool calls keep their status, timing and subagent links when their id survives.
    fn replace_messages(&mut self, snapshot: &[sewana_core::Message], stamp: Stamp) {
        let run_id = self.running_run_id();
        let mut next: Vec<ChatMessage> = Vec::with_capacity(snapshot.len());
        let mut results: Vec<(String, String)> = Vec::new();
        for message in snapshot {
            let id = message.id().to_string();
            let mut m = match self.message(&id) {
                Some(existing) => existing.clone(),
                None => {
                    let mut m = ChatMessage::new(&id, Role::Assistant);
                    m.run_id = run_id.clone();
                    m
                }
            };
            m.streaming = false;
            m.tool_call_ids.clear();
            match message {
                sewana_core::Message::User(u) => {
                    m.role = Role::User;
                    let copy = read_user_content(&id, &u.content, &m.attachments);
                    m.content = copy.text;
                    m.attachments = copy.attachments;
                    m.name = u.name.clone();
                    m.subagent_run_id = u.extra.subagent_run_id.clone();
                }
                sewana_core::Message::System(t) | sewana_core::Message::Developer(t) => {
                    m.role = if message.role() == "system" { Role::System } else { Role::Developer };
                    m.content = t.content.clone();
                    m.name = t.name.clone();
                    m.subagent_run_id = t.extra.subagent_run_id.clone();
                }
                sewana_core::Message::Assistant(a) => {
                    m.role = Role::Assistant;
                    m.content = a.content.clone().unwrap_or_default();
                    m.name = a.name.clone();
                    m.subagent_run_id = a.extra.subagent_run_id.clone();
                    for call in a.tool_calls.iter().flatten() {
                        m.tool_call_ids.push(call.id.clone());
                        if self.tool_call(&call.id).is_none() {
                            self.push_tool_call(ToolCallState {
                                id: call.id.clone(),
                                name: call.function.name.clone(),
                                args: call.function.arguments.clone(),
                                status: ToolCallStatus::Called,
                                result: None,
                                parent_message_id: Some(id.clone()),
                                subagent_run_id: a.extra.subagent_run_id.clone(),
                                spawned_subagent: None,
                                run_id: run_id.clone(),
                                started: stamp,
                                finished: None,
                                revision: 0,
                                args_before_restart: None,
                            });
                        } else if let Some(existing) = self.tool_call_mut(&call.id) {
                            existing.parent_message_id = Some(id.clone());
                            if existing.args.is_empty() {
                                existing.args = call.function.arguments.clone();
                            }
                        }
                    }
                }
                sewana_core::Message::Tool(t) => {
                    m.role = Role::Tool;
                    m.content = t.content.text();
                    m.tool_call_id = Some(t.tool_call_id.clone());
                    m.subagent_run_id = t.extra.subagent_run_id.clone();
                    results.push((t.tool_call_id.clone(), m.content.clone()));
                }
                sewana_core::Message::Activity(a) => {
                    m.role = Role::Activity;
                    m.activity = Some((a.activity_type.clone(), a.content.clone()));
                    m.subagent_run_id = a.extra.subagent_run_id.clone();
                }
                sewana_core::Message::Reasoning(r) => {
                    m.role = Role::Reasoning;
                    m.content = r.content.clone();
                    m.subagent_run_id = r.extra.subagent_run_id.clone();
                }
            }
            m.revision = self.next_revision();
            next.push(m);
        }

        // Keep subagent messages the snapshot omits, after the message they followed.
        let kept: std::collections::HashSet<String> = next.iter().map(|m| m.id.clone()).collect();
        let mut anchored: Vec<(Option<String>, ChatMessage)> = Vec::new();
        let mut anchor: Option<String> = None;
        for m in &self.messages {
            if kept.contains(&m.id) {
                anchor = Some(m.id.clone());
            } else if m.subagent_run_id.is_some() {
                anchored.push((anchor.clone(), m.clone()));
            }
        }
        for (anchor, message) in anchored.into_iter().rev() {
            let at = anchor.and_then(|a| next.iter().position(|m| m.id == a)).map_or(next.len(), |i| i + 1);
            next.insert(at.min(next.len()), message);
        }

        self.messages = next;
        self.reindex_messages();
        for (call_id, text) in results {
            if let Some(call) = self.tool_call_mut(&call_id)
                && call.status != ToolCallStatus::Completed
            {
                call.status = ToolCallStatus::Completed;
                call.result = Some(text);
                call.finished = Some(stamp);
            }
        }
    }
}

/// A subagent result as display text: strings as is, anything else as JSON.
fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

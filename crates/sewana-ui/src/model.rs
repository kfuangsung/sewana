//! The thread a view shows, as a GPUI entity that emits what changed.

use std::collections::HashMap;

use gpui_kit::{Context, EventEmitter};
use sewana_core::Event;
use sewana_store::{Change, LogEntry, Role, RunStatus, Thread, TimedEntry, UserInput};

/// One conversation, shared by the chat view and the side panels.
pub struct ThreadModel {
    pub thread: Thread,
    /// Everything applied to `thread`, in order.
    log: Vec<TimedEntry>,
    loads: usize,
}

/// Emitted after a batch of events was applied.
#[derive(Debug, Clone)]
pub struct ThreadChanged {
    pub changes: Vec<Change>,
}

impl EventEmitter<ThreadChanged> for ThreadModel {}

impl ThreadModel {
    pub fn new(thread: Thread) -> Self {
        ThreadModel { thread, log: Vec::new(), loads: 0 }
    }

    /// The messages and events applied so far. A thread given to [`ThreadModel::new`] or
    /// [`ThreadModel::replace`] ready-made starts with an empty log.
    pub fn log(&self) -> &[TimedEntry] {
        &self.log
    }

    /// Counts how often the log was replaced, rather than added to.
    pub fn loads(&self) -> usize {
        self.loads
    }

    /// Apply a batch of events (received at `at_ms`) and notify once.
    pub fn apply_batch(&mut self, events: &[(Event, Option<u64>)], cx: &mut Context<Self>) {
        if events.is_empty() {
            return;
        }
        let changes = events.iter().map(|(event, at)| self.thread.apply_at(event, *at)).collect();
        let entries = events.iter().map(|(event, at)| (LogEntry::Event { event: event.clone() }, *at));
        self.log.extend(entries);
        cx.emit(ThreadChanged { changes });
        cx.notify();
    }

    /// Add a message the user sent at `at_ms`.
    pub fn add_user_message(
        &mut self,
        id: String,
        input: impl Into<UserInput>,
        at_ms: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let input = input.into();
        self.thread.add_user_message(id.clone(), input.clone());
        self.log.push((LogEntry::user(id.clone(), input), at_ms));
        cx.emit(ThreadChanged { changes: vec![Change::Message(id)] });
        cx.notify();
    }

    pub fn replace(&mut self, thread: Thread, cx: &mut Context<Self>) {
        self.thread = thread;
        self.log.clear();
        self.loads += 1;
        cx.emit(ThreadChanged { changes: vec![Change::Messages] });
        cx.notify();
    }
}

impl ThreadModel {
    /// Show the thread `id` as its log left it.
    pub fn load(&mut self, id: &str, log: Vec<TimedEntry>, cx: &mut Context<Self>) {
        self.replace(Thread::from_log(id, &log), cx);
        self.log = log;
    }
}

/// Long assistant messages are split into rows of at least this many bytes, at block
/// boundaries, so the list only lays out the parts on screen.
pub const PART_BYTES: usize = 1200;

/// Where to split markdown into independently rendered parts: after a blank line that is
/// outside a code fence, once a part has at least `min` bytes. A boundary depends only on
/// the text before it, so appending text never moves an earlier boundary.
pub fn split_markdown(text: &str, min: usize) -> Vec<std::ops::Range<usize>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_fence = false;
    let mut pos = 0;
    let mut prev_blank = false;
    for line in text.split_inclusive('\n') {
        let end = pos + line.len();
        let trimmed = line.trim();
        let blank = trimmed.is_empty() && line.ends_with('\n');
        // Cut before the first non-blank line that follows a blank line outside a fence.
        if !blank && prev_blank && !in_fence && pos - start >= min {
            parts.push(start..pos);
            start = pos;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
        }
        prev_blank = blank && !in_fence;
        pos = end;
    }
    parts.push(start..text.len());
    parts
}

/// A row of the chat list.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Row {
    Message(String),
    /// A later part of a long assistant message (part 0 is the `Message` row).
    MessagePart(String, usize),
    Reasoning(String),
    ToolCall(String),
    Subagent(String),
    /// A run that failed or was cancelled.
    RunNotice(String),
    /// The agent is working and nothing is streaming yet.
    Working,
    /// What to do with a finished turn (retry, branch), named by the user message it answers.
    TurnEnd(String),
}

/// The rows of the chat list, in order, and where each one is.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct RowLayout {
    pub rows: Vec<Row>,
    index: HashMap<Row, usize>,
}

impl RowLayout {
    /// Space below row `ix`, in pixels: none inside a split answer, tight between the
    /// steps of one turn (tool calls, subagents, reasoning), roomier between messages.
    pub fn spacing_after(&self, ix: usize) -> f32 {
        let step = |row: &Row| matches!(row, Row::ToolCall(_) | Row::Subagent(_) | Row::Reasoning(_));
        match (self.rows.get(ix), self.rows.get(ix + 1)) {
            (_, None) | (None, _) => 0.,
            (_, Some(Row::MessagePart(..))) => 0.,
            (_, Some(Row::TurnEnd(_))) => 6.,
            (Some(cur), Some(next)) if step(cur) && (step(next) || matches!(next, Row::Working)) => 8.,
            (_, Some(Row::Message(_))) => 24.,
            _ => 16.,
        }
    }

    pub fn build(thread: &Thread) -> Self {
        let mut rows = Vec::new();
        let mut seen_tools = std::collections::HashSet::new();
        // Where each run's last row is, so a failure notice lands after that run's output.
        let mut run_end: HashMap<String, usize> = HashMap::new();
        for message in thread.main_messages() {
            let before = rows.len();
            match message.role {
                Role::User | Role::Activity => {
                    if !message.is_empty() {
                        rows.push(Row::Message(message.id.clone()));
                    }
                }
                Role::Assistant => {
                    if !message.content.trim().is_empty() || message.streaming {
                        rows.push(Row::Message(message.id.clone()));
                        let parts = split_markdown(&message.content, PART_BYTES).len();
                        rows.extend((1..parts).map(|k| Row::MessagePart(message.id.clone(), k)));
                    }
                    for call_id in &message.tool_call_ids {
                        if thread.tool_call(call_id).is_some() && seen_tools.insert(call_id.clone()) {
                            push_tool(thread, call_id, &mut rows);
                        }
                    }
                }
                Role::Tool => {
                    // Results show inside their tool card; only orphans get a row.
                    let known =
                        message.tool_call_id.as_deref().is_some_and(|id| thread.tool_call(id).is_some());
                    if !known && !message.is_empty() {
                        rows.push(Row::Message(message.id.clone()));
                    }
                }
                Role::Reasoning => {
                    if !message.content.trim().is_empty() {
                        rows.push(Row::Reasoning(message.id.clone()));
                    }
                }
                Role::System | Role::Developer => {}
            }
            if rows.len() > before
                && let Some(run) = &message.run_id
            {
                run_end.insert(run.clone(), rows.len());
            }
        }
        // Tool calls no message announced (some adapters stream calls before any message).
        for call in &thread.tool_calls {
            if call.subagent_run_id.is_none() && seen_tools.insert(call.id.clone()) {
                push_tool(thread, &call.id, &mut rows);
                if let Some(run) = &call.run_id {
                    run_end.insert(run.clone(), rows.len());
                }
            }
        }
        let mut notices: Vec<(usize, Row)> = thread
            .runs
            .iter()
            .filter(|run| matches!(run.status, RunStatus::Failed { .. } | RunStatus::Cancelled))
            .map(|run| (run_end.get(&run.id).copied().unwrap_or(rows.len()), Row::RunNotice(run.id.clone())))
            .collect();
        notices.sort_by_key(|(at, _)| *at);
        for (offset, (at, row)) in notices.into_iter().enumerate() {
            rows.insert((at + offset).min(rows.len()), row);
        }
        let mut rows = with_turn_ends(thread, rows);
        if thread.is_running() && !streaming_text(thread) {
            rows.push(Row::Working);
        }
        let index = rows.iter().enumerate().map(|(i, row)| (row.clone(), i)).collect();
        RowLayout { rows, index }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn position(&self, row: &Row) -> Option<usize> {
        self.index.get(row).copied()
    }

    /// Rows a change touches (for remeasuring), when they can be named.
    pub fn affected(&self, thread: &Thread, change: &Change) -> Vec<usize> {
        let mut out = Vec::new();
        match change {
            Change::Message(id) => {
                out.extend(self.position(&Row::Message(id.clone())));
                // Streaming text only ever changes the last part.
                if let Some(message) = thread.message(id) {
                    let parts = split_markdown(&message.content, PART_BYTES).len();
                    if parts > 1 {
                        out.extend(self.position(&Row::MessagePart(id.clone(), parts - 1)));
                    }
                }
                out.extend(self.position(&Row::Reasoning(id.clone())));
                if let Some(sub) = thread.message(id).and_then(|m| m.subagent_run_id.clone()) {
                    out.extend(self.position(&Row::Subagent(sub)));
                }
            }
            Change::ToolCall(id) => {
                out.extend(self.position(&Row::ToolCall(id.clone())));
                if let Some(sub) = thread.tool_call(id).and_then(|c| c.subagent_run_id.clone()) {
                    out.extend(self.position(&Row::Subagent(sub)));
                }
            }
            Change::Subagent(id) => out.extend(self.position(&Row::Subagent(id.clone()))),
            Change::Run(id) => out.extend(self.position(&Row::RunNotice(id.clone()))),
            _ => {}
        }
        out
    }
}

/// Close every answered turn with a [`Row::TurnEnd`]. The last one stays open while the agent
/// works or waits for an answer.
fn with_turn_ends(thread: &Thread, rows: Vec<Row>) -> Vec<Row> {
    let users: std::collections::HashSet<&str> =
        thread.main_messages().filter(|m| m.role == Role::User).map(|m| m.id.as_str()).collect();
    let mut out = Vec::with_capacity(rows.len() + users.len());
    let mut turn: Option<(String, bool)> = None;
    for row in rows {
        match &row {
            Row::Message(id) if users.contains(id.as_str()) => {
                if let Some((user, true)) = turn.replace((id.clone(), false)) {
                    out.push(Row::TurnEnd(user));
                }
            }
            _ => {
                if let Some((_, answered)) = &mut turn {
                    *answered = true;
                }
            }
        }
        out.push(row);
    }
    if let Some((user, true)) = turn
        && !thread.is_running()
        && thread.pending_interrupts().is_empty()
    {
        out.push(Row::TurnEnd(user));
    }
    out
}

fn push_tool(thread: &Thread, call_id: &str, rows: &mut Vec<Row>) {
    rows.push(Row::ToolCall(call_id.to_string()));
    if let Some(sub) = thread.tool_call(call_id).and_then(|c| c.spawned_subagent.clone())
        && thread.subagent(&sub).is_some()
    {
        rows.push(Row::Subagent(sub));
    }
}

fn streaming_text(thread: &Thread) -> bool {
    thread.main_messages().any(|m| m.streaming && m.role == Role::Assistant)
}

#[cfg(test)]
mod tests {
    #[test]
    fn spacing_depends_on_the_next_row() {
        let rows = vec![
            Row::Message("u".into()),
            Row::Message("a".into()),
            Row::MessagePart("a".into(), 1),
            Row::ToolCall("c1".into()),
            Row::ToolCall("c2".into()),
            Row::Subagent("s".into()),
            Row::Message("u2".into()),
        ];
        let layout = RowLayout { rows, ..Default::default() };
        let gaps: Vec<f32> = (0..layout.len()).map(|ix| layout.spacing_after(ix)).collect();
        assert_eq!(gaps, vec![24., 0., 16., 8., 8., 24., 0.]);
    }

    use super::*;

    #[test]
    fn markdown_splits_at_blocks_and_never_inside_fences() {
        let text = "aaaa\n\nbbbb\n\n```\ncode\n\nmore\n```\n\ncccc\n";
        let parts = split_markdown(text, 4);
        let pieces: Vec<&str> = parts.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(pieces, vec!["aaaa\n\n", "bbbb\n\n", "```\ncode\n\nmore\n```\n\n", "cccc\n"]);
        assert_eq!(pieces.concat(), text);
        // Boundaries are stable as text streams in.
        for cut in 0..text.len() {
            if !text.is_char_boundary(cut) {
                continue;
            }
            let prefix = split_markdown(&text[..cut], 4);
            for range in &prefix[..prefix.len() - 1] {
                assert!(parts.contains(range), "boundary {range:?} moved at {cut}");
            }
        }
        assert_eq!(split_markdown("short", 1200), vec![0..5]);
    }

    fn events(lines: &[&str]) -> Vec<Event> {
        lines.iter().map(|l| Event::from_json(l).expect("event")).collect()
    }

    #[test]
    fn rows_follow_messages_tools_and_failures() {
        let mut thread = Thread::new("t");
        thread.add_user_message("u1", "hi");
        for event in events(&[
            r#"{"type":"RUN_STARTED","threadId":"t","runId":"r1"}"#,
            r#"{"type":"TEXT_MESSAGE_START","messageId":"a1","role":"assistant"}"#,
            r#"{"type":"TEXT_MESSAGE_CONTENT","messageId":"a1","delta":"Let me check."}"#,
            r#"{"type":"TEXT_MESSAGE_END","messageId":"a1"}"#,
            r#"{"type":"TOOL_CALL_START","toolCallId":"c1","toolCallName":"get_weather","parentMessageId":"a1"}"#,
            r#"{"type":"TOOL_CALL_ARGS","toolCallId":"c1","delta":"{}"}"#,
            r#"{"type":"TOOL_CALL_END","toolCallId":"c1"}"#,
            r#"{"type":"TOOL_CALL_RESULT","messageId":"m2","toolCallId":"c1","content":"sunny"}"#,
        ]) {
            thread.apply(&event);
        }
        let layout = RowLayout::build(&thread);
        assert_eq!(
            layout.rows,
            vec![
                Row::Message("u1".into()),
                Row::Message("a1".into()),
                Row::ToolCall("c1".into()),
                Row::Working
            ]
        );
        thread.apply(&events(&[r#"{"type":"RUN_ERROR","message":"boom"}"#])[0]);
        let layout = RowLayout::build(&thread);
        assert_eq!(layout.rows[3..], [Row::RunNotice("r1".into()), Row::TurnEnd("u1".into())]);
        // The next question leaves the finished turn as it is.
        thread.add_user_message("u2", "and now?");
        let next = RowLayout::build(&thread);
        assert_eq!(next.rows[..5], layout.rows);
        assert_eq!(next.rows[5..], [Row::Message("u2".into())]);
        assert_eq!(layout.position(&Row::ToolCall("c1".into())), Some(2));
    }
}

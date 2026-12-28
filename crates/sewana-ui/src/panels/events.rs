//! The raw event log: every event as it arrived, searchable, with its JSON.

use std::ops::Range;

use gpui_kit::{
    App, AppContext, ClickEvent, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window,
    component::{
        ActiveTheme, IconName, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        scroll::ScrollableElement,
        text::TextView,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
    px, uniform_list,
};
use serde_json::Value;
use sewana_core::Event;
use sewana_store::{LogEntry, TimedEntry};

use super::PanelEvent;
use crate::{
    markdown::{fenced, json_block},
    model::ThreadModel,
};

/// The most JSON shown for one row; a long answer is thousands of events.
const MAX_DETAIL: usize = 48 * 1024;

/// One line of the list: an entry, or a run of deltas for the same message or call.
#[derive(Debug, Clone, PartialEq)]
struct EventRow {
    entries: Range<usize>,
    label: SharedString,
    summary: SharedString,
    at_ms: Option<u64>,
    matches: bool,
}

pub struct EventsView {
    model: Entity<ThreadModel>,
    /// Which load of the model `rows` describe, and how many of its entries.
    seen: (usize, usize),
    rows: Vec<EventRow>,
    /// Rows that match the search.
    visible: Vec<usize>,
    search: String,
    /// Made on first render: it needs a window.
    input: Option<(Entity<InputState>, Subscription)>,
    /// The first entry of the row whose JSON is shown.
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    recordable: bool,
}

impl EventEmitter<PanelEvent> for EventsView {}

/// What a stream of deltas belongs to; deltas with the same key share a row.
fn delta_key(entry: &LogEntry) -> Option<(&'static str, &str)> {
    match entry {
        LogEntry::Event { event } => match event {
            Event::TextMessageContent(e) => Some(("text", &e.message_id)),
            Event::ReasoningMessageContent(e) => Some(("reasoning", &e.message_id)),
            Event::ToolCallArgs(e) => Some(("args", &e.tool_call_id)),
            _ => None,
        },
        LogEntry::User { .. } => None,
    }
}

fn to_value(entry: &LogEntry) -> Value {
    match entry {
        LogEntry::User { id, text, attachments } => {
            let mut value = serde_json::json!({"id": id, "role": "user", "content": text});
            if !attachments.is_empty() {
                let files = attachments.iter();
                value["attachments"] = files
                    .map(|a| serde_json::json!({"name": a.name, "mimeType": a.mime_type, "bytes": a.size()}))
                    .collect();
            }
            value
        }
        LogEntry::Event { event } => serde_json::from_str(&event.to_json()).unwrap_or_default(),
    }
}

fn matches(entry: &LogEntry, search: &str) -> bool {
    let text = match entry {
        LogEntry::User { text, attachments, .. } => {
            let files: Vec<&str> = attachments.iter().map(|a| a.name.as_str()).collect();
            format!("user message {text} {}", files.join(" "))
        }
        LogEntry::Event { event } => event.to_json(),
    };
    text.to_lowercase().contains(search)
}

fn summary(value: &Value) -> String {
    let keys =
        ["toolCallName", "stepName", "name", "message", "content", "delta", "result", "outcome", "role"];
    let text = keys.iter().find_map(|k| match value.get(k)? {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    });
    text.unwrap_or_default().chars().take(120).map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The JSON of a row's entries: pretty for one, a line each for several.
fn detail(entries: &[TimedEntry]) -> String {
    if let [(entry, _)] = entries {
        let value = to_value(entry);
        let block = json_block(&value);
        if block.len() <= MAX_DETAIL {
            return block;
        }
    }
    let mut out = String::new();
    for (n, (entry, _)) in entries.iter().enumerate() {
        let line = to_value(entry).to_string();
        if out.len() + line.len() > MAX_DETAIL {
            let room = line.floor_char_boundary(MAX_DETAIL.saturating_sub(out.len()));
            out.push_str(&line[..room]);
            let left = entries.len() - n - 1;
            out.push_str(&format!("\n… cut here ({left} more events). Export the chat to see everything."));
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    fenced("json", &out)
}

impl EventsView {
    pub fn new(model: Entity<ThreadModel>) -> Self {
        EventsView {
            model,
            seen: (0, 0),
            rows: Vec::new(),
            visible: Vec::new(),
            search: String::new(),
            input: None,
            selected: None,
            scroll: UniformListScrollHandle::new(),
            recordable: false,
        }
    }

    pub fn set_recordable(&mut self, recordable: bool, cx: &mut Context<Self>) {
        self.recordable = recordable;
        cx.notify();
    }

    /// Search the events; an empty text shows all of them.
    pub fn search(&mut self, text: &str, cx: &mut Context<Self>) {
        self.search = text.trim().to_lowercase();
        let model = self.model.read(cx);
        for row in &mut self.rows {
            row.matches = self.search.is_empty()
                || model.log()[row.entries.clone()].iter().any(|(e, _)| matches(e, &self.search));
        }
        self.visible = (0..self.rows.len()).filter(|ix| self.rows[*ix].matches).collect();
        cx.notify();
    }

    /// Show the JSON of the row that starts with log entry `entry`, or of none.
    pub fn select(&mut self, entry: Option<usize>, cx: &mut Context<Self>) {
        self.selected = entry;
        cx.notify();
    }

    /// The rows shown: label, how many events it stands for, and what it is about.
    pub fn shown(&self) -> Vec<(String, usize, String)> {
        let row = |ix: &usize| &self.rows[*ix];
        let shown = self.visible.iter().map(row);
        shown.map(|r| (r.label.to_string(), r.entries.len(), r.summary.to_string())).collect()
    }

    /// Take in what the model received since the last time. Only looks at the new entries.
    pub fn sync(&mut self, cx: &App) {
        let model = self.model.read(cx);
        let (load, log) = (model.loads(), model.log());
        if self.seen.0 != load || self.seen.1 > log.len() {
            self.seen = (load, 0);
            self.rows.clear();
            self.visible.clear();
            self.selected = None;
        }
        for (ix, (entry, at_ms)) in log.iter().enumerate().skip(self.seen.1) {
            let hit = self.search.is_empty() || matches(entry, &self.search);
            let key = delta_key(entry);
            if key.is_some()
                && let Some(row) = self.rows.last_mut()
                && delta_key(&log[row.entries.start].0) == key
            {
                row.entries.end = ix + 1;
                if hit && !row.matches {
                    row.matches = true;
                    self.visible.push(self.rows.len() - 1);
                }
                continue;
            }
            let label = match entry {
                LogEntry::User { .. } => "USER MESSAGE".to_string(),
                LogEntry::Event { event } => event.type_name().to_string(),
            };
            self.rows.push(EventRow {
                entries: ix..ix + 1,
                label: label.into(),
                summary: summary(&to_value(entry)).into(),
                at_ms: *at_ms,
                matches: hit,
            });
            if hit {
                self.visible.push(self.rows.len() - 1);
            }
        }
        self.seen.1 = log.len();
    }

    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<impl IntoElement + use<>> {
        let theme = cx.theme().clone();
        let start = self.rows.iter().find_map(|r| r.at_ms);
        range
            .filter_map(|n| self.visible.get(n).and_then(|ix| self.rows.get(*ix)).cloned())
            .map(|row| {
                let first = row.entries.start;
                let count = row.entries.len();
                let time = row
                    .at_ms
                    .zip(start)
                    .map(|(at, start)| format!("{:.2} s", at.saturating_sub(start) as f64 / 1000.));
                h_flex()
                    .id(("event-row", first))
                    .w_full()
                    .h(px(24.))
                    .px_2()
                    .gap_2()
                    .rounded_sm()
                    .cursor_pointer()
                    .text_xs()
                    .when(self.selected == Some(first), |el| el.bg(theme.secondary_active))
                    .hover(|s| s.bg(theme.secondary_hover))
                    .child(div().flex_none().child(SharedString::from(if count > 1 {
                        format!("{} ×{count}", row.label)
                    } else {
                        row.label.to_string()
                    })))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(row.summary),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.muted_foreground)
                            .child(SharedString::from(time.unwrap_or_default())),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        let open = this.selected != Some(first);
                        this.select(open.then_some(first), cx);
                    }))
            })
            .collect()
    }
}

impl Render for EventsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(cx);
        let input = match &self.input {
            Some((input, _)) => input.clone(),
            None => {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search events"));
                let subscription = cx.subscribe(&input, |this, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = input.read(cx).value();
                        this.search(&text, cx);
                    }
                });
                self.input = Some((input.clone(), subscription));
                input
            }
        };
        let theme = cx.theme().clone();
        let model = self.model.read(cx);
        let running = model.thread.is_running();
        let detail = self.selected.and_then(|first| {
            let row = self.rows.iter().find(|r| r.entries.start == first)?;
            let id = SharedString::from(format!("event-{}-{first}-{}", self.seen.0, row.entries.end));
            Some((id, detail(&model.log()[row.entries.clone()])))
        });
        let action = |id: &'static str, icon: IconName, tooltip: &'static str, event: PanelEvent| {
            Button::new(id)
                .xsmall()
                .ghost()
                .icon(icon)
                .tooltip(tooltip)
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(event.clone())))
        };
        v_flex()
            .size_full()
            .child(
                h_flex().px_3().py_2().gap_1().child(div().flex_1().child(Input::new(&input).small())).when(
                    self.recordable && !running,
                    |el| {
                        el.child(action(
                            "replay-chat",
                            IconName::Play,
                            "Replay this chat (the agent is not run)",
                            PanelEvent::Replay,
                        ))
                        .child(action(
                            "export-chat",
                            IconName::ExternalLink,
                            "Export this chat to a file",
                            PanelEvent::Export,
                        ))
                    },
                ),
            )
            .child(
                uniform_list(
                    "events",
                    self.visible.len(),
                    cx.processor(|this, range, _, cx| this.render_rows(range, cx)),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .px_1(),
            )
            .when(self.visible.is_empty(), |el| {
                el.child(
                    div().p_3().text_sm().text_color(theme.muted_foreground).child(if self.rows.is_empty() {
                        "No events yet."
                    } else {
                        "No events match."
                    }),
                )
            })
            .children(detail.map(|(id, json)| {
                div()
                    .id("event-detail")
                    .h(gpui_kit::relative(0.45))
                    .flex_none()
                    .p_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .overflow_y_scrollbar()
                    .child(TextView::markdown(id, json).selectable(true))
            }))
    }
}

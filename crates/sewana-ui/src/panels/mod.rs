//! The agent workspace beside the chat: plan, files, subagents, state and run timeline.
//!
//! A tab shows only once the agent has fed it, so a plain chat agent gets no panel at all.

mod events;
mod timeline;

pub use timeline::last_answer_label;

use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    component::{
        ActiveTheme, IconName, Selectable, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        text::TextView,
        v_flex,
    },
    div,
    prelude::FluentBuilder,
};
use serde_json::Value;
use sewana_store::{SubagentStatus, Thread, transcript::visible_state};

pub use events::EventsView;

use crate::{
    markdown::{fenced, json_block, lang_for_path},
    model::ThreadModel,
    renderers::todo_list,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelTab {
    Plan,
    Files,
    Agents,
    State,
    Timeline,
    /// The raw event log.
    Events,
}

/// What the user asked for in the panel. Only sent once [`SidePanel::set_recordable`] is on.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelEvent {
    /// Save the chat to a file (see [`sewana_store::Recording`]).
    Export,
    /// Play the chat again as it happened, without running the agent.
    Replay,
}

impl PanelTab {
    pub const ALL: [PanelTab; 6] = [
        PanelTab::Plan,
        PanelTab::Files,
        PanelTab::Agents,
        PanelTab::State,
        PanelTab::Timeline,
        PanelTab::Events,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PanelTab::Plan => "Plan",
            PanelTab::Files => "Files",
            PanelTab::Agents => "Agents",
            PanelTab::State => "State",
            PanelTab::Timeline => "Timeline",
            PanelTab::Events => "Events",
        }
    }

    /// Whether the agent has fed this tab.
    pub fn has_data(self, thread: &Thread) -> bool {
        match self {
            PanelTab::Plan => !todos(thread).is_empty(),
            PanelTab::Files => !files(thread).is_empty(),
            PanelTab::Agents => !thread.subagents.is_empty(),
            PanelTab::State => panel_state(thread).as_object().is_some_and(|m| !m.is_empty()),
            PanelTab::Timeline | PanelTab::Events => !thread.runs.is_empty(),
        }
    }
}

/// The latest plan. A finished `write_todos` call sets `todos` to exactly its arguments,
/// so the newest one wins: the state snapshot that reflects it can arrive several steps
/// later (Deep Agents), and the plan should tick off when the call does. Otherwise
/// `todos` from state, then a `write_todos` call still in flight.
pub fn todos(thread: &Thread) -> Vec<Value> {
    let calls =
        || thread.tool_calls.iter().rev().filter(|c| c.name == "write_todos" && c.subagent_run_id.is_none());
    let args = |c: &sewana_store::ToolCallState| c.parsed_args()?.get("todos")?.as_array().cloned();
    calls()
        .filter(|c| c.status == sewana_store::ToolCallStatus::Completed)
        .find_map(args)
        .or_else(|| thread.state.get("todos").and_then(Value::as_array).cloned())
        .or_else(|| calls().find_map(args))
        .unwrap_or_default()
}

/// Files the agent keeps in state (`files`, Deep Agents): path → text.
pub fn files(thread: &Thread) -> Vec<(String, String)> {
    let Some(map) = thread.state.get("files").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = map
        .iter()
        .map(|(path, data)| {
            let text = match data {
                Value::String(s) => s.clone(),
                Value::Object(o) => match o.get("content") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(lines)) => {
                        lines.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")
                    }
                    _ => String::new(),
                },
                other => other.to_string(),
            };
            (path.clone(), text)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// State for the State tab: what the other tabs and the chat do not already show.
pub fn panel_state(thread: &Thread) -> Value {
    let mut state = visible_state(&thread.state);
    if let Value::Object(map) = &mut state {
        map.remove("todos");
        map.remove("files");
    }
    state
}

pub fn subagent_status_label(status: &SubagentStatus) -> String {
    match status {
        SubagentStatus::Running => "running".into(),
        SubagentStatus::Succeeded => "done".into(),
        SubagentStatus::Suspended => "waiting".into(),
        SubagentStatus::Failed { message } => format!("failed: {message}"),
    }
}

pub struct SidePanel {
    model: Entity<ThreadModel>,
    active: Option<PanelTab>,
    selected_file: Option<String>,
    events: Entity<EventsView>,
    recordable: bool,
    _observe: Subscription,
    _events: Subscription,
}

impl EventEmitter<PanelEvent> for SidePanel {}

impl SidePanel {
    pub fn new(model: Entity<ThreadModel>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&model, |_, _, cx| cx.notify());
        let (events, subscription) = Self::events_view(&model, cx);
        SidePanel {
            model,
            active: None,
            selected_file: None,
            events,
            recordable: false,
            _observe: observe,
            _events: subscription,
        }
    }

    fn events_view(
        model: &Entity<ThreadModel>,
        cx: &mut Context<Self>,
    ) -> (Entity<EventsView>, Subscription) {
        let view = cx.new(|_| EventsView::new(model.clone()));
        let subscription = cx.subscribe(&view, |_, _, event: &PanelEvent, cx| cx.emit(event.clone()));
        (view, subscription)
    }

    /// Offer to export and replay the chat. Off by default: the app has to handle the
    /// [`PanelEvent`]s.
    pub fn set_recordable(&mut self, recordable: bool, cx: &mut Context<Self>) {
        self.recordable = recordable;
        self.events.update(cx, |events, cx| events.set_recordable(recordable, cx));
    }

    /// The Events tab.
    pub fn events(&self) -> &Entity<EventsView> {
        &self.events
    }

    pub fn set_model(&mut self, model: Entity<ThreadModel>, cx: &mut Context<Self>) {
        self._observe = cx.observe(&model, |_, _, cx| cx.notify());
        (self.events, self._events) = Self::events_view(&model, cx);
        self.set_recordable(self.recordable, cx);
        self.model = model;
        self.selected_file = None;
        cx.notify();
    }

    /// Tabs with data, in display order.
    pub fn available(&self, cx: &App) -> Vec<PanelTab> {
        let thread = &self.model.read(cx).thread;
        PanelTab::ALL.into_iter().filter(|tab| tab.has_data(thread)).collect()
    }

    pub fn is_empty(&self, cx: &App) -> bool {
        self.available(cx).is_empty()
    }

    pub fn select(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        self.active = Some(tab);
        cx.notify();
    }

    fn current(&self, available: &[PanelTab]) -> Option<PanelTab> {
        match self.active {
            Some(tab) if available.contains(&tab) => Some(tab),
            _ => available.first().copied(),
        }
    }

    fn render_plan(&self, thread: &Thread, cx: &App) -> AnyElement {
        let todos = todos(thread);
        let done =
            todos.iter().filter(|t| t.get("status").and_then(Value::as_str) == Some("completed")).count();
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(SharedString::from(format!("{done} of {} done", todos.len()))),
            )
            .child(todo_list(&todos, cx))
            .into_any_element()
    }

    fn render_files(&self, thread: &Thread, cx: &mut Context<Self>) -> AnyElement {
        let files = files(thread);
        let theme = cx.theme().clone();
        let selected = self
            .selected_file
            .clone()
            .filter(|p| files.iter().any(|(path, _)| path == p))
            .or_else(|| files.first().map(|(p, _)| p.clone()));
        let content = selected.as_ref().and_then(|s| files.iter().find(|(p, _)| p == s)).map(|(p, text)| {
            let body =
                if lang_for_path(p) == "markdown" { text.clone() } else { fenced(lang_for_path(p), text) };
            TextView::markdown(SharedString::from(format!("file-{p}")), body).selectable(true)
        });
        v_flex()
            .gap_2()
            .child(v_flex().gap_0p5().children(files.iter().map(|(path, _)| {
                let is_selected = selected.as_deref() == Some(path.as_str());
                let target = path.clone();
                h_flex()
                    .id(SharedString::from(format!("file-row-{path}")))
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .when(is_selected, |el| el.bg(theme.accent).text_color(theme.accent_foreground))
                    .hover(|s| s.bg(theme.secondary_hover))
                    .child(IconName::FileText)
                    .child(SharedString::from(path.clone()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.selected_file = Some(target.clone());
                        cx.notify();
                    }))
            })))
            .children(content.map(|c| div().pt_2().border_t_1().border_color(theme.border).child(c)))
            .into_any_element()
    }

    fn render_agents(&self, thread: &Thread, cx: &App) -> AnyElement {
        let theme = cx.theme();
        fn depth(thread: &Thread, id: &str) -> usize {
            let mut d = 0;
            let mut cur = thread.subagent(id).and_then(|s| s.parent_subagent_run_id.clone());
            while let Some(parent) = cur {
                d += 1;
                if d > 16 {
                    break;
                }
                cur = thread.subagent(&parent).and_then(|s| s.parent_subagent_run_id.clone());
            }
            d
        }
        v_flex()
            .gap_2()
            .children(thread.subagents.iter().map(|sub| {
                let color = match sub.status {
                    SubagentStatus::Running => theme.info,
                    SubagentStatus::Succeeded => theme.success,
                    SubagentStatus::Suspended => theme.warning,
                    SubagentStatus::Failed { .. } => theme.danger,
                };
                let tools = thread
                    .tool_calls
                    .iter()
                    .filter(|c| c.subagent_run_id.as_deref() == Some(&sub.id))
                    .count();
                v_flex()
                    .pl(gpui_kit::px(12. * depth(thread, &sub.id) as f32))
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .text_sm()
                            .child(div().text_color(color).child(IconName::Bot))
                            .child(div().font_semibold().child(SharedString::from(sub.name.clone())))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(SharedString::from(subagent_status_label(&sub.status))),
                            ),
                    )
                    .children(sub.description.clone().map(|d| {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .line_clamp(3)
                            .text_ellipsis()
                            .child(SharedString::from(d))
                    }))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(SharedString::from(
                        format!("{tools} tool call{}", if tools == 1 { "" } else { "s" }),
                    )))
            }))
            .into_any_element()
    }

    fn render_state(&self, thread: &Thread) -> AnyElement {
        TextView::markdown("state-json", json_block(&panel_state(thread))).selectable(true).into_any_element()
    }
}

impl Render for SidePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let thread = self.model.read(cx).thread.clone();
        let available: Vec<PanelTab> = PanelTab::ALL.into_iter().filter(|t| t.has_data(&thread)).collect();
        let current = self.current(&available);
        let tabs =
            h_flex().gap_1().px_2().h(gpui_kit::px(44.)).border_b_1().border_color(theme.border).children(
                available.iter().map(|&tab| {
                    Button::new(SharedString::from(format!("panel-tab-{}", tab.label())))
                        .small()
                        .ghost()
                        .label(tab.label())
                        .selected(current == Some(tab))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select(tab, cx)))
                }),
            );
        let body = match current {
            Some(PanelTab::Plan) => self.render_plan(&thread, cx),
            Some(PanelTab::Files) => self.render_files(&thread, cx),
            Some(PanelTab::Agents) => self.render_agents(&thread, cx),
            Some(PanelTab::State) => self.render_state(&thread),
            Some(PanelTab::Timeline) => timeline::render(&thread, cx),
            Some(PanelTab::Events) => self.events.clone().into_any_element(),
            None => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("Plans, files, subagents and state appear here when the agent uses them.")
                .into_any_element(),
        };
        v_flex()
            .id("side-panel")
            .size_full()
            .bg(theme.sidebar)
            .border_l_1()
            .border_color(theme.border)
            .child(tabs)
            .child(if current == Some(PanelTab::Events) {
                // It scrolls by itself, and only draws the rows on screen.
                div().flex_1().min_h_0().child(body).into_any_element()
            } else {
                div()
                    .id("side-panel-body")
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .overflow_y_scrollbar()
                    .child(body)
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use sewana_core::Event;

    use super::*;

    fn apply(thread: &mut Thread, events: &[Value]) {
        for e in events {
            let event = Event::from_json(&e.to_string()).expect("event");
            thread.apply(&event);
        }
    }

    #[test]
    fn a_finished_write_todos_call_wins_over_a_stale_snapshot() {
        let mut thread = Thread::new("t");
        let plan = |status: &str| json!({"todos": [{"content": "Research", "status": status}]});
        apply(
            &mut thread,
            &[
                json!({"type": "RUN_STARTED", "threadId": "t", "runId": "r"}),
                json!({"type": "STATE_SNAPSHOT", "snapshot": plan("in_progress")}),
            ],
        );
        assert_eq!(todos(&thread)[0]["status"], "in_progress", "state when no call has finished");

        let args = plan("completed").to_string();
        apply(
            &mut thread,
            &[
                json!({"type": "TOOL_CALL_START", "toolCallId": "c1", "toolCallName": "write_todos"}),
                json!({"type": "TOOL_CALL_ARGS", "toolCallId": "c1", "delta": args}),
                json!({"type": "TOOL_CALL_END", "toolCallId": "c1"}),
            ],
        );
        assert_eq!(todos(&thread)[0]["status"], "in_progress", "in flight: the snapshot still rules");
        apply(
            &mut thread,
            &[json!({"type": "TOOL_CALL_RESULT", "messageId": "m1", "toolCallId": "c1", "content": "ok"})],
        );
        assert_eq!(todos(&thread)[0]["status"], "completed", "the finished call, before any new snapshot");
    }
}

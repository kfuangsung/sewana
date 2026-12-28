//! The conversation: a virtualized message list, tool call cards with approvals, and the
//! composer.

mod attachments;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::{
    AnyElement, AnyView, App, AppContext, ClickEvent, Context, Entity, EventEmitter, ExternalPaths,
    FocusHandle, Focusable, Image, InteractiveElement, IntoElement, KeyDownEvent, ObjectFit, ParentElement,
    Render, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, StyledImage, Subscription,
    Window,
    assets::IconName as MoreIcons,
    component::{
        ActiveTheme, Disableable, IconName, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputEvent, Textarea, TextareaState},
        message_scroller::{MessageScroller, MessageScrollerState},
        spinner::Spinner,
        tag::Tag,
        text::{TextView, TextViewState},
        v_flex,
    },
    div, img,
    prelude::FluentBuilder,
    px,
};
use serde_json::{Value, json};
use sewana_core::Interrupt;
use sewana_store::{
    Attachment, Change, ChatMessage, Role, RunStatus, SubagentStatus, Thread, ToolCallState, ToolCallStatus,
    UserInput,
};

use crate::{
    markdown::{args_summary, fenced, json_block},
    model::{PART_BYTES, Row, RowLayout, ThreadChanged, ThreadModel, split_markdown},
    panels::subagent_status_label,
    renderers::ToolRenderers,
};

/// What the user asked for; the app turns these into runs.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatEvent {
    /// It carries files only from an [attachable](ChatView::set_attachable) chat.
    Send(UserInput),
    Cancel,
    /// The close button of a [closable](ChatView::set_closable) chat.
    Close,
    /// Answer one pending interrupt.
    Answer {
        interrupt_id: String,
        approved: bool,
    },
    /// Go back to a user message and send `text` in its place, with the same files, as a new
    /// version of the chat.
    /// This and the events below only come from a [rewindable](ChatView::set_rewindable) chat.
    Edit {
        message_id: String,
        text: String,
    },
    /// Send a user message again, as a new version of the chat.
    Retry {
        message_id: String,
    },
    /// Start another chat from everything up to the answer to a user message.
    Branch {
        message_id: String,
    },
    /// Show another version of a user message and what followed it (0 is the oldest).
    ShowVersion {
        message_id: String,
        version: usize,
    },
}

/// A user message being edited in place.
struct Editing {
    message_id: String,
    input: Entity<TextareaState>,
    _subscription: Subscription,
}

/// Shown in an empty chat unless [`ChatView::set_welcome`] says otherwise.
pub const DEFAULT_WELCOME: &str = "Ask the agent something to start.";

pub struct ChatView {
    model: Entity<ThreadModel>,
    layout: RowLayout,
    scroller: Entity<MessageScrollerState>,
    composer: Entity<TextareaState>,
    renderers: ToolRenderers,
    /// Per-message markdown state, fed incrementally while text streams.
    texts: HashMap<String, Entity<TextViewState>>,
    expanded: HashSet<String>,
    collapsed: HashSet<String>,
    /// Interrupts answered locally but not yet sent (several may be pending at once).
    answered: HashMap<String, bool>,
    /// Offer to edit, retry and branch.
    rewindable: bool,
    editing: Option<Editing>,
    /// Offer to attach files.
    attachable: bool,
    attachments: Vec<Attachment>,
    attach_error: Option<SharedString>,
    /// Batches of files being read; sending waits for them.
    reading: usize,
    pictures: HashMap<usize, attachments::Picture>,
    /// Versions to switch between, by user message (0 is the first): shown version, count.
    versions: HashMap<usize, (usize, usize)>,
    /// Shown to the right of the conversation, above the same composer.
    beside: Option<AnyView>,
    composer_visible: bool,
    closable: bool,
    /// Something besides this thread is still running.
    busy: bool,
    title: SharedString,
    subtitle: SharedString,
    connected: bool,
    welcome: SharedString,
    logo: Option<Arc<Image>>,
    suggestions: Vec<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChatEvent> for ChatView {}

impl ChatView {
    pub fn new(
        model: Entity<ThreadModel>,
        renderers: ToolRenderers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let layout = RowLayout::build(&model.read(cx).thread);
        let count = layout.len();
        let scroller = cx.new(|cx| MessageScrollerState::new(count, cx));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 10)
                .placeholder("Message the agent…  (Enter to send, Shift+Enter for a new line)")
                .submit_on_enter(true)
        });
        let subscriptions = vec![
            cx.subscribe(&model, |this, _, event: &ThreadChanged, cx| this.on_thread_changed(event, cx)),
            cx.subscribe_in(&composer, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    this.submit(window, cx);
                }
            }),
        ];
        ChatView {
            model,
            layout,
            scroller,
            composer,
            renderers,
            texts: HashMap::new(),
            expanded: HashSet::new(),
            collapsed: HashSet::new(),
            answered: HashMap::new(),
            rewindable: false,
            editing: None,
            attachable: false,
            attachments: Vec::new(),
            attach_error: None,
            reading: 0,
            pictures: HashMap::new(),
            versions: HashMap::new(),
            beside: None,
            composer_visible: true,
            closable: false,
            busy: false,
            title: "New chat".into(),
            subtitle: SharedString::default(),
            connected: true,
            welcome: DEFAULT_WELCOME.into(),
            logo: None,
            suggestions: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    pub fn model(&self) -> &Entity<ThreadModel> {
        &self.model
    }

    pub fn set_header(
        &mut self,
        title: impl Into<SharedString>,
        subtitle: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.title = title.into();
        self.subtitle = subtitle.into();
        cx.notify();
    }

    /// Whether there is an agent to send to (the composer is disabled otherwise).
    pub fn set_connected(&mut self, connected: bool, cx: &mut Context<Self>) {
        self.connected = connected;
        cx.notify();
    }

    /// Show another view, such as a second chat, to the right of the conversation. The composer
    /// stays below both.
    pub fn set_beside(&mut self, view: Option<AnyView>, cx: &mut Context<Self>) {
        self.beside = view;
        cx.notify();
    }

    pub fn set_composer_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.composer_visible = visible;
        cx.notify();
    }

    /// Show a close button in the header.
    pub fn set_closable(&mut self, closable: bool, cx: &mut Context<Self>) {
        self.closable = closable;
        cx.notify();
    }

    /// Hold back sending, and offer to stop, although this thread may be idle.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        if self.busy != busy {
            self.busy = busy;
            cx.notify();
        }
    }

    fn is_running(&self, cx: &App) -> bool {
        self.busy || self.model.read(cx).thread.is_running()
    }

    /// Offer to edit messages, retry answers and branch. Off by default: it is for apps that keep
    /// the history and handle the [`ChatEvent`]s for it.
    pub fn set_rewindable(&mut self, rewindable: bool, cx: &mut Context<Self>) {
        if self.rewindable != rewindable {
            self.rewindable = rewindable;
            self.scroller.update(cx, |scroller, cx| scroller.remeasure(cx));
            cx.notify();
        }
    }

    /// Which user messages (0 is the first) have several versions: the one shown, and how many.
    pub fn set_versions(&mut self, versions: HashMap<usize, (usize, usize)>, cx: &mut Context<Self>) {
        if self.versions != versions {
            self.versions = versions;
            self.scroller.update(cx, |scroller, cx| scroller.remeasure(cx));
            cx.notify();
        }
    }

    fn remeasure_message(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(ix) = self.layout.position(&Row::Message(id.to_string())) {
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(ix..ix + 1, cx));
        }
        cx.notify();
    }

    fn start_editing(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_editing(cx);
        let Some(text) = self.model.read(cx).thread.message(id).map(|m| m.content.clone()) else { return };
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 10).submit_on_enter(true));
        input.update(cx, |state, cx| {
            let end = text.len();
            state.set_value(text, window, cx);
            state.set_selected_range(end..end, cx);
            state.focus(window, cx);
        });
        let subscription = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => this.submit_edit(cx),
            InputEvent::Change => {
                if let Some(id) = this.editing.as_ref().map(|e| e.message_id.clone()) {
                    this.remeasure_message(&id, cx); // it may have grown a line
                }
            }
            _ => {}
        });
        self.editing = Some(Editing { message_id: id.to_string(), input, _subscription: subscription });
        self.remeasure_message(id, cx);
    }

    fn stop_editing(&mut self, cx: &mut Context<Self>) {
        if let Some(editing) = self.editing.take() {
            self.remeasure_message(&editing.message_id, cx);
        }
    }

    fn submit_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else { return };
        let text = editing.input.read(cx).value().trim().to_string();
        let thread = &self.model.read(cx).thread;
        let has_files = thread.message(&editing.message_id).is_some_and(|m| !m.attachments.is_empty());
        if (text.is_empty() && !has_files) || !self.connected || thread.is_running() {
            return;
        }
        let message_id = editing.message_id.clone();
        self.stop_editing(cx);
        cx.emit(ChatEvent::Edit { message_id, text });
    }

    /// What an empty chat shows: a line of text, and messages to send with one click.
    pub fn set_welcome<S: Into<SharedString>>(
        &mut self,
        text: impl Into<SharedString>,
        suggestions: impl IntoIterator<Item = S>,
        cx: &mut Context<Self>,
    ) {
        self.welcome = text.into();
        self.suggestions = suggestions.into_iter().map(Into::into).collect();
        cx.notify();
    }

    pub fn logo(&self) -> Option<&Arc<Image>> {
        self.logo.as_ref()
    }

    pub fn welcome(&self) -> &str {
        &self.welcome
    }

    /// The agent's logo, shown in the header and in an empty chat.
    pub fn set_logo(&mut self, logo: Option<Arc<Image>>, cx: &mut Context<Self>) {
        self.logo = logo;
        cx.notify();
    }

    pub fn row_count(&self) -> usize {
        self.layout.len()
    }

    pub fn rows(&self) -> &[Row] {
        &self.layout.rows
    }

    /// Put the cursor in the composer of `chat`.
    pub fn focus_composer(chat: &Entity<ChatView>, window: &mut Window, cx: &mut App) {
        let composer = chat.read(cx).composer.clone();
        composer.update(cx, |state, cx| state.focus(window, cx));
    }

    /// Replace the text in the composer of `chat` (e.g. to prefill a draft); nothing is sent.
    pub fn set_draft(chat: &Entity<ChatView>, text: &str, window: &mut Window, cx: &mut App) {
        let composer = chat.read(cx).composer.clone();
        composer.update(cx, |state, cx| state.set_value(text.to_string(), window, cx));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        let nothing = text.is_empty() && self.attachments.is_empty();
        if nothing || self.reading > 0 || !self.connected || self.is_running(cx) {
            return;
        }
        self.composer.update(cx, |state, cx| state.set_value("", window, cx));
        self.attach_error = None;
        cx.emit(ChatEvent::Send(UserInput { text, attachments: std::mem::take(&mut self.attachments) }));
    }

    fn on_thread_changed(&mut self, event: &ThreadChanged, cx: &mut Context<Self>) {
        // Feed streamed text to its markdown state; `set_text` appends when the new text
        // extends the old, so only the tail is reparsed.
        let mut updates = Vec::new();
        {
            let thread = &self.model.read(cx).thread;
            for change in &event.changes {
                if let Change::Message(id) = change
                    && let Some(message) = thread.message(id)
                {
                    let parts = part_ranges(message);
                    for (k, range) in parts.iter().enumerate() {
                        if let Some(state) = self.texts.get(&part_key(id, k)) {
                            updates.push((state.clone(), message.content[range.clone()].to_string()));
                        }
                    }
                }
            }
        }
        if event.changes.iter().any(|c| matches!(c, Change::Messages)) {
            self.texts.clear();
            self.answered.clear();
            self.editing = None;
            updates.clear();
            self.drop_old_pictures(cx);
        }
        for (state, content) in updates {
            state.update(cx, |state, cx| state.set_text(&content, cx));
        }
        if event.changes.iter().any(|c| matches!(c, Change::Run(_))) {
            // A new run answers (or invalidates) what was clicked before.
            let pending: HashSet<String> =
                self.model.read(cx).thread.pending_interrupts().iter().map(|i| i.id.clone()).collect();
            self.answered.retain(|id, _| pending.contains(id));
        }
        let thread = &self.model.read(cx).thread;
        let new_layout = RowLayout::build(thread);
        let old_len = self.layout.len();
        let mut touched: Vec<usize> =
            event.changes.iter().flat_map(|c| new_layout.affected(thread, c)).collect();
        if new_layout.rows == self.layout.rows {
            touched.sort_unstable();
            touched.dedup();
            self.scroller.update(cx, |scroller, cx| {
                for ix in touched {
                    scroller.remeasure_items(ix..ix + 1, cx);
                }
            });
        } else if new_layout.rows.starts_with(&self.layout.rows) {
            let added = new_layout.len() - old_len;
            self.scroller.update(cx, |scroller, cx| {
                scroller.append(added, cx);
                if old_len > 0 {
                    scroller.remeasure_items(old_len - 1..old_len, cx);
                }
            });
        } else {
            // Rows were inserted or removed in the middle (e.g. a messages snapshot).
            let common = new_layout.rows.iter().zip(&self.layout.rows).take_while(|(a, b)| a == b).count();
            let new_len = new_layout.len();
            self.scroller.update(cx, |scroller, cx| {
                scroller.splice(common..old_len, new_len - common, cx);
                if common > 0 {
                    // Its spacing depends on the row after it, which changed.
                    scroller.remeasure_items(common - 1..common, cx);
                }
            });
        }
        self.layout = new_layout;
        cx.notify();
    }

    fn text_state(&mut self, message: &ChatMessage, cx: &mut Context<Self>) -> Entity<TextViewState> {
        self.part_state(message, 0, cx)
    }

    /// Markdown state for part `k` of a message (the whole text for unsplit messages).
    fn part_state(
        &mut self,
        message: &ChatMessage,
        k: usize,
        cx: &mut Context<Self>,
    ) -> Entity<TextViewState> {
        let key = part_key(&message.id, k);
        if let Some(state) = self.texts.get(&key) {
            return state.clone();
        }
        let content =
            part_ranges(message).get(k).map(|r| message.content[r.clone()].to_string()).unwrap_or_default();
        let state = cx.new(|cx| TextViewState::markdown(&content, cx).selectable(true));
        self.texts.insert(key, state.clone());
        state
    }

    fn render_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.layout.rows.get(ix).cloned() else {
            return div().into_any_element();
        };
        let body = match &row {
            Row::Message(id) => self.render_message(id, cx),
            Row::MessagePart(id, k) => match self.model.read(cx).thread.message(id).cloned() {
                Some(message) => {
                    let state = self.part_state(&message, *k, cx);
                    div().w_full().child(TextView::new(&state)).into_any_element()
                }
                None => div().into_any_element(),
            },
            Row::Reasoning(id) => self.render_reasoning(id, cx),
            Row::ToolCall(id) => self.render_tool_call(id, window, cx),
            Row::Subagent(id) => self.render_subagent(id, cx),
            Row::RunNotice(id) => self.render_notice(id, cx),
            Row::TurnEnd(id) => self.render_turn_end(id, cx),
            Row::Working => h_flex()
                .gap_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(Spinner::new().small())
                .child("Working…")
                .into_any_element(),
        };
        let gap = self.layout.spacing_after(ix);
        div().w_full().max_w(px(860.)).mx_auto().px_4().pb(px(gap)).child(body).into_any_element()
    }

    fn render_message(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(message) = self.model.read(cx).thread.message(id).cloned() else {
            return div().into_any_element();
        };
        let theme = cx.theme().clone();
        match message.role {
            Role::User if self.editing.as_ref().is_some_and(|e| e.message_id == id) => {
                self.render_editor(id, cx)
            }
            Role::User => {
                let state = self.text_state(&message, cx);
                let files = self.render_sent_files(&message, cx);
                let busy = !self.connected || self.model.read(cx).thread.is_running();
                let edit_id = message.id.clone();
                v_flex()
                    .w_full()
                    .items_end()
                    .gap_1()
                    .children(files)
                    .child(
                        h_flex()
                            .group("user-message")
                            .w_full()
                            .justify_end()
                            .gap_1()
                            .when(self.rewindable && !busy, |el| {
                                el.child(
                                    div().invisible().group_hover("user-message", |s| s.visible()).child(
                                        Button::new(SharedString::from(format!("edit-{id}")))
                                            .xsmall()
                                            .ghost()
                                            .icon(MoreIcons::Pencil)
                                            .tooltip("Edit and send again")
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, window, cx| {
                                                    this.start_editing(&edit_id, window, cx)
                                                },
                                            )),
                                    ),
                                )
                            })
                            .when(!message.content.is_empty(), |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("msg-{}", message.id)))
                                        .max_w(px(620.))
                                        .px_3()
                                        .py_2()
                                        .rounded_lg()
                                        .bg(theme.secondary)
                                        .text_color(theme.secondary_foreground)
                                        .child(TextView::new(&state)),
                                )
                            }),
                    )
                    .children(self.render_versions(id, cx))
                    .into_any_element()
            }
            Role::Activity => {
                let (kind, content) = message.activity.clone().unwrap_or_default();
                v_flex()
                    .gap_1()
                    .child(div().text_xs().text_color(theme.muted_foreground).child(SharedString::from(kind)))
                    .child(TextView::markdown(format!("activity-{}", message.id), json_block(&content)))
                    .into_any_element()
            }
            Role::Tool => {
                let state = self.text_state(&message, cx);
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(TextView::new(&state))
                    .into_any_element()
            }
            _ => {
                let state = self.text_state(&message, cx);
                div()
                    .id(SharedString::from(format!("msg-{}", message.id)))
                    .w_full()
                    .child(TextView::new(&state))
                    .into_any_element()
            }
        }
    }

    fn render_editor(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(editing) = &self.editing else { return div().into_any_element() };
        v_flex()
            .id(SharedString::from(format!("editor-{id}")))
            .w_full()
            .gap_2()
            .p_2()
            .rounded_lg()
            .border_1()
            .border_color(theme.ring)
            .bg(theme.background)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.stop_editing(cx);
                }
            }))
            .child(Textarea::new(&editing.input).appearance(false))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("The current version is kept, and so are attached files."),
                    )
                    .child(
                        Button::new("edit-cancel")
                            .small()
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.stop_editing(cx))),
                    )
                    .child(
                        Button::new("edit-send")
                            .small()
                            .primary()
                            .label("Send")
                            .disabled(!self.connected || self.model.read(cx).thread.is_running())
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.submit_edit(cx))),
                    ),
            )
            .into_any_element()
    }

    /// `‹ 2 / 3 ›` under a user message that was edited or retried.
    fn render_versions(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.versions.is_empty() {
            return None;
        }
        let nth = self
            .model
            .read(cx)
            .thread
            .main_messages()
            .filter(|m| m.role == Role::User)
            .position(|m| m.id == id)?;
        let (shown, count) = *self.versions.get(&nth)?;
        let step = |name: &str, icon: IconName, to: Option<usize>, cx: &mut Context<Self>| {
            let message_id = id.to_string();
            Button::new(SharedString::from(format!("{name}-version-{id}")))
                .xsmall()
                .ghost()
                .icon(icon)
                .disabled(to.is_none())
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    if let Some(version) = to {
                        cx.emit(ChatEvent::ShowVersion { message_id: message_id.clone(), version })
                    }
                }))
        };
        let next = Some(shown + 1).filter(|n| *n < count);
        Some(
            h_flex()
                .gap_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(step("previous", IconName::ChevronLeft, shown.checked_sub(1), cx))
                .child(SharedString::from(format!("{} / {count}", shown + 1)))
                .child(step("next", IconName::ChevronRight, next, cx))
                .into_any_element(),
        )
    }

    fn render_turn_end(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        if !self.rewindable {
            return div().into_any_element();
        }
        let busy = !self.connected || self.model.read(cx).thread.is_running();
        let (retry, branch) = (id.to_string(), id.to_string());
        h_flex()
            .gap_1()
            .text_color(cx.theme().muted_foreground)
            .child(
                Button::new(SharedString::from(format!("retry-{id}")))
                    .xsmall()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .tooltip("Try again")
                    .disabled(busy)
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        cx.emit(ChatEvent::Retry { message_id: retry.clone() })
                    })),
            )
            .child(
                Button::new(SharedString::from(format!("branch-{id}")))
                    .xsmall()
                    .ghost()
                    .icon(MoreIcons::GitBranch)
                    .tooltip("Continue from here in a new chat")
                    .disabled(busy)
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        cx.emit(ChatEvent::Branch { message_id: branch.clone() })
                    })),
            )
            .into_any_element()
    }

    fn render_reasoning(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(message) = self.model.read(cx).thread.message(id).cloned() else {
            return div().into_any_element();
        };
        let open = self.expanded.contains(id);
        let theme = cx.theme().clone();
        let key = id.to_string();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .id(SharedString::from(format!("reasoning-{id}")))
                    .gap_1()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                    .child(if message.streaming { "Thinking…" } else { "Thought" })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if !this.expanded.remove(&key) {
                            this.expanded.insert(key.clone());
                        }
                        cx.notify();
                    })),
            )
            .when(open, |el| {
                let state = self.text_state(&message, cx);
                el.child(
                    div()
                        .pl_4()
                        .border_l_2()
                        .border_color(theme.border)
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(TextView::new(&state)),
                )
            })
            .into_any_element()
    }

    fn pending_interrupt(&self, call: &ToolCallState, thread: &Thread) -> Option<Interrupt> {
        let pending = thread.pending_interrupts();
        pending
            .iter()
            .find(|i| i.tool_call_id.as_deref() == Some(&call.id))
            .or_else(|| {
                // An interrupt that names no tool call belongs to the one waiting for approval.
                (call.status == ToolCallStatus::AwaitingApproval)
                    .then(|| pending.iter().find(|i| i.tool_call_id.is_none()))
                    .flatten()
            })
            .cloned()
    }

    fn render_tool_call(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let model = self.model.read(cx);
        let Some(call) = model.thread.tool_call(id).cloned() else {
            return div().into_any_element();
        };
        let interrupt = self.pending_interrupt(&call, &model.thread);
        let thread = model.thread.clone();
        let theme = cx.theme().clone();
        let awaiting = interrupt.is_some();
        let open = if awaiting { !self.collapsed.contains(id) } else { self.expanded.contains(id) };
        let args = call.parsed_args();
        let summary = args.as_ref().map(|a| args_summary(a, 72)).unwrap_or_default();

        let status: AnyElement = match call.status {
            ToolCallStatus::Streaming | ToolCallStatus::Called => Spinner::new().xsmall().into_any_element(),
            ToolCallStatus::AwaitingApproval => {
                Tag::warning().small().child("Needs approval").into_any_element()
            }
            ToolCallStatus::AwaitingClient => {
                Tag::info().small().child("Waiting for client").into_any_element()
            }
            ToolCallStatus::Completed => {
                div().text_color(theme.success).child(IconName::CircleCheck).into_any_element()
            }
            ToolCallStatus::Abandoned => Tag::secondary().small().child("Stopped").into_any_element(),
        };
        let key = id.to_string();
        let header = h_flex()
            .id(SharedString::from(format!("tool-{id}")))
            .gap_2()
            .px_3()
            .py_2()
            .cursor_pointer()
            .child(div().text_color(theme.muted_foreground).child(IconName::SquareTerminal))
            .child(div().text_sm().font_semibold().child(SharedString::from(call.name.clone())))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(SharedString::from(summary)),
            )
            .child(status)
            .child(div().text_color(theme.muted_foreground).child(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            }))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let set = if awaiting { &mut this.collapsed } else { &mut this.expanded };
                if !set.remove(&key) {
                    set.insert(key.clone());
                }
                cx.notify();
            }));

        let body = open.then(|| {
            let custom = self.renderers.get(&call.name).and_then(|render| render(&call, &thread, window, cx));
            let generic = || {
                let mut parts = Vec::new();
                if !call.args.trim().is_empty() {
                    let text = match &args {
                        Some(value) => json_block(value),
                        None => fenced("json", &call.args),
                    };
                    parts.push(
                        TextView::markdown(format!("tool-{}-args", call.id), text)
                            .selectable(true)
                            .into_any_element(),
                    );
                }
                parts
            };
            let mut body = v_flex().gap_2().px_3().pb_3();
            body = match custom {
                Some(el) => body.child(el),
                None => body.children(generic()),
            };
            if let Some(result) = call.result.as_ref().filter(|r| !r.trim().is_empty())
                && !matches!(call.name.as_str(), "read_file" | "ls")
            {
                let text = match serde_json::from_str::<Value>(result) {
                    Ok(value @ (Value::Object(_) | Value::Array(_))) => json_block(&value),
                    _ => fenced("", result),
                };
                body = body.child(
                    v_flex()
                        .gap_1()
                        .child(div().text_xs().text_color(theme.muted_foreground).child("Result"))
                        .child(TextView::markdown(format!("tool-{}-result", call.id), text).selectable(true)),
                );
            }
            body
        });

        let approval = interrupt.map(|interrupt| {
            let answered = self.answered.get(&interrupt.id).copied();
            let message = interrupt
                .message
                .clone()
                .unwrap_or_else(|| format!("The agent wants to run `{}`.", call.name));
            let (approve_id, reject_id) = (interrupt.id.clone(), interrupt.id.clone());
            h_flex()
                .gap_2()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(theme.border)
                .bg(theme.warning.opacity(0.08))
                .child(div().flex_1().text_sm().child(SharedString::from(message)))
                .child(
                    Button::new(SharedString::from(format!("reject-{}", call.id)))
                        .small()
                        .outline()
                        .label(if answered == Some(false) { "Rejected" } else { "Reject" })
                        .disabled(answered.is_some())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.answer(reject_id.clone(), false, cx);
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("approve-{}", call.id)))
                        .small()
                        .primary()
                        .label(if answered == Some(true) { "Approved" } else { "Approve" })
                        .disabled(answered.is_some())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.answer(approve_id.clone(), true, cx);
                        })),
                )
        });

        v_flex()
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(if awaiting { theme.warning } else { theme.border })
            .bg(theme.background)
            .overflow_hidden()
            .child(header)
            .children(body)
            .children(approval)
            .into_any_element()
    }

    fn answer(&mut self, interrupt_id: String, approved: bool, cx: &mut Context<Self>) {
        if self.answered.contains_key(&interrupt_id) {
            return;
        }
        self.answered.insert(interrupt_id.clone(), approved);
        cx.emit(ChatEvent::Answer { interrupt_id, approved });
        cx.notify();
    }

    fn render_subagent(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let model = self.model.read(cx);
        let Some(sub) = model.thread.subagent(id).cloned() else {
            return div().into_any_element();
        };
        let messages: Vec<ChatMessage> = model.thread.subagent_messages(id).cloned().collect();
        let tools: Vec<ToolCallState> = model
            .thread
            .tool_calls
            .iter()
            .filter(|c| c.subagent_run_id.as_deref() == Some(id))
            .cloned()
            .collect();
        let theme = cx.theme().clone();
        let open = !self.collapsed.contains(id);
        let key = id.to_string();
        let running = sub.status == SubagentStatus::Running;
        v_flex()
            .ml_6()
            .pl_3()
            .border_l_2()
            .border_color(theme.border)
            .gap_1()
            .child(
                h_flex()
                    .id(SharedString::from(format!("subagent-{id}")))
                    .gap_2()
                    .cursor_pointer()
                    .text_sm()
                    .child(div().text_color(theme.muted_foreground).child(IconName::Bot))
                    .child(div().font_semibold().child(SharedString::from(sub.name.clone())))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(SharedString::from(subagent_status_label(&sub.status))),
                    )
                    .when(running, |el| el.child(Spinner::new().xsmall()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        if !this.collapsed.remove(&key) {
                            this.collapsed.insert(key.clone());
                        }
                        cx.notify();
                    })),
            )
            .when(open, |el| {
                el.children(
                    messages
                        .iter()
                        .filter(|m| m.role == Role::Assistant && !m.content.trim().is_empty())
                        .map(|m| {
                            let state = self.text_state(m, cx);
                            div().text_sm().child(TextView::new(&state))
                        }),
                )
                .children(tools.iter().map(|call| {
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(IconName::SquareTerminal)
                        .child(SharedString::from(call.name.clone()))
                        .child(SharedString::from(
                            call.parsed_args().map(|a| args_summary(&a, 60)).unwrap_or_default(),
                        ))
                }))
            })
            .into_any_element()
    }

    fn render_notice(&mut self, run_id: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = self.model.read(cx).thread.runs.iter().find(|r| r.id == run_id).cloned() else {
            return div().into_any_element();
        };
        let theme = cx.theme().clone();
        let (color, text) = match &run.status {
            RunStatus::Failed { code: Some(code), .. } if code == "cancelled" => {
                (theme.muted_foreground, "Stopped.".to_string())
            }
            RunStatus::Failed { message, code } => (
                theme.danger,
                match code {
                    Some(code) => format!("The run failed ({code}): {message}"),
                    None => format!("The run failed: {message}"),
                },
            ),
            _ => (theme.muted_foreground, "Stopped.".to_string()),
        };
        h_flex()
            .gap_2()
            .text_sm()
            .text_color(color)
            .child(IconName::TriangleAlert)
            .child(div().flex_1().child(SharedString::from(text)))
            .into_any_element()
    }
}

impl Focusable for ChatView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.composer.read(cx).focus_handle(cx)
    }
}

impl Render for ChatView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let running = self.is_running(cx);
        let empty = self.layout.is_empty();
        let view = cx.entity().downgrade();
        let list = MessageScroller::new("chat-list", self.scroller.clone(), move |ix, window, cx| {
            view.upgrade()
                .map(|view| view.update(cx, |this, cx| this.render_row(ix, window, cx)))
                .unwrap_or_else(|| div().into_any_element())
        })
        // Rows space themselves (see RowLayout::spacing_after).
        .with_row_style(StyleRefinement::default().pb_0())
        .size_full();

        let header = h_flex()
            .h(px(44.))
            .px_4()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .children(
                self.logo.clone().map(|logo| img(logo).size_5().flex_none().object_fit(ObjectFit::Contain)),
            )
            .child(div().text_sm().font_semibold().truncate().child(self.title.clone()))
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(self.subtitle.clone()),
            )
            .when(self.closable, |el| {
                el.child(
                    Button::new("close-chat")
                        .xsmall()
                        .ghost()
                        .icon(IconName::Close)
                        .tooltip("Close this side")
                        .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ChatEvent::Close))),
                )
            });

        let send = if running {
            Button::new("stop")
                .small()
                .danger()
                .icon(IconName::Pause)
                .label("Stop")
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ChatEvent::Cancel)))
        } else {
            Button::new("send")
                .small()
                .primary()
                .icon(IconName::ArrowUp)
                .label("Send")
                .disabled(!self.connected)
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.submit(window, cx)))
        };

        let files = self.render_waiting_files(cx);
        let attach = self.render_attach_button(cx);
        let paste = cx.entity().downgrade();
        let composer = div().w_full().max_w(px(860.)).mx_auto().px_4().pb_4().pt_2().child(
            v_flex()
                .gap_2()
                .p_2()
                .rounded_xl()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .children(files)
                .child(Textarea::new(&self.composer).appearance(false).disabled(!self.connected).on_paste(
                    move |item, _, cx| paste.update(cx, |this, cx| this.paste(item, cx)).unwrap_or(false),
                ))
                .child(h_flex().justify_between().gap_2().child(attach).child(send)),
        );

        let conversation = div().flex_1().min_h_0().relative().child(list).when(empty, |el| {
            el.child(
                v_flex()
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_color(theme.muted_foreground)
                    .child(match self.logo.clone() {
                        Some(logo) => img(logo).size_16().object_fit(ObjectFit::Contain).into_any_element(),
                        None => div().text_2xl().child(IconName::Bot).into_any_element(),
                    })
                    .px_4()
                    .child(div().text_sm().text_center().child(self.welcome.clone()))
                    .children(self.suggestions.iter().enumerate().map(|(ix, text)| {
                        let message = text.clone();
                        Button::new(("suggestion", ix))
                            .small()
                            .outline()
                            .label(text.clone())
                            .disabled(!self.connected || running)
                            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                cx.emit(ChatEvent::Send(message.as_ref().into()))
                            }))
                    })),
            )
        });
        let chat = v_flex().flex_1().min_w_0().h_full().child(header).child(conversation);
        v_flex()
            .id("chat-view")
            .size_full()
            .bg(theme.background)
            .when(self.attachable && self.connected, |el| {
                el.drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().drop_target)).on_drop(
                    cx.listener(|this, paths: &ExternalPaths, _, cx| {
                        this.attach_files(paths.paths().to_vec(), cx)
                    }),
                )
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(chat)
                    .children(self.beside.clone().map(|view| div().flex_1().min_w_0().h_full().child(view))),
            )
            .when(self.composer_visible, |el| el.child(composer))
    }
}

fn part_key(id: &str, k: usize) -> String {
    if k == 0 { id.to_string() } else { format!("{id}#{k}") }
}

/// Assistant messages render in parts (see [`split_markdown`]); others whole.
fn part_ranges(message: &ChatMessage) -> Vec<std::ops::Range<usize>> {
    if message.role == Role::Assistant && message.subagent_run_id.is_none() {
        split_markdown(&message.content, PART_BYTES)
    } else {
        std::iter::once(0..message.content.len()).collect()
    }
}

/// The resume payload for an approval.
pub fn approval_payload(approved: bool) -> Value {
    if approved {
        json!({ "approved": true })
    } else {
        json!({ "approved": false, "reason": "Rejected in Sewana" })
    }
}

//! The desktop app: threads and agents on the left, the conversation in the middle, the
//! agent workspace (plan, files, subagents, state, timeline) on the right.
//!
//! Data flow: the transport delivers `RunUpdate`s on a channel; a foreground task drains
//! it in batches, appends each batch to the SQLite log and applies it to the thread model,
//! which notifies the views once per batch.

use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc, time::Duration};

use gpui_kit::{
    AnyElement, AppContext, AsyncApp, Bounds, ClickEvent, Context, Decorations, Entity, Image,
    InteractiveElement, IntoElement, KeyBinding, ObjectFit, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, TitlebarOptions, WeakEntity, Window,
    WindowOptions, actions,
    assets::IconName as MoreIcons,
    component::{
        ActiveTheme, IconName, Sizable, StyledExt, ThemeMode, TitleBar,
        button::{Button, ButtonVariants},
        h_flex,
        scroll::ScrollableElement,
        v_flex,
    },
    div, img,
    prelude::FluentBuilder,
    px, relative, size,
};
use serde_json::json;
use sewana_core::{Event, ResumeEntry};
use sewana_store::{LogEntry, Media, PersistError, Store, Thread, ThreadSummary, UserInput, Variants};
use sewana_transport::{AgentEndpoint, AgentInfo, Branding, RunHandle, RunUpdate, Transport, TransportError};
use sewana_ui::{ChatEvent, ChatView, PanelEvent, SidePanel, ThreadModel, ToolRenderers, approval_payload};

use crate::{
    appearance::{self, Themes},
    connections::{Connection, ConnectionKind},
    launcher::{ConnectForm, ConnectFormEvent},
    look_form::LookForm,
    settings::{SavedWindow, Settings, ThemeChoice, data_dir},
    tail::now_ms,
};

mod appearance_panel;
mod compare;
mod looks;
mod recordings;
mod tokens;

use appearance_panel::AppearancePanel;
use compare::Comparison;
use recordings::Replay;
use tokens::{Keychain, TokenStore};

actions!(
    sewana,
    [
        /// Enter or leave fullscreen (F11; Ctrl+Cmd+F on macOS).
        ToggleFullscreen
    ]
);

/// What the workspace needs from a transport. The app uses [`Transport`]; tests use a
/// fake whose channels they drive themselves.
pub trait AgentClient {
    fn run(&self, endpoint: &AgentEndpoint, input: sewana_core::RunAgentInput) -> RunHandle;
    /// Ask an agent who it is; `None` when this client cannot.
    fn info(
        &self,
        endpoint: &AgentEndpoint,
    ) -> Option<async_channel::Receiver<Result<Option<AgentInfo>, TransportError>>>;
    /// Stop agents this client launched (on quit).
    fn shutdown(&self) {}
}

impl AgentClient for Transport {
    fn run(&self, endpoint: &AgentEndpoint, input: sewana_core::RunAgentInput) -> RunHandle {
        Transport::run(self, endpoint, input)
    }

    fn info(
        &self,
        endpoint: &AgentEndpoint,
    ) -> Option<async_channel::Receiver<Result<Option<AgentInfo>, TransportError>>> {
        Some(Transport::info(self, endpoint))
    }

    fn shutdown(&self) {
        self.shutdown_agents();
    }
}

/// A run in flight, and the task draining its updates.
struct ActiveRun {
    /// The first version of the chat it runs in.
    root: Option<String>,
    /// The connection it runs on; another one may be selected by now.
    agent: String,
    handle: Rc<RunHandle>,
    _task: Task<()>,
}

pub struct Workspace {
    settings: Settings,
    tokens: Rc<dyn TokenStore>,
    /// The connection whose token the keychain is fetching, and a message to send after.
    waiting_for_token: Option<(String, Option<UserInput>)>,
    /// Write settings changes to disk (off in tests).
    persist_settings: bool,
    store: Option<Rc<RefCell<Store>>>,
    client: Rc<dyn AgentClient>,
    /// This is the second side of a comparison.
    beside: bool,
    comparison: Option<Comparison>,
    connection: Option<Connection>,
    agent_info: HashMap<String, AgentInfo>,
    /// Looks as agents last sent them, by connection id.
    sent_looks: HashMap<String, Branding>,
    logos: HashMap<String, Arc<Image>>,
    threads: Vec<ThreadSummary>,
    /// The thread shown; `None` until the first message of a new chat is sent.
    thread_id: Option<String>,
    /// The first version of the chat shown; versions share one row in the list.
    root: Option<String>,
    model: Entity<ThreadModel>,
    chat: Entity<ChatView>,
    panel: Entity<SidePanel>,
    connect_form: Option<(Entity<ConnectForm>, Subscription)>,
    look_form: Option<(Entity<LookForm>, Subscription)>,
    appearance: Option<AppearancePanel>,
    /// Whether the desktop is light or dark.
    system_mode: ThemeMode,
    active: Option<ActiveRun>,
    /// The chat shown is being played back, not run.
    replay: Option<Replay>,
    /// Answers to the current pending interrupts, sent once all are answered.
    answers: HashMap<String, bool>,
    notice: Option<(SharedString, bool)>,
    /// The notice is "can't reach the agent" from the info check; cleared when it answers.
    notice_is_reachability: bool,
    _subscriptions: Vec<Subscription>,
}

/// What a [`Workspace`] is built from. Tests bring their own.
pub struct Parts {
    pub settings: Settings,
    pub store: Option<Store>,
    pub store_error: Option<String>,
    pub client: Rc<dyn AgentClient>,
    pub tokens: Rc<dyn TokenStore>,
    pub persist_settings: bool,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        let (store, store_error) = match open_store() {
            Ok(store) => (Some(store), None),
            Err(err) => (None, Some(format!("History is off: {err}"))),
        };
        let client = match Transport::new() {
            Ok(t) => Rc::new(t),
            Err(err) => panic!("cannot start the transport runtime: {err}"),
        };
        let parts =
            Parts { settings, store, store_error, client, tokens: Rc::new(Keychain), persist_settings: true };
        Self::with_parts(parts, window, cx)
    }

    /// Build a workspace from explicit parts (tests use an in-memory store).
    pub fn with_parts(mut parts: Parts, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = parts.store.take().map(|store| Rc::new(RefCell::new(store)));
        Self::build(parts, store, false, window, cx)
    }

    /// `store` takes the place of the one in `parts`: the sides of a comparison share it.
    fn build(
        parts: Parts,
        store: Option<Rc<RefCell<Store>>>,
        beside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let Parts { settings, store: _, store_error, client, tokens, persist_settings } = parts;
        let model = cx.new(|_| ThreadModel::new(Thread::new(new_id("thread"))));
        let chat = cx.new(|cx| ChatView::new(model.clone(), ToolRenderers::with_defaults(), window, cx));
        let panel = cx.new(|cx| {
            let mut panel = SidePanel::new(model.clone(), cx);
            panel.set_recordable(true, cx);
            panel
        });
        let subscriptions = vec![
            cx.subscribe_in(&chat, window, |this, _, event: &ChatEvent, window, cx| {
                this.on_chat_event(event.clone(), window, cx)
            }),
            cx.subscribe(&panel, |this, _, event: &PanelEvent, cx| match event {
                PanelEvent::Export => this.export_chat(cx),
                PanelEvent::Replay => this.start_replay(cx),
            }),
            // GPUI may exit without dropping views: stop launched agents explicitly.
            cx.on_app_quit(|this, _| {
                this.client.shutdown();
                this.save_settings(); // the window size and state, tracked below
                async {}
            }),
            // Track size and maximized state in memory; written once, on quit.
            cx.observe_window_bounds(window, |this, window, _| {
                this.settings.window = Some(SavedWindow::from_bounds(window.window_bounds()));
            }),
        ];
        let connection = settings
            .last_connection
            .as_deref()
            .and_then(|id| settings.connection(id))
            .or(settings.connections.first())
            .cloned();
        let mut workspace = Workspace {
            settings,
            tokens,
            waiting_for_token: None,
            persist_settings,
            store,
            client,
            beside,
            comparison: None,
            connection: None,
            agent_info: HashMap::new(),
            sent_looks: HashMap::new(),
            logos: HashMap::new(),
            threads: Vec::new(),
            thread_id: None,
            root: None,
            model,
            chat,
            panel,
            connect_form: None,
            look_form: None,
            appearance: None,
            system_mode: window.appearance().into(),
            active: None,
            replay: None,
            answers: HashMap::new(),
            notice: store_error.map(|e| (e.into(), true)),
            notice_is_reachability: false,
            _subscriptions: subscriptions,
        };
        if !beside {
            // A theme file changed, or the desktop switched between light and dark.
            workspace._subscriptions.push(cx.observe_global::<Themes>(Self::show_appearance));
            workspace._subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| {
                this.system_mode = window.appearance().into();
                this.show_appearance(cx);
            }));
            workspace.migrate_tokens(cx);
        }
        workspace.load_logos();
        workspace.select_connection(connection, cx);
        workspace
    }

    pub fn chat(&self) -> &Entity<ChatView> {
        &self.chat
    }

    #[cfg_attr(not(test), allow(dead_code))] // read by tests
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_ref().map(|(text, _)| text.as_ref())
    }

    #[cfg_attr(not(test), allow(dead_code))] // read by tests
    pub fn model(&self) -> &Entity<ThreadModel> {
        &self.model
    }

    #[cfg_attr(not(test), allow(dead_code))] // read by tests
    pub fn current_thread_id(&self) -> Option<&str> {
        self.thread_id.as_deref()
    }

    #[cfg_attr(not(test), allow(dead_code))] // read by tests
    pub fn threads(&self) -> &[ThreadSummary] {
        &self.threads
    }

    #[cfg_attr(not(test), allow(dead_code))] // read by tests
    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

    fn refresh_threads(&mut self) {
        let connection = self.connection.as_ref().map(|c| c.id.clone());
        let threads = connection.and_then(|id| self.with_store(|store| store.list_threads(Some(&id))));
        self.threads = threads.and_then(Result::ok).unwrap_or_default();
        self.root = self.thread_id.as_deref().and_then(|id| self.root_of(id));
    }

    fn root_of(&self, thread_id: &str) -> Option<String> {
        self.with_store(|store| store.root(thread_id))?.ok()
    }

    /// Use the history; `None` if it is off.
    fn with_store<R>(&self, f: impl FnOnce(&mut Store) -> R) -> Option<R> {
        self.store.as_ref().map(|store| f(&mut store.borrow_mut()))
    }

    /// The title of the chat shown, once it has one.
    fn chat_title(&self) -> Option<String> {
        let root = self.root.as_ref()?;
        self.threads.iter().find(|t| &t.root == root)?.title.clone()
    }

    fn update_header(&mut self, cx: &mut Context<Self>) {
        let mut title = self.chat_title().unwrap_or_else(|| "New chat".into());
        let compared = self.is_compared();
        let subtitle = match &self.connection {
            // Side by side, what matters is who answered and at what cost.
            Some(c) if compared => {
                title = c.name.clone();
                let framework = self.agent_info.get(&c.id).map(|info| info.framework.clone());
                let idle = self.active.is_none();
                let result =
                    idle.then(|| sewana_ui::last_answer_label(&self.model.read(cx).thread)).flatten();
                let parts = [framework.filter(|f| !f.is_empty()), result];
                parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
            }
            Some(c) => match self.agent_info.get(&c.id) {
                Some(info) if !info.framework.is_empty() => {
                    format!("{} · {} · {}", c.name, info.framework, c.describe())
                }
                _ => format!("{} · {}", c.name, c.describe()),
            },
            None => "No agent selected".into(),
        };
        let connected = self.connection.is_some();
        let history = self.store.is_some();
        let beside = self.beside;
        let id = self.connection.as_ref().map(|c| c.id.as_str()).unwrap_or_default();
        let logo = self.logos.get(id).cloned();
        let welcome = self.settings.look(id).welcome;
        let demo = !beside && self.connection.as_ref().is_some_and(|c| c.kind == ConnectionKind::Demo);
        self.chat.update(cx, |chat, cx| {
            if demo {
                // Side by side, the message also goes to a real agent.
                let text = if compared { sewana_ui::DEFAULT_WELCOME } else { crate::demo::WELCOME };
                chat.set_welcome(
                    welcome.as_deref().unwrap_or(text).to_string(),
                    crate::demo::SUGGESTIONS,
                    cx,
                );
            } else {
                let text = welcome.unwrap_or_else(|| sewana_ui::DEFAULT_WELCOME.into());
                chat.set_welcome(text, [""; 0], cx);
            }
            chat.set_logo(logo, cx);
            chat.set_header(title, subtitle, cx);
            chat.set_connected(connected, cx);
            // An edit on one side would leave the two answering different questions.
            chat.set_rewindable(history && !compared, cx);
            chat.set_closable(compared, cx);
            chat.set_composer_visible(!beside, cx);
            chat.set_attachable(true, cx);
        });
    }

    pub fn select_connection(&mut self, connection: Option<Connection>, cx: &mut Context<Self>) {
        self.end_comparison(cx);
        if let Some(c) = &connection
            && self.settings.last_connection.as_deref() != Some(&c.id)
        {
            self.settings.last_connection = Some(c.id.clone());
            self.save_settings();
        }
        self.connection = connection;
        self.show_appearance(cx); // the agent may bring its own accent colour
        self.refresh_threads();
        self.new_chat(cx);
        self.load_token(cx);
    }

    fn fetch_info(&mut self, cx: &mut Context<Self>) {
        let Some(connection) = self.connection.clone() else { return };
        // Only HTTP agents are asked up front; a launched agent says who it is on first run.
        if !matches!(connection.kind, crate::connections::ConnectionKind::Http { .. }) {
            return;
        }
        let Some(rx) = connection.endpoint().and_then(|endpoint| self.client.info(&endpoint)) else { return };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok(reply) = rx.recv().await else { return };
            let _ = this.update(cx, |ws, cx| {
                let current = ws.connection.as_ref().is_some_and(|c| c.id == connection.id);
                match reply {
                    Ok(info) => {
                        if let Some(info) = info {
                            ws.remember_look(&connection.id, &info.branding, cx);
                            ws.agent_info.insert(connection.id.clone(), info);
                        }
                        if current && ws.notice_is_reachability {
                            ws.notice = None;
                            ws.notice_is_reachability = false;
                        }
                    }
                    // Say so now, not only after the first message fails.
                    Err(error) if current => {
                        ws.notice = Some((
                            format!(
                                "Can't reach {}: {}. Start the agent, then send.",
                                connection.name, error
                            )
                            .into(),
                            true,
                        ));
                        ws.notice_is_reachability = true;
                    }
                    Err(_) => {}
                }
                ws.update_header(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn new_chat(&mut self, cx: &mut Context<Self>) {
        self.replay = None;
        self.thread_id = None;
        self.root = None;
        self.answers.clear();
        let thread = Thread::new(new_id("thread"));
        self.model.update(cx, |model, cx| model.replace(thread, cx));
        self.update_versions(cx);
        self.update_header(cx);
        if let Some(comparison) = &self.comparison {
            comparison.other.clone().update(cx, |other, cx| other.new_chat(cx));
        }
        self.sync_comparison(cx);
        cx.notify();
    }

    pub fn open_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(log) = self.with_store(|store| store.log(id)) else { return };
        match log {
            Ok(log) => {
                self.end_comparison(cx);
                self.replay = None;
                self.thread_id = Some(id.to_string());
                self.answers.clear();
                self.model.update(cx, |model, cx| model.load(id, log, cx));
                self.refresh_threads();
                self.update_versions(cx);
                self.update_header(cx);
            }
            Err(err) => self.notify_error(format!("Could not open that chat: {err}"), cx),
        }
        cx.notify();
    }

    fn delete_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        let root = self.root_of(id);
        if self.active.as_ref().is_some_and(|run| run.root == root) {
            self.notify_error("Stop the run before deleting this chat.", cx);
            return;
        }
        if let Some(Err(err)) = self.with_store(|store| store.delete_thread(id)) {
            self.notify_error(format!("Could not delete: {err}"), cx);
        }
        let shown = self.root.is_some() && self.root == root;
        self.refresh_threads();
        if shown {
            self.new_chat(cx);
        }
        cx.notify();
    }

    fn notify_error(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.notice = Some((message.into(), true));
        cx.notify();
    }

    fn save_settings(&self) {
        if !self.persist_settings {
            return;
        }
        if let Err(err) = self.settings.save() {
            tracing::warn!("could not save settings: {err}");
        }
    }

    fn on_chat_event(&mut self, event: ChatEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // Buttons in a chat that is being replayed belong to the past: they only end the replay.
        if self.stop_replay(cx) && !matches!(event, ChatEvent::Send(_)) {
            return;
        }
        match event {
            ChatEvent::Send(input) => self.send_to_both(input, cx),
            ChatEvent::Cancel => {
                self.cancel(cx);
                if let Some(comparison) = &self.comparison {
                    comparison.other.clone().update(cx, |other, cx| other.cancel(cx));
                }
            }
            ChatEvent::Close => self.keep_other_side(cx),
            ChatEvent::Answer { interrupt_id, approved } => {
                self.answers.insert(interrupt_id, approved);
                self.maybe_resume(cx);
            }
            ChatEvent::Edit { message_id, text } => self.send_again(&message_id, Some(text), cx),
            ChatEvent::Retry { message_id } => self.send_again(&message_id, None, cx),
            ChatEvent::Branch { message_id } => self.branch(&message_id, cx),
            ChatEvent::ShowVersion { message_id, version } => {
                let Some(nth) = self.user_message_number(&message_id, cx) else { return };
                let target = self.versions().into_iter().find(|v| v.user_message == nth);
                if let Some(id) = target.and_then(|v| v.threads.get(version).cloned()) {
                    self.open_thread(&id, cx);
                }
            }
        }
    }

    fn versions(&self) -> Vec<Variants> {
        let variants = self.thread_id.as_ref().and_then(|id| self.with_store(|store| store.variants(id)));
        variants.and_then(Result::ok).unwrap_or_default()
    }

    fn update_versions(&mut self, cx: &mut Context<Self>) {
        let versions =
            self.versions().iter().map(|v| (v.user_message, (v.selected, v.threads.len()))).collect();
        self.chat.update(cx, |chat, cx| chat.set_versions(versions, cx));
    }

    /// Which of the user's messages this is (0 is the first).
    fn user_message_number(&self, id: &str, cx: &App) -> Option<usize> {
        let thread = &self.model.read(cx).thread;
        thread.main_messages().filter(|m| m.role == sewana_store::Role::User).position(|m| m.id == id)
    }

    /// Copy the chat, for a new version or a branch, and open the copy. The new thread id gives
    /// the agent a clean slate: whatever it remembers for the old one stays with the old one.
    fn copy_chat(
        &mut self,
        copy: impl FnOnce(&mut Store, &str, &str) -> Result<(), PersistError>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.active.is_some() {
            self.notify_error("Wait for the current run to finish, or stop it.", cx);
            return false;
        }
        let id = new_id("thread");
        let copied = self.thread_id.as_ref().and_then(|from| self.with_store(|store| copy(store, from, &id)));
        let Some(copied) = copied else {
            self.notify_error("This needs the chat history, which is off.", cx);
            return false;
        };
        if let Err(err) = copied {
            self.notify_error(format!("Could not copy the chat: {err}"), cx);
            return false;
        }
        self.open_thread(&id, cx);
        true
    }

    /// Go back to a user message and send it again, or `text` with its files, as a new version.
    fn send_again(&mut self, message_id: &str, text: Option<String>, cx: &mut Context<Self>) {
        let Some(nth) = self.user_message_number(message_id, cx) else { return };
        let Some(original) = self.model.read(cx).thread.message(message_id) else { return };
        let input = UserInput {
            text: text.unwrap_or_else(|| original.content.clone()),
            attachments: original.attachments.clone(),
        };
        if self.waiting_for_token.is_some() {
            return self.notify_error("Waiting for the system keychain to unlock the token…", cx);
        }
        if self.copy_chat(|store, from, id| store.add_variant(from, id, nth, now_ms()), cx) {
            self.send(input, cx);
        }
    }

    /// Continue in a new chat from the answer to a user message.
    fn branch(&mut self, message_id: &str, cx: &mut Context<Self>) {
        let Some(nth) = self.user_message_number(message_id, cx) else { return };
        let title = self.chat_title().unwrap_or_else(|| "Untitled".into());
        self.copy_chat(
            |store, from, id| {
                store.copy_thread(from, id, Some(nth + 1), now_ms())?;
                store.rename_thread(id, &format!("{title} (branch)"))
            },
            cx,
        );
    }

    /// Persist the thread on its first message; returns its id.
    fn ensure_thread(&mut self, cx: &mut Context<Self>) -> String {
        if let Some(id) = &self.thread_id {
            return id.clone();
        }
        let id = self.model.read(cx).thread.id.clone();
        let connection = self.connection.as_ref().map(|c| c.id.clone()).unwrap_or_default();
        if let Some(Err(err)) = self.with_store(|store| store.create_thread(&id, None, &connection, now_ms()))
        {
            self.notify_error(format!("This chat will not be saved: {err}"), cx);
        }
        self.thread_id = Some(id.clone());
        id
    }

    fn persist(&mut self, thread_id: &str, entries: &[(LogEntry, Option<u64>)], cx: &mut Context<Self>) {
        if let Some(Err(err)) = self.with_store(|store| store.append(thread_id, entries)) {
            self.notice = Some((format!("Saving failed: {err}").into(), true));
            cx.notify();
        }
    }

    pub fn send(&mut self, input: UserInput, cx: &mut Context<Self>) {
        let Some(connection) = self.connection.clone() else {
            return self.notify_error("Add or pick an agent first.", cx);
        };
        self.stop_replay(cx);
        if self.active.is_some() {
            return self.notify_error("Wait for the current run to finish, or stop it.", cx);
        }
        if let Some((_, message)) = &mut self.waiting_for_token {
            *message = Some(input);
            self.notice = Some(("Waiting for the system keychain to unlock the token…".into(), false));
            return cx.notify();
        }
        if !self.agent_info.contains_key(&connection.id) {
            self.fetch_info(cx); // the agent may have started since we last asked
        }
        let thread_id = self.ensure_thread(cx);
        let message_id = new_id("user");
        let at = Some(now_ms());
        let entry = (LogEntry::user(message_id.clone(), input.clone()), at);
        self.persist(&thread_id, &[entry], cx);
        self.model.update(cx, |model, cx| model.add_user_message(message_id, input, at, cx));
        // Name the chat after its first message.
        let first =
            self.model.read(cx).thread.main_messages().filter(|m| m.role == sewana_store::Role::User).count()
                == 1;
        if first && let Some(title) = self.model.read(cx).thread.derived_title() {
            self.with_store(|store| store.rename_thread(&thread_id, &title));
        }
        self.refresh_threads();
        self.update_header(cx);
        let input = self.model.read(cx).thread.next_input(new_id("run"), Vec::new(), Vec::new());
        self.start_run(&connection, thread_id, input, cx);
    }

    fn maybe_resume(&mut self, cx: &mut Context<Self>) {
        let pending: Vec<String> =
            self.model.read(cx).thread.pending_interrupts().iter().map(|i| i.id.clone()).collect();
        if pending.is_empty() || !pending.iter().all(|id| self.answers.contains_key(id)) {
            return;
        }
        let Some(connection) = self.connection.clone() else { return };
        if self.active.is_some() || self.waiting_for_token.is_some() {
            return; // once the token is here, this runs again
        }
        let entries: Vec<ResumeEntry> = pending
            .iter()
            .map(|id| ResumeEntry::resolved(id.clone(), approval_payload(self.answers[id])))
            .collect();
        self.answers.clear();
        let thread_id = self.ensure_thread(cx);
        let input = self.model.read(cx).thread.resume_input(new_id("run"), entries);
        self.start_run(&connection, thread_id, input, cx);
    }

    fn start_run(
        &mut self,
        connection: &Connection,
        thread_id: String,
        input: sewana_core::RunAgentInput,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.notice_is_reachability = false;
        let handle = Rc::new(match connection.endpoint() {
            Some(endpoint) => self.client.run(&endpoint, input),
            None => crate::demo::run(input, cx),
        });
        let updates = handle.updates.clone();
        let run_id = handle.run_id.clone();
        let task_thread = thread_id.clone();
        let media = self.model.read(cx).thread.media();
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                let Ok(first) = updates.recv().await else { break };
                let mut batch = vec![first];
                while batch.len() < 512 {
                    match updates.try_recv() {
                        Ok(update) => batch.push(update),
                        Err(_) => break,
                    }
                }
                let finished = batch.iter().any(|u| matches!(u, RunUpdate::Done | RunUpdate::Failed(_)));
                let alive =
                    this.update(cx, |ws, cx| ws.on_updates(&task_thread, &run_id, &media, batch, cx)).is_ok();
                if finished || !alive {
                    break;
                }
                // Let a frame through between bursts so streaming stays smooth.
                cx.background_executor().timer(Duration::from_millis(4)).await;
            }
            let _ = this.update(cx, |ws, cx| {
                ws.active = None;
                ws.refresh_threads();
                if ws.is_compared() {
                    ws.update_header(cx);
                }
                ws.sync_comparison(cx);
                cx.notify();
            });
        });
        let root = self.root_of(&thread_id);
        self.active = Some(ActiveRun { root, agent: connection.id.clone(), handle, _task: task });
        if self.is_compared() {
            self.update_header(cx); // without the last answer's numbers
        }
        cx.notify();
    }

    /// `media` holds the files of the chat, which agents send back with it.
    fn on_updates(
        &mut self,
        thread_id: &str,
        run_id: &str,
        media: &Media,
        batch: Vec<RunUpdate>,
        cx: &mut Context<Self>,
    ) {
        let mut events: Vec<(Event, Option<u64>)> = Vec::new();
        let agent = self.active.as_ref().map(|run| run.agent.clone());
        for update in batch {
            match update {
                RunUpdate::Ready(info) => {
                    if let Some(id) = &agent {
                        self.remember_look(id, &info.branding, cx);
                        self.agent_info.insert(id.clone(), *info);
                        self.update_header(cx);
                    }
                }
                RunUpdate::Event(mut event) => {
                    media.shrink(&mut event);
                    events.push((event, Some(now_ms())))
                }
                RunUpdate::Warning(warning) => {
                    self.notice = Some((format!("{warning}").into(), false));
                }
                RunUpdate::Failed(error) => {
                    // Close the run in the thread so it does not look like it is still going.
                    let (message, code) = match &error {
                        TransportError::Cancelled => ("run cancelled".to_string(), "cancelled"),
                        other => (other.to_string(), "transport_error"),
                    };
                    if !matches!(error, TransportError::Cancelled) {
                        self.notice = Some((capitalize(&error.to_string()).into(), true));
                        self.notice_is_reachability = false;
                    }
                    let open =
                        self.thread_is_running(thread_id, cx) || !events.iter().any(|(e, _)| e.is_terminal());
                    if open {
                        let synthetic =
                            json!({"type": "RUN_ERROR", "message": message, "code": code, "runId": run_id})
                                .to_string();
                        if let Ok(event) = Event::from_json(&synthetic) {
                            events.push((event, Some(now_ms())));
                        }
                    }
                }
                RunUpdate::Done => {}
            }
        }
        if events.is_empty() {
            cx.notify();
            return;
        }
        let entries: Vec<(LogEntry, Option<u64>)> =
            events.iter().map(|(event, at)| (LogEntry::Event { event: event.clone() }, *at)).collect();
        self.persist(thread_id, &entries, cx);
        if self.thread_id.as_deref() == Some(thread_id) {
            self.model.update(cx, |model, cx| model.apply_batch(&events, cx));
        }
        cx.notify();
    }

    fn thread_is_running(&self, thread_id: &str, cx: &App) -> bool {
        self.thread_id.as_deref() == Some(thread_id) && self.model.read(cx).thread.is_running()
    }

    fn open_connect_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| ConnectForm::new(window, cx));
        let sub = cx.subscribe(&form, |this, _, event: &ConnectFormEvent, cx| match event {
            ConnectFormEvent::Save(connection) => {
                let connection = connection.clone();
                this.replace_connection(connection.clone(), cx);
                this.connect_form = None;
                this.select_connection(Some(connection), cx);
            }
            ConnectFormEvent::Demo => {
                this.connect_form = None;
                this.add_connection(Connection::demo(), cx);
            }
            ConnectFormEvent::Cancel => {
                this.connect_form = None;
                cx.notify();
            }
        });
        self.connect_form = Some((form, sub));
        cx.notify();
    }

    /// Save `connection` (replacing one with the same id) and switch to it.
    pub fn add_connection(&mut self, connection: Connection, cx: &mut Context<Self>) {
        match self.settings.connections.iter_mut().find(|c| c.id == connection.id) {
            Some(existing) => *existing = connection.clone(),
            None => self.settings.connections.push(connection.clone()),
        }
        self.save_settings();
        self.select_connection(Some(connection), cx);
    }

    /// Select the HTTP agent at `url`, saving it if it is new.
    pub fn connect_url(&mut self, url: &str, cx: &mut Context<Self>) {
        let connection = match self.settings.connections.iter().find(|c| c.id == url) {
            Some(existing) => existing.clone(),
            None => {
                let connection = Connection::http(url, url);
                self.settings.connections.push(connection.clone());
                self.save_settings();
                connection
            }
        };
        self.select_connection(Some(connection), cx);
    }

    fn remove_connection(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.settings.connection(id).is_some_and(Connection::in_keychain) {
            self.forget_token(id, cx);
        }
        self.settings.connections.retain(|c| c.id != id);
        self.settings.agent_looks.remove(id);
        self.settings.own_looks.remove(id);
        self.sent_looks.remove(id);
        if self.settings.last_connection.as_deref() == Some(id) {
            self.settings.last_connection = None;
        }
        self.save_settings();
        if self.connection.as_ref().is_some_and(|c| c.id == id) {
            let next = self.settings.connections.first().cloned();
            self.select_connection(next, cx);
        } else if self.compared_with(cx).is_some_and(|c| c.id == id) {
            self.end_comparison(cx);
        }
        cx.notify();
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let selected = self.connection.as_ref().map(|c| c.id.clone());
        let other = self.compared_with(cx).map(|c| c.id);
        let current = self.root.clone();
        let item = |id: SharedString, selected: bool| {
            h_flex()
                .id(id)
                .group("item")
                .gap_2()
                .px_2()
                .py_1()
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .when(selected, |el| el.bg(theme.sidebar_accent).text_color(theme.sidebar_accent_foreground))
                .hover(|s| s.bg(theme.sidebar_accent.opacity(0.6)))
        };
        let connections = self.settings.connections.clone();
        v_flex()
            .w(px(264.))
            .h_full()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                h_flex()
                    .h(px(44.))
                    .px_3()
                    .justify_between()
                    .child(div().text_sm().font_semibold().child("Sewana"))
                    .child(
                        Button::new("new-chat")
                            .xsmall()
                            .ghost()
                            .icon(IconName::Plus)
                            .label("New chat")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.new_chat(cx);
                                ChatView::focus_composer(&this.chat, window, cx);
                            })),
                    ),
            )
            .child(
                v_flex()
                    .px_2()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .px_2()
                            .pt_2()
                            .pb_1()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("AGENTS")
                            .child(
                                Button::new("add-agent")
                                    .xsmall()
                                    .ghost()
                                    .icon(IconName::Plus)
                                    .tooltip("Add an agent")
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.open_connect_form(window, cx)
                                    })),
                            ),
                    )
                    .children(connections.into_iter().map(|c| {
                        let is_current = selected.as_deref() == Some(c.id.as_str());
                        let is_selected = is_current || other.as_deref() == Some(c.id.as_str());
                        let pick = c.clone();
                        let compare = c.clone();
                        let remove_id = c.id.clone();
                        let look_id = c.id.clone();
                        let icon = match c.kind {
                            crate::connections::ConnectionKind::Http { .. } => IconName::Globe,
                            crate::connections::ConnectionKind::Launch { .. } => IconName::SquareTerminal,
                            crate::connections::ConnectionKind::Demo => IconName::Play,
                        };
                        item(SharedString::from(format!("agent-{}", c.id)), is_selected)
                            .child(match self.logos.get(&c.id) {
                                Some(logo) => img(logo.clone())
                                    .size_4()
                                    .flex_none()
                                    .object_fit(ObjectFit::Contain)
                                    .into_any_element(),
                                None => icon.into_any_element(),
                            })
                            .child(div().flex_1().truncate().child(SharedString::from(c.name.clone())))
                            .when(!is_selected && selected.is_some(), |el| {
                                el.child(
                                    div().invisible().group_hover("item", |s| s.visible()).child(
                                        Button::new(SharedString::from(format!("compare-agent-{}", c.id)))
                                            .xsmall()
                                            .ghost()
                                            .icon(MoreIcons::Columns2)
                                            .tooltip("Compare with the current agent")
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, window, cx| {
                                                    cx.stop_propagation();
                                                    this.compare_with(&compare, window, cx);
                                                    ChatView::focus_composer(&this.chat, window, cx);
                                                },
                                            )),
                                    ),
                                )
                            })
                            .child(
                                div().invisible().group_hover("item", |s| s.visible()).child(
                                    Button::new(SharedString::from(format!("look-agent-{}", c.id)))
                                        .xsmall()
                                        .ghost()
                                        .icon(MoreIcons::Palette)
                                        .tooltip("Logo, colour and welcome text")
                                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                            cx.stop_propagation();
                                            this.open_look_form(&look_id, window, cx)
                                        })),
                                ),
                            )
                            .child(
                                div().invisible().group_hover("item", |s| s.visible()).child(
                                    Button::new(SharedString::from(format!("remove-agent-{}", c.id)))
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::Close)
                                        .tooltip("Remove")
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.remove_connection(&remove_id, cx)
                                        })),
                                ),
                            )
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.select_connection(Some(pick.clone()), cx);
                            }))
                    })),
            )
            .child(
                h_flex()
                    .px_4()
                    .pt_4()
                    .pb_1()
                    .justify_between()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("CHATS")
                    .child(
                        Button::new("open-recording")
                            .xsmall()
                            .ghost()
                            .icon(IconName::FolderOpen)
                            .tooltip("Open an exported chat")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.import_chat(cx))),
                    ),
            )
            .child(
                div().id("thread-list").flex_1().min_h_0().px_2().overflow_y_scrollbar().child(
                    v_flex()
                        .gap_0p5()
                        .when(self.threads.is_empty(), |el| {
                            el.child(
                                div()
                                    .px_2()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("No chats yet."),
                            )
                        })
                        .children(self.threads.clone().into_iter().map(|t| {
                            let open_id = t.id.clone();
                            let delete_id = t.id.clone();
                            let running =
                                self.active.as_ref().is_some_and(|r| r.root.as_ref() == Some(&t.root));
                            item(
                                SharedString::from(format!("thread-{}", t.id)),
                                current.as_ref() == Some(&t.root),
                            )
                            .child(div().flex_1().truncate().child(SharedString::from(
                                t.title.clone().unwrap_or_else(|| "Untitled".into()),
                            )))
                            .when(running, |el| {
                                el.child(gpui_kit::component::spinner::Spinner::new().xsmall())
                            })
                            .child(
                                div().invisible().group_hover("item", |s| s.visible()).child(
                                    Button::new(SharedString::from(format!("delete-{}", t.id)))
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::Delete)
                                        .tooltip("Delete chat")
                                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.delete_thread(&delete_id, cx)
                                        })),
                                ),
                            )
                            .on_click(
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.open_thread(&open_id, cx)
                                }),
                            )
                        })),
                ),
            )
            .child(
                h_flex()
                    .p_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(theme.sidebar_border)
                    .child(
                        Button::new("theme")
                            .xsmall()
                            .ghost()
                            .icon(if cx.theme().mode.is_dark() { IconName::Sun } else { IconName::Moon })
                            .tooltip("Toggle light/dark")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.settings.theme = if cx.theme().mode.is_dark() {
                                    ThemeChoice::Light
                                } else {
                                    ThemeChoice::Dark
                                };
                                this.change_appearance(cx);
                            })),
                    )
                    .child(
                        Button::new("appearance-open")
                            .xsmall()
                            .ghost()
                            .icon(MoreIcons::Palette)
                            .tooltip("Themes, accent colour and text size")
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.toggle_appearance(window, cx)
                            })),
                    ),
            )
    }
}

type App = gpui_kit::App;

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let show_panel =
            self.settings.show_side_panels && self.comparison.is_none() && !self.panel.read(cx).is_empty(cx);
        let notice = self.notice.clone().map(|(text, is_error)| {
            h_flex()
                .gap_2()
                .px_4()
                .py_2()
                .text_sm()
                .bg(if is_error { theme.danger.opacity(0.12) } else { theme.warning.opacity(0.12) })
                .child(IconName::TriangleAlert)
                .child(div().flex_1().child(text))
                .child(Button::new("dismiss-notice").xsmall().ghost().icon(IconName::Close).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }),
                ))
        });
        if self.beside {
            return v_flex()
                .size_full()
                .border_l_1()
                .border_color(theme.border)
                .children(notice)
                .child(div().flex_1().min_h_0().child(self.chat.clone()))
                .into_any_element();
        }
        let form = self.connect_form.as_ref().map(|(form, _)| form.clone().into_any_element());
        let form = form.or(self.look_form.as_ref().map(|(form, _)| form.clone().into_any_element()));
        let overlay = form.map(|form| {
            div()
                .id("connect-overlay")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.overlay)
                .child(form)
        });
        let appearance = self.render_appearance(window, cx);
        let title_bar = draws_title_bar(window).then(|| {
            TitleBar::new()
                .child(div().text_sm().text_color(theme.muted_foreground).child(self.window_title(cx)))
        });
        let body = h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(self.render_sidebar(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(notice)
                    .child(div().flex_1().min_h_0().child(self.chat.clone())),
            )
            .when(show_panel, |el| {
                el.child(div().w(px(360.)).h_full().flex_shrink_0().child(self.panel.clone()))
            });
        v_flex()
            .id("workspace")
            .key_context("Workspace")
            .on_action(cx.listener(|_, _: &ToggleFullscreen, window, _| window.toggle_fullscreen()))
            .size_full()
            .relative()
            .bg(theme.background)
            .text_color(theme.foreground)
            .children(title_bar)
            .child(body)
            .children(appearance)
            .children(overlay)
            .into_any_element()
    }
}

impl Workspace {
    /// "Sewana", or "<chat title> · Sewana" once the chat has one.
    fn window_title(&self, _cx: &App) -> SharedString {
        match self.chat_title() {
            Some(title) => format!("{title} · Sewana").into(),
            None => "Sewana".into(),
        }
    }
}

/// Draw our own title bar (minimize, maximize, close, drag to move, double click to
/// maximize) unless the desktop draws one: on Linux that is server-side decorations
/// (e.g. KDE); GNOME leaves it to the app. macOS and Windows always use ours, merged
/// with the system controls.
fn draws_title_bar(window: &Window) -> bool {
    !cfg!(target_os = "linux") || matches!(window.window_decorations(), Decorations::Client { .. })
}

fn open_store() -> Result<Store, String> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Store::open(dir.join("threads.sqlite3")).map_err(|e| e.to_string())
}

fn new_id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4())
}

/// `sewana open` options.
#[derive(Debug, Default, Clone, clap::Args)]
#[command(group = clap::ArgGroup::new("agent").args(["connect", "launch", "demo"]))]
pub struct OpenArgs {
    /// Connect to the agent at this URL (added to your agents if new).
    #[arg(long)]
    pub connect: Option<String>,
    /// Have the app start this agent, e.g. `examples/langgraph_chat/agent.py:graph`, so no
    /// separate `sewana serve` is needed. It stops when the app quits.
    #[arg(long, value_name = "FILE.py:NAME|MODULE:NAME")]
    pub launch: Option<String>,
    /// Open on the built-in demo agent: scripted, no server or API key needed.
    #[arg(long)]
    pub demo: bool,
    /// The agent's uv project (default: the nearest folder above the file with a pyproject.toml).
    #[arg(long, requires = "launch")]
    pub project: Option<std::path::PathBuf>,
    /// Send this message as soon as the window opens (handy for demos and scripted checks).
    #[arg(long, requires = "agent")]
    pub send: Option<String>,
}

pub fn run(args: OpenArgs) -> anyhow::Result<()> {
    // Resolve --launch before any window opens, so a typo fails here with a clear message.
    let launch = match &args.launch {
        Some(target) => {
            let cwd = std::env::current_dir()?;
            let (target, project) = crate::connections::resolve_launch(target, args.project.clone(), &cwd)
                .map_err(|e| anyhow::anyhow!("--launch {e}"))?;
            Some(Connection::launch(target, project, None))
        }
        None => None,
    };
    gpui_kit::application().with_assets(sewana_ui::Assets).run(move |cx| {
        gpui_kit::init(cx);
        appearance::init(cx);
        appearance::watch(appearance::folder(), cx);
        cx.bind_keys([
            KeyBinding::new("f11", ToggleFullscreen, None),
            KeyBinding::new("ctrl-cmd-f", ToggleFullscreen, None),
        ]);
        let saved = crate::settings::Settings::load().window;
        let (width, height) = saved.map(|w| w.size()).unwrap_or((1280., 820.));
        let centered = Bounds::centered(None, size(px(width), px(height)), cx);
        let base = TitleBar::window_options();
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("Sewana".into()), ..TitleBar::title_bar_options() }),
            window_bounds: Some(if saved.is_some_and(|w| w.maximized) {
                gpui_kit::WindowBounds::Maximized(centered)
            } else {
                gpui_kit::WindowBounds::Windowed(centered)
            }),
            window_min_size: Some(size(px(SavedWindow::MIN.0), px(SavedWindow::MIN.1))),
            app_id: Some("dev.sewana.Sewana".into()),
            ..base
        };
        let opened = gpui_kit::open_window(options, cx, |window, cx| {
            let workspace = cx.new(|cx| {
                let mut workspace = Workspace::new(window, cx);
                if let Some(url) = &args.connect {
                    workspace.connect_url(url, cx);
                }
                if let Some(connection) = &launch {
                    workspace.add_connection(connection.clone(), cx);
                }
                if args.demo {
                    workspace.add_connection(Connection::demo(), cx);
                }
                if let Some(text) = &args.send {
                    workspace.send(text.clone().into(), cx);
                }
                workspace
            });
            let chat = workspace.read(cx).chat().clone();
            ChatView::focus_composer(&chat, window, cx);
            workspace
        });
        if let Err(err) = opened {
            eprintln!("sewana: could not open a window: {err}");
            cx.quit();
        }
    });
    Ok(())
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests;

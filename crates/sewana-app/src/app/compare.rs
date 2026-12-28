//! Two agents side by side: one message box, two chats.
//!
//! The second side is a [`Workspace`] of its own, so tokens, approvals, errors and history work
//! as they do for a single agent. It draws only its chat, inside the first side's [`ChatView`].

use std::time::Duration;

use super::*;

pub(super) struct Comparison {
    pub(super) other: Entity<Workspace>,
    _subscriptions: [Subscription; 2],
}

impl Workspace {
    /// Start a new chat with the current agent and `connection`, next to each other.
    pub fn compare_with(&mut self, connection: &Connection, window: &mut Window, cx: &mut Context<Self>) {
        if self.connection.as_ref().is_none_or(|c| c.id == connection.id) {
            return;
        }
        if self.is_pending() {
            return self.notify_error("Wait for the current run to finish, or stop it.", cx);
        }
        self.end_comparison(cx);
        let mut settings = self.settings.clone();
        settings.last_connection = Some(connection.id.clone());
        let parts = Parts {
            settings,
            store: None,
            store_error: None,
            client: self.client.clone(),
            tokens: self.tokens.clone(),
            persist_settings: false,
        };
        let store = self.store.clone();
        let other = cx.new(|cx| Workspace::build(parts, store, true, window, cx));
        let chat = other.read(cx).chat.clone();
        let subscriptions = [
            cx.observe(&other, |this, _, cx| this.sync_comparison(cx)),
            cx.subscribe(&chat, |this, _, event: &ChatEvent, cx| {
                if *event == ChatEvent::Close {
                    this.end_comparison(cx);
                }
            }),
        ];
        self.chat.update(cx, |chat, cx| chat.set_beside(Some(other.clone().into()), cx));
        self.comparison = Some(Comparison { other, _subscriptions: subscriptions });
        self.new_chat(cx);
    }

    /// The agent on the other side.
    pub(super) fn compared_with(&self, cx: &App) -> Option<Connection> {
        self.comparison.as_ref()?.other.read(cx).connection.clone()
    }

    /// Whether this chat is one of two.
    pub(super) fn is_compared(&self) -> bool {
        self.beside || self.comparison.is_some()
    }

    /// A run is going, or a message waits for the keychain.
    pub(super) fn is_pending(&self) -> bool {
        self.active.is_some() || matches!(self.waiting_for_token, Some((_, Some(_))))
    }

    /// Stop the run, or forget the message that waits.
    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = &self.active {
            run.handle.cancel();
        }
        if let Some((_, message @ Some(_))) = &mut self.waiting_for_token {
            *message = None;
            self.notice = None;
            cx.notify();
        }
    }

    /// The message box belongs to both sides: it waits until both are done.
    pub(super) fn sync_comparison(&mut self, cx: &mut Context<Self>) {
        let Some(comparison) = &self.comparison else { return };
        let busy = self.is_pending() || comparison.other.read(cx).is_pending();
        self.chat.update(cx, |chat, cx| chat.set_busy(busy, cx));
        cx.notify();
    }

    /// Send to both sides.
    pub(super) fn send_to_both(&mut self, input: UserInput, cx: &mut Context<Self>) {
        if let Some(comparison) = &self.comparison {
            let other = comparison.other.clone();
            if self.is_pending() || other.read(cx).is_pending() {
                return self.notify_error("Wait for both agents to finish, or stop them.", cx);
            }
            other.update(cx, |other, cx| other.send(input.clone(), cx));
        }
        self.send(input, cx);
        self.sync_comparison(cx);
    }

    /// Keep only this side.
    pub(super) fn end_comparison(&mut self, cx: &mut Context<Self>) {
        let Some(Comparison { other, .. }) = self.comparison.take() else { return };
        self.chat.update(cx, |chat, cx| {
            chat.set_beside(None, cx);
            chat.set_busy(false, cx);
        });
        self.update_header(cx);
        other.update(cx, |other, cx| other.cancel(cx));
        // Its history should say that the run was stopped, so it stays until that is written.
        cx.spawn(async move |_, cx: &mut AsyncApp| {
            for _ in 0..100 {
                if !cx.update(|cx| other.read(cx).is_pending()) {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(50)).await;
            }
        })
        .detach();
        cx.notify();
    }

    /// Keep only the other side.
    pub(super) fn keep_other_side(&mut self, cx: &mut Context<Self>) {
        let Some(comparison) = &self.comparison else { return };
        let other = comparison.other.read(cx);
        if self.is_pending() || other.is_pending() {
            return self.notify_error("Wait for both agents to finish, or stop them.", cx);
        }
        let (connection, thread) = (other.connection.clone(), other.thread_id.clone());
        // Its token may have been typed in just now and be nowhere else yet.
        let connection = connection.map(|c| self.settings.connection(&c.id).cloned().unwrap_or(c));
        self.end_comparison(cx);
        self.select_connection(connection, cx);
        if let Some(thread) = thread {
            self.open_thread(&thread, cx);
        }
    }
}

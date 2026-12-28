//! Bearer tokens live in the system keychain (macOS Keychain, Windows Credential Manager,
//! Secret Service on Linux); `settings.json` only notes that there is one.
//!
//! A token leaves the settings file only once the keychain has given it back. Where there is
//! no keychain it stays in the file, which only the user can read.

use gpui_kit::{App, AsyncApp, Context, Task, WeakEntity};

use super::Workspace;
use crate::connections::{Connection, ConnectionKind};

/// Where tokens are kept, by connection id. Tests use a fake.
pub trait TokenStore {
    fn read(&self, id: &str, cx: &App) -> Task<anyhow::Result<Option<String>>>;
    fn write(&self, id: &str, token: &str, cx: &App) -> Task<anyhow::Result<()>>;
    fn delete(&self, id: &str, cx: &App) -> Task<anyhow::Result<()>>;
}

pub struct Keychain;

impl Keychain {
    /// GPUI apps share a namespace on some systems, so say whose entry this is.
    fn key(id: &str) -> String {
        format!("sewana:{id}")
    }
}

impl TokenStore for Keychain {
    fn read(&self, id: &str, cx: &App) -> Task<anyhow::Result<Option<String>>> {
        let read = cx.read_credentials(&Self::key(id));
        cx.background_executor().spawn(async move {
            match read.await? {
                Some((_, secret)) => Ok(Some(String::from_utf8(secret)?)),
                None => Ok(None),
            }
        })
    }

    fn write(&self, id: &str, token: &str, cx: &App) -> Task<anyhow::Result<()>> {
        cx.write_credentials(&Self::key(id), "sewana", token.as_bytes())
    }

    fn delete(&self, id: &str, cx: &App) -> Task<anyhow::Result<()>> {
        cx.delete_credentials(&Self::key(id))
    }
}

impl Workspace {
    /// Move tokens an earlier version left in the settings file. Quiet when there is no
    /// keychain: nothing changed for the user.
    pub(super) fn migrate_tokens(&mut self, cx: &mut Context<Self>) {
        let plain: Vec<String> = self
            .settings
            .connections
            .iter()
            .filter(|c| c.token().is_some() && !c.in_keychain())
            .map(|c| c.id.clone())
            .collect();
        for id in plain {
            self.move_to_keychain(id, false, cx);
        }
    }

    /// Put a connection the user just entered in place of the one with its id, if any. Its
    /// token goes to the keychain without touching the settings file first.
    pub(super) fn replace_connection(&mut self, connection: Connection, cx: &mut Context<Self>) {
        let id = connection.id.clone();
        let has_token = connection.token().is_some();
        let old = self.settings.connections.iter().position(|c| c.id == id);
        let old = old.map(|at| self.settings.connections.remove(at));
        self.settings.connections.push(connection);
        if has_token {
            self.settings.unsaved_tokens.insert(id.clone());
        }
        self.save_settings();
        if has_token {
            self.move_to_keychain(id, true, cx);
        } else if old.is_some_and(|c| c.in_keychain()) {
            self.forget_token(&id, cx);
        }
    }

    fn move_to_keychain(&mut self, id: String, tell: bool, cx: &mut Context<Self>) {
        let Some(token) = self.settings.connection(&id).and_then(|c| c.token()).map(str::to_string) else {
            return;
        };
        let write = self.tokens.write(&id, &token, cx);
        let store = self.tokens.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let stored = async {
                write.await?;
                let back = cx.update(|cx| store.read(&id, cx)).await?;
                anyhow::ensure!(back.as_deref() == Some(token.as_str()), "it did not keep the token");
                Ok(())
            }
            .await;
            let _ = this.update(cx, |ws, cx| {
                match ws.settings.connection(&id).map(|c| c.token() == Some(token.as_str())) {
                    Some(true) => {}
                    Some(false) => return, // changed meanwhile: that change has its own task
                    None => return ws.forget_token(&id, cx), // removed meanwhile
                }
                ws.settings.unsaved_tokens.remove(&id);
                match stored {
                    Ok(()) => ws.edit_connection(&id, |_, in_keychain| *in_keychain = true),
                    Err(error) => {
                        tracing::warn!("no usable system keychain: {error:#}");
                        if tell {
                            ws.notify_error(
                                "No system keychain is available, so the token is saved unencrypted \
                                 in settings.json.",
                                cx,
                            );
                        }
                    }
                }
                ws.save_settings();
            });
        })
        .detach();
    }

    pub(super) fn forget_token(&self, id: &str, cx: &mut Context<Self>) {
        let delete = self.tokens.delete(id, cx);
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = delete.await {
                    tracing::warn!("could not remove a token from the system keychain: {error:#}");
                }
            })
            .detach();
    }

    /// Fetch the current connection's token if it is still in the keychain, then ask the
    /// agent who it is. Messages sent meanwhile wait (see [`Workspace::send`]).
    pub(super) fn load_token(&mut self, cx: &mut Context<Self>) {
        self.waiting_for_token = None;
        let Some(connection) = self.connection.clone().filter(|c| c.in_keychain() && c.token().is_none())
        else {
            return self.fetch_info(cx);
        };
        let id = connection.id;
        self.waiting_for_token = Some((id.clone(), None));
        let read = self.tokens.read(&id, cx);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let token = read.await;
            let _ = this.update(cx, |ws, cx| {
                // Another agent was picked meanwhile; this one loads again when it is next.
                let Some((_, message)) = ws.waiting_for_token.take_if(|(waiting, _)| *waiting == id) else {
                    return;
                };
                ws.notice = None;
                match token {
                    Ok(Some(token)) => {
                        ws.edit_connection(&id, |slot, _| *slot = Some(token));
                        ws.fetch_info(cx);
                    }
                    Ok(None) => ws.notify_error(
                        format!(
                            "The token for {} is no longer in the system keychain. Add the agent again.",
                            connection.name
                        ),
                        cx,
                    ),
                    Err(error) => ws.notify_error(
                        format!(
                            "Could not read the token for {} from the system keychain: {error:#}",
                            connection.name
                        ),
                        cx,
                    ),
                }
                if let Some(input) = message {
                    ws.send(input, cx);
                }
                ws.maybe_resume(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Change a connection's token and whether the keychain has it, wherever we hold it.
    fn edit_connection(&mut self, id: &str, edit: impl FnOnce(&mut Option<String>, &mut bool)) {
        let Some(saved) = self.settings.connections.iter_mut().find(|c| c.id == id) else { return };
        if let ConnectionKind::Http { token, keychain, .. } = &mut saved.kind {
            edit(token, keychain);
        }
        if let Some(current) = self.connection.as_mut().filter(|c| c.id == id) {
            *current = saved.clone();
        }
    }
}

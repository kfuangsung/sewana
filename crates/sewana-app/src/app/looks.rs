//! How the agents look: what they send, what the user chose instead, and showing it.

use sewana_transport::Branding;

use super::*;
use crate::{
    branding,
    look_form::{LookForm, LookFormEvent},
};

impl Workspace {
    /// An agent said how it wants to look. Kept, so that it looks the same before it answers.
    pub(super) fn remember_look(&mut self, id: &str, sent: &Branding, cx: &mut Context<Self>) {
        if self.sent_looks.get(id) == Some(sent) {
            return; // every run and every check says it again
        }
        self.sent_looks.insert(id.to_string(), sent.clone());
        let (id, raw) = (id.to_string(), sent.clone());
        let look = cx.background_executor().spawn(async move { branding::checked(raw) });
        let sent = sent.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let look = look.await;
            let _ = this.update(cx, |ws, cx| {
                // Removed, or changed its mind, in the meantime.
                if ws.settings.connection(&id).is_none() || ws.sent_looks.get(&id) != Some(&sent) {
                    return;
                }
                if ws.settings.agent_look(&id) != look {
                    ws.settings.agent_looks.insert(id, look);
                    ws.settings.agent_looks.retain(|_, look| !look.is_empty());
                    ws.save_settings();
                    ws.show_looks(cx);
                }
            });
        })
        .detach();
    }

    /// Show the looks as they are in the settings now.
    pub(super) fn show_looks(&mut self, cx: &mut Context<Self>) {
        self.load_logos();
        self.update_header(cx);
        self.show_appearance(cx);
    }

    pub(super) fn load_logos(&mut self) {
        let logo = |c: &Connection| {
            Some((c.id.clone(), branding::picture(self.settings.look(&c.id).logo.as_deref()?)?))
        };
        self.logos = self.settings.connections.iter().filter_map(logo).collect();
    }

    pub(super) fn open_look_form(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(connection) = self.settings.connection(id) else { return };
        let name = connection.name.clone().into();
        let own = self.settings.own_looks.get(id).cloned().unwrap_or_default();
        let sent = self.settings.agent_look(id);
        let form = cx.new(|cx| LookForm::new(name, own, &sent, window, cx));
        let id = id.to_string();
        let subscription = cx.subscribe(&form, move |this, _, event: &LookFormEvent, cx| {
            this.look_form = None;
            if let LookFormEvent::Save(look) = event {
                this.settings.own_looks.insert(id.clone(), look.clone());
                this.settings.own_looks.retain(|_, look| !look.is_empty());
                this.save_settings();
                this.show_looks(cx);
            }
            cx.notify();
        });
        self.look_form = Some((form, subscription));
        cx.notify();
    }
}

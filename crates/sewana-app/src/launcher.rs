//! Adding agents: a URL to an agent already serving HTTP, or a local agent the app
//! launches itself over stdio (`sewana serve <target> -t stdio`).

use std::path::PathBuf;

use gpui_kit::{
    AppContext, ClickEvent, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, Window,
    component::{
        ActiveTheme, IconName, Selectable, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        v_flex,
    },
    div,
};

use crate::connections::{Connection, ConnectionKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Url,
    Launch,
}

pub enum ConnectFormEvent {
    Save(Connection),
    /// Use the built-in demo agent instead.
    Demo,
    Cancel,
}

pub struct ConnectForm {
    mode: Mode,
    name: Entity<InputState>,
    url: Entity<InputState>,
    token: Entity<InputState>,
    target: Entity<InputState>,
    project: Entity<InputState>,
    error: Option<SharedString>,
}

impl EventEmitter<ConnectFormEvent> for ConnectForm {}

impl ConnectForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            |placeholder: &'static str, value: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
            };
        ConnectForm {
            mode: Mode::Url,
            name: input("Name (optional)", "", window, cx),
            url: input("http://127.0.0.1:8000/", "http://127.0.0.1:8000/", window, cx),
            token: input("Bearer token (optional)", "", window, cx),
            target: input("agent.py:graph  or  package.module:agent", "", window, cx),
            project: input("uv project folder (optional; else python3)", "", window, cx),
            error: None,
        }
    }

    fn value(state: &Entity<InputState>, cx: &Context<Self>) -> String {
        state.read(cx).value().trim().to_string()
    }

    /// Build the connection the form describes, or say what is missing.
    fn connection(&self, cx: &Context<Self>) -> Result<Connection, &'static str> {
        let name = Self::value(&self.name, cx);
        match self.mode {
            Mode::Url => {
                let url = Self::value(&self.url, cx);
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    return Err("Enter the agent's URL, starting with http:// or https://");
                }
                let token = Some(Self::value(&self.token, cx)).filter(|t| !t.is_empty());
                let mut connection =
                    Connection::http(if name.is_empty() { url.clone() } else { name }, url.clone());
                connection.kind = ConnectionKind::Http { url, token, keychain: false };
                Ok(connection)
            }
            Mode::Launch => {
                let target = Self::value(&self.target, cx);
                if !target.contains(':') {
                    return Err("Enter the agent as file.py:name or module:name");
                }
                let project =
                    Some(Self::value(&self.project, cx)).filter(|p| !p.is_empty()).map(PathBuf::from);
                Ok(Connection::launch(target, project, Some(name)))
            }
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        match self.connection(cx) {
            Ok(connection) => {
                self.error = None;
                cx.emit(ConnectFormEvent::Save(connection));
            }
            Err(message) => self.error = Some(message.into()),
        }
        cx.notify();
    }
}

fn field(label: &'static str, input: &Entity<InputState>) -> impl IntoElement {
    v_flex().gap_1().child(div().text_xs().font_semibold().child(label)).child(Input::new(input).small())
}

impl Render for ConnectForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mode = self.mode;
        let switch = |m: Mode, label: &'static str, cx: &mut Context<Self>| {
            Button::new(SharedString::from(format!("mode-{label}")))
                .small()
                .ghost()
                .label(label)
                .selected(mode == m)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.mode = m;
                    this.error = None;
                    cx.notify();
                }))
        };
        let fields = match mode {
            Mode::Url => v_flex()
                .gap_3()
                .child(field("URL", &self.url))
                .child(field("Token", &self.token))
                .child(div().text_xs().text_color(theme.muted_foreground).child(
                    "Any AG-UI agent served over HTTP + SSE, e.g. `sewana serve agent.py:graph`.",
                )),
            Mode::Launch => v_flex()
                .gap_3()
                .child(field("Agent", &self.target))
                .child(field("Project", &self.project))
                .child(div().text_xs().text_color(theme.muted_foreground).child(
                    "Sewana starts `sewana serve <agent> -t stdio` for you, with `uv run --project` when a project is set.",
                )),
        };
        v_flex()
            .id("connect-form")
            .gap_4()
            .p_4()
            .w(gpui_kit::px(440.))
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_lg()
            .child(div().text_base().font_semibold().child("Add an agent"))
            .child(h_flex().gap_1().child(switch(Mode::Url, "URL", cx)).child(switch(
                Mode::Launch,
                "Launch locally",
                cx,
            )))
            .child(field("Name", &self.name))
            .child(fields)
            .children(self.error.clone().map(|e| div().text_sm().text_color(theme.danger).child(e)))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("connect-demo")
                            .small()
                            .ghost()
                            .icon(IconName::Play)
                            .label("Try the demo agent")
                            .on_click(
                                cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ConnectFormEvent::Demo)),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("connect-cancel").small().ghost().label("Cancel").on_click(
                            cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(ConnectFormEvent::Cancel)),
                        ),
                    )
                    .child(
                        Button::new("connect-save")
                            .small()
                            .primary()
                            .label("Connect")
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save(cx))),
                    ),
            )
    }
}

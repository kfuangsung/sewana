//! Changing how one agent looks: for each of logo, colour and welcome text, take the agent's,
//! use your own, or show none.

use gpui_kit::{
    AppContext, AsyncApp, ClickEvent, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, PathPromptOptions, Render, SharedString, Styled, StyledImage, WeakEntity,
    Window,
    component::{
        ActiveTheme, Colorize, Selectable, Sizable, StyledExt,
        button::{Button, ButtonVariants},
        color_picker::{ColorPicker, ColorPickerState},
        h_flex,
        input::{Input, InputState},
        try_parse_color, v_flex,
    },
    div, img,
    prelude::FluentBuilder,
    px,
};
use sewana_transport::Branding;

use crate::branding;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Agent,
    Own,
    Nothing,
}

impl Source {
    /// An empty text in the settings means "none", a missing one "the agent's".
    fn of(own: Option<&str>) -> Self {
        match own {
            None => Source::Agent,
            Some("") => Source::Nothing,
            Some(_) => Source::Own,
        }
    }

    fn value(self, own: Option<String>) -> Option<String> {
        match self {
            Source::Agent => None,
            Source::Nothing => Some(String::new()),
            Source::Own => own.filter(|own| !own.is_empty()),
        }
    }
}

pub enum LookFormEvent {
    Save(Branding),
    Cancel,
}

pub struct LookForm {
    agent: SharedString,
    pub logo_from: Source,
    pub accent_from: Source,
    pub welcome_from: Source,
    pub logo: Option<String>,
    pub accent: Entity<ColorPickerState>,
    pub welcome: Entity<InputState>,
    error: Option<SharedString>,
}

impl EventEmitter<LookFormEvent> for LookForm {}

impl LookForm {
    /// `own` is what the user chose before; `sent` is what the agent asked for.
    pub fn new(
        agent: SharedString,
        own: Branding,
        sent: &Branding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let first = |own: &Option<String>, sent: &Option<String>| {
            own.clone().filter(|own| !own.is_empty()).or(sent.clone())
        };
        let accent = first(&own.accent, &sent.accent).and_then(|accent| try_parse_color(&accent).ok());
        let accent = accent.unwrap_or(cx.theme().primary);
        let welcome = first(&own.welcome, &sent.welcome).unwrap_or_default();
        LookForm {
            agent,
            logo_from: Source::of(own.logo.as_deref()),
            accent_from: Source::of(own.accent.as_deref()),
            welcome_from: Source::of(own.welcome.as_deref()),
            logo: own.logo.filter(|logo| !logo.is_empty()),
            accent: cx.new(|cx| ColorPickerState::new(window, cx).default_value(accent)),
            welcome: cx.new(|cx| {
                InputState::new(window, cx).placeholder("What an empty chat says").default_value(welcome)
            }),
            error: None,
        }
    }

    pub fn chosen(&self, cx: &gpui_kit::App) -> Branding {
        let accent = self.accent.read(cx).value().map(|color| color.alpha(1.).to_hex());
        let welcome = self.welcome.read(cx).value().trim().to_string();
        Branding {
            logo: self.logo_from.value(self.logo.clone()),
            accent: self.accent_from.value(accent),
            welcome: self.welcome_from.value(Some(welcome)),
        }
    }

    fn pick_logo(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use as logo".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let path = match chosen.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.error = Some(format!("Could not open the file dialog: {error}").into());
                        cx.notify();
                    });
                    None
                }
                _ => None, // closed without choosing
            };
            let Some(path) = path else { return };
            let read = cx.background_executor().spawn(async move {
                let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
                if size > branding::MAX_FILE_BYTES {
                    return Err("the file is larger than 10 MB".to_string());
                }
                branding::logo_from(&std::fs::read(&path).map_err(|e| e.to_string())?)
            });
            let logo = read.await;
            let _ = this.update(cx, |this, cx| {
                match logo {
                    Ok(logo) => (this.logo, this.error) = (Some(logo), None),
                    Err(error) => this.error = Some(format!("Can't use that picture: {error}").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sources(
        &self,
        row: &'static str,
        current: Source,
        set: fn(&mut Self, Source),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let options = [("From the agent", Source::Agent), ("My own", Source::Own), ("None", Source::Nothing)];
        h_flex().gap_1().children(options.map(|(label, source)| {
            Button::new(SharedString::from(format!("{row}-{source:?}")))
                .small()
                .outline()
                .label(label)
                .selected(current == source)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    set(this, source);
                    cx.notify();
                }))
        }))
    }
}

impl Render for LookForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let section = |label: &'static str| {
            v_flex()
                .gap_1p5()
                .child(div().text_xs().font_semibold().text_color(theme.muted_foreground).child(label))
        };
        let logo = section("Logo")
            .child(self.sources("logo", self.logo_from, |this, source| this.logo_from = source, cx))
            .when(self.logo_from == Source::Own, |el| {
                let picture = self.logo.as_deref().and_then(branding::picture);
                el.child(
                    h_flex()
                        .gap_2()
                        .children(picture.map(|p| img(p).size(px(32.)).object_fit(ObjectFit::Contain)))
                        .child(
                            Button::new("logo-pick")
                                .small()
                                .outline()
                                .label("Choose a picture…")
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.pick_logo(cx))),
                        ),
                )
            });
        let accent = section("Accent colour")
            .child(self.sources("accent", self.accent_from, |this, source| this.accent_from = source, cx))
            .when(self.accent_from == Source::Own, |el| {
                el.child(h_flex().child(ColorPicker::new(&self.accent).small()))
            });
        let welcome = section("Welcome text")
            .child(self.sources("welcome", self.welcome_from, |this, source| this.welcome_from = source, cx))
            .when(self.welcome_from == Source::Own, |el| el.child(Input::new(&self.welcome).small()));
        v_flex()
            .id("look-form")
            .gap_4()
            .p_4()
            .w(px(440.))
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_lg()
            .child(div().text_base().font_semibold().truncate().child(format!("Look of {}", self.agent)))
            .child(logo)
            .child(accent)
            .child(welcome)
            .children(self.error.clone().map(|e| div().text_sm().text_color(theme.danger).child(e)))
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("look-cancel")
                            .small()
                            .ghost()
                            .label("Cancel")
                            .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(LookFormEvent::Cancel))),
                    )
                    .child(Button::new("look-save").small().primary().label("Save").on_click(cx.listener(
                        |this, _: &ClickEvent, _, cx| {
                            let chosen = this.chosen(cx);
                            cx.emit(LookFormEvent::Save(chosen));
                        },
                    ))),
            )
    }
}

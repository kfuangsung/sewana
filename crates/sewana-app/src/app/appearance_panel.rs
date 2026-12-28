//! The panel for picking a theme, an accent colour and a text size. Changes show at once.

use gpui_kit::{
    Hsla,
    component::{
        Colorize, Selectable, Sizable,
        color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
        try_parse_color,
    },
};

use super::*;
use crate::appearance::{self, Themes};

const TEXT_SIZES: [(&str, Option<f32>); 4] =
    [("Small", Some(14.)), ("Normal", None), ("Large", Some(18.)), ("Extra large", Some(20.))];

pub(super) struct AppearancePanel {
    pub(super) accent: Entity<ColorPickerState>,
    _subscription: Subscription,
}

impl Workspace {
    pub(super) fn toggle_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.appearance = match self.appearance.take() {
            Some(_) => {
                self.save_settings();
                None
            }
            None => {
                let shown = self.accent().unwrap_or(cx.theme().primary);
                let accent = cx.new(|cx| ColorPickerState::new(window, cx).default_value(shown));
                let subscription =
                    cx.subscribe_in(&accent, window, |this, _, event: &ColorPickerEvent, _, cx| {
                        let ColorPickerEvent::Change(Some(color)) = event else { return };
                        this.settings.accent = Some(color.alpha(1.).to_hex());
                        // Dragging a slider changes it many times a second: saved on closing.
                        this.show_appearance(cx);
                    });
                Some(AppearancePanel { accent, _subscription: subscription })
            }
        };
        cx.notify();
    }

    /// Show the settings as they are now, and keep them.
    pub(super) fn change_appearance(&mut self, cx: &mut Context<Self>) {
        self.save_settings();
        self.show_appearance(cx);
    }

    pub(super) fn show_appearance(&mut self, cx: &mut Context<Self>) {
        // Both sides of a comparison share one window: the first one decides.
        if !self.beside {
            appearance::apply(&self.settings, self.accent(), self.system_mode, cx);
        }
        cx.notify();
    }

    /// The accent colour for the agent shown; `None` is the theme's.
    fn accent(&self) -> Option<Hsla> {
        let id = self.connection.as_ref().map(|c| c.id.as_str());
        try_parse_color(&self.settings.accent_for(id)?).ok()
    }

    fn open_themes_folder(&mut self, cx: &mut Context<Self>) {
        let folder = appearance::folder();
        match std::fs::create_dir_all(&folder) {
            Ok(()) => cx.open_with_system(&folder),
            Err(error) => self.notify_error(format!("{}: {error}", folder.display()), cx),
        }
    }

    pub(super) fn render_appearance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picker = self.appearance.as_ref()?.accent.clone();
        let theme = cx.theme().clone();
        if self.settings.accent.is_none() && picker.read(cx).value() != Some(theme.primary) {
            picker.update(cx, |picker, cx| picker.set_value(theme.primary, window, cx));
        }
        let chosen = appearance::chosen(&self.settings, cx);
        let accent = self.accent();
        let id = self.connection.as_ref().map(|c| c.id.as_str());
        let set_for_agent =
            id.and_then(|id| self.settings.own_looks.get(id)?.accent.as_ref()).is_some_and(|a| !a.is_empty());
        let accent_from = match (&self.settings.accent, accent) {
            _ if set_for_agent => "This agent has its own",
            (Some(_), _) => "",
            (None, Some(_)) => "From the agent",
            (None, None) => "From the theme",
        };
        let section = |label: &'static str| {
            v_flex()
                .gap_1p5()
                .child(div().text_xs().font_semibold().text_color(theme.muted_foreground).child(label))
        };

        let modes =
            [("System", ThemeChoice::System), ("Light", ThemeChoice::Light), ("Dark", ThemeChoice::Dark)]
                .map(|(label, mode)| {
                    Button::new(SharedString::from(format!("mode-{label}")))
                        .small()
                        .outline()
                        .label(label)
                        .selected(self.settings.theme == mode)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.settings.theme = mode;
                            this.change_appearance(cx);
                        }))
                });
        let names: Vec<_> =
            cx.global::<Themes>().palettes.iter().map(|p| (p.name.clone(), p.swatch(theme.mode))).collect();
        let palettes = names.into_iter().map(|(name, [background, primary])| {
            let selected = name == chosen.name;
            let pick = name.clone();
            Button::new(SharedString::from(format!("theme-{name}")))
                .small()
                .outline()
                .selected(selected)
                .child(
                    h_flex()
                        .gap_1p5()
                        .child(
                            h_flex()
                                .size_4()
                                .flex_none()
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(theme.muted_foreground)
                                .bg(background)
                                .child(div().size_2().rounded_full().bg(primary)),
                        )
                        .child(name),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let default = pick == appearance::DEFAULT_THEME;
                    this.settings.theme_name = (!default).then(|| pick.to_string());
                    this.change_appearance(cx);
                }))
        });
        let sizes = TEXT_SIZES.map(|(label, size)| {
            Button::new(SharedString::from(format!("text-{label}")))
                .small()
                .outline()
                .label(label)
                .selected(self.settings.font_size == size)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.settings.font_size = size;
                    this.change_appearance(cx);
                }))
        });
        let list = |title: &'static str, items: Vec<SharedString>| {
            (!items.is_empty()).then(|| {
                v_flex()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .bg(theme.warning.opacity(0.12))
                    .text_xs()
                    .child(div().font_semibold().child(title))
                    .children(items.into_iter().map(|item| div().child(item)))
            })
        };
        let hard_to_read = list("Hard to read (aim for 4.5:1 or more)", chosen.hard_to_read(accent));
        let problems = list("Problems in your theme files", cx.global::<Themes>().problems.clone());

        Some(
            v_flex()
                .id("appearance")
                .occlude()
                .absolute()
                .bottom(px(48.))
                .left(px(8.))
                .w(px(380.))
                .max_h(relative(0.9))
                .rounded_xl()
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .shadow_lg()
                .child(
                    v_flex()
                        .id("appearance-content")
                        .p_4()
                        .gap_4()
                        .overflow_y_scroll()
                        .child(
                            h_flex()
                                .justify_between()
                                .child(div().text_base().font_semibold().child("Appearance"))
                                .child(
                                    Button::new("appearance-close")
                                        .xsmall()
                                        .ghost()
                                        .icon(IconName::Close)
                                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                            this.toggle_appearance(window, cx)
                                        })),
                                ),
                        )
                        .child(section("Mode").child(h_flex().gap_1().children(modes)))
                        .child(section("Theme").child(h_flex().flex_wrap().gap_1().children(palettes)))
                        .child(
                            section("Accent colour").child(
                                h_flex()
                                    .gap_2()
                                    .child(ColorPicker::new(&picker).small())
                                    .when(self.settings.accent.is_some(), |el| {
                                        el.child(
                                            Button::new("accent-reset")
                                                .small()
                                                .ghost()
                                                .label("Use the theme's")
                                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                                    this.settings.accent = None;
                                                    this.change_appearance(cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        div().text_xs().text_color(theme.muted_foreground).child(accent_from),
                                    ),
                            ),
                        )
                        .child(section("Text size").child(h_flex().gap_1().children(sizes)))
                        .children(hard_to_read)
                        .children(problems)
                        .child(
                            h_flex().child(
                                Button::new("themes-folder")
                                    .small()
                                    .ghost()
                                    .icon(IconName::FolderOpen)
                                    .label("Open the themes folder")
                                    .on_click(
                                        cx.listener(|this, _: &ClickEvent, _, cx| {
                                            this.open_themes_folder(cx)
                                        }),
                                    ),
                            ),
                        ),
                )
                .into_any_element(),
        )
    }
}

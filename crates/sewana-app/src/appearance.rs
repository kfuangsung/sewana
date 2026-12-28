//! Themes: the built-in ones, the user's own files, the accent colour and the text size.
//!
//! A theme file is the component library's format: a name and up to two themes, light and dark.
//! Colours it leaves out are worked out from the ones it has. Files live in the `themes` folder
//! next to `settings.json` and are read again whenever one changes.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::{
    App, Global, Hsla, Rgba, SharedString, Window,
    component::{
        Theme, ThemeConfig, ThemeMode, ThemeRegistry, ThemeSet, try_parse_background, try_parse_color,
    },
    px,
};

use crate::settings::{Settings, ThemeChoice, config_dir};

pub const DEFAULT_THEME: &str = "Sewana";
const BUILT_IN: [&str; 4] = [
    include_str!("../themes/paper.json"),
    include_str!("../themes/ocean.json"),
    include_str!("../themes/forest.json"),
    include_str!("../themes/high-contrast.json"),
];
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const FONT_SIZE: f32 = 16.;
/// The WCAG AA contrast ratio for normal text.
const READABLE: f32 = 4.5;

/// A theme to pick: what it looks like in light and in dark mode.
#[derive(Debug, Clone)]
pub struct Palette {
    pub name: SharedString,
    light: Rc<ThemeConfig>,
    dark: Rc<ThemeConfig>,
    /// The user's file it came from.
    file: Option<PathBuf>,
}

/// The themes to pick from, and what is wrong with the user's files.
pub struct Themes {
    pub palettes: Vec<Palette>,
    pub problems: Vec<SharedString>,
    /// What the component library starts with; themes only change what they name.
    base: [Rc<ThemeConfig>; 2],
}

impl Global for Themes {}

pub fn folder() -> PathBuf {
    config_dir().join("themes")
}

/// Load the built-in themes. Call once, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    let theme = Theme::global(cx);
    let complete = |config: &Rc<ThemeConfig>| {
        let mut config = ThemeConfig::clone(config);
        config.font_family.get_or_insert(theme.font_family.clone());
        config.mono_font_family.get_or_insert(theme.mono_font_family.clone());
        config.font_size.get_or_insert(FONT_SIZE);
        config.mono_font_size.get_or_insert(f32::from(theme.mono_font_size));
        config.radius.get_or_insert(f32::from(theme.radius) as usize);
        config.radius_lg.get_or_insert(f32::from(theme.radius_lg) as usize);
        config.window_radius.get_or_insert(f32::from(theme.window_radius) as usize);
        config.shadow.get_or_insert(theme.shadow);
        Rc::new(config)
    };
    let registry = ThemeRegistry::global(cx);
    let base = [complete(registry.default_light_theme()), complete(registry.default_dark_theme())];
    let mut palettes = vec![Palette {
        name: DEFAULT_THEME.into(),
        light: base[0].clone(),
        dark: base[1].clone(),
        file: None,
    }];
    for text in BUILT_IN {
        match parse(text, "", &base) {
            Ok((palette, _)) => palettes.push(palette),
            Err(error) => tracing::error!("built-in theme: {error}"),
        }
    }
    cx.set_global(Themes { palettes, problems: Vec::new(), base });
}

/// Read the user's themes from `folder`, now and whenever a file in it changes.
pub fn watch(folder: PathBuf, cx: &mut App) {
    // The library watches the folder for its own list of themes, which can't hold a light and a
    // dark theme of the same name. We only use its signal.
    let read = folder.clone();
    cx.observe_global::<ThemeRegistry>(move |cx| reload(&read, cx)).detach();
    if let Err(error) = ThemeRegistry::watch_dir(folder, cx, |_| {}) {
        tracing::warn!("can't watch the themes folder: {error}");
    }
}

pub fn reload(folder: &Path, cx: &mut App) {
    let themes = cx.global::<Themes>();
    let base = themes.base.clone();
    let (mut palettes, old): (Vec<_>, Vec<_>) =
        themes.palettes.iter().cloned().partition(|palette| palette.file.is_none());
    let mut problems = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    files.retain(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")));
    files.sort();
    for path in files {
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        match read(&path).and_then(|text| parse(&text, &stem, &base)) {
            Ok((palette, _)) if palettes.iter().any(|p| p.name == palette.name) => {
                problems.push(format!("{file}: there is already a theme called \"{}\"", palette.name).into());
            }
            Ok((mut palette, mistakes)) => {
                palette.file = Some(path);
                palettes.push(palette);
                problems.extend(mistakes.iter().map(|m| format!("{file}: {m}").into()));
            }
            Err(error) => {
                problems.push(format!("{file}: {error}").into());
                // Halfway through an edit: stay with how it was.
                palettes.extend(old.iter().find(|p| p.file.as_ref() == Some(&path)).cloned());
            }
        }
    }
    cx.set_global(Themes { palettes, problems, base });
}

fn read(path: &Path) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_FILE_BYTES {
        return Err("too large for a theme".into());
    }
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

/// Read a theme file. Mistakes that only affect single colours are returned next to the theme.
fn parse(
    text: &str,
    fallback_name: &str,
    base: &[Rc<ThemeConfig>; 2],
) -> Result<(Palette, Vec<String>), String> {
    let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let set: ThemeSet = serde_json::from_value(json.clone()).map_err(|e| e.to_string())?;
    if set.themes.is_empty() {
        return Err("it has no \"themes\"".into());
    }
    let mut mistakes = Vec::new();
    for theme in json["themes"].as_array().into_iter().flatten() {
        for (key, value) in theme["colors"].as_object().into_iter().flatten() {
            if !is_colour_name(key) {
                mistakes.push(format!("\"{key}\" is not a colour of the app"));
            } else if !value
                .as_str()
                .is_some_and(|v| try_parse_color(v).is_ok() || try_parse_background(v).is_ok())
            {
                mistakes.push(format!("{key}: {value} is not a colour"));
            }
        }
    }
    let of = |mode: ThemeMode, base: &Rc<ThemeConfig>| match set.themes.iter().find(|t| t.mode == mode) {
        Some(theme) => {
            let mut config = theme.clone();
            // Without these, switching themes would keep the previous theme's.
            config.highlight = config.highlight.or(base.highlight.clone());
            config.font_family = config.font_family.or(base.font_family.clone());
            config.mono_font_family = config.mono_font_family.or(base.mono_font_family.clone());
            config.font_size = config.font_size.or(base.font_size);
            config.mono_font_size = config.mono_font_size.or(base.mono_font_size);
            config.radius = config.radius.or(base.radius);
            config.radius_lg = config.radius_lg.or(base.radius_lg);
            config.window_radius = config.window_radius.or(base.window_radius);
            config.shadow = config.shadow.or(base.shadow);
            Rc::new(config)
        }
        None => base.clone(),
    };
    let name = if set.name.trim().is_empty() { fallback_name.to_string().into() } else { set.name.clone() };
    let palette = Palette {
        name,
        light: of(ThemeMode::Light, &base[0]),
        dark: of(ThemeMode::Dark, &base[1]),
        file: None,
    };
    Ok((palette, mistakes))
}

/// The library ignores names it does not know; whether it does shows when one is read back.
fn is_colour_name(key: &str) -> bool {
    let theme = serde_json::json!({"themes": [{"colors": {key: "#000000"}}]});
    let Ok(set) = serde_json::from_value::<ThemeSet>(theme) else { return false };
    let colors = set.themes.first().and_then(|t| serde_json::to_value(&t.colors).ok()).unwrap_or_default();
    colors.as_object().is_some_and(|colors| colors.values().any(|v| !v.is_null()))
}

impl Palette {
    /// The theme's colours and sizes in `mode`, with the user's accent colour and text size.
    fn resolve(&self, mode: ThemeMode, accent: Option<Hsla>, font_size: Option<f32>, theme: &mut Theme) {
        let config = if mode.is_dark() { &self.dark } else { &self.light };
        theme.apply_config(config);
        if config.colors.selection.is_none() {
            theme.selection = theme.primary.opacity(0.3); // the text on it must stay readable
        }
        if config.colors.primary.is_some() && config.colors.primary_foreground.is_none() {
            let on = black_or_white(theme.primary);
            theme.primary_foreground = on;
            theme.button_primary_foreground = on;
            theme.sidebar_primary_foreground = on;
        }
        if let Some(size) = font_size {
            let size = size.clamp(10., 32.);
            theme.mono_font_size *= size / f32::from(theme.font_size);
            theme.font_size = px(size);
        }
        if let Some(accent) = accent {
            set_accent(theme, accent.alpha(1.));
        }
    }

    /// Text that is hard to read in this theme, in either mode.
    pub fn hard_to_read(&self, accent: Option<Hsla>) -> Vec<SharedString> {
        let mut found = Vec::new();
        for (mode, label) in [(ThemeMode::Light, "Light"), (ThemeMode::Dark, "Dark")] {
            let mut theme = Theme::default();
            self.resolve(mode, accent, None, &mut theme);
            for (what, text, on) in [
                ("text", theme.foreground, theme.background),
                ("grey text", theme.muted_foreground, theme.background),
                ("links", theme.link, theme.background),
                ("text in the sidebar", theme.sidebar_foreground, theme.sidebar),
                ("grey text in the sidebar", theme.muted_foreground, theme.sidebar),
                ("selected items", theme.sidebar_accent_foreground, theme.sidebar_accent),
                ("your messages", theme.secondary_foreground, theme.secondary),
                ("text on main buttons", theme.primary_foreground, theme.primary),
                ("text in dialogs", theme.popover_foreground, theme.popover),
            ] {
                let ratio = contrast(text, on, theme.background);
                if ratio < READABLE {
                    // Rounded down, so that 4.46 does not read as 4.5.
                    let ratio = (ratio * 10.).floor() / 10.;
                    found.push(format!("{label}: {what} ({ratio:.1}:1)").into());
                }
            }
        }
        found
    }

    /// Background and main colour, to show the theme in a list.
    pub fn swatch(&self, mode: ThemeMode) -> [Hsla; 2] {
        let mut theme = Theme::default();
        self.resolve(mode, None, None, &mut theme);
        [theme.background, theme.primary]
    }
}

/// The theme the settings name. One that is gone, or broken for now, gives the default.
pub fn chosen(settings: &Settings, cx: &App) -> Palette {
    let palettes = &cx.global::<Themes>().palettes;
    let named =
        settings.theme_name.as_ref().and_then(|name| palettes.iter().find(|p| p.name == name.as_str()));
    named.unwrap_or(&palettes[0]).clone()
}

pub fn accent(settings: &Settings) -> Option<Hsla> {
    settings.accent.as_deref().and_then(|accent| try_parse_color(accent).ok())
}

pub fn apply(settings: &Settings, window: &mut Window, cx: &mut App) {
    let mode = match settings.theme {
        ThemeChoice::System => window.appearance().into(),
        ThemeChoice::Light => ThemeMode::Light,
        ThemeChoice::Dark => ThemeMode::Dark,
    };
    let palette = chosen(settings, cx);
    // Register both, so that whatever else switches modes finds this theme.
    Theme::update(cx, |theme| {
        theme.light_theme = palette.light.clone();
        theme.dark_theme = palette.dark.clone();
    });
    Theme::change(mode, Some(window), cx);
    Theme::update(cx, |theme| palette.resolve(mode, accent(settings), settings.font_size, theme));
}

fn set_accent(theme: &mut Theme, accent: Hsla) {
    let on = black_or_white(accent);
    let hover = theme.background.blend(accent.opacity(0.9));
    let active = theme.background.blend(accent.opacity(0.8));
    let text = readable(accent, theme.background);
    (theme.primary, theme.primary_foreground) = (accent, on);
    (theme.primary_hover, theme.primary_active) = (hover, active);
    (theme.button_primary, theme.button_primary_foreground) = (accent, on);
    (theme.button_primary_hover, theme.button_primary_active) = (hover, active);
    (theme.sidebar_primary, theme.sidebar_primary_foreground) = (accent, on);
    (theme.link, theme.link_hover, theme.link_active) = (text, text, text);
    (theme.caret, theme.ring, theme.drag_border) = (text, accent, accent);
    (theme.progress_bar, theme.slider_bar) = (accent, accent);
    theme.selection = accent.opacity(0.3);
    theme.drop_target = accent.opacity(0.15);
}

/// Whichever is easier to read on `surface`; the better one always reaches 4.5:1.
fn black_or_white(surface: Hsla) -> Hsla {
    let [white, black] = [gpui_kit::white(), gpui_kit::black()];
    if contrast(white, surface, surface) >= contrast(black, surface, surface) { white } else { black }
}

/// `color`, made darker or lighter until it can be read as text on `background`.
fn readable(color: Hsla, background: Hsla) -> Hsla {
    let step = if luminance(background) > 0.18 { -0.02 } else { 0.02 };
    let mut color = color;
    while contrast(color, background, background) < READABLE && (0.0..=1.0).contains(&(color.l + step)) {
        color.l += step;
    }
    color
}

/// The WCAG contrast ratio of `text` on `surface`, which may let `behind` shine through.
fn contrast(text: Hsla, surface: Hsla, behind: Hsla) -> f32 {
    let surface = behind.alpha(1.).blend(surface);
    let (a, b) = (luminance(surface.blend(text)), luminance(surface));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(color: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = color.to_rgb();
    let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    const OCEAN: &str = r##"{"name": "Mine", "themes": [
        {"name": "Mine", "mode": "light", "colors": {"background": "#ffffff", "primary.background": "#0F766E"}},
        {"name": "Mine", "mode": "dark", "colors": {"background": "#101010", "foreground": "#333333"}}]}"##;

    fn started(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            init(cx);
        });
    }

    #[gpui_kit::test]
    fn every_built_in_theme_is_readable(cx: &mut TestAppContext) {
        started(cx);
        cx.update(|cx| {
            let palettes = &cx.global::<Themes>().palettes;
            assert_eq!(palettes.len(), BUILT_IN.len() + 1);
            for palette in palettes {
                assert_eq!(palette.hard_to_read(None), [""; 0], "{}", palette.name);
                // Any accent colour keeps its text readable, even ones that suit neither mode.
                for accent in ["#ffff00", "#000000", "#ffffff", "#0F766E", "#808080"] {
                    let accent = try_parse_color(accent).expect("colour");
                    assert_eq!(palette.hard_to_read(Some(accent)), [""; 0], "{} {accent:?}", palette.name);
                }
            }
        });
        for text in BUILT_IN {
            let base = cx.update(|cx| cx.global::<Themes>().base.clone());
            assert_eq!(parse(text, "", &base).expect("built in").1, Vec::<String>::new());
        }
    }

    #[gpui_kit::test]
    fn the_example_in_the_guide_works(cx: &mut TestAppContext) {
        started(cx);
        let guide = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/app.md");
        let guide = std::fs::read_to_string(guide).expect("guide").replace("\r\n", "\n");
        let example = guide.split("```json\n").nth(1).and_then(|rest| rest.split("```").next());
        let base = cx.update(|cx| cx.global::<Themes>().base.clone());
        let (palette, mistakes) = parse(example.expect("example"), "", &base).expect("a theme");
        assert_eq!(mistakes, Vec::<String>::new());
        assert_eq!(palette.hard_to_read(None), [""; 0]);
    }

    #[gpui_kit::test]
    fn a_saved_file_shows_up_by_itself(cx: &mut TestAppContext) {
        started(cx);
        cx.executor().allow_parking(); // a real folder, watched by the system
        let folder = std::env::temp_dir().join(format!("sewana-watch-{}", std::process::id()));
        cx.update(|cx| watch(folder.clone(), cx));
        cx.run_until_parked();
        let shows = |cx: &mut TestAppContext, background: &str| {
            let wanted = try_parse_color(background).expect("colour");
            (0..200).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                cx.run_until_parked();
                cx.update(|cx| {
                    let mine = cx.global::<Themes>().palettes.iter().find(|p| p.name == "Mine");
                    mine.is_some_and(|p| p.swatch(ThemeMode::Dark)[0] == wanted)
                })
            })
        };
        std::fs::write(folder.join("mine.json"), OCEAN).expect("the folder was made");
        assert!(shows(cx, "#101010"), "added");
        std::fs::write(folder.join("mine.json"), OCEAN.replace("#101010", "#202020")).expect("write");
        assert!(shows(cx, "#202020"), "changed");
        std::fs::remove_dir_all(&folder).expect("clean up");
    }

    #[gpui_kit::test]
    fn files_are_read_again_and_mistakes_explained(cx: &mut TestAppContext) {
        started(cx);
        let folder = std::env::temp_dir().join(format!("sewana-themes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let load = |cx: &mut TestAppContext, text: &str| {
            std::fs::write(folder.join("mine.json"), text).expect("write");
            cx.update(|cx| {
                reload(&folder, cx);
                let themes = cx.global::<Themes>();
                let mine = themes.palettes.iter().find(|p| p.name == "Mine").cloned();
                (mine, themes.problems.clone())
            })
        };
        // Light and dark may share a name; what is hard to read is found in the mode it is in.
        let (mine, problems) = load(cx, OCEAN);
        let mine = mine.expect("loaded");
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(mine.swatch(ThemeMode::Light)[1], try_parse_color("#0F766E").expect("colour"));
        assert_eq!(mine.swatch(ThemeMode::Dark)[0], try_parse_color("#101010").expect("colour"));
        let warnings = mine.hard_to_read(None);
        assert!(warnings.iter().any(|w| w.starts_with("Dark: text (1.")), "{warnings:?}");
        assert!(!warnings.iter().any(|w| w.starts_with("Light")), "{warnings:?}");

        // Typing errors in a colour are named, and the rest still works.
        let typo =
            OCEAN.replace("\"foreground\": \"#333333\"", "\"foregroun\": \"#eeeeee\", \"border\": \"#12\"");
        let (mine, problems) = load(cx, &typo);
        assert!(mine.is_some());
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].contains("mine.json: \"foregroun\" is not a colour of the app"), "{problems:?}");
        assert!(problems[1].contains("border: \"#12\" is not a colour"), "{problems:?}");

        // A file saved halfway keeps the theme as it was.
        let (mine, problems) = load(cx, &OCEAN[..40]);
        assert_eq!((mine.is_some(), problems.len()), (true, 1), "{problems:?}");

        std::fs::remove_dir_all(&folder).expect("clean up");
        cx.update(|cx| reload(&folder, cx));
        assert!(cx.update(|cx| cx.global::<Themes>().palettes.iter().all(|p| p.file.is_none())));
    }
}

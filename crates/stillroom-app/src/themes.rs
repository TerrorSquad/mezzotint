//! Themes from a file (ADR 0021): gpui-kit's own theme schema (`ThemeSet`), checked whole before anything is kept or
//! drawn, the imported ones in `<data>/stillroom/themes.json` (sealed with a key), and the look written out as a theme
//! file. An import carries names, modes, colours and fonts only; whatever else the file holds is counted and left.
//! A Zed theme family is read too (ADR 0028): `from_zed` maps it onto gpui-kit's schema, then the same `check_value`.

use crate::app::StillroomApp;
use crate::chrome::{button_row, list_row, meta};
use crate::look::{self, Look, ThemePref};
use crate::showme::anchor;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IndexPath, ThemeConfig, ThemeMode, ThemeSet};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncWindowContext, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, SharedString, Styled as _, Subscription, TestSupportExt as _, WeakEntity,
    Window, div, rems,
};
use serde_json::{Value, json};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Weak};
use stillroom_core::library::OpenLibrary;
use stillroom_core::paths::LibraryError;

pub const MAX_THEME_FILE: u64 = 256 * 1024;
pub const MAX_THEMES: usize = 20;
pub const MAX_NAME: usize = 60;
/// Stillroom's own theme, first in the list: an import can't take its name.
pub const OWN_NAME: &str = "Stillroom";
const FILE: &str = "themes.json";
/// The themes that come with Stillroom (M33, ADR 0021): palettes of three coding themes, embedded, checked like an
/// import. Their notices are `assets/themes/NOTICE`, shown in About.
const BUILTIN_FILES: [(&str, &str); 3] = [
    ("builtin:catppuccin", include_str!("../assets/themes/catppuccin.json")),
    ("builtin:gruvbox", include_str!("../assets/themes/gruvbox.json")),
    (
        "builtin:one-dark-pro",
        include_str!("../assets/themes/one-dark-pro.json"),
    ),
];
/// The built-ins that passed `check`, in order; one that fails is left out and named on stderr, never a panic. Not
/// in `themes.json`, not counted in `MAX_THEMES`, not removable.
pub static BUILTIN: LazyLock<Vec<Imported>> = LazyLock::new(|| {
    BUILTIN_FILES
        .iter()
        .filter_map(|(id, text)| match check(text) {
            Ok(mut t) => {
                t.id = (*id).to_string();
                t.unused_keys = 0;
                Some(t)
            }
            Err(e) => {
                eprintln!("stillroom: the built-in theme {id} didn't check ({e:?}); it is left out");
                None
            }
        })
        .collect()
});

/// Every theme the Theme row lists after Stillroom's own: the built-ins, then the imports.
fn listed(cx: &App) -> impl Iterator<Item = &Imported> {
    BUILTIN
        .iter()
        .chain(cx.try_global::<Installed>().into_iter().flat_map(|i| i.0.iter()))
}
/// `store`'s refusal when `themes.json` already holds `MAX_THEMES` (`is_full`).
const FULL: &str = "theme list: it holds 20 at most";
/// The keys of a theme file's top object that are about the file, not how it draws: not counted as unused.
const SET_KEYS: [&str; 5] = ["$schema", "name", "author", "url", "themes"];
/// What an import keeps of each theme; every other key with a value is counted as unused (radius, shadow, the code
/// highlighting, the mono font: Stillroom sets its own).
const THEME_KEYS: [&str; 5] = ["name", "mode", "font.size", "font.family", "colors"];

/// A theme file, checked: one or two themes, at most one per mode.
#[derive(Debug, Clone)]
pub struct Imported {
    pub id: String,
    pub name: String,
    pub light: Option<ThemeConfig>,
    pub dark: Option<ThemeConfig>,
    /// Keys the file holds that this version doesn't use (another gpui-kit version's, or ones Stillroom sets itself).
    pub unused_keys: usize,
    /// Read from a Zed theme file (`from_zed`): the preview says so.
    pub zed: bool,
}

/// Why a theme file was refused: the first problem found. Nothing of a refused file is kept or drawn.
#[derive(Debug, PartialEq)]
pub enum ThemeError {
    TooBig,
    NotJson,
    NoThemes,
    TooMany,
    TwoOfAMode,
    BadName,
    /// The key whose colour doesn't read (a gpui-kit key: never the file's text).
    BadColour(String),
    BadFontSize,
    Full,
    /// The file couldn't be read (gone, not a plain file, no permission).
    Unreadable,
}

impl ThemeError {
    /// The words the Theme row shows.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            ThemeError::TooBig => "That file is too big for a theme (over 256 KB).".into(),
            ThemeError::NotJson => "That file isn't a theme file.".into(),
            ThemeError::NoThemes => "That file holds no themes.".into(),
            ThemeError::TooMany => "A theme file holds one or two themes: a light one and a dark one.".into(),
            ThemeError::TwoOfAMode => "That file holds two light themes, or two dark ones.".into(),
            ThemeError::BadName => format!("A theme in that file has no name, or one over {MAX_NAME} characters."),
            ThemeError::BadColour(key) => format!("A colour in that file doesn't read: {key}."),
            ThemeError::BadFontSize => "A font size in that file is outside 10 to 24.".into(),
            ThemeError::Full => format!("There are {MAX_THEMES} themes already. Remove one first."),
            ThemeError::Unreadable => "That file couldn't be read.".into(),
        }
    }
}

/// A name a theme may have: 1 to `MAX_NAME` characters once trimmed, none of them control characters.
fn good_name(name: &str) -> bool {
    let name = name.trim();
    (1..=MAX_NAME).contains(&name.chars().count()) && !name.chars().any(|c| c.is_control() || is_format(c))
}

/// Direction, zero-width and joiner characters: a name made of them can look like another name, or like none.
fn is_format(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// The whole file or nothing: 1-2 themes, at most one light and one dark, names `1..=MAX_NAME` without control
/// characters, every colour parsing with `try_parse_color`, `font.size` 10..=24 or absent. Unknown keys are counted,
/// not refused (another gpui-kit version's).
/// A Zed theme family (`is_zed`) is first mapped by `from_zed`, then held to the same checks.
pub fn check(text: &str) -> Result<Imported, ThemeError> {
    if text.len() as u64 > MAX_THEME_FILE {
        return Err(ThemeError::TooBig);
    }
    let raw: Value = serde_json::from_str(text).map_err(|_| ThemeError::NotJson)?;
    if !is_zed(&raw) {
        return check_value(&raw);
    }
    let (set, left) = from_zed(&raw)?;
    let mut t = check_value(&set)?;
    t.unused_keys += left;
    t.zed = true;
    Ok(t)
}

/// The keys of a Zed theme file's top object that are about the file.
const ZED_SET_KEYS: [&str; 4] = ["$schema", "name", "author", "themes"];
/// What `from_zed` reads of each Zed theme; anything else (none in Zed's own schema today) is counted.
const ZED_THEME_KEYS: [&str; 3] = ["name", "appearance", "style"];
/// Each gpui-kit colour a Zed theme gives, and the Zed `style` keys it takes, the first one present winning. Every
/// other `style` key (`players`, `syntax`, the editor's, the terminal's, the version control's) is counted as unused.
/// Stillroom's accent goes over `primary` and `link` whatever comes in here; `input.border` is lifted to 3:1 in
/// `look::apply`.
const ZED_COLOURS: &[(&str, &[&str])] = &[
    ("background", &["background"]),
    ("foreground", &["text"]),
    ("muted.foreground", &["text.muted"]),
    ("border", &["border.variant", "border"]),
    ("input.border", &["border"]),
    ("sidebar.border", &["border.variant", "border"]),
    ("title_bar.border", &["border.variant", "border"]),
    ("status_bar.border", &["border.variant", "border"]),
    ("table.row.border", &["border.variant", "border"]),
    ("muted.background", &["surface.background", "element.background"]),
    ("secondary.background", &["element.background", "surface.background"]),
    ("secondary.hover.background", &["element.hover"]),
    ("secondary.active.background", &["element.selected"]),
    ("secondary.foreground", &["text"]),
    ("button.secondary.background", &["element.background"]),
    ("button.secondary.hover.background", &["element.hover"]),
    ("button.secondary.active.background", &["element.selected"]),
    ("button.secondary.foreground", &["text"]),
    ("accent.background", &["ghost_element.hover", "element.hover"]),
    ("accent.foreground", &["text"]),
    ("list.hover.background", &["ghost_element.hover", "element.hover"]),
    (
        "list.active.background",
        &["ghost_element.selected", "element.selected"],
    ),
    ("table.hover.background", &["ghost_element.hover", "element.hover"]),
    (
        "table.active.background",
        &["ghost_element.selected", "element.selected"],
    ),
    ("sidebar.background", &["panel.background", "surface.background"]),
    ("sidebar.foreground", &["text"]),
    ("sidebar.accent.background", &["ghost_element.hover", "element.hover"]),
    ("sidebar.accent.foreground", &["text"]),
    (
        "popover.background",
        &["elevated_surface.background", "surface.background"],
    ),
    ("popover.foreground", &["text"]),
    ("title_bar.background", &["title_bar.background", "background"]),
    ("status_bar.background", &["status_bar.background", "background"]),
    ("scrollbar.thumb.background", &["scrollbar.thumb.background"]),
    ("primary.background", &["text.accent"]),
    ("link", &["text.accent"]),
    ("link.hover", &["link_text.hover", "text.accent"]),
    ("danger.background", &["error"]),
    ("warning.background", &["warning"]),
    ("success.background", &["success"]),
    ("info.background", &["info"]),
];

/// Whether `v` is shaped as a Zed theme family: a `themes` list whose entries each have `appearance` and `style`.
fn is_zed(v: &Value) -> bool {
    v.get("themes").and_then(Value::as_array).is_some_and(|list| {
        !list.is_empty()
            && list
                .iter()
                .all(|t| t.get("appearance").is_some() && t.get("style").is_some())
    })
}

/// A colour as a theme file may write it (`#rgb`, `#rrggbb`, `#rrggbbaa`, gpui-kit's names), when it reads with every
/// part in range.
fn colour(value: &str) -> Option<gpui_kit::Rgba> {
    gpui_kit::component::try_parse_color(value)
        .ok()
        .filter(|c| [c.h, c.s, c.l, c.a].iter().all(|v| (0.0..=1.0).contains(v)))
        .map(gpui_kit::Hsla::to_rgb)
}

/// `top` laid over `under` (opaque): what a see-through colour looks like drawn there.
fn over(top: gpui_kit::Rgba, under: gpui_kit::Rgba) -> gpui_kit::Rgba {
    let a = top.a.clamp(0., 1.);
    let part = |t: f32, u: f32| t * a + u * (1. - a);
    gpui_kit::Rgba {
        r: part(top.r, under.r),
        g: part(top.g, under.g),
        b: part(top.b, under.b),
        a: 1.,
    }
}

/// A Zed theme family as a gpui-kit theme file, and how many of its keys that leaves out. `mode` comes from
/// `appearance`, the colours through `ZED_COLOURS`; a see-through colour (Zed writes `#rrggbbaa` everywhere) is laid
/// over the theme's `background` first (that over white or black by mode), since gpui-kit's colours are drawn on it.
/// A colour `ZED_COLOURS` reads that doesn't parse refuses the file, named by its Zed key (never the file's text);
/// `check_value` then holds the result to everything an ordinary theme file is held to.
pub fn from_zed(raw: &Value) -> Result<(Value, usize), ThemeError> {
    let Some(top) = raw.as_object() else {
        return Err(ThemeError::NotJson);
    };
    let list = top
        .get("themes")
        .and_then(Value::as_array)
        .ok_or(ThemeError::NoThemes)?;
    let mut left = top
        .iter()
        .filter(|(k, v)| !ZED_SET_KEYS.contains(&k.as_str()) && !v.is_null())
        .count();
    let read: Vec<&str> = ZED_COLOURS.iter().flat_map(|(_, from)| from.iter().copied()).collect();
    let mut themes = Vec::with_capacity(list.len());
    for t in list {
        let theme = t.as_object().ok_or(ThemeError::NotJson)?;
        left += theme
            .iter()
            .filter(|(k, v)| !ZED_THEME_KEYS.contains(&k.as_str()) && !v.is_null())
            .count();
        let mode = match theme.get("appearance").and_then(Value::as_str) {
            Some("light") => "light",
            Some("dark") => "dark",
            _ => return Err(ThemeError::NotJson),
        };
        let style = theme
            .get("style")
            .and_then(Value::as_object)
            .ok_or(ThemeError::NotJson)?;
        left += style
            .iter()
            .filter(|(k, v)| !read.contains(&k.as_str()) && !v.is_null())
            .count();
        // every colour read, each parsed once; a bad one refuses the whole file
        let mut parsed = std::collections::HashMap::new();
        for key in &read {
            match style.get(*key) {
                None | Some(Value::Null) => {}
                Some(Value::String(s)) => {
                    let c = colour(s).ok_or_else(|| ThemeError::BadColour((*key).to_string()))?;
                    parsed.insert(*key, c);
                }
                Some(_) => return Err(ThemeError::BadColour((*key).to_string())),
            }
        }
        let base = if mode == "dark" {
            gpui_kit::Rgba {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            }
        } else {
            gpui_kit::Rgba {
                r: 1.,
                g: 1.,
                b: 1.,
                a: 1.,
            }
        };
        let page = parsed.get("background").map_or(base, |c| over(*c, base));
        let mut colours = serde_json::Map::new();
        for (to, from) in ZED_COLOURS {
            if let Some(c) = from.iter().find_map(|k| parsed.get(k)) {
                let solid = if *to == "background" { page } else { over(*c, page) };
                colours.insert((*to).to_string(), look::to_hex(solid.into()).into());
            }
        }
        let mut mapped = json!({ "mode": mode, "colors": colours });
        if let Some(name) = theme.get("name") {
            mapped["name"] = name.clone();
        }
        themes.push(mapped);
    }
    let mut set = json!({ "themes": themes });
    if let Some(name) = top.get("name") {
        set["name"] = name.clone();
    }
    Ok((set, left))
}

fn check_value(raw: &Value) -> Result<Imported, ThemeError> {
    let Value::Object(top) = raw else {
        return Err(ThemeError::NotJson);
    };
    let set: ThemeSet = serde_json::from_value(raw.clone()).map_err(|_| ThemeError::NotJson)?;
    match set.themes.len() {
        0 => return Err(ThemeError::NoThemes),
        1 | 2 => {}
        _ => return Err(ThemeError::TooMany),
    }
    if set.themes.len() == 2 && set.themes[0].mode == set.themes[1].mode {
        return Err(ThemeError::TwoOfAMode);
    }
    let set_name = set.name.trim();
    if !set_name.is_empty() && !good_name(set_name) || set.themes.iter().any(|t| !good_name(&t.name)) {
        return Err(ThemeError::BadName);
    }
    for t in &set.themes {
        let colours = serde_json::to_value(&t.colors).map_err(|_| ThemeError::NotJson)?;
        for (key, value) in colours.as_object().into_iter().flatten() {
            let Some(value) = value.as_str() else { continue };
            // a NaN or out-of-range part (an opacity of "NaN") would draw as nothing anyone chose
            let reads = gpui_kit::component::try_parse_color(value)
                .is_ok_and(|c| [c.h, c.s, c.l, c.a].iter().all(|v| (0.0..=1.0).contains(v)));
            if !reads {
                return Err(ThemeError::BadColour(key.clone()));
            }
        }
        if t.font_size.is_some_and(|s| !(10.0..=24.0).contains(&s)) {
            return Err(ThemeError::BadFontSize);
        }
    }
    let known_colours = serde_json::to_value(gpui_kit::component::ThemeConfigColors::default()).unwrap_or_default();
    let mut unused = top.keys().filter(|k| !SET_KEYS.contains(&k.as_str())).count();
    for theme in top
        .get("themes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
    {
        unused += theme
            .iter()
            .filter(|(k, v)| !THEME_KEYS.contains(&k.as_str()) && !v.is_null())
            .count();
        unused += theme
            .get("colors")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(k, _)| known_colours.get(k.as_str()).is_none())
            .count();
    }
    let name = if set_name.is_empty() {
        set.themes[0].name.trim()
    } else {
        set_name
    }
    .to_string();
    let mut light = None;
    let mut dark = None;
    for t in &set.themes {
        // only what an import carries: the rest of the config stays at its default (none)
        let mut kept = ThemeConfig::default();
        kept.name = t.name.trim().to_string().into();
        kept.mode = t.mode;
        kept.font_size = t.font_size;
        kept.font_family.clone_from(&t.font_family);
        kept.colors = t.colors.clone();
        if t.mode.is_dark() {
            dark = Some(kept);
        } else {
            light = Some(kept);
        }
    }
    Ok(Imported {
        id: String::new(),
        name,
        light,
        dark,
        unused_keys: unused,
        zed: false,
    })
}

/// Reads and checks the theme file at `path`: refused above `MAX_THEME_FILE` before it is read whole, and anything
/// but a plain file (a pipe would wait for ever) refused unread.
pub fn read_file(path: &Path) -> Result<Imported, ThemeError> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // never waits on a pipe, even one put in the file's place after a look at it
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        i32::try_from(rustix::fs::OFlags::NONBLOCK.bits()).unwrap_or(0),
    );
    let file = options.open(path).map_err(|_| ThemeError::Unreadable)?;
    let meta = file.metadata().map_err(|_| ThemeError::Unreadable)?;
    if !meta.is_file() {
        return Err(ThemeError::Unreadable);
    }
    if meta.len() > MAX_THEME_FILE {
        return Err(ThemeError::TooBig);
    }
    let mut bytes = Vec::new();
    file.take(MAX_THEME_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ThemeError::Unreadable)?;
    if bytes.len() as u64 > MAX_THEME_FILE {
        return Err(ThemeError::TooBig);
    }
    check(&String::from_utf8(bytes).map_err(|_| ThemeError::NotJson)?)
}

/// What the preview says: "Nord: light and dark", then what it holds that this version doesn't use.
#[must_use]
pub fn summary(t: &Imported) -> String {
    let modes = match (t.light.is_some(), t.dark.is_some()) {
        (true, true) => "light and dark",
        (true, false) => "light only",
        _ => "dark only",
    };
    let kind = if t.zed { "Zed theme, " } else { "" };
    match (t.unused_keys, t.zed) {
        (0, _) => format!("{}: {kind}{modes}", t.name),
        (1, false) => format!("{}: {modes}. 1 setting this version doesn't use", t.name),
        (n, false) => format!("{}: {modes}. {n} settings this version doesn't use", t.name),
        // a Zed theme's code colours, players and terminal have no place in Stillroom, in any version
        (1, true) => format!("{}: {kind}{modes}. 1 setting left out", t.name),
        (n, true) => format!("{}: {kind}{modes}. {n} settings left out", t.name),
    }
}

/// A theme as a file holds it: the keys an import keeps, those with a value.
fn config_value(c: &ThemeConfig) -> Value {
    let mut v = serde_json::to_value(c).unwrap_or_default();
    if let Value::Object(o) = &mut v {
        o.retain(|k, v| THEME_KEYS.contains(&k.as_str()) && !v.is_null());
        if let Some(Value::Object(colours)) = o.get_mut("colors") {
            colours.retain(|_, v| !v.is_null());
        }
    }
    v
}

fn set_value(name: &str, light: Option<&ThemeConfig>, dark: Option<&ThemeConfig>) -> Value {
    let themes: Vec<Value> = [light, dark].into_iter().flatten().map(config_value).collect();
    json!({ "name": name, "themes": themes })
}

/// Where the accent goes in a theme file, as `look::apply` sets it on the theme: each key and which of the accent's
/// steps it takes (0 fill, 1 hover, 2 pressed, 3 the text on it; 4 the fill at 30 %, the selection).
const ACCENT_KEYS: [(&str, usize); 20] = [
    ("primary.background", 0),
    ("primary.hover.background", 1),
    ("primary.active.background", 2),
    ("primary.foreground", 3),
    ("button.primary.background", 0),
    ("button.primary.hover.background", 1),
    ("button.primary.active.background", 2),
    ("button.primary.foreground", 3),
    ("sidebar.primary.background", 0),
    ("sidebar.primary.foreground", 3),
    ("link", 0),
    ("link.hover", 1),
    ("link.active", 2),
    ("ring", 0),
    ("slider.background", 0),
    ("slider.thumb.background", 3),
    ("progress.bar.background", 0),
    ("caret", 0),
    ("drag.border", 0),
    ("selection.background", 4),
];

/// The current look as a gpui-kit theme file: our light and dark (or the imported pair) with the accent and fonts in.
#[must_use]
pub fn export(look: &Look, cx: &App) -> String {
    let imported = look.theme_id.as_deref().and_then(|id| find(cx, id));
    let name = imported.map_or(OWN_NAME, |t| t.name.as_str());
    let themes: Vec<Value> = [ThemeMode::Light, ThemeMode::Dark]
        .into_iter()
        .filter_map(|mode| {
            let mine = imported.and_then(|t| {
                if mode.is_dark() {
                    t.dark.clone()
                } else {
                    t.light.clone()
                }
            });
            let mut c = mine.or_else(|| look::own_theme(mode, cx))?;
            c.font_size = Some(f32::from(look.rem()));
            if let Some(f) = &look.font {
                c.font_family = Some(f.clone().into());
            }
            let mut v = config_value(&c);
            let [fill, hover, active, on] = look::accent_steps(look, mode);
            let steps = [fill, hover, active, on, fill.opacity(0.3)];
            for (key, step) in ACCENT_KEYS {
                v["colors"][key] = look::to_hex(steps[step]).into();
            }
            Some(v)
        })
        .collect();
    serde_json::to_string_pretty(&json!({ "name": name, "themes": themes })).unwrap_or_default()
}

/// The imported themes of the library open now, which `look::apply` reads; set when a library opens and after each
/// import or removal.
#[derive(Default)]
pub struct Installed(pub Vec<Imported>);

impl gpui_kit::Global for Installed {}

/// The built-in theme or the imported one `id`, when the open library has it.
#[must_use]
pub fn find<'a>(cx: &'a App, id: &str) -> Option<&'a Imported> {
    listed(cx).find(|t| t.id == id)
}

/// What `themes.json` must be to be changed: an object whose `themes`, when there, is a list. Anything else is an
/// error and the file is never replaced (the owner's imports may be all that is left of them).
fn shaped(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|o| o.get("themes").is_none_or(Value::is_array))
}

/// `themes.json`'s list of entries (`{"id", "name", "set"}`); missing is empty.
fn entries(v: &Value) -> Vec<Value> {
    v.get("themes").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// `themes.json` through `read_own_json` / `update_own_json` (sealed with a key). Each entry is checked again as it
/// is read, by the one checker; one that doesn't pass (a hand edit) is left out, and left in the file.
pub fn stored(lib: &OpenLibrary) -> Result<Vec<Imported>, LibraryError> {
    let v = lib.read_own_json_strict(FILE, shaped)?.unwrap_or(Value::Null);
    let mut out = Vec::new();
    for e in entries(&v) {
        let (Some(id), Some(name)) = (e["id"].as_str(), e["name"].as_str()) else {
            continue;
        };
        match check_value(&e["set"]) {
            Ok(mut t) if good_name(name) => {
                t.id = id.to_string();
                t.name = name.to_string();
                t.unused_keys = 0;
                out.push(t);
            }
            _ => eprintln!("stillroom: a theme in themes.json didn't check; it is left out"),
        }
    }
    Ok(out)
}

/// `name`, or with " 2", " 3"... after it when Stillroom's own or another import has it (any case); the suffix keeps
/// it within `MAX_NAME`. The built-ins' names are Stillroom's own, never an import's.
fn free_name(name: &str, taken: &[String]) -> String {
    let is_taken = |n: &str| {
        n.eq_ignore_ascii_case(OWN_NAME)
            || BUILTIN.iter().any(|b| b.name.eq_ignore_ascii_case(n))
            || taken.iter().any(|t| t.to_lowercase() == n.to_lowercase())
    };
    if !is_taken(name) {
        return name.to_string();
    }
    // at most MAX_THEMES imports, the built-ins and Stillroom's own can hold a name, so one of these is free
    (2..=MAX_THEMES + BUILTIN_FILES.len() + 2)
        .map(|i| {
            let suffix = format!(" {i}");
            let base: String = name.chars().take(MAX_NAME - suffix.len()).collect();
            format!("{}{suffix}", base.trim_end())
        })
        .find(|n| !is_taken(n))
        .unwrap_or_default()
}

/// Adds `t` to `themes.json` under a new id and a free name; the id it was stored under. Refused when the list holds
/// `MAX_THEMES` already (`is_full`), writing nothing.
pub fn store(lib: &OpenLibrary, t: &Imported) -> Result<String, LibraryError> {
    let full = || LibraryError::BadValue(FULL.into());
    let held = lib.read_own_json_strict(FILE, shaped)?.unwrap_or(Value::Null);
    if entries(&held).len() >= MAX_THEMES {
        return Err(full());
    }
    let mut stored_as = None;
    lib.update_own_json_strict(FILE, shaped, |v| {
        let mut list = entries(v);
        if list.len() >= MAX_THEMES {
            return;
        }
        let names: Vec<String> = list
            .iter()
            .filter_map(|e| e["name"].as_str().map(String::from))
            .collect();
        let ids: Vec<&str> = list.iter().filter_map(|e| e["id"].as_str()).collect();
        let id = std::iter::repeat_with(|| format!("{:08x}", rand::random::<u32>()))
            .find(|id| !ids.contains(&id.as_str()))
            .unwrap_or_default();
        let name = free_name(&t.name, &names);
        let set = set_value(&name, t.light.as_ref(), t.dark.as_ref());
        list.push(json!({ "id": id, "name": name, "set": set }));
        v["themes"] = Value::Array(list);
        stored_as = Some(id);
    })?;
    stored_as.ok_or_else(full)
}

/// Whether `store` refused because the list is full.
#[must_use]
pub fn is_full(e: &LibraryError) -> bool {
    matches!(e, LibraryError::BadValue(v) if v == FULL)
}

/// Takes the imported theme `id` out of `themes.json`; the rest stay as they are.
pub fn remove(lib: &OpenLibrary, id: &str) -> Result<(), LibraryError> {
    lib.update_own_json_strict(FILE, shaped, |v| {
        let mut list = entries(v);
        list.retain(|e| e["id"].as_str() != Some(id));
        v["themes"] = Value::Array(list);
    })
}

/// The Theme row's state, kept while Settings shows it: the select, a file being previewed, a question or a message.
pub struct ThemeSection {
    app: WeakEntity<StillroomApp>,
    lib: Weak<OpenLibrary>,
    pub select: Entity<SelectState<Vec<Choice>>>,
    preview: Option<Imported>,
    message: Option<SharedString>,
    asking_remove: bool,
    _watch: Subscription,
}

/// Tests: the Theme row's select, which a test drives by its event.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub struct SelectHandle(pub Entity<SelectState<Vec<Choice>>>);
#[cfg(feature = "test-support")]
impl gpui_kit::Global for SelectHandle {}

/// A row of the Theme select: the name it shows and the id it picks ("" for Stillroom's own). By id, since two rows
/// can share a name: an import stored before the built-ins came, named like one of them.
#[derive(Clone)]
pub struct Choice {
    name: SharedString,
    id: SharedString,
}

impl gpui_kit::component::select::SelectItem for Choice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &SharedString {
        &self.id
    }
}

/// The select's rows: Stillroom's own, the built-ins, then the imports.
fn names(cx: &App) -> Vec<Choice> {
    std::iter::once(Choice {
        name: OWN_NAME.into(),
        id: SharedString::default(),
    })
    .chain(listed(cx).map(|t| Choice {
        name: t.name.clone().into(),
        id: t.id.clone().into(),
    }))
    .collect()
}

/// Where the look's theme is in the select (Stillroom's own for none, or one that's gone).
fn chosen_at(look: &Look, cx: &App) -> usize {
    look.theme_id
        .as_deref()
        .and_then(|id| listed(cx).position(|t| t.id == id))
        .map_or(0, |i| i + 1)
}

/// Tests: the theme file the next Import… answers with, for the offscreen smoke, whose platform has no picker.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static PICK_FILE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn file_prompt(cx: &mut App) -> impl std::future::Future<Output = Option<PathBuf>> + use<> {
    #[cfg(feature = "test-support")]
    let hooked = PICK_FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    #[cfg(not(feature = "test-support"))]
    let hooked: Option<PathBuf> = None;
    let picked = hooked.is_none().then(|| {
        cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import this theme".into()),
        })
    });
    async move {
        match picked {
            Some(p) => p.await.ok()?.ok()??.pop(),
            None => hooked,
        }
    }
}

/// The one mode a theme has, when it has only one.
fn only_mode(t: &Imported) -> Option<ThemePref> {
    match (t.light.is_some(), t.dark.is_some()) {
        (true, false) => Some(ThemePref::Light),
        (false, true) => Some(ThemePref::Dark),
        _ => None,
    }
}

impl ThemeSection {
    fn new(app: &StillroomApp, weak: WeakEntity<StillroomApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let at = chosen_at(&app.prefs.appearance, cx);
        let select = cx.new(|cx| SelectState::new(names(cx), Some(IndexPath::new(at)), window, cx));
        let watch = cx.subscribe(&select, |s: &mut Self, _, e: &SelectEvent<Vec<Choice>>, cx| {
            if let SelectEvent::Confirm(Some(id)) = e {
                let id = listed(cx).find(|t| t.id == id.as_ref()).map(|t| t.id.clone());
                s.message = None;
                s.asking_remove = false;
                // a theme with one mode is drawn in it, as Use does
                let mode = listed(cx).find(|t| Some(&t.id) == id.as_ref()).and_then(only_mode);
                s.set_theme(id, mode, cx);
            }
        });
        #[cfg(feature = "test-support")]
        cx.set_global(SelectHandle(select.clone()));
        ThemeSection {
            app: weak,
            lib: app.library.as_ref().map_or_else(Weak::new, Arc::downgrade),
            select,
            preview: None,
            message: None,
            asking_remove: false,
            _watch: watch,
        }
    }

    /// Draws in theme `id` (none: Stillroom's own), with `mode` when the theme has only that one, and saves it.
    fn set_theme(&self, id: Option<String>, mode: Option<ThemePref>, cx: &mut App) {
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |app, cx| {
                let mut look = app.prefs.appearance.clone();
                look.theme_id = id;
                if let Some(mode) = mode {
                    look.theme = mode;
                }
                app.set_look(look, cx);
            });
        }
    }

    /// The imports changed: the global, the select's list and choice, then the look.
    fn installed(
        &mut self,
        list: Vec<Imported>,
        id: Option<String>,
        mode: Option<ThemePref>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.set_global(Installed(list));
        let at = id
            .as_deref()
            .and_then(|id| listed(cx).position(|t| t.id == id))
            .map_or(0, |i| i + 1);
        let names = names(cx);
        self.select.update(cx, |s, cx| {
            s.set_items(names, window, cx);
            s.set_selected_index(Some(IndexPath::new(at)), window, cx);
        });
        self.set_theme(id, mode, cx);
        cx.notify();
    }

    /// **Import…**: a file, read and checked off the UI thread, then previewed.
    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.message = None;
        self.preview = None;
        self.asking_remove = false;
        let picked = file_prompt(cx);
        cx.spawn_in(
            window,
            async move |this: WeakEntity<Self>, cx: &mut AsyncWindowContext| {
                let Some(path) = picked.await else { return };
                let got = cx.background_spawn(async move { read_file(&path) }).await;
                let _ = this.update(cx, |s, cx| {
                    match got {
                        Ok(t) => s.preview = Some(t),
                        Err(e) => s.message = Some(e.words().into()),
                    }
                    cx.notify();
                });
            },
        )
        .detach();
        cx.notify();
    }

    /// **Use**: kept in `themes.json`, then drawn. A theme with one mode is drawn in it.
    fn use_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(t), Some(lib)) = (self.preview.take(), self.lib.upgrade()) else {
            return;
        };
        let mode = only_mode(&t);
        cx.spawn_in(
            window,
            async move |this: WeakEntity<Self>, cx: &mut AsyncWindowContext| {
                let got = cx
                    .background_spawn(async move { store(&lib, &t).and_then(|id| Ok((id, stored(&lib)?))) })
                    .await;
                let _ = this.update_in(cx, |s, window, cx| match got {
                    Ok((id, list)) => s.installed(list, Some(id), mode, window, cx),
                    Err(e) => {
                        s.message = Some(if is_full(&e) {
                            ThemeError::Full.words().into()
                        } else {
                            format!("Couldn't keep the theme: {}", crate::backup_settings::plain(&e)).into()
                        });
                        cx.notify();
                    }
                });
            },
        )
        .detach();
        cx.notify();
    }

    /// **Remove**, answered: out of `themes.json`, and the look back to Stillroom's own.
    fn remove_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asking_remove = false;
        let id = self
            .app
            .upgrade()
            .and_then(|a| a.read(cx).prefs.appearance.theme_id.clone());
        let (Some(id), Some(lib)) = (id, self.lib.upgrade()) else {
            return cx.notify();
        };
        cx.spawn_in(
            window,
            async move |this: WeakEntity<Self>, cx: &mut AsyncWindowContext| {
                let got = cx
                    .background_spawn(async move { remove(&lib, &id).and_then(|()| stored(&lib)) })
                    .await;
                let _ = this.update_in(cx, |s, window, cx| match got {
                    Ok(list) => s.installed(list, None, None, window, cx),
                    Err(e) => {
                        s.message =
                            Some(format!("Couldn't remove the theme: {}", crate::backup_settings::plain(&e)).into());
                        cx.notify();
                    }
                });
            },
        )
        .detach();
        cx.notify();
    }

    /// **Export…**: where to, then the look written there as a theme file, plain (colours and fonts only).
    fn export_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.message = None;
        let Some(app) = self.app.upgrade() else { return };
        let app = app.read(cx);
        let text = export(&app.prefs.appearance, cx);
        let home = PathBuf::from((app.env)("HOME").unwrap_or_default());
        let lib = app.library.clone();
        let picked = cx.prompt_for_new_path(&home, Some("stillroom-theme.json"));
        cx.spawn_in(
            window,
            async move |this: WeakEntity<Self>, cx: &mut AsyncWindowContext| {
                let Some(path) = picked.await.ok().and_then(Result::ok).flatten() else {
                    return;
                };
                let written = cx
                    .background_spawn(async move {
                        // plain copies never land among the library's own files, or over one
                        if lib.as_ref().is_some_and(|l| l.holds(&path)) {
                            return Err(stillroom_core::export::INSIDE_LIBRARY.to_string());
                        }
                        stillroom_core::stored::write_stored(&path, text.as_bytes(), None).map_err(|_| String::new())
                    })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    s.message = Some(match written {
                        Ok(()) => "Saved the theme to the file you chose.".into(),
                        Err(why) if !why.is_empty() => format!("Not saved: {why}.").into(),
                        Err(_) => "Couldn't save the theme there.".into(),
                    });
                    cx.notify();
                });
            },
        )
        .detach();
    }
}

fn on(
    state: &Entity<ThemeSection>,
    f: impl Fn(&mut ThemeSection, &mut Window, &mut Context<ThemeSection>) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, window, cx| state.update(cx, |s, cx| f(s, window, cx))
}

/// Settings › Appearance's Theme row (the select, **Import…**, **Export…**, **Remove**), and under it a preview, a
/// question or a message when there is one.
#[allow(clippy::too_many_lines)] // one row, then each panel under it
pub fn rows(app: &StillroomApp, window: &mut Window, cx: &mut Context<StillroomApp>) -> Vec<AnyElement> {
    let weak = cx.weak_entity();
    let state = window.use_keyed_state("theme-state", cx, |window, cx| ThemeSection::new(app, weak, window, cx));
    let s = state.read(cx);
    // a built-in is chosen, not kept: nothing of it to remove
    let imported = chosen_at(&app.prefs.appearance, cx) > BUILTIN.len();
    let controls = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .id("settings-theme-file")
                .test_support()
                .w(rems(11.))
                .child(crate::chrome::select("theme-file", "Theme", Select::new(&s.select))),
        )
        .child(anchor(
            "theme-import",
            Button::new("theme-import")
                .label("Import…")
                .outline()
                .disabled(app.library.is_none())
                .on_click(on(&state, ThemeSection::import)),
        ))
        .child(
            crate::chrome::button("theme-export", crate::qa::Kind::Button)
                .label("Export…")
                .outline()
                .on_click(on(&state, ThemeSection::export_to)),
        )
        .when(imported, |d| {
            d.child(
                Button::new("theme-remove")
                    .label("Remove")
                    .outline()
                    .on_click(on(&state, |s, _, cx| {
                        s.asking_remove = true;
                        s.message = None;
                        cx.notify();
                    })),
            )
        });
    let mut rows = vec![
        list_row("row-Theme", cx)
            .child("Theme".test_text("Theme"))
            .child(controls)
            .into_any_element(),
    ];
    let panel = |id: &'static str, text: String, buttons: Vec<Button>, cx: &App| {
        div()
            .id(id)
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .child(crate::chrome::text(text))
            .child(button_row(buttons))
            .bg(cx.theme().secondary)
            .into_any_element()
    };
    if let Some(t) = &s.preview {
        rows.push(panel(
            "theme-preview",
            summary(t),
            vec![
                Button::new("theme-cancel")
                    .label("Cancel")
                    .ghost()
                    .on_click(on(&state, |s, _, cx| {
                        s.preview = None;
                        cx.notify();
                    })),
                Button::new("theme-use")
                    .label("Use")
                    .primary()
                    .on_click(on(&state, ThemeSection::use_preview)),
            ],
            cx,
        ));
    } else if s.asking_remove && imported {
        let name = names(cx)
            .get(chosen_at(&app.prefs.appearance, cx))
            .map_or_else(SharedString::default, |c| c.name.clone());
        rows.push(panel(
            "theme-remove-ask",
            format!("Remove “{name}”? The look goes back to Stillroom's own."),
            vec![
                Button::new("theme-remove-cancel")
                    .label("Cancel")
                    .ghost()
                    .on_click(on(&state, |s, _, cx| {
                        s.asking_remove = false;
                        cx.notify();
                    })),
                Button::new("theme-remove-yes")
                    .label("Remove")
                    .danger()
                    .on_click(on(&state, ThemeSection::remove_chosen)),
            ],
            cx,
        ));
    }
    if let Some(m) = s.message.clone() {
        rows.push(
            div()
                .id("theme-message")
                .test_support()
                .px_4()
                .py_2()
                .child(meta(m, cx))
                .into_any_element(),
        );
    }
    rows
}

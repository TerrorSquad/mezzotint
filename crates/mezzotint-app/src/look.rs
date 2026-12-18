//! The appearance settings (theme, accent, text size, density, thumbnail size, grid layout), the sizes and colours they give, and
//! applying them to the window. The neutral palette lives in `assets/theme.json`; the accent and the text size are
//! set over it, so nine accents need no nine theme files.

// colours are written as their #rrggbb, as the design doc names them
#![allow(clippy::unreadable_literal)]

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeConfig, ThemeMode, ThemeSet};
use gpui_kit::{App, Hsla, Pixels, Rgba, SharedString, TextSystem, WindowAppearance, font, px, rgb};
use serde::{Deserialize, Serialize};
use std::rc::Rc;

pub mod contrast;
pub use contrast::CONTRAST_PAIRS;

const THEME_FILE: &str = include_str!("../assets/theme.json");
pub const LIGHT: &str = "Mezzotint Light";
pub const DARK: &str = "Mezzotint Dark";

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    #[default]
    Blue,
    Teal,
    Green,
    Amber,
    Orange,
    Red,
    Pink,
    Purple,
    Slate,
    Graphite,
}

impl Accent {
    /// libadwaita's nine, then Graphite for no colour at all.
    pub const ALL: [Accent; 10] = [
        Accent::Blue,
        Accent::Teal,
        Accent::Green,
        Accent::Amber,
        Accent::Orange,
        Accent::Red,
        Accent::Pink,
        Accent::Purple,
        Accent::Slate,
        Accent::Graphite,
    ];

    /// The word `prefs.json` holds, and the swatch's id.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Accent::Blue => "blue",
            Accent::Teal => "teal",
            Accent::Green => "green",
            Accent::Amber => "amber",
            Accent::Orange => "orange",
            Accent::Red => "red",
            Accent::Pink => "pink",
            Accent::Purple => "purple",
            Accent::Slate => "slate",
            Accent::Graphite => "graphite",
        }
    }
}

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Small,
    #[default]
    Default,
    Large,
    Larger,
}

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Compact,
    #[default]
    Comfortable,
}

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThumbSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// The `appearance` object in `prefs.json`.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Look {
    pub theme: ThemePref,
    pub accent: Accent,
    pub text_size: TextSize,
    pub density: Density,
    pub thumb_size: ThumbSize,
    /// An installed font family for the interface; none is the system's own UI font.
    pub font: Option<String>,
    /// Any accent colour, as "#rrggbb", over the preset `accent` while set (and it parses).
    pub accent_custom: Option<String>,
    /// An imported theme (`themes.json`); none, or one that's gone, is Mezzotint's own.
    pub theme_id: Option<String>,
    /// The picture grids' layout, where a gallery has none of its own (`views.json`).
    pub layout: crate::grid_layout::Layout,
    /// The whole window's zoom, on top of the text size (`app.zoom_in` and its kin).
    pub zoom: Zoom,
    /// **Play animations in grids**: on hover or always (`moving`).
    pub grid_animations: crate::moving::GridPlay,
    /// **Rotate covers**: each gallery on screen shows its pictures in turn, memory only (`moving`).
    pub rotate_covers: bool,
    /// **Flat look**: the chrome without the warmer look's accent glow, dialog band and rounder lists (`warmth`).
    pub flat: bool,
}

/// The window's zoom in whole percent, 50 to 200 in steps of 10. Saved as a factor (`1.1`); a value that is missing,
/// not a number or out of range reads as 100 %.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Zoom(u16);

impl Zoom {
    pub const MIN: u16 = 50;
    pub const MAX: u16 = 200;
    const STEP: u16 = 10;

    /// The zoom at `percent`, rounded to a step and held in range.
    #[must_use]
    pub fn percent(percent: u16) -> Self {
        let stepped = (percent + Self::STEP / 2) / Self::STEP * Self::STEP;
        Self(stepped.clamp(Self::MIN, Self::MAX))
    }

    #[must_use]
    pub fn get(self) -> u16 {
        self.0
    }

    #[must_use]
    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.
    }

    /// The zoom drawn in a window `width` px wide, with `base` the rem at 100 %. Zooming in never makes the rem
    /// bigger than Larger text's in the smallest window (17 px at 1024 px, where `toolbar_fits_full` holds every
    /// bar), scaled to this width, so no toolbar is pushed off screen; a window that narrow already, or a zoom out,
    /// is drawn as asked. A wider window gives the zoom back.
    #[must_use]
    pub fn fitted(self, base: f32, width: f32) -> Self {
        if self.0 <= 100 || base <= 0. {
            return self;
        }
        let most = (FIT_REM * width / FIT_WIDTH).max(base);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // between 100 and the asked zoom
        let percent = ((most / base * 100.).floor() as u16).clamp(100, self.0);
        Self(percent)
    }

    #[must_use]
    pub fn zoomed_in(self) -> Self {
        Self::percent(self.0 + Self::STEP)
    }

    #[must_use]
    pub fn zoomed_out(self) -> Self {
        Self::percent(self.0.saturating_sub(Self::STEP))
    }
}

/// Larger text's rem in the smallest window: the widest text every toolbar is held to fit.
const FIT_REM: f32 = 17.;
const FIT_WIDTH: f32 = 1024.;

impl Default for Zoom {
    fn default() -> Self {
        Self(100)
    }
}

impl Serialize for Zoom {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_f64(f64::from(self.0) / 100.)
    }
}

impl<'de> Deserialize<'de> for Zoom {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // lenient: anything but a factor in range is the default, never an error that loses the rest of the look
        let value = serde_json::Value::deserialize(d)?;
        let percent = value.as_f64().map(|f| (f * 100.).round()).filter(|p| p.is_finite());
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked to be 50..=200 first
        Ok(match percent {
            Some(p) if (f64::from(Self::MIN)..=f64::from(Self::MAX)).contains(&p) => Self::percent(p as u16),
            _ => Self::default(),
        })
    }
}

// a global, so the grids read their geometry without it being threaded through every constructor
impl gpui_kit::Global for Look {}

/// Grid and chrome geometry from density and thumbnail size. Text size is the rem and changes none of these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub nav_row: Pixels,
    pub toolbar: Pixels,
    pub tile_gap: Pixels,
    pub card_gap: Pixels,
    pub row_pad_y: Pixels,
    /// A picture tile's target width.
    pub tile: f32,
    pub card_width: f32,
    pub card_thumb: f32,
}

impl Look {
    /// The mode to draw in: System is whatever the window reports now.
    #[must_use]
    pub fn mode(&self, system: WindowAppearance) -> ThemeMode {
        match self.theme {
            ThemePref::System => system.into(),
            ThemePref::Light => ThemeMode::Light,
            ThemePref::Dark => ThemeMode::Dark,
        }
    }

    #[must_use]
    pub fn rem(&self) -> Pixels {
        let text: f32 = match self.text_size {
            TextSize::Small => 13.,
            TextSize::Default => 14.,
            TextSize::Large => 15.,
            TextSize::Larger => 17.,
        };
        // zoom scales every rem in the window, text size's included
        px(text * self.zoom.factor())
    }

    #[must_use]
    pub fn metrics(&self) -> Metrics {
        let compact = self.density == Density::Compact;
        // zoom scales the chrome's geometry with the rem, so a zoomed toolbar still holds its zoomed buttons
        let z = self.zoom.factor();
        let pick = |c: f32, comfortable: f32| px((if compact { c } else { comfortable } * z).round());
        let (tile, card_width) = match self.thumb_size {
            ThumbSize::Small => (140., 200.),
            ThumbSize::Medium => (200., 260.),
            ThumbSize::Large => (280., 340.),
        };
        let (tile, card_width) = ((tile * z).round(), (card_width * z).round());
        Metrics {
            nav_row: pick(28., 32.),
            toolbar: pick(40., 48.),
            tile_gap: pick(2., 6.),
            card_gap: pick(12., 20.),
            row_pad_y: pick(6., 10.),
            tile,
            card_width,
            card_thumb: (card_width * 0.69).round(),
        }
    }
}

/// A gallery card row's fixed height: the thumbnail, the name's line (1.5 × the 1 rem body) and the meta line (1.5 ×
/// the 0.875 rem meta) with the card's two `gap_2` (0.5 rem) between the three, then the gap to the next row. Pure,
/// so the virtual list's row height follows text size. One gap short, the title (which clips) gave up the
/// difference and lost its descenders.
#[must_use]
pub fn card_row_height(m: &Metrics, rem: Pixels) -> f32 {
    let rem = f32::from(rem);
    let (name, meta, gap) = (rem * 1.5, rem * 0.875 * 1.5, rem * 0.5);
    (m.card_thumb + 2. * gap + name + meta + f32::from(m.card_gap)).ceil()
}

/// A gallery card's thumbnail height for the card as drawn: the cards stretch to fill their row (`cols` of them, with
/// `gap` between and at both ends of a `list_width` row), and the thumbnail keeps 0.69 of the real width, so a wide
/// card never shows a short strip of picture. Before the list's width is known, the table's.
#[must_use]
pub fn card_thumb(m: &Metrics, list_width: Option<f32>, cols: usize) -> f32 {
    let gap = f32::from(m.card_gap);
    #[allow(clippy::cast_precision_loss)] // a handful of columns
    let card = list_width.map(|w| (w - gap * (cols as f32 + 1.)) / cols.max(1) as f32);
    card.filter(|c| c.is_finite() && *c > 0.)
        .map_or(m.card_thumb, |c| (c * 0.69).round())
}

const WHITE: u32 = 0xffffff;
const BLACK: u32 = 0x000000;
const INK: u32 = 0x18181b;
const PAPER: u32 = 0xececf1;

/// WCAG's bar for normal text: the text on an accent fill (a primary button's label) holds it.
pub const TEXT_CONTRAST: f32 = 4.5;

/// The accent's fill and the colour of text on it, the text at 4.5:1 or better. Light mode takes the accent's hex,
/// darkened until white text holds; dark mode lightens it 12 % toward white (so it holds 3:1 on the dark background),
/// takes whichever of white and ink reads better on it, and lightens further if neither holds yet. Graphite is the
/// theme's own foreground and background, for no colour at all.
#[must_use]
pub fn accent(accent: Accent, mode: ThemeMode) -> (Hsla, Hsla) {
    let dark = mode.is_dark();
    let hex = match accent {
        Accent::Blue => 0x3584e4,
        Accent::Teal => 0x2190a4,
        Accent::Green => 0x3a944a,
        Accent::Amber => 0xc88800,
        Accent::Orange => 0xed5b00,
        Accent::Red => 0xe62d42,
        Accent::Pink => 0xd56199,
        Accent::Purple => 0x9141ac,
        Accent::Slate => 0x6f8396,
        Accent::Graphite if dark => return (rgb(PAPER).into(), rgb(INK).into()),
        Accent::Graphite => return (rgb(INK).into(), rgb(WHITE).into()),
    };
    let (white, ink) = (rgb(WHITE), rgb(INK));
    let mut fill = rgb(hex);
    // in 2 % steps; the last step (pure white or black) always holds, so the loop always returns
    for step in 0..=50u8 {
        let t = f32::from(step) * 0.02;
        if dark {
            fill = mix(rgb(hex), rgb(WHITE), (0.12 + t).min(1.));
            let on = if contrast(white, fill) >= contrast(ink, fill) {
                white
            } else {
                ink
            };
            if contrast(on, fill) >= TEXT_CONTRAST {
                return (fill.into(), on.into());
            }
        } else {
            fill = mix(rgb(hex), rgb(BLACK), t);
            if contrast(white, fill) >= TEXT_CONTRAST {
                return (fill.into(), white.into());
            }
        }
    }
    (fill.into(), if dark { ink } else { white }.into())
}

/// A "#rrggbb" colour (a custom accent as saved): exactly six hex digits after the `#`, nothing else.
#[must_use]
pub fn parse_hex(s: &str) -> Option<Hsla> {
    let hex = s
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    u32::from_str_radix(hex, 16).ok().map(|v| rgb(v).into())
}

/// A colour as a theme file writes it: "#rrggbb", with the alpha after ("#rrggbbaa") when it isn't opaque.
#[must_use]
pub fn to_hex(c: Hsla) -> String {
    let c = c.to_rgb();
    // clamped into 0..=255 first, so the cast neither truncates nor wraps
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let (red, green, blue, alpha) = (byte(c.r), byte(c.g), byte(c.b), byte(c.a));
    if alpha == 255 {
        format!("#{red:02x}{green:02x}{blue:02x}")
    } else {
        format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}")
    }
}

/// A custom accent: the fill as picked, except in dark mode (the viewer's stage is dark whatever the theme) where a
/// fill under 3:1 on the stage is lightened toward white until it holds it; the text on it near-white or near-black,
/// whichever contrasts more. White and ink are the near pair; a mid-tone fill neither of them holds 4.5:1 on takes
/// black, which always does there.
#[must_use]
pub fn custom_accent(fill: Hsla, mode: ThemeMode) -> (Hsla, Hsla) {
    let picked = Rgba { a: 1., ..fill.to_rgb() };
    let mut f = picked;
    if mode.is_dark() {
        let stage = STAGE.to_rgb();
        let mut t = 0.;
        while contrast(f, stage) < 3. && t < 1. {
            t += 0.05;
            f = Rgba {
                r: picked.r + (1. - picked.r) * t,
                g: picked.g + (1. - picked.g) * t,
                b: picked.b + (1. - picked.b) * t,
                a: 1.,
            };
        }
    }
    let best = |a: Rgba, b: Rgba| if contrast(a, f) >= contrast(b, f) { a } else { b };
    let near = best(rgb(WHITE), rgb(INK));
    let on = if contrast(near, f) >= TEXT_CONTRAST {
        near
    } else {
        best(rgb(WHITE), rgb(BLACK))
    };
    (f.into(), on.into())
}

/// The look's accent in `mode`: its custom colour while that parses, else its preset.
#[must_use]
pub fn look_accent(look: &Look, mode: ThemeMode) -> (Hsla, Hsla) {
    match look.accent_custom.as_deref().and_then(parse_hex) {
        Some(fill) => custom_accent(fill, mode),
        None => accent(look.accent, mode),
    }
}

/// The accent's four colours as the theme takes them: the fill, its hover and pressed steps (12 % and 20 % toward
/// the text on it), and that text.
#[must_use]
pub fn accent_steps(look: &Look, mode: ThemeMode) -> [Hsla; 4] {
    let (fill, on) = look_accent(look, mode);
    let hover = mix(fill.to_rgb(), on.to_rgb(), 0.12).into();
    let active = mix(fill.to_rgb(), on.to_rgb(), 0.2).into();
    [fill, hover, active, on]
}

/// WCAG's contrast ratio between two colours (1 to 21).
#[must_use]
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let luminance = |c: Rgba| {
        let lin = |v: f32| {
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// A text field's edge as drawn: `border` (laid over `surfaces[0]`, the page, when see-through) moved toward
/// `toward` (the theme's text colour) in 5 % steps until it holds 3:1 on every one of `surfaces` (ADR 0028). Mezzotint's
/// own themes already hold it, so only an imported theme's faint edge changes; it is never refused for it.
#[must_use]
pub fn field_border(border: Rgba, surfaces: &[Rgba], toward: Rgba) -> Rgba {
    let page = surfaces.first().copied().unwrap_or(toward);
    let solid = if border.a >= 1. {
        border
    } else {
        mix(page, Rgba { a: 1., ..border }, border.a.max(0.))
    };
    let holds = |c: Rgba| surfaces.iter().all(|s| contrast(c, *s) >= 3.);
    if holds(solid) {
        return solid;
    }
    (1..=20u8)
        .map(|step| mix(solid, toward, f32::from(step) * 0.05))
        .find(|c| holds(*c))
        .unwrap_or(toward)
}

/// The keyboard focus's 1 px line: the accent `fill` moved toward `toward` (the theme's text colour) in 5 % steps until
/// it holds 3:1 on every one of `surfaces` and `edges`. gpui-kit shows a bordered control's focus by turning its edge
/// to the ring colour, so the ring has to stand 3:1 apart from what that edge showed before, not only from the page
/// (WCAG 1.4.11, `focus_visible`): a field's edge as drawn, and an off switch's track, which shows through the
/// track's clear edge. A mid-tone accent beside a 3:1 field edge (ADR 0028) does not, and goes a deeper shade in
/// light, a paler one in dark. An accent that already holds (Graphite) is left as it is.
#[must_use]
pub fn focus_line(fill: Rgba, edges: &[Rgba], surfaces: &[Rgba], toward: Rgba) -> Rgba {
    let against: Vec<Rgba> = surfaces.iter().chain(edges).copied().collect();
    field_border(fill, &against, toward)
}

/// `a` moved `t` of the way to `b`, in sRGB.
fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: 1.,
    }
}

// The viewer is a darkroom whatever the theme: these never follow it.
/// `#0e0e10`
pub const STAGE: Hsla = Hsla {
    h: 240. / 360.,
    s: 0.066_666_67,
    l: 0.058_823_53,
    a: 1.,
};
/// `#f2f2f5`
pub const CHROME_FG: Hsla = Hsla {
    h: 240. / 360.,
    s: 0.130_434_8,
    l: 0.954_902,
    a: 1.,
};
/// `#a1a1aa`
pub const CHROME_MUTED: Hsla = Hsla {
    h: 240. / 360.,
    s: 0.050_279_33,
    l: 0.649_019_6,
    a: 1.,
};
/// White at 12 %, under a chrome button on hover.
pub const CHROME_HOVER: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 1.,
    a: 0.12,
};
/// The compare view's split line and its handle: the stage's own light chrome, so it reads on any picture's edge
/// beside the dark stage (the accent can be near-black, as Graphite is).
pub const SPLIT_LINE: Hsla = CHROME_FG;
/// `#1c1c1f`, the viewer's details panel and key list: one opaque step up from the stage.
pub const PANEL: Hsla = Hsla {
    h: 240. / 360.,
    s: 0.050_847_46,
    l: 0.115_686_27,
    a: 1.,
};
/// The scrims behind the overlay bars: black at 60 % at the edge, fading to clear over 96 px.
pub const SCRIM_TOP: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 0.,
    a: 0.6,
};
/// Black at 72 %: the top bar's scrim, solid under the bar's text before it fades.
pub const SCRIM_BAR: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 0.,
    a: 0.72,
};
pub const SCRIM_BOTTOM: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 0.,
    a: 0.,
};

/// The accent on the viewer's stage, which is dark whatever the theme: the chosen accent's dark-mode fill and the text
/// on it, so Graphite in Light (near-black) never vanishes into the near-black stage.
pub fn stage_accent(cx: &App) -> (Hsla, Hsla) {
    look_accent(&current(cx), ThemeMode::Dark)
}

/// Warning-coloured text (not a badge) on a light surface: the theme's warning fill is too pale to read as text on white,
/// so light mode takes a darker amber that holds 4.5:1. Dark mode's warning reads as it is.
pub const WARNING_TEXT_LIGHT: u32 = 0x8f5e00;

#[must_use]
pub fn warning_text(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.is_dark() {
        theme.warning
    } else {
        rgb(WARNING_TEXT_LIGHT).into()
    }
}

/// The 1 px ring round a card or tile under the pointer. In light it takes zinc 400, a step lighter than a field's edge,
/// so a hovered card doesn't read as a text field; in dark the input border.
pub const HOVER_RING_LIGHT: u32 = 0xa1a1aa;

#[must_use]
pub fn hover_ring(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.is_dark() {
        theme.input
    } else {
        rgb(HOVER_RING_LIGHT).into()
    }
}

/// A picture tile's star chip: black at 50 % under a white star, the same in both themes because it sits on the picture.
pub const STAR_CHIP: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 0.,
    a: 0.5,
};
pub const STAR_ON_CHIP: Hsla = Hsla {
    h: 0.,
    s: 0.,
    l: 1.,
    a: 1.,
};

/// Colour labels and rating stars as (light, dark): Tailwind's darker steps on the light surfaces, its 400s on the dark
/// ones and on the viewer's stage, which is dark in both themes. Each is a mark, not text: at least 3:1 on its surface
/// (`label_colours_read`).
pub const LABEL_RED: (u32, u32) = (0xdc2626, 0xf87171);
pub const LABEL_ORANGE: (u32, u32) = (0xc2410c, 0xfb923c);
pub const LABEL_YELLOW: (u32, u32) = (0xa16207, 0xfacc15);
pub const LABEL_GREEN: (u32, u32) = (0x15803d, 0x4ade80);
pub const LABEL_BLUE: (u32, u32) = (0x2563eb, 0x60a5fa);
pub const LABEL_PURPLE: (u32, u32) = (0x9333ea, 0xc084fc);
pub const LABEL_GREY: (u32, u32) = (0x71717a, 0xa1a1aa);
/// A rating's filled stars.
pub const STAR_RATED: (u32, u32) = (0xb45309, 0xfbbf24);

/// A colour label's (light, dark) pair.
#[must_use]
pub fn label_pair(c: mezzotint_core::labels::Colour) -> (u32, u32) {
    use mezzotint_core::labels::Colour;
    match c {
        Colour::Red => LABEL_RED,
        Colour::Orange => LABEL_ORANGE,
        Colour::Yellow => LABEL_YELLOW,
        Colour::Green => LABEL_GREEN,
        Colour::Blue => LABEL_BLUE,
        Colour::Purple => LABEL_PURPLE,
        Colour::Grey => LABEL_GREY,
    }
}

/// One of the pairs above on a dark surface or a light one.
#[must_use]
pub fn mark(pair: (u32, u32), dark: bool) -> Hsla {
    rgb(if dark { pair.1 } else { pair.0 }).into()
}

/// The look in force: the global, or the default when nothing set one (a view built bare in a test).
pub fn current(cx: &App) -> Look {
    cx.try_global::<Look>().cloned().unwrap_or_default()
}

/// Mezzotint's own two themes from `assets/theme.json`, parsed once per app.
struct Own(Rc<ThemeConfig>, Rc<ThemeConfig>);

impl gpui_kit::Global for Own {}

fn own(cx: &mut App) -> Option<(Rc<ThemeConfig>, Rc<ThemeConfig>)> {
    if let Some(Own(light, dark)) = cx.try_global::<Own>() {
        return Some((light.clone(), dark.clone()));
    }
    // a file that doesn't parse fails `theme_json_parses`, so it never ships
    let set: ThemeSet = match serde_json::from_str(THEME_FILE) {
        Ok(set) => set,
        Err(e) => {
            eprintln!("mezzotint: the theme file didn't load: {e}");
            return None;
        }
    };
    let named = |name: &str| set.themes.iter().find(|t| t.name == name).cloned().map(Rc::new);
    let (light, dark) = (named(LIGHT)?, named(DARK)?);
    cx.set_global(Own(light.clone(), dark.clone()));
    Some((light, dark))
}

/// Mezzotint's own theme for `mode`, as its file has it (export writes it, with the accent in).
#[must_use]
pub fn own_theme(mode: ThemeMode, cx: &App) -> Option<ThemeConfig> {
    let name = if mode.is_dark() { DARK } else { LIGHT };
    if let Some(Own(light, dark)) = cx.try_global::<Own>() {
        return Some((**if mode.is_dark() { dark } else { light }).clone());
    }
    let set: ThemeSet = serde_json::from_str(THEME_FILE).ok()?;
    set.themes.into_iter().find(|t| t.name == name)
}

/// Makes the theme's two modes Mezzotint's own, or the imported theme `theme_id`'s for the modes it has (a light-only
/// theme leaves dark Mezzotint's). Safe to call again.
///
/// Not through `ThemeRegistry`: every change to the registry makes gpui-kit reload the mode's theme on the next
/// effect flush, which would wipe the accent and text size `apply` has just set.
fn install(theme_id: Option<&str>, cx: &mut App) {
    let Some((light, dark)) = own(cx) else { return };
    let imported = theme_id.and_then(|id| crate::themes::find(cx, id));
    let (mine_light, mine_dark) = imported.map_or((None, None), |t| (t.light.clone(), t.dark.clone()));
    let theme = Theme::global_mut(cx);
    theme.light_theme = mine_light.map_or(light, Rc::new);
    theme.dark_theme = mine_dark.map_or(dark, Rc::new);
}

/// Words in a family's name that mark it as symbols, not letters: such a family may still map the Latin letters
/// (Symbol draws Greek for them), so its name is the only tell.
const SYMBOL_WORDS: [&str; 7] = ["symbol", "emoji", "dingbat", "wingding", "webding", "icons", "awesome"];

/// Whether installed `family` can draw Latin text, so the interface stays readable in it: not a symbol, emoji or
/// dingbat family, and it has the letters and digits.
pub fn draws_latin(text: &TextSystem, family: &str) -> bool {
    let lower = family.to_lowercase();
    if SYMBOL_WORDS.iter().any(|w| lower.contains(w)) {
        return false;
    }
    let id = text.resolve_font(&font(family.to_string()));
    "AZaz09"
        .chars()
        .all(|c| text.typographic_bounds(id, px(16.), c).is_ok())
}

/// Whether a chosen family may be applied: installed (resolving would quietly fall back for one that isn't, or that
/// was chosen on another machine) and able to draw Latin text. Otherwise the system font stays.
pub fn usable_font(text: &TextSystem, family: &str) -> bool {
    text.all_font_names().iter().any(|f| f == family) && draws_latin(text, family)
}

/// The interface's family when nothing usable is chosen: GPUI's virtual system font, which gpui-kit names as the
/// installed family it lands on.
const SYSTEM_UI_FONT: &str = ".SystemUIFont";

/// Draws the window in `look`, with `system` the window's appearance (what System follows).
pub fn apply(look: Look, system: WindowAppearance, cx: &mut App) {
    install(look.theme_id.as_deref(), cx);
    let text = cx.text_system().clone();
    let mode = look.mode(system);
    Theme::change(mode, None, cx);
    // the chosen family, else the theme file's (an imported one may name one), each only if it can draw the interface
    let theme = Theme::global(cx);
    let file_font = if mode.is_dark() {
        &theme.dark_theme
    } else {
        &theme.light_theme
    }
    .font_family
    .clone();
    let usable = |f: &&str| usable_font(&text, f);
    let font: SharedString = look
        .font
        .as_deref()
        .filter(usable)
        .or(file_font.as_deref().filter(usable))
        .map_or_else(|| SYSTEM_UI_FONT.into(), SharedString::from);
    // gpui-kit's order: the mode switch loads the theme file's colours, so the accent goes on after it
    let [fill, hover, active, on] = accent_steps(&look, mode);
    Theme::update(cx, |t| {
        (t.primary, t.primary_hover, t.primary_active, t.primary_foreground) = (fill, hover, active, on);
        (
            t.button_primary,
            t.button_primary_hover,
            t.button_primary_active,
            t.button_primary_foreground,
        ) = (fill, hover, active, on);
        (t.sidebar_primary, t.sidebar_primary_foreground) = (fill, on);
        (t.link, t.link_hover, t.link_active) = (fill, hover, active);
        (
            t.ring,
            t.slider_bar,
            t.slider_thumb,
            t.progress_bar,
            t.caret,
            t.drag_border,
        ) = (fill, fill, on, fill, fill, fill);
        // `switch` is the off track: an on switch is drawn in `primary` already
        t.selection = fill.opacity(0.3);
        // gpui-kit's focus ring is the ring colour at a fraction of its opacity, which lands under 3:1 on the
        // backgrounds (WCAG 1.4.11, `focus_visible`); off, its controls draw a 1 px line in the full ring colour (a
        // bordered one turns its edge to it), held 3:1 from the field edge below
        t.focus_ring = false;
        t.font_size = look.rem();
        t.radius = px(6.);
        t.radius_lg = px(10.);
        // a field's edge holds 3:1 on every surface a field sits on, whatever theme was imported (ADR 0028)
        let surfaces = [t.background, t.secondary, t.popover, t.muted].map(Hsla::to_rgb);
        t.input = field_border(t.input.to_rgb(), &surfaces, t.foreground.to_rgb()).into();
        // the focus line, set above in the accent, stands 3:1 apart from that edge and an off switch's track too
        // (`focus_line`); a see-through track as it lands on the page
        let track = t.background.blend(t.switch).to_rgb();
        t.ring = focus_line(
            fill.to_rgb(),
            &[t.input.to_rgb(), track],
            &surfaces,
            t.foreground.to_rgb(),
        )
        .into();
        // set every time, so going back to the system font undoes a family set before (gpui-kit then names the
        // installed family the system font lands on)
        t.font_family = font;
    });
    cx.set_global(look);
}

/// The details panel's histogram (ADR 0024), on the panel's own dark: the three colour channels as translucent
/// fills over a pale luminance silhouette.
pub const HIST_RED: Hsla = Hsla {
    h: 0.0,
    s: 0.85,
    l: 0.6,
    a: 0.55,
};
pub const HIST_GREEN: Hsla = Hsla {
    h: 120. / 360.,
    s: 0.7,
    l: 0.5,
    a: 0.55,
};
pub const HIST_BLUE: Hsla = Hsla {
    h: 220. / 360.,
    s: 0.85,
    l: 0.6,
    a: 0.55,
};
pub const HIST_LUMA: Hsla = Hsla {
    h: 240. / 360.,
    s: 0.05,
    l: 0.75,
    a: 0.35,
};

#[cfg(test)]
mod tests {
    /// The zoom keys step by 10 % and stop at 50 % and 200 %; the rem and the chrome's geometry follow it.
    #[test]
    fn zoom_steps_and_clamps() {
        use super::Zoom;
        let mut z = Zoom::default();
        assert_eq!(z.get(), 100);
        for want in [110, 120, 130, 140, 150, 160, 170, 180, 190, 200, 200, 200] {
            z = z.zoomed_in();
            assert_eq!(z.get(), want);
        }
        let mut z = Zoom::default();
        for want in [90, 80, 70, 60, 50, 50, 50] {
            z = z.zoomed_out();
            assert_eq!(z.get(), want);
        }
        assert_eq!(Zoom::percent(0).get(), 50);
        assert_eq!(Zoom::percent(999).get(), 200);
        let zoomed = Look {
            zoom: Zoom::percent(150),
            text_size: TextSize::Larger,
            ..Look::default()
        };
        assert_eq!(zoomed.rem(), gpui_kit::px(25.5));
        assert_eq!(zoomed.metrics().toolbar, gpui_kit::px(72.));
        assert_eq!(Look::default().rem(), gpui_kit::px(14.));
        // fitted: 200 % at Default text in the smallest window is held to Larger's 17 px rem (121 %), given back in
        // a window twice as wide, and a zoom out or 100 % is never touched
        assert_eq!(Zoom::percent(200).fitted(14., 1024.).get(), 121);
        assert_eq!(Zoom::percent(200).fitted(14., 2048.).get(), 200);
        assert_eq!(Zoom::percent(200).fitted(17., 1024.).get(), 100);
        assert_eq!(Zoom::percent(50).fitted(14., 400.).get(), 50);
        assert_eq!(Zoom::percent(130).fitted(13., 1024.).get(), 130);
    }

    use super::{
        Accent, DARK, Density, LIGHT, Look, Metrics, TextSize, ThemePref, ThumbSize, accent, card_row_height,
        card_thumb,
    };
    use gpui_kit::component::{ThemeMode, ThemeSet};
    use gpui_kit::{Hsla, Rgba, WindowAppearance, px, rgb};

    #[test]
    fn metrics_tables() {
        let want =
            |nav: f32, bar: f32, tile_gap: f32, card_gap: f32, pad: f32, (tile, card, thumb): (f32, f32, f32)| {
                Metrics {
                    nav_row: px(nav),
                    toolbar: px(bar),
                    tile_gap: px(tile_gap),
                    card_gap: px(card_gap),
                    row_pad_y: px(pad),
                    tile,
                    card_width: card,
                    card_thumb: thumb,
                }
            };
        let sizes = [
            (ThumbSize::Small, (140., 200., 138.)),
            (ThumbSize::Medium, (200., 260., 179.)),
            (ThumbSize::Large, (280., 340., 235.)),
        ];
        for (thumb_size, size) in sizes {
            let look = |density| Look {
                density,
                thumb_size,
                ..Look::default()
            };
            assert_eq!(look(Density::Compact).metrics(), want(28., 40., 2., 12., 6., size));
            assert_eq!(look(Density::Comfortable).metrics(), want(32., 48., 6., 20., 10., size));
        }
        assert_eq!(Look::default().metrics().card_thumb, 179.);
    }

    #[test]
    fn card_row_height_grows_with_rem() {
        let m = Look::default().metrics();
        let sizes = [TextSize::Small, TextSize::Default, TextSize::Large, TextSize::Larger];
        let heights: Vec<f32> = sizes
            .iter()
            .map(|&text_size| {
                card_row_height(
                    &m,
                    Look {
                        text_size,
                        ..Look::default()
                    }
                    .rem(),
                )
            })
            .collect();
        assert!(heights.windows(2).all(|w| w[0] < w[1]), "{heights:?}");
        // 179 + 2 × 7 + 21 + 18.375 + 20
        assert_eq!(heights[1], 253.);
        assert!(heights[0] > m.card_thumb, "the thumbnail always fits");
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        super::contrast(a.to_rgb(), b.to_rgb())
    }

    /// The fill holds 3:1 on the background (WCAG's bar for a control), and the text on it 4.5:1 (normal text).
    #[test]
    fn accent_contrast() {
        for (mode, background) in [(ThemeMode::Light, 0xffffff), (ThemeMode::Dark, 0x18181b)] {
            for a in Accent::ALL {
                let (fill, on) = accent(a, mode);
                let bg: Hsla = rgb(background).into();
                assert!(
                    contrast(fill, bg) >= 3.,
                    "{a:?} {mode:?} fill on background {}",
                    contrast(fill, bg)
                );
                assert!(
                    contrast(on, fill) >= 4.5,
                    "{a:?} {mode:?} text on fill {}",
                    contrast(on, fill)
                );
            }
        }
        let close = |a: Hsla, hex: u32| {
            let (a, b) = (a.to_rgb(), rgb(hex));
            (a.r - b.r).abs() < 0.003 && (a.g - b.g).abs() < 0.003 && (a.b - b.b).abs() < 0.003
        };
        // light blue is libadwaita's #3584e4 darkened until white text holds 4.5:1
        let (fill, on) = accent(Accent::Blue, ThemeMode::Light);
        assert!(close(fill, 0x3077cd) && close(on, 0xffffff), "{:?}", fill.to_rgb());
        assert!(
            close(accent(Accent::Blue, ThemeMode::Dark).0, 0x4d93e7),
            "12 % toward white"
        );
        assert!(
            close(accent(Accent::Blue, ThemeMode::Dark).1, 0x18181b),
            "ink reads better there"
        );
        assert!(close(accent(Accent::Graphite, ThemeMode::Dark).0, 0xececf1));
        assert!(close(accent(Accent::Amber, ThemeMode::Dark).1, 0x18181b));
        assert!(
            close(super::STAGE, 0x0e0e10) && close(super::CHROME_FG, 0xf2f2f5) && close(super::CHROME_MUTED, 0xa1a1aa)
        );
        assert!(close(super::PANEL, 0x1c1c1f));
        // the pure contrast check reads the viewer's colours as hex: they are these constants
        for (c, hex) in [
            (super::STAGE, super::contrast::viewer::STAGE),
            (super::PANEL, super::contrast::viewer::PANEL),
            (super::CHROME_FG, super::contrast::viewer::CHROME_FG),
            (super::CHROME_MUTED, super::contrast::viewer::CHROME_MUTED),
            (super::STAR_ON_CHIP, super::contrast::viewer::WHITE),
        ] {
            assert!(close(c, hex), "{hex:06x}");
        }
        assert!((super::SCRIM_BAR.a - 0.72).abs() < 1e-6 && (super::STAR_CHIP.a - 0.5).abs() < 1e-6);
    }

    #[test]
    fn mode_resolution() {
        let look = |theme| Look {
            theme,
            ..Look::default()
        };
        assert_eq!(look(ThemePref::System).mode(WindowAppearance::Dark), ThemeMode::Dark);
        assert_eq!(
            look(ThemePref::System).mode(WindowAppearance::VibrantLight),
            ThemeMode::Light
        );
        assert_eq!(look(ThemePref::Light).mode(WindowAppearance::Dark), ThemeMode::Light);
        assert_eq!(look(ThemePref::Dark).mode(WindowAppearance::Light), ThemeMode::Dark);
        assert_eq!(Look::default().theme, ThemePref::System);
    }

    /// Both themes parse, are named as `install` expects, and set every token of the design doc's table.
    #[test]
    fn theme_json_parses() {
        let set: ThemeSet = serde_json::from_str(super::THEME_FILE).unwrap();
        let names: Vec<(&str, ThemeMode)> = set.themes.iter().map(|t| (t.name.as_ref(), t.mode)).collect();
        assert_eq!(names, [(LIGHT, ThemeMode::Light), (DARK, ThemeMode::Dark)]);
        let tokens = [
            ("background", "#ffffff", "#18181b"),
            ("sidebar.background", "#f4f4f5", "#1f1f23"),
            ("sidebar.border", "#e4e4e7", "#2a2a2f"),
            ("muted.background", "#f4f4f5", "#26262b"),
            ("secondary.background", "#ffffff", "#222226"),
            ("popover.background", "#ffffff", "#2c2c31"),
            ("border", "#e4e4e7", "#2f2f35"),
            ("input.border", "#8a8a93", "#76767f"),
            ("foreground", "#18181b", "#ececf1"),
            ("muted.foreground", "#606068", "#a1a1aa"),
            ("sidebar.accent.background", "#e9e9ec", "#2a2a2f"),
            ("list.active.background", "#dcdce0", "#38383f"),
            ("danger.background", "#dc2626", "#f87171"),
            ("warning.background", "#c88800", "#e0a526"),
            ("success.background", "#3a944a", "#57b36a"),
            ("primary.background", "#3077cd", "#4d93e7"),
            ("ring", "#3077cd", "#4d93e7"),
        ];
        for (theme, want) in set.themes.iter().zip([1, 2]) {
            let colors = serde_json::to_value(&theme.colors).unwrap();
            for token in tokens {
                let expected = if want == 1 { token.1 } else { token.2 };
                assert_eq!(colors[token.0].as_str(), Some(expected), "{} {}", theme.name, token.0);
            }
        }
        // every key is one gpui-kit reads (a misspelt key would be dropped without a word)
        let raw: serde_json::Value = serde_json::from_str(super::THEME_FILE).unwrap();
        for (theme, parsed) in raw["themes"].as_array().unwrap().iter().zip(&set.themes) {
            let read = serde_json::to_value(&parsed.colors).unwrap();
            for key in theme["colors"].as_object().unwrap().keys() {
                assert!(read[key].is_string(), "{} {key} isn't a gpui-kit key", parsed.name);
            }
        }
    }

    /// Each label colour and the stars hold 3:1 on the surfaces they sit on: the light pair on the light theme's,
    /// the dark pair on the dark theme's and on the viewer's stage and panel.
    #[test]
    fn label_colours_read() {
        use super::{LABEL_BLUE, LABEL_GREEN, LABEL_GREY, LABEL_ORANGE, LABEL_PURPLE, LABEL_RED, LABEL_YELLOW};
        let set: ThemeSet = serde_json::from_str(super::THEME_FILE).unwrap();
        for (light, dark) in [
            LABEL_RED,
            LABEL_ORANGE,
            LABEL_YELLOW,
            LABEL_GREEN,
            LABEL_BLUE,
            LABEL_PURPLE,
            LABEL_GREY,
            super::STAR_RATED,
        ] {
            for theme in &set.themes {
                let colors = serde_json::to_value(&theme.colors).unwrap();
                let mark = rgb(if theme.mode.is_dark() { dark } else { light });
                for surface in ["background", "muted.background", "popover.background"] {
                    let hex = colors[surface].as_str().unwrap();
                    let bg = rgb(u32::from_str_radix(&hex[1..7], 16).unwrap());
                    let ratio = contrast(mark.into(), bg.into());
                    assert!(
                        ratio >= 3.,
                        "{} {light:06x}/{dark:06x} on {surface}: {ratio}",
                        theme.name
                    );
                }
            }
            for stage in [super::STAGE, super::PANEL] {
                let ratio = contrast(rgb(dark).into(), stage);
                assert!(ratio >= 3., "{dark:06x} on the viewer: {ratio}");
            }
        }
    }

    /// The colours `contrast::failures` can't read from the file alone: the warning as inline text, which light mode
    /// draws darker than its fill, and the light hover ring. The file's own pairs are `contrast::tests`.
    #[test]
    fn theme_text_contrast() {
        let set: ThemeSet = serde_json::from_str(super::THEME_FILE).unwrap();
        for theme in &set.themes {
            let colors = serde_json::to_value(&theme.colors).unwrap();
            let c = |key: &str| -> Hsla {
                let hex = colors[key].as_str().unwrap_or_else(|| panic!("{} {key}", theme.name));
                rgb(u32::from_str_radix(&hex[1..7], 16).unwrap()).into()
            };
            // the warning colour as inline text (Find's skipped notes)
            let warning: Hsla = if theme.mode.is_dark() {
                c("warning.background")
            } else {
                rgb(super::WARNING_TEXT_LIGHT).into()
            };
            for surface in ["background", "secondary.background", "muted.background"] {
                let ratio = contrast(warning, c(surface));
                assert!(ratio >= 4.5, "{} warning text on {surface}: {ratio}", theme.name);
            }
        }
        // the light hover ring shows on white
        let ring = contrast(rgb(super::HOVER_RING_LIGHT).into(), rgb(0xffffff).into());
        assert!(ring > 2.5, "hover ring on white: {ring}");
    }

    /// An imported theme's faint field edge is lifted toward its text colour until it holds 3:1 on every surface (a
    /// see-through one laid over the page first); Mezzotint's own edges, which hold already, are left as they are.
    #[test]
    fn imported_field_border_lifted() {
        use super::{contrast, field_border};
        let hex = |v: u32| rgb(v);
        // a dark theme whose field edge is its divider colour, nearly invisible
        let surfaces = [hex(0x1e1e2e), hex(0x24273a), hex(0x2a2b3c), hex(0x313244)];
        let text = hex(0xcdd6f4);
        let lifted = field_border(hex(0x313244), &surfaces, text);
        for s in surfaces {
            assert!(contrast(lifted, s) >= 3., "{lifted:?} on {s:?}");
        }
        assert!(
            contrast(lifted, text) > 1.2,
            "lifted only as far as it needed, not to the text colour"
        );
        // a see-through light edge (black at 10 %) on white
        let faint = Rgba {
            a: 0.1,
            ..hex(0x000000)
        };
        let lifted = field_border(faint, &[hex(0xffffff), hex(0xf4f4f5)], hex(0x18181b));
        assert!(contrast(lifted, hex(0xf4f4f5)) >= 3.);
        // the own themes' edges hold already: unchanged
        for (edge, surfaces) in [
            (0x8a8a93, [0xffffff, 0xffffff, 0xffffff, 0xf4f4f5]),
            (0x76767f, [0x18181b, 0x222226, 0x2c2c31, 0x26262b]),
        ] {
            let kept = field_border(hex(edge), &surfaces.map(hex), hex(0x888888));
            assert_eq!(kept, hex(edge));
        }
    }

    /// Every accent's focus line, in both own themes, holds 3:1 on the field edge and the off switch track it replaces
    /// and on every surface, and keeps the accent's hue: Blue's deepens in light and pales in dark, Graphite's light
    /// one holds already.
    #[test]
    fn focus_line_shows_on_field_edges() {
        use super::{Accent, accent, contrast, focus_line};
        let hex = |v: u32| rgb(v);
        // (mode, the field edge, the off switch track, the surfaces, the text)
        for (mode, edge, track, surfaces, text) in [
            (
                ThemeMode::Light,
                0x8a8a93,
                0x8d8d90,
                [0xffffff, 0xffffff, 0xffffff, 0xf4f4f5],
                0x18181b,
            ),
            (
                ThemeMode::Dark,
                0x76767f,
                0x7c7c85,
                [0x18181b, 0x222226, 0x2c2c31, 0x26262b],
                0xececf1,
            ),
        ] {
            let surfaces = surfaces.map(hex);
            for a in Accent::ALL {
                let fill = accent(a, mode).0.to_rgb();
                let line = focus_line(fill, &[hex(edge), hex(track)], &surfaces, hex(text));
                assert!(contrast(line, hex(edge)) >= 3., "{a:?} {mode:?} on the field edge");
                assert!(
                    contrast(line, hex(track)) >= 3.,
                    "{a:?} {mode:?} on an off switch's track"
                );
                for s in surfaces {
                    assert!(contrast(line, s) >= 3., "{a:?} {mode:?} on {s:?}");
                }
                // dark leaves little room: 3:1 above an off track that is itself 3:1 above the popover is within a
                // step of the text's own lightness, so this only says it isn't the text
                if a != Accent::Graphite {
                    assert!(
                        contrast(line, hex(text)) > 1.1,
                        "{a:?} {mode:?}: a shade of the accent, not the text"
                    );
                }
            }
        }
        let graphite = accent(Accent::Graphite, ThemeMode::Light).0.to_rgb();
        let surfaces = [0xffffff, 0xf4f4f5].map(hex);
        assert_eq!(
            focus_line(graphite, &[hex(0x8a8a93)], &surfaces, hex(0x18181b)),
            graphite
        );
    }

    /// The thumbnail follows the card's drawn width: two stretched columns get taller thumbnails than the table's.
    #[test]
    fn card_thumb_follows_drawn_width() {
        let m = Look::default().metrics();
        assert_eq!(card_thumb(&m, None, 1), m.card_thumb, "no width yet: the table's");
        // 2 columns in 800 px with 20 px gaps: cards 370 px wide
        assert_eq!(card_thumb(&m, Some(800.), 2), (370. * 0.69_f32).round());
        assert!(card_thumb(&m, Some(800.), 2) > m.card_thumb);
        assert_eq!(card_thumb(&m, Some(f32::NAN), 2), m.card_thumb);
    }
}

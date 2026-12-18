//! The warmer look, Mezzotint's default chrome: the accent's soft glow on a selected navigation row and a faint tint
//! on a hovered one, a band of the accent across a dialog's top, and rounder boxed lists. **Flat look**
//! (`Look::flat`, Settings › Appearance) draws none of it: each helper then gives exactly the plain chrome.
//!
//! The warmth is our look laid over any theme, imported ones too: every colour is the theme's, the accent blended
//! over a surface with `Hsla::blend`, nothing new in a theme file. A glow never costs its row's text AA: where the
//! accent would (Graphite, some imported themes), it is laid on thinner (`held`; `glow_contrast`).

use gpui_kit::component::{ActiveTheme as _, Theme};
use gpui_kit::{
    App, Background, FontWeight, Hsla, InteractiveElement, Pixels, Styled, linear_color_stop, linear_gradient, px,
};

/// The accent's share at the selected row's left edge, and at its right.
pub const GLOW: (f32, f32) = (0.20, 0.09);
/// The accent's share on a hovered row.
pub const HOVER: f32 = 0.07;
/// The accent's share at a dialog's top edge, faded out by `BAND_END` of its height.
pub const BAND: f32 = 0.08;
const BAND_END: f32 = 0.3;
/// A boxed list's corner: a step softer than the theme's `radius_lg` (10 px).
pub const CARD_RADIUS: Pixels = px(14.);
/// A gallery cover's corner (Galleries and Home), and the rings drawn over it.
pub const COVER_RADIUS: Pixels = px(8.);
/// A dialog's corner.
pub const DIALOG_RADIUS: Pixels = px(16.);

/// Whether the flat look is on.
pub fn flat(cx: &App) -> bool {
    crate::look::current(cx).flat
}

/// `base` with `share` of `accent` laid over it.
#[must_use]
pub fn tint(base: Hsla, accent: Hsla, share: f32) -> Hsla {
    base.blend(accent.opacity(share))
}

/// The largest share of `accent` up to `share`, in steps of 1 %, at which every one of `texts` keeps 4.5:1 on `base`
/// tinted by it; 0 when even the plain surface doesn't.
#[must_use]
pub fn held(base: Hsla, accent: Hsla, share: f32, texts: &[Hsla]) -> f32 {
    let holds = |s: f32| {
        let under = tint(base, accent, s).to_rgb();
        texts
            .iter()
            .all(|t| crate::look::contrast(t.to_rgb(), under) >= crate::look::TEXT_CONTRAST)
    };
    // whole percent, so the steps are exact
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let top = (share * 100.).round() as u8;
    (0..=top)
        .rev()
        .map(|p| f32::from(p) / 100.)
        .find(|&s| holds(s))
        .unwrap_or(0.)
}

/// The warm glow over `base` for rows whose labels are `texts`: the selected row's left and right ends and a hovered
/// row's tint, each as strong as `GLOW` and `HOVER` ask or as `held` lets it be.
#[must_use]
pub fn glow(base: Hsla, accent: Hsla, texts: &[Hsla]) -> [Hsla; 3] {
    let left = held(base, accent, GLOW.0, texts);
    let right = held(base, accent, GLOW.1.min(left), texts);
    let hover = held(base, accent, HOVER, texts);
    [left, right, hover].map(|s| tint(base, accent, s))
}

/// A navigation row's fills over the surface `base`: the selected one, and a hovered one.
#[derive(Clone, Copy, PartialEq)]
pub struct RowFill {
    pub selected: Background,
    pub hover: Hsla,
}

/// Flat, the neutral selected fill and the sidebar's hover; warm, the glow fading from the left and the faint tint.
#[must_use]
pub fn row_fill(flat: bool, base: Hsla, theme: &Theme) -> RowFill {
    if flat {
        return RowFill {
            selected: theme.list_active.into(),
            hover: theme.sidebar_accent,
        };
    }
    let texts = [theme.foreground, theme.sidebar_foreground, theme.muted_foreground];
    let [left, right, hover] = glow(base, theme.primary, &texts);
    RowFill {
        selected: linear_gradient(90., linear_color_stop(left, 0.), linear_color_stop(right, 1.)),
        hover,
    }
}

/// A navigation row (the sidebar's, Settings' pages) on `base`: the selected one filled and a step heavier, the rest
/// tinted on hover. Hover is a style refinement only: no per-row state.
pub fn nav_row<E: Styled + InteractiveElement>(d: E, current: bool, base: Hsla, cx: &App) -> E {
    let fill = row_fill(flat(cx), base, cx.theme());
    if current {
        d.bg(fill.selected).font_weight(FontWeight::MEDIUM)
    } else {
        d.hover(move |s| s.bg(fill.hover))
    }
}

/// A dialog's surface: its corner, fill, an edge it adds (the flat dialogs keep their own) and whether it floats
/// higher (`shadow_xl` over `shadow_lg`).
#[derive(Clone, Copy, PartialEq)]
pub struct Surface {
    pub radius: Pixels,
    pub bg: Background,
    pub border: Option<Hsla>,
    pub raised: bool,
}

/// Flat, the popover as every dialog drew it; warm, rounder, the accent's band fading into the popover, a hairline
/// edge and a deeper shadow.
#[must_use]
pub fn dialog(flat: bool, theme: &Theme) -> Surface {
    if flat {
        return Surface {
            radius: theme.radius_lg,
            bg: theme.popover.into(),
            border: None,
            raised: false,
        };
    }
    Surface {
        radius: DIALOG_RADIUS,
        bg: linear_gradient(
            180.,
            linear_color_stop(tint(theme.popover, theme.primary, BAND), 0.),
            linear_color_stop(theme.popover, BAND_END),
        ),
        border: Some(theme.border),
        raised: true,
    }
}

/// A boxed list's corner; `inset` when it sits inside a dialog, a step under the dialog's own so the two read as
/// one shape inside the other.
#[must_use]
pub fn list_radius(flat: bool, inset: bool, theme: &Theme) -> Pixels {
    match (flat, inset) {
        (true, _) => theme.radius_lg,
        (false, false) => CARD_RADIUS,
        (false, true) => theme.radius,
    }
}

/// The foreground's share in a count's soft fill (the sidebar's New pictures and Downloads counts).
pub const COUNT_FILL: f32 = 0.08;

/// A count beside a navigation row: a soft pill of the sidebar's own colour, darkened, with its text at full
/// strength, so it reads as a label and not as a button; flat, the bordered secondary tag.
#[must_use]
pub fn count_tag(cx: &App) -> gpui_kit::component::tag::Tag {
    use gpui_kit::component::Sizable as _;
    use gpui_kit::component::tag::Tag;
    let tag = if flat(cx) {
        Tag::secondary()
    } else {
        let theme = cx.theme();
        Tag::custom(
            tint(theme.sidebar, theme.sidebar_foreground, COUNT_FILL),
            theme.sidebar_foreground,
            gpui_kit::transparent_black(),
        )
    };
    tag.small().rounded_full()
}

/// The foreground's share in the faint edge round a picture at rest, so a print with a pale margin keeps its shape
/// on a pale page (and a dark one on a dark page).
pub const EDGE: f32 = 0.1;

/// The edge round a picture at rest: the faint hairline with the warm look, none when flat.
#[must_use]
pub fn picture_edge(cx: &App) -> Hsla {
    if flat(cx) {
        gpui_kit::transparent_black()
    } else {
        cx.theme().foreground.opacity(EDGE)
    }
}

/// On macOS the window asks the system to blur what is behind it, and the sidebar lets that show through (a
/// Finder-like frosted sidebar). Elsewhere a blur is the compositor's to give (KDE on Wayland only), so the sidebar
/// stays solid there.
pub const FROSTED: bool = cfg!(target_os = "macos");
/// The frosted sidebar's own fill: enough of the theme's sidebar colour that its text keeps its contrast over
/// whatever the blur brings through.
pub const FROST: f32 = 0.82;

/// The sidebar's fill: frosted on macOS with the warm look, the theme's solid colour otherwise.
#[must_use]
pub fn sidebar_fill(base: Hsla, flat: bool) -> Hsla {
    if FROSTED && !flat { base.opacity(FROST) } else { base }
}

/// A screen fading in after a move: short, from part-way, so a move never flashes blank.
pub const SCREEN_IN: std::time::Duration = std::time::Duration::from_millis(160);
/// Where a screen's fade starts.
pub const SCREEN_FROM: f32 = 0.35;
/// A toast rising into place.
pub const TOAST_IN: std::time::Duration = std::time::Duration::from_millis(260);
/// A toast fading out when its time is up: shorter than its arrival, so leaving never draws the eye.
pub const TOAST_OUT: std::time::Duration = std::time::Duration::from_millis(150);

/// The viewer opening out of the tile clicked.
pub const ZOOM_IN: std::time::Duration = std::time::Duration::from_millis(280);

/// A picture of `aspect` (width / height) fitted whole into a `w` x `h` window, centred: `(left, top, width, height)`.
#[must_use]
pub fn fit(aspect: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
    let aspect = if aspect.is_finite() && aspect > 0. { aspect } else { 1. };
    let (fw, fh) = if w / h.max(1.) > aspect {
        (h * aspect, h)
    } else {
        (w, w / aspect)
    };
    ((w - fw) / 2., (h - fh) / 2., fw, fh)
}

/// The rectangle `t` of the way from `a` to `b`.
#[must_use]
pub fn lerp_rect(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32), t: f32) -> (f32, f32, f32, f32) {
    let l = |x: f32, y: f32| x + (y - x) * t;
    (l(a.0, b.0), l(a.1, b.1), l(a.2, b.2), l(a.3, b.3))
}

/// Whether the window's transitions run: never under reduce motion, never in a test build unless a test asks
/// (`moving::frozen`), so a screenshot never catches one half-way.
pub fn transitions(cx: &App) -> bool {
    !cx.reduce_motion() && !crate::moving::frozen(cx)
}

/// A screen's opacity `d` of the way through its fade in.
#[must_use]
pub fn screen_in(d: f32) -> f32 {
    SCREEN_FROM + (1. - SCREEN_FROM) * d
}

#[cfg(test)]
#[allow(clippy::unreadable_literal)]
mod tests {
    use super::{dialog, list_radius, row_fill};
    use gpui_kit::component::Theme;
    use gpui_kit::{Hsla, rgb};

    #[test]
    fn fit_fills_one_side_and_centres() {
        // a wide picture in a squarer window: full width, centred down
        assert_eq!(super::fit(2., 1000., 800.), (0., 150., 1000., 500.));
        // a tall one: full height, centred across
        assert_eq!(super::fit(0.5, 1000., 800.), (300., 0., 400., 800.));
        // nonsense aspect reads as square
        assert_eq!(super::fit(f32::NAN, 100., 100.), (0., 0., 100., 100.));
    }

    #[test]
    fn lerp_rect_ends_where_asked() {
        let (a, b) = ((0., 0., 10., 10.), (100., 50., 30., 20.));
        assert_eq!(super::lerp_rect(a, b, 0.), a);
        assert_eq!(super::lerp_rect(a, b, 1.), b);
        assert_eq!(super::lerp_rect(a, b, 0.5), (50., 25., 20., 15.));
    }

    #[test]
    fn screen_fade_starts_part_way_and_ends_whole() {
        assert!((super::screen_in(0.) - super::SCREEN_FROM).abs() < f32::EPSILON);
        assert!((super::screen_in(1.) - 1.).abs() < f32::EPSILON);
    }

    #[test]
    fn sidebar_is_solid_when_flat_or_not_frosted() {
        let base = gpui_kit::hsla(0.6, 0.1, 0.95, 1.);
        assert!((super::sidebar_fill(base, true).a - 1.).abs() < f32::EPSILON);
        let warm = super::sidebar_fill(base, false).a;
        assert!((warm - if super::FROSTED { super::FROST } else { 1. }).abs() < f32::EPSILON);
    }

    fn theme() -> Theme {
        let mut t = Theme::default();
        t.primary = rgb(0x3584e4).into();
        t.sidebar = rgb(0xf6f6f8).into();
        t.popover = rgb(0xffffff).into();
        t
    }

    /// Flat draws what the plain chrome always drew: the theme's own selected fill and hover, the popover with
    /// `radius_lg` and no edge or shadow of its own, lists at `radius_lg` wherever they sit.
    #[test]
    fn flat_is_the_plain_chrome() {
        let t = theme();
        let f = row_fill(true, t.sidebar, &t);
        assert!(f.selected == t.list_active.into() && f.hover == t.sidebar_accent);
        let d = dialog(true, &t);
        assert!(d.radius == t.radius_lg && d.bg == t.popover.into() && d.border.is_none() && !d.raised);
        assert_eq!(list_radius(true, false, &t), t.radius_lg);
        assert_eq!(list_radius(true, true, &t), t.radius_lg);
    }

    /// Warm differs on every count, and a list in a dialog sits a step inside the dialog's corner.
    #[test]
    fn warm_differs() {
        let t = theme();
        let f = row_fill(false, t.sidebar, &t);
        assert!(f.selected != t.list_active.into() && f.hover != t.sidebar_accent);
        assert_ne!(f.hover, Hsla::default());
        let d = dialog(false, &t);
        assert!(d.bg != t.popover.into() && d.border.is_some() && d.raised);
        assert!(list_radius(false, true, &t) < d.radius);
        assert!(list_radius(false, false, &t) > t.radius_lg);
    }
}

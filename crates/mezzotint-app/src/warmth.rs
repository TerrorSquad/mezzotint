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

#[cfg(test)]
#[allow(clippy::unreadable_literal)]
mod tests {
    use super::{dialog, list_radius, row_fill};
    use gpui_kit::component::Theme;
    use gpui_kit::{Hsla, rgb};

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

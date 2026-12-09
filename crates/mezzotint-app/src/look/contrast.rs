//! WCAG 2.2 AA contrast over Mezzotint's own theme file and the viewer's fixed colours (M32, decision 4). Pure: no
//! GPUI, so the maths and the pairs read the same in a unit test as in the window.
//!
//! The pairs are the ones the window draws, not every token on every token: text on the surfaces it sits on at
//! 4.5:1 (1.4.3, normal text), and the marks and edges a control is known by at 3:1 (1.4.11). The accent's own
//! tokens (`primary`, `link`, `ring`, ...) are replaced by `look::apply` from the chosen accent, whose maths holds
//! them (`accent_contrast`); plain borders and dividers only group things and carry no meaning, so they are left out,
//! but a field's edge (`input.border`) identifies the control and holds 3:1.

/// Normal text (WCAG 1.4.3).
pub const TEXT: f64 = 4.5;
/// The mark or edge that identifies a control, and its state (WCAG 1.4.11).
pub const UI: f64 = 3.0;

/// The surfaces text is drawn on in the window.
const SURFACES: [&str; 7] = [
    "background",
    "sidebar.background",
    "muted.background",
    "secondary.background",
    "popover.background",
    "sidebar.accent.background",
    "list.hover.background",
];

/// The text colours drawn on every one of `SURFACES`.
const TEXTS: [&str; 9] = [
    "foreground",
    "muted.foreground",
    "sidebar.foreground",
    "secondary.foreground",
    "popover.foreground",
    "accent.foreground",
    "description_list.label.foreground",
    "tab.foreground",
    "table.head.foreground",
];

/// Further pairs, (text or mark, what it is drawn on, the bar), each named in both themes.
pub const CONTRAST_PAIRS: &[(&str, &str, f64)] = &[
    // the selected row (sidebar, Help's topics, a collection): its label and a muted count beside it
    ("foreground", "list.active.background", TEXT),
    ("sidebar.foreground", "list.active.background", TEXT),
    ("muted.foreground", "list.active.background", TEXT),
    // a search's matched letters in a list or a picker's popover, the row hovered or selected
    ("list.highlight.foreground", "background", TEXT),
    ("list.highlight.foreground", "popover.background", TEXT),
    ("list.highlight.foreground", "list.hover.background", TEXT),
    ("list.highlight.foreground", "list.active.background", TEXT),
    // text on a status fill: badges and buttons
    ("danger.foreground", "danger.background", TEXT),
    ("warning.foreground", "warning.background", TEXT),
    // the status icons on Downloads' rows
    ("success.background", "background", UI),
    ("danger.background", "background", UI),
    // an off switch: its track on the surfaces switches sit on, and its thumb on the track
    ("switch.background", "background", UI),
    ("switch.background", "secondary.background", UI),
    ("switch.background", "popover.background", UI),
    ("switch.background", "muted.background", UI),
    ("background", "switch.background", UI),
    // a text field's or an outline button's edge, on every surface one sits on (ADR 0028): the edge is what tells
    // a field from the page; the plain `border` (dividers, list edges) stays faint
    ("input.border", "background", UI),
    ("input.border", "secondary.background", UI),
    ("input.border", "popover.background", UI),
    ("input.border", "muted.background", UI),
    // a destructive confirmation's solid button (Clear, Remove, Replace)
    ("button.danger.foreground", "button.danger.background", TEXT),
];

/// Every pair checked for one theme: `TEXTS` on `SURFACES`, then `CONTRAST_PAIRS`.
pub fn pairs() -> impl Iterator<Item = (&'static str, &'static str, f64)> {
    TEXTS
        .iter()
        .flat_map(|t| SURFACES.iter().map(move |s| (*t, *s, TEXT)))
        .chain(CONTRAST_PAIRS.iter().copied())
}

/// The viewer's fixed colours (`look.rs`, the same in both themes) as `0xrrggbb`, with what each is drawn on.
pub mod viewer {
    pub const STAGE: u32 = 0x0e0e10;
    pub const PANEL: u32 = 0x1c1c1f;
    pub const CHROME_FG: u32 = 0xf2f2f5;
    pub const CHROME_MUTED: u32 = 0xa1a1aa;
    /// The top bar's scrim (black at 72 %) over the lightest picture there is, white: the bar's worst case.
    pub const SCRIM_ON_WHITE: u32 = 0x474747;
    /// The See-through top scrim (black at 60 %) over white, the stage's and the pictures' brightest.
    pub const SEE_THROUGH_ON_WHITE: u32 = 0x666666;
    pub const BLACK: u32 = 0x000000;
    /// A tile's star chip (black at 50 %) over white, under its white star.
    pub const CHIP_ON_WHITE: u32 = 0x808080;
    pub const WHITE: u32 = 0xffffff;

    /// (what, on what, the bar, a name for a failure).
    pub const PAIRS: &[(u32, u32, f64, &str)] = &[
        (CHROME_FG, STAGE, super::TEXT, "chrome text on the stage"),
        (CHROME_FG, PANEL, super::TEXT, "chrome text on the details panel"),
        (
            CHROME_FG,
            SCRIM_ON_WHITE,
            super::TEXT,
            "chrome text on the bar's scrim over white",
        ),
        (
            CHROME_FG,
            SEE_THROUGH_ON_WHITE,
            super::TEXT,
            "chrome text on the See-through scrim over white",
        ),
        (
            CHROME_FG,
            BLACK,
            super::TEXT,
            "chrome text on the See-through scrim over black",
        ),
        (CHROME_MUTED, STAGE, super::TEXT, "muted chrome text on the stage"),
        (
            CHROME_MUTED,
            PANEL,
            super::TEXT,
            "muted chrome text on the details panel",
        ),
        (WHITE, CHIP_ON_WHITE, super::UI, "a star on its chip over white"),
    ];
}

/// `#rrggbb` (or `#rrggbbaa` when fully opaque) as `0xrrggbb`; anything else (a named colour, a see-through one)
/// is `None`.
#[must_use]
pub fn hex(s: &str) -> Option<u32> {
    let digits = s.strip_prefix('#')?;
    let rgb = match digits.len() {
        6 => digits,
        8 if digits[6..].eq_ignore_ascii_case("ff") => &digits[..6],
        _ => return None,
    };
    u32::from_str_radix(rgb, 16).ok()
}

/// WCAG's relative luminance of `0xrrggbb`.
#[must_use]
pub fn luminance(rgb: u32) -> f64 {
    let lin = |shift: u32| {
        let v = f64::from((rgb >> shift) & 0xff) / 255.;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(16) + 0.7152 * lin(8) + 0.0722 * lin(0)
}

/// WCAG's contrast ratio between two colours (1 to 21).
#[must_use]
pub fn ratio(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Each pair of `pairs()` under its bar in one theme's `colors` (the JSON object), as a line naming it and its
/// ratio; a token missing or not an opaque hex is a failure too, so a pair can't pass by being unreadable.
#[must_use]
pub fn failures(colors: &serde_json::Value) -> Vec<String> {
    let get = |key: &str| colors.get(key).and_then(serde_json::Value::as_str).and_then(hex);
    pairs()
        .filter_map(|(fg, bg, need)| match (get(fg), get(bg)) {
            (Some(a), Some(b)) => {
                let r = ratio(a, b);
                (r < need).then(|| format!("{fg} on {bg}: {r:.2} < {need}"))
            }
            _ => Some(format!("{fg} on {bg}: not an opaque #rrggbb colour")),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{TEXT, failures, hex, ratio, viewer};

    fn theme(mode: &str) -> serde_json::Value {
        let set: serde_json::Value = serde_json::from_str(include_str!("../../assets/theme.json")).unwrap();
        set["themes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["mode"] == mode)
            .unwrap_or_else(|| panic!("no {mode} theme"))["colors"]
            .clone()
    }

    /// The maths against WCAG's own fixed points: black on white is 21:1, a colour on itself 1:1, and #767676 is
    /// the lightest grey that holds 4.5:1 on white.
    #[test]
    fn contrast_maths() {
        assert!((ratio(0, 0xffffff) - 21.).abs() < 1e-9);
        assert!((ratio(0x3077cd, 0x3077cd) - 1.).abs() < 1e-9);
        assert!(ratio(0x767676, 0xffffff) >= TEXT && ratio(0x777777, 0xffffff) < TEXT);
        assert_eq!(hex("#3077cd"), Some(0x3077cd));
        assert_eq!(hex("#3077cdff"), Some(0x3077cd));
        assert_eq!(hex("#3077cd33"), None, "see-through has no single contrast");
        assert_eq!(hex("blue-600"), None);
    }

    #[test]
    fn theme_contrast_light() {
        let bad = failures(&theme("light"));
        assert!(bad.is_empty(), "Mezzotint Light under WCAG AA:\n{}", bad.join("\n"));
    }

    #[test]
    fn theme_contrast_dark() {
        let bad = failures(&theme("dark"));
        assert!(bad.is_empty(), "Mezzotint Dark under WCAG AA:\n{}", bad.join("\n"));
    }

    /// The See-through scrim's hex is black at `SCRIM_SEE_THROUGH`'s alpha composed over white.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn see_through_scrim_composes() {
        let a = f64::from(crate::look::SCRIM_SEE_THROUGH.a);
        let c = (255. * (1. - a)).round() as u32;
        assert_eq!(viewer::SEE_THROUGH_ON_WHITE, c << 16 | c << 8 | c);
    }

    /// The viewer is dark in both themes: its chrome reads on the stage, the panel and the bar's scrim over the
    /// whitest picture.
    #[test]
    fn viewer_constants_contrast() {
        for &(fg, bg, need, what) in viewer::PAIRS {
            let r = ratio(fg, bg);
            assert!(r >= need, "{what}: {r:.2} < {need}");
        }
    }
}

//! The theme import's fuzz body (M31 T10): a module of `fuzz/` (with its `app` feature) and of mezzotint-app's `it`
//! test binary, like `core_targets.rs`. A theme file is checked whole, gpui-kit's own or a Zed family mapped by
//! `from_zed`: an error and never a panic, and what passes is one or two themes, at most one of each mode.
#![allow(clippy::missing_panics_doc)]

use mezzotint_app::themes;

/// A theme file's text: through `check` (the sniff, `from_zed`, then `check_value`), and any JSON straight through
/// `from_zed`.
pub fn theme_import(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else { return };
    if let Ok(t) = themes::check(text) {
        assert!(t.light.is_some() || t.dark.is_some(), "a theme came in");
        assert!(t.light.as_ref().is_none_or(|c| !c.mode.is_dark()));
        assert!(t.dark.as_ref().is_none_or(|c| c.mode.is_dark()));
        assert!(!t.name.trim().is_empty() && t.name.chars().count() <= themes::MAX_NAME);
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
        let _ = themes::from_zed(&v);
    }
}

/// A target's name and its body.
pub type Target = (&'static str, fn(&[u8]));

pub const TARGETS: &[Target] = &[("theme_import", theme_import)];

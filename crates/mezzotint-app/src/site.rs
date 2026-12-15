//! The website's pages the window opens in the browser (ADR 0036): the guide (`docs/guide/*.md`, built into the
//! site by `tools/site.py`) and What's new. One click, one page, only under `PREFIX`, never under the cover or while
//! locked; nothing is requested by the app itself.

use crate::app::MezzotintApp;
use gpui_kit::App;

/// Where the site lives (`pages.yml`): every address the window opens starts with it.
pub const PREFIX: &str = "https://mezzotint.goranninkovic.com/";

/// The guide's pages, one per `docs/guide/<page>.md` (`guide_links_exist`).
pub const GUIDE: &[&str] = &[
    "appearance",
    "backup",
    "browser-extension",
    "collages",
    "deciding",
    "desktop",
    "download-settings",
    "downloading",
    "duplicates",
    "encryption",
    "find-galleries",
    "getting-started",
    "history-and-log",
    "home",
    "import-export",
    "index",
    "installing",
    "keyboard",
    "library-overview",
    "organising",
    "plugins",
    "privacy",
    "rules",
    "search-by-look",
    "searching",
    "sign-ins",
    "sites",
    "slideshow",
    "smart-folders",
    "start-over",
    "trash-and-undo",
    "viewer",
    "watching",
];

/// The address of `page`: a `GUIDE` page, or `whats-new`; an anchor after `#` (a version, a heading) is kept when it
/// is plain (letters, digits, `.`, `-`). `None` for anything else.
#[must_use]
pub fn url(page: &str) -> Option<String> {
    let (name, anchor) = page.split_once('#').unwrap_or((page, ""));
    let path = match name {
        "whats-new" => "whats-new.html".to_owned(),
        "index" => "guide/".to_owned(),
        _ if GUIDE.contains(&name) => format!("guide/{name}.html"),
        _ => return None,
    };
    if !anchor
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return None;
    }
    let hash = if anchor.is_empty() { "" } else { "#" };
    Some(format!("{PREFIX}{path}{hash}{anchor}"))
}

/// Opens `page` in the browser: the one way the window reaches the site. Nothing under the cover or while locked,
/// and nothing for a page `url` doesn't know. Says whether it opened.
pub fn open(app: &MezzotintApp, page: &str, cx: &mut App) -> bool {
    if app.hidden || app.is_locked() {
        return false;
    }
    let Some(url) = url(page) else { return false };
    cx.open_url(&url);
    true
}

#[cfg(test)]
mod tests {
    use super::{GUIDE, PREFIX, url};
    use std::collections::BTreeSet;
    use std::path::Path;

    fn root() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
    }

    #[test]
    fn site_prefix_pinned() {
        assert_eq!(PREFIX, "https://mezzotint.goranninkovic.com/");
        assert_eq!(
            url("viewer").as_deref(),
            Some("https://mezzotint.goranninkovic.com/guide/viewer.html")
        );
        assert_eq!(
            url("index").as_deref(),
            Some("https://mezzotint.goranninkovic.com/guide/")
        );
        assert_eq!(
            url("whats-new#0.5.0").as_deref(),
            Some("https://mezzotint.goranninkovic.com/whats-new.html#0.5.0")
        );
        assert_eq!(
            url("privacy#the-panic-key").as_deref(),
            Some("https://mezzotint.goranninkovic.com/guide/privacy.html#the-panic-key")
        );
        for bad in [
            "",
            "nope",
            "../index",
            "viewer.html",
            "https://example.org",
            "viewer#a b",
            "viewer#x\"y",
        ] {
            assert_eq!(url(bad), None, "{bad}");
        }
        for page in GUIDE {
            assert!(url(page).is_some_and(|u| u.starts_with(PREFIX)), "{page}");
        }
    }

    /// Every guide page the window names is a file in `docs/guide/`, and every file there is listed: the pages in
    /// `GUIDE`, and each page literal passed to `help_link`, `learn_more`, `open_help`, `section_title_help` or Settings' `titled`.
    #[test]
    fn guide_links_exist() {
        let files: BTreeSet<String> = std::fs::read_dir(root().join("docs/guide"))
            .unwrap()
            .filter_map(|e| {
                let name = e.unwrap().file_name().into_string().unwrap();
                name.strip_suffix(".md").map(String::from)
            })
            .collect();
        let listed: BTreeSet<String> = GUIDE.iter().map(|p| (*p).to_owned()).collect();
        assert_eq!(listed, files, "GUIDE and docs/guide/ differ");
        let call = regex::Regex::new(
            r#"(?:learn_more|open_help)\(\s*"([^"]*)"|(?:help_link|section_title_help|titled)\(\s*"[^"]*",\s*"([^"]*)""#,
        )
        .unwrap();
        let mut named = 0;
        for entry in std::fs::read_dir(root().join("crates/mezzotint-app/src")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for c in call.captures_iter(&text) {
                let page = c.get(1).or_else(|| c.get(2)).unwrap().as_str();
                assert!(url(page).is_some(), "{}: no guide page {page:?}", path.display());
                named += 1;
            }
        }
        assert!(named > 10, "the scan found the calls ({named})");
    }

    /// Every `**bold**` in the guide is a label the window draws: a registry label, a string the source holds
    /// whole (each part of "A › B"), or one of `DRAWN_ELSEWHERE`.
    #[test]
    fn guide_labels_exist() {
        /// Bold labels built at runtime or drawn by gpui-kit, so no literal holds them whole, each with where.
        const DRAWN_ELSEWHERE: &[&str] = &[
            // the cheat-sheet's key, drawn as a keycap
            "?",
        ];
        // the app's own files, and core's (the viewer's modes are named there)
        let mut source = String::new();
        for dir in ["crates/mezzotint-app/src", "crates/mezzotint-core/src"] {
            for entry in std::fs::read_dir(root().join(dir)).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|e| e == "rs") {
                    source.push_str(&std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let bold = regex::Regex::new(r"(?s)\*\*(.+?)\*\*").unwrap();
        let mut missing = Vec::new();
        for page in GUIDE {
            let text = std::fs::read_to_string(root().join(format!("docs/guide/{page}.md"))).unwrap();
            for c in bold.captures_iter(&text) {
                let label = c[1].split_whitespace().collect::<Vec<_>>().join(" ");
                let found = |l: &str| {
                    crate::actions::ACTIONS.iter().any(|d| d.label == l)
                        || DRAWN_ELSEWHERE.contains(&l)
                        || source.contains(&format!("\"{l}\""))
                        || source.contains(&format!("\"{}\"", l.replace('…', "\\u{2026}")))
                };
                if !label.split(" › ").all(found) {
                    missing.push(format!("{page}: {label}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "bold in the guide but not a label on screen:\n{}",
            missing.join("\n")
        );
    }

    /// The search's own fields each have a row in the guide's table (`query::FIELDS`), so the two can't drift.
    #[test]
    fn guide_lists_every_field() {
        let text = std::fs::read_to_string(root().join("docs/guide/searching.md")).unwrap();
        for f in mezzotint_core::query::FIELDS {
            let name = if f.name.is_empty() { "words" } else { f.name };
            assert!(
                text.contains(&format!("| {name} |")),
                "searching.md has no row for {name}"
            );
        }
    }
}

//! **Report this site…**'s opener (ADR 0042): a new issue on Mezzotint's GitHub, on the `site-broke.yml` form, filled
//! in from the fields the preview showed. The window's fourth browser opener, beside the source pages, About's
//! Release notes and the guide (`addresses::tests::browser_opens_only_in_four_places`): one `open_url` per click,
//! only an address starting `ISSUE_PREFIX`, never under the cover or while locked. Nothing is sent: the browser shows
//! the form, and the owner submits it there or not.

use crate::app::MezzotintApp;
use crate::bookmarklet::encode_uri_component;
use gpui_kit::App;

/// Every address this opener opens starts so.
pub const ISSUE_PREFIX: &str = "https://github.com/TerrorSquad/mezzotint/issues/new?";
/// The longest address it opens, in bytes: browsers and GitHub take about 8 KiB.
pub const MAX_URL: usize = 7_500;
/// What stands in for the steps left out so the address fits.
pub const LEFT_OUT: &str = "(earlier steps left out)";
/// The issue form it fills.
pub const TEMPLATE: &str = "site-broke.yml";

/// What the issue is filled in with, every address already replaced (`log::report`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub title: String,
    /// The version, build, target and packaging (`about::details`).
    pub version: String,
    /// What the download said (the failure's words).
    pub cause: String,
    /// The download's log (`log::report`): its heading, then the steps newest first.
    pub steps: String,
}

impl Fields {
    /// These fields with the steps cut so the issue's address fits in `MAX_URL`: the oldest steps (the last lines,
    /// the log being newest first) go first, and `LEFT_OUT` says so. What the preview shows and what is sent.
    #[must_use]
    pub fn fitted(&self) -> Fields {
        let base = url_with(self, "").len();
        // the title, version and cause are short fixed words (`report_site::fields`): they alone always fit, so only
        // the steps are ever cut
        debug_assert!(
            base + encode_uri_component(LEFT_OUT).len() < MAX_URL,
            "the fixed fields alone fill the address"
        );
        let lines: Vec<&str> = self.steps.lines().collect();
        let encoded: Vec<usize> = lines.iter().map(|l| encode_uri_component(l).len()).collect();
        let newline = encode_uri_component("\n").len();
        let whole = encode_uri_component(&self.steps).len();
        if base + whole <= MAX_URL {
            return self.clone();
        }
        let tail = newline + encode_uri_component(LEFT_OUT).len();
        // the most leading lines that fit with the note after them
        let mut keep = 0;
        let mut used = 0;
        for (i, n) in encoded.iter().enumerate() {
            let more = n + if i > 0 { newline } else { 0 };
            if base + used + more + tail > MAX_URL {
                break;
            }
            used += more;
            keep = i + 1;
        }
        let mut steps = lines[..keep].join("\n");
        if keep > 0 {
            steps.push('\n');
        }
        steps.push_str(LEFT_OUT);
        Fields { steps, ..self.clone() }
    }
}

fn url_with(f: &Fields, steps: &str) -> String {
    format!(
        "{ISSUE_PREFIX}template={TEMPLATE}&title={}&version={}&cause={}&steps={}",
        encode_uri_component(&f.title),
        encode_uri_component(&f.version),
        encode_uri_component(&f.cause),
        encode_uri_component(steps),
    )
}

/// The new issue's address: `ISSUE_PREFIX`, the form, then each field percent-encoded, at most `MAX_URL` bytes
/// (`Fields::fitted`).
#[must_use]
pub fn issue_url(f: &Fields) -> String {
    let fitted = f.fitted();
    url_with(&fitted, &fitted.steps)
}

/// **Open on GitHub**: the issue's address in the browser, once. Nothing under the cover or while locked. Says
/// whether it opened.
pub fn open(app: &MezzotintApp, f: &Fields, cx: &mut App) -> bool {
    if app.hidden || app.is_locked() {
        return false;
    }
    let url = issue_url(f);
    debug_assert!(url.starts_with(ISSUE_PREFIX));
    if !url.starts_with(ISSUE_PREFIX) {
        return false;
    }
    cx.open_url(&url);
    true
}

#[cfg(test)]
mod tests {
    use super::{Fields, ISSUE_PREFIX, LEFT_OUT, MAX_URL, issue_url};
    use std::fmt::Write as _;

    fn fields(steps: &str) -> Fields {
        Fields {
            title: "A site stopped working: Found no pictures".into(),
            version: "Mezzotint 1.2.3; Build: abc".into(),
            cause: "Found no pictures: the site may have changed".into(),
            steps: steps.into(),
        }
    }

    #[test]
    fn issue_url_encodes_fields() {
        let url = issue_url(&fields("Mezzotint log\n\nsite-1 & p1 = 100%"));
        assert_eq!(
            url,
            "https://github.com/TerrorSquad/mezzotint/issues/new?template=site-broke.yml\
             &title=A%20site%20stopped%20working%3A%20Found%20no%20pictures\
             &version=Mezzotint%201.2.3%3B%20Build%3A%20abc\
             &cause=Found%20no%20pictures%3A%20the%20site%20may%20have%20changed\
             &steps=Mezzotint%20log%0A%0Asite-1%20%26%20p1%20%3D%20100%25"
        );
    }

    /// The opener's address is pinned to Mezzotint's own issues (ADR 0042): a change here is a reviewed one.
    #[test]
    fn prefix_pinned() {
        assert_eq!(ISSUE_PREFIX, "https://github.com/TerrorSquad/mezzotint/issues/new?");
        assert_eq!(MAX_URL, 7_500);
        assert!(issue_url(&Fields::default()).starts_with(ISSUE_PREFIX));
    }

    /// A long log keeps its heading and newest steps; the oldest go, said by `LEFT_OUT`, and the address fits.
    #[test]
    fn long_steps_drop_the_oldest() {
        let mut steps = String::from("Mezzotint log, 400 lines, newest first.\n");
        for i in (0..400).rev() {
            let _ = write!(steps, "\n2026-12-14 10:00:00 UTC step {i} · https://site-1/p{i}");
        }
        let f = fields(&steps).fitted();
        assert!(f.steps.starts_with("Mezzotint log, 400 lines"));
        assert!(f.steps.contains("step 399 "), "the newest step stays");
        assert!(!f.steps.contains("step 0 "), "the oldest goes");
        assert!(f.steps.ends_with(LEFT_OUT));
        let url = issue_url(&fields(&steps));
        assert!(url.len() <= MAX_URL, "{}", url.len());
        assert!(url.len() > MAX_URL - 200, "it keeps what fits");
        // a short one is left whole
        assert_eq!(fields("short").fitted(), fields("short"));
    }
}

//! The web addresses the window shows in a row (Downloads, Watching, Read before, the Find panel, the Log, History,
//! the details panel's Source, the arrivals panel): a right-click menu of **Open in browser** and **Copy address**,
//! from the registry's rows (`actions::ADDRESS_MENU`). A plain click opens nothing. Both run at the root, never under
//! the cover or while locked, and only for an `http`/`https` address (`listing::web_page`, the one opener for web
//! pages): one open per click. A row for a gallery out of sight passes no address, so it offers neither.

use crate::actions::{self, CopyAddress, OpenAddress};
use crate::app::MezzotintApp;
use crate::listing::web_page;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, FocusHandle, Global, InteractiveElement, IntoElement, ParentElement, Styled,
};

/// The root's focus, where the menu's actions run (the root view sets it as it opens): a row in a screen's own view
/// can't reach `MezzotintApp`.
pub struct Root(pub FocusHandle);

impl Global for Root {}

/// What a copy says.
pub const COPIED: &str = "Copied the address.";

/// `el` with the address menu when `url` is a web page; as it was otherwise (none, or not http/https).
pub fn menu<E>(el: E, url: Option<&str>, cx: &App) -> AnyElement
where
    E: InteractiveElement + ParentElement + Styled + IntoElement + 'static,
{
    let Some(url) = url.and_then(web_page) else {
        return el.into_any_element();
    };
    let root = cx.try_global::<Root>().map(|r| r.0.clone());
    el.context_menu(move |menu, _, cx| actions::address_menu(menu, &url, root.as_ref(), cx))
        .into_any_element()
}

impl MezzotintApp {
    /// **Open in browser**: `url` in the browser, once. Nothing under the cover, while locked or for an address that
    /// isn't http/https. Says whether it opened.
    pub fn open_address(&self, a: &OpenAddress, cx: &mut App) -> bool {
        if self.hidden || self.is_locked() {
            return false;
        }
        let Some(url) = web_page(&a.url) else { return false };
        cx.open_url(&url);
        true
    }

    /// **Copy address**: `url` on the clipboard as text, with the same refusals as `open_address`.
    pub fn copy_address(&self, a: &CopyAddress, cx: &mut App) -> bool {
        if self.hidden || self.is_locked() {
            return false;
        }
        let Some(url) = web_page(&a.url) else { return false };
        cx.write_to_clipboard(ClipboardItem::new_string(url));
        true
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The window opens a browser in four places only (CLAUDE.md, ADR 0042): the source-page opener
    /// (`listing::web_page`: the grids, the viewer and the address menu), About's Release notes, the site
    /// (`site::open`) and Report this site…'s new issue (`report::open`). A new `open_url` caller has to be one of them.
    #[test]
    fn browser_opens_only_in_four_places() {
        const SOURCE_PAGES: &[&str] = &["addresses.rs", "galleries.rs", "pictures.rs", "viewer.rs"];
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut callers = Vec::new();
        for e in walk(&src) {
            let text = std::fs::read_to_string(&e).unwrap_or_default();
            if text.contains(".open_url(") {
                callers.push(e.strip_prefix(&src).unwrap_or(&e).to_string_lossy().into_owned());
                let name = e.file_name().unwrap_or_default().to_string_lossy();
                if SOURCE_PAGES.contains(&name.as_ref()) {
                    assert!(text.contains("web_page"), "{name} opens only through listing::web_page");
                }
            }
        }
        callers.sort();
        let mut want: Vec<String> = SOURCE_PAGES.iter().map(|s| (*s).to_string()).collect();
        // About's Release notes (ADR 0026), the site (ADR 0036) and Report this site… (ADR 0042)
        want.extend(["app.rs".to_string(), "site.rs".to_string(), "report.rs".to_string()]);
        want.sort();
        assert_eq!(callers, want);
        // the report opens only its pinned issue address, once
        let report = std::fs::read_to_string(src.join("report.rs")).unwrap();
        assert!(
            report.contains("ISSUE_PREFIX"),
            "report.rs opens only under report::ISSUE_PREFIX"
        );
        assert_eq!(report.matches(".open_url(").count(), 1, "report.rs calls open_url once");
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
        out
    }
}

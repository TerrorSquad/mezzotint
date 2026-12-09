//! The Plugins screen's **Directory** tab (ADR 0025, decision 5): the public list of plugins, fetched only when the
//! owner presses **Check the directory** or **Refresh**, never on start or by a timer, and held in memory until the
//! library locks or closes. A listed plugin installs through the same install card as a file, which then says it was
//! checked instead of the unsigned warning; an installed one with a newer entry says **Update available**, and
//! nothing updates by itself. While `directory::ENABLED` is false (the list's repository isn't public yet) the tab
//! says only that the directory isn't open, and asks nothing.

use crate::chrome;
use crate::plugins_screen::PluginsView;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    TestSupportExt as _, div,
};
use mezzotint_core::directory::{self, Entry, Index};
use mezzotint_plugins::grants::{self, Source};
use mezzotint_plugins::manifest::Manifest;
use std::sync::Arc;

/// What the install card says in place of the unsigned warning for a plugin from the directory.
pub const CHECKED: &str = "From the Mezzotint plugin directory, checked: this file is the one the directory lists, \
byte for byte. It can do only what you tick below, and you can take any of it back later.";

/// The directory's list as this session last fetched it. Memory only: let go with the library.
#[derive(Default)]
pub struct Directory {
    pub index: Option<Arc<Index>>,
    /// A fetch (or a listed plugin's file) is on its way.
    pub fetching: bool,
    /// What went wrong last, in the directory's words ("The directory's list didn't check out").
    pub problem: Option<String>,
}

/// Whether the directory may be asked at all in this build (`directory::ENABLED`, or a test's local list).
#[must_use]
pub fn open() -> bool {
    directory::Source::current().open()
}

/// `listed` is a later version than `installed`: dot-separated numbers compared in turn, a missing part as 0; a part
/// that isn't a number compares as text.
#[must_use]
pub fn newer(listed: &str, installed: &str) -> bool {
    let parts = |v: &str| -> Vec<String> { v.trim().split(['.', '-', '+']).map(str::to_owned).collect() };
    let (a, b) = (parts(listed), parts(installed));
    for k in 0..a.len().max(b.len()) {
        let (x, y) = (
            a.get(k).map_or("0", String::as_str),
            b.get(k).map_or("0", String::as_str),
        );
        let order = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            _ => x.cmp(y),
        };
        if order != std::cmp::Ordering::Equal {
            return order == std::cmp::Ordering::Greater;
        }
    }
    false
}

/// The fetched file's manifest against its entry: the same id, version and permissions, or it is refused (a list
/// that says one thing and a file that asks for another).
pub fn matches_entry(m: &Manifest, e: &Entry) -> Result<(), String> {
    let mut listed: Vec<&str> = e.permissions.iter().map(String::as_str).collect();
    listed.sort_unstable();
    listed.dedup();
    let asked: Vec<&str> = m.permissions.iter().map(|p| p.as_str()).collect();
    let mut asked = asked;
    asked.sort_unstable();
    if m.id != e.id {
        return Err(format!("the file is {}, but the directory lists {}", m.id, e.id));
    }
    if m.version != e.version {
        return Err(format!(
            "the file is version {}, but the directory lists {}",
            m.version, e.version
        ));
    }
    if asked != listed {
        return Err("the file asks for other permissions than the directory lists".into());
    }
    Ok(())
}

/// What a listed plugin's row offers: install it, update it, or nothing (installed, the same or a later version).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Install,
    Update,
    Installed,
}

/// The offer for `e` given what is installed. An installed plugin of that id from a file isn't offered an update from
/// the directory: replacing it is the owner's own install.
#[must_use]
pub fn offer(e: &Entry, installed: &[grants::Plugin]) -> Offer {
    match installed.iter().find(|p| p.id == e.id) {
        None => Offer::Install,
        Some(p) if p.source == Source::Directory && newer(&e.version, &p.version) => Offer::Update,
        Some(_) => Offer::Installed,
    }
}

impl PluginsView {
    /// The tab's body: closed, or the button and the list.
    pub(crate) fn directory_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        if !open() {
            return div()
                .id("directory-closed")
                .child(chrome::meta(
                    format!(
                        "{}. When it opens, the plugins it lists will show here, each checked before it installs.",
                        directory::CLOSED
                    ),
                    cx,
                ))
                .test_support()
                .into_any_element();
        }
        let dir = self.directory.read(cx);
        let (fetching, problem, index) = (dir.fetching, dir.problem.clone(), dir.index.clone());
        let label = if self.directory_on || index.is_some() {
            "Refresh"
        } else {
            "Check the directory"
        };
        let refresh = Button::new("directory-refresh")
            .label(label)
            .small()
            .outline()
            .loading(fetching)
            .disabled(fetching)
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(crate::actions::DirectoryRefresh), cx);
            });
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(chrome::meta(
                "Plugins listed in the Mezzotint plugin directory. Mezzotint asks for the list only when you press \
                 the button, sends nothing about you, and checks every file against the signed list.",
                cx,
            ))
            .child(div().flex_shrink_0().child(refresh));
        let mut out = vec![head.into_any_element()];
        if let Some(p) = problem {
            out.push(
                div()
                    .id("directory-problem")
                    .text_color(gpui_kit::component::ActiveTheme::theme(&**cx).danger)
                    .child(chrome::text(p))
                    .test_support()
                    .into_any_element(),
            );
        }
        if let Some(index) = index {
            let installed: Vec<grants::Plugin> = self
                .installed
                .as_ref()
                .and_then(|r| r.as_ref().ok())
                .map_or_else(Vec::new, |rows| rows.iter().map(|r| r.plugin.clone()).collect());
            let rows: Vec<AnyElement> = index
                .plugins
                .iter()
                .map(|e| entry_row(e, offer(e, &installed), fetching, cx))
                .collect();
            if rows.is_empty() {
                out.push(chrome::meta("The directory lists no plugins yet.", cx));
            } else {
                out.push(
                    chrome::boxed_list(Some(&format!("Listed (updated {})", index.updated)), rows, cx)
                        .into_any_element(),
                );
            }
        }
        div()
            .id("directory-tab")
            .flex()
            .flex_col()
            .gap_4()
            .children(out)
            .test_support()
            .into_any_element()
    }
}

/// One listed plugin: its name, version and author, what it is, and Install / Update / Installed.
fn entry_row(e: &Entry, offer: Offer, fetching: bool, cx: &mut Context<PluginsView>) -> AnyElement {
    let id = e.id.clone();
    let button = match offer {
        Offer::Install => Button::new(id_key("directory-install", &e.id))
            .label("Install…")
            .primary(),
        Offer::Update => Button::new(id_key("directory-install", &e.id))
            .label("Update…")
            .primary(),
        Offer::Installed => Button::new(id_key("directory-install", &e.id))
            .label("Installed")
            .ghost()
            .disabled(true),
    }
    .small()
    .disabled(fetching || offer == Offer::Installed)
    .on_click(move |_, window, cx| {
        window.dispatch_action(Box::new(crate::actions::InstallFromDirectory { id: id.clone() }), cx);
    });
    let meta = format!("Version {} · by {}", e.version, e.author);
    let update = (offer == Offer::Update).then(|| {
        div()
            .id(id_key("directory-update", &e.id))
            .font_weight(FontWeight::MEDIUM)
            .child(chrome::text("Update available"))
            .test_support()
    });
    chrome::list_row(id_key("directory-row", &e.id), cx)
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(chrome::text(e.name.clone())),
                )
                .children(update)
                .child(chrome::meta(meta, cx))
                .child(chrome::meta(e.description.clone(), cx))
                .child(chrome::meta(e.homepage.clone(), cx)),
        )
        .child(div().flex_shrink_0().child(button))
        .test_support()
        .into_any_element()
}

/// A stable element id from a plugin id (the list's order may change between fetches): `directory-install-sample`.
#[must_use]
pub fn id_key(what: &str, id: &str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::Name(format!("{what}-{id}").into())
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.2.0", "0.1.9"));
        assert!(newer("0.10", "0.9.9"));
        assert!(newer("1.0.1", "1.0"));
        assert!(!newer("1.0", "1.0.0"));
        assert!(!newer("0.1.0", "0.2.0"));
    }
}

//! The Sites screen's body (review 2026-12-11 L1: it was a section under the Downloads box): every site definition the engine knows (the
//! built-in families and the owner's own files in `<own>/sites/`), each with its on/off switch; a family can be used for a named site; "Try an address" tests the definition that reads it.
//! Every engine call (they read or write `prefs.json`, or ask the site) runs on the background executor.

use crate::chrome::{self, banner, boxed_list, icon_button, list_row, section_title};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription,
    TestSupportExt as _, WeakEntity, Window, div, rems,
};
use mezzotint_core::download::health::{Cause, SiteHealth};
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::download::sites::def::Source;
use mezzotint_core::download::sites::edit::Preview;
use mezzotint_core::download::sites::walk::SiteTest;
use mezzotint_core::download::sites::{GENERIC_LISTING, PluginSiteEntry, SiteEntry, SitesView};
use mezzotint_core::text::plural;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Sites' line once the owner has a definition of their own; **How to write one** beside it opens the guide's page.
pub const HELP: &str = "Write your own in that folder.";
/// Sites' line while none of the definitions is the owner's own file.
pub const NONE_OWN: &str = "You have no definitions of your own yet. Open folder shows where their files go.";
pub const NOT_ENCRYPTED: &str =
    "Your definition files stay plain text in an encrypted library: they name sites, not pictures";
pub const NO_DEFINITION: &str = "No definition: the general reader is used";
pub const NOT_TOML: &str = "Choose a site definition file, one ending in .toml";
/// The health rows' heading.
pub const HEALTH_TITLE: &str = "Sites you download from";
/// Under that heading before anything was downloaded.
pub const HEALTH_EMPTY: &str = "Each site shows here after its first download, with how its downloads went.";

/// A likely cause in plain words.
#[must_use]
pub fn cause_words(c: Cause) -> &'static str {
    match c {
        Cause::Robots => "the site's robots.txt asks downloaders to stay away",
        Cause::BotCheck => "the site shows a bot check or a login page",
        Cause::NotFound => "the galleries or pictures aren't there any more",
        Cause::OnlyThumbnails => "only small copies were found, not the full size",
        Cause::Refused => "the site refuses or slows down downloads",
        Cause::Timeout => "the site takes too long to answer",
        Cause::Other => "the site changed, or its definition reads it wrongly",
        Cause::PluginError => "the plugin that reads this site failed",
        Cause::PluginLimit => "the plugin that reads this site asked for too much",
    }
}

/// A cause a definition could fix: its row links to how to write one.
#[must_use]
pub fn definition_cause(c: Cause) -> bool {
    matches!(c, Cause::OnlyThumbnails | Cause::Other)
}

/// A health row's line, `now_ms` the clock now: "Worked 2 days ago · 3 of the last 10 failed".
#[must_use]
pub fn health_line(h: &SiteHealth, now_ms: u64) -> String {
    let ago = |ms: u64| crate::watching::ago(i64::try_from(now_ms.saturating_sub(ms) / 1000).unwrap_or(i64::MAX));
    let mut parts = vec![h.ok.map_or_else(|| "Hasn't worked yet".to_string(), |ok| format!("Worked {}", ago(ok)))];
    if h.failures > 0 {
        parts.push(format!("{} of the last {} failed", h.failures, h.of));
    }
    parts.join(" · ")
}

/// Open the definition editor on this text; `path` is the owner's file it came from (Save writes it in place).
pub struct EditSite {
    pub text: String,
    pub path: Option<PathBuf>,
}

/// A file picked with **Import…**, described: nothing is written before **Add**.
pub struct Import {
    /// The picked file's name.
    pub file: String,
    pub preview: Preview,
    /// The text the preview describes: what Add saves.
    pub text: String,
    /// Add was pressed on a file that replaces one: Replace confirms.
    pub confirming: bool,
}

/// The source tag a row shows.
#[must_use]
pub fn source_tag(s: &Source) -> &'static str {
    match s {
        Source::Builtin => "Built in",
        Source::User(_) => "Your file",
    }
}

/// A plugin site's source tag: "Plugin: <name>".
#[must_use]
pub fn plugin_tag(e: &PluginSiteEntry) -> String {
    format!("Plugin: {}", e.plugin)
}

/// The plugin that reads `site` (a health row's site), when one does: assigned to it, else naming its host. Its
/// "Read by plugin Example 1.2", so a broken site points at the plugin.
#[must_use]
pub fn plugin_reader<'a>(site: &str, plugins: &'a [PluginSiteEntry]) -> Option<&'a PluginSiteEntry> {
    let on = || plugins.iter().filter(|p| p.on);
    on().find(|p| p.assigned.iter().any(|a| a == site)).or_else(|| {
        on().find(|p| {
            p.covers.split(", ").any(|h| {
                h == site
                    || h.strip_prefix("*.")
                        .is_some_and(|d| site.ends_with(&format!(".{d}")) || site == d)
            })
        })
    })
}

/// A row's summary: the hosts a site definition reads, or "Any site running it" for a family. The sites it is used
/// for follow on the same line, each with its remove ×.
#[must_use]
pub fn summary(e: &SiteEntry) -> String {
    if e.family {
        "Any site running it".to_string()
    } else {
        e.covers.clone()
    }
}

/// A full-size address as a Test shows it: its folder, never the file name or query (which can carry a token).
/// Stricter than the engine's `def::redact` (which keeps query names for errors) on purpose: the Test line is shown
/// beside a picture address, where even the file name can be a token.
#[must_use]
pub fn redacted(address: &str) -> String {
    let no_query = address.split(['?', '#']).next().unwrap_or("");
    let after_scheme = no_query.find("://").map_or(0, |i| i + 3);
    match no_query[after_scheme..].rfind('/') {
        Some(i) => format!("{}…", &no_query[..=after_scheme + i]),
        None => format!("{no_query}/…"),
    }
}

/// What a Test found, in one line.
#[must_use]
pub fn test_line(got: &Result<SiteTest, String>, defs: &[SiteEntry], plugins: &[PluginSiteEntry]) -> String {
    let t = match got {
        Err(e) => return e.clone(),
        Ok(t) if t.page_reader => return NO_DEFINITION.into(),
        Ok(t) => t,
    };
    let name = t.definition.as_deref().map(|id| {
        defs.iter()
            .find(|d| d.id == id)
            .map(|d| d.name.as_str())
            .or_else(|| plugins.iter().find(|p| p.id == id).map(|p| p.name.as_str()))
            .unwrap_or(id)
    });
    if let Some(p) = &t.problem {
        return match name {
            Some(n) => format!("{n}: {p}"),
            None => p.clone(),
        };
    }
    // the engine names the definition of every answer that isn't the page reader's
    let name = name.unwrap_or_default();
    let mut parts = Vec::new();
    if let Some(title) = &t.title {
        parts.push(format!("'{title}'"));
    }
    parts.push(format!(
        "{} on the first page",
        plural(t.pictures, "picture", "pictures")
    ));
    if let Some(full) = &t.first_full {
        parts.push(format!("full size like {}", redacted(full)));
    }
    if t.missing_full > 0 {
        parts.push(format!("{} with no full size for guests", t.missing_full));
    }
    format!("{name}: {}", parts.join(", "))
}

// the flags are independent states of the section (open, banners closed, a Test running, the library encrypted)
#[allow(clippy::struct_excessive_bools)]
pub struct SitesSection {
    pub open: bool,
    /// The engine's list, read when the section opens and after each change.
    pub view: Option<SitesView>,
    /// The file errors' banners were closed (they come back on Reload).
    pub errors_closed: bool,
    /// The family row whose "Use for a site…" box is open.
    pub assigning: Option<usize>,
    /// The owner's definition whose Delete asks now.
    deleting: Option<String>,
    pub host: Entity<InputState>,
    pub address: Entity<InputState>,
    pub testing: bool,
    pub test_line: Option<String>,
    /// What the last change couldn't do.
    pub problem: Option<String>,
    pub encrypted: bool,
    pub import: Option<Import>,
    /// Each site downloaded from, how it went lately (library data: read with the list, drawn only uncovered).
    pub health: Vec<SiteHealth>,
    /// The sites with **Save the source's tags** on (`prefs.json` `sites.<site>.sourceTags`).
    pub source_tags: HashSet<String>,
    downloads: Arc<Downloads>,
    _host_watch: Subscription,
    _address_watch: Subscription,
}

impl SitesSection {
    pub fn new(downloads: Arc<Downloads>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let host = cx.new(|cx| InputState::new(window, cx).placeholder("example.org"));
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("Try an address"));
        let host_watch = cx.subscribe(&host, |v, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                v.assign(cx);
            }
        });
        let address_watch = cx.subscribe(&address, |v, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                v.test(cx);
            }
        });
        SitesSection {
            open: false,
            view: None,
            errors_closed: false,
            assigning: None,
            deleting: None,
            host,
            address,
            testing: false,
            test_line: None,
            problem: None,
            // a field the open library holds: memory only
            encrypted: downloads.encrypted(),
            import: None,
            health: Vec::new(),
            source_tags: HashSet::new(),
            downloads,
            _host_watch: host_watch,
            _address_watch: address_watch,
        }
    }

    /// The Sites screen shows: the list is read the first time (and again on Reload, or after a change).
    pub fn show(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            self.open = true;
            self.load(cx);
            cx.notify();
        }
    }

    /// The count the Sites screen's toolbar shows: definitions and plugin sites, once read.
    #[must_use]
    pub fn count(&self) -> Option<usize> {
        self.view.as_ref().map(|v| v.defs.len() + v.plugins.len())
    }

    /// Runs `work` on the engine off the UI thread, then reads the list again; its error is shown.
    fn change(&mut self, cx: &mut Context<Self>, work: impl FnOnce(&Downloads) -> Result<(), String> + Send + 'static) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (done, view, health, tags) = cx
                .background_spawn(async move {
                    let done = work(&dl);
                    (done, dl.sites(), dl.site_health(), dl.source_tag_sites())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.problem = done.err();
                v.view = Some(view);
                v.health = health;
                v.source_tags = tags;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        self.change(cx, |_| Ok(()));
    }

    /// **Save the source's tags** for one site: its downloads' ends add the tags its definition reads.
    pub fn set_source_tags(&mut self, site: String, on: bool, cx: &mut Context<Self>) {
        // the switch shows the new state at once, while the engine writes it
        if on {
            self.source_tags.insert(site.clone());
        } else {
            self.source_tags.remove(&site);
        }
        self.change(cx, move |dl| dl.set_source_tags(&site, on));
    }

    pub fn set_on(&mut self, id: String, on: bool, cx: &mut Context<Self>) {
        // the switch shows the new state at once, while the engine writes it
        if let Some(e) = self.view.as_mut().and_then(|v| v.defs.iter_mut().find(|d| d.id == id)) {
            e.on = on;
        }
        self.change(cx, move |dl| dl.set_site_on(&id, on));
    }

    /// A plugin site's switch: the same `siteDefinitions` on/off as a definition's.
    pub fn set_plugin_on(&mut self, id: String, on: bool, cx: &mut Context<Self>) {
        if let Some(e) = self
            .view
            .as_mut()
            .and_then(|v| v.plugins.iter_mut().find(|d| d.id == id))
        {
            e.on = on;
        }
        self.change(cx, move |dl| dl.set_site_on(&id, on));
    }

    pub fn start_assign(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.assigning = Some(i);
        self.host.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    /// Saves the open "Use for a site…" box: the family is assigned to the typed host's site.
    pub fn assign(&mut self, cx: &mut Context<Self>) {
        // the definitions' rows first, then the plugin sites'
        let Some(id) = self.assigning.and_then(|i| {
            let view = self.view.as_ref()?;
            view.defs
                .get(i)
                .map(|d| d.id.clone())
                .or_else(|| view.plugins.get(i.checked_sub(view.defs.len())?).map(|p| p.id.clone()))
        }) else {
            return;
        };
        let host = self.host.read(cx).value().trim().to_string();
        if host.is_empty() {
            return;
        }
        self.assigning = None;
        self.change(cx, move |dl| dl.assign_site(&host, Some(&id)).map(|_| ()));
    }

    /// A site's ×: it goes back to whatever reads it without an assignment.
    pub fn unassign(&mut self, site: String, cx: &mut Context<Self>) {
        self.change(cx, move |dl| dl.assign_site(&site, None).map(|_| ()));
    }

    /// **Delete** on the owner's own definition, asked in its row first: its file goes.
    pub fn delete(&mut self, id: String, cx: &mut Context<Self>) {
        self.deleting = None;
        self.change(cx, move |dl| dl.remove_site(&id));
    }

    fn ask_delete(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.deleting = id;
        cx.notify();
    }

    /// **Clear** beside the health rows.
    pub fn clear_health(&mut self, cx: &mut Context<Self>) {
        self.change(cx, |dl| {
            dl.clear_site_health().map_err(|e| crate::screens::problem_text(&e))
        });
    }

    /// The owner's definition's Delete, or its question.
    fn delete_buttons(&self, i: usize, e: &SiteEntry, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(e.source, Source::User(_)) {
            return None;
        }
        let id = e.id.clone();
        if self.deleting.as_ref() != Some(&id) {
            return Some(
                chrome::row_action(("site-delete", i), "Delete")
                    .on_click(cx.listener(move |v, _, _, cx| v.ask_delete(Some(id.clone()), cx)))
                    .into_any_element(),
            );
        }
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child("Delete its file?")
                .child(
                    chrome::button(("site-delete-cancel", i), crate::qa::Kind::Button)
                        .label("Cancel")
                        .outline()
                        .small()
                        .on_click(cx.listener(|v, _, _, cx| v.ask_delete(None, cx))),
                )
                .child(
                    chrome::button(("site-delete-confirm", i), crate::qa::Kind::Button)
                        .label("Delete")
                        .danger()
                        .small()
                        .on_click(cx.listener(move |v, _, _, cx| v.delete(id.clone(), cx))),
                )
                .into_any_element(),
        )
    }

    /// Reads the folder's definitions again; the file errors' banners show anew.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.errors_closed = false;
        self.change(cx, |dl| {
            dl.reload_sites();
            Ok(())
        });
    }

    /// Makes `<own>/sites/` when missing, then opens it with the system.
    pub fn open_folder(&mut self, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { dl.sites_folder() }).await;
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(dir) => cx.open_with_system(&dir),
                    Err(e) => v.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A failed download's **Test on Sites**: its address in the Test box, the last Test's line gone. Nothing is
    /// asked of the site until the owner presses Test.
    pub fn prefill_test(&mut self, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.address
            .update(cx, |s, cx| s.set_value(address.to_string(), window, cx));
        self.test_line = None;
        cx.notify();
    }

    /// Tests the typed address on the background (at most three page requests); the list is read again after, as a
    /// Test that finds a family remembers it for the site.
    pub fn test(&mut self, cx: &mut Context<Self>) {
        let url = self.address.read(cx).value().trim().to_string();
        if url.is_empty() || self.testing {
            return;
        }
        self.testing = true;
        self.test_line = None;
        cx.notify();
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (got, view) = cx
                .background_spawn(async move {
                    let got = dl.test_site(&url);
                    (got, dl.sites())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.testing = false;
                v.test_line = Some(test_line(&got, &view.defs, &view.plugins));
                v.view = Some(view);
                cx.notify();
            });
        })
        .detach();
    }
}

impl EventEmitter<EditSite> for SitesSection {}

impl SitesSection {
    /// **Edit** (the owner's file) or **Edit a copy** (a built-in): its text read off the UI thread, then the editor.
    pub fn edit(&mut self, id: String, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let (text, path) = dl.site_text(&id)?;
                    if path.is_some() {
                        return Ok((text, path));
                    }
                    let taken: Vec<String> = dl.sites().defs.into_iter().map(|d| d.id).collect();
                    Ok::<_, String>((crate::site_editor::copy_of(&text, &id, &taken), None))
                })
                .await;
            let _ = this.update(cx, |v, cx| match got {
                Ok((text, path)) => cx.emit(EditSite { text, path }),
                Err(e) => {
                    v.problem = Some(e);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// **Import…**: the file picker, then the picked file described (read only: no address is asked for).
    pub fn import(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import this definition".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(mut paths))) = picked.await else { return };
            let Some(path) = paths.pop() else { return };
            let _ = this.update(cx, |v, cx| v.preview(path, cx));
        })
        .detach();
    }

    /// The picked file described, off the UI thread: a `.toml` file only, read with the size cap, no address.
    pub fn preview(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let got = if path.extension().is_some_and(|x| x == "toml") {
                cx.background_spawn(async move { dl.preview_site(&path) }).await
            } else {
                Err(NOT_TOML.into())
            };
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok((preview, text)) => {
                        v.problem = None;
                        v.import = Some(Import {
                            file,
                            preview,
                            text,
                            confirming: false,
                        });
                    }
                    Err(e) => v.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **Add** on the preview: saved as the owner's file; one it replaces asks first (**Replace**).
    pub fn add_import(&mut self, cx: &mut Context<Self>) {
        let Some(import) = self.import.as_mut() else { return };
        if !import.preview.problems.is_empty() {
            return;
        }
        if import.preview.replaces.is_some() && !import.confirming {
            import.confirming = true;
            cx.notify();
            return;
        }
        let Some(import) = self.import.take() else { return };
        let replacing = import.preview.replaces;
        self.change(cx, move |dl| {
            dl.save_site(&import.text, replacing.as_deref()).map(|_| ())
        });
    }

    /// **Open in editor**: the imported text, unsaved, in the editor.
    pub fn open_import(&mut self, cx: &mut Context<Self>) {
        if let Some(import) = self.import.take() {
            cx.emit(EditSite {
                text: import.text,
                path: None,
            });
        }
    }

    /// The preview's Cancel, Open in editor and Add (Replace once Add asked; off while the file has problems).
    fn import_buttons(confirming: bool, problems: bool, cx: &mut Context<Self>) -> AnyElement {
        let add = if confirming {
            chrome::button("import-replace", crate::qa::Kind::Button)
                .label("Replace")
                .danger()
        } else {
            chrome::button("import-add", crate::qa::Kind::Button)
                .label("Add")
                .primary()
        };
        chrome::button_row(vec![
            chrome::button("import-cancel", crate::qa::Kind::Button)
                .label("Cancel")
                .ghost()
                .small()
                .on_click(cx.listener(|v, _, _, cx| {
                    v.import = None;
                    cx.notify();
                })),
            chrome::button("import-open", crate::qa::Kind::Button)
                .label("Open in editor")
                .outline()
                .small()
                .on_click(cx.listener(|v, _, _, cx| v.open_import(cx))),
            add.small()
                .disabled(problems)
                .on_click(cx.listener(|v, _, _, cx| v.add_import(cx))),
        ])
    }

    /// The preview of a picked file: what it reads and replaces, its problems, and Open in editor and Add.
    fn import_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let import = self.import.as_ref()?;
        let p = &import.preview;
        let theme = cx.theme();
        let (danger, radius, border, bg) = (theme.danger, theme.radius_lg, theme.border, theme.secondary);
        let kind = match p.kind {
            mezzotint_core::download::sites::def::DefKind::Family => "a family (software many sites run)",
            mezzotint_core::download::sites::def::DefKind::Site => "a site",
        };
        // a file that doesn't parse has no id or name to show: its file name, and its problem below
        let (heading, kind) = if p.id.is_empty() {
            (format!("{}: not a definition Mezzotint can read", import.file), None)
        } else {
            (format!("{} ({}), from {}", p.name, p.id, import.file), Some(kind))
        };
        let mut lines: Vec<AnyElement> = vec![
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(chrome::text(heading))
                .into_any_element(),
        ];
        lines.extend(kind.map(|k| chrome::meta(format!("Reads {k}"), cx)));
        if !p.hosts.is_empty() {
            lines.push(chrome::meta(format!("Hosts: {}", p.hosts.join(", ")), cx));
        }
        if !p.paths.is_empty() {
            lines.push(chrome::meta(format!("Addresses: {}", p.paths.join(", ")), cx));
        }
        if let Some(r) = &p.replaces {
            let file = r.file_name().unwrap_or_default().to_string_lossy();
            lines.push(
                div()
                    .debug_selector(|| "import-replaces".into())
                    .child(chrome::text(format!("Replaces your {file}")))
                    .into_any_element(),
            );
        }
        for (i, e) in p.problems.iter().enumerate() {
            lines.push(
                div()
                    .id(("import-problem", i))
                    .text_color(danger)
                    .child(chrome::text(e.to_string()))
                    .test_support()
                    .into_any_element(),
            );
        }
        let buttons = Self::import_buttons(import.confirming, !p.problems.is_empty(), cx);
        Some(
            div()
                .id("import-preview")
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded(radius)
                .border_1()
                .border_color(border)
                .bg(bg)
                .text_size(rems(0.875))
                .children(lines)
                .child(buttons)
                .test_support()
                .into_any_element(),
        )
    }

    /// The open "Use for a site…" box: a host, then Cancel and Use.
    fn assign_box(&self, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "site-assign-host".into())
                    .flex_1()
                    .child(Input::new(&self.host)),
            )
            .child(
                chrome::button("site-assign-cancel", crate::qa::Kind::Button)
                    .label("Cancel")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.assigning = None;
                        cx.notify();
                    })),
            )
            .child(
                chrome::button("site-assign-save", crate::qa::Kind::Button)
                    .label("Use")
                    .primary()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.assign(cx))),
            )
    }

    /// **Edit** on the owner's file, **Edit a copy** on a built-in.
    fn edit_button(i: usize, source: &Source, id: String, cx: &mut Context<Self>) -> Button {
        let (button, label) = match source {
            Source::User(_) => ("site-edit", "Edit"),
            Source::Builtin => ("site-copy", "Edit a copy"),
        };
        chrome::row_action((button, i), label).on_click(cx.listener(move |v, _, _, cx| v.edit(id.clone(), cx)))
    }

    fn row(&self, i: usize, e: &SiteEntry, cx: &mut Context<Self>) -> AnyElement {
        let assigning = (self.assigning == Some(i)).then(|| self.assign_box(cx));
        let edit = Self::edit_button(i, &e.source, e.id.clone(), cx);
        let delete = self.delete_buttons(i, e, cx);
        let theme = cx.theme();
        let tag = div()
            .debug_selector(move || format!("site-tag-{i}"))
            .flex_none()
            .px_2()
            .rounded(theme.radius)
            .bg(theme.muted)
            .text_size(rems(0.75))
            .text_color(theme.muted_foreground)
            .child(source_tag(&e.source));
        let sites: Vec<AnyElement> = e
            .assigned
            .iter()
            .enumerate()
            .map(|(j, site)| {
                let s = site.clone();
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .child(format!("· {site}"))
                    .child(
                        icon_button(
                            SharedString::from(format!("site-unassign-{i}-{j}")),
                            IconName::Close,
                            "Stop using it here",
                        )
                        .xsmall()
                        .on_click(cx.listener(move |v, _, _, cx| v.unassign(s.clone(), cx))),
                    )
                    .into_any_element()
            })
            .collect();
        let id = e.id.clone();
        let control = div()
            .flex()
            .items_center()
            .gap_2()
            .child(edit)
            .children(delete)
            // the generic listing reads only pages the owner names as listings: the engine refuses it too
            .when(e.family && e.id != GENERIC_LISTING, |d| {
                d.child(
                    chrome::row_action(("site-assign", i), "Use for a site…")
                        .on_click(cx.listener(move |v, _, window, cx| v.start_assign(i, window, cx))),
                )
            })
            .child(
                chrome::switch(("site-on", i))
                    .checked(e.on)
                    .accessibility_label("On")
                    .on_click(cx.listener(move |v, on: &bool, _, cx| v.set_on(id.clone(), *on, cx))),
            )
            .into_any_element();
        list_row(("site", i), cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(e.name.clone()))
                            .child(tag),
                    )
                    .child(
                        div()
                            .debug_selector(move || format!("site-summary-{i}"))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_size(rems(0.875))
                            .text_color(theme.muted_foreground)
                            .child(div().min_w_0().truncate().child(summary(e)))
                            .children(sites),
                    )
                    .children(assigning),
            )
            .child(div().flex_none().child(control))
            .into_any_element()
    }

    /// A plugin site's row: its name, "Plugin: <name>", what it reads and "Read by plugin …", the sites it is used
    /// for, then **Use for a site…** and its switch. `i` counts on from the definitions' rows.
    fn plugin_row(&self, i: usize, j: usize, e: &PluginSiteEntry, cx: &mut Context<Self>) -> AnyElement {
        let assigning = (self.assigning == Some(i)).then(|| self.assign_box(cx));
        let theme = cx.theme();
        let tag = div()
            .debug_selector(move || format!("site-plugin-tag-{j}"))
            .flex_none()
            .px_2()
            .rounded(theme.radius)
            .bg(theme.muted)
            .text_size(rems(0.75))
            .text_color(theme.muted_foreground)
            .child(plugin_tag(e));
        let sites: Vec<AnyElement> = e
            .assigned
            .iter()
            .enumerate()
            .map(|(k, site)| {
                let s = site.clone();
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .child(format!("· {site}"))
                    .child(
                        icon_button(
                            SharedString::from(format!("site-plugin-unassign-{j}-{k}")),
                            IconName::Close,
                            "Stop using it here",
                        )
                        .xsmall()
                        .on_click(cx.listener(move |v, _, _, cx| v.unassign(s.clone(), cx))),
                    )
                    .into_any_element()
            })
            .collect();
        let id = e.id.clone();
        let control = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                chrome::row_action(("site-plugin-assign", j), "Use for a site…")
                    .on_click(cx.listener(move |v, _, window, cx| v.start_assign(i, window, cx))),
            )
            .child(
                chrome::switch(("site-plugin-on", j))
                    .checked(e.on)
                    .accessibility_label("On")
                    .on_click(cx.listener(move |v, on: &bool, _, cx| v.set_plugin_on(id.clone(), *on, cx))),
            );
        list_row(("site-plugin", j), cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(e.name.clone()))
                            .child(tag),
                    )
                    .child(
                        div()
                            .debug_selector(move || format!("site-plugin-summary-{j}"))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_size(rems(0.875))
                            .text_color(theme.muted_foreground)
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("{} · {}", e.covers, e.read_by)),
                            )
                            .children(sites),
                    )
                    .children(assigning),
            )
            .child(div().flex_none().child(control))
            .test_support()
            .into_any_element()
    }

    /// One site's row on **Sites you download from**: when it last worked, how many of the last ten failed, and its
    /// likely cause, with a link to how to write a definition when one could fix it.
    fn health_row(
        i: usize,
        h: &SiteHealth,
        tags_on: bool,
        reader: Option<&PluginSiteEntry>,
        now_ms: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let reader = reader.map(|p| {
            div()
                .debug_selector(move || format!("health-plugin-{i}"))
                .text_size(rems(0.875))
                .text_color(theme.muted_foreground)
                .child(p.read_by.clone())
        });
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let likely = h.likely.map(|c| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .debug_selector(move || format!("health-likely-{i}"))
                        .text_color(danger)
                        .child(format!("Likely: {}", cause_words(c))),
                )
                .when(definition_cause(c), |d| {
                    d.child(
                        chrome::button(("health-fix", i), crate::qa::Kind::Button)
                            .label("How to fix a definition")
                            .link()
                            .on_click(chrome::open_help("sites")),
                    )
                })
        });
        list_row(("health", i), cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(h.site.clone()))
                    .child(
                        div()
                            .debug_selector(move || format!("health-line-{i}"))
                            .text_size(rems(0.875))
                            .text_color(muted)
                            .child(health_line(h, now_ms)),
                    )
                    .children(reader)
                    .children(likely.map(|l| l.text_size(rems(0.875)))),
            )
            .child({
                let site = h.site.clone();
                div().flex_none().child(
                    chrome::switch(("source-tags", i))
                        .checked(tags_on)
                        .label("Save the source's tags")
                        .on_click(cx.listener(move |v, on: &bool, _, cx| v.set_source_tags(site.clone(), *on, cx))),
                )
            })
            .test_support()
            .into_any_element()
    }

    /// **Sites you download from**: one row per site a download, check or read went to; none before the first.
    fn health_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let heading = div()
            .flex()
            .items_center()
            .gap_1()
            .child(section_title(HEALTH_TITLE))
            .child(chrome::help_link("site-health", "sites"))
            .when(!self.health.is_empty(), |d| {
                d.child(div().flex_1()).child(
                    chrome::row_action("site-health-clear", "Clear")
                        .accessibility_label("Clear how each site's downloads went")
                        .on_click(cx.listener(|v, _, _, cx| v.clear_health(cx))),
                )
            });
        // the heading stays before the first download, so its `?` has somewhere to sit
        let body = if self.health.is_empty() {
            chrome::meta(HEALTH_EMPTY, cx).into_any_element()
        } else {
            let now_ms = u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap_or(0);
            let plugins = self.view.as_ref().map_or(&[][..], |v| v.plugins.as_slice());
            let rows: Vec<AnyElement> = self
                .health
                .iter()
                .enumerate()
                .map(|(i, h)| {
                    let reader = plugin_reader(&h.site, plugins);
                    Self::health_row(i, h, self.source_tags.contains(&h.site), reader, now_ms, cx)
                })
                .collect();
            boxed_list(None, rows, cx).into_any_element()
        };
        let list = div()
            .id(if self.health.is_empty() {
                "site-health-empty"
            } else {
                "site-health"
            })
            .flex()
            .flex_col()
            .gap_2()
            .child(heading)
            .child(body)
            .test_support();
        crate::showme::anchor("site-health", list).into_any_element()
    }

    /// "New definition", "Import a definition…", "Open folder" and "Reload".
    fn folder_buttons(cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(crate::showme::anchor(
                "site-editor",
                chrome::button("sites-new", crate::qa::Kind::Button)
                    .icon(IconName::Plus)
                    .label("New definition")
                    .outline()
                    .small()
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::NewSite), cx)),
            ))
            .child(crate::showme::anchor(
                "sites-import",
                // its registry label in full, so it reads and is announced as the menus name it
                chrome::action_button("sites-import", "sites.import")
                    .label(crate::actions::find("sites.import").map_or("Import a definition…", |d| d.label))
                    .outline()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.import(cx))),
            ))
            .child(
                chrome::button("sites-open-folder", crate::qa::Kind::Button)
                    .icon(IconName::FolderOpen)
                    .label("Open folder")
                    .outline()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.open_folder(cx))),
            )
            .child(
                chrome::button("sites-reload", crate::qa::Kind::Button)
                    .icon(IconName::RefreshCw)
                    .label("Reload")
                    .outline()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.reload(cx))),
            )
    }

    /// Where the owner's own files go: the usual hint, or while there are none, a line pointing at Open folder and
    /// the guide.
    fn own_line(view: &SitesView, cx: &mut Context<Self>) -> AnyElement {
        let own = view.defs.iter().any(|e| matches!(e.source, Source::User(_)));
        // where the files go, and how to write one: the guide's page
        div()
            .id(if own { "sites-own" } else { "sites-none-own" })
            .test_support()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(chrome::meta(if own { HELP } else { NONE_OWN }, cx))
            .child(
                chrome::button("sites-own-help", crate::qa::Kind::Button)
                    .label("How to write one")
                    .link()
                    .on_click(chrome::open_help("sites")),
            )
            .into_any_element()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let (radius, danger) = (cx.theme().radius, cx.theme().danger);
        let view = self.view.clone().unwrap_or_default();
        let errors: Vec<AnyElement> = if self.errors_closed {
            Vec::new()
        } else {
            view.errors
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    div()
                        .id(("site-error", i))
                        .debug_selector(move || format!("site-error-{i}"))
                        .rounded(radius)
                        .overflow_hidden()
                        .child(banner(
                            IconName::CircleAlert,
                            e.to_string(),
                            cx.listener(|v, _, _, cx| {
                                v.errors_closed = true;
                                cx.notify();
                            }),
                            cx,
                        ))
                        .into_any_element()
                })
                .collect()
        };
        let defs = view.defs.len();
        let mut rows: Vec<AnyElement> = view.defs.iter().enumerate().map(|(i, e)| self.row(i, e, cx)).collect();
        // the plugin sites after the definitions, with the same switch and "Use for a site…"
        for (j, e) in view.plugins.iter().enumerate() {
            rows.push(self.plugin_row(defs + j, j, e, cx));
        }
        let problem = self.problem.clone().map(|p| {
            div()
                .debug_selector(|| "sites-problem".into())
                .text_size(rems(0.875))
                .text_color(danger)
                .child(p)
        });
        let test = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "site-test-address".into())
                    .flex_1()
                    .child(Input::new(&self.address)),
            )
            .child(
                chrome::button("site-test", crate::qa::Kind::Button)
                    .label(if self.testing { "Testing…" } else { "Test" })
                    .outline()
                    .disabled(self.testing)
                    .on_click(cx.listener(|v, _, _, cx| v.test(cx))),
            );
        let line = self.test_line.clone().map(|l| {
            div()
                .debug_selector(|| "site-test-line".into())
                .text_size(rems(0.875))
                .child(l)
        });
        let column = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .children(errors)
            .children(problem)
            // the controls first, the long list after them, so they never scroll out of reach; Show me's Sites rings
            // the Test, the screen's first control
            .child(crate::showme::anchor("sites", test))
            .children(line)
            .child(Self::folder_buttons(cx))
            .children(self.import_card(cx))
            .child(Self::own_line(&view, cx))
            .when(self.encrypted, |d| {
                d.child(
                    div()
                        .debug_selector(|| "sites-not-encrypted".into())
                        .child(chrome::meta(NOT_ENCRYPTED, cx)),
                )
            })
            // the sites downloaded from (a few) above the definitions (many), so how they went is in sight
            .child(self.health_list(cx))
            .child(boxed_list(None, rows, cx));
        // the list keeps its whole height: the Downloads column scrolls past it
        div()
            .id("sites-body")
            .debug_selector(|| "sites-body".into())
            .flex()
            .flex_col()
            .child(column)
            .test_support()
            .into_any_element()
    }
}

impl Render for SitesSection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sites-section")
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .child(self.body(cx))
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::{NO_DEFINITION, plugin_reader, plugin_tag, redacted, source_tag, summary, test_line};
    use mezzotint_core::download::sites::def::Source;
    use mezzotint_core::download::sites::walk::SiteTest;
    use mezzotint_core::download::sites::{PluginSiteEntry, SiteEntry};
    use std::path::PathBuf;

    fn entry(family: bool, assigned: &[&str]) -> SiteEntry {
        SiteEntry {
            id: "piwigo".into(),
            name: "Piwigo gallery".into(),
            source: Source::Builtin,
            on: true,
            family,
            covers: "example.org, *.example.org".into(),
            assigned: assigned.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    fn plugin_entry(assigned: &[&str]) -> PluginSiteEntry {
        PluginSiteEntry {
            id: "plugin:sample/albums".into(),
            name: "Album pages".into(),
            plugin: "Sample".into(),
            read_by: "Read by plugin Sample 0.1.0".into(),
            on: true,
            covers: "example.org, *.example.net".into(),
            assigned: assigned.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[test]
    fn plugin_reader_by_assignment_or_host() {
        let plugins = [plugin_entry(&["127.0.0.1"])];
        assert_eq!(plugin_tag(&plugins[0]), "Plugin: Sample");
        for site in ["127.0.0.1", "example.org", "photos.example.net", "example.net"] {
            assert!(plugin_reader(site, &plugins).is_some(), "{site}");
        }
        assert!(plugin_reader("example.com", &plugins).is_none());
        let off = [PluginSiteEntry {
            on: false,
            ..plugin_entry(&["127.0.0.1"])
        }];
        assert!(
            plugin_reader("127.0.0.1", &off).is_none(),
            "an off plugin reads nothing"
        );
    }

    #[test]
    fn tags_and_summaries() {
        assert_eq!(source_tag(&Source::Builtin), "Built in");
        assert_eq!(source_tag(&Source::User(PathBuf::from("a.toml"))), "Your file");
        assert_eq!(summary(&entry(false, &[])), "example.org, *.example.org");
        assert_eq!(summary(&entry(true, &[])), "Any site running it");
    }

    #[test]
    fn test_lines() {
        let defs = [entry(true, &[])];
        let t = SiteTest {
            definition: Some("piwigo".into()),
            title: "Harbour".to_string().into(),
            pictures: 100,
            first_full: Some("https://example.org/data/ab/cd.jpg?token=secret".into()),
            missing_full: 1,
            ..SiteTest::default()
        };
        let line = test_line(&Ok(t), &defs, &[]);
        assert_eq!(
            line,
            "Piwigo gallery: 'Harbour', 100 pictures on the first page, full size like https://example.org/data/ab/…, 1 with \
             no full size for guests"
        );
        assert!(!line.contains("secret") && !line.contains("cd.jpg"));
        let no = SiteTest {
            page_reader: true,
            ..SiteTest::default()
        };
        assert_eq!(test_line(&Ok(no), &defs, &[]), NO_DEFINITION);
        // an engine error is shown as it is, whatever its words
        let err = Err("No site definition, said a future engine".into());
        assert_eq!(test_line(&err, &defs, &[]), "No site definition, said a future engine");
        let p = SiteTest {
            definition: Some("piwigo".into()),
            problem: Some("The page didn't load".into()),
            ..SiteTest::default()
        };
        assert_eq!(test_line(&Ok(p), &defs, &[]), "Piwigo gallery: The page didn't load");
        // a plugin site is named by its own name
        let plugins = [plugin_entry(&[])];
        let p = SiteTest {
            definition: Some("plugin:sample/albums".into()),
            problem: Some("The plugin failed".into()),
            ..SiteTest::default()
        };
        assert_eq!(test_line(&Ok(p), &defs, &plugins), "Album pages: The plugin failed");
        assert_eq!(redacted("https://example.org"), "https://example.org/…");
        assert_eq!(redacted("https://example.org/a.jpg#x"), "https://example.org/…");
    }
}

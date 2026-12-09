//! The definition editor (ADR 0018): a site definition's text beside an address and what a Test finds there.
//! Typing checks the text again after a short pause, off the UI thread, with the one `parse` + `validate`, and
//! re-runs the walk over the pages a Test already read: it never asks the site for anything. Only **Test** does,
//! at most three pages a press. The text field is the only copy: nothing is written until **Save**, which asks
//! before replacing a file other than the one opened; leaving with unsaved text asks first.

use crate::app::{MezzotintApp, Screen};
use crate::chrome::{self, action_button, toolbar};
use crate::sites::redacted;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState, Position};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, FocusHandle, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, TestSupportExt as _, WeakEntity, Window, div, rems,
};
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::download::sites::def::{DefError, Paging, SiteDef, Source, parse};
use mezzotint_core::download::sites::edit::TestPages;
use mezzotint_core::download::sites::walk::SiteTest;
use mezzotint_core::text::plural;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The pause after the last key before the text is checked again.
pub const RECHECK_PAUSE: Duration = Duration::from_millis(300);
/// The key context the editor sets: its Test, Save and Close keys.
pub const SITE_EDITOR: &str = "SiteEditor";
pub const LEAVE_ASK: &str = "This definition isn't saved. Leave and lose the changes?";
pub const NO_ADDRESS: &str = "Paste an address the definition reads, then press Test.";

/// A starting point for **New definition**: a gallery page on one site, its pictures linked from the page.
pub const TEMPLATE: &str = r#"format = 1
id = "my-site"
name = "My site"
kind = "site"
hosts = ["example.org"]
paths = ['^/album/(?<album>\d+)$']

[gallery]
title = { css = "h1" }

[list]
url = "{origin}/album/{album}?page={page}"
css = "a.photo"
full = ["href"]
"#;

/// What a check or a Test gave: the result, and how the definition pages (from the text, when it parses).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub got: Result<SiteTest, Vec<DefError>>,
    pub paging: Option<String>,
}

/// How a definition goes from page to page, in a few words.
#[must_use]
pub fn paging_line(def: &SiteDef) -> Option<String> {
    let list = def.list.as_ref()?;
    let a_page = list.per_page.map_or_else(String::new, |n| format!(", {n} a page"));
    let mut line = match list.paging {
        Paging::Number => format!("Pages by number{a_page}"),
        Paging::Offset => format!("Pages by offset{a_page}"),
        Paging::Cursor => "Pages by the cursor each page gives".into(),
        Paging::Next => "Pages by each page's next link".into(),
        Paging::Single => "One page holds every picture".into(),
    };
    if let Some(n) = list.max_pages {
        let n = usize::try_from(n).unwrap_or(usize::MAX);
        line = format!("{line}, at most {}", plural(n, "page", "pages"));
    }
    Some(line)
}

/// A built-in's text as the owner's own copy: a new id (`<id>-copy`, then `-copy-2`…, none of `taken`) and "(copy)"
/// after its name, the rest as it was.
#[must_use]
pub fn copy_of(text: &str, id: &str, taken: &[String]) -> String {
    // more names than taken ids: one is always free
    let new_id = std::iter::once(format!("{id}-copy"))
        .chain((2..=taken.len() + 2).map(|n| format!("{id}-copy-{n}")))
        .find(|c| !taken.contains(c))
        .unwrap_or_default();
    let (mut id_done, mut name_done) = (false, false);
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let key = line.split('=').next().unwrap_or("").trim();
        if !id_done && key == "id" {
            id_done = true;
            out.push(format!("id = \"{new_id}\""));
        } else if !name_done && key == "name" && line.trim_end().ends_with('"') {
            name_done = true;
            let end = line.trim_end();
            out.push(format!("{} (copy)\"", &end[..end.len() - 1]));
        } else {
            out.push(line.to_string());
        }
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// A save's words: the file, and the id when the file is named otherwise (an edited file keeps its name).
#[must_use]
pub fn saved_line(path: &Path, id: &str) -> String {
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    if path.file_stem().is_some_and(|s| s.to_string_lossy() == id) {
        format!("Saved as {file}")
    } else {
        format!("Saved in {file}, its id now {id}")
    }
}

/// What a save asks the background to do.
enum SaveDone {
    Saved(PathBuf, String),
    AskReplace(PathBuf),
    Failed(String),
}

// independent states of the screen (a Test running, a leave asked)
pub struct SiteEditor {
    pub text: Entity<EditorState>,
    pub address: Entity<InputState>,
    /// The owner's file the text came from (or was saved as): Save writes it in place.
    pub path: Option<PathBuf>,
    /// The text as last opened or saved: anything else is unsaved.
    saved: String,
    pub checked: Option<Checked>,
    pub testing: bool,
    /// A save is on its way: Save waits for it.
    pub saving: bool,
    /// The last save's words, or why it didn't.
    pub said: Option<String>,
    /// A save that would write over this file waits for Replace.
    pub replace: Option<PathBuf>,
    /// Leaving with unsaved text: where to, once the owner says Leave.
    pub leave_to: Option<Screen>,
    focus: FocusHandle,
    pages: Arc<TestPages>,
    downloads: Arc<Downloads>,
    app: WeakEntity<MezzotintApp>,
    /// The newest check's number: an older one's answer is dropped.
    generation: u64,
    pending: Option<Task<()>>,
    _watches: [Subscription; 2],
}

impl SiteEditor {
    pub fn new(
        downloads: Arc<Downloads>,
        app: WeakEntity<MezzotintApp>,
        text: &str,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| {
            let mut s = EditorState::new(window, cx);
            s.set_value(text.to_string(), window, cx);
            s
        });
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("An address it reads"));
        let watch = |v: &mut Self, e: &InputEvent, cx: &mut Context<Self>| {
            if matches!(e, InputEvent::Change) {
                v.schedule(cx);
            }
        };
        let text_watch = cx.subscribe(&editor, move |v, _, e: &InputEvent, cx| {
            // a Replace asked for other text no longer stands
            if matches!(e, InputEvent::Change) && v.replace.take().is_some() {
                cx.notify();
            }
            watch(v, e, cx);
        });
        let address_watch = cx.subscribe(&address, move |v, _, e: &InputEvent, cx| watch(v, e, cx));
        let mut v = SiteEditor {
            text: editor,
            address,
            path,
            saved: text.to_string(),
            checked: None,
            testing: false,
            saving: false,
            said: None,
            replace: None,
            leave_to: None,
            focus: cx.focus_handle(),
            pages: Arc::new(TestPages::default()),
            downloads,
            app,
            generation: 0,
            pending: None,
            _watches: [text_watch, address_watch],
        };
        v.run(false, cx);
        v
    }

    fn value(&self, cx: &App) -> String {
        self.text.read(cx).value().to_string()
    }

    /// The text differs from what was opened or last saved.
    #[must_use]
    pub fn unsaved(&self, cx: &App) -> bool {
        self.value(cx) != self.saved
    }

    /// Where the keyboard goes when the editor shows: its text.
    #[must_use]
    pub fn text_focus(&self, cx: &App) -> FocusHandle {
        self.text.read(cx).focus_handle(cx)
    }

    /// A key was typed: the check runs once the typing pauses, a newer key putting it off again.
    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.pending = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(RECHECK_PAUSE).await;
            let _ = this.update(cx, |v, cx| v.run(false, cx));
        }));
    }

    /// Checks the text, and walks it over the address: `fetch` is a Test (up to three pages through the engine),
    /// otherwise only the pages a Test kept are read. Off the UI thread; an older answer is dropped.
    fn run(&mut self, fetch: bool, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let (text, url) = (self.value(cx), self.address.read(cx).value().trim().to_string());
        if fetch {
            self.testing = true;
            cx.notify();
        }
        let (dl, pages) = (self.downloads.clone(), self.pages.clone());
        let asked = (text.clone(), url.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let checked = cx
                .background_spawn(async move {
                    let paging = parse(&text, Source::User("this definition".into()))
                        .ok()
                        .and_then(|d| paging_line(&d));
                    // the engine's own walk needs an address; without one the text is still checked
                    let address = if url.is_empty() { "about:blank" } else { url.as_str() };
                    let got = dl.test_text(&text, address, &pages, fetch && !url.is_empty());
                    let got = got.map(|t| {
                        if url.is_empty() {
                            SiteTest {
                                problem: Some(NO_ADDRESS.into()),
                                ..SiteTest::default()
                            }
                        } else {
                            t
                        }
                    });
                    Checked { got, paging }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                // a Test's answer stands only for the text and address it read; changed since, the pages it kept
                // are walked again for what is there now
                let same = asked == (v.value(cx), v.address.read(cx).value().trim().to_string());
                if fetch {
                    v.testing = false;
                }
                if (fetch && same) || (!fetch && v.generation == generation) {
                    v.checked = Some(checked);
                } else if fetch {
                    v.run(false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **Test**: reads the address with the text, once at a time.
    pub fn test(&mut self, cx: &mut Context<Self>) {
        if !self.testing {
            self.pending = None;
            self.run(true, cx);
        }
    }

    /// **Save**: in place over the file opened; a new file under its id, asking first when one is there.
    /// `replace` is the owner's answer to that ask.
    pub fn save(&mut self, replace: bool, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.saving = true;
        let confirmed = if replace { self.replace.take() } else { None };
        self.replace = None;
        let (text, opened, dl) = (self.value(cx), self.path.clone(), self.downloads.clone());
        let sent = text.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx
                .background_spawn(async move {
                    let id = parse(&text, Source::User("this definition".into())).map_or_default(|d| d.id);
                    // the file opened is written in place, whatever it is called
                    let in_place = opened.filter(|p| p.symlink_metadata().is_ok());
                    if in_place.is_none() && confirmed.is_none() && !id.is_empty() {
                        let target = dl.sites_folder().map(|d| d.join(format!("{id}.toml")));
                        if let Ok(t) = target
                            && t.symlink_metadata().is_ok()
                        {
                            return SaveDone::AskReplace(t);
                        }
                    }
                    match dl.save_site(&text, in_place.or(confirmed).as_deref()) {
                        Ok(p) => SaveDone::Saved(p, id),
                        Err(e) => SaveDone::Failed(e),
                    }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.saving = false;
                match done {
                    SaveDone::Saved(p, id) => {
                        v.said = Some(saved_line(&p, &id));
                        // what was saved: text typed while it was on its way is still unsaved
                        v.saved = sent;
                        v.path = Some(p);
                        // the Sites list shows it when the owner goes back
                        let app = v.app.clone();
                        cx.defer(move |cx| {
                            let _ = app.update(cx, MezzotintApp::refresh_sites);
                        });
                    }
                    SaveDone::AskReplace(p) => {
                        v.said = None;
                        v.replace = Some(p);
                    }
                    SaveDone::Failed(e) => v.said = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **Close** (or Esc): back to Downloads, which asks first when the text isn't saved.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.go(Screen::Downloads, cx);
    }

    /// Goes to `to` through the app (after this update, so the app can read the editor).
    fn go(&self, to: Screen, cx: &mut Context<Self>) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |a, cx| a.go(to, cx));
        });
    }

    /// The app is leaving with unsaved text: the ask shows.
    pub fn ask_leave(&mut self, to: Screen, cx: &mut Context<Self>) {
        self.leave_to = Some(to);
        cx.notify();
    }

    /// **Leave**: the text goes, and the app goes where it was going.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        let Some(to) = self.leave_to.take() else { return };
        // nothing unsaved now: the app's go lets it through
        self.saved = self.value(cx);
        self.go(to, cx);
    }

    /// Puts the caret at the start of a problem's line (1-based).
    pub fn go_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let at = Position::new(u32::try_from(line.saturating_sub(1)).unwrap_or(u32::MAX), 0);
        self.text.update(cx, |s, cx| s.set_cursor_position(at, window, cx));
    }
}

impl SiteEditor {
    /// The result pane: the problems with their lines, or what the walk found.
    fn result(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (danger, muted) = (theme.danger, theme.muted_foreground);
        let mut lines: Vec<AnyElement> = Vec::new();
        let line = |id: &'static str, text: String| {
            div()
                .debug_selector(move || id.into())
                .child(chrome::text(text))
                .into_any_element()
        };
        match self.checked.as_ref().map(|c| (&c.got, &c.paging)) {
            None => lines.push(chrome::meta("Checking…", cx)),
            Some((Err(errors), _)) => {
                for (i, e) in errors.iter().enumerate() {
                    let at = e.line;
                    let words = match at {
                        Some(n) => format!("Line {n}: {}", e.message),
                        None => e.message.clone(),
                    };
                    lines.push(
                        div()
                            .id(("editor-error", i))
                            .text_color(danger)
                            .when(at.is_some(), gpui_kit::Styled::cursor_pointer)
                            .on_click(cx.listener(move |v, _, window, cx| {
                                if let Some(n) = at {
                                    v.go_to_line(n, window, cx);
                                }
                            }))
                            .child(chrome::text(words))
                            .test_support()
                            .into_any_element(),
                    );
                }
            }
            Some((Ok(t), paging)) => {
                if let Some(title) = &t.title {
                    lines.push(line("editor-title", format!("Title: {title}")));
                }
                lines.push(line(
                    "editor-count",
                    format!("{} on the first page", plural(t.pictures, "picture", "pictures")),
                ));
                if let Some(full) = &t.first_full {
                    lines.push(line("editor-full", format!("Full size like {}", redacted(full))));
                }
                if t.missing_full > 0 {
                    lines.push(line(
                        "editor-missing",
                        format!("{} with no full size for guests", t.missing_full),
                    ));
                }
                if let Some(p) = paging {
                    lines.push(line("editor-paging", p.clone()));
                }
                if let Some(p) = &t.problem {
                    lines.push(
                        div()
                            .debug_selector(|| "editor-problem".into())
                            .text_color(if p == NO_ADDRESS { muted } else { danger })
                            .child(chrome::text(p.clone()))
                            .into_any_element(),
                    );
                }
            }
        }
        div()
            .id("editor-result")
            .flex()
            .flex_col()
            .gap_2()
            .text_size(rems(0.875))
            .children(lines)
            .test_support()
            .into_any_element()
    }

    /// The asks over the editor: leaving with unsaved text, replacing a file.
    fn asks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        [
            self.leave_to.is_some().then(|| {
                Self::ask(
                    "editor-leave-ask",
                    LEAVE_ASK.into(),
                    vec![
                        Button::new("editor-stay")
                            .label("Stay")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.leave_to = None;
                                cx.notify();
                            })),
                        Button::new("editor-leave")
                            .label("Leave")
                            .danger()
                            .small()
                            .on_click(cx.listener(|v, _, _, cx| v.leave(cx))),
                    ],
                    cx,
                )
            }),
            self.replace.as_ref().map(|p| {
                let file = p.file_name().unwrap_or_default().to_string_lossy();
                Self::ask(
                    "editor-replace-ask",
                    format!("{file} is already in your sites folder. Replace it with this definition?"),
                    vec![
                        Button::new("editor-replace-cancel")
                            .label("Cancel")
                            .ghost()
                            .small()
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.replace = None;
                                cx.notify();
                            })),
                        Button::new("editor-replace")
                            .label("Replace")
                            .danger()
                            .small()
                            .on_click(cx.listener(|v, _, _, cx| v.save(true, cx))),
                    ],
                    cx,
                )
            }),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// An ask over the editor: its words, then Cancel-like and do-it buttons.
    fn ask(id: &'static str, words: String, buttons: Vec<Button>, cx: &App) -> AnyElement {
        let theme = cx.theme();
        div()
            .id(id)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .bg(theme.muted)
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_1().child(chrome::text(words)))
            .children(buttons)
            .test_support()
            .into_any_element()
    }
}

impl Render for SiteEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match &self.path {
            Some(p) => format!("Edit {}", p.file_name().unwrap_or_default().to_string_lossy()),
            None => "New definition".into(),
        };
        let unsaved = self.unsaved(cx);
        let actions = vec![
            Button::new("editor-test")
                .label(if self.testing { "Testing…" } else { "Test" })
                .outline()
                .small()
                .disabled(self.testing)
                .tooltip_with_action("Test", &crate::actions::TestSite, Some(SITE_EDITOR))
                .on_click(cx.listener(|v, _, _, cx| v.test(cx)))
                .into_any_element(),
            Button::new("editor-save")
                .label("Save")
                .primary()
                .small()
                .disabled(self.saving)
                .tooltip_with_action("Save", &crate::actions::SaveSite, Some(SITE_EDITOR))
                .on_click(cx.listener(|v, _, _, cx| v.save(false, cx)))
                .into_any_element(),
            action_button("editor-close", "editor.close")
                .icon(IconName::Close)
                .on_click(cx.listener(|v, _, _, cx| v.close(cx)))
                .into_any_element(),
        ];
        let meta = unsaved.then(|| SharedString::from("Not saved"));
        let asks = self.asks(cx);
        let said = self.said.clone().map(|s| {
            div()
                .debug_selector(|| "editor-said".into())
                .text_size(rems(0.875))
                .child(chrome::text(s))
        });
        let side = div()
            .w(rems(22.))
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().font_weight(FontWeight::MEDIUM).child(chrome::text("Address")))
            .child(
                div()
                    .debug_selector(|| "editor-address".into())
                    .child(Input::new(&self.address)),
            )
            .children(said)
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(chrome::text("What it finds")),
            )
            .child(self.result(cx));
        div()
            .id("site-editor")
            .track_focus(&self.focus)
            .key_context(SITE_EDITOR)
            .on_action(cx.listener(|v, _: &crate::actions::TestSite, _, cx| v.test(cx)))
            .on_action(cx.listener(|v, _: &crate::actions::SaveSite, _, cx| v.save(false, cx)))
            .on_action(cx.listener(|v, _: &crate::actions::CloseEditor, _, cx| v.close(cx)))
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar(title, meta, actions, cx))
            .children(asks)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap_4()
                    .p_3()
                    .child(
                        div()
                            .id("editor-text")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(Editor::new(&self.text).h_full())
                            .test_support(),
                    )
                    .child(side),
            )
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::{TEMPLATE, copy_of, paging_line, saved_line};
    use mezzotint_core::download::sites::def::{Source, parse};
    use std::path::Path;

    #[test]
    fn copies_take_a_new_id() {
        let text = "# a family\nformat = 1\nid = \"lychee\"\nname = \"Lychee album\"\nkind = \"family\"\n";
        let copy = copy_of(text, "lychee", &[]);
        assert_eq!(
            copy,
            "# a family\nformat = 1\nid = \"lychee-copy\"\nname = \"Lychee album (copy)\"\nkind = \"family\"\n"
        );
        let taken = ["lychee-copy".to_string(), "lychee-copy-2".to_string()];
        assert!(copy_of(text, "lychee", &taken).contains("id = \"lychee-copy-3\""));
    }

    #[test]
    fn template_parses_and_pages() {
        let def = parse(TEMPLATE, Source::Builtin).unwrap();
        assert_eq!(paging_line(&def).as_deref(), Some("Pages by number"));
        let seven = TEMPLATE.replace("css = \"a.photo\"", "per_page = 7\nmax_pages = 3\ncss = \"a.photo\"");
        let def = parse(&seven, Source::Builtin).unwrap();
        assert_eq!(
            paging_line(&def).as_deref(),
            Some("Pages by number, 7 a page, at most 3 pages")
        );
    }

    #[test]
    fn save_lines() {
        assert_eq!(saved_line(Path::new("/s/mine.toml"), "mine"), "Saved as mine.toml");
        assert_eq!(
            saved_line(Path::new("/s/foo.toml"), "bar"),
            "Saved in foo.toml, its id now bar"
        );
    }
}

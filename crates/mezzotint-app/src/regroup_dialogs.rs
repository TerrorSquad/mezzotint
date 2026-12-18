//! Rename, Merge into… and Move to new gallery: one small dialog over the screen each, applying one edit (a merge
//! of several picks is one `Batch`, so it undoes as one). A gallery a download writes to can't be regrouped: the
//! button waits, saying why.

use crate::listing::plural as plural_words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, Window, div, rems,
};
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::edits::Edit;
use std::sync::Arc;

/// What a dialog regroups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Regroup {
    /// A gallery's folder name and its title now.
    Rename { gallery: String, title: String },
    /// The picked galleries' folder names, merged in that order.
    Merge { from: Vec<String> },
    /// Pictures of `from` (its title now) to a new gallery.
    Split {
        from: String,
        title: String,
        files: Vec<String>,
    },
}

/// A screen asks the app to open a dialog.
pub struct RegroupAsk(pub Regroup);

/// The dialog closed: with the edit to apply (its toast words first), or nothing after Esc or a click outside.
pub struct RegroupClosed(pub Option<(String, Edit)>);

/// The words on a disabled button over a gallery in use.
pub const IN_USE: &str = "Wait for its download to finish";

pub struct RegroupDialog {
    pub kind: Regroup,
    /// The title (Rename, Split) or the search over the other galleries (Merge).
    pub input: Entity<InputState>,
    /// Merge: every other gallery (folder, title, both folded for the search once), from the grid's list in memory.
    targets: Vec<(String, String, String)>,
    /// Merge: the gallery picked to merge into.
    pub target: Option<String>,
    downloads: Option<Arc<Downloads>>,
    /// What had the keyboard before it opened, which has it again when it closes.
    pub back: Option<FocusHandle>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<RegroupClosed> for RegroupDialog {}

impl RegroupDialog {
    /// `galleries`: the library's galleries (folder, title), for Merge's list.
    pub fn new(
        kind: Regroup,
        galleries: &[(String, String)],
        downloads: Option<Arc<Downloads>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (value, placeholder) = match &kind {
            Regroup::Rename { title, .. } => (title.clone(), "Title"),
            Regroup::Split { title, .. } => (format!("{title} (part 2)"), "Title"),
            Regroup::Merge { .. } => (String::new(), "Search galleries"),
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value)
        });
        let subscriptions = vec![cx.subscribe(&input, |v: &mut Self, _, e: &InputEvent, cx| match e {
            InputEvent::PressEnter { .. } => v.done(cx),
            // the list follows the search
            InputEvent::Change => cx.notify(),
            _ => {}
        })];
        let targets = match &kind {
            Regroup::Merge { from } => galleries
                .iter()
                .filter(|(n, _)| !from.contains(n))
                .map(|(n, t)| (n.clone(), t.clone(), crate::palette::fold(&format!("{t} {n}"))))
                .collect(),
            _ => Vec::new(),
        };
        RegroupDialog {
            kind,
            input,
            targets,
            target: None,
            downloads,
            back: window.focused(cx),
            _subscriptions: subscriptions,
        }
    }

    /// Merge: the other galleries whose title or folder holds the search's words (any case), in list order.
    #[must_use]
    pub fn shown_targets(&self, cx: &gpui_kit::App) -> Vec<(String, String)> {
        let text = crate::palette::fold(self.input.read(cx).value().as_ref());
        self.targets
            .iter()
            .filter(|(_, _, hay)| text.split_whitespace().all(|w| hay.contains(w)))
            .map(|(n, t, _)| (n.clone(), t.clone()))
            .collect()
    }

    /// The galleries the edit would rewrite.
    fn touched(&self) -> Vec<&str> {
        match &self.kind {
            Regroup::Rename { gallery, .. } => vec![gallery],
            Regroup::Split { from, .. } => vec![from],
            Regroup::Merge { from } => from.iter().map(String::as_str).chain(self.target.as_deref()).collect(),
        }
    }

    /// A download writes to one of them now (a lock per job, asked only while the dialog is open).
    #[must_use]
    pub fn in_use(&self) -> bool {
        let Some(dl) = &self.downloads else { return false };
        let busy = dl.galleries_in_use();
        self.touched().iter().any(|g| busy.contains(*g))
    }

    /// The edit to apply and its toast words; none while it can't run (no target, a blank title).
    #[must_use]
    pub fn edit(&self, cx: &gpui_kit::App) -> Option<(String, Edit)> {
        let text = self.input.read(cx).value().trim().to_string();
        match &self.kind {
            Regroup::Rename { gallery, title } => (!text.is_empty() && text != *title)
                .then(|| ("Renamed the gallery".into(), Edit::Title(gallery.clone(), text))),
            Regroup::Split { from, files, .. } => (!text.is_empty()).then(|| {
                let words = format!(
                    "Moved {} to a new gallery",
                    plural_words(files.len(), "picture", "pictures")
                );
                let edit = Edit::Split {
                    from: from.clone(),
                    files: files.clone(),
                    title: text,
                };
                (words, edit)
            }),
            Regroup::Merge { from } => {
                let into = self.target.clone()?;
                let parts = from
                    .iter()
                    .map(|f| Edit::Merge {
                        from: f.clone(),
                        into: into.clone(),
                    })
                    .collect();
                let words = format!(
                    "Merged {} into one",
                    plural_words(from.len() + 1, "gallery", "galleries")
                );
                Some((words, Edit::Batch(parts)))
            }
        }
    }

    /// The button, or Enter: applies the edit when it can run. In Merge, Enter with no gallery picked takes the
    /// only one the search shows.
    pub fn done(&mut self, cx: &mut Context<Self>) {
        if self.in_use() {
            return;
        }
        if matches!(self.kind, Regroup::Merge { .. }) && self.target.is_none() {
            let shown = self.shown_targets(cx);
            if let [(only, _)] = shown.as_slice() {
                self.target = Some(only.clone());
            }
        }
        if let Some(edit) = self.edit(cx) {
            cx.emit(RegroupClosed(Some(edit)));
        }
    }

    pub fn pick(&mut self, name: String, cx: &mut Context<Self>) {
        self.target = Some(name);
        cx.notify();
    }

    /// Merge: Up and Down move the pick through the galleries the search shows (from the end with none picked).
    pub fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let shown = self.shown_targets(cx);
        if shown.is_empty() {
            return;
        }
        let n = shown.len();
        let at = self
            .target
            .as_ref()
            .and_then(|t| shown.iter().position(|(name, _)| name == t));
        let next = match (at, down) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.pick(shown[next].0.clone(), cx);
    }
}

impl RegroupDialog {
    /// Merge's list: one row per gallery the search shows, the picked one marked.
    fn target_rows(&self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let theme = cx.theme().clone();
        self.shown_targets(cx)
            .into_iter()
            .enumerate()
            .map(|(i, (name, title))| {
                let on = self.target.as_ref() == Some(&name);
                div()
                    .id(SharedString::from(format!("merge-target-{i}")))
                    // the names start where the search field's text does
                    .px_3()
                    .py_1()
                    .rounded(rems(0.375))
                    .cursor_pointer()
                    .truncate()
                    .when(on, |d| d.bg(theme.accent).text_color(theme.accent_foreground))
                    .hover(|s| s.bg(theme.accent))
                    .on_click(cx.listener(move |v, _, _, cx| v.pick(name.clone(), cx)))
                    .child(title)
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for RegroupDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (heading, field, button, label) = match &self.kind {
            Regroup::Rename { .. } => ("Rename gallery".to_string(), "rename-title", "rename-confirm", "Rename"),
            Regroup::Split { files, .. } => (
                format!(
                    "Move {} to a new gallery",
                    plural_words(files.len(), "picture", "pictures")
                ),
                "split-title",
                "split-confirm",
                "Move",
            ),
            Regroup::Merge { from } => (
                format!("Merge {} into…", plural_words(from.len(), "gallery", "galleries")),
                "merge-search",
                "merge-confirm",
                "Merge",
            ),
        };
        let merging = matches!(self.kind, Regroup::Merge { .. });
        let busy = self.in_use();
        let ready = self.edit(cx).is_some();
        div()
            .id("regroup-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(RegroupClosed(None));
                }),
            )
            .flex()
            .items_start()
            .justify_center()
            .pt(rems(6.))
            .child(
                div()
                    .id("regroup-dialog")
                    .test_support()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(
                        cx.listener(move |v, e: &KeyDownEvent, _, cx| match e.keystroke.key.as_str() {
                            "escape" => {
                                cx.stop_propagation();
                                cx.emit(RegroupClosed(None));
                            }
                            key @ ("up" | "down") if merging => {
                                cx.stop_propagation();
                                v.step(key == "down", cx);
                            }
                            _ => {}
                        }),
                    )
                    .w(rems(28.))
                    .max_w_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .map(|d| crate::chrome::dialog_card(d, cx))
                    .child(crate::chrome::section_title(heading))
                    .child(div().id(field).child(Input::new(&self.input)).test_support())
                    .when(merging, |d| {
                        d.child(
                            div()
                                .id("merge-targets")
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .max_h(rems(16.))
                                .overflow_y_scroll()
                                .children(self.target_rows(cx)),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            // Esc's way out as a button too, as every other dialog has it
                            .child(
                                Button::new("regroup-cancel")
                                    .label("Cancel")
                                    .outline()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(RegroupClosed(None)))),
                            )
                            .child(
                                Button::new(button)
                                    .label(label)
                                    .primary()
                                    .disabled(busy || !ready)
                                    .when(busy, |b| b.tooltip(IN_USE))
                                    .on_click(cx.listener(|v, _, _, cx| v.done(cx))),
                            ),
                    ),
            )
    }
}

//! The tag editor: one overlay for one gallery or picture or many at once. Chips show the tags the targets carry
//! ("on 3 of 7" when only some do), typing suggests the library's tags, and Done applies one `Tags` or
//! `PictureTags` edit, so a bulk tagging undoes as one. Done reads the targets' tags again and applies only the chips
//! added and removed to them, so a tag the engine added meanwhile (Save the source's tags) stays.

use crate::tag_groups_settings::with_tags;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, AsyncApp, Context, Div, ElementId, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, WeakEntity,
    Window, div, rems,
};
use mezzotint_core::edits::Edit;
use mezzotint_core::labels::TagGroup;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::organise::{clean_tag, clean_tags};
use std::collections::HashSet;
use std::sync::Arc;

use crate::suggest_view::{self, Offer, Offers};

/// Suggestions shown under the field at most.
const SUGGESTIONS: usize = 8;

/// What the editor tags: gallery folder names, (gallery, file) pictures, or a tag group's tags (Settings › Tag
/// groups: the list as it is, and which group).
#[derive(Debug, Clone, PartialEq)]
pub enum TagTarget {
    Galleries(Vec<String>),
    Pictures(Vec<(String, String)>),
    Group { groups: Vec<TagGroup>, at: usize },
}

impl TagTarget {
    fn len(&self) -> usize {
        match self {
            TagTarget::Galleries(v) => v.len(),
            TagTarget::Pictures(v) => v.len(),
            TagTarget::Group { .. } => 1,
        }
    }
}

/// A screen asks the app to open the editor over these.
pub struct TagAsk(pub TagTarget);

/// The editor closed: with the edit to apply (its toast words first) after Done or Esc, or nothing.
pub struct TagsClosed(pub Option<(String, Edit)>);

pub struct TagEditor {
    pub target: TagTarget,
    pub input: Entity<InputState>,
    /// The chips shown, in order: what the targets carry, less what was removed, plus what was added.
    pub chips: Vec<String>,
    /// The library's tags that start with (then hold) the typed text, most used first.
    pub suggestions: Vec<String>,
    /// The suggestion Enter takes.
    pub highlighted: usize,
    /// Each target's tags when it opened, in target order; none until read.
    current: Option<Vec<Vec<String>>>,
    added: Vec<String>,
    removed: HashSet<String>,
    /// Every tag with its use count (`all_tags`), in memory only while the editor is open.
    all: Vec<(String, usize)>,
    /// What had the keyboard before it opened, which has it again when it closes.
    pub back: Option<FocusHandle>,
    lib: Arc<OpenLibrary>,
    /// Done was pressed: the targets' tags are being read again before it closes.
    closing: bool,
    /// Tags the targets carry that aren't written yet (a pass's, Go through one by one): the editor opens on them and
    /// Done builds over them, in place of the library's.
    pub pending: Option<Vec<Vec<String>>>,
    /// Suggested tags for picture targets while Search by look is on (`suggest_view`), and the task working them out.
    pub offer: Option<Offer>,
    offering: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TagsClosed> for TagEditor {}

impl Offers for TagEditor {
    /// A pending chip, written on Done as a typed tag is.
    fn accept(&mut self, word: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.add(word);
        self.suggest(cx);
        self.input.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Hidden for every picked picture until the session ends.
    fn dismiss(&mut self, word: &str, cx: &mut Context<Self>) {
        if let TagTarget::Pictures(pictures) = &self.target
            && let Some(s) = suggest_view::current(cx).and_then(|s| s.upgrade())
        {
            s.dismiss(pictures, word);
        }
        if let Some(Offer::Ready(words)) = &mut self.offer {
            words.retain(|s| s.word != word);
        }
        cx.notify();
    }
}

impl TagEditor {
    /// The editor over `target`; the targets' tags and the suggestions are read off the UI thread at once.
    pub fn new(lib: Arc<OpenLibrary>, target: TagTarget, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a tag"));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |v: &mut Self, input, e: &InputEvent, window, cx| {
                match e {
                    InputEvent::Change => {
                        let text = input.read(cx).value().to_string();
                        if let Some((done, rest)) = text.rsplit_once(',') {
                            // a comma adds what was typed before it, as it was typed
                            for part in done.split(',') {
                                v.add(part);
                            }
                            let rest = rest.to_string();
                            input.update(cx, |s, cx| s.set_value(rest, window, cx));
                        }
                        v.suggest(cx);
                    }
                    InputEvent::PressEnter { .. } => v.enter(window, cx),
                    _ => {}
                }
            }),
        ];
        let editor = TagEditor {
            target: target.clone(),
            input,
            chips: Vec::new(),
            suggestions: Vec::new(),
            highlighted: 0,
            current: None,
            added: Vec::new(),
            removed: HashSet::new(),
            all: Vec::new(),
            back: window.focused(cx),
            lib: lib.clone(),
            closing: false,
            pending: None,
            offer: None,
            offering: None,
            _subscriptions: subscriptions,
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { read_tags(&lib, &target) }).await;
            let _ = this.update(cx, |v, cx| {
                // one that won't read leaves the editor empty-handed: nothing applied can drop a tag it didn't see
                if let Ok((current, all)) = got {
                    v.current = Some(v.pending.clone().unwrap_or(current));
                    v.all = all;
                    v.refresh();
                    v.suggest(cx);
                    v.offering = v.start_offer(cx);
                }
                cx.notify();
            });
        })
        .detach();
        editor
    }

    /// Suggested tags for picture targets (one, or what a selection shares), while Search by look is on; none for
    /// galleries or a tag group.
    fn start_offer(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        let TagTarget::Pictures(pictures) = &self.target else {
            return None;
        };
        let s = suggest_view::current(cx)?;
        let n = self.target.len();
        // a tag every picked picture has already isn't offered
        let have: Vec<String> = self.chips.iter().filter(|t| self.count(t) == n).cloned().collect();
        let (lib, pictures, exec) = (self.lib.clone(), pictures.clone(), cx.background_executor().clone());
        Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let offer = cx
                .background_spawn(suggest_view::offer(s, lib, pictures, have, exec))
                .await;
            let _ = this.update(cx, |v, cx| {
                v.offer = offer;
                v.offering = None;
                cx.notify();
            });
        }))
    }

    /// The words offered now: none a chip already puts on every target.
    fn offered(&self) -> Option<Offer> {
        let n = self.target.len();
        match &self.offer {
            Some(Offer::Ready(words)) => Some(Offer::Ready(
                words.iter().filter(|s| self.count(&s.word) < n).cloned().collect(),
            )),
            other => other.clone(),
        }
    }

    /// The **Suggested** row, for picture targets while Search by look is on.
    fn suggested(&self, cx: &mut Context<Self>) -> Option<Div> {
        let offered = self.offered();
        if offered.is_none() && self.offering.is_none() {
            return None;
        }
        suggest_view::current(cx)?;
        let muted = cx.theme().muted_foreground;
        let body = suggest_view::row("tag-suggest", offered.as_ref(), muted, cx);
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(rems(0.75))
                        .text_color(muted)
                        .child(SharedString::from("Suggested").test_text("Suggested")),
                )
                .child(body),
        )
    }

    /// How many targets carry `tag` now.
    #[must_use]
    pub fn count(&self, tag: &str) -> usize {
        if self.added.iter().any(|t| t == tag) {
            return self.target.len();
        }
        if self.removed.contains(tag) {
            return 0;
        }
        self.current
            .iter()
            .flatten()
            .filter(|tags| tags.iter().any(|t| t == tag))
            .count()
    }

    fn refresh(&mut self) {
        let mut chips: Vec<String> = Vec::new();
        for t in self.current.iter().flatten().flatten().chain(&self.added) {
            if !self.removed.contains(t) && !chips.contains(t) {
                chips.push(t.clone());
            }
        }
        self.chips = chips;
    }

    /// Adds a typed tag to every target (cleaned; nothing when it cleans to nothing).
    pub fn add(&mut self, raw: &str) {
        let Some(tag) = clean_tag(raw) else { return };
        self.removed.remove(&tag);
        if !self.added.contains(&tag) {
            self.added.push(tag);
        }
        self.refresh();
    }

    /// Takes `tag` off every target that has it.
    pub fn remove(&mut self, tag: &str, cx: &mut Context<Self>) {
        self.added.retain(|t| t != tag);
        self.removed.insert(tag.to_string());
        self.refresh();
        self.suggest(cx);
    }

    /// Enter: the highlighted suggestion, else what was typed; in the empty field, Done (so tagging needs no mouse).
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().to_string();
        if typed.trim().is_empty() {
            if self.current.is_some() {
                self.done(cx);
            }
            return;
        }
        let pick = self.suggestions.get(self.highlighted).cloned().unwrap_or(typed);
        self.add(&pick);
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.suggest(cx);
    }

    /// Clicks a suggestion.
    pub fn choose(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tag) = self.suggestions.get(i).cloned() {
            self.add(&tag);
            self.input.update(cx, |s, cx| s.set_value("", window, cx));
            self.suggest(cx);
            self.input.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    /// The suggestions for the typed text: tags starting with it, then tags holding it, most used first; none for
    /// an empty field, and none a chip already puts on every target.
    fn suggest(&mut self, cx: &mut Context<Self>) {
        let typed = self.input.read(cx).value().trim().to_lowercase();
        let n = self.target.len();
        self.suggestions = if typed.is_empty() {
            Vec::new()
        } else {
            let open = |t: &&String| self.count(t) < n;
            let tags = self.all.iter().map(|(t, _)| t);
            tags.clone()
                .filter(|t| t.starts_with(&typed))
                .chain(tags.filter(|t| !t.starts_with(&typed) && t.contains(&typed)))
                .filter(open)
                .take(SUGGESTIONS)
                .cloned()
                .collect()
        };
        self.highlighted = 0;
        cx.notify();
    }

    /// Done: one edit with every target whose tags change, and the words its toast says, over the tags read when it
    /// opened.
    #[must_use]
    pub fn edit(&self) -> Option<(String, Edit)> {
        self.edit_over(self.current.as_ref()?)
    }

    /// `edit` over `current` (each target's tags now): the chips added and removed, applied to them.
    #[must_use]
    pub fn edit_over(&self, current: &[Vec<String>]) -> Option<(String, Edit)> {
        let after = |had: &[String]| -> Vec<String> {
            let kept = had.iter().filter(|t| !self.removed.contains(*t));
            clean_tags(kept.chain(&self.added).map(String::as_str))
        };
        let (edit, n, noun) = match &self.target {
            TagTarget::Galleries(names) => {
                let changed: Vec<(String, Vec<String>)> = names
                    .iter()
                    .zip(current)
                    .map(|(g, had)| (g.clone(), had, after(had)))
                    .filter(|(_, had, new)| *had != new)
                    .map(|(g, _, new)| (g, new))
                    .collect();
                let n = changed.len();
                (Edit::Tags(changed), n, if n == 1 { "gallery" } else { "galleries" })
            }
            TagTarget::Pictures(ids) => {
                let changed: Vec<(String, String, Vec<String>)> = ids
                    .iter()
                    .zip(current)
                    .map(|((g, f), had)| (g.clone(), f.clone(), had, after(had)))
                    .filter(|(_, _, had, new)| *had != new)
                    .map(|(g, f, _, new)| (g, f, new))
                    .collect();
                let n = changed.len();
                (
                    Edit::PictureTags(changed),
                    n,
                    if n == 1 { "picture" } else { "pictures" },
                )
            }
            TagTarget::Group { groups, at } => {
                let (had, g) = (current.first()?, groups.get(*at)?);
                let new = after(had);
                if *had == new {
                    return None;
                }
                let words = format!("Changed the tags of {}", g.name);
                return Some((words, Edit::TagGroups(with_tags(groups, *at, &new))));
            }
        };
        if n == 0 {
            return None;
        }
        let verb = if self.added.is_empty() { "Untagged" } else { "Tagged" };
        Some((format!("{verb} {n} {noun}"), edit))
    }

    /// Done: reads the targets' tags again off the UI thread, then closes with the edit over them (none when
    /// nothing changes), so tags written while it was open aren't lost. A read that fails uses the tags it opened on.
    pub fn done(&mut self, cx: &mut Context<Self>) {
        if self.closing || self.current.is_none() {
            return;
        }
        self.closing = true;
        // nothing on disk to read again: the pending tags are what the targets carry
        if let Some(pending) = self.pending.clone() {
            let edit = self.edit_over(&pending);
            cx.emit(TagsClosed(edit));
            return;
        }
        let (lib, target) = (self.lib.clone(), self.target.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let fresh = cx.background_spawn(async move { read_tags(&lib, &target) }).await;
            let _ = this.update(cx, |v, cx| {
                let edit = match &fresh {
                    Ok((now, _)) => v.edit_over(now),
                    Err(_) => v.edit(),
                };
                cx.emit(TagsClosed(edit));
            });
        })
        .detach();
    }

    /// Backspace in an empty field takes the last chip off; the arrows move between suggestions. Esc closes as Done
    /// does: a chip on screen reads as made, so it is kept (one undoable edit), and only half-typed text, never shown
    /// as a chip, is let go.
    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let empty = self.input.read(cx).value().is_empty();
        match e.keystroke.key.as_str() {
            "backspace" if empty => {
                if let Some(last) = self.chips.last().cloned() {
                    cx.stop_propagation();
                    self.remove(&last, cx);
                }
            }
            "escape" => {
                cx.stop_propagation();
                self.done(cx);
            }
            "down" if !self.suggestions.is_empty() => {
                cx.stop_propagation();
                self.highlighted = (self.highlighted + 1) % self.suggestions.len();
                cx.notify();
            }
            "up" if !self.suggestions.is_empty() => {
                cx.stop_propagation();
                self.highlighted = (self.highlighted + self.suggestions.len() - 1) % self.suggestions.len();
                cx.notify();
            }
            _ => {}
        }
    }

    fn chip_row(&self, cx: &mut Context<Self>) -> Div {
        let n = self.target.len();
        let chips = self.chips.iter().enumerate().map(|(i, tag)| {
            let on = self.count(tag);
            let text = if n > 1 && on < n {
                format!("{tag} (on {on} of {n})")
            } else {
                tag.clone()
            };
            let gone = tag.clone();
            // the × says a click takes it off
            chip(SharedString::from(format!("tag-chip-{i}")), format!("{text} ×"), cx)
                .cursor_pointer()
                .on_click(cx.listener(move |v, _, _, cx| v.remove(&gone, cx)))
                .test_support()
        });
        div().flex().flex_wrap().gap_1().children(chips)
    }
}

/// Each target's tags (cleaned) and the library's tags, read from the files and the index.
/// Each target's tags, and every tag with its use count.
type Read = (Vec<Vec<String>>, Vec<(String, usize)>);

fn read_tags(lib: &OpenLibrary, target: &TagTarget) -> Result<Read, String> {
    let problem = |e: mezzotint_core::paths::LibraryError| crate::screens::problem_text(&e);
    let current = match target {
        TagTarget::Galleries(names) => {
            let list = lib.galleries().map_err(problem)?;
            names
                .iter()
                .map(|n| {
                    list.iter()
                        .find(|g| &g.name == n)
                        .map_or_else(Vec::new, |g| clean_tags(g.tags.iter().map(String::as_str)))
                })
                .collect()
        }
        TagTarget::Pictures(ids) => {
            let mut by_gallery = std::collections::HashMap::new();
            let mut out = Vec::new();
            for (g, f) in ids {
                if !by_gallery.contains_key(g) {
                    by_gallery.insert(g.clone(), lib.picture_tags(g).map_err(problem)?);
                }
                let tags = by_gallery[g].get(f).cloned().unwrap_or_default();
                out.push(clean_tags(tags.iter().map(String::as_str)));
            }
            out
        }
        TagTarget::Group { groups, at } => vec![groups.get(*at).map_or_default(|g| g.tags.clone())],
    };
    Ok((current, lib.all_tags().map_err(problem)?))
}

/// A small tag pill: text, a tag's colours from the theme. Clickable where the caller makes it so.
/// A chip whose text is a grouped tag takes the group's colour (`tag_groups_settings::chip_colour`).
pub fn chip(id: impl Into<ElementId>, text: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let text: SharedString = text.into();
    let group = crate::tag_groups_settings::chip_colour(&text, cx);
    div()
        .id(id.into())
        .flex_shrink_0()
        .px_1p5()
        .rounded(rems(0.375))
        .text_size(rems(0.75))
        .line_height(rems(1.125))
        .border_1()
        .border_color(theme.border)
        .bg(theme.secondary)
        .text_color(theme.secondary_foreground)
        .when_some(group, |d, c| d.border_color(c).bg(c.opacity(0.16)))
        .hover(move |s| s.bg(group.map_or(theme.secondary_hover, |c| c.opacity(0.28))))
        // tests find it and read its text (nothing in the app's own build)
        .child(text.clone().test_text(text))
}

/// `tag:<tag>` as the search box takes it.
#[must_use]
pub fn tag_query(tag: &str) -> String {
    mezzotint_core::query::Query {
        clauses: vec![mezzotint_core::query::Clause {
            not: false,
            term: mezzotint_core::query::Term::Tag(tag.to_string()),
        }],
    }
    .to_string()
}

impl Render for TagEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chips = self.chip_row(cx);
        let theme = cx.theme().clone();
        let n = self.target.len();
        let heading = match (&self.target, n) {
            (TagTarget::Galleries(_), 1) => "Tags of this gallery".to_string(),
            (TagTarget::Galleries(_), n) => format!("Tags of {n} galleries"),
            (TagTarget::Pictures(_), 1) => "Tags of this picture".to_string(),
            (TagTarget::Pictures(_), n) => format!("Tags of {n} pictures"),
            (TagTarget::Group { groups, at }, _) => {
                format!("Tags of {}", groups.get(*at).map_or("the group", |g| g.name.as_str()))
            }
        };
        let suggested = self.suggested(cx);
        let suggestions = self.suggestions.iter().enumerate().map(|(i, tag)| {
            div()
                .id(SharedString::from(format!("tag-suggestion-{i}")))
                .px_2()
                .py_1()
                .rounded(rems(0.375))
                .cursor_pointer()
                .when(i == self.highlighted, |d| {
                    d.bg(theme.accent).text_color(theme.accent_foreground)
                })
                .hover(|s| s.bg(theme.accent))
                .on_click(cx.listener(move |v, _, window, cx| v.choose(i, window, cx)))
                .child(SharedString::from(tag.clone()).test_text(tag.clone()))
                .test_support()
        });
        let loading = self.current.is_none();
        div()
            .id("tag-editor-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(TagsClosed(None));
                }),
            )
            .flex()
            .items_start()
            .justify_center()
            .pt(rems(6.))
            .child(
                div()
                    .id("tag-editor")
                    .test_support()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(Self::key))
                    .on_action(cx.listener(|v, a: &crate::actions::AcceptSuggestion, window, cx| {
                        v.accept(&a.word, window, cx);
                    }))
                    .on_action(cx.listener(|v, a: &crate::actions::DismissSuggestion, _, cx| {
                        v.dismiss(&a.word, cx);
                    }))
                    .w(rems(28.))
                    .max_w_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .map(|d| crate::chrome::dialog_card(d, cx))
                    .child(crate::chrome::section_title(heading))
                    .child(chips)
                    .child(div().id("tag-input").child(Input::new(&self.input)).test_support())
                    .children(suggested)
                    .when(!self.suggestions.is_empty(), |d| {
                        d.child(div().flex().flex_col().gap_0p5().children(suggestions))
                    })
                    .child(
                        div().flex().justify_end().child(
                            Button::new("tag-done")
                                .label("Done")
                                .primary()
                                .disabled(loading)
                                .on_click(cx.listener(|v, _, _, cx| v.done(cx))),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::tag_query;

    #[test]
    fn tag_query_round_trips() {
        assert_eq!(tag_query("beach"), "tag:beach");
        assert_eq!(tag_query("red car"), "tag:\"red car\"");
    }
}

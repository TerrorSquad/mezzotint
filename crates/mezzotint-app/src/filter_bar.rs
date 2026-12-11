//! The filter bar: a row of chips under a grid's toolbar, each editing one field of the search's query through
//! `Query::set` and writing the canonical text back into the box. The text stays the one source of truth: a chip
//! reads its value from the query, so typing and clicking are one path. Also the inline name field that saves a
//! search as a smart folder (`SaveSearch`, which the app turns into an `Edit::SmartFolders`).

use crate::chrome;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle, ToggleVariants as _};
use gpui_kit::component::input::{self, Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Subscription, WeakEntity, Window, div, rems,
};
use mezzotint_core::collections::MAX_NAME;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::query::{Clause, Cmp, Field, Query, Shape, Term};
use mezzotint_core::smart::{MAX_SMART, Place};
use std::rc::Rc;
use std::sync::Arc;

/// Which grid the bar is over: sizes on Galleries are a whole gallery's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridKind {
    Galleries,
    Pictures,
}

/// The chips that pick one value from a list, in the bar's order: (field, element id, name).
pub const CHIPS: &[(Field, &str, &str)] = &[
    (Field::Shape, "filter-shape", "Shape"),
    (Field::Type, "filter-type", "Type"),
    (Field::Size, "filter-size", "Size"),
    (Field::Width, "filter-width", "Width"),
    (Field::Added, "filter-added", "Added"),
    (Field::Site, "filter-site", "Site"),
];

/// What a chip's first row says, and what it reads while its field is empty.
pub const ANY: &str = "Any";
/// What a chip reads while its field holds something none of its rows writes (a typed `w<300`).
pub const CUSTOM: &str = "Custom";

const KIB: u64 = 1024;

fn clause(term: Term) -> Vec<Clause> {
    vec![Clause { not: false, term }]
}

/// A chip's rows: (label, the field's clauses it writes). The first is Any (no clause).
#[must_use]
pub fn choices(field: Field, grid: GridKind, sites: &[(String, usize)], year: i16) -> Vec<(String, Vec<Clause>)> {
    let mut out = vec![(ANY.to_string(), Vec::new())];
    let mut add = |label: &str, term: Term| out.push((label.to_string(), clause(term)));
    match field {
        Field::Shape => {
            for (label, s) in [
                ("Portrait", Shape::Portrait),
                ("Landscape", Shape::Landscape),
                ("Square", Shape::Square),
                ("Panorama", Shape::Panorama),
            ] {
                add(label, Term::Shape(s));
            }
        }
        Field::Type => {
            for (label, t) in [
                ("JPEG", "jpg"),
                ("PNG", "png"),
                ("WebP", "webp"),
                ("GIF", "gif"),
                ("JPEG XL", "jxl"),
                ("AVIF", "avif"),
                ("Video", "video"),
            ] {
                add(label, Term::Type(t.into()));
            }
        }
        Field::Size => {
            let mut steps = vec![
                ("over 100 KB", 100 * KIB),
                ("over 1 MB", KIB * KIB),
                ("over 5 MB", 5 * KIB * KIB),
                ("over 20 MB", 20 * KIB * KIB),
            ];
            if grid == GridKind::Galleries {
                // a gallery's size: bigger steps matter there
                steps.extend([("over 100 MB", 100 * KIB * KIB), ("over 1 GB", KIB * KIB * KIB)]);
            }
            for (label, n) in steps {
                add(label, Term::Size(Cmp::Gt, n));
            }
        }
        Field::Width => {
            for n in [1000, 2000, 4000] {
                add(&format!("at least {n} px"), Term::Width(Cmp::Ge, n));
            }
        }
        Field::Added => {
            add("today", Term::AddedWithin(1));
            add("last 7 days", Term::AddedWithin(7));
            add("last 30 days", Term::AddedWithin(30));
            if let Ok(jan1) = jiff::civil::Date::new(year, 1, 1) {
                add("this year", Term::Added(Cmp::Ge, jan1));
            }
        }
        Field::Site => {
            for (site, _) in sites {
                add(site, Term::Site(site.clone()));
            }
        }
        Field::Word
        | Field::Height
        | Field::Count
        | Field::Starred
        | Field::GalleryStarred
        | Field::Tag
        | Field::Note
        | Field::Rating
        | Field::Label
        | Field::Unseen
        | Field::HasNote => {}
    }
    out
}

/// The row a chip shows as picked: the one writing exactly the field's clauses now; none (Custom) when no row does.
#[must_use]
pub fn picked(query: &Query, field: Field, rows: &[(String, Vec<Clause>)]) -> Option<usize> {
    let now: Vec<Clause> = query.of(field).cloned().collect();
    rows.iter().position(|(_, c)| *c == now)
}

/// The text after picking `clauses` for `field`.
#[must_use]
pub fn with(query: &Query, field: Field, clauses: Vec<Clause>) -> String {
    let mut q = query.clone();
    q.set(field, clauses);
    q.to_string()
}

/// The words only: Clear's text.
#[must_use]
pub fn cleared(query: &Query) -> String {
    Query {
        clauses: query.of(Field::Word).cloned().collect(),
    }
    .to_string()
}

/// Whether the query holds a condition other than words: the bar shows then, whatever the Filter toggle says.
#[must_use]
pub fn has_fields(query: &Query) -> bool {
    query.clauses.iter().any(|c| c.term.field() != Field::Word)
}

/// The text a chip row writes, by its label (what a click on that row does; tests pick by label). None for a label
/// the chip doesn't have.
#[must_use]
pub fn pick_text(
    query: &Query,
    field: Field,
    grid: GridKind,
    sites: &[(String, usize)],
    label: &str,
) -> Option<String> {
    if field == Field::Starred {
        let on = label == "on";
        return Some(with(query, field, if on { clause(Term::Starred) } else { Vec::new() }));
    }
    let rows = choices(field, grid, sites, this_year());
    let (_, clauses) = rows.into_iter().find(|(l, _)| l == label)?;
    Some(with(query, field, clauses))
}

fn this_year() -> i16 {
    jiff::ZonedDateTime::now().year()
}

/// Puts a text in the search box.
type OnPick = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// The bar: one chip per field, Starred only (`starred_chip`: not on the Starred grid, where every picture is),
/// Clear. `disabled` while the box doesn't parse: a chip writes the last good query, which would throw the typed
/// text away. `on_pick` puts a text in the box.
pub fn filter_bar(
    query: &Query,
    grid: GridKind,
    sites: &[(String, usize)],
    starred_chip: bool,
    disabled: bool,
    on_pick: impl Fn(String, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let on_pick: OnPick = Rc::new(on_pick);
    let year = this_year();
    let shared = Rc::new(query.clone());
    let mut chips: Vec<AnyElement> = CHIPS
        .iter()
        .map(|&(field, id, name)| {
            let rows = choices(field, grid, sites, year);
            let at = picked(query, field, &rows);
            let label = match at {
                Some(0) => name.to_string(),
                Some(i) => format!("{name}: {}", rows[i].0),
                None => format!("{name}: {CUSTOM}"),
            };
            // each row's text is made when the menu opens, not on every frame: the Site chip has a row per site
            let (pick, query) = (on_pick.clone(), shared.clone());
            Button::new(id)
                .label(label.clone())
                .accessibility_label(label)
                .outline()
                .small()
                .dropdown_caret(true)
                .disabled(disabled)
                .selected(at != Some(0))
                .dropdown_menu(move |mut menu, _, _| {
                    for (i, (l, c)) in rows.iter().enumerate() {
                        let (pick, text) = (pick.clone(), with(&query, field, c.clone()));
                        menu = menu.item(
                            PopupMenuItem::new(l.clone())
                                .checked(Some(i) == at)
                                .on_click(move |_, window, cx| pick(text.clone(), window, cx)),
                        );
                    }
                    menu
                })
                .into_any_element()
        })
        .collect();
    let starred = query.of(Field::Starred).any(|c| !c.not);
    let toggled = with(
        query,
        Field::Starred,
        if starred { Vec::new() } else { clause(Term::Starred) },
    );
    let pick = on_pick.clone();
    chips.extend(starred_chip.then(|| {
        crate::qa::note(&"filter-starred".into(), crate::qa::Kind::Toggle, None);
        Toggle::new("filter-starred")
            .icon(IconName::Star)
            // as test text too, so UI tests see it
            .child("Starred only".test_text("Starred only"))
            .outline()
            .small()
            .gap_1p5()
            .disabled(disabled)
            .checked(starred)
            .on_click(move |_: &bool, window, cx| pick(toggled.clone(), window, cx))
            .into_any_element()
    }));
    let clear = cleared(query);
    chips.push(
        crate::chrome::button("filter-clear", crate::qa::Kind::Button)
            .label("Clear")
            .ghost()
            .small()
            .disabled(disabled || !has_fields(query))
            .on_click(move |_, window, cx| on_pick(clear.clone(), window, cx))
            .into_any_element(),
    );
    let theme = cx.theme();
    div()
        .id("filter-bar")
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .children(chips)
        .test_support()
        .into_any_element()
}

/// Save beside a search: a search was named and saved here as a smart folder (its canonical text, where it runs).
pub struct SaveSearch {
    pub name: String,
    pub query: String,
    pub place: Place,
}

/// A grid's filter bar and Save: whether the bar is open, the Site chip's list, the name field while saving.
#[derive(Default)]
pub struct FilterUi {
    /// The Filter toggle is on.
    pub open: bool,
    /// The open library's sites, most galleries first; read off the UI thread the first time the bar shows.
    pub sites: Vec<(String, usize)>,
    sites_asked: bool,
    /// The name field while a search is being saved, its Enter watch, and the search's text when Save was pressed
    /// (what is saved, even if the box changes meanwhile).
    pub naming: Option<(Entity<InputState>, Subscription, String)>,
    /// How many smart folders there are, as the app last said; none until it knows (Save waits for it).
    pub saved: Option<usize>,
}

impl FilterUi {
    /// The bar shows: the toggle is on, or the query holds a condition.
    #[must_use]
    pub fn shown(&self, query: &Query) -> bool {
        self.open || has_fields(query)
    }

    /// The sites are due to be read: the bar shows and they haven't been asked for. Asking once is remembered.
    pub fn sites_due(&mut self, query: &Query) -> bool {
        let due = self.shown(query) && !self.sites_asked;
        self.sites_asked |= due;
        due
    }

    /// The library changed (a download, an edit): the sites are asked for again the next time the bar shows.
    pub fn sites_stale(&mut self) {
        self.sites_asked = false;
    }

    /// Why Save is greyed out now; none when it saves. `valid`: the box holds a non-empty search that parses.
    #[must_use]
    pub fn save_blocked(&self, valid: bool) -> Option<&'static str> {
        match self.saved {
            None => Some("Smart folders are still loading"),
            Some(n) if n >= MAX_SMART => Some("You can keep 100 smart folders"),
            _ if !valid => Some("Type a search to save it"),
            _ => None,
        }
    }
}

/// Reads the library's sites for the Site chip once, off the UI thread.
pub fn load_sites<V: 'static>(ui: fn(&mut V) -> &mut FilterUi, lib: Arc<OpenLibrary>, cx: &mut Context<V>) {
    cx.spawn(async move |this: WeakEntity<V>, cx: &mut AsyncApp| {
        let got = cx.background_spawn(async move { lib.sites() }).await;
        let _ = this.update(cx, |v, cx| {
            // a failed read leaves the chip with Any only; the grid's own error says what is wrong
            ui(v).sites = got.unwrap_or_default();
            cx.notify();
        });
    })
    .detach();
}

/// A name field with the search's text `query` (cut to 60 characters) in it, focused; Enter runs `confirm`. The
/// caller keeps it, its watch and `query` in `FilterUi::naming`.
pub fn naming_field<V: 'static>(
    query: String,
    confirm: fn(&mut V, &mut Window, &mut Context<V>),
    window: &mut Window,
    cx: &mut Context<V>,
) -> (Entity<InputState>, Subscription, String) {
    let text: String = query.chars().take(MAX_NAME).collect();
    let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
    input.update(cx, |s, cx| s.focus(window, cx));
    let watch = cx.subscribe_in(&input, window, move |v: &mut V, _, e: &InputEvent, window, cx| {
        if matches!(e, InputEvent::PressEnter { .. }) {
            confirm(v, window, cx);
        }
    });
    (input, watch, query)
}

/// The name field's row under the toolbar: "Name this search", the field, Save and Cancel.
pub fn naming_row(
    input: &Entity<InputState>,
    on_save: impl Fn(&mut Window, &mut App) + 'static,
    on_cancel: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let on_cancel = Rc::new(on_cancel);
    let esc = on_cancel.clone();
    div()
        .id("search-naming")
        // the field passes its Esc on (it has nothing of its own to close): it cancels, as Cancel does, before the
        // grid's own Esc can take it
        .on_action(move |_: &input::Escape, window, cx| esc(window, cx))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(theme.border)
        .child(chrome::text("Name this search"))
        .child(div().w(rems(18.)).child(Input::new(input).small()))
        .child(
            Button::new("search-save-confirm")
                .label("Save")
                .primary()
                .small()
                .on_click(move |_, window, cx| on_save(window, cx)),
        )
        .child(
            Button::new("search-save-cancel")
                .label("Cancel")
                .ghost()
                .small()
                .on_click(move |_, window, cx| on_cancel(window, cx)),
        )
        .into_any_element()
}

/// The toolbar's Save, an icon named "Save": greyed out with the reason as its tooltip while it can't save.
#[must_use]
pub fn save_button(blocked: Option<&'static str>) -> Button {
    crate::chrome::button("search-save", crate::qa::Kind::Button)
        .icon(IconName::Bookmark)
        .accessibility_label("Save")
        .ghost()
        .compact()
        .flex_shrink_0()
        .disabled(blocked.is_some())
        .tooltip(blocked.unwrap_or("Save this search as a smart folder in the sidebar"))
}

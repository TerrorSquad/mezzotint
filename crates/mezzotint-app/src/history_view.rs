//! The History screen (ADR 0035): every address worked with, newest first, from the engine's history through core's
//! one filter (a row whose gallery is out of sight says "Hidden gallery", with no address and no buttons). A search by
//! site or address, a kind and an outcome to show, and per row **Download again** or **Find again** (the address
//! through the Downloads box, so the box's rules apply) and **Open** while its gallery is in the library. **Clear
//! history…** asks first: everything, or the one site the search names. Rows are read off the UI thread when the
//! screen opens, after a clear and when the view of hidden galleries changes; a narrowing drops them at once.

use crate::actions::{self, ClearHistory};
use crate::chrome;
use crate::look;
use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, SharedString, Styled as _, Subscription,
    TestSupportExt as _, UniformListScrollHandle, WeakEntity, Window, div, rems, uniform_list,
};
use mezzotint_core::download::history::{Kind, Outcome, Row};
use mezzotint_core::download::queue::Downloads;
use std::ops::Range;
use std::sync::Arc;

/// The kinds to show: the select's labels, `None` for every kind.
pub const KINDS: [(&str, Option<Kind>); 6] = [
    ("All kinds", None),
    ("Galleries", Some(Kind::Gallery)),
    ("Favourites folders", Some(Kind::Favourites)),
    ("Organizers", Some(Kind::Organizer)),
    ("Listings", Some(Kind::List)),
    ("Watched pages", Some(Kind::Subscription)),
];

/// The outcomes to show, by the select's labels.
pub const OUTCOMES: [&str; 6] = [
    "Any outcome",
    "Downloaded",
    "Found",
    "Failed",
    "Stopped or removed",
    "Waiting",
];

/// A row's **Download again**, **Find again** or **Open**: the app carries it out.
pub enum HistoryAsk {
    /// The address through the Downloads box: Download (`find` false) or Find its galleries.
    Again {
        url: String,
        find: bool,
    },
    Open(String),
}

impl EventEmitter<HistoryAsk> for HistoryView {}

/// What a kind is called on a row.
#[must_use]
pub fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::Gallery => "Gallery",
        Kind::Favourites => "Favourites folder",
        Kind::Organizer => "Organizer",
        Kind::List => "Listing",
        Kind::Subscription => "Watched page",
    }
}

fn kind_icon(k: Kind) -> IconName {
    match k {
        Kind::Gallery => IconName::Images,
        Kind::Favourites => IconName::Heart,
        Kind::Organizer => IconName::Folder,
        Kind::List => IconName::List,
        Kind::Subscription => IconName::Bell,
    }
}

/// How it went, in a few words.
#[must_use]
pub fn outcome_label(o: &Outcome) -> String {
    let n = |n: u32, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    match o {
        Outcome::Queued => "Waiting".into(),
        Outcome::Downloaded { pictures } => format!("Downloaded {}", n(*pictures, "picture", "pictures")),
        Outcome::Found { galleries } => format!("Found {}", n(*galleries, "gallery", "galleries")),
        Outcome::Failed { why } if why.is_empty() => "Failed".into(),
        Outcome::Failed { why } => format!("Failed: {why}"),
        Outcome::Stopped => "Stopped".into(),
        Outcome::Removed => "Removed".into(),
        Outcome::Watching => "Watching".into(),
    }
}

/// Whether `o` is what the outcome select's entry `at` shows.
#[must_use]
pub fn outcome_matches(at: usize, o: &Outcome) -> bool {
    match at {
        1 => matches!(o, Outcome::Downloaded { .. }),
        2 => matches!(o, Outcome::Found { .. }),
        3 => matches!(o, Outcome::Failed { .. }),
        4 => matches!(o, Outcome::Stopped | Outcome::Removed),
        5 => matches!(o, Outcome::Queued | Outcome::Watching),
        _ => true,
    }
}

/// Whether a row shows under the search, kind and outcome: the search matches its site or address (case ignored), so
/// a hidden row (no address) shows only with nothing typed.
#[must_use]
pub fn shows(r: &Row, search: &str, kind: Option<Kind>, outcome: usize) -> bool {
    kind.is_none_or(|k| r.kind == k)
        && outcome_matches(outcome, &r.outcome)
        && (search.is_empty()
            || r.url
                .as_deref()
                .is_some_and(|u| u.to_lowercase().contains(search) || r.site.contains(search)))
}

pub struct HistoryView {
    dl: Arc<Downloads>,
    /// Every row, newest first; `None` until read (and from a narrowing until read again).
    pub rows: Option<Arc<Vec<Row>>>,
    /// The rows shown, by index into `rows`.
    pub shown: Vec<usize>,
    pub search: Entity<InputState>,
    kind_select: Entity<SelectState<Vec<&'static str>>>,
    outcome_select: Entity<SelectState<Vec<&'static str>>>,
    kind: Option<Kind>,
    outcome: usize,
    /// The search `shown` was filtered for: render filters again when the box differs.
    filtered_for: String,
    /// Clear history… is asking: the site it may clear alone (the search names one listed).
    pub asking: Option<Option<String>>,
    generation: u64,
    now_ms: u64,
    pub scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
    dialog_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl HistoryView {
    pub fn new(dl: Arc<Downloads>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search addresses"));
        let kind_select =
            cx.new(|cx| SelectState::new(KINDS.map(|(l, _)| l).to_vec(), Some(IndexPath::new(0)), window, cx));
        let outcome_select = cx.new(|cx| SelectState::new(OUTCOMES.to_vec(), Some(IndexPath::new(0)), window, cx));
        let subscriptions = vec![
            cx.subscribe_in(
                &kind_select,
                window,
                |v: &mut Self, _, e: &SelectEvent<Vec<&'static str>>, _, cx| {
                    if let SelectEvent::Confirm(Some(label)) = e {
                        let kind = KINDS.iter().find(|(l, _)| l == label).and_then(|(_, k)| *k);
                        v.filter(kind, v.outcome, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &outcome_select,
                window,
                |v: &mut Self, _, e: &SelectEvent<Vec<&'static str>>, _, cx| {
                    if let SelectEvent::Confirm(Some(label)) = e {
                        let outcome = OUTCOMES.iter().position(|l| l == label).unwrap_or(0);
                        v.filter(v.kind, outcome, cx);
                    }
                },
            ),
        ];
        let mut view = HistoryView {
            dl,
            rows: None,
            shown: Vec::new(),
            search,
            kind_select,
            outcome_select,
            kind: None,
            outcome: 0,
            filtered_for: String::new(),
            asking: None,
            generation: 0,
            now_ms: crate::undo::now_ms(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            dialog_focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        view.refresh(cx);
        view
    }

    /// Reads the rows again, off the UI thread. What was drawn goes at once: after a narrowing no row read under the
    /// wider view stays on screen.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.rows = None;
        self.shown.clear();
        let dl = self.dl.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let rows = cx.background_spawn(async move { dl.history() }).await;
            let _ = this.update(cx, |v, cx| {
                if v.generation != generation {
                    return;
                }
                // a history that won't read lists nothing (the engine said so when it started)
                v.rows = Some(Arc::new(rows.unwrap_or_default()));
                v.now_ms = crate::undo::now_ms();
                v.refilter(cx);
            });
        })
        .detach();
    }

    /// The kind (`None`: every kind) and the outcome (an index into `OUTCOMES`) to show.
    pub fn filter(&mut self, kind: Option<Kind>, outcome: usize, cx: &mut Context<Self>) {
        self.kind = kind;
        self.outcome = outcome;
        self.refilter(cx);
    }

    fn search_text(&self, cx: &Context<Self>) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let search = self.search_text(cx);
        self.filtered_for.clone_from(&search);
        // ponytail: a scan of every row per keystroke, a few ms at 100k; off the UI thread if it ever shows
        self.shown = self.rows.as_ref().map_or_else(Vec::new, |rows| {
            rows.iter()
                .enumerate()
                .filter(|(_, r)| shows(r, &search, self.kind, self.outcome))
                .map(|(i, _)| i)
                .collect()
        });
        cx.notify();
    }

    /// **Clear history…**: asks first, offering the site the search names when it is one listed.
    pub fn ask_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.search_text(cx);
        let site = self
            .rows
            .as_ref()
            .and_then(|rows| rows.iter().find(|r| !search.is_empty() && r.site == search))
            .map(|r| r.site.clone());
        self.asking = Some(site);
        window.focus(&self.dialog_focus, cx);
        cx.notify();
    }

    /// The dialog's answer: `Some(None)` clears everything, `Some(Some(site))` that site, `None` nothing.
    pub fn answer(&mut self, clear: Option<Option<String>>, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = None;
        window.focus(&self.focus, cx);
        if let Some(site) = clear {
            let dl = self.dl.clone();
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                cx.background_spawn(async move { dl.clear_history(site.as_deref()) })
                    .await;
                let _ = this.update(cx, Self::refresh);
            })
            .detach();
        }
        cx.notify();
    }

    fn row(&self, i: usize, (first, last): (bool, bool), cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(r) = self.rows.as_ref().and_then(|rows| rows.get(i)) else {
            return div().into_any_element();
        };
        let tz = jiff::tz::TimeZone::system();
        let meta = format!(
            "{} · {} · {}",
            kind_label(r.kind),
            crate::backup_settings::when(r.at, self.now_ms, &tz),
            outcome_label(&r.outcome)
        );
        let (title, buttons) = match &r.url {
            None => (crate::out_of_sight::HIDDEN_GALLERY.to_string(), Vec::new()),
            Some(url) => {
                let mut buttons = Vec::new();
                if let Some(g) = &r.gallery {
                    let g = g.clone();
                    buttons.push(
                        chrome::button(("history-open", i), crate::qa::Kind::Button)
                            .label("Open")
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(HistoryAsk::Open(g.clone()))))
                            .into_any_element(),
                    );
                }
                let find = r.kind.finds();
                let (u, label) = (url.clone(), if find { "Find again" } else { "Download again" });
                buttons.push(
                    chrome::button(("history-again", i), crate::qa::Kind::Button)
                        .label(label)
                        .outline()
                        .small()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(HistoryAsk::Again { url: u.clone(), find });
                        }))
                        .into_any_element(),
                );
                (url.clone(), buttons)
            }
        };
        let radius = theme.radius_lg;
        let row = chrome::list_row(("history-row", i), cx)
            .debug_selector(move || format!("history-row-{i}"))
            .size_full()
            .bg(theme.secondary)
            .border_x_1()
            .border_b_1()
            .border_color(theme.border)
            .when(first, |d| d.border_t_1().rounded_t(radius))
            .when(last, |d| d.rounded_b(radius))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .child(
                        div()
                            .size(rems(1.5))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(theme.muted_foreground)
                            .child(Icon::new(kind_icon(r.kind))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().truncate().child(chrome::text(title)))
                            .child(div().truncate().child(chrome::meta(meta, cx))),
                    ),
            )
            .child(div().flex().flex_shrink_0().gap_2().children(buttons))
            .test_support();
        // a hidden gallery's row has no address: nothing to open or copy
        crate::addresses::menu(row, r.url.as_deref(), cx)
    }

    fn toolbar(&self, any: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let search = div()
            .w(rems(13.))
            .min_w(rems(8.))
            .child(Input::new(&self.search).prefix(Icon::new(IconName::Search)))
            .into_any_element();
        let kind = div()
            .w(rems(10.))
            .min_w(rems(7.))
            .child(chrome::select("history-kind", "Kind", Select::new(&self.kind_select)))
            .into_any_element();
        let outcome = div()
            .w(rems(10.))
            .min_w(rems(7.))
            .child(chrome::select(
                "history-outcome",
                "Outcome",
                Select::new(&self.outcome_select),
            ))
            .into_any_element();
        let clear = crate::showme::anchor(
            "history-clear",
            chrome::action_button("history-clear", "history.clear")
                .label("Clear history…")
                .outline()
                .disabled(!any)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ClearHistory), cx)),
        )
        .into_any_element();
        let meta = self
            .rows
            .as_ref()
            .filter(|_| any)
            .map(|_| crate::listing::plural(self.shown.len(), "address", "addresses"));
        chrome::toolbar(
            "History",
            meta.map(SharedString::from),
            [search, kind, outcome, clear],
            cx,
        )
    }

    /// Clear history… asking: Cancel (Esc, a click outside), the search's site alone when it names one, or all.
    fn dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let site = self.asking.clone()?;
        let theme = cx.theme().clone();
        let mut buttons = vec![
            chrome::button("history-clear-cancel", crate::qa::Kind::Button)
                .label("Cancel")
                .outline()
                .on_click(cx.listener(|v, _, window, cx| v.answer(None, window, cx))),
        ];
        if let Some(s) = &site {
            let s2 = s.clone();
            buttons.push(
                chrome::button("history-clear-site", crate::qa::Kind::Button)
                    .label(format!("Clear {s}"))
                    .outline()
                    .on_click(cx.listener(move |v, _, window, cx| v.answer(Some(Some(s2.clone())), window, cx))),
            );
        }
        buttons.push(
            chrome::button("history-clear-all", crate::qa::Kind::Button)
                .label("Clear all")
                .danger()
                .on_click(cx.listener(|v, _, window, cx| v.answer(Some(None), window, cx))),
        );
        let body = match &site {
            Some(s) => format!(
                "Clear {s} takes only that site's addresses; Clear all takes every address. They go from the disk \
                 now; galleries and downloads stay. This can't be undone."
            ),
            None => "Every address goes from the disk now; galleries and downloads stay. To clear one site, type its \
                     name in the search first. This can't be undone."
                .to_string(),
        };
        Some(
            div()
                .id("history-clear-backdrop")
                .debug_selector(|| "history-clear-dialog".into())
                .absolute()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|v, _, window, cx| {
                        cx.stop_propagation();
                        v.answer(None, window, cx);
                    }),
                )
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(
                    div()
                        .id("history-clear-dialog")
                        .track_focus(&self.dialog_focus)
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                            if e.keystroke.key == "escape" {
                                cx.stop_propagation();
                                v.answer(None, window, cx);
                            }
                        }))
                        .w(rems(28.))
                        .max_w_full()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .rounded(theme.radius_lg)
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .text_color(theme.popover_foreground)
                        .shadow_lg()
                        .child(chrome::section_title("Clear the history?"))
                        .child(chrome::text(body))
                        .child(div().flex().justify_end().gap_2().children(buttons))
                        .test_support(),
                )
                .into_any_element(),
        )
    }
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.search_text(cx) != self.filtered_for {
            self.refilter(cx);
        }
        let any = self.rows.as_ref().is_some_and(|r| !r.is_empty());
        let toolbar = self.toolbar(any, cx);
        let pad = look::current(cx).metrics().row_pad_y;
        let body = match &self.rows {
            None => crate::screens::message("Loading the history…"),
            Some(_) if !any => div()
                .id("empty-history")
                .debug_selector(|| "empty-history".into())
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(chrome::empty_state(
                    IconName::Clock,
                    "No history yet.",
                    "Every address you download, find galleries on or watch is listed here, newest first, with how \
                     it went, even after its gallery is gone.",
                    Some(chrome::learn_more("history-and-log")),
                ))
                .test_support()
                .into_any_element(),
            Some(_) if self.shown.is_empty() => crate::screens::message("Nothing in the history matches."),
            Some(_) => {
                let shown = Arc::new(self.shown.clone());
                let count = shown.len();
                let height = rems(2.5).to_pixels(window.rem_size()) + pad * 2.;
                uniform_list(
                    "history-list",
                    count,
                    cx.processor(move |v, range: Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                div()
                                    .h(height)
                                    .px_4()
                                    .child(v.row(shown[i], (i == 0, i + 1 == count), cx))
                                    .into_any_element()
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .py_2()
                .into_any_element()
            }
        };
        div()
            .id("history-screen")
            .debug_selector(|| "history-screen".into())
            .key_context(actions::HISTORY)
            .track_focus(&self.focus)
            .on_action(cx.listener(|v, _: &ClearHistory, window, cx| {
                if v.rows.as_ref().is_some_and(|r| !r.is_empty()) {
                    v.ask_clear(window, cx);
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(body)
            .children(self.dialog(cx))
    }
}

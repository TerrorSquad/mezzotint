//! **Library overview** (the sidebar's Overview, the palette's `library.statistics`): where the library came from,
//! site by site and **Imported**, then its numbers, the largest galleries, how it grew month by month and its file
//! types. Read off the UI thread from the index when the screen opens; let go (and the read stopped) when it closes.
//! A row opens what it counts through the ordinary search: a site's galleries (`site:`), a month's (`added`), a
//! gallery itself. Imported has no query that says "no source", so its row isn't a link.

use crate::chrome;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, EventEmitter, Hsla, InteractiveElement as _, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity,
    Window, div, px, relative, rems,
};
use mezzotint_core::download::health::SiteHealth;
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::gallery::size_label;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stats::{Source, Stats};
use mezzotint_core::text::plural;
use std::sync::Arc;

/// A gallery row was clicked: the app opens that gallery (its folder name).
pub struct OpenGallery(pub String);

/// A site or month row was clicked: the app shows Galleries searched by this text, as if typed.
pub struct SearchGalleries(pub String);

pub struct StatsView {
    /// None while the numbers are read; the error's words when they couldn't be.
    pub stats: Option<Result<Stats, String>>,
    stop: Stop,
}

impl EventEmitter<OpenGallery> for StatsView {}
impl EventEmitter<SearchGalleries> for StatsView {}

impl Drop for StatsView {
    fn drop(&mut self) {
        // the screen went (closed, locked): a read still running stops between its queries
        self.stop.stop(StopWhy::Shutdown);
    }
}

impl StatsView {
    pub fn new(lib: Arc<OpenLibrary>, cx: &mut Context<Self>) -> Self {
        let mut view = StatsView {
            stats: None,
            stop: Stop::new(),
        };
        view.read(lib, cx);
        view
    }

    /// Reads the numbers (again: the ones shown stay until the new ones land; a read still running stops).
    pub fn read(&mut self, lib: Arc<OpenLibrary>, cx: &mut Context<Self>) {
        self.stop.stop(StopWhy::Shutdown);
        self.stop = Stop::new();
        let running = self.stop.clone();
        // numbers read under one view never land under another: a newer read is on its way
        let (sight, weak) = (lib.sight_generation(), Arc::downgrade(&lib));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { lib.statistics(&running) }).await;
            if weak.upgrade().is_none_or(|l| l.sight_generation() != sight) {
                return;
            }
            let _ = this.update(cx, |v, cx| {
                v.stats = match got {
                    Ok(Some(s)) => Some(Ok(s)),
                    Ok(None) => return,
                    Err(e) => Some(Err(e.to_string())),
                };
                cx.notify();
            });
        })
        .detach();
    }
}

/// "Nov 2026".
#[must_use]
pub fn month_label(d: jiff::civil::Date) -> String {
    d.strftime("%b %Y").to_string()
}

/// The search for what arrived in the month starting `d`: `added>=2026-11-01 added<2026-12-01`.
#[must_use]
pub fn month_query(d: jiff::civil::Date) -> String {
    let first = d.first_of_month();
    let next = first
        .last_of_month()
        .tomorrow()
        .map_or_else(|_| String::new(), |n| format!(" added<{n}"));
    format!("added>={first}{next}")
}

/// `n` of `total` as a whole percentage: "40%", "<1%" for a sliver.
#[must_use]
pub fn share(n: usize, total: usize) -> String {
    if n == 0 || total == 0 {
        return "0%".into();
    }
    #[allow(clippy::cast_precision_loss)]
    let pct = (n as f64 * 100. / total as f64).round();
    if pct < 1. { "<1%".into() } else { format!("{pct}%") }
}

/// A site's health in a word, from `site-health.json` (never a colour alone): none when it was never tried.
#[must_use]
pub fn health_word(h: Option<&SiteHealth>) -> Option<&'static str> {
    let h = h?;
    if h.likely.is_some() {
        // 3 or more of the last 10 failed (`health::likely_cause`)
        Some("Failing")
    } else if h.failures > 0 {
        Some("Some failures")
    } else {
        h.ok.map(|_| "Working")
    }
}

/// A source row's second line: "2 watched · Last arrived 2 Mar 2026 · Working".
#[must_use]
pub fn source_line(s: &Source) -> String {
    let mut parts = Vec::new();
    if s.watched > 0 {
        parts.push(format!("{} watched", s.watched));
    }
    if let Some(last) = s.last {
        parts.push(format!("Last arrived {}", last.strftime("%-d %b %Y")));
    }
    parts.extend(health_word(s.health.as_ref()).map(String::from));
    parts.join(" · ")
}

/// One figure: the number large, its words under it.
fn figure(value: String, words: &'static str, cx: &App) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w(rems(7.))
        .child(
            div()
                .text_size(rems(1.5))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(chrome::text(value)),
        )
        .child(chrome::meta(words, cx))
        .into_any_element()
}

/// A row's name on the left, its numbers on the right.
fn ranked<E: ParentElement>(row: E, name: String, numbers: String, cx: &App) -> E {
    row.child(div().min_w_0().truncate().child(chrome::text(name)))
        .child(div().flex_shrink_0().child(chrome::meta(numbers, cx)))
}

impl StatsView {
    /// The bar's colour for the `i`th source: the theme's chart colours in turn, Imported and the rest muted.
    fn colour(source: Option<&Source>, i: usize, cx: &App) -> Hsla {
        let t = cx.theme();
        match source {
            Some(s) if s.site.is_some() => [t.chart_1, t.chart_2, t.chart_3, t.chart_4, t.chart_5][i % 5],
            Some(_) => t.muted_foreground,
            None => t.border,
        }
    }

    /// Where it came from: one bar split by source, then a row per source (each site opens its galleries).
    #[allow(clippy::too_many_lines)] // the bar, then its rows
    fn sources(s: &Stats, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if s.sources.is_empty() {
            return None;
        }
        let (more, more_galleries, more_bytes) = s.more_sites;
        let whole = s.sources.iter().map(|x| x.galleries).sum::<usize>() + more_galleries;
        #[allow(clippy::cast_precision_loss)]
        let width = |n: usize| relative(n as f32 / whole.max(1) as f32);
        let segments = s
            .sources
            .iter()
            .enumerate()
            .map(|(i, x)| (x.galleries, Self::colour(Some(x), i, cx)))
            .chain((more > 0).then(|| (more_galleries, Self::colour(None, 0, cx))))
            .map(|(n, colour)| {
                // each segment its own pill: GPUI clips children to a box, not to the bar's rounded corners
                div()
                    .h_full()
                    .w(width(n))
                    .min_w(px(4.))
                    .rounded_full()
                    .bg(colour)
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let bar = div()
            .id("overview-bar")
            .flex()
            .gap(px(2.))
            .h(rems(0.75))
            .children(segments)
            .test_support()
            .into_any_element();
        let dot = |colour: Hsla| div().flex_shrink_0().size(rems(0.625)).rounded_full().bg(colour);
        let name_and_line = |name: String, line: String, cx: &App| {
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(div().truncate().child(chrome::text(name)))
                .when(!line.is_empty(), |d| d.child(chrome::meta(line, cx)))
        };
        let numbers = |galleries: usize, bytes: u64| {
            format!(
                "{} · {} · {}",
                plural(galleries, "gallery", "galleries"),
                size_label(bytes),
                share(galleries, s.galleries)
            )
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, x) in s.sources.iter().enumerate() {
            let left = div()
                .flex()
                .items_center()
                .gap_3()
                .min_w_0()
                .child(dot(Self::colour(Some(x), i, cx)));
            let numbers = div()
                .flex_shrink_0()
                .child(chrome::meta(numbers(x.galleries, x.bytes), cx));
            let row = match &x.site {
                Some(site) => {
                    let query = format!("site:{site}");
                    chrome::pressable_row(
                        SharedString::from(format!("overview-site-{i}")),
                        site.clone(),
                        window,
                        cx,
                    )
                    .child(left.child(name_and_line(site.clone(), source_line(x), cx)))
                    .child(numbers)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchGalleries(query.clone()))))
                    .into_any_element()
                }
                None => chrome::list_row("overview-imported", cx)
                    .child(left.child(name_and_line(
                        "Imported".into(),
                        "Galleries with no source address".into(),
                        cx,
                    )))
                    .child(numbers)
                    .test_support()
                    .into_any_element(),
            };
            rows.push(row);
        }
        if more > 0 {
            rows.push(
                chrome::list_row("overview-more-sites", cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(dot(Self::colour(None, 0, cx)))
                            .child(chrome::text(plural(more, "more site", "more sites"))),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(chrome::meta(numbers(more_galleries, more_bytes), cx)),
                    )
                    .into_any_element(),
            );
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(chrome::section_title_help("Where it came from", "library-overview"))
                .child(bar)
                .child(chrome::boxed_list(None, rows, cx))
                .into_any_element(),
        )
    }

    #[allow(clippy::too_many_lines)] // the screen's sections, top to bottom
    fn body(s: &Stats, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let figures = div()
            .id("stats-figures")
            .flex()
            .flex_wrap()
            .gap_6()
            .p_4()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(figure(s.galleries.to_string(), "Galleries", cx))
            .child(figure(s.pictures.to_string(), "Pictures", cx))
            .child(figure(size_label(s.bytes), "On disk", cx))
            .child(figure(s.rated.to_string(), "Pictures rated", cx))
            .child(figure(s.unseen.to_string(), "Galleries unopened", cx))
            .test_support()
            .into_any_element();

        let largest = s.largest.iter().enumerate().map(|(i, (name, title, bytes))| {
            let open = name.clone();
            let row = chrome::pressable_row(
                SharedString::from(format!("stats-largest-{i}")),
                title.clone(),
                window,
                cx,
            );
            ranked(row, title.clone(), size_label(*bytes), cx)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenGallery(open.clone()))))
                .into_any_element()
        });
        let largest: Vec<AnyElement> = largest.collect();
        let types = s.by_type.iter().enumerate().map(|(i, (kind, n))| {
            ranked(
                chrome::list_row(SharedString::from(format!("stats-type-{i}")), cx),
                kind.to_uppercase(),
                plural(*n, "picture", "pictures"),
                cx,
            )
            .into_any_element()
        });
        let types: Vec<AnyElement> = types.collect();

        // the bar list: each month's pictures against the busiest month; a month opens what arrived in it
        let most = s.by_month.iter().map(|m| m.1).max().unwrap_or(1).max(1);
        let mut months: Vec<AnyElement> = Vec::new();
        for (i, (month, n, bytes)) in s.by_month.iter().rev().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let fill = (*n as f32 / most as f32).max(0.01);
            let query = month_query(*month);
            let label = month_label(*month);
            months.push(
                chrome::pressable_row(
                    SharedString::from(format!("stats-month-{i}")),
                    label.clone(),
                    window,
                    cx,
                )
                .justify_start()
                .gap_3()
                .child(div().w(rems(5.5)).flex_shrink_0().child(chrome::text(label)))
                .child(
                    div()
                        .flex_1()
                        .h(rems(0.625))
                        .rounded_full()
                        .bg(theme.muted)
                        .child(div().h_full().w(relative(fill)).rounded_full().bg(theme.primary)),
                )
                .child(
                    div()
                        .w(rems(11.))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .child(chrome::meta(
                            format!("{} · {}", plural(*n, "picture", "pictures"), size_label(*bytes)),
                            cx,
                        )),
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchGalleries(query.clone()))))
                .into_any_element(),
            );
        }

        let list = |title: &'static str, rows: Vec<AnyElement>, cx: &App| {
            (!rows.is_empty()).then(|| chrome::boxed_list(Some(title), rows, cx))
        };
        div()
            .id("stats-body")
            .flex()
            .flex_col()
            .gap_6()
            .children(Self::sources(s, window, cx))
            .child(figures)
            .children(list("Largest galleries", largest, cx))
            .children(list("Growth", months, cx))
            .when(!s.by_month.is_empty(), |d| {
                d.child(chrome::meta("By when each picture was saved here.", cx))
            })
            .children(list("File types", types, cx))
            .into_any_element()
    }
}

impl Render for StatsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match &self.stats {
            None => chrome::meta("Counting…", cx),
            Some(Err(e)) => chrome::meta(format!("The numbers couldn't be read: {e}"), cx),
            Some(Ok(s)) => {
                let s = s.clone();
                Self::body(&s, window, cx)
            }
        };
        div()
            .id("stats-screen")
            .flex()
            .flex_col()
            .size_full()
            .child(chrome::toolbar("Library overview", None, [], cx))
            .child(
                div()
                    .id("overview-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(div().flex().flex_col().p_4().max_w(rems(48.)).child(body)),
            )
            .test_support()
    }
}

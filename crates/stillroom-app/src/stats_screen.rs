//! The Statistics screen (Galleries › More › **Statistics**, or the palette): the library's numbers, the largest
//! galleries and sites, and how the library grew month by month as a plain bar list. Read off the UI thread from the
//! index when the screen opens; let go (and the read stopped) when it closes. A gallery row opens that gallery; a site
//! row shows Galleries searched by that site.

use crate::chrome;
use crate::look;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    WeakEntity, Window, div, relative, rems,
};
use std::sync::Arc;
use stillroom_core::download::{Stop, StopWhy};
use stillroom_core::gallery::size_label;
use stillroom_core::library::OpenLibrary;
use stillroom_core::stats::Stats;

/// A gallery row was clicked: the app opens that gallery (its folder name).
pub struct OpenGallery(pub String);

/// A site row was clicked: the app shows Galleries searched by `site:` that site.
pub struct SearchSite(pub String);

pub struct StatsView {
    /// None while the numbers are read; the error's words when they couldn't be.
    pub stats: Option<Result<Stats, String>>,
    stop: Stop,
}

impl EventEmitter<OpenGallery> for StatsView {}
impl EventEmitter<SearchSite> for StatsView {}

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
                .when_some(chrome::title_font(cx), gpui_kit::Styled::font_family)
                .child(chrome::text(value)),
        )
        .child(chrome::meta(words, cx))
        .into_any_element()
}

/// A row of a ranked list: the name on the left, its numbers on the right.
fn ranked_row(id: SharedString, name: String, numbers: String, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    chrome::list_row(id, cx)
        .child(div().min_w_0().truncate().child(chrome::text(name)))
        .child(div().flex_shrink_0().child(chrome::meta(numbers, cx)))
}

fn pictures_word(n: usize) -> String {
    if n == 1 {
        "1 picture".into()
    } else {
        format!("{n} pictures")
    }
}

fn galleries_word(n: usize) -> String {
    if n == 1 {
        "1 gallery".into()
    } else {
        format!("{n} galleries")
    }
}

impl StatsView {
    #[allow(clippy::too_many_lines)] // the screen's sections, top to bottom
    fn body(s: &Stats, cx: &mut Context<Self>) -> AnyElement {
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
            .test_support();
        let figures = crate::showme::anchor("stats", figures).into_any_element();

        let largest = s.largest.iter().enumerate().map(|(i, (name, title, bytes))| {
            let open = name.clone();
            ranked_row(
                SharedString::from(format!("stats-largest-{i}")),
                title.clone(),
                size_label(*bytes),
                cx,
            )
            .cursor_pointer()
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenGallery(open.clone()))))
            .test_support()
            .into_any_element()
        });
        let sites = s.by_site.iter().enumerate().map(|(i, (site, galleries, bytes))| {
            let search = site.clone();
            ranked_row(
                SharedString::from(format!("stats-site-{i}")),
                site.clone(),
                format!("{} · {}", galleries_word(*galleries), size_label(*bytes)),
                cx,
            )
            .cursor_pointer()
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SearchSite(search.clone()))))
            .test_support()
            .into_any_element()
        });
        let types = s.by_type.iter().enumerate().map(|(i, (kind, n))| {
            ranked_row(
                SharedString::from(format!("stats-type-{i}")),
                kind.to_uppercase(),
                pictures_word(*n),
                cx,
            )
            .into_any_element()
        });

        // the bar list: each month's pictures against the busiest month
        let most = s.by_month.iter().map(|m| m.1).max().unwrap_or(1).max(1);
        let pad = look::current(cx).metrics().row_pad_y;
        let months = s.by_month.iter().rev().enumerate().map(|(i, (month, n, bytes))| {
            #[allow(clippy::cast_precision_loss)]
            let share = (*n as f32 / most as f32).max(0.01);
            div()
                .id(SharedString::from(format!("stats-month-{i}")))
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py(pad)
                .child(
                    div()
                        .w(rems(5.5))
                        .flex_shrink_0()
                        .child(chrome::text(month_label(*month))),
                )
                .child(
                    div()
                        .flex_1()
                        .h(rems(0.625))
                        .rounded_full()
                        .bg(theme.muted)
                        .child(div().h_full().w(relative(share)).rounded_full().bg(theme.primary)),
                )
                .child(
                    div()
                        .w(rems(11.))
                        .flex_shrink_0()
                        .flex()
                        .justify_end()
                        .child(chrome::meta(
                            format!("{} · {}", pictures_word(*n), size_label(*bytes)),
                            cx,
                        )),
                )
                .test_support()
                .into_any_element()
        });

        let list = |title: &'static str, rows: Vec<AnyElement>, cx: &App| {
            (!rows.is_empty()).then(|| chrome::boxed_list(Some(title), rows, cx))
        };
        div()
            .id("stats-body")
            .flex_1()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .p_4()
                    .max_w(rems(48.))
                    .child(figures)
                    .children(list("Largest galleries", largest.collect(), cx))
                    .children(list("Sites", sites.collect(), cx))
                    .children(list("Growth", months.collect(), cx))
                    .when(!s.by_month.is_empty(), |d| {
                        d.child(chrome::meta("By when each picture was saved here.", cx))
                    })
                    .children(list("File types", types.collect(), cx)),
            )
            .into_any_element()
    }
}

impl Render for StatsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = chrome::toolbar("Statistics", None, [], cx);
        let body = match &self.stats {
            None => crate::screens::message("Counting…"),
            Some(Err(e)) => crate::screens::message(format!("The numbers couldn't be read: {e}")),
            Some(Ok(s)) => {
                let s = s.clone();
                Self::body(&s, cx)
            }
        };
        div()
            .id("stats-screen")
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .child(body)
            .test_support()
    }
}

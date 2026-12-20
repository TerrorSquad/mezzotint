//! The Log screen: what each download and Find read did, a step at a time, newest first, from the engine's log
//! through core's one filter (a hidden gallery's steps say "Hidden gallery", with no address and no site's words).
//! It shows the session's steps, or one download's (a job row's **Show log**: its job file's last steps, kept across
//! restarts). A site to show, **Problems only**, and **Copy for a bug report**, which copies the lines shown with every
//! address a placeholder (`log::report`). Read off the UI thread when it opens, every few seconds while it shows, and
//! when the view of hidden galleries changes (a narrowing drops what was drawn at once).

use crate::actions::{self, ClearLog, CopyLog};
use crate::chrome;
use crate::look;
use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, ClipboardItem, Context, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, TestSupportExt as _,
    UniformListScrollHandle, WeakEntity, Window, div, rems, uniform_list,
};
use mezzotint_core::download::log::{Row, Sort, report};
use mezzotint_core::download::queue::Downloads;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

/// How often the lines are read again while the screen shows.
pub const POLL: Duration = Duration::from_secs(2);

/// The site select's first entry.
pub const ALL_SITES: &str = "All sites";

/// **Copy for a bug report** copied this many lines: the app says so.
pub struct LogCopied(pub usize);

impl EventEmitter<LogCopied> for LogView {}

fn sort_icon(s: Sort) -> IconName {
    match s {
        Sort::Page => IconName::File,
        Sort::Picture => IconName::Image,
        Sort::Wait => IconName::Hourglass,
        Sort::Skip => IconName::SkipForward,
        Sort::Problem => IconName::TriangleAlert,
        Sort::Mark => IconName::Info,
    }
}

/// Whether a row shows under the site (empty: every site) and **Problems only**.
#[must_use]
pub fn shows(r: &Row, site: &str, problems: bool) -> bool {
    (!problems || r.step.problem()) && (site.is_empty() || r.site() == site)
}

/// A step's time: the clock's alone today, with the day before that.
fn time(at: u64, now: u64, tz: &jiff::tz::TimeZone) -> String {
    let zoned = |ms: u64| {
        i64::try_from(ms)
            .ok()
            .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
            .map(|t| t.to_zoned_datetime(tz.clone()))
    };
    match (zoned(at), zoned(now)) {
        (Some(t), Some(n)) if t.date() == n.date() => t.strftime("%H:%M:%S").to_string(),
        (Some(t), _) => t.strftime("%-d %b %H:%M:%S").to_string(),
        _ => String::new(),
    }
}

pub struct LogView {
    dl: Arc<Downloads>,
    /// One download's steps (its job id), or the session's.
    pub job: Option<String>,
    /// The download's name as its row shows it, for the line saying whose steps these are.
    job_title: Option<String>,
    /// Every row, newest first; `None` until read (and from a narrowing until read again).
    pub rows: Option<Arc<Vec<Row>>>,
    /// The rows shown, by index into `rows`.
    pub shown: Vec<usize>,
    site_select: gpui_kit::Entity<SelectState<Vec<SharedString>>>,
    /// The sites the select lists, in its order after **All sites**.
    sites: Vec<String>,
    site: String,
    /// The select's entries and its choice, for the next frame.
    new_sites: Option<(Vec<SharedString>, usize)>,
    pub problems: bool,
    generation: u64,
    now_ms: u64,
    pub scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl LogView {
    pub fn new(dl: Arc<Downloads>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let site_select =
            cx.new(|cx| SelectState::new(vec![SharedString::from(ALL_SITES)], Some(IndexPath::new(0)), window, cx));
        let subscriptions = vec![cx.subscribe_in(
            &site_select,
            window,
            |v: &mut Self, _, e: &SelectEvent<Vec<SharedString>>, _, cx| {
                if let SelectEvent::Confirm(Some(label)) = e {
                    let site = if label.as_ref() == ALL_SITES {
                        String::new()
                    } else {
                        label.to_string()
                    };
                    v.set_site(site, cx);
                }
            },
        )];
        let mut view = LogView {
            dl,
            job: None,
            job_title: None,
            rows: None,
            shown: Vec::new(),
            site_select,
            sites: Vec::new(),
            site: String::new(),
            new_sites: None,
            problems: false,
            generation: 0,
            now_ms: crate::undo::now_ms(),
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        view.refresh(cx);
        Self::poll(cx);
        view
    }

    /// Reads the rows again while the screen shows (the view's own task: gone with it).
    fn poll(cx: &mut Context<Self>) {
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(POLL).await;
                if this.update(cx, |v, cx| v.read(false, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads the rows again, off the UI thread. What was drawn goes at once: after a narrowing no row read under the
    /// wider view stays on screen.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read(true, cx);
    }

    fn read(&mut self, clear: bool, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        if clear {
            self.rows = None;
            self.shown.clear();
            cx.notify();
        }
        let (dl, job) = (self.dl.clone(), self.job.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let rows = cx.background_spawn(async move { dl.log(job.as_deref()) }).await;
            let _ = this.update(cx, |v, cx| {
                if v.generation != generation {
                    return;
                }
                // a log that won't read (the index) lists nothing
                v.rows = Some(Arc::new(rows.unwrap_or_default()));
                v.now_ms = crate::undo::now_ms();
                v.refilter(cx);
            });
        })
        .detach();
    }

    /// One download's steps (`Some`, with its name as its row shows it), or the session's.
    pub fn show_job(&mut self, job: Option<(String, String)>, cx: &mut Context<Self>) {
        let (job, title) = job.unzip();
        self.job = job;
        self.job_title = title;
        self.refresh(cx);
    }

    pub fn set_problems(&mut self, on: bool, cx: &mut Context<Self>) {
        self.problems = on;
        self.refilter(cx);
    }

    /// The site to show (`site_of`'s key), empty for every site.
    pub fn set_site(&mut self, site: String, cx: &mut Context<Self>) {
        self.site = site;
        self.refilter(cx);
    }

    fn refilter(&mut self, cx: &mut Context<Self>) {
        let Some(rows) = self.rows.clone() else {
            return;
        };
        let mut sites: Vec<String> = rows.iter().map(Row::site).filter(|s| !s.is_empty()).collect();
        sites.sort();
        sites.dedup();
        if sites != self.sites {
            self.sites = sites;
            let at = self.sites.iter().position(|s| *s == self.site).map_or(0, |i| i + 1);
            if at == 0 {
                self.site.clear();
            }
            let items: Vec<SharedString> = std::iter::once(ALL_SITES.to_string())
                .chain(self.sites.iter().cloned())
                .map(SharedString::from)
                .collect();
            // the select changes where a window is at hand: the next frame
            self.new_sites = Some((items, at));
        }
        self.shown = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| shows(r, &self.site, self.problems))
            .map(|(i, _)| i)
            .collect();
        cx.notify();
    }

    /// The lines shown, as **Copy for a bug report** copies them.
    #[must_use]
    pub fn report(&self) -> Option<String> {
        let rows = self.rows.as_ref()?;
        let shown: Vec<Row> = self.shown.iter().filter_map(|i| rows.get(*i).cloned()).collect();
        (!shown.is_empty()).then(|| report(&shown))
    }

    /// **Copy for a bug report**: the lines shown, every address a placeholder.
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.report() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.emit(LogCopied(self.shown.len()));
        }
    }

    /// **Clear log**: every download's steps, or the one download's shown, whatever the filters hide. Off the UI thread:
    /// the job files are written.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        // a read under way would bring the steps back
        self.generation += 1;
        let generation = self.generation;
        let (dl, job) = (self.dl.clone(), self.job.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_spawn(async move { dl.clear_log(job.as_deref()) }).await;
            let _ = this.update(cx, |v, cx| {
                if v.generation == generation {
                    v.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn row(&self, i: usize, (first, last): (bool, bool), cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(r) = self.rows.as_ref().and_then(|rows| rows.get(i)) else {
            return div().into_any_element();
        };
        let tz = jiff::tz::TimeZone::system();
        let words = r.step.words(!r.hidden);
        let address = if r.hidden {
            Some(crate::out_of_sight::HIDDEN_GALLERY.to_string())
        } else {
            r.url().map(String::from)
        };
        // a hidden gallery's line: no address to open or copy
        let web = (!r.hidden).then(|| r.url()).flatten().map(String::from);
        let meta = match address {
            Some(a) => format!("{} · {a}", time(r.at, self.now_ms, &tz)),
            None => time(r.at, self.now_ms, &tz),
        };
        let sort = r.step.sort();
        let icon = Icon::new(sort_icon(sort)).when(sort == Sort::Problem, |i| i.text_color(theme.warning));
        let radius = theme.radius_lg;
        let row = div()
            .id(("log-row", i))
            .debug_selector(move || format!("log-row-{i}"))
            .size_full()
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .bg(theme.secondary)
            .border_x_1()
            .border_b_1()
            .border_color(theme.border)
            .when(first, |d| d.border_t_1().rounded_t(radius))
            .when(last, |d| d.rounded_b(radius))
            .child(
                div()
                    .size(rems(1.5))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.muted_foreground)
                    .child(icon),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().truncate().child(chrome::text(words)))
                    .child(div().truncate().child(chrome::meta(meta, cx))),
            )
            .test_support();
        crate::addresses::menu(row, web.as_deref(), cx)
    }

    fn toolbar(&self, any: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let site = div()
            .w(rems(11.))
            .min_w(rems(7.))
            .child(chrome::select("log-site", "Site", Select::new(&self.site_select)))
            .into_any_element();
        let problems = chrome::button("log-problems", crate::qa::Kind::Toggle)
            .label("Problems only")
            .icon(IconName::TriangleAlert)
            .outline()
            .selected(self.problems)
            .on_click(cx.listener(|v, _, _, cx| v.set_problems(!v.problems, cx)))
            .into_any_element();
        let copy = crate::showme::anchor(
            "log-copy",
            chrome::action_button("log-copy", "log.copy")
                .label("Copy for a bug report")
                .outline()
                .disabled(self.shown.is_empty())
                .on_click(|_, window, cx| window.dispatch_action(Box::new(CopyLog), cx)),
        )
        .into_any_element();
        let clear = chrome::action_button("log-clear", "log.clear")
            .label("Clear log")
            .outline()
            .disabled(!any)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ClearLog), cx))
            .into_any_element();
        let meta = self
            .rows
            .as_ref()
            .filter(|_| any)
            .map(|_| crate::listing::plural(self.shown.len(), "step", "steps"));
        chrome::toolbar("Log", meta.map(SharedString::from), [site, problems, copy, clear], cx)
    }

    /// Whose steps these are, when one download's: and the way back to everything.
    fn one_download(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.job.as_ref()?;
        let title = self.job_title.clone().unwrap_or_default();
        Some(
            div()
                .debug_selector(|| "log-one-download".into())
                .px_4()
                .pt_2()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(chrome::meta(format!("One download's steps: {title}"), cx)),
                )
                .child(
                    chrome::button("log-all-downloads", crate::qa::Kind::Button)
                        .label("Show every download")
                        .ghost()
                        .small()
                        .on_click(cx.listener(|v, _, _, cx| v.show_job(None, cx))),
                )
                .into_any_element(),
        )
    }
}

impl Render for LogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((items, at)) = self.new_sites.take() {
            self.site_select.update(cx, |s, cx| {
                s.set_items(items, window, cx);
                s.set_selected_index(Some(IndexPath::new(at)), window, cx);
            });
        }
        let any = self.rows.as_ref().is_some_and(|r| !r.is_empty());
        let toolbar = self.toolbar(any, cx);
        let pad = look::current(cx).metrics().row_pad_y;
        let body = match &self.rows {
            None => crate::screens::message("Reading the log…"),
            Some(_) if !any => div()
                .id("empty-log")
                .debug_selector(|| "empty-log".into())
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(chrome::empty_state(
                    IconName::ScrollText,
                    "Nothing in the log yet.",
                    "Each download and Find read lists what it did here, a step at a time: the pages and pictures it \
                     asked for, how the site answered, what it waited for and what it skipped.",
                    Some(chrome::learn_more("history-and-log")),
                ))
                .test_support()
                .into_any_element(),
            Some(_) if self.shown.is_empty() => crate::screens::message("No step matches."),
            Some(_) => {
                let shown = Arc::new(self.shown.clone());
                let count = shown.len();
                let height = rems(2.5).to_pixels(window.rem_size()) + pad * 2.;
                uniform_list(
                    "log-list",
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
            .id("log-screen")
            .debug_selector(|| "log-screen".into())
            .key_context(actions::LOG)
            .track_focus(&self.focus)
            .on_action(cx.listener(|v, _: &CopyLog, _, cx| v.copy(cx)))
            .on_action(cx.listener(|v, _: &ClearLog, _, cx| v.clear(cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .children(self.one_download(cx))
            .child(body)
    }
}

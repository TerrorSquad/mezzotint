//! The Downloads screen's "Watching" section: the galleries and listings the owner asked Mezzotint to check on a
//! schedule (mezzotint-core's subscriptions). One row each: what is watched, when it was last checked and what that
//! found, when the next check is, and its interval, night switch, Pause / Resume, Check now and Remove (with an
//! Undo that watches it again with the same settings). A summary line under the title says what matters across them,
//! and a listing whose checks found more than one check queues (`watch::PER_CHECK`) says how many wait, with **Fetch
//! the rest** (ADR 0041). Held addresses are never drawn, only their count.
//!
//! The engine keeps the subscriptions; this view takes its in-memory copy on the Downloads screen's own poll, only
//! while the screen is shown, and runs every engine call on the background executor (`watch` and `watch_act` write
//! `subscriptions.json`, and `watches` waits for a write in progress).

use crate::chrome::{icon_button, list_row, row_action, section_title};
use crate::look;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, WeakEntity, Window, div, px, rems,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use mezzotint_core::download::queue::{Downloads, WatchAction};
use mezzotint_core::download::watch::{CHOICES_HOURS, PER_CHECK, Subscription, WatchKind};
use mezzotint_core::text::plural;
use std::collections::HashMap;
use std::sync::Arc;

/// The interval choices as the select shows them, in `CHOICES_HOURS`' order.
pub const EVERY_LABELS: [&str; 5] = [
    "Every 6 hours",
    "Every 12 hours",
    "Every day",
    "Every 3 days",
    "Every week",
];
/// Rows shown before the list scrolls.
const ROWS_SHOWN: usize = 4;

type Labels = SelectState<Vec<&'static str>>;

/// "3 hours ago", "yesterday": how long ago `secs` seconds was, in whole units.
pub(crate) fn ago(secs: i64) -> String {
    match secs {
        ..60 => "just now".into(),
        60..3600 => format!(
            "{} ago",
            plural(usize::try_from(secs / 60).unwrap_or(0), "minute", "minutes")
        ),
        3600..86_400 => format!(
            "{} ago",
            plural(usize::try_from(secs / 3600).unwrap_or(0), "hour", "hours")
        ),
        86_400..172_800 => "yesterday".into(),
        _ => format!("{} days ago", secs / 86_400),
    }
}

fn parse(t: Option<&str>) -> Option<Timestamp> {
    t?.parse().ok()
}

/// The row's first line: how the last check went, or why it is paused.
#[must_use]
pub fn checked_line(s: &Subscription, now: Timestamp) -> String {
    if s.paused {
        return match s.paused_why.as_deref() {
            None => "Paused".into(),
            // the engine's own reason already says so ("Paused after 5 checks …")
            Some(why) if why.starts_with("Paused") => why.into(),
            Some(why) => format!("Paused: {why}"),
        };
    }
    let Some(at) = parse(s.last_checked.as_deref()) else {
        return "Not checked yet".into();
    };
    let when = ago(now.as_second() - at.as_second());
    let found = if s.bot_check.is_some() {
        "the site showed a check".to_string()
    } else if s.fails > 0 {
        "it didn't go through".to_string()
    } else {
        match (s.last_new.unwrap_or(0), s.kind) {
            (0, _) => "nothing new".into(),
            (n, WatchKind::Gallery) => plural(n as usize, "new picture", "new pictures"),
            (n, WatchKind::Listing) => plural(n as usize, "new gallery", "new galleries"),
        }
    };
    format!("Checked {when}: {found}")
}

/// "This week" in the summary: a last check this long ago or less.
const WEEK_SECS: i64 = 7 * 86_400;

/// The line under "Watching (n)": how many are watched, then only the parts that aren't zero: found something this
/// week (the last check, within 7 days, queued or found something: only the last check is kept), paused, held by a
/// site's check, with galleries waiting past one check's `PER_CHECK`.
#[must_use]
pub fn summary(subs: &[Subscription], now: Timestamp) -> String {
    let count = |f: &dyn Fn(&Subscription) -> bool| subs.iter().filter(|s| f(s)).count();
    let this_week = count(&|s| {
        s.last_new.unwrap_or(0) > 0
            && parse(s.last_checked.as_deref())
                .is_some_and(|t| (0..=WEEK_SECS).contains(&(now.as_second() - t.as_second())))
    });
    let parts = [
        (this_week, "found something this week"),
        (count(&|s| s.paused), "paused"),
        (count(&|s| s.bot_check.is_some()), "waiting on a site's check"),
        (count(&|s| !s.held.is_empty()), "with more waiting"),
    ];
    let mut out = vec![plural(subs.len(), "watched", "watched")];
    out.extend(
        parts
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, what)| plural(n, what, what)),
    );
    out.join(", ")
}

/// A listing row's note while galleries wait past one check's `PER_CHECK`.
#[must_use]
pub fn held_line(held: usize) -> String {
    format!(
        "{}: each check queues {PER_CHECK}",
        plural(held, "more gallery waits", "more galleries wait")
    )
}

/// The row's second line: when the next check is, in the system's time zone.
#[must_use]
pub fn next_line(s: &Subscription, now: Timestamp) -> String {
    next_line_in(s, now, &TimeZone::system())
}

/// `next_line` with the time zone given (tests use UTC).
#[must_use]
pub fn next_line_in(s: &Subscription, now: Timestamp, tz: &TimeZone) -> String {
    if s.paused {
        return "No checks while paused".into();
    }
    if s.bot_check.is_some() {
        return "Waits until you get past the site's check".into();
    }
    let Some(at) = parse(s.next_at.as_deref()) else {
        return "Next check soon".into();
    };
    let secs = at.as_second() - now.as_second();
    if secs < 60 {
        return "Next check in a moment".into();
    }
    if s.night_only && secs < 86_400 {
        return format!(
            "Next check tonight after {}",
            at.to_zoned_datetime(tz.clone()).strftime("%H:%M")
        );
    }
    // the unit by the rounded count, so 59.6 minutes reads "1 hour", and hours up to 47, then days
    let n = |unit: i64| usize::try_from((secs + unit / 2) / unit).unwrap_or(1).max(1);
    let about = if n(60) < 60 {
        plural(n(60), "minute", "minutes")
    } else if n(3600) < 48 {
        plural(n(3600), "hour", "hours")
    } else {
        plural(n(86_400), "day", "days")
    };
    format!("Next check in about {about}")
}

/// What a row calls the subscription: its gallery's title when a download has one, else the address' site and path.
#[must_use]
pub fn title_of<S: std::hash::BuildHasher>(s: &Subscription, titles: &HashMap<String, String, S>) -> String {
    if let Some(t) = titles.get(&s.url).filter(|t| !t.is_empty()) {
        return t.clone();
    }
    match url::Url::parse(&s.url) {
        Ok(u) => {
            let query = u.query().map_or_else(String::new, |q| format!("?{q}"));
            format!("{}{}{query}", u.host_str().unwrap_or_default(), u.path())
        }
        Err(_) => s.url.clone(),
    }
}

/// "Only at night"'s tooltip: the night window it keeps to.
#[must_use]
pub fn night_tip(window: (u32, u32)) -> String {
    format!(
        "Checks only between {:02}:00 and {:02}:00, the night window for automatic retries",
        window.0, window.1
    )
}

/// A row's fixed height: the density's padding, the title (Body) and its two lines (Meta), a third with `held`
/// (galleries waiting), and room for the select.
#[must_use]
pub fn row_height(m: &look::Metrics, rem: Pixels, held: bool) -> f32 {
    let r = f32::from(rem);
    let lines = if held { 3. } else { 2. };
    (2. * f32::from(m.row_pad_y) + (r * 1.5 + lines * r * 0.875 * 1.5).max(32.)).ceil()
}

fn every_at(hours: u32) -> usize {
    CHOICES_HOURS.iter().position(|&h| h == hours).unwrap_or(2)
}

/// What `act` shows at once, before the engine's copy comes back: the engine's own rule (the next refresh brings
/// its `next_at`).
pub use mezzotint_core::download::watch::apply;

/// A subscription removed, for its Undo.
pub struct Removed {
    pub sub: Subscription,
    pub title: String,
}

pub struct WatchingView {
    /// The engine's last copy, in the order it keeps them.
    pub subs: Vec<Subscription>,
    /// Gallery titles by address, from the download list.
    titles: HashMap<String, String>,
    /// The night window (`AutoRetry::from`/`to`).
    window: (u32, u32),
    /// The last Remove, until the next action here.
    pub undo: Option<Removed>,
    /// Why the last action didn't go through.
    pub problem: Option<String>,
    /// Each row's interval select, by subscription id.
    selects: HashMap<String, (Entity<Labels>, gpui_kit::Subscription)>,
    /// Copies taken so far (tests check the poll stops off screen).
    pub reads: usize,
    /// What the rows may show (the Downloads screen's look, ADR 0019): a watched gallery out of sight reads "Hidden
    /// gallery"; none yet hides every row.
    pub sight: Option<crate::out_of_sight::Sight>,
    downloads: Arc<Downloads>,
}

impl WatchingView {
    #[must_use]
    pub fn new(downloads: Arc<Downloads>) -> WatchingView {
        WatchingView {
            subs: Vec::new(),
            titles: HashMap::new(),
            window: (1, 6),
            undo: None,
            problem: None,
            selects: HashMap::new(),
            reads: 0,
            sight: None,
            downloads,
        }
    }

    /// Whether the section shows: something watched, or an Undo to offer.
    #[must_use]
    pub fn is_shown(&self) -> bool {
        !self.subs.is_empty() || self.undo.is_some()
    }

    /// A row's title: "Hidden gallery" for one out of sight (`title_of` otherwise).
    fn title(&self, s: &Subscription) -> String {
        if crate::out_of_sight::Sight::hides(self.sight.as_ref(), &s.url) {
            crate::out_of_sight::HIDDEN_GALLERY.into()
        } else {
            title_of(s, &self.titles)
        }
    }

    /// Whether `s`'s row draws its held note: galleries wait and it isn't out of sight.
    fn shows_held(&self, s: &Subscription) -> bool {
        !s.held.is_empty() && !crate::out_of_sight::Sight::hides(self.sight.as_ref(), &s.url)
    }

    /// Whether `url` is watched.
    #[must_use]
    pub fn watches(&self, url: &str) -> bool {
        self.subs.iter().any(|s| s.url == url)
    }

    /// Takes the engine's copy again, off the UI thread.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (subs, titles, window) = cx
                .background_spawn(async move {
                    let titles: HashMap<String, String> = dl.snapshot().into_iter().map(|j| (j.url, j.title)).collect();
                    (dl.watches(), titles, dl.night_window())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.reads += 1;
                v.selects.retain(|id, _| subs.iter().any(|s| &s.id == id));
                v.subs = subs;
                v.titles = titles;
                v.window = window;
                cx.notify();
            });
        })
        .detach();
    }

    /// Watches `url` every day, by day and night, off the UI thread (the Watch buttons): `done` hears how it went.
    pub fn watch(
        &mut self,
        url: String,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<String, String>, &mut Context<Self>) + 'static,
    ) {
        self.subscribe(url, false, cx, done);
    }

    /// Watches `url` as a listing of galleries every day (the arrivals panel's "Watch this page" after a listing
    /// read): its first check is a baseline, later ones queue the galleries added since.
    pub fn watch_listing(
        &mut self,
        url: String,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<String, String>, &mut Context<Self>) + 'static,
    ) {
        self.subscribe(url, true, cx, done);
    }

    fn subscribe(
        &mut self,
        url: String,
        listing: bool,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<String, String>, &mut Context<Self>) + 'static,
    ) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    if listing {
                        dl.watch_listing(&url, 24, false)
                    } else {
                        dl.watch(&url, 24, false)
                    }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                done(v, got, cx);
                v.refresh(cx);
            });
        })
        .detach();
    }

    /// One action on subscription `id`, off the UI thread, then a fresh copy. The row shows it at once (a select
    /// doesn't snap back while the engine answers). Remove leaves an Undo.
    pub fn act(&mut self, id: &str, a: WatchAction, cx: &mut Context<Self>) {
        let Some(i) = self.subs.iter().position(|s| s.id == id) else {
            return;
        };
        let s = self.subs[i].clone();
        self.problem = None;
        self.undo = (a == WatchAction::Remove).then(|| Removed {
            title: self.title(&s),
            sub: s.clone(),
        });
        apply(&mut self.subs, i, a);
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (ok, removed) = cx
                .background_spawn(async move {
                    // Undo puts back the engine's copy as it was just before: the row's may be a poll old
                    let removed = (a == WatchAction::Remove)
                        .then(|| dl.watches().into_iter().find(|w| w.id == s.id))
                        .flatten();
                    (dl.watch_act(&s.id, a), removed)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if !ok {
                    v.problem = Some("That didn't go through. Try again in a moment.".into());
                }
                if let (Some(undo), Some(sub)) = (v.undo.as_mut(), removed)
                    && undo.sub.id == sub.id
                {
                    undo.sub = sub;
                }
                v.refresh(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Undo of Remove: the subscription back as it was (interval, night setting, pause, last check and next one),
    /// so it isn't checked at once.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.undo.take() else { return };
        let dl = self.downloads.clone();
        let s = r.sub;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { dl.watch_restore(s) }).await;
            let _ = this.update(cx, |v, cx| {
                v.problem = got.err();
                v.refresh(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Each row's select, made once a window is at hand, and showing its subscription's interval.
    fn selects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for s in self.subs.clone() {
            let at = every_at(s.every_hours);
            if let Some((state, _)) = self.selects.get(&s.id) {
                if state.read(cx).selected_index(cx).map(|ix| ix.row) != Some(at) {
                    state.update(cx, |st, cx| st.set_selected_index(Some(IndexPath::new(at)), window, cx));
                }
                continue;
            }
            let state = cx.new(|cx| SelectState::new(EVERY_LABELS.to_vec(), Some(IndexPath::new(at)), window, cx));
            let id = s.id.clone();
            let watch = cx.subscribe(&state, move |v, _, e: &SelectEvent<Vec<&'static str>>, cx| {
                if let SelectEvent::Confirm(Some(label)) = e
                    && let Some(at) = EVERY_LABELS.iter().position(|l| l == label)
                    && v.subs.iter().any(|s| s.id == id && s.every_hours != CHOICES_HOURS[at])
                {
                    v.act(&id, WatchAction::Every(CHOICES_HOURS[at]), cx);
                }
            });
            self.selects.insert(s.id.clone(), (state, watch));
        }
    }

    #[allow(clippy::too_many_lines)] // one row: its lines, then its controls in the order drawn
    fn row(&self, i: usize, now: Timestamp, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.subs[i];
        let paused_all = self.downloads.paused_all();
        // the listeners name the subscription, not the row: a refresh between the frame and the click can move rows
        let id = s.id.clone();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        // a gallery out of sight keeps its row as it was: "Hidden gallery", nothing more
        let hidden = crate::out_of_sight::Sight::hides(self.sight.as_ref(), &s.url);
        let held = self.shows_held(s).then_some(s.held.len());
        let height = row_height(&look::current(cx).metrics(), theme.font_size, held.is_some());
        let meta = |id: String, text: String| {
            div()
                .debug_selector(move || id.clone())
                .text_size(rems(0.875))
                .truncate()
                .text_color(muted)
                .child(SharedString::from(text.clone()).test_text(text))
        };
        let select = self.selects.get(&s.id).map(|(state, _)| {
            div()
                .id(("watch-every", i))
                .test_support()
                .w(rems(9.5))
                .child(Select::new(state).accessibility_label("Check every").small())
        });
        let night = Switch::new(("watch-night", i))
            .checked(s.night_only)
            .label("Only at night")
            .tooltip(night_tip(self.window))
            .small()
            .on_click(cx.listener({
                let id = id.clone();
                move |v, on: &bool, _, cx| v.act(&id, WatchAction::NightOnly(*on), cx)
            }));
        let pause = if s.paused {
            let id = id.clone();
            icon_button(("watch-pause", i), IconName::Play, "Resume")
                .on_click(cx.listener(move |v, _, _, cx| v.act(&id, WatchAction::Resume, cx)))
        } else {
            let id = id.clone();
            icon_button(("watch-pause", i), IconName::Pause, "Pause")
                .on_click(cx.listener(move |v, _, _, cx| v.act(&id, WatchAction::Pause, cx)))
        };
        let check = id.clone();
        let fetch = held.map(|_| {
            let id = id.clone();
            row_action(("watch-fetch-rest", i), "Fetch the rest")
                .on_click(cx.listener(move |v, _, _, cx| v.act(&id, WatchAction::FetchRest, cx)))
        });
        // Pause everything holds every check: said on each row in the job cards' words
        let next = if paused_all {
            crate::downloads::PAUSED_ALL.to_string()
        } else {
            next_line(s, now)
        };
        // a gallery out of sight: no address to open or copy
        let address = (!hidden).then(|| s.url.clone());
        let row = list_row(("watch", i), cx)
            .w_full()
            .h(px(height))
            .when(i > 0, |d| d.border_t_1().border_color(border))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(crate::chrome::text(self.title(s))),
                    )
                    .child(meta(format!("watch-checked-{i}"), checked_line(s, now)))
                    .child(meta(format!("watch-next-{i}"), next))
                    .children(held.map(|h| meta(format!("watch-held-{i}"), held_line(h)))),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .children(fetch)
                    .children(select)
                    .child(night)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(pause)
                            .child(
                                icon_button(("watch-check", i), IconName::RefreshCw, "Check now")
                                    .on_click(cx.listener(move |v, _, _, cx| v.act(&check, WatchAction::CheckNow, cx))),
                            )
                            .child(
                                icon_button(("watch-remove", i), IconName::Delete, "Stop watching")
                                    .on_click(cx.listener(move |v, _, _, cx| v.act(&id, WatchAction::Remove, cx))),
                            ),
                    ),
            )
            .test_support();
        crate::addresses::menu(row, address.as_deref(), cx)
    }
}

impl Render for WatchingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.selects(window, cx);
        let now = Timestamp::now();
        let theme = cx.theme();
        let (secondary, border, radius, danger) = (theme.secondary, theme.border, theme.radius_lg, theme.danger);
        let metrics = look::current(cx).metrics();
        let font = theme.font_size;
        // the first `ROWS_SHOWN` rows, each as tall as its lines
        let height: f32 = self
            .subs
            .iter()
            .take(ROWS_SHOWN)
            .map(|s| row_height(&metrics, font, self.shows_held(s)))
            .sum();
        let line = (!self.subs.is_empty()).then(|| {
            let text = summary(&self.subs, now);
            div()
                .debug_selector(|| "watching-summary".into())
                .text_size(rems(0.875))
                .text_color(theme.muted_foreground)
                .child(SharedString::from(text.clone()).test_text(text))
        });
        let rows: Vec<AnyElement> = (0..self.subs.len()).map(|i| self.row(i, now, cx)).collect();
        let undo = self.undo.as_ref().map(|r| {
            div()
                .flex()
                .gap_2()
                .items_center()
                .text_size(rems(0.875))
                .child(
                    div()
                        .debug_selector(|| "watch-undo-line".into())
                        .min_w_0()
                        .truncate()
                        .child(format!("Stopped watching {}", r.title)),
                )
                .child(
                    Button::new("watch-undo")
                        .label("Undo")
                        .ghost()
                        .small()
                        .on_click(cx.listener(|v, _, _, cx| v.undo(cx))),
                )
        });
        let problem = self.problem.clone().map(|p| {
            div()
                .debug_selector(|| "watch-problem".into())
                .text_size(rems(0.875))
                .text_color(danger)
                .child(p)
        });
        div()
            .id("watching")
            .test_support()
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(section_title(format!("Watching ({})", self.subs.len())))
                    .child(crate::chrome::help_link("watching", "watching")),
            )
            .children(line)
            .when(!rows.is_empty(), |d| {
                // one card, as "Read before"'s: it scrolls past `ROWS_SHOWN` rows
                d.child(
                    div()
                        .overflow_hidden()
                        .rounded(radius)
                        .border_1()
                        .border_color(border)
                        .bg(secondary)
                        .child(div().id("watch-rows").h(px(height)).overflow_y_scroll().children(rows)),
                )
            })
            .children(undo)
            .children(problem)
    }
}

#[cfg(test)]
mod tests {
    use super::{apply, checked_line, held_line, next_line_in, night_tip, summary, title_of};
    use jiff::Timestamp;
    use jiff::tz::TimeZone;
    use mezzotint_core::download::queue::WatchAction;
    use mezzotint_core::download::watch::{Subscription, WatchKind};
    use std::collections::HashMap;

    fn sub(kind: WatchKind) -> Subscription {
        Subscription {
            id: "w".into(),
            url: "https://example.com/g/7?x=1".into(),
            kind,
            every_hours: 24,
            night_only: false,
            paused: false,
            paused_why: None,
            last_checked: None,
            last_new: None,
            next_at: None,
            fails: 0,
            bot_check: None,
            bot_check_seq: 0,
            seen: None,
            definition: None,
            held: Vec::new(),
            created_at: String::new(),
        }
    }

    const NOW: &str = "2026-11-29T12:00:00Z";

    fn now() -> Timestamp {
        NOW.parse().unwrap()
    }

    #[test]
    fn checked_line_table() {
        let checked = |kind, at: &str, new: Option<u32>| {
            let mut s = sub(kind);
            s.last_checked = Some(at.into());
            s.last_new = new;
            checked_line(&s, now())
        };
        let cases = [
            (
                checked(WatchKind::Gallery, "2026-11-29T10:00:00Z", Some(3)),
                "Checked 2 hours ago: 3 new pictures",
            ),
            (
                checked(WatchKind::Gallery, "2026-11-29T11:00:00Z", Some(1)),
                "Checked 1 hour ago: 1 new picture",
            ),
            (
                checked(WatchKind::Listing, "2026-11-29T11:30:00Z", Some(1)),
                "Checked 30 minutes ago: 1 new gallery",
            ),
            (
                checked(WatchKind::Listing, "2026-11-29T11:59:00Z", Some(4)),
                "Checked 1 minute ago: 4 new galleries",
            ),
            (
                checked(WatchKind::Gallery, "2026-11-28T09:00:00Z", Some(0)),
                "Checked yesterday: nothing new",
            ),
            (
                checked(WatchKind::Gallery, "2026-11-25T09:00:00Z", Some(0)),
                "Checked 4 days ago: nothing new",
            ),
            (
                checked(WatchKind::Gallery, "2026-11-29T11:59:40Z", None),
                "Checked just now: nothing new",
            ),
        ];
        for (got, want) in cases {
            assert_eq!(got, want);
        }
        assert_eq!(checked_line(&sub(WatchKind::Gallery), now()), "Not checked yet");
        let mut paused = sub(WatchKind::Gallery);
        paused.paused = true;
        assert_eq!(checked_line(&paused, now()), "Paused");
        paused.paused_why = Some("the site is gone".into());
        assert_eq!(checked_line(&paused, now()), "Paused: the site is gone");
        paused.paused_why = Some("Paused after 5 checks in a row went wrong. The last one: 404".into());
        assert_eq!(
            checked_line(&paused, now()),
            "Paused after 5 checks in a row went wrong. The last one: 404",
            "the engine's reason isn't prefixed twice"
        );
        let mut failed = sub(WatchKind::Gallery);
        failed.last_checked = Some("2026-11-29T10:00:00Z".into());
        failed.fails = 2;
        assert_eq!(
            checked_line(&failed, now()),
            "Checked 2 hours ago: it didn't go through"
        );
        failed.bot_check = Some("example.com".into());
        assert_eq!(
            checked_line(&failed, now()),
            "Checked 2 hours ago: the site showed a check"
        );
    }

    #[test]
    fn next_line_table() {
        let next = |at: &str, night: bool| {
            let mut s = sub(WatchKind::Gallery);
            s.next_at = Some(at.into());
            s.night_only = night;
            next_line_in(&s, now(), &TimeZone::UTC)
        };
        assert_eq!(next("2026-11-29T17:00:00Z", false), "Next check in about 5 hours");
        assert_eq!(next("2026-11-29T13:10:00Z", false), "Next check in about 1 hour");
        assert_eq!(next("2026-11-29T12:20:00Z", false), "Next check in about 20 minutes");
        assert_eq!(next("2026-11-29T12:01:00Z", false), "Next check in about 1 minute");
        assert_eq!(next("2026-12-02T12:00:00Z", false), "Next check in about 3 days");
        // rounded, and the unit by the rounded count
        assert_eq!(next("2026-11-29T12:59:40Z", false), "Next check in about 1 hour");
        assert_eq!(next("2026-11-29T14:40:00Z", false), "Next check in about 3 hours");
        assert_eq!(next("2026-11-30T18:00:00Z", false), "Next check in about 30 hours");
        assert_eq!(next("2026-12-01T11:20:00Z", false), "Next check in about 47 hours");
        assert_eq!(next("2026-12-01T11:40:00Z", false), "Next check in about 2 days");
        assert_eq!(next("2026-12-03T00:00:00Z", false), "Next check in about 4 days");
        assert_eq!(next("2026-11-29T11:00:00Z", false), "Next check in a moment");
        assert_eq!(next("2026-11-30T01:00:00Z", true), "Next check tonight after 01:00");
        assert_eq!(next("2026-12-05T01:00:00Z", true), "Next check in about 6 days");
        assert_eq!(
            next_line_in(&sub(WatchKind::Gallery), now(), &TimeZone::UTC),
            "Next check soon"
        );
        let mut paused = sub(WatchKind::Gallery);
        paused.paused = true;
        assert_eq!(next_line_in(&paused, now(), &TimeZone::UTC), "No checks while paused");
    }

    #[test]
    fn apply_shows_the_change_at_once() {
        let mut subs = vec![sub(WatchKind::Gallery), sub(WatchKind::Listing)];
        apply(&mut subs, 0, WatchAction::Every(72));
        assert_eq!(subs[0].every_hours, 72);
        apply(&mut subs, 0, WatchAction::Every(5));
        assert_eq!(subs[0].every_hours, 6, "snapped to a choice, as the engine does");
        apply(&mut subs, 0, WatchAction::NightOnly(true));
        assert!(subs[0].night_only);
        subs[0].paused_why = Some("why".into());
        subs[0].fails = 5;
        apply(&mut subs, 0, WatchAction::Pause);
        assert!(subs[0].paused);
        apply(&mut subs, 0, WatchAction::Resume);
        assert!(!subs[0].paused && subs[0].paused_why.is_none() && subs[0].fails == 0);
        apply(&mut subs, 0, WatchAction::Remove);
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].kind, WatchKind::Listing);
    }

    #[test]
    fn summary_table() {
        let checked = |at: &str, new: u32| {
            let mut s = sub(WatchKind::Listing);
            s.last_checked = Some(at.into());
            s.last_new = Some(new);
            s
        };
        assert_eq!(summary(&[], now()), "0 watched");
        assert_eq!(
            summary(&[sub(WatchKind::Gallery)], now()),
            "1 watched",
            "empty parts left out"
        );
        // this week: the last check within 7 days that found something; exactly 7 days counts, a second more doesn't
        let week = [
            checked("2026-11-29T10:00:00Z", 3),
            checked("2026-11-22T12:00:00Z", 1),
            checked("2026-11-22T11:59:59Z", 2),
            checked("2026-11-28T10:00:00Z", 0),
            checked("2026-11-29T12:00:01Z", 4),
        ];
        assert_eq!(summary(&week, now()), "5 watched, 2 found something this week");
        let mut paused = sub(WatchKind::Gallery);
        paused.paused = true;
        let mut held_back = sub(WatchKind::Gallery);
        held_back.bot_check = Some("example.com".into());
        let mut more = sub(WatchKind::Listing);
        more.held = vec!["https://example.com/g/1".into()];
        let mut all: Vec<_> = (0..1200).map(|_| sub(WatchKind::Gallery)).collect();
        all.extend([
            checked("2026-11-29T10:00:00Z", 3),
            paused.clone(),
            held_back,
            more.clone(),
            more,
        ]);
        assert_eq!(
            summary(&all, now()),
            "1,205 watched, 1 found something this week, 1 paused, 1 waiting on a site's check, 2 with more waiting"
        );
        assert_eq!(summary(&[paused], now()), "1 watched, 1 paused");
        assert_eq!(held_line(5), "5 more galleries wait: each check queues 20");
        assert_eq!(held_line(1), "1 more gallery waits: each check queues 20");
    }

    #[test]
    fn titles_and_tips() {
        let s = sub(WatchKind::Gallery);
        assert_eq!(title_of(&s, &HashMap::new()), "example.com/g/7?x=1");
        let titles = HashMap::from([(s.url.clone(), "Holiday".to_string())]);
        assert_eq!(title_of(&s, &titles), "Holiday");
        assert_eq!(
            night_tip((1, 6)),
            "Checks only between 01:00 and 06:00, the night window for automatic retries"
        );
    }
}

//! The Watching section on the Downloads screen, against a real engine on a temp library and the local fake site:
//! its rows and controls (interval, night, Pause / Resume, Check now, Remove with Undo), "Watch this folder" on the
//! Find screen, and the section behind quick-hide's cover and off screen.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use jiff::ZonedDateTime;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::{DownloadsView, POLL};
use mezzotint_app::watching::{WatchingView, checked_line};
use mezzotint_core::download::favourites::FindHow;
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::queue::{Downloads, WatchAction};
use mezzotint_core::download::watch::{Subscription, WatchKind};
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const GALLERY: &str = "/g/w1-3-800-0";
const ORGANIZER: &str = "/organizer/5/trip";

struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn fixture() -> Fixture {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    site.set(|k| k.photo_delay = Duration::from_millis(20));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    Fixture { site, data, d, _rt: rt }
}

fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frame(cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    (view, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn dl(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<Downloads> {
    view.read_with(cx, |app, _| app.downloads.clone()).unwrap()
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<DownloadsView> {
    view.read_with(cx, |app, _| app.downloads_view.clone()).unwrap()
}

fn watching(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<WatchingView> {
    screen(view, cx).read_with(cx, |v, _| v.watching.clone())
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frame(cx);
}

fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn label(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    let id = id.into();
    cx.update(|window, _| window.find(id).label().map(str::to_string))
}

fn shown(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn only(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Subscription {
    let mut subs = dl(view, cx).watches();
    assert_eq!(subs.len(), 1, "{subs:?}");
    subs.remove(0)
}

/// The fake site's gallery downloaded and watched (from its job row), the section showing it.
fn watched_gallery(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture) {
    let engine = dl(view, cx);
    assert!(engine.add(&[f.site.url(GALLERY)])[0].is_ok());
    assert!(engine.wait_idle(Duration::from_secs(10)));
    screen(view, cx).update(cx, DownloadsView::refresh);
    frame(cx);
    click(cx, ("job-watch", 0usize));
    assert!(shown(cx, "watching"), "the section shows");
}

#[gpui_kit::test]
fn watching_rows_and_controls(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    assert!(!shown(cx, "watching"), "hidden while nothing is watched");
    watched_gallery(&view, cx, &f);
    let w = watching(&view, cx);
    assert_eq!(w.read_with(cx, |w, _| w.subs.len()), 1);
    assert_eq!(only(&view, cx).every_hours, 24);

    // "Every 3 days", as the select confirms it: the row shows it at once, before the engine answers
    let id = only(&view, cx).id;
    let shown_at_once = w.update(cx, |w, cx| {
        w.act(&id, WatchAction::Every(72), cx);
        w.subs[0].every_hours
    });
    assert_eq!(shown_at_once, 72, "no snap back while the engine answers");
    frame(cx);
    assert_eq!(only(&view, cx).every_hours, 72);

    click(cx, ("watch-night", 0usize));
    assert!(only(&view, cx).night_only, "only at night");

    click(cx, ("watch-pause", 0usize));
    assert!(only(&view, cx).paused);
    let line = w.read_with(cx, |w, _| checked_line(&w.subs[0], jiff::Timestamp::now()));
    assert_eq!(line, "Paused");
    assert_eq!(label(cx, ("watch-pause", 0usize)).as_deref(), Some("Resume"));
    click(cx, ("watch-pause", 0usize));
    assert!(!only(&view, cx).paused, "resumed");
    assert_eq!(label(cx, ("watch-pause", 0usize)).as_deref(), Some("Pause"));

    // Check now: the next tick asks the site
    let engine = dl(&view, cx);
    let before = f.site.hits_to(GALLERY).len();
    click(cx, ("watch-check", 0usize));
    engine.watch_due(&ZonedDateTime::now());
    until("the check asked the site", || f.site.hits_to(GALLERY).len() > before);
    assert!(engine.wait_idle(Duration::from_secs(10)));

    // Remove, then Undo puts it back as it was: settings, last check and schedule (not checked at once)
    let was = only(&view, cx);
    assert!(was.last_checked.is_some());
    click(cx, ("watch-remove", 0usize));
    assert!(engine.watches().is_empty(), "removed");
    assert!(shown(cx, "watching"), "the section stays for its Undo");
    click(cx, "watch-undo");
    let s = only(&view, cx);
    assert_eq!(
        (s.url, s.every_hours, s.night_only, s.paused),
        (f.site.url(GALLERY), 72, true, false)
    );
    assert_eq!(
        (s.last_checked, s.next_at, s.fails),
        (was.last_checked, was.next_at, was.fails)
    );
    assert!(!shown(cx, "watch-undo"));
    engine.shutdown();
}

#[gpui_kit::test]
fn find_watch_button(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let url = f.site.url(ORGANIZER);
    let u = url.clone();
    screen(&view, cx).update(cx, |v, cx| v.open_find(u, FindHow::default(), cx));
    frame(cx);
    let find = screen(&view, cx).read_with(cx, |v, _| v.find_screen.clone());
    let engine = dl(&view, cx);
    let id = find.read_with(cx, |f, _| f.session.read(&url).unwrap().id.clone());
    until("the read", || engine.find_view(&id).unwrap().finished);
    cx.executor().advance_clock(mezzotint_app::find::POLL);
    frame(cx);
    assert!(engine.watches().is_empty(), "a read alone watches nothing");
    // the folder's menu: Watch this folder
    let u = url.clone();
    find.update(cx, |f, cx| f.watch(u, cx));
    frame(cx);
    let s = only(&view, cx);
    assert_eq!((s.url, s.kind, s.every_hours), (url, WatchKind::Listing, 24));
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    assert!(shown(cx, "watching"), "the section lists it");
    assert!(engine.snapshot().is_empty(), "watching queues nothing by itself");
}

#[gpui_kit::test]
fn watching_hidden_behind_cover(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    watched_gallery(&view, cx, &f);
    assert!(shown(cx, ("watch-pause", 0usize)));
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(shown(cx, "cover"));
    for id in ["watching", "watch-rows", "watch-checked-0"] {
        assert!(!shown(cx, id), "{id} drawn under the cover");
    }
    assert!(!shown(cx, ("watch-pause", 0usize)));
    cx.update(|window, _| {
        let title = window.window_title();
        assert!(!title.contains("127.0.0.1") && !title.contains("w1"), "{title}");
    });
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(shown(cx, "watching"));

    // off screen the subscriptions aren't read
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    let w = watching(&view, cx);
    let reads = w.read_with(cx, |w, _| w.reads);
    for _ in 0..4 {
        cx.executor().advance_clock(POLL * 4);
        frame(cx);
    }
    assert_eq!(w.read_with(cx, |w, _| w.reads), reads, "read while off screen");
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    cx.executor().advance_clock(POLL);
    frame(cx);
    assert!(w.read_with(cx, |w, _| w.reads) > reads, "read again once shown");
}

/// Every label the Downloads screen names now, painted or as an accessible name.
fn labels_now(cx: &mut VisualTestContext) -> Vec<String> {
    use gpui_kit::test::TestQueryExt as _;
    cx.update(|window, _| {
        let mut all: Vec<String> = gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect();
        all.extend(window.elements().iter().filter_map(|e| e.label().map(str::to_string)));
        all
    })
}

/// The Watching line shows once a download has finished and nothing is watched yet, its `?` opening the topic; the
/// topic's **Watch** and **Watching** are the row's button before and after a click.
#[gpui_kit::test]
fn watch_hint_after_a_finished_download(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    assert!(!shown(cx, "watch-hint"), "nothing finished yet");
    let engine = dl(&view, cx);
    assert!(engine.add(&[f.site.url(GALLERY)])[0].is_ok());
    assert!(engine.wait_idle(Duration::from_secs(10)));
    screen(&view, cx).update(cx, DownloadsView::refresh);
    frame(cx);
    assert!(shown(cx, "watch-hint"));
    assert!(labels_now(cx).contains(&mezzotint_app::downloads::WATCH_HINT.to_string()));
    assert!(labels_now(cx).contains(&"Watch".to_string()));
    let page = mezzotint_app::site::url("watching");
    click(cx, "help-watch-hint");
    assert_eq!(cx.opened_url(), page, "the guide's page, in the browser");
    click(cx, ("job-watch", 0usize));
    assert!(shown(cx, "watching") && !shown(cx, "watch-hint"), "the section instead");
    assert!(labels_now(cx).contains(&"Watching".to_string()));
    // the section's own ? goes to the same page
    click(cx, "help-watching");
    assert_eq!(cx.opened_url(), page);
}

/// A Watching row's right-click menu opens and copies the watched address.
#[gpui_kit::test]
fn watching_address_open_and_copy(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    watched_gallery(&view, cx, &f);
    let url = f.site.url(GALLERY);
    assert_eq!(
        common::open_and_copy(cx, ("watch", 0usize)),
        (Some(url.clone()), Some(url))
    );
    dl(&view, cx).shutdown();
}

/// The fake site's organizer watched, its last check having found more than one check queues: `n` galleries held
/// (put in through Remove's Undo path, which takes a subscription as it was). Its id.
fn held_organizer(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, f: &Fixture, n: u32) -> String {
    let engine = dl(view, cx);
    let id = engine.watch_listing(&f.site.url(ORGANIZER), 24, false).unwrap();
    let mut s = engine.watches().into_iter().find(|s| s.id == id).unwrap();
    s.held = (0..n).map(|i| f.site.url(&format!("/gallery/{}", 40 + i))).collect();
    s.last_checked = Some(jiff::Timestamp::now().to_string());
    s.last_new = Some(20);
    // not due for a day: nothing checks it meanwhile
    s.next_at = Some((jiff::Timestamp::now() + jiff::SignedDuration::from_hours(24)).to_string());
    assert!(engine.watch_act(&id, WatchAction::Remove));
    assert_eq!(engine.watch_restore(s).unwrap(), id);
    watching(view, cx).update(cx, WatchingView::refresh);
    frame(cx);
    id
}

/// One line under the title says what matters across every subscription, its parts only when they aren't zero.
#[gpui_kit::test]
fn summary_line_names_what_matters(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    watched_gallery(&view, cx, &f);
    assert!(cx.debug_bounds("watching-summary").is_some());
    assert!(
        labels_now(cx).contains(&"1 watched".to_string()),
        "{:?}",
        labels_now(cx)
    );
    held_organizer(&view, cx, &f, 5);
    let engine = dl(&view, cx);
    let paused = engine.watch(&f.site.url("/g/sp-2-800-0"), 24, false).unwrap();
    assert!(engine.watch_act(&paused, WatchAction::Pause));
    watching(&view, cx).update(cx, WatchingView::refresh);
    frame(cx);
    let want = "3 watched, 1 found something this week, 1 paused, 1 with more waiting".to_string();
    assert!(labels_now(cx).contains(&want), "{:?}", labels_now(cx));
    engine.shutdown();
}

/// A listing with galleries held back says how many wait, never which, and offers Fetch the rest.
#[gpui_kit::test]
fn held_row_offers_fetch_the_rest(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    held_organizer(&view, cx, &f, 5);
    assert!(cx.debug_bounds("watch-held-0").is_some());
    assert!(shown(cx, ("watch-fetch-rest", 0usize)));
    let labels = labels_now(cx);
    assert!(
        labels.contains(&"5 more galleries wait: each check queues 20".to_string()),
        "{labels:?}"
    );
    assert!(labels.contains(&"Fetch the rest".to_string()), "{labels:?}");
    assert!(
        !labels.iter().any(|l| l.contains("/gallery/4")),
        "a held address drawn: {labels:?}"
    );
    assert!(dl(&view, cx).snapshot().is_empty(), "nothing queued by drawing it");
    dl(&view, cx).shutdown();
}

/// Fetch the rest queues every held gallery and the row's note goes at once.
#[gpui_kit::test]
fn fetch_the_rest_clears_the_note(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let id = held_organizer(&view, cx, &f, 3);
    let engine = dl(&view, cx);
    click(cx, ("watch-fetch-rest", 0usize));
    assert!(cx.debug_bounds("watch-held-0").is_none(), "the note goes");
    assert!(!shown(cx, ("watch-fetch-rest", 0usize)));
    let sub = engine.watches().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(sub.held, Vec::<String>::new());
    let mut queued: Vec<String> = engine.snapshot().into_iter().map(|j| j.url).collect();
    queued.sort();
    let want: Vec<String> = (40..43).map(|n| f.site.url(&format!("/gallery/{n}"))).collect();
    assert_eq!(queued, want);
    engine.shutdown();
}

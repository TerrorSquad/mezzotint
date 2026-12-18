//! The Downloads screen against a real engine on a temp library and the local fake site: pasting addresses,
//! progress in plain words, Stop / Resume / Retry / Remove / Download anyway, the 500 ms refresh, the window title,
//! and the engine's lifecycle with the library.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::{
    DownloadsView, POLL, SLOW_POLL, StatusIcon, WAITING_HOURS, card_line, has_details, status_line,
};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::job::{Counts, JobStatus, JobSummary};
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// The fake site on a tokio runtime the test owns, and an empty library with tiny gaps.
struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn fixture(settings: &Value) -> Fixture {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let mut s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    for (k, v) in settings.as_object().unwrap() {
        s[k] = v.clone();
    }
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    Fixture { site, data, d, _rt: rt }
}

/// The app on the fixture's library, its engine started, showing Downloads.
fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        // the fake site is on the loopback, which the private-network guard lets through only with this
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frame(cx);
    assert!(
        view.read_with(cx, |app, _| app.downloads.is_some()),
        "the engine started"
    );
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

/// Waits for the engine to settle, then reads its snapshot into the screen.
fn idle(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let dl = dl(view, cx);
    assert!(dl.wait_idle(Duration::from_secs(10)), "{:?}", dl.snapshot());
    screen(view, cx).update(cx, DownloadsView::refresh);
    frame(cx);
}

fn lines(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    screen(view, cx).read_with(cx, |v, _| v.rows.iter().map(status_line).collect())
}

fn paste(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, text: &str) {
    let input = screen(view, cx).read_with(cx, |v, _| v.input.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.set_value(text.to_string(), window, cx)));
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn paste_and_download(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let input = screen(&view, cx).read_with(cx, |v, _| v.input.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input(&f.site.url("/g/a-6-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Done · 6 saved"]);
    assert_eq!(
        input.read_with(cx, |s, _| s.value().to_string()),
        "",
        "the address was taken"
    );
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    let grid = view.read_with(cx, |app, _| app.galleries.clone()).unwrap();
    let counts: Vec<usize> = grid.read_with(cx, |g, _| g.list.iter().map(|g| g.count).collect());
    assert_eq!(counts, [6], "the new gallery is listed");
}

#[gpui_kit::test]
fn several_addresses_one_per_line(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let text = ["/g/x1-2-800-0", "/g/x2-2-800-0", "/g/x3-2-800-0"]
        .map(|p| f.site.url(p))
        .join("\n");
    paste(&view, cx, &text);
    click(cx, "download-add");
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Done · 2 saved"; 3]);
}

#[gpui_kit::test]
fn bad_line_reported(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &format!("not a url\n{}", f.site.url("/g/b-2-800-0")));
    click(cx, "download-add");
    idle(&view, cx);
    let (problem, kept) =
        screen(&view, cx).read_with(cx, |v, cx| (v.problem.clone(), v.input.read(cx).value().to_string()));
    assert_eq!(problem.as_deref(), Some("Not a web address: not a url"));
    assert_eq!(kept, "not a url", "the line that isn't an address stays in the box");
    assert!(cx.debug_bounds("download-problem").is_some(), "shown under the box");
    assert_eq!(lines(&view, cx), ["Done · 2 saved"], "the good line was taken");
}

/// What the engine left out at start (a subscriptions.json entry it couldn't read) is said under the box as the
/// screen opens, not just counted.
#[gpui_kit::test]
fn start_notes_shown(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let bad = json!([{ "id": "abd", "kind": "gallery", "everyHours": 24, "nightOnly": false, "paused": false,
                       "createdAt": "t" }]);
    std::fs::create_dir_all(f.data.join("mezzotint")).unwrap();
    write_stored(
        &f.data.join("mezzotint/subscriptions.json"),
        bad.to_string().as_bytes(),
        None,
    )
    .unwrap();
    let (view, cx) = open(cx, &f);
    let problem = screen(&view, cx).read_with(cx, |v, _| v.problem.clone());
    assert!(
        problem
            .as_deref()
            .is_some_and(|p| p.starts_with("1 subscription was in subscriptions.json")),
        "{problem:?}"
    );
    assert!(cx.debug_bounds("download-problem").is_some(), "shown under the box");
}

#[gpui_kit::test]
fn stop_and_resume(cx: &mut TestAppContext) {
    let f = fixture(&json!({ "imageConcurrency": 1 }));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/s-6-800-120"));
    click(cx, "download-add");
    let engine = dl(&view, cx);
    until("one saved", || engine.snapshot()[0].counts.saved >= 1);
    screen(&view, cx).update(cx, DownloadsView::refresh);
    click(cx, ("job-stop", 0usize));
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Stopped"]);
    click(cx, ("job-resume", 0usize));
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Done · 6 saved"]);
}

#[gpui_kit::test]
fn retry_failed(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/broken-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    let failed = lines(&view, cx)[0].clone();
    assert!(failed.starts_with("Done with problems · 2 saved, 1 "), "{failed}");
    let before = f.site.hits_to("/p/broken-1-800-0.png").len();
    click(cx, ("job-retry", 0usize));
    idle(&view, cx);
    assert!(f.site.hits_to("/p/broken-1-800-0.png").len() > before, "asked again");
    assert_eq!(lines(&view, cx)[0], failed);
}

#[gpui_kit::test]
fn remove_row(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/r-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    let engine = dl(&view, cx);
    let id = engine.snapshot()[0].id.clone();
    let name = engine.job(&id).unwrap().name.unwrap();
    click(cx, ("job-remove", 0usize));
    idle(&view, cx);
    assert!(lines(&view, cx).is_empty(), "the row went");
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    assert_eq!(lib.pictures(&name).unwrap().len(), 3, "the gallery stays");
}

#[gpui_kit::test]
fn asks_first_row(cx: &mut TestAppContext) {
    let f = fixture(&json!({ "confirmPictures": 5, "confirmMB": 0 }));
    let (view, cx) = open(cx, &f);
    // only the count matters here: 400 px pictures cost the fake site a quarter of the drawing 800 px ones do
    paste(&view, cx, &f.site.url("/g/c-30-400-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Asks first: 30 pictures"]);
    click(cx, ("job-yes", 0usize));
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Done · 30 saved"]);
}

#[gpui_kit::test]
fn refresh_runs_on_executor_timer(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/p-4-800-0"));
    click(cx, "download-add");
    assert!(dl(&view, cx).wait_idle(Duration::from_secs(10)));
    // no refresh by hand: the screen's own timer reads the snapshot
    assert_ne!(lines(&view, cx), ["Done · 4 saved"], "not read yet");
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    assert_eq!(lines(&view, cx), ["Done · 4 saved"]);
}

#[gpui_kit::test]
fn window_title_stays(cx: &mut TestAppContext) {
    let f = fixture(&json!({ "imageConcurrency": 1 }));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/t-4-800-100?title=SecretHoliday"));
    click(cx, "download-add");
    let engine = dl(&view, cx);
    until("one saved", || engine.snapshot()[0].counts.saved >= 1);
    screen(&view, cx).update(cx, DownloadsView::refresh);
    frame(cx);
    let shown = screen(&view, cx).read_with(cx, |v, _| v.rows[0].title.clone());
    assert_ne!(shown, "");
    cx.update(|window, _| {
        let title = window.window_title();
        assert!(
            !title.contains("Secret") && !title.contains("127.0.0.1") && !title.contains(&shown),
            "{title}"
        );
    });
    idle(&view, cx);
}

#[gpui_kit::test]
fn reopening_shuts_the_engine_down(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let old = dl(&view, cx);
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frame(cx);
    let new = dl(&view, cx);
    assert!(!Arc::ptr_eq(&old, &new), "a new engine for the library opened again");
    assert_eq!(Arc::strong_count(&old), 1, "nothing but the test holds the old engine");
}

#[gpui_kit::test]
fn locked_library_starts_no_engine(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frame(cx);
    view.read_with(cx, |app, _| {
        assert!(matches!(app.screen, Screen::KeyNeeded { .. }));
        assert!(app.downloads.is_none() && app.downloads_view.is_none());
    });
}

#[gpui_kit::test]
fn remove_running_stops_it(cx: &mut TestAppContext) {
    let f = fixture(&json!({ "imageConcurrency": 1 }));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/rr-8-800-150"));
    click(cx, "download-add");
    let engine = dl(&view, cx);
    until("one saved", || engine.snapshot()[0].counts.saved >= 1);
    screen(&view, cx).update(cx, DownloadsView::refresh);
    click(cx, ("job-remove", 0usize));
    idle(&view, cx);
    assert!(lines(&view, cx).is_empty(), "the row went");
    let pictures = |f: &Fixture| {
        f.site
            .hits()
            .iter()
            .filter(|h| h.path_and_query.starts_with("/p/"))
            .count()
    };
    let fetched = pictures(&f);
    assert!(fetched < 8, "stopped before the end: {fetched}");
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(pictures(&f), fetched, "nothing more is fetched");
}

/// With Downloads hidden from the sidebar, a running download still shows its count, at the sidebar's foot, and
/// a click there opens Downloads.
#[gpui_kit::test]
fn hidden_downloads_keep_their_count(cx: &mut TestAppContext) {
    let f = fixture(&json!({ "imageConcurrency": 1 }));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/hd-3-800-100"));
    click(cx, "download-add");
    view.update(cx, |app, cx| {
        let sidebar = mezzotint_app::customise::SidebarPrefs {
            hidden: vec!["nav.downloads".into()],
            ..app.prefs.sidebar.clone()
        };
        app.set_sidebar(sidebar, cx);
        app.go(Screen::Galleries, cx);
    });
    frame(cx);
    cx.update(|window, _| {
        assert!(window.try_find("nav-downloads").is_none(), "the row is hidden");
        assert_eq!(window.find("footer-downloads").label(), Some("Downloads · 1"));
    });
    click(cx, "footer-downloads");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Downloads);
    assert!(dl(&view, cx).wait_idle(Duration::from_secs(10)));
}

#[gpui_kit::test]
fn slow_poll_off_screen_while_busy(cx: &mut TestAppContext) {
    let f = fixture(&json!({ "imageConcurrency": 1 }));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/sp-3-800-100"));
    click(cx, "download-add");
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    assert_eq!(screen(&view, cx).read_with(cx, |v, _| v.polling()), Some(SLOW_POLL));
    assert_eq!(view.read_with(cx, MezzotintApp::downloads_label), "Downloads · 1");
    // the sidebar row: named with the count, the count drawn as a badge
    cx.update(|window, _| {
        assert_eq!(window.find("nav-downloads").label(), Some("Downloads · 1"));
        assert!(window.try_find("downloads-badge").is_some(), "a badge while busy");
    });
    assert!(dl(&view, cx).wait_idle(Duration::from_secs(10)));
    cx.executor().advance_clock(SLOW_POLL);
    cx.run_until_parked();
    frame(cx);
    assert_eq!(lines(&view, cx), ["Done · 3 saved"]);
    assert_eq!(view.read_with(cx, MezzotintApp::downloads_label), "Downloads");
    cx.update(|window, _| {
        assert_eq!(window.find("nav-downloads").label(), Some("Downloads"));
        assert!(window.try_find("downloads-badge").is_none(), "no badge once idle");
    });
    let grid = view.read_with(cx, |app, _| app.galleries.clone()).unwrap();
    assert_eq!(
        grid.read_with(cx, |g, _| g.list.len()),
        1,
        "the grid listed the new gallery by itself"
    );
    assert_eq!(
        screen(&view, cx).read_with(cx, |v, _| v.polling()),
        None,
        "idle and off screen: nothing is read"
    );
}

#[gpui_kit::test]
fn reopen_hands_running_jobs_to_the_new_engine(cx: &mut TestAppContext) {
    let f = fixture(&json!({ "imageConcurrency": 1 }));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/ro-6-800-150"));
    click(cx, "download-add");
    let old = dl(&view, cx);
    until("one saved", || old.snapshot()[0].counts.saved >= 1);
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frame(cx);
    // the old engine saved the running job as queued before the new one read it
    assert_eq!(
        old.snapshot()[0].status,
        mezzotint_core::download::job::JobStatus::Queued
    );
    let new = dl(&view, cx);
    assert!(!Arc::ptr_eq(&old, &new));
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Done · 6 saved"], "resumed by the new engine");
}

/// With nothing on the list the screen says what to do, and the state goes once a download is listed.
#[gpui_kit::test]
fn empty_downloads_state(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    assert!(cx.update(|window, _| window.try_find("empty-downloads").is_some()));
    paste(&view, cx, &f.site.url("/g/x1-2-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert!(cx.update(|window, _| window.try_find("empty-downloads").is_none()));
}

fn job(id: &str, status: JobStatus) -> JobSummary {
    JobSummary {
        id: id.into(),
        url: format!("https://example.com/g/{id}"),
        title: id.into(),
        status,
        error: None,
        reason: None,
        stated: None,
        counts: Counts {
            saved: 1,
            total: 4,
            ..Counts::default()
        },
        confirm: None,
        bot_check: None,
        sign_in: false,
        retry_at: None,
        notes: vec![],
        warnings: vec![],
        updated_at: String::new(),
        repair: false,
    }
}

const STATES: [JobStatus; 5] = [
    JobStatus::Running,
    JobStatus::Queued,
    JobStatus::Done,
    JobStatus::Failed,
    JobStatus::Stopped,
];

/// The screen showing one made-up row in each state (the engine left idle, so nothing replaces them).
fn rows_in_every_state(cx: &mut TestAppContext) -> (Fixture, Entity<MezzotintApp>, &mut VisualTestContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    screen(&view, cx).update(cx, |v, cx| {
        v.rows = STATES
            .iter()
            .enumerate()
            .map(|(i, s)| job(&format!("j{i}"), *s))
            .collect();
        cx.notify();
    });
    frame(cx);
    (f, view, cx)
}

/// Each row's status icon follows its job: a spinner while running, a tick when done, an alert when failed, pause
/// when stopped.
#[gpui_kit::test]
fn job_status_icons(cx: &mut TestAppContext) {
    let (_f, _view, cx) = rows_in_every_state(cx);
    let want = ["running", "waiting", "done", "failed", "paused"];
    for (i, (state, name)) in STATES.iter().zip(want).enumerate() {
        assert_eq!(StatusIcon::of(&job("x", *state)).name(), name);
        assert!(
            cx.debug_bounds(format!("job-icon-{name}-{i}").leak()).is_some(),
            "row {i} shows its {name} icon"
        );
    }
    assert!(cx.update(|window, _| window.try_find("empty-downloads").is_none()));
    // done with some pictures failed: a warning, not the all-clear tick beside its Retry
    let mut partial = job("p", JobStatus::Done);
    partial.counts.failed = 1;
    assert_eq!(StatusIcon::of(&partial).name(), "problems");
}

/// Sites is its own screen (review 2026-12-11 L1): Downloads draws none of its controls, and its toolbar's **Sites**
/// goes there, where the Test and the list show. The toolbar's Retry all went too (R1): Needs attention has the one.
#[gpui_kit::test]
fn sites_left_downloads(cx: &mut TestAppContext) {
    let (_f, view, cx) = rows_in_every_state(cx);
    frame(cx);
    assert!(cx.debug_bounds("site-test-address").is_none(), "no Sites on Downloads");
    assert!(!cx.update(|window, _| window.try_find("downloads-retry-all").is_some()));
    click(cx, "downloads-sites");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Sites);
    for _ in 0..50 {
        frame(cx);
        if cx.debug_bounds("site-summary-4").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        cx.debug_bounds("site-test-address").is_some(),
        "the Test, first on Sites"
    );
    assert!(
        cx.debug_bounds("site-summary-4").is_some(),
        "and the list, read when the screen shows"
    );
}

/// The jobs card is as tall as its rows, two lines each, not the whole screen.
#[gpui_kit::test]
fn jobs_card_fits_its_rows(cx: &mut TestAppContext) {
    let (_f, _view, cx) = rows_in_every_state(cx);
    let row = cx.update(|_, cx| {
        mezzotint_app::downloads::row_height(&mezzotint_app::look::current(cx).metrics(), cx.theme().font_size)
    });
    let card = cx.debug_bounds("jobs-card").unwrap().size.height;
    let screen = cx.update(|window, _| window.viewport_size().height);
    #[allow(clippy::cast_precision_loss)]
    let want = row * STATES.len() as f32 + 2.;
    assert!(
        f32::from(screen) > want + 200.,
        "room to spare, so filling it would show"
    );
    assert!(
        (f32::from(card) - want).abs() <= 1.,
        "card {card:?}, rows {want}, screen {screen:?}"
    );
}

/// The progress bar shows only while a download runs or waits its turn.
#[gpui_kit::test]
fn progress_only_while_active(cx: &mut TestAppContext) {
    let (_f, _view, cx) = rows_in_every_state(cx);
    for (i, state) in STATES.iter().enumerate() {
        let active = matches!(state, JobStatus::Running | JobStatus::Queued);
        assert_eq!(
            cx.debug_bounds(format!("job-progress-{i}").leak()).is_some(),
            active,
            "row {i} ({state:?})"
        );
    }
}

/// A finished download's Watch button watches its address every day, then says Watching and can't be pressed again.
#[gpui_kit::test]
fn watch_from_job_row(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/wj-2-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert_eq!(
        cx.update(|window, _| window.find(("job-watch", 0usize)).label().map(str::to_string)),
        Some("Watch".into())
    );
    assert_eq!(dl(&view, cx).watches(), []);
    click(cx, ("job-watch", 0usize));
    frame(cx);
    let subs = dl(&view, cx).watches();
    assert_eq!(subs.len(), 1);
    assert_eq!(
        (subs[0].url.as_str(), subs[0].every_hours),
        (f.site.url("/g/wj-2-800-0").as_str(), 24)
    );
    cx.update(|window, _| {
        let b = window.find(("job-watch", 0usize));
        assert_eq!(b.label(), Some("Watching"));
        assert_eq!(b.disabled(), Some(true));
    });
    // pressed again: still the one subscription
    click(cx, ("job-watch", 0usize));
    frame(cx);
    assert_eq!(dl(&view, cx).watches().len(), 1);
}

/// "Fetch pictures I deleted before" lets one Download fetch a picture set aside since it was saved, then unticks
/// itself; without it the archive keeps the picture back, and the job's note says so.
#[gpui_kit::test]
fn archive_tick_one_shot(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let picture = "/p/arc-1-800-0.png";
    paste(&view, cx, &f.site.url("/g/arc-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    let engine = dl(&view, cx);
    let id = engine.snapshot()[0].id.clone();
    let job = engine.job(&id).unwrap();
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    let file = job.items[1].file.clone().unwrap();
    mezzotint_core::download::store::set_aside(&lib, &job.name.unwrap(), &file).unwrap();
    lib.sync().unwrap();
    click(cx, ("job-remove", 0usize));
    idle(&view, cx);
    assert_eq!(f.site.hits_to(picture).len(), 1);

    // a gallery listing it again, without the tick: kept back, said in the row's note line
    let more = f.site.url("/g/arc-5-800-0");
    paste(&view, cx, &more);
    click(cx, "download-add");
    idle(&view, cx);
    assert_eq!(f.site.hits_to(picture).len(), 1, "fetched without the tick");
    let line = screen(&view, cx).read_with(cx, |v, _| v.rows[0].notes.join(" "));
    assert!(line.contains("deleted since"), "{line}");

    // ticked: fetched, and the tick clears itself
    paste(&view, cx, &more);
    // behind the box's Options
    click(cx, "box-options");
    click(cx, "box-ignore-archive");
    assert!(screen(&view, cx).read_with(cx, |v, _| v.ignore_archive));
    click(cx, "download-add");
    assert!(
        !screen(&view, cx).read_with(cx, |v, _| v.ignore_archive),
        "one download only"
    );
    idle(&view, cx);
    assert_eq!(f.site.hits_to(picture).len(), 2, "fetched with the tick");
    cx.update(|window, _| assert_eq!(window.find("box-ignore-archive").checked(), Some(false)));
}

/// Repair from the gallery's menu: greyed out with its reason while it can't run, then one download into the same
/// gallery, the toast's Show in Downloads, and a card that says Repair. The failed picture is fetched again.
#[gpui_kit::test]
fn repair_menu_flow(cx: &mut TestAppContext) {
    use mezzotint_app::actions;
    use mezzotint_app::downloads::card_title;
    use mezzotint_core::download::queue::{REPAIR_IN_USE, REPAIR_NO_SOURCE};
    let f = fixture(&json!({ "skipSimilar": 0 }));
    f.site.set(|k| k.missing_once = vec!["/p/fix-1-800-0.png".into()]);
    // a gallery made by hand beside it: nothing to repair from
    common::library(f.d.path(), None, &[("mine", 1)]);
    let meta = f.data.join("images/mine/gallery.json");
    let mut m: Value = serde_json::from_slice(&std::fs::read(&meta).unwrap()).unwrap();
    m["sources"] = json!([]);
    std::fs::write(&meta, m.to_string()).unwrap();
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/fix-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert!(
        lines(&view, cx)[0].ends_with(", 1 not found on the site"),
        "{:?}",
        lines(&view, cx)
    );

    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    let grid = view.read_with(cx, |app, _| app.galleries.clone()).unwrap();
    let names: Vec<String> = grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect());
    let at = |n: &str| names.iter().position(|x| x == n).unwrap();
    let fixed = names.iter().find(|n| *n != "mine").unwrap().clone();
    grid.update(cx, |g, cx| g.pick(at("mine"), cx));
    assert_eq!(grid.read_with(cx, |g, _| g.repair_blocked()), Some(REPAIR_NO_SOURCE));
    assert!(!grid.read_with(cx, |g, _| g.available("gallery.repair")), "greyed out");
    grid.update(cx, |g, cx| g.pick(at("mine"), cx));
    grid.update(cx, |g, cx| g.pick(at(&fixed), cx));
    assert!(grid.read_with(cx, |g, _| g.available("gallery.repair")));
    frame(cx);
    let focus = grid.read_with(cx, |g, _| g.focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    frame(cx);
    // the palette and the menu run the registry action
    assert!(cx.update(|window, cx| actions::run("gallery.repair", window, cx)));
    frame(cx);
    // its download is under way or done: while one writes to it, a second Repair waits
    let dl = dl(&view, cx);
    if dl.repair_busy(&fixed) {
        assert_eq!(grid.read_with(cx, |g, _| g.repair_blocked()), Some(REPAIR_IN_USE));
    }
    let toast = view.read_with(cx, |a, _| {
        a.toast.as_ref().map(|t| (t.text.to_string(), t.show_downloads))
    });
    assert_eq!(toast, Some(("Repair started: 1 download".to_string(), true)));
    click(cx, "toast-downloads");
    frame(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Downloads);
    idle(&view, cx);
    let rows = screen(&view, cx).read_with(cx, |v, _| v.rows.clone());
    assert_eq!(rows.len(), 1, "the same download, into the same gallery");
    // the card says Repair for the run only: once it ends it is the gallery's download again
    assert!(
        !card_title(&rows[0]).starts_with("Repair: "),
        "{}",
        card_title(&rows[0])
    );
    assert_eq!(lines(&view, cx), ["Done · 3 saved"]);
    assert_eq!(
        f.site.hits_to("/p/fix-1-800-0.png").len(),
        2,
        "the failed one asked again"
    );
}

/// Outside the download hours a new download makes no request and its card says it waits for them; once the hours
/// begin (here by turning them off) it runs.
#[gpui_kit::test]
fn waits_for_download_hours(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let engine = dl(&view, cx);
    let h = u32::try_from(jiff::ZonedDateTime::now().hour()).unwrap();
    engine.set_limits(0, Some(((h + 2) % 24, (h + 3) % 24)));
    paste(&view, cx, &f.site.url("/g/later-2-800-0"));
    click(cx, "download-add");
    frame(cx);
    std::thread::sleep(Duration::from_millis(300));
    screen(&view, cx).update(cx, DownloadsView::refresh);
    frame(cx);
    let (held, rows) = screen(&view, cx).read_with(cx, |v, _| (v.held, v.rows.clone()));
    assert_eq!(held, Some(WAITING_HOURS));
    assert_eq!(
        rows.iter().map(|r| card_line(r, held)).collect::<Vec<_>>(),
        [WAITING_HOURS]
    );
    assert!(f.site.hits().is_empty(), "no request outside the hours");
    engine.set_limits(0, None);
    idle(&view, cx);
    assert_eq!(lines(&view, cx), ["Done · 2 saved"]);
    assert_eq!(screen(&view, cx).read_with(cx, |v, _| v.held), None);
}

/// A finished row is named after its gallery: the page's title when the gallery has none of its own, else its
/// address, never the folder's slug; Open goes to the gallery. A hidden gallery still reads "Hidden gallery".
#[gpui_kit::test]
fn finished_row_shows_the_gallery_title(cx: &mut TestAppContext) {
    use mezzotint_app::downloads::title_shown_as;
    use mezzotint_app::out_of_sight::HIDDEN_GALLERY;
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let untitled = f.site.url("/g/plain-2-800-0");
    paste(
        &view,
        cx,
        &format!("{}\n{untitled}", f.site.url("/g/named-2-800-0?title=Beach%20day")),
    );
    click(cx, "download-add");
    idle(&view, cx);
    let engine = dl(&view, cx);
    let rows = engine.snapshot();
    let titled = rows.iter().position(|r| r.url.contains("named")).unwrap();
    let plain = rows.iter().position(|r| r.url == untitled).unwrap();
    let name = engine.job(&rows[titled].id).unwrap().name.unwrap();
    let v = screen(&view, cx);
    let shown = |cx: &mut VisualTestContext, i: usize| {
        v.read_with(cx, |v, _| {
            title_shown_as(&v.rows[i], v.titles.get(&v.rows[i].id), false)
        })
    };
    assert_eq!(shown(cx, titled), "Beach day");
    // no title on its page: the name the gallery was given from its address, as the library shows it
    let given = mezzotint_core::gallery::title_from_url(&untitled).unwrap();
    assert_eq!(shown(cx, plain), given, "not the folder's slug");
    assert_ne!(shown(cx, plain), engine.job(&rows[plain].id).unwrap().name.unwrap());
    // Open goes to the gallery it landed in
    click(cx, ("job-open", titled));
    frame(cx);
    assert_eq!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::Gallery(name.clone())
    );
    // out of sight: the title gives way, and there's no Open
    v.read_with(cx, |v, _| {
        assert_eq!(
            title_shown_as(&v.rows[titled], v.titles.get(&v.rows[titled].id), true),
            HIDDEN_GALLERY
        );
    });
    view.update(cx, |app, cx| {
        app.apply_edit(mezzotint_core::edits::Edit::Hide(vec![(name.clone(), true)]), cx);
        app.go(Screen::Downloads, cx);
    });
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    // the edit runs on the executor
    frame(cx);
    assert!(!lib.in_sight(&name).unwrap(), "hidden");
    v.update(cx, DownloadsView::sight_changed);
    frame(cx);
    cx.update(|window, _| assert!(window.try_find(("job-open", titled)).is_none()));
    let painted = v.read_with(cx, |v, _| {
        mezzotint_app::out_of_sight::Sight::hides(
            v.sight.as_ref(),
            &mezzotint_app::out_of_sight::job_key(&v.rows[titled].id, &v.rows[titled].title),
        )
    });
    assert!(painted, "the row reads Hidden gallery");
}

/// Recent's pills list all, active, failed or done rows; Clear finished takes the done and failed ones off the list
/// through the engine's Remove, and leaves the gallery on disk and a stopped download in the list.
#[gpui_kit::test]
fn recent_filters_and_clear_finished(cx: &mut TestAppContext) {
    use mezzotint_app::downloads::{JobFilter, finished};
    for (f, keeps) in [
        (JobFilter::All, [true, true, true, true, true]),
        (JobFilter::Active, [true, true, false, false, true]),
        (JobFilter::Failed, [false, false, false, true, false]),
        (JobFilter::Done, [false, false, true, false, false]),
    ] {
        assert_eq!(STATES.map(|s| f.keeps(s)), keeps, "{f:?}");
    }
    assert_eq!(STATES.map(finished), [false, false, true, true, false]);

    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    paste(
        &view,
        cx,
        &format!("{}\n{}", f.site.url("/g/keep-2-800-0"), f.site.url("/nothing-here")),
    );
    click(cx, "download-add");
    idle(&view, cx);
    let engine = dl(&view, cx);
    let statuses: Vec<JobStatus> = engine.snapshot().iter().map(|r| r.status).collect();
    assert!(
        statuses.contains(&JobStatus::Done) && statuses.contains(&JobStatus::Failed),
        "{statuses:?}"
    );
    let done = engine
        .snapshot()
        .into_iter()
        .find(|r| r.status == JobStatus::Done)
        .unwrap();
    let name = engine.job(&done.id).unwrap().name.unwrap();
    let v = screen(&view, cx);
    let shown = |cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.shown_rows().len());
    assert_eq!(shown(cx), 2);
    click(cx, "jobs-filter-failed");
    assert_eq!(v.read_with(cx, |v, _| v.filter), JobFilter::Failed);
    assert_eq!(shown(cx), 1);
    click(cx, "jobs-filter-active");
    frame(cx);
    assert_eq!(shown(cx), 0);
    assert!(
        cx.update(|window, _| window.try_find("jobs-none").is_some()),
        "says nothing matches"
    );
    click(cx, "jobs-filter-all");
    frame(cx);
    click(cx, "jobs-clear-finished");
    idle(&view, cx);
    assert!(engine.snapshot().is_empty(), "both finished rows went");
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    assert_eq!(lib.pictures(&name).unwrap().len(), 2, "the gallery stays");
}

/// The box's own Find its galleries shows only while its first address can be read as a list: never for an empty
/// box or plain text, and for a favourites page Download itself says Find its galleries. Asking makes no request.
#[gpui_kit::test]
fn box_find_only_for_a_list(cx: &mut TestAppContext) {
    use mezzotint_app::downloads::shows_find;
    let fav = "https://example.org/showfavorites.php?userid=1&folderid=2";
    let page = "https://example.org/page";
    assert!(!shows_find(None, None));
    assert!(!shows_find(Some(page), None), "not answered yet");
    assert!(!shows_find(Some(page), Some(&(page.into(), false))));
    assert!(
        !shows_find(Some(page), Some(&("https://example.org/other".into(), true))),
        "an old answer"
    );
    assert!(shows_find(Some(page), Some(&(page.into(), true))));
    assert!(!shows_find(Some(fav), Some(&(fav.into(), true))), "Download says it");

    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let find = |cx: &mut VisualTestContext| cx.update(|window, _| window.try_find("box-find").is_some());
    assert!(!find(cx), "an empty box");
    paste(&view, cx, "just some words");
    frame(cx);
    assert!(!find(cx), "no address");
    let list = f.site.url("/list/1");
    paste(&view, cx, &list);
    frame(cx);
    assert!(find(cx), "a page the listing can read");
    let label = screen(&view, cx).read_with(cx, DownloadsView::add_label);
    assert_eq!(label, "Download");
    // with the generic listing off, a page nothing lists hides it again
    dl(&view, cx).set_site_on("listing", false).unwrap();
    paste(&view, cx, &f.site.url("/g/x-2-800-0"));
    frame(cx);
    assert!(!find(cx));
    paste(&view, cx, fav);
    frame(cx);
    assert!(!find(cx));
    assert_eq!(
        screen(&view, cx).read_with(cx, DownloadsView::add_label),
        "Find its galleries"
    );
    assert!(f.site.hits().is_empty(), "nothing asked of the site");
}

/// The box's rarer choices wait behind Options; Show me for them opens it.
#[gpui_kit::test]
fn box_options_disclosure(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (_view, cx) = open(cx, &f);
    let has = |cx: &mut VisualTestContext, id: &'static str| cx.update(|window, _| window.try_find(id).is_some());
    assert!(!has(cx, "box-ignore-archive") && !has(cx, "box-open-list"));
    click(cx, "box-options");
    frame(cx);
    assert!(has(cx, "box-ignore-archive") && has(cx, "box-open-list"));
    click(cx, "box-options");
    frame(cx);
    assert!(!has(cx, "box-ignore-archive"));
}

/// Watch on a row is a bell, its tooltip the registry's, so it isn't the sidebar's eye.
#[test]
fn watch_is_a_registry_action_with_a_bell() {
    let def = mezzotint_app::actions::find("downloads.watch").unwrap();
    assert_eq!(def.label, "Watch");
    assert_eq!(def.icon, Some(gpui_kit::assets::IconName::Bell));
    assert!(mezzotint_app::actions::find("downloads.clear_finished").is_some());
}

fn not_found(f: &Fixture, prefix: &str) {
    f.site.fault(
        prefix,
        mezzotint_fake_site::Fault::Status {
            code: 404,
            retry_after: None,
        },
        None,
    );
}

/// A download with pictures the site no longer has says so on its row, in words; one whose gallery page is gone
/// says the gallery is gone from the site (ADR 0040).
#[gpui_kit::test]
fn failed_row_says_why(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    not_found(&f, "/p/why-0-");
    not_found(&f, "/p/why-2-");
    not_found(&f, "/g/gone-");
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/why-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert_eq!(
        lines(&view, cx),
        ["Done with problems · 1 saved, 2 not found on the site"]
    );
    paste(&view, cx, &f.site.url("/g/gone-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert_eq!(lines(&view, cx)[0], "Gone from the site");
}

/// Details lists each picture that didn't arrive (why, then its address without query values), opens with the
/// keyboard and closes from its button or a second press; a row out of sight offers none.
#[gpui_kit::test]
fn details_lists_failed_items(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    not_found(&f, "/p/det-1-");
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/det-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    let v = screen(&view, cx);
    let id = v.read_with(cx, |v, _| v.rows[0].id.clone());
    let button = gpui_kit::SharedString::from(format!("download-details-{id}"));
    click(cx, button.clone());
    frame(cx);
    v.read_with(cx, |v, _| {
        let d = v.details.as_ref().expect("open");
        let list = d.pictures.as_ref().expect("read");
        assert_eq!((d.id.as_str(), list.len(), d.total), (id.as_str(), 1, 1));
        assert_eq!(list[0].why(), "Not found on the site (HTTP 404)");
        assert!(list[0].address.contains("/p/det-1-800-0"), "{:?}", list[0]);
    });
    cx.update(|window, cx| {
        assert!(window.try_find("download-details").is_some(), "drawn");
        assert!(
            v.read(cx).details_focus.is_focused(window),
            "the keyboard is in the list"
        );
    });
    assert!(cx.debug_bounds("download-detail-0").is_some(), "its row drawn");
    // its heading follows the row's name as it shows now, not the one at the click (review 2026-12-02)
    v.update(cx, |v, _| {
        v.titles.insert(
            id.clone(),
            mezzotint_app::downloads::RowTitle {
                title: "Harbour at dusk".into(),
                gallery: None,
            },
        );
    });
    frame(cx);
    let heading = cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .any(|t| t.text() == "Didn't arrive: Harbour at dusk")
    });
    assert!(heading, "the heading names the row as it shows");
    click(cx, "download-details-close");
    frame(cx);
    assert!(v.read_with(cx, |v, _| v.details.is_none()), "closed by its button");
    click(cx, button.clone());
    click(cx, button.clone());
    frame(cx);
    assert!(v.read_with(cx, |v, _| v.details.is_none()), "a second press closes it");
    // out of sight: no Details (the addresses could name the gallery), and an open one isn't drawn
    let row = v.read_with(cx, |v, _| v.rows[0].clone());
    assert!(has_details(&row, false));
    assert!(!has_details(&row, true));
    click(cx, button.clone());
    let name = dl(&view, cx).job(&id).unwrap().name.unwrap();
    view.update(cx, |app, cx| {
        app.apply_edit(mezzotint_core::edits::Edit::Hide(vec![(name, true)]), cx);
    });
    frame(cx);
    v.update(cx, DownloadsView::sight_changed);
    frame(cx);
    cx.update(|window, _| {
        assert!(
            window.try_find(button.clone()).is_none(),
            "no Details on a hidden gallery's row"
        );
        assert!(window.try_find("download-details").is_none(), "nor its list");
    });
}

/// Esc closes Details, and goes no further (the screen stays).
#[gpui_kit::test]
fn details_closes_with_esc(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    not_found(&f, "/p/esc-0-");
    let (view, cx) = open(cx, &f);
    paste(&view, cx, &f.site.url("/g/esc-2-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    let v = screen(&view, cx);
    let id = v.read_with(cx, |v, _| v.rows[0].id.clone());
    click(cx, gpui_kit::SharedString::from(format!("download-details-{id}")));
    frame(cx);
    assert!(v.read_with(cx, |v, _| v.details.is_some()));
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(v.read_with(cx, |v, _| v.details.is_none()), "Esc closed it");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Downloads);
}

/// A download that hasn't found its pictures yet says it is reading the gallery, not "0 of 0".
#[test]
fn running_before_the_count_is_known() {
    let mut s = job("r", JobStatus::Running);
    s.counts = Counts::default();
    assert_eq!(status_line(&s), "Downloading · reading the gallery…");
    s.counts.total = 4;
    s.counts.saved = 1;
    assert_eq!(status_line(&s), "Downloading · 1 of 4 saved");
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
}

fn shown(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

/// Whether the control `id` is drawn now.
fn drawn(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

/// One made-up row of each kind Needs attention groups, and one running that it leaves out.
fn problem_rows() -> Vec<JobSummary> {
    use mezzotint_core::download::job::{Ask, FailReason};
    let failed = |id: &str, reason: Option<FailReason>| JobSummary {
        reason,
        ..job(id, JobStatus::Failed)
    };
    let checked = |id: &str, sign_in: bool| JobSummary {
        bot_check: Some(format!("https://a.example/b/{id}")),
        sign_in,
        ..failed(id, Some(FailReason::Blocked))
    };
    vec![
        checked("c1", false),
        checked("c2", false),
        checked("s1", true),
        failed("slow", Some(FailReason::SlowDown)),
        failed("other", Some(FailReason::Timeout)),
        JobSummary {
            counts: Counts::default(),
            ..failed("empty", None)
        },
        JobSummary {
            counts: Counts {
                failed: 2,
                total: 4,
                ..Counts::default()
            },
            ..failed("gone", Some(FailReason::Missing))
        },
        JobSummary {
            counts: Counts {
                saved: 1,
                failed: 3,
                total: 4,
                ..Counts::default()
            },
            ..job("part", JobStatus::Done)
        },
        failed("full", Some(FailReason::DiskFull)),
        JobSummary {
            confirm: Some(Ask {
                pictures: 30,
                bytes: None,
            }),
            ..job("big", JobStatus::Stopped)
        },
        job("going", JobStatus::Running),
    ]
}

/// The screen showing `rows` (the engine left idle, so nothing replaces them), Needs attention counted at once.
fn seed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, rows: Vec<JobSummary>) {
    screen(view, cx).update(cx, |v, cx| {
        v.rows = rows;
        v.recount(true, cx);
    });
    frame(cx);
}

/// Needs attention groups what needs the owner by cause, counts only (no site, no title), each line with what to
/// do; the sidebar's badge counts the downloads in it. Nothing while all is fine, and no badge under the cover.
#[gpui_kit::test]
fn needs_attention_groups_by_cause(cx: &mut TestAppContext) {
    use mezzotint_app::downloads::Problems;
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    assert!(!shown(cx, "needs-attention"), "nothing wrong, no strip");
    assert!(!shown(cx, "downloads-problems-badge"));
    seed(&view, cx, problem_rows());
    let p = screen(&view, cx).read_with(cx, |v, _| v.problems.clone());
    assert_eq!(
        p,
        Problems {
            sign_in: 1,
            sign_in_expired: 0,
            checks: 1,
            check_downloads: 2,
            slow_down: 1,
            site_changed: 1,
            gone: 1,
            failed_downloads: 1,
            failed_pictures: 5,
            disk_full: 1,
            folder_missing: 0,
            asks: 1,
            count: 10,
        }
    );
    let texts = painted(cx);
    for line in [
        "1 download needs a sign-in",
        "1 site showed a bot check",
        "1 download was asked to slow down",
        "1 download found no pictures: the site may have changed",
        "1 gallery is gone from the site",
        "1 download and 5 pictures failed",
        "The disk is full: 1 download waits until there is room",
        "1 download waits for your yes",
    ] {
        assert!(texts.iter().any(|t| t == line), "{line}: {texts:?}");
    }
    assert!(!texts.iter().any(|t| t.contains("a.example")), "no site named");
    // several kinds: one heading carries the warning, not a triangle per line
    assert!(texts.iter().any(|t| t == "Needs attention"), "{texts:?}");
    for id in [
        "attention-show-sign-in",
        "attention-show-checks",
        "attention-show-slow-down",
        "attention-show-site-changed",
        "attention-show-gone",
        "attention-retry-all",
        "attention-show-asks",
    ] {
        assert!(shown(cx, id), "{id}");
    }
    assert!(shown(cx, "downloads-problems-badge"));
    assert_eq!(view.read_with(cx, MezzotintApp::downloads_problems), 10);
    assert!(
        view.read_with(cx, MezzotintApp::downloads_label)
            .ends_with("10 need attention")
    );

    view.update(cx, MezzotintApp::cover);
    frame(cx);
    assert_eq!(
        view.read_with(cx, MezzotintApp::downloads_problems),
        0,
        "nothing under the cover"
    );
    assert!(!shown(cx, "downloads-problems-badge"));
}

/// One kind of problem alone: its line carries the warning icon itself, no **Needs attention** heading over it.
#[gpui_kit::test]
fn needs_attention_one_line_has_no_heading(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    seed(&view, cx, problem_rows().into_iter().take(1).collect());
    assert!(shown(cx, "needs-attention"));
    assert!(
        !painted(cx).iter().any(|t| t == "Needs attention"),
        "no heading for one line"
    );
}

/// The badge and the strip are worked out at most once a second; an owner's own action counts at once.
#[gpui_kit::test]
fn needs_attention_once_a_second(cx: &mut TestAppContext) {
    use mezzotint_app::downloads::PROBLEMS_EVERY;
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    seed(&view, cx, problem_rows());
    let v = screen(&view, cx);
    v.update(cx, |v, cx| {
        v.rows.clear();
        v.recount(false, cx);
    });
    assert_eq!(v.read_with(cx, |v, _| v.problems.count), 10, "not yet");
    cx.executor().advance_clock(PROBLEMS_EVERY);
    v.update(cx, |v, cx| v.recount(false, cx));
    assert_eq!(v.read_with(cx, |v, _| v.problems.count), 0);
    assert!(!shown(cx, "needs-attention"));
}

/// A job that turns Failed just after a count shows within the second with nothing else happening: the change
/// waits for the second to be up, it is never dropped. The first problem after a calm count shows at once.
#[gpui_kit::test]
fn needs_attention_change_inside_the_second_lands(cx: &mut TestAppContext) {
    use mezzotint_app::downloads::PROBLEMS_EVERY;
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let count = |cx: &mut VisualTestContext| screen(&view, cx).read_with(cx, |v, _| v.problems.count);
    paste(&view, cx, &f.site.url("/g/fine-2-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert!(!shown(cx, "needs-attention"), "all fine, counted");
    // the shown screen polls, so none of these reads is forced
    paste(&view, cx, &f.site.url("/g/broken-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert!(shown(cx, "needs-attention"), "the first problem shows at once");
    assert!(shown(cx, "downloads-problems-badge"));
    assert_eq!(count(cx), 1);
    paste(&view, cx, &f.site.url("/g/broken-2-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert_eq!(count(cx), 1, "within the second");
    cx.executor().advance_clock(PROBLEMS_EVERY);
    cx.run_until_parked();
    frame(cx);
    assert_eq!(count(cx), 2, "counted when the second is up");
}

/// Show narrows Recent to one cause's rows; Esc, or Show all, lists them all again.
#[gpui_kit::test]
fn show_narrows_to_one_cause(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    seed(&view, cx, problem_rows());
    let v = screen(&view, cx);
    let shown_ids = |cx: &mut VisualTestContext| {
        v.read_with(cx, |v, _| {
            v.shown_rows()
                .into_iter()
                .map(|i| v.rows[i].id.clone())
                .collect::<Vec<_>>()
        })
    };
    for (id, want) in [
        ("attention-show-site-changed", vec!["empty"]),
        ("attention-show-sign-in", vec!["s1"]),
        ("attention-show-checks", vec!["c1", "c2"]),
        ("attention-show-slow-down", vec!["slow"]),
        ("attention-show-gone", vec!["gone"]),
    ] {
        click(cx, id);
        assert_eq!(shown_ids(cx), want, "{id}");
        cx.simulate_keystrokes("escape");
        assert_eq!(shown_ids(cx).len(), 11, "Esc shows them all");
    }
    click(cx, "attention-show-asks");
    assert_eq!(shown_ids(cx), ["big"]);
    click(cx, "jobs-show-all");
    assert_eq!(shown_ids(cx).len(), 11);
    assert!(!shown(cx, "jobs-show-all"));
}

/// A failed row says its cause in plain words with the one button that cause offers; Set up sign-in… goes to
/// Settings › Sign-ins (until the help card takes its place).
#[gpui_kit::test]
fn row_names_the_cause_with_one_button(cx: &mut TestAppContext) {
    use mezzotint_app::downloads::{FailedButton, failure_words};
    use mezzotint_core::download::job::Failure;
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let rows = problem_rows();
    let row = |id: &str| rows.iter().find(|r| r.id == id).unwrap().clone();
    // one row at a time, so each is drawn whatever the window's height
    for (id, words, button) in [
        ("s1", "Needs a sign-in", Some("row-sign-in")),
        ("c1", "The site showed a bot check", Some("row-sign-in")),
        ("slow", "The site asked us to slow down", Some("row-retry")),
        (
            "empty",
            "Found no pictures: the site may have changed",
            Some("row-test-site"),
        ),
        ("gone", "Gone from the site", Some("row-remove")),
        ("other", "Failed: the download didn't finish", Some("row-retry")),
    ] {
        seed(&view, cx, vec![row(id)]);
        assert_eq!(status_line(&row(id)), words, "{id}");
        for stem in ["row-sign-in", "row-retry", "row-test-site", "row-remove", "job-retry"] {
            assert_eq!(drawn(cx, (stem, 0usize)), button == Some(stem), "{id}: {stem}");
        }
    }
    // the full disk keeps the Retry it always had
    seed(&view, cx, vec![row("full")]);
    assert!(drawn(cx, ("job-retry", 0usize)));
    assert_eq!(
        FailedButton::of(&row("full"), false),
        None,
        "the row's own Retry, not a cause button"
    );
    // robots.txt: nothing to press; asked to slow down and tried again tonight: nothing either
    let mut kept = row("other");
    kept.reason = Some(mezzotint_core::download::job::FailReason::Robots);
    assert_eq!(Failure::of(&kept), Some(Failure::KeptOut));
    assert_eq!(FailedButton::of(&kept, false), None);
    assert_eq!(
        failure_words(Failure::KeptOut),
        Some("The site's robots.txt asks programs to stay out")
    );
    let mut tonight = row("slow");
    tonight.retry_at = Some("2026-12-14T02:00:00.000Z".into());
    assert_eq!(FailedButton::of(&tonight, false), None);
    assert_eq!(
        status_line(&tonight),
        "The site asked us to slow down · Tries again tonight"
    );

    seed(&view, cx, vec![row("s1")]);
    click(cx, ("row-sign-in", 0usize));
    // the help card opens over Downloads (tests/sign_in_help.rs holds it)
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Downloads);
    assert!(view.read_with(cx, |a, _| a.sign_in_help.is_some()));
}

/// A failed row whose gallery is out of sight says its cause but offers no Test on Sites (it would show the
/// address), and names neither the gallery nor its address.
#[gpui_kit::test]
fn hidden_row_has_no_test_on_sites(cx: &mut TestAppContext) {
    use mezzotint_app::downloads::{FailedButton, status_shown};
    use mezzotint_app::out_of_sight::HIDDEN_GALLERY;
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let empty = problem_rows().into_iter().find(|r| r.id == "empty").unwrap();
    assert_eq!(FailedButton::of(&empty, true), None);
    assert_eq!(FailedButton::of(&empty, false), Some(FailedButton::TestSite));
    let words = "Found no pictures: the site may have changed";
    assert_eq!(status_shown(&empty, true, None), words);
    seed(&view, cx, vec![empty.clone()]);
    assert!(drawn(cx, ("row-test-site", 0usize)), "in sight: offered");
    // Safe mode: a row naming no gallery marked safe is out of sight
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frame(cx);
    assert!(!drawn(cx, ("row-test-site", 0usize)), "out of sight: not offered");
    let texts = painted(cx);
    assert!(texts.iter().any(|t| t == HIDDEN_GALLERY), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains(&empty.url)), "no address");
}

/// Test on Sites opens the Sites screen with the row's address in the Test box and asks nothing of the site.
#[gpui_kit::test]
fn test_on_sites_prefills_without_testing(cx: &mut TestAppContext) {
    use mezzotint_core::download::job::FailReason;
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url("/g/changed-2-800-0");
    let row = JobSummary {
        url: url.clone(),
        reason: Some(FailReason::Plugin),
        ..job("changed", JobStatus::Failed)
    };
    seed(&view, cx, vec![row]);
    let before = f.site.hits().len();
    click(cx, ("row-test-site", 0usize));
    frame(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Sites);
    let sites = screen(&view, cx).read_with(cx, |v, _| v.sites.clone());
    let (value, testing, line) = sites.read_with(cx, |s, cx| {
        (s.address.read(cx).value().to_string(), s.testing, s.test_line.clone())
    });
    assert_eq!(value, url, "the address is in the Test box");
    assert!(!testing && line.is_none(), "not tested");
    assert_eq!(f.site.hits().len(), before, "no request");
}

/// Retry all, from the strip, asks for the failed picture again and says so; the palette's too. With nothing to retry
/// the palette leaves it out and the strip is gone. The toolbar has none (review 2026-12-11 R1).
#[gpui_kit::test]
fn retry_all_from_strip_and_palette(cx: &mut TestAppContext) {
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let available = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            mezzotint_app::actions::available(window, cx)
                .iter()
                .any(|d| d.id == "downloads.retry_all")
        })
    };
    paste(&view, cx, &f.site.url("/g/fine-2-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert!(!shown(cx, "needs-attention"), "all fine");
    assert!(!available(cx), "nothing to retry");
    assert!(!screen(&view, cx).read_with(cx, |v, _| v.can_retry()));

    paste(&view, cx, &f.site.url("/g/broken-3-800-0"));
    click(cx, "download-add");
    idle(&view, cx);
    assert!(painted(cx).iter().any(|t| t == "1 picture failed"));
    assert!(available(cx));
    let hits = || f.site.hits_to("/p/broken-1-800-0.png").len();
    let before = hits();
    click(cx, "attention-retry-all");
    idle(&view, cx);
    assert!(hits() > before, "asked again");
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Retrying 1 download"));
    let before = hits();
    assert!(cx.update(|window, cx| mezzotint_app::actions::run("downloads.retry_all", window, cx)));
    idle(&view, cx);
    assert!(hits() > before, "the palette's too");
}

/// A wheel over the box with more addresses than it shows scrolls the box, never the screen around it; a box whose
/// lines all show leaves the wheel to the screen.
#[gpui_kit::test]
fn wheel_over_the_box_scrolls_only_the_box(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollEvent, point, px};
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    // a column taller than the window, so it can scroll at all
    seed(
        &view,
        cx,
        (0..30).map(|i| job(&format!("r{i}"), JobStatus::Done)).collect(),
    );
    let v = screen(&view, cx);
    // a box whose lines all show leaves the wheel to the screen
    paste(&view, cx, "https://example.org/g/1");
    frame(cx);
    let column = v.read_with(cx, |v, _| v.column_scroll.clone());
    let (before, over) = (column.offset(), cx.debug_bounds("downloads-box-text").unwrap().center());
    cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    frame(cx);
    assert_ne!(column.offset(), before, "a short box doesn't hold the wheel");
    column.set_offset(point(px(0.), px(0.)));
    let lines: Vec<String> = (0..40).map(|i| format!("https://example.org/g/{i}")).collect();
    paste(&view, cx, &lines.join("\n"));
    frame(cx);
    let column = v.read_with(cx, |v, _| v.column_scroll.clone());
    assert!(column.max_offset().y > px(0.), "the column scrolls");
    let input = v.read_with(cx, |v, _| v.input.clone());
    // the box has the keyboard, as after a paste
    cx.update(|window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
    frame(cx);
    let box_offset = |cx: &mut VisualTestContext| input.read_with(cx, |s, _| s.scroll_offset());
    let at = cx.debug_bounds("downloads-box-text").unwrap().center();
    let column_before = column.offset();
    let wheel = |cx: &mut VisualTestContext, delta: ScrollDelta| {
        let before = box_offset(cx);
        cx.simulate_event(ScrollEvent {
            position: at,
            delta,
            ..Default::default()
        });
        frame(cx);
        assert_eq!(column.offset(), column_before, "the screen didn't scroll ({delta:?})");
        box_offset(cx) != before
    };
    // up at the box's top, then down past its end, by a mouse wheel's lines and a trackpad's pixels
    assert!(!wheel(cx, ScrollDelta::Lines(point(0., 3.))));
    assert!(
        wheel(cx, ScrollDelta::Pixels(point(px(0.), px(-60.)))),
        "the box scrolled"
    );
    for _ in 0..20 {
        wheel(cx, ScrollDelta::Lines(point(0., -3.)));
    }
    assert!(!wheel(cx, ScrollDelta::Lines(point(0., -3.))), "at its end");
    // beside the box the screen scrolls as ever (the wheel reaches it here at all)
    let below = cx.debug_bounds("downloads-box-text").unwrap().bottom_left() + point(px(4.), px(20.));
    cx.simulate_event(ScrollEvent {
        position: below,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    frame(cx);
    assert_ne!(column.offset(), column_before, "the screen scrolls under the box");
}

/// A job row's right-click menu opens and copies its address; a left click opens nothing; under the cover nothing
/// is drawn to right-click and nothing opens or copies, and an address that isn't http or https is refused.
#[gpui_kit::test]
fn job_address_open_and_copy(cx: &mut TestAppContext) {
    use mezzotint_app::actions::{CopyAddress, OpenAddress};
    let f = fixture(&json!({}));
    let (view, cx) = open(cx, &f);
    let url = f.site.url("/g/a-3-800-0");
    paste(&view, cx, &url);
    click(cx, "download-add");
    idle(&view, cx);
    click(cx, ("job", 0usize));
    assert_eq!(cx.opened_url(), None, "a left click opens nothing");
    assert_eq!(
        common::menu_rows(cx, ("job", 0usize)),
        ["Open in browser", "Copy address"]
    );
    assert_eq!(
        common::open_and_copy(cx, ("job", 0usize)),
        (Some(url.clone()), Some(url.clone()))
    );
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some(mezzotint_app::addresses::COPIED));

    // not http or https: refused, by the menu's builder and by the handler alike
    let before = cx.opened_url();
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("kept".into()));
    for bad in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,hi",
        "ftp://example.org/a",
    ] {
        let (opened, copied) = view.update(cx, |a, cx| {
            let o = a.open_address(&OpenAddress { url: bad.into() }, cx);
            let c = a.copy_address(&CopyAddress { url: bad.into() }, cx);
            (o, c)
        });
        assert!(!opened && !copied, "{bad}");
    }
    assert_eq!(cx.opened_url(), before);
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("kept"));

    // under the cover: no row to right-click, and a dispatched action does nothing
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(view.read_with(cx, |a, _| a.hidden));
    assert!(cx.update(|window, _| window.try_find(("job", 0usize)).is_none()));
    let other = f.site.url("/g/b-2-800-0");
    cx.update(|window, cx| {
        window.dispatch_action(Box::new(OpenAddress { url: other.clone() }), cx);
        window.dispatch_action(Box::new(CopyAddress { url: other.clone() }), cx);
    });
    frame(cx);
    let (opened, copied) = view.update(cx, |a, cx| {
        let o = a.open_address(&OpenAddress { url: other.clone() }, cx);
        let c = a.copy_address(&CopyAddress { url: other.clone() }, cx);
        (o, c)
    });
    assert!(!opened && !copied, "nothing under the cover");
    assert_eq!(cx.opened_url(), before);
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("kept"));
}

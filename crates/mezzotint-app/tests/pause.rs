//! Pause everything in the window (ADR 0022): the sidebar's switch and the palette's action, saved in prefs.json and
//! given to the engine, which starts paused after a restart; the Downloads banner with Resume, the cards' and the
//! Watching rows' lines, and a Find read refused with the reason.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::downloads::{DownloadsView, PAUSED_ALL, PAUSED_BANNER, card_line};
use mezzotint_core::download::queue::{Downloads, PAUSED};
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// The fake site on a tokio runtime the test owns, and an empty library with tiny gaps.
struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn fixture() -> Fixture {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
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
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
    });
    cx.run_until_parked();
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| texts(window).iter().map(|t| t.text().to_string()).collect())
}

fn dl(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<Downloads> {
    view.read_with(cx, |app, _| app.downloads.clone()).unwrap()
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<DownloadsView> {
    view.read_with(cx, |app, _| app.downloads_view.clone()).unwrap()
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frame(cx);
}

fn shown(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, _| window.try_find(id).is_some())
}

fn paused(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> (bool, bool) {
    let engine = dl(view, cx).paused_all();
    (view.read_with(cx, |app, _| app.prefs.downloads.pause_all), engine)
}

/// `downloads.pauseAll` as saved in the plain library's prefs.json.
fn saved(data: &Path) -> Option<bool> {
    let raw = std::fs::read(data.join("mezzotint/prefs.json")).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    v.pointer("/downloads/pauseAll").and_then(Value::as_bool)
}

fn until(what: &str, cx: &mut VisualTestContext, f: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f(cx) {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// On from the sidebar's switch, saved; after a restart (the library opened again) the engine starts paused and a
/// download left waiting makes no request until Resume.
#[gpui_kit::test]
fn pause_saved(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    assert_eq!(paused(&view, cx), (false, false));
    assert!(cx.update(|window, cx| actions::run("app.pause_everything", window, cx)));
    frame(cx);
    assert_eq!(paused(&view, cx), (true, true));
    until("prefs.json saved", cx, |_| saved(&f.data) == Some(true));
    assert!(dl(&view, cx).add(&[f.site.url("/g/later-2-800-0")])[0].is_ok());

    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frame(cx);
    until("the engine again", cx, |cx| {
        view.read_with(cx, |app, _| app.downloads.is_some())
    });
    assert_eq!(paused(&view, cx), (true, true), "started paused");
    std::thread::sleep(Duration::from_millis(300));
    assert!(f.site.hits().is_empty(), "{:?}", f.site.hits());

    assert!(cx.update(|window, cx| actions::run("app.pause_everything", window, cx)));
    frame(cx);
    assert_eq!(paused(&view, cx), (false, false));
    until("prefs.json saved", cx, |_| saved(&f.data) == Some(false));
    assert!(dl(&view, cx).wait_idle(Duration::from_secs(10)));
    assert!(!f.site.hits().is_empty());
}

/// The switch and the action turn it on; Downloads says so in a banner, on the cards, on the Watching rows and when
/// a Find won't start; Resume in the banner turns it off and the download goes on.
#[gpui_kit::test]
fn pause_switch_flow(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    let engine = dl(&view, cx);
    assert!(engine.add(&[f.site.url("/g/first-2-800-0")])[0].is_ok());
    assert!(engine.wait_idle(Duration::from_secs(10)));
    engine.watch(&f.site.url("/g/first-2-800-0"), 24, false).unwrap();
    assert!(!shown(cx, "paused-banner"));

    assert!(cx.update(|window, cx| actions::run("app.pause_everything", window, cx)));
    frame(cx);
    assert_eq!(paused(&view, cx), (true, true));
    assert!(shown(cx, "paused-banner"));
    let hits = f.site.hits().len();
    assert!(engine.add(&[f.site.url("/g/held-2-800-0")])[0].is_ok());
    screen(&view, cx).update(cx, DownloadsView::refresh);
    frame(cx);
    let (held, rows) = screen(&view, cx).read_with(cx, |v, _| (v.held, v.rows.clone()));
    assert_eq!(held, Some(PAUSED_ALL));
    let lines: Vec<String> = rows.iter().map(|r| card_line(r, held)).collect();
    assert!(lines.contains(&PAUSED_ALL.to_string()), "{lines:?}");
    assert!(
        !lines.iter().all(|l| l == PAUSED_ALL),
        "a finished one says how it ended: {lines:?}"
    );
    let texts = painted(cx);
    assert!(texts.iter().any(|t| t == PAUSED_BANNER), "{texts:?}");
    assert!(texts.iter().any(|t| t == PAUSED_ALL), "the Watching row: {texts:?}");

    // Find its galleries says why it won't read
    let input = screen(&view, cx).read_with(cx, |v, _| v.input.clone());
    let page = f.site.url("/list/1");
    cx.update(|window, cx| input.update(cx, |s, cx| s.set_value(page.clone(), window, cx)));
    // the box's Find shows once the engine says the address can be read as a list
    frame(cx);
    click(cx, "box-find");
    until("the read refused", cx, |cx| {
        screen(&view, cx).read_with(cx, |v, _| v.problem.is_some())
    });
    assert_eq!(
        screen(&view, cx).read_with(cx, |v, _| v.problem.clone()).as_deref(),
        Some(PAUSED)
    );
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(f.site.hits().len(), hits, "nothing asked while paused");

    click(cx, "paused-resume");
    assert_eq!(paused(&view, cx), (false, false));
    assert!(!shown(cx, "paused-banner"));
    assert!(engine.wait_idle(Duration::from_secs(10)));
    assert!(f.site.hits().len() > hits);

    // the sidebar's switch, both ways
    click(cx, "pause-everything");
    assert_eq!(paused(&view, cx), (true, true));
    click(cx, "pause-everything");
    assert_eq!(paused(&view, cx), (false, false));
}

/// The sidebar shows Pause everything only while it matters: nothing downloading, no switch; a waiting download, the
/// switch; paused, "Everything paused" with Resume (the same id, so it turns the pause off) even with nothing left.
#[gpui_kit::test]
fn pause_shown_only_when_relevant(cx: &mut TestAppContext) {
    let f = fixture();
    let (view, cx) = open(cx, &f);
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    assert!(!shown(cx, "pause-everything"), "nothing to pause");
    assert!(!view.read_with(cx, MezzotintApp::pause_relevant));

    assert!(cx.update(|window, cx| actions::run("app.pause_everything", window, cx)));
    frame(cx);
    assert!(shown(cx, "downloads-paused"), "a paused state stays in sight");
    assert!(painted(cx).iter().any(|t| t == mezzotint_app::app::PAUSED_LABEL));
    click(cx, "pause-everything");
    assert_eq!(paused(&view, cx), (false, false), "Resume");
    assert!(!shown(cx, "pause-everything"));

    // a finished download is nothing to pause; a watched site is: the switch, labelled Pause everything
    let engine = dl(&view, cx);
    assert!(engine.add(&[f.site.url("/g/first-2-800-0")])[0].is_ok());
    assert!(engine.wait_idle(Duration::from_secs(10)));
    screen(&view, cx).update(cx, DownloadsView::refresh);
    frame(cx);
    assert!(!shown(cx, "pause-everything"), "only finished downloads");
    engine.watch(&f.site.url("/g/first-2-800-0"), 24, false).unwrap();
    let watching = screen(&view, cx).read_with(cx, |v, _| v.watching.clone());
    watching.update(cx, mezzotint_app::watching::WatchingView::refresh);
    until("the subscription listed", cx, |cx| {
        watching.read_with(cx, |w, _| !w.subs.is_empty())
    });
    frame(cx);
    assert!(shown(cx, "pause-everything"), "a site is watched");
    assert!(!shown(cx, "downloads-paused"));
    assert_eq!(actions::find("app.pause_everything").unwrap().label, "Pause everything");
}

/// With no library open (Key needed) Pause everything is refused: the palette doesn't offer it, and a call changes
/// nothing, so no toggle is lost when a library opens with its own saved value.
#[gpui_kit::test]
fn pause_needs_a_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("g", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frame(cx);
    assert!(view.read_with(cx, |app, _| matches!(app.screen, Screen::KeyNeeded { .. })));
    let ids: Vec<&str> = cx.update(|window, cx| actions::available(window, cx).iter().map(|d| d.id).collect());
    assert!(!ids.contains(&"app.pause_everything"), "{ids:?}");
    view.update(cx, |app, cx| app.set_pause_everything(true, cx));
    frame(cx);
    assert!(!view.read_with(cx, |app, _| app.prefs.downloads.pause_all));
    assert!(!data.join("mezzotint/prefs.json").exists(), "nothing written");
}

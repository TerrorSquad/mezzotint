//! Addresses arriving from outside (a `mezzotint://` link, a second launch) against a real engine on a temp library
//! and the local fake site: shown on the Downloads screen for a click to confirm, never requested or downloaded until
//! then, a list page not even read until "Find its galleries", unticked ones left out, and arrivals waiting behind
//! the cover and for a locked library.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::arrivals::ArrivalsView;
use mezzotint_app::send::{Arrival, MAX_ADDRESSES};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::key::Key;
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const FOLDER: &str = "/showfavorites.php?userid=5&folderid=1";

struct Fixture {
    site: mezzotint_fake_site::Site,
    data: PathBuf,
    d: tempfile::TempDir,
    _rt: tokio::runtime::Runtime,
}

fn fixture(key: Option<&str>) -> Fixture {
    RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), key, &[]);
    let s = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 });
    let k = key.map(|k| Key::parse(k).unwrap());
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), k.as_ref()).unwrap();
    Fixture { site, data, d, _rt: rt }
}

/// The app on the fixture's library, on the Galleries screen, its engine started (unless the library is locked).
fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frame(cx);
    (view, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn receive(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, addresses: &[String]) {
    let a = Arrival {
        addresses: addresses.to_vec(),
        ignored: 0,
        open: None,
    };
    view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    frame(cx);
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

fn dl(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<Downloads> {
    view.read_with(cx, |app, _| app.downloads.clone()).unwrap()
}

fn panel(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<ArrivalsView> {
    view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).arrivals.clone()
    })
}

/// The panel's rows as (address, ticked, list page).
fn rows(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<(String, bool, bool)> {
    panel(view, cx).read_with(cx, |p, _| {
        p.rows.iter().map(|r| (r.url.clone(), r.ticked, r.list_page)).collect()
    })
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

fn idle(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let dl = dl(view, cx);
    assert!(dl.wait_idle(Duration::from_secs(10)), "{:?}", dl.snapshot());
    frame(cx);
}

fn galleries(f: &Fixture, names: &[&str]) -> Vec<String> {
    names.iter().map(|n| f.site.url(&format!("/g/{n}-2-800-0"))).collect()
}

#[gpui_kit::test]
fn arrival_shows_for_confirm(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    let urls = galleries(&f, &["a", "b"]);
    receive(&view, cx, &urls);
    assert_eq!(screen(&view, cx), Screen::Downloads);
    assert_eq!(
        rows(&view, cx),
        [(urls[0].clone(), true, false), (urls[1].clone(), true, false)]
    );
    assert!(cx.debug_bounds("arrived-header").is_some(), "the panel is drawn");
    assert!(cx.debug_bounds("arrived-tick-1").is_some());
    assert!(dl(&view, cx).snapshot().is_empty(), "nothing queued");
}

/// One arrival with a picture file and addresses (a later launch naming both): the plain viewer opens on top, and
/// underneath the addresses wait in the arrivals panel on Downloads, nothing requested or queued.
#[gpui_kit::test]
fn file_and_addresses_together(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    let urls = galleries(&f, &["a"]);
    let a = Arrival {
        addresses: urls.clone(),
        ignored: 0,
        open: Some(PathBuf::from("/p/a.png")),
    };
    view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    frame(cx);
    let on_top = view.read_with(cx, |app, cx| {
        app.loose.as_ref().and_then(|l| l.read(cx).path().map(PathBuf::from))
    });
    assert_eq!(on_top, Some(PathBuf::from("/p/a.png")), "the plain viewer on top");
    assert_eq!(screen(&view, cx), Screen::Downloads, "Downloads underneath");
    assert_eq!(rows(&view, cx), [(urls[0].clone(), true, false)], "the panel filled");
    std::thread::sleep(Duration::from_millis(200));
    cx.run_until_parked();
    assert!(dl(&view, cx).snapshot().is_empty(), "nothing queued");
    assert!(f.site.hits().is_empty(), "nothing requested");
}

#[gpui_kit::test]
fn arrival_requests_nothing(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    receive(&view, cx, &galleries(&f, &["r1", "r2"]));
    // give anything that would have started a moment to reach the site
    std::thread::sleep(Duration::from_millis(200));
    cx.run_until_parked();
    assert!(f.site.hits().is_empty(), "no request before the click");
    click(cx, "arrived-download");
    idle(&view, cx);
    assert_eq!(dl(&view, cx).snapshot().len(), 2, "both jobs exist");
    assert!(!f.site.hits().is_empty());
    assert!(rows(&view, cx).is_empty(), "they left the panel");
    assert!(cx.debug_bounds("arrived-header").is_none(), "and the panel closed");
}

#[gpui_kit::test]
fn list_page_waits_for_click(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    let folder = f.site.url(FOLDER);
    receive(&view, cx, std::slice::from_ref(&folder));
    assert_eq!(rows(&view, cx), [(folder.clone(), false, true)]);
    assert!(cx.debug_bounds("arrived-tick-0").is_none(), "no tick for a list page");
    std::thread::sleep(Duration::from_millis(200));
    cx.run_until_parked();
    assert!(f.site.hits().is_empty(), "the folder isn't read until asked");
    let find_open = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |app, cx| {
            !app.downloads_view
                .as_ref()
                .unwrap()
                .read(cx)
                .find_screen
                .read(cx)
                .session
                .is_empty()
        })
    };
    assert!(!find_open(&view, cx));
    click(cx, ("arrived-find", 0usize));
    frame(cx);
    assert!(find_open(&view, cx), "the Find screen reads it");
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Find);
    assert!(rows(&view, cx).is_empty(), "the row went");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while f.site.hits().is_empty() {
        assert!(std::time::Instant::now() < deadline, "the read started");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn untick_then_download(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    let urls = galleries(&f, &["u1", "u2", "u3"]);
    receive(&view, cx, &urls);
    click(cx, ("arrived-tick", 1usize));
    assert_eq!(rows(&view, cx)[1], (urls[1].clone(), false, false));
    click(cx, "arrived-download");
    idle(&view, cx);
    let mut queued: Vec<String> = dl(&view, cx).snapshot().into_iter().map(|j| j.url).collect();
    queued.sort();
    assert_eq!(queued, [urls[0].clone(), urls[2].clone()]);
    assert_eq!(
        rows(&view, cx),
        [(urls[1].clone(), false, false)],
        "the unticked one stays"
    );
    assert!(
        f.site.hits().iter().all(|h| !h.path_and_query.contains("u2")),
        "never asked for"
    );
}

#[gpui_kit::test]
fn arrivals_wait_behind_cover(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    receive(&view, cx, &galleries(&f, &["c"]));
    assert!(view.read_with(cx, |app, _| app.hidden), "the cover stays up");
    assert_eq!(screen(&view, cx), Screen::Galleries, "and the screen under it");
    assert!(cx.debug_bounds("arrived-header").is_none());
    // a flood while covered waits as one arrival, held to the cap
    for i in 0..1500 {
        let a = Arrival {
            addresses: vec![format!("https://example.com/g/{i}")],
            ignored: 0,
            open: None,
        };
        view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    }
    let (waiting, ignored) = view.read_with(cx, |app, _| (app.inbox.addresses.len(), app.inbox.ignored));
    assert_eq!(
        (waiting, ignored),
        (MAX_ADDRESSES, 501),
        "the first one, then 999 more; the rest counted"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert_eq!(screen(&view, cx), Screen::Downloads);
    assert_eq!(rows(&view, cx).len(), MAX_ADDRESSES);
    frame(cx);
    assert!(cx.debug_bounds("arrived-header").is_some());
}

#[gpui_kit::test]
fn arrivals_wait_for_library(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    receive(&view, cx, &galleries(&f, &["k"]));
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }), "nothing shows");
    assert!(cx.debug_bounds("arrived-header").is_none());
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.try_again(window, cx);
    });
    frame(cx);
    frame(cx);
    assert_eq!(screen(&view, cx), Screen::Downloads);
    assert_eq!(rows(&view, cx).len(), 1);
    assert!(f.site.hits().is_empty());
}

#[gpui_kit::test]
fn empty_arrival_only_activates(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    receive(&view, cx, &[]);
    assert_eq!(screen(&view, cx), Screen::Galleries, "the screen unchanged");
    assert!(
        view.read_with(cx, |app, _| app.inbox.is_empty()),
        "nothing left waiting"
    );
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    assert!(rows(&view, cx).is_empty(), "no rows");
    assert!(cx.debug_bounds("arrived-header").is_none(), "no panel");
}

#[gpui_kit::test]
fn window_title_stays(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    receive(&view, cx, &[f.site.url("/g/SecretHoliday-2-800-0")]);
    assert_eq!(rows(&view, cx).len(), 1);
    // the test platform keeps no title of its own (it reads back ""), so the exact title is pinned where the window
    // gets it, and the live one must at least not hold the address
    cx.update(|window, _| assert!(!window.window_title().contains("Secret")));
    let opened = mezzotint_app::app::window_options().titlebar.and_then(|t| t.title);
    assert_eq!(opened.as_deref(), Some("Mezzotint"));
    assert_eq!(mezzotint_app::privacy::TITLE, "Mezzotint");
}

/// The same link sent again (a bookmarklet clicked twice) adds nothing: the panel stays as it is and the screen the
/// owner went to isn't taken over. A new address does take over.
#[gpui_kit::test]
fn repeat_arrival_stays_quiet(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    let urls = galleries(&f, &["q1"]);
    receive(&view, cx, &urls);
    assert_eq!(screen(&view, cx), Screen::Downloads);
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    receive(&view, cx, &urls);
    assert_eq!(screen(&view, cx), Screen::Galleries, "nothing new: no take-over");
    assert_eq!(rows(&view, cx).len(), 1);
    // only ignored text: counted in the panel, quietly
    view.update_in(cx, |app, window, cx| {
        let a = Arrival {
            addresses: Vec::new(),
            ignored: 2,
            open: None,
        };
        app.receive(a, window, cx);
    });
    frame(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert_eq!(panel(&view, cx).read_with(cx, |p, _| p.ignored), 2);
    receive(&view, cx, &galleries(&f, &["q2"]));
    assert_eq!(screen(&view, cx), Screen::Downloads, "a new address takes over");
    assert_eq!(rows(&view, cx).len(), 2);
}

/// Downloading didn't start (a job file this key can't open): the arrivals don't wait silently. Downloads shows
/// why they can't be acted on, once per new address, and nothing is requested.
#[gpui_kit::test]
fn arrivals_explained_without_engine(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let other = Key::parse("/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=").unwrap();
    std::fs::create_dir_all(f.data.join("mezzotint/jobs")).unwrap();
    write_stored(&f.data.join("mezzotint/jobs/j1.json"), b"{}", Some(&other)).unwrap();
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
        ("MEZZOTINT_KEY", K1),
    ];
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frame(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert!(
        view.read_with(cx, |app, _| app.downloads.is_none()),
        "the engine didn't start"
    );
    let urls = galleries(&f, &["s"]);
    receive(&view, cx, &urls);
    assert_eq!(screen(&view, cx), Screen::Downloads, "shown, not waiting silently");
    assert_eq!(
        view.read_with(cx, |app, _| app.inbox.addresses.clone()),
        urls,
        "kept for later"
    );
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frame(cx);
    receive(&view, cx, &urls);
    assert_eq!(screen(&view, cx), Screen::Galleries, "already explained");
    assert!(f.site.hits().is_empty());
    assert_eq!(
        mezzotint_app::app::stranded_note(1).as_deref(),
        Some("1 address arrived; it can be downloaded once downloading starts.")
    );
    assert_eq!(mezzotint_app::app::stranded_note(0), None);
}

/// `AppAssets`, noting each path the window loads that was there.
struct Recording(Arc<std::sync::Mutex<Vec<String>>>);

impl gpui_kit::AssetSource for Recording {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let svg = mezzotint_app::assets::AppAssets.load(path)?;
        if svg.is_some() {
            self.0.lock().unwrap().push(path.to_string());
        }
        Ok(svg)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<gpui_kit::SharedString>> {
        mezzotint_app::assets::AppAssets.list(path)
    }
}

/// With the app's assets, a ticked arrival row paints its tick (an SVG the window must hold, or the box is empty).
#[test]
fn arrivals_ticks_render() {
    use gpui_kit::{AppContext as _, HeadlessAppContext, WindowOptions};
    if !common::real_platform_here("arrivals_ticks_render") {
        return;
    }
    let f = fixture(None);
    let loads = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut cx = HeadlessAppContext::with_asset_source(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(Recording(loads.clone())),
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        mezzotint_app::app::bind_keys(cx);
    });
    let vars = [
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let env = env(f.d.path(), &vars);
    let (window, app) = crate::common::open_headless(&mut cx, WindowOptions::default(), |w, cx| {
        cx.new(|cx| {
            let mut app = MezzotintApp::new(env, cx);
            app.attach(w, cx);
            app
        })
    });
    let frames = |cx: &mut HeadlessAppContext| {
        for _ in 0..4 {
            cx.run_until_parked();
            cx.update_window(window, |_, w, cx| w.render_frame(cx)).unwrap();
        }
        cx.run_until_parked();
    };
    frames(&mut cx);
    let ticks =
        |loads: &Arc<std::sync::Mutex<Vec<String>>>| loads.lock().unwrap().iter().any(|p| p == "icons/check.svg");
    assert!(!ticks(&loads), "no tick before anything arrived");
    let a = Arrival {
        addresses: galleries(&f, &["x1"]),
        ignored: 0,
        open: None,
    };
    cx.update_window(window, |_, w, cx| app.update(cx, |app, cx| app.receive(a, w, cx)))
        .unwrap();
    frames(&mut cx);
    assert!(ticks(&loads), "the ticked row painted its tick");
}

/// An arrival while the owner types in the addresses box (Downloads already showing) leaves the box focused, and so
/// does going to the screen already shown: only a real move takes the keyboard back.
#[gpui_kit::test]
fn arrival_keeps_typing_focus(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    let input = view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).input.clone()
    });
    cx.update(|window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
    frame(cx);
    let focused =
        |cx: &mut VisualTestContext| cx.update(|window, cx| input.read(cx).focus_handle(cx).is_focused(window));
    assert!(focused(cx));
    receive(&view, cx, &galleries(&f, &["k1"]));
    assert_eq!(screen(&view, cx), Screen::Downloads);
    assert!(focused(cx), "the take-over kept the addresses box focused");
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frame(cx);
    assert!(focused(cx), "go to the same screen kept it");
    view.update(cx, |app, cx| app.go(Screen::Settings, cx));
    frame(cx);
    assert!(!focused(cx), "a real move takes the keyboard back");
}

/// Two list pages arrived: nothing is read until **Find galleries in 2 folders**, which opens one Find panel on both;
/// a gallery that came with them stays in the panel for Download.
#[gpui_kit::test]
fn list_pages_find_together(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    let (a, b) = (f.site.url(FOLDER), f.site.url("/showfavorites.php?userid=6&folderid=1"));
    let gallery = f.site.url("/g/a-2-800-0");
    receive(&view, cx, &[a.clone(), gallery.clone(), b.clone()]);
    std::thread::sleep(Duration::from_millis(200));
    cx.run_until_parked();
    assert!(f.site.hits().is_empty(), "nothing read until asked");
    click(cx, "arrived-find-all");
    frame(cx);
    let find = view.read_with(cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).find_screen.clone()
    });
    let urls = find.read_with(cx, |f, _| {
        f.session.folders().into_iter().map(|f| f.url).collect::<Vec<_>>()
    });
    assert_eq!(urls, [a, b]);
    assert_eq!(
        rows(&view, cx),
        [(gallery, true, false)],
        "the gallery waits for Download"
    );
}

/// An arrived address's row: its right-click menu opens and copies that address and queues nothing.
#[gpui_kit::test]
fn arrived_address_open_and_copy(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f);
    let urls = galleries(&f, &["a", "b"]);
    receive(&view, cx, &urls);
    assert_eq!(
        common::open_and_copy(cx, ("arrived", 1usize)),
        (Some(urls[1].clone()), Some(urls[1].clone()))
    );
    assert!(dl(&view, cx).snapshot().is_empty(), "nothing queued");
    assert_eq!(rows(&view, cx).len(), 2, "both still wait for a click");
}

//! Running in the background (ADR 0022): closing the window keeps Mezzotint running in the tray (with a tray, the
//! setting on and a library open), what the window drew is let go, the engine and auto-lock go on, and the window
//! comes back from the tray, the socket or a later launch. Also `--background`, `desktop.json` and start at login.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{Env, MezzotintApp, PANEL_WAIT, Screen, follow_socket, show_window, start_windowless};
use mezzotint_app::background::{self, DesktopPrefs, autostart_entry, keep_running};
use serde_json::json;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
// the login item and its install are Linux's (the tests that use them are too)
#[cfg(target_os = "linux")]
use mezzotint_app::background::{login_item, set_start_at_login, starts_at_login};
#[cfg(target_os = "linux")]
use mezzotint_app::install;
use mezzotint_app::panic::Panic;
use mezzotint_app::prefs::AutoLock;
use mezzotint_app::screen_watch::ScreenEvent;
use mezzotint_app::tray::{Command, Tray, TrayState};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::job::JobStatus;
use mezzotint_core::key::Key;
use mezzotint_core::stored::write_stored;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const MIN: Duration = Duration::from_secs(60);

#[test]
fn keep_running_table() {
    for tray in [false, true] {
        for setting in [false, true] {
            for open in [false, true] {
                assert_eq!(
                    keep_running(tray, setting, open),
                    tray && setting && open,
                    "{tray} {setting} {open}"
                );
            }
        }
    }
}

fn plain_env(home: &Path) -> impl Fn(&str) -> Option<String> {
    let (h, c) = (
        home.to_str().unwrap().to_string(),
        home.join("config").to_str().unwrap().to_string(),
    );
    move |k: &str| match k {
        "HOME" => Some(h.clone()),
        "XDG_CONFIG_HOME" => Some(c.clone()),
        _ => None,
    }
}

#[test]
fn desktop_prefs_lenient() {
    let d = tempfile::tempdir().unwrap();
    let env = plain_env(d.path());
    // the system's config folder: XDG's on Linux, Application Support on a Mac
    let file = mezzotint_core::paths::config_dir(&env)
        .unwrap()
        .join("mezzotint/desktop.json");
    let defaults = DesktopPrefs {
        keep_running: true,
        plain_tray_icon: false,
    };
    assert_eq!(background::load(&env), defaults, "missing: keep running on by default");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for bad in ["", "not json", "[]", r#"{"keepRunning": "no", "plainTrayIcon": 3}"#] {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(background::load(&env), defaults, "{bad}");
    }
    // field by field: a good field is kept beside a bad one
    std::fs::write(&file, r#"{"keepRunning": false, "plainTrayIcon": "yes", "other": 1}"#).unwrap();
    assert_eq!(
        background::load(&env),
        DesktopPrefs {
            keep_running: false,
            plain_tray_icon: false
        }
    );
    let p = DesktopPrefs {
        keep_running: false,
        plain_tray_icon: true,
    };
    background::save(&env, p).unwrap();
    assert_eq!(background::load(&env), p);
    // plain, and only the two switches: nothing about a library
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(v, json!({ "keepRunning": false, "plainTrayIcon": true }));
    assert!(!file.with_extension("json.tmp").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn autostart_files() {
    let d = tempfile::tempdir().unwrap();
    let env = plain_env(d.path());
    let exe = Path::new("/opt/my apps/mezzotint");
    let path = d.path().join("config/autostart/mezzotint.desktop");
    assert_eq!(login_item(&env), Some(path.clone()));
    assert!(!starts_at_login(&env));
    set_start_at_login(&env, exe, true).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, autostart_entry(exe));
    assert!(
        text.lines()
            .any(|l| l == r#"Exec="/opt/my apps/mezzotint" --background"#),
        "{text}"
    );
    assert!(text.lines().any(|l| l == "X-Mezzotint-Installed=true"), "{text}");
    assert!(starts_at_login(&env));
    // idempotent: the same bytes again
    set_start_at_login(&env, exe, true).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    set_start_at_login(&env, exe, false).unwrap();
    assert!(!path.exists());
    assert!(!starts_at_login(&env));
    set_start_at_login(&env, exe, false).unwrap();
    // a file at that path without our mark is never touched
    let foreign = "[Desktop Entry]\nType=Application\nExec=mezzotint --other\n";
    std::fs::write(&path, foreign).unwrap();
    assert!(!starts_at_login(&env));
    assert!(set_start_at_login(&env, exe, true).is_err());
    set_start_at_login(&env, exe, false).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), foreign);
    // without XDG_CONFIG_HOME: ~/.config/autostart
    let h = d.path().to_str().unwrap().to_string();
    let home_only = move |k: &str| (k == "HOME").then(|| h.clone());
    assert_eq!(
        login_item(&home_only),
        Some(d.path().join(".config/autostart/mezzotint.desktop"))
    );
}

#[test]
fn launch_agent_shape() {
    let text = background::launch_agent(Path::new("/Users/me/A & B/mezzotint"));
    for want in [
        "<string>app.mezzotint.login</string>",
        "<string>/Users/me/A &amp; B/mezzotint</string>",
        "<string>--background</string>",
        "<key>RunAtLoad</key>",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    assert!(
        text.lines().any(|l| l.trim() == "<key>MezzotintInstalled</key>"),
        "{text}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn uninstall_removes_autostart() {
    let d = tempfile::tempdir().unwrap();
    let env = plain_env(d.path());
    let path = login_item(&env).unwrap();
    set_start_at_login(&env, Path::new("/usr/bin/mezzotint"), true).unwrap();
    let done = install::uninstall_desktop(&env).unwrap();
    assert!(!path.exists());
    assert!(done.written.contains(&path));
    // one that isn't ours stays, with a note
    std::fs::write(&path, "[Desktop Entry]\n").unwrap();
    let done = install::uninstall_desktop(&env).unwrap();
    assert!(path.exists());
    assert!(done.notes.iter().any(|n| n.contains("kept")), "{:?}", done.notes);
}

/// A library (keyed or plain) with one gallery, the fake site, tiny gaps.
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
    let data = common::library(d.path(), key, &[("alpha", 3)]);
    let settings = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "confirmMB": 0,
                           "imageConcurrency": 1 });
    let k = key.map(|k| Key::parse(k).unwrap());
    write_stored(
        &data.join("test-downloads.json"),
        settings.to_string().as_bytes(),
        k.as_ref(),
    )
    .unwrap();
    Fixture { site, data, d, _rt: rt }
}

fn vars(f: &Fixture, key: bool) -> Env {
    let mut v = vec![
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    if key {
        v.push(("MEZZOTINT_KEY", K1));
    }
    env(f.d.path(), &v)
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// A tray a panel shows (or not), whose states go nowhere.
fn give_tray(view: &Entity<MezzotintApp>, cx: &mut TestAppContext, shown: bool) {
    view.update(cx, |app, cx| {
        let (tray, rx) = Tray::to_channel(&app.tray_state(cx), shown);
        std::mem::forget(rx);
        app.set_tray(tray, cx);
    });
}

/// The window, open on `f`'s library with its engine running, and a tray.
fn open<'a>(
    cx: &'a mut TestAppContext,
    f: &Fixture,
    key: bool,
    tray: bool,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, vars(f, key));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some() && app.downloads.is_some()));
    give_tray(&view, cx, tray);
    (view, cx)
}

/// Closes the window as the window manager would.
fn close(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert!(!view.read_with(cx, |app, _| app.window_open()));
}

/// The window opened again around `view` (the tray's Open, a later launch). `show_window`'s task is what `main`
/// waits on before deciding there is no display: it must say the window opened.
fn reopen(view: &Entity<MezzotintApp>, cx: &mut TestAppContext) -> &'static mut VisualTestContext {
    let opening = cx.update(|cx| show_window(view, cx)).expect("a window is being opened");
    cx.run_until_parked();
    assert!(cx.foreground_executor().block_on(opening), "it says the window opened");
    window_of(view, cx)
}

fn window_of(view: &Entity<MezzotintApp>, cx: &mut TestAppContext) -> &'static mut VisualTestContext {
    cx.run_until_parked();
    let handle = view.read_with(cx, |app, _| app.window()).expect("the window is open");
    let vcx = VisualTestContext::from_window(handle, cx).into_mut();
    frames(vcx);
    vcx
}

fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn close_keeps_engine(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, true);
    let engine = view.read_with(vcx, |app, _| app.downloads.clone()).unwrap();
    engine.add(&[f.site.url("/g/bg-12-800-40")]);
    until("a picture saved", || engine.snapshot()[0].counts.saved >= 1);
    close(&view, vcx);
    // the same engine runs on, and the download finishes with no window
    let same = view.read_with(vcx, |app, _| app.downloads.clone()).unwrap();
    assert!(std::sync::Arc::ptr_eq(&same, &engine));
    assert!(engine.wait_idle(Duration::from_secs(30)), "{:?}", engine.snapshot());
    assert_eq!(engine.snapshot()[0].status, JobStatus::Done);
    drop(same);
    drop(engine);
    let vcx = reopen(&view, vcx);
    view.update(vcx, |app, cx| app.go(Screen::Downloads, cx));
    frames(vcx);
    let rows = view.read_with(vcx, |app, cx| {
        app.downloads_view
            .as_ref()
            .map(|v| v.read(cx).rows.iter().map(|r| r.status).collect::<Vec<_>>())
    });
    assert_eq!(rows, Some(vec![JobStatus::Done]), "the download shows on Downloads");
}

#[gpui_kit::test]
fn detach_lets_go(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, true);
    view.update(vcx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(vcx);
    vcx.update(|window, cx| window.click(("picture-tile", 1usize), cx));
    frames(vcx);
    let held = view.read_with(vcx, |app, cx| {
        let pictures = app.pictures.as_ref().unwrap();
        (
            app.galleries.as_ref().unwrap().downgrade(),
            pictures.downgrade(),
            pictures.read(cx).thumbs.downgrade(),
            app.viewer.as_ref().expect("the viewer is open").downgrade(),
            app.downloads_view.as_ref().unwrap().downgrade(),
        )
    });
    // the plain viewer over it (M48), and a second picture waiting for it
    let pictures = f.d.path().join("loose");
    std::fs::create_dir_all(&pictures).unwrap();
    image::RgbaImage::new(4, 4).save(pictures.join("a.png")).unwrap();
    view.update_in(vcx, |app, window, cx| {
        app.open_loose(pictures.join("a.png"), window, cx);
    });
    frames(vcx);
    let loose = view.read_with(vcx, |app, _| {
        app.loose.as_ref().expect("the plain viewer is open").downgrade()
    });
    view.update(vcx, |app, _| app.inbox.open = Some(pictures.join("b.png")));
    close(&view, vcx);
    view.read_with(vcx, |app, _| {
        assert!(
            app.loose.is_none() && app.inbox.open.is_none(),
            "the plain viewer and its waiting picture go"
        );
    });
    view.read_with(vcx, |app, _| {
        assert!(app.galleries.is_none() && app.pictures.is_none() && app.viewer.is_none());
        assert!(app.downloads_view.is_none() && app.settings.is_none() && app.palette.is_none());
        assert_eq!(app.retired_count(), 0, "no thumbnail kept for an atlas that's gone");
        assert!(
            app.library.is_some() && app.downloads.is_some(),
            "the library and the engine stay"
        );
        assert_eq!(app.screen, Screen::Galleries, "the viewer isn't rebuilt");
    });
    vcx.run_until_parked();
    assert!(held.0.upgrade().is_none(), "the galleries grid is let go");
    assert!(held.1.upgrade().is_none(), "the picture grid is let go");
    assert!(held.2.upgrade().is_none(), "its thumbnails are let go");
    assert!(held.3.upgrade().is_none(), "the viewer is let go");
    assert!(held.4.upgrade().is_none(), "the Downloads screen is let go");
    assert!(loose.upgrade().is_none(), "the plain viewer is let go");
    // reopened: Galleries, rebuilt
    let vcx = reopen(&view, vcx);
    assert!(view.read_with(vcx, |app, _| app.galleries.is_some()));
}

/// Closing the window lets Home and its covers go too (M46), the library staying open.
#[gpui_kit::test]
fn detach_lets_go_home(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, true);
    view.update(vcx, |app, cx| app.go(Screen::Home, cx));
    frames(vcx);
    let held = view.read_with(vcx, |app, cx| {
        let home = app.home.as_ref().expect("Home is up");
        (home.downgrade(), home.read(cx).thumbs.downgrade())
    });
    close(&view, vcx);
    view.read_with(vcx, |app, _| {
        assert!(app.home.is_none(), "Home's view goes with the window");
        assert_eq!(app.retired_count(), 0, "no cover kept for an atlas that's gone");
        assert!(app.library.is_some(), "the library stays");
    });
    vcx.run_until_parked();
    assert!(held.0.upgrade().is_none(), "Home is let go");
    assert!(held.1.upgrade().is_none(), "its covers are let go");
}

#[gpui_kit::test]
fn reopen_on_hand_off(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, true);
    let (tx, rx) = async_channel::unbounded::<Vec<String>>();
    let app = view.clone();
    vcx.update(|_, cx| follow_socket(rx, app, cx));
    close(&view, vcx);
    // a plain later launch: the window opens
    tx.try_send(Vec::new()).unwrap();
    let vcx = window_of(&view, vcx);
    assert!(view.read_with(vcx, |app, _| app.window_open()));
    close(&view, vcx);
    // addresses: the window opens on the arrivals panel, nothing started
    let url = f.site.url("/g/handed-2-800-0");
    tx.try_send(vec![url.clone()]).unwrap();
    let vcx = window_of(&view, vcx);
    frames(vcx);
    view.read_with(vcx, |app, cx| {
        assert_eq!(app.screen, Screen::Downloads);
        let panel = app.downloads_view.as_ref().unwrap().read(cx).arrivals.clone();
        let rows: Vec<String> = panel.read(cx).rows.iter().map(|r| r.url.clone()).collect();
        assert_eq!(rows, std::slice::from_ref(&url));
        assert!(app.downloads.as_ref().unwrap().snapshot().is_empty(), "nothing started");
    });
    assert!(f.site.hits().is_empty(), "nothing requested");
}

fn auto_lock_5(view: &Entity<MezzotintApp>, vcx: &mut VisualTestContext, on_sleep: bool) {
    view.update(vcx, |app, cx| {
        app.set_auto_lock(
            AutoLock {
                idle_min: Some(5),
                on_sleep,
                on_screen_lock: false,
            },
            cx,
        );
    });
    frames(vcx);
}

#[gpui_kit::test]
fn auto_lock_windowless(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, vcx) = open(cx, &f, true, true);
    auto_lock_5(&view, vcx, false);
    close(&view, vcx);
    assert!(view.read_with(vcx, |app, _| app.library.is_some()), "running on");
    vcx.executor().advance_clock(6 * MIN);
    vcx.run_until_parked();
    view.read_with(vcx, |app, _| {
        assert!(
            app.library.is_none() && app.downloads.is_none(),
            "locked, the engine let go"
        );
        assert!(matches!(app.screen, Screen::KeyNeeded { after_lock: true, .. }));
        assert!(!app.window_open(), "a lock raises nothing");
    });
    let retiring = view.read_with(vcx, |app, _| app.retiring());
    drop(retiring.settle());
    // reopened: Key needed, and the environment's key (still set) isn't used by Open
    let vcx = reopen(&view, vcx);
    view.read_with(vcx, |app, _| {
        assert!(app.library.is_none());
        assert!(matches!(app.screen, Screen::KeyNeeded { after_lock: true, .. }));
    });
    view.update_in(vcx, MezzotintApp::try_again);
    vcx.executor().advance_clock(MIN);
    vcx.run_until_parked();
    view.read_with(vcx, |app, _| {
        assert!(app.library.is_none(), "the environment's key isn't used after a lock");
        assert!(matches!(app.screen, Screen::KeyNeeded { after_lock: true, .. }));
    });
}

#[gpui_kit::test]
fn lock_at_sleep_windowless(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, vcx) = open(cx, &f, true, true);
    auto_lock_5(&view, vcx, true);
    close(&view, vcx);
    view.update(vcx, MezzotintApp::system_sleep);
    vcx.run_until_parked();
    view.read_with(vcx, |app, _| {
        assert!(app.library.is_none() && app.downloads.is_none(), "locked at sleep");
        assert!(!app.window_open(), "and nothing raised");
    });
}

/// Lock when the screen locks, with the window closed and Mezzotint in the tray: the desktop's event still reaches
/// the app (its channel is read with or without a window) and the library locks, raising nothing.
#[gpui_kit::test]
fn screen_lock_windowless(cx: &mut TestAppContext) {
    // no test listens on the desktop's real buses: the watch finds no bus and ends; the test sends the event itself
    #[cfg(target_os = "linux")]
    {
        let none = no_bus();
        *mezzotint_app::screen_watch::TEST_BUS.lock().unwrap() = Some(none);
    }
    let f = fixture(Some(K1));
    let (view, vcx) = open(cx, &f, true, true);
    view.update(vcx, |app, cx| {
        let a = AutoLock {
            on_screen_lock: true,
            ..app.prefs.auto_lock
        };
        app.set_auto_lock(a, cx);
    });
    frames(vcx);
    close(&view, vcx);
    let tx = view.read_with(vcx, |app, _| app.screen_events.clone());
    tx.send_blocking(ScreenEvent::Locked).unwrap();
    vcx.run_until_parked();
    view.read_with(vcx, |app, _| {
        assert!(
            app.library.is_none() && app.downloads.is_none(),
            "locked with the screen"
        );
        assert!(matches!(app.screen, Screen::KeyNeeded { after_lock: true, .. }));
        assert!(!app.window_open(), "and nothing raised");
    });
}

#[cfg(target_os = "linux")]
fn no_bus() -> String {
    format!(
        "unix:path={}",
        std::env::temp_dir().join("mezzotint-no-bus-here").display()
    )
}

/// The panic key in a window opened again after a close (a new window, not the first one's handle): every step
/// runs, and an encrypted library locks under the cover.
#[gpui_kit::test]
fn panic_after_reopen_locks(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, vcx) = open(cx, &f, true, true);
    close(&view, vcx);
    let vcx = reopen(&view, vcx);
    let minimised = mezzotint_app::app::MINIMISED.load(Ordering::SeqCst);
    vcx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    frames(vcx);
    view.read_with(vcx, |app, _| {
        assert!(app.hidden, "under the cover");
        assert!(app.library.is_none() && app.downloads.is_none(), "locked");
        assert!(matches!(app.screen, Screen::KeyNeeded { after_lock: true, .. }));
    });
    assert_eq!(
        mezzotint_app::app::MINIMISED.load(Ordering::SeqCst),
        minimised + 1,
        "the window open now minimised"
    );
}

/// The panic key with no window at all (Mezzotint in the tray; the key reaches it as an app action): the library
/// locks under the cover all the same.
#[gpui_kit::test]
fn panic_windowless_locks(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, vcx) = open(cx, &f, true, true);
    close(&view, vcx);
    vcx.cx.update(|cx| cx.dispatch_action(&Panic));
    vcx.run_until_parked();
    view.read_with(vcx, |app, _| {
        assert!(app.hidden && app.library.is_none(), "covered and locked");
        assert!(!app.window_open());
    });
}

/// Hide from screen sharing is set per `NSWindow`: a window opened again from the tray is a new one, and is given the
/// library's setting (on macOS; the call is checked here, the `NSWindow` by hand on a Mac).
#[gpui_kit::test]
fn reopen_hides_from_sharing(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, true);
    view.update(vcx, |app, cx| app.set_hide_sharing(true, cx));
    close(&view, vcx);
    mezzotint_app::sharing::APPLIED.lock().unwrap().clear();
    let _vcx = reopen(&view, vcx);
    let applied = mezzotint_app::sharing::APPLIED.lock().unwrap().clone();
    assert!(!applied.is_empty() && applied.iter().all(|h| *h), "{applied:?}");
}

/// A message from outside (a web page's link, a later launch, the CLI) doesn't restart the idle clock: a closed
/// window locks as soon as an open one would.
#[gpui_kit::test]
fn outside_message_doesnt_delay_the_lock(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, vcx) = open(cx, &f, true, true);
    auto_lock_5(&view, vcx, false);
    let (tx, rx) = async_channel::unbounded::<Vec<String>>();
    let app = view.clone();
    vcx.update(|_, cx| follow_socket(rx, app, cx));
    close(&view, vcx);
    vcx.executor().advance_clock(4 * MIN);
    vcx.run_until_parked();
    assert!(view.read_with(vcx, |app, _| app.library.is_some()));
    tx.try_send(Vec::new()).unwrap();
    vcx.run_until_parked();
    assert!(view.read_with(vcx, |app, _| app.window_open()), "the window opened");
    vcx.executor().advance_clock(MIN + MIN / 2);
    vcx.run_until_parked();
    assert!(
        view.read_with(vcx, |app, _| app.library.is_none()),
        "locked 5 minutes after the last input"
    );
}

/// Under quick-hide's cover a message opens nothing: the window stays closed and the addresses wait.
#[gpui_kit::test]
fn message_under_the_cover_leaves_the_window_closed(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, true);
    let (tx, rx) = async_channel::unbounded::<Vec<String>>();
    let app = view.clone();
    vcx.update(|_, cx| follow_socket(rx, app, cx));
    view.update(vcx, MezzotintApp::toggle_hidden);
    close(&view, vcx);
    let url = f.site.url("/g/covered-2-800-0");
    tx.try_send(vec![url.clone()]).unwrap();
    vcx.run_until_parked();
    view.read_with(vcx, |app, _| {
        assert!(!app.window_open(), "nothing comes forward under the cover");
        assert_eq!(app.inbox.addresses, std::slice::from_ref(&url), "the address waits");
    });
    // the tray's Open is the owner's own click: it opens, the cover still up
    let vcx = reopen(&view, vcx);
    assert!(view.read_with(vcx, |app, _| app.window_open() && app.hidden));
}

/// What a closed window shouldn't keep: the colour picker (it holds the closed window's focus) and the "clear
/// what I've seen" question.
#[gpui_kit::test]
fn detach_drops_dialogs(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, true);
    view.update(vcx, |app, _| {
        app.colour_picker = Some((Vec::new(), None));
        app.clear_seen_ask = true;
    });
    close(&view, vcx);
    view.read_with(vcx, |app, _| {
        assert!(app.colour_picker.is_none() && !app.clear_seen_ask);
    });
}

#[gpui_kit::test]
fn no_tray_quits(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, false);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    assert!(
        view.read_with(vcx, |app, _| app.quitting),
        "no panel shows the tray: closing quits"
    );
}

#[gpui_kit::test]
fn keep_running_off_quits(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, true);
    view.update(vcx, |app, cx| {
        app.set_desktop(
            DesktopPrefs {
                keep_running: false,
                ..app.desktop
            },
            cx,
        );
    });
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    assert!(view.read_with(vcx, |app, _| app.quitting));
}

#[gpui_kit::test]
fn locked_close_quits(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, vcx) = open(cx, &f, true, true);
    view.update(vcx, MezzotintApp::lock);
    frames(vcx);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    assert!(
        view.read_with(vcx, |app, _| app.quitting),
        "nothing to run while locked"
    );
}

/// The app as `--background` makes it: no window, a tray a panel shows (or not).
fn windowless(cx: &mut TestAppContext, env: Env, tray: bool) -> Entity<MezzotintApp> {
    cx.update(|cx| {
        gpui_kit::init(cx);
        mezzotint_app::app::bind_keys(cx);
    });
    let view = cx.update(|cx| cx.new(|cx| MezzotintApp::new(env, cx)));
    give_tray(&view, cx, tray);
    let app = view.clone();
    cx.update(|cx| start_windowless(app, cx));
    cx.run_until_parked();
    view
}

#[gpui_kit::test]
fn background_start(cx: &mut TestAppContext) {
    let f = fixture(None);
    let view = windowless(cx, vars(&f, false), true);
    view.read_with(cx, |app, _| {
        assert!(!app.window_open());
        assert!(
            app.library.is_some() && app.downloads.is_some(),
            "opened, the engine started"
        );
    });
    cx.executor().advance_clock(PANEL_WAIT * 2);
    cx.run_until_parked();
    assert!(
        !view.read_with(cx, |app, _| app.window_open()),
        "the tray is there: no window"
    );
    view.update(cx, |app, cx| app.tray_command(Command::Open, cx));
    let vcx = window_of(&view, cx);
    assert!(view.read_with(vcx, |app, _| app.window_open() && app.galleries.is_some()));
}

#[gpui_kit::test]
fn background_start_without_panel(cx: &mut TestAppContext) {
    let f = fixture(None);
    let view = windowless(cx, vars(&f, false), false);
    assert!(
        !view.read_with(cx, |app, _| app.window_open()),
        "a panel may still come"
    );
    cx.executor().advance_clock(PANEL_WAIT * 2);
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |app, _| app.window_open()),
        "no panel: the window opens"
    );
}

#[gpui_kit::test]
fn background_start_needs_key(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let view = windowless(cx, vars(&f, false), true);
    view.read_with(cx, |app, _| {
        assert!(!app.window_open());
        assert!(
            app.library.is_none() && app.downloads.is_none(),
            "nothing opened without a key"
        );
        assert!(matches!(app.screen, Screen::KeyNeeded { .. }));
    });
    view.update(cx, |app, cx| app.tray_command(Command::Open, cx));
    let vcx = window_of(&view, cx);
    assert!(matches!(
        view.read_with(vcx, |app, _| app.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
}

#[gpui_kit::test]
fn quit_from_windowless(cx: &mut TestAppContext) {
    let f = fixture(None);
    let view = windowless(cx, vars(&f, false), true);
    let quits = Rc::new(Cell::new(0));
    let seen = quits.clone();
    cx.update(|cx| {
        cx.on_action(move |_: &mezzotint_app::actions::Quit, _| seen.set(seen.get() + 1));
    });
    view.update(cx, |app, cx| app.tray_command(Command::Quit, cx));
    cx.run_until_parked();
    assert_eq!(quits.get(), 1, "Quit reaches the app's own Quit with no window");
    // Quick-hide has nothing to cover
    view.update(cx, |app, cx| app.tray_command(Command::QuickHide, cx));
    assert!(!view.read_with(cx, |app, _| app.hidden));
    let s: TrayState = view.read_with(cx, MezzotintApp::tray_state);
    assert!(!s.window_open && s.library_open, "{s:?}");
}

#[test]
fn autostart_entry_validates() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("mezzotint.desktop");
    std::fs::write(&path, autostart_entry(Path::new("/opt/my apps/$x/mezzotint"))).unwrap();
    match std::process::Command::new("desktop-file-validate").arg(&path).output() {
        Ok(out) => assert!(
            out.status.success() && out.stdout.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        ),
        Err(_) => println!("skipped: desktop-file-validate not on PATH"),
    }
}

/// Settings › Desktop: Keep running and Plain tray icon only where a panel shows the tray, Start at login where
/// there is a login item; each switch does what it says.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn desktop_section_where_it_applies(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, false);
    // Settings shows a page at a time: Desktop's
    view.update(vcx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Desktop, cx);
    });
    frames(vcx);
    let shows = |vcx: &mut VisualTestContext, id: &'static str| vcx.update(|window, _| window.try_find(id).is_some());
    assert!(
        !shows(vcx, "keep-running-switch") && !shows(vcx, "plain-tray-icon-switch"),
        "no panel: no tray settings"
    );
    assert!(shows(vcx, "start-at-login-switch"));
    view.update(vcx, |app, cx| {
        let (tray, rx) = Tray::to_channel(&app.tray_state(cx), true);
        std::mem::forget(rx);
        app.set_tray(tray, cx);
    });
    frames(vcx);
    assert!(shows(vcx, "keep-running-switch") && shows(vcx, "plain-tray-icon-switch"));

    vcx.update(|window, cx| window.click("keep-running-switch", cx));
    frames(vcx);
    assert!(!view.read_with(vcx, |app, _| app.desktop.keep_running));
    vcx.update(|window, cx| window.click("plain-tray-icon-switch", cx));
    frames(vcx);
    assert!(view.read_with(vcx, |app, cx| app.tray_state(cx).plain_icon));
    let env = plain_env(f.d.path());
    until("desktop.json written", || {
        background::load(&env)
            == DesktopPrefs {
                keep_running: false,
                plain_tray_icon: true,
            }
    });
    vcx.update(|window, cx| window.click("start-at-login-switch", cx));
    frames(vcx);
    until("the autostart entry written", || starts_at_login(&env));
    assert!(view.read_with(vcx, |app, _| app.start_at_login));
    vcx.update(|window, cx| window.click("start-at-login-switch", cx));
    frames(vcx);
    until("the autostart entry removed", || !starts_at_login(&env));
}

/// Quick clicks write one at a time, newest last: the file ends as the switch shows, and a refusal puts the switch
/// back to what is on disk.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn desktop_switches_write_in_order(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, vcx) = open(cx, &f, false, false);
    let env = plain_env(f.d.path());
    for on in [true, false, true, false, true] {
        view.update(vcx, |app, cx| app.set_start_at_login(on, cx));
    }
    until("the writes settle", || {
        vcx.run_until_parked();
        starts_at_login(&env) && view.read_with(vcx, |app, _| !app.desktop_writing())
    });
    assert!(view.read_with(vcx, |app, _| app.start_at_login));
    // a foreign file at the path: turning it off is fine, turning it on again is refused and the switch says off
    view.update(vcx, |app, cx| app.set_start_at_login(false, cx));
    until("removed", || {
        vcx.run_until_parked();
        !starts_at_login(&env)
    });
    let path = login_item(&env).unwrap();
    std::fs::write(&path, "[Desktop Entry]\nExec=other\n").unwrap();
    view.update(vcx, |app, cx| app.set_start_at_login(true, cx));
    until("refused", || {
        vcx.run_until_parked();
        view.read_with(vcx, |app, _| !app.start_at_login && !app.desktop_writing())
    });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[Desktop Entry]\nExec=other\n");
}

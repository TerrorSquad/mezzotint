//! The panic key (cover, reveal, clipboard, pause, lock, minimise, in that order) and locking when the screen locks.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::panic::{Panic, Step, steps};
use mezzotint_app::prefs::AutoLock;
use mezzotint_app::screen_watch::{Reaction, ScreenEvent, on_screen_lock};
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::job::{JobStatus, load_jobs};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
/// A folder whose photo pages each take 300 ms, so a read can be caught part way.
const SLOW: &str = "/showfavorites.php?userid=9&folderid=slow";
/// Twenty pictures, slowly: still running when the key is pressed.
const SLOW_GALLERY: &str = "/g/panic-20-800-200";

/// A library with two galleries, the fake site on a runtime the test owns, and tiny gaps.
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
    site.set(|k| k.photo_delay = Duration::from_millis(300));
    let d = tempfile::tempdir().unwrap();
    // no test listens on the desktop's real buses: a watch started here finds no bus and ends
    set_test_bus(Some(format!("unix:path={}", d.path().join("no-bus").display())));
    let data = common::library(d.path(), key, &[("alpha", 3), ("beta", 2)]);
    let settings = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "confirmMB": 0,
                           "sites": { "127.0.0.1": { "imageConcurrency": 1 } } });
    let k = key.map(|k| Key::parse(k).unwrap());
    write_stored(
        &data.join("test-downloads.json"),
        settings.to_string().as_bytes(),
        k.as_ref(),
    )
    .unwrap();
    Fixture { site, data, d, _rt: rt }
}

#[cfg_attr(not(target_os = "linux"), allow(clippy::needless_pass_by_value))] // only Linux keeps it
fn set_test_bus(address: Option<String>) {
    #[cfg(target_os = "linux")]
    {
        *mezzotint_app::screen_watch::TEST_BUS.lock().unwrap() = address;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = address;
}

/// A private session bus (`dbus-daemon`), killed when dropped, even when an assert failed first. None without
/// `dbus-daemon` (CI must have it).
#[cfg(target_os = "linux")]
struct PrivateBus {
    daemon: std::process::Child,
    address: String,
    _dir: tempfile::TempDir,
}

#[cfg(target_os = "linux")]
impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[cfg(target_os = "linux")]
fn private_bus() -> Option<PrivateBus> {
    use std::io::BufRead as _;
    let dir = tempfile::tempdir().unwrap();
    let address = format!("unix:path={}", dir.path().join("bus").display());
    let daemon = std::process::Command::new("dbus-daemon")
        .args([
            "--session",
            "--nofork",
            "--print-address",
            &format!("--address={address}"),
        ])
        .stdout(std::process::Stdio::piped())
        .spawn();
    let Ok(daemon) = daemon else {
        assert!(std::env::var("CI").is_err(), "CI needs dbus-daemon");
        return None;
    };
    let mut bus = PrivateBus {
        daemon,
        address,
        _dir: dir,
    };
    // the daemon prints its address once it listens
    let mut line = String::new();
    std::io::BufReader::new(bus.daemon.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    Some(bus)
}

fn open<'a>(cx: &'a mut TestAppContext, f: &Fixture, keyed: bool) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut vars = vec![
        ("DATA_DIR", f.data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    if keyed {
        vars.push(("MEZZOTINT_KEY", K1));
    }
    let (view, cx) = start(cx, env(f.d.path(), &vars));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some() && app.downloads.is_some()));
    (view, cx)
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn locked(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |app, _| {
        matches!(app.screen, Screen::KeyNeeded { after_lock: true, .. }) && app.library.is_none()
    })
}

fn settle(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let retiring = view.read_with(cx, |app, _| app.retiring());
    drop(retiring.settle());
    frames(cx);
}

fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn panic_key(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
}

fn minimised() -> usize {
    mezzotint_app::app::MINIMISED.load(Ordering::SeqCst)
}

fn set_screen_lock(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, on: bool) {
    view.update(cx, |app, cx| {
        let a = AutoLock {
            on_screen_lock: on,
            ..app.prefs.auto_lock
        };
        app.set_auto_lock(a, cx);
    });
    frames(cx);
}

#[test]
fn panic_order() {
    use Step::{ClearClipboard, Cover, DropReveal, Lock, Minimise, PauseDownloads, StopPlugins};
    assert_eq!(
        steps(true),
        [
            Cover,
            StopPlugins,
            DropReveal,
            ClearClipboard,
            PauseDownloads,
            Lock,
            Minimise
        ]
    );
    assert_eq!(
        steps(false),
        [Cover, StopPlugins, DropReveal, ClearClipboard, PauseDownloads, Minimise],
        "a plain library has no key to drop"
    );
}

/// The cover goes up in the key's own update, before the lock, so the very next frame draws only the cover while
/// the engine is still shutting down.
#[gpui_kit::test]
fn panic_cover_first(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    let _watch = cx.update(|_, cx| {
        cx.observe(&view, move |app, cx| {
            let a = app.read(cx);
            log.borrow_mut().push((a.hidden, a.library.is_some()));
        })
    });
    panic_key(cx);
    cx.update(TestWindowExt::render_frame);
    cx.update(|window, _| {
        assert!(window.try_find("cover").is_some(), "the cover shows");
        assert!(window.try_find("gallery-card").is_none(), "nothing of the library");
        assert!(window.try_find("unlock-typed").is_none(), "nor the Locked screen");
    });
    let seen = seen.borrow().clone();
    assert_eq!(
        seen.first(),
        Some(&(true, true)),
        "covered while the library was still open: {seen:?}"
    );
    assert!(seen.contains(&(true, false)), "then locked: {seen:?}");
    settle(&view, cx);
    assert!(locked(&view, cx));
    assert!(view.read_with(cx, |app, _| app.hidden), "the cover stays up");
    assert_eq!(minimised(), 1, "and the window went down");
    // lowering the cover shows Key needed
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.update(|window, _| assert!(window.try_find("unlock-typed").is_some()));
}

/// A job that runs and one that waits are both stopped, saved as stopped and still stopped after unlock.
#[gpui_kit::test]
fn panic_pauses_jobs(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    engine.add(&[f.site.url(SLOW_GALLERY), f.site.url("/g/panic2-20-800-200")]);
    until("a picture saved", || {
        engine.snapshot().iter().any(|j| j.counts.saved >= 1)
    });
    drop(engine);
    panic_key(cx);
    settle(&view, cx);
    assert!(locked(&view, cx));
    {
        let lib = OpenLibrary::open(f.data.clone(), &|_: &str| None, Some(Key::parse(K1).unwrap())).unwrap();
        let jobs = load_jobs(&lib).unwrap();
        assert_eq!(jobs.len(), 2);
        assert!(
            jobs.iter().all(|j| j.status == JobStatus::Stopped),
            "saved stopped, not queued: {:?}",
            jobs.iter().map(|j| j.status).collect::<Vec<_>>()
        );
    }
    view.update(cx, MezzotintApp::toggle_hidden);
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    let hits = || {
        f.site
            .hits()
            .iter()
            .filter(|h| h.path_and_query.starts_with("/p/"))
            .count()
    };
    let before = hits();
    std::thread::sleep(Duration::from_secs(1));
    frames(cx);
    assert!(
        engine.snapshot().iter().all(|j| j.status == JobStatus::Stopped),
        "unlock doesn't start them again"
    );
    assert_eq!(hits(), before, "nothing fetched after unlock");
}

/// A plain library: the cover, the jobs and the Find read stopped, the window minimised, no lock; lowering the
/// cover shows the screen as it was.
#[gpui_kit::test]
fn panic_plain_library(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f, false);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    engine.add(&[f.site.url(SLOW_GALLERY)]);
    let dv = view.read_with(cx, |app, _| app.downloads_view.clone()).unwrap();
    let input = dv.read_with(cx, |v, _| v.input.clone());
    let url = f.site.url(SLOW);
    cx.update(|window, cx| input.update(cx, |s, cx| s.set_value(url, window, cx)));
    frames(cx);
    cx.update(|window, cx| window.click("download-add", cx));
    frames(cx);
    let panel = dv.read_with(cx, |v, _| v.find.clone()).expect("the Find panel");
    let id = panel.read_with(cx, |p, _| p.read.as_ref().unwrap().id.clone());
    until("reading", || engine.find_view(&id).is_some_and(|r| r.done >= 1));
    until("downloading", || engine.snapshot()[0].counts.saved >= 1);

    panic_key(cx);
    frames(cx);
    view.read_with(cx, |app, _| {
        assert!(app.hidden, "covered");
        assert!(app.library.is_some(), "a plain library isn't locked");
        assert_eq!(app.screen, Screen::Downloads);
    });
    assert_eq!(minimised(), 1);
    until("the job stopped", || engine.snapshot()[0].status == JobStatus::Stopped);
    until("the read stopped", || engine.find_view(&id).unwrap().finished);
    assert!(engine.find_view(&id).unwrap().cancelled);

    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("cover").is_none());
        assert!(window.try_find("download-add").is_some(), "Downloads, as it was");
    });
}

#[test]
fn screen_lock_reaction() {
    assert_eq!(on_screen_lock(true, true), Some(Reaction::Lock));
    assert_eq!(
        on_screen_lock(false, true),
        Some(Reaction::Cover),
        "a plain library is covered"
    );
    assert_eq!(on_screen_lock(true, false), None, "off: nothing");
    assert_eq!(on_screen_lock(false, false), None);
}

fn send(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let tx = view.read_with(cx, |app, _| app.screen_events.clone());
    tx.send_blocking(ScreenEvent::Locked).unwrap();
    frames(cx);
}

/// What arrives on the app's channel: a keyed library locks, a plain one is covered, nothing with the setting off.
#[gpui_kit::test]
fn screen_event_locks(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    send(&view, cx);
    assert!(!locked(&view, cx), "off by default: nothing");
    assert!(!view.read_with(cx, |app, _| app.hidden));
    set_screen_lock(&view, cx, true);
    let saved = std::fs::read_to_string(f.data.join("stillroom/prefs.json")).unwrap_or_default();
    assert!(!saved.contains("onScreenLock\":false"), "{saved}");
    send(&view, cx);
    assert!(locked(&view, cx), "on: the library locks");
    assert!(!view.read_with(cx, |app, _| app.hidden), "a lock needs no cover");
    assert_eq!(minimised(), 0, "never minimised by a screen lock");
}

#[gpui_kit::test]
fn screen_event_covers_plain(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f, false);
    set_screen_lock(&view, cx, true);
    send(&view, cx);
    view.read_with(cx, |app, _| {
        assert!(app.hidden, "covered");
        assert!(app.library.is_some());
    });
    // a second one leaves the cover up (it never toggles it down)
    send(&view, cx);
    assert!(view.read_with(cx, |app, _| app.hidden));
}

/// Settings › Privacy draws the switch where the platform can tell (Linux), saves it, and the watch follows it.
#[gpui_kit::test]
fn screen_lock_setting(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f, false);
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-security", cx));
    frames(cx);
    let drawn = cx.update(|window, _| window.try_find("lock-screen-toggle").is_some());
    assert_eq!(drawn, mezzotint_app::screen_watch::AVAILABLE);
    if !drawn {
        return;
    }
    #[cfg(target_os = "linux")]
    let Some(bus) = private_bus() else { return };
    #[cfg(target_os = "linux")]
    set_test_bus(Some(bus.address.clone()));
    assert!(!view.read_with(cx, |app, _| app.screen_watching()));
    cx.update(|window, cx| window.click("lock-screen-toggle", cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.prefs.auto_lock.on_screen_lock));
    assert!(view.read_with(cx, |app, _| app.screen_watching()), "the watch started");
    cx.update(|window, cx| window.click("lock-screen-toggle", cx));
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.screen_watching()), "and ended");
}

/// A private session bus: `ActiveChanged(true)` from a screen saver reaches the channel as `Locked`, and
/// `ActiveChanged(false)` doesn't.
#[cfg(target_os = "linux")]
#[test]
fn screen_watch_dbus() {
    let Some(bus) = private_bus() else { return };
    let address = bus.address.clone();
    let (tx, rx) = async_channel::unbounded();
    let watch = mezzotint_app::screen_watch::start_at(&address, &tx);
    // the watch's threads hold the only senders left
    drop(tx);
    let emit = |active: bool| {
        zbus::block_on(async {
            let conn = zbus::connection::Builder::address(address.as_str())
                .unwrap()
                .build()
                .await
                .unwrap();
            for (path, interface) in [
                ("/org/freedesktop/ScreenSaver", "org.freedesktop.ScreenSaver"),
                ("/org/gnome/ScreenSaver", "org.gnome.ScreenSaver"),
            ] {
                conn.emit_signal(None::<()>, path, interface, "ActiveChanged", &(active,))
                    .await
                    .unwrap();
            }
        });
    };
    // the watch subscribes on its own thread: send until it hears
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        emit(true);
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(ScreenEvent::Locked) = rx.try_recv() {
            break;
        }
        assert!(Instant::now() < deadline, "no Locked arrived");
    }
    while rx.try_recv().is_ok() {}
    emit(false);
    std::thread::sleep(Duration::from_millis(300));
    assert!(rx.try_recv().is_err(), "the screen saver going away is no lock");
    // dropping the watch ends its threads, and with them the channel's senders
    drop(watch);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !rx.is_closed() {
        assert!(Instant::now() < deadline, "the watch's threads ended");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A watch with no bus to listen on says it isn't running, so the switch isn't trusted on a desktop that can't tell.
#[cfg(target_os = "linux")]
#[test]
fn watch_without_bus_not_running() {
    let d = tempfile::tempdir().unwrap();
    let (tx, _rx) = async_channel::unbounded();
    let watch = mezzotint_app::screen_watch::start_at(&format!("unix:path={}", d.path().join("none").display()), &tx);
    until("the watch ended", || !watch.running());
}

/// The `/p/` (picture) requests the fake site has had.
fn picture_hits(f: &Fixture) -> usize {
    f.site
        .hits()
        .iter()
        .filter(|h| h.path_and_query.starts_with("/p/"))
        .count()
}

/// Locks the library, then types the key to open it again and, before that open lands, runs `then` (the panic, a
/// screen lock): the library isn't open yet, so nothing says it is encrypted.
fn unlock_then(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, then: impl FnOnce(&mut VisualTestContext)) {
    view.update(cx, MezzotintApp::lock);
    settle(view, cx);
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.unlock(window, cx);
    });
    assert!(view.read_with(cx, |app, _| app.library.is_none()), "still opening");
    then(cx);
    settle(view, cx);
}

/// The panic key while an encrypted library is still opening: it is locked the moment the open lands, never shown,
/// its engine never started.
#[gpui_kit::test]
fn panic_during_open_locks(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    unlock_then(&view, cx, panic_key);
    assert!(locked(&view, cx), "locked once the open landed");
    view.read_with(cx, |app, _| {
        assert!(app.hidden, "under the cover");
        assert!(app.downloads.is_none(), "no engine");
    });
}

/// The panic key while the window's first open (the key from the environment) is still running: locked as it lands.
#[gpui_kit::test]
fn panic_during_first_open_locks(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    // no folder yet: the window asks for one
    let (view, cx) = start(cx, env(f.d.path(), &[("MEZZOTINT_KEY", K1)]));
    assert!(view.read_with(cx, |app, _| matches!(app.screen, Screen::ChooseFolder { .. })));
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    assert!(view.read_with(cx, |app, _| app.library.is_none() && app.busy));
    panic_key(cx);
    settle(&view, cx);
    assert!(locked(&view, cx), "locked once the open landed");
    view.read_with(cx, |app, _| assert!(app.hidden && app.downloads.is_none()));
}

/// A screen lock while an encrypted library opens (the setting on) locks it as it lands, with no cover.
#[gpui_kit::test]
fn screen_lock_during_open_locks(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    set_screen_lock(&view, cx, true);
    unlock_then(&view, cx, |cx| {
        view.update(cx, |app, cx| app.screen_event(ScreenEvent::Locked, cx));
    });
    assert!(locked(&view, cx), "locked once the open landed");
    assert!(!view.read_with(cx, |app, _| app.hidden));
}

/// The panic key while a plain library opens: its engine starts with every job stopped, and fetches nothing more.
#[gpui_kit::test]
fn panic_during_open_pauses_plain(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f, false);
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    engine.add(&[f.site.url(SLOW_GALLERY)]);
    until("a picture saved", || {
        engine.snapshot().iter().any(|j| j.counts.saved >= 1)
    });
    drop(engine);
    // opened again: the engine is let go at once, the new one starts after the open and its sync land
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    assert!(view.read_with(cx, |app, _| app.downloads.is_none()), "no engine yet");
    panic_key(cx);
    settle(&view, cx);
    let engine = view.read_with(cx, |app, _| {
        assert!(app.hidden && app.library.is_some());
        app.downloads.clone()
    });
    let engine = engine.expect("the engine started");
    until("stopped", || {
        engine.snapshot().iter().all(|j| j.status == JobStatus::Stopped)
    });
    let before = picture_hits(&f);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(picture_hits(&f), before, "nothing fetched after the panic");
}

/// Pause everything is on, in the app and its engine, and saved in prefs.json.
fn paused_everything(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.read_with(cx, |app, _| {
        assert!(app.prefs.downloads.pause_all, "Pause everything on");
        assert!(
            app.downloads.as_ref().expect("an engine").paused_all(),
            "the engine holds"
        );
    });
}

fn type_key_and_unlock_now(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.unlock(window, cx);
    });
    settle(view, cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()), "unlocked");
}

/// The panic turns Pause everything on before it locks (saved per library, so it holds after an unlock: watched
/// checks, night retries and Find reads too); a plain library's too.
#[gpui_kit::test]
fn panic_sets_pause_everything(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    panic_key(cx);
    settle(&view, cx);
    assert!(locked(&view, cx));
    view.update(cx, MezzotintApp::toggle_hidden);
    type_key_and_unlock_now(&view, cx);
    paused_everything(&view, cx);
}

#[gpui_kit::test]
fn panic_sets_pause_everything_plain(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f, false);
    panic_key(cx);
    settle(&view, cx);
    paused_everything(&view, cx);
    let saved = std::fs::read_to_string(f.data.join("stillroom/prefs.json")).unwrap();
    assert!(
        saved.contains("\"pauseAll\": true") || saved.contains("\"pauseAll\":true"),
        "{saved}"
    );
}

/// A panic while a library opens turns Pause everything on as the open lands: a plain one at once, an encrypted
/// one (locked as it lands) for after its unlock.
#[gpui_kit::test]
fn panic_during_open_sets_pause_everything(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f, false);
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    assert!(view.read_with(cx, |app, _| app.library.is_none() || app.downloads.is_none()));
    panic_key(cx);
    settle(&view, cx);
    paused_everything(&view, cx);
}

/// The keyed case: an open with the key found (a typed unlock still being checked is dropped instead, and stays
/// locked), locked as it lands, and Pause everything on after the unlock.
#[gpui_kit::test]
fn panic_during_open_sets_pause_everything_keyed(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = start(cx, env(f.d.path(), &[("MEZZOTINT_KEY", K1)]));
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    assert!(view.read_with(cx, |app, _| app.library.is_none() && app.busy));
    panic_key(cx);
    settle(&view, cx);
    assert!(locked(&view, cx), "locked once the open landed");
    view.update(cx, MezzotintApp::toggle_hidden);
    type_key_and_unlock_now(&view, cx);
    paused_everything(&view, cx);
}

/// The panic key as the person presses it (`secondary-shift-l`), not a dispatched action.
fn press_panic(cx: &mut VisualTestContext) {
    let key = match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => "cmd-shift-l",
        _ => "ctrl-shift-l",
    };
    cx.simulate_keystrokes(key);
    frames(cx);
}

fn run(id: &str, cx: &mut VisualTestContext) {
    assert!(
        cx.update(|window, cx| mezzotint_app::actions::run(id, window, cx)),
        "{id} runs"
    );
    frames(cx);
}

/// Pressed, it covers whatever has the keyboard: then the cover comes down for the next place.
fn covered_then_down(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, place: &str) {
    assert!(view.read_with(cx, |app, _| app.hidden), "the panic key from {place}");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
}

/// The key works from every place the keyboard can be: a text field (the search box), a dialog (Rename), the
/// viewer and a slideshow; and Key needed's field, where nothing is open.
#[gpui_kit::test]
fn panic_key_pressed_everywhere(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    cx.update(|window, _| window.activate_window());
    // the search box
    run("galleries.search", cx);
    press_panic(cx);
    covered_then_down(&view, cx, "the search box");
    type_key_and_unlock(&view, cx);
    // Rename, its name field focused
    let grid = view.read_with(cx, |app, _| app.galleries.clone()).unwrap();
    grid.update_in(cx, |g, window, cx| {
        g.start_selecting(window, cx);
        g.pick(0, cx);
    });
    frames(cx);
    run("galleries.rename", cx);
    assert!(view.read_with(cx, |app, _| app.regroup.is_some()), "Rename is up");
    press_panic(cx);
    covered_then_down(&view, cx, "Rename");
    type_key_and_unlock(&view, cx);
    // the viewer, then a slideshow
    let first = view
        .read_with(cx, |app, _| app.galleries.clone())
        .unwrap()
        .read_with(cx, |g, _| g.list[0].name.clone());
    view.update(cx, |app, cx| app.go(Screen::Gallery(first.clone()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()), "the viewer");
    press_panic(cx);
    covered_then_down(&view, cx, "the viewer");
    type_key_and_unlock(&view, cx);
    view.update(cx, |app, cx| app.go(Screen::Gallery(first), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    run("viewer.play_pause", cx);
    press_panic(cx);
    covered_then_down(&view, cx, "a slideshow");
    // Key needed's field, focused, where no library is open
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.focus(window, cx));
    });
    frames(cx);
    press_panic(cx);
    covered_then_down(&view, cx, "Key needed's field");
}

/// After a panic locked the library: the key typed, and it opens.
fn type_key_and_unlock(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    settle(view, cx);
    assert!(locked(view, cx));
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()));
}

/// The panic while Save in keychain waits on the keychain (the typed key already checked, so nothing is unlocking
/// any more): the open that the save then starts still owes the panic its lock.
#[gpui_kit::test]
fn panic_during_keychain_save_locks(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    cx.update(|cx| cx.set_global(mezzotint_app::app::MemoryKeychain::default()));
    let (view, cx) = start(
        cx,
        env(
            f.d.path(),
            &[
                ("DATA_DIR", f.data.to_str().unwrap()),
                ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
            ],
        ),
    );
    frames(cx);
    assert!(view.read_with(cx, |app, _| matches!(app.screen, Screen::KeyNeeded { .. })));
    mezzotint_app::app::KEYCHAIN_WAITS.store(true, Ordering::SeqCst);
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.save_in_keychain(window, cx);
    });
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |app, _| !app.unlocking && app.library.is_none()),
        "checked, and waiting on the keychain"
    );
    panic_key(cx);
    frames(cx);
    mezzotint_app::app::KEYCHAIN_WAITS.store(false, Ordering::SeqCst);
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    frames(cx);
    assert!(locked(&view, cx), "the save's open landed locked");
    assert!(view.read_with(cx, |app, _| app.hidden), "behind the cover");
}

/// A panic on Key needed after a lock, then **Unlock with Touch ID or password** (the test's presence item, as the
/// test platform has none): the owner's own click, so the library opens and stays open.
#[gpui_kit::test]
fn presence_unlock_after_panic_opens(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    view.update(cx, MezzotintApp::lock);
    settle(&view, cx);
    assert!(locked(&view, cx));
    panic_key(cx);
    settle(&view, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.update(|_, cx| {
        cx.set_global(mezzotint_app::app::PresenceItem(zeroize::Zeroizing::new(K1.into())));
    });
    view.update(cx, MezzotintApp::unlock_presence);
    settle(&view, cx);
    view.read_with(cx, |app, _| {
        assert!(app.library.is_some(), "opened, and stayed open");
        assert_eq!(app.screen, Screen::Galleries);
    });
}

/// The panic while a plain library's conversion is starting (no library or engine open then), and the conversion
/// refused (the library still in use): the library opens again with its engine's jobs stopped, under the cover.
#[gpui_kit::test]
fn panic_during_refused_conversion_pauses_plain(cx: &mut TestAppContext) {
    let f = fixture(None);
    cx.update(|cx| cx.set_global(mezzotint_app::app::MemoryKeychain::default()));
    let (view, cx) = open(cx, &f, false);
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    engine.add(&[f.site.url(SLOW_GALLERY)]);
    until("a picture saved", || {
        engine.snapshot().iter().any(|j| j.counts.saved >= 1)
    });
    drop(engine);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2850.)));
    frames(cx);
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-security", cx));
    frames(cx);
    cx.update(|window, cx| window.click("convert-encrypt", cx));
    frames(cx);
    for id in ["convert-pass-new", "convert-pass-again"] {
        cx.update(|window, cx| window.click(id, cx));
        cx.run_until_parked();
        cx.simulate_input("a passphrase I remember");
    }
    cx.update(|window, cx| window.click("convert-next", cx));
    frames(cx);
    // held here, the library is still in use when the conversion would begin: it refuses after its wait
    let held = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("convert-start", cx);
    });
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |app, _| app.converting.is_some()
            && app.library.is_none()
            && app.downloads.is_none()),
        "converting, nothing open"
    );
    panic_key(cx);
    frames(cx);
    for _ in 0..300 {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
    }
    drop(held);
    settle(&view, cx);
    let engine = view.read_with(cx, |app, _| {
        assert!(app.hidden && app.library.is_some(), "opened again, under the cover");
        assert!(app.converting.is_none(), "the conversion never began");
        app.downloads.clone()
    });
    let engine = engine.expect("the engine started");
    until("stopped", || {
        engine.snapshot().iter().all(|j| j.status == JobStatus::Stopped)
    });
    let before = picture_hits(&f);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(picture_hits(&f), before, "nothing fetched after the panic");
}

/// The panic's cover says, quietly, how to lift it (and nothing of the library); lifted, the Locked card says the
/// panic key locked it, not that Mezzotint "locked itself".
#[gpui_kit::test]
fn panic_cover_hint_and_cause(cx: &mut TestAppContext) {
    use gpui_kit::base::test_support::{begin_frame, texts};
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    panic_key(cx);
    settle(&view, cx);
    let painted = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
            texts(window).iter().map(|t| t.text().to_string()).collect::<Vec<_>>()
        })
    };
    let hint = cx.update(|window, _| mezzotint_app::actions::keys_for("app.quick_hide", window));
    let key = mezzotint_app::actions::key_name(hint.split_whitespace().next().unwrap());
    let shown = painted(cx);
    // "Press", the key as a keycap, "to show Mezzotint"
    assert!(
        shown.contains(&key) && shown.iter().any(|t| t == "to show Mezzotint"),
        "the cover names the way back: {shown:?}"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let shown = painted(cx);
    let panic = mezzotint_app::lock::locked_words(mezzotint_app::lock::LockCause::Panic);
    assert!(shown.iter().any(|t| t == panic), "{shown:?}");
}

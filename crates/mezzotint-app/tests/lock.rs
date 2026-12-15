//! Auto-lock in the window: idle and sleep lock an encrypted library, a lock lets go of every handle to it, and
//! unlocking takes only a typed key (never the environment) and carries on the downloads.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use mezzotint_app::app::{MezzotintApp, RECOVERY_PLACEHOLDER, Screen, WRONG_KEY};
use mezzotint_app::prefs::AutoLock;
use mezzotint_core::download::fetch::RETRY_DELAY_MS;
use mezzotint_core::download::job::{ItemStatus, JobStatus, load_jobs};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const OTHER: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const MIN: Duration = Duration::from_secs(60);

/// A keyed library with two galleries, the fake site on a runtime the test owns, and tiny gaps.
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
    let data = common::library(d.path(), key, &[("alpha", 3), ("beta", 2)]);
    // confirmMB 0: no size sample before a big download, so every request for a picture is a download of it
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

/// The app on the fixture, opened with `MEZZOTINT_KEY` (when keyed), its engine started.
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
    assert!(view.read_with(cx, |app, _| app.library.is_some()), "opened");
    assert!(
        view.read_with(cx, |app, _| app.downloads.is_some()),
        "the engine started"
    );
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

fn lock(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update(cx, MezzotintApp::lock);
}

/// Waits for the engines let go to finish shutting down (blocking), then draws.
fn settle(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let retiring = view.read_with(cx, |app, _| app.retiring());
    drop(retiring.settle());
    frames(cx);
}

fn set_auto_lock(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, idle_min: Option<u32>, on_sleep: bool) {
    view.update(cx, |app, cx| {
        app.set_auto_lock(
            AutoLock {
                idle_min,
                on_sleep,
                ..app.prefs.auto_lock
            },
            cx,
        );
    });
    frames(cx);
}

fn advance(cx: &mut VisualTestContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

fn type_and_unlock(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, key: &str) {
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(key.to_string(), window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
}

/// The folder name of the gallery titled `title` (with a key it is only an id).
fn gallery(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, title: &str) -> String {
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    lib.galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == title)
        .unwrap()
        .name
}

fn until(what: &str, f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn lock_drops_every_library_handle(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    assert!(
        view.read_with(cx, |app, _| app.galleries.is_some()),
        "the galleries grid"
    );
    let alpha = gallery(&view, cx, "alpha");
    view.update(cx, |app, cx| app.go(Screen::Gallery(alpha), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()), "the viewer");
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    engine.add(&[f.site.url("/g/lockweak-20-800-100")]);
    until("a job running", || {
        engine
            .snapshot()
            .first()
            .is_some_and(|j| j.status == JobStatus::Running)
    });
    drop(engine);
    let weak = view.read_with(cx, |app, _| Arc::downgrade(app.library.as_ref().unwrap()));

    lock(&view, cx);
    settle(&view, cx);

    assert!(
        weak.upgrade().is_none(),
        "nothing holds the library: the key is zeroized"
    );
    view.read_with(cx, |app, _| {
        assert!(app.viewer.is_none() && app.pictures.is_none() && app.galleries.is_none());
        assert!(app.downloads.is_none() && app.downloads_view.is_none() && app.settings.is_none());
        assert_eq!(app.retired_count(), 0, "the thumbnails left the atlas");
    });
    assert!(locked(&view, cx));
}

#[gpui_kit::test]
fn idle_locks_after_n(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    set_auto_lock(&view, cx, Some(5), false);
    advance(cx, 4 * MIN + Duration::from_secs(59));
    assert!(!locked(&view, cx), "4 min 59 s: still open");
    cx.simulate_mouse_move(point(px(300.), px(200.)), None, Modifiers::default());
    advance(cx, 4 * MIN + Duration::from_secs(59));
    assert!(!locked(&view, cx), "the move counted as input");
    advance(cx, 5 * MIN);
    assert!(locked(&view, cx), "5 minutes without input");

    // off: an hour does nothing
    type_and_unlock(&view, cx, K1);
    assert!(!locked(&view, cx));
    set_auto_lock(&view, cx, None, false);
    advance(cx, 60 * MIN);
    assert!(!locked(&view, cx), "off: never locks");
}

#[gpui_kit::test]
fn keystroke_counts_as_input(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    cx.update(|window, _| window.activate_window());
    set_auto_lock(&view, cx, Some(5), false);
    advance(cx, 4 * MIN);
    cx.simulate_keystrokes("down");
    advance(cx, 4 * MIN);
    assert!(!locked(&view, cx), "a key counted as input");
    advance(cx, MIN);
    assert!(locked(&view, cx));
}

#[gpui_kit::test]
fn slideshow_holds_idle_while_active(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    cx.update(|window, _| window.activate_window());
    view.update(cx, |app, cx| {
        let prefs = mezzotint_app::slideshow::SlidePrefs {
            interval: 10_000,
            loop_on: true,
            transition: mezzotint_app::slideshow::Transition::None,
            ..app.prefs.viewer
        };
        app.set_slide_prefs(prefs, cx);
    });
    let alpha = gallery(&view, cx, "alpha");
    view.update(cx, |app, cx| app.go(Screen::Gallery(alpha), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let viewer = view.read_with(cx, |app, _| app.viewer.clone()).unwrap();
    viewer.update(cx, |v, cx| v.set_playing(true, cx));
    set_auto_lock(&view, cx, Some(5), false);
    advance(cx, 10 * MIN);
    assert!(!locked(&view, cx), "a slideshow playing in front holds it off");
    assert!(viewer.read_with(cx, |v, _| v.playing), "still playing");
    drop(viewer);
    cx.deactivate_window();
    advance(cx, 4 * MIN + Duration::from_secs(59));
    assert!(!locked(&view, cx), "the clock runs from when it went to the back");
    advance(cx, Duration::from_secs(1));
    assert!(locked(&view, cx), "behind other windows it locks exactly 5:00 after");
}

#[gpui_kit::test]
fn sleep_locks(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    view.update(cx, MezzotintApp::system_sleep);
    assert!(!locked(&view, cx), "off: sleep doesn't lock");
    set_auto_lock(&view, cx, None, true);
    view.update(cx, MezzotintApp::system_sleep);
    frames(cx);
    assert!(locked(&view, cx), "on: sleep locks");

    let src = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/app.rs")).unwrap();
    assert!(src.contains("cx.on_system_sleep("), "the observer is registered");
}

#[gpui_kit::test]
fn plain_library_never_locks(cx: &mut TestAppContext) {
    let f = fixture(None);
    let (view, cx) = open(cx, &f, false);
    set_auto_lock(&view, cx, Some(5), true);
    advance(cx, 30 * MIN);
    view.update(cx, MezzotintApp::system_sleep);
    lock(&view, cx);
    frames(cx);
    view.read_with(cx, |app, _| {
        assert!(app.library.is_some(), "a plain library has no key to drop");
        assert_eq!(app.screen, Screen::Galleries);
    });
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-security", cx));
    frames(cx);
    cx.update(|window, _| {
        for id in ["lock-idle-off", "lock-idle-15", "lock-sleep"] {
            assert!(window.try_find(id).is_none(), "{id} isn't offered");
        }
        assert!(window.try_find("lock-help").is_some(), "the note says why");
    });
}

#[gpui_kit::test]
fn unlock_ignores_env_after_lock(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    // MEZZOTINT_KEY holds the right key all along
    let (view, cx) = open(cx, &f, true);
    lock(&view, cx);
    settle(&view, cx);
    cx.update(|window, cx| window.click("unlock-typed", cx));
    frames(cx);
    assert!(locked(&view, cx), "an empty field doesn't fall back on MEZZOTINT_KEY");
    // a wrong key says so, and the screen stays
    type_and_unlock(&view, cx, OTHER);
    assert!(locked(&view, cx));
    assert_eq!(
        view.read_with(cx, |app, _| app.key_message.clone()).as_deref(),
        Some(WRONG_KEY)
    );
    // the right one typed opens it
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
    });
    cx.update(|window, cx| window.click("unlock-typed", cx));
    frames(cx);
    assert!(!locked(&view, cx));
    view.read_with(cx, |app, _| {
        assert_eq!(app.screen, Screen::Galleries);
        assert!(app.downloads.is_some(), "the engine started again");
    });
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn presence_unlock_hidden_on_linux(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    lock(&view, cx);
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("unlock-presence").is_none());
        assert!(window.try_find("unlock-typed").is_some());
    });
}

#[gpui_kit::test]
fn locked_screen_shows_nothing_of_the_library(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    lock(&view, cx);
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("sidebar").is_none(), "no sidebar");
        assert!(window.try_find("gallery-card").is_none());
        assert!(window.try_find("try-again").is_none());
        assert!(window.try_find("remember-key").is_some());
        for e in window.elements() {
            let label = e.label().unwrap_or_default();
            assert!(!label.contains("alpha") && !label.contains("beta"), "{label}");
        }
        let field = window.find("key-field");
        assert_eq!(field.label(), Some(RECOVERY_PLACEHOLDER), "the field is named");
        assert_eq!(field.placeholder(), Some(RECOVERY_PLACEHOLDER));
    });
}

#[gpui_kit::test]
fn key_field_made_anew(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    let field = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |app, _| app.key_input().entity_id())
    };
    let before = field(&view, cx);
    lock(&view, cx);
    settle(&view, cx);
    let at_lock = field(&view, cx);
    assert_ne!(at_lock, before, "a lock makes the field anew");
    type_and_unlock(&view, cx, OTHER);
    assert!(locked(&view, cx));
    assert_ne!(
        field(&view, cx),
        at_lock,
        "a typed key taken leaves no field holding it, nor its undo history"
    );
    assert!(view.read_with(cx, |app, cx| app.key_input().read(cx).value().is_empty()));
}

#[gpui_kit::test]
fn problem_after_lock_never_reads_env(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    // MEZZOTINT_KEY holds the right key all along
    let (view, cx) = open(cx, &f, true);
    lock(&view, cx);
    settle(&view, cx);
    // another Mezzotint holds the library: the typed key's open ends on a problem
    let held = mezzotint_app::instance::lock_library(&f.data).unwrap();
    type_and_unlock(&view, cx, K1);
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Problem(_)
    ));
    assert!(
        view.read_with(cx, |a, _| a.after_lock()),
        "still locked behind the problem"
    );
    drop(held);
    // "Choose another folder…" (here, the same one) still takes no key from the environment
    let data = f.data.clone();
    view.update(cx, |app, cx| app.open(data, cx));
    frames(cx);
    assert!(locked(&view, cx), "{:?}", view.read_with(cx, |a, _| a.screen.clone()));
    type_and_unlock(&view, cx, K1);
    assert!(!locked(&view, cx));
    assert!(
        !view.read_with(cx, |a, _| a.after_lock()),
        "open again: an ordinary start next time"
    );
}

#[gpui_kit::test]
fn downloads_pause_and_resume_across_lock(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    engine.add(&[f.site.url("/g/lockdl-20-800-60")]);
    until("about 5 saved", || engine.snapshot()[0].counts.saved >= 5);
    drop(engine);
    lock(&view, cx);
    settle(&view, cx);
    let pictures = |f: &Fixture| {
        f.site
            .hits()
            .into_iter()
            .filter(|h| h.path_and_query.starts_with("/p/"))
            .map(|h| h.path_and_query)
            .collect::<Vec<_>>()
    };
    let at_lock = pictures(&f);
    let saved: Vec<String> = {
        let lib = OpenLibrary::open(f.data.clone(), &|_: &str| None, Some(Key::parse(K1).unwrap())).unwrap();
        let jobs = load_jobs(&lib).unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].status, JobStatus::Queued, "saved as queued");
        jobs[0]
            .items
            .iter()
            .filter(|i| i.status == ItemStatus::Saved)
            .map(|i| i.src.clone().unwrap())
            .collect()
    };
    assert!(saved.len() >= 5, "{saved:?}");
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(pictures(&f), at_lock, "nothing is fetched while locked");

    type_and_unlock(&view, cx, K1);
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    assert!(engine.wait_idle(Duration::from_secs(20)), "{:?}", engine.snapshot());
    let job = &engine.snapshot()[0];
    assert_eq!(job.status, JobStatus::Done);
    let name = engine.job(&job.id).unwrap().name.unwrap();
    let lib = view.read_with(cx, |app, _| app.library.clone()).unwrap();
    assert_eq!(lib.pictures(&name).unwrap().len(), 20, "exactly 20 files");
    // the whole run: each picture asked for once, except the one on the wire at the lock (one at a time on this
    // site), cut off by the shutdown and asked for once more after unlock
    let all = pictures(&f);
    let mut count = std::collections::HashMap::<&str, usize>::new();
    for p in &all {
        *count.entry(p.as_str()).or_default() += 1;
    }
    let twice: Vec<&str> = count.iter().filter(|(_, n)| **n > 1).map(|(p, _)| *p).collect();
    assert!(twice.len() <= 1, "asked for twice: {twice:?}");
    for p in twice {
        assert_eq!(count[p], 2, "{p}");
        assert!(at_lock.iter().any(|a| a == p), "{p} was on the wire at the lock");
        assert!(
            !saved.iter().any(|s| s.ends_with(p)),
            "{p} was saved before the lock and asked for again"
        );
    }
}

#[gpui_kit::test]
fn inbox_survives_lock(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    lock(&view, cx);
    settle(&view, cx);
    let url = f.site.url("/g/arrived-2-800-0");
    let arrival = mezzotint_app::send::Arrival {
        addresses: vec![url.clone()],
        ignored: 0,
        open: None,
    };
    view.update_in(cx, |app, window, cx| app.receive(arrival, window, cx));
    frames(cx);
    assert!(locked(&view, cx), "an arrival doesn't open anything");
    type_and_unlock(&view, cx, K1);
    frames(cx);
    let panel = view
        .read_with(cx, |app, cx| {
            app.downloads_view.as_ref().map(|v| v.read(cx).arrivals.clone())
        })
        .expect("the Downloads screen");
    let rows: Vec<String> = panel.read_with(cx, |p, _| p.rows.iter().map(|r| r.url.clone()).collect());
    assert_eq!(rows, [url]);
    assert!(f.site.hits().is_empty(), "and nothing was requested");
}

#[gpui_kit::test]
fn arrivals_in_the_panel_survive_lock(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    let url = f.site.url("/g/waiting-2-800-0");
    let arrival = mezzotint_app::send::Arrival {
        addresses: vec![url.clone()],
        ignored: 0,
        open: None,
    };
    view.update_in(cx, |app, window, cx| app.receive(arrival, window, cx));
    frames(cx);
    lock(&view, cx);
    settle(&view, cx);
    type_and_unlock(&view, cx, K1);
    frames(cx);
    let panel = view
        .read_with(cx, |app, cx| {
            app.downloads_view.as_ref().map(|v| v.read(cx).arrivals.clone())
        })
        .unwrap();
    let rows: Vec<String> = panel.read_with(cx, |p, _| p.rows.iter().map(|r| r.url.clone()).collect());
    assert_eq!(rows, [url], "still waiting for a click");
}

/// A raw `prefs.json` read, keyed.
fn raw_prefs(f: &Fixture) -> Value {
    let lib = OpenLibrary::open(f.data.clone(), &|_: &str| None, Some(Key::parse(K1).unwrap())).unwrap();
    lib.read_own_json("prefs.json", Value::Null).unwrap()
}

#[gpui_kit::test]
fn lock_settings_restart_watcher(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    set_auto_lock(&view, cx, Some(30), false);
    advance(cx, 20 * MIN);
    // a shorter time counts from the change
    set_auto_lock(&view, cx, Some(5), false);
    advance(cx, 4 * MIN);
    assert!(!locked(&view, cx));
    advance(cx, MIN);
    assert!(locked(&view, cx));
    assert_eq!(
        raw_prefs(&f)["autoLock"],
        json!({"idleMin": 5, "onSleep": false, "onScreenLock": false})
    );
}

#[test]
fn locked_screen_says_key_or_passphrase() {
    use mezzotint_app::app::{NOT_A_KEY, WRONG_KEY_OR_PASSPHRASE};
    use mezzotint_app::screens::locked_says;
    for said in [WRONG_KEY, NOT_A_KEY, WRONG_KEY_OR_PASSPHRASE] {
        assert_eq!(locked_says(said.into()).as_ref(), WRONG_KEY_OR_PASSPHRASE, "{said}");
    }
    assert_eq!(locked_says("Something else".into()).as_ref(), "Something else");
}

/// A lock by hand says so (not "locked itself"), and Return in the key field unlocks as the Unlock button does.
#[gpui_kit::test]
fn manual_lock_words_and_return_unlocks(cx: &mut TestAppContext) {
    use gpui_kit::base::test_support::{begin_frame, texts};
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    lock(&view, cx);
    settle(&view, cx);
    let shown = cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect::<Vec<_>>()
    });
    let manual = mezzotint_app::lock::locked_words(mezzotint_app::lock::LockCause::Manual);
    assert!(shown.iter().any(|t| t == manual), "{shown:?}");
    assert!(!shown.iter().any(|t| t.contains("locked itself")));
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| {
            i.set_value(K1.to_string(), window, cx);
            i.focus(window, cx);
        });
    });
    frames(cx);
    cx.simulate_keystrokes("enter");
    settle(&view, cx);
    assert!(!locked(&view, cx), "Return unlocked");
    assert!(view.read_with(cx, |app, _| app.library.is_some()));
}

/// Locked's **Lost the key?** says where the key may be and how a start offers the delete, never the delete itself
/// (ADR 0028 amended 2026-12-22; review 2026-12-11 M1).
#[gpui_kit::test]
fn locked_lost_the_key_never_deletes(cx: &mut TestAppContext) {
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    lock(&view, cx);
    frames(cx);
    cx.update(|window, cx| window.click("key-lost", cx));
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("key-lost-text").is_some());
        assert!(window.try_find("key-lost-delete").is_none(), "no delete after a lock");
    });
}

/// **Remember on this computer** ticked on Locked: Unlock saves the typed key in the keychain as it opens; unticked,
/// it saves nothing.
#[gpui_kit::test]
fn locked_remember_saves_the_key(cx: &mut TestAppContext) {
    let chain = mezzotint_app::app::MemoryKeychain::default();
    let saved = chain.0.clone();
    cx.update(|cx| cx.set_global(chain));
    let f = fixture(Some(K1));
    let (view, cx) = open(cx, &f, true);
    lock(&view, cx);
    frames(cx);
    type_and_unlock(&view, cx, K1);
    settle(&view, cx);
    assert!(!locked(&view, cx), "opened");
    assert!(saved.lock().unwrap().is_empty(), "unticked: nothing saved");
    lock(&view, cx);
    frames(cx);
    cx.update(|window, cx| window.click("remember-key", cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.remember_key));
    type_and_unlock(&view, cx, K1);
    settle(&view, cx);
    assert!(!locked(&view, cx), "opened");
    let values: Vec<Vec<u8>> = saved.lock().unwrap().values().map(|v| v.to_vec()).collect();
    assert_eq!(values, [K1.as_bytes().to_vec()], "the key, saved");
}

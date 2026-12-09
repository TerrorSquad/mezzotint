//! From start to an open library: the data folder, Key needed, an unplugged drive.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};

// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use stillroom_app::app::{KEY_UNUSED, Screen, StillroomApp};
use stillroom_core::key::KeyState;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn screen(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

/// Every file under `dir` with its bytes.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p.clone());
            }
            out.insert(
                p.clone(),
                if p.is_file() {
                    std::fs::read(&p).unwrap()
                } else {
                    Vec::new()
                },
            );
        }
    }
    out
}

#[gpui_kit::test]
fn opens_to_galleries(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3), ("beta", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    assert_eq!(screen(&view, cx), Screen::Galleries);
    view.read_with(cx, |app, _| {
        assert!(!app.busy, "the first sync has finished");
        assert!(app.notice.is_none());
        let names: Vec<_> = app
            .library
            .as_ref()
            .unwrap()
            .galleries()
            .unwrap()
            .into_iter()
            .map(|g| g.title)
            .collect();
        assert_eq!(names, ["beta", "alpha"], "synced, newest first");
    });
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("nav-downloads", cx);
    });
    assert_eq!(screen(&view, cx), Screen::Downloads, "the sidebar switches screens");
    // the blur and quick-hide toggles moved to Settings, at the sidebar's foot
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("blur-toggle").is_none() && window.try_find("hide-key-f9").is_none());
        window.click("nav-settings", cx);
    });
    cx.run_until_parked();
    // on Settings' Privacy page
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("settings-cat-privacy", cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("blur-toggle").is_some() && window.try_find("hide-key-f9").is_some());
    });
    assert_eq!(screen(&view, cx), Screen::Settings);
}

#[gpui_kit::test]
fn opens_a_keyed_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("STILLROOM_KEY", K1)]),
    );
    assert_eq!(screen(&view, cx), Screen::Galleries);
    let titles: Vec<_> = view.read_with(cx, |app, _| {
        app.library
            .as_ref()
            .unwrap()
            .galleries()
            .unwrap()
            .into_iter()
            .map(|g| g.title)
            .collect()
    });
    assert_eq!(titles, ["alpha"]);
}

#[gpui_kit::test]
fn key_with_plain_library_shows_notice(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("STILLROOM_KEY", K1)]),
    );
    assert_eq!(
        view.read_with(cx, |app, _| app.notice.clone()).as_deref(),
        Some(KEY_UNUSED)
    );
    view.update(cx, StillroomApp::dismiss_notice);
    assert!(view.read_with(cx, |app, _| app.notice.is_none()));
}

#[gpui_kit::test]
fn first_run_asks_for_folder(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let e = env(d.path(), &[]);
    let (view, cx) = start(cx, e.clone());
    let suggestion = d.path().join("Pictures/Stillroom");
    assert_eq!(screen(&view, cx), Screen::ChooseFolder { suggestion });

    // through the real button, so the screen renders and is wired
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("choose-folder", cx);
    });
    let picked = data.clone();
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.directories && !options.files, "folders only");
        Some(vec![picked])
    });
    cx.run_until_parked();
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert_eq!(stillroom_core::paths::remembered_data_dir(&|k: &str| e(k)), Some(data));
}

#[gpui_kit::test]
fn key_needed_screen_writes_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 2)]);
    let before = snapshot(&data);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    assert_eq!(
        screen(&view, cx),
        Screen::KeyNeeded {
            data_dir: data.clone(),
            state: KeyState::Missing,
            after_lock: false
        }
    );
    cx.update(gpui_kit::Window::render_frame);
    // the first visit's button says what it does: Open, not "Try again" before anything was tried (review 2026-12-02)
    let label = cx.update(|window, _| window.find("try-again").label().map(str::to_string));
    assert_eq!(label.as_deref(), Some("Open"));
    // a wrong typed key is refused and still writes nothing
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| {
            i.set_value("/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=", window, cx);
        });
        app.try_again(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        screen(&view, cx),
        Screen::KeyNeeded {
            data_dir: data.clone(),
            state: KeyState::Wrong,
            after_lock: false
        }
    );
    assert_eq!(
        view.read_with(cx, |app, _| app.key_message.clone()).as_deref(),
        Some(stillroom_app::app::WRONG_KEY),
        "the typed key is the one that's wrong, not one Stillroom found"
    );
    assert_eq!(
        snapshot(&data),
        before,
        "nothing written, not even prefs.json or the index"
    );
    assert!(!d.path().join("config").exists(), "a locked library isn't remembered");

    // the right key opens it
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.try_again(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert!(
        view.read_with(cx, |app, cx| app.key_input().read(cx).value().is_empty()),
        "the typed key is cleared"
    );
}

#[gpui_kit::test]
fn wrong_key_is_not_saved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| {
            i.set_value("/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=", window, cx);
        });
        app.save_in_keychain(window, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |app, _| {
        assert_eq!(app.key_message.as_deref(), Some(stillroom_app::app::WRONG_KEY));
        assert!(matches!(app.screen, Screen::KeyNeeded { .. }));
    });
}

#[gpui_kit::test]
fn unplugged_is_reported(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let gone = d.path().join("usb/images");
    std::fs::write(
        data.join("settings.json"),
        format!(r#"{{"imagesDir":"{}"}}"#, gone.display()),
    )
    .unwrap();
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    assert_eq!(
        screen(&view, cx),
        Screen::Problem(format!(
            "The pictures folder {} isn't there. Is the drive plugged in?",
            gone.display()
        ))
    );
    assert!(!gone.exists() && !d.path().join("usb").exists(), "never created");
}

/// Another Stillroom process holds the library: this window says so and runs no engine on it; once it's let go,
/// opening again works, and reopening the same library in one window doesn't trip over its own lock.
#[gpui_kit::test]
fn library_held_elsewhere_is_refused(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let held = stillroom_app::instance::lock_library(&data).unwrap().unwrap();
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    assert_eq!(
        screen(&view, cx),
        Screen::Problem(stillroom_app::instance::LIBRARY_BUSY.into())
    );
    assert!(view.read_with(cx, |app, _| app.library.is_none() && app.downloads.is_none()));
    drop(held);
    view.update(cx, |app, cx| app.open(data.clone(), cx));
    cx.run_until_parked();
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert!(stillroom_app::instance::library_busy(&data), "held while open");
    view.update(cx, |app, cx| app.open(data.clone(), cx));
    cx.run_until_parked();
    assert_eq!(
        screen(&view, cx),
        Screen::Galleries,
        "reopening isn't blocked by itself"
    );
}

#[gpui_kit::test]
fn missing_folder_is_reported(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let x = d.path().join("x");
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", x.to_str().unwrap())]));
    assert_eq!(
        screen(&view, cx),
        Screen::Problem(format!(
            "The library folder {} isn't there. Is the drive plugged in?",
            x.display()
        ))
    );
    assert!(!x.exists());
}

fn library_dir(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    view.read_with(cx, |app, _| app.library.as_ref().map(|l| l.paths().data_dir.clone()))
}

/// Two opens in a row: the last one asked for wins, whichever finishes last, and its sync is the one that ends `busy`.
#[gpui_kit::test(iterations = 20)]
fn overlapping_opens_keep_the_last(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let a = common::library(&d.path().join("a"), None, &[("alpha", 30)]);
    let b = common::library(&d.path().join("b"), None, &[("beta", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", a.to_str().unwrap())]));
    assert_eq!(library_dir(&view, cx), Some(a.clone()));
    view.update(cx, |app, cx| {
        app.open(a.clone(), cx);
        app.open(b.clone(), cx);
    });
    cx.run_until_parked();
    assert_eq!(library_dir(&view, cx), Some(b.clone()));
    assert!(!view.read_with(cx, |app, _| app.busy));
    let e = env(d.path(), &[]);
    assert_eq!(
        stillroom_core::paths::remembered_data_dir(&|k: &str| e(k)),
        Some(b.clone()),
        "a stale open never overwrites the remembered folder"
    );
    // and the other way round
    view.update(cx, |app, cx| {
        app.open(b.clone(), cx);
        app.open(d.path().join("gone"), cx);
    });
    cx.run_until_parked();
    assert!(matches!(screen(&view, cx), Screen::Problem(_)));
}

/// After a failed open the sidebar is gone: nothing leads back to the old library.
#[gpui_kit::test]
fn failed_open_forgets_the_old_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let a = common::library(&d.path().join("a"), None, &[("alpha", 1)]);
    let locked = common::library(&d.path().join("k"), Some(K1), &[("beta", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", a.to_str().unwrap())]));
    assert!(library_dir(&view, cx).is_some());
    view.update(cx, |app, cx| app.open(locked.clone(), cx));
    cx.run_until_parked();
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    assert_eq!(library_dir(&view, cx), None, "Locked forgets it");

    view.update(cx, |app, cx| app.open(a.clone(), cx));
    cx.run_until_parked();
    view.update(cx, |app, cx| app.open(d.path().join("gone"), cx));
    cx.run_until_parked();
    assert!(matches!(screen(&view, cx), Screen::Problem(_)));
    assert_eq!(library_dir(&view, cx), None, "any other error forgets it");
}

/// **Open** on Key needed shows it is working while it runs: the button spins while the typed text is worked out
/// (it may be a passphrase, which takes about half a second), then Opening… while the library opens.
#[gpui_kit::test]
fn opening_shows_from_key_needed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    cx.update(gpui_kit::Window::render_frame);
    assert!(cx.debug_bounds("opening").is_none());
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.try_again(window, cx);
    });
    cx.update(gpui_kit::Window::render_frame);
    assert!(
        view.read_with(cx, |app, _| app.unlocking) || cx.debug_bounds("opening").is_some(),
        "Open spins, or Opening… is up"
    );
    cx.run_until_parked();
    cx.update(gpui_kit::Window::render_frame);
    assert!(cx.debug_bounds("opening").is_none());
}

/// The app's save replaces only its own keys: the engine's slow-downs in `prefs.json` survive it, sealed too.
#[test]
fn app_prefs_keep_sites() {
    use stillroom_app::prefs::{HideKey, Prefs};
    use stillroom_core::download::pace::{load_own_pace, save_own_pace};
    use stillroom_core::download::settings::AutoPace;
    use stillroom_core::key::Key;
    use stillroom_core::library::OpenLibrary;
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let data = common::library(d.path(), k, &[("alpha", 1)]);
        let lib = OpenLibrary::open(data, &|_: &str| None, k.map(|k| Key::parse(k).unwrap())).unwrap();
        let slow = AutoPace {
            page_delay_ms: Some(2000),
            ..AutoPace::default()
        };
        save_own_pace(&lib, "a.com", Some(&slow)).unwrap();
        let prefs = Prefs {
            blur: true,
            hide_key: HideKey::F9,
            ..Prefs::default()
        };
        prefs.save(&lib).unwrap();
        assert_eq!(load_own_pace(&lib).get("a.com"), Some(&slow), "{k:?}");
        assert_eq!(Prefs::load(&lib), prefs);
    }
}

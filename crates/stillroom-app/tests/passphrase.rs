//! A passphrase in the window: it opens the library from Key needed and after an auto-lock (a typed source, so the
//! environment stays unread), and Settings › Security sets, changes and removes it.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use stillroom_app::app::{
    Env, PASSPHRASE_PLACEHOLDER, RECOVERY_PLACEHOLDER, Screen, StillroomApp, WRONG_KEY_OR_PASSPHRASE,
};
use stillroom_app::screens::{KEY_LEAD, RECOVERY_LEAD};
use stillroom_app::security_settings::{MISMATCH, SHORT};
use stillroom_core::key::Key;
use stillroom_core::passphrase::{FILE, Params, PassError, set, unlock};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const OTHER: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const PASS: &str = "a passphrase I remember";
const FAST: Params = Params { m_kib: 64, t: 1, p: 1 };

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn file(data: &Path) -> PathBuf {
    data.join("stillroom").join(FILE)
}

fn type_into_key_field(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, text: &str) {
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
    });
}

fn opened(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |app, _| app.library.is_some() && app.screen == Screen::Galleries)
}

#[gpui_kit::test]
fn unlock_with_passphrase(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 2)]);
    set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    // STILLROOM_KEY holds the right key, but once armed (after the lock) every read of it is counted
    let inner = env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]);
    let (armed, reads) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    let (a, r) = (armed.clone(), reads.clone());
    let watched: Env = Arc::new(move |k: &str| {
        if k == "STILLROOM_KEY" && a.load(Ordering::SeqCst) {
            r.fetch_add(1, Ordering::SeqCst);
        }
        inner(k)
    });
    let (view, cx) = start(cx, watched);
    frames(cx);
    assert!(
        matches!(view.read_with(cx, |a, _| a.screen.clone()), Screen::KeyNeeded { .. }),
        "no key found: Key needed"
    );
    cx.update(|window, _| {
        assert_eq!(window.find("key-field").label(), Some(PASSPHRASE_PLACEHOLDER));
        assert_eq!(PASSPHRASE_PLACEHOLDER, "Passphrase");
    });

    // wrong: one message for a wrong passphrase and a wrong key alike, and the field made anew each time
    for wrong in ["not the passphrase", OTHER] {
        let before = view.read_with(cx, |app, _| app.key_input().entity_id());
        type_into_key_field(&view, cx, wrong);
        cx.update(|window, cx| window.click("try-again", cx));
        frames(cx);
        assert!(!opened(&view, cx));
        view.read_with(cx, |app, cx| {
            assert_eq!(app.key_message.as_deref(), Some(WRONG_KEY_OR_PASSPHRASE), "{wrong}");
            assert_ne!(app.key_input().entity_id(), before, "the field is made anew");
            assert!(app.key_input().read(cx).value().is_empty());
            assert!(!app.unlocking, "the spinner stops");
        });
    }

    type_into_key_field(&view, cx, PASS);
    cx.update(|window, cx| window.click("try-again", cx));
    frames(cx);
    assert!(opened(&view, cx), "the passphrase opens the library");

    // after an auto-lock the passphrase opens it again, and the environment isn't read
    view.update(cx, StillroomApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.after_lock()));
    armed.store(true, Ordering::SeqCst);
    type_into_key_field(&view, cx, PASS);
    cx.update(|window, cx| window.click("unlock-typed", cx));
    frames(cx);
    assert!(opened(&view, cx), "unlocked with the passphrase");
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "STILLROOM_KEY was never read after the lock"
    );
    // the key itself still opens it too
    view.update(cx, StillroomApp::lock);
    frames(cx);
    type_into_key_field(&view, cx, K1);
    cx.update(|window, cx| window.click("unlock-typed", cx));
    frames(cx);
    assert!(opened(&view, cx), "the key still opens it");
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

/// The app on a keyed library opened with `STILLROOM_KEY`, on Settings.
fn on_settings<'a>(
    cx: &'a mut TestAppContext,
    d: &Path,
    key: Option<&str>,
) -> (PathBuf, Entity<StillroomApp>, &'a mut VisualTestContext) {
    let data = common::library(d, key, &[("alpha", 1)]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap().to_string())];
    if let Some(k) = key {
        vars.push(("STILLROOM_KEY", k.to_string()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (view, cx) = start(cx, env(d, &vars));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()));
    // tall enough that Security and its dialog are on screen without scrolling
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2400.)));
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-security", cx));
    frames(cx);
    (data, view, cx)
}

/// Types `text` into the field with this id, as a person would: a click to focus it, then the keys.
fn type_into(cx: &mut VisualTestContext, id: &'static str, text: &str) {
    cx.update(|window, cx| window.click(id, cx));
    cx.run_until_parked();
    cx.simulate_input(text);
}

fn dialog(cx: &mut VisualTestContext, new: &str, again: &str) {
    type_into(cx, "passphrase-new", new);
    type_into(cx, "passphrase-again", again);
    cx.update(|window, cx| window.click("passphrase-save", cx));
    frames(cx);
}

fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|window, _| {
        window.try_find("passphrase-message").is_some()
            && gpui_kit::base::test_support::texts(window)
                .iter()
                .any(|t| t.text() == text)
    })
}

#[gpui_kit::test]
fn passphrase_settings_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, _view, cx) = on_settings(cx, d.path(), Some(K1));
    cx.update(|window, _| {
        assert!(window.try_find("passphrase-change").is_none(), "none set yet");
    });

    // set: typed twice; a mismatch or a short one is refused and writes nothing
    cx.update(|window, cx| window.click("passphrase-set", cx));
    frames(cx);
    dialog(cx, "0123456789ab", "x");
    assert!(says(cx, MISMATCH));
    dialog(cx, "short", "short");
    assert!(says(cx, SHORT));
    assert!(!file(&data).exists());
    dialog(cx, "0123456789ab", "0123456789ab");
    assert!(file(&data).exists(), "set");
    assert!(unlock(&data, "0123456789ab").is_ok());
    cx.update(|window, _| {
        assert!(window.try_find("passphrase-dialog").is_none(), "the dialog closes");
        assert!(window.try_find("passphrase-change").is_some() && window.try_find("passphrase-remove").is_some());
    });

    // change: the new one opens it, the old one no longer does
    cx.update(|window, cx| window.click("passphrase-change", cx));
    frames(cx);
    // typed one key at a time, so short: the test types slowly
    dialog(cx, "a newer one!", "a newer one!");
    assert!(unlock(&data, "a newer one!").is_ok());
    assert_eq!(unlock(&data, "0123456789ab").err(), Some(PassError::Wrong));

    // remove: asks once, then the file is gone
    cx.update(|window, cx| window.click("passphrase-remove", cx));
    frames(cx);
    assert!(file(&data).exists(), "the question first");
    cx.update(|window, cx| window.click("passphrase-remove-confirm", cx));
    frames(cx);
    assert!(!file(&data).exists(), "removed");
    cx.update(|window, _| assert!(window.try_find("passphrase-set").is_some()));
}

#[gpui_kit::test]
fn security_section_only_when_encrypted(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_data, _view, cx) = on_settings(cx, d.path(), None);
    cx.update(|window, _| {
        for id in [
            "passphrase-set",
            "passphrase-change",
            "passphrase-remove",
            "row-Passphrase",
        ] {
            assert!(window.try_find(id).is_none(), "{id} on a plain library");
        }
    });
}

#[gpui_kit::test]
fn security_section_shown_when_encrypted(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_data, _view, cx) = on_settings(cx, d.path(), Some(K1));
    cx.update(|window, _| assert!(window.try_find("passphrase-set").is_some()));
}

fn shows(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .any(|t| t.text() == text)
    })
}

/// Opened with the passphrase and no key anywhere else: Remove is refused (it would be the only way in) until the
/// key is saved in the keychain (or, here, a `.env`).
#[gpui_kit::test]
fn remove_refused_when_passphrase_is_the_only_way(cx: &mut TestAppContext) {
    use stillroom_app::security_settings::ONLY_WAY;
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    type_into_key_field(&view, cx, PASS);
    cx.update(|window, cx| window.click("try-again", cx));
    frames(cx);
    assert!(opened(&view, cx));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2400.)));
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-security", cx));
    frames(cx);
    cx.update(|window, cx| window.click("passphrase-remove", cx));
    frames(cx);
    assert!(shows(cx, ONLY_WAY), "says the passphrase is the only way in");
    cx.update(|window, cx| window.click("passphrase-remove-confirm", cx));
    frames(cx);
    assert!(file(&data).exists(), "Remove refused while it is the only way in");
    assert!(
        cx.update(|window, _| window.try_find("passphrase-show-key").is_none()),
        "the key is shown only behind the passphrase (Show the recovery key…)"
    );

    // (the test platform's keychain takes nothing, so the key goes into the `.env` instead, as an owner might)
    assert!(cx.update(|window, _| window.try_find("passphrase-save-keychain").is_some()));
    std::fs::write(d.path().join("empty.env"), format!("STILLROOM_KEY={K1}\n")).unwrap();
    cx.update(|window, cx| window.click("passphrase-cancel", cx));
    frames(cx);
    cx.update(|window, cx| window.click("passphrase-remove", cx));
    frames(cx);
    assert!(
        cx.update(|window, _| window.try_find("passphrase-save-keychain").is_none()),
        "the dialog looked again and found the key in the .env"
    );
    cx.update(|window, cx| window.click("passphrase-remove-confirm", cx));
    frames(cx);
    assert!(!file(&data).exists(), "removed once another way in exists");
}

/// The app on Key needed for a keyed library (`pass`: with a passphrase), no key anywhere Stillroom looks.
fn key_needed<'a>(
    cx: &'a mut TestAppContext,
    d: &Path,
    pass: bool,
) -> (PathBuf, Entity<StillroomApp>, &'a mut VisualTestContext) {
    let data = common::library(d, Some(K1), &[("alpha", 1)]);
    if pass {
        set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    }
    let (view, cx) = start(cx, env(d, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    (data, view, cx)
}

/// The switch under the key field, by its name.
fn link(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find("key-use-recovery")
            .and_then(|e| e.label().map(str::to_string))
    })
}

fn field_label(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| {
        let f = window.find("key-field");
        assert_eq!(f.label(), f.placeholder(), "named as it reads");
        f.label().map(str::to_string)
    })
}

/// A library with a passphrase: Key needed asks for it by name, and the link offers the recovery key
/// (ADR 0016, amended 2026-12-22).
#[gpui_kit::test]
fn key_needed_says_passphrase(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_data, _view, cx) = key_needed(cx, d.path(), true);
    assert_eq!(field_label(cx).as_deref(), Some(PASSPHRASE_PLACEHOLDER));
    assert!(shows(cx, KEY_LEAD));
    assert_eq!(link(cx).as_deref(), Some("Use the recovery key"));
}

/// **Use the recovery key** switches the same field (made anew) to ask for the recovery key, and back; either way it
/// takes either. After a lock the Locked card has the same link.
#[gpui_kit::test]
fn recovery_key_link_switches_field(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_data, view, cx) = key_needed(cx, d.path(), true);
    let before = view.read_with(cx, |app, _| app.key_input().entity_id());
    type_into_key_field(&view, cx, "half typed");
    cx.update(|window, cx| window.click("key-use-recovery", cx));
    frames(cx);
    assert_eq!(field_label(cx).as_deref(), Some(RECOVERY_PLACEHOLDER));
    assert!(shows(cx, RECOVERY_LEAD));
    assert_eq!(link(cx).as_deref(), Some("Use the passphrase"));
    view.read_with(cx, |app, cx| {
        assert_ne!(app.key_input().entity_id(), before, "the field made anew");
        assert!(app.key_input().read(cx).value().is_empty());
    });
    cx.update(|window, cx| window.click("key-use-recovery", cx));
    frames(cx);
    assert_eq!(field_label(cx).as_deref(), Some(PASSPHRASE_PLACEHOLDER));
    // the recovery key in the passphrase's field opens it too: one field, one answer
    type_into_key_field(&view, cx, K1);
    cx.update(|window, cx| window.click("try-again", cx));
    frames(cx);
    assert!(opened(&view, cx));
    view.update(cx, StillroomApp::lock);
    frames(cx);
    assert_eq!(
        field_label(cx).as_deref(),
        Some(PASSPHRASE_PLACEHOLDER),
        "the lock asks for it first"
    );
    cx.update(|window, cx| window.click("key-use-recovery", cx));
    frames(cx);
    assert_eq!(field_label(cx).as_deref(), Some(RECOVERY_PLACEHOLDER));
    type_into_key_field(&view, cx, K1);
    cx.update(|window, cx| window.click("unlock-typed", cx));
    frames(cx);
    assert!(opened(&view, cx));
}

/// A library with no passphrase (made before M34, or its passphrase removed) asks for the recovery key, with no
/// link: "library key" is gone.
#[gpui_kit::test]
fn old_library_says_recovery_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_data, view, cx) = key_needed(cx, d.path(), false);
    assert_eq!(field_label(cx).as_deref(), Some(RECOVERY_PLACEHOLDER));
    assert!(shows(cx, RECOVERY_LEAD));
    assert!(cx.update(|window, _| window.try_find("key-use-recovery").is_none()));
    let painted = cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
    });
    assert!(!painted.contains("library key"), "{painted}");
    type_into_key_field(&view, cx, K1);
    cx.update(|window, cx| window.click("try-again", cx));
    frames(cx);
    assert!(opened(&view, cx));
}

/// **Show the recovery key…** asks for the passphrase first: a wrong one shows nothing; the right one shows the key,
/// and Copy puts it on the clipboard.
#[gpui_kit::test]
fn show_recovery_key_asks_passphrase(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let (_view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("STILLROOM_KEY", K1)]),
    );
    frames(cx);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2400.)));
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-security", cx));
    frames(cx);
    let key_shown = |cx: &mut VisualTestContext| cx.update(|window, _| window.try_find("recovery-key-text").is_some());
    cx.update(|window, cx| window.click("recovery-show", cx));
    frames(cx);
    assert!(!key_shown(cx), "nothing before the passphrase");
    type_into(cx, "recovery-pass", "not the passphrase");
    cx.update(|window, cx| window.click("recovery-show-confirm", cx));
    frames(cx);
    assert!(shows(cx, stillroom_app::security_settings::SHOW_WRONG));
    assert!(!key_shown(cx));
    type_into(cx, "recovery-pass", PASS);
    cx.update(|window, cx| window.click("recovery-show-confirm", cx));
    frames(cx);
    assert!(key_shown(cx), "the recovery key shown");
    cx.update(|window, cx| window.click("recovery-copy", cx));
    frames(cx);
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .as_deref(),
        Some(K1)
    );
    cx.update(|window, cx| window.click("passphrase-cancel", cx));
    frames(cx);
    assert!(!key_shown(cx), "let go on Close");
}

/// The Security page reads `passphrase.json` each time it opens: a restore on the Backup page can bring one back.
#[gpui_kit::test]
fn security_reads_passphrase_on_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, _view, cx) = on_settings(cx, d.path(), Some(K1));
    cx.update(|window, _| {
        assert!(window.try_find("passphrase-set").is_some() && window.try_find("passphrase-change").is_none());
        assert!(
            window.try_find("recovery-show").is_none(),
            "no passphrase to show it behind"
        );
    });
    cx.update(|window, cx| window.click("settings-cat-backup", cx));
    frames(cx);
    // as a restore places it (core's `restore_opens_with_passphrase_only`)
    set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    cx.update(|window, cx| window.click("settings-cat-security", cx));
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("passphrase-change").is_some(), "read again on open");
        assert!(window.try_find("recovery-show").is_some());
    });
}

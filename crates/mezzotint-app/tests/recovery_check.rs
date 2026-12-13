//! Try the recovery key (M46 decision 9): Galleries asks a week after Encrypt or Rotate (or at once for a library
//! encrypted before), the dialog tells a right recovery key or passphrase from a wrong one, and nothing about the
//! library changes but when to ask again.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{Env, MemoryKeychain, MezzotintApp, Screen};
use mezzotint_app::prefs::RecoveryCheck;
use mezzotint_app::recovery_check::{
    AFTER_CONVERSION_MS, AFTER_DISMISS_MS, RIGHT_KEY, RIGHT_PASSPHRASE, RecoveryDialog, Tried, WRONG, due, try_text,
};
use mezzotint_core::key::Key;
use mezzotint_core::passphrase::{self, Params};
use mezzotint_core::stored::{read_stored, write_stored};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const OTHER: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const PASS: &str = "a passphrase I remember";
const FAST: Params = Params { m_kib: 64, t: 1, p: 1 };
const DAY: u64 = 24 * 60 * 60 * 1000;

fn now() -> u64 {
    mezzotint_app::undo::now_ms()
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn drawn(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn shows(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .any(|t| t.text() == text)
    })
}

fn prefs_file(data: &Path) -> PathBuf {
    data.join("mezzotint/prefs.json")
}

/// `prefs.json`'s `security.recoveryCheck` as on disk.
fn on_disk(data: &Path) -> serde_json::Value {
    let raw = read_stored(&prefs_file(data), Some(&Key::parse(K1).unwrap())).unwrap();
    serde_json::from_slice::<serde_json::Value>(&raw).unwrap()["security"]["recoveryCheck"].clone()
}

fn check(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<RecoveryCheck> {
    view.read_with(cx, |app, _| app.prefs.security.recovery_check)
}

fn vars(d: &Path, data: &Path, key: bool) -> Env {
    let mut v = vec![("DATA_DIR", data.to_str().unwrap())];
    if key {
        v.push(("MEZZOTINT_KEY", K1));
    }
    env(d, &v)
}

/// The window on `data` (keyed with K1 when `key`), on Galleries.
fn open<'a>(
    cx: &'a mut TestAppContext,
    d: &Path,
    data: &Path,
    key: bool,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, vars(d, data, key));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2850.)));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some() && app.screen == Screen::Galleries));
    (view, cx)
}

fn dialog(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Entity<RecoveryDialog>> {
    view.read_with(cx, |app, _| app.recovery.as_ref().map(|(d, _)| d.clone()))
}

/// Types `text` into the open dialog's field and presses **Try**.
fn try_typed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, text: &str) {
    let d = dialog(view, cx).expect("the dialog is open");
    d.update_in(cx, |d, window, cx| {
        d.field.update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
    });
    frames(cx);
    click(cx, "recovery-try-go");
}

fn tried(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Tried> {
    let d = dialog(view, cx)?;
    d.read_with(cx, |d, _| d.tried)
}

fn to_security(cx: &mut VisualTestContext) {
    click(cx, "nav-settings");
    click(cx, "settings-cat-security");
}

#[test]
fn due_table() {
    let rc = |due_ms, done_ms| RecoveryCheck { due_ms, done_ms };
    let t = 1_000_000;
    for (check, encrypted, want) in [
        (None, true, true),
        (None, false, false),
        (Some(rc(Some(t), None)), true, true),
        (Some(rc(Some(t - 1), None)), true, true),
        (Some(rc(Some(t + 1), None)), true, false),
        (Some(rc(None, None)), true, true),
        (Some(rc(Some(t - 1), Some(5))), true, false),
        (Some(rc(None, Some(5))), true, false),
        (Some(rc(Some(t - 1), None)), false, false),
    ] {
        assert_eq!(
            due(check.as_ref(), encrypted, t),
            want,
            "{check:?} encrypted {encrypted}"
        );
    }
    let after = mezzotint_app::recovery_check::after_conversion(t);
    assert_eq!(after, rc(Some(t + AFTER_CONVERSION_MS), None));
    assert_eq!(AFTER_CONVERSION_MS, 7 * DAY);
    let gone = mezzotint_app::recovery_check::dismissed(Some(rc(Some(t), None)), t);
    assert_eq!(gone, rc(Some(t + AFTER_DISMISS_MS), None));
    assert_eq!(AFTER_DISMISS_MS, 30 * DAY);
    let ok = mezzotint_app::recovery_check::passed(Some(rc(Some(t), None)), t + 3);
    assert_eq!(ok, rc(Some(t), Some(t + 3)));
}

/// `try_text` reads and answers: the key, the passphrase, anything else wrong; nothing on disk changes.
#[test]
fn try_text_reads_only() {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let z = |s: &str| Zeroizing::new(s.to_string());
    assert_eq!(try_text(&data, z(K1)), Tried::Key);
    assert_eq!(
        try_text(&data, z(&format!("  {K1}\n"))),
        Tried::Key,
        "trimmed like Key needed"
    );
    assert_eq!(try_text(&data, z(PASS)), Tried::Wrong, "no passphrase set");
    passphrase::set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let before = std::fs::read(data.join("mezzotint").join(passphrase::FILE)).unwrap();
    assert_eq!(try_text(&data, z(PASS)), Tried::Passphrase);
    assert_eq!(try_text(&data, z(OTHER)), Tried::Wrong);
    assert_eq!(try_text(&data, z("not the passphrase")), Tried::Wrong);
    assert_eq!(try_text(&data, z("")), Tried::Wrong);
    assert_eq!(
        std::fs::read(data.join("mezzotint").join(passphrase::FILE)).unwrap(),
        before
    );
}

/// A record due in a week: no banner yet; once its time has come, the banner.
#[gpui_kit::test]
fn banner_after_a_week(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let raw = serde_json::json!({ "welcomed": true, "security": { "recoveryCheck": { "dueMs": now() + 7 * DAY } } });
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    write_stored(
        &prefs_file(&data),
        raw.to_string().as_bytes(),
        Some(&Key::parse(K1).unwrap()),
    )
    .unwrap();
    let (view, cx) = open(cx, d.path(), &data, true);
    assert!(!drawn(cx, "recovery-banner"), "not due for a week");
    view.update(cx, |app, cx| {
        app.prefs.security.recovery_check = Some(RecoveryCheck {
            due_ms: Some(now() - 1),
            done_ms: None,
        });
        cx.notify();
    });
    frames(cx);
    assert!(drawn(cx, "recovery-banner"), "due: the banner");
    // no passphrase to forget: the words don't name one
    assert!(shows(cx, mezzotint_app::recovery_check::BANNER_NO_PASSPHRASE));
    assert!(!shows(cx, mezzotint_app::recovery_check::BANNER));
    // only on Galleries
    click(cx, "nav-starred");
    assert!(!drawn(cx, "recovery-banner"));
}

/// A library encrypted before M46 has no record: it is asked once, now.
#[gpui_kit::test]
fn banner_for_library_encrypted_before(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &data, true);
    assert_eq!(check(&view, cx), None);
    assert!(drawn(cx, "recovery-banner"));
    assert!(drawn(cx, "recovery-banner-try") && drawn(cx, "recovery-banner-dismiss"));
    assert!(!prefs_file(&data).exists(), "showing it writes nothing");
}

/// A plain library never sees it: no banner, no Settings row, no dialog.
#[gpui_kit::test]
fn no_banner_for_plain_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &data, false);
    assert!(!drawn(cx, "recovery-banner"));
    to_security(cx);
    assert!(
        !drawn(cx, "recovery-try"),
        "no Try the recovery key… for a plain library"
    );
    view.update_in(cx, MezzotintApp::open_recovery_check);
    frames(cx);
    assert!(dialog(&view, cx).is_none());
}

/// The recovery key from the banner: right, noted on disk, and the banner goes for good.
#[gpui_kit::test]
fn right_key_passes_and_banner_goes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &data, true);
    click(cx, "recovery-banner-try");
    assert!(drawn(cx, "recovery-try-dialog"));
    // the crawler sees it, so Esc's unwinding is checked over it
    let place = view.read_with(cx, mezzotint_app::qa::walk::place);
    assert!(place.overlays.contains(&"recovery-check"), "{place:?}");
    let before = now();
    try_typed(&view, cx, K1);
    assert_eq!(tried(&view, cx), Some(Tried::Key));
    assert!(drawn(cx, "recovery-try-right"));
    assert!(shows(cx, RIGHT_KEY));
    let done = check(&view, cx).and_then(|c| c.done_ms).expect("doneMs set");
    assert!(done >= before);
    assert_eq!(on_disk(&data)["doneMs"], done);
    click(cx, "recovery-try-close");
    assert!(dialog(&view, cx).is_none());
    assert!(!drawn(cx, "recovery-banner"), "gone for good");
}

/// The passphrase passes too, from Settings › Security.
#[gpui_kit::test]
fn right_passphrase_passes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    passphrase::set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let (view, cx) = open(cx, d.path(), &data, true);
    to_security(cx);
    assert!(drawn(cx, "recovery-show"), "under Show the recovery key…");
    click(cx, "recovery-try");
    try_typed(&view, cx, PASS);
    assert_eq!(tried(&view, cx), Some(Tried::Passphrase));
    assert!(shows(cx, RIGHT_PASSPHRASE));
    assert!(check(&view, cx).and_then(|c| c.done_ms).is_some());
    click(cx, "nav-galleries");
    assert!(!drawn(cx, "recovery-banner"));
}

/// Wrong text says so and changes nothing: `key-check`, `passphrase.json` and `prefs.json` keep their bytes.
#[gpui_kit::test]
fn wrong_text_says_so_and_changes_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    passphrase::set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let raw = serde_json::json!({ "welcomed": true, "security": { "recoveryCheck": { "dueMs": now() - 1 } } });
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    write_stored(
        &prefs_file(&data),
        raw.to_string().as_bytes(),
        Some(&Key::parse(K1).unwrap()),
    )
    .unwrap();
    let files = [
        data.join("key-check"),
        data.join("mezzotint").join(passphrase::FILE),
        prefs_file(&data),
    ];
    let bytes = |files: &[PathBuf]| files.iter().map(|f| std::fs::read(f).unwrap()).collect::<Vec<_>>();
    let before = bytes(&files);
    let (view, cx) = open(cx, d.path(), &data, true);
    // a library with a passphrase: the banner names it
    assert!(shows(cx, mezzotint_app::recovery_check::BANNER));
    click(cx, "recovery-banner-try");
    for wrong in [OTHER, "not the passphrase", "a passphrase I forgot"] {
        try_typed(&view, cx, wrong);
        assert_eq!(tried(&view, cx), Some(Tried::Wrong), "{wrong}");
        assert!(drawn(cx, "recovery-try-wrong"));
        assert!(shows(cx, WRONG));
    }
    assert_eq!(bytes(&files), before, "nothing on disk changed");
    assert_eq!(check(&view, cx).and_then(|c| c.done_ms), None);
    click(cx, "recovery-try-close");
    assert!(drawn(cx, "recovery-banner"), "still asking");
}

/// **Dismiss** asks again in 30 days.
#[gpui_kit::test]
fn dismiss_asks_again_in_30_days(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &data, true);
    let before = now();
    click(cx, "recovery-banner-dismiss");
    let after = now();
    assert!(!drawn(cx, "recovery-banner"));
    let c = check(&view, cx).unwrap();
    let due_ms = c.due_ms.unwrap();
    assert!((before + 30 * DAY..=after + 30 * DAY).contains(&due_ms));
    assert_eq!(c.done_ms, None);
    assert_eq!(on_disk(&data)["dueMs"], due_ms);
    assert!(on_disk(&data)["doneMs"].is_null());
}

/// The field is made anew after every try: no text, a new entity.
#[gpui_kit::test]
fn field_cleared_after_try(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &data, true);
    click(cx, "recovery-banner-try");
    let field = |cx: &mut VisualTestContext| {
        let d = dialog(&view, cx).unwrap();
        d.read_with(cx, |d, cx| (d.field.entity_id(), d.field.read(cx).value().to_string()))
    };
    for text in ["not the key", K1] {
        let (was, _) = field(cx);
        try_typed(&view, cx, text);
        let (now, value) = field(cx);
        assert_ne!(now, was, "made anew");
        assert!(value.is_empty(), "nothing typed is kept");
    }
}

/// A lock and the cover close the dialog, and neither lets it open.
#[gpui_kit::test]
fn dialog_closes_at_lock_and_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &data, true);
    click(cx, "recovery-banner-try");
    assert!(dialog(&view, cx).is_some());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(dialog(&view, cx).is_none(), "the cover closes it");
    assert!(!drawn(cx, "recovery-banner"), "no banner under the cover");
    view.update_in(cx, MezzotintApp::open_recovery_check);
    assert!(dialog(&view, cx).is_none(), "and none opens under it");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    click(cx, "recovery-banner-try");
    assert!(dialog(&view, cx).is_some());
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(dialog(&view, cx).is_none(), "a lock closes it");
    assert!(!drawn(cx, "recovery-try-dialog"));
    view.update_in(cx, MezzotintApp::open_recovery_check);
    assert!(dialog(&view, cx).is_none(), "and none opens while locked");
}

/// The memory keychain in place of the test platform's (which keeps nothing).
fn keychain(cx: &mut TestAppContext) {
    let m = MemoryKeychain::default();
    cx.update(|cx| cx.set_global(m));
}

/// A Rotate asks again a week after, even when the old key's check had passed.
#[gpui_kit::test]
fn rotate_sets_due_again(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let raw = serde_json::json!({ "welcomed": true, "security": { "recoveryCheck": { "dueMs": 5, "doneMs": 6 } } });
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    write_stored(
        &prefs_file(&data),
        raw.to_string().as_bytes(),
        Some(&Key::parse(K1).unwrap()),
    )
    .unwrap();
    keychain(cx);
    let (view, cx) = open(cx, d.path(), &data, true);
    assert!(!drawn(cx, "recovery-banner"), "passed before");
    to_security(cx);
    click(cx, "convert-rotate");
    let dialog = cx.update(|_, cx| {
        cx.global::<mezzotint_app::converting::LastDialog>()
            .0
            .upgrade()
            .unwrap()
    });
    let key = cx.update(|_, cx| dialog.read(cx).key_shown()).unwrap().to_string();
    click(cx, "convert-next");
    click(cx, "convert-copy");
    let before = now();
    click(cx, "convert-start");
    frames(cx);
    let after = now();
    assert!(view.read_with(cx, |app, _| app.library.is_some() && app.screen == Screen::Galleries));
    assert!(passphrase::opens(&data, Some(&Key::parse(&key).unwrap())), "rotated");
    let c = check(&view, cx).unwrap();
    assert_eq!(c.done_ms, None, "the new key wasn't tried yet");
    let due_ms = c.due_ms.unwrap();
    assert!((before + 7 * DAY..=after + 7 * DAY).contains(&due_ms));
    // sealed with the new key now
    let raw = read_stored(&prefs_file(&data), Some(&Key::parse(&key).unwrap())).unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(raw["security"]["recoveryCheck"]["dueMs"], due_ms);
    assert!(!drawn(cx, "recovery-banner"), "not for a week");
}

/// An Encrypt asks a week after too: the open it ends with records the check due, sealed with the new key.
#[gpui_kit::test]
fn encrypt_sets_due_in_a_week(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    keychain(cx);
    let (view, cx) = open(cx, d.path(), &data, false);
    assert_eq!(check(&view, cx), None, "a plain library has no record");
    to_security(cx);
    click(cx, "convert-encrypt");
    let dialog = cx.update(|_, cx| {
        cx.global::<mezzotint_app::converting::LastDialog>()
            .0
            .upgrade()
            .unwrap()
    });
    let key = cx.update(|_, cx| dialog.read(cx).key_shown()).unwrap().to_string();
    dialog.update_in(cx, |d, window, cx| {
        d.first.update(cx, |i, cx| i.set_value(PASS.to_string(), window, cx));
        d.again.update(cx, |i, cx| i.set_value(PASS.to_string(), window, cx));
    });
    frames(cx);
    click(cx, "convert-next");
    click(cx, "convert-copy");
    let before = now();
    click(cx, "convert-start");
    frames(cx);
    let after = now();
    assert!(view.read_with(cx, |app, _| app.library.is_some() && app.screen == Screen::Galleries));
    assert!(passphrase::opens(&data, Some(&Key::parse(&key).unwrap())), "encrypted");
    let c = check(&view, cx).unwrap();
    assert_eq!(c.done_ms, None);
    let due_ms = c.due_ms.unwrap();
    assert!((before + 7 * DAY..=after + 7 * DAY).contains(&due_ms));
    let raw = read_stored(&prefs_file(&data), Some(&Key::parse(&key).unwrap())).unwrap();
    let raw: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(raw["security"]["recoveryCheck"]["dueMs"], due_ms);
    assert!(!drawn(cx, "recovery-banner"), "not for a week");
}

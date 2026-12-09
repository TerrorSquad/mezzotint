//! Encrypting a library and changing its key from Settings › Security (ADR 0016): the new key reaches its chosen
//! places before anything converts, the `.env` keeps every other byte, the Converting screen carries on after a quit,
//! and nothing else can act while it runs.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use stillroom_app::app::{Env, MemoryKeychain, Screen, StillroomApp};
use stillroom_app::converting::{
    FAIL_AFTER_BEGIN, KEYCHAIN_FORGETS_MAIN, KEYCHAIN_NOT_MOVED, KEYCHAIN_REFUSES_MAIN, LastDialog, NOT_THE_KEY,
    PASSPHRASE_REFUSES, PAUSE_AFTER_PLACES, PICK_ONE, Phase, SKIP_WARNING, STOP_AT, STOP_BEFORE_PLACES,
    STOP_BETWEEN_PLACES, Step,
};
use stillroom_app::startup::{KEYCHAIN_NEXT_URL, KEYCHAIN_URL};
use stillroom_core::convert::{self, Kind, Progress};
use stillroom_core::key::{Key, KeyState, key_state};
use stillroom_core::passphrase::{self, Params, PassError};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
const K3: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const PASS: &str = "a passphrase I remember";
const NEW_PASS: &str = "the new passphrase";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn k(s: &str) -> Key {
    Key::parse(s).unwrap()
}

fn opened(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |app, _| app.library.is_some() && app.screen == Screen::Galleries)
}

fn phase(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Option<Phase> {
    view.read_with(cx, |app, cx| app.converting.as_ref().map(|c| c.read(cx).phase.clone()))
}

fn type_into(cx: &mut VisualTestContext, id: &'static str, text: &str) {
    cx.update(|window, cx| window.click(id, cx));
    cx.run_until_parked();
    cx.simulate_input(text);
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn shows(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .any(|t| t.text() == text)
    })
}

/// The memory keychain in place of the test platform's (which keeps nothing).
fn keychain(cx: &mut TestAppContext) -> MemoryKeychain {
    let m = MemoryKeychain::default();
    let g = m.clone();
    cx.update(|cx| cx.set_global(g));
    m
}

/// The value of the one entry under `base` (`<base>/<library id>`); the tests' keychains hold one library's.
fn chain_value(m: &MemoryKeychain, base: &str) -> Option<String> {
    let m = m.0.lock().unwrap();
    let mut found = m
        .iter()
        .filter(|(u, _)| u.strip_prefix(base).is_some_and(|r| r.starts_with('/')));
    let v = found.next().map(|(_, b)| String::from_utf8(b.to_vec()).unwrap());
    assert!(found.next().is_none(), "one library's entries under {base}");
    v
}

/// This library's entry under `base` (its id made when it has none).
fn url(base: &str, data: &Path) -> String {
    stillroom_app::startup::keychain_url(base, data, true).unwrap()
}

/// The app on Settings, tall enough that Security and its dialog show without scrolling.
fn on_settings(cx: &mut TestAppContext, vars: Env) -> (Entity<StillroomApp>, &mut VisualTestContext) {
    let (view, cx) = start(cx, vars);
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()));
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2850.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-security");
    (view, cx)
}

/// The dialog last opened.
fn dialog(cx: &mut VisualTestContext) -> Entity<stillroom_app::converting::Dialog> {
    cx.update(|_, cx| cx.global::<LastDialog>().0.upgrade().unwrap())
}

/// Opens the dialog; the new key it shows on its recovery key step (made as it opens, shown only there).
fn open_dialog(cx: &mut VisualTestContext, id: &'static str) -> String {
    click(cx, id);
    let d = dialog(cx);
    cx.update(|_, cx| d.read(cx).key_shown()).unwrap().to_string()
}

/// **Continue**, then on the recovery key step **Copy** (the clipboard holds the key) and **I saved it**. An Encrypt
/// always sets a passphrase: when the test typed none, `PASS` is typed twice first.
fn confirm_and_start(cx: &mut VisualTestContext, key: &str) {
    let d = dialog(cx);
    if cx.update(|_, cx| d.read(cx).kind == Some(Kind::Encrypt) && d.read(cx).first.read(cx).value().is_empty()) {
        type_into(cx, "convert-pass-new", PASS);
        type_into(cx, "convert-pass-again", PASS);
    }
    click(cx, "convert-next");
    assert_eq!(
        cx.update(|_, cx| d.read(cx).step),
        Step::Recovery,
        "on the recovery key step"
    );
    click(cx, "convert-copy");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .as_deref(),
        Some(key),
        "Copy copies the recovery key"
    );
    click(cx, "convert-start");
    frames(cx);
}

fn vars(d: &Path, data: &Path, extra: &[(&str, &str)]) -> Env {
    let mut v = vec![("DATA_DIR", data.to_str().unwrap())];
    v.extend_from_slice(extra);
    env(d, &v)
}

#[gpui_kit::test]
fn encrypt_from_settings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let chain = keychain(cx);
    let (view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    assert!(
        cx.update(|window, _| window.try_find("passphrase-set").is_none()),
        "plain: no passphrase rows"
    );
    let key = open_dialog(cx, "convert-encrypt");
    assert!(
        cx.update(|window, _| window.try_find("convert-env").is_none()),
        "no .env to offer"
    );
    confirm_and_start(cx, &key);
    assert!(opened(&view, cx), "the library opens again");
    assert_eq!(
        key_state(&data, Some(&k(&key))),
        KeyState::Ok,
        "encrypted with the new key"
    );
    assert!(!convert::journal_path(&data).exists());
    assert_eq!(
        chain_value(&chain, KEYCHAIN_URL).as_deref(),
        Some(key.as_str()),
        "the keychain holds it"
    );
    assert_eq!(chain_value(&chain, KEYCHAIN_NEXT_URL), None, "and its -next entry went");
    click(cx, "nav-settings");
    assert!(
        cx.update(
            |window, _| window.try_find("passphrase-change").is_some() && window.try_find("convert-rotate").is_some()
        ),
        "Settings shows the encrypted library's rows, its passphrase set"
    );
    // the clipboard is cleared after a minute
    cx.executor().advance_clock(std::time::Duration::from_secs(61));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .unwrap_or_default(),
        ""
    );
}

#[gpui_kit::test]
fn next_key_written_first(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let chain = keychain(cx);
    let (view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    STOP_AT.store(1, Ordering::SeqCst);
    let key = open_dialog(cx, "convert-encrypt");
    type_into(cx, "convert-pass-new", NEW_PASS);
    type_into(cx, "convert-pass-again", NEW_PASS);
    confirm_and_start(cx, &key);
    assert_eq!(
        phase(&view, cx),
        Some(Phase::Stopped),
        "stopped before the first gallery is swapped in"
    );
    // the screen says, in one line, that quitting now is safe: an open finds the journal and resumes
    cx.update(|window, _| {
        assert!(
            gpui_kit::base::test_support::texts(window)
                .iter()
                .any(|t| t.text().contains(stillroom_app::converting::QUIT_LINE))
        );
    });
    assert!(convert::journal_path(&data).exists());
    assert_eq!(
        chain_value(&chain, KEYCHAIN_NEXT_URL).as_deref(),
        Some(key.as_str()),
        "already in the keychain"
    );
    assert!(convert::next_key_fits(&data, &k(&key)), "key-check-next opens with it");
    assert!(passphrase::unlock_next(&data, NEW_PASS).is_ok_and(|n| n.content() == k(&key).content()));
    assert!(
        view.read_with(cx, |app, _| app.library.is_none()),
        "nothing is open meanwhile"
    );
    STOP_AT.store(0, Ordering::SeqCst);
    click(cx, "convert-resume");
    frames(cx);
    assert!(opened(&view, cx));
    assert!(
        passphrase::unlock(&data, NEW_PASS).is_ok(),
        "the passphrase opens the new library"
    );
}

/// The panic on the Converting screen (no library open, so nothing to lock then): the open the conversion makes
/// when it ends still owes the panic its lock, even after the owner lowered the cover and carried on.
#[gpui_kit::test]
fn panic_during_conversion_locks(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    keychain(cx);
    let (view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    STOP_AT.store(1, Ordering::SeqCst);
    let key = open_dialog(cx, "convert-encrypt");
    confirm_and_start(cx, &key);
    assert_eq!(phase(&view, cx), Some(Phase::Stopped));
    cx.dispatch_action(stillroom_app::panic::Panic);
    frames(cx);
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    STOP_AT.store(0, Ordering::SeqCst);
    click(cx, "convert-resume");
    frames(cx);
    assert_eq!(
        key_state(&data, Some(&k(&key))),
        KeyState::Ok,
        "the conversion finished"
    );
    view.read_with(cx, |app, _| {
        assert!(app.library.is_none(), "not opened by itself after the panic");
        assert!(matches!(app.screen, Screen::KeyNeeded { after_lock: true, .. }));
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn env_file_other_lines_kept(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 2)]);
    let file = d.path().join("keys.env");
    let before = format!("# my keys\r\nOTHER=1\r\nexport STILLROOM_KEY={K1}\r\n\r\nLAST=\"x y\"");
    std::fs::write(&file, &before).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    keychain(cx);
    let (view, cx) = on_settings(
        cx,
        vars(d.path(), &data, &[("STILLROOM_ENV_FILE", file.to_str().unwrap())]),
    );
    STOP_AT.store(1, Ordering::SeqCst);
    let key = open_dialog(cx, "convert-rotate");
    assert!(
        cx.update(|window, _| window.try_find("convert-env").is_some()),
        "the .env it came from is offered"
    );
    click(cx, "convert-keychain"); // only the .env
    confirm_and_start(cx, &key);
    assert_eq!(phase(&view, cx), Some(Phase::Stopped));
    let started = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        started,
        format!("{before}\r\nSTILLROOM_NEXT_KEY={key}\r\n"),
        "only the line added"
    );
    STOP_AT.store(0, Ordering::SeqCst);
    click(cx, "convert-resume");
    frames(cx);
    assert!(opened(&view, cx));
    let after = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        after,
        format!("# my keys\r\nOTHER=1\r\nexport STILLROOM_KEY={key}\r\n\r\nLAST=\"x y\"\r\n"),
        "STILLROOM_KEY took the new key and STILLROOM_NEXT_KEY went; the rest byte for byte"
    );
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600,
        "readable by its owner only: it holds the key"
    );
    assert_eq!(
        key_state(&data, Some(&k(K1))),
        KeyState::Wrong,
        "the old key stopped working"
    );
}

/// A run stopped as a quit would leave it, with the new key nowhere Stillroom looks.
fn half_converted(d: &Path) -> PathBuf {
    let data = common::library(d, None, &[("alpha", 2), ("beta", 2)]);
    convert::begin(&data, &|_| None, Kind::Encrypt, None, &k(K2)).unwrap();
    let p = Progress::default();
    p.stop_at.store(4, Ordering::SeqCst);
    convert::resume(&data, &|_| None, None, &k(K2), &p).unwrap();
    data
}

#[gpui_kit::test]
fn resume_on_start(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = half_converted(d.path());
    keychain(cx);
    let (view, cx) = start(cx, vars(d.path(), &data, &[("STILLROOM_NEXT_KEY", K2)]));
    frames(cx);
    assert!(opened(&view, cx), "found the new key, carried on and opened");
    assert_eq!(key_state(&data, Some(&k(K2))), KeyState::Ok);
}

#[gpui_kit::test]
fn resume_on_start_asks_for_the_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = half_converted(d.path());
    keychain(cx);
    let (view, cx) = start(cx, vars(d.path(), &data, &[]));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Converting);
    assert_eq!(
        phase(&view, cx),
        Some(Phase::NeedKey(stillroom_app::converting::Need::New))
    );
    assert!(
        view.read_with(cx, |app, _| app.library.is_none()),
        "never opened meanwhile"
    );
    type_into(cx, "convert-key-field", K3);
    click(cx, "convert-key-submit");
    assert!(shows(cx, NOT_THE_KEY), "a wrong key is refused");
    assert!(convert::journal_path(&data).exists());
    type_into(cx, "convert-key-field", K2);
    click(cx, "convert-key-submit");
    frames(cx);
    assert!(opened(&view, cx));
}

/// A rotation stopped before its commit with the new key nowhere Stillroom looks: the new key is asked for first
/// (only it tells whether the commit happened), then, the commit not having happened, the old one; then it carries
/// on and opens.
#[gpui_kit::test]
fn rotate_without_next_check_asks_for_the_old_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 2)]);
    convert::begin(&data, &|_| None, Kind::Rotate, Some(&k(K1)), &k(K2)).unwrap();
    keychain(cx);
    let (view, cx) = start(cx, vars(d.path(), &data, &[]));
    frames(cx);
    assert_eq!(
        phase(&view, cx),
        Some(Phase::NeedKey(stillroom_app::converting::Need::New))
    );
    type_into(cx, "convert-key-field", K1);
    click(cx, "convert-key-submit");
    assert!(shows(cx, NOT_THE_KEY), "the old key isn't the new one");
    type_into(cx, "convert-key-field", K2);
    click(cx, "convert-key-submit");
    assert_eq!(
        phase(&view, cx),
        Some(Phase::NeedKey(stillroom_app::converting::Need::Old))
    );
    type_into(cx, "convert-key-field", K1);
    click(cx, "convert-key-submit");
    frames(cx);
    assert!(opened(&view, cx), "carried on and opened");
    assert_eq!(key_state(&data, Some(&k(K2))), KeyState::Ok);
    assert!(!convert::journal_path(&data).exists());
}

/// With `key-check-next` gone too, nothing can confirm a typed new key, so none is taken (a wrong one would seal the
/// rest under a key that opens nothing); but the old key is still never asked for first.
#[gpui_kit::test]
fn rotate_without_next_check_never_asks_old_first(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 2)]);
    convert::begin(&data, &|_| None, Kind::Rotate, Some(&k(K1)), &k(K2)).unwrap();
    std::fs::remove_file(data.join(convert::KEY_CHECK_NEXT)).unwrap();
    keychain(cx);
    let (view, cx) = start(cx, vars(d.path(), &data, &[]));
    frames(cx);
    assert_eq!(
        phase(&view, cx),
        Some(Phase::NeedKey(stillroom_app::converting::Need::New))
    );
    type_into(cx, "convert-key-field", K2);
    click(cx, "convert-key-submit");
    assert!(shows(cx, NOT_THE_KEY));
    assert!(
        view.read_with(cx, |a, _| a.library.is_none()),
        "never opened half converted"
    );
}

#[gpui_kit::test]
fn rotate_with_passphrase(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    passphrase::set(&data, &k(K1), PASS, Params { m_kib: 64, t: 1, p: 1 }).unwrap();
    keychain(cx);
    let (view, cx) = on_settings(cx, vars(d.path(), &data, &[("STILLROOM_KEY", K1)]));
    let key = open_dialog(cx, "convert-rotate");
    // the passphrase can't be left opening only the old key: its fields are there and required
    click(cx, "convert-next");
    assert!(
        shows(cx, stillroom_app::security_settings::SHORT),
        "asks for the passphrase"
    );
    assert!(
        cx.update(|window, _| window.try_find("convert-key-text").is_none()),
        "still on the first step"
    );
    type_into(cx, "convert-pass-new", NEW_PASS);
    type_into(cx, "convert-pass-again", NEW_PASS);
    confirm_and_start(cx, &key);
    assert!(opened(&view, cx));
    assert!(passphrase::unlock(&data, NEW_PASS).is_ok_and(|n| n.content() == k(&key).content()));
    assert_eq!(passphrase::unlock(&data, PASS).err(), Some(PassError::Wrong));
    assert_eq!(
        key_state(&data, Some(&k(K1))),
        KeyState::Wrong,
        "the old key doesn't open it"
    );
}

fn dialog_fields(cx: &mut VisualTestContext) -> [gpui_kit::EntityId; 2] {
    let d = dialog(cx);
    cx.update(|_, cx| {
        let d = d.read(cx);
        [d.first.entity_id(), d.again.entity_id()]
    })
}

fn step(cx: &mut VisualTestContext) -> Step {
    let d = dialog(cx);
    cx.update(|_, cx| d.read(cx).step)
}

/// Encrypt asks for a passphrase twice, not the key (ADR 0016, amended 2026-12-22): no key on the first step and no
/// "last 6 characters"; a mismatch or a short one stays there with nothing written; then the recovery key step shows
/// the key, and **I saved it** encrypts with it, the passphrase opening it.
#[gpui_kit::test]
fn encrypt_asks_passphrase_not_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let chain = keychain(cx);
    let (view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    let key = open_dialog(cx, "convert-encrypt");
    cx.update(|window, _| {
        assert!(
            window.try_find("convert-key-text").is_none(),
            "no key on the first step"
        );
        assert!(window.try_find("convert-confirm").is_none(), "no last 6 characters");
        assert!(
            window.try_find("convert-passphrase").is_none(),
            "no tick: the passphrase is asked"
        );
        assert!(window.try_find("convert-env").is_none(), "no .env on a fresh Encrypt");
        assert!(window.try_find("convert-pass-new").is_some() && window.try_find("convert-pass-again").is_some());
        assert!(window.try_find("convert-keychain").is_some(), "Save in keychain stays");
    });
    assert!(shows(cx, stillroom_app::converting::PASS_HINT));
    for (first, again, said) in [
        (
            "a passphrase I remember",
            "another one entirely",
            stillroom_app::security_settings::MISMATCH,
        ),
        ("a b c d", "a b c d", stillroom_app::security_settings::SHORT),
        ("", "", stillroom_app::security_settings::SHORT),
    ] {
        if !first.is_empty() {
            type_into(cx, "convert-pass-new", first);
            type_into(cx, "convert-pass-again", again);
        }
        click(cx, "convert-next");
        assert!(shows(cx, said), "{first:?}");
        assert_eq!(step(cx), Step::Form);
    }
    assert!(!convert::journal_path(&data).exists());
    assert_eq!(chain_value(&chain, KEYCHAIN_NEXT_URL), None, "nothing written anywhere");
    type_into(cx, "convert-pass-new", PASS);
    type_into(cx, "convert-pass-again", PASS);
    click(cx, "convert-next");
    assert!(shows(cx, stillroom_app::converting::RECOVERY_LINE));
    assert!(
        cx.update(|window, _| window.try_find("convert-key-text").is_some()),
        "the recovery key shown"
    );
    let d = dialog(cx);
    assert_eq!(cx.update(|_, cx| d.read(cx).key_shown()).as_deref(), Some(key.as_str()));
    assert!(
        !convert::journal_path(&data).exists(),
        "nothing written before I saved it"
    );
    click(cx, "convert-start");
    frames(cx);
    assert!(opened(&view, cx));
    assert_eq!(key_state(&data, Some(&k(&key))), KeyState::Ok);
    assert!(passphrase::unlock(&data, PASS).is_ok_and(|n| n.content() == k(&key).content()));
}

/// **Skip** on the recovery key step warns first and starts nothing; **Start without it** then starts; **Back**
/// returns to the passphrase, typed again.
#[gpui_kit::test]
fn recovery_key_skip_warns(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    keychain(cx);
    let (view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    let key = open_dialog(cx, "convert-encrypt");
    type_into(cx, "convert-pass-new", PASS);
    type_into(cx, "convert-pass-again", PASS);
    click(cx, "convert-next");
    assert!(!shows(cx, SKIP_WARNING));
    click(cx, "convert-back");
    assert_eq!(step(cx), Step::Form);
    let d = dialog(cx);
    assert!(
        cx.update(|_, cx| d.read(cx).first.read(cx).value().is_empty()),
        "the passphrase is typed again"
    );
    type_into(cx, "convert-pass-new", PASS);
    type_into(cx, "convert-pass-again", PASS);
    click(cx, "convert-next");
    click(cx, "convert-skip");
    assert!(shows(cx, SKIP_WARNING), "the warning first");
    assert!(cx.update(|window, _| window.try_find("convert-skip-warning").is_some()));
    assert!(!convert::journal_path(&data).exists(), "nothing started");
    assert!(view.read_with(cx, |app, _| app.library.is_some()), "still open");
    click(cx, "convert-skip-start");
    frames(cx);
    assert!(opened(&view, cx));
    assert_eq!(
        key_state(&data, Some(&k(&key))),
        KeyState::Ok,
        "encrypted, the key never copied"
    );
    assert!(passphrase::unlock(&data, PASS).is_ok());
}

/// Copy puts the recovery key on the clipboard; it leaves after `CLIPBOARD_FOR`, and at a lock, but only while the
/// clipboard still holds it.
#[gpui_kit::test]
fn recovery_key_copy_clears(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    keychain(cx);
    let (view, cx) = on_settings(cx, vars(d.path(), &data, &[("STILLROOM_KEY", K1)]));
    let clip = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .unwrap_or_default()
    };
    let after = stillroom_app::converting::CLIPBOARD_FOR + std::time::Duration::from_secs(1);
    let key = open_dialog(cx, "convert-rotate");
    click(cx, "convert-next");
    click(cx, "convert-copy");
    assert_eq!(clip(cx), key);
    cx.executor().advance_clock(after);
    cx.run_until_parked();
    assert_eq!(clip(cx), "", "gone after a minute");
    // something copied since stays
    click(cx, "convert-copy");
    cx.update(|_, cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("mine".into())));
    cx.executor().advance_clock(after);
    cx.run_until_parked();
    assert_eq!(clip(cx), "mine", "only ours is cleared");
    // a lock takes it at once
    click(cx, "convert-copy");
    assert_eq!(clip(cx), key);
    view.update(cx, StillroomApp::lock);
    frames(cx);
    assert_eq!(clip(cx), "", "a lock takes it");
}

#[gpui_kit::test]
fn fields_made_anew(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    keychain(cx);
    let (_view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    open_dialog(cx, "convert-encrypt");
    let before = dialog_fields(cx);
    type_into(cx, "convert-pass-new", "0123456789");
    click(cx, "convert-next");
    let after_next = dialog_fields(cx);
    assert!(
        before.iter().zip(&after_next).all(|(a, b)| a != b),
        "made anew after Continue"
    );
    click(cx, "convert-cancel");
    let after_cancel = dialog_fields(cx);
    assert!(
        after_next.iter().zip(&after_cancel).all(|(a, b)| a != b),
        "made anew after Cancel"
    );
    let d = dialog(cx);
    assert!(cx.update(|_, cx| d.read(cx).key_shown().is_none()), "the key is let go");
}

/// The Converting screen's card sits in the middle of the window, as Key needed and Locked do (M32 review finding
/// 16).
#[gpui_kit::test]
fn converting_card_centred(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = half_converted(d.path());
    keychain(cx);
    let (view, cx) = start(cx, vars(d.path(), &data, &[]));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Converting);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let card = window.find("startup-card").bounds();
        let size = window.viewport_size();
        let (left, right) = (card.left(), size.width - card.right());
        let (top, bottom) = (card.top(), size.height - card.bottom());
        assert!((left - right).abs() < gpui_kit::px(1.), "across: {left:?} vs {right:?}");
        assert!((top - bottom).abs() < gpui_kit::px(1.), "down: {top:?} vs {bottom:?}");
    });
}

#[gpui_kit::test]
fn converting_refuses_actions(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = half_converted(d.path());
    keychain(cx);
    let (view, cx) = start(cx, vars(d.path(), &data, &[]));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Converting);
    cx.dispatch_action(stillroom_app::actions::GoGalleries);
    cx.dispatch_action(stillroom_app::actions::OpenSettings);
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Converting,
        "no library action works"
    );
    cx.dispatch_action(stillroom_app::actions::Palette);
    cx.dispatch_action(stillroom_app::actions::Undo);
    cx.dispatch_action(stillroom_app::actions::Redo);
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.palette.is_none() && a.screen == Screen::Converting),
        "no palette, no edit"
    );
    cx.dispatch_action(stillroom_app::privacy::QuickHide);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.hidden), "quick-hide covers");
    assert!(
        cx.update(|window, _| window.try_find("convert-key-field").is_none()),
        "nothing shows under the cover"
    );
}

/// A crash between the commit (`key-check-next` renamed over `key-check`) and the new key's places: the next start
/// lands in Converting, finds the new key in its next-key place, puts it in the main places and opens.
/// `rotate`: a rotation of a library whose old key stays in `STILLROOM_KEY` (the shell's, which can't be rewritten).
fn crash_at_the_commit(cx: &mut TestAppContext, moved: bool, rotate: bool) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), rotate.then_some(K1), &[("alpha", 2)]);
    let chain = keychain(cx);
    let extra: &[(&str, &str)] = if rotate { &[("STILLROOM_KEY", K1)] } else { &[] };
    let env_vars = vars(d.path(), &data, extra);
    let (view, vcx) = on_settings(cx, env_vars.clone());
    STOP_BEFORE_PLACES.store(true, Ordering::SeqCst);
    let key = open_dialog(vcx, if rotate { "convert-rotate" } else { "convert-encrypt" });
    confirm_and_start(vcx, &key);
    STOP_BEFORE_PLACES.store(false, Ordering::SeqCst);
    assert_eq!(phase(&view, vcx), Some(Phase::Finishing));
    assert_eq!(key_state(&data, Some(&k(&key))), KeyState::Ok, "committed");
    assert!(
        convert::journal_path(&data).exists(),
        "the journal waits for the places"
    );
    assert_eq!(chain_value(&chain, KEYCHAIN_URL), None, "not moved yet");
    if moved {
        // the crash came after the keychain's main entry took the key and its next-key entry went
        let mut m = chain.0.lock().unwrap();
        let v = m.remove(&url(KEYCHAIN_NEXT_URL, &data)).unwrap();
        m.insert(url(KEYCHAIN_URL, &data), v);
    }
    // the crash: the window goes (and its lock with it)
    drop(view);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    let (view, vcx) = start(cx, env_vars);
    frames(vcx);
    assert!(opened(&view, vcx), "found the new key, moved it and opened");
    assert!(!convert::journal_path(&data).exists());
    assert_eq!(chain_value(&chain, KEYCHAIN_URL).as_deref(), Some(key.as_str()));
    assert_eq!(chain_value(&chain, KEYCHAIN_NEXT_URL), None, "the next-key copy went");
}

#[gpui_kit::test]
fn places_redone_after_a_crash_at_the_commit(cx: &mut TestAppContext) {
    crash_at_the_commit(cx, false, false);
}

/// The same, with the key already in the keychain's main entry: found there (it opens `key-check` now).
#[gpui_kit::test]
fn places_redone_after_a_crash_halfway_through_them(cx: &mut TestAppContext) {
    crash_at_the_commit(cx, true, false);
}

/// A rotation whose old key is still in `STILLROOM_KEY`: after the crash the new key, already in the keychain's main
/// entry, is found there on its own (the old key in the environment doesn't hide it).
#[gpui_kit::test]
fn resume_tries_each_main_place(cx: &mut TestAppContext) {
    crash_at_the_commit(cx, true, true);
}

/// `convert::begin` failing after its journal was written is no refusal: the next-key places stay and it carries on.
#[gpui_kit::test]
fn begin_failing_after_the_journal_carries_on(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let chain = keychain(cx);
    let (view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    FAIL_AFTER_BEGIN.store(true, Ordering::SeqCst);
    STOP_AT.store(1, Ordering::SeqCst);
    let key = open_dialog(cx, "convert-encrypt");
    confirm_and_start(cx, &key);
    FAIL_AFTER_BEGIN.store(false, Ordering::SeqCst);
    STOP_AT.store(0, Ordering::SeqCst);
    assert_eq!(phase(&view, cx), Some(Phase::Stopped), "carried on into the run");
    assert_eq!(
        chain_value(&chain, KEYCHAIN_NEXT_URL).as_deref(),
        Some(key.as_str()),
        "the next-key copy kept"
    );
    click(cx, "convert-resume");
    frames(cx);
    assert!(opened(&view, cx));
    assert_eq!(key_state(&data, Some(&k(&key))), KeyState::Ok);
}

/// A rotation with nowhere to keep the new key (no keychain, no `.env`, no passphrase) goes no further than the first
/// step. An Encrypt always has the passphrase.
#[gpui_kit::test]
fn start_needs_a_place(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let file = d.path().join("keys.env");
    std::fs::write(&file, format!("STILLROOM_KEY={K1}\n")).unwrap();
    let chain = keychain(cx);
    let (_view, cx) = on_settings(
        cx,
        vars(d.path(), &data, &[("STILLROOM_ENV_FILE", file.to_str().unwrap())]),
    );
    open_dialog(cx, "convert-rotate");
    click(cx, "convert-keychain");
    click(cx, "convert-env"); // nothing ticked
    click(cx, "convert-next");
    assert!(shows(cx, PICK_ONE));
    assert_eq!(step(cx), Step::Form);
    assert!(!convert::journal_path(&data).exists());
    assert_eq!(chain_value(&chain, KEYCHAIN_NEXT_URL), None, "nothing written anywhere");
}

#[gpui_kit::test]
fn converting_key_field_made_anew(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = half_converted(d.path());
    keychain(cx);
    let (view, cx) = start(cx, vars(d.path(), &data, &[]));
    frames(cx);
    let field = |view: &Entity<StillroomApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |app, cx| {
            app.converting.as_ref().unwrap().read(cx).field.entity_id()
        })
    };
    let before = field(&view, cx);
    type_into(cx, "convert-key-field", K3);
    click(cx, "convert-key-submit");
    assert!(shows(cx, NOT_THE_KEY));
    assert_ne!(field(&view, cx), before, "a new field after each submit");
}

/// On open with no conversion: a stale next-key entry goes; one holding the library's key (a finished conversion's
/// key whose move failed) stays.
#[gpui_kit::test]
fn stale_next_places_tidied(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let chain = keychain(cx);
    chain
        .0
        .lock()
        .unwrap()
        .insert(url(KEYCHAIN_NEXT_URL, &data), K3.as_bytes().to_vec().into());
    let file = d.path().join("keys.env");
    std::fs::write(&file, format!("STILLROOM_KEY={K1}\nSTILLROOM_NEXT_KEY={K1}\n")).unwrap();
    let (view, cx) = start(
        cx,
        vars(d.path(), &data, &[("STILLROOM_ENV_FILE", file.to_str().unwrap())]),
    );
    frames(cx);
    assert!(opened(&view, cx));
    assert_eq!(
        chain_value(&chain, KEYCHAIN_NEXT_URL),
        None,
        "a key that opens nothing went"
    );
    assert!(
        std::fs::read_to_string(&file).unwrap().contains("STILLROOM_NEXT_KEY"),
        "the library's own key kept"
    );
}

#[gpui_kit::test]
fn copied_key_cleared_on_quit(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    keychain(cx);
    let (_view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    let key = open_dialog(cx, "convert-encrypt");
    assert_eq!(key.len(), 44);
    type_into(cx, "convert-pass-new", PASS);
    type_into(cx, "convert-pass-again", PASS);
    click(cx, "convert-next");
    click(cx, "convert-copy");
    cx.update(|_, cx| stillroom_app::converting::clear_copied_key(cx));
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .unwrap_or_default(),
        ""
    );
}

/// The test seams exist only with the `test-support` feature, which only `[dev-dependencies]` turn on.
#[test]
fn test_support_test_only() {
    let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    let mut section = String::new();
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            section = t.to_string();
        } else if t.contains("test-support") && !t.starts_with('#') {
            let defined = section == "[features]" && t.starts_with("test-support =");
            assert!(
                defined || section == "[dev-dependencies]",
                "test-support turned on in {section}: {t}"
            );
        }
    }
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src/");
    for (file, item) in [
        ("app.rs", "pub struct MemoryKeychain"),
        ("converting.rs", "pub struct LastDialog"),
        ("converting.rs", "pub static STOP_AT"),
        ("converting.rs", "pub static FAIL_AFTER_BEGIN"),
        ("converting.rs", "pub static STOP_BEFORE_PLACES"),
        ("converting.rs", "pub static STOP_BETWEEN_PLACES"),
        ("converting.rs", "pub static KEYCHAIN_REFUSES_MAIN"),
        ("converting.rs", "pub static PASSPHRASE_REFUSES"),
        ("converting.rs", "pub static PAUSE_AFTER_PLACES"),
        ("converting.rs", "pub static KEYCHAIN_FORGETS_MAIN"),
        ("backup_settings.rs", "pub static PICK_FOLDER"),
    ] {
        let text = std::fs::read_to_string(format!("{src}{file}")).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let at = lines.iter().position(|l| l.starts_with(item)).unwrap();
        assert!(
            lines[..at]
                .iter()
                .rev()
                .take(3)
                .any(|l| l.trim() == "#[cfg(feature = \"test-support\")]"),
            "{item} is gated"
        );
    }
}

/// Where an owner keeps the library's key, for the crash matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Keychain,
    EnvFile,
    Passphrase,
    ShellAndKeychain,
    ShellAndPassphrase,
    /// Two writable places, both ticked (an Encrypt's keychain plus a passphrase): a cut can fall between their moves.
    KeychainAndPassphrase,
}

/// Where the run is cut off, as a crash or a quit there would.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Crash {
    AfterBegin,
    MidGalleries,
    AfterCommit,
    MidPlaces,
    /// The real run cut right after the keychain's main entry took the new key, before its next-key entry went and
    /// before the other places moved (`STOP_BETWEEN_PLACES`).
    BetweenPlaces,
    /// The keychain refuses the new key at the end (`KEYCHAIN_REFUSES_MAIN`): the screen waits, then the window goes.
    PlaceFails,
    AfterPlaces,
    AfterFinish,
}

impl Owner {
    fn passphrase(self) -> bool {
        matches!(
            self,
            Owner::Passphrase | Owner::ShellAndPassphrase | Owner::KeychainAndPassphrase
        )
    }
    fn keychain(self) -> bool {
        matches!(
            self,
            Owner::Keychain | Owner::ShellAndKeychain | Owner::KeychainAndPassphrase
        )
    }
}

fn type_into_key_field(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, text: &str) {
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
    });
}

fn next_in_passphrase(data: &Path) -> bool {
    std::fs::read(data.join("stillroom").join(passphrase::FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .is_some_and(|v| v.get("next").is_some())
}

/// One owner, one kind, one crash point: after the restart the owner gives only what they really have (their
/// passphrase, or nothing), and the library opens with the new key with no next-key copy left anywhere.
#[allow(clippy::too_many_lines)] // one case, set up, cut off and checked, top to bottom
fn crash_case(cx: &mut TestAppContext, owner: Owner, kind: Kind, crash: Crash) {
    let case = format!("{owner:?} {kind:?} {crash:?}");
    // a passphrase the dialog sets is wrapped at 64 KiB, 1 pass (test-hooks only); core's
    // `passphrase_roundtrip_default_params` and `new_wraps_use_the_real_cost` hold the real cost
    passphrase::CHEAP_NEW_WRAPS.store(true, Ordering::SeqCst);
    let rotate = kind == Kind::Rotate;
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), rotate.then_some(K1), &[("alpha", 2), ("beta", 2)]);
    let chain = keychain(cx);
    let env_file = d.path().join("owner.env");
    let env_text = if rotate && owner == Owner::EnvFile {
        format!("# mine\nSTILLROOM_KEY={K1}\n")
    } else {
        "# mine\n".to_string()
    };
    std::fs::write(&env_file, env_text).unwrap();
    let mut extra = vec![("STILLROOM_ENV_FILE", env_file.to_str().unwrap())];
    if rotate {
        if matches!(owner, Owner::ShellAndKeychain | Owner::ShellAndPassphrase) {
            extra.push(("STILLROOM_KEY", K1));
        }
        if owner.keychain() {
            chain.0.lock().unwrap().insert(
                url(KEYCHAIN_URL, &data),
                zeroize::Zeroizing::new(K1.as_bytes().to_vec()),
            );
        }
        if owner.passphrase() {
            passphrase::set(&data, &k(K1), PASS, Params { m_kib: 64, t: 1, p: 1 }).unwrap();
        }
    }
    let env_vars = vars(d.path(), &data, &extra);
    let (view, vcx) = start(cx, env_vars.clone());
    frames(vcx);
    if rotate && owner == Owner::Passphrase {
        type_into_key_field(&view, vcx, PASS);
        click(vcx, "try-again");
        frames(vcx);
    }
    assert!(opened(&view, vcx), "{case}: opened before");
    vcx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2850.)));
    click(vcx, "nav-settings");
    click(vcx, "settings-cat-security");
    match crash {
        Crash::AfterBegin => STOP_AT.store(1, Ordering::SeqCst),
        Crash::MidGalleries => STOP_AT.store(6, Ordering::SeqCst),
        Crash::AfterCommit | Crash::MidPlaces | Crash::AfterPlaces => STOP_BEFORE_PLACES.store(true, Ordering::SeqCst),
        Crash::BetweenPlaces => STOP_BETWEEN_PLACES.store(true, Ordering::SeqCst),
        Crash::PlaceFails => KEYCHAIN_REFUSES_MAIN.store(true, Ordering::SeqCst),
        Crash::AfterFinish => {}
    }
    let key = open_dialog(vcx, if rotate { "convert-rotate" } else { "convert-encrypt" });
    if !owner.keychain() {
        click(vcx, "convert-keychain");
    }
    if owner.passphrase() {
        // an Encrypt always asks for it; a rotation of a library that has one too
        type_into(vcx, "convert-pass-new", PASS);
        type_into(vcx, "convert-pass-again", PASS);
    }
    confirm_and_start(vcx, &key);
    STOP_AT.store(0, Ordering::SeqCst);
    STOP_BEFORE_PLACES.store(false, Ordering::SeqCst);
    STOP_BETWEEN_PLACES.store(false, Ordering::SeqCst);
    KEYCHAIN_REFUSES_MAIN.store(false, Ordering::SeqCst);
    let new = k(&key);
    match crash {
        Crash::BetweenPlaces | Crash::PlaceFails => {
            assert!(matches!(phase(&view, vcx), Some(Phase::Failed(_))), "{case}");
            assert_eq!(key_state(&data, Some(&new)), KeyState::Ok, "{case}: committed");
            assert!(convert::journal_path(&data).exists(), "{case}: the journal waits");
            let main = chain_value(&chain, KEYCHAIN_URL);
            if crash == Crash::BetweenPlaces {
                assert_eq!(main.as_deref(), Some(key.as_str()), "{case}: the first place moved");
                if owner.passphrase() {
                    assert!(next_in_passphrase(&data), "{case}: the second didn't");
                }
            } else {
                assert_ne!(main.as_deref(), Some(key.as_str()), "{case}: refused");
            }
        }
        Crash::AfterBegin | Crash::MidGalleries => {
            assert_eq!(phase(&view, vcx), Some(Phase::Stopped), "{case}");
            assert_ne!(key_state(&data, Some(&new)), KeyState::Ok, "{case}: not committed yet");
        }
        Crash::AfterCommit | Crash::MidPlaces | Crash::AfterPlaces => {
            assert_eq!(phase(&view, vcx), Some(Phase::Finishing), "{case}");
            assert_eq!(key_state(&data, Some(&new)), KeyState::Ok, "{case}: committed");
            // the places moved before the crash: the first one (MidPlaces), or every one (AfterPlaces)
            let mut todo = if crash == Crash::AfterCommit { 0 } else { 3 };
            let mut step = |f: &dyn Fn()| {
                if todo > 0 {
                    f();
                    if crash == Crash::MidPlaces {
                        todo = 0;
                    }
                }
            };
            if owner.keychain() {
                step(&|| {
                    let mut m = chain.0.lock().unwrap();
                    let v = m.remove(&url(KEYCHAIN_NEXT_URL, &data)).unwrap();
                    m.insert(url(KEYCHAIN_URL, &data), v);
                });
            }
            if owner == Owner::EnvFile {
                step(&|| {
                    stillroom_app::converting::rewrite_env(&env_file, |s| {
                        stillroom_app::converting::env_commit(s, &key)
                    })
                    .unwrap();
                });
            }
            if owner.passphrase() {
                step(&|| assert!(passphrase::commit_next(&data).unwrap()));
            }
        }
        Crash::AfterFinish => assert!(opened(&view, vcx), "{case}: finished"),
    }
    // the crash: the window goes (and its lock with it)
    drop(view);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    let (view, vcx) = start(cx, env_vars);
    frames(vcx);
    for _ in 0..4 {
        let asks = matches!(phase(&view, vcx), Some(Phase::NeedKey(_)));
        let key_needed = matches!(view.read_with(vcx, |a, _| a.screen.clone()), Screen::KeyNeeded { .. });
        if !asks && !key_needed {
            break;
        }
        assert!(owner.passphrase(), "{case}: asked for a key the owner doesn't have");
        if asks {
            type_into(vcx, "convert-key-field", PASS);
            click(vcx, "convert-key-submit");
        } else {
            type_into_key_field(&view, vcx, PASS);
            click(vcx, "try-again");
        }
        frames(vcx);
    }
    assert!(
        opened(&view, vcx),
        "{case}: opened after the restart, at {:?}",
        phase(&view, vcx)
    );
    assert_eq!(key_state(&data, Some(&new)), KeyState::Ok, "{case}: the new key");
    if rotate {
        assert_eq!(
            key_state(&data, Some(&k(K1))),
            KeyState::Wrong,
            "{case}: the old key retired"
        );
    }
    assert!(!convert::journal_path(&data).exists(), "{case}");
    assert!(!data.join(convert::KEY_CHECK_NEXT).exists(), "{case}");
    assert_eq!(
        chain_value(&chain, KEYCHAIN_NEXT_URL),
        None,
        "{case}: keychain next-key entry"
    );
    let env_now = std::fs::read_to_string(&env_file).unwrap();
    assert!(!env_now.contains("STILLROOM_NEXT_KEY"), "{case}: .env next-key line");
    assert!(env_now.starts_with("# mine\n"), "{case}: the .env's own lines kept");
    assert!(!next_in_passphrase(&data), "{case}: passphrase next");
    // and the new key is where the owner keeps it
    if owner.keychain() {
        assert_eq!(
            chain_value(&chain, KEYCHAIN_URL).as_deref(),
            Some(key.as_str()),
            "{case}"
        );
    }
    if owner == Owner::EnvFile {
        assert!(env_now.contains(&format!("STILLROOM_KEY={key}")), "{case}");
    }
    if owner.passphrase() {
        assert!(
            passphrase::unlock(&data, PASS).is_ok_and(|n| n.content() == new.content()),
            "{case}"
        );
    }
    drop(view);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
}

const CRASHES: [Crash; 8] = [
    Crash::AfterBegin,
    Crash::MidGalleries,
    Crash::AfterCommit,
    Crash::MidPlaces,
    Crash::BetweenPlaces,
    Crash::PlaceFails,
    Crash::AfterPlaces,
    Crash::AfterFinish,
];

/// One test per case, each its own process under nextest, so the cases run side by side (they share the
/// conversion's process-wide stops, `STOP_AT` and the rest, so they can't share a process anyway).
macro_rules! crash_matrix {
    ($($module:ident: $owner:ident { $($name:ident: $kind:ident $crash:ident,)* })*) => {
        $(mod $module {
            use super::{Crash, Kind, Owner, TestAppContext, crash_case};
            $(
                #[gpui_kit::test]
                fn $name(cx: &mut TestAppContext) {
                    crash_case(cx, Owner::$owner, Kind::$kind, Crash::$crash);
                }
            )*
        })*
        /// Every generated case, for `crash_matrix_is_whole`.
        const CRASH_CASES: &[(Owner, Kind, Crash)] = &[$($((Owner::$owner, Kind::$kind, Crash::$crash),)*)*];
    };
}

crash_matrix! {
    crash_matrix_keychain: Keychain {
        rotate_after_begin: Rotate AfterBegin,
        rotate_mid_galleries: Rotate MidGalleries,
        rotate_after_commit: Rotate AfterCommit,
        rotate_mid_places: Rotate MidPlaces,
        rotate_between_places: Rotate BetweenPlaces,
        rotate_place_fails: Rotate PlaceFails,
        rotate_after_places: Rotate AfterPlaces,
        rotate_after_finish: Rotate AfterFinish,
    }
    crash_matrix_env_file: EnvFile {
        rotate_after_begin: Rotate AfterBegin,
        rotate_mid_galleries: Rotate MidGalleries,
        rotate_after_commit: Rotate AfterCommit,
        rotate_mid_places: Rotate MidPlaces,
        rotate_after_places: Rotate AfterPlaces,
        rotate_after_finish: Rotate AfterFinish,
    }
    crash_matrix_passphrase: Passphrase {
        encrypt_after_begin: Encrypt AfterBegin,
        encrypt_mid_galleries: Encrypt MidGalleries,
        encrypt_after_commit: Encrypt AfterCommit,
        encrypt_mid_places: Encrypt MidPlaces,
        encrypt_after_places: Encrypt AfterPlaces,
        encrypt_after_finish: Encrypt AfterFinish,
        rotate_after_begin: Rotate AfterBegin,
        rotate_mid_galleries: Rotate MidGalleries,
        rotate_after_commit: Rotate AfterCommit,
        rotate_mid_places: Rotate MidPlaces,
        rotate_after_places: Rotate AfterPlaces,
        rotate_after_finish: Rotate AfterFinish,
    }
    crash_matrix_shell_and_keychain: ShellAndKeychain {
        rotate_after_begin: Rotate AfterBegin,
        rotate_mid_galleries: Rotate MidGalleries,
        rotate_after_commit: Rotate AfterCommit,
        rotate_mid_places: Rotate MidPlaces,
        rotate_between_places: Rotate BetweenPlaces,
        rotate_place_fails: Rotate PlaceFails,
        rotate_after_places: Rotate AfterPlaces,
        rotate_after_finish: Rotate AfterFinish,
    }
    crash_matrix_shell_and_passphrase: ShellAndPassphrase {
        rotate_after_begin: Rotate AfterBegin,
        rotate_mid_galleries: Rotate MidGalleries,
        rotate_after_commit: Rotate AfterCommit,
        rotate_mid_places: Rotate MidPlaces,
        rotate_after_places: Rotate AfterPlaces,
        rotate_after_finish: Rotate AfterFinish,
    }
    crash_matrix_keychain_and_passphrase: KeychainAndPassphrase {
        encrypt_after_begin: Encrypt AfterBegin,
        encrypt_mid_galleries: Encrypt MidGalleries,
        encrypt_after_commit: Encrypt AfterCommit,
        encrypt_mid_places: Encrypt MidPlaces,
        encrypt_between_places: Encrypt BetweenPlaces,
        encrypt_place_fails: Encrypt PlaceFails,
        encrypt_after_places: Encrypt AfterPlaces,
        encrypt_after_finish: Encrypt AfterFinish,
        rotate_after_begin: Rotate AfterBegin,
        rotate_mid_galleries: Rotate MidGalleries,
        rotate_after_commit: Rotate AfterCommit,
        rotate_mid_places: Rotate MidPlaces,
        rotate_between_places: Rotate BetweenPlaces,
        rotate_place_fails: Rotate PlaceFails,
        rotate_after_places: Rotate AfterPlaces,
        rotate_after_finish: Rotate AfterFinish,
    }
}

/// The generated cases are exactly the matrix: every crash point for every owner, both kinds, except that an Encrypt
/// always sets a passphrase (ADR 0016, amended 2026-12-22), so it keeps the new key in a passphrase, with the keychain
/// or without: the keychain-only, `.env` and shell setups are rotations only (the `.env` is offered only when the key
/// came from one, and a key in the shell can't be written). The real cuts are in the keychain's move: only an owner
/// who keeps the key there meets them.
#[test]
fn crash_matrix_is_whole() {
    let mut want = Vec::new();
    for owner in [
        Owner::Keychain,
        Owner::EnvFile,
        Owner::Passphrase,
        Owner::ShellAndKeychain,
        Owner::ShellAndPassphrase,
        Owner::KeychainAndPassphrase,
    ] {
        for kind in [Kind::Encrypt, Kind::Rotate] {
            if kind == Kind::Encrypt && !matches!(owner, Owner::Passphrase | Owner::KeychainAndPassphrase) {
                continue;
            }
            for crash in CRASHES {
                if matches!(crash, Crash::BetweenPlaces | Crash::PlaceFails) && !owner.keychain() {
                    continue;
                }
                want.push((owner, kind, crash));
            }
        }
    }
    assert_eq!(CRASH_CASES, want.as_slice());
}

/// Each library has its own keychain entries: a conversion stopped halfway on one library keeps its new key while
/// another library is encrypted and opened (its start-up tidy never touches the first's entry), and encrypting the
/// second never replaces the first's main entry.
#[gpui_kit::test]
fn another_library_never_touches_this_ones_keychain(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (da, db) = (d.path().join("a"), d.path().join("b"));
    std::fs::create_dir_all(&da).unwrap();
    std::fs::create_dir_all(&db).unwrap();
    let a = common::library(&da, None, &[("alpha", 2)]);
    let b = common::library(&db, None, &[("beta", 1)]);
    let chain = keychain(cx);
    // A: some other key already in A's main entry (from before); an Encrypt stopped halfway
    chain
        .0
        .lock()
        .unwrap()
        .insert(url(KEYCHAIN_URL, &a), K3.as_bytes().to_vec().into());
    let (view, vcx) = on_settings(cx, vars(&da, &a, &[]));
    STOP_AT.store(1, Ordering::SeqCst);
    let key_a = open_dialog(vcx, "convert-encrypt");
    confirm_and_start(vcx, &key_a);
    STOP_AT.store(0, Ordering::SeqCst);
    assert_eq!(phase(&view, vcx), Some(Phase::Stopped));
    drop(view);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    // B: encrypted all the way, then opened again from its own keychain entry
    let (view, vcx) = on_settings(cx, vars(&db, &b, &[]));
    let key_b = open_dialog(vcx, "convert-encrypt");
    confirm_and_start(vcx, &key_b);
    assert!(opened(&view, vcx));
    drop(view);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    let (view, vcx) = start(cx, vars(&db, &b, &[]));
    frames(vcx);
    assert!(opened(&view, vcx), "B opens from its own entry");
    let m = chain.0.lock().unwrap();
    let value = |u: String| m.get(&u).map(|v| String::from_utf8(v.to_vec()).unwrap());
    assert_eq!(
        value(url(KEYCHAIN_NEXT_URL, &a)).as_deref(),
        Some(key_a.as_str()),
        "A's new key kept"
    );
    assert_eq!(
        value(url(KEYCHAIN_URL, &a)).as_deref(),
        Some(K3),
        "A's main entry untouched"
    );
    assert_eq!(value(url(KEYCHAIN_URL, &b)).as_deref(), Some(key_b.as_str()));
}

/// A place that won't take the new key at the end: the journal stays and the Converting screen waits on Carry on,
/// which moves the key once the place takes it; only then does the library open.
#[gpui_kit::test]
fn failed_place_keeps_the_journal(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let chain = keychain(cx);
    let (view, vcx) = on_settings(cx, vars(d.path(), &data, &[]));
    KEYCHAIN_REFUSES_MAIN.store(true, Ordering::SeqCst);
    let key = open_dialog(vcx, "convert-encrypt");
    confirm_and_start(vcx, &key);
    let failed = phase(&view, vcx);
    assert!(
        matches!(&failed, Some(Phase::Failed(why)) if why.contains(KEYCHAIN_NOT_MOVED)),
        "{failed:?}"
    );
    assert!(view.read_with(vcx, |app, _| app.library.is_none()), "still closed");
    assert!(convert::journal_path(&data).exists(), "the journal stays");
    assert_eq!(chain_value(&chain, KEYCHAIN_NEXT_URL).as_deref(), Some(key.as_str()));
    // a restart meanwhile comes back here and finds the key in its next-key place
    KEYCHAIN_REFUSES_MAIN.store(false, Ordering::SeqCst);
    click(vcx, "convert-resume");
    frames(vcx);
    assert!(opened(&view, vcx));
    assert!(!convert::journal_path(&data).exists());
    assert_eq!(chain_value(&chain, KEYCHAIN_URL).as_deref(), Some(key.as_str()));
    assert_eq!(chain_value(&chain, KEYCHAIN_NEXT_URL), None);
}

/// A key kept in the keychain stays there: its box can't be unticked, and after the rotation the keychain holds the
/// new key, never the retired one.
#[gpui_kit::test]
fn keychain_owner_keeps_the_keychain(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let chain = keychain(cx);
    chain
        .0
        .lock()
        .unwrap()
        .insert(url(KEYCHAIN_URL, &data), K1.as_bytes().to_vec().into());
    let (view, vcx) = on_settings(cx, vars(d.path(), &data, &[]));
    let key = open_dialog(vcx, "convert-rotate");
    click(vcx, "convert-keychain");
    click(vcx, "convert-passphrase");
    type_into(vcx, "convert-pass-new", NEW_PASS);
    type_into(vcx, "convert-pass-again", NEW_PASS);
    confirm_and_start(vcx, &key);
    assert!(opened(&view, vcx));
    assert_eq!(
        chain_value(&chain, KEYCHAIN_URL).as_deref(),
        Some(key.as_str()),
        "replaced there"
    );
}

/// A `key-check-next` and a passphrase `next` left by a Start that never wrote its journal go on the next open.
#[gpui_kit::test]
fn orphaned_next_check_tidied(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    std::fs::write(data.join(convert::KEY_CHECK_NEXT), k(K3).sealed_check()).unwrap();
    passphrase::set_next(&data, &k(K3), NEW_PASS, Params { m_kib: 64, t: 1, p: 1 }).unwrap();
    let (view, vcx) = start(cx, vars(d.path(), &data, &[("STILLROOM_KEY", K1)]));
    frames(vcx);
    assert!(opened(&view, vcx));
    assert!(!data.join(convert::KEY_CHECK_NEXT).exists());
    assert!(passphrase::unlock_next(&data, NEW_PASS).is_err());
}

/// The `.env` file the key is written to ends up readable by its owner only, whatever its mode was.
#[cfg(unix)]
#[test]
fn env_file_made_private() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join(".env");
    std::fs::write(&f, "OTHER=1\n").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    stillroom_app::converting::rewrite_env(&f, |s| stillroom_app::converting::env_add_next(s, K2)).unwrap();
    assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
}

/// The new key's text is made into a drawn string once per dialog, not each frame, and let go when it closes.
#[gpui_kit::test]
fn shown_key_made_once(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    keychain(cx);
    let (_view, cx) = on_settings(cx, vars(d.path(), &data, &[]));
    click(cx, "convert-encrypt");
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.global::<LastDialog>().0.upgrade().unwrap().read(cx).key_shown())
    };
    let first = shown(cx).unwrap();
    frames(cx);
    let again = shown(cx).unwrap();
    assert_eq!(first.as_ptr(), again.as_ptr(), "the same string, not a copy per frame");
    click(cx, "convert-cancel");
    assert!(shown(cx).is_none());
}

/// A key saved by an earlier Stillroom under the one shared keychain entry still opens the library: it is checked
/// against this library's key-check, copied into the library's own entry, and the shared entry is left in place.
#[gpui_kit::test]
fn shared_keychain_entry_still_opens(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let chain = keychain(cx);
    {
        let mut m = chain.0.lock().unwrap();
        m.insert(KEYCHAIN_URL.into(), K1.as_bytes().to_vec().into());
        // a shared next-key entry that opens nothing here is never taken
        m.insert(KEYCHAIN_NEXT_URL.into(), K3.as_bytes().to_vec().into());
    }
    assert!(
        !data.join("stillroom/library-id.json").exists(),
        "a library from before"
    );
    let (view, vcx) = start(cx, vars(d.path(), &data, &[]));
    frames(vcx);
    assert!(opened(&view, vcx), "opened from the shared entry");
    let m = chain.0.lock().unwrap();
    let get = |u: &str| m.get(u).map(|v| String::from_utf8(v.to_vec()).unwrap());
    assert_eq!(
        get(&url(KEYCHAIN_URL, &data)).as_deref(),
        Some(K1),
        "copied into its own entry"
    );
    assert_eq!(get(KEYCHAIN_URL).as_deref(), Some(K1), "the shared entry stays");
    assert_eq!(get(KEYCHAIN_NEXT_URL).as_deref(), Some(K3), "never touched");
}

/// A shared entry holding another library's key is never used, copied or removed.
#[gpui_kit::test]
fn shared_keychain_entry_of_another_library_ignored(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let chain = keychain(cx);
    chain
        .0
        .lock()
        .unwrap()
        .insert(KEYCHAIN_URL.into(), K2.as_bytes().to_vec().into());
    let (view, vcx) = start(cx, vars(d.path(), &data, &[]));
    frames(vcx);
    assert!(!opened(&view, vcx), "Key needed");
    let m = chain.0.lock().unwrap();
    assert_eq!(m.len(), 1, "nothing copied: {:?}", m.keys().collect::<Vec<_>>());
}

/// A data folder copied whole is another library: the copy gets an id of its own (its key found under the first
/// folder's entry, checked, and saved under its own), and rotating the copy's key leaves the first folder's entry
/// and key as they were.
#[cfg(unix)]
#[gpui_kit::test]
fn copied_folder_gets_its_own_entries(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let chain = keychain(cx);
    let first = url(KEYCHAIN_URL, &data);
    chain
        .0
        .lock()
        .unwrap()
        .insert(first.clone(), K1.as_bytes().to_vec().into());
    let copy_home = d.path().join("copy");
    std::fs::create_dir_all(&copy_home).unwrap();
    let copy = copy_home.join("data");
    assert!(
        std::process::Command::new("cp")
            .args(["-a", data.to_str().unwrap(), copy.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    let (view, vcx) = on_settings(cx, vars(&copy_home, &copy, &[]));
    let own = url(KEYCHAIN_URL, &copy);
    assert_ne!(own, first, "the copy has an id of its own");
    assert_eq!(
        chain_value_at(&chain, &own).as_deref(),
        Some(K1),
        "its key saved under it"
    );
    let key = open_dialog(vcx, "convert-rotate");
    confirm_and_start(vcx, &key);
    assert!(opened(&view, vcx));
    assert_eq!(chain_value_at(&chain, &own).as_deref(), Some(key.as_str()));
    assert_eq!(
        chain_value_at(&chain, &first).as_deref(),
        Some(K1),
        "the first folder's entry kept"
    );
    assert_eq!(
        key_state(&data, Some(&k(K1))),
        KeyState::Ok,
        "and its key still opens it"
    );
}

fn chain_value_at(m: &MemoryKeychain, url: &str) -> Option<String> {
    m.0.lock()
        .unwrap()
        .get(url)
        .map(|b| String::from_utf8(b.to_vec()).unwrap())
}

/// A keychain that says it took the new key but kept nothing: the next-key copy stays, and so does the journal.
#[gpui_kit::test]
fn keychain_read_back_before_next_goes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let chain = keychain(cx);
    let (view, vcx) = on_settings(cx, vars(d.path(), &data, &[]));
    KEYCHAIN_FORGETS_MAIN.store(true, Ordering::SeqCst);
    let key = open_dialog(vcx, "convert-encrypt");
    confirm_and_start(vcx, &key);
    KEYCHAIN_FORGETS_MAIN.store(false, Ordering::SeqCst);
    assert!(matches!(phase(&view, vcx), Some(Phase::Failed(_))));
    assert_eq!(
        chain_value(&chain, KEYCHAIN_NEXT_URL).as_deref(),
        Some(key.as_str()),
        "kept"
    );
    assert!(convert::journal_path(&data).exists());
    click(vcx, "convert-resume");
    assert!(opened(&view, vcx));
    assert_eq!(chain_value(&chain, KEYCHAIN_URL).as_deref(), Some(key.as_str()));
}

/// A passphrase-only owner whose passphrase file won't take the new wrap at the end: the journal stays, and after a
/// restart the passphrase (its `next`) still finds the new key and the conversion finishes.
#[gpui_kit::test]
fn passphrase_place_failing_keeps_the_journal(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    keychain(cx);
    let env_vars = vars(d.path(), &data, &[]);
    let (view, vcx) = on_settings(cx, env_vars.clone());
    PASSPHRASE_REFUSES.store(true, Ordering::SeqCst);
    let key = open_dialog(vcx, "convert-encrypt");
    click(vcx, "convert-keychain");
    type_into(vcx, "convert-pass-new", PASS);
    type_into(vcx, "convert-pass-again", PASS);
    confirm_and_start(vcx, &key);
    PASSPHRASE_REFUSES.store(false, Ordering::SeqCst);
    let failed = phase(&view, vcx);
    assert!(
        matches!(&failed, Some(Phase::Failed(why)) if why.contains(stillroom_app::converting::PASSPHRASE_NOT_MOVED)),
        "{failed:?}"
    );
    assert!(convert::journal_path(&data).exists());
    drop(view);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    let (view, vcx) = start(cx, env_vars);
    frames(vcx);
    assert_eq!(
        phase(&view, vcx),
        Some(Phase::NeedKey(stillroom_app::converting::Need::New))
    );
    type_into(vcx, "convert-key-field", PASS);
    click(vcx, "convert-key-submit");
    frames(vcx);
    assert!(opened(&view, vcx));
    assert!(passphrase::unlock(&data, PASS).is_ok_and(|n| n.content() == k(&key).content()));
}

/// Locked and opened again while a Start writes the new key's places: the reopening's tidy leaves those places
/// alone, and the Start doesn't begin on the library opened since (its places are cleaned instead).
#[gpui_kit::test]
fn lock_during_start_never_begins_on_another_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let chain = keychain(cx);
    let (view, vcx) = on_settings(cx, vars(d.path(), &data, &[("STILLROOM_KEY", K1)]));
    PAUSE_AFTER_PLACES.store(true, Ordering::SeqCst);
    let key = open_dialog(vcx, "convert-rotate");
    confirm_and_start(vcx, &key);
    assert_eq!(
        chain_value(&chain, KEYCHAIN_NEXT_URL).as_deref(),
        Some(key.as_str()),
        "places written"
    );
    view.update(vcx, StillroomApp::lock);
    frames(vcx);
    type_into_key_field(&view, vcx, K1);
    click(vcx, "unlock-typed");
    frames(vcx);
    assert!(opened(&view, vcx), "opened again");
    assert_eq!(
        chain_value(&chain, KEYCHAIN_NEXT_URL).as_deref(),
        Some(key.as_str()),
        "the reopening's tidy left the Start's places alone"
    );
    PAUSE_AFTER_PLACES.store(false, Ordering::SeqCst);
    vcx.executor().advance_clock(std::time::Duration::from_millis(50));
    frames(vcx);
    assert!(!convert::journal_path(&data).exists(), "no conversion began");
    assert!(opened(&view, vcx));
    assert_eq!(key_state(&data, Some(&k(K1))), KeyState::Ok);
    assert_eq!(
        chain_value(&chain, KEYCHAIN_NEXT_URL),
        None,
        "the Start's places cleaned"
    );
}

/// The owner's report: a library made by Start a new library has no galleries folder, and Encrypt said "No such
/// file or directory" with Start greyed out.
#[gpui_kit::test]
fn encrypt_a_new_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    keychain(cx);
    let (view, cx) = start(cx, env(d.path(), &[]));
    frames(cx);
    click(cx, "new-library");
    let data = d.path().join("Pictures/Stillroom");
    assert!(!data.join("images").exists(), "no galleries folder yet");
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2850.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-security");
    let key = open_dialog(cx, "convert-encrypt");
    assert!(!shows(cx, "It can't start: No such file or directory (os error 2)"));
    confirm_and_start(cx, &key);
    assert!(opened(&view, cx), "the library opens again");
    assert_eq!(key_state(&data, Some(&k(&key))), KeyState::Ok);
}

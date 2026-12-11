//! Start over in the window (ADR 0028): the dialog's lists, the typed phrase, an encrypted library's secret, the
//! steps outside the data folder (only this library's keychain entries, start at login only when ours), the cover,
//! the panic key and a lock closing it with nothing removed, and Choose folder after, which opens the same folder as
//! a first start.
#![allow(clippy::unwrap_used)]

use crate::common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MemoryKeychain, MezzotintApp, Screen};
use mezzotint_app::settings::Category;
use mezzotint_app::start_over_view::{KEY_HINT, NEEDS_KEY, SECRET_HINT, StartOverDialog, WRONG_SECRET};
use mezzotint_core::key::Key;
use mezzotint_core::passphrase::Params;
use std::path::{Path, PathBuf};
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const PASS: &str = "a passphrase I remember";
const FAST: Params = Params { m_kib: 64, t: 1, p: 1 };

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

/// Draws until `done`, letting background work and the executor's timers move on (up to ~10 s).
fn until(
    cx: &mut VisualTestContext,
    view: &Entity<MezzotintApp>,
    done: impl Fn(&MezzotintApp, &gpui_kit::App) -> bool,
) {
    for _ in 0..500 {
        frames(cx);
        if view.read_with(cx, |a, cx| done(a, cx)) {
            return;
        }
        cx.background_executor.advance_clock(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never came");
}

/// A library opened in the window, past the welcome.
fn opened<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    key: Option<&str>,
) -> (PathBuf, Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(home, key, &[("alpha", 2), ("beta", 1)]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    until(cx, &view, |a, _| a.library.is_some() && a.galleries.is_some());
    view.update(cx, |a, _| a.prefs.welcomed = true);
    frames(cx);
    (data, view, cx)
}

/// About's **Start over…**, and the dialog once its first plan has landed.
fn open_dialog(cx: &mut VisualTestContext, view: &Entity<MezzotintApp>) -> Entity<StartOverDialog> {
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    crate::common::settings_into_view(cx, "about-start-over");
    click(cx, "about-start-over");
    let dialog = view
        .read_with(cx, |a, _| a.start_over.as_ref().map(|(d, _)| d.clone()))
        .expect("the dialog opens");
    until(cx, view, |_, cx| dialog.read(cx).plan.is_some());
    dialog
}

fn type_in(cx: &mut VisualTestContext, dialog: &Entity<StartOverDialog>, secret: bool, text: &str) {
    let input = dialog.read_with(cx, |d, _| {
        if secret {
            d.secret.clone().unwrap()
        } else {
            d.phrase.clone()
        }
    });
    cx.update(|window, cx| input.update(cx, |i, cx| i.set_value(text.to_string(), window, cx)));
    frames(cx);
}

fn set_options(
    cx: &mut VisualTestContext,
    dialog: &Entity<StartOverDialog>,
    f: impl FnOnce(&mut mezzotint_core::start_over::Options),
) {
    dialog.update(cx, |d, cx| {
        let mut o = d.options;
        f(&mut o);
        d.set_options(o, cx);
    });
    frames(cx);
}

fn ready(cx: &mut VisualTestContext, dialog: &Entity<StartOverDialog>) -> bool {
    dialog.read_with(cx, StartOverDialog::ready)
}

/// Confirms and waits for the steps to end.
fn confirm(cx: &mut VisualTestContext, view: &Entity<MezzotintApp>) {
    click(cx, "start-over-confirm");
    until(cx, view, |a, _| a.start_over.is_none() && !a.starting_over);
}

fn choose_folder(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |a, _| matches!(a.screen, Screen::Start(_)))
}

#[gpui_kit::test]
fn start_over_flow(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), None);
    let dialog = open_dialog(cx, &view);
    let names: Vec<String> = dialog.read_with(cx, |d, _| {
        let plan = d.plan.as_ref().unwrap().as_ref().unwrap();
        plan.remove.iter().map(|e| e.path.display().to_string()).collect()
    });
    assert!(names.iter().any(|n| n.ends_with("mezzotint/index.db")), "{names:?}");
    assert!(
        !names.iter().any(|n| n.contains("/images")),
        "galleries stay: {names:?}"
    );
    let texts = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| t.text().to_string())
                .collect::<Vec<_>>()
        })
    };
    // grouped, with sizes; the files only behind Show the files
    let shown = texts(cx);
    assert!(
        shown.iter().any(|t| t == mezzotint_app::start_over_view::GROUPS[0]),
        "the group names it: {shown:?}"
    );
    assert!(!shown.iter().any(|t| t == "mezzotint/index.db"), "{shown:?}");
    click(cx, "start-over-show-files");
    let shown = texts(cx);
    assert!(
        shown.iter().any(|t| t == "mezzotint/index.db"),
        "the list names it: {shown:?}"
    );
    assert!(shown.iter().any(|t| t == "What stays"), "{shown:?}");
    type_in(cx, &dialog, false, "Start over");
    assert!(ready(cx, &dialog), "the phrase in any case");
    confirm(cx, &view);
    assert!(choose_folder(&view, cx));
    assert!(view.read_with(cx, |a, _| a.library.is_none()));
    assert!(!data.join("mezzotint").exists(), "Mezzotint's own folder goes");
    assert!(data.join("images/alpha/gallery.json").exists(), "the galleries stay");
    assert!(!data.join("thumbs").exists() || std::fs::read_dir(data.join("thumbs")).unwrap().next().is_none());
}

#[gpui_kit::test]
fn wrong_phrase_keeps_button_disabled(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), None);
    let dialog = open_dialog(cx, &view);
    for typed in ["", "start", "start overs", "delete everything"] {
        type_in(cx, &dialog, false, typed);
        assert!(!ready(cx, &dialog), "{typed:?}");
        click(cx, "start-over-confirm");
        assert!(view.read_with(cx, |a, _| a.start_over.is_some() && a.library.is_some()));
    }
    // with the galleries ticked the phrase is the other one, and the button says so
    set_options(cx, &dialog, |o| o.galleries = true);
    until(cx, &view, |_, cx| dialog.read(cx).ready_plan().is_some());
    // the field's placeholder follows: it said "start over" while "delete everything" was asked for
    frames(cx);
    assert_eq!(dialog.read_with(cx, |d, _| d.phrase_hint), "delete everything");
    type_in(cx, &dialog, false, "start over");
    assert!(!ready(cx, &dialog));
    type_in(cx, &dialog, false, "delete everything");
    assert!(ready(cx, &dialog));
    assert!(data.join("mezzotint").exists());
}

#[gpui_kit::test]
fn cancel_writes_nothing(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), None);
    let before = mezzotint_app::qa::walk::tree_digest(&data, None);
    let dialog = open_dialog(cx, &view);
    set_options(cx, &dialog, |o| {
        o.galleries = true;
        o.site_definitions = true;
    });
    type_in(cx, &dialog, false, "delete everything");
    click(cx, "start-over-cancel");
    assert!(view.read_with(cx, |a, _| a.start_over.is_none() && a.library.is_some()));
    // Esc closes it too
    let _ = open_dialog(cx, &view);
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.start_over.is_none()));
    assert_eq!(mezzotint_app::qa::walk::tree_digest(&data, None), before);
}

#[gpui_kit::test]
fn encrypted_asks_for_key(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), Some(K1));
    let dialog = open_dialog(cx, &view);
    assert!(
        dialog.read_with(cx, |d, _| d.secret.is_some()),
        "it asks for the secret"
    );
    type_in(cx, &dialog, false, "start over");
    assert!(!ready(cx, &dialog), "not without the secret");
    type_in(cx, &dialog, true, "not the passphrase");
    assert!(ready(cx, &dialog));
    click(cx, "start-over-confirm");
    until(cx, &view, |_, cx| !dialog.read(cx).checking);
    assert_eq!(
        dialog.read_with(cx, |d, _| d.message.clone()).as_deref(),
        Some(WRONG_SECRET)
    );
    assert!(data.join("mezzotint").exists(), "nothing removed");
    type_in(cx, &dialog, true, K1);
    confirm(cx, &view);
    assert!(choose_folder(&view, cx));
    // the galleries stay sealed under the key, so the key's places stay
    assert!(data.join("key-check").exists());
    assert!(
        !data.join("mezzotint/index.db").exists(),
        "the rest of Mezzotint's folder goes"
    );
}

#[gpui_kit::test]
fn forget_key_needs_the_key_text(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let data = library(home.path(), Some(K1), &[("alpha", 2)]);
    mezzotint_core::passphrase::set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(home.path(), &vars));
    until(cx, &view, |a, _| a.library.is_some() && a.galleries.is_some());
    view.update(cx, |a, _| a.prefs.welcomed = true);
    let dialog = open_dialog(cx, &view);
    let hint = |cx: &mut VisualTestContext| dialog.read_with(cx, |d, _| d.secret_hint);
    assert_eq!(hint(cx), SECRET_HINT);
    set_options(cx, &dialog, |o| o.forget_key = true);
    // review 2026-12-02: the field no longer offers the passphrase its label refuses
    assert_eq!(hint(cx), KEY_HINT);
    until(cx, &view, |_, cx| dialog.read(cx).ready_plan().is_some());
    type_in(cx, &dialog, false, "start over");
    type_in(cx, &dialog, true, PASS);
    click(cx, "start-over-confirm");
    until(cx, &view, |_, cx| !dialog.read(cx).checking);
    assert_eq!(
        dialog.read_with(cx, |d, _| d.message.clone()).as_deref(),
        Some(NEEDS_KEY)
    );
    assert!(data.join("mezzotint/passphrase.json").exists());
    type_in(cx, &dialog, true, K1);
    confirm(cx, &view);
    assert!(!data.join("mezzotint/passphrase.json").exists(), "the key's places go");
    assert!(data.join("key-check").exists(), "the galleries stay, sealed");

    // without the tick, the passphrase does, and the passphrase stays
    let home = tempfile::tempdir().unwrap();
    let data = library(home.path(), Some(K1), &[("alpha", 2)]);
    mezzotint_core::passphrase::set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    view.update(cx, |a, cx| a.open(data.clone(), cx));
    until(cx, &view, |a, _| a.library.is_some() && a.galleries.is_some());
    view.update(cx, |a, _| a.prefs.welcomed = true);
    let dialog = open_dialog(cx, &view);
    type_in(cx, &dialog, false, "start over");
    type_in(cx, &dialog, true, PASS);
    confirm(cx, &view);
    assert!(
        data.join("mezzotint/passphrase.json").exists(),
        "kept for the next open"
    );
}

#[gpui_kit::test]
fn keychain_only_this_library(cx: &mut TestAppContext) {
    let chain = MemoryKeychain::default();
    let g = chain.clone();
    cx.update(|cx| cx.set_global(g));
    let home = tempfile::tempdir().unwrap();
    let data = library(home.path(), Some(K1), &[("alpha", 1)]);
    let id = mezzotint_core::backup::library_id_made(&data).unwrap();
    let ours = [
        format!("mezzotint://library-key/{id}"),
        format!("mezzotint://library-key-next/{id}"),
    ];
    let others = [
        "mezzotint://library-key".to_string(),
        "mezzotint://library-key/another-library".to_string(),
        "mezzotint://library-key-next/another-library".to_string(),
    ];
    {
        let mut m = chain.0.lock().unwrap();
        for url in ours.iter().chain(&others) {
            m.insert(url.clone(), zeroize::Zeroizing::new(K1.as_bytes().to_vec()));
        }
    }
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(home.path(), &vars));
    until(cx, &view, |a, _| a.library.is_some() && a.galleries.is_some());
    view.update(cx, |a, _| a.prefs.welcomed = true);
    let dialog = open_dialog(cx, &view);
    set_options(cx, &dialog, |o| o.forget_key = true);
    until(cx, &view, |_, cx| dialog.read(cx).ready_plan().is_some());
    type_in(cx, &dialog, false, "start over");
    type_in(cx, &dialog, true, K1);
    confirm(cx, &view);
    assert!(choose_folder(&view, cx));
    let m = chain.0.lock().unwrap();
    for url in &ours {
        assert!(!m.contains_key(url), "{url} goes");
    }
    for url in &others {
        assert!(m.contains_key(url), "{url} stays");
    }
}

#[gpui_kit::test]
fn start_at_login_only_when_marked(cx: &mut TestAppContext) {
    use mezzotint_app::background::{login_item, login_mark};
    let home = tempfile::tempdir().unwrap();
    let e = env(home.path(), &[]);
    let Some(item) = login_item(&|k: &str| e(k)) else {
        return;
    };
    let desktop = mezzotint_core::paths::config_dir(&|k: &str| e(k))
        .unwrap()
        .join("mezzotint/desktop.json");
    let write = |marked: bool| {
        std::fs::create_dir_all(desktop.parent().unwrap()).unwrap();
        std::fs::write(&desktop, r#"{"keepRunning":false}"#).unwrap();
        std::fs::create_dir_all(item.parent().unwrap()).unwrap();
        let mark = if marked { login_mark() } else { "" };
        std::fs::write(&item, format!("someone's own\n{mark}\n")).unwrap();
    };
    write(true);
    let (_, view, cx) = opened(cx, home.path(), None);
    let dialog = open_dialog(cx, &view);
    type_in(cx, &dialog, false, "start over");
    confirm(cx, &view);
    assert!(!desktop.exists(), "desktop.json goes");
    assert!(!item.exists(), "ours goes");

    // one without our mark stays
    write(false);
    let data = library(&home.path().join("second"), None, &[("alpha", 1)]);
    view.update(cx, |a, cx| a.open(data, cx));
    until(cx, &view, |a, _| a.library.is_some() && a.galleries.is_some());
    view.update(cx, |a, _| a.prefs.welcomed = true);
    let dialog = open_dialog(cx, &view);
    type_in(cx, &dialog, false, "start over");
    confirm(cx, &view);
    assert!(item.exists(), "not ours: left alone");
}

#[gpui_kit::test]
fn cover_closes_dialog(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), None);
    let dialog = open_dialog(cx, &view);
    type_in(cx, &dialog, false, "start over");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.start_over.is_none()),
        "closed under the cover"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.start_over.is_none()),
        "and not back after it"
    );
    // the action does nothing under the cover
    view.update(cx, MezzotintApp::toggle_hidden);
    cx.update(|window, cx| mezzotint_app::actions::run("app.start_over", window, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.start_over.is_none()));
    assert!(data.join("mezzotint").exists(), "nothing removed");
}

#[gpui_kit::test]
fn panic_closes_dialog(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), None);
    let dialog = open_dialog(cx, &view);
    type_in(cx, &dialog, false, "start over");
    view.update(cx, MezzotintApp::panic);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.start_over.is_none() && !a.starting_over));
    assert!(data.join("mezzotint").exists(), "nothing removed");
}

#[gpui_kit::test]
fn not_offered_when_locked(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), Some(K1));
    // a lock closes an open dialog, unfinished
    let dialog = open_dialog(cx, &view);
    type_in(cx, &dialog, false, "start over");
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.start_over.is_none() && a.library.is_none()));
    // and the action isn't there while locked
    let ran = cx.update(|window, cx| mezzotint_app::actions::run("app.start_over", window, cx));
    frames(cx);
    assert!(!ran, "not available on Key needed");
    assert!(view.read_with(cx, |a, _| a.start_over.is_none()));
    assert!(data.join("mezzotint").exists());
}

#[gpui_kit::test]
fn reopen_after_start_over(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), None);
    let dialog = open_dialog(cx, &view);
    type_in(cx, &dialog, false, "start over");
    confirm(cx, &view);
    let suggested = view.read_with(cx, |a, _| match &a.screen {
        Screen::Start(s) => Some(s.suggestion.clone()),
        _ => None,
    });
    assert_eq!(suggested.as_deref(), Some(data.as_path()), "the same folder suggested");
    click(cx, "start-this");
    until(cx, &view, |a, cx| {
        a.library.is_some() && a.galleries.as_ref().is_some_and(|g| g.read(cx).list.len() == 2)
    });
    assert!(view.read_with(cx, |a, _| a.welcome_shown()), "as on a first start");
}

/// Review 2026-12-02 (`about.png`): About's **Start over…** sits inside the window beside its line, which wraps.
#[gpui_kit::test]
fn about_start_over_button_on_screen(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (_data, view, cx) = opened(cx, home.path(), None);
    view.update(cx, |a, cx| a.open_settings(Category::About, cx));
    frames(cx);
    crate::common::settings_into_view(cx, "about-start-over");
    let (button, width) = cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        (window.find("about-start-over").bounds(), window.viewport_size().width)
    });
    assert!(button.right() <= width, "{button:?} past {width:?}");
}

// ---- Key needed with the key lost (ADR 0028 amended 2026-12-22) ----

/// A keyed library started with no key anywhere: Key needed, as at a first start.
fn key_needed<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
) -> (PathBuf, Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(home, Some(K1), &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    until(cx, &view, |a, _| {
        matches!(a.screen, Screen::KeyNeeded { after_lock: false, .. }) && !a.busy
    });
    (data, view, cx)
}

fn texts(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    })
}

fn drawn(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

/// **Lost the key?**, then **Delete this library…**, and the dialog once its plan has landed.
fn open_lost(cx: &mut VisualTestContext, view: &Entity<MezzotintApp>) -> Entity<StartOverDialog> {
    click(cx, "key-lost");
    click(cx, "key-lost-delete");
    let dialog = view
        .read_with(cx, |a, _| a.start_over.as_ref().map(|(d, _)| d.clone()))
        .expect("the dialog opens");
    until(cx, view, |_, cx| dialog.read(cx).plan.is_some());
    dialog
}

#[gpui_kit::test]
fn key_needed_opens_another_folder(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (_data, view, cx) = key_needed(cx, home.path());
    let other = library(&home.path().join("other"), None, &[("gamma", 1)]);
    click(cx, "key-open-other");
    assert!(cx.did_prompt_for_paths());
    let picked = other.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![picked]));
    until(cx, &view, |a, _| a.library.is_some());
    assert_eq!(
        view.read_with(cx, |a, _| a.library.as_ref().unwrap().paths().data_dir.clone()),
        other
    );
}

#[gpui_kit::test]
fn switch_library_with_no_library_open(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (_data, view, cx) = key_needed(cx, home.path());
    let ran = cx.update(|window, cx| mezzotint_app::actions::run("library.switch", window, cx));
    assert!(ran, "Switch library… on Key needed");
    frames(cx);
    click(cx, "start-open");
    let other = library(&home.path().join("other"), None, &[("gamma", 1)]);
    cx.simulate_path_prompt_response(move |_| Some(vec![other]));
    until(cx, &view, |a, _| a.library.is_some());
}

/// After a lock Switch library… isn't offered: the Locked card offers only the key.
#[gpui_kit::test]
fn switch_library_not_after_lock(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (_data, view, cx) = opened(cx, home.path(), Some(K1));
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    let ran = cx.update(|window, cx| mezzotint_app::actions::run("library.switch", window, cx));
    assert!(!ran, "not after a lock");
}

#[gpui_kit::test]
fn lost_key_card_says_where_to_look(cx: &mut TestAppContext) {
    use mezzotint_app::screens::{IN_KEYCHAIN, LOST_KEY, LOST_KEY_WHERE};
    let chain = MemoryKeychain::default();
    let g = chain.clone();
    cx.update(|cx| cx.set_global(g));
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = key_needed(cx, home.path());
    assert!(!drawn(cx, "key-lost-delete"), "behind the disclosure");
    click(cx, "key-lost");
    let shown = texts(cx);
    for t in [LOST_KEY, LOST_KEY_WHERE] {
        assert!(shown.iter().any(|s| s == t), "{t}: {shown:?}");
    }
    assert!(!shown.iter().any(|s| s == IN_KEYCHAIN), "no entry: {shown:?}");
    assert!(drawn(cx, "key-lost-delete"));
    click(cx, "key-lost");
    assert!(!drawn(cx, "key-lost-delete"), "folded again");

    // an entry of this library's own that didn't open it is named
    let id = mezzotint_core::backup::library_id_made(&data).unwrap();
    chain.0.lock().unwrap().insert(
        format!("mezzotint://library-key/{id}"),
        zeroize::Zeroizing::new(b"not the key".to_vec()),
    );
    click(cx, "key-lost");
    until(cx, &view, |a, _| a.key_lost_keychain);
    assert!(texts(cx).iter().any(|s| s == IN_KEYCHAIN));
}

#[gpui_kit::test]
fn delete_this_library_needs_the_phrase(cx: &mut TestAppContext) {
    let chain = MemoryKeychain::default();
    let g = chain.clone();
    cx.update(|cx| cx.set_global(g));
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = key_needed(cx, home.path());
    let id = mezzotint_core::backup::library_id_made(&data).unwrap();
    let ours = format!("mezzotint://library-key/{id}");
    let others = ["mezzotint://library-key", "mezzotint://library-key/another-library"];
    {
        let mut m = chain.0.lock().unwrap();
        for url in others.iter().copied().chain([ours.as_str()]) {
            m.insert(url.to_string(), zeroize::Zeroizing::new(b"wrong".to_vec()));
        }
    }
    let dialog = open_lost(cx, &view);
    assert!(dialog.read_with(cx, |d, _| d.is_key_lost() && d.secret.is_none()));
    let galleries = dialog.read_with(cx, |d, _| d.ready_plan().map(|p| p.galleries));
    assert_eq!(galleries, Some(2), "the sealed galleries, told apart without the key");
    for typed in ["", "start over", "delete everything."] {
        type_in(cx, &dialog, false, typed);
        assert!(!ready(cx, &dialog), "{typed:?}");
        click(cx, "start-over-confirm");
        assert!(data.join("key-check").exists(), "{typed:?}: nothing removed");
    }
    type_in(cx, &dialog, false, "delete everything");
    assert!(ready(cx, &dialog));
    confirm(cx, &view);
    assert!(choose_folder(&view, cx), "the first start, after");
    assert!(!data.join("key-check").exists() && !data.join("mezzotint").exists());
    assert!(
        std::fs::read_dir(data.join("images")).map_or(true, |d| d.count() == 0),
        "no gallery left"
    );
    let m = chain.0.lock().unwrap();
    assert!(!m.contains_key(&ours), "this library's entry goes");
    for url in others {
        assert!(m.contains_key(url), "{url} stays");
    }
}

#[gpui_kit::test]
fn delete_this_library_closes_with_nothing_removed(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = key_needed(cx, home.path());
    let before = mezzotint_app::qa::walk::tree_digest(&data, None);
    let closed = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |a, _| a.start_over.is_none() && !a.starting_over)
    };
    // Cancel, Esc, the cover, the panic key
    let dialog = open_lost(cx, &view);
    type_in(cx, &dialog, false, "delete everything");
    click(cx, "start-over-cancel");
    assert!(closed(&view, cx));
    click(cx, "key-lost");
    let dialog = open_lost(cx, &view);
    type_in(cx, &dialog, false, "delete everything");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(closed(&view, cx));
    // Show the files and back: Esc still closes it
    click(cx, "key-lost");
    open_lost(cx, &view);
    click(cx, "start-over-show-files");
    click(cx, "start-over-show-files");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(closed(&view, cx), "Esc after Show the files");
    click(cx, "key-lost");
    let dialog = open_lost(cx, &view);
    type_in(cx, &dialog, false, "delete everything");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(closed(&view, cx), "closed under the cover");
    // nor opened again under it
    cx.update(|window, cx| view.update(cx, |a, cx| a.open_key_lost(window, cx)));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(closed(&view, cx));
    click(cx, "key-lost");
    let dialog = open_lost(cx, &view);
    type_in(cx, &dialog, false, "delete everything");
    view.update(cx, MezzotintApp::panic);
    frames(cx);
    assert!(closed(&view, cx), "closed by the panic key");
    assert_eq!(mezzotint_app::qa::walk::tree_digest(&data, None), before);
}

/// A library locked a moment ago, or whose key is in the keychain or `.env` but isn't read after a lock, must not
/// look lost: the Locked card's Lost the key? only says where the key may be (no delete, no other folder), and the
/// dialog can't be opened there.
#[gpui_kit::test]
fn key_lost_never_after_lock(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (data, view, cx) = opened(cx, home.path(), Some(K1));
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| matches!(
        a.screen,
        Screen::KeyNeeded { after_lock: true, .. }
    )));
    assert!(!drawn(cx, "key-open-other"));
    cx.update(|window, cx| view.update(cx, |a, cx| a.open_key_lost(window, cx)));
    view.update(cx, MezzotintApp::toggle_key_lost);
    frames(cx);
    assert!(drawn(cx, "key-lost-text") && !drawn(cx, "key-lost-delete"));
    assert!(view.read_with(cx, |a, _| a.start_over.is_none() && !a.key_lost_keychain));
    assert!(data.join("key-check").exists() && data.join("mezzotint").exists());
}

/// The dialog is a centred modal (review 2026-12-11 L3), and every row of what goes and what stays is drawn whole
/// inside its list, none hidden in a short box of its own (L2).
#[gpui_kit::test]
fn dialog_centred_and_every_row_drawn(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (_data, view, cx) = opened(cx, home.path(), Some(K1));
    let dialog = open_dialog(cx, &view);
    click(cx, "start-over-show-files");
    let (goes, stays) = dialog.read_with(cx, |d, _| {
        let plan = d.plan.as_ref().unwrap().as_ref().unwrap();
        (plan.remove.len(), plan.keep.len())
    });
    assert!(goes > 2 && stays > 0, "{goes} {stays}");
    cx.update(|window, _| {
        let inside = |list: &'static str, row: (&'static str, usize)| {
            let (l, r) = (window.find(list).bounds(), window.find(row).bounds());
            assert!(
                r.top() >= l.top() && r.bottom() <= l.bottom() + gpui_kit::px(0.5),
                "{row:?} at {r:?} outside {list} at {l:?}"
            );
        };
        for i in 0..goes {
            inside("start-over-goes", ("start-over-goes", i));
        }
        for i in 0..stays {
            inside("start-over-stays", ("start-over-stays", i));
        }
        let (d, w) = (
            window.find("start-over-dialog").bounds(),
            window.find("start-over-backdrop").bounds(),
        );
        let gap = (d.top() - w.top()) - (w.bottom() - d.bottom());
        assert!(
            d.size.height >= w.size.height - gpui_kit::px(80.) || gap.abs() < gpui_kit::px(2.),
            "centred: {d:?} in {w:?}"
        );
    });
}

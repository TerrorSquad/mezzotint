//! Verify, Back up and Restore from Settings (ADR 0016): the damage list with Set aside (undoable, to the Trash), a
//! backup into a chosen folder with its last line, Check finding a flipped byte, and a purged gallery restored from
//! the backup with an Undo that sets it aside again.
#![allow(clippy::unwrap_used, clippy::case_sensitive_file_extension_comparisons)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::security_settings::NO_DAMAGE;
use mezzotint_core::library::OpenLibrary;
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const DAY: u64 = 86_400_000;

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
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| texts(window).iter().map(|t| t.text().to_string()).collect())
}

fn has(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

/// The app on Settings, tall enough that Security and Backup show without scrolling.
fn on_settings<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    data: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(3200.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-backup");
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> std::sync::Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn answer_picker(cx: &mut VisualTestContext, dir: PathBuf) {
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.directories && !options.files, "folders only");
        Some(vec![dir])
    });
    frames(cx);
}

/// A picture of the gallery folder `g`, by name.
fn first_picture(data: &Path, g: &str) -> String {
    let mut names: Vec<String> = std::fs::read_dir(data.join("images").join(g))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".png"))
        .collect();
    names.sort();
    names.remove(0)
}

#[gpui_kit::test]
fn verify_lists_and_sets_aside(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = on_settings(cx, d.path(), &data, None);
    click(cx, "settings-cat-security");
    click(cx, "verify-run");
    assert!(painted(cx).iter().any(|t| t == NO_DAMAGE), "a sound library");

    // a picture whose bytes are no longer what its name says
    let bad = first_picture(&data, "alpha");
    std::fs::write(data.join("images/alpha").join(&bad), b"not the picture").unwrap();
    click(cx, "verify-run");
    assert!(has(cx, "verify-row-0"), "listed: {:?}", painted(cx));
    let texts = painted(cx);
    // named by its place in the gallery, and the summary says the row's own words (review 2026-12-11 C5)
    assert!(
        ["picture 1: doesn't match its name", "picture 2: doesn't match its name"]
            .iter()
            .any(|w| texts.iter().any(|t| t == w)),
        "{texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains(&bad)),
        "never its content id: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "1 picture doesn't match its name"),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t == "alpha"), "with its gallery's title");
    click(cx, ("verify-set-aside", 0usize));
    assert!(!has(cx, "verify-row-0"), "gone from the list");
    let trash = lib(&view, cx).trash().unwrap();
    assert_eq!(trash.pictures.len(), 1, "in the Trash");
    assert!(!data.join("images/alpha").join(&bad).exists());
    click(cx, "toast-undo");
    assert!(data.join("images/alpha").join(&bad).exists(), "undone");

    // Open gallery goes there
    click(cx, "verify-run");
    click(cx, ("verify-open", 0usize));
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery("alpha".into())
    );
}

/// What Verify found outlives Settings: Galleries says how many files need attention, and Review goes back to the
/// list; a lock lets it go.
#[gpui_kit::test]
fn verify_banner_on_galleries(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = on_settings(cx, d.path(), &data, None);
    let bad = first_picture(&data, "alpha");
    std::fs::write(data.join("images/alpha").join(&bad), b"not the picture").unwrap();
    click(cx, "settings-cat-security");
    click(cx, "verify-run");
    assert!(has(cx, "verify-row-0"));
    // Settings left on another page: Review still lands on Security's list
    view.update(cx, |a, cx| {
        a.set_settings_category(mezzotint_app::settings::Category::Appearance, cx);
        a.go(Screen::Galleries, cx);
    });
    frames(cx);
    assert!(has(cx, "verify-banner"));
    let texts = painted(cx);
    assert!(texts.iter().any(|t| t == "1 file needs attention"), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains(&bad)), "counts, not names");
    click(cx, "verify-review");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Settings);
    assert!(has(cx, "verify-row-0"), "the list is still there");
    // dismissed, it stays away until the next run
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    click(cx, "verify-banner-dismiss");
    assert!(!has(cx, "verify-banner"));
}

#[gpui_kit::test]
fn backup_from_settings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let dest = d.path().join("drive");
    std::fs::create_dir(&dest).unwrap();
    let (view, cx) = on_settings(cx, d.path(), &data, Some(K1));
    assert!(painted(cx).iter().any(|t| t == "No backup yet"));
    click(cx, "backup-choose");
    answer_picker(cx, dest.clone());
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.backup.dir.clone()),
        Some(dest.to_string_lossy().into_owned())
    );
    click(cx, "backup-run");
    let b = view.read_with(cx, |a, _| a.prefs.backup.clone());
    assert!(b.last_ok && b.last_checked > 0 && b.last_ms.is_some(), "{b:?}");
    let line = format!("{} files checked", b.last_checked);
    assert!(
        painted(cx)
            .iter()
            .any(|t| t.starts_with("Last backup: today ") && t.ends_with(&line)),
        "{:?}",
        painted(cx)
    );

    click(cx, "backup-check");
    let fine = format!("The backup is fine: {} files checked.", b.last_checked);
    assert!(painted(cx).contains(&fine), "{:?}", painted(cx));

    // a byte flipped on the backup drive
    let g = std::fs::read_dir(dest.join("images"))
        .unwrap()
        .flatten()
        .find(|e| e.file_type().unwrap().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .unwrap()
        .path();
    let f = std::fs::read_dir(&g).unwrap().flatten().next().unwrap().path();
    let mut bytes = std::fs::read(&f).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 1;
    std::fs::write(&f, bytes).unwrap();
    click(cx, "backup-check");
    assert!(
        painted(cx)
            .iter()
            .any(|t| t == "1 file in the backup is damaged. Back up now copies it again."),
        "{:?}",
        painted(cx)
    );
}

#[gpui_kit::test]
fn restore_from_settings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let dest = d.path().join("drive");
    std::fs::create_dir(&dest).unwrap();
    let (view, cx) = on_settings(cx, d.path(), &data, None);
    click(cx, "backup-choose");
    answer_picker(cx, dest.clone());
    click(cx, "backup-run");
    assert!(view.read_with(cx, |a, _| a.prefs.backup.last_ok));

    // alpha trashed, then purged 30 days later (the test clock)
    let l = lib(&view, cx);
    let now = mezzotint_app::undo::now_ms();
    l.trash_gallery("alpha", now).unwrap();
    l.purge(
        now + (mezzotint_core::trash::KEEP_DAYS + 1) * DAY,
        &std::sync::atomic::AtomicBool::new(false),
    );
    assert!(!data.join("images/alpha").exists());
    drop(l);

    click(cx, "backup-restore");
    answer_picker(cx, dest.clone());
    let texts = painted(cx);
    assert!(
        texts.iter().any(|t| t == "alpha") && texts.iter().any(|t| t == "beta"),
        "{texts:?}"
    );
    click(cx, ("restore-row", 0usize));
    click(cx, "backup-restore-start");
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Restored 1 gallery."));
    assert_eq!(
        std::fs::read_dir(data.join("images/alpha")).unwrap().count(),
        3,
        "2 pictures and gallery.json"
    );
    assert!(data.join("images/beta").exists());
    // beta was never touched: nothing replaced, no second copy made
    assert!(!data.join("images/beta-2").exists());

    click(cx, "toast-undo");
    assert!(
        !data.join("images/alpha").exists(),
        "the restored gallery set aside again"
    );
    assert_eq!(lib(&view, cx).trash().unwrap().galleries.len(), 1);
}

#[gpui_kit::test]
fn backup_needs_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    for id in [
        "verify-run",
        "backup-run",
        "backup-choose",
        "backup-check",
        "backup-restore",
    ] {
        assert!(!has(cx, id), "{id} on Key needed");
    }
    // nor once a lock closes an open library
    view.update(cx, |a, cx| a.go(Screen::Settings, cx));
    frames(cx);
    for id in ["verify-run", "backup-run"] {
        assert!(!has(cx, id), "{id} without a library");
    }
}

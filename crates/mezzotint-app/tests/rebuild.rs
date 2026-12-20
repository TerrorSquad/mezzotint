//! The rebuild file in the window (ADR 0031): Settings › Backup › Rebuild file sets a folder and a passphrase and
//! **Write now** writes there; the schedule writes a minute after an open (and never under the cover or locked);
//! **Open rebuild file…** reads a file with its passphrase, shows what it holds, and **Download** makes the
//! galleries, queues their Repair and undoes; the cover closes it; and Choose folder's **Rebuild from a file…**
//! makes a library first.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::rebuild_view::{MISMATCH, SHORT, WRONG};
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::passphrase::CHEAP_NEW_WRAPS;
use mezzotint_core::rebuild::{self, Contents, FileRef, Gallery, RebuildKey};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const PASS: &str = "correct horse battery";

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

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn painted(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn type_into(cx: &mut VisualTestContext, id: &'static str, text: &str) {
    cx.update(|window, cx| window.click(id, cx));
    cx.run_until_parked();
    cx.simulate_input(text);
    frames(cx);
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    data: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    CHEAP_NEW_WRAPS.store(true, Ordering::SeqCst);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.downloads.is_some()),
        "opened, engine started"
    );
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(3200.)));
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".mzrebuild"))
        .collect();
    v.sort();
    v
}

/// A rebuild file with two galleries from example.org and one with no address, sealed with `PASS`.
fn rebuild_file(dir: &Path) -> PathBuf {
    CHEAP_NEW_WRAPS.store(true, Ordering::SeqCst);
    let g = |title: &str, n: usize| Gallery {
        title: title.into(),
        sources: vec![format!("https://example.org/g/{title}")],
        files: (0..n)
            .map(|i| FileRef {
                src: Some(format!("https://example.org/p/{title}-{i}.jpg")),
                page: None,
            })
            .collect(),
        tags: vec!["sea".into()],
        ..Gallery::default()
    };
    let c = Contents {
        version: rebuild::VERSION,
        galleries: vec![
            g("Harbour", 3),
            g("Cliffs", 2),
            Gallery {
                title: "Scanned at home".into(),
                ..Gallery::default()
            },
        ],
        ..Contents::default()
    };
    let path = dir.join("mezzotint-rebuild-20261210-101010.mzrebuild");
    let sealed = rebuild::seal(&serde_json::to_vec(&c).unwrap(), &RebuildKey::new(PASS).unwrap());
    std::fs::write(&path, sealed).unwrap();
    path
}

#[gpui_kit::test]
fn settings_sets_folder_and_passphrase_and_writes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, d.path(), &data, None);
    click(cx, "nav-settings");
    click(cx, "settings-cat-backup");
    let text = painted(cx);
    assert!(
        text.contains("Rebuild file folder") && text.contains("Choose a folder and set a passphrase"),
        "{text}"
    );

    // a folder inside the library is refused in plain words
    click(cx, "rebuild-choose");
    let inside = data.join("images");
    cx.simulate_path_prompt_response(move |_| Some(vec![inside]));
    frames(cx);
    assert!(
        painted(cx).contains("Pick a folder outside the library."),
        "{}",
        painted(cx)
    );

    let sync = d.path().join("sync");
    std::fs::create_dir(&sync).unwrap();
    click(cx, "rebuild-choose");
    let to = sync.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![to]));
    frames(cx);
    assert!(painted(cx).contains(&sync.display().to_string()));

    // typed twice, long enough
    click(cx, "rebuild-passphrase");
    type_into(cx, "rebuild-pass-new", "short");
    type_into(cx, "rebuild-pass-again", "short");
    click(cx, "rebuild-pass-save");
    assert!(painted(cx).contains(SHORT));
    type_into(cx, "rebuild-pass-new", PASS);
    type_into(cx, "rebuild-pass-again", "something else entirely");
    click(cx, "rebuild-pass-save");
    assert!(painted(cx).contains(MISMATCH));
    type_into(cx, "rebuild-pass-new", PASS);
    type_into(cx, "rebuild-pass-again", PASS);
    click(cx, "rebuild-pass-save");
    frames(cx);
    assert!(
        !cx.update(|window, _| window.try_find("rebuild-pass-new").is_some()),
        "the panel closed"
    );
    let s = rebuild::settings(&lib(&view, cx)).unwrap();
    assert!(s.ready(), "{s:?}");
    // the passphrase itself is kept nowhere in the library
    let own = std::fs::read(data.join("mezzotint").join(rebuild::FILE)).unwrap();
    assert!(!String::from_utf8_lossy(&own).contains(PASS));
    assert!(painted(cx).contains("Not written yet"));

    click(cx, "rebuild-write-now");
    frames(cx);
    let written = files_in(&sync);
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(painted(cx).contains("Last written today"), "{}", painted(cx));
    let c = rebuild::read_file(&sync.join(&written[0]), PASS).unwrap();
    assert_eq!(c.galleries.len(), 1);

    // off: the folder and passphrase forgotten, the file stays
    click(cx, "rebuild-turn-off");
    frames(cx);
    assert!(!rebuild::settings(&lib(&view, cx)).unwrap().ready());
    assert_eq!(files_in(&sync), written);
    assert!(
        painted(cx).contains("Choose a folder and set a passphrase"),
        "{}",
        painted(cx)
    );
    assert!(cx.update(|window, _| window.try_find("rebuild-turn-off").is_none()));
}

/// The first write a minute after the open, on the executor's clock; none under the cover (it waits for the cover
/// to come down) and none after a lock.
#[gpui_kit::test]
fn schedule_writes_after_a_minute_not_covered_or_locked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = open(cx, d.path(), &data, Some(K1));
    let sync = d.path().join("sync");
    std::fs::create_dir(&sync).unwrap();
    let l = lib(&view, cx);
    rebuild::set_dir(&l, &sync).unwrap();
    rebuild::set_passphrase(&l, PASS).unwrap();
    drop(l);
    cx.executor().advance_clock(Duration::from_secs(50));
    frames(cx);
    assert!(files_in(&sync).is_empty(), "not before the minute");
    cx.executor().advance_clock(Duration::from_secs(15));
    frames(cx);
    assert_eq!(files_in(&sync).len(), 1, "a minute after the open");

    // something changes, the cover goes up as the day ends: nothing is written under it
    let g = lib(&view, cx).every_gallery().unwrap()[0].name.clone();
    lib(&view, cx)
        .apply(&Edit::Note(g.clone(), "changed".into()), 0)
        .unwrap();
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.executor().advance_clock(Duration::from_secs(24 * 3600 + 5));
    frames(cx);
    assert_eq!(files_in(&sync).len(), 1, "nothing written under the cover");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.executor().advance_clock(Duration::from_secs(65));
    frames(cx);
    assert_eq!(files_in(&sync).len(), 2, "written once the cover came down");

    // locked: the timer stops with the library
    lib(&view, cx).apply(&Edit::Note(g, "again".into()), 0).unwrap();
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    cx.executor().advance_clock(Duration::from_hours(72));
    frames(cx);
    assert_eq!(files_in(&sync).len(), 2, "nothing written while locked");
}

fn open_dialog(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| mezzotint_app::actions::run("library.open_rebuild", window, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.rebuild.is_some()), "the dialog opened");
}

#[gpui_kit::test]
fn dialog_reads_summarises_downloads_and_undoes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let file = rebuild_file(d.path());
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, d.path(), &data, None);
    // the queued Repairs wait: nothing here may reach example.org
    view.update(cx, |a, cx| a.set_pause_everything(true, cx));
    open_dialog(&view, cx);
    assert!(painted(cx).contains("Rebuild from a file"));

    click(cx, "rebuild-file-choose");
    let f = file.clone();
    cx.simulate_path_prompt_response(move |o| {
        assert!(o.files && !o.directories, "a file");
        Some(vec![f])
    });
    frames(cx);
    assert!(painted(cx).contains(&file.display().to_string()));

    // a wrong passphrase says so plainly, and the field is made anew
    type_into(cx, "rebuild-file-pass", "not the passphrase at all");
    click(cx, "rebuild-file-open");
    frames(cx);
    assert!(painted(cx).contains(WRONG), "{}", painted(cx));
    let empty = view.read_with(cx, |a, cx| {
        a.rebuild.as_ref().unwrap().0.read(cx).pass.read(cx).value().is_empty()
    });
    assert!(empty, "the typed passphrase went with its field");

    type_into(cx, "rebuild-file-pass", PASS);
    click(cx, "rebuild-file-open");
    frames(cx);
    let text = painted(cx);
    assert!(
        text.contains("2 galleries from 1 site, 5 pictures. 1 more has no address and can't be fetched."),
        "{text}"
    );
    assert!(!text.contains("Scanned at home"));
    click(cx, "rebuild-list-missing");
    assert!(painted(cx).contains("Scanned at home"), "the no-address titles listed");
    assert!(
        lib(&view, cx).every_gallery().unwrap().is_empty(),
        "nothing made before Download"
    );

    click(cx, "rebuild-download");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.rebuild.is_none()), "closed after Download");
    let l = lib(&view, cx);
    let made = l.every_gallery().unwrap();
    assert_eq!(made.len(), 2, "{made:?}");
    assert!(made.iter().all(|g| g.tags == ["sea"]));
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    for g in &made {
        assert!(dl.repair_busy(&g.name), "{}'s Repair is queued", g.title);
    }
    assert!(painted(cx).contains("Rebuilding 2 galleries"), "{}", painted(cx));

    // Undo, from the toast, sets them aside
    click(cx, "toast-undo");
    frames(cx);
    l.sync().unwrap();
    assert!(l.every_gallery().unwrap().is_empty(), "undone: the galleries set aside");
    assert_eq!(l.trash().unwrap().galleries.len(), 2);
}

/// The cover closes the dialog with nothing done; the action does nothing under it.
#[gpui_kit::test]
fn cover_closes_the_dialog(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &data, None);
    open_dialog(&view, cx);
    type_into(cx, "rebuild-file-pass", PASS);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.rebuild.is_none()), "closed under the cover");
    cx.update(|window, cx| mezzotint_app::actions::run("library.open_rebuild", window, cx));
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.rebuild.is_none()),
        "not opened under the cover"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    // Esc closes it too
    open_dialog(&view, cx);
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.rebuild.is_none()), "Esc closed it");
}

/// The start screen's **Rebuild from a file…** makes the new library first, then the dialog opens on it.
#[gpui_kit::test]
fn first_screen_makes_a_library_then_asks_for_the_file(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = start(cx, env(d.path(), &[]));
    frames(cx);
    let suggestion = d.path().join("Pictures/Mezzotint");
    assert!(matches!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Start(s) if s.suggestion == suggestion));
    click(cx, "start-rebuild");
    frames(cx);
    assert!(suggestion.is_dir(), "the new library was made");
    assert!(view.read_with(cx, |a, _| a.library.is_some()));
    assert!(view.read_with(cx, |a, _| a.rebuild.is_some()), "then the dialog");
}

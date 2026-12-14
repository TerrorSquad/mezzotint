//! Drop to import, paste to bring in (M46 decision 5): folders dropped on the main area open Import planned from them;
//! picture files dropped, or a picture pasted on a grid, land as one edit with its undo; addresses pasted on a grid
//! wait in the arrivals panel. In memory only: no temporary file, no path kept or shown.
#![allow(clippy::unwrap_used)]

use crate::common;
use crate::looks::{files_under, indexed, red_and_blue, results, turn_on, until};

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ClipboardItem, Entity, ExternalPaths, FileDropEvent, Image, ImageFormat, InputEvent as _, TestAppContext,
    VisualTestContext,
};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::bring_in::{self, MAX_FILES};
use mezzotint_app::looks_view::Asked;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::SEALED_MAGIC;
use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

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

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn titles(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    let lib = lib(view, cx);
    lib.sync().unwrap();
    let mut t: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.title).collect();
    t.sort();
    t
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |a, _| a.screen.clone())
}

fn png(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(6, 6, image::Rgb([shade, 90, 255 - shade]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Files dragged in from another program and let go over the main area (right of the sidebar, mid-height).
fn drop_on_main(cx: &mut VisualTestContext, paths: &[PathBuf]) {
    let at = cx.update(|window, _| {
        let size = window.viewport_size();
        gpui_kit::point(size.width * 0.75, size.height * 0.6)
    });
    drop_at(cx, at, paths);
}

fn drop_at(cx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>, paths: &[PathBuf]) {
    cx.update(|window, cx| {
        let paths = ExternalPaths(paths.iter().cloned().collect());
        window.dispatch_event(FileDropEvent::Entered { position: at, paths }.to_platform_input(), cx);
        window.dispatch_event(FileDropEvent::Submit { position: at }.to_platform_input(), cx);
    });
    frames(cx);
}

/// The paste key, as the keyboard sends it on this system.
fn paste_key(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" });
    frames(cx);
}

fn clip_text(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

fn clip_picture(cx: &mut VisualTestContext, bytes: Vec<u8>) {
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, bytes)));
}

/// `<root>/<name>` with a picture, and a folder inside it with another.
fn folder(root: &Path, name: &str, shade: u8) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(dir.join("Inside")).unwrap();
    std::fs::write(dir.join("a.png"), png(shade)).unwrap();
    std::fs::write(dir.join("Inside/b.png"), png(shade + 1)).unwrap();
    dir
}

fn planned(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |a, cx| {
        a.import
            .as_ref()
            .map_or_else(Vec::new, |v| v.read(cx).plan.iter().map(|g| g.title.clone()).collect())
    })
}

fn import_message(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, cx| {
        a.import
            .as_ref()
            .and_then(|v| v.read(cx).message.as_ref().map(ToString::to_string))
    })
}

#[gpui_kit::test]
fn dropped_folder_opens_import_planned(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let trip = folder(d.path(), "Trip", 1);
    let (view, cx) = open(cx, &data, d.path(), None);
    drop_on_main(cx, &[trip]);
    assert_eq!(screen(&view, cx), Screen::Import);
    assert_eq!(planned(&view, cx), ["Trip", "Inside"]);
    assert_eq!(titles(&view, cx), ["alpha"], "Import still waits for its own click");
}

#[gpui_kit::test]
fn dropped_folders_plan_together(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (trip, sea) = (folder(d.path(), "Trip", 1), folder(d.path(), "Sea", 5));
    let (view, cx) = open(cx, &data, d.path(), None);
    // Trip's own Inside folder dropped as well is listed once
    drop_on_main(cx, &[trip.clone(), sea, trip.join("Inside")]);
    assert_eq!(planned(&view, cx), ["Trip", "Inside", "Sea", "Inside"]);
    assert_eq!(import_message(&view, cx), None);

    // a folder that won't read is named by its name, never its path; the others still plan
    let shut = d.path().join("Shut away");
    std::fs::create_dir(&shut).unwrap();
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    // root reads it anyway (a container): then there is nothing to name
    let unreadable = std::fs::read_dir(&shut).is_err();
    drop_on_main(cx, &[shut.clone(), trip]);
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(planned(&view, cx), ["Trip", "Inside"]);
    if !unreadable {
        return;
    }
    let m = import_message(&view, cx).unwrap();
    assert_eq!(m, "Shut away can't be read.");
    assert!(!m.contains(&d.path().to_string_lossy().into_owned()));
}

#[gpui_kit::test]
fn dropped_pictures_make_one_gallery_one_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let holiday = d.path().join("Holiday");
    std::fs::create_dir_all(&holiday).unwrap();
    let files: Vec<PathBuf> = (0..3)
        .map(|i| {
            let f = holiday.join(format!("p{i}.png"));
            std::fs::write(&f, png(10 + i)).unwrap();
            f
        })
        .collect();
    let (view, cx) = open(cx, &data, d.path(), None);
    let (undo_before, _) = view.read_with(cx, |a, _| a.undo.depths());
    drop_on_main(cx, &files);
    assert_eq!(
        titles(&view, cx),
        ["Holiday", "alpha"],
        "one gallery named after their folder"
    );
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("Added a gallery from the dropped pictures.")
    );
    let made = lib(&view, cx)
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == "Holiday")
        .unwrap();
    assert_eq!(made.count, 3);
    assert_eq!(
        view.read_with(cx, |a, _| a.undo.depths()).0,
        undo_before + 1,
        "one undo step"
    );
    for f in &files {
        assert!(f.exists(), "the dropped files stay where they were");
    }
    view.update(cx, MezzotintApp::undo_last);
    frames(cx);
    assert_eq!(titles(&view, cx), ["alpha"], "one Undo takes the whole gallery back");
}

#[gpui_kit::test]
fn dropped_pictures_into_open_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let files: Vec<PathBuf> = (0..2)
        .map(|i| {
            let f = d.path().join(format!("p{i}.png"));
            std::fs::write(&f, png(40 + i)).unwrap();
            f
        })
        .collect();
    let (view, cx) = open(cx, &data, d.path(), None);
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    drop_on_main(cx, &files);
    assert_eq!(toast(&view, cx).as_deref(), Some("Added 2 pictures to this gallery."));
    assert_eq!(titles(&view, cx), ["alpha", "beta"], "no new gallery");
    let count = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        lib(view, cx)
            .galleries()
            .unwrap()
            .into_iter()
            .find(|g| g.title == "alpha")
            .unwrap()
            .count
    };
    assert_eq!(count(&view, cx), 3);
    view.update(cx, MezzotintApp::undo_last);
    frames(cx);
    assert_eq!(count(&view, cx), 1, "Undo sets them aside");
}

#[gpui_kit::test]
fn dropped_non_pictures_counted(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let pic = d.path().join("pic.png");
    std::fs::write(&pic, png(60)).unwrap();
    let (notes, list) = (d.path().join("notes.txt"), d.path().join("list.csv"));
    std::fs::write(&notes, "hello").unwrap();
    std::fs::write(&list, "a,b").unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    drop_on_main(cx, &[pic, notes.clone(), list.clone()]);
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("Added a gallery from the dropped picture. 2 files left out: they aren't pictures Mezzotint reads.")
    );
    assert_eq!(titles(&view, cx).len(), 2);

    // nothing a picture: nothing made, the count said
    drop_on_main(cx, &[notes, list]);
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("2 files left out: they aren't pictures Mezzotint reads.")
    );
    assert_eq!(titles(&view, cx).len(), 2);
}

#[gpui_kit::test]
fn drop_caps_refuse_too_many(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let many = d.path().join("Many");
    std::fs::create_dir_all(&many).unwrap();
    let bytes = png(70);
    let files: Vec<PathBuf> = (0..=MAX_FILES)
        .map(|i| {
            let f = many.join(format!("{i}.png"));
            std::fs::write(&f, &bytes).unwrap();
            f
        })
        .collect();
    let (view, cx) = open(cx, &data, d.path(), None);
    drop_on_main(cx, &files);
    assert_eq!(toast(&view, cx).as_deref(), Some(bring_in::TOO_MANY));
    assert_eq!(titles(&view, cx), ["alpha"], "nothing read, nothing made");
}

#[gpui_kit::test]
fn drop_ignored_under_cover_and_locked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let trip = folder(d.path(), "Trip", 1);
    let pic = d.path().join("pic.png");
    std::fs::write(&pic, png(80)).unwrap();
    let (view, cx) = open(cx, &data, d.path(), Some(K1));

    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    drop_on_main(cx, &[trip.clone(), pic.clone()]);
    // called directly too: the guard, not only the cover's missing drop target
    view.update_in(cx, |a, window, cx| {
        a.dropped(&ExternalPaths([pic.clone()].into_iter().collect()), window, cx);
    });
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries, "no Import under the cover");
    assert_eq!(titles(&view, cx), ["alpha"], "nothing came in under the cover");

    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()), "locked");
    drop_on_main(cx, &[trip, pic.clone()]);
    view.update_in(cx, |a, window, cx| {
        a.dropped(&ExternalPaths([pic].into_iter().collect()), window, cx);
    });
    frames(cx);
    assert!(
        matches!(screen(&view, cx), Screen::KeyNeeded { .. }),
        "still on Key needed"
    );
    let reopened = OpenLibrary::open(
        data.clone(),
        &|_| None,
        Some(mezzotint_core::key::Key::parse(K1).unwrap()),
    )
    .unwrap();
    reopened.sync().unwrap();
    assert_eq!(reopened.galleries().unwrap().len(), 1, "nothing written while locked");
}

/// Switch library… shows the start screen with the library still open: a drop there brings nothing in (it isn't the
/// library's screen), and neither does one on the definition editor.
#[gpui_kit::test]
fn drop_on_start_or_editor_does_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let trip = folder(d.path(), "Trip", 1);
    let pic = d.path().join("pic.png");
    std::fs::write(&pic, png(85)).unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    for screen_now in [None, Some(Screen::SiteEditor(None))] {
        match screen_now {
            None => view.update(cx, MezzotintApp::switch_library),
            Some(s) => view.update(cx, |a, cx| a.go(s, cx)),
        }
        frames(cx);
        let before = screen(&view, cx);
        assert!(!view.read_with(cx, |a, _| a.takes_drops()), "{before:?}");
        drop_on_main(cx, &[trip.clone(), pic.clone()]);
        view.update_in(cx, |a, window, cx| {
            a.dropped(
                &ExternalPaths([trip.clone(), pic.clone()].into_iter().collect()),
                window,
                cx,
            );
        });
        frames(cx);
        assert_eq!(screen(&view, cx), before, "no Import");
        assert_eq!(titles(&view, cx), ["alpha"], "nothing came in");
        assert_eq!(toast(&view, cx), None);
    }
}

#[gpui_kit::test]
fn drop_on_search_box_still_searches_by_picture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), None, &[("alpha", 6), ("beta", 4)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    turn_on(&view, cx, None);
    until(cx, "every picture looked at", |cx| indexed(&view, cx));
    let outside = d.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let dropped = outside.join("look-alike.png");
    image::RgbImage::from_pixel(32, 32, image::Rgb([200, 30, 20]))
        .save(&dropped)
        .unwrap();
    let at = cx.update(|window, _| window.find("search-drop").bounds().center());
    drop_at(cx, at, &[dropped]);
    let (title, _) = results(&view, cx);
    assert_eq!(title, "Like the dropped picture");
    assert!(matches!(&screen(&view, cx), Screen::Looks(f) if f.asked == Asked::Dropped));
    assert_eq!(
        titles(&view, cx),
        ["alpha", "beta"],
        "the main area's drop didn't also import it"
    );
    assert!(
        files_under(&data)
            .iter()
            .all(|f| !f.to_string_lossy().contains("look-alike"))
    );
}

#[gpui_kit::test]
fn paste_addresses_land_in_arrivals_not_downloading(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    // one address alone comes in too: a grid has no box for it to stay in
    clip_text(cx, "https://example.org/g/1");
    paste_key(cx);
    assert_eq!(screen(&view, cx), Screen::Downloads, "the arrivals panel shows");
    let rows = view.read_with(cx, |a, cx| {
        let panel = a.downloads_view.as_ref().unwrap().read(cx).arrivals.clone();
        panel.read(cx).rows.iter().map(|r| r.url.clone()).collect::<Vec<_>>()
    });
    assert_eq!(rows, ["https://example.org/g/1"]);
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    assert!(dl.snapshot().is_empty(), "no job queued before Download");

    // text with no address and no picture says so
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    clip_text(cx, "just some words");
    paste_key(cx);
    assert_eq!(toast(&view, cx).as_deref(), Some(bring_in::NOTHING_TO_PASTE));
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

#[gpui_kit::test]
fn paste_picture_makes_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    clip_picture(cx, png(90));
    paste_key(cx);
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("Added a gallery from the pasted picture.")
    );
    assert_eq!(titles(&view, cx), ["Pasted picture", "alpha"]);

    // on a gallery's screen it goes into that gallery
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    clip_picture(cx, png(91));
    paste_key(cx);
    assert_eq!(toast(&view, cx).as_deref(), Some("Added 1 picture to this gallery."));
    assert_eq!(titles(&view, cx), ["Pasted picture", "alpha"]);
}

#[gpui_kit::test]
fn paste_in_text_field_is_the_fields(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    let search = view.read_with(cx, |a, cx| a.galleries.as_ref().unwrap().read(cx).search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    frames(cx);
    clip_text(cx, "https://example.org/g/2");
    paste_key(cx);
    assert_eq!(
        search.read_with(cx, |s, _| s.value().to_string()),
        "https://example.org/g/2"
    );
    assert_eq!(screen(&view, cx), Screen::Galleries, "no arrival");
    assert!(view.read_with(cx, |a, _| a.inbox.is_empty()));
}

/// Every file under the temporary folder made since `before` (the test's own library left out) that holds `bytes`.
fn temp_copies(before: &BTreeSet<PathBuf>, own: &Path, bytes: &[u8]) -> Vec<PathBuf> {
    let mut todo: Vec<PathBuf> = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| !before.contains(p) && !own.starts_with(p) && !p.starts_with(own))
        .collect();
    let mut found = Vec::new();
    while let Some(p) = todo.pop() {
        // other tests come and go meanwhile: a file gone or unreadable is none of ours
        if p.is_dir() {
            if let Ok(rd) = std::fs::read_dir(&p) {
                todo.extend(rd.flatten().map(|e| e.path()));
            }
        } else if std::fs::read(&p).is_ok_and(|b| b == bytes) {
            found.push(p);
        }
    }
    found
}

#[gpui_kit::test]
fn paste_writes_no_temp_file(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    let before: BTreeSet<PathBuf> = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    let bytes = png(100);
    clip_picture(cx, bytes.clone());
    paste_key(cx);
    assert_eq!(titles(&view, cx), ["Pasted picture", "alpha"]);
    assert_eq!(temp_copies(&before, d.path(), &bytes), Vec::<PathBuf>::new());
}

#[gpui_kit::test]
fn keyed_paste_is_sealed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), Some(K1));
    let folders = |data: &Path| -> BTreeSet<PathBuf> {
        std::fs::read_dir(data.join("images"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| !p.file_name().unwrap().to_string_lossy().starts_with('.'))
            .collect()
    };
    let before = folders(&data);
    let bytes = png(110);
    clip_picture(cx, bytes.clone());
    paste_key(cx);
    assert_eq!(titles(&view, cx), ["Pasted picture", "alpha"]);
    let made: Vec<PathBuf> = folders(&data).difference(&before).cloned().collect();
    assert_eq!(made.len(), 1, "one new gallery folder");
    let files: Vec<PathBuf> = std::fs::read_dir(&made[0])
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    assert!(files.len() >= 2, "the picture and gallery.json: {files:?}");
    for f in files {
        let head = std::fs::read(&f).unwrap();
        assert!(head.starts_with(SEALED_MAGIC), "{f:?} is sealed");
        assert_ne!(head, bytes);
    }
}

/// A gallery a drop made reaches the rules as an import's does (`GalleryAdded { Import }`), not as a plugin's (which
/// only a rule naming plugins hears).
#[gpui_kit::test]
fn dropped_gallery_reaches_rules(cx: &mut TestAppContext) {
    use mezzotint_core::rules::{Action, Rule, When};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let pic = d.path().join("pic.png");
    std::fs::write(&pic, png(120)).unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    let rule = Rule {
        id: "arrivals".into(),
        name: "Arrivals".into(),
        on: true,
        when: vec![When::Added],
        matches: String::new(),
        match_all: true,
        actions: vec![Action::Tag(vec!["new".into()])],
        created: 1,
    };
    view.update(cx, |a, cx| a.change_rules("Rules".into(), vec![rule], cx));
    frames(cx);
    drop_on_main(cx, &[pic]);
    for _ in 0..2 {
        cx.executor().advance_clock(mezzotint_app::rules_run::RULES_POLL);
        frames(cx);
    }
    let made = lib(&view, cx)
        .every_gallery()
        .unwrap()
        .into_iter()
        .find(|g| g.title != "alpha")
        .unwrap();
    assert_eq!(made.tags, ["new"]);
}

/// The undo entry keeps the short words; only the toast says what a drop left out.
#[gpui_kit::test]
fn undo_entry_has_the_short_words(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (pic, notes) = (d.path().join("pic.png"), d.path().join("notes.txt"));
    std::fs::write(&pic, png(130)).unwrap();
    std::fs::write(&notes, "hello").unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    drop_on_main(cx, &[pic, notes]);
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("Added a gallery from the dropped picture. 1 file left out: it isn't a picture Mezzotint reads.")
    );
    view.update(cx, MezzotintApp::undo_last);
    frames(cx);
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("Undone: Add a gallery from the dropped picture")
    );
}

/// A drop whose edit fails (a disk that refuses the new folder) leaves nothing for the next gallery to take: the next
/// drop still reaches the rules as an import.
#[gpui_kit::test]
fn failed_drop_leaves_the_rules_straight(cx: &mut TestAppContext) {
    use mezzotint_core::rules::{Action, Rule, When};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (a, b) = (d.path().join("a.png"), d.path().join("b.png"));
    std::fs::write(&a, png(140)).unwrap();
    std::fs::write(&b, png(141)).unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    let rule = Rule {
        id: "arrivals".into(),
        name: "Arrivals".into(),
        on: true,
        when: vec![When::Added],
        matches: String::new(),
        match_all: true,
        actions: vec![Action::Tag(vec!["new".into()])],
        created: 1,
    };
    view.update(cx, |a, cx| a.change_rules("Rules".into(), vec![rule], cx));
    frames(cx);
    let images = data.join("images");
    std::fs::set_permissions(&images, std::fs::Permissions::from_mode(0o555)).unwrap();
    // root writes anyway (a container): then the first drop simply succeeds
    let refused = std::fs::File::create(images.join(".probe")).is_err();
    drop_on_main(cx, &[a]);
    std::fs::set_permissions(&images, std::fs::Permissions::from_mode(0o755)).unwrap();
    if refused {
        assert!(
            toast(&view, cx)
                .unwrap()
                .starts_with("Couldn't add a gallery from the dropped picture: "),
            "{:?}",
            toast(&view, cx)
        );
        assert_eq!(titles(&view, cx), ["alpha"]);
    }
    drop_on_main(cx, &[b]);
    for _ in 0..2 {
        cx.executor().advance_clock(mezzotint_app::rules_run::RULES_POLL);
        frames(cx);
    }
    let made: Vec<Vec<String>> = lib(&view, cx)
        .every_gallery()
        .unwrap()
        .into_iter()
        .filter(|g| g.title != "alpha")
        .map(|g| g.tags)
        .collect();
    assert!(!made.is_empty() && made.iter().all(|t| t == &["new"]), "{made:?}");
}

/// Two drops of folders in a row: the newer plan stands, whichever read finishes last.
#[gpui_kit::test]
fn newer_drop_plan_wins(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (trip, sea) = (folder(d.path(), "Trip", 1), folder(d.path(), "Sea", 5));
    let (view, cx) = open(cx, &data, d.path(), None);
    view.update(cx, |a, cx| a.go(Screen::Import, cx));
    frames(cx);
    let import = view.read_with(cx, |a, _| a.import.clone()).unwrap();
    import.update(cx, |v, cx| {
        v.plan_many(vec![trip], cx);
        v.plan_many(vec![sea], cx);
    });
    frames(cx);
    assert_eq!(planned(&view, cx), ["Sea", "Inside"]);
}

/// Folders dropped while an import runs leave its rows alone and say so; a plan that lands once an import has started
/// (a folder chosen, folders dropped just before) is dropped too.
#[gpui_kit::test]
fn drop_during_import_keeps_its_rows(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (trip, sea) = (folder(d.path(), "Trip", 1), folder(d.path(), "Sea", 5));
    let (view, cx) = open(cx, &data, d.path(), None);
    drop_on_main(cx, &[trip]);
    assert_eq!(planned(&view, cx), ["Trip", "Inside"]);
    let import = view.read_with(cx, |a, _| a.import.clone()).unwrap();
    // an import running (as Import's click sets it), and a plan asked for just before
    import.update(cx, |v, cx| {
        v.plan(sea.clone(), cx);
        v.plan_many(vec![sea.clone()], cx);
        v.progress = Some(Arc::new(mezzotint_core::verify::Progress::default()));
    });
    frames(cx);
    assert_eq!(planned(&view, cx), ["Trip", "Inside"], "the late plans landed nowhere");
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    drop_on_main(cx, std::slice::from_ref(&sea));
    assert_eq!(toast(&view, cx).as_deref(), Some(bring_in::IMPORT_RUNNING));
    assert_eq!(screen(&view, cx), Screen::Galleries, "Import's rows stay as they are");
    import.update(cx, |v, cx| v.plan(sea, cx));
    frames(cx);
    assert_eq!(planned(&view, cx), ["Trip", "Inside"]);
    import.update(cx, |v, _| v.progress = None);
}

#[gpui_kit::test]
fn paste_of_too_much_text_says_so(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), None);
    let text = format!("https://example.org/g/1 {}", "x".repeat(mezzotint_app::send::MAX_TEXT));
    clip_text(cx, &text);
    paste_key(cx);
    assert_eq!(toast(&view, cx).as_deref(), Some(bring_in::TOO_MUCH_TEXT));
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

/// The cover coming up while dropped files are read: they land nowhere.
#[gpui_kit::test]
fn cover_while_reading_brings_nothing_in(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let trip = folder(d.path(), "Trip", 1);
    let pic = d.path().join("pic.png");
    std::fs::write(&pic, png(150)).unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    view.update_in(cx, |a, window, cx| {
        a.dropped(&ExternalPaths([trip, pic].into_iter().collect()), window, cx);
        // before the read lands
        a.toggle_hidden(cx);
    });
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries, "no Import");
    assert_eq!(titles(&view, cx), ["alpha"], "nothing came in");
    assert_eq!(toast(&view, cx), None);
}

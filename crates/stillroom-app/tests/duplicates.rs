//! The Duplicates screen: Find, Keep left (an undoable set-aside), Not the same (its toast's Undo clears the mark),
//! and what a key-needed library and the cover show of it.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use image::{Rgb, RgbImage};
use std::path::{Path, PathBuf};
use stillroom_app::actions;
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::duplicates_screen::{DuplicatesView, Finding};
use stillroom_core::looks::duplicates::Pair;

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

fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

fn keys(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    frames(cx);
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

/// Soft blobs `seed` places: a resize keeps the dHash, and each seed hashes differently.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn scene(seed: u32, width: u32, height: u32) -> RgbImage {
    let s = seed as f32;
    RgbImage::from_fn(width, height, |x, y| {
        let (u, v) = (x as f32 / width as f32 * 6.0, y as f32 / height as f32 * 6.0);
        let red = ((u * (1.0 + s * 0.7)).sin() + (v * (1.3 + s * 0.4) + s).cos()) * 60.0 + 128.0;
        let green = ((u + v) * (0.5 + s * 0.3)).sin() * 100.0 + 128.0;
        Rgb([red as u8, green as u8, (255.0 - red) as u8])
    })
}

/// Two near-copy pairs in "alpha": pictures 0 and 1 are one scene at two sizes, 2 and 3 another.
fn copies(dir: &Path, key: Option<&str>) -> PathBuf {
    library_painted(dir, key, &[("alpha", 4)], &|i, _| {
        let seed = u32::try_from(i / 2).unwrap() + 1;
        if i % 2 == 0 {
            scene(seed, 96, 72)
        } else {
            scene(seed, 80, 60)
        }
    })
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<StillroomApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    view.update(cx, |a, _| a.prefs.welcomed = true);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn screen_view(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Entity<DuplicatesView> {
    view.read_with(cx, |a, _| a.duplicates.clone())
        .expect("the Duplicates screen")
}

/// Find duplicates, and wait for the finder (it runs off the UI thread).
fn find(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) {
    click(cx, "duplicates-find");
    let dups = screen_view(view, cx);
    for _ in 0..200 {
        frames(cx);
        if dups.read_with(cx, |d, _| matches!(d.finding, Finding::Done)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the finder never finished");
}

fn pair(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Option<(Pair, usize, usize)> {
    let dups = screen_view(view, cx);
    dups.read_with(cx, |d, _| d.current().map(|(i, at, of)| (d.pairs[i].clone(), at, of)))
}

fn aside(data: &Path, (g, f): &(String, String)) -> bool {
    data.join("images").join(g).join(format!("{f}.deleted")).is_file()
}

#[gpui_kit::test]
fn keep_left_sets_right_aside_and_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    assert!(cx.update(|window, cx| actions::run("app.go_duplicates", window, cx)));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Duplicates);
    // before a find, the screen says what fills it
    assert!(painted(cx).contains("resized or saved again"), "{}", painted(cx));
    find(&view, cx);
    let (first, at, of) = pair(&view, cx).expect("a pair");
    assert_eq!((at, of), (1, 2));
    cx.update(|window, _| {
        assert!(window.try_find("duplicate-left").is_some() && window.try_find("duplicate-right").is_some());
    });

    // the key for Keep left, as the registry binds it
    keys(cx, "1");
    assert!(aside(&data, &first.b), "the right one is set aside");
    assert!(!aside(&data, &first.a), "the left one stays");
    let (next, at, of) = pair(&view, cx).expect("the next pair");
    assert_ne!(next, first);
    assert_eq!((at, of), (1, 1));
    assert!(
        painted(cx).contains("Moved 1 picture to the Trash"),
        "the toast says so: {}",
        painted(cx)
    );

    let z = secondary("z", cx);
    keys(cx, &z);
    assert!(!aside(&data, &first.b), "undo puts it back");
    assert_eq!(
        pair(&view, cx).map(|p| (p.0, p.2)),
        Some((first, 2)),
        "and its pair is listed again"
    );
}

#[gpui_kit::test]
fn not_same_hides_pair(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let (first, _, _) = pair(&view, cx).unwrap();
    click(cx, "duplicate-not-same");
    assert_eq!(pair(&view, cx).map(|p| p.2), Some(1), "the pair left the list");
    assert!(painted(cx).contains("Marked as not the same"));

    find(&view, cx);
    let dups = screen_view(&view, cx);
    let listed = |cx: &mut VisualTestContext| dups.read_with(cx, |d, _| d.pairs.clone());
    assert_eq!(listed(cx).len(), 1, "Find again leaves it out");
    assert!(!listed(cx).contains(&first));

    click(cx, "toast-undo");
    find(&view, cx);
    assert!(listed(cx).contains(&first), "the toast's Undo cleared the mark");
    assert!(data.join("images/alpha").join(&first.a.1).is_file() && !aside(&data, &first.b));
}

#[gpui_kit::test]
fn duplicates_need_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    cx.update(|window, _| assert!(window.try_find("nav-duplicates").is_none(), "no Duplicates row"));
    let ids: Vec<&str> = cx.update(|window, cx| actions::available(window, cx).iter().map(|d| d.id).collect());
    assert!(!ids.contains(&"app.go_duplicates"), "{ids:?}");
    assert!(!cx.update(|window, cx| actions::run("app.go_duplicates", window, cx)));
}

#[gpui_kit::test]
fn duplicates_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), Some(K1));
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("STILLROOM_KEY", K1)]),
    );
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened with the key");
    click(cx, "nav-duplicates");
    find(&view, cx);
    assert!(painted(cx).contains("alpha"), "the gallery's title beside each side");
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    let text = painted(cx);
    assert!(
        !text.contains("alpha") && !text.contains("PNG"),
        "only the cover: {text}"
    );
    assert!(cx.update(|window, _| window.try_find("duplicate-left").is_none()));
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    assert!(painted(cx).contains("alpha"), "back as it was");
    assert_eq!(pair(&view, cx).map(|p| (p.1, p.2)), Some((1, 2)));
}

#[gpui_kit::test]
fn keep_left_then_right_sets_one_aside(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let (first, _, _) = pair(&view, cx).unwrap();
    // both keys before the first edit has landed: the second waits on it and is dropped, never a second set-aside
    cx.simulate_keystrokes("1 2");
    frames(cx);
    assert!(aside(&data, &first.b), "Keep left set the right one aside");
    assert!(!aside(&data, &first.a), "Keep right, pressed meanwhile, did nothing");
    let dups = screen_view(&view, cx);
    assert!(
        !dups.read_with(cx, |d, _| d.waiting()),
        "the next pair's choices are live"
    );
    let (next, _, _) = pair(&view, cx).unwrap();
    keys(cx, "2");
    assert!(aside(&data, &next.a), "and work on it");
}

#[gpui_kit::test]
fn find_survives_leaving_and_returning(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let dups = screen_view(&view, cx);
    let draw = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
    };
    // a second Find, still running while the screen is left and come back to (each frame without letting the
    // finder answer): reading the pair on show again must not void the finder's answer
    dups.update(cx, DuplicatesView::find);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    draw(cx);
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    draw(cx);
    frames(cx);
    assert!(
        dups.read_with(cx, |d, _| matches!(d.finding, Finding::Done)),
        "the finder's answer arrived"
    );
    assert!(!painted(cx).contains("Finding near copies"));
    assert_eq!(pair(&view, cx).map(|p| (p.1, p.2)), Some((1, 2)));
}

#[gpui_kit::test]
fn duplicates_blurred(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, StillroomApp::toggle_blur);
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    frames(cx);
    let dups = screen_view(&view, cx);
    let width = |cx: &mut VisualTestContext, at| {
        dups.read_with(cx, |d, _| d.shown_image(at).map(|i| i.size(0).width.0))
            .expect("a picture drawn")
    };
    assert!(width(cx, 0) <= 20 && width(cx, 1) <= 20, "only a blur of each");
    view.update(cx, StillroomApp::toggle_blur);
    frames(cx);
    assert!(width(cx, 0) > 20 && width(cx, 1) > 20, "blur off: the pictures");
}

/// Undo (the key, the menu, the palette) right after Not the same clears that mark, as the toast's Undo does, and
/// leaves the edit before it alone: it used to undo that earlier edit instead (found by the M32 crawler).
#[gpui_kit::test]
fn undo_after_not_same_clears_the_mark(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    let file = view.read_with(cx, |a, _| {
        a.library.as_ref().unwrap().pictures("alpha").unwrap()[0].file.clone()
    });
    view.update(cx, |a, cx| {
        a.apply_edit(
            stillroom_core::edits::Edit::Stars(vec![("alpha".into(), file, true)]),
            cx,
        );
    });
    frames(cx);
    let starred = std::fs::read(data.join("images/alpha/starred.json")).unwrap();
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let (first, _, _) = pair(&view, cx).unwrap();
    click(cx, "duplicate-not-same");
    cx.update(|window, cx| assert!(actions::run("edit.undo", window, cx)));
    frames(cx);
    assert_eq!(
        std::fs::read(data.join("images/alpha/starred.json")).unwrap(),
        starred,
        "the star before it stays"
    );
    find(&view, cx);
    let listed = screen_view(&view, cx).read_with(cx, |d, _| d.pairs.clone());
    assert!(listed.contains(&first), "Undo cleared the mark");
}

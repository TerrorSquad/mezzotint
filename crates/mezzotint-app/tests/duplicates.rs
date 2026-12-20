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
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::duplicates_screen::{Decision, DuplicatesView, Finding};
use mezzotint_core::edits::Edit;
use mezzotint_core::labels::Rated;
use mezzotint_core::looks::duplicates::Pair;
use std::path::{Path, PathBuf};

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
    copies_of(dir, key, 2)
}

/// `pairs` near-copy pairs in "alpha", each one scene at two sizes.
fn copies_of(dir: &Path, key: Option<&str>, pairs: usize) -> PathBuf {
    library_painted(dir, key, &[("alpha", pairs * 2)], &|i, _| {
        let seed = u32::try_from(i / 2).unwrap() + 1;
        if i % 2 == 0 {
            scene(seed, 96, 72)
        } else {
            scene(seed, 80, 60)
        }
    })
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    view.update(cx, |a, _| a.prefs.welcomed = true);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn screen_view(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<DuplicatesView> {
    view.read_with(cx, |a, _| a.duplicates.clone())
        .expect("the Duplicates screen")
}

/// Find duplicates, and wait for the finder (it runs off the UI thread).
fn find(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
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

fn pair(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<(Pair, usize, usize)> {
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
    assert_eq!((at, of), (2, 2), "the decided pair keeps its row; the next one shows");
    assert!(
        painted(cx).contains("Moved 1 picture to the Trash"),
        "the toast says so: {}",
        painted(cx)
    );

    let z = secondary("z", cx);
    keys(cx, &z);
    assert!(!aside(&data, &first.b), "undo puts it back");
    assert_eq!(
        pair(&view, cx).map(|p| (p.0, p.1)),
        Some((first, 1)),
        "and its pair shows again"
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
    assert_eq!(pair(&view, cx).map(|p| p.1), Some(2), "on to the next pair");
    let dups = screen_view(&view, cx);
    assert_eq!(
        dups.read_with(cx, |d, _| d.decision(0)),
        Some(Decision::NotSame),
        "its row says so"
    );
    assert!(painted(cx).contains("Marked as not the same"));

    find(&view, cx);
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
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened with the key");
    click(cx, "nav-duplicates");
    find(&view, cx);
    assert!(painted(cx).contains("alpha"), "the gallery's title beside each side");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let text = painted(cx);
    assert!(
        !text.contains("alpha") && !text.contains("PNG"),
        "only the cover: {text}"
    );
    assert!(cx.update(|window, _| window.try_find("duplicate-left").is_none()));
    view.update(cx, MezzotintApp::toggle_hidden);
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
    view.update(cx, MezzotintApp::toggle_blur);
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
    view.update(cx, MezzotintApp::toggle_blur);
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
            mezzotint_core::edits::Edit::Stars(vec![("alpha".into(), file, true)]),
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

fn decision(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, i: usize) -> Option<Decision> {
    screen_view(view, cx).read_with(cx, |d, _| d.decision(i))
}

fn at(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<usize> {
    pair(view, cx).map(|p| p.1)
}

fn row_drawn(cx: &mut VisualTestContext, i: usize) -> bool {
    cx.update(|window, _| window.try_find(("duplicate-row", i)).is_some())
}

/// The strip lists every pair; ↓ ↑ and a click on a row change the pair on show, and a row clicked takes the
/// keyboard for the strip.
#[gpui_kit::test]
fn strip_lists_and_moves(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies_of(d.path(), None, 3);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let n = screen_view(&view, cx).read_with(cx, |d, _| d.pairs.len());
    assert_eq!(n, 3);
    for i in 0..n {
        assert!(row_drawn(cx, i), "row {i}");
    }
    assert_eq!(at(&view, cx), Some(1));
    keys(cx, "down");
    assert_eq!(at(&view, cx), Some(2));
    keys(cx, "down down");
    assert_eq!(at(&view, cx), Some(3), "no wrap past the last");
    keys(cx, "up");
    assert_eq!(at(&view, cx), Some(2));
    cx.update(|window, cx| window.click(("duplicate-row", 0usize), cx));
    frames(cx);
    assert_eq!(at(&view, cx), Some(1), "a click shows its pair");
    let dups = screen_view(&view, cx);
    assert!(
        cx.update(|window, cx| dups.read(cx).strip_focus.is_focused(window)),
        "the strip has the keyboard"
    );
    keys(cx, "down");
    assert_eq!(at(&view, cx), Some(2), "and the arrows still move");
    // the strip reads thumbnails only: at most a placeholder and a thumbnail for each of its pictures
    let loads = dups.read_with(cx, DuplicatesView::strip_loads);
    assert!(loads > 0 && loads <= n * 2 * 2, "{loads}");
    assert!(
        dups.read_with(cx, |d, _| d.compare().is_none()),
        "nothing decoded at full size"
    );
}

/// A decision marks the pair's row and moves on to the next undecided pair; rows stay; undo takes the mark away and
/// puts the picture back; with every pair decided the screen says so.
#[gpui_kit::test]
fn decided_pairs_keep_their_rows(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies_of(d.path(), None, 3);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let first = pair(&view, cx).unwrap().0;
    // the middle one first: the choice then moves on below it, then round to the top (each choice waits for its
    // pair's sides to be read)
    keys(cx, "down");
    keys(cx, "3");
    assert_eq!(decision(&view, cx, 1), Some(Decision::KeptBoth));
    assert_eq!(at(&view, cx), Some(3));
    keys(cx, "1");
    assert_eq!(decision(&view, cx, 2), Some(Decision::KeptLeft));
    assert_eq!(at(&view, cx), Some(1), "round to the first undecided");
    keys(cx, "2");
    assert!(aside(&data, &first.a), "Keep right set the left one aside");
    assert_eq!(decision(&view, cx, 0), Some(Decision::KeptRight));
    assert_eq!(at(&view, cx), None, "every pair decided");
    let text = painted(cx);
    assert!(text.contains("All pairs looked at."), "{text}");
    assert!(text.contains("Kept right") && text.contains("Kept both"), "{text}");
    for i in 0..3 {
        assert!(row_drawn(cx, i), "row {i} stays");
    }
    // undo: the mark goes, the picture is back, and its pair shows
    let z = secondary("z", cx);
    keys(cx, &z);
    assert!(!aside(&data, &first.a));
    assert_eq!(decision(&view, cx, 0), None);
    assert_eq!(at(&view, cx), Some(1));
    assert_eq!(decision(&view, cx, 2), Some(Decision::KeptLeft), "the one before stays");
}

/// The toolbar's choices are the registry's actions: each button runs the same action as its key.
#[gpui_kit::test]
fn toolbar_choices_are_the_keys(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies_of(d.path(), None, 3);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let noted: Vec<(String, Option<&str>)> = cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        mezzotint_app::qa::noted()
            .into_iter()
            .map(|c| (format!("{}", c.id), c.action))
            .collect()
    });
    for (id, action) in [
        ("duplicate-keep-left", "duplicates.keep_left"),
        ("duplicate-keep-right", "duplicates.keep_right"),
        ("duplicate-keep-both", "duplicates.keep_both"),
        ("duplicate-not-same", "duplicates.not_same"),
    ] {
        assert!(
            noted.iter().any(|(n, a)| n.contains(id) && *a == Some(action)),
            "{id} runs {action}: {noted:?}"
        );
    }
    click(cx, "duplicate-keep-both");
    assert_eq!(decision(&view, cx, 0), Some(Decision::KeptBoth));
    keys(cx, "3");
    assert_eq!(decision(&view, cx, 1), Some(Decision::KeptBoth), "its key the same");
    click(cx, "duplicate-keep-left");
    assert_eq!(decision(&view, cx, 2), Some(Decision::KeptLeft));
    // a decided pair's choices wait for an undo: nothing sets its other picture aside too
    assert_eq!(at(&view, cx), None, "every pair decided");
    keys(cx, "up 2");
    assert_eq!(at(&view, cx), Some(3), "↑ with none on show: the last");
    assert_eq!(
        decision(&view, cx, 2),
        Some(Decision::KeptLeft),
        "Keep right did nothing"
    );
    assert!(!aside(
        &data,
        &screen_view(&view, cx).read_with(cx, |d, _| d.pairs[2].a.clone())
    ));
}

/// The toast after a Keep (bottom centre of the column) clears both pictures and the details under them, at the
/// smallest window and the smoke's: the room under the pair is kept for it (the owner's note, 2026-12-10).
#[gpui_kit::test]
fn toast_clears_the_details(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies_of(d.path(), None, 3);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    keys(cx, "1");
    assert!(painted(cx).contains("Moved 1 picture to the Trash"));
    for (w, h) in [(1024., 700.), (1280., 800.)] {
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(w), gpui_kit::px(h)));
        frames(cx);
        cx.update(|window, _| {
            let toast = window.try_find("toast").expect("the toast").bounds();
            for id in ["duplicate-left", "duplicate-right"] {
                let side = window.try_find(id).expect(id).bounds();
                assert!(
                    !side.intersects(&toast),
                    "{w}x{h}: the toast {toast:?} over {id} {side:?}"
                );
                // the details directly under their picture, not far below it at the area's foot
                let picture = window.find(format!("{id}-picture")).bounds();
                let details = window.find(format!("{id}-details")).bounds();
                assert!(
                    picture.size.height > gpui_kit::px(40.),
                    "{w}x{h}: {id}'s picture {picture:?}"
                );
                let gap = details.top() - picture.bottom();
                assert!(
                    gap >= gpui_kit::px(0.) && gap <= window.rem_size(),
                    "{w}x{h}: {id}'s details {details:?} {gap:?} under its picture {picture:?}"
                );
            }
            let strip = window.try_find("duplicates-strip").expect("the strip").bounds();
            assert!(
                !strip.intersects(&toast),
                "{w}x{h}: the toast {toast:?} over the strip {strip:?}"
            );
        });
    }
}

/// The toolbar says where you are ("Pair 1 of 3") whole in the smallest window, and at Larger text, where the count
/// gives way first (as every toolbar's does), keeps every choice whole and on screen.
#[gpui_kit::test]
fn toolbar_fits_at_larger_text(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let data = copies_of(d.path(), None, 3);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let meta = screen_view(&view, cx).read_with(cx, |d, _| d.where_text());
    assert_eq!(meta.as_deref(), Some("Pair 1 of 3"));
    for (w, h) in [(1024., 700.), (1280., 800.)] {
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(w), gpui_kit::px(h)));
        frames(cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            let rem = window.rem_size();
            let meta = window.find("toolbar-meta").bounds();
            let keep = window.find("duplicate-keep-left").bounds();
            // whole, with room to spare for "Pair 1 of 2,000" (three more characters, under 2 rem)
            assert!(meta.size.width >= rem * 4., "{w}x{h}: the count cut short: {meta:?}");
            assert!(
                keep.left() - meta.right() >= rem * 3.,
                "{w}x{h}: no room for a longer count: {meta:?} beside {keep:?}"
            );
        });
    }
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1024.), gpui_kit::px(700.)));
    cx.update(|window, cx| {
        let look = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    frames(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let width = window.viewport_size().width;
        let rem = window.rem_size();
        for id in [
            "duplicate-keep-left",
            "duplicate-keep-right",
            "duplicate-keep-both",
            "duplicate-not-same",
            "duplicates-more",
            "duplicates-find",
        ] {
            let b = window.find(id).bounds();
            assert!(
                b.left() >= gpui_kit::px(0.) && b.right() <= width,
                "{id} off screen: {b:?} in {width:?}"
            );
            // More is an icon; Find again keeps its name once the pairs are listed
            let least = if id == "duplicates-more" { rem * 1.2 } else { rem * 3. };
            assert!(b.size.width > least, "{id} squeezed: {b:?}");
        }
    });
}

/// A side's gallery title is a button to that gallery, with the side's picture under the keyboard.
#[gpui_kit::test]
fn side_title_goes_to_its_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let (p, _, _) = pair(&view, cx).expect("a pair");
    click(cx, "duplicate-right-gallery");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery(p.b.0.clone())
    );
    let grid = view
        .read_with(cx, |a, _| a.pictures.clone())
        .expect("the gallery's grid");
    assert_eq!(grid.read_with(cx, |g, _| g.cursor.clone()), Some(p.b));
}

/// Keep both is remembered: a new Find and a reopened library leave the pair out; its toast's Undo lists it again.
#[gpui_kit::test]
fn keep_both_is_remembered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let (first, _, _) = pair(&view, cx).unwrap();
    click(cx, "duplicate-keep-both");
    let dups = screen_view(&view, cx);
    assert_eq!(dups.read_with(cx, |d, _| d.decision(0)), Some(Decision::KeptBoth));
    assert!(painted(cx).contains("Kept both"), "the toast says so");
    let listed = |cx: &mut VisualTestContext| dups.read_with(cx, |d, _| d.pairs.clone());
    // the toast's Undo clears the mark: the pair is undecided again, and a Find lists it
    let z = secondary("z", cx);
    keys(cx, &z);
    assert_eq!(dups.read_with(cx, |d, _| d.decision(0)), None, "undecided again");
    find(&view, cx);
    assert!(listed(cx).contains(&first), "listed again after the undo");
    let at = listed(cx).iter().position(|p| *p == first).unwrap();
    dups.update(cx, |d, cx| d.select(at, cx));
    frames(cx);
    click(cx, "duplicate-keep-both");
    find(&view, cx);
    assert_eq!(listed(cx).len(), 1, "a new Find leaves it out");
    assert!(!listed(cx).contains(&first));
    // the library opened again (another one between): still left out
    let other = library(&d.path().join("other"), None, &[("beta", 1)]);
    view.update(cx, |a, cx| a.open(other.clone(), cx));
    frames(cx);
    std::thread::sleep(std::time::Duration::from_millis(150));
    cx.run_until_parked();
    view.update(cx, |a, cx| a.open(data.clone(), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "reopened");
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let again = screen_view(&view, cx).read_with(cx, |d, _| d.pairs.clone());
    assert_eq!(again.len(), 1);
    assert!(!again.contains(&first), "after a reopen too");
}

/// The bigger picture is on the left whatever order the finder met them in, and "Bigger" says so there.
#[gpui_kit::test]
fn bigger_on_the_left(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // the small copy first in the gallery and by offset
    let data = library_painted(d.path(), None, &[("alpha", 2)], &|i, _| {
        if i == 0 { scene(1, 80, 60) } else { scene(1, 96, 72) }
    });
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let (p, _, _) = pair(&view, cx).unwrap();
    let pictures = view.read_with(cx, |a, _| a.library.as_ref().unwrap().pictures("alpha").unwrap());
    let width = |f: &str| pictures.iter().find(|x| x.file == f).unwrap().width;
    assert_eq!(width(&p.a.1), Some(96), "the bigger on the left");
    assert_eq!(width(&p.b.1), Some(80));
    assert!(p.a_bigger);
    cx.update(|window, _| {
        let left = window.find("duplicate-left-details").bounds();
        let badge = texts(window)
            .into_iter()
            .find(|t| t.text() == "Bigger")
            .expect("the badge");
        assert!(
            left.contains(&badge.bounds().center()),
            "Bigger is under the left picture"
        );
    });
}

/// Keep all the bigger ones…: one batch at the chosen likeness, the smaller of each pair set aside, one undo.
#[gpui_kit::test]
fn keep_bigger_batch_and_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies_of(d.path(), None, 3);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let listed = screen_view(&view, cx).read_with(cx, |d, _| d.pairs.clone());
    assert_eq!(listed.len(), 3);
    assert!(cx.update(|window, cx| actions::run("duplicates.keep_bigger", window, cx)));
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.keep_bigger_ask.is_some()),
        "the dialog is up"
    );
    counted(&view, cx, 95);
    assert!(
        painted(cx).contains("Moves 3 smaller pictures to the Trash"),
        "{}",
        painted(cx)
    );
    click(cx, "keep-bigger-confirm");
    assert!(
        view.read_with(cx, |a, _| a.keep_bigger_ask.is_none()),
        "the dialog closed"
    );
    for p in &listed {
        assert!(aside(&data, &p.b), "the smaller one is set aside");
        assert!(!aside(&data, &p.a), "the bigger one stays");
    }
    let dups = screen_view(&view, cx);
    assert!(
        (0..3).all(|i| dups.read_with(cx, |d, _| d.decision(i)) == Some(Decision::KeptLeft)),
        "each row says so"
    );
    let z = secondary("z", cx);
    keys(cx, &z);
    for p in &listed {
        assert!(!aside(&data, &p.b), "one undo puts them all back");
    }
}

/// Esc and Cancel close Keep all the bigger ones… with nothing set aside.
#[gpui_kit::test]
fn keep_bigger_cancel(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let listed = screen_view(&view, cx).read_with(cx, |d, _| d.pairs.clone());
    assert!(cx.update(|window, cx| actions::run("duplicates.keep_bigger", window, cx)));
    frames(cx);
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.keep_bigger_ask.is_none()), "Esc closed it");
    assert!(cx.update(|window, cx| actions::run("duplicates.keep_bigger", window, cx)));
    frames(cx);
    click(cx, "keep-bigger-cancel");
    assert!(
        view.read_with(cx, |a, _| a.keep_bigger_ask.is_none()),
        "Cancel closed it"
    );
    assert!(
        listed.iter().all(|p| !aside(&data, &p.a) && !aside(&data, &p.b)),
        "nothing set aside"
    );
}

/// Waits for Keep all the bigger ones…' count at `at` % (it runs off the UI thread); the count.
fn counted(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, at: u32) -> usize {
    let dups = screen_view(view, cx);
    for _ in 0..500 {
        frames(cx);
        if let Some(n) = dups.read_with(cx, |d, _| d.bigger_count(at)) {
            return n;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the count never landed");
}

/// A grey picture whose dHash is `hash`: a 9×8 grid of flat blocks `scale` pixels wide, each row stepping up for a
/// set bit and down for a clear one.
fn hashed(hash: u64, scale: u32) -> RgbImage {
    let grid: Vec<[u8; 9]> = (0..8)
        .map(|y| {
            let mut row = [128u8; 9];
            for x in 0..8 {
                let bit = hash >> (63 - (y * 8 + x)) & 1 == 1;
                row[x + 1] = if bit { row[x] + 10 } else { row[x] - 10 };
            }
            row
        })
        .collect();
    RgbImage::from_fn(9 * scale, 8 * scale, |x, y| {
        let v = grid[(y / scale) as usize][(x / scale) as usize];
        Rgb([v, v, v])
    })
}

/// 65 copies of one picture at 65 sizes (2,080 pairs, all 100 % alike: the list holds only them), then a pair
/// 96 % alike and one 90 % alike, neither listed.
fn clustered(dir: &Path) -> PathBuf {
    library_painted(dir, None, &[("alpha", 69)], &|i, _| match i {
        0..65 => hashed(0x0123_4567_89ab_cdef, u32::try_from(i).unwrap() + 1),
        65 => hashed(0xf0e1_d2c3_b4a5_9687, 3),
        66 => hashed(0xf0e1_d2c3_b4a5_9687 ^ 0b11, 2),
        67 => hashed(0x5a5a_3c3c_0ff0_6996, 3),
        _ => hashed(0x5a5a_3c3c_0ff0_6996 ^ 0b11_1111, 2),
    })
}

fn aside_count(data: &Path) -> usize {
    std::fs::read_dir(data.join("images/alpha"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".deleted"))
        .count()
}

/// Keep all the bigger ones… counts every pair in the library, not only the listed 2,000: the count grows as the
/// level drops, a newer level's count wins, and Move to Trash sets the counted batch aside as one undo step.
#[gpui_kit::test]
fn keep_bigger_counts_every_pair(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = clustered(d.path());
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let dups = screen_view(&view, cx);
    let listed = dups.read_with(cx, |d, _| d.pairs.clone());
    assert!(dups.read_with(cx, |d, _| d.more));
    assert!(listed.iter().all(|p| p.distance == 0), "the list is all identical");
    assert!(cx.update(|window, cx| actions::run("duplicates.keep_bigger", window, cx)));
    // the count runs off the UI thread: the dialog says so meanwhile
    assert!(painted(cx).contains("Counting…"), "{}", painted(cx));
    assert_eq!(counted(&view, cx, 95), 65);
    view.update(cx, |a, cx| a.keep_bigger_at(100, cx));
    assert_eq!(counted(&view, cx, 100), 64);
    // an older level's count never lands over a newer one
    view.update(cx, |a, cx| {
        a.keep_bigger_at(95, cx);
        a.keep_bigger_at(90, cx);
    });
    assert_eq!(counted(&view, cx, 90), 66);
    assert_eq!(
        dups.read_with(cx, |d, _| d.bigger_count(95)),
        None,
        "the stale count was dropped"
    );
    assert!(
        painted(cx).contains("Moves 66 smaller pictures to the Trash"),
        "{}",
        painted(cx)
    );
    click(cx, "keep-bigger-confirm");
    assert_eq!(aside_count(&data), 66);
    let gone: Vec<String> = std::fs::read_dir(data.join("images/alpha"))
        .unwrap()
        .filter_map(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .strip_suffix(".deleted")
                .map(str::to_string)
        })
        .collect();
    assert!(
        gone.iter().any(|f| !listed.iter().any(|p| &p.a.1 == f || &p.b.1 == f)),
        "a picture from a pair not listed went too"
    );
    let z = secondary("z", cx);
    keys(cx, &z);
    assert_eq!(aside_count(&data), 0, "one undo puts them all back");
}

/// Applies `edits` as one change through the app's edit path, and waits for it.
fn mark(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, edits: Vec<Edit>) {
    view.update(cx, |a, cx| a.apply_edit(Edit::Batch(edits), cx));
    frames(cx);
}

/// A picture's tags, rating and star, as the library holds them.
fn marks_of(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
    (g, f): &(String, String),
) -> (Vec<String>, u8, bool) {
    view.read_with(cx, |a, _| {
        let lib = a.library.as_ref().unwrap();
        let tags = lib
            .tagged_pictures(Some(g))
            .unwrap()
            .remove(&(g.clone(), f.clone()))
            .unwrap_or_default();
        let mut tags = tags;
        // the library keeps a picture's tags in its own order
        tags.sort();
        let rating = lib.picture_ratings().unwrap().get(f).copied().unwrap_or(0);
        let starred = lib.pictures(g).unwrap().iter().any(|p| p.file == *f && p.starred);
        (tags, rating, starred)
    })
}

fn tags(list: &[&str]) -> Vec<String> {
    list.iter().map(|t| (*t).to_string()).collect()
}

/// The edits that give `p` these tags, this rating and a star.
fn marked((g, f): &(String, String), list: &[&str], rating: u8, star: bool) -> Vec<Edit> {
    let mut edits = vec![
        Edit::PictureTags(vec![(g.clone(), f.clone(), tags(list))]),
        Edit::Ratings(vec![(Rated::Picture(f.clone()), rating)]),
    ];
    if star {
        edits.push(Edit::Stars(vec![(g.clone(), f.clone(), true)]));
    }
    edits
}

fn last_label(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.undo.labels().0.last().cloned())
}

/// Duplicates on show with its first pair, the right (smaller) one marked `right`, the left `left`.
fn pair_marked(
    cx: &mut TestAppContext,
    left: (&[&str], u8, bool),
    right: (&[&str], u8, bool),
    f: impl FnOnce(&Entity<MezzotintApp>, &mut VisualTestContext, &Path, Pair),
) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let (p, _, _) = pair(&view, cx).unwrap();
    // marked after the sides were read: the screen reads them again before a Keep carries anything
    let mut edits = marked(&p.a, left.0, left.1, left.2);
    edits.extend(marked(&p.b, right.0, right.1, right.2));
    mark(&view, cx, edits);
    f(&view, cx, &data, p);
}

/// Keep left brings the right one's tags (all of them), its higher rating and its star, and says so.
#[gpui_kit::test]
fn keep_carries_tags_rating_and_star(cx: &mut TestAppContext) {
    pair_marked(
        cx,
        (&["sea"], 2, false),
        (&["dusk", "sea"], 4, true),
        |view, cx, data, p| {
            keys(cx, "1");
            assert!(aside(data, &p.b), "the right one went to the Trash");
            assert_eq!(marks_of(view, cx, &p.a), (tags(&["dusk", "sea"]), 4, true));
            let label = "Kept the left picture with the right one's tags, rating and star";
            assert_eq!(last_label(view, cx).as_deref(), Some(label));
            assert!(painted(cx).contains(label), "the toast says so: {}", painted(cx));
        },
    );
}

/// With nothing the kept one lacks, a Keep is the plain move to the Trash it always was.
#[gpui_kit::test]
fn keep_carries_nothing_when_kept_has_it_all(cx: &mut TestAppContext) {
    pair_marked(
        cx,
        (&["sea", "dusk"], 5, true),
        (&["dusk"], 3, true),
        |view, cx, data, p| {
            keys(cx, "1");
            assert!(aside(data, &p.b));
            assert_eq!(marks_of(view, cx, &p.a), (tags(&["dusk", "sea"]), 5, true));
            assert_eq!(last_label(view, cx).as_deref(), Some("Moved 1 picture to the Trash"));
        },
    );
}

/// One Undo takes a carrying Keep back whole: the picture out of the Trash and the kept one's marks as they were.
#[gpui_kit::test]
fn keep_and_carry_undo_as_one(cx: &mut TestAppContext) {
    pair_marked(cx, (&["sea"], 2, false), (&["dusk"], 4, true), |view, cx, data, p| {
        let depth = view.read_with(cx, |a, _| a.undo.depths().0);
        keys(cx, "1");
        assert_eq!(view.read_with(cx, |a, _| a.undo.depths().0), depth + 1, "one step");
        let z = secondary("z", cx);
        keys(cx, &z);
        assert!(!aside(data, &p.b), "back from the Trash");
        assert_eq!(
            marks_of(view, cx, &p.a),
            (tags(&["sea"]), 2, false),
            "the marks as they were"
        );
        assert_eq!(view.read_with(cx, |a, _| a.undo.depths().0), depth);
        // the pair is undecided again, read again, and a Keep carries again
        keys(cx, "1");
        assert_eq!(marks_of(view, cx, &p.a), (tags(&["dusk", "sea"]), 4, true));
    });
}

/// One file in two galleries shares its rating (ratings are by file name): only the tags and star come over.
#[gpui_kit::test]
fn identical_files_dont_carry_rating(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_painted(d.path(), None, &[("alpha", 1), ("beta", 1)], &|_, _| scene(1, 96, 72));
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let (p, _, _) = pair(&view, cx).unwrap();
    assert!(p.identical && p.a.1 == p.b.1, "{p:?}");
    let mut edits = marked(&p.a, &[], 2, false);
    edits.extend(marked(&p.b, &["x"], 0, true));
    edits.push(Edit::Ratings(vec![(Rated::Picture(p.b.1.clone()), 4)]));
    mark(&view, cx, edits);
    keys(cx, "1");
    assert!(aside(&data, &p.b));
    assert_eq!(marks_of(&view, cx, &p.a), (tags(&["x"]), 4, true));
    assert_eq!(
        last_label(&view, cx).as_deref(),
        Some("Kept the left picture with the right one's tags and star")
    );
}

/// Each side's green chips say what it has over the other, in words.
#[gpui_kit::test]
fn sides_show_what_is_better(cx: &mut TestAppContext) {
    pair_marked(cx, (&[], 0, false), (&["a", "b"], 4, true), |_, cx, _, _| {
        cx.update(|window, _| {
            let chip = |side: &'static str, n: usize| window.try_find((side, n)).map(|c| c.bounds());
            assert!(chip("duplicate-left-better", 0).is_some() && chip("duplicate-left-better", 1).is_none());
            assert!((0..3).all(|n| chip("duplicate-right-better", n).is_some()));
            assert!(chip("duplicate-right-better", 3).is_none());
            let (left, right) = (
                window.find("duplicate-left-details").bounds(),
                window.find("duplicate-right-details").bounds(),
            );
            let at = |word: &str| {
                texts(window)
                    .into_iter()
                    .find(|t| t.text() == word)
                    .unwrap_or_else(|| panic!("{word} drawn"))
                    .bounds()
                    .center()
            };
            assert!(left.contains(&at("Bigger")));
            for word in ["More tags", "Rated higher", "Starred"] {
                assert!(right.contains(&at(word)), "{word} on the right");
            }
        });
        // chips aren't controls
        let noted: Vec<String> = cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
            mezzotint_app::qa::noted()
                .into_iter()
                .map(|c| format!("{}", c.id))
                .collect()
        });
        assert!(!noted.iter().any(|id| id.contains("better")), "{noted:?}");
    });
}

/// A Keep waits until the pair on show is read: before that it would carry nothing it can't see.
#[gpui_kit::test]
fn keep_waits_for_sides(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies_of(d.path(), None, 3);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let dups = screen_view(&view, cx);
    let second = dups.read_with(cx, |d, _| d.pairs[1].clone());
    let unread = dups.update(cx, |d, cx| {
        d.select(1, cx);
        let can = d.can_decide();
        d.keep(0, cx);
        can
    });
    assert!(!unread, "not until its sides are read");
    frames(cx);
    assert!(!aside(&data, &second.b), "the Keep did nothing");
    assert!(dups.read_with(cx, |d, _| d.can_decide()), "read now");
    keys(cx, "1");
    assert!(aside(&data, &second.b));
}

/// A carrying Keep's words read right in "Couldn't …".
#[gpui_kit::test]
fn carry_label_reads_in_couldnt(cx: &mut TestAppContext) {
    pair_marked(cx, (&[], 0, false), (&["dusk"], 0, false), |view, cx, _, _| {
        keys(cx, "1");
        let label = last_label(view, cx).unwrap();
        assert_eq!(label, "Kept the left picture with the right one's tags");
        assert_eq!(
            mezzotint_app::undo::as_failed(&label),
            "keep the left picture with the right one's tags"
        );
    });
}

/// Keep all the bigger ones… carries nothing: the smaller ones go to the Trash with their marks.
#[gpui_kit::test]
fn keep_bigger_batch_unchanged(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies_of(d.path(), None, 3);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let listed = screen_view(&view, cx).read_with(cx, |d, _| d.pairs.clone());
    mark(
        &view,
        cx,
        listed.iter().flat_map(|p| marked(&p.b, &["dusk"], 5, true)).collect(),
    );
    assert!(cx.update(|window, cx| actions::run("duplicates.keep_bigger", window, cx)));
    frames(cx);
    counted(&view, cx, 95);
    click(cx, "keep-bigger-confirm");
    for p in &listed {
        assert!(aside(&data, &p.b));
        assert_eq!(marks_of(&view, cx, &p.a), (Vec::new(), 0, false), "nothing came over");
    }
    assert_eq!(last_label(&view, cx).as_deref(), Some("Moved 3 pictures to the Trash"));
}

/// A marks edit on the pair on show has it read again before a Keep can act; one on another pair doesn't.
#[gpui_kit::test]
fn marks_edit_reads_the_pair_again(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    find(&view, cx);
    let dups = screen_view(&view, cx);
    let (shown, other) = dups.read_with(cx, |d, _| (d.pairs[0].clone(), d.pairs[1].clone()));
    assert!(dups.read_with(cx, |d, _| d.can_decide()));
    // the edit applied, then the screen told it settled, with no frame drawn between: no read has run yet
    let settle = |cx: &mut VisualTestContext, edits: Vec<Edit>| {
        let edit = Edit::Batch(edits);
        mark(&view, cx, vec![edit.clone()]);
        dups.update(cx, |d, cx| d.settled(&edit, cx));
    };
    settle(cx, marked(&other.b, &["x"], 3, true));
    assert!(
        dups.read_with(cx, |d, _| d.can_decide()),
        "another pair's marks leave this one as read"
    );
    settle(cx, marked(&shown.b, &["x"], 3, true));
    assert!(!dups.read_with(cx, |d, _| d.can_decide()), "read again first");
    frames(cx);
    assert!(dups.read_with(cx, |d, _| d.can_decide()), "read again");
}

/// A pair settled long before is listed again on request with its mark, and Undo this choice lets a find list it.
#[gpui_kit::test]
fn settled_pairs_shown_and_undone(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = copies(d.path(), None);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    let dups = screen_view(&view, cx);
    let show = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| assert!(actions::run("duplicates.show_settled", window, cx)));
        for _ in 0..200 {
            frames(cx);
            if dups.read_with(cx, |d, _| matches!(d.finding, Finding::Done)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the finder never finished");
    };
    show(cx);
    assert!(painted(cx).contains("No pairs settled yet."), "{}", painted(cx));

    find(&view, cx);
    let (first, _, _) = pair(&view, cx).unwrap();
    click(cx, "duplicate-not-same");
    click(cx, "duplicate-keep-both");
    show(cx);
    let marks = dups.read_with(cx, |d, _| (d.pairs.len(), d.decision(0), d.decision(1)));
    assert_eq!(marks, (2, Some(Decision::NotSame), Some(Decision::KeptBoth)));
    dups.update(cx, |d, cx| d.select(0, cx));
    frames(cx);
    click(cx, "duplicate-undo-choice");
    assert_eq!(dups.read_with(cx, |d, _| d.decision(0)), None, "its mark is gone");
    find(&view, cx);
    assert_eq!(dups.read_with(cx, |d, _| d.pairs.clone()), [first]);
}

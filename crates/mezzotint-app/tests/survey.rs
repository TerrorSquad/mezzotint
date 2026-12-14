//! **Compare** what you picked (M47 C3): the survey over 2 to 6 picked pictures, zoomed and panned together, taken out
//! one at a time with 1 to 6 or Remove. Nothing is written but **Move the others to the Trash**, one set-aside with
//! one undo; its decodes go on every close.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, OperatingSystem, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::survey_view::SurveyView;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(gpui_kit::test::TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn keys(cx: &mut VisualTestContext, k: &str) {
    cx.simulate_keystrokes(k);
    frames(cx);
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

/// The app on gallery alpha's grid, `n` checkered pictures (detail everywhere, so a blur shows), keyed with `key`; a
/// video beside them with `video`. Gives its data folder.
fn open<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    n: usize,
    key: Option<&str>,
    video: bool,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext, PathBuf) {
    let data = common::library_painted(home, key, &[("alpha", n)], &|i, rgb| {
        let w = 64 + u32::try_from(i).unwrap() * 8;
        image::RgbImage::from_fn(w, 48, |x, y| {
            if (x / 2 + y / 2) % 2 == 0 {
                image::Rgb(rgb)
            } else {
                image::Rgb([255 - rgb[0], 255 - rgb[1], 255 - rgb[2]])
            }
        })
    });
    if video {
        let k = key.map(|k| mezzotint_core::key::Key::parse(k).unwrap());
        mezzotint_core::stored::write_stored(
            &data.join("images/alpha/000000000000.webm"),
            b"not really a video",
            k.as_ref(),
        )
        .unwrap();
    }
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    let folder = view.read_with(cx, |a, _| {
        a.library.as_ref().unwrap().galleries().unwrap()[0].name.clone()
    });
    view.update(cx, |a, cx| a.go(Screen::Gallery(folder), cx));
    frames(cx);
    (view, cx, data)
}

fn grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<mezzotint_app::pictures::PicturesView> {
    view.read_with(cx, |a, _| a.pictures.clone()).unwrap()
}

/// The grid's shown pictures as (gallery, file), in order.
fn shown(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    grid(view, cx).read_with(cx, |g, _| {
        g.shown
            .iter()
            .map(|&i| (g.items[i].0.clone(), g.items[i].1.file.clone()))
            .collect()
    })
}

/// Select, then a click on each tile at `at`.
fn pick(cx: &mut VisualTestContext, at: &[usize]) {
    cx.update(|window, cx| actions::run("pictures.select", window, cx));
    frames(cx);
    for &i in at {
        click(cx, ("picture-tile", i));
    }
}

fn can_compare(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> bool {
    grid(view, cx).read_with(cx, |g, _| g.available("pictures.compare"))
}

/// Runs **Compare** as its menu row does, then waits for every full-size decode.
fn compare(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<SurveyView> {
    let ran = cx.update(|window, cx| {
        window.render_frame(cx);
        actions::run("pictures.compare", window, cx)
    });
    assert!(ran, "pictures.compare is available");
    frames(cx);
    let s = view.read_with(cx, |a, _| a.survey.clone()).expect("the survey opened");
    let n = s.read_with(cx, |s, _| s.survey.items.len());
    for _ in 0..200 {
        frames(cx);
        if s.read_with(cx, |s, _| s.decoded()) == n {
            return s;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the pictures never decoded");
}

fn counters(s: &Entity<SurveyView>, cx: &mut VisualTestContext) -> (Arc<AtomicUsize>, Arc<AtomicUsize>) {
    s.read_with(cx, |s, _| (s.kept.clone(), s.dropped.clone()))
}

/// Every byte of what an edit could write: the galleries folder and Mezzotint's own labels file.
fn library_bytes(data: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![data.join("images")];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                out.insert(p.clone(), std::fs::read(&p).unwrap());
            }
        }
    }
    let labels = data.join("mezzotint/labels.json");
    if let Ok(b) = std::fs::read(&labels) {
        out.insert(labels, b);
    }
    out
}

#[gpui_kit::test]
fn compare_needs_two_to_six_picks(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 7, None, false);
    pick(cx, &[0]);
    assert!(!can_compare(&view, cx), "one picked");
    for i in 1..6usize {
        click(cx, ("picture-tile", i));
        assert!(can_compare(&view, cx), "{} picked", i + 1);
    }
    click(cx, ("picture-tile", 6usize));
    assert!(!can_compare(&view, cx), "seven picked");
    // the picking More menu lists it first
    assert_eq!(actions::PICTURE_BULK_MORE[0], "pictures.compare");
}

#[gpui_kit::test]
fn videos_cant_be_compared(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 2, None, true);
    let all = shown(&view, cx);
    let video = all
        .iter()
        .position(|(_, f)| mezzotint_core::gallery::is_video(f))
        .expect("the video is listed");
    let still = (0..all.len()).find(|&i| i != video).unwrap();
    pick(cx, &[still, video]);
    assert!(!can_compare(&view, cx), "a video picked");
    click(cx, ("picture-tile", video));
    let other = (0..all.len()).find(|&i| i != video && i != still).unwrap();
    click(cx, ("picture-tile", other));
    assert!(can_compare(&view, cx), "two stills");
}

#[gpui_kit::test]
fn tiles_fit_the_window(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 3, None, false);
    pick(cx, &[0, 1, 2]);
    let s = compare(&view, cx);
    let stage = cx.debug_bounds("survey-stage").expect("the stage");
    let tiles: Vec<_> = (0..3usize)
        .map(|i| {
            cx.debug_bounds(format!("survey-tile-{i}").leak())
                .unwrap_or_else(|| panic!("tile {i}"))
        })
        .collect();
    for (i, t) in tiles.iter().enumerate() {
        assert!(
            t.origin.x >= stage.origin.x - px(0.5)
                && t.origin.y >= stage.origin.y - px(0.5)
                && t.bottom_right().x <= stage.bottom_right().x + px(0.5)
                && t.bottom_right().y <= stage.bottom_right().y + px(0.5),
            "tile {i} {t:?} in {stage:?}"
        );
        assert!(t.size.width > stage.size.width / 4.0, "big enough: {t:?}");
        for u in &tiles[i + 1..] {
            assert!(!t.intersects(u), "{t:?} and {u:?} overlap");
        }
    }
    // each its number, and a Remove
    for i in 0..3usize {
        assert!(cx.update(|window, _| window.try_find(("survey-remove", i)).is_some()));
    }
    assert_eq!(s.read_with(cx, |s, _| s.survey.status()), "3 of 3 left");
}

#[gpui_kit::test]
fn zoom_and_pan_move_together(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 2, None, false);
    pick(cx, &[0, 1]);
    let s = compare(&view, cx);
    let t0 = cx.debug_bounds("survey-tile-0").unwrap();
    let t1 = cx.debug_bounds("survey-tile-1").unwrap();
    // the wheel over the first tile zooms the one shared view, so both tiles
    cx.simulate_event(ScrollEvent {
        position: t0.center() + point(px(10.), px(5.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(300.))),
        ..Default::default()
    });
    frames(cx);
    let zoomed = s.read_with(cx, |s, _| s.survey.view);
    assert!(zoomed.scale > 1.5, "{zoomed:?}");
    // a drag over the second pans the same view
    let from = t1.center();
    cx.simulate_event(MouseDownEvent {
        position: from,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseMoveEvent {
        position: from + point(px(-40.), px(-20.)),
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::none(),
    });
    cx.simulate_event(MouseUpEvent {
        position: from + point(px(-40.), px(-20.)),
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    frames(cx);
    let panned = s.read_with(cx, |s, _| s.survey.view);
    assert_eq!(panned.scale, zoomed.scale);
    assert!(
        panned.offset.0 > zoomed.offset.0 && panned.offset.1 > zoomed.offset.1,
        "{zoomed:?} then {panned:?}"
    );
}

#[gpui_kit::test]
fn number_key_removes_that_picture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 3, None, false);
    let all = shown(&view, cx);
    pick(cx, &[0, 1, 2]);
    let s = compare(&view, cx);
    keys(cx, "2");
    assert_eq!(
        s.read_with(cx, |s, _| s.survey.remaining()),
        [all[0].clone(), all[2].clone()]
    );
    assert_eq!(s.read_with(cx, |s, _| s.decoded()), 2, "its decode went");
    assert!(cx.debug_bounds("survey-tile-1").is_none());
    assert!(
        cx.update(|window, _| window.try_find("survey-trash-others").is_some()),
        "shown once one is out"
    );
    // and a tile's Remove
    click(cx, ("survey-remove", 0usize));
    assert_eq!(s.read_with(cx, |s, _| s.survey.remaining()), [all[2].clone()]);
    assert!(
        view.read_with(cx, |a, _| a.library.as_ref().unwrap().pictures("alpha").unwrap().len()) == 3,
        "still in the library"
    );
}

#[gpui_kit::test]
fn done_keeps_the_rest_picked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 3, None, false);
    let all = shown(&view, cx);
    pick(cx, &[0, 1, 2]);
    let s = compare(&view, cx);
    let (kept, dropped) = counters(&s, cx);
    keys(cx, "2");
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.survey.is_none()), "closed");
    let picks: Vec<(String, String)> = grid(&view, cx).read_with(cx, |g, _| g.selected.keys().cloned().collect());
    assert_eq!(picks.len(), 2);
    assert!(picks.contains(&all[0]) && picks.contains(&all[2]));
    assert_eq!(
        kept.load(Ordering::SeqCst),
        dropped.load(Ordering::SeqCst),
        "every decode let go"
    );
    // Enter closes it too
    let _ = compare(&view, cx);
    keys(cx, "enter");
    assert!(view.read_with(cx, |a, _| a.survey.is_none()));
    assert_eq!(grid(&view, cx).read_with(cx, |g, _| g.selected.len()), 2);
}

#[gpui_kit::test]
fn trash_others_is_one_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data) = open(cx, d.path(), 3, None, false);
    let all = shown(&view, cx);
    pick(cx, &[0, 1, 2]);
    let _ = compare(&view, cx);
    keys(cx, "1");
    keys(cx, "3");
    click(cx, "survey-trash-others");
    cx.run_until_parked();
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.survey.is_none()), "closed");
    let aside = |f: &str| data.join("images/alpha").join(format!("{f}.deleted")).is_file();
    assert!(aside(&all[0].1) && aside(&all[2].1) && !aside(&all[1].1));
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (1, 0), "one undo step");
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Moved 2 pictures to the Trash"));
    let undo = secondary("z", cx);
    keys(cx, &undo);
    cx.run_until_parked();
    frames(cx);
    assert!(!aside(&all[0].1) && !aside(&all[2].1), "back");
}

#[gpui_kit::test]
fn last_one_says_the_pick(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 3, None, false);
    pick(cx, &[0, 1, 2]);
    let s = compare(&view, cx);
    keys(cx, "1");
    keys(cx, "2");
    let text = cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    });
    assert!(text.contains("1 left: the pick."), "{text}");
    keys(cx, "3");
    assert!(s.read_with(cx, |s, _| s.survey.one_left()), "the last one stays");
}

#[gpui_kit::test]
fn closes_at_lock_cover_and_narrowing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data) = open(cx, d.path(), 3, Some(K1), false);
    let before = library_bytes(&data);
    pick(cx, &[0, 1]);
    let closed = |view: &Entity<MezzotintApp>, c: &(Arc<AtomicUsize>, Arc<AtomicUsize>), cx: &mut VisualTestContext| {
        assert!(view.read_with(cx, |a, _| a.survey.is_none()), "closed");
        assert!(c.0.load(Ordering::SeqCst) > 0);
        assert_eq!(
            c.0.load(Ordering::SeqCst),
            c.1.load(Ordering::SeqCst),
            "every decode let go"
        );
    };
    // the cover
    let s = compare(&view, cx);
    let c = counters(&s, cx);
    keys(cx, "1");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    closed(&view, &c, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(
        grid(&view, cx).read_with(cx, |g, _| g.selected.len()),
        2,
        "still picked"
    );
    // a narrowing view (Safe mode)
    let s = compare(&view, cx);
    let c = counters(&s, cx);
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frames(cx);
    closed(&view, &c, cx);
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frames(cx);
    // back on the gallery with two picked (the narrowing may have left it)
    let back = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        let folder = view.read_with(cx, |a, _| {
            a.library.as_ref().unwrap().galleries().unwrap()[0].name.clone()
        });
        view.update(cx, |a, cx| a.go(Screen::Gallery(folder), cx));
        frames(cx);
        if grid(view, cx).read_with(cx, |g, _| g.selected.len()) < 2 {
            pick(cx, &[0, 1]);
        }
    };
    // leaving the screen
    back(&view, cx);
    let s = compare(&view, cx);
    let c = counters(&s, cx);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    closed(&view, &c, cx);
    // the lock
    back(&view, cx);
    let s = compare(&view, cx);
    let c = counters(&s, cx);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    closed(&view, &c, cx);
    assert_eq!(library_bytes(&data), before, "nothing written");
}

#[gpui_kit::test]
fn face_blurred_gallery_decodes_hidden(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 2, None, false);
    let all = shown(&view, cx);
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    lib.set_face_blur(&all[0].0, true).unwrap();
    pick(cx, &[0, 1]);
    let survey = compare(&view, cx);
    let (gallery, file) = &all[0];
    let original = mezzotint_app::viewer::decode_full(lib.picture_bytes(gallery, file).unwrap(), &|_| {}).unwrap();
    let full = survey.read_with(cx, |s, _| s.full(0)).unwrap();
    let (a, b) = (original.as_bytes(0).unwrap(), full.as_bytes(0).unwrap());
    assert_eq!(a.len(), b.len());
    let differ = a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 8).count();
    assert!(
        differ > a.len() / 4,
        "not looked at yet: hidden whole ({differ} of {})",
        a.len()
    );
}

#[gpui_kit::test]
fn writes_nothing_without_trash(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data) = open(cx, d.path(), 3, None, false);
    let before = library_bytes(&data);
    pick(cx, &[0, 1, 2]);
    let _ = compare(&view, cx);
    keys(cx, "1");
    keys(cx, "2");
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.survey.is_none()));
    assert_eq!(library_bytes(&data), before);
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (0, 0), "nothing to undo");
}

/// A decode made before the gallery's faces were blurred is never drawn once they are: the tile falls back to its
/// (hidden) thumbnail until the picture is decoded again, hidden.
#[gpui_kit::test]
fn blur_turned_on_after_decode_hides_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 2, None, false);
    let all = shown(&view, cx);
    pick(cx, &[0, 1]);
    let survey = compare(&view, cx);
    let unhidden = survey.read_with(cx, |s, _| s.full(0)).expect("drawn unhidden");
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    lib.set_face_blur(&all[0].0, true).unwrap();
    assert!(
        survey.read_with(cx, |s, _| s.full(0)).is_none(),
        "the unhidden decode isn't drawn now"
    );
    let mut again = None;
    for _ in 0..200 {
        survey.update(cx, |_, cx| cx.notify());
        frames(cx);
        again = survey.read_with(cx, |s, _| s.full(0));
        if again.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let again = again.expect("decoded again");
    let (a, b) = (unhidden.as_bytes(0).unwrap(), again.as_bytes(0).unwrap());
    let differ = a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 8).count();
    assert!(differ > a.len() / 4, "decoded again hidden ({differ} of {})", a.len());
    let (kept, dropped) = counters(&survey, cx);
    survey.update(cx, SurveyView::done);
    frames(cx);
    assert_eq!(
        kept.load(Ordering::SeqCst),
        dropped.load(Ordering::SeqCst),
        "the first decode let go too"
    );
}

/// The survey is an overlay: the grid's own actions under it wait (Select, Starred only).
#[gpui_kit::test]
fn grid_actions_wait_under_the_survey(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _) = open(cx, d.path(), 3, None, false);
    pick(cx, &[0, 1]);
    let _ = compare(&view, cx);
    let only = grid(&view, cx).read_with(cx, |g, _| g.starred_only());
    for id in ["pictures.starred_only", "pictures.select"] {
        let ran = cx.update(|window, cx| {
            window.render_frame(cx);
            actions::run(id, window, cx)
        });
        frames(cx);
        assert!(!ran, "{id} isn't offered over the survey");
    }
    assert_eq!(grid(&view, cx).read_with(cx, |g, _| g.starred_only()), only);
    assert!(view.read_with(cx, |a, _| a.survey.is_some()), "still up");
}

/// **Move the others to the Trash** with one of them gone from the library meanwhile: the rest go, that one is left
/// out rather than failing the edit.
#[gpui_kit::test]
fn trash_others_leaves_out_a_picture_gone(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data) = open(cx, d.path(), 3, None, false);
    let all = shown(&view, cx);
    pick(cx, &[0, 1, 2]);
    let _ = compare(&view, cx);
    keys(cx, "1");
    keys(cx, "3");
    // the first goes to the Trash elsewhere while the survey is up
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    lib.apply(&mezzotint_core::edits::Edit::SetAside(vec![all[0].clone()]), 0)
        .unwrap();
    let aside = |f: &str| data.join("images/alpha").join(format!("{f}.deleted")).is_file();
    click(cx, "survey-trash-others");
    cx.run_until_parked();
    frames(cx);
    assert!(aside(&all[2].1), "the other went");
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (1, 0), "one undo step");
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Moved 1 picture to the Trash"));
}

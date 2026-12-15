//! **Go through one by one** (ADR 0041, M47 D1): the viewer over a grid's pictures with a pass. Every decision is a
//! mark in memory until **Apply**, which makes them as one batch with one undo.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::reading::Mode;
use mezzotint_app::viewer::Viewer;
use mezzotint_core::edits::Edit;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

/// The app over a library of one gallery of `n` pictures (keyed with `key`), on that gallery's grid; its data folder
/// and the gallery's folder name.
fn open<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    n: usize,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext, PathBuf, String) {
    let data = common::library(home, key, &[("alpha", n)]);
    let folder = std::fs::read_dir(data.join("images"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .find(|n| !n.starts_with('.'))
        .unwrap();
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    view.update(cx, |a, cx| a.go(Screen::Gallery(folder.clone()), cx));
    frames(cx);
    (view, cx, data, folder)
}

/// The grid's shown pictures' files, in order.
fn shown(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.items[i].1.file.clone()).collect())
}

/// Runs **Go through one by one** as its menu row does, and gives back the viewer it opened.
fn go_through(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<Viewer> {
    let ran = cx.update(|window, cx| {
        window.render_frame(cx);
        actions::run("pictures.go_through", window, cx)
    });
    assert!(ran, "pictures.go_through is available on the grid");
    frames(cx);
    let v = view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer opened");
    assert!(v.read_with(cx, |v, _| v.pass.is_some()), "with a pass");
    v
}

fn files(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> Vec<String> {
    v.read_with(cx, |v, _| v.items.iter().map(|(_, p)| p.file.clone()).collect())
}

fn index(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> usize {
    v.read_with(cx, |v, _| v.index)
}

fn any_mark(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> bool {
    v.read_with(cx, |v, _| v.pass.as_ref().unwrap().any())
}

/// The mark on item `i` of the pass.
fn mark(v: &Entity<Viewer>, i: usize, cx: &mut VisualTestContext) -> Option<mezzotint_app::going_through::Mark> {
    v.read_with(cx, |v, _| {
        let p = v.pass.as_ref().unwrap();
        p.mark(&p.order[i]).cloned()
    })
}

/// Every byte of what an edit could write: the galleries folder and the labels file.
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

fn has_pass(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |a, cx| a.viewer.as_ref().is_some_and(|v| v.read(cx).pass.is_some()))
}

#[gpui_kit::test]
fn opens_on_picks_in_shown_order(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 4, None);
    let all = shown(&view, cx);
    cx.update(|window, cx| actions::run("pictures.select", window, cx));
    frames(cx);
    // picked out of order: the pass goes in the grid's order
    click(cx, ("picture-tile", 2usize));
    click(cx, ("picture-tile", 0usize));
    let v = go_through(&view, cx);
    assert_eq!(files(&v, cx), [all[0].clone(), all[2].clone()]);
    let order = v.read_with(cx, |v, _| v.pass.as_ref().unwrap().order.clone());
    assert_eq!(order.iter().map(|(_, f)| f.clone()).collect::<Vec<_>>(), files(&v, cx));
}

#[gpui_kit::test]
fn opens_on_shown_without_picks(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 3, None);
    let all = shown(&view, cx);
    let v = go_through(&view, cx);
    assert_eq!(files(&v, cx), all);
    assert_eq!(index(&v, cx), 0);
    assert!(cx.debug_bounds("pass-meta").is_some(), "the bar says where the pass is");
}

#[gpui_kit::test]
fn keep_and_arrows_mark_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, None);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    keys(cx, "enter");
    assert_eq!(index(&v, cx), 1, "Keep moves on");
    keys(cx, "right");
    keys(cx, "left");
    assert_eq!(index(&v, cx), 1);
    assert!(!any_mark(&v, cx), "no mark means keep");
    click(cx, "pass-keep");
    assert_eq!(index(&v, cx), 2, "the bar's Keep too");
    assert!(!any_mark(&v, cx));
    assert_eq!(library_bytes(&data), before);
}

#[gpui_kit::test]
fn trash_marks_and_moves_on_writes_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, None);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    keys(cx, "delete");
    assert_eq!(index(&v, cx), 1);
    assert!(mark(&v, 0, cx).unwrap().trash);
    assert_eq!(v.read_with(cx, |v, _| v.items.len()), 3, "still listed: nothing went");
    assert!(
        cx.debug_bounds("pass-trash-chip").is_none(),
        "the next one isn't marked"
    );
    keys(cx, "left");
    assert!(cx.debug_bounds("pass-trash-chip").is_some(), "To the Trash shows on it");
    // the bar's button takes the mark off again, and moves on
    click(cx, "pass-trash");
    assert!(mark(&v, 0, cx).is_none());
    assert_eq!(index(&v, cx), 1);
    keys(cx, "backspace");
    assert!(mark(&v, 1, cx).unwrap().trash);
    cx.run_until_parked();
    assert_eq!(library_bytes(&data), before, "nothing written before Apply");
}

#[gpui_kit::test]
fn star_and_rate_mark_and_move_on(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, None);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    keys(cx, "p");
    assert_eq!(index(&v, cx), 1);
    assert_eq!(mark(&v, 0, cx).unwrap().star, Some(true));
    assert!(v.read_with(cx, |v, _| v.items[0].1.starred), "shown starred, pending");
    keys(cx, "4");
    assert_eq!(index(&v, cx), 2);
    assert_eq!(mark(&v, 1, cx).unwrap().rating, Some(4));
    keys(cx, "left");
    assert_eq!(v.read_with(cx, |v, _| v.rating()), 4, "the pending rating shows");
    // starring again goes back to what the picture had: no mark
    keys(cx, "left");
    keys(cx, "p");
    assert!(mark(&v, 0, cx).is_none());
    assert_eq!(library_bytes(&data), before);
}

#[gpui_kit::test]
fn tag_folds_into_the_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, None);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    keys(cx, "shift-t");
    assert!(
        view.read_with(cx, |a, _| a.tag_editor.is_some()),
        "the usual tag editor"
    );
    cx.simulate_input("sky");
    frames(cx);
    keys(cx, "enter");
    click(cx, "tag-done");
    cx.run_until_parked();
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.tag_editor.is_none()));
    assert_eq!(mark(&v, 0, cx).unwrap().tags, Some(vec!["sky".to_string()]));
    assert_eq!(index(&v, cx), 0, "the pass stays on the picture");
    assert_eq!(library_bytes(&data), before, "not applied");
    let undo = view.read_with(cx, |a, _| a.undo.depths());
    assert_eq!(undo, (0, 0), "nothing on the undo stack");
}

#[gpui_kit::test]
fn last_picture_opens_the_card(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 2, None);
    let v = go_through(&view, cx);
    keys(cx, "enter");
    assert!(!v.read_with(cx, |v, _| v.pass_card));
    keys(cx, "delete");
    assert!(v.read_with(cx, |v, _| v.pass_card), "past the last picture");
    assert!(cx.debug_bounds("pass-card").is_some());
    let place = view.read_with(cx, mezzotint_app::qa::walk::place);
    assert!(place.overlays.contains(&"pass-card"), "{place:?}");
    // the picture's keys wait under the card
    keys(cx, "p");
    assert_eq!(mark(&v, 1, cx).unwrap().star, None);
}

#[gpui_kit::test]
fn esc_without_marks_closes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 3, None);
    go_through(&view, cx);
    keys(cx, "enter");
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "closed as today");
}

#[gpui_kit::test]
fn esc_with_marks_opens_the_card(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 3, None);
    let v = go_through(&view, cx);
    keys(cx, "delete");
    keys(cx, "escape");
    assert!(v.read_with(cx, |v, _| v.pass_card));
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()));
    // Done opens it too, and Esc on it is Keep going's way back
    keys(cx, "escape");
    assert!(!v.read_with(cx, |v, _| v.pass_card));
    click(cx, "pass-done");
    assert!(v.read_with(cx, |v, _| v.pass_card));
}

#[gpui_kit::test]
fn apply_is_one_batch_one_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _, folder) = open(cx, d.path(), 4, None);
    let all = shown(&view, cx);
    let v = go_through(&view, cx);
    keys(cx, "p");
    keys(cx, "4");
    keys(cx, "shift-t");
    cx.simulate_input("sky");
    frames(cx);
    keys(cx, "enter");
    click(cx, "tag-done");
    cx.run_until_parked();
    frames(cx);
    keys(cx, "enter");
    keys(cx, "delete");
    assert!(v.read_with(cx, |v, _| v.pass_card));
    assert!(cx.debug_bounds("pass-card").is_some());
    click(cx, "pass-apply");
    cx.run_until_parked();
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "the viewer went");
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (1, 0), "one undo step");
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    let state = |lib: &mezzotint_core::library::OpenLibrary| {
        let pics = lib.pictures(&folder).unwrap();
        let starred: Vec<String> = pics.iter().filter(|p| p.starred).map(|p| p.file.clone()).collect();
        let listed: Vec<String> = pics.iter().map(|p| p.file.clone()).collect();
        let ratings = lib.picture_ratings().unwrap();
        let tags = lib.picture_tags(&folder).unwrap();
        (listed, starred, ratings, tags)
    };
    let (listed, starred, ratings, tags) = state(&lib);
    assert_eq!(listed, all[..3], "the last went to the Trash");
    assert_eq!(starred, [all[0].clone()]);
    assert_eq!(ratings.get(&all[1]), Some(&4));
    assert_eq!(tags.get(&all[2]), Some(&vec!["sky".to_string()]));
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Changed 4 pictures you went through"));
    let undo = secondary("z", cx);
    keys(cx, &undo);
    cx.run_until_parked();
    frames(cx);
    let (listed, starred, ratings, tags) = state(&lib);
    assert_eq!(listed, all, "the picture is back");
    assert_eq!(starred, Vec::<String>::new());
    assert!(!ratings.contains_key(&all[1]));
    assert!(tags.get(&all[2]).is_none_or(Vec::is_empty));
}

#[gpui_kit::test]
fn trash_mark_drops_its_other_marks(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _, folder) = open(cx, d.path(), 2, None);
    let all = shown(&view, cx);
    let v = go_through(&view, cx);
    keys(cx, "p");
    keys(cx, "left");
    keys(cx, "3");
    keys(cx, "left");
    keys(cx, "delete");
    let edit = v.read_with(cx, |v, _| v.pass.as_ref().unwrap().edit());
    assert_eq!(
        edit,
        Some(Edit::Batch(vec![Edit::SetAside(vec![(
            folder.clone(),
            all[0].clone()
        )])]))
    );
    click(cx, "pass-done");
    click(cx, "pass-apply");
    cx.run_until_parked();
    frames(cx);
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    assert!(lib.starred().unwrap().is_empty(), "no star written for it");
    assert!(lib.picture_ratings().unwrap().is_empty());
}

#[gpui_kit::test]
fn forget_writes_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, None);
    let before = library_bytes(&data);
    go_through(&view, cx);
    keys(cx, "p");
    keys(cx, "delete");
    keys(cx, "escape");
    click(cx, "pass-forget");
    cx.run_until_parked();
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()));
    assert_eq!(library_bytes(&data), before);
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (0, 0));
}

#[gpui_kit::test]
fn keep_going_returns_to_first_unseen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 4, None);
    let v = go_through(&view, cx);
    keys(cx, "enter");
    keys(cx, "delete");
    keys(cx, "home");
    assert_eq!(index(&v, cx), 0);
    keys(cx, "escape");
    assert!(v.read_with(cx, |v, _| v.pass_card));
    click(cx, "pass-keep-going");
    assert!(!v.read_with(cx, |v, _| v.pass_card));
    assert_eq!(index(&v, cx), 3, "the first not shown yet");
    // every one shown: the last
    keys(cx, "escape");
    click(cx, "pass-keep-going");
    assert_eq!(index(&v, cx), 3);
}

#[gpui_kit::test]
fn lock_drops_the_pass_unwritten(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, Some(K1));
    let before = library_bytes(&data);
    go_through(&view, cx);
    keys(cx, "p");
    keys(cx, "delete");
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_none() && a.library.is_none()));
    assert_eq!(library_bytes(&data), before);
}

#[gpui_kit::test]
fn panic_drops_the_pass_unwritten(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, None);
    let before = library_bytes(&data);
    go_through(&view, cx);
    keys(cx, "delete");
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::panic::Panic), cx));
    frames(cx);
    assert!(!has_pass(&view, cx), "the pass went");
    assert_eq!(library_bytes(&data), before);
}

#[gpui_kit::test]
fn cover_keeps_the_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, None);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    keys(cx, "delete");
    view.update(cx, MezzotintApp::cover);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.hidden));
    assert!(has_pass(&view, cx), "the viewer and its pass stay under the cover");
    assert!(mark(&v, 0, cx).unwrap().trash);
    assert_eq!(library_bytes(&data), before, "nothing applied while covered");
}

#[gpui_kit::test]
fn no_places_written(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, folder) = open(cx, d.path(), 3, None);
    let places = data.join("mezzotint/places.json");
    let before = std::fs::read(&places).ok();
    go_through(&view, cx);
    keys(cx, "enter");
    keys(cx, "enter");
    keys(cx, "escape");
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.places.get(&folder).is_none()), "no place");
    assert_eq!(std::fs::read(&places).ok(), before);
}

#[gpui_kit::test]
fn seen_marked_as_shown(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 3, None);
    let all = shown(&view, cx);
    go_through(&view, cx);
    keys(cx, "enter");
    keys(cx, "escape");
    cx.run_until_parked();
    frames(cx);
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    let (_, pictures) = lib.seen().unwrap();
    assert!(pictures.contains(&all[0]) && pictures.contains(&all[1]), "{pictures:?}");
    assert!(!pictures.contains(&all[2]), "never shown");
}

#[gpui_kit::test]
fn play_does_nothing_in_a_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 3, None);
    let v = go_through(&view, cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(actions::PlayPause), cx));
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(actions::NextMode), cx));
    frames(cx);
    v.read_with(cx, |v, _| {
        assert!(!v.playing, "no show");
        assert_eq!(v.mode(), Mode::Single, "one picture at a time");
    });
}

#[gpui_kit::test]
fn keyed_apply_is_sealed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 4, Some(K1));
    let before = library_bytes(&data);
    go_through(&view, cx);
    keys(cx, "p");
    keys(cx, "4");
    keys(cx, "shift-t");
    cx.simulate_input("sky");
    frames(cx);
    keys(cx, "enter");
    click(cx, "tag-done");
    cx.run_until_parked();
    frames(cx);
    keys(cx, "enter");
    keys(cx, "delete");
    click(cx, "pass-apply");
    cx.run_until_parked();
    frames(cx);
    let after = library_bytes(&data);
    let written: Vec<_> = after.iter().filter(|(p, b)| before.get(*p) != Some(*b)).collect();
    assert!(
        written.len() >= 4,
        "stars, ratings, tags and the Trash: {written:?}",
        written = written.iter().map(|w| w.0).collect::<Vec<_>>()
    );
    for (path, bytes) in written {
        assert!(
            bytes.starts_with(mezzotint_core::sealed::SEALED_MAGIC),
            "{} isn't sealed",
            path.display()
        );
    }
}

#[gpui_kit::test]
fn navigation_mid_pass_opens_the_card(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, folder) = open(cx, d.path(), 3, None);
    // every picture tagged, for the details panel's tag chip wherever the pass stands
    let tagged: serde_json::Map<String, serde_json::Value> = shown(&view, cx)
        .into_iter()
        .map(|f| (f, serde_json::json!(["beach"])))
        .collect();
    std::fs::write(
        data.join("images").join(&folder).join("picture-tags.json"),
        serde_json::Value::Object(tagged).to_string(),
    )
    .unwrap();
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    grid.update(cx, mezzotint_app::pictures::PicturesView::load);
    frames(cx);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    // with nothing decided a move leaves as usual; with a mark, Go back, a screen's key and a sidebar row ask first
    keys(cx, "delete");
    let galleries = secondary("1", cx);
    for key in ["alt-left", galleries.as_str()] {
        keys(cx, key);
        assert!(
            view.read_with(cx, |a, _| a.viewer.is_some()),
            "{key}: still in the viewer"
        );
        assert!(v.read_with(cx, |v, _| v.pass_card), "{key}: the card is up");
        assert!(mark(&v, 0, cx).unwrap().trash, "{key}: the mark is kept");
        keys(cx, "escape");
    }
    // a move from elsewhere (a sidebar row): the card comes up with the keyboard on Apply, wherever it was
    cx.update(gpui_kit::Window::blur);
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery(folder.clone()),
        "the screen stays"
    );
    assert!(v.read_with(cx, |v, _| v.pass_card));
    let on_apply = cx.update(|window, cx| v.read(cx).apply_focus.is_focused(window));
    assert!(on_apply, "Apply has the keyboard");
    keys(cx, "escape");
    // a tag in the details panel searches it elsewhere: the card first
    keys(cx, "i");
    click(cx, "viewer-tag-0");
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_some()),
        "a tag: still in the viewer"
    );
    assert!(v.read_with(cx, |v, _| v.pass_card), "a tag: the card is up");
    assert!(mark(&v, 0, cx).unwrap().trash);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    assert_eq!(grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string()), "");
    assert_eq!(library_bytes(&data), before);
}

/// An arrival comes in during a pass: it waits on Downloads, the pass and its viewer stay, and no card is raised
/// unasked.
#[gpui_kit::test]
fn arrival_leaves_the_pass_alone(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _, folder) = open(cx, d.path(), 3, None);
    let v = go_through(&view, cx);
    keys(cx, "delete");
    let a = mezzotint_app::send::Arrival {
        addresses: vec!["https://example.org/g/1".into()],
        ignored: 0,
        open: None,
    };
    view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Gallery(folder));
    assert!(has_pass(&view, cx));
    assert!(!v.read_with(cx, |v, _| v.pass_card), "no card raised unasked");
}

/// The window's own moves aren't held: the gallery on screen going to the Trash leaves it, the pass with it.
#[gpui_kit::test]
fn trashed_gallery_drops_the_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _, folder) = open(cx, d.path(), 3, None);
    go_through(&view, cx);
    keys(cx, "delete");
    view.update(cx, |a, cx| a.apply_edit(Edit::TrashGalleries(vec![folder]), cx));
    cx.run_until_parked();
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_none()),
        "the pass went with its gallery"
    );
}

#[gpui_kit::test]
fn second_tag_starts_from_the_pending_tags(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 2, None);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    for word in ["sky", "sea"] {
        keys(cx, "shift-t");
        cx.run_until_parked();
        frames(cx);
        if word == "sea" {
            let chips = view.read_with(cx, |a, cx| a.tag_editor.as_ref().unwrap().read(cx).chips.clone());
            assert_eq!(chips, ["sky"], "the editor opens on the pass's tags");
        }
        cx.simulate_input(word);
        frames(cx);
        keys(cx, "enter");
        click(cx, "tag-done");
        cx.run_until_parked();
        frames(cx);
    }
    let mut tags = mark(&v, 0, cx).unwrap().tags.unwrap();
    tags.sort();
    assert_eq!(tags, ["sea", "sky"], "the first tag isn't lost");
    assert_eq!(library_bytes(&data), before);
}

#[gpui_kit::test]
fn enter_on_the_card_applies(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 2, None);
    let v = go_through(&view, cx);
    keys(cx, "p");
    keys(cx, "enter");
    assert!(v.read_with(cx, |v, _| v.pass_card));
    let on_apply = cx.update(|window, cx| v.read(cx).apply_focus.is_focused(window));
    assert!(on_apply, "Apply has the keyboard");
    keys(cx, "enter");
    cx.run_until_parked();
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "applied and closed");
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (1, 0));
}

/// A Suggested word accepted in the details panel during a pass joins the picture's mark: nothing is written until
/// **Apply** (a write at once would be overwritten by it), and the panel shows the pending tags.
#[gpui_kit::test]
fn accept_suggestion_folds_into_the_pass(cx: &mut TestAppContext) {
    use mezzotint_app::suggest_view::Offers as _;
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, folder) = open(cx, d.path(), 2, None);
    let all = shown(&view, cx);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    keys(cx, "i");
    v.update_in(cx, |v, window, cx| v.accept("sky", window, cx));
    frames(cx);
    assert_eq!(mark(&v, 0, cx).unwrap().tags, Some(vec!["sky".to_string()]));
    let painted = cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
    });
    assert!(
        painted.iter().any(|t| t == "sky"),
        "the details panel shows the pending tag: {painted:?}"
    );
    // a second word joins the first, not the library's tags
    v.update_in(cx, |v, window, cx| v.accept("sea", window, cx));
    frames(cx);
    assert_eq!(
        mark(&v, 0, cx).unwrap().tags,
        Some(vec!["sky".to_string(), "sea".to_string()])
    );
    cx.run_until_parked();
    assert_eq!(library_bytes(&data), before, "nothing written before Apply");
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (0, 0));
    click(cx, "pass-done");
    click(cx, "pass-apply");
    cx.run_until_parked();
    frames(cx);
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    let mut tags = lib.picture_tags(&folder).unwrap().remove(&all[0]).unwrap();
    tags.sort();
    assert_eq!(tags, ["sea", "sky"]);
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (1, 0), "one undo step");
}

/// A tour asked for during a pass with a mark: the card first, no tour (its steps would be held and its end would
/// drop the marks).
#[gpui_kit::test]
fn tour_waits_for_a_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _, folder) = open(cx, d.path(), 3, None);
    let v = go_through(&view, cx);
    keys(cx, "delete");
    view.update_in(cx, |a, window, cx| a.start_tour("first-look", window, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.tour.is_none()), "no tour");
    assert!(v.read_with(cx, |v, _| v.pass_card), "the card is up");
    assert!(mark(&v, 0, cx).unwrap().trash, "the mark is kept");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Gallery(folder));
}

/// A background import ending during a pass with a mark leaves the pass where it is: the toast says so, the screen
/// stays.
#[gpui_kit::test]
fn import_end_keeps_a_marked_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _, folder) = open(cx, d.path(), 3, None);
    // the Import screen's view, made as it is when the owner opens it
    view.update(cx, |a, cx| a.go(Screen::Import, cx));
    frames(cx);
    let import = view.read_with(cx, |a, _| a.import.clone()).expect("the Import screen");
    view.update(cx, |a, cx| a.go(Screen::Gallery(folder.clone()), cx));
    frames(cx);
    let v = go_through(&view, cx);
    keys(cx, "delete");
    import.update(cx, |_, cx| {
        cx.emit(mezzotint_app::import_view::Imported {
            made: Vec::new(),
            text: "Made 0 galleries.".into(),
        });
    });
    frames(cx);
    assert!(has_pass(&view, cx), "the pass stays");
    assert!(mark(&v, 0, cx).unwrap().trash);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Gallery(folder));
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Made 0 galleries."));
}

/// Set as cover and Upscale would write at once: during a pass they're refused with a toast.
#[gpui_kit::test]
fn cover_and_upscale_wait_for_the_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, _) = open(cx, d.path(), 3, None);
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    for f in [Viewer::set_cover, Viewer::upscale] {
        view.update(cx, |a, _| a.toast = None);
        v.update(cx, f);
        cx.run_until_parked();
        frames(cx);
        let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
        assert_eq!(toast.as_deref(), Some(mezzotint_app::viewer::PASS_REFUSES));
    }
    assert!(has_pass(&view, cx));
    assert_eq!(library_bytes(&data), before, "nothing written");
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (0, 0));
}

/// Undo and Redo would write mid-pass (and taking back a Move to Trash could end a marked pass with no card): during a
/// pass they're refused with the same toast, nothing undone, the pass and its marks kept.
#[gpui_kit::test]
fn undo_waits_for_the_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, data, folder) = open(cx, d.path(), 3, None);
    let all = shown(&view, cx);
    // an edit on the stack before the pass, so Undo has something to take back
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::Stars(vec![(folder.clone(), all[2].clone(), true)]), cx);
    });
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (1, 0));
    let before = library_bytes(&data);
    let v = go_through(&view, cx);
    keys(cx, "delete");
    assert!(mark(&v, 0, cx).unwrap().trash);
    view.update(cx, |a, _| a.toast = None);
    let undo = secondary("z", cx);
    keys(cx, &undo);
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some(mezzotint_app::viewer::PASS_REFUSES));
    view.update(cx, |a, _| a.toast = None);
    view.update(cx, MezzotintApp::redo_last);
    frames(cx);
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some(mezzotint_app::viewer::PASS_REFUSES));
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (1, 0), "nothing undone");
    assert_eq!(library_bytes(&data), before, "nothing written");
    assert!(has_pass(&view, cx), "the pass stays");
    assert!(mark(&v, 0, cx).unwrap().trash, "its mark too");
}

/// Apply with a marked picture that left the library meanwhile: the rest is made, that one left out.
#[gpui_kit::test]
fn apply_leaves_out_a_picture_gone(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _, folder) = open(cx, d.path(), 3, None);
    let all = shown(&view, cx);
    let v = go_through(&view, cx);
    keys(cx, "p");
    keys(cx, "p");
    keys(cx, "3");
    // the second picture goes to the Trash elsewhere (another window's edit, a rule) while the pass is up
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    lib.apply(&Edit::SetAside(vec![(folder.clone(), all[1].clone())]), 0)
        .unwrap();
    assert!(v.read_with(cx, |v, _| v.pass_card));
    click(cx, "pass-apply");
    cx.run_until_parked();
    frames(cx);
    let starred: Vec<String> = lib
        .pictures(&folder)
        .unwrap()
        .into_iter()
        .filter(|p| p.starred)
        .map(|p| p.file)
        .collect();
    assert_eq!(starred, [all[0].clone()], "the rest was made");
    assert_eq!(lib.picture_ratings().unwrap().get(&all[2]), Some(&3));
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), (1, 0));
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Changed 2 pictures you went through"));
}

/// A held move changes nothing else: a Starred smart folder leaves no text waiting for the grid, and Show me rings
/// nothing.
#[gpui_kit::test]
fn held_moves_change_nothing_else(cx: &mut TestAppContext) {
    use mezzotint_core::smart::{Match, Place, SmartFolder};
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _, folder) = open(cx, d.path(), 3, None);
    view.update(cx, |a, _| {
        a.smart_folders = Some(vec![SmartFolder {
            id: "abcdefgh".into(),
            name: "Sky".into(),
            matches: Match::All,
            query: "tag:sky".into(),
            place: Place::Starred,
        }]);
    });
    let v = go_through(&view, cx);
    keys(cx, "delete");
    view.update(cx, |a, cx| a.open_smart("abcdefgh", cx));
    frames(cx);
    assert!(v.read_with(cx, |v, _| v.pass_card), "the card is up");
    view.update(cx, |a, cx| {
        a.show(mezzotint_app::showme::Place::Galleries, "no-such-control", cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.ring.is_none()), "nothing rings");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Gallery(folder));
    click(cx, "pass-forget");
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    assert_eq!(
        grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string()),
        "",
        "no text left waiting for Starred"
    );
}

/// The card's count and **Keep going** follow what was shown, not the furthest: End skips the ones between.
#[gpui_kit::test]
fn card_counts_what_was_shown(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, ..) = open(cx, d.path(), 5, None);
    let v = go_through(&view, cx);
    keys(cx, "delete");
    keys(cx, "end");
    assert_eq!(index(&v, cx), 4);
    click(cx, "pass-done");
    let seen = v.read_with(cx, |v, _| v.pass.as_ref().unwrap().seen());
    assert_eq!(seen, 3, "the first two and the last");
    click(cx, "pass-keep-going");
    assert_eq!(index(&v, cx), 2, "the first one skipped");
}

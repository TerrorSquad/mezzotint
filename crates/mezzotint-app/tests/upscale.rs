//! Upscale: the dialog, then a copy twice or four times as big beside the original (left byte for byte), undo takes
//! it away; Stop, the cover and a missing model write nothing; a picture too big for × 4 isn't offered it. The model
//! is a stand-in here (`upscale::RUN_FOR_TESTS`, a nearest-neighbour enlargement): tests fetch nothing.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::actions::{PlayPause, UpscaleShown};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::upscale_view::{NO_MODEL, NOT_IN_SHOW, STOPPED_FOR_SHOW, outcome};
use mezzotint_core::looks::upscale::{self, RUN_FOR_TESTS};
use std::path::{Path, PathBuf};

/// Each input pixel repeated 4 × 4.
fn nearest(input: &[f32]) -> Vec<f32> {
    let (s, o) = (128, 512);
    (0..3 * o * o)
        .map(|i| {
            let (c, k) = (i / (o * o), i % (o * o));
            input[c * s * s + (k / o / 4) * s + (k % o) / 4]
        })
        .collect()
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// `alpha` (3 pictures) open on its gallery screen, with the upscale model "downloaded" when `model`.
fn open<'a>(
    cx: &'a mut TestAppContext,
    d: &Path,
    model: bool,
) -> (Entity<MezzotintApp>, PathBuf, &'a mut VisualTestContext) {
    *RUN_FOR_TESTS.write().unwrap() = Some(nearest);
    let data = library(d, None, &[("alpha", 3)]);
    let (view, cx) = start(cx, env(d, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    let (own, name) = view.read_with(cx, |app, cx| {
        (
            app.library.as_ref().unwrap().paths().own_dir.clone(),
            app.galleries.as_ref().unwrap().read(cx).list[0].name.clone(),
        )
    });
    if model {
        // the stand-in never reads it: only its pinned size counts as downloaded
        let f = &upscale::FILES[0];
        std::fs::create_dir_all(own.join(upscale::DIR)).unwrap();
        std::fs::write(
            own.join(upscale::DIR).join(f.name),
            vec![0; usize::try_from(f.bytes).unwrap()],
        )
        .unwrap();
    }
    view.update(cx, |app, cx| app.go(Screen::Gallery(name), cx));
    frames(cx);
    (view, data.join("images").join("alpha"), cx)
}

fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| mezzotint_core::gallery::picture_name(n))
        .collect();
    v.sort();
    v
}

fn bytes(dir: &Path) -> Vec<(String, Vec<u8>)> {
    files(dir)
        .into_iter()
        .map(|f| (f.clone(), std::fs::read(dir.join(&f)).unwrap()))
        .collect()
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |app, _| app.toast.as_ref().map(|t| t.text.to_string()))
}

/// The first picture in the viewer, then Upscale… from there.
fn ask(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(UpscaleShown), cx));
    frames(cx);
}

fn dialog_size(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<(u32, u32, u32)> {
    view.read_with(cx, |app, _| {
        app.upscale
            .asked
            .as_ref()
            .map(|a| (a.image.width(), a.image.height(), a.factor))
    })
}

#[gpui_kit::test]
fn upscale_adds_a_bigger_copy_and_undo_takes_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), true);
    let before = bytes(&dir);
    ask(cx);
    let (w, h, _) = dialog_size(&view, cx).expect("the dialog is open");
    cx.update(|window, cx| window.click("upscale-x2", cx));
    frames(cx);
    assert_eq!(dialog_size(&view, cx).unwrap().2, 2);
    cx.update(|window, cx| window.click("upscale-confirm", cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.upscale.run.is_none() && a.upscale.asked.is_none()));
    // every original is left byte for byte, and one copy is added at twice the size
    for (f, b) in &before {
        assert_eq!(&std::fs::read(dir.join(f)).unwrap(), b, "{f} untouched");
    }
    let after = files(&dir);
    assert_eq!(after.len(), before.len() + 1, "one copy added: {after:?}");
    let added = after.iter().find(|f| !before.iter().any(|(b, _)| b == *f)).unwrap();
    let copy = image::open(dir.join(added)).unwrap();
    assert_eq!((copy.width(), copy.height()), (w * 2, h * 2));
    assert!(toast(&view, cx).unwrap().starts_with("Added"), "{:?}", toast(&view, cx));
    view.update(cx, MezzotintApp::undo_last);
    frames(cx);
    assert!(
        dir.join(format!("{added}.deleted")).is_file(),
        "undo sets the copy aside"
    );
    assert_eq!(files(&dir), before.into_iter().map(|(f, _)| f).collect::<Vec<_>>());
}

#[gpui_kit::test]
fn escape_and_stop_write_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), true);
    let before = files(&dir);
    ask(cx);
    assert!(dialog_size(&view, cx).is_some());
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(dialog_size(&view, cx).is_none(), "Esc closes the dialog");
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "and only the dialog");
    cx.update(|window, cx| window.dispatch_action(Box::new(UpscaleShown), cx));
    frames(cx);
    // Upscale, then Stop before the run gets a frame: its task is dropped and its tiles stop
    cx.update(|window, cx| {
        window.click("upscale-confirm", cx);
    });
    view.update(cx, |app, cx| {
        assert!(app.upscale.run.is_some(), "the run started");
        app.stop_upscale(cx);
    });
    frames(cx);
    assert_eq!(files(&dir), before, "a stopped upscale adds nothing");
}

#[gpui_kit::test]
fn nothing_without_the_model(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), false);
    let before = files(&dir);
    ask(cx);
    assert!(dialog_size(&view, cx).is_none());
    assert_eq!(files(&dir), before);
    assert_eq!(toast(&view, cx).as_deref(), Some(NO_MODEL));
}

#[gpui_kit::test]
fn nothing_under_the_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), true);
    let before = files(&dir);
    ask(cx);
    // the cover takes the open dialog
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(dialog_size(&view, cx).is_none(), "the cover closes the dialog");
    // and the action under it opens nothing
    cx.update(|window, cx| window.dispatch_action(Box::new(UpscaleShown), cx));
    frames(cx);
    assert!(dialog_size(&view, cx).is_none());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(files(&dir), before, "nothing added under the cover");
}

/// × 4 is offered only where the copy fits the decode caps; past × 2's too, nothing is.
#[test]
fn sizes_follow_the_caps() {
    assert!(
        outcome(1000, 800, 4)
            .unwrap()
            .starts_with("The copy: 4000 × 3200 pixels, about")
    );
    assert!(outcome(5000, 5000, 4).is_none());
    assert!(outcome(5000, 5000, 2).is_some());
    assert!(outcome(9000, 9000, 2).is_none());
    assert_eq!(mezzotint_app::upscale_view::about(40), "about 40 s");
    assert_eq!(mezzotint_app::upscale_view::about(200), "about 4 min");
}

/// One frame drawn with no background work run: a run just started is still going.
fn frame_only(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.render_frame(cx);
    });
}

fn drawn(id: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

/// In the viewer the run shows its progress and Stop in the viewer's own chrome, and Stop ends it with nothing
/// written; a finished one's toast shows over the viewer.
#[gpui_kit::test]
fn the_viewer_shows_the_run_and_stops_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), true);
    let before = files(&dir);
    ask(cx);
    cx.update(|window, cx| window.click("upscale-confirm", cx));
    frame_only(cx);
    assert!(view.read_with(cx, |a, _| a.viewer_shown() && a.upscale.run.is_some()));
    assert!(drawn("upscale-running", cx), "the progress shows over the viewer");
    assert!(drawn("upscale-progress", cx));
    cx.update(|window, cx| window.click("upscale-stop", cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.upscale.run.is_none()));
    assert!(!drawn("upscale-running", cx));
    assert_eq!(files(&dir), before, "a stopped upscale adds nothing");
    // run to the end this time: the result's toast is drawn over the viewer
    cx.update(|window, cx| window.dispatch_action(Box::new(UpscaleShown), cx));
    frames(cx);
    cx.update(|window, cx| window.click("upscale-confirm", cx));
    frames(cx);
    assert_eq!(files(&dir).len(), before.len() + 1);
    assert!(view.read_with(cx, |a, _| a.viewer_shown()));
    assert!(drawn("toast", cx), "the result's toast shows in the viewer");
}

/// A slideshow starting stops a running upscale (nothing written, a toast says why); while one plays Upscale is
/// refused.
#[gpui_kit::test]
fn a_slideshow_stops_an_upscale(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), true);
    let before = files(&dir);
    ask(cx);
    cx.update(|window, cx| window.click("upscale-confirm", cx));
    assert!(view.read_with(cx, |a, _| a.upscale.run.is_some()));
    cx.update(|window, cx| window.dispatch_action(Box::new(PlayPause), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, cx| a.viewer.as_ref().unwrap().read(cx).playing));
    assert!(view.read_with(cx, |a, _| a.upscale.run.is_none()));
    assert_eq!(toast(&view, cx).as_deref(), Some(STOPPED_FOR_SHOW));
    assert_eq!(files(&dir), before, "nothing written");
    cx.update(|window, cx| window.dispatch_action(Box::new(UpscaleShown), cx));
    frames(cx);
    assert!(dialog_size(&view, cx).is_none(), "no dialog while the show plays");
    assert_eq!(toast(&view, cx).as_deref(), Some(NOT_IN_SHOW));
}

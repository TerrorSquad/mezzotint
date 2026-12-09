//! Suggested tags in the window (ADR 0024, decision 4): only while Search by look is on, offered and never applied
//! by themselves (the details panel's `+` is one undoable edit, the tag editor's waits for Done), dismissals and word
//! vectors in memory only, nothing more for the picture tower, nothing under the cover, and a tag only hidden
//! galleries use never offered.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, SharedString, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::looks_view::EmbedFn;
use mezzotint_app::suggest_view::{NOT_LOOKED, Offer, Suggester, Words};
use mezzotint_app::tag_editor::TagTarget;
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::LooksError;
use mezzotint_core::looks::suggest::EmbedText;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const RED: [u8; 3] = [200, 30, 20];
const BLUE: [u8; 3] = [20, 40, 200];

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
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

/// Waits (the indexer is a real thread) until `done` holds, moving the executor's clock on meanwhile (a waiting
/// offer looks again on its timer).
fn until(cx: &mut VisualTestContext, what: &str, done: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(cx) {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    frames(cx);
}

/// A picture's vector from its first pixel: alike colours, alike vectors.
fn rgb_vector(p: [u8; 3]) -> [f32; 512] {
    let mut v = [0f32; 512];
    for i in 0..3 {
        v[i] = f32::from(p[i]) + 1.;
    }
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.map(|x| x / n)
}

fn embed() -> EmbedFn {
    Arc::new(|img| Some(rgb_vector(img.to_rgb8().get_pixel(0, 0).0)))
}

/// `embed`, but blue pictures get no vector (as a picture the model couldn't read).
fn embed_reds() -> EmbedFn {
    Arc::new(|img| {
        let p = img.to_rgb8().get_pixel(0, 0).0;
        (p == RED).then(|| rgb_vector(p))
    })
}

/// The words tower's stand-in: red words point where red pictures do, blue ones where blue do, the rest elsewhere.
struct FakeWords;

impl EmbedText for FakeWords {
    fn embed_text(&self, text: &str) -> Result<[f32; 512], LooksError> {
        let word = text.trim_start_matches("a photo of ");
        Ok(match word {
            "red" | "crimson" | "secret" => rgb_vector(RED),
            "blue" | "navy" => rgb_vector(BLUE),
            // somewhere no picture is
            other => {
                let mut v = [0f32; 512];
                v[100 + other.len() % 300] = 1.;
                v
            }
        })
    }
}

/// Pictures alternating red and blue, each with one pixel of its own colour in a corner.
fn red_and_blue(dir: &Path, galleries: &[(&str, usize)]) -> PathBuf {
    red_and_blue_keyed(dir, None, galleries)
}

fn red_and_blue_keyed(dir: &Path, key: Option<&str>, galleries: &[(&str, usize)]) -> PathBuf {
    library_painted(dir, key, galleries, &|i, own| {
        let rgb = if i % 2 == 0 { RED } else { BLUE };
        let mut p = image::RgbImage::from_pixel(8, 6, image::Rgb(rgb));
        p.put_pixel(7, 5, image::Rgb(own));
        p
    })
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    open_with(cx, data, home, &[])
}

fn open_with<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    vars: &[(&str, &str)],
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut all = vec![("DATA_DIR", data.to_str().unwrap())];
    all.extend_from_slice(vars);
    let (view, cx) = start(cx, env(home, &all));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()), "opened");
    (view, cx)
}

/// Search by look on, with stand-ins for both towers, and every picture looked at.
fn turn_on(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    turn_on_with(view, cx, embed());
}

fn turn_on_with(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, embed: EmbedFn) {
    view.update(cx, |app, cx| {
        app.looks_embed = Some(embed);
        app.looks_words = Some(Arc::new(FakeWords) as Words);
        app.set_looks(true, cx);
    });
    frames(cx);
    until(cx, "every picture looked at", |cx| {
        view.read_with(cx, |app, _| {
            app.looks.as_ref().is_some_and(|h| {
                h.shared.vectors().is_some_and(|v| !v.0.is_empty())
                    && h.shared.left() == 0
                    && !h.shared.progress.busy.load(Ordering::SeqCst)
            })
        })
    });
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |app, _| app.library.clone()).unwrap()
}

fn suggester(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Weak<Suggester>> {
    view.read_with(cx, |app, _| {
        app.looks.as_ref().and_then(|h| h.suggest.as_ref()).map(Arc::downgrade)
    })
}

fn colour_of(lib: &OpenLibrary, gallery: &str, file: &str) -> [u8; 3] {
    let bytes = lib.picture_bytes(gallery, file).unwrap();
    image::load_from_memory(&bytes).unwrap().to_rgb8().get_pixel(0, 0).0
}

/// The first red picture of `gallery`.
fn a_red(lib: &OpenLibrary, gallery: &str) -> String {
    lib.pictures(gallery)
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .find(|f| colour_of(lib, gallery, f) == RED)
        .unwrap()
}

/// Waits for the edits sent to land.
fn settle(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    until(cx, "the edits applied", |cx| {
        view.read_with(cx, |app, _| !app.undo.busy)
    });
}

fn tags_of(lib: &OpenLibrary, gallery: &str, file: &str) -> Vec<String> {
    lib.picture_tags(gallery)
        .unwrap()
        .get(file)
        .cloned()
        .unwrap_or_default()
}

/// The viewer open on `file` of `gallery`, its details panel open.
fn view_details(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, gallery: &str, file: &str) {
    view.update(cx, |app, cx| app.go(Screen::Gallery(gallery.into()), cx));
    frames(cx);
    until(cx, "the grid listed", |cx| {
        view.read_with(cx, |app, cx| app.pictures.as_ref().is_some_and(|p| !p.read(cx).loading))
    });
    let at = view.read_with(cx, |app, cx| {
        let p = app.pictures.as_ref().unwrap().read(cx);
        p.items.iter().position(|(_, pic)| pic.file == file).unwrap()
    });
    cx.update(|window, cx| window.click(("picture-tile", at), cx));
    frames(cx);
    let viewer = view.read_with(cx, |app, _| app.viewer.clone()).unwrap();
    viewer.update(cx, |v, cx| v.set_details(true, cx));
    frames(cx);
}

/// The details panel's offer, once worked out.
fn details_offer(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Offer {
    until(cx, "the details' suggestions", |cx| {
        view.read_with(cx, |app, cx| {
            app.viewer
                .as_ref()
                .and_then(|v| v.read(cx).facts().and_then(|f| f.offer.clone()))
                .is_some_and(|o| o != Offer::Preparing)
        })
    });
    view.read_with(cx, |app, cx| {
        app.viewer
            .as_ref()
            .unwrap()
            .read(cx)
            .facts()
            .unwrap()
            .offer
            .clone()
            .unwrap()
    })
}

fn words(offer: &Offer) -> Vec<String> {
    match offer {
        Offer::Ready(w) => w.iter().map(|s| s.word.clone()).collect(),
        other => panic!("not ready: {other:?}"),
    }
}

/// The tag editor over `target`, and its offer once worked out.
fn editor_offer(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, target: TagTarget) -> Offer {
    cx.update(|window, cx| view.update(cx, |app, cx| app.open_tags(target, window, cx)));
    frames(cx);
    until(cx, "the editor's suggestions", |cx| {
        view.read_with(cx, |app, cx| {
            app.tag_editor
                .as_ref()
                .and_then(|e| e.read(cx).offer.clone())
                .is_some_and(|o| o != Offer::Preparing)
        })
    });
    view.read_with(cx, |app, cx| {
        app.tag_editor.as_ref().unwrap().read(cx).offer.clone().unwrap()
    })
}

#[gpui_kit::test]
fn no_suggestions_when_look_off(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path());
    let file = a_red(&lib(&view, cx), "alpha");
    view_details(&view, cx, "alpha", &file);
    let none = view.read_with(cx, |app, cx| {
        let f = app.viewer.as_ref().unwrap().read(cx).facts().unwrap();
        f.offer.is_none() && f.offering.is_none()
    });
    assert!(none, "nothing worked out with the switch off");
    assert!(!painted(cx).contains("Suggested"));
    let target = TagTarget::Pictures(vec![("alpha".into(), file)]);
    cx.update(|window, cx| view.update(cx, |app, cx| app.open_tags(target, window, cx)));
    frames(cx);
    assert!(view.read_with(cx, |app, cx| app.tag_editor.as_ref().unwrap().read(cx).offer.is_none()));
    assert!(!painted(cx).contains("Suggested"));
}

#[gpui_kit::test]
fn not_looked_at_yet_shown(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path());
    // blue pictures get no vector: nothing is made for them on demand either
    turn_on_with(&view, cx, embed_reds());
    let lib = lib(&view, cx);
    let blue = lib
        .pictures("alpha")
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .find(|f| colour_of(&lib, "alpha", f) == BLUE)
        .unwrap();
    view_details(&view, cx, "alpha", &blue);
    assert_eq!(details_offer(&view, cx), Offer::NotLooked);
    assert!(painted(cx).contains(NOT_LOOKED));
}

#[gpui_kit::test]
fn accept_in_details_is_one_edit_and_undoes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path());
    turn_on(&view, cx);
    let lib = lib(&view, cx);
    let file = a_red(&lib, "alpha");
    view_details(&view, cx, "alpha", &file);
    assert_eq!(words(&details_offer(&view, cx)), ["red"]);
    assert!(painted(cx).contains("+ red"));
    assert!(!view.read_with(cx, |app, _| app.undo.can_undo()));
    cx.update(|window, cx| window.click(SharedString::from("details-suggest-red"), cx));
    settle(&view, cx);
    assert_eq!(tags_of(&lib, "alpha", &file), ["red"]);
    assert!(view.read_with(cx, |app, _| app.undo.can_undo()), "an edit to undo");
    assert!(!painted(cx).contains("+ red"), "taken out of the row");
    view.update(cx, MezzotintApp::undo_last);
    settle(&view, cx);
    assert!(tags_of(&lib, "alpha", &file).is_empty(), "undone");
    assert!(!view.read_with(cx, |app, _| app.undo.can_undo()), "in one step");
}

#[gpui_kit::test]
fn accept_in_editor_waits_for_done(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path());
    turn_on(&view, cx);
    let lib = lib(&view, cx);
    let file = a_red(&lib, "alpha");
    let offer = editor_offer(&view, cx, TagTarget::Pictures(vec![("alpha".into(), file.clone())]));
    assert_eq!(words(&offer), ["red"]);
    assert!(painted(cx).contains("Suggested"));
    cx.update(|window, cx| window.click(SharedString::from("tag-suggest-red"), cx));
    frames(cx);
    let chips = view.read_with(cx, |app, cx| app.tag_editor.as_ref().unwrap().read(cx).chips.clone());
    assert_eq!(chips, ["red"], "a pending chip");
    std::thread::sleep(Duration::from_millis(50));
    frames(cx);
    assert!(tags_of(&lib, "alpha", &file).is_empty(), "nothing written before Done");
    cx.update(|window, cx| window.click("tag-done", cx));
    settle(&view, cx);
    assert_eq!(tags_of(&lib, "alpha", &file), ["red"]);
}

#[gpui_kit::test]
fn dismiss_is_session_only(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path());
    turn_on(&view, cx);
    let lib = lib(&view, cx);
    let file = a_red(&lib, "alpha");
    let files_before = files_under(d.path());
    view_details(&view, cx, "alpha", &file);
    assert_eq!(words(&details_offer(&view, cx)), ["red"]);
    cx.update(|window, cx| window.click(SharedString::from("details-suggest-dismiss-red"), cx));
    frames(cx);
    assert!(!painted(cx).contains("+ red"));
    // the next look at it, in the same session: still dismissed
    let offer = editor_offer(&view, cx, TagTarget::Pictures(vec![("alpha".into(), file.clone())]));
    assert!(
        !words(&offer).contains(&"red".to_string()),
        "dismissed for the session: {offer:?}"
    );
    assert_eq!(files_under(d.path()), files_before, "nothing written");
    // a new session (Search by look off and on): offered again
    view.update(cx, |app, cx| {
        app.tag_editor = None;
        app.set_looks(false, cx);
    });
    turn_on(&view, cx);
    let offer = editor_offer(&view, cx, TagTarget::Pictures(vec![("alpha".into(), file)]));
    assert_eq!(words(&offer), ["red"]);
}

#[gpui_kit::test]
fn selection_uses_mean(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 6)]);
    let (view, cx) = open(cx, &data, d.path());
    turn_on(&view, cx);
    let lib = lib(&view, cx);
    let files: Vec<String> = lib.pictures("alpha").unwrap().into_iter().map(|p| p.file).collect();
    let reds: Vec<(String, String)> = files
        .iter()
        .filter(|f| colour_of(&lib, "alpha", f) == RED)
        .map(|f| ("alpha".to_string(), f.clone()))
        .collect();
    let blues: Vec<(String, String)> = files
        .iter()
        .filter(|f| colour_of(&lib, "alpha", f) == BLUE)
        .map(|f| ("alpha".to_string(), f.clone()))
        .collect();
    assert_eq!(
        words(&editor_offer(&view, cx, TagTarget::Pictures(reds.clone()))),
        ["red"]
    );
    view.update(cx, |app, _| app.tag_editor = None);
    assert_eq!(
        words(&editor_offer(&view, cx, TagTarget::Pictures(blues.clone()))),
        ["blue"]
    );
    view.update(cx, |app, _| app.tag_editor = None);
    // two reds and one blue: what they mostly share
    let mixed = vec![reds[0].clone(), reds[1].clone(), blues[0].clone()];
    assert_eq!(words(&editor_offer(&view, cx, TagTarget::Pictures(mixed))), ["red"]);
    view.update(cx, |app, _| app.tag_editor = None);
    // galleries: none in M30
    let target = TagTarget::Galleries(vec!["alpha".into()]);
    cx.update(|window, cx| view.update(cx, |app, cx| app.open_tags(target, window, cx)));
    frames(cx);
    assert!(view.read_with(cx, |app, cx| app.tag_editor.as_ref().unwrap().read(cx).offer.is_none()));
    assert!(!painted(cx).contains("Suggested"));
}

#[gpui_kit::test]
fn suggestions_never_load_picture_tower(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path());
    turn_on(&view, cx);
    let before = view.read_with(cx, |app, _| {
        app.looks.as_ref().unwrap().shared.vision_loads.load(Ordering::SeqCst)
    });
    let file = a_red(&lib(&view, cx), "alpha");
    view_details(&view, cx, "alpha", &file);
    assert_eq!(words(&details_offer(&view, cx)), ["red"]);
    let after = view.read_with(cx, |app, _| {
        app.looks.as_ref().unwrap().shared.vision_loads.load(Ordering::SeqCst)
    });
    assert_eq!(after, before, "the picture tower stays the indexer's");
    let s = suggester(&view, cx).unwrap().upgrade().unwrap();
    assert_eq!(s.word_loads.load(Ordering::SeqCst), 1, "the words tower once");
}

#[gpui_kit::test]
fn word_vectors_dropped_on_lock_and_look_off(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue_keyed(d.path(), Some(K1), &[("alpha", 4)]);
    let (view, cx) = open_with(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    turn_on(&view, cx);
    let lib = lib(&view, cx);
    // the gallery's folder: a random id in an encrypted library
    let g = lib.galleries().unwrap()[0].name.clone();
    let file = a_red(&lib, &g);
    drop(lib);
    view_details(&view, cx, &g, &file);
    details_offer(&view, cx);
    let s = suggester(&view, cx).unwrap();
    assert!(s.upgrade().unwrap().words() > 0, "held while on");
    view.update(cx, |app, cx| app.set_looks(false, cx));
    frames(cx);
    assert!(s.upgrade().is_none(), "let go with the switch");
    assert!(cx.update(|_, cx| mezzotint_app::suggest_view::current(cx)).is_none());
    // and on a lock (with the switch on again)
    turn_on(&view, cx);
    view_details(&view, cx, &g, &file);
    details_offer(&view, cx);
    let s = suggester(&view, cx).unwrap();
    view.update(cx, MezzotintApp::lock);
    drop(view.read_with(cx, |app, _| app.retiring()).settle());
    until(cx, "the suggester let go", |_| s.upgrade().is_none());
}

#[gpui_kit::test]
fn suggestions_not_drawn_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path());
    turn_on(&view, cx);
    let file = a_red(&lib(&view, cx), "alpha");
    view_details(&view, cx, "alpha", &file);
    details_offer(&view, cx);
    assert!(painted(cx).contains("+ red"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let text = painted(cx);
    assert!(
        !text.contains("red") && !text.contains("Suggested"),
        "only the cover: {text}"
    );
}

#[gpui_kit::test]
fn hidden_only_tags_not_offered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = red_and_blue(d.path(), &[("alpha", 4), ("beta", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let lib = lib(&view, cx);
    let (in_alpha, in_beta) = (a_red(&lib, "alpha"), a_red(&lib, "beta"));
    // "crimson" on a shown picture, "secret" only in a gallery then hidden: both point where red pictures do
    view.update(cx, |app, cx| {
        app.apply_edit(
            Edit::PictureTags(vec![("beta".into(), in_beta, vec!["secret".into()])]),
            cx,
        );
        app.apply_edit(
            Edit::PictureTags(vec![("alpha".into(), in_alpha.clone(), vec!["crimson".into()])]),
            cx,
        );
        app.apply_edit(Edit::Hide(vec![("beta".into(), true)]), cx);
    });
    settle(&view, cx);
    turn_on(&view, cx);
    let other = lib
        .pictures("alpha")
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .find(|f| *f != in_alpha && colour_of(&lib, "alpha", f) == RED)
        .unwrap();
    view_details(&view, cx, "alpha", &other);
    let offered = words(&details_offer(&view, cx));
    assert_eq!(
        offered,
        ["crimson", "red"],
        "the library's own first, never the hidden gallery's"
    );
}

/// Every file under `dir`, with its length.
fn files_under(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if !p.to_string_lossy().contains("index") && !p.to_string_lossy().contains("/thumbs/") {
                out.push((p.clone(), e.metadata().unwrap().len()));
            }
        }
    }
    out.sort();
    out
}

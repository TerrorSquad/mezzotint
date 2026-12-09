//! Tags, notes and covers on screen: the tag editor over one gallery or many pictures (suggestions, partial chips,
//! one undo), tag chips that search, the gallery's note, a cover from the viewer, and none of it under the cover.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use std::path::Path;
use std::sync::Arc;
use stillroom_app::actions;
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::pictures::{OpenViewer, PicturesView};
use stillroom_app::tag_editor::TagEditor;
use stillroom_core::library::OpenLibrary;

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

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect()
    })
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    vars: &[(&str, &str)],
) -> (Entity<StillroomApp>, &'a mut VisualTestContext) {
    let mut all = vec![("DATA_DIR", data.to_str().unwrap())];
    all.extend_from_slice(vars);
    let (view, cx) = start(cx, env(home, &all));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn lib(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

/// A gallery's grid on screen, once listed.
fn gallery(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, name: &str) -> Entity<PicturesView> {
    view.update(cx, |a, cx| a.go(Screen::Gallery(name.into()), cx));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    assert!(grid.read_with(cx, |g, _| !g.items.is_empty()), "listed");
    grid
}

fn editor(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Entity<TagEditor> {
    view.read_with(cx, |a, _| a.tag_editor.clone())
        .expect("the tag editor is open")
}

fn toast(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

fn json(data: &Path, gallery: &str, file: &str) -> serde_json::Value {
    let raw = std::fs::read_to_string(data.join("images").join(gallery).join(file)).unwrap_or_default();
    serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null)
}

fn files(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, gallery: &str) -> Vec<String> {
    lib(view, cx)
        .pictures(gallery)
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .collect()
}

#[gpui_kit::test]
fn tag_one_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    std::fs::write(data.join("images/beta/tags.json"), r#"["beach"]"#).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    gallery(&view, cx, "alpha");
    click(cx, "gallery-edit-tags");
    let ed = editor(&view, cx);
    cx.simulate_input("be");
    frames(cx);
    assert_eq!(ed.read_with(cx, |e, _| e.suggestions.clone()), ["beach"]);
    assert!(painted(cx).iter().any(|t| t == "beach"), "the suggestion shows");
    keys(cx, "enter");
    assert_eq!(ed.read_with(cx, |e, _| e.chips.clone()), ["beach"]);
    // Enter in the empty field is Done
    keys(cx, "enter");
    assert!(view.read_with(cx, |a, _| a.tag_editor.is_none()), "closed");
    assert_eq!(json(&data, "alpha", "tags.json"), serde_json::json!(["beach"]));
    assert_eq!(toast(&view, cx).as_deref(), Some("Tagged 1 gallery"));
    let header = painted(cx);
    assert!(
        header.iter().any(|t| t == "beach"),
        "the header shows its chip: {header:?}"
    );
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert_eq!(json(&data, "alpha", "tags.json"), serde_json::json!([]));
}

#[gpui_kit::test]
fn bulk_tag_pictures(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    cx.update(|window, cx| grid.update(cx, |g, cx| g.pick_all(window, cx)));
    frames(cx);
    keys(cx, "t");
    let ed = editor(&view, cx);
    cx.simulate_input("red car");
    frames(cx);
    keys(cx, "enter");
    assert_eq!(ed.read_with(cx, |e, _| e.chips.clone()), ["red car"]);
    click(cx, "tag-done");
    let all = files(&view, cx, "alpha");
    let tagged = json(&data, "alpha", "picture-tags.json");
    for f in &all {
        assert_eq!(tagged[f], serde_json::json!(["red car"]), "{f}");
    }
    assert_eq!(toast(&view, cx).as_deref(), Some("Tagged 3 pictures"));
    assert!(
        view.read_with(cx, |a, _| a.toast.as_ref().is_some_and(|t| t.undo.is_some())),
        "with Undo"
    );
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert_eq!(
        json(&data, "alpha", "picture-tags.json"),
        serde_json::json!({}),
        "one undo clears all three"
    );
}

#[gpui_kit::test]
fn partial_chip_removes_from_some(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let names: Vec<String> = {
        let mut v: Vec<String> = std::fs::read_dir(data.join("images/alpha"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().into_string().unwrap())
            .filter(|n| Path::new(n).extension().is_some_and(|e| e == "png"))
            .collect();
        v.sort();
        v
    };
    let two = serde_json::json!({ names[0].clone(): ["x"], names[1].clone(): ["x", "y"] });
    std::fs::write(data.join("images/alpha/picture-tags.json"), two.to_string()).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    cx.update(|window, cx| grid.update(cx, |g, cx| g.pick_all(window, cx)));
    frames(cx);
    keys(cx, "t");
    let ed = editor(&view, cx);
    assert_eq!(ed.read_with(cx, |e, _| e.chips.clone()), ["x", "y"]);
    assert!(painted(cx).iter().any(|t| t == "x (on 2 of 3) ×"), "says it's on some");
    click(cx, "tag-chip-0");
    click(cx, "tag-done");
    assert_eq!(
        json(&data, "alpha", "picture-tags.json"),
        serde_json::json!({ names[1].clone(): ["y"] }),
        "x off both that had it, y kept"
    );
    assert_eq!(toast(&view, cx).as_deref(), Some("Untagged 2 pictures"));
}

#[gpui_kit::test]
fn backspace_takes_the_last_chip(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    std::fs::write(data.join("images/alpha/tags.json"), r#"["a","b"]"#).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    gallery(&view, cx, "alpha");
    click(cx, "gallery-edit-tags");
    let ed = editor(&view, cx);
    cx.simulate_input("c,d");
    frames(cx);
    assert_eq!(
        ed.read_with(cx, |e, _| e.chips.clone()),
        ["a", "b", "c"],
        "a comma adds"
    );
    keys(cx, "backspace");
    assert_eq!(
        ed.read_with(cx, |e, _| e.chips.clone()),
        ["a", "b", "c"],
        "the typed d went first"
    );
    keys(cx, "backspace");
    assert_eq!(ed.read_with(cx, |e, _| e.chips.clone()), ["a", "b"]);
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.tag_editor.is_none()), "Esc closes");
    assert_eq!(
        json(&data, "alpha", "tags.json"),
        serde_json::json!(["a", "b"]),
        "nothing applied"
    );
}

/// Esc keeps a tag whose chip was shown (the walk's "holiday" lost on Esc) and drops only half-typed text; one
/// undo takes it back.
#[gpui_kit::test]
fn escape_keeps_shown_chips(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    gallery(&view, cx, "alpha");
    click(cx, "gallery-edit-tags");
    let ed = editor(&view, cx);
    cx.simulate_input("holiday,hal");
    frames(cx);
    assert_eq!(ed.read_with(cx, |e, _| e.chips.clone()), ["holiday"]);
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.tag_editor.is_none()), "Esc closes");
    assert_eq!(
        json(&data, "alpha", "tags.json"),
        serde_json::json!(["holiday"]),
        "the shown chip kept, the half-typed text not"
    );
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert_eq!(json(&data, "alpha", "tags.json"), serde_json::json!([]));
}

#[gpui_kit::test]
fn chip_click_searches(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    std::fs::write(data.join("images/beta/tags.json"), r#"["beach"]"#).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let at = grid
        .read_with(cx, |g, _| g.shown.iter().position(|&i| g.list[i].name == "beta"))
        .unwrap();
    click(cx, gpui_kit::SharedString::from(format!("card-tag-{at}-0")));
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Galleries,
        "the card didn't open"
    );
    assert_eq!(
        grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string()),
        "tag:beach"
    );
    let shown: Vec<String> = grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect());
    assert_eq!(shown, ["beta"]);
}

#[gpui_kit::test]
fn note_edit_and_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    gallery(&view, cx, "alpha");
    keys(cx, "n");
    cx.simulate_input("summer trip");
    frames(cx);
    click(cx, "gallery-note-done");
    let note = data.join("images/alpha/note.txt");
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "summer trip");
    assert!(painted(cx).iter().any(|t| t == "summer trip"), "the header shows it");
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "",
        "an empty note, nothing deleted"
    );
}

/// A note that can't be written leaves the header as it was: it changes only once the write has landed.
#[cfg(unix)]
#[gpui_kit::test]
fn note_kept_when_write_fails(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    std::fs::write(data.join("images/alpha/note.txt"), "old words").unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    gallery(&view, cx, "alpha");
    let dir = data.join("images/alpha");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    keys(cx, "n");
    let all = secondary("a", cx);
    keys(cx, &all);
    cx.simulate_input("new words");
    frames(cx);
    click(cx, "gallery-note-done");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("note.txt")).unwrap(), "old words");
    let shown = painted(cx);
    assert!(shown.iter().any(|t| t == "old words"), "the header keeps it: {shown:?}");
    assert!(!shown.iter().any(|t| t == "new words"));
    assert!(
        toast(&view, cx).is_some_and(|t| t.starts_with("Couldn't")),
        "{:?}",
        toast(&view, cx)
    );
}

#[gpui_kit::test]
fn cover_from_viewer(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    let last = grid.read_with(cx, |g, _| g.items[g.shown[2]].1.file.clone());
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 2, play: false }));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()));
    assert!(cx.update(|window, cx| actions::run("viewer.set_cover", window, cx)));
    frames(cx);
    assert_eq!(json(&data, "alpha", "cover.json"), serde_json::json!({ "file": last }));
    let galleries = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let cover = |cx: &mut VisualTestContext| galleries.read_with(cx, |g, _| g.list[0].cover.clone());
    assert_eq!(
        cover(cx).as_deref(),
        Some(last.as_str()),
        "the Galleries card shows it at once"
    );
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert_eq!(json(&data, "alpha", "cover.json"), serde_json::json!({}));
    assert_ne!(
        cover(cx).as_deref(),
        Some(last.as_str()),
        "undo restores the first picture"
    );
}

#[gpui_kit::test]
fn tag_editor_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    std::fs::write(data.join("images/alpha/tags.json"), r#"["secret"]"#).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    gallery(&view, cx, "alpha");
    click(cx, "gallery-edit-tags");
    let ed = editor(&view, cx);
    assert!(painted(cx).iter().any(|t| t.starts_with("secret")));
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    let shown = painted(cx);
    assert!(
        !shown.iter().any(|t| t.contains("secret") || t.starts_with("Tags of")),
        "only the cover: {shown:?}"
    );
    cx.simulate_input("zzz");
    keys(cx, "enter");
    keys(cx, "backspace");
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    assert_eq!(
        ed.read_with(cx, |e, _| e.chips.clone()),
        ["secret"],
        "keys did nothing behind it"
    );
    assert_eq!(ed.read_with(cx, |e, cx| e.input.read(cx).value().to_string()), "");
    assert_eq!(json(&data, "alpha", "tags.json"), serde_json::json!(["secret"]));
}

#[gpui_kit::test]
fn keyed_tags_sealed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[("STILLROOM_KEY", K1)]);
    let folder = lib(&view, cx).galleries().unwrap()[0].name.clone();
    let grid = gallery(&view, cx, &folder);
    click(cx, "gallery-edit-tags");
    cx.simulate_input("beach");
    frames(cx);
    keys(cx, "enter");
    click(cx, "tag-done");
    cx.update(|window, cx| grid.update(cx, |g, cx| g.pick_all(window, cx)));
    frames(cx);
    keys(cx, "t");
    cx.simulate_input("dunes");
    frames(cx);
    keys(cx, "enter");
    click(cx, "tag-done");
    for file in ["tags.json", "picture-tags.json"] {
        let bytes = std::fs::read(data.join("images").join(&folder).join(file)).unwrap();
        assert!(
            serde_json::from_slice::<serde_json::Value>(&bytes).is_err(),
            "{file} is sealed"
        );
        for word in [&b"beach"[..], b"dunes"] {
            assert!(
                !bytes.windows(word.len()).any(|w| w == word),
                "{file} holds no tag in the clear"
            );
        }
    }
    let lib = lib(&view, cx);
    assert_eq!(lib.galleries().unwrap()[0].tags, ["beach"], "and it reads back");
    assert_eq!(lib.all_tags().unwrap().len(), 2);
}

#[gpui_kit::test]
fn tag_and_note_keys_type_in_the_search(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("tn");
    frames(cx);
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "tn");
    assert!(view.read_with(cx, |a, _| a.tag_editor.is_none()));
    assert!(grid.read_with(cx, |g, _| g.note_input.is_none()));
}

#[gpui_kit::test]
fn viewer_tag_key_and_chip(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    let first = grid.read_with(cx, |g, _| g.items[g.shown[0]].1.file.clone());
    let tagged = serde_json::json!({ first.clone(): ["beach"] });
    std::fs::write(data.join("images/alpha/picture-tags.json"), tagged.to_string()).unwrap();
    grid.update(cx, PicturesView::load);
    frames(cx);
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 0, play: false }));
    frames(cx);
    keys(cx, "shift-t");
    let ed = editor(&view, cx);
    assert_eq!(
        ed.read_with(cx, |e, _| (e.target.clone(), e.chips.clone())).1,
        ["beach"]
    );
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.tag_editor.is_none()));
    keys(cx, "i");
    click(cx, "viewer-tag-0");
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "the viewer closed");
    assert_eq!(
        grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string()),
        "tag:beach"
    );
    assert_eq!(grid.read_with(cx, |g, _| g.shown.len()), 1, "only the tagged picture");
}

/// Done applies the chips added and removed to the tags read then: a tag the engine added while the editor was
/// open (Save the source's tags) stays.
#[gpui_kit::test]
fn tag_editor_keeps_engine_tags(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    std::fs::write(data.join("images/alpha/tags.json"), r#"["beach","sand"]"#).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    gallery(&view, cx, "alpha");
    click(cx, "gallery-edit-tags");
    let ed = editor(&view, cx);
    assert_eq!(ed.read_with(cx, |e, _| e.chips.clone()), ["beach", "sand"]);
    // the engine, while the editor is open
    assert_eq!(lib(&view, cx).add_tags("alpha", &["Ann Example".into()]).unwrap(), 1);
    ed.update(cx, |e, cx| e.remove("sand", cx));
    click(cx, "tag-done");
    assert!(view.read_with(cx, |a, _| a.tag_editor.is_none()), "closed");
    assert_eq!(
        json(&data, "alpha", "tags.json"),
        serde_json::json!(["beach", "ann example"])
    );
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert_eq!(
        json(&data, "alpha", "tags.json"),
        serde_json::json!(["beach", "sand", "ann example"])
    );
}

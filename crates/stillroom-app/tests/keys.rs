//! Settings › Keys: changed keys are saved per library against action ids, bound while that library is open, shown
//! by Help and the cheat-sheet, never take text typed in fields, and never clash silently.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use serde_json::{Value, json};
use std::path::Path;
use stillroom_app::actions::{self, ACTIONS, Group, Overrides, clashes, find, keys_of};
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::reading::Mode;
use stillroom_app::viewer::Viewer;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn overrides(pairs: &[(&str, &[&str])]) -> Overrides {
    pairs
        .iter()
        .map(|(id, keys)| ((*id).to_string(), keys.iter().map(|k| (*k).to_string()).collect()))
        .collect()
}

/// `prefs.json` as an earlier session left it.
fn write_prefs(data: &Path, prefs: &Value) {
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(data.join("stillroom/prefs.json"), prefs.to_string()).unwrap();
}

fn saved(data: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(data.join("stillroom/prefs.json")).unwrap()).unwrap()
}

/// Waits for the background save: until `prefs.json` says `done`.
fn wait_saved(data: &Path, cx: &mut VisualTestContext, done: impl Fn(&Value) -> bool) {
    for _ in 0..100 {
        cx.run_until_parked();
        if let Ok(bytes) = std::fs::read(data.join("stillroom/prefs.json"))
            && let Ok(v) = serde_json::from_slice::<Value>(&bytes)
            && done(&v)
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("prefs.json never reached the state");
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    extra: &[(&str, &str)],
) -> (Entity<StillroomApp>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    vars.extend_from_slice(extra);
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// What `keys_for` writes for an action now ("Right", "N").
/// The keys bound to `id` now, as the keymap writes them ("right", not the platform's "→"), space-separated.
fn keys_now(id: &str, cx: &mut VisualTestContext) -> String {
    let def = actions::find(id).unwrap();
    cx.update(|window, _| {
        actions::keystrokes_now(def, window)
            .iter()
            .map(|k| k.unparse(gpui_kit::OperatingSystem::Linux))
            .collect::<Vec<_>>()
            .join(" ")
    })
}

fn set_keys(view: &Entity<StillroomApp>, keys: &Overrides, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| app.set_keys(keys.clone(), cx));
    frames(cx);
}

fn open_viewer(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Entity<Viewer> {
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    view.read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened")
}

fn index(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> usize {
    v.read_with(cx, |v, _| v.index)
}

fn press(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    frames(cx);
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn has(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

/// Settings, tall enough for the Keys section, its search narrowed to `search`.
fn on_keys(cx: &mut VisualTestContext, search: &str) {
    cx.simulate_resize(size(px(1280.), px(3600.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-keyboard");
    frames(cx);
    click(cx, "keys-open");
    click(cx, "keys-search");
    cx.simulate_input(search);
    frames(cx);
}

#[test]
fn clashes_none_by_default() {
    assert_eq!(clashes(&Overrides::new()), []);
}

#[test]
fn clashes_pictures_and_grid_overlap() {
    // the picture grid is one element with both contexts: Edit note on Set aside's key takes it
    let c = clashes(&overrides(&[("gallery.edit_note", &["delete"])]));
    assert!(
        c.iter().any(|c| {
            let pair = [c.first, c.second];
            pair.contains(&"gallery.edit_note") && pair.contains(&"selection.set_aside")
        }),
        "{c:?}"
    );
    // Galleries and Pictures are never on screen together
    assert_eq!(clashes(&overrides(&[("galleries.rename", &["n"])])), []);
}

#[test]
fn clashes_table() {
    // same context: Star's p in the viewer
    let same = clashes(&overrides(&[("viewer.next", &["p"])]));
    assert_eq!(same.len(), 1);
    assert_eq!((same[0].first, same[0].second), ("viewer.next", "viewer.star"));
    // an everywhere action and a context's: the narrower wins there by design, no clash
    assert_eq!(clashes(&overrides(&[("app.go_galleries", &["right"])])), []);
    // two contexts
    assert_eq!(
        clashes(&overrides(&[("selection.tag", &["p"])])),
        [],
        "Star's p is the viewer's"
    );
    // spelled differently, one key: secondary- is ctrl- here
    let os = if cfg!(target_os = "macos") { "cmd-1" } else { "ctrl-1" };
    assert_eq!(clashes(&overrides(&[("app.go_starred", &[os])])).len(), 1);
    // the strip sits inside the viewer: a viewer action on the strip's Down clashes with it
    let strip = clashes(&overrides(&[("viewer.next", &["down"])]));
    assert!(
        strip
            .iter()
            .any(|c| [c.first, c.second] == ["viewer.next", "viewer.strip_down"]
                || [c.first, c.second] == ["viewer.strip_down", "viewer.next"]),
        "{strip:?}"
    );
    // the picture grid is a Grid too: a selection action on Enter clashes with opening the picture there
    let enter = clashes(&overrides(&[("selection.tag", &["enter"])]));
    assert!(
        enter
            .iter()
            .any(|c| [c.first, c.second] == ["selection.tag", "pictures.open"]
                || [c.first, c.second] == ["pictures.open", "selection.tag"]),
        "{enter:?}"
    );
    // a key that doesn't parse holds nothing, an empty list holds nothing
    assert_eq!(
        clashes(&overrides(&[("viewer.next", &["bogus-bogus"]), ("viewer.star", &[])])),
        []
    );
}

#[test]
fn keys_of_table() {
    let next = find("viewer.next").unwrap();
    let o = overrides(&[("viewer.next", &["n", "bogus-bogus"])]);
    assert_eq!(keys_of(next, &o), ["n"]);
    assert_eq!(keys_of(next, &overrides(&[("viewer.next", &[])])), [] as [&str; 0]);
    assert_eq!(
        keys_of(next, &overrides(&[("viewer.next", &["bogus-bogus"])])),
        ["right"]
    );
    assert_eq!(keys_of(next, &Overrides::new()), ["right"]);
    let hide = find("app.quick_hide").unwrap();
    assert_eq!(
        keys_of(hide, &overrides(&[("app.quick_hide", &["x"])])),
        [] as [&str; 0]
    );
    // the panic key is fixed, and its key and Reveal's are nobody else's
    let panic = find("app.panic").unwrap();
    assert_eq!(
        keys_of(panic, &overrides(&[("app.panic", &["x"])])),
        ["secondary-shift-l"]
    );
    for key in ["secondary-shift-l", "secondary-shift-h"] {
        assert_eq!(keys_of(next, &overrides(&[("viewer.next", &[key])])), ["right"]);
    }
}

#[gpui_kit::test]
fn rebind_takes_effect(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 5)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let v = open_viewer(&view, cx);
    press("right", cx);
    assert_eq!(index(&v, cx), 1);
    set_keys(&view, &overrides(&[("viewer.next", &["n"])]), cx);
    press("n", cx);
    assert_eq!(index(&v, cx), 2, "n moves");
    press("right", cx);
    assert_eq!(index(&v, cx), 2, "the old key doesn't");
    assert_eq!(keys_now("viewer.next", cx), "n");
    // Reset: the arrow again, n nothing
    set_keys(&view, &Overrides::new(), cx);
    press("right", cx);
    assert_eq!(index(&v, cx), 3);
    press("n", cx);
    assert_eq!(index(&v, cx), 3);
    // a second change after a reset still lands
    set_keys(&view, &overrides(&[("viewer.next", &["m"])]), cx);
    press("m", cx);
    assert_eq!(index(&v, cx), 4);
}

#[gpui_kit::test]
fn overrides_saved_and_applied_on_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 5)]);
    write_prefs(&data, &json!({"keys": {"viewer.next": ["n"]}}));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let v = open_viewer(&view, cx);
    press("n", cx);
    assert_eq!(index(&v, cx), 1);
    press("right", cx);
    assert_eq!(index(&v, cx), 1);
    // a change is written for the next open
    set_keys(&view, &overrides(&[("viewer.next", &["m"])]), cx);
    wait_saved(&data, cx, |p| p["keys"] == json!({"viewer.next": ["m"]}));
}

#[gpui_kit::test]
fn defaults_after_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[("STILLROOM_KEY", K1)]);
    set_keys(&view, &overrides(&[("viewer.next", &["n"])]), cx);
    assert_eq!(keys_now("viewer.next", cx), "n");
    view.update(cx, StillroomApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()), "locked");
    assert_eq!(keys_now("viewer.next", cx), "right", "the defaults while locked");
}

#[gpui_kit::test]
fn bad_override_ignored(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(
        &data,
        &json!({"keys": {"viewer.next": ["bogus-bogus"], "viewer.prev": ["n", "bogus-bogus"], "viewer.first": 7,
                          "viewer.last": ["a", 3]}}),
    );
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(keys_now("viewer.next", cx), "right", "nothing usable: the defaults");
    assert_eq!(keys_now("viewer.prev", cx), "n", "the usable one");
    assert_eq!(keys_now("viewer.first", cx), "home", "not a list: ignored");
    assert_eq!(
        keys_now("viewer.last", cx),
        "end",
        "a list with a number in it: ignored"
    );
    assert!(view.read_with(cx, |a, _| a.prefs.keys.contains_key("viewer.prev")));
}

#[gpui_kit::test]
fn unknown_id_kept(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(&data, &json!({"keys": {"future.thing": ["x"]}}));
    let (_view, cx) = open(cx, &data, d.path(), &[]);
    on_keys(cx, "next picture");
    click(cx, "key-change-viewer.next");
    press("n", cx);
    wait_saved(&data, cx, |p| p["keys"]["viewer.next"] == json!(["n"]));
    assert_eq!(saved(&data)["keys"]["future.thing"], json!(["x"]));
    // Reset all leaves what this version doesn't know
    click(cx, "keys-reset-all");
    click(cx, "keys-reset-all-yes");
    wait_saved(&data, cx, |p| p["keys"] == json!({"future.thing": ["x"]}));
}

#[gpui_kit::test]
fn typed_in_fields_follows(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    set_keys(
        &view,
        &overrides(&[("selection.tag", &["g"]), ("app.go_starred", &["j"])]),
        cx,
    );
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("g");
    cx.simulate_keystrokes("j");
    frames(cx);
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "gj");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
}

#[gpui_kit::test]
fn help_shows_new_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    set_keys(&view, &overrides(&[("viewer.star", &["x"])]), cx);
    let text = cx
        .update(|window, _| actions::fill_keys("Star it with {key:viewer.star}.", |id| actions::keys_for(id, window)));
    assert_eq!(text, "Star it with `X`.");
}

#[gpui_kit::test]
fn cheat_sheet_shows_new_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    set_keys(&view, &overrides(&[("viewer.star", &["x"])]), cx);
    let rows = cx.update(|window, _| actions::cheat_rows(Group::Viewer, "", window));
    let star = rows.iter().find(|r| r.1 == "Star").expect("Star is listed");
    assert_eq!(star.0, "X");
    assert!(rows.iter().all(|r| r.0 != "P"), "the old key is gone");
}

#[gpui_kit::test]
fn quick_hide_not_editable(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(&data, &json!({"keys": {"app.quick_hide": ["x"]}}));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(keys_now("app.quick_hide", cx), "`", "its own setting");
    press("x", cx);
    assert!(!view.read_with(cx, |a, _| a.hidden));
    on_keys(cx, "hide now");
    assert!(has(cx, "app.quick_hide"), "its row is shown");
    assert!(!has(cx, "key-change-app.quick_hide"), "with nothing to change");
}

/// A hand-edited `prefs.json` can't give anything quick-hide's keys: they are ignored like any bad key.
#[gpui_kit::test]
fn hand_edited_hide_keys_ignored(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(
        &data,
        &json!({"keys": {"viewer.next": ["`"], "viewer.prev": ["f9"], "viewer.first": ["x", "f9"]}}),
    );
    let (_view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(keys_now("viewer.next", cx), "right");
    assert_eq!(keys_now("viewer.prev", cx), "left");
    assert_eq!(keys_now("viewer.first", cx), "x", "the usable one stays");
}

/// The panic and reveal keys are read-only rows like quick-hide's, and a hand-edited `prefs.json` can't move it or give its key
/// or Reveal hidden galleries' to another action.
#[gpui_kit::test]
fn panic_and_reveal_keys_kept(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(
        &data,
        &json!({"keys": {
            "app.panic": ["x"],
            "library.reveal_hidden": ["y"],
            "viewer.next": ["secondary-shift-l"],
            "viewer.prev": ["secondary-shift-h"],
            "app.go_galleries": ["secondary-shift-h"],
        }}),
    );
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(keys_now("viewer.next", cx), "right");
    assert_eq!(keys_now("viewer.prev", cx), "left");
    press("x", cx);
    assert!(!view.read_with(cx, |a, _| a.hidden), "x isn't the panic key");
    press("y", cx);
    assert!(
        !view.read_with(cx, |a, _| a.library.as_ref().unwrap().shown().reveal),
        "y isn't the reveal key"
    );
    cx.simulate_resize(size(px(1280.), px(12000.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-keyboard");
    click(cx, "keys-open");
    for id in ["app.panic", "library.reveal_hidden"] {
        assert!(has(cx, Box::leak(id.into())), "{id}'s row is shown");
        let change: &'static str = Box::leak(format!("key-change-{id}").into_boxed_str());
        assert!(!has(cx, change), "with nothing to change");
    }
}

/// While a row waits for its key, the reveal key and the panic key end the wait and do what they always do: neither
/// is ever saved.
#[gpui_kit::test]
fn capture_lets_panic_and_reveal_through(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let secondary = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    on_keys(cx, "next picture");
    click(cx, "key-change-viewer.next");
    press(&format!("{secondary}-shift-h"), cx);
    assert!(
        view.read_with(cx, |a, _| a.library.as_ref().unwrap().shown().reveal),
        "revealed"
    );
    assert!(!has(cx, "key-cancel-viewer.next"), "the capture ended");
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()));
    click(cx, "key-change-viewer.next");
    press(&format!("{secondary}-shift-l"), cx);
    assert!(view.read_with(cx, |a, _| a.hidden), "the panic's cover came down");
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()));
}

/// A strip key moved onto the viewer's Right and then reset leaves Right moving the strip: the old override's mask
/// takes the key from the strip action only, never from the viewer around it.
#[gpui_kit::test]
fn strip_reset_keeps_viewer_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    set_keys(&view, &overrides(&[("viewer.strip_down", &["right"])]), cx);
    set_keys(&view, &Overrides::new(), cx);
    let v = open_viewer(&view, cx);
    press("v v", cx);
    assert_eq!(v.read_with(cx, |v, _| v.mode()), Mode::Strip);
    assert_eq!(v.read_with(cx, |v, _| v.strip_scroll()), 0.0);
    press("right", cx);
    assert!(
        v.read_with(cx, |v, _| v.strip_scroll()) > 0.0,
        "Right still goes to the next picture in the strip"
    );
}

/// An override on Backspace, Tab or the arrows never takes them from a text field.
#[gpui_kit::test]
fn field_keys_survive_overrides(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    set_keys(
        &view,
        &overrides(&[("app.go_downloads", &["left"]), ("app.go_trash", &["tab"])]),
        cx,
    );
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("abc");
    cx.simulate_keystrokes("backspace");
    frames(cx);
    assert_eq!(
        search.read_with(cx, |s, _| s.value().to_string()),
        "ab",
        "Backspace edits"
    );
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
}

/// Capture refuses a field's own keys for an action that works everywhere, and says why.
#[gpui_kit::test]
fn capture_refuses_field_keys(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    on_keys(cx, "starred picture");
    let mac = cfg!(target_os = "macos");
    let secondary = |k: &str| format!("{}-{k}", if mac { "cmd" } else { "ctrl" });
    // with modifiers too: select all, copy, undo and a word to the left are the field's own
    let keys = [
        "enter".to_string(),
        "tab".into(),
        "backspace".into(),
        "left".into(),
        secondary("a"),
        secondary("c"),
        secondary("z"),
        if mac { "alt-left".into() } else { "ctrl-left".into() },
    ];
    for key in &keys {
        click(cx, "key-change-app.go_starred");
        press(key, cx);
        assert!(has(cx, "keys-message"), "{key}: a reason is shown");
        assert!(
            view.read_with(cx, |a, _| a.prefs.keys.is_empty()),
            "{key}: nothing saved"
        );
    }
}

/// A hand-edited file can't give an action that works everywhere a field's keys, with modifiers or Esc: the field
/// keeps Select all and Esc.
#[gpui_kit::test]
fn hand_edited_field_keys_ignored(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(
        &data,
        &json!({"keys": {"app.go_starred": ["secondary-a"], "app.go_downloads": ["escape"]}}),
    );
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.read_with(cx, |a, _| {
        for id in ["app.go_starred", "app.go_downloads"] {
            let def = find(id).unwrap();
            assert_eq!(keys_of(def, &a.prefs.keys), def.keys, "{id}: the defaults");
        }
    });
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("abc");
    press(if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }, cx);
    cx.simulate_input("x");
    frames(cx);
    assert_eq!(
        search.read_with(cx, |s, _| s.value().to_string()),
        "x",
        "Select all selected"
    );
    press("escape", cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
}

/// A newer version's shapes in `keys` survive a save by this one.
#[gpui_kit::test]
fn keys_of_unknown_shape_kept(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(&data, &json!({"keys": {"viewer.first": 7, "future.thing": {"a": 1}}}));
    let (_view, cx) = open(cx, &data, d.path(), &[]);
    on_keys(cx, "next picture");
    click(cx, "key-change-viewer.next");
    press("n", cx);
    wait_saved(&data, cx, |p| p["keys"]["viewer.next"] == json!(["n"]));
    assert_eq!(saved(&data)["keys"]["viewer.first"], json!(7));
    assert_eq!(saved(&data)["keys"]["future.thing"], json!({"a": 1}));
}

/// Another library's keys are never read: a second open, and a failed one, start from the defaults.
#[gpui_kit::test]
fn second_library_has_its_own_keys(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let a = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(&a, &json!({"keys": {"viewer.next": ["n"]}}));
    let d2 = tempfile::tempdir().unwrap();
    let b = library(d2.path(), None, &[("beta", 2)]);
    let keyed_dir = tempfile::tempdir().unwrap();
    let keyed = library(keyed_dir.path(), Some(K1), &[("gamma", 2)]);
    let (view, cx) = open(cx, &a, d.path(), &[]);
    assert_eq!(keys_now("viewer.next", cx), "n");
    view.update(cx, |app, cx| app.open(b.clone(), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()));
    assert_eq!(keys_now("viewer.next", cx), "right", "B has none of A's");
    // an open that fails (a keyed library, no key) leaves the defaults too
    view.update(cx, |app, cx| app.open(a.clone(), cx));
    frames(cx);
    assert_eq!(keys_now("viewer.next", cx), "n");
    view.update(cx, |app, cx| app.open(keyed.clone(), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()), "key needed");
    assert_eq!(keys_now("viewer.next", cx), "right");
}

#[gpui_kit::test]
fn capture_esc_cancels(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    on_keys(cx, "next picture");
    click(cx, "key-change-viewer.next");
    assert!(has(cx, "key-cancel-viewer.next"), "waiting for the key");
    assert!(!has(cx, "key-change-viewer.next"));
    press("escape", cx);
    assert!(has(cx, "key-change-viewer.next"), "back to the row");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Settings,
        "Esc went nowhere else"
    );
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()));
    // quick-hide's key ends the capture and hides on the first press; it is never saved
    click(cx, "key-change-viewer.next");
    press("`", cx);
    assert!(view.read_with(cx, |a, _| a.hidden), "the cover came down");
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()));
    press("`", cx);
    assert!(!view.read_with(cx, |a, _| a.hidden));
    assert!(!has(cx, "key-cancel-viewer.next"), "no capture left");
    press("n", cx);
    assert!(
        view.read_with(cx, |a, _| a.prefs.keys.is_empty()),
        "nothing waits for a key"
    );
    // the other hide key isn't bound now: it ends the capture and is still never saved
    on_keys(cx, "next picture");
    click(cx, "key-change-viewer.next");
    press("f9", cx);
    assert!(has(cx, "key-change-viewer.next"));
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()));
}

/// A click outside the row ends the capture, so typing in the search box is only text.
#[gpui_kit::test]
fn capture_ends_on_click_elsewhere(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    on_keys(cx, "next picture");
    click(cx, "key-change-viewer.next");
    assert!(has(cx, "key-cancel-viewer.next"), "waiting for the key");
    click(cx, "keys-search");
    assert!(has(cx, "key-change-viewer.next"), "the capture ended");
    press("backspace", cx);
    press("e", cx);
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()), "nothing bound");
    assert!(has(cx, "key-change-viewer.next"), "the search still finds the row");
}

#[gpui_kit::test]
fn change_saves_and_reset_restores(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    on_keys(cx, "next picture");
    assert!(!has(cx, "key-reset-viewer.next"));
    click(cx, "key-change-viewer.next");
    press("n", cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.keys.clone()),
        overrides(&[("viewer.next", &["n"])])
    );
    assert_eq!(keys_now("viewer.next", cx), "n");
    wait_saved(&data, cx, |p| p["keys"] == json!({"viewer.next": ["n"]}));
    click(cx, "key-reset-viewer.next");
    assert_eq!(keys_now("viewer.next", cx), "right");
    wait_saved(&data, cx, |p| p["keys"] == json!({}));
    // the default pressed again leaves no override behind
    click(cx, "key-change-viewer.next");
    press("right", cx);
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()));
}

#[gpui_kit::test]
fn use_here_instead_moves_key(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    on_keys(cx, "next picture");
    click(cx, "key-change-viewer.next");
    press("p", cx);
    // Star has p: said on the row, nothing changed or saved
    assert!(has(cx, "key-use-here-viewer.next"));
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()));
    assert_eq!(keys_now("viewer.next", cx), "right");
    click(cx, "key-cancel-viewer.next");
    assert!(view.read_with(cx, |a, _| a.prefs.keys.is_empty()));
    assert!(has(cx, "key-change-viewer.next"));
    // again, and take it
    click(cx, "key-change-viewer.next");
    press("p", cx);
    click(cx, "key-use-here-viewer.next");
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.keys.clone()),
        overrides(&[("viewer.next", &["p"]), ("viewer.star", &[])])
    );
    assert_eq!(clashes(&view.read_with(cx, |a, _| a.prefs.keys.clone())), []);
    assert_eq!(keys_now("viewer.next", cx), "p");
    assert_eq!(keys_now("viewer.star", cx), "");
    wait_saved(&data, cx, |p| p["keys"]["viewer.star"] == json!([]));
    // and p now steps in the viewer
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let v = view.read_with(cx, |a, _| a.viewer.clone()).unwrap();
    press("p", cx);
    assert_eq!(index(&v, cx), 1);
}

#[gpui_kit::test]
fn every_action_has_a_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (_view, cx) = open(cx, &data, d.path(), &[]);
    cx.simulate_resize(size(px(1280.), px(12000.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-keyboard");
    click(cx, "keys-open");
    for d in ACTIONS {
        let change = !actions::is_fixed(d.id);
        let id: &'static str = Box::leak(format!("key-change-{}", d.id).into_boxed_str());
        assert_eq!(has(cx, id), change, "{}", d.id);
    }
}

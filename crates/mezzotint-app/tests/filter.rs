//! The filter bar and Save: chips write the search's text (the one source of truth) and read it back, Save keeps a
//! search in the sidebar as a smart folder at its place, one click opens it, and it undoes. An older library's saved
//! searches open as smart folders; with a key, `smart-folders.json` is sealed.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::component::input::InputState;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Focusable as _, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::filter_bar::SaveSearch;
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::listing::SEARCH_PAUSE;
use mezzotint_app::pictures::PicturesView;
use mezzotint_core::query::Field;
use mezzotint_core::smart::{Match, Place};
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    screen: Screen,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    view.update(cx, |app, cx| app.go(screen, cx));
    frames(cx);
    (view, cx)
}

fn galleries(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.read_with(cx, |app, _| app.galleries.clone()).unwrap()
}

fn pictures(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PicturesView> {
    view.read_with(cx, |app, _| app.pictures.clone()).unwrap()
}

fn search(input: &Entity<InputState>, text: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
    });
    cx.simulate_input(text);
    cx.executor().advance_clock(SEARCH_PAUSE);
    frames(cx);
}

fn text(input: &Entity<InputState>, cx: &mut VisualTestContext) -> String {
    input.read_with(cx, |s, _| s.value().to_string())
}

fn chip(cx: &mut VisualTestContext, id: &'static str) -> String {
    cx.update(|window, _| window.find(id).label().unwrap_or_default().to_string())
}

fn shown_galleries(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<String> {
    let mut names: Vec<String> = grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect());
    names.sort();
    names
}

fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

/// alpha: 4 pictures, the even ones portrait (8 x 12), the odd ones landscape.
fn shapes(dir: &Path) -> std::path::PathBuf {
    common::library_painted(dir, None, &[("alpha", 4)], &|i, rgb| {
        let (w, h) = if i % 2 == 0 { (8, 12) } else { (12, 8) };
        image::RgbImage::from_pixel(w, h, image::Rgb(rgb))
    })
}

/// alpha from example.com; beta and gamma from www.example.org.
fn sites(dir: &Path) -> std::path::PathBuf {
    let data = common::library(dir, None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    for g in ["beta", "gamma"] {
        let meta = data.join(format!("images/{g}/gallery.json"));
        let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta).unwrap()).unwrap();
        v["sources"][0]["url"] = format!("https://www.example.org/{g}").into();
        std::fs::write(&meta, v.to_string()).unwrap();
    }
    data
}

#[gpui_kit::test]
fn chip_writes_query(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, _| assert!(window.try_find("filter-bar").is_none(), "closed at first"));
    cx.update(|window, cx| window.click("filter-toggle", cx));
    frames(cx);
    assert_eq!(chip(cx, "filter-shape"), "Shape");
    grid.update(cx, |g, cx| g.pick_filter(Field::Shape, "Portrait", cx));
    frames(cx);
    assert_eq!(text(&input, cx), "shape:portrait");
    assert_eq!(grid.read_with(cx, |g, _| g.shown.len()), 2, "only the portraits");
    assert_eq!(chip(cx, "filter-shape"), "Shape: Portrait");
    grid.update(cx, |g, cx| g.pick_filter(Field::Shape, "Any", cx));
    frames(cx);
    assert_eq!(text(&input, cx), "");
    assert_eq!(grid.read_with(cx, |g, _| g.shown.len()), 4);
    // typed: the chip follows, and the bar shows by itself once a condition is in
    grid.update(cx, PicturesView::toggle_filter);
    search(&input, "shape:square", cx);
    cx.update(|window, _| assert!(window.try_find("filter-bar").is_some(), "a condition opens it"));
    assert_eq!(chip(cx, "filter-shape"), "Shape: Square");
}

#[gpui_kit::test]
fn custom_value_kept(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "w<300", cx);
    assert_eq!(chip(cx, "filter-width"), "Width: Custom");
    grid.update(cx, |g, cx| g.pick_filter(Field::Shape, "Portrait", cx));
    frames(cx);
    assert_eq!(text(&input, cx), "w<300 shape:portrait");
    assert_eq!(chip(cx, "filter-width"), "Width: Custom", "left alone");
    // while the box doesn't parse the chips wait: the typed text is never thrown away
    search(&input, "w<300 w>", cx);
    grid.update(cx, |g, cx| g.pick_filter(Field::Shape, "Square", cx));
    grid.update(cx, |g, cx| g.set_starred_only(true, cx));
    frames(cx);
    assert_eq!(text(&input, cx), "w<300 w>");
    cx.update(|window, _| {
        assert_eq!(window.find("filter-shape").disabled(), Some(true));
        assert_eq!(window.find("filter-starred").disabled(), Some(true));
    });
}

#[gpui_kit::test]
fn site_chip_lists_sites(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    assert!(
        grid.read_with(cx, |g, _| g.ui.sites.is_empty()),
        "not read before the bar opens"
    );
    cx.update(|window, cx| window.click("filter-toggle", cx));
    for _ in 0..50 {
        frames(cx);
        if grid.read_with(cx, |g, _| !g.ui.sites.is_empty()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        grid.read_with(cx, |g, _| g.ui.sites.clone()),
        [("example.org".to_string(), 2), ("example.com".to_string(), 1)],
        "most galleries first"
    );
    cx.update(|window, cx| grid.update(cx, |g, cx| g.pick_filter(Field::Site, "example.org", window, cx)));
    frames(cx);
    assert_eq!(shown_galleries(&grid, cx), ["beta", "gamma"]);
    assert_eq!(chip(cx, "filter-site"), "Site: example.org");
}

#[gpui_kit::test]
fn clear_keeps_words(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "cats shape:portrait w>=1000", cx);
    cx.update(|window, cx| window.click("filter-clear", cx));
    frames(cx);
    assert_eq!(text(&input, cx), "cats");
    cx.update(|window, _| assert!(window.try_find("filter-bar").is_none(), "only words: the bar goes"));
}

/// Saves `query` from Galleries through Save and its name field, and waits for the edit.
fn save_from_galleries(view: &Entity<MezzotintApp>, query: &str, cx: &mut VisualTestContext) {
    let grid = galleries(view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, query, cx);
    cx.update(|window, cx| window.click("search-save", cx));
    frames(cx);
    cx.update(|window, cx| window.click("search-save-confirm", cx));
    frames(cx);
}

/// The smart folders as the window knows them: (name, query).
fn saved(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    view.read_with(cx, |app, _| {
        app.smart_folders
            .iter()
            .flatten()
            .map(|s| (s.name.clone(), s.query.clone()))
            .collect()
    })
}

fn save(view: &Entity<MezzotintApp>, name: &str, query: &str, place: Place, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| {
        app.save_search(
            &SaveSearch {
                name: name.into(),
                query: query.into(),
                place,
            },
            cx,
        );
    });
    frames(cx);
}

/// Save makes a smart folder (Match all, at the search's place); one click opens it; it undoes.
#[gpui_kit::test]
fn save_and_run(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    cx.update(|window, _| assert!(window.try_find("smart-0").is_none(), "none saved"));
    save_from_galleries(&view, "site:www.example.org", cx);
    assert_eq!(
        saved(&view, cx),
        [("site:example.org".to_string(), "site:example.org".to_string())],
        "the canonical text, also as the name"
    );
    let f = view.read_with(cx, |a, _| a.smart_folders.as_ref().unwrap()[0].clone());
    assert_eq!((f.place, f.matches), (Place::Galleries, Match::All));
    assert_eq!(
        view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
            .as_deref(),
        Some("Saved the search as a smart folder")
    );
    cx.update(|window, _| assert!(window.try_find("toast-undo").is_some(), "with Undo"));
    // from Downloads, a click opens the smart folder: the galleries it holds
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    cx.update(|window, cx| window.click("smart-0", cx));
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::SmartFolder(f.id.clone())
    );
    let grid = galleries(&view, cx);
    assert_eq!(shown_galleries(&grid, cx), ["beta", "gamma"]);
    // undo takes it away
    let z = secondary("z", cx);
    cx.simulate_keystrokes(&z);
    frames(cx);
    assert_eq!(saved(&view, cx).len(), 0);
    cx.update(|window, _| assert!(window.try_find("smart-0").is_none()));
    let redo = secondary("shift-z", cx);
    cx.simulate_keystrokes(&redo);
    frames(cx);
    assert_eq!(saved(&view, cx).len(), 1);
    // the palette lists it, and Enter opens it
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    let k = secondary("k", cx);
    cx.simulate_keystrokes(&k);
    frames(cx);
    cx.simulate_input("site:example");
    frames(cx);
    cx.simulate_keystrokes("enter");
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::SmartFolder(f.id));
}

#[gpui_kit::test]
fn saved_pictures_and_starred_places(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    frames(cx);
    save(&view, "tall", "shape:portrait", Place::Pictures, cx);
    save(&view, "wide", "shape:landscape", Place::Starred, cx);
    // a saved query that no longer reads opens saying why
    save(&view, "broken", "w>", Place::Galleries, cx);
    cx.update(|window, cx| window.click("smart-0", cx));
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Search("shape:portrait".into())
    );
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click("smart-1", cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Starred);
    let grid = pictures(&view, cx);
    assert_eq!(
        text(&grid.read_with(cx, |g, _| g.search.clone()), cx),
        "shape:landscape"
    );
    cx.update(|window, cx| window.click("smart-2", cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| matches!(a.screen, Screen::SmartFolder(_))));
    let grid = galleries(&view, cx);
    assert!(grid.read_with(cx, |g, _| g.smart.as_ref().is_some_and(|s| s.why.is_some())));
}

#[gpui_kit::test]
fn save_full_at_100(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let list: Vec<serde_json::Value> = (0..100)
        .map(|i| serde_json::json!({ "id": format!("id{i:06}"), "name": format!("s{i}"), "matches": "all", "query": "beta" }))
        .collect();
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(
        data.join("stillroom/smart-folders.json"),
        serde_json::json!({ "folders": list }).to_string(),
    )
    .unwrap();
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "alpha", cx);
    assert_eq!(saved(&view, cx).len(), 100);
    assert_eq!(
        grid.read_with(cx, |g, _| g.ui.save_blocked(true)),
        Some("You can keep 100 smart folders")
    );
    cx.update(|window, _| assert_eq!(window.find("search-save").disabled(), Some(true)));
}

/// An older library's saved searches open as smart folders, each at its place, and the sidebar has no Saved
/// searches section.
#[gpui_kit::test]
fn old_saved_searches_open_as_smart_folders(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(
        data.join("stillroom/searches.json"),
        serde_json::json!({ "searches": [
            { "id": "abcd1234", "name": "Beta", "query": "beta", "place": "galleries" },
            { "id": "abcd1235", "name": "Tall", "query": "shape:portrait", "place": "pictures" },
        ] })
        .to_string(),
    )
    .unwrap();
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    assert_eq!(
        saved(&view, cx),
        [
            ("Beta".to_string(), "beta".to_string()),
            ("Tall".to_string(), "shape:portrait".to_string())
        ]
    );
    cx.update(|window, _| {
        assert!(window.try_find("smart-1").is_some());
        assert!(window.try_find("saved-searches").is_none());
    });
    cx.update(|window, cx| window.click("smart-1", cx));
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Search("shape:portrait".into())
    );
}

#[gpui_kit::test]
fn smart_folder_keyed_sealed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()));
    save_from_galleries(&view, "shape:portrait", cx);
    assert_eq!(saved(&view, cx).len(), 1);
    let raw = std::fs::read(data.join("stillroom/smart-folders.json")).unwrap();
    assert!(raw.starts_with(mezzotint_core::sealed::SEALED_MAGIC), "sealed");
    assert!(!String::from_utf8_lossy(&raw).contains("portrait"));
    view.update(cx, MezzotintApp::lock);
    let retiring = view.read_with(cx, |app, _| app.retiring());
    drop(retiring.settle());
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.smart_folders.is_none()),
        "let go with the library"
    );
    cx.update(|window, _| assert!(window.try_find("smart-folders").is_none()));
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    frames(cx);
    assert_eq!(saved(&view, cx).len(), 1, "read back after unlock");
    cx.update(|window, _| assert!(window.try_find("smart-0").is_some()));
}

/// A Save whose write fails: the sidebar shows what the file holds, and the next Save doesn't write the failed one
/// after all.
#[cfg(unix)]
#[gpui_kit::test]
fn failed_save_matches_file(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let own = data.join("stillroom");
    let set = |mode| std::fs::set_permissions(&own, std::fs::Permissions::from_mode(mode)).unwrap();
    set(0o555);
    if std::fs::write(own.join("probe"), b"").is_ok() {
        // run as root: nothing can make the write fail this way
        set(0o755);
        return;
    }
    save_from_galleries(&view, "beta", cx);
    set(0o755);
    frames(cx);
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert!(
        toast
            .as_deref()
            .is_some_and(|t| t.starts_with("Couldn't save the search: ")),
        "{toast:?}"
    );
    assert!(saved(&view, cx).is_empty(), "as the file has it");
    save_from_galleries(&view, "gamma", cx);
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    let on_disk: Vec<String> = lib.smart_folders().unwrap().into_iter().map(|s| s.query).collect();
    assert_eq!(on_disk, ["gamma"], "the failed one never written");
    assert_eq!(saved(&view, cx), [("gamma".to_string(), "gamma".to_string())]);
}

/// Save, then Undo at once (queued behind the save): the undone folder never comes back.
#[gpui_kit::test]
fn save_then_quick_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    for _ in 0..3 {
        view.update(cx, |app, cx| {
            app.save_search(
                &SaveSearch {
                    name: "beta".into(),
                    query: "beta".into(),
                    place: Place::Galleries,
                },
                cx,
            );
            app.undo_last(cx);
        });
        frames(cx);
        assert!(saved(&view, cx).is_empty(), "the undo landed last");
        let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
        assert!(lib.smart_folders().unwrap().is_empty(), "and on disk");
    }
}

/// The keyboard on a smart folder's row: F2 opens Rename, Delete deletes it.
#[gpui_kit::test]
fn smart_folder_keys(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    save_from_galleries(&view, "beta", cx);
    // the first click opens the folder's screen (which takes the keyboard); on it, a click leaves it on the row
    let focus_row = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.update(|window, cx| {
                window.render_frame(cx);
                window.click("smart-0", cx);
            });
            frames(cx);
        }
    };
    focus_row(cx);
    cx.simulate_keystrokes("f2");
    frames(cx);
    assert!(
        view.read_with(cx, |a, cx| a
            .smart_dialog
            .as_ref()
            .is_some_and(|(d, _)| d.read(cx).rename_only)),
        "F2 renames"
    );
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.smart_dialog.is_none()), "Esc closes it");
    assert_eq!(saved(&view, cx)[0].0, "beta", "the name as it was");
    focus_row(cx);
    cx.simulate_keystrokes("delete");
    frames(cx);
    assert!(saved(&view, cx).is_empty(), "Delete deletes it");
}

/// Esc in Save's name field cancels, as Cancel does; and what is saved is the search Save was pressed for.
#[gpui_kit::test]
fn naming_escape_and_query(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "beta", cx);
    cx.update(|window, cx| window.click("search-save", cx));
    frames(cx);
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(
        grid.read_with(cx, |g, _| g.ui.naming.is_none()),
        "Esc closes the name row"
    );
    assert!(saved(&view, cx).is_empty(), "nothing saved");
    cx.update(|window, cx| window.click("search-save", cx));
    frames(cx);
    search(&input, "gamma", cx);
    cx.update(|window, cx| window.click("search-save-confirm", cx));
    frames(cx);
    assert_eq!(saved(&view, cx), [("beta".to_string(), "beta".to_string())]);
}

/// A Pictures smart folder clicked on its own screen, after the box was changed, puts its text back.
#[gpui_kit::test]
fn saved_pictures_search_reruns_in_place(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    save(&view, "tall", "shape:portrait", Place::Pictures, cx);
    cx.update(|window, cx| window.click("smart-0", cx));
    frames(cx);
    let grid = pictures(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "shape:landscape", cx);
    cx.update(|window, cx| window.click("smart-0", cx));
    frames(cx);
    assert_eq!(text(&input, cx), "shape:portrait");
    assert_eq!(grid.read_with(cx, |g, _| g.shown.len()), 2);
}

/// A Starred smart folder whose grid wasn't made (Help pressed first) leaves nothing for a later Starred visit.
#[gpui_kit::test]
fn starred_query_not_left_over(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    save(&view, "wide", "shape:landscape", Place::Starred, cx);
    let id = view.read_with(cx, |a, _| a.smart_folders.as_ref().unwrap()[0].id.clone());
    view.update(cx, |app, cx| {
        app.open_smart(&id, cx);
        app.go(Screen::Help(None), cx);
    });
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Starred, cx));
    frames(cx);
    let grid = pictures(&view, cx);
    assert_eq!(text(&grid.read_with(cx, |g, _| g.search.clone()), cx), "");
}

/// An empty Starred grid draws no search box, so the search key doesn't send the keyboard into it; its filter bar
/// has no Starred only chip (every picture there is starred).
#[gpui_kit::test]
fn empty_starred_no_hidden_box(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Starred);
    let grid = pictures(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, _| assert!(window.try_find("pictures-search").is_none()));
    let f = secondary("f", cx);
    cx.simulate_keystrokes(&f);
    frames(cx);
    assert!(!cx.update(|window, cx| input.read(cx).focus_handle(cx).is_focused(window)));
    grid.update(cx, |g, cx| g.set_search("shape:portrait", cx));
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("filter-bar").is_some());
        assert!(window.try_find("filter-starred").is_none());
    });
}

#[test]
fn sites_asked_again_after_a_change() {
    let mut ui = mezzotint_app::filter_bar::FilterUi::default();
    ui.open = true;
    let q = mezzotint_core::query::parse("").unwrap();
    assert!(ui.sites_due(&q));
    assert!(!ui.sites_due(&q), "once");
    ui.sites_stale();
    assert!(ui.sites_due(&q), "again after the library changed");
}

//! The filter bar and saved searches: chips write the search's text (the one source of truth) and read it back,
//! Save keeps a search in the sidebar, one click runs it, and its rename and delete undo. Nothing of them before
//! unlock or under the cover; with a key, `searches.json` is sealed.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::component::input::InputState;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, Focusable as _, Modifiers, OperatingSystem, Role, TestAppContext, VisualTestContext};
use mezzotint_app::actions::{DeleteSearch, RenameSearch};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::filter_bar::SaveSearch;
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::listing::SEARCH_PAUSE;
use mezzotint_app::pictures::PicturesView;
use mezzotint_core::query::Field;
use mezzotint_core::searches::Place;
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

fn saved(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    view.read_with(cx, |app, _| {
        app.searches
            .iter()
            .flatten()
            .map(|s| (s.name.clone(), s.query.clone()))
            .collect()
    })
}

#[gpui_kit::test]
fn save_and_run(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    cx.update(|window, _| assert!(window.try_find("saved-searches").is_none(), "none saved: no section"));
    save_from_galleries(&view, "site:www.example.org", cx);
    assert_eq!(
        saved(&view, cx),
        [("site:example.org".to_string(), "site:example.org".to_string())],
        "the canonical text, also as the name"
    );
    assert_eq!(
        view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
            .as_deref(),
        Some("Saved search")
    );
    cx.update(|window, _| assert!(window.try_find("toast-undo").is_some(), "with Undo"));
    // from Downloads, a click opens Galleries with the search in the box
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    cx.update(|window, cx| window.click("saved-search-0", cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    assert_eq!(text(&input, cx), "site:example.org");
    assert_eq!(shown_galleries(&grid, cx), ["beta", "gamma"]);
    // undo takes it away
    let z = secondary("z", cx);
    cx.simulate_keystrokes(&z);
    frames(cx);
    assert_eq!(saved(&view, cx).len(), 0);
    cx.update(|window, _| assert!(window.try_find("saved-searches").is_none()));
    let redo = secondary("shift-z", cx);
    cx.simulate_keystrokes(&redo);
    frames(cx);
    assert_eq!(saved(&view, cx).len(), 1);
    // the palette lists it, and Enter runs it
    search(&input, "", cx);
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    let k = secondary("k", cx);
    cx.simulate_keystrokes(&k);
    frames(cx);
    cx.simulate_input("site:example");
    frames(cx);
    cx.simulate_keystrokes("enter");
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    assert_eq!(text(&input, cx), "site:example.org");
}

#[gpui_kit::test]
fn saved_pictures_and_starred_places(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    frames(cx);
    for (place, q) in [(Place::Pictures, "shape:portrait"), (Place::Starred, "shape:landscape")] {
        view.update(cx, |app, cx| {
            app.save_search(
                &SaveSearch {
                    name: q.into(),
                    query: q.into(),
                    place,
                },
                cx,
            );
        });
        frames(cx);
    }
    // a saved query that no longer reads opens with its error line
    view.update(cx, |app, cx| {
        app.save_search(
            &SaveSearch {
                name: "broken".into(),
                query: "w>".into(),
                place: Place::Galleries,
            },
            cx,
        );
    });
    frames(cx);
    cx.update(|window, cx| window.click("saved-search-0", cx));
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Search("shape:portrait".into())
    );
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click("saved-search-1", cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Starred);
    let grid = pictures(&view, cx);
    assert_eq!(
        text(&grid.read_with(cx, |g, _| g.search.clone()), cx),
        "shape:landscape"
    );
    cx.update(|window, cx| window.click("saved-search-2", cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    cx.update(|window, _| assert!(window.try_find("search-error").is_some()));
}

#[gpui_kit::test]
fn rename_and_delete_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    save_from_galleries(&view, "beta", cx);
    let id = view.read_with(cx, |a, _| a.searches.as_ref().unwrap()[0].id.clone());
    cx.update(|window, cx| window.dispatch_action(Box::new(RenameSearch { id: id.clone() }), cx));
    frames(cx);
    let field = view.read_with(cx, |a, _| a.renaming.as_ref().unwrap().1.clone());
    cx.update(|window, cx| field.update(cx, |s, cx| s.set_value("Seaside", window, cx)));
    cx.simulate_keystrokes("enter");
    frames(cx);
    assert_eq!(saved(&view, cx)[0].0, "Seaside");
    assert!(view.read_with(cx, |a, _| a.renaming.is_none()));
    let z = secondary("z", cx);
    cx.simulate_keystrokes(&z);
    frames(cx);
    assert_eq!(saved(&view, cx)[0].0, "beta", "the rename undone");
    cx.update(|window, cx| window.dispatch_action(Box::new(DeleteSearch { id }), cx));
    frames(cx);
    assert_eq!(saved(&view, cx).len(), 0);
    cx.simulate_keystrokes(&z);
    frames(cx);
    assert_eq!(
        saved(&view, cx),
        [("beta".to_string(), "beta".to_string())],
        "the delete undone"
    );
    // the row's right-click menu is SEARCH_MENU
    assert_eq!(
        mezzotint_app::actions::SEARCH_MENU,
        ["searches.rename", "searches.delete"]
    );
}

#[gpui_kit::test]
fn save_full_at_100(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let list: Vec<serde_json::Value> = (0..100)
        .map(|i| serde_json::json!({ "id": format!("id{i:05}"), "name": format!("s{i}"), "query": "beta", "place": "galleries" }))
        .collect();
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(
        data.join("stillroom/searches.json"),
        serde_json::json!({ "searches": list }).to_string(),
    )
    .unwrap();
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "alpha", cx);
    assert_eq!(saved(&view, cx).len(), 100);
    assert_eq!(
        grid.read_with(cx, |g, _| g.ui.save_blocked(true)),
        Some("You can keep 100 searches")
    );
    cx.update(|window, _| assert_eq!(window.find("search-save").disabled(), Some(true)));
}

#[gpui_kit::test]
fn saved_searches_need_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| matches!(a.screen, Screen::KeyNeeded { .. })));
    assert!(view.read_with(cx, |a, _| a.searches.is_none()), "not read");
    cx.update(|window, _| assert!(window.try_find("saved-searches").is_none()));
}

#[gpui_kit::test]
fn saved_searches_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    save_from_galleries(&view, "beta", cx);
    cx.update(|window, _| assert!(window.try_find("saved-search-0").is_some()));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("saved-searches").is_none());
        assert!(window.try_find("saved-search-0").is_none());
        assert!(window.try_find("sidebar").is_none(), "only the cover");
    });
}

#[gpui_kit::test]
fn saved_search_keyed_sealed(cx: &mut TestAppContext) {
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
    let raw = std::fs::read(data.join("stillroom/searches.json")).unwrap();
    assert!(raw.starts_with(mezzotint_core::sealed::SEALED_MAGIC), "sealed");
    assert!(!String::from_utf8_lossy(&raw).contains("portrait"));
    view.update(cx, MezzotintApp::lock);
    let retiring = view.read_with(cx, |app, _| app.retiring());
    drop(retiring.settle());
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.searches.is_none()),
        "let go with the library"
    );
    cx.update(|window, _| assert!(window.try_find("saved-searches").is_none()));
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    frames(cx);
    assert_eq!(saved(&view, cx).len(), 1, "read back after unlock");
    cx.update(|window, _| assert!(window.try_find("saved-search-0").is_some()));
}

/// A saved search whose write fails: the sidebar shows what the file holds, and the next edit doesn't write the
/// failed one after all.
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
    let on_disk: Vec<String> = lib.searches().unwrap().into_iter().map(|s| s.query).collect();
    assert_eq!(on_disk, ["gamma"], "the failed one never written");
    assert_eq!(saved(&view, cx), [("gamma".to_string(), "gamma".to_string())]);
}

/// Reads of the saved searches landing out of order: only the newest is kept.
#[gpui_kit::test]
fn stale_searches_read_dropped(cx: &mut TestAppContext) {
    use mezzotint_core::searches::SavedSearch;
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let old = SavedSearch {
        id: "a".into(),
        name: "undone".into(),
        query: "beta".into(),
        place: Place::Galleries,
    };
    view.update(cx, |app, cx| {
        let older = app.load_searches(cx);
        let newer = app.load_searches(cx);
        app.searches_landed(newer, Ok(Vec::new()), cx);
        app.searches_landed(older, Ok(vec![old]), cx);
        assert_eq!(app.searches.as_deref(), Some(&[][..]), "the older read came too late");
    });
}

/// Save, then Undo at once (queued behind the save): the undone search never comes back.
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
        assert!(lib.searches().unwrap().is_empty(), "and on disk");
    }
}

fn click_menu_row(cx: &mut VisualTestContext, label: &str) {
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some(label))
            .unwrap()
            .bounds()
            .center()
    });
    cx.simulate_click(at, Modifiers::none());
    frames(cx);
}

/// Right-click a saved search, Rename: the field keeps the keyboard once the menu has closed.
#[gpui_kit::test]
fn rename_from_menu_keeps_field(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    save_from_galleries(&view, "beta", cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click("saved-search-0", cx);
    });
    frames(cx);
    click_menu_row(cx, "Rename");
    frames(cx);
    let field = view
        .read_with(cx, |a, _| a.renaming.as_ref().map(|r| r.1.clone()))
        .expect("still renaming after the menu closed");
    assert!(cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window)));
    cx.simulate_keystrokes("end");
    cx.simulate_input(" sea");
    cx.simulate_keystrokes("enter");
    frames(cx);
    assert_eq!(saved(&view, cx)[0].0, "beta sea");
}

/// The keyboard on a saved search's row: F2 renames it, Esc gives the rename up, Delete deletes it.
#[gpui_kit::test]
fn saved_search_keys(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = sites(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    save_from_galleries(&view, "beta", cx);
    let focus_row = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("saved-search-0", cx);
        });
        frames(cx);
    };
    focus_row(cx);
    cx.simulate_keystrokes("f2");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.renaming.is_some()), "F2 renames");
    cx.simulate_input("x");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.renaming.is_none()), "Esc ends it");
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

/// A saved Pictures search clicked on its own screen, after the box was changed, puts its text back.
#[gpui_kit::test]
fn saved_pictures_search_reruns_in_place(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    view.update(cx, |app, cx| {
        app.save_search(
            &SaveSearch {
                name: "tall".into(),
                query: "shape:portrait".into(),
                place: Place::Pictures,
            },
            cx,
        );
    });
    frames(cx);
    cx.update(|window, cx| window.click("saved-search-0", cx));
    frames(cx);
    let grid = pictures(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "shape:landscape", cx);
    cx.update(|window, cx| window.click("saved-search-0", cx));
    frames(cx);
    assert_eq!(text(&input, cx), "shape:portrait");
    assert_eq!(grid.read_with(cx, |g, _| g.shown.len()), 2);
}

/// A saved Starred search whose grid wasn't made (Help pressed first) leaves nothing for a later Starred visit.
#[gpui_kit::test]
fn starred_query_not_left_over(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    view.update(cx, |app, cx| {
        app.save_search(
            &SaveSearch {
                name: "wide".into(),
                query: "shape:landscape".into(),
                place: Place::Starred,
            },
            cx,
        );
    });
    frames(cx);
    let id = view.read_with(cx, |a, _| a.searches.as_ref().unwrap()[0].id.clone());
    view.update_in(cx, |app, window, cx| {
        app.run_saved(&id, window, cx);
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

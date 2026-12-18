//! Picking many galleries or pictures (modifier clicks, the drag box, select all, right-click), acting on them from
//! the bulk bar or the menu, and taking it back with undo and redo.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{
    Entity, Modifiers, MouseButton, OperatingSystem, Pixels, Point, Role, TestAppContext, VisualTestContext, point, px,
};
use mezzotint_app::actions::{PICTURE_MENU, find};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::pictures::PicturesView;
use std::path::Path;

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    (view, cx)
}

fn galleries(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.read_with(cx, |a, _| a.galleries.clone()).expect("the grid is up")
}

/// A gallery's picture grid, once it has listed its pictures.
fn pictures(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, name: &str) -> Entity<PicturesView> {
    view.update(cx, |a, cx| a.go(Screen::Gallery(name.into()), cx));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).expect("the grid is up");
    assert!(grid.read_with(cx, |g, _| !g.items.is_empty()), "listed");
    frames(cx);
    grid
}

/// `secondary-<key>` as the test platform types it.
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

fn ctrl(cx: &mut VisualTestContext) -> Modifiers {
    cx.update(|_, cx| Modifiers::secondary_key(cx))
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>, mods: Modifiers) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click_with_modifiers(id, mods, cx);
    });
    frames(cx);
}

fn right_click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    });
    frames(cx);
}

fn shown_text(cx: &mut VisualTestContext, want: &str) -> bool {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().any(|t| t.text() == want)
    })
}

fn gallery_picks(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<String> {
    grid.read_with(cx, |g, _| g.selected.keys().cloned().collect())
}

fn shown_names(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<String> {
    grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect())
}

fn shown_files(grid: &Entity<PicturesView>, cx: &mut VisualTestContext) -> Vec<String> {
    grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.items[i].1.file.clone()).collect())
}

fn picture_picks(grid: &Entity<PicturesView>, cx: &mut VisualTestContext) -> Vec<String> {
    let mut v: Vec<String> = grid.read_with(cx, |g, _| g.selected.keys().map(|(_, f)| f.clone()).collect());
    v.sort();
    v
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

fn stars(data: &Path, gallery: &str) -> Vec<String> {
    let Ok(raw) = std::fs::read_to_string(data.join("images").join(gallery).join("starred.json")) else {
        return Vec::new();
    };
    let mut v: Vec<String> = serde_json::from_str(&raw).unwrap();
    v.sort();
    v
}

/// The open menu's rows, by label (gpui-kit's menu items).
fn menu_rows(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(Role::MenuItem)
            .iter()
            .filter_map(|e| e.label().map(str::to_string))
            .collect()
    })
}

/// Clicks the open menu's row labelled `label`.
fn click_menu_row(cx: &mut VisualTestContext, label: &str) {
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        let row = window
            .find_all_by_role(Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some(label))
            .unwrap();
        row.bounds().center()
    });
    cx.simulate_click(at, Modifiers::none());
    frames(cx);
}

fn seven(dir: &Path) -> std::path::PathBuf {
    let names: Vec<String> = (0..7).map(|i| format!("g{i}")).collect();
    let galleries: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    common::library(dir, None, &galleries)
}

#[gpui_kit::test]
fn ctrl_and_shift_click_select(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(
        d.path(),
        None,
        &[("g0", 1), ("g1", 1), ("g2", 1), ("g3", 1), ("pics", 8)],
    );
    let (view, cx) = open(cx, &data, d.path());
    let grid = galleries(&view, cx);
    let names = shown_names(&grid, cx);
    let m = ctrl(cx);
    click(cx, ("gallery-card", 1usize), m);
    click(cx, ("gallery-card", 4usize), Modifiers::shift());
    assert_eq!(gallery_picks(&grid, cx).len(), 4);
    let rings = [
        "gallery-picked-1",
        "gallery-picked-2",
        "gallery-picked-3",
        "gallery-picked-4",
    ];
    for (i, ring) in (1..=4).zip(rings) {
        assert!(gallery_picks(&grid, cx).contains(&names[i]));
        assert!(cx.debug_bounds(ring).is_some(), "{ring}");
    }
    assert!(cx.debug_bounds("gallery-picked-0").is_none());
    assert!(shown_text(cx, "4 selected"), "the bulk bar counts them");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Galleries,
        "nothing opened"
    );
    keys(cx, "escape");
    grid.read_with(cx, |g, _| assert!(g.selected.is_empty() && !g.selecting));

    let grid = pictures(&view, cx, "pics");
    let files = shown_files(&grid, cx);
    click(cx, ("picture-tile", 2usize), m);
    click(cx, ("picture-tile", 5usize), Modifiers::shift());
    let mut want = files[2..=5].to_vec();
    want.sort();
    assert_eq!(picture_picks(&grid, cx), want);
    assert!(cx.debug_bounds("picture-picked-3").is_some());
    assert!(shown_text(cx, "4 selected"));
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "no viewer");
    keys(cx, "escape");
    grid.read_with(cx, |g, _| assert!(g.selected.is_empty() && !g.selecting));
}

#[gpui_kit::test]
fn drag_box_selects(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = seven(d.path());
    let (view, cx) = open(cx, &data, d.path());
    let grid = galleries(&view, cx);
    let names = shown_names(&grid, cx);
    let card = |cx: &mut VisualTestContext, i: usize| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find(("gallery-card", i)).bounds()
        })
    };
    let (c0, c1) = (card(cx, 0), card(cx, 1));
    // a drag that starts on a card is the card's: no box, nothing picked
    cx.update(|window, cx| window.drag(c0.center(), c1.center(), cx));
    frames(cx);
    assert_eq!(gallery_picks(&grid, cx), Vec::<String>::new());

    // from the margin left of the first card to the middle of the second: both touched
    let from: Point<Pixels> = point(c0.left() - px(4.), c0.top() + px(10.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(c1.center(), Some(MouseButton::Left), Modifiers::none());
    frames(cx);
    assert!(cx.debug_bounds("select-box").is_some(), "the box shows while dragging");
    cx.simulate_mouse_up(c1.center(), MouseButton::Left, Modifiers::none());
    frames(cx);
    assert!(cx.debug_bounds("select-box").is_none());
    let mut picked = gallery_picks(&grid, cx);
    picked.sort();
    let mut want = vec![names[0].clone(), names[1].clone()];
    want.sort();
    assert_eq!(picked, want);
    assert!(grid.read_with(cx, |g, _| g.selecting));

    // a press on a card opens it as before
    keys(cx, "escape");
    click(cx, ("gallery-card", 2usize), Modifiers::none());
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery(names[2].clone())
    );
}

#[gpui_kit::test]
fn select_all_then_search_prunes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = galleries(&view, cx);
    let all = secondary("a", cx);
    keys(cx, &all);
    assert_eq!(
        gallery_picks(&grid, cx).len(),
        3,
        "the grid has the keyboard on arrival"
    );
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("alp");
    cx.executor().advance_clock(mezzotint_app::listing::SEARCH_PAUSE);
    frames(cx);
    assert_eq!(gallery_picks(&grid, cx), ["alpha"], "only what is shown stays picked");
}

#[gpui_kit::test]
fn bulk_star_and_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = pictures(&view, cx, "alpha");
    let files = shown_files(&grid, cx);
    let m = ctrl(cx);
    click(cx, ("picture-tile", 0usize), m);
    click(cx, ("picture-tile", 2usize), Modifiers::shift());
    click(cx, "bulk-star", Modifiers::none());
    let mut want = files[..3].to_vec();
    want.sort();
    assert_eq!(stars(&data, "alpha"), want, "one write, three stars");
    assert_eq!(toast(&view, cx).as_deref(), Some("Star 3 pictures"));
    grid.read_with(cx, |g, _| {
        assert_eq!(g.items.iter().filter(|(_, p)| p.starred).count(), 3, "listed again");
    });

    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert_eq!(stars(&data, "alpha"), Vec::<String>::new());
    assert_eq!(toast(&view, cx).as_deref(), Some("Undone: Star 3 pictures"));
    let redo = secondary("shift-z", cx);
    keys(cx, &redo);
    assert_eq!(stars(&data, "alpha"), want);
    assert_eq!(toast(&view, cx).as_deref(), Some("Redone: Star 3 pictures"));
    // the toast goes after five seconds
    cx.executor().advance_clock(mezzotint_app::app::TOAST_FOR);
    frames(cx);
    assert!(toast(&view, cx).is_none());
}

#[gpui_kit::test]
fn bulk_set_aside_and_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 4)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = pictures(&view, cx, "alpha");
    let files = shown_files(&grid, cx);
    let m = ctrl(cx);
    click(cx, ("picture-tile", 1usize), m);
    click(cx, ("picture-tile", 2usize), Modifiers::none());
    keys(cx, "delete");
    let dir = data.join("images/alpha");
    assert_eq!(shown_files(&grid, cx), [files[0].clone(), files[3].clone()]);
    for f in &files[1..=2] {
        assert!(
            dir.join(format!("{f}.deleted")).exists() && !dir.join(f).exists(),
            "{f}"
        );
    }
    assert_eq!(toast(&view, cx).as_deref(), Some("Moved 2 pictures to the Trash"));
    click(cx, "toast-undo", Modifiers::none());
    assert_eq!(shown_files(&grid, cx), files, "back in the grid");
    for f in &files {
        assert!(dir.join(f).exists(), "{f}");
    }
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("Undone: Moved 2 pictures to the Trash")
    );
    assert!(
        cx.update(|w, _| w.try_find("toast-undo").is_none()),
        "no Undo on an undo"
    );
}

#[gpui_kit::test]
fn gallery_set_aside_and_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = galleries(&view, cx);
    assert_eq!(shown_names(&grid, cx), ["beta", "alpha"]);
    right_click(cx, ("gallery-card", 1usize));
    assert_eq!(gallery_picks(&grid, cx), ["alpha"]);
    click_menu_row(cx, "Move to Trash");
    assert_eq!(shown_names(&grid, cx), ["beta"]);
    assert!(!data.join("images/alpha").exists());
    let trashed: Vec<String> = std::fs::read_dir(data.join("images/.trash"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(trashed.len(), 1);
    assert!(trashed[0].ends_with("-alpha"), "{trashed:?}");
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert!(data.join("images/alpha").exists());
    assert_eq!(shown_names(&grid, cx), ["beta", "alpha"]);
}

/// Hide from a card's right-click menu leaves the grid as it was: not in Select mode with "0 selected" and Done.
#[gpui_kit::test]
fn menu_hide_leaves_select_off(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = galleries(&view, cx);
    assert!(!grid.read_with(cx, |g, _| g.selecting));
    right_click(cx, ("gallery-card", 1usize));
    click_menu_row(cx, "Hide");
    assert_eq!(shown_names(&grid, cx), ["beta"]);
    assert!(!grid.read_with(cx, |g, _| g.selecting), "not left selecting");
    assert!(!shown_text(cx, "0 selected"));
}

#[gpui_kit::test]
fn gallery_in_download_not_set_aside(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    // a download waiting on its confirm writes to alpha when it goes on
    std::fs::create_dir_all(data.join("mezzotint/jobs")).unwrap();
    let job = serde_json::json!({
        "id": "j1", "url": "https://example.org/g/1", "selector": "", "slideshowSelector": "",
        "name": "alpha", "status": "stopped", "error": null, "stated": null, "confirm": "ask", "items": [],
        "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z"
    });
    std::fs::write(data.join("mezzotint/jobs/j1.json"), job.to_string()).unwrap();
    let (view, cx) = open(cx, &data, d.path());
    let in_use = view.read_with(cx, |a, _| a.downloads.as_ref().unwrap().galleries_in_use());
    assert!(in_use.contains("alpha"), "{in_use:?}");
    let grid = galleries(&view, cx);
    let m = ctrl(cx);
    click(cx, ("gallery-card", 0usize), m);
    click(cx, ("gallery-card", 1usize), m);
    assert_eq!(gallery_picks(&grid, cx).len(), 2);
    // the busy pick no longer greys the button for the whole selection
    let disabled = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("bulk-set-aside").disabled()
    });
    assert_ne!(disabled, Some(true));
    keys(cx, "delete");
    assert!(data.join("images/alpha").exists(), "the one downloading stays");
    assert!(!data.join("images/beta").exists(), "the rest go");
    let said = toast(&view, cx).unwrap_or_default();
    assert!(said.contains("1 left alone"), "{said}");
}

#[gpui_kit::test]
fn right_click_selects_only_target(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = pictures(&view, cx, "alpha");
    let files = shown_files(&grid, cx);
    let m = ctrl(cx);
    click(cx, ("picture-tile", 0usize), m);
    click(cx, ("picture-tile", 1usize), m);
    assert_eq!(picture_picks(&grid, cx).len(), 2);
    right_click(cx, ("picture-tile", 3usize));
    assert_eq!(picture_picks(&grid, cx), [files[3].clone()]);
    // the plugins' slot is no row of its own: it lists each plugin's actions, none here; a gallery's own grid has no
    // Go to gallery
    let want: Vec<String> = PICTURE_MENU
        .iter()
        .filter(|id| !["plugins.actions", "pictures.go_gallery"].contains(*id))
        .filter_map(|id| find(id))
        .map(|d| d.label.to_string())
        .collect();
    assert_eq!(menu_rows(cx), want);
    // a picked tile's right-click keeps the picks (Esc closes the menu, then stops picking)
    keys(cx, "escape");
    keys(cx, "escape");
    click(cx, ("picture-tile", 0usize), m);
    click(cx, ("picture-tile", 1usize), m);
    right_click(cx, ("picture-tile", 1usize));
    assert_eq!(picture_picks(&grid, cx).len(), 2);
}

#[gpui_kit::test]
fn open_source_one_click_only(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    // gamma's source is a script, not a web page
    let meta = data.join("images/gamma/gallery.json");
    let text = std::fs::read_to_string(&meta).unwrap();
    std::fs::write(
        &meta,
        text.replace("https://example.com/gamma\"", "javascript:alert(1)\""),
    )
    .unwrap();
    let (view, cx) = open(cx, &data, d.path());
    let grid = galleries(&view, cx);
    assert_eq!(shown_names(&grid, cx), ["gamma", "beta", "alpha"]);
    let m = ctrl(cx);
    click(cx, ("gallery-card", 0usize), m);
    assert!(common::bulk_more(cx, "Open the source page"));
    assert_eq!(cx.opened_url(), None, "a javascript: source opens nothing");
    keys(cx, "escape");
    click(cx, ("gallery-card", 2usize), m);
    assert!(common::bulk_more(cx, "Open the source page"));
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/alpha"));
    click(cx, ("gallery-card", 1usize), Modifiers::none());
    assert_eq!(gallery_picks(&grid, cx).len(), 2);
    let can = grid.read_with(cx, |g, _| g.available("selection.open_source"));
    assert!(!can, "never a burst of tabs: greyed out for two picks");
}

#[gpui_kit::test]
fn viewer_set_aside_moves_on(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = pictures(&view, cx, "alpha");
    let files = shown_files(&grid, cx);
    click(cx, ("picture-tile", 0usize), Modifiers::none());
    let viewer = view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer is open");
    keys(cx, "delete");
    viewer.read_with(cx, |v, _| {
        assert_eq!(v.items.len(), 2);
        assert_eq!(v.items[v.index].1.file, files[1], "the next picture shows");
    });
    let dir = data.join("images/alpha");
    assert!(dir.join(format!("{}.deleted", files[0])).exists());
    assert_eq!(
        shown_files(&grid, cx),
        files[1..].to_vec(),
        "gone from the grid underneath"
    );
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert!(dir.join(&files[0]).exists());
    assert_eq!(shown_files(&grid, cx), files, "back in the grid");
    let still = view.read_with(cx, |a, _| a.viewer.clone()).unwrap();
    assert_eq!(still.entity_id(), viewer.entity_id(), "the viewer stays open");
    still.read_with(cx, |v, _| {
        assert_eq!(v.items[v.index].1.file, files[1], "on its picture");
    });
}

#[gpui_kit::test]
fn bulk_bar_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let m = ctrl(cx);
    click(cx, ("gallery-card", 0usize), m);
    assert!(cx.update(|w, _| w.try_find("bulk-bar").is_some()));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(cx.update(|w, _| w.try_find("bulk-bar").is_none()));
    assert!(!shown_text(cx, "1 selected"), "only the cover draws");
}

#[gpui_kit::test]
fn menu_closed_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    right_click(cx, ("gallery-card", 0usize));
    assert!(!menu_rows(cx).is_empty(), "the menu is open");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(menu_rows(cx), Vec::<String>::new());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(menu_rows(cx).is_empty(), "closed, not just hidden");

    // the viewer's own dark menu too
    let grid = pictures(&view, cx, "alpha");
    drop(grid);
    click(cx, ("picture-tile", 0usize), Modifiers::none());
    right_click(cx, "viewer-stage");
    assert!(cx.update(|w, _| w.try_find("viewer-menu").is_some()));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(cx.update(|w, _| w.try_find("viewer-menu").is_none()));
}

#[gpui_kit::test]
fn undo_unavailable_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = pictures(&view, cx, "alpha");
    let files = shown_files(&grid, cx);
    let m = ctrl(cx);
    click(cx, ("picture-tile", 0usize), m);
    click(cx, "bulk-star", Modifiers::none());
    assert_eq!(stars(&data, "alpha"), [files[0].clone()]);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let undo = secondary("z", cx);
    keys(cx, &undo);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(
        stars(&data, "alpha"),
        [files[0].clone()],
        "nothing changed behind the cover"
    );
    keys(cx, &undo);
    assert_eq!(
        stars(&data, "alpha"),
        Vec::<String>::new(),
        "undo works again once it is down"
    );
}

/// A tile's own star is undoable too, with no toast moving the grid under the pointer.
#[gpui_kit::test]
fn star_click_undoes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = pictures(&view, cx, "alpha");
    let files = shown_files(&grid, cx);
    cx.update(|window, cx| {
        window.hover(("picture-tile", 1usize), cx);
        window.render_frame(cx);
        window.click(("picture-star", 1usize), cx);
    });
    frames(cx);
    assert_eq!(stars(&data, "alpha"), [files[1].clone()]);
    assert!(toast(&view, cx).is_none());
    let undo = secondary("z", cx);
    keys(cx, &undo);
    assert_eq!(stars(&data, "alpha"), Vec::<String>::new());
    assert!(grid.read_with(cx, |g, _| !g.items[1].1.starred), "the tile follows");
}

/// With motion allowed, a toast whose time is up fades out (`warmth::TOAST_OUT`) before it goes; in a still build it
/// goes at once (above).
#[gpui_kit::test]
fn toast_fades_when_its_time_is_up(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    cx.update(|_, cx| {
        cx.set_global(mezzotint_app::thumbs::QaKnobs {
            moving: true,
            ..mezzotint_app::thumbs::QaKnobs::default()
        });
    });
    view.update(cx, |app, cx| app.show_toast("Said".into(), false, cx));
    cx.executor().advance_clock(mezzotint_app::app::TOAST_FOR);
    frames(cx);
    assert_eq!(toast(&view, cx).as_deref(), Some("Said"), "still there, fading");
    cx.executor()
        .advance_clock(mezzotint_app::warmth::TOAST_OUT + std::time::Duration::from_millis(10));
    frames(cx);
    assert!(toast(&view, cx).is_none(), "gone once faded");
}

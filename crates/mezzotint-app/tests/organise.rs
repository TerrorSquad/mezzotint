//! Organising on screen: dragging pictures into their own order, and rename, merge and split through their dialogs,
//! each undone with one press; a gallery a download writes to can't be merged.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Entity, Modifiers, MouseButton, OperatingSystem, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::order::PictureSort;
use mezzotint_app::pictures::PicturesView;
use std::path::Path;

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

fn ctrl(cx: &mut VisualTestContext) -> Modifiers {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => Modifiers::command(),
        _ => Modifiers::control(),
    }
}

fn keys(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    frames(cx);
}

fn undo(cx: &mut VisualTestContext) {
    let k = secondary("z", cx);
    keys(cx, &k);
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn pick(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let (id, m) = (id.into(), ctrl(cx));
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).bounds().center()
    });
    cx.simulate_click(at, m);
    frames(cx);
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    view.read_with(cx, |a, _| a.galleries.clone()).unwrap()
}

/// (folder, title, count) of every gallery, by folder.
fn listed(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<(String, String, usize)> {
    frames(cx);
    let mut out: Vec<_> = grid.read_with(cx, |g, _| {
        g.list
            .iter()
            .map(|s| (s.name.clone(), s.title.clone(), s.count))
            .collect()
    });
    out.sort();
    out
}

/// The card of gallery `name` as shown now.
fn card(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext, name: &str) -> (&'static str, usize) {
    let at = grid.read_with(cx, |g, _| g.shown.iter().position(|&i| g.list[i].name == name).unwrap());
    ("gallery-card", at)
}

fn pictures(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, name: &str) -> Entity<PicturesView> {
    view.update(cx, |a, cx| a.go(Screen::Gallery(name.into()), cx));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    assert!(grid.read_with(cx, |g, _| !g.items.is_empty()), "listed");
    grid
}

fn shown_files(grid: &Entity<PicturesView>, cx: &mut VisualTestContext) -> Vec<String> {
    grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.items[i].1.file.clone()).collect())
}

fn order_json(data: &Path, gallery: &str) -> serde_json::Value {
    let raw = std::fs::read_to_string(data.join("images").join(gallery).join("order.json")).unwrap_or_default();
    serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null)
}

fn tile(cx: &mut VisualTestContext, i: usize) -> gpui_kit::Bounds<Pixels> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(("picture-tile", i)).bounds()
    })
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        point(from.x + px(8.), from.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    frames(cx);
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

/// The field with the keyboard now: everything in it replaced by `text`.
fn retype(cx: &mut VisualTestContext, text: &str) {
    let all = secondary("a", cx);
    keys(cx, &all);
    cx.simulate_input(text);
    frames(cx);
}

#[gpui_kit::test]
fn drag_reorders(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 5)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = pictures(&view, cx, "alpha");
    let files = shown_files(&grid, cx);
    let (t0, t2) = (tile(cx, 0), tile(cx, 2));
    // tile 0 to just after tile 2: the line shows while dragging, the tile follows the pointer
    let to = point(t2.right() - px(4.), t2.center().y);
    drag(cx, t0.center(), to);
    assert!(cx.debug_bounds("reorder-line").is_some(), "the insertion line shows");
    assert!(cx.debug_bounds("reorder-tile").is_some(), "the dragged tile shows");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frames(cx);
    assert!(cx.debug_bounds("reorder-line").is_none());
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "a drag is no click");
    let want = [1, 2, 0, 3, 4].map(|i| files[i].clone());
    assert_eq!(order_json(&data, "alpha"), serde_json::json!(want));
    assert_eq!(shown_files(&grid, cx), want, "the grid follows");
    assert!(toast(&view, cx).is_some_and(|t| t.starts_with("Reorder")));
    undo(cx);
    assert_eq!(shown_files(&grid, cx), files, "undo puts the order back");

    // two picks move together, in their order, to the end
    let m = ctrl(cx);
    for i in [0usize, 3] {
        let at = tile(cx, i).center();
        cx.simulate_click(at, m);
        frames(cx);
    }
    let (t3, t4) = (tile(cx, 3), tile(cx, 4));
    let to = point(t4.right() - px(2.), t4.center().y);
    drag(cx, t3.center(), to);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frames(cx);
    assert_eq!(shown_files(&grid, cx), [1, 2, 4, 0, 3].map(|i| files[i].clone()));
    undo(cx);
    assert_eq!(shown_files(&grid, cx), files);

    // under Newest first a drag does nothing, and the sort says how to arrange by hand
    grid.update(cx, |g, cx| {
        g.leave_selecting(cx);
        g.sort = PictureSort::Newest;
        g.load(cx);
    });
    frames(cx);
    let before = std::fs::read(data.join("images/alpha/order.json")).ok();
    let shown = shown_files(&grid, cx);
    let (t0, t2) = (tile(cx, 0), tile(cx, 2));
    let to = point(t2.right() - px(4.), t2.center().y);
    drag(cx, t0.center(), to);
    assert!(cx.debug_bounds("reorder-line").is_none(), "no line");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frames(cx);
    assert_eq!(
        std::fs::read(data.join("images/alpha/order.json")).ok(),
        before,
        "nothing written"
    );
    assert_eq!(shown_files(&grid, cx), shown);
    assert!(!grid.read_with(cx, |g, _| g.can_reorder()));
    assert_eq!(
        mezzotint_app::pictures::ARRANGE_HINT,
        "Choose Gallery order to arrange by hand"
    );
}

#[gpui_kit::test]
fn rename_merge_split_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1), ("gamma", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let g = grid(&view, cx);
    let start = listed(&g, cx);

    // Rename (F2 on the one pick): the title changes everywhere, the folder doesn't
    let c = card(&g, cx, "alpha");
    pick(cx, c);
    keys(cx, "f2");
    assert!(view.read_with(cx, |a, _| a.regroup.is_some()), "the dialog opened");
    retype(cx, "Holiday");
    click(cx, "rename-confirm");
    assert!(view.read_with(cx, |a, _| a.regroup.is_none()), "closed");
    let now = listed(&g, cx);
    assert_eq!(now[0], ("alpha".into(), "Holiday".into(), 2), "{now:?}");
    assert!(data.join("images/alpha").is_dir(), "the folder keeps its name");
    let pics = pictures(&view, cx, "alpha");
    assert_eq!(pics.read_with(cx, |p, _| p.title.clone()), "Holiday");
    let g = grid(&view, cx);
    undo(cx);
    assert_eq!(listed(&g, cx), start, "undo gives the title back");

    // Merge alpha and beta into gamma: one gallery left with every picture; one undo gives the three back
    for name in ["alpha", "beta"] {
        let c = card(&g, cx, name);
        pick(cx, c);
    }
    assert!(common::bulk_more(cx, "Merge into…"));
    let targets = view.read_with(cx, |a, cx| a.regroup.as_ref().unwrap().0.read(cx).shown_targets(cx));
    assert_eq!(targets.len(), 1, "only the galleries not picked: {targets:?}");
    assert_eq!(targets[0].0, "gamma");
    click(cx, "merge-target-0");
    click(cx, "merge-confirm");
    let now = listed(&g, cx);
    assert_eq!(now, [("gamma".to_string(), "gamma".to_string(), 6)], "{now:?}");
    assert!(toast(&view, cx).is_some_and(|t| t.starts_with("Merged 3 galleries")));
    undo(cx);
    assert_eq!(listed(&g, cx), start, "undo gives the three back");

    // Split 2 pictures of gamma into "Part 2"; undo
    let pics = pictures(&view, cx, "gamma");
    let files = shown_files(&pics, cx);
    pick(cx, ("picture-tile", 0usize));
    pick(cx, ("picture-tile", 1usize));
    assert!(common::bulk_more(cx, "Move to new gallery…"));
    let title = view.read_with(cx, |a, cx| {
        a.regroup
            .as_ref()
            .unwrap()
            .0
            .read(cx)
            .input
            .read(cx)
            .value()
            .to_string()
    });
    assert_eq!(title, "gamma (part 2)");
    retype(cx, "Part 2");
    click(cx, "split-confirm");
    assert_eq!(shown_files(&pics, cx), files[2..], "the two left gamma");
    let g = grid(&view, cx);
    let now = listed(&g, cx);
    let part = now.iter().find(|(_, t, _)| t == "Part 2").expect("a new gallery");
    assert_eq!(part.2, 2, "{now:?}");
    undo(cx);
    assert_eq!(listed(&g, cx), start, "undo takes the new gallery back");
}

#[gpui_kit::test]
fn merge_refused_while_downloading(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("gamma", 1)]);
    // a download waiting on its confirm writes to gamma when it goes on
    std::fs::create_dir_all(data.join("mezzotint/jobs")).unwrap();
    let job = serde_json::json!({
        "id": "j1", "url": "https://example.org/g/1", "selector": "", "slideshowSelector": "",
        "name": "gamma", "status": "stopped", "error": null, "stated": null, "confirm": "ask", "items": [],
        "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z"
    });
    std::fs::write(data.join("mezzotint/jobs/j1.json"), job.to_string()).unwrap();
    let (view, cx) = open(cx, &data, d.path());
    let in_use = view.read_with(cx, |a, _| a.downloads.as_ref().unwrap().galleries_in_use());
    assert!(in_use.contains("gamma"), "{in_use:?}");
    let g = grid(&view, cx);
    let c = card(&g, cx, "alpha");
    pick(cx, c);
    assert!(common::bulk_more(cx, "Merge into…"));
    click(cx, "merge-target-0");
    let disabled = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("merge-confirm").disabled()
    });
    assert_eq!(disabled, Some(true), "Merge waits for the download");
    click(cx, "merge-confirm");
    assert!(data.join("images/alpha").is_dir(), "never merged");
    assert_eq!(listed(&g, cx).len(), 2);
}

/// A gallery a download writes to greys Rename…, Merge into… and Move to new gallery… out, and the menu says why
/// under each (they ran and did nothing before: the edit leaves a busy gallery out).
#[gpui_kit::test]
fn regroup_greyed_with_reason_while_downloading(cx: &mut TestAppContext) {
    use mezzotint_app::regroup_dialogs::IN_USE;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("gamma", 3)]);
    std::fs::create_dir_all(data.join("mezzotint/jobs")).unwrap();
    let job = serde_json::json!({
        "id": "j1", "url": "https://example.org/g/1", "selector": "", "slideshowSelector": "",
        "name": "gamma", "status": "stopped", "error": null, "stated": null, "confirm": "ask", "items": [],
        "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z"
    });
    std::fs::write(data.join("mezzotint/jobs/j1.json"), job.to_string()).unwrap();
    let (view, cx) = open(cx, &data, d.path());
    let g = grid(&view, cx);
    let c = card(&g, cx, "gamma");
    pick(cx, c);
    for id in ["galleries.rename", "galleries.merge"] {
        assert!(!g.read_with(cx, |g, _| g.available(id)), "{id} greyed out");
        assert_eq!(g.read_with(cx, |g, _| g.blocked(id)), Some(IN_USE), "{id}");
    }
    let c = card(&g, cx, "gamma");
    pick(cx, c);
    let c = card(&g, cx, "alpha");
    pick(cx, c);
    assert!(g.read_with(cx, |g, _| g.available("galleries.rename")), "alpha is free");
    assert_eq!(g.read_with(cx, |g, _| g.blocked("galleries.rename")), None);

    let pics = pictures(&view, cx, "gamma");
    pick(cx, ("picture-tile", 0usize));
    assert!(
        !pics.read_with(cx, |p, _| p.available("pictures.split")),
        "Move to new gallery greyed out"
    );
    assert_eq!(pics.read_with(cx, |p, _| p.blocked("pictures.split")), Some(IN_USE));
}

/// A drag in a searched gallery moves the dragged picture among the shown ones only: it lands just before the shown
/// picture it was dropped on, and every picture the search hides keeps its place.
#[gpui_kit::test]
fn drag_in_a_search_keeps_hidden_places(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 6)]);
    let files: Vec<String> = {
        let lib = mezzotint_core::library::OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
        lib.sync().unwrap();
        let files: Vec<String> = lib.pictures("alpha").unwrap().into_iter().map(|p| p.file).collect();
        let tagged = [1, 3, 5].map(|i| ("alpha".to_string(), files[i].clone(), vec!["pick".to_string()]));
        lib.apply(&mezzotint_core::edits::Edit::PictureTags(tagged.to_vec()), 0)
            .unwrap();
        files
    };
    let (view, cx) = open(cx, &data, d.path());
    let grid = pictures(&view, cx, "alpha");
    grid.update(cx, |g, cx| g.set_search("tag:pick", cx));
    frames(cx);
    assert_eq!(shown_files(&grid, cx), [1, 3, 5].map(|i| files[i].clone()));
    assert!(grid.read_with(cx, |g, _| g.can_reorder()));
    // the last shown (5) dropped on the first (1): just before it in the whole order
    let (t0, t2) = (tile(cx, 0), tile(cx, 2));
    let to = point(t0.left() + px(2.), t0.center().y);
    drag(cx, t2.center(), to);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frames(cx);
    let want = [0, 5, 1, 2, 3, 4].map(|i| files[i].clone());
    assert_eq!(
        order_json(&data, "alpha"),
        serde_json::json!(want),
        "hidden pictures keep their places"
    );
    assert_eq!(shown_files(&grid, cx), [5, 1, 3].map(|i| files[i].clone()));
    // and the first shown (5, now) dropped past the last shown (3): just after it
    let (t0, t2) = (tile(cx, 0), tile(cx, 2));
    let to = point(t2.right() - px(2.), t2.center().y);
    drag(cx, t0.center(), to);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frames(cx);
    let want = [0, 1, 2, 3, 5, 4].map(|i| files[i].clone());
    assert_eq!(order_json(&data, "alpha"), serde_json::json!(want));

    // the grid relisting mid-drag (the search changed) drops the drag: its places were the old list's
    let (t0, t2) = (tile(cx, 0), tile(cx, 2));
    let to = point(t2.right() - px(2.), t2.center().y);
    drag(cx, t0.center(), to);
    assert!(cx.debug_bounds("reorder-line").is_some());
    grid.update(cx, |g, cx| g.set_search("", cx));
    frames(cx);
    assert!(cx.debug_bounds("reorder-line").is_none(), "the drag is dropped");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    frames(cx);
    assert_eq!(order_json(&data, "alpha"), serde_json::json!(want), "nothing written");
}

/// Merge into… with the keyboard only: the search has the keyboard, Down picks a gallery, Enter merges; typing
/// down to one gallery and Enter merges into it; Esc closes with nothing done.
#[gpui_kit::test]
fn merge_keyboard(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1), ("delta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let g = grid(&view, cx);
    let merge = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::MergeGalleries), cx));
        frames(cx);
        assert!(view.read_with(cx, |a, _| a.regroup.is_some()), "the dialog opened");
    };
    let c = card(&g, cx, "alpha");
    pick(cx, c);
    merge(cx);
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.regroup.is_none()), "Esc closes it");
    assert_eq!(listed(&g, cx).len(), 4, "nothing merged");

    // Down to the first other gallery, Enter
    merge(cx);
    let first = view.read_with(cx, |a, cx| {
        a.regroup.as_ref().unwrap().0.read(cx).shown_targets(cx)[0].0.clone()
    });
    keys(cx, "down");
    keys(cx, "enter");
    assert!(view.read_with(cx, |a, _| a.regroup.is_none()), "merged and closed");
    let now = listed(&g, cx);
    assert_eq!(now.len(), 3, "{now:?}");
    assert!(now.iter().any(|(n, _, c)| *n == first && *c == 2), "{now:?}");
    undo(cx);

    // typed down to one gallery: Enter takes it
    let c = card(&g, cx, "beta");
    pick(cx, c);
    merge(cx);
    cx.simulate_input("delt");
    frames(cx);
    keys(cx, "enter");
    let now = listed(&g, cx);
    assert!(now.iter().any(|(n, _, c)| n == "delta" && *c == 2), "{now:?}");
    undo(cx);

    // a search showing only the pick still offers every other gallery to merge into
    cx.update(|window, cx| g.update(cx, |g, cx| g.set_search("alpha", window, cx)));
    frames(cx);
    let c = card(&g, cx, "alpha");
    pick(cx, c);
    merge(cx);
    let mut targets: Vec<String> = view.read_with(cx, |a, cx| {
        a.regroup
            .as_ref()
            .unwrap()
            .0
            .read(cx)
            .shown_targets(cx)
            .into_iter()
            .map(|(n, _)| n)
            .collect()
    });
    targets.sort();
    assert_eq!(targets, ["beta", "delta", "gamma"]);
}

/// F2 renames what has the keyboard: with no pick on Galleries it does nothing (never a smart folder's rename), and
/// in the Galleries search box it doesn't open Rename for the gallery picked behind it.
#[gpui_kit::test]
fn f2_scoped(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let g = grid(&view, cx);
    let nothing =
        |cx: &mut VisualTestContext| view.read_with(cx, |a, _| a.regroup.is_none() && a.smart_dialog.is_none());
    keys(cx, "f2");
    assert!(nothing(cx), "no pick: nothing");
    let c = card(&g, cx, "alpha");
    pick(cx, c);
    let input = g.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
    frames(cx);
    keys(cx, "f2");
    assert!(nothing(cx), "in the search box: nothing");
}

/// Merging the gallery on screen into another leaves its screen for Galleries, as moving it to the Trash does: the
/// window doesn't stay on a gallery that is now in the Trash (found by the model-based tests, M32).
#[gpui_kit::test]
fn merging_the_gallery_on_screen_leaves_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, dir.path());
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    let merge = mezzotint_core::edits::Edit::Merge {
        from: "alpha".into(),
        into: "beta".into(),
    };
    view.update(cx, |a, cx| a.apply_edit(merge, cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
}

fn type_in(cx: &mut VisualTestContext, id: &'static str, text: &str) {
    click(cx, id);
    retype(cx, text);
}

/// Settings › Browsing: a tag renamed, then deleted, everywhere; each one undo; one nothing has is said.
#[gpui_kit::test]
fn tag_renamed_and_deleted_everywhere(cx: &mut TestAppContext) {
    use mezzotint_core::edits::Edit;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    view.update(cx, |a, cx| {
        let tags = |g: &str| (g.to_string(), vec!["cat".to_string()]);
        a.apply_edit(Edit::Tags(vec![tags("alpha"), tags("beta")]), cx);
    });
    frames(cx);
    cx.simulate_resize(gpui_kit::size(px(1280.), px(2400.)));
    view.update(cx, |a, cx| a.go(Screen::Settings, cx));
    frames(cx);
    click(cx, "settings-cat-browsing");
    let names = || lib.all_tags().unwrap().into_iter().map(|(t, _)| t).collect::<Vec<_>>();

    type_in(cx, "tag-from", "nothing");
    click(cx, "tag-delete-all");
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("No gallery or picture has the tag nothing")
    );
    type_in(cx, "tag-from", "Cat");
    click(cx, "tag-rename-all");
    assert_eq!(toast(&view, cx).as_deref(), Some("Type the tag's new name first"));
    type_in(cx, "tag-to", "lynx");
    click(cx, "tag-rename-all");
    assert_eq!(names(), ["lynx"]);
    assert_eq!(toast(&view, cx).as_deref(), Some("Renamed the tag cat to lynx"));
    type_in(cx, "tag-from", "lynx");
    click(cx, "tag-delete-all");
    assert_eq!(names(), Vec::<String>::new());
    for back in ["lynx", "cat"] {
        cx.update(|window, cx| assert!(mezzotint_app::actions::run("edit.undo", window, cx)));
        frames(cx);
        assert_eq!(names(), [back]);
    }
}

/// A chosen cover and a hand-made order go back to the automatic ones, with undo; with neither, a word says so.
#[gpui_kit::test]
fn cover_and_order_back_to_automatic(cx: &mut TestAppContext) {
    use mezzotint_core::edits::Edit;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    let grid = pictures(&view, cx, "alpha");
    let run = |id: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| assert!(mezzotint_app::actions::run(id, window, cx), "{id}"));
        frames(cx);
    };
    run("gallery.auto_cover", cx);
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("This gallery's cover is the automatic one")
    );
    run("gallery.reset_order", cx);
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("This gallery's pictures aren't arranged by hand")
    );

    let files = shown_files(&grid, cx);
    let turned: Vec<String> = files.iter().rev().cloned().collect();
    let edits = [
        Edit::Cover("alpha".into(), Some(files[2].clone())),
        Edit::Order("alpha".into(), turned.clone()),
    ];
    for e in edits {
        view.update(cx, |a, cx| a.apply_edit(e, cx));
        frames(cx);
    }
    assert_eq!(shown_files(&grid, cx), turned);
    run("gallery.auto_cover", cx);
    assert_eq!(lib.pinned_cover("alpha").unwrap(), None);
    run("gallery.reset_order", cx);
    assert!(!lib.has_order("alpha").unwrap());
    assert_eq!(shown_files(&grid, cx), files);
    undo(cx);
    assert_eq!(shown_files(&grid, cx), turned, "undone");
    undo(cx);
    assert_eq!(lib.pinned_cover("alpha").unwrap().as_ref(), Some(&files[2]));
}

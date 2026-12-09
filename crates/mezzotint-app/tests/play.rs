//! Selecting galleries, "Play all" and the Play grid: the mix plays in the order picked, as mezzotint-core lists it.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::pictures::{PicturesView, PlaySource};
use std::path::Path;

/// The app on `data`, drawn once with its galleries grid listed.
fn open_grid<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
) -> (Entity<MezzotintApp>, Entity<GalleriesView>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    let grid = view
        .read_with(cx, |app, _| app.galleries.clone())
        .expect("the grid is up");
    (view, grid, cx)
}

/// Three galleries; shown newest first: gamma, beta, alpha.
fn three(dir: &Path) -> std::path::PathBuf {
    common::library(dir, None, &[("alpha", 2), ("beta", 3), ("gamma", 1)])
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

/// Play all, from the Galleries toolbar's More menu.
fn play_all(cx: &mut VisualTestContext) {
    click(cx, "galleries-more");
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        gpui_kit::test::TestQueryExt::find_all_by_role(&*window, gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some("Play all"))
            .unwrap()
            .bounds()
            .center()
    });
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    cx.run_until_parked();
}

fn shown(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<String> {
    grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect())
}

fn selected(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<String> {
    grid.read_with(cx, |g, _| g.selected.keys().cloned().collect())
}

/// The Play grid once it has listed its pictures.
fn play_grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PicturesView> {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    view.read_with(cx, |app, _| app.pictures.clone())
        .expect("the Play grid is up")
}

fn items(grid: &Entity<PicturesView>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    grid.read_with(cx, |g, _| {
        g.items.iter().map(|(g, p)| (g.clone(), p.file.clone())).collect()
    })
}

fn core_play(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
    names: Option<&[String]>,
) -> Vec<(String, String)> {
    view.read_with(cx, |app, _| {
        let lib = app.library.as_ref().unwrap();
        lib.play(names).unwrap().into_iter().map(|(g, p)| (g, p.file)).collect()
    })
}

#[gpui_kit::test]
fn select_and_pick_in_order(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, grid, cx) = open_grid(cx, &three(d.path()), d.path());
    let names = shown(&grid, cx);
    click(cx, "select");
    click(cx, ("gallery-card", 2usize));
    click(cx, ("gallery-card", 0usize));
    assert_eq!(selected(&grid, cx), [names[2].clone(), names[0].clone()]);
    assert_eq!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::Galleries,
        "picked, not opened"
    );
    cx.update(TestWindowExt::render_frame);
    assert!(cx.debug_bounds("gallery-picked-2").is_some());
    assert!(cx.debug_bounds("gallery-picked-0").is_some());
    assert!(cx.debug_bounds("gallery-picked-1").is_none());
    // a second click unpicks
    click(cx, ("gallery-card", 2usize));
    assert_eq!(selected(&grid, cx), [names[0].clone()]);
}

#[gpui_kit::test]
fn select_all_and_none(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, grid, cx) = open_grid(cx, &three(d.path()), d.path());
    let names = shown(&grid, cx);
    click(cx, "select");
    click(cx, ("gallery-card", 1usize));
    click(cx, "select-all");
    // as the reference's toggleAll: the selection becomes the shown galleries, in shown order
    assert_eq!(selected(&grid, cx), names);
    click(cx, "select-all");
    assert_eq!(selected(&grid, cx), Vec::<String>::new());
    // Done drops the selection
    click(cx, ("gallery-card", 0usize));
    click(cx, "select-done");
    grid.read_with(cx, |g, _| assert!(!g.selecting && g.selected.is_empty()));
}

#[gpui_kit::test]
fn escape_leaves_select(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, grid, cx) = open_grid(cx, &three(d.path()), d.path());
    click(cx, "select");
    click(cx, ("gallery-card", 0usize));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    grid.read_with(cx, |g, _| assert!(!g.selecting && g.selected.is_empty()));
}

/// A search prunes the picks to what it shows: bulk actions act on what you see.
#[gpui_kit::test]
fn search_prunes_selection(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, grid, cx) = open_grid(cx, &three(d.path()), d.path());
    click(cx, "select");
    click(cx, ("gallery-card", 0usize)); // gamma
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("alp");
    cx.executor().advance_clock(mezzotint_app::listing::SEARCH_PAUSE);
    cx.run_until_parked();
    assert_eq!(shown(&grid, cx), ["alpha"]);
    click(cx, ("gallery-card", 0usize)); // alpha
    assert_eq!(selected(&grid, cx), ["alpha"], "gamma let go when searched away");
    grid.read_with(cx, |g, _| assert!(g.selecting));
}

#[gpui_kit::test]
fn play_all_opens_mix_grid(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _grid, cx) = open_grid(cx, &three(d.path()), d.path());
    play_all(cx);
    assert_eq!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::Play(PlaySource::All)
    );
    let grid = play_grid(&view, cx);
    let want = core_play(&view, cx, None);
    assert_eq!(want.len(), 6);
    assert_eq!(items(&grid, cx), want);
    grid.read_with(cx, |g, _| assert_eq!(g.title, "All 3 galleries"));
    // the viewer opens over it at once, and Shift+→ doesn't leave it: a mix isn't one gallery
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()));
    cx.simulate_keystrokes("shift-right");
    cx.run_until_parked();
    view.read_with(cx, |app, _| {
        assert_eq!(app.screen, Screen::Play(PlaySource::All));
        assert!(app.viewer.is_some());
    });
}

#[gpui_kit::test]
fn play_selected_opens_mix_grid(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, galleries, cx) = open_grid(cx, &three(d.path()), d.path());
    click(cx, "select");
    click(cx, ("gallery-card", 2usize)); // alpha
    click(cx, ("gallery-card", 0usize)); // gamma
    click(cx, "play-selected");
    let picked = vec!["alpha".to_string(), "gamma".to_string()];
    assert_eq!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::Play(PlaySource::Galleries(picked.clone()))
    );
    galleries.read_with(cx, |g, _| {
        assert!(!g.selecting && g.selected.is_empty(), "playing ends selecting");
    });
    let grid = play_grid(&view, cx);
    let got = items(&grid, cx);
    assert_eq!(got, core_play(&view, cx, Some(&picked)));
    let order: Vec<&str> = got.iter().map(|(g, _)| g.as_str()).collect();
    assert_eq!(order, ["alpha", "alpha", "gamma"], "in the order picked");
    grid.read_with(cx, |g, _| assert_eq!(g.title, "alpha, gamma"));
}

#[gpui_kit::test]
fn slideshow_is_disabled_with_none_picked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _grid, cx) = open_grid(cx, &three(d.path()), d.path());
    click(cx, "select");
    click(cx, "play-selected");
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Galleries);
}

#[gpui_kit::test]
fn play_label_stays_off_the_title(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("secret-title", 2), ("other", 1)]);
    let (view, _grid, cx) = open_grid(cx, &data, d.path());
    click(cx, "select");
    click(cx, ("gallery-card", 1usize)); // secret-title, the older one
    click(cx, "play-selected");
    let grid = play_grid(&view, cx);
    grid.read_with(cx, |g, _| assert!(g.title.contains("secret-title"), "{}", g.title));
    // the test platform keeps no title of its own, so it must at least not hold the label; the window opens as Mezzotint
    cx.update(|window, _| assert!(!window.window_title().contains("secret")));
    let opened = mezzotint_app::app::window_options().titlebar.and_then(|t| t.title);
    assert_eq!(opened.as_deref(), Some("Mezzotint"));
}

/// "All" while searching is the reference's toggleAll: the selection becomes what is shown, so a pick the search
/// hides is let go, and what plays is what "All" was pressed on.
#[gpui_kit::test]
fn select_all_while_searching(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, grid, cx) = open_grid(cx, &three(d.path()), d.path());
    click(cx, "select");
    click(cx, ("gallery-card", 0usize)); // gamma
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("a");
    cx.executor().advance_clock(mezzotint_app::listing::SEARCH_PAUSE);
    cx.run_until_parked();
    let matching = shown(&grid, cx);
    cx.simulate_input("lp");
    cx.executor().advance_clock(mezzotint_app::listing::SEARCH_PAUSE);
    cx.run_until_parked();
    assert_eq!(shown(&grid, cx), ["alpha"]);
    click(cx, "select-all");
    assert_eq!(selected(&grid, cx), ["alpha"], "replaced by the shown set");
    click(cx, "select-all");
    assert_eq!(selected(&grid, cx), Vec::<String>::new(), "all shown picked: cleared");
    assert!(matching.len() > 1);
}

/// Esc leaves selecting even with the keyboard in the search field after typing there.
#[gpui_kit::test]
fn escape_leaves_select_from_search(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, grid, cx) = open_grid(cx, &three(d.path()), d.path());
    click(cx, "select");
    click(cx, ("gallery-card", 0usize));
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("a");
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    grid.read_with(cx, |g, _| assert!(!g.selecting && g.selected.is_empty()));
}

/// Picking under blur shows the ring and ✓ on a cover that stays blurred; quick-hide keeps the selection, and Esc
/// still leaves selecting once the cover is down.
#[gpui_kit::test]
fn select_under_blur_and_quick_hide(cx: &mut TestAppContext) {
    use mezzotint_app::thumbs::Tile;
    let d = tempfile::tempdir().unwrap();
    let data = three(d.path());
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(data.join("stillroom/prefs.json"), r#"{"blur":true}"#).unwrap();
    let (view, grid, cx) = open_grid(cx, &data, d.path());
    cx.update(|window, _| window.activate_window());
    click(cx, "select");
    click(cx, ("gallery-card", 0usize));
    // the pointer moves on, so the picked cover isn't revealed by hovering
    cx.update(|window, cx| window.hover(("gallery-card", 1usize), cx));
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    let cover = |cx: &mut VisualTestContext| grid.update(cx, |g, cx| g.painted(0, cx));
    assert!(
        matches!(cover(cx), Some(Tile::Placeholder(_))),
        "the picked cover stays blurred"
    );
    assert!(cx.debug_bounds("gallery-picked-0").is_some(), "ring and ✓ show");
    let names = selected(&grid, cx);
    cx.simulate_keystrokes("`");
    cx.run_until_parked();
    assert!(view.read_with(cx, |a, _| a.hidden));
    cx.update(TestWindowExt::render_frame);
    assert!(
        cx.debug_bounds("gallery-picked-0").is_none(),
        "nothing of it under the cover"
    );
    assert_eq!(selected(&grid, cx), names, "kept while covered");
    cx.simulate_keystrokes("`");
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    assert!(!view.read_with(cx, |a, _| a.hidden));
    assert_eq!(selected(&grid, cx), names, "kept after");
    cx.update(TestWindowExt::render_frame);
    assert!(cx.debug_bounds("gallery-picked-0").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    grid.read_with(cx, |g, _| assert!(!g.selecting && g.selected.is_empty()));
}

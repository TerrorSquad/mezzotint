//! The galleries grid: the sorts and search, mezzotint-core's order, typing, clicking and coming back to the window.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::listing::{GallerySort, sort_galleries};
use mezzotint_app::thumbs::Tile;
use mezzotint_core::gallery::GallerySummary;
use std::path::Path;

fn summary(
    name: &str,
    title: &str,
    bytes: u64,
    count: usize,
    tags: &[&str],
    sources: &[&str],
    note: &str,
) -> GallerySummary {
    GallerySummary {
        name: name.into(),
        title: title.into(),
        count,
        bytes,
        cover: None,
        updated_at: None,
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
        note: (!note.is_empty()).then(|| note.into()),
        sources: sources.iter().map(|s| (*s).to_string()).collect(),
    }
}

/// Ties in size and count, mixed-case titles (distinct once lowercased, plus two the same: see the Name ruling),
/// tags, sources and notes.
fn sample() -> Vec<GallerySummary> {
    vec![
        summary(
            "a",
            "Beach Day",
            500,
            10,
            &["summer", "Beach"],
            &["https://Example.com/a"],
            "",
        ),
        summary(
            "b",
            "alpine lakes",
            900,
            10,
            &[],
            &["https://site-b.org/x"],
            "Hello there",
        ),
        summary("c", "Zebra 2", 500, 3, &["animals"], &[], "a NOTE"),
        summary(
            "d",
            "zebra 10",
            100,
            30,
            &["summer"],
            &["https://example.com/d", "https://other.net/d"],
            "",
        ),
        summary("e", "Gamma", 900, 3, &[], &[], ""),
        summary("f", "Gamma", 100, 10, &["beach"], &["https://SITE-B.org/f"], ""),
        summary("g", "delta Ray", 0, 0, &[], &[], "beach house"),
    ]
}

fn names(list: &[GallerySummary], order: impl IntoIterator<Item = usize>) -> Vec<String> {
    order.into_iter().map(|i| list[i].name.clone()).collect()
}

#[test]
fn sorts_are_fixed() {
    let list = sample();
    let pairs = [
        ("newest", GallerySort::Newest),
        ("largest", GallerySort::Largest),
        ("count", GallerySort::Count),
        ("name", GallerySort::Name),
    ];
    let want = [
        ["a", "b", "c", "d", "e", "f", "g"],
        ["b", "e", "a", "c", "d", "f", "g"],
        ["d", "a", "b", "f", "c", "e", "g"],
        ["b", "a", "g", "e", "f", "d", "c"],
    ];
    for ((key, sort), want) in pairs.into_iter().zip(want) {
        assert_eq!(names(&list, sort_galleries(&list, sort)), want, "{key}");
    }
}

fn grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.read_with(cx, |app, _| app.galleries.clone())
        .expect("the grid is up")
}

fn shown(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<String> {
    grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect())
}

/// 30 galleries `g00`..`g29`, each downloaded a day after the one before.
fn thirty(dir: &Path) -> std::path::PathBuf {
    let names: Vec<String> = (0..30).map(|i| format!("g{i:02}")).collect();
    let galleries: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    common::library(dir, None, &galleries)
}

/// The app on `data`, drawn once with its grid listed.
fn open_grid<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
) -> (Entity<MezzotintApp>, Entity<GalleriesView>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    // the welcome's rows would push the grid's lower cards out of the window
    view.update(cx, |a, _| a.prefs.welcomed = true);
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    let grid = grid(&view, cx);
    (view, grid, cx)
}

#[gpui_kit::test]
fn grid_order_matches_core(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = thirty(d.path());
    let (view, grid, cx) = open_grid(cx, &data, d.path());
    let core: Vec<String> = view.read_with(cx, |app, _| {
        app.library
            .as_ref()
            .unwrap()
            .galleries()
            .unwrap()
            .into_iter()
            .map(|g| g.name)
            .collect()
    });
    assert_eq!(core.len(), 30);
    assert_eq!(core[0], "g29", "newest first");
    grid.read_with(cx, |g, _| assert_eq!(g.sort, GallerySort::Newest));
    assert_eq!(shown(&grid, cx), core);
}

#[gpui_kit::test]
fn typing_filters(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = thirty(d.path());
    let (_view, grid, cx) = open_grid(cx, &data, d.path());
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("G1");
    cx.executor().advance_clock(mezzotint_app::listing::SEARCH_PAUSE);
    cx.run_until_parked();
    let want: Vec<String> = (10..20).rev().map(|i| format!("g{i}")).collect();
    assert_eq!(shown(&grid, cx), want, "G1 narrows to g10..g19, newest first");
    grid.read_with(cx, |g, _| assert_eq!(g.filter.text, "G1"));
}

#[gpui_kit::test]
fn click_opens_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, grid, cx) = open_grid(cx, &data, d.path());
    // the visible cards asked for their covers, made and decoded in the background
    let covers: Vec<(String, String)> = grid.read_with(cx, |g, _| {
        g.list
            .iter()
            .map(|g| (g.name.clone(), g.cover.clone().unwrap()))
            .collect()
    });
    let thumbs = grid.read_with(cx, |g, _| g.thumbs.clone());
    for (g, c) in &covers {
        assert!(matches!(thumbs.update(cx, |t, _| t.get(g, c)), Tile::Ready(_)), "{g}");
    }
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("gallery-card", 1usize), cx);
    });
    let screen = view.read_with(cx, |app, _| app.screen.clone());
    assert_eq!(
        screen,
        Screen::Gallery("alpha".into()),
        "the second card is the older gallery"
    );
    // off the grid, its thumbnails leave the atlas
    cx.update(TestWindowExt::render_frame);
    for (g, c) in &covers {
        assert!(matches!(thumbs.update(cx, |t, _| t.get(g, c)), Tile::Pending), "{g}");
    }
}

#[gpui_kit::test]
fn coming_back_picks_up_changes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let (_view, grid, cx) = open_grid(cx, &data, d.path());
    assert_eq!(shown(&grid, cx), ["alpha"]);
    // a gallery is downloaded while the window is in the background
    let other = tempfile::tempdir().unwrap();
    let made = common::library(other.path(), None, &[("fresh", 1)]);
    std::fs::rename(made.join("images/fresh"), data.join("images/fresh")).unwrap();
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(shown(&grid, cx), ["alpha", "fresh"], "synced and listed again");
}

#[gpui_kit::test]
fn a_failed_open_lets_go_of_the_grid(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, grid, cx) = open_grid(cx, &data, d.path());
    let thumbs = grid.read_with(cx, |g, _| g.thumbs.downgrade());
    drop(grid);
    view.update(cx, |app, cx| app.open(d.path().join("gone"), cx));
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    view.read_with(cx, |app, _| {
        assert!(matches!(app.screen, Screen::Start(_)));
        assert!(app.library.is_none() && app.galleries.is_none());
    });
    assert!(thumbs.upgrade().is_none(), "no Thumbs keeps the old library");
}

/// Thumbnail size sets the card width: at a 1280 px window, Large fits fewer cards in a row and Small more.
#[gpui_kit::test]
fn card_grid_follows_thumb_size(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, ThumbSize};
    let d = tempfile::tempdir().unwrap();
    let data = thirty(d.path());
    let (_view, grid, cx) = open_grid(cx, &data, d.path());
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(800.)));
    let mut cols = Vec::new();
    for thumb_size in [ThumbSize::Small, ThumbSize::Medium, ThumbSize::Large] {
        cx.update(|window, cx| {
            let look = Look {
                thumb_size,
                ..Look::default()
            };
            look::apply(look, window.appearance(), cx);
        });
        // the first frame measures the new width, the second lays out the new columns
        for _ in 0..3 {
            cx.update(TestWindowExt::render_frame);
            cx.run_until_parked();
        }
        cols.push(grid.read_with(cx, |g, _| g.cols));
    }
    assert!(cols[0] > cols[1] && cols[1] > cols[2], "Small, Medium, Large: {cols:?}");
    let in_row = cx.update(|window, _| {
        let first = window.find(("gallery-card", 0usize)).bounds().top();
        (0..30usize)
            .take_while(|&i| window.find(("gallery-card", i)).bounds().top() == first)
            .count()
    });
    assert_eq!(in_row, cols[2], "the drawn row has as many cards as the columns say");
}

/// An empty library says so, and its one button goes to Downloads.
#[gpui_kit::test]
fn empty_galleries_goes_to_downloads(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[]);
    let (view, _grid, cx) = open_grid(cx, &data, d.path());
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("empty-galleries").is_some());
        window.click("go-downloads", cx);
    });
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Downloads);
}

/// A search that matches nothing says what was searched, and "Clear search" shows every gallery again.
#[gpui_kit::test]
fn empty_search_clears(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = thirty(d.path());
    let (_view, grid, cx) = open_grid(cx, &data, d.path());
    let search = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("zzz");
    cx.executor().advance_clock(mezzotint_app::listing::SEARCH_PAUSE);
    cx.run_until_parked();
    assert_eq!(shown(&grid, cx), Vec::<String>::new());
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("empty-search").is_some());
        window.click("clear-search", cx);
    });
    cx.run_until_parked();
    assert_eq!(shown(&grid, cx).len(), 30);
    grid.read_with(cx, |g, cx| {
        assert_eq!(g.filter.text, "");
        assert_eq!(g.search.read(cx).value(), "");
    });
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("empty-search").is_none());
    });
}

/// In selection mode a picked card carries the tick badge, and an unpicked one doesn't.
#[gpui_kit::test]
fn selection_ring_and_badge(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (_view, grid, cx) = open_grid(cx, &data, d.path());
    for id in [gpui_kit::ElementId::from("select"), ("gallery-card", 0usize).into()] {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        });
        cx.run_until_parked();
    }
    cx.update(TestWindowExt::render_frame);
    assert!(cx.debug_bounds("gallery-badge-0").is_some(), "picked: the badge");
    assert!(cx.debug_bounds("gallery-badge-1").is_none(), "unpicked: no badge");
    grid.read_with(cx, |g, _| assert_eq!(g.selected.keys().collect::<Vec<_>>(), ["beta"]));
}

/// With blur off, moving over cards changes only their style. GPUI redraws the view holding a hover style once each
/// time the pointer enters or leaves its group (gpui-fast notifies the enclosing view for it), so that is the most it
/// may cost: no notify of the app's own, no state change, no re-measured columns.
#[gpui_kit::test]
fn hover_is_style_only(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (_view, grid, cx) = open_grid(cx, &data, d.path());
    cx.update(|window, _| window.activate_window());
    for _ in 0..2 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
    let state = |cx: &mut VisualTestContext| {
        grid.read_with(cx, |g, _| (g.shown.clone(), g.selected.len(), g.selecting, g.cols))
    };
    let before = state(cx);
    let notified = Rc::new(Cell::new(0));
    let counter = notified.clone();
    let _watch = cx.update(|_, cx| cx.observe(&grid, move |_, _| counter.set(counter.get() + 1)));
    let moves = [0usize, 1, 2, 0];
    for i in moves {
        cx.update(|window, cx| {
            window.hover(("gallery-card", i), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
    assert!(
        notified.get() <= moves.len(),
        "{} redraws for {} hover changes",
        notified.get(),
        moves.len()
    );
    assert_eq!(state(cx), before, "hovering changed the grid's state");
    // GPUI's own redraw and one asked for by the card's hover listener land in the same flush, so the count above
    // can't tell them apart: the listener's answer says it asks for none with blur off
    assert!(
        !grid.update(cx, |g, _| g.reveal.hover(1, true)),
        "the hover listener asks for a redraw"
    );
}

/// At the largest text size the galleries toolbar still fits the smallest window: the search gives way (to no less
/// than 8 rem) and every button stays whole and on screen.
#[gpui_kit::test]
fn galleries_toolbar_fits_at_larger_text(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let data = thirty(d.path());
    let (_view, _grid, cx) = open_grid(cx, &data, d.path());
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1024.), gpui_kit::px(700.)));
    cx.update(|window, cx| {
        let look = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        window.render_frame(cx);
        let width = window.viewport_size().width;
        let rem = window.rem_size();
        // More (the … button) is an icon, and new Galleries actions go in its menu, so it must fit too
        for id in ["select", "galleries-more"] {
            let b = window.find(id).bounds();
            assert!(
                b.left() >= gpui_kit::px(0.) && b.right() <= width,
                "{id} off screen: {b:?} in {width:?}"
            );
            let least = if id == "galleries-more" { rem * 1.5 } else { rem * 3. };
            assert!(b.size.width > least, "{id} squeezed: {b:?}");
        }
    });
}

/// While picking, "1 selected" stands in for the title, whole at Larger text in the smallest window (it read
/// "Gall…" squeezed beside the bar), and Play, Tag and Move to Trash keep their names.
#[gpui_kit::test]
fn picking_title_whole_at_larger_text(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let data = thirty(d.path());
    let (_view, grid, cx) = open_grid(cx, &data, d.path());
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1024.), gpui_kit::px(700.)));
    cx.update(|window, cx| {
        let look = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    grid.update_in(cx, |g, window, cx| {
        g.start_selecting(window, cx);
        g.pick(0, cx);
    });
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        gpui_kit::base::test_support::begin_frame(window);
        window.render_frame(cx);
        let rem = window.rem_size();
        let title = window.find("picking-title").bounds();
        // "1 selected" at 1.125 rem needs about 5.5 rem: well short of that it was cut
        assert!(title.size.width > rem * 5., "title squeezed: {title:?}");
        let texts = gpui_kit::base::test_support::texts(window);
        assert!(texts.iter().any(|t| t.text() == "1 selected"), "the count is the title");
        for id in [
            "play-selected",
            "bulk-tag",
            "bulk-set-aside",
            "bulk-more",
            "select-done",
        ] {
            let b = window.find(id).bounds();
            assert!(b.right() <= window.viewport_size().width, "{id} off screen: {b:?}");
        }
    });
}

/// The picking bar's first button says what it does, "Select all", not "All" alone (M32 review finding 14), and is
/// announced by its registry label.
#[gpui_kit::test]
fn select_all_label(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = thirty(d.path());
    let (_view, grid, cx) = open_grid(cx, &data, d.path());
    grid.update_in(cx, GalleriesView::start_selecting);
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        gpui_kit::base::test_support::begin_frame(window);
        window.render_frame(cx);
        let button = window.find("select-all");
        assert_eq!(button.label(), Some("Select all galleries"));
        // two words drawn, where "All" took under 3 rem
        assert!(
            button.bounds().size.width > window.rem_size() * 4.,
            "{:?}",
            button.bounds()
        );
    });
}

/// The bulk bar at its fullest (a collection's screen: Remove from collection too, beside Export and the organising
/// buttons) fits the smallest window at the default and large text: every button whole and on screen.
#[gpui_kit::test]
fn bulk_bar_fits_the_smallest_window(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let data = thirty(d.path());
    let all: Vec<String> = (0..30).map(|i| format!("g{i:02}")).collect();
    std::fs::write(
        data.join("collections.json"),
        serde_json::json!([{"id": "aaaaaaaa", "name": "Trips", "galleries": all}]).to_string(),
    )
    .unwrap();
    let (view, grid, cx) = open_grid(cx, &data, d.path());
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1024.), gpui_kit::px(700.)));
    view.update(cx, |a, cx| a.go(Screen::Collection("aaaaaaaa".into()), cx));
    cx.run_until_parked();
    grid.update(cx, |g, cx| {
        g.set_selecting(true, cx);
        g.pick_all(cx);
    });
    for size in [TextSize::Default, TextSize::Large] {
        cx.update(|window, cx| {
            let look = Look {
                text_size: size,
                ..Look::default()
            };
            look::apply(look, window.appearance(), cx);
        });
        for _ in 0..3 {
            cx.update(TestWindowExt::render_frame);
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            window.render_frame(cx);
            let width = window.viewport_size().width;
            let rem = window.rem_size();
            for id in [
                "select-all",
                "play-selected",
                "picking-title",
                "bulk-tag",
                "bulk-set-aside",
                "bulk-more",
                "select-done",
            ] {
                let b = window.find(id).bounds();
                assert!(
                    b.left() >= gpui_kit::px(0.) && b.right() <= width,
                    "{size:?}: {id} off screen: {b:?} in {width:?}"
                );
                assert!(b.size.width > rem * 1.2, "{size:?}: {id} squeezed: {b:?}");
            }
        });
    }
}

/// A card's title gets its whole line: the row was once one gap short, and the title (which clips) gave up the
/// difference and lost its descenders (the g of "gamma" read as an o).
#[gpui_kit::test]
fn card_title_keeps_its_line(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("gamma", 2)]);
    let (_view, _grid, cx) = open_grid(cx, &data, d.path());
    cx.run_until_parked();
    let rem = cx.update(|window, _| f32::from(window.rem_size()));
    let title = cx.debug_bounds("gallery-title-0").expect("the card's title is drawn");
    assert!(
        f32::from(title.size.height) >= rem * 1.5 - 0.5,
        "the title's line is {:?}, its line height {}",
        title.size.height,
        rem * 1.5
    );
}

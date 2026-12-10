//! A gallery's picture grid and Starred: the picture sorts, mezzotint-core's order, starring, "Starred only", blur
//! and opening the viewer.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, MouseExitEvent, TestAppContext, VisualTestContext, point, px};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::order::{PictureSort, sort_pictures};
use mezzotint_app::pictures::PicturesView;
use mezzotint_app::prefs::Prefs;
use mezzotint_app::thumbs::Tile;
use mezzotint_core::gallery::Picture;
use mezzotint_core::library::OpenLibrary;
use std::path::Path;

fn pic(file: &str, bytes: u64, size: Option<(u32, u32)>, mtime_ms: i64) -> Picture {
    Picture {
        file: file.into(),
        width: size.map(|s| s.0),
        height: size.map(|s| s.1),
        bytes,
        starred: false,
        hidden: false,
        mtime_ms,
        src: None,
        page: None,
    }
}

#[test]
fn picture_sorts_are_fixed() {
    let list = [
        pic("a", 100, Some((10, 10)), 5),
        pic("b", 300, None, 9),
        pic("c", 100, Some((20, 5)), 9),
        pic("d", 300, Some((1, 1)), 1),
        pic("e", 0, Some((0, 7)), 5),
        pic("f", 300, Some((4, 25)), 9),
    ];
    for (sort, want) in [
        (PictureSort::Gallery, ["a", "b", "c", "d", "e", "f"]),
        (PictureSort::Newest, ["b", "c", "f", "a", "e", "d"]),
        (PictureSort::Bytes, ["b", "d", "f", "a", "c", "e"]),
        (PictureSort::Pixels, ["a", "c", "f", "d", "b", "e"]),
    ] {
        let ours: Vec<String> = sort_pictures(&list, sort, false)
            .into_iter()
            .map(|i| list[i].file.clone())
            .collect();
        assert_eq!(ours, want, "{sort:?}");
    }
}

fn open_lib(data: &Path) -> OpenLibrary {
    let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, None).unwrap();
    lib.sync().unwrap();
    lib
}

/// The app on `data`, showing `screen`, drawn with its pictures listed and their thumbnails loaded.
fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    screen: Screen,
) -> (Entity<MezzotintApp>, Entity<PicturesView>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    view.update(cx, |app, cx| app.go(screen, cx));
    for _ in 0..2 {
        // the first frame makes the grid and lists; the second asks for the visible thumbnails
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
    let grid = view
        .read_with(cx, |app, _| app.pictures.clone())
        .expect("the grid is up");
    (view, grid, cx)
}

/// Clicks the star on tile `at` as a person does: the pointer comes over the tile first, which shows an unstarred star.
fn click_star(cx: &mut VisualTestContext, at: usize) {
    cx.update(|window, cx| {
        window.hover(("picture-tile", at), cx);
        window.render_frame(cx);
        window.click(("picture-star", at), cx);
    });
}

fn shown(grid: &Entity<PicturesView>, cx: &mut VisualTestContext) -> Vec<String> {
    grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.items[i].1.file.clone()).collect())
}

fn files(lib: &OpenLibrary, gallery: &str) -> Vec<String> {
    lib.pictures(gallery).unwrap().into_iter().map(|p| p.file).collect()
}

#[gpui_kit::test]
fn gallery_grid_matches_core(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("big", 120), ("other", 2)]);
    let (view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("big".into()));
    let core = view.read_with(cx, |app, _| files(app.library.as_ref().unwrap(), "big"));
    assert_eq!(core.len(), 120);
    grid.read_with(cx, |g, _| {
        assert_eq!(g.sort, PictureSort::Gallery);
        assert_eq!(g.title, "big");
    });
    assert_eq!(shown(&grid, cx), core);
}

#[gpui_kit::test]
fn starred_view_matches_core(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 4), ("beta", 3)]);
    {
        let lib = open_lib(&data);
        let (a, b) = (files(&lib, "alpha"), files(&lib, "beta"));
        for (g, f) in [("alpha", &a[3]), ("alpha", &a[0]), ("beta", &b[1])] {
            lib.set_starred(g, f, true).unwrap();
        }
    }
    let (view, grid, cx) = open(cx, &data, d.path(), Screen::Starred);
    let core: Vec<(String, String)> = view.read_with(cx, |app, _| {
        let starred = app.library.as_ref().unwrap().starred().unwrap();
        starred.into_iter().map(|(g, p)| (g, p.file)).collect()
    });
    assert_eq!(core.len(), 3);
    let items: Vec<(String, String)> = grid.read_with(cx, |g, _| {
        g.items.iter().map(|(g, p)| (g.clone(), p.file.clone())).collect()
    });
    assert_eq!(items, core);
    assert_eq!(shown(&grid, cx), core.into_iter().map(|c| c.1).collect::<Vec<_>>());
}

#[gpui_kit::test]
fn star_from_grid_writes_starred_json(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 4)]);
    let (view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let file = shown(&grid, cx)[2].clone();
    click_star(cx, 2);
    // flipped at once, before the write lands
    grid.read_with(cx, |g, _| assert!(g.items[2].1.starred));
    cx.run_until_parked();
    let written = std::fs::read_to_string(data.join("images/alpha/starred.json")).unwrap();
    assert_eq!(written, format!("[\"{file}\"]"), "a compact array");
    view.read_with(cx, |app, _| {
        let lib = app.library.as_ref().unwrap();
        assert!(lib.pictures("alpha").unwrap()[2].starred, "the index shows it");
        assert!(app.viewer.is_none(), "the star doesn't open the viewer");
    });
    // and off again
    click_star(cx, 2);
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(data.join("images/alpha/starred.json")).unwrap(),
        "[]"
    );
}

/// A star whose write fails is put back: here `starred.json` is sealed and the library has no key, so it won't open.
#[gpui_kit::test]
fn star_failure_reverts(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let sealed = data.join("images/alpha/starred.json");
    let garbage = [mezzotint_core::sealed::SEALED_MAGIC.as_slice(), b" not a sealed list"].concat();
    std::fs::write(&sealed, &garbage).unwrap();
    click_star(cx, 1);
    cx.run_until_parked();
    grid.read_with(cx, |g, _| {
        assert!(!g.items[1].1.starred, "put back");
        assert!(
            g.star_problem
                .as_deref()
                .unwrap()
                .starts_with("That picture couldn't be starred")
        );
    });
    assert_eq!(std::fs::read(&sealed).unwrap(), garbage, "left as it was");
}

#[gpui_kit::test]
fn starred_only_toggle(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let all = {
        let lib = open_lib(&data);
        let all = files(&lib, "alpha");
        lib.set_starred("alpha", &all[3], true).unwrap();
        lib.set_starred("alpha", &all[1], true).unwrap();
        all
    };
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    assert_eq!(shown(&grid, cx), all);
    open_filter(cx);
    cx.update(|window, cx| window.click("filter-starred", cx));
    assert_eq!(shown(&grid, cx), [all[1].clone(), all[3].clone()], "gallery order kept");
    // unstarring with the filter on takes the picture out
    click_star(cx, 0);
    cx.run_until_parked();
    assert_eq!(shown(&grid, cx), [all[3].clone()]);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("filter-starred", cx);
    });
    assert_eq!(shown(&grid, cx), all);
}

/// Opens the filter bar, where Starred only is.
fn open_filter(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("filter-toggle", cx);
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn blur_shows_placeholder_until_hover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    Prefs {
        blur: true,
        ..Prefs::default()
    }
    .save(&open_lib(&data))
    .unwrap();
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let (thumbs, file) = grid.read_with(cx, |g, _| (g.thumbs.clone(), g.items[0].1.file.clone()));
    let (placeholder, full) = thumbs.update(cx, |t, _| {
        let Tile::Ready(full) = t.get("alpha", &file) else {
            panic!("the thumbnail loaded")
        };
        (t.placeholder("alpha", &file).unwrap().id, full.id)
    });
    let painted = |cx: &mut VisualTestContext| match grid.update(cx, |g, cx| g.painted(0, cx)) {
        Tile::Ready(img) | Tile::Placeholder(img) => Some(img.id),
        _ => None,
    };
    assert_eq!(painted(cx), Some(placeholder), "blurred: the placeholder");
    // a test window starts inactive, and a grid made then knows it: no reveal until the window is in front
    cx.update(|window, cx| window.hover(("picture-tile", 0usize), cx));
    assert_eq!(
        painted(cx),
        Some(placeholder),
        "blurred while the window isn't in front"
    );
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| window.hover(("picture-tile", 1usize), cx));
    cx.update(|window, cx| window.hover(("picture-tile", 0usize), cx));
    assert_eq!(painted(cx), Some(full), "under the pointer: the full thumbnail");
    cx.update(|window, cx| window.hover(("picture-tile", 1usize), cx));
    assert_eq!(painted(cx), Some(placeholder), "blurred again once the pointer leaves");
}

#[gpui_kit::test]
fn click_opens_viewer_on_shown(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 4)]);
    let (view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    grid.update(cx, |g, cx| {
        g.sort = PictureSort::Pixels;
        g.set_starred_only(false, cx);
    });
    let order = shown(&grid, cx);
    assert_ne!(
        order,
        view.read_with(cx, |app, _| files(app.library.as_ref().unwrap(), "alpha"))
    );
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("picture-tile", 1usize), cx);
    });
    let viewer = view
        .read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened");
    let (items, index) = viewer.read_with(cx, |v, _| (v.items.clone(), v.index));
    drop(viewer);
    assert_eq!(index, 1);
    assert_eq!(items.iter().map(|(_, p)| p.file.clone()).collect::<Vec<_>>(), order);
    // leaving the screen lets the grid (and its thumbnails' hold on the library) go
    let thumbs = grid.read_with(cx, |g, _| g.thumbs.downgrade());
    drop(grid);
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    cx.update(TestWindowExt::render_frame);
    view.read_with(cx, |app, _| assert!(app.pictures.is_none() && app.viewer.is_none()));
    assert!(thumbs.upgrade().is_none());
}

#[gpui_kit::test]
fn quick_clicks_end_as_the_tile_shows(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let file = shown(&grid, cx)[1].clone();
    let stars = || std::fs::read_to_string(data.join("images/alpha/starred.json")).unwrap();
    let mut expected = false;
    for clicks in [2, 3, 4, 5] {
        expected ^= clicks % 2 == 1;
        // clicked faster than a write lands
        for _ in 0..clicks {
            click_star(cx, 1);
        }
        cx.run_until_parked();
        let on = grid.read_with(cx, |g, _| g.items[1].1.starred);
        assert_eq!(on, expected, "after {clicks}: the tile flips every click");
        let want = if on { format!("[\"{file}\"]") } else { "[]".into() };
        assert_eq!(stars(), want, "after {clicks}: the file matches the tile");
        let indexed = view.read_with(cx, |app, _| {
            app.library.as_ref().unwrap().pictures("alpha").unwrap()[1].starred
        });
        assert_eq!(indexed, on);
    }
}

#[gpui_kit::test]
fn coming_back_reloads_keeping_sort_and_filter(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 4)]);
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let all = shown(&grid, cx);
    grid.update(cx, |g, cx| {
        g.sort = PictureSort::Pixels;
        g.set_starred_only(true, cx);
    });
    assert_eq!(shown(&grid, cx), Vec::<String>::new());
    // two pictures are starred elsewhere while the window is in the background
    std::fs::write(
        data.join("images/alpha/starred.json"),
        format!("[\"{}\",\"{}\"]", all[0], all[3]),
    )
    .unwrap();
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    grid.read_with(cx, |g, _| {
        assert!(g.starred_only() && g.sort == PictureSort::Pixels, "kept");
    });
    // the fixture's widths make picture 3 larger than picture 0
    assert_eq!(shown(&grid, cx), [all[3].clone(), all[0].clone()]);
}

#[gpui_kit::test]
fn starred_view_reloads_on_coming_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Starred);
    assert_eq!(shown(&grid, cx), Vec::<String>::new());
    let file = files(&open_lib(&data), "alpha")[1].clone();
    std::fs::write(data.join("images/alpha/starred.json"), format!("[\"{file}\"]")).unwrap();
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(shown(&grid, cx), [file]);
}

#[gpui_kit::test]
fn blur_returns_when_the_pointer_or_focus_leaves_the_window(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    Prefs {
        blur: true,
        ..Prefs::default()
    }
    .save(&open_lib(&data))
    .unwrap();
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    // a test window starts inactive; make it the front one, as a real window is
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let revealed = |cx: &mut VisualTestContext| matches!(grid.update(cx, |g, cx| g.painted(0, cx)), Tile::Ready(_));
    assert!(!revealed(cx));
    cx.update(|window, cx| window.hover(("picture-tile", 0usize), cx));
    assert!(revealed(cx));
    // straight out of the window, with no last move over another element
    cx.update(TestWindowExt::render_frame);
    cx.simulate_event(MouseExitEvent {
        position: point(px(-5.), px(-5.)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    assert!(!revealed(cx), "the pointer left the window");
    cx.update(|window, cx| window.hover(("picture-tile", 1usize), cx));
    cx.update(|window, cx| window.hover(("picture-tile", 0usize), cx));
    assert!(revealed(cx));
    cx.deactivate_window();
    assert!(!revealed(cx), "another window came to the front");
}

/// Hover follows the pointer's position: a picture that a relist moves away from the pointer is blurred again.
#[gpui_kit::test]
fn blur_returns_when_a_relist_moves_the_picture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    Prefs {
        blur: true,
        ..Prefs::default()
    }
    .save(&open_lib(&data))
    .unwrap();
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let revealed =
        |at, cx: &mut VisualTestContext| matches!(grid.update(cx, |g, cx| g.painted(at, cx)), Tile::Ready(_));
    cx.update(|window, cx| window.hover(("picture-tile", 2usize), cx));
    assert!(revealed(2, cx));
    // only the hovered picture is starred: "Starred only" moves it to the first place, away from the pointer
    grid.update(cx, |g, cx| {
        let i = g.shown[2];
        g.toggle_star(i, cx);
        g.set_starred_only(true, cx);
    });
    cx.run_until_parked();
    assert_eq!(grid.read_with(cx, |g, _| g.shown.len()), 1);
    assert!(!revealed(0, cx), "the picture that moved isn't under the pointer");
}

/// Leaving a gallery lets its grid go during that frame's render: its thumbnails leave the GPU atlas in that same
/// frame, not on some later one that may not come.
#[gpui_kit::test]
fn leaving_a_grid_drops_its_thumbnails_at_once(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let thumbs = grid.read_with(cx, |g, _| g.thumbs.clone());
    assert!(
        thumbs.read_with(cx, |t, _| t.full_bytes() > 0),
        "thumbnails are in the atlas"
    );
    // in one update, so no other frame comes between the one that lets the grid go and the check
    let left = cx.update(|window, cx| {
        view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
        window.render_frame(cx);
        view.read_with(cx, |app, _| (app.pictures.is_none(), app.retired_count()))
    });
    assert_eq!(left, (true, 0), "the grid was let go and its thumbnails dropped");
}

/// Thumbnail size sets the tile width and density the gap: at a 1280 px window, Large fits fewer tiles in a row and
/// Small more, and neighbouring tiles sit exactly the density's gap apart.
#[gpui_kit::test]
fn tile_grid_follows_thumb_size_and_density(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Density, Look, ThumbSize};
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 30)]);
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    cx.simulate_resize(gpui_kit::size(px(1280.), px(800.)));
    let mut cols = Vec::new();
    for (thumb_size, density, gap) in [
        (ThumbSize::Small, Density::Comfortable, 6.),
        (ThumbSize::Medium, Density::Compact, 2.),
        (ThumbSize::Large, Density::Comfortable, 6.),
    ] {
        cx.update(|window, cx| {
            let look = Look {
                thumb_size,
                density,
                ..Look::default()
            };
            look::apply(look, window.appearance(), cx);
        });
        // the first frame measures the new width, the next lays out the new columns
        for _ in 0..3 {
            cx.update(TestWindowExt::render_frame);
            cx.run_until_parked();
        }
        cols.push(grid.read_with(cx, |g, _| g.cols));
        let (a, b) = cx.update(|window, _| {
            (
                window.find(("picture-tile", 0usize)).bounds(),
                window.find(("picture-tile", 1usize)).bounds(),
            )
        });
        assert!(
            (b.left() - a.right() - px(gap)).abs() < px(0.5),
            "{density:?}: {a:?} {b:?}"
        );
        assert!((a.size.width - a.size.height).abs() < px(0.5), "square: {a:?}");
    }
    assert!(cols[0] > cols[1] && cols[1] > cols[2], "Small, Medium, Large: {cols:?}");
}

/// The strongest alpha painted on the star's chip at `at` (0 when nothing shows there).
fn star_alpha(cx: &mut VisualTestContext, at: usize) -> f32 {
    cx.update(|window, _| {
        let b = window.find(("picture-star", at)).bounds();
        let sf = window.scale_factor();
        let near = |a: f32, b: f32| (a - b).abs() < 1.;
        window
            .painted_quads()
            .iter()
            .filter(|q| {
                near(q.bounds.origin.x.0, f32::from(b.origin.x) * sf)
                    && near(q.bounds.origin.y.0, f32::from(b.origin.y) * sf)
                    && near(q.bounds.size.width.0, f32::from(b.size.width) * sf)
            })
            .filter_map(|q| q.background.as_solid())
            .map(|c| c.a)
            .fold(0., f32::max)
    })
}

/// Every tile has its star, but an unstarred one paints nothing until the pointer is over its tile; a starred one
/// always shows.
#[gpui_kit::test]
fn star_hidden_until_hover_unless_starred(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    {
        let lib = open_lib(&data);
        lib.set_starred("alpha", &files(&lib, "alpha")[2], true).unwrap();
    }
    let (_view, _grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    cx.update(TestWindowExt::render_frame);
    for at in 0..3usize {
        assert!(
            cx.update(|window, _| window.try_find(("picture-star", at)).is_some()),
            "{at}"
        );
    }
    assert!(
        star_alpha(cx, 0) == 0. && star_alpha(cx, 1) == 0.,
        "unstarred, not hovered: hidden"
    );
    assert!(star_alpha(cx, 2) > 0.4, "starred: shown");
    cx.update(|window, cx| {
        window.hover(("picture-tile", 1usize), cx);
        window.render_frame(cx);
    });
    assert!(star_alpha(cx, 1) > 0.4, "the hovered tile's star shows");
    assert!(star_alpha(cx, 0) == 0., "the others stay hidden");
}

/// The empty Starred screen says how to star something.
#[gpui_kit::test]
fn empty_starred(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let (_view, _grid, cx) = open(cx, &data, d.path(), Screen::Starred);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("empty-starred").is_some());
        assert!(window.try_find("empty-starred-only").is_none());
        // nothing to play or sort, so neither is offered
        assert!(window.try_find("slideshow").is_none());
        assert!(window.try_find("picture-sort").is_none());
    });
}

/// An empty gallery and an empty mix each say what to do, and offer no Slideshow or sort.
#[gpui_kit::test]
fn empty_gallery_and_mix(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 0), ("beta", 2)]);
    let (view, _grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("empty-gallery").is_some());
        assert!(window.try_find("slideshow").is_none());
        assert!(window.try_find("picture-sort").is_none());
        assert!(window.try_find("filter-toggle").is_none());
    });
    let mix = mezzotint_app::pictures::PlaySource::Galleries(vec!["alpha".into()]);
    view.update(cx, |app, cx| app.go(Screen::Play(mix), cx));
    for _ in 0..2 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("empty-play").is_some());
        assert!(window.try_find("slideshow").is_none());
    });
    // a gallery with pictures offers both
    view.update(cx, |app, cx| app.go(Screen::Gallery("beta".into()), cx));
    for _ in 0..2 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("slideshow").is_some());
        assert!(window.try_find("picture-sort").is_some());
    });
}

/// "Starred only" in a gallery with nothing starred says so, and "Show all" turns the filter off.
#[gpui_kit::test]
fn empty_starred_only_show_all(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    open_filter(cx);
    cx.update(|window, cx| window.click("filter-starred", cx));
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("filter-starred").checked(), Some(true), "pressed while on");
        assert!(window.try_find("empty-starred-only").is_some());
        window.click("show-all", cx);
    });
    assert!(!grid.read_with(cx, |g, _| g.starred_only()));
    assert_eq!(shown(&grid, cx).len(), 3);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("empty-starred-only").is_none());
        assert_eq!(window.find("filter-starred").checked(), Some(false));
    });
}

/// A gallery with a very long name keeps its toolbar in the window: the title ends in an ellipsis, and Slideshow and
/// the sort stay whole and on screen in the smallest window the app is shown in.
#[gpui_kit::test]
fn long_title_keeps_toolbar_actions_on_screen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // the longest name a gallery folder may have
    let name = &"a-gallery-with-a-very-long-name-".repeat(3)[..80];
    let data = common::library(d.path(), None, &[(name, 3)]);
    let (_view, _grid, cx) = open(cx, &data, d.path(), Screen::Gallery(name.into()));
    cx.simulate_resize(gpui_kit::size(px(1024.), px(700.)));
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let width = window.viewport_size().width;
        for id in ["slideshow", "picture-sort", "filter-toggle"] {
            let b = window.find(id).bounds();
            assert!(
                b.left() >= px(0.) && b.right() <= width,
                "{id} off screen: {b:?} in {width:?}"
            );
            // the filter toggle is an icon only
            let least = if id == "filter-toggle" { 20. } else { 40. };
            assert!(b.size.width > px(least), "{id} squeezed: {b:?}");
        }
    });
}

/// A gallery's toolbar (Slideshow, the sort, View and More, the header's Edit tags and Note under it) and its bulk
/// bar (Tag and Move to new gallery beside the rest) fit the smallest window at the default and the largest text.
#[gpui_kit::test]
fn gallery_bars_fit_the_smallest_window(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let name = &"a-gallery-with-a-very-long-name-".repeat(3)[..80];
    let data = common::library(d.path(), None, &[(name, 3)]);
    let (_view, grid, cx) = open(cx, &data, d.path(), Screen::Gallery(name.into()));
    cx.simulate_resize(gpui_kit::size(px(1024.), px(700.)));
    let check = |cx: &mut VisualTestContext, ids: &[&'static str], size: TextSize| {
        cx.update(|window, cx| {
            look::apply(
                Look {
                    text_size: size,
                    ..Look::default()
                },
                window.appearance(),
                cx,
            );
        });
        for _ in 0..3 {
            cx.update(TestWindowExt::render_frame);
            cx.run_until_parked();
        }
        cx.update(|window, cx| {
            window.render_frame(cx);
            let width = window.viewport_size().width;
            let rem = window.rem_size();
            for id in ids {
                let b = window.find(*id).bounds();
                assert!(
                    b.left() >= px(0.) && b.right() <= width,
                    "{size:?}: {id} off screen: {b:?} in {width:?}"
                );
                assert!(b.size.width > rem * 1.2, "{size:?}: {id} squeezed: {b:?}");
            }
        });
    };
    let toolbar = [
        "pictures-more",
        "picture-view",
        "slideshow",
        "picture-sort",
        "gallery-edit-tags",
        "gallery-note",
    ];
    let bulk = [
        "picking-title",
        "bulk-star",
        "bulk-tag",
        "bulk-set-aside",
        "bulk-more",
        "select-done",
    ];
    for size in [TextSize::Default, TextSize::Larger] {
        check(cx, &toolbar, size);
    }
    grid.update_in(cx, |g, window, cx| {
        g.selecting = true;
        g.pick_all(window, cx);
    });
    for size in [TextSize::Default, TextSize::Larger] {
        check(cx, &bulk, size);
    }
}

//! Grid layouts and each gallery's own view (ADR 0021): the row packing and its geometry (pure), then the window.
#![allow(clippy::unwrap_used, clippy::cast_precision_loss)]

use crate::common;

use gpui_kit::{point, size};
use mezzotint_app::grid_layout::{Flow, Layout, MAX_STRETCH, Row, row_height, rows, square};
use mezzotint_app::selection::{self, GridGeom};
use proptest::prelude::*;

const W: f32 = 1000.;
const H: f32 = 200.;
const GAP: f32 = 4.;

/// A row's widths and gaps: a gap before each tile and one after the last.
fn filled(r: &Row) -> f32 {
    r.widths.iter().sum::<f32>() + GAP * (r.widths.len() + 1) as f32
}

#[test]
fn rows_table() {
    // squares: today's columns, every tile the same side, the last row short
    let (cols, side) = square(W, H, GAP);
    assert_eq!(cols, 4);
    let sq = rows(&[1.; 10], W, H, GAP, Layout::Square);
    assert_eq!(sq.len(), 3);
    assert_eq!((sq[0].start, sq[1].start, sq[2].start), (0, 4, 8));
    assert!(sq.iter().flat_map(|r| &r.widths).all(|w| (*w - side).abs() < 1e-3));
    assert_eq!(sq[2].widths.len(), 2);
    assert!((filled(&sq[0]) - W).abs() < 0.5);
    assert!((row_height(W, H, GAP, Layout::Square) - side).abs() < 1e-3);
    // shape: the same cells, whatever the pictures' shapes
    assert_eq!(
        rows(&[0.5, 2., 1., 3., 1.], W, H, GAP, Layout::Shape),
        rows(&[1.; 5], W, H, GAP, Layout::Square)
    );
    assert!((row_height(W, H, GAP, Layout::Justified) - H).abs() < 1e-3);

    // justified: 1.5 + 1.5 + 1 = 800 px natural, a fourth (1.5) doesn't fit: widened to fill, one factor
    let j = rows(&[1.5, 1.5, 1., 1.5, 1., 1., 1.], W, H, GAP, Layout::Justified);
    assert_eq!(j[0].start, 0);
    assert_eq!(j[0].widths.len(), 3);
    assert!((filled(&j[0]) - W).abs() < 0.5, "a full row fills the width");
    let f = j[0].widths[0] / 300.;
    assert!(f > 1. && f <= MAX_STRETCH);
    assert!((j[0].widths[2] / 200. - f).abs() < 1e-4, "one factor: shapes kept");
    // the last row isn't widened
    let last = j.last().unwrap();
    assert!(
        last.widths
            .iter()
            .all(|w| (*w - 200.).abs() < 1e-3 || (*w - 300.).abs() < 1e-3)
    );
    assert!(filled(last) < W);

    // a row that would need more than MAX_STRETCH is left ragged: two squares then a panorama that doesn't fit
    let ragged = rows(&[1., 1., 5., 1.], W, H, GAP, Layout::Justified);
    assert_eq!(ragged[0].widths.len(), 2);
    assert!((ragged[0].widths[0] - 200. * MAX_STRETCH).abs() < 1e-3, "capped");
    assert!(filled(&ragged[0]) < W - 0.5);
    // a panorama wider than the grid: a row of its own, narrowed to fit
    let pano = rows(&[1., 9., 1.], W, H, GAP, Layout::Justified);
    assert_eq!(pano.iter().map(|r| r.widths.len()).collect::<Vec<_>>(), [1, 1, 1]);
    assert!((filled(&pano[1]) - W).abs() < 0.5);
    // unknown aspects are squares; a sliver is cropped to MIN_ASPECT
    let unknown = rows(&[f32::NAN, 0., -1., f32::INFINITY, 0.01], W, H, GAP, Layout::Justified);
    assert_eq!(unknown.len(), 1);
    let w = &unknown[0].widths;
    assert!(
        w[..4].iter().all(|w| (w - 200.).abs() < 1e-3) && (w[4] - 50.).abs() < 1e-3,
        "{w:?}"
    );
    // nothing: no rows
    assert_eq!(rows(&[], W, H, GAP, Layout::Justified), Vec::<Row>::new());
    assert_eq!(rows(&[], W, H, GAP, Layout::Square), Vec::<Row>::new());
}

proptest! {
    /// Every picture is in exactly one row, in order, in every layout; no width is negative or not a number.
    #[test]
    fn rows_cover_all(
        aspects in proptest::collection::vec(prop_oneof![0.05f32..10., Just(f32::NAN), Just(0.)], 0..200),
        width in 50f32..3000.,
        height in 40f32..400.,
        gap in 0f32..10.,
        layout in prop_oneof![Just(Layout::Square), Just(Layout::Shape), Just(Layout::Justified)],
    ) {
        let r = rows(&aspects, width, height, gap, layout);
        let mut next = 0;
        for row in &r {
            prop_assert_eq!(row.start, next);
            prop_assert!(!row.widths.is_empty());
            prop_assert!(row.widths.iter().all(|w| w.is_finite() && *w > 0.));
            next = row.end();
        }
        prop_assert_eq!(next, aspects.len());
    }

    /// For squares, the rows' geometry answers as the uniform grid's (the drag box, the pointer, a drop).
    #[test]
    fn flow_matches_grid(
        count in 0usize..60,
        width in 300f32..1500.,
        x in -20f32..1600.,
        y in -20f32..2000.,
        x2 in -20f32..1600.,
        y2 in -20f32..2000.,
    ) {
        let (tile, gap) = (180., 6.);
        let (cols, side) = square(width, tile, gap);
        let r = rows(&vec![1.; count], width, tile, gap, Layout::Square);
        let flow = Flow { rows: &r, height: side, gap };
        let g = GridGeom { columns: cols, pitch: size(side + gap, side + gap), gap, scroll_y: 0., count };
        let (a, b) = (point(x, y), point(x2, y2));
        prop_assert_eq!(flow.tile_at(a), selection::tile_at(&g, a));
        prop_assert_eq!(flow.box_hits(a, b), selection::box_hits(&g, a, b));
        prop_assert_eq!(flow.insert_slot(a), selection::insert_slot(&g, a));
        let slot = flow.insert_slot(a);
        if count > 0 {
            let (p, h) = flow.slot_line(slot);
            let (q, k) = selection::slot_line(&g, slot);
            prop_assert!((p.x - q.x).abs() < 0.01 && (p.y - q.y).abs() < 0.01 && (h - k).abs() < 0.01);
        }
    }
}

/// Justified rows: the pointer, a box and a drop follow each tile's own width.
#[test]
fn flow_justified() {
    // row 0: 100 + 300 wide, row 1: 200; height 100, gap 10 (pitch 110)
    let r = vec![
        Row {
            start: 0,
            widths: vec![100., 300.],
        },
        Row {
            start: 2,
            widths: vec![200.],
        },
    ];
    let f = Flow {
        rows: &r,
        height: 100.,
        gap: 10.,
    };
    assert_eq!(f.count(), 3);
    assert_eq!(f.tile_at(point(50., 50.)), Some(0));
    assert_eq!(f.tile_at(point(115., 50.)), None, "the gap between");
    assert_eq!(f.tile_at(point(400., 50.)), Some(1), "the wide one");
    assert_eq!(f.tile_at(point(420., 50.)), None, "past the row's end");
    assert_eq!(f.tile_at(point(50., 150.)), Some(2));
    assert_eq!(f.tile_at(point(50., 300.)), None, "below the last row");
    assert_eq!(f.box_hits(point(300., 50.), point(150., 150.)), [1, 2]);
    assert_eq!(f.box_hits(point(0., 0.), point(5., 500.)), Vec::<usize>::new());
    assert_eq!(f.insert_slot(point(30., 50.)), 0);
    assert_eq!(f.insert_slot(point(100., 50.)), 1);
    assert_eq!(f.insert_slot(point(290., 50.)), 2, "right of the wide one's middle");
    assert_eq!(f.insert_slot(point(5., 900.)), 3, "below: the end");
    assert_eq!(f.slot_line(1).0, point(115., 10.));
    assert_eq!(
        f.slot_line(2).0,
        point(425., 10.),
        "a row's start at the row before's end"
    );
    assert_eq!(f.slot_line(3).0, point(215., 120.));
    assert_eq!((f.row_of(0), f.row_of(1), f.row_of(2), f.row_of(3)), (0, 0, 1, 1));
}

#[test]
fn layout_words() {
    for l in Layout::ALL {
        assert_eq!(Layout::from_name(l.name()), Some(l));
        assert_eq!(serde_json::to_value(l).unwrap(), l.name());
    }
    assert_eq!(Layout::from_name("mosaic"), None);
}

// ---- the window ----

use common::{env, library_painted, start};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::look::ThumbSize;
use mezzotint_app::order::PictureSort;
use mezzotint_app::pictures::PicturesView;
use serde_json::{Value, json};
use std::path::Path;

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// `alpha` with pictures of four shapes (wide, tall, square, very wide) and `beta` with three.
fn shaped(dir: &Path) -> std::path::PathBuf {
    library_painted(dir, None, &[("alpha", 8), ("beta", 3)], &|i, rgb| {
        let (w, h) = [(30, 10), (10, 20), (12, 12), (40, 10)][i % 4];
        image::RgbImage::from_pixel(w, h, image::Rgb(rgb))
    })
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    cx.simulate_resize(size(px(1280.), px(800.)));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// Opens a screen and waits for its grid to list (off the UI thread) and lay out.
fn go(view: &Entity<MezzotintApp>, screen: Screen, cx: &mut VisualTestContext) -> Entity<PicturesView> {
    view.update(cx, |app, cx| app.go(screen, cx));
    for _ in 0..100 {
        frames(cx);
        if let Some(grid) = view.read_with(cx, |a, _| a.pictures.clone())
            && grid.read_with(cx, |g, _| !g.loading && !g.shown.is_empty() && g.flow_ready())
        {
            frames(cx);
            return grid;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("the grid never listed");
}

/// A row of the View menu.
fn view_menu(cx: &mut VisualTestContext, label: &str) {
    cx.update(|window, cx| window.click("picture-view", cx));
    frames(cx);
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        gpui_kit::test::TestQueryExt::find_all_by_role(&*window, gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some(label))
            .unwrap_or_else(|| panic!("{label} in the View menu"))
            .bounds()
            .center()
    });
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    frames(cx);
}

/// Each drawn tile's width, in order (the ones on screen).
fn tile_widths(grid: &Entity<PicturesView>, cx: &mut VisualTestContext) -> Vec<f32> {
    let n = grid.read_with(cx, |g, _| g.shown.len());
    cx.update(|window, cx| {
        window.render_frame(cx);
        (0..n)
            .map_while(|i| window.try_find(("picture-tile", i)))
            .map(|e| f32::from(e.bounds().size.width))
            .collect()
    })
}

fn views(data: &Path) -> Value {
    std::fs::read(data.join("mezzotint/views.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}

fn wait_for(data: &Path, cx: &mut VisualTestContext, what: &str, done: impl Fn(&Path) -> bool) {
    for _ in 0..100 {
        cx.run_until_parked();
        if done(data) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("never saved: {what}");
}

fn reopen(view: &Entity<MezzotintApp>, data: &Path, other: &Path, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| app.open(other.to_path_buf(), cx));
    frames(cx);
    std::thread::sleep(std::time::Duration::from_millis(150));
    cx.run_until_parked();
    view.update(cx, |app, cx| app.open(data.to_path_buf(), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "reopened");
}

/// Justified in one gallery: its tiles take the rows' widths (wide pictures wider); a restart keeps it there; another
/// gallery keeps the default squares.
#[gpui_kit::test]
fn layout_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shaped(d.path());
    let d2 = tempfile::tempdir().unwrap();
    let other = common::library(d2.path(), None, &[("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    let squares = tile_widths(&grid, cx);
    assert!(
        squares.iter().all(|w| (w - squares[0]).abs() < 0.5),
        "squares: {squares:?}"
    );
    view_menu(cx, "Justified rows");
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    let rows = grid.read_with(cx, |g, _| g.flow.clone());
    let want: Vec<f32> = rows.iter().flat_map(|r| r.widths.iter().copied()).collect();
    let drawn = tile_widths(&grid, cx);
    assert!(drawn.len() >= 4, "{drawn:?}");
    for (d, w) in drawn.iter().zip(&want) {
        assert!((d - w).abs() < 1., "drawn {drawn:?}, rows {want:?}");
    }
    assert!(
        drawn[0] > drawn[1] * 2.,
        "a wide picture is wider than a tall one: {drawn:?}"
    );
    wait_for(&data, cx, "alpha justified", |d| {
        views(d)["galleries"]["alpha"]["layout"] == json!("justified")
    });
    // another gallery: the default
    let beta = go(&view, Screen::Gallery("beta".into()), cx);
    let w = tile_widths(&beta, cx);
    assert!(w.iter().all(|x| (x - w[0]).abs() < 0.5), "beta stays square: {w:?}");
    // a restart: alpha keeps its own
    reopen(&view, &data, &other, cx);
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    let drawn = tile_widths(&grid, cx);
    assert!(drawn[0] > drawn[1] * 2., "still justified: {drawn:?}");
    let beta = go(&view, Screen::Gallery("beta".into()), cx);
    let w = tile_widths(&beta, cx);
    assert!(w.iter().all(|x| (x - w[0]).abs() < 0.5));
}

/// A gallery's sort, size and layout are its own; Use the defaults takes them all back and forgets them.
#[gpui_kit::test]
fn use_defaults_clears(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shaped(d.path());
    let (view, cx) = open(cx, &data, d.path());
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    let before = tile_widths(&grid, cx)[0];
    cx.update(|window, cx| grid.update(cx, |g, cx| g.choose_sort(PictureSort::Newest, window, cx)));
    view_menu(cx, "Large");
    view_menu(cx, "Own shape");
    wait_for(&data, cx, "alpha's view", |d| {
        views(d)["galleries"]["alpha"] == json!({"sort": "newest", "size": "large", "layout": "shape"})
    });
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    assert_eq!(
        grid.read_with(cx, |g, _| g.sort),
        PictureSort::Newest,
        "its sort comes back"
    );
    assert!(tile_widths(&grid, cx)[0] > before + 20., "larger tiles");
    view_menu(cx, "Use the defaults");
    wait_for(&data, cx, "alpha forgotten", |d| {
        views(d)["galleries"].get("alpha").is_none()
    });
    assert_eq!(grid.read_with(cx, |g, _| g.sort), PictureSort::Gallery);
    assert!(
        (tile_widths(&grid, cx)[0] - before).abs() < 0.5,
        "the default size again"
    );
    // the defaults themselves didn't change
    let look = view.read_with(cx, |a, _| a.prefs.appearance.clone());
    assert_eq!((look.thumb_size, look.layout), (ThumbSize::Medium, Layout::Square));
}

/// Outside a gallery (Starred) Size and Layout change the defaults, Settings' own, for every gallery without its own.
#[gpui_kit::test]
fn starred_changes_default(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shaped(d.path());
    let (view, cx) = open(cx, &data, d.path());
    // a starred picture, so Starred has a grid
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    grid.update(cx, |g, cx| g.toggle_star(0, cx));
    frames(cx);
    go(&view, Screen::Starred, cx);
    view_menu(cx, "Justified rows");
    view_menu(cx, "Small");
    let look = view.read_with(cx, |a, _| a.prefs.appearance.clone());
    assert_eq!((look.thumb_size, look.layout), (ThumbSize::Small, Layout::Justified));
    wait_for(&data, cx, "the defaults", |d| {
        let p: Value = serde_json::from_slice(&std::fs::read(d.join("mezzotint/prefs.json")).unwrap_or_default())
            .unwrap_or(Value::Null);
        p["appearance"]["layout"] == json!("justified") && p["appearance"]["thumbSize"] == json!("small")
    });
    assert_eq!(views(&data), Value::Null, "no gallery's own view written");
    // a gallery with none of its own follows
    let grid = go(&view, Screen::Gallery("beta".into()), cx);
    let rows = grid.read_with(cx, |g, _| g.flow.clone());
    assert!(
        rows[0].widths.iter().any(|w| (w - rows[0].widths[0]).abs() > 1.),
        "justified: {rows:?}"
    );
}

/// A star click relists the grid; Justified rows stay justified in the very next frame (no flash to squares).
#[gpui_kit::test]
fn justified_survives_relist(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shaped(d.path());
    let (view, cx) = open(cx, &data, d.path());
    go(&view, Screen::Gallery("alpha".into()), cx);
    view_menu(cx, "Justified rows");
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    let before = tile_widths(&grid, cx);
    assert!(before[0] > before[1] * 2., "justified: {before:?}");
    let file = grid.read_with(cx, |g, _| g.items[g.shown[0]].1.file.clone());
    grid.update(cx, |g, cx| g.set_star("alpha", &file, true, cx));
    // exactly one frame: the packing hasn't had a tick
    cx.update(TestWindowExt::render_frame);
    let during = tile_widths(&grid, cx);
    assert_eq!(during.len(), before.len());
    assert!(during[0] > during[1] * 2., "still justified one frame on: {during:?}");
}

/// Two View changes in a row, then a lock: what waits to be written is dropped, so nothing lands after the lock.
#[gpui_kit::test]
fn view_write_dropped_on_lock(cx: &mut TestAppContext) {
    const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 3)]);
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    cx.simulate_resize(size(px(1280.), px(800.)));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    // a keyed library's gallery folder has a random name
    let name = std::fs::read_dir(data.join("images"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .find(|n| !n.starts_with('.'))
        .unwrap();
    let grid = go(&view, Screen::Gallery(name), cx);
    cx.update(|_, cx| {
        grid.update(cx, |g, cx| {
            g.set_layout(Layout::Justified, cx);
            g.set_size(ThumbSize::Large, cx);
        });
        view.update(cx, MezzotintApp::lock);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()), "locked");
    std::thread::sleep(std::time::Duration::from_millis(100));
    frames(cx);
    assert!(
        !data.join("mezzotint/views.json").exists(),
        "nothing written after the lock"
    );
}

/// A justified gallery reopened at a late picture scrolls to it once its rows are packed, not to the row the square
/// stand-in had it on (M21's place, on `Flow`'s geometry).
#[gpui_kit::test]
fn justified_opens_at_its_place(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // very wide pictures: a justified row holds far fewer than a row of squares, so the two put picture 280 on
    // rows far apart
    let data = library_painted(d.path(), None, &[("alpha", 300)], &|_, rgb| {
        image::RgbImage::from_pixel(40, 10, image::Rgb(rgb))
    });
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(
        data.join("mezzotint/prefs.json"),
        json!({"appearance": {"layout": "justified"}}).to_string(),
    )
    .unwrap();
    let (view, cx) = open(cx, &data, d.path());
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    grid.update(cx, |_, cx| {
        cx.emit(mezzotint_app::pictures::OpenViewer {
            index: 280,
            play: false,
        });
    });
    frames(cx);
    cx.simulate_keystrokes("escape");
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    let file = grid.read_with(cx, |g, _| g.cursor.clone()).expect("a cursor").1;
    let tile = grid
        .read_with(cx, |g, _| g.shown.iter().position(|&i| g.items[i].1.file == file))
        .unwrap();
    assert!(tile > 250, "the place is far down: {tile}");
    let (bounds, window) = cx.update(|window, cx| {
        window.render_frame(cx);
        (
            window.try_find(("picture-tile", tile)).map(|e| e.bounds()),
            window.viewport_size(),
        )
    });
    let bounds = bounds.expect("the place's tile is drawn, so the grid scrolled to its justified row");
    assert!(bounds.origin.y >= px(0.0) && bounds.bottom_right().y <= window.height);
}

#[test]
fn tile_rect_is_the_cell_tile_at_finds() {
    let rs = rows(&[1.; 10], W, H, GAP, Layout::Square);
    let flow = Flow {
        rows: &rs,
        height: H,
        gap: GAP,
    };
    for i in 0..10 {
        let (x, y, w, h) = flow.tile_rect(i).unwrap();
        assert_eq!(
            flow.tile_at(point(x + w / 2., y + h / 2.)),
            Some(i),
            "the middle of {i}'s cell is {i}"
        );
    }
    assert_eq!(flow.tile_rect(10), None, "past the end");
}

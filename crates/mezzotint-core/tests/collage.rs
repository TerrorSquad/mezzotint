//! Collages (ADR 0039): the recipe, the seeded layouts, the renderer, the edit that lands them and their recipe file.
#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)] // small pixel sizes; short names in the tests' steps

use mezzotint_core::collage::{self, Canvas, CollageError, Corners, LAYOUT_VERSION, Recipe};

#[test]
fn recipe_round_trips_unknown_keys() {
    let json = r#"{"layout":1,"kind":{"ring":{"centre":true}},"canvas":"square","count":4,"pieces":9,
        "seed":7,"onlyStarred":true,"order":"gallery","fromTheFuture":{"a":[1,2]}}"#;
    let r = collage::read(json.as_bytes()).unwrap();
    assert_eq!((r.count, r.pieces, r.seed, r.only_starred), (4, 9, 7, true));
    assert_eq!(r.canvas.size(), (2400, 2400));
    let back: serde_json::Value = serde_json::to_value(&r).unwrap();
    assert_eq!(
        back["fromTheFuture"],
        serde_json::json!({"a": [1, 2]}),
        "kept as it was"
    );
    assert_eq!(back["layout"], 1);
    assert_eq!(collage::read(&serde_json::to_vec(&r).unwrap()).unwrap(), r);
}

#[test]
fn clean_clamps() {
    let c = |r: Recipe| collage::clean(r);
    assert_eq!(
        c(Recipe {
            count: 0,
            ..Recipe::default()
        })
        .count,
        1
    );
    assert_eq!(
        c(Recipe {
            count: 99,
            ..Recipe::default()
        })
        .count,
        50
    );
    assert_eq!(
        c(Recipe {
            pieces: 0,
            ..Recipe::default()
        })
        .pieces,
        1
    );
    assert_eq!(
        c(Recipe {
            pieces: 200,
            ..Recipe::default()
        })
        .pieces,
        60
    );
    let custom = Recipe {
        canvas: Canvas::Custom { w: 100, h: 9000 },
        ..Recipe::default()
    };
    assert_eq!(c(custom).canvas.size(), (640, 8000));
    let mut wild = Recipe::default();
    wild.look.gap = 1000;
    wild.look.border = 1000;
    wild.look.rotation = 400;
    wild.look.variety = 400;
    wild.look.corners = Corners::Rounded(90);
    wild.look.border_colour = 0xff12_3456;
    let w = c(wild).look;
    assert_eq!(
        (w.gap, w.border, w.rotation, w.variety, w.corners, w.border_colour),
        (100, 50, 45, 100, Corners::Rounded(50), 0x12_3456)
    );
    // reading cleans too: a hand-edited file can't ask for more
    assert_eq!(collage::read(br#"{"layout":1,"count":5000}"#).unwrap().count, 50);
}

#[test]
fn newer_layout_refused() {
    let json = format!(r#"{{"layout":{},"kind":"spiral"}}"#, LAYOUT_VERSION + 1);
    assert!(matches!(collage::read(json.as_bytes()), Err(CollageError::Newer)));
    assert!(matches!(collage::read(b"not json"), Err(CollageError::Damaged)));
    assert_eq!(
        CollageError::Newer.to_string(),
        "this collage recipe was made by a newer Mezzotint"
    );
}

// ---- the layout ----

use mezzotint_core::collage::{Layout, Order, Place, layout, pick};

const ASPECTS: [f32; 7] = [1.5, 0.66, 1.0, 1.78, 0.75, 1.33, 0.5];

fn recipe(kind: Layout) -> Recipe {
    Recipe {
        kind,
        seed: 42,
        pieces: 7,
        ..Recipe::default()
    }
}

fn text(places: &[Place]) -> String {
    places
        .iter()
        .map(|p| format!("{} {:.1} {:.1} {:.1} {:.1} {:.1}", p.piece, p.x, p.y, p.w, p.h, p.angle))
        .collect::<Vec<_>>()
        .join("\n")
}

const LAYOUTS: [(&str, Layout); 6] = [
    ("grid", Layout::Grid),
    ("mosaic", Layout::Mosaic),
    ("scatter", Layout::Scatter),
    ("ring", Layout::Ring { centre: false }),
    ("ring_centre", Layout::Ring { centre: true }),
    ("repeat", Layout::Repeat),
];

#[test]
fn layout_snapshots() {
    for (name, kind) in LAYOUTS {
        let r = recipe(kind);
        let aspects: &[f32] = if kind == Layout::Repeat {
            &ASPECTS[..1]
        } else {
            &ASPECTS
        };
        insta::assert_snapshot!(format!("layout_{name}"), text(&layout(&r, aspects, 0)));
    }
}

#[test]
fn same_seed_same_layout() {
    for (_, kind) in LAYOUTS {
        let r = recipe(kind);
        assert_eq!(layout(&r, &ASPECTS, 3), layout(&r, &ASPECTS, 3));
    }
    let r = recipe(Layout::Scatter);
    assert_ne!(
        layout(&r, &ASPECTS, 0),
        layout(&r, &ASPECTS, 1),
        "each collage of a count differs"
    );
    let other = Recipe { seed: 43, ..r.clone() };
    assert_ne!(layout(&r, &ASPECTS, 0), layout(&other, &ASPECTS, 0));
    assert!(layout(&r, &[], 0).is_empty(), "no pieces, no places");
}

#[test]
fn places_inside_canvas() {
    for canvas in [
        Canvas::Phone,
        Canvas::Desktop,
        Canvas::Square,
        Canvas::Custom { w: 640, h: 8000 },
    ] {
        for (name, kind) in LAYOUTS.into_iter().filter(|(_, k)| *k != Layout::Scatter) {
            for n in [1, 2, 7, 60] {
                let r = Recipe {
                    canvas,
                    pieces: n,
                    ..recipe(kind)
                };
                let aspects: Vec<f32> = (0..n as usize).map(|i| ASPECTS[i % 7]).collect();
                let (w, h) = canvas.size();
                let places = layout(&r, &aspects, 0);
                assert_ne!(places.len(), 0);
                for p in &places {
                    let inside = p.x >= -0.5
                        && p.y >= -0.5
                        && p.x + p.w <= w as f32 + 0.5
                        && p.y + p.h <= h as f32 + 0.5
                        && p.w > 0.0
                        && p.h > 0.0;
                    assert!(inside, "{name} {canvas:?} {n}: {p:?}");
                }
            }
        }
    }
}

#[test]
fn fewer_pictures_than_pieces_repeats() {
    for order in [Order::Random, Order::Gallery] {
        let r = Recipe {
            pieces: 5,
            order,
            ..Recipe::default()
        };
        let picked = pick(&r, 2, 0);
        assert_eq!(picked.len(), 5);
        assert!(picked.iter().all(|&i| i < 2));
        assert!(picked.contains(&0) && picked.contains(&1));
        assert_eq!(pick(&r, 1, 4), vec![0; 5], "one picture: it, five times");
        assert!(pick(&r, 0, 0).is_empty(), "no pictures, nothing picked");
    }
    let repeat = Recipe {
        kind: Layout::Repeat,
        pieces: 30,
        ..Recipe::default()
    };
    assert_eq!(pick(&repeat, 10, 0).len(), 1, "a repeat tiles one picture");
}

#[test]
fn gallery_order_continues_across_collages() {
    let r = Recipe {
        pieces: 3,
        order: Order::Gallery,
        ..Recipe::default()
    };
    assert_eq!(pick(&r, 10, 0), vec![0, 1, 2]);
    assert_eq!(pick(&r, 10, 1), vec![3, 4, 5]);
    assert_eq!(pick(&r, 10, 3), vec![9, 0, 1], "round again at the end");
    // random: a shuffled order walked the same way, so a count uses every picture before any twice
    let random = Recipe {
        order: Order::Random,
        ..r
    };
    let mut all: Vec<usize> = (0..4).flat_map(|i| pick(&random, 12, i)).collect();
    all.sort_unstable();
    assert_eq!(all, (0..12).collect::<Vec<_>>());
    assert_eq!(pick(&random, 12, 0), pick(&random, 12, 0));
}

// ---- the renderer ----

use image::{Rgba, RgbaImage};
use mezzotint_core::edits::{Edit, PictureBytes};
use mezzotint_core::library::OpenLibrary;

fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = RgbaImage::from_fn(w, h, |x, y| {
        // a little texture, so no two pictures are the same bytes
        Rgba([
            rgb[0],
            rgb[1].wrapping_add((x % 7) as u8),
            rgb[2].wrapping_add((y % 5) as u8),
            255,
        ])
    });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// A plain library with one gallery of these pictures; its folder and its files in the gallery's order.
fn gallery(pictures: &[(u32, u32, [u8; 3])]) -> (tempfile::TempDir, OpenLibrary, String, Vec<String>) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    lib.sync().unwrap();
    let a = lib
        .apply(
            &Edit::Imported {
                title: "Shore".into(),
                tags: Vec::new(),
                pictures: pictures
                    .iter()
                    .map(|&(w, h, c)| PictureBytes::new(png(w, h, c)))
                    .collect(),
            },
            0,
        )
        .unwrap();
    let Edit::TrashGalleries(made) = a.undo else { panic!() };
    let g = made[0].clone();
    let files = lib.pictures(&g).unwrap().into_iter().map(|p| p.file).collect();
    (d, lib, g, files)
}

const ALL: &dyn Fn(&str, &str, &mut RgbaImage) -> bool = &|_, _, _| true;

#[test]
fn render_is_deterministic() {
    let mut r = recipe(Layout::Scatter);
    r.look.shadow = true;
    r.look.border = 8;
    r.look.corners = Corners::Rounded(20);
    let pieces: Vec<RgbaImage> = (0..7u8)
        .map(|i| RgbaImage::from_fn(60, 40, |x, y| Rgba([i * 30, x as u8, y as u8, 255])))
        .collect();
    let size = (480, 270);
    let places = collage::layout_on(&r, &ASPECTS, 0, (480.0, 270.0));
    let a = collage::render(&r, &places, &pieces, size);
    let b = collage::render(&r, &places, &pieces, size);
    assert_eq!(a.dimensions(), size);
    assert_eq!(a, b);
    assert_eq!(collage::jpeg(&a), collage::jpeg(&b));
    assert!(collage::jpeg(&a).starts_with(&[0xFF, 0xD8]), "a JPEG");
    r.look.background = collage::Background::Blurred;
    assert_eq!(
        collage::render(&r, &places, &pieces, size),
        collage::render(&r, &places, &pieces, size)
    );
}

#[test]
fn circle_corners_clear_outside() {
    let mut r = recipe(Layout::Grid);
    r.look.corners = Corners::Circle;
    r.look.background = collage::Background::Colour(0xff_0000);
    let pieces = vec![RgbaImage::from_pixel(100, 100, Rgba([0, 0, 255, 255]))];
    let places = collage::layout_on(&r, &[1.0], 0, (400.0, 400.0));
    let img = collage::render(&r, &places, &pieces, (400, 400));
    let p = places[0];
    let at = |x: f32, y: f32| img.get_pixel(x as u32, y as u32).0;
    assert_eq!(
        at(p.x + 2.0, p.y + 2.0),
        [255, 0, 0, 255],
        "the cell's corner is the background"
    );
    assert_eq!(
        at(p.x + p.w / 2.0, p.y + p.h / 2.0),
        [0, 0, 255, 255],
        "the middle is the piece"
    );
}

#[test]
fn undecodable_pieces_are_skipped() {
    let (d, lib, g, files) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0]), (50, 50, [30, 0, 0])]);
    std::fs::write(d.path().join("data/images").join(&g).join(&files[1]), b"not a picture").unwrap();
    let loaded = collage::load_pieces(&lib, &g, &files, &[100; 3], ALL);
    assert_eq!(
        loaded.iter().map(Option::is_some).collect::<Vec<_>>(),
        vec![true, false, true]
    );
    let r = Recipe {
        kind: Layout::Grid,
        pieces: 3,
        order: Order::Gallery,
        canvas: Canvas::Square,
        ..Recipe::default()
    };
    let sources = collage::sources(&lib, &g, &r).unwrap();
    let img = collage::draw(&lib, &g, &r, &sources, 0, Some(200), ALL).unwrap();
    assert_eq!(img.dimensions(), (200, 200));
    for f in [&files[0], &files[2]] {
        std::fs::write(d.path().join("data/images").join(&g).join(f), b"nor this").unwrap();
    }
    assert!(matches!(
        collage::draw(&lib, &g, &r, &sources, 0, Some(200), ALL),
        Err(CollageError::Unreadable)
    ));
    assert!(matches!(
        collage::make(&lib, &g, &r, ALL, &|_| {}, &|| false),
        Err(CollageError::Unreadable)
    ));
}

#[test]
fn pieces_decoded_at_drawn_size() {
    let (_d, lib, g, files) = gallery(&[(4000, 3000, [1, 2, 3])]);
    let loaded = collage::load_pieces(&lib, &g, &files, &[300], ALL);
    let img = loaded[0].as_ref().unwrap();
    assert_eq!(
        img.dimensions(),
        (300, 225),
        "the longer side at the drawn size, the shape kept"
    );
    // a portrait picture in a wide cell needs more than the cell's longer side to cover it
    assert_eq!(collage::side_to_cover(0.5, 300.0, 100.0), 600);
    assert_eq!(collage::side_to_cover(2.0, 100.0, 100.0), 200);
}

#[test]
fn prepare_false_leaves_out() {
    let (_d, lib, g, files) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0])]);
    let second = files[1].clone();
    let not_second = move |_: &str, f: &str, img: &mut RgbaImage| {
        img.put_pixel(0, 0, Rgba([9, 9, 9, 255]));
        f != second
    };
    let loaded = collage::load_pieces(&lib, &g, &files, &[100; 2], &not_second);
    assert!(loaded[1].is_none());
    assert_eq!(
        loaded[0].as_ref().unwrap().get_pixel(0, 0).0,
        [9, 9, 9, 255],
        "drawn as prepared"
    );
}

#[test]
fn make_makes_count_jpegs() {
    let (_d, lib, g, _) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0]), (50, 50, [30, 0, 0])]);
    let r = Recipe {
        count: 2,
        pieces: 2,
        canvas: Canvas::Custom { w: 640, h: 640 },
        ..Recipe::default()
    };
    let seen = std::cell::Cell::new(0);
    let made = collage::make(&lib, &g, &r, ALL, &|n| seen.set(n), &|| false).unwrap();
    assert_eq!((made.len(), seen.get()), (2, 2));
    assert_ne!(made[0], made[1]);
    assert!(matches!(
        collage::make(&lib, &g, &r, ALL, &|_| {}, &|| true),
        Err(CollageError::Stopped)
    ));
    let starred = Recipe {
        only_starred: true,
        ..r
    };
    assert!(matches!(
        collage::sources(&lib, &g, &starred),
        Err(CollageError::NoStarred)
    ));
}

#[test]
fn sources_leave_out_pictures_not_looked_at() {
    let (_d, lib, g, _) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0]), (50, 50, [30, 0, 0])]);
    let r = Recipe::default();
    let files: Vec<String> = lib.pictures(&g).unwrap().into_iter().map(|p| p.file).collect();
    lib.set_face_blur(&g, true).unwrap();
    assert!(matches!(
        collage::sources(&lib, &g, &r),
        Err(CollageError::NotLookedYet)
    ));
    lib.set_faces_found(&g, vec![(files[1].clone(), Vec::new())]).unwrap();
    let got: Vec<String> = collage::sources(&lib, &g, &r)
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .collect();
    assert_eq!(got, vec![files[1].clone()], "only the one looked at");
}

// ---- the edit and the recipe file ----

use mezzotint_core::key::Key;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";

fn small() -> Recipe {
    Recipe {
        count: 2,
        pieces: 2,
        canvas: Canvas::Custom { w: 640, h: 640 },
        ..Recipe::default()
    }
}

fn collage_edit(lib: &OpenLibrary, g: &str, r: &Recipe) -> Edit {
    Edit::Collage {
        source: g.to_string(),
        title: "Shore collages".into(),
        recipe: Box::new(r.clone()),
        pictures: collage::make(lib, g, r, ALL, &|_| {}, &|| false).unwrap(),
        into: None,
    }
}

fn made(undo: &Edit) -> String {
    let Edit::TrashGalleries(made) = undo else {
        panic!("the undo trashes the gallery: {undo:?}")
    };
    made[0].clone()
}

#[test]
fn collage_edit_makes_gallery_with_recipe() {
    let (_d, lib, g, _) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0]), (50, 50, [30, 0, 0])]);
    let r = small();
    let a = lib.apply(&collage_edit(&lib, &g, &r), 0).unwrap();
    assert_eq!((a.done, a.skipped, a.stopped.is_none()), (1, 0, true));
    let c = made(&a.undo);
    let shown = lib.galleries().unwrap().into_iter().find(|x| x.name == c).unwrap();
    assert_eq!((shown.title.as_str(), shown.count), ("Shore collages", 2));
    assert_eq!(collage::read_recipe(&lib, &c).unwrap(), Some((Some(g.clone()), r)));
    assert_eq!(
        collage::read_recipe(&lib, &g).unwrap(),
        None,
        "the source is no collage gallery"
    );
    // the same collages again are pictures the library holds: nothing made
    let again = lib.apply(&collage_edit(&lib, &g, &small()), 0).unwrap();
    assert_eq!((again.done, again.undo), (0, Edit::TrashGalleries(Vec::new())));
}

#[test]
fn collage_copies_hidden_and_safe() {
    let (_d, lib, g, _) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0])]);
    lib.apply(&Edit::Hide(vec![(g.clone(), true)]), 0).unwrap();
    lib.apply(&Edit::Safe(vec![(g.clone(), true)]), 0).unwrap();
    // made while the source is revealed, as the window's dialog would
    lib.set_shown(mezzotint_core::shown::Shown {
        reveal: true,
        safe_only: false,
    });
    let a = lib.apply(&collage_edit(&lib, &g, &small()), 0).unwrap();
    let c = made(&a.undo);
    let marks = lib.gallery_marks().unwrap();
    assert_eq!((marks[&c].hide, marks[&c].safe), (true, true));
    let (_d2, plain, g2, _) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0])]);
    let a = plain.apply(&collage_edit(&plain, &g2, &small()), 0).unwrap();
    assert!(
        !plain.gallery_marks().unwrap().contains_key(&made(&a.undo)),
        "nothing to copy"
    );
}

#[test]
fn collage_undo_trashes() {
    let (d, lib, g, _) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0])]);
    let before = lib.galleries().unwrap().len();
    let a = lib.apply(&collage_edit(&lib, &g, &small()), 0).unwrap();
    let c = made(&a.undo);
    assert_eq!(lib.galleries().unwrap().len(), before + 1);
    lib.apply(&a.undo, 0).unwrap();
    assert_eq!(lib.galleries().unwrap().len(), before);
    let trash: Vec<String> = std::fs::read_dir(d.path().join("data/images/.trash"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    assert!(trash.iter().any(|t| t.ends_with(&c)), "{trash:?}");
}

#[test]
fn collage_into_fills_and_undo_sets_aside() {
    let (_d, lib, g, _) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0])]);
    let (_d2, other, g2, _) = gallery(&[(41, 30, [10, 0, 0]), (31, 40, [20, 0, 0]), (32, 40, [20, 0, 0])]);
    // an empty gallery, as a rebuild leaves one: filled where it is
    let pictures = collage::make(&other, &g2, &small(), ALL, &|_| {}, &|| false).unwrap();
    let a = lib
        .apply(
            &Edit::Collage {
                source: g.clone(),
                title: "Shore collages".into(),
                recipe: Box::new(small()),
                pictures,
                into: Some(g.clone()),
            },
            0,
        )
        .unwrap();
    assert_eq!(lib.pictures(&g).unwrap().len(), 4);
    let Edit::SetAside(aside) = &a.undo else {
        panic!("{:?}", a.undo)
    };
    assert_eq!(aside.len(), 2);
    lib.apply(&a.undo, 0).unwrap();
    assert_eq!(lib.pictures(&g).unwrap().len(), 2);
}

#[test]
fn collage_names_refused_before_anything() {
    let (_d, lib, g, _) = gallery(&[(40, 30, [10, 0, 0])]);
    for e in [
        Edit::Collage {
            source: "../x".into(),
            title: "t".into(),
            recipe: Box::default(),
            pictures: Vec::new(),
            into: None,
        },
        Edit::Collage {
            source: g.clone(),
            title: " ".into(),
            recipe: Box::default(),
            pictures: Vec::new(),
            into: None,
        },
        Edit::Collage {
            source: g.clone(),
            title: "t".into(),
            recipe: Box::default(),
            pictures: Vec::new(),
            into: Some("A/b".into()),
        },
    ] {
        assert!(lib.apply(&e, 0).is_err());
    }
}

#[test]
fn encrypted_collage_json_sealed() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    crate::common::fixture_library("keyed", &data);
    let lib = OpenLibrary::open(data.clone(), &|_| None, Some(Key::parse(K1).unwrap())).unwrap();
    lib.sync().unwrap();
    let source = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.count >= 2)
        .unwrap()
        .name;
    let a = lib.apply(&collage_edit(&lib, &source, &small()), 0).unwrap();
    let c = made(&a.undo);
    assert_eq!(c.len(), 10, "a random id with a key");
    let raw = std::fs::read(data.join("images").join(&c).join(collage::FILE)).unwrap();
    assert!(raw.starts_with(mezzotint_core::sealed::SEALED_MAGIC));
    assert_eq!(collage::read_recipe(&lib, &c).unwrap().unwrap().0, Some(source));
}

#[test]
fn collage_source_follows_encrypt() {
    use mezzotint_core::convert::{Done, Kind, Progress, begin, finish_commit, resume};
    let (d, lib, g, _) = gallery(&[(40, 30, [10, 0, 0]), (30, 40, [20, 0, 0])]);
    let a = lib.apply(&collage_edit(&lib, &g, &small()), 0).unwrap();
    let c = made(&a.undo);
    lib.apply(&a.undo, 0).unwrap();
    // one collage gallery in the Trash too: its source follows as well
    let b = lib
        .apply(&collage_edit(&lib, &g, &Recipe { seed: 9, ..small() }), 0)
        .unwrap();
    let live = made(&b.undo);
    drop(lib);
    let data = d.path().join("data");
    let new = Key::parse(K2).unwrap();
    let env = |_: &str| None;
    begin(&data, &env, Kind::Encrypt, None, &new).unwrap();
    assert_eq!(
        resume(&data, &env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    finish_commit(&data, &new).unwrap();
    let lib = OpenLibrary::open(data.clone(), &|_| None, Some(Key::parse(K2).unwrap())).unwrap();
    lib.sync().unwrap();
    let galleries = lib.galleries().unwrap();
    let by_title = |t: &str| galleries.iter().find(|x| x.title == t).unwrap().name.clone();
    let source = by_title("Shore");
    let collage_gallery = by_title("Shore collages");
    assert_ne!((source.as_str(), collage_gallery.as_str()), (g.as_str(), live.as_str()));
    assert_eq!(
        collage::read_recipe(&lib, &collage_gallery).unwrap().unwrap().0,
        Some(source.clone())
    );
    let trashed = std::fs::read_dir(data.join("images/.trash"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .unwrap();
    assert!(!trashed.to_string_lossy().ends_with(&c), "renamed to an id");
    let raw = mezzotint_core::stored::read_stored(&trashed.join(collage::FILE), Some(&new)).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(v["source"], serde_json::json!(source), "the trashed one's too");
}

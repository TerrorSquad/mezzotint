//! Collages (ADR 0039): the recipe, the seeded layouts, the renderer, the edit that lands them and their recipe file.
#![allow(clippy::unwrap_used, clippy::cast_precision_loss)]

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

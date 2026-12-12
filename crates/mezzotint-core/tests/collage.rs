//! Collages (ADR 0039): the recipe, the seeded layouts, the renderer, the edit that lands them and their recipe file.
#![allow(clippy::unwrap_used)]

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

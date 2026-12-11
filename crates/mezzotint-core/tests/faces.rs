//! The face models (ADR 0038): the stand-in finder and its oval outlines, hidden in both styles; and, by hand, the
//! real models on public-domain photos kept outside the repository.
#![allow(clippy::unwrap_used)]

use image::{Rgba, RgbaImage};
use mezzotint_core::looks::faces::{self, FIND_FOR_TESTS, FaceBox, Finder, Outliner, Style};
use mezzotint_core::looks::model::ModelState;

#[allow(clippy::cast_precision_loss)]
fn middle(img: &RgbaImage) -> Vec<FaceBox> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    vec![FaceBox {
        x: w / 4.0,
        y: h / 4.0,
        w: w / 2.0,
        h: h / 2.0,
        score: 0.9,
    }]
}

/// With the stand-in nothing is read: the outline is the box's oval, and hiding it changes the middle only.
#[test]
fn stand_in_outlines_its_boxes() {
    *FIND_FOR_TESTS.write().unwrap() = Some(middle);
    let own = tempfile::tempdir().unwrap();
    let (finder, outliner) = (Finder::load(own.path()).unwrap(), Outliner::load(own.path()).unwrap());
    #[allow(clippy::cast_possible_truncation)] // below 251
    let img = RgbaImage::from_fn(200, 100, |x, y| {
        Rgba([(x * 7 % 251) as u8, (y * 13 % 251) as u8, 90, 255])
    });
    let found = finder.find(&img).unwrap();
    assert_eq!(found.len(), 1);
    let mask = outliner.outline(&img, &found[0]).unwrap();
    // the box's oval in fractions of the picture, its soft edge a little past the box
    assert!(
        mask.x <= 0.25 && mask.x > 0.15 && mask.w >= 0.5 && mask.w < 0.7,
        "{} {}",
        mask.x,
        mask.w
    );
    for style in [Style::Blur, Style::Pixelate] {
        let mut out = img.clone();
        faces::hide(&mut out, std::slice::from_ref(&mask), style);
        assert_ne!(
            out.get_pixel(100, 50),
            img.get_pixel(100, 50),
            "{style:?}: the middle is hidden"
        );
        assert_eq!(out.get_pixel(5, 5), img.get_pixel(5, 5), "{style:?}: a corner isn't");
    }
}

/// Without the files the real models don't load, and say so in plain words.
#[test]
fn missing_models_say_so() {
    *FIND_FOR_TESTS.write().unwrap() = None;
    let own = tempfile::tempdir().unwrap();
    assert_eq!(faces::model_state(own.path()), ModelState::Missing);
    let err = Finder::load(own.path()).err().unwrap().to_string();
    assert_eq!(err, "The face model isn't downloaded yet");
}

/// The real models, by hand: `MEZZOTINT_FACE_MODELS` names a folder with the three pinned files and
/// `MEZZOTINT_FACE_PHOTOS` one with Wikimedia Commons' public-domain photos `solvay.jpg` (the 1927 Solvay
/// conference, 29 people), `lincoln.jpg` (Gardner's 1863 portrait) and `migrant.jpg` (Lange's Migrant Mother).
/// Prints the faces found, how much of each picture the outlines cover and the time; writes each picture hidden
/// to `MEZZOTINT_FACE_OUT` when set, for a look.
#[test]
#[ignore = "needs the real face models and photos outside the repository"]
fn real_models_find_and_outline() {
    *FIND_FOR_TESTS.write().unwrap() = None;
    let models = std::path::PathBuf::from(std::env::var("MEZZOTINT_FACE_MODELS").unwrap());
    let photos = std::path::PathBuf::from(std::env::var("MEZZOTINT_FACE_PHOTOS").unwrap());
    let own = tempfile::tempdir().unwrap();
    let dir = own.path().join(faces::DIR);
    std::fs::create_dir_all(&dir).unwrap();
    for f in faces::FILES {
        std::fs::copy(models.join(f.name), dir.join(f.name)).unwrap();
    }
    let t = std::time::Instant::now();
    let (finder, outliner) = (Finder::load(own.path()).unwrap(), Outliner::load(own.path()).unwrap());
    eprintln!("load: {:?}", t.elapsed());
    let blank = RgbaImage::from_pixel(800, 600, Rgba([128, 128, 128, 255]));
    assert!(finder.find(&blank).unwrap().is_empty(), "a blank picture has no face");
    for (name, least, most) in [("solvay.jpg", 27, 31), ("lincoln.jpg", 1, 1), ("migrant.jpg", 1, 4)] {
        let mut img = image::open(photos.join(name)).unwrap().into_rgba8();
        let t = std::time::Instant::now();
        let found = finder.find(&img).unwrap();
        let find = t.elapsed();
        let t = std::time::Instant::now();
        let masks: Vec<_> = found.iter().map(|b| outliner.outline(&img, b).unwrap()).collect();
        let outline = t.elapsed();
        let covered: f32 = masks.iter().map(|m| m.w * m.h).sum();
        eprintln!(
            "{name} {}x{}: {} faces (scores {:.2}..{:.2}), find {find:?}, outline {outline:?} ({:?} a face), boxes \
             cover {:.1}% of the picture",
            img.width(),
            img.height(),
            found.len(),
            found.last().map_or(0.0, |f| f.score),
            found.first().map_or(0.0, |f| f.score),
            outline / u32::try_from(found.len().max(1)).unwrap(),
            covered * 100.0,
        );
        assert!((least..=most).contains(&found.len()), "{name}: {} faces", found.len());
        if let Ok(out) = std::env::var("MEZZOTINT_FACE_OUT") {
            faces::hide(&mut img, &masks, Style::Blur);
            image::DynamicImage::ImageRgba8(img)
                .to_rgb8()
                .save(std::path::Path::new(&out).join(name))
                .unwrap();
        }
    }
}

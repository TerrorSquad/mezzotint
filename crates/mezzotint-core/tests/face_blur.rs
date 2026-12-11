//! Blur faces while browsing (ADR 0038): `face-blur.json` round trips plain and sealed, a stopped look carries on
//! where it was, faces follow their pictures through a merge, hand areas outlast a look, Start over and the purge
//! take what they should, a backup carries it, and a file that won't read hides everything.
#![allow(clippy::unwrap_used)]
use crate::common;

use image::RgbaImage;
use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::face_blur::{PassProgress, Shield, Source};
use mezzotint_core::looks::faces::{FIND_FOR_TESTS, FaceBox, Finder, Outliner, oval_mask};
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::verify::Progress;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const NOW: u64 = 1_800_000_000_000;

fn library(keyed: bool) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if keyed { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data.clone(), &|_| None, keyed.then(|| Key::parse(K1).unwrap())).unwrap();
    lib.sync().unwrap();
    (d, data, lib)
}

fn reopen(data: &std::path::Path, keyed: bool) -> OpenLibrary {
    let lib = OpenLibrary::open(data.to_path_buf(), &|_| None, keyed.then(|| Key::parse(K1).unwrap())).unwrap();
    lib.sync().unwrap();
    lib
}

static LOOKS: AtomicUsize = AtomicUsize::new(0);
/// Set by the stand-in after this many looks (0: never), so a pass stops partway.
static STOP_AFTER: AtomicUsize = AtomicUsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);

#[allow(clippy::cast_precision_loss)]
fn one_face(img: &RgbaImage) -> Vec<FaceBox> {
    let n = LOOKS.fetch_add(1, Ordering::SeqCst) + 1;
    if STOP_AFTER.load(Ordering::SeqCst) == n {
        STOP.store(true, Ordering::SeqCst);
    }
    let (w, h) = (img.width() as f32, img.height() as f32);
    vec![FaceBox {
        x: w / 4.0,
        y: h / 4.0,
        w: w / 2.0,
        h: h / 2.0,
        score: 0.9,
    }]
}

fn pass(lib: &OpenLibrary, gallery: &str) -> usize {
    *FIND_FOR_TESTS.write().unwrap() = Some(one_face);
    let own = lib.paths().own_dir.clone();
    let (f, o) = (Finder::load(&own).unwrap(), Outliner::load(&own).unwrap());
    let progress = PassProgress::default();
    lib.face_pass(gallery, (&f, &o), 1, &STOP, &progress).unwrap();
    progress.done.load(Ordering::SeqCst)
}

/// A gallery with pictures (the keyed fixture's folders are random ids).
fn some_gallery(lib: &OpenLibrary) -> String {
    lib.galleries()
        .unwrap()
        .into_iter()
        .map(|g| g.name)
        .find(|g| lib.pictures(g).is_ok_and(|p| p.len() >= 2))
        .unwrap()
}

fn pictures(lib: &OpenLibrary, gallery: &str) -> Vec<String> {
    lib.pictures(gallery).unwrap().into_iter().map(|p| p.file).collect()
}

fn areas(lib: &OpenLibrary, gallery: &str, file: &str) -> Option<Vec<Source>> {
    match lib.face_shield(gallery, file).0 {
        Shield::Areas(a) => Some(a.iter().map(|a| a.source).collect()),
        _ => None,
    }
}

#[test]
fn round_trips_plain_and_sealed() {
    for keyed in [false, true] {
        let (_d, data, lib) = library(keyed);
        let g = some_gallery(&lib);
        let file = pictures(&lib, &g)[0].clone();
        assert!(matches!(lib.face_shield(&g, &file).0, Shield::Off));
        lib.set_face_blur(&g, true).unwrap();
        let (shield, before) = lib.face_shield(&g, &file);
        assert!(matches!(shield, Shield::Whole), "not looked at yet: hidden whole");
        assert!(matches!(lib.face_shield("elsewhere", "x.png").0, Shield::Off));
        let todo = lib.face_todo(&g).unwrap();
        assert!(todo.len() >= pictures(&lib, &g).len(), "hidden pictures too");
        assert_eq!(pass(&lib, &g), todo.len());
        let (shield, after) = lib.face_shield(&g, &file);
        assert_ne!(before, after, "the stamp moves with the answer");
        let Shield::Areas(a) = shield else { panic!("looked at") };
        assert_eq!(a.len(), 1);
        let m = a[0].mask();
        assert!(m.x <= 0.25 && m.w >= 0.5, "the stand-in's oval");
        let raw = std::fs::read(data.join("mezzotint/face-blur.json")).unwrap();
        assert_eq!(is_sealed(&raw), keyed);
        if keyed {
            for plain in [g.as_bytes(), file.as_bytes(), &b"areas"[..]] {
                assert!(!raw.windows(plain.len()).any(|w| w == plain), "nothing plain on disk");
            }
        }
        drop(lib);
        let lib = reopen(&data, keyed);
        assert_eq!(lib.face_blurred(), vec![g.clone()]);
        assert_eq!(areas(&lib, &g, &file), Some(vec![Source::Found]));
        assert_eq!(lib.face_todo(&g).unwrap(), Vec::<String>::new());
        // off forgets everything
        lib.set_face_blur(&g, false).unwrap();
        assert!(matches!(lib.face_shield(&g, &file).0, Shield::Off));
        lib.set_face_blur(&g, true).unwrap();
        assert!(matches!(lib.face_shield(&g, &file).0, Shield::Whole));
    }
}

#[test]
fn a_stopped_pass_carries_on() {
    let (_d, data, lib) = library(false);
    lib.set_face_blur("alpha", true).unwrap();
    let all = lib.face_todo("alpha").unwrap().len();
    assert!(all >= 3);
    STOP_AFTER.store(LOOKS.load(Ordering::SeqCst) + 2, Ordering::SeqCst);
    STOP.store(false, Ordering::SeqCst);
    pass(&lib, "alpha");
    assert!(STOP.load(Ordering::SeqCst));
    drop(lib);
    // what was looked at is saved: the next open looks at the rest only
    let lib = reopen(&data, false);
    assert_eq!(lib.face_todo("alpha").unwrap().len(), all - 2);
    STOP_AFTER.store(0, Ordering::SeqCst);
    STOP.store(false, Ordering::SeqCst);
    assert_eq!(pass(&lib, "alpha"), all - 2);
    assert_eq!(lib.face_todo("alpha").unwrap(), Vec::<String>::new());
}

#[test]
fn hand_areas_outlast_a_look_and_removed_ones_stay_away() {
    let (_d, _data, lib) = library(false);
    lib.set_face_blur("alpha", true).unwrap();
    let file = pictures(&lib, "alpha")[0].clone();
    lib.add_face_area("alpha", &file, &oval_mask(0.0, 0.0, 0.1, 0.1))
        .unwrap();
    assert!(
        matches!(lib.face_shield("alpha", &file).0, Shield::Whole),
        "not looked at yet, a hand area or not"
    );
    pass(&lib, "alpha");
    assert_eq!(
        areas(&lib, "alpha", &file),
        Some(vec![Source::Hand, Source::Found]),
        "a hand area before the look stays"
    );
    // the found one removed by hand: a look again never brings it back
    lib.remove_face_area("alpha", &file, 1).unwrap();
    let found = vec![(file.clone(), vec![oval_mask(0.24, 0.26, 0.5, 0.5)])];
    lib.set_faces_found("alpha", found).unwrap();
    assert_eq!(areas(&lib, "alpha", &file), Some(vec![Source::Hand]));
    // one elsewhere is new
    let found = vec![(file.clone(), vec![oval_mask(0.7, 0.7, 0.2, 0.2)])];
    lib.set_faces_found("alpha", found).unwrap();
    assert_eq!(areas(&lib, "alpha", &file), Some(vec![Source::Hand, Source::Found]));
    lib.remove_face_area("alpha", &file, 0).unwrap();
    assert_eq!(areas(&lib, "alpha", &file), Some(vec![Source::Found]));
}

#[test]
fn faces_follow_a_merge() {
    let (_d, _data, lib) = library(false);
    lib.set_face_blur("alpha", true).unwrap();
    pass(&lib, "alpha");
    let moved = pictures(&lib, "alpha");
    lib.apply(
        &Edit::Merge {
            from: "alpha".into(),
            into: "gamma".into(),
        },
        NOW,
    )
    .unwrap();
    assert!(lib.face_blur_on("gamma"), "the gallery joined is blurred too");
    for f in &moved {
        assert_eq!(
            areas(&lib, "gamma", f),
            Some(vec![Source::Found]),
            "{f}: its faces went with it"
        );
    }
    // gamma's own pictures are looked at
    let own = pictures(&lib, "gamma")
        .into_iter()
        .filter(|f| !moved.contains(f))
        .count();
    assert_eq!(lib.face_todo("gamma").unwrap().len(), own);
}

#[test]
fn the_purge_forgets_pictures_and_galleries() {
    let (_d, _data, lib) = library(false);
    lib.set_face_blur("alpha", true).unwrap();
    pass(&lib, "alpha");
    let file = pictures(&lib, "alpha")[0].clone();
    lib.set_aside("alpha", std::slice::from_ref(&file), NOW).unwrap();
    assert!(areas(&lib, "alpha", &file).is_some(), "set aside: kept for a restore");
    lib.purge(NOW + 31 * 24 * 60 * 60 * 1000, &AtomicBool::new(false));
    assert!(
        matches!(lib.face_shield("alpha", &file).0, Shield::Whole),
        "purged: its faces go"
    );
    lib.apply(&Edit::TrashGalleries(vec!["alpha".into()]), NOW).unwrap();
    lib.purge(NOW + 62 * 24 * 60 * 60 * 1000, &AtomicBool::new(false));
    assert!(lib.face_blurred().is_empty(), "a gallery purged for good is forgotten");
}

#[test]
fn a_file_that_wont_read_hides_everything() {
    let (_d, data, lib) = library(true);
    drop(lib);
    std::fs::write(data.join("mezzotint/face-blur.json"), b"not sealed, not json").unwrap();
    let lib = reopen(&data, true);
    let g = some_gallery(&lib);
    let file = pictures(&lib, &g)[0].clone();
    assert!(matches!(lib.face_shield(&g, &file).0, Shield::Whole));
    assert!(lib.face_blur_on(&g));
    assert!(lib.set_face_blur(&g, false).is_err(), "nothing written over it");
    assert_eq!(
        std::fs::read(data.join("mezzotint/face-blur.json")).unwrap(),
        b"not sealed, not json"
    );
}

#[test]
fn backup_carries_it_and_start_over_takes_it() {
    for keyed in [false, true] {
        let (d, data, lib) = library(keyed);
        lib.set_face_blur("alpha", true).unwrap();
        pass(&lib, "alpha");
        let dest = d.path().join("backup");
        std::fs::create_dir(&dest).unwrap();
        lib.backup(&dest, &Progress::default()).unwrap().unwrap();
        assert_eq!(
            std::fs::read(dest.join("mezzotint/face-blur.json")).unwrap(),
            std::fs::read(data.join("mezzotint/face-blur.json")).unwrap()
        );
        drop(lib);
        let key = keyed.then(|| Key::parse(K1).unwrap());
        let located = mezzotint_core::paths::Library::locate(data.clone(), &|_| None, key.as_ref()).unwrap();
        let plan =
            mezzotint_core::start_over::plan(&located, key.as_ref(), mezzotint_core::start_over::Options::default())
                .unwrap();
        mezzotint_core::start_over::carry_out(&plan, NOW).unwrap();
        assert!(!data.join("mezzotint/face-blur.json").exists());
    }
}

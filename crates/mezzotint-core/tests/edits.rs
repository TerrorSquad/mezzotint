//! Edits on the fixture libraries, plain and keyed: each one applied and then its undo leaves the library as it was,
//! an undo's undo does the edit again, and an undo after the library changed skips what is gone.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::edits::{Applied, Edit};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::read_stored_json;
use proptest::prelude::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const DAY: u64 = 24 * 60 * 60 * 1000;
const NOW: u64 = 1_800_000_000_000;

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

fn fixture(k: Option<&str>) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if k.is_some() { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data.clone(), &|_| None, key(k)).unwrap();
    lib.sync().unwrap();
    (d, data, lib)
}

fn sorted_names(dir: &Path, keep: impl Fn(&str) -> bool) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| keep(n))
        .collect();
    out.sort();
    out
}

fn is_gallery(n: &str) -> bool {
    !n.is_empty()
        && n.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn is_picture(n: &str) -> bool {
    n.len() >= 16 && n.as_bytes()[12] == b'.' && n[..12].bytes().all(|c| c.is_ascii_hexdigit())
}

/// A gallery as the edits leave it: stars, records (keys only: times differ), live and set-aside pictures.
#[derive(Debug, PartialEq)]
struct GalleryState {
    starred: BTreeSet<String>,
    recorded: BTreeSet<String>,
    live: Vec<String>,
    aside: Vec<String>,
}

/// The library's galleries by folder, and its `.trash` entries by the name they had (their ms differ).
#[derive(Debug, PartialEq)]
struct State {
    galleries: BTreeMap<String, GalleryState>,
    trashed: Vec<String>,
}

fn strings(v: &Value) -> BTreeSet<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        Value::Object(o) => o.keys().cloned().collect(),
        _ => BTreeSet::new(),
    }
}

fn state(lib: &OpenLibrary, k: Option<&str>) -> State {
    let key = key(k);
    let images = lib.paths().images_dir.clone();
    let mut galleries = BTreeMap::new();
    for g in sorted_names(&images, is_gallery) {
        let dir = images.join(&g);
        let read = |f: &str| read_stored_json(&dir.join(f), key.as_ref(), Value::Null).unwrap();
        galleries.insert(
            g.clone(),
            GalleryState {
                starred: strings(&read("starred.json")),
                recorded: strings(&read("deleted.json")),
                live: sorted_names(&dir, is_picture)
                    .into_iter()
                    .filter(|n| !n.ends_with(".deleted"))
                    .collect(),
                aside: sorted_names(&dir, |n| n.ends_with(".deleted")),
            },
        );
    }
    let trashed = sorted_names(&images.join(".trash"), |_| true)
        .into_iter()
        .map(|e| e.split_once('-').unwrap().1.to_string())
        .collect();
    State { galleries, trashed }
}

/// What a generated step asks for, by position in what the library has when it runs.
#[derive(Debug, Clone)]
enum Step {
    Star(usize, Vec<usize>, bool),
    SetAside(usize, Vec<usize>),
    Restore(usize, Vec<usize>),
    Trash(usize),
    RestoreGallery(usize),
}

fn step() -> impl Strategy<Value = Step> {
    let files = || prop::collection::vec(0usize..8, 1..4);
    prop_oneof![
        (0usize..8, files(), any::<bool>()).prop_map(|(g, f, on)| Step::Star(g, f, on)),
        (0usize..8, files()).prop_map(|(g, f)| Step::SetAside(g, f)),
        (0usize..8, files()).prop_map(|(g, f)| Step::Restore(g, f)),
        (0usize..8).prop_map(Step::Trash),
        (0usize..4).prop_map(Step::RestoreGallery),
    ]
}

/// The step as an edit on the library as it is now: galleries and pictures (live or set aside) picked by position.
fn edit_for(lib: &OpenLibrary, s: &Step) -> Edit {
    let images = lib.paths().images_dir.clone();
    let galleries = sorted_names(&images, is_gallery);
    let pick = |i: usize| galleries.get(i % galleries.len().max(1)).cloned();
    let pictures = |g: &str, at: &[usize]| -> Vec<(String, String)> {
        let mut files: Vec<String> = sorted_names(&images.join(g), is_picture)
            .into_iter()
            .map(|n| n.trim_end_matches(".deleted").to_string())
            .collect();
        files.dedup();
        if files.is_empty() {
            return Vec::new();
        }
        at.iter()
            .map(|i| (g.to_string(), files[i % files.len()].clone()))
            .collect()
    };
    match s {
        Step::Star(g, at, on) => Edit::Stars(
            pick(*g)
                .map_or_else(Vec::new, |g| pictures(&g, at))
                .into_iter()
                .map(|(g, f)| (g, f, *on))
                .collect(),
        ),
        Step::SetAside(g, at) => Edit::SetAside(pick(*g).map_or_else(Vec::new, |g| pictures(&g, at))),
        Step::Restore(g, at) => Edit::Restore(pick(*g).map_or_else(Vec::new, |g| pictures(&g, at))),
        Step::Trash(g) => Edit::TrashGalleries(pick(*g).into_iter().collect()),
        Step::RestoreGallery(i) => {
            let entries = sorted_names(&images.join(".trash"), |_| true);
            Edit::RestoreGalleries(entries.get(i % entries.len().max(1)).cloned().into_iter().collect())
        }
    }
}

/// What the index lists: each gallery's pictures (stars, sizes, pages), by folder.
fn listed(lib: &OpenLibrary) -> BTreeMap<String, Vec<mezzotint_core::gallery::Picture>> {
    lib.galleries()
        .unwrap()
        .into_iter()
        .map(|g| (g.name.clone(), lib.pictures(&g.name).unwrap()))
        .collect()
}

fn roundtrip(k: Option<&str>, steps: &[Step]) {
    let (_d, _data, lib) = fixture(k);
    let before = state(&lib, k);
    let before_listed = listed(&lib);
    let mut undos = Vec::new();
    for s in steps {
        let edit = edit_for(&lib, s);
        let Applied {
            undo, done, skipped, ..
        } = lib.apply(&edit, NOW).unwrap();
        assert_eq!(done + skipped, edit.len(), "{edit:?}");
        assert_eq!(
            undo.len(),
            done,
            "the undo names exactly what was done: {edit:?} -> {undo:?}"
        );
        undos.push(undo);
    }
    for undo in undos.iter().rev() {
        let back = lib.apply(undo, NOW).unwrap();
        assert_eq!(
            back.done,
            undo.len(),
            "nothing changed meanwhile, so every undo item applies: {undo:?}"
        );
    }
    assert_eq!(state(&lib, k), before, "{steps:?}");
    assert_eq!(
        listed(&lib),
        before_listed,
        "the index is back as it was too: {steps:?}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn apply_undo_roundtrip(steps in prop::collection::vec(step(), 1..8), keyed in any::<bool>()) {
        roundtrip(keyed.then_some(K1), &steps);
    }
}

/// A gallery with at least three pictures, and those three.
fn three_pictures(lib: &OpenLibrary) -> (String, Vec<String>) {
    let g = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.count >= 3)
        .unwrap()
        .name;
    let files = lib.pictures(&g).unwrap().into_iter().take(3).map(|p| p.file).collect();
    (g, files)
}

#[test]
fn undo_of_undo_is_redo() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = three_pictures(&lib);
        for edit in [
            Edit::Stars(files.iter().map(|f| (g.clone(), f.clone(), true)).collect()),
            Edit::SetAside(files[..2].iter().map(|f| (g.clone(), f.clone())).collect()),
            Edit::TrashGalleries(vec![g.clone()]),
            // the Trash screen's Restore all is a batch: one undo for every part
            Edit::Batch(vec![
                Edit::SetAside(vec![(g.clone(), files[0].clone())]),
                Edit::Stars(vec![(g.clone(), files[2].clone(), true)]),
            ]),
        ] {
            let a1 = lib.apply(&edit, NOW).unwrap();
            let after = state(&lib, k);
            let a2 = lib.apply(&a1.undo, NOW).unwrap();
            let a3 = lib.apply(&a2.undo, NOW).unwrap();
            assert_eq!(a3.done, a1.done, "{edit:?}");
            assert_eq!(state(&lib, k), after, "{edit:?}");
            lib.apply(&a3.undo, NOW).unwrap();
        }

        // restored under a new name (its own was taken meanwhile): the redo trashes that name
        let images = lib.paths().images_dir.clone();
        let trashed = lib.apply(&Edit::TrashGalleries(vec![g.clone()]), NOW).unwrap();
        std::fs::create_dir(images.join(&g)).unwrap();
        let restored = lib.apply(&trashed.undo, NOW).unwrap();
        let Edit::TrashGalleries(names) = &restored.undo else {
            panic!("{restored:?}")
        };
        assert_eq!(names.len(), 1);
        let back = names[0].clone();
        assert_ne!(back, g);
        assert!(images.join(&back).is_dir());
        let redo = lib.apply(&restored.undo, NOW).unwrap();
        assert_eq!(redo.done, 1);
        assert!(!images.join(&back).exists());
        assert!(images.join(&g).is_dir(), "the folder made meanwhile is left alone");
        let Edit::RestoreGalleries(entries) = &redo.undo else {
            panic!("{redo:?}")
        };
        assert!(entries[0].ends_with(&format!("-{back}")), "{entries:?}");
    }
}

#[test]
fn undo_after_change_skips() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = three_pictures(&lib);
        let aside = lib
            .apply(&Edit::SetAside(vec![(g.clone(), files[0].clone())]), NOW)
            .unwrap();
        // purged meanwhile (30 days later)
        let report = lib.purge(NOW + 30 * DAY, &AtomicBool::new(false));
        assert!(report.pictures >= 1, "{report:?}");
        let undone = lib.apply(&aside.undo, NOW + 30 * DAY).unwrap();
        assert_eq!((undone.done, undone.skipped), (0, 1));
        assert_eq!(undone.undo, Edit::SetAside(Vec::new()));
        assert!(undone.undo.is_empty());

        // a trashed gallery purged meanwhile: the same
        let trashed = lib.apply(&Edit::TrashGalleries(vec![g.clone()]), NOW).unwrap();
        lib.purge(NOW + 30 * DAY, &AtomicBool::new(false));
        let undone = lib.apply(&trashed.undo, NOW + 30 * DAY).unwrap();
        assert_eq!((undone.done, undone.skipped), (0, 1));
        assert_eq!(undone.undo, Edit::TrashGalleries(Vec::new()));
    }
}

#[test]
fn stars_undo_only_changed() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = three_pictures(&lib);
        lib.apply(
            &Edit::Stars(files.iter().map(|f| (g.clone(), f.clone(), false)).collect()),
            NOW,
        )
        .unwrap();
        lib.set_starred(&g, &files[1], true).unwrap();
        let applied = lib
            .apply(
                &Edit::Stars(files.iter().map(|f| (g.clone(), f.clone(), true)).collect()),
                NOW,
            )
            .unwrap();
        assert_eq!((applied.done, applied.skipped), (2, 1));
        assert_eq!(
            applied.undo,
            Edit::Stars(vec![
                (g.clone(), files[0].clone(), false),
                (g.clone(), files[2].clone(), false)
            ])
        );
        assert!(lib.pictures(&g).unwrap().iter().take(3).all(|p| p.starred));
        lib.apply(&applied.undo, NOW).unwrap();
        let starred: Vec<bool> = lib.pictures(&g).unwrap().iter().take(3).map(|p| p.starred).collect();
        assert_eq!(starred, vec![false, true, false]);
    }
}

#[test]
fn restore_when_live_copy_came_back_skips() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = three_pictures(&lib);
        let aside = lib
            .apply(&Edit::SetAside(vec![(g.clone(), files[0].clone())]), NOW)
            .unwrap();
        // downloaded again meanwhile: the live copy is back
        let dir = lib.paths().images_dir.join(&g);
        std::fs::copy(dir.join(format!("{}.deleted", files[0])), dir.join(&files[0])).unwrap();
        let undone = lib.apply(&aside.undo, NOW).unwrap();
        assert_eq!(
            (undone.done, undone.skipped, undone.already),
            (0, 1, 1),
            "skipped as still in the Trash"
        );
        assert_eq!(undone.undo, Edit::SetAside(Vec::new()), "nothing to redo");
        let batch = lib.apply(&Edit::Batch(vec![aside.undo.clone()]), NOW).unwrap();
        assert_eq!((batch.done, batch.already), (0, 1), "a batch adds its parts' up");
        assert!(undone.stopped.is_none());
        assert!(
            dir.join(format!("{}.deleted", files[0])).is_file(),
            "the set-aside copy is left alone"
        );
    }
}

#[test]
fn batch_stopped_early_says_why() {
    let (_d, _data, lib) = fixture(Some(K1));
    let mut galleries: Vec<String> = lib
        .galleries()
        .unwrap()
        .into_iter()
        .filter(|g| g.count >= 1)
        .map(|g| g.name)
        .collect();
    galleries.sort();
    let (a, b) = (galleries[0].clone(), galleries[1].clone());
    let first = |g: &str| lib.pictures(g).unwrap()[0].file.clone();
    let (fa, fb) = (first(&a), first(&b));
    // the second gallery's starred.json won't open (sealed with another key, or damaged)
    let starred = lib.paths().images_dir.join(&b).join("starred.json");
    let other = Key::parse("AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
    mezzotint_core::stored::write_stored(&starred, b"[]", Some(&other)).unwrap();
    let edit = Edit::Stars(vec![(a.clone(), fa.clone(), true), (b.clone(), fb.clone(), true)]);
    let applied = lib.apply(&edit, NOW).unwrap();
    assert_eq!((applied.done, applied.skipped), (1, 1));
    assert!(applied.stopped.is_some(), "{applied:?}");
    assert_eq!(
        applied.undo,
        Edit::Stars(vec![(a, fa, false)]),
        "what was done is still undoable"
    );
}

/// A set-aside over many galleries moves them all at once (`move_many`): one whose rows won't refresh (its
/// starred.json won't open) stops nothing else, and the undo holds every picture moved.
#[test]
fn set_aside_across_galleries_moves_every_one() {
    let (_d, _data, lib) = fixture(Some(K1));
    let mut galleries: Vec<String> = lib
        .galleries()
        .unwrap()
        .into_iter()
        .filter(|g| g.count >= 1)
        .map(|g| g.name)
        .collect();
    galleries.sort();
    assert!(galleries.len() >= 2, "{galleries:?}");
    let items: Vec<(String, String)> = galleries
        .iter()
        .map(|g| (g.clone(), lib.pictures(g).unwrap()[0].file.clone()))
        .collect();
    let starred = lib.paths().images_dir.join(&galleries[0]).join("starred.json");
    let other = Key::parse("AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
    mezzotint_core::stored::write_stored(&starred, b"[]", Some(&other)).unwrap();
    let applied = lib.apply(&Edit::SetAside(items.clone()), NOW).unwrap();
    assert_eq!(applied.done, items.len(), "{applied:?}");
    assert!(
        applied.stopped.is_some(),
        "the gallery that wouldn't refresh is told: {applied:?}"
    );
    assert_eq!(applied.undo, Edit::Restore(items.clone()));
    for (g, f) in &items {
        assert!(
            lib.paths().images_dir.join(g).join(format!("{f}.deleted")).is_file(),
            "{g}/{f}"
        );
    }
}

/// A small PNG, `seed` making each one different.
fn png(seed: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(16, 12, |x, y| {
        image::Rgb([seed, u8::try_from(x * 9).unwrap(), u8::try_from(y * 7).unwrap()])
    });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[test]
fn add_pictures_undo_is_set_aside() {
    use mezzotint_core::edits::PictureBytes;
    for k in [None, Some(K1)] {
        let (_d, data, lib) = fixture(k);
        let g = lib.galleries().unwrap()[0].name.clone();
        let before = lib.pictures(&g).unwrap().len();
        let edit = Edit::AddPictures {
            gallery: g.clone(),
            pictures: vec![
                PictureBytes::new(png(1)),
                PictureBytes::new(b"not a picture".to_vec()),
                PictureBytes::new(png(2)),
            ],
            after: None,
        };
        let a = lib.apply(&edit, NOW).unwrap();
        assert_eq!((a.done, a.skipped), (2, 1), "the non-picture is left out");
        let Edit::SetAside(added) = &a.undo else {
            panic!("the undo sets aside: {:?}", a.undo)
        };
        assert_eq!(added.len(), 2);
        let pictures = lib.pictures(&g).unwrap();
        assert_eq!(pictures.len(), before + 2);
        for (_, f) in added {
            let path = data.join("images").join(&g).join(f);
            assert_eq!(
                mezzotint_core::sealed::is_sealed(&std::fs::read(&path).unwrap()),
                k.is_some(),
                "sealed with a key"
            );
            let p = pictures.iter().find(|p| &p.file == f).unwrap();
            assert_eq!(
                (p.width, p.height, p.src.as_deref()),
                (Some(16), Some(12), None),
                "no source"
            );
        }
        let meta: Value = read_stored_json(
            &data.join("images").join(&g).join("gallery.json"),
            key(k).as_ref(),
            Value::Null,
        )
        .unwrap();
        let files = meta["files"].as_array().unwrap();
        assert!(added.iter().all(|(_, f)| files.iter().any(|e| e["file"] == f.as_str())));
        let back = lib.apply(&a.undo, NOW).unwrap();
        assert_eq!(back.done, 2);
        assert_eq!(lib.pictures(&g).unwrap().len(), before, "undo sets them aside");
        for (_, f) in added {
            assert!(
                data.join("images").join(&g).join(format!("{f}.deleted")).is_file(),
                "never deleted"
            );
        }
        assert!(matches!(back.undo, Edit::Restore(_)), "redo restores them");
    }
}

/// Blur faces' copy: with a custom order it lands just after its original, and the undo puts the order back; with
/// none, no `order.json` is made.
#[test]
fn add_pictures_after_keeps_the_order() {
    use mezzotint_core::edits::PictureBytes;
    for k in [None, Some(K1)] {
        let (_d, data, lib) = fixture(k);
        let g = lib.galleries().unwrap()[0].name.clone();
        let order_file = data.join("images").join(&g).join("order.json");
        let files: Vec<String> = lib.pictures(&g).unwrap().into_iter().map(|p| p.file).collect();
        assert!(files.len() >= 2, "the fixture gallery has two pictures");
        let first = files[0].clone();
        let add = |seed| Edit::AddPictures {
            gallery: g.clone(),
            pictures: vec![PictureBytes::new(png(seed))],
            after: Some(first.clone()),
        };
        // no custom order: nothing written for it
        let a = lib.apply(&add(3), NOW).unwrap();
        assert!(matches!(a.undo, Edit::SetAside(_)), "{:?}", a.undo);
        assert!(!order_file.exists());
        lib.apply(&a.undo, NOW).unwrap();
        // a custom order, the first picture last: the copy goes right after it
        let mut custom: Vec<String> = files.iter().skip(1).cloned().collect();
        custom.push(first.clone());
        lib.apply(&Edit::Order(g.clone(), custom.clone()), NOW).unwrap();
        let a = lib.apply(&add(4), NOW).unwrap();
        let shown: Vec<String> = lib.pictures(&g).unwrap().into_iter().map(|p| p.file).collect();
        let at = shown.iter().position(|f| f == &first).unwrap();
        assert_eq!(shown.len(), at + 2, "the copy is the one after the original: {shown:?}");
        lib.apply(&a.undo, NOW).unwrap();
        let back: Vec<String> = lib.pictures(&g).unwrap().into_iter().map(|p| p.file).collect();
        assert_eq!(back, custom, "the undo puts the order back");
    }
}

#[test]
fn imported_undo_trashes() {
    use mezzotint_core::edits::PictureBytes;
    for k in [None, Some(K1)] {
        let (_d, data, lib) = fixture(k);
        let before = lib.galleries().unwrap().len();
        let edit = Edit::Imported {
            title: "  From a plugin ".into(),
            tags: vec!["imported".into()],
            pictures: vec![PictureBytes::new(png(3)), PictureBytes::new(png(4))],
        };
        let a = lib.apply(&edit, NOW).unwrap();
        assert_eq!(a.done, 1);
        let Edit::TrashGalleries(made) = &a.undo else {
            panic!("the undo trashes it: {:?}", a.undo)
        };
        let g = lib
            .galleries()
            .unwrap()
            .into_iter()
            .find(|g| g.name == made[0])
            .unwrap();
        assert_eq!(
            (g.title.as_str(), g.count, g.tags.clone()),
            ("From a plugin", 2, vec!["imported".to_string()])
        );
        assert_eq!(lib.galleries().unwrap().len(), before + 1);
        lib.apply(&a.undo, NOW).unwrap();
        assert_eq!(lib.galleries().unwrap().len(), before, "undo trashes it");
        assert!(
            sorted_names(&data.join("images/.trash"), |n| n.ends_with(&made[0])).len() == 1,
            "in the Trash"
        );

        // nothing that is a picture: nothing made
        let none = Edit::Imported {
            title: "Empty".into(),
            tags: Vec::new(),
            pictures: vec![PictureBytes::new(b"x".to_vec())],
        };
        let a = lib.apply(&none, NOW).unwrap();
        assert_eq!((a.done, a.undo.clone()), (0, Edit::TrashGalleries(Vec::new())));
        assert_eq!(lib.galleries().unwrap().len(), before);
        // a blank title is refused before anything
        let blank = Edit::Imported {
            title: " ".into(),
            tags: Vec::new(),
            pictures: Vec::new(),
        };
        assert!(lib.apply(&blank, NOW).is_err());
    }
}

#[test]
fn picture_bytes_debug_shows_no_content() {
    let b = mezzotint_core::edits::PictureBytes::new(b"secret".to_vec());
    assert_eq!(format!("{b:?}"), "PictureBytes(6 bytes)");
}

//! The trash on the fixture libraries, plain and keyed: setting pictures aside and back, galleries to `.trash` and
//! back, the list, and the purge (what it may delete and what it must leave).
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::sealed::{is_sealed, seal};
use mezzotint_core::stored::read_stored;
use mezzotint_core::thumbs::Size;
use mezzotint_core::trash::{FLOOR_MS, KEEP_DAYS, PurgeReport, TrashPick};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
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

/// A gallery with at least two pictures, and its first two.
fn two_pictures(lib: &OpenLibrary) -> (String, Vec<String>) {
    let g = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.count >= 2)
        .unwrap()
        .name;
    let files = lib.pictures(&g).unwrap().into_iter().take(2).map(|p| p.file).collect();
    (g, files)
}

fn record(dir: &Path, k: Option<&str>) -> serde_json::Map<String, Value> {
    let raw = std::fs::read(dir.join("deleted.json")).unwrap();
    assert_eq!(is_sealed(&raw), k.is_some(), "sealed with a key");
    serde_json::from_slice::<Value>(&read_stored(&dir.join("deleted.json"), key(k).as_ref()).unwrap())
        .unwrap()
        .as_object()
        .unwrap()
        .clone()
}

fn listed(lib: &OpenLibrary, g: &str) -> Vec<String> {
    lib.pictures(g).unwrap().into_iter().map(|p| p.file).collect()
}

#[test]
fn set_aside_and_restore() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = two_pictures(&lib);
        let dir = lib.paths().images_dir.join(&g);
        let mut asked = files.clone();
        asked.push("000000000000.png".into()); // not there: skipped
        assert_eq!(lib.set_aside(&g, &asked, NOW).unwrap(), files);
        let now = listed(&lib, &g);
        assert!(files.iter().all(|f| !now.contains(f)), "{now:?}");
        let rec = record(&dir, k);
        for f in &files {
            assert_eq!(rec[f].as_u64(), Some(NOW), "{f}");
            assert!(dir.join(format!("{f}.deleted")).is_file());
        }
        let trash = lib.trash().unwrap();
        for f in &files {
            assert!(
                trash
                    .pictures
                    .iter()
                    .any(|p| p.gallery == g && p.file == *f && p.at_ms == Some(NOW))
            );
        }

        assert_eq!(lib.restore(&g, &asked).unwrap(), files);
        let now = listed(&lib, &g);
        assert!(files.iter().all(|f| now.contains(f)), "{now:?}");
        let rec = record(&dir, k);
        assert!(files.iter().all(|f| !rec.contains_key(f)), "{rec:?}");
        assert!(files.iter().all(|f| !dir.join(format!("{f}.deleted")).exists()));
    }
}

#[test]
fn bad_names_touch_nothing() {
    let (_d, _data, lib) = fixture(None);
    let (g, files) = two_pictures(&lib);
    let bad = vec![files[0].clone(), "../x.png".into()];
    assert!(matches!(lib.set_aside(&g, &bad, NOW), Err(LibraryError::BadName(_))));
    assert!(matches!(
        lib.set_aside("../g", &files, NOW),
        Err(LibraryError::BadName(_))
    ));
    assert!(matches!(
        lib.restore_gallery("../1700000000000-x"),
        Err(LibraryError::BadName(_))
    ));
    assert!(matches!(
        lib.trash_gallery("Not_A_Gallery", NOW),
        Err(LibraryError::BadName(_))
    ));
    assert_eq!(listed(&lib, &g).len(), lib.pictures(&g).unwrap().len());
    assert!(lib.paths().images_dir.join(&g).join(&files[0]).is_file());
}

#[test]
fn restore_never_overwrites() {
    let (_d, _data, lib) = fixture(None);
    let (g, files) = two_pictures(&lib);
    let dir = lib.paths().images_dir.join(&g);
    let f = &files[0];
    lib.set_aside(&g, std::slice::from_ref(f), NOW).unwrap();
    let aside = std::fs::read(dir.join(format!("{f}.deleted"))).unwrap();
    std::fs::write(dir.join(f), b"live again").unwrap();
    assert_eq!(lib.restore(&g, std::slice::from_ref(f)).unwrap(), vec![f.clone()]);
    assert_eq!(std::fs::read(dir.join(f)).unwrap(), b"live again");
    assert_eq!(std::fs::read(dir.join(format!("{f}.deleted"))).unwrap(), aside);
    assert_eq!(record(&dir, None)[f].as_u64(), Some(NOW));
}

#[test]
fn trash_and_restore_gallery() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let g = lib.galleries().unwrap().into_iter().find(|g| g.count >= 2).unwrap();
        let images = lib.paths().images_dir.clone();

        let entry = lib.trash_gallery(&g.name, NOW).unwrap();
        assert_eq!(entry, format!("{NOW}-{}", g.name));
        assert!(!images.join(&g.name).exists() && images.join(".trash").join(&entry).is_dir());
        assert!(lib.galleries().unwrap().iter().all(|x| x.name != g.name));
        let t = lib.trash().unwrap();
        let row = t.galleries.iter().find(|t| t.dir == entry).unwrap();
        assert_eq!(
            (row.name.as_str(), row.title.as_str(), row.at_ms),
            (g.name.as_str(), g.title.as_str(), NOW)
        );
        assert!(row.count >= 2);
        assert_eq!(t.galleries[0].dir, entry, "newest first");

        // the same name again in the same ms: the entry's ms is bumped
        std::fs::create_dir(images.join(&g.name)).unwrap();
        let second = lib.trash_gallery(&g.name, NOW).unwrap();
        assert_eq!(second, format!("{}-{}", NOW + 1, g.name));

        // its name taken meanwhile: a free one, the title inside unchanged
        std::fs::create_dir(images.join(&g.name)).unwrap();
        let back = lib.restore_gallery(&entry).unwrap();
        assert_ne!(back, g.name);
        if k.is_some() {
            assert_eq!(back.len(), 10);
            assert!(back.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
        } else {
            assert_eq!(back, format!("{}-2", g.name));
        }
        let now = lib.galleries().unwrap().into_iter().find(|x| x.name == back).unwrap();
        assert_eq!((now.title, now.count), (g.title.clone(), g.count));
        assert!(!images.join(".trash").join(&entry).exists());

        // free again: back under its own name
        std::fs::remove_dir(images.join(&g.name)).unwrap();
        assert_eq!(lib.restore_gallery(&second).unwrap(), g.name);
        assert!(matches!(lib.restore_gallery(&second), Err(LibraryError::Io(_))), "gone");
    }
}

#[test]
fn trash_refuses_unplugged() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library("plain", &data);
    let custom = d.path().join("drive");
    std::fs::rename(data.join("images"), &custom).unwrap();
    let env_custom = custom.clone();
    let env = move |k: &str| (k == "MEZZOTINT_IMAGES_DIR").then(|| env_custom.to_string_lossy().into_owned());
    let lib = OpenLibrary::open(data.clone(), &env, None).unwrap();
    lib.sync().unwrap();
    std::fs::rename(&custom, d.path().join("unplugged")).unwrap();
    assert!(matches!(
        lib.trash_gallery("alpha", NOW),
        Err(LibraryError::Unplugged(_))
    ));
    assert!(matches!(
        lib.restore_gallery("1700000000000-old"),
        Err(LibraryError::Unplugged(_))
    ));
    let pic = || vec!["e284a8d33b1a.png".to_string()];
    assert!(matches!(
        lib.set_aside("alpha", &pic(), NOW),
        Err(LibraryError::Unplugged(_))
    ));
    assert!(matches!(lib.restore("alpha", &pic()), Err(LibraryError::Unplugged(_))));
    assert!(!custom.exists(), "nothing made where the drive was");
    assert!(!data.join("images").exists());
}

#[test]
fn purge_only_shapes() {
    let (_d, data, lib) = fixture(None);
    let images = lib.paths().images_dir.clone();
    let alpha = images.join("alpha");
    let old = NOW - KEEP_DAYS * DAY;
    let fresh = NOW - DAY;
    // due, not yet due, and a file the shape doesn't match
    std::fs::write(alpha.join("aaaaaaaaaaaa.png.deleted"), b"due").unwrap();
    std::fs::write(alpha.join("bbbbbbbbbbbb.png.deleted"), b"fresh").unwrap();
    std::fs::write(alpha.join("notes.deleted"), b"keep").unwrap();
    // a time from a clock far in the past: no time known, so it gets one now
    std::fs::write(alpha.join("cccccccccccc.png.deleted"), b"wrong clock").unwrap();
    let rec = serde_json::json!({
        "aaaaaaaaaaaa.png": old, "bbbbbbbbbbbb.png": fresh, "notes": old, "e284a8d33b1a.png": old,
        "cccccccccccc.png": 1_000_000_000_000u64
    });
    std::fs::write(alpha.join("deleted.json"), rec.to_string()).unwrap();
    let trash = images.join(".trash");
    std::fs::create_dir_all(trash.join("junk")).unwrap();
    std::fs::create_dir_all(trash.join(format!("{fresh}-young"))).unwrap();
    std::fs::write(trash.join(format!("{old}-file")), b"a file, not a folder").unwrap();
    std::fs::create_dir_all(trash.join("1000000000000-ancient")).unwrap();
    let live = lib.pictures("alpha").unwrap();
    let thumbs: Vec<_> = walk(&data.join("thumbs"));

    let report = lib.purge(NOW, &AtomicBool::new(false));
    // the fixture's own e284a8d33b1a.png.deleted is due too, and its 1700000000000-old trash entry
    assert_eq!(
        report,
        PurgeReport {
            pictures: 2,
            galleries: 1,
            recorded: 2,
            skipped: 1
        }
    );
    assert!(!alpha.join("aaaaaaaaaaaa.png.deleted").exists());
    assert!(!alpha.join("e284a8d33b1a.png.deleted").exists());
    assert!(!trash.join("1700000000000-old").exists());
    assert!(alpha.join("bbbbbbbbbbbb.png.deleted").exists());
    assert!(alpha.join("notes.deleted").exists());
    assert!(trash.join("junk").is_dir());
    assert!(trash.join(format!("{fresh}-young")).is_dir());
    assert!(trash.join(format!("{old}-file")).is_file());
    assert!(
        trash.join(format!("{NOW}-ancient")).is_dir(),
        "a time before the floor is never due: it starts counting now"
    );
    assert!(alpha.join("cccccccccccc.png.deleted").is_file());
    assert_eq!(lib.pictures("alpha").unwrap().len(), live.len());
    for p in &live {
        assert!(alpha.join(&p.file).is_file());
    }
    assert_eq!(walk(&data.join("thumbs")), thumbs);
    let rec = record(&alpha, None);
    assert!(
        !rec.contains_key("aaaaaaaaaaaa.png") && rec.contains_key("bbbbbbbbbbbb.png"),
        "{rec:?}"
    );
    assert_eq!(rec["cccccccccccc.png"].as_u64(), Some(NOW));
}

#[test]
fn clock_in_the_past_floored() {
    let (_d, _data, lib) = fixture(None);
    let (g, files) = two_pictures(&lib);
    let dir = lib.paths().images_dir.join(&g);
    lib.set_aside(&g, &files[..1], 5).unwrap();
    assert_eq!(record(&dir, None)[&files[0]].as_u64(), Some(FLOOR_MS));
    let entry = lib.trash_gallery(&g, 5).unwrap();
    assert_eq!(entry, format!("{FLOOR_MS}-{g}"));
}

/// Set aside under a clock stuck before 2020, then opened with the clock right: nothing goes at once. The floored
/// picture record and `.trash` name start counting at the purge's time and go 30 days after it.
#[test]
fn floored_clock_never_purged_at_once() {
    let (_d, _data, lib) = fixture(None);
    let (g, files) = two_pictures(&lib);
    let images = lib.paths().images_dir.clone();
    let dir = images.join(&g);
    lib.set_aside(&g, &files[..1], 5).unwrap();
    let other = lib.galleries().unwrap().into_iter().find(|x| x.name != g).unwrap().name;
    let entry = lib.trash_gallery(&other, 5).unwrap();
    let stop = AtomicBool::new(false);

    let report = lib.purge(NOW, &stop);
    assert_eq!(report.pictures, 0, "{report:?}");
    assert!(dir.join(format!("{}.deleted", files[0])).is_file());
    assert_eq!(
        record(&dir, None)[&files[0]].as_u64(),
        Some(NOW),
        "the record starts counting now"
    );
    assert!(!images.join(".trash").join(&entry).exists());
    let renamed = images.join(".trash").join(format!("{NOW}-{other}"));
    assert!(renamed.is_dir(), "the .trash name starts counting now");

    // a second purge with the clock still wrong changes nothing
    let again = lib.purge(5, &stop);
    assert_eq!(again, PurgeReport::default());

    lib.purge(NOW + KEEP_DAYS * DAY, &stop);
    assert!(!renamed.exists());
    assert!(!dir.join(format!("{}.deleted", files[0])).exists());
}

/// A record whose file is already gone (a purge stopped partway, a file removed by hand) is dropped by the next purge,
/// in a gallery with nothing else set aside too.
#[test]
fn purge_prunes_records_without_files() {
    let (_d, _data, lib) = fixture(None);
    let (g, files) = two_pictures(&lib);
    let dir = lib.paths().images_dir.join(&g);
    lib.set_aside(&g, &files[..1], NOW).unwrap();
    std::fs::remove_file(dir.join(format!("{}.deleted", files[0]))).unwrap();
    assert!(record(&dir, None).contains_key(&files[0]));
    lib.purge(NOW + DAY, &AtomicBool::new(false));
    assert!(record(&dir, None).is_empty(), "{:?}", record(&dir, None));
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        out.push(e.path());
        if e.file_type().unwrap().is_dir() {
            out.extend(walk(&e.path()));
        }
    }
    out.sort();
    out
}

#[cfg(unix)]
#[test]
fn purge_no_symlinks() {
    let (d, _data, lib) = fixture(None);
    let images = lib.paths().images_dir.clone();
    let outside = d.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("precious.png"), b"keep").unwrap();
    let old = NOW - KEEP_DAYS * DAY;
    let link = images.join(".trash").join(format!("{old}-linked"));
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let alpha = images.join("alpha");
    std::os::unix::fs::symlink(outside.join("precious.png"), alpha.join("cccccccccccc.png.deleted")).unwrap();
    let rec = serde_json::json!({ "cccccccccccc.png": old });
    std::fs::write(alpha.join("deleted.json"), rec.to_string()).unwrap();

    let report = lib.purge(NOW, &AtomicBool::new(false));
    assert_eq!(report.skipped, 2, "{report:?}");
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert!(std::fs::symlink_metadata(alpha.join("cccccccccccc.png.deleted")).is_ok());
    assert_eq!(std::fs::read(outside.join("precious.png")).unwrap(), b"keep");
}

#[test]
fn purge_unrecorded_waits() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = two_pictures(&lib);
        let dir = lib.paths().images_dir.join(&g);
        let f = &files[0];
        std::fs::rename(dir.join(f), dir.join(format!("{f}.deleted"))).unwrap();
        let _ = std::fs::remove_file(dir.join("deleted.json"));
        let report = lib.purge(NOW, &AtomicBool::new(false));
        assert_eq!(report.recorded, 1, "{report:?}");
        assert!(dir.join(format!("{f}.deleted")).exists(), "not deleted");
        assert_eq!(record(&dir, k)[f].as_u64(), Some(NOW));
        // 30 days on, it goes
        let report = lib.purge(NOW + KEEP_DAYS * DAY, &AtomicBool::new(false));
        assert_eq!(report.pictures, 1, "{report:?}");
        assert!(!dir.join(format!("{f}.deleted")).exists());
    }
}

#[test]
fn purge_locked_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library("keyed", &data);
    assert!(matches!(
        OpenLibrary::open(data.clone(), &|_| None, None),
        Err(LibraryError::Locked(_))
    ));
    assert!(matches!(
        OpenLibrary::open(data.clone(), &|_| None, key(Some(K2))),
        Err(LibraryError::Locked(_))
    ));

    // a record that won't open (sealed under another key) is left alone, and so is what it would time
    let lib = OpenLibrary::open(data.clone(), &|_| None, key(Some(K1))).unwrap();
    lib.sync().unwrap();
    let (g, files) = two_pictures(&lib);
    let dir = lib.paths().images_dir.join(&g);
    let f = &files[0];
    std::fs::rename(dir.join(f), dir.join(format!("{f}.deleted"))).unwrap();
    let foreign = seal(
        serde_json::json!({ f.as_str(): 1u64 }).to_string().as_bytes(),
        key(Some(K2)).unwrap().content(),
    );
    std::fs::write(dir.join("deleted.json"), &foreign).unwrap();
    lib.purge(NOW, &AtomicBool::new(false));
    assert!(dir.join(format!("{f}.deleted")).exists());
    assert_eq!(std::fs::read(dir.join("deleted.json")).unwrap(), foreign);
    // setting aside next to it still renames, and leaves the record as it was
    assert_eq!(lib.set_aside(&g, &files[1..2], NOW).unwrap(), files[1..2]);
    assert_eq!(std::fs::read(dir.join("deleted.json")).unwrap(), foreign);
}

/// The purge leaves a tombstone (`{ "purged": ms }`, sealed with a key) for each picture gallery.json records, so
/// Repair never takes it for one lost on disk. Restore and the Trash list ignore tombstones, a later set-aside of
/// the same name replaces one, and the purge drops one whose picture is back or no longer recorded.
#[test]
fn purge_leaves_tombstones() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = two_pictures(&lib);
        let dir = lib.paths().images_dir.join(&g);
        lib.set_aside(&g, &files, NOW).unwrap();
        let later = NOW + KEEP_DAYS * DAY;
        assert!(lib.purge(later, &AtomicBool::new(false)).pictures >= 2);
        let rec = record(&dir, k);
        for f in &files {
            assert_eq!(rec[f], serde_json::json!({ "purged": later }), "{rec:?}");
            assert!(!dir.join(f).exists() && !dir.join(format!("{f}.deleted")).exists());
        }
        let purged = lib.purged(&g).unwrap();
        assert!(files.iter().all(|f| purged.contains(f)), "{purged:?}");
        assert!(
            lib.restore(&g, &files).unwrap().is_empty(),
            "a tombstone has nothing to restore"
        );
        assert!(
            !lib.trash().unwrap().pictures.iter().any(|p| p.gallery == g),
            "not on the Trash screen"
        );
        assert_eq!(record(&dir, k), rec, "restore leaves tombstones alone");
        // another picture's set-aside keeps them
        let other = "aaaaaaaaaaaa.png".to_string();
        std::fs::write(dir.join(&other), b"x").unwrap();
        lib.set_aside(&g, std::slice::from_ref(&other), later).unwrap();
        assert_eq!(record(&dir, k)[&files[0]], rec[&files[0]]);
        lib.restore(&g, std::slice::from_ref(&other)).unwrap();

        // a purge again keeps them; a live copy back (a download with the archive off) drops that one's
        lib.purge(later + DAY, &AtomicBool::new(false));
        assert!(files.iter().all(|f| record(&dir, k).contains_key(f)));
        std::fs::write(dir.join(&files[0]), b"back").unwrap();
        lib.purge(later + DAY, &AtomicBool::new(false));
        let rec = record(&dir, k);
        assert!(!rec.contains_key(&files[0]) && rec.contains_key(&files[1]), "{rec:?}");
        assert!(!lib.purged(&g).unwrap().contains(&files[0]));
    }
}

/// A tombstone whose picture gallery.json no longer records is dropped, so deleted.json never outgrows the gallery.
#[test]
fn tombstones_bounded_by_gallery_json() {
    let (_d, _data, lib) = fixture(None);
    let dir = lib.paths().images_dir.join("alpha");
    lib.set_aside("alpha", &["40a397f48f6b.png".into(), "ebd65cf2998e.jpg".into()], NOW)
        .unwrap();
    lib.purge(NOW + KEEP_DAYS * DAY, &AtomicBool::new(false));
    assert!(record(&dir, None).contains_key("40a397f48f6b.png"));
    let meta = std::fs::read_to_string(dir.join("gallery.json"))
        .unwrap()
        .replace("40a397f48f6b.png", "000000000000.png");
    std::fs::write(dir.join("gallery.json"), meta).unwrap();
    lib.purge(NOW + KEEP_DAYS * DAY + 1, &AtomicBool::new(false));
    let rec = record(&dir, None);
    assert!(!rec.contains_key("40a397f48f6b.png"), "{rec:?}");
    assert!(rec.contains_key("ebd65cf2998e.jpg"), "{rec:?}");
}

/// Trash a gallery, restore it, then undo both: the restore's undo trashes it again under a newer entry, and the
/// trash's undo, which names the first entry, still brings it back (found by the model-based tests, M32: it stayed
/// in the Trash). A gallery of that name already back isn't restored twice.
#[test]
fn undo_of_trash_after_a_retrash() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let g = lib.galleries().unwrap()[0].name.clone();
        let trashed = lib
            .apply(&Edit::TrashGalleries(vec![g.clone()]), 1_800_000_000_000)
            .unwrap();
        let restored = lib.apply(&trashed.undo, 1_800_000_000_001).unwrap();
        // the restore's undo: into the Trash again, a newer entry
        lib.apply(&restored.undo, 1_800_000_000_002).unwrap();
        assert!(!lib.galleries().unwrap().iter().any(|s| s.name == g));
        // the trash's undo names the first entry, gone now
        let back = lib.apply(&trashed.undo, 1_800_000_000_003).unwrap();
        assert_eq!(back.done, 1, "{:?}", back.stopped);
        assert!(
            lib.galleries().unwrap().iter().any(|s| s.name == g),
            "back from the newer entry"
        );
        assert_eq!(back.undo, Edit::TrashGalleries(vec![g.clone()]));
        // again, with the gallery live: nothing more to restore
        let twice = lib.apply(&trashed.undo, 1_800_000_000_004).unwrap();
        assert_eq!(twice.done, 0);
        assert_eq!(lib.galleries().unwrap().iter().filter(|s| s.name == g).count(), 1);
    }
}

/// Delete now (ADR 0029) takes exactly what was chosen, at once, whatever its age: a chosen picture leaves the purge's
/// tombstone (so Repair never fetches it again), a chosen gallery entry goes whole, and everything else in the Trash
/// stays as it was. Plain and keyed alike.
#[test]
fn delete_now_takes_only_the_chosen() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = two_pictures(&lib);
        let dir = lib.paths().images_dir.join(&g);
        lib.set_aside(&g, &files, NOW).unwrap();
        let others: Vec<String> = lib
            .galleries()
            .unwrap()
            .into_iter()
            .map(|x| x.name)
            .filter(|n| *n != g)
            .take(2)
            .collect();
        assert_eq!(others.len(), 2, "the fixture has three galleries");
        let gone = lib.trash_gallery(&others[0], NOW).unwrap();
        let kept = lib.trash_gallery(&others[1], NOW).unwrap();
        let trash = lib.paths().images_dir.join(".trash");

        let pick = TrashPick {
            galleries: vec![gone.clone()],
            pictures: vec![(g.clone(), files[0].clone())],
        };
        let later = NOW + 1000;
        let report = lib.delete_now(&pick, later).unwrap();
        assert_eq!(
            report,
            PurgeReport {
                pictures: 1,
                galleries: 1,
                ..PurgeReport::default()
            }
        );
        assert!(!dir.join(format!("{}.deleted", files[0])).exists() && !dir.join(&files[0]).exists());
        assert!(dir.join(format!("{}.deleted", files[1])).is_file(), "not chosen");
        let rec = record(&dir, k);
        assert_eq!(rec[&files[0]], serde_json::json!({ "purged": later }));
        assert_eq!(rec[&files[1]].as_u64(), Some(NOW), "its time kept");
        assert!(lib.purged(&g).unwrap().contains(&files[0]), "Repair sees the tombstone");
        assert!(!trash.join(&gone).exists() && trash.join(&kept).is_dir());
        assert!(
            std::fs::read_dir(&trash)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().starts_with(".purging-")),
            "nothing half removed"
        );
        let list = lib.trash().unwrap();
        let dirs: Vec<&str> = list.galleries.iter().map(|x| x.dir.as_str()).collect();
        assert!(
            dirs.contains(&kept.as_str()) && !dirs.contains(&gone.as_str()),
            "{dirs:?}"
        );
        let pictures: Vec<&str> = list.pictures.iter().map(|p| p.file.as_str()).collect();
        assert!(pictures.contains(&files[1].as_str()) && !pictures.contains(&files[0].as_str()));

        // Empty the Trash: what the list shows, and then nothing is left
        let report = lib.delete_now(&list.pick_all(), later).unwrap();
        assert_eq!(
            (report.pictures, report.galleries, report.skipped),
            (list.pictures.len(), list.galleries.len(), 0)
        );
        let list = lib.trash().unwrap();
        assert!(list.galleries.is_empty() && list.pictures.is_empty());
        // asked again (a second click, a stale list): nothing there, nothing done
        assert_eq!(lib.delete_now(&pick, later).unwrap(), PurgeReport::default());
    }
}

/// A name that isn't a Trash entry or a picture is refused before anything changes.
#[test]
fn delete_now_bad_names_touch_nothing() {
    let (_d, data, lib) = fixture(None);
    let (g, files) = two_pictures(&lib);
    lib.set_aside(&g, &files, NOW).unwrap();
    let before = walk(&data);
    for pick in [
        TrashPick {
            galleries: vec!["../alpha".into()],
            ..TrashPick::default()
        },
        TrashPick {
            galleries: vec![format!("{NOW}-..")],
            ..TrashPick::default()
        },
        TrashPick {
            pictures: vec![(g.clone(), "../gallery.json".into())],
            ..TrashPick::default()
        },
        TrashPick {
            pictures: vec![("..".into(), files[0].clone())],
            ..TrashPick::default()
        },
    ] {
        assert!(
            matches!(lib.delete_now(&pick, NOW), Err(LibraryError::BadName(_))),
            "{pick:?}"
        );
    }
    assert_eq!(walk(&data), before);
}

/// While a conversion's journal exists Delete now removes nothing.
#[test]
fn delete_now_refused_while_converting() {
    let (_d, data, lib) = fixture(None);
    let (g, files) = two_pictures(&lib);
    lib.set_aside(&g, &files, NOW).unwrap();
    std::fs::write(mezzotint_core::convert::journal_path(&data), b"{}").unwrap();
    let before = walk(&data);
    let pick = lib.trash().unwrap().pick_all();
    assert!(matches!(lib.delete_now(&pick, NOW), Err(LibraryError::Converting)));
    assert_eq!(walk(&data), before);
}

/// A link anywhere in a chosen entry refuses that entry whole (nothing in it removed, nothing it points at touched);
/// a set-aside picture that is a link is left too. What else was chosen still goes.
#[cfg(unix)]
#[test]
fn delete_now_refuses_links() {
    let (d, _data, lib) = fixture(None);
    let images = lib.paths().images_dir.clone();
    let outside = d.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("precious.png"), b"keep").unwrap();
    let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    let linked = lib.trash_gallery(&names[0], NOW).unwrap();
    let plain = lib.trash_gallery(&names[1], NOW).unwrap();
    let entry = images.join(".trash").join(&linked);
    std::fs::create_dir(entry.join("sub")).unwrap();
    std::os::unix::fs::symlink(&outside, entry.join("sub/away")).unwrap();
    let before = walk(&entry);
    let live = &names[2];
    std::os::unix::fs::symlink(
        outside.join("precious.png"),
        images.join(live).join("cccccccccccc.png.deleted"),
    )
    .unwrap();

    let pick = TrashPick {
        galleries: vec![linked.clone(), plain.clone()],
        pictures: vec![(live.clone(), "cccccccccccc.png".into())],
    };
    let report = lib.delete_now(&pick, NOW).unwrap();
    assert_eq!((report.galleries, report.skipped), (1, 2), "{report:?}");
    assert_eq!(walk(&entry), before, "the linked entry is whole");
    assert!(!images.join(".trash").join(&plain).exists());
    assert!(
        std::fs::symlink_metadata(images.join(live).join("cccccccccccc.png.deleted"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read(outside.join("precious.png")).unwrap(), b"keep");
}

/// Every file under the thumbnails folder.
fn thumbs(data: &Path) -> Vec<PathBuf> {
    walk(&data.join("thumbs")).into_iter().filter(|p| p.is_file()).collect()
}

/// What is deleted for good takes its thumbnails with it, plain and keyed, by Delete now and by the purge; the Trash
/// keeps them (it shows them, and a restore has them back).
#[test]
fn deleted_for_good_takes_thumbnails() {
    for k in [None, Some(K1)] {
        for now in [true, false] {
            let (_d, data, lib) = fixture(k);
            let (g, files) = two_pictures(&lib);
            for f in &files {
                for size in [Size::Normal, Size::Double, Size::Lqip] {
                    lib.thumbnail(&g, f, size).unwrap();
                }
            }
            let remove = |pick: TrashPick| {
                if now {
                    lib.delete_now(&pick, NOW).unwrap();
                } else {
                    lib.purge(NOW + (KEEP_DAYS + 1) * DAY, &AtomicBool::new(false));
                }
            };
            // one picture
            lib.set_aside(&g, &files[..1], NOW).unwrap();
            assert!(lib.has_thumbnail(&g, &files[0], Size::Normal), "kept in the Trash");
            remove(TrashPick {
                pictures: vec![(g.clone(), files[0].clone())],
                ..TrashPick::default()
            });
            for size in [Size::Normal, Size::Double, Size::Lqip] {
                assert!(!lib.has_thumbnail(&g, &files[0], size), "{size:?} of a deleted picture");
                assert!(lib.has_thumbnail(&g, &files[1], size), "the other picture's stays");
            }
            // the gallery
            let entry = lib.trash_gallery(&g, NOW).unwrap();
            assert!(data.join("thumbs").join(&g).is_dir(), "kept in the Trash");
            remove(TrashPick {
                galleries: vec![entry],
                ..TrashPick::default()
            });
            assert!(!data.join("thumbs").join(&g).exists(), "key {k:?}, now {now}");
        }
    }
}

/// The purge clears the thumbnails an older Mezzotint left of galleries long gone, and nothing else: a live gallery's, a
/// trashed one's, a file that isn't a thumbnail, and everything while the galleries folder is gone.
#[test]
fn purge_sweeps_orphan_thumbnails() {
    let (_d, data, lib) = fixture(Some(K1));
    let (g, files) = two_pictures(&lib);
    lib.thumbnail(&g, &files[0], Size::Normal).unwrap();
    let put = |rel: &str| {
        let p = data.join("thumbs").join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    };
    put("longgone00/0123456789ab.webp");
    put("longgone00/0123456789ab@lqip.webp");
    put("mixed00000/0123456789ab.webp");
    put("mixed00000/notes.txt");
    let images = data.join("images");
    let away = data.join("away");
    std::fs::rename(&images, &away).unwrap();
    let before = thumbs(&data);
    lib.purge(NOW, &AtomicBool::new(false));
    assert_eq!(thumbs(&data), before, "no galleries folder: nothing is an orphan");
    std::fs::rename(&away, &images).unwrap();
    lib.trash_gallery(&g, NOW).unwrap();
    lib.purge(NOW, &AtomicBool::new(false));
    assert!(!data.join("thumbs/longgone00").exists());
    assert!(data.join("thumbs/mixed00000/notes.txt").exists());
    assert!(!data.join("thumbs/mixed00000/0123456789ab.webp").exists());
    assert!(lib.has_thumbnail(&g, &files[0], Size::Normal), "in the Trash: kept");
}

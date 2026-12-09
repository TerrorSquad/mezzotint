//! Importing a folder (ADR 0016): the folder and its direct subfolders become galleries, pictures copied in through
//! the download's store path, duplicates skipped, the source untouched by a Copy, and a Move removing only originals
//! whose copy read back as itself.
#![allow(clippy::unwrap_used, clippy::case_sensitive_file_extension_comparisons)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use stillroom_core::edits::Edit;
use stillroom_core::import::{Mode, plan_import};
use stillroom_core::key::{Key, content_id};
use stillroom_core::library::OpenLibrary;
use stillroom_core::sealed::is_sealed;
use stillroom_core::stored::read_stored;
use stillroom_core::verify::Progress;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const NOW: u64 = 1_800_000_000_000;

fn no_env(_: &str) -> Option<String> {
    None
}

/// A small PNG of its own colour.
fn png(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(9, 7, image::Rgb([shade, 255 - shade, 40]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// An empty library (sealed under K1 when `keyed`), opened.
fn empty_library(root: &Path, keyed: bool) -> (PathBuf, OpenLibrary) {
    let data = root.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let key = keyed.then(|| Key::parse(K1).unwrap());
    if let Some(k) = &key {
        std::fs::write(data.join("key-check"), k.sealed_check()).unwrap();
    }
    let lib = OpenLibrary::open(data.clone(), &no_env, key).unwrap();
    (data, lib)
}

/// `<root>/Holiday`: two pictures and a note, `Day one` with one picture, `Day two` with two, `notes` with only
/// text, and `Day one/deeper` with a picture (one level only).
fn source(root: &Path) -> PathBuf {
    let src = root.join("Holiday");
    for d in ["Day one/deeper", "Day two", "notes"] {
        std::fs::create_dir_all(src.join(d)).unwrap();
    }
    std::fs::write(src.join("a.png"), png(10)).unwrap();
    std::fs::write(src.join("b.PNG"), png(20)).unwrap();
    std::fs::write(src.join("readme.txt"), "hello").unwrap();
    std::fs::write(src.join("Day one/c.png"), png(30)).unwrap();
    std::fs::write(src.join("Day one/deeper/d.png"), png(40)).unwrap();
    std::fs::write(src.join("Day two/e.png"), png(50)).unwrap();
    std::fs::write(src.join("Day two/f.png"), png(60)).unwrap();
    std::fs::write(src.join("notes/list.txt"), "x").unwrap();
    src
}

/// Every file under `dir` with its bytes and time.
fn tree(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>, std::time::SystemTime)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::path);
    for e in entries {
        let m = std::fs::symlink_metadata(e.path()).unwrap();
        if m.is_dir() {
            tree(&e.path(), out);
        } else if m.is_file() {
            out.push((e.path(), std::fs::read(e.path()).unwrap(), m.modified().unwrap()));
        }
    }
}

#[test]
fn plan_table() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let plan = plan_import(&src).unwrap();
    let rows: Vec<(&str, usize, usize)> = plan.iter().map(|g| (g.title.as_str(), g.pictures, g.skipped)).collect();
    assert_eq!(rows, [("Holiday", 2, 1), ("Day one", 1, 0), ("Day two", 2, 0)]);
    assert_eq!(plan[0].bytes, (png(10).len() + png(20).len()) as u64);
    assert_eq!(plan[0].source, src);
}

#[cfg(unix)]
#[test]
fn no_symlinks_followed() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let outside = d.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("secret.png"), png(99)).unwrap();
    std::os::unix::fs::symlink(&outside, src.join("linked")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.png"), src.join("z.png")).unwrap();
    std::fs::write(src.join(".hidden.png"), png(98)).unwrap();
    let plan = plan_import(&src).unwrap();
    assert_eq!(plan.len(), 3, "no gallery for the linked folder: {plan:?}");
    assert_eq!(plan[0].pictures, 2, "the linked and hidden files are left out");
    assert_eq!(plan[0].skipped, 4, "the note, both links and the hidden file");
    let (_, lib) = empty_library(d.path(), false);
    let r = lib.import(&plan, Mode::Copy, &Progress::default()).unwrap();
    assert_eq!(r.imported, 5);
    let secret = content_id(&png(99), None);
    lib.sync().unwrap();
    for g in lib.galleries().unwrap() {
        assert!(
            lib.pictures(&g.name)
                .unwrap()
                .iter()
                .all(|p| !p.file.starts_with(&secret))
        );
    }
}

/// One file over the cap is refused. The cap is lowered for the test (`TEST_MAX_FILES`, test-hooks only) so it
/// doesn't make 100,000 files; `import_cap_is_100k` holds the real one.
#[test]
fn too_many_files_refused() {
    use std::sync::atomic::Ordering;
    const CAP: usize = 50;
    stillroom_core::import::TEST_MAX_FILES.store(CAP, Ordering::SeqCst);
    assert_eq!(stillroom_core::import::max_files(), CAP);
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("big");
    std::fs::create_dir(&src).unwrap();
    for i in 0..CAP {
        std::fs::File::create(src.join(i.to_string())).unwrap();
    }
    assert!(plan_import(&src).is_ok(), "exactly the cap is fine");
    std::fs::File::create(src.join(CAP.to_string())).unwrap();
    assert!(plan_import(&src).is_err());
    stillroom_core::import::TEST_MAX_FILES.store(0, Ordering::SeqCst);
}

/// The real cap, unchanged, and in force whenever the test seam isn't set.
#[test]
fn import_cap_is_100k() {
    assert_eq!(stillroom_core::import::MAX_FILES, 100_000);
    assert_eq!(stillroom_core::import::max_files(), 100_000);
}

fn import_copy(keyed: bool) {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    std::fs::write(src.join("clip.mp4"), b"not really a video, just its bytes").unwrap();
    let mut before = Vec::new();
    tree(&src, &mut before);
    let (data, lib) = empty_library(d.path(), keyed);
    let key = keyed.then(|| Key::parse(K1).unwrap());
    let plan = plan_import(&src).unwrap();
    let r = lib.import(&plan, Mode::Copy, &Progress::default()).unwrap();
    assert_eq!((r.made.len(), r.imported, r.duplicates, r.failed), (3, 6, 0, 0));
    let mut after = Vec::new();
    tree(&src, &mut after);
    assert_eq!(before, after, "the source is untouched");

    lib.sync().unwrap();
    let mut titles: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.title).collect();
    titles.sort();
    assert_eq!(titles, ["Day one", "Day two", "Holiday"]);
    for name in &r.made {
        assert_eq!(name.len() == 10, keyed, "{name}: an id with a key, else a slug");
        let dir = data.join("images").join(name);
        let meta: Value =
            serde_json::from_slice(&read_stored(&dir.join("gallery.json"), key.as_ref()).unwrap()).unwrap();
        let text = meta.to_string();
        assert!(
            !text.contains("Holiday/") && !text.contains(d.path().to_str().unwrap()),
            "no source path: {text}"
        );
        for f in meta["files"].as_array().unwrap() {
            let file = f["file"].as_str().unwrap();
            let raw = std::fs::read(dir.join(file)).unwrap();
            assert_eq!(is_sealed(&raw), keyed, "{file}");
            let opened = read_stored(&dir.join(file), key.as_ref()).unwrap();
            assert!(
                file.starts_with(&content_id(&opened, key.as_ref())),
                "named by content id"
            );
            assert_eq!(f["bytes"].as_u64(), Some(opened.len() as u64));
            if file.ends_with(".png") {
                assert_eq!((f["width"].as_u64(), f["height"].as_u64()), (Some(9), Some(7)));
            }
        }
    }
    if !keyed {
        assert!(r.made.contains(&"holiday".to_string()) && r.made.contains(&"day-one".to_string()));
    }
}

#[test]
fn import_copy_plain() {
    import_copy(false);
}

#[test]
fn import_copy_keyed() {
    import_copy(true);
}

#[test]
fn import_skips_duplicates() {
    let d = tempfile::tempdir().unwrap();
    let (_, lib) = empty_library(d.path(), true);
    let first = d.path().join("first");
    std::fs::create_dir(&first).unwrap();
    std::fs::write(first.join("a.png"), png(1)).unwrap();
    lib.import(&plan_import(&first).unwrap(), Mode::Copy, &Progress::default())
        .unwrap();

    let second = d.path().join("second");
    std::fs::create_dir(&second).unwrap();
    std::fs::write(second.join("again.png"), png(1)).unwrap();
    std::fs::write(second.join("b.png"), png(2)).unwrap();
    std::fs::write(second.join("b copy.png"), png(2)).unwrap();
    let r = lib
        .import(&plan_import(&second).unwrap(), Mode::Copy, &Progress::default())
        .unwrap();
    assert_eq!((r.imported, r.duplicates), (1, 2));
    assert_eq!(lib.pictures(&r.made[0]).unwrap().len(), 1);

    // nothing new at all: no empty gallery is left behind
    let r = lib
        .import(&plan_import(&second).unwrap(), Mode::Copy, &Progress::default())
        .unwrap();
    assert!(r.made.is_empty() && r.imported == 0);
}

#[test]
fn move_removes_after_readback() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let (_, lib) = empty_library(d.path(), true);
    let r = lib
        .import(&plan_import(&src).unwrap(), Mode::Move, &Progress::default())
        .unwrap();
    assert_eq!((r.imported, r.failed), (5, 0));
    for f in ["a.png", "b.PNG", "Day one/c.png", "Day two/e.png", "Day two/f.png"] {
        assert!(!src.join(f).exists(), "{f} moved");
    }
    for f in ["readme.txt", "notes/list.txt", "Day one/deeper/d.png"] {
        assert!(src.join(f).exists(), "{f} was never imported, so it stays");
    }
}

/// A Move removes no original before the whole gallery (its pictures, gallery.json and folder entries) is on the
/// disk: a failure before gallery.json leaves every original where it was.
#[test]
fn move_removes_only_after_the_gallery_is_saved() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let p = Progress::default();
    p.fail_before_meta.store(true, Ordering::SeqCst);
    let r = lib.import(&plan_import(&src).unwrap(), Mode::Move, &p).unwrap();
    assert!(r.error.is_some());
    assert_eq!(r.removed, 0);
    for f in ["a.png", "b.PNG", "Day one/c.png", "Day two/e.png", "Day two/f.png"] {
        assert!(src.join(f).exists(), "{f} kept");
    }
}

#[test]
fn move_keeps_failed() {
    let d = tempfile::tempdir().unwrap();
    let (_, lib) = empty_library(d.path(), false);
    let src = d.path().join("mixed");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("good.png"), png(5)).unwrap();
    std::fs::write(src.join("broken.jpg"), b"\xff\xd8 not a picture").unwrap();
    let r = lib
        .import(&plan_import(&src).unwrap(), Mode::Move, &Progress::default())
        .unwrap();
    assert_eq!((r.imported, r.failed), (1, 1));
    assert!(!src.join("good.png").exists());
    assert!(src.join("broken.jpg").exists(), "a file that doesn't decode stays");

    // a read-back that doesn't match: the original stays (the copy is in the library)
    let src = d.path().join("flaky");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("other.png"), png(6)).unwrap();
    let p = Progress::default();
    p.flip_read_back.store(true, Ordering::SeqCst);
    let r = lib.import(&plan_import(&src).unwrap(), Mode::Move, &p).unwrap();
    assert_eq!((r.imported, r.failed), (1, 1));
    assert!(src.join("other.png").exists(), "kept when the copy didn't read back");
}

#[test]
fn import_stops_between_files() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let p = Progress::default();
    p.stop.store(true, Ordering::SeqCst);
    let r = lib.import(&plan_import(&src).unwrap(), Mode::Move, &p).unwrap();
    assert!(r.made.is_empty() && r.imported == 0);
    assert!(src.join("a.png").exists());
}

#[test]
fn import_undo() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let (data, lib) = empty_library(d.path(), false);
    let r = lib
        .import(&plan_import(&src).unwrap(), Mode::Copy, &Progress::default())
        .unwrap();
    let a = lib.apply(&Edit::TrashGalleries(r.made.clone()), NOW).unwrap();
    assert_eq!(a.done, 3);
    for name in &r.made {
        assert!(!data.join("images").join(name).exists());
    }
    assert_eq!(lib.trash().unwrap().galleries.len(), 3);
}

/// A JPEG with an EXIF segment (where cameras put the place a photo was taken).
fn jpeg_with_exif() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(16, 16, image::Rgb([200, 30, 30]));
    let mut jpg = std::io::Cursor::new(Vec::new());
    img.write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
    let jpg = jpg.into_inner();
    let tiff: &[u8] = b"Exif\0\0II*\0\x08\0\0\0\0\0\0\0\0\0";
    let len = u16::try_from(tiff.len() + 2).unwrap().to_be_bytes();
    let mut out = jpg[..2].to_vec();
    out.extend_from_slice(&[0xff, 0xe1, len[0], len[1]]);
    out.extend_from_slice(tiff);
    out.extend_from_slice(&jpg[2..]);
    out
}

#[test]
fn import_strips_exif() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("camera");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("photo.jpeg"), jpeg_with_exif()).unwrap();
    let (data, lib) = empty_library(d.path(), false);
    let r = lib
        .import(&plan_import(&src).unwrap(), Mode::Copy, &Progress::default())
        .unwrap();
    assert_eq!(r.imported, 1);
    let p = lib.pictures(&r.made[0]).unwrap().remove(0);
    assert!(p.file.ends_with(".jpg"), "{}", p.file);
    let stored = std::fs::read(data.join("images").join(&r.made[0]).join(&p.file)).unwrap();
    assert!(!stored.windows(4).any(|w| w == b"Exif"), "the EXIF is taken out");
    assert!(
        std::fs::read(src.join("photo.jpeg"))
            .unwrap()
            .windows(4)
            .any(|w| w == b"Exif"),
        "the original keeps it"
    );
}

/// An AVIF (here, bytes standing for one with an EXIF block) can't have its EXIF taken out: it is left where it is,
/// counted on its own, and never stored.
#[test]
fn avif_left_out_for_its_exif() {
    let d = tempfile::tempdir().unwrap();
    let (data, lib) = empty_library(d.path(), false);
    let src = d.path().join("Mixed");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), png(10)).unwrap();
    let mut avif = b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf".to_vec();
    avif.extend_from_slice(b"Exif\0\0MM\0*GPS camera");
    std::fs::write(src.join("b.avif"), &avif).unwrap();
    let plan = plan_import(&src).unwrap();
    let r = lib.import(&plan, Mode::Move, &Progress::default()).unwrap();
    assert_eq!(
        (r.imported, r.exif_kept_out, r.failed, r.removed),
        (1, 1, 0, 1),
        "{r:?}"
    );
    assert!(
        src.join("b.avif").exists(),
        "the AVIF stays where it was, even on a Move"
    );
    let gallery = data.join("images").join(&r.made[0]);
    let stored: Vec<_> = std::fs::read_dir(gallery)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(
        stored.iter().all(|n| !n.to_string_lossy().ends_with(".avif")),
        "{stored:?}"
    );
}

/// A failure after the first gallery was made returns what was made with the error, so the window can say so and
/// undo it.
#[test]
#[cfg(unix)]
fn error_mid_import_keeps_the_report() {
    let d = tempfile::tempdir().unwrap();
    let (_, lib) = empty_library(d.path(), false);
    let src = source(d.path());
    let plan = plan_import(&src).unwrap();
    // the second folder becomes a link after the plan: refused, never followed
    let second = &plan[1].source;
    let moved = d.path().join("elsewhere");
    std::fs::rename(second, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, second).unwrap();
    let r = lib.import(&plan, Mode::Copy, &Progress::default()).unwrap();
    assert_eq!(r.made.len(), 1, "the first gallery is reported: {r:?}");
    assert!(r.error.is_some());
}

/// A FIFO put in place of a picture since the plan doesn't hang the import (left out like any non-file; one swapped in
/// between the listing and the open is refused by `open_nofollow`, non-blocking).
#[test]
#[cfg(unix)]
fn fifo_doesnt_hang() {
    let d = tempfile::tempdir().unwrap();
    let (_, lib) = empty_library(d.path(), false);
    let src = d.path().join("Pipe");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), png(10)).unwrap();
    std::fs::write(src.join("b.png"), png(20)).unwrap();
    let plan = plan_import(&src).unwrap();
    std::fs::remove_file(src.join("b.png")).unwrap();
    // the mkfifo tool: rustix has no mknodat on macOS
    let made = std::process::Command::new("mkfifo")
        .arg(src.join("b.png"))
        .status()
        .unwrap();
    assert!(made.success());
    let r = lib.import(&plan, Mode::Copy, &Progress::default()).unwrap();
    assert_eq!(r.imported, 1, "{r:?}");
}

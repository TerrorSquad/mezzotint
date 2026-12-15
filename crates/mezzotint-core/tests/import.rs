//! Importing a folder (ADR 0016): the folder and its direct subfolders become galleries, pictures copied in through
//! the download's store path, duplicates skipped, the source untouched by a Copy, and a Move removing only originals
//! whose copy read back as itself.
#![allow(
    clippy::unwrap_used,
    clippy::case_sensitive_file_extension_comparisons,
    clippy::many_single_char_names
)]

use mezzotint_core::edits::Edit;
use mezzotint_core::import::{Mode, plan_import};
use mezzotint_core::key::{Key, content_id};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::stored::read_stored;
use mezzotint_core::verify::Progress;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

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
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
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
    mezzotint_core::import::TEST_MAX_FILES.store(CAP, Ordering::SeqCst);
    assert_eq!(mezzotint_core::import::max_files(), CAP);
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("big");
    std::fs::create_dir(&src).unwrap();
    for i in 0..CAP {
        std::fs::File::create(src.join(i.to_string())).unwrap();
    }
    assert!(plan_import(&src).is_ok(), "exactly the cap is fine");
    std::fs::File::create(src.join(CAP.to_string())).unwrap();
    assert!(plan_import(&src).is_err());
    mezzotint_core::import::TEST_MAX_FILES.store(0, Ordering::SeqCst);
}

/// The real cap, unchanged, and in force whenever the test seam isn't set.
#[test]
fn import_cap_is_100k() {
    assert_eq!(mezzotint_core::import::MAX_FILES, 100_000);
    assert_eq!(mezzotint_core::import::max_files(), 100_000);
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
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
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
    lib.import(&plan_import(&first).unwrap(), Mode::Copy, true, &Progress::default())
        .unwrap();

    let second = d.path().join("second");
    std::fs::create_dir(&second).unwrap();
    std::fs::write(second.join("again.png"), png(1)).unwrap();
    std::fs::write(second.join("b.png"), png(2)).unwrap();
    std::fs::write(second.join("b copy.png"), png(2)).unwrap();
    let r = lib
        .import(&plan_import(&second).unwrap(), Mode::Copy, true, &Progress::default())
        .unwrap();
    assert_eq!((r.imported, r.duplicates), (1, 2));
    assert_eq!(lib.pictures(&r.made[0]).unwrap().len(), 1);

    // nothing new at all: no empty gallery is left behind
    let r = lib
        .import(&plan_import(&second).unwrap(), Mode::Copy, true, &Progress::default())
        .unwrap();
    assert!(r.made.is_empty() && r.imported == 0);
}

#[test]
fn move_removes_after_readback() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let (_, lib) = empty_library(d.path(), true);
    let r = lib
        .import(&plan_import(&src).unwrap(), Mode::Move, true, &Progress::default())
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
    let r = lib.import(&plan_import(&src).unwrap(), Mode::Move, true, &p).unwrap();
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
        .import(&plan_import(&src).unwrap(), Mode::Move, true, &Progress::default())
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
    let r = lib.import(&plan_import(&src).unwrap(), Mode::Move, true, &p).unwrap();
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
    let r = lib.import(&plan_import(&src).unwrap(), Mode::Move, true, &p).unwrap();
    assert!(r.made.is_empty() && r.imported == 0);
    assert!(src.join("a.png").exists());
}

#[test]
fn import_undo() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let (data, lib) = empty_library(d.path(), false);
    let r = lib
        .import(&plan_import(&src).unwrap(), Mode::Copy, true, &Progress::default())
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
        .import(&plan_import(&src).unwrap(), Mode::Copy, true, &Progress::default())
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
    let r = lib.import(&plan, Mode::Move, true, &Progress::default()).unwrap();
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
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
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
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    assert_eq!(r.imported, 1, "{r:?}");
}

// ---- M48 Task 3: sidecars and Eagle libraries ----

use crate::common::{self, ways_in::EAGLE_URL, ways_in::shade_png};
use mezzotint_core::gallery::GallerySummary;
use mezzotint_core::import::{COPY_ONLY, ImportReport, PlannedGallery};
use mezzotint_core::labels::Rated;
use mezzotint_core::query::parse;
use mezzotint_core::sidecars::{GalleryCarried, MAX_SIDECAR, PictureCarried, write_gallery_xmp, write_picture_xmp};

fn picture_xmp(tags: &[&str], rating: u8, starred: bool, source: Option<&str>) -> String {
    write_picture_xmp(&PictureCarried {
        tags: tags.iter().map(ToString::to_string).collect(),
        rating,
        starred,
        source: source.map(String::from),
    })
    .unwrap()
}

/// `<root>/Harbour`: `a.png` with `a.png.xmp` (tags, rating 3, star, source), `b.png` with `b.xmp` (one tag), `c.png`
/// with none, and a `gallery.xmp` (title, tags, note, rating 4, source).
fn xmp_folder(root: &Path) -> PathBuf {
    let src = root.join("Harbour");
    std::fs::create_dir_all(&src).unwrap();
    for (i, n) in ["a", "b", "c"].iter().enumerate() {
        std::fs::write(src.join(format!("{n}.png")), png(u8::try_from(100 + i * 10).unwrap())).unwrap();
    }
    std::fs::write(
        src.join("a.png.xmp"),
        picture_xmp(&["boats", "dusk"], 3, true, Some("https://example.org/p/a")),
    )
    .unwrap();
    std::fs::write(src.join("b.xmp"), picture_xmp(&["gulls"], 0, false, None)).unwrap();
    let gallery = GalleryCarried {
        title: Some("The old harbour".into()),
        tags: vec!["harbour".into(), "sea".into()],
        note: Some("Walked there in May.".into()),
        rating: 4,
        source: Some("https://example.org/g/harbour".into()),
    };
    std::fs::write(src.join("gallery.xmp"), write_gallery_xmp(&gallery)).unwrap();
    src
}

fn summary(lib: &OpenLibrary, g: &str) -> GallerySummary {
    lib.sync().unwrap();
    lib.every_gallery().unwrap().into_iter().find(|s| s.name == g).unwrap()
}

/// The stored file name of the picture whose plain bytes are `bytes`.
fn stored_name(lib: &OpenLibrary, g: &str, bytes: &[u8]) -> String {
    let id = content_id(bytes, None);
    lib.pictures(g)
        .unwrap()
        .into_iter()
        .find(|p| p.file.starts_with(&id))
        .unwrap()
        .file
}

fn imported(lib: &OpenLibrary, src: &Path, bring: bool) -> ImportReport {
    let r = lib
        .import(&plan_import(src).unwrap(), Mode::Copy, bring, &Progress::default())
        .unwrap();
    assert!(r.error.is_none(), "{r:?}");
    lib.sync().unwrap();
    r
}

fn utc_now() -> jiff::ZonedDateTime {
    jiff::Timestamp::from_second(1_796_036_400)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
}

/// A folder with no sidecars plans and imports as it always did: nothing carried, nothing counted.
#[test]
fn plain_folder_import_unchanged() {
    let d = tempfile::tempdir().unwrap();
    let src = source(d.path());
    let plan = plan_import(&src).unwrap();
    for g in &plan {
        let bare = PlannedGallery {
            source: g.source.clone(),
            title: g.title.clone(),
            pictures: g.pictures,
            bytes: g.bytes,
            skipped: g.skipped,
            ..PlannedGallery::default()
        };
        assert_eq!(*g, bare, "nothing new in a plain folder's plan");
    }
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    let want = ImportReport {
        made: r.made.clone(),
        imported: 5,
        ..ImportReport::default()
    };
    assert_eq!(r, want);
    for g in &r.made {
        let s = summary(&lib, g);
        assert!(s.tags.is_empty() && s.note.is_none() && s.sources.is_empty(), "{s:?}");
        assert!(lib.pictures(g).unwrap().iter().all(|p| !p.starred && p.page.is_none()));
    }
    assert!(lib.picture_ratings().unwrap().is_empty());
}

#[test]
fn xmp_sidecars_carry_tags_rating_star_source() {
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    assert_eq!((r.imported, r.carried), (3, 2), "{r:?}");
    let g = &r.made[0];
    let (a, b, c) = (
        stored_name(&lib, g, &png(100)),
        stored_name(&lib, g, &png(110)),
        stored_name(&lib, g, &png(120)),
    );
    let tags = lib.picture_tags(g).unwrap();
    assert_eq!(tags[&a], ["boats", "dusk"]);
    assert_eq!(tags[&b], ["gulls"], "the stem form `b.xmp` is read too");
    assert!(!tags.contains_key(&c));
    assert_eq!(lib.picture_ratings().unwrap().get(&a), Some(&3));
    let pictures = lib.pictures(g).unwrap();
    let of = |f: &str| pictures.iter().find(|p| p.file == f).unwrap().clone();
    assert!(of(&a).starred && !of(&b).starred);
    assert_eq!(of(&a).page.as_deref(), Some("https://example.org/p/a"));
    assert_eq!(of(&c).page, None);
}

#[test]
fn gallery_xmp_sets_title_tags_note_rating_source() {
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    let g = &r.made[0];
    assert_eq!(g, "the-old-harbour", "the folder is named from the carried title");
    let s = summary(&lib, g);
    assert_eq!(s.title, "The old harbour");
    assert_eq!(s.tags, ["harbour", "sea"]);
    assert_eq!(s.note.as_deref(), Some("Walked there in May."));
    assert_eq!(s.sources, ["https://example.org/g/harbour"]);
    assert_eq!(lib.gallery_labels().unwrap()[g].0, 4);
}

#[test]
fn hydrus_txt_tags_and_url() {
    let d = tempfile::tempdir().unwrap();
    let src = common::hydrus_folder(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    assert_eq!(r.carried, 2);
    let g = &r.made[0];
    let a = stored_name(&lib, g, &shade_png(11));
    let b = stored_name(&lib, g, &shade_png(12));
    let tags = lib.picture_tags(g).unwrap();
    assert_eq!(tags[&a], ["creator:someone", "blue sky"]);
    assert_eq!(tags[&b], ["meadow"]);
    let page = lib.pictures(g).unwrap().into_iter().find(|p| p.file == a).unwrap().page;
    assert_eq!(page.as_deref(), Some("https://example.org/post/1"));
}

#[test]
fn gallery_dl_json_tags_only() {
    let d = tempfile::tempdir().unwrap();
    let src = common::gallery_dl_folder(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    let g = &r.made[0];
    let a = stored_name(&lib, g, &shade_png(21));
    let b = stored_name(&lib, g, &shade_png(22));
    let tags = lib.picture_tags(g).unwrap();
    assert_eq!(tags[&a], ["cat", "dog"]);
    assert_eq!(tags[&b], ["red", "green"]);
    // its `url`, `title` and the rest are ignored
    assert!(lib.pictures(g).unwrap().iter().all(|p| p.page.is_none()));
    let s = summary(&lib, g);
    assert_eq!(s.title, "site");
    assert_eq!(s.sources, Vec::<String>::new());
}

#[test]
fn sidecars_not_counted_as_skipped() {
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    std::fs::write(src.join("a.png.txt"), "another tag\n").unwrap();
    std::fs::write(src.join("c.png.json"), r#"{"tags":["x"]}"#).unwrap();
    std::fs::write(src.join("readme.txt"), "hello").unwrap();
    std::fs::write(src.join("orphan.xmp"), picture_xmp(&["lost"], 0, false, None)).unwrap();
    let plan = plan_import(&src).unwrap();
    assert_eq!(
        plan[0].skipped, 2,
        "only readme.txt and orphan.xmp are left where they are"
    );
    assert_eq!(plan[0].pictures, 3);
}

#[test]
fn bad_sidecar_skipped_and_counted() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("Odd");
    std::fs::create_dir_all(&src).unwrap();
    for (i, n) in ["a", "b", "c", "e"].iter().enumerate() {
        std::fs::write(src.join(format!("{n}.png")), png(u8::try_from(10 + i * 10).unwrap())).unwrap();
    }
    std::fs::write(src.join("a.png.xmp"), "<not xml").unwrap();
    std::fs::write(src.join("b.png.json"), "{ not json").unwrap();
    std::fs::write(src.join("c.png.xmp"), vec![b' '; MAX_SIDECAR + 1]).unwrap();
    // a JSON with no tags isn't bad: nothing to read
    std::fs::write(src.join("e.png.json"), r#"{"id":1}"#).unwrap();
    let plan = plan_import(&src).unwrap();
    assert_eq!(plan[0].sidecars_unread, 3);
    assert!(!plan[0].carries());
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    assert_eq!((r.imported, r.sidecars_unread, r.carried), (4, 3, 0), "{r:?}");
}

#[test]
fn bring_off_writes_no_tags() {
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    let (data, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, false);
    assert_eq!((r.imported, r.carried), (3, 0));
    let g = &r.made[0];
    let s = summary(&lib, g);
    assert_eq!(s.title, "Harbour", "the folder's name, not the carried title");
    assert!(s.tags.is_empty() && s.note.is_none() && s.sources.is_empty(), "{s:?}");
    assert!(lib.picture_tags(g).unwrap().is_empty());
    assert!(lib.picture_ratings().unwrap().is_empty());
    assert!(lib.gallery_labels().unwrap().get(g).is_none_or(|l| l.0 == 0));
    assert!(lib.pictures(g).unwrap().iter().all(|p| !p.starred && p.page.is_none()));
    let dir = data.join("images").join(g);
    for f in ["tags.json", "picture-tags.json", "note.txt", "starred.json"] {
        assert!(!dir.join(f).exists(), "{f} written");
    }
}

/// A gallery exported with its sidecars (Task 2) comes back in another library with the same tags, ratings, star,
/// note, title and source.
#[test]
fn export_then_import_round_trips() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("Start");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), png(70)).unwrap();
    std::fs::write(src.join("b.png"), png(80)).unwrap();
    std::fs::write(
        src.join("a.png.xmp"),
        picture_xmp(&[], 0, false, Some("https://example.org/p/a")),
    )
    .unwrap();
    let only_source = GalleryCarried {
        source: Some("https://example.org/g/start".into()),
        ..GalleryCarried::default()
    };
    std::fs::write(src.join("gallery.xmp"), write_gallery_xmp(&only_source)).unwrap();
    let (_, one) = empty_library(&d.path().join("one"), false);
    let g = imported(&one, &src, true).made.remove(0);
    let (a, b) = (stored_name(&one, &g, &png(70)), stored_name(&one, &g, &png(80)));
    one.apply(
        &Edit::Batch(vec![
            Edit::Title(g.clone(), "Round trip".into()),
            Edit::Tags(vec![(g.clone(), vec!["alpha".into(), "beta".into()])]),
            Edit::Note(g.clone(), "A note to keep.".into()),
            Edit::Ratings(vec![(Rated::Gallery(g.clone()), 2), (Rated::Picture(a.clone()), 5)]),
            Edit::PictureTags(vec![(g.clone(), b.clone(), vec!["gamma".into()])]),
            Edit::Stars(vec![(g.clone(), a.clone(), true)]),
        ]),
        NOW,
    )
    .unwrap();
    // `b` has only the address of its own file, as a download records one with no page: that is no source page, and
    // must not come back as one
    let meta_path = one.paths().images_dir.join(&g).join("gallery.json");
    let mut meta: Value = serde_json::from_slice(&read_stored(&meta_path, None).unwrap()).unwrap();
    let entry = meta["files"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|f| f["file"] == b.as_str());
    entry.unwrap()["src"] = "https://example.org/i/b.png".into();
    mezzotint_core::stored::write_stored(&meta_path, &serde_json::to_vec(&meta).unwrap(), None).unwrap();
    one.sync_gallery(&g).unwrap();
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let folder = one
        .export(
            &g,
            &out,
            mezzotint_core::export::Format::Folder,
            true,
            &Progress::default(),
        )
        .unwrap();

    let (_, two) = empty_library(&d.path().join("two"), false);
    let r = imported(&two, &folder, true);
    let h = &r.made[0];
    let (s1, s2) = (summary(&one, &g), summary(&two, h));
    assert_eq!(
        (s2.title.as_str(), &s2.tags, &s2.note, &s2.sources),
        (s1.title.as_str(), &s1.tags, &s1.note, &s1.sources)
    );
    assert_eq!(s2.title, "Round trip");
    assert_eq!(two.gallery_labels().unwrap()[h].0, 2);
    assert_eq!(two.picture_ratings().unwrap().get(&a), Some(&5));
    assert_eq!(two.picture_tags(h).unwrap(), one.picture_tags(&g).unwrap());
    let starred = |l: &OpenLibrary, g: &str| -> Vec<(String, bool, Option<String>)> {
        let mut v: Vec<_> = l
            .pictures(g)
            .unwrap()
            .into_iter()
            .map(|p| (p.file, p.starred, p.page))
            .collect();
        v.sort();
        v
    };
    assert_eq!(starred(&two, h), starred(&one, &g));
    assert!(
        two.pictures(h)
            .unwrap()
            .iter()
            .all(|p| p.page.as_deref() != Some("https://example.org/i/b.png")),
        "a file address came back as a page"
    );
}

fn eagle_plan(root: &Path) -> (PathBuf, Vec<PlannedGallery>) {
    let lib = common::eagle_library(root);
    let plan = plan_import(&lib).unwrap();
    (lib, plan)
}

/// Picture count of the gallery titled `title`.
fn count_titled(lib: &OpenLibrary, title: &str) -> usize {
    lib.sync().unwrap();
    lib.every_gallery()
        .unwrap()
        .into_iter()
        .find(|g| g.title == title)
        .unwrap_or_else(|| panic!("no gallery {title}"))
        .count
}

#[test]
fn eagle_folders_become_galleries() {
    let d = tempfile::tempdir().unwrap();
    let (lib_dir, plan) = eagle_plan(d.path());
    let titles: Vec<&str> = plan.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Trips", "Trips / Beach", "Pictures"],
        "the empty folder makes none"
    );
    assert!(plan.iter().all(|g| g.copy_only && g.files.is_some()));
    let trips = plan[0].files.as_ref().unwrap();
    let names: Vec<String> = trips
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["two.png", "one.png"], "btime order");
    assert_eq!(plan[0].carried.note.as_deref(), Some("Summer trips"));
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &lib_dir, true);
    assert_eq!((r.made.len(), r.imported, r.carried), (3, 4, 2), "{r:?}");
    let trips = &r.made[0];
    let one = stored_name(&lib, trips, &shade_png(30));
    assert_eq!(lib.picture_tags(trips).unwrap()[&one], ["sea", "sun"]);
    assert_eq!(lib.picture_ratings().unwrap().get(&one), Some(&4));
    let p = lib.pictures(trips).unwrap();
    assert_eq!(
        p[0].file,
        stored_name(&lib, trips, &shade_png(60)),
        "two first, by btime"
    );
    assert_eq!(
        p.iter().find(|x| x.file == one).unwrap().page.as_deref(),
        Some(EAGLE_URL)
    );
    assert_eq!(summary(&lib, trips).note.as_deref(), Some("Summer trips"));
}

#[test]
fn eagle_nested_title_and_unfiled_gallery() {
    let d = tempfile::tempdir().unwrap();
    let (lib_dir, _) = eagle_plan(d.path());
    let (_, lib) = empty_library(d.path(), false);
    imported(&lib, &lib_dir, true);
    assert_eq!(count_titled(&lib, "Trips / Beach"), 1);
    assert_eq!(
        count_titled(&lib, "Pictures"),
        1,
        "items in no folder, named after the library"
    );
}

#[test]
fn eagle_item_in_two_folders_lands_once() {
    let d = tempfile::tempdir().unwrap();
    let (lib_dir, plan) = eagle_plan(d.path());
    assert_eq!(plan.iter().map(|g| g.pictures).sum::<usize>(), 4);
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &lib_dir, true);
    assert_eq!(r.duplicates, 0, "never planned twice");
    assert_eq!(count_titled(&lib, "Trips"), 2);
    let beach = r.made[1].clone();
    let three = stored_name(&lib, &beach, &shade_png(90));
    assert_eq!(lib.picture_tags(&beach).unwrap()[&three], ["sand"]);
}

#[test]
fn eagle_deleted_items_left_out() {
    let d = tempfile::tempdir().unwrap();
    let (lib_dir, plan) = eagle_plan(d.path());
    assert_eq!(plan[0].skipped, 2, "the deleted item and the text file");
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &lib_dir, true);
    let gone = content_id(&shade_png(150), None);
    for g in &r.made {
        assert!(lib.pictures(g).unwrap().iter().all(|p| !p.file.starts_with(&gone)));
    }
}

#[test]
fn eagle_annotation_counted_not_kept() {
    let d = tempfile::tempdir().unwrap();
    let (lib_dir, plan) = eagle_plan(d.path());
    assert_eq!(plan[0].notes_left_out, 1);
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &lib_dir, true);
    assert_eq!(r.notes_left_out, 1);
    for g in &r.made {
        assert!(summary(&lib, g).note.is_none_or(|n| !n.contains("Taken at dawn")));
    }
}

#[test]
fn eagle_parent_folder_finds_library() {
    let d = tempfile::tempdir().unwrap();
    let (lib_dir, plan) = eagle_plan(d.path());
    // a picture beside the library: the parent plans as the library, not as a folder
    std::fs::write(d.path().join("loose.png"), png(3)).unwrap();
    assert_eq!(plan_import(d.path()).unwrap(), plan);
    assert_eq!(plan[0].source, lib_dir);
}

#[test]
fn eagle_move_refused_nothing_written() {
    let d = tempfile::tempdir().unwrap();
    let (lib_dir, plan) = eagle_plan(d.path());
    let mut before = Vec::new();
    tree(&lib_dir, &mut before);
    let (data, lib) = empty_library(d.path(), false);
    let e = lib.import(&plan, Mode::Move, true, &Progress::default()).unwrap_err();
    // worded as the library words every I/O error (`io_words`): from a small letter
    assert!(e.to_string().eq_ignore_ascii_case(COPY_ONLY), "{e}");
    assert_eq!(
        std::fs::read_dir(data.join("images")).unwrap().count(),
        0,
        "nothing written"
    );
    let mut after = Vec::new();
    tree(&lib_dir, &mut after);
    assert_eq!(before, after);
}

#[test]
fn eagle_item_path_escape_refused() {
    let d = tempfile::tempdir().unwrap();
    let lib_dir = common::eagle_library(d.path());
    let info = lib_dir.join("images/ESCAPE.info");
    std::fs::create_dir_all(&info).unwrap();
    let item = serde_json::json!({ "id": "ESCAPE", "name": "../x", "ext": "png", "folders": ["F1"] });
    std::fs::write(info.join("metadata.json"), item.to_string()).unwrap();
    std::fs::write(lib_dir.join("images/x.png"), png(200)).unwrap();
    let plan = plan_import(&lib_dir).unwrap();
    assert_eq!(
        plan.iter().map(|g| g.pictures).sum::<usize>(),
        4,
        "the escaping item is left out"
    );
    assert_eq!(plan[0].sidecars_unread, 1);
    assert!(
        plan.iter()
            .flat_map(|g| g.files.iter().flatten())
            .all(|f| f.starts_with(lib_dir.join("images")) && !f.ends_with("images/x.png"))
    );
}

#[cfg(unix)]
#[test]
fn eagle_link_not_followed() {
    let d = tempfile::tempdir().unwrap();
    let lib_dir = common::eagle_library(d.path());
    let outside = d.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.png"), png(222)).unwrap();
    // an item whose file is a link out of the library
    let info = lib_dir.join("images/LINKED.info");
    std::fs::create_dir_all(&info).unwrap();
    let item = serde_json::json!({ "id": "LINKED", "name": "linked", "ext": "png", "folders": ["F1"] });
    std::fs::write(info.join("metadata.json"), item.to_string()).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.png"), info.join("linked.png")).unwrap();
    // and an item folder that is a link
    let away = d.path().join("away.info");
    std::fs::create_dir_all(&away).unwrap();
    let item = serde_json::json!({ "id": "AWAY", "name": "secret", "ext": "png", "folders": ["F1"] });
    std::fs::write(away.join("metadata.json"), item.to_string()).unwrap();
    std::fs::copy(outside.join("secret.png"), away.join("secret.png")).unwrap();
    std::os::unix::fs::symlink(&away, lib_dir.join("images/AWAY.info")).unwrap();
    let plan = plan_import(&lib_dir).unwrap();
    assert_eq!(plan[0].pictures, 2, "neither link is followed: {plan:?}");
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &lib_dir, true);
    let secret = content_id(&png(222), None);
    for g in &r.made {
        assert!(lib.pictures(g).unwrap().iter().all(|p| !p.file.starts_with(&secret)));
    }
}

#[test]
fn carried_tags_searchable_after_import() {
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    let found = lib
        .galleries_matching(&parse("tag:harbour").unwrap(), &utc_now())
        .unwrap();
    assert!(found.contains(&r.made[0]), "{found:?}");
}

/// The carried tags are on the gallery before the rules hear of it, so a rule on a tag fires for it.
#[test]
fn rules_see_carried_tags() {
    use mezzotint_core::rules::events::{Bus, Event};
    use mezzotint_core::rules::plan::{Acted, for_event};
    use mezzotint_core::rules::{Action, Rule, When};
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let bus = std::sync::Arc::new(Bus::new());
    lib.set_rules_bus(Some(bus.clone()));
    let r = imported(&lib, &src, true);
    let rules = [Rule {
        id: "rule0001".into(),
        name: "Harbours".into(),
        on: true,
        when: vec![When::Added],
        matches: "tag:harbour".into(),
        match_all: true,
        actions: vec![Action::Tag(vec!["seen".into()])],
        created: 1,
    }];
    let events = bus.drain();
    assert!(matches!(&events[..], [Event::GalleryAdded { gallery, .. }] if *gallery == r.made[0]));
    let plan = for_event(&rules, &events[0], &lib, &mut Acted::new(), &utc_now()).unwrap();
    assert!(plan.is_some(), "the rule saw the carried tag");
}

/// Every file under `dir`, as raw bytes.
fn all_bytes(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut t = Vec::new();
    tree(dir, &mut t);
    for (p, b, _) in t {
        out.push((p, b));
    }
    out
}

/// No `gallery.json`, index row or own file names the picked folder (nor the Eagle library's folder).
#[test]
fn no_source_path_recorded() {
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    let eagle = common::eagle_library(d.path());
    let (data, lib) = empty_library(d.path(), false);
    imported(&lib, &src, true);
    imported(&lib, &eagle, true);
    drop(lib);
    let needles = [
        d.path().to_string_lossy().into_owned(),
        "Pictures.library".to_string(),
        "Harbour/".to_string(),
    ];
    for (path, bytes) in all_bytes(&data) {
        let text = String::from_utf8_lossy(&bytes);
        for n in &needles {
            assert!(!text.contains(n.as_str()), "{} names {n}", path.display());
        }
    }
}

#[test]
fn keyed_import_seals_carried_files() {
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    let (data, lib) = empty_library(d.path(), true);
    let r = imported(&lib, &src, true);
    let dir = data.join("images").join(&r.made[0]);
    for f in [
        dir.join("tags.json"),
        dir.join("picture-tags.json"),
        dir.join("note.txt"),
        dir.join("starred.json"),
        data.join("mezzotint/labels.json"),
    ] {
        let raw = std::fs::read(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        assert!(is_sealed(&raw), "{} is sealed", f.display());
    }
    assert_eq!(summary(&lib, &r.made[0]).tags, ["harbour", "sea"]);
}

/// The import's own undo moves the gallery to the Trash, its carried tags with it; restoring brings them back.
#[test]
fn undo_import_trashes_gallery_with_its_tags() {
    let d = tempfile::tempdir().unwrap();
    let src = xmp_folder(d.path());
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    let tag = parse("tag:harbour").unwrap();
    let undo = lib.apply(&Edit::TrashGalleries(r.made.clone()), NOW).unwrap();
    lib.sync().unwrap();
    assert!(lib.galleries_matching(&tag, &utc_now()).unwrap().is_empty());
    assert_eq!(lib.trash().unwrap().galleries.len(), 1);
    lib.apply(&undo.undo, NOW).unwrap();
    lib.sync().unwrap();
    assert_eq!(
        lib.galleries_matching(&tag, &utc_now()).unwrap().len(),
        1,
        "the tags went with it"
    );
}

/// A source address alone isn't "tags and ratings": it lands as the picture's page, but isn't counted as carried.
#[test]
fn source_only_not_counted_as_carried() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("Sources");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), png(41)).unwrap();
    std::fs::write(
        src.join("a.png.xmp"),
        picture_xmp(&[], 0, false, Some("https://example.org/p/1")),
    )
    .unwrap();
    let (_, lib) = empty_library(d.path(), false);
    let r = imported(&lib, &src, true);
    assert_eq!(r.carried, 0, "{r:?}");
    let p = lib.pictures(&r.made[0]).unwrap().remove(0);
    assert_eq!(p.page.as_deref(), Some("https://example.org/p/1"));
}

/// An Eagle library's `images` folder swapped for a link after the plan: nothing in it is read.
#[cfg(unix)]
#[test]
fn eagle_images_link_not_followed() {
    let d = tempfile::tempdir().unwrap();
    let (lib_dir, plan) = eagle_plan(d.path());
    let moved = d.path().join("elsewhere");
    std::fs::rename(lib_dir.join("images"), &moved).unwrap();
    std::os::unix::fs::symlink(&moved, lib_dir.join("images")).unwrap();
    // a linked `images` isn't a library's: planned again it is no Eagle library
    assert!(plan_import(&lib_dir).unwrap().iter().all(|g| !g.copy_only));
    let (_, lib) = empty_library(d.path(), false);
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    assert_eq!((r.imported, r.failed), (0, 4), "{r:?}");
    assert_eq!(r.made, Vec::<String>::new());
}

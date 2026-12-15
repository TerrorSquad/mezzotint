//! Exporting a gallery (ADR 0016): plain copies in gallery order, hidden ones left out, as a folder, a ZIP or a CBZ,
//! under a free name, never overwriting, and nothing left behind by a stop.
#![allow(clippy::unwrap_used, clippy::case_sensitive_file_extension_comparisons)]

use mezzotint_core::export::Format;
use mezzotint_core::import::{Mode, plan_import};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_core::verify::Progress;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::Ordering;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn no_env(_: &str) -> Option<String> {
    None
}

fn png(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(5, 4, image::Rgb([shade, 0, 255 - shade]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A keyed library with one gallery "Trip: day/1" of four pictures, the third hidden; its folder name, the shown
/// pictures' plain bytes in gallery order, and an empty destination.
fn setup(root: &Path) -> (OpenLibrary, String, Vec<Vec<u8>>, std::path::PathBuf) {
    let data = root.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let key = Key::parse(K1).unwrap();
    std::fs::write(data.join("key-check"), key.sealed_check()).unwrap();
    let lib = OpenLibrary::open(data.clone(), &no_env, Some(key)).unwrap();
    let src = root.join("Trip: day");
    std::fs::create_dir(&src).unwrap();
    for i in 0..4u8 {
        std::fs::write(src.join(format!("{i}.png")), png(i * 50)).unwrap();
    }
    let mut plan = plan_import(&src).unwrap();
    plan[0].title = "Trip: day/1".into();
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    let g = r.made[0].clone();
    let all: Vec<String> = lib.pictures(&g).unwrap().into_iter().map(|p| p.file).collect();
    let hidden = serde_json::to_vec(&[&all[2]]).unwrap();
    let key = Key::parse(K1).unwrap();
    write_stored(&data.join("images").join(&g).join("hidden.json"), &hidden, Some(&key)).unwrap();
    lib.sync_gallery(&g).unwrap();
    let shown = all
        .iter()
        .filter(|f| **f != all[2])
        .map(|f| lib.picture_bytes(&g, f).unwrap())
        .collect();
    let dest = root.join("out");
    std::fs::create_dir(&dest).unwrap();
    (lib, g, shown, dest)
}

fn names(dir: &Path) -> Vec<String> {
    let mut n: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    n.sort();
    n
}

#[test]
fn export_folder_zip_cbz() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, shown, dest) = setup(d.path());

    let folder = lib
        .export(&g, &dest, Format::Folder, false, &Progress::default())
        .unwrap();
    assert_eq!(folder, dest.join("Trip_ day_1"));
    assert_eq!(names(&folder), ["0001.png", "0002.png", "0003.png"]);
    for (i, bytes) in shown.iter().enumerate() {
        assert_eq!(
            &std::fs::read(folder.join(format!("{:04}.png", i + 1))).unwrap(),
            bytes,
            "plain, in order"
        );
    }

    for (format, ext) in [(Format::Zip, "zip"), (Format::Cbz, "cbz")] {
        let made = lib.export(&g, &dest, format, false, &Progress::default()).unwrap();
        assert_eq!(made, dest.join(format!("Trip_ day_1.{ext}")));
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&made).unwrap()).unwrap();
        let listed: Vec<String> = zip.file_names().map(|n| n.unwrap().to_string()).collect();
        assert_eq!(listed, ["0001.png", "0002.png", "0003.png"]);
        for (i, bytes) in shown.iter().enumerate() {
            let mut entry = zip.by_index(i).unwrap();
            assert_eq!(entry.compression(), zip::CompressionMethod::Stored);
            let mut got = Vec::new();
            entry.read_to_end(&mut got).unwrap();
            assert_eq!(&got, bytes);
        }
    }

    // the names are taken now: free ones, and nothing there is touched
    let before = std::fs::read(dest.join("Trip_ day_1.zip")).unwrap();
    let again = lib.export(&g, &dest, Format::Zip, false, &Progress::default()).unwrap();
    assert_eq!(again, dest.join("Trip_ day_1 2.zip"));
    assert_eq!(std::fs::read(dest.join("Trip_ day_1.zip")).unwrap(), before);
    let folder2 = lib
        .export(&g, &dest, Format::Folder, false, &Progress::default())
        .unwrap();
    assert_eq!(folder2, dest.join("Trip_ day_1 2"));
    assert!(!names(&dest).iter().any(|n| n.ends_with(".part")));
}

#[test]
fn export_stop_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    for format in [Format::Folder, Format::Zip, Format::Cbz] {
        let p = Progress::default();
        p.stop.store(true, Ordering::SeqCst);
        assert!(lib.export(&g, &dest, format, false, &p).is_err());
        assert!(names(&dest).is_empty(), "{format:?}: {:?}", names(&dest));
    }
}

#[test]
fn export_refuses_the_library() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, _) = setup(d.path());
    let inside = d.path().join("data/images");
    let refused = lib
        .export(&g, &inside, Format::Zip, false, &Progress::default())
        .unwrap_err();
    assert!(
        refused.to_string().contains(mezzotint_core::export::INSIDE_LIBRARY),
        "{refused}"
    );
    // a folder holding the library takes the copy beside it, not into it
    let made = lib
        .export(&g, d.path(), Format::Zip, false, &Progress::default())
        .unwrap();
    assert_eq!(made.parent(), Some(d.path()));
    assert!(
        lib.export(
            "Not_A_Gallery",
            &d.path().join("out"),
            Format::Zip,
            false,
            &Progress::default()
        )
        .is_err()
    );
}

// ---- XMP sidecars (M48) ----

use mezzotint_core::edits::Edit;
use mezzotint_core::labels::Rated;
use mezzotint_core::sidecars::{read_xmp_gallery, read_xmp_picture};

/// Tags, a rating, a star and a note on the library `setup` made: the first shown picture is tagged, rated and
/// starred, the second only tagged; the third shown one carries nothing. The gallery has a title, tags, a note,
/// a rating and a source. The hidden picture is tagged too, to prove it goes nowhere.
fn dress(lib: &OpenLibrary, g: &str) {
    let files: Vec<String> = lib.pictures(g).unwrap().into_iter().map(|p| p.file).collect();
    lib.apply(
        &Edit::PictureTags(vec![
            (g.into(), files[0].clone(), vec!["cat".into(), "red car".into()]),
            (g.into(), files[1].clone(), vec!["dog".into()]),
        ]),
        0,
    )
    .unwrap();
    lib.apply(&Edit::Ratings(vec![(Rated::Picture(files[0].clone()), 4)]), 0)
        .unwrap();
    lib.apply(&Edit::Stars(vec![(g.into(), files[0].clone(), true)]), 0)
        .unwrap();
    lib.apply(&Edit::Tags(vec![(g.into(), vec!["trip".into()])]), 0)
        .unwrap();
    lib.apply(&Edit::Note(g.into(), "Rainy day".into()), 0).unwrap();
    lib.apply(&Edit::Ratings(vec![(Rated::Gallery(g.into()), 3)]), 0)
        .unwrap();
    lib.apply(&Edit::Safe(vec![(g.into(), true)]), 0).unwrap();
    // a source address the way the engine records it
    let path = lib.paths().images_dir.join(g).join("gallery.json");
    let key = Key::parse(K1).unwrap();
    let mut meta: serde_json::Value =
        serde_json::from_slice(&mezzotint_core::stored::read_stored(&path, Some(&key)).unwrap()).unwrap();
    meta["sources"] = serde_json::json!([{ "url": "https://example.org/album/1" }]);
    meta["files"] = serde_json::json!([
        { "file": files[0], "page": "https://example.org/p/1", "src": "https://example.org/i/1.png" },
        { "file": files[1], "src": "https://example.org/i/2.png" }
    ]);
    write_stored(&path, &serde_json::to_vec(&meta).unwrap(), Some(&key)).unwrap();
    lib.sync_gallery(g).unwrap();
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()
}

#[test]
fn folder_export_writes_xmp_beside_pictures() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    dress(&lib, &g);
    let folder = lib
        .export(&g, &dest, Format::Folder, true, &Progress::default())
        .unwrap();
    assert_eq!(
        names(&folder),
        [
            "0001.png",
            "0001.png.xmp",
            "0002.png",
            "0002.png.xmp",
            "0003.png",
            "gallery.xmp"
        ]
    );
    assert!(!names(&dest).iter().any(|n| n.ends_with(".part")));
}

#[test]
fn xmp_carries_tags_rating_star_source_note() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    dress(&lib, &g);
    let folder = lib
        .export(&g, &dest, Format::Folder, true, &Progress::default())
        .unwrap();
    let one = read_xmp_picture(&read(&folder.join("0001.png.xmp"))).unwrap();
    assert_eq!(one.tags, ["cat", "red car"]);
    assert_eq!(one.rating, 4);
    assert!(one.starred);
    assert_eq!(
        one.source.as_deref(),
        Some("https://example.org/p/1"),
        "the page, never the file address"
    );
    let two = read_xmp_picture(&read(&folder.join("0002.png.xmp"))).unwrap();
    assert_eq!(two.tags, ["dog"]);
    assert_eq!(two.rating, 0);
    assert!(!two.starred);
    assert_eq!(two.source, None, "a picture's own file address is no source page");
    let gallery = read_xmp_gallery(&read(&folder.join("gallery.xmp"))).unwrap();
    assert_eq!(gallery.title.as_deref(), Some("Trip: day/1"));
    assert_eq!(gallery.tags, ["trip"]);
    assert_eq!(gallery.note.as_deref(), Some("Rainy day"));
    assert_eq!(gallery.rating, 3);
    assert_eq!(gallery.source.as_deref(), Some("https://example.org/album/1"));
}

#[test]
fn untagged_picture_gets_no_xmp() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    let folder = lib
        .export(&g, &dest, Format::Folder, true, &Progress::default())
        .unwrap();
    // nothing is carried by a picture: no file for it; the gallery file holds only its title
    assert_eq!(names(&folder), ["0001.png", "0002.png", "0003.png", "gallery.xmp"]);
    let gallery = read_xmp_gallery(&read(&folder.join("gallery.xmp"))).unwrap();
    assert_eq!(gallery.title.as_deref(), Some("Trip: day/1"));
    assert!(gallery.tags.is_empty() && gallery.note.is_none() && gallery.rating == 0);
}

#[test]
fn zip_and_cbz_have_no_xmp() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    dress(&lib, &g);
    for format in [Format::Zip, Format::Cbz] {
        let made = lib.export(&g, &dest, format, true, &Progress::default()).unwrap();
        let zip = zip::ZipArchive::new(std::fs::File::open(&made).unwrap()).unwrap();
        let listed: Vec<String> = zip.file_names().map(|n| n.unwrap().to_string()).collect();
        assert_eq!(listed, ["0001.png", "0002.png", "0003.png"], "{format:?}");
    }
}

#[test]
fn sidecars_off_writes_none() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    dress(&lib, &g);
    let folder = lib
        .export(&g, &dest, Format::Folder, false, &Progress::default())
        .unwrap();
    assert_eq!(names(&folder), ["0001.png", "0002.png", "0003.png"]);
}

#[test]
fn stopped_export_leaves_no_xmp() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    dress(&lib, &g);
    // a stop is seen before any file, sidecar or picture, is written
    let p = Progress::default();
    p.stop.store(true, Ordering::SeqCst);
    assert!(lib.export(&g, &dest, Format::Folder, true, &p).is_err());
    assert!(names(&dest).is_empty(), "{:?}", names(&dest));
}

#[test]
fn hidden_and_safe_marks_never_written() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    dress(&lib, &g);
    let folder = lib
        .export(&g, &dest, Format::Folder, true, &Progress::default())
        .unwrap();
    for n in names(&folder).iter().filter(|n| n.ends_with(".xmp")) {
        let text = String::from_utf8(read(&folder.join(n))).unwrap().to_lowercase();
        assert!(
            !text.contains("hidden") && !text.contains("safe") && !text.contains("hide"),
            "{n}"
        );
    }
}

#[test]
fn keyed_library_exports_plain_xmp() {
    let d = tempfile::tempdir().unwrap();
    let (lib, g, _, dest) = setup(d.path());
    dress(&lib, &g);
    let folder = lib
        .export(&g, &dest, Format::Folder, true, &Progress::default())
        .unwrap();
    let raw = read(&folder.join("0001.png.xmp"));
    assert!(!raw.starts_with(b"MZTSEAL1"), "plain, not sealed");
    assert!(String::from_utf8(raw).unwrap().contains("cat"));
}

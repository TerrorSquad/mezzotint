//! JPEG XL (ADR 0024): sniffed, header-checked against the caps before any pixel, decoded to upright sRGB, and taken
//! by thumbnails, imports and downloads like the formats before it.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::Instant;

use image::GenericImageView;
use image::metadata::Orientation;
use mezzotint_core::download::prepare::{decodes, prepare_for_disk};
use mezzotint_core::download::settings::{DownloadSettings, read_settings};
use mezzotint_core::import::{Mode, picture_mime, plan_import};
use mezzotint_core::jxl::{self, JxlError};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::Library;
use mezzotint_core::thumbs::{Size, decode_oriented, thumbnail};
use mezzotint_core::verify::Progress;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/pictures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn near(a: [u8; 4], b: [u8; 4], within: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= within)
}

#[test]
fn jxl_codestream_and_container_sniffed() {
    let bare = fixture("small.jxl");
    let boxed = fixture("container.jxl");
    assert!(bare.starts_with(&[0xFF, 0x0A]));
    assert!(boxed.starts_with(b"\0\0\0\x0CJXL \r\n\x87\n"));
    assert!(jxl::is_jxl(&bare) && jxl::is_jxl(&boxed));
    assert!(!jxl::is_jxl(&fixture("exif.jpg")) && !jxl::is_jxl(b"") && !jxl::is_jxl(&[0xFF]));
    for bytes in [&bare, &boxed] {
        let (w, h, o) = jxl::header(bytes).unwrap();
        assert_eq!((w, h, o), (16, 12, Orientation::NoTransforms));
    }
    assert_eq!(jxl::header(b"\x89PNG\r\n\x1a\n"), Err(JxlError::NotJxl));
}

#[test]
fn jxl_decodes_to_srgb() {
    // tools/make-meta-fixtures.sh's gradient, lossless: (x * 16, y * 20, 128)
    for name in ["small.jxl", "container.jxl"] {
        let img = jxl::decode(&fixture(name)).unwrap();
        assert_eq!(img.dimensions(), (16, 12), "{name}");
        for (x, y) in [(0, 0), (15, 0), (0, 11), (15, 11), (7, 5)] {
            let want = [u8::try_from(x * 16).unwrap(), u8::try_from(y * 20).unwrap(), 128, 255];
            let got = img.get_pixel(x, y).0;
            assert!(near(got, want, 1), "{name} ({x}, {y}): {got:?} != {want:?}");
        }
    }
    // the one decode path every caller uses
    assert_eq!(decode_oriented(fixture("small.jxl")).unwrap().dimensions(), (16, 12));
}

#[test]
fn jxl_orientation_applied() {
    let bytes = fixture("oriented.jxl");
    assert_eq!(jxl::header(&bytes).unwrap(), (16, 12, Orientation::Rotate90));
    let img = jxl::decode(&bytes).unwrap();
    assert_eq!(img.dimensions(), (12, 16), "turned a quarter");
    // a quarter turn clockwise: the stored top-left (0, 0, 128) is now top-right, the bottom-left (0, 220, 128)
    // top-left (lossy JPEG underneath, so near)
    assert!(
        near(img.get_pixel(11, 0).0, [0, 0, 128, 255], 24),
        "{:?}",
        img.get_pixel(11, 0)
    );
    assert!(
        near(img.get_pixel(0, 0).0, [0, 220, 128, 255], 24),
        "{:?}",
        img.get_pixel(0, 0)
    );
}

#[test]
fn jxl_header_over_cap_refused() {
    // a hand-built header claiming 100 000 x 100 000 and nothing after it: refused on the header, fast, with no
    // pixel buffer (10^10 pixels would be 120 GB of f32)
    let bytes = fixture("huge-header.jxl");
    let start = Instant::now();
    assert_eq!(jxl::header(&bytes), Err(JxlError::TooBig));
    assert_eq!(jxl::decode(&bytes).err(), Some(JxlError::TooBig));
    assert!(decode_oriented(bytes.clone()).is_err());
    assert!(!decodes(&bytes, "image/jxl"));
    assert!(start.elapsed().as_millis() < 1000);
    // over the byte cap: not even parsed
    let mut big = fixture("small.jxl");
    big.resize(mezzotint_core::import::MAX_PICTURE_BYTES + 1, 0);
    assert_eq!(jxl::header(&big), Err(JxlError::TooBig));
}

#[test]
fn jxl_truncated_is_error() {
    for name in ["small.jxl", "container.jxl", "oriented.jxl"] {
        let whole = fixture(name);
        for keep in [2, 8, 20, whole.len() / 2, whole.len() - 1] {
            assert!(jxl::decode(&whole[..keep]).is_err(), "{name} cut at {keep}");
            assert!(!decodes(&whole[..keep], "image/jxl"), "{name} cut at {keep}");
        }
        assert!(decodes(&whole, "image/jxl"), "{name}");
    }
    // a container whose box claims more than there is
    let mut boxed = fixture("container.jxl");
    let n = boxed.len();
    boxed[n - 1] ^= 0xFF;
    boxed.truncate(n - 3);
    assert!(jxl::decode(&boxed).is_err());
}

#[test]
fn jxl_never_panics_on_mutations() {
    for name in ["small.jxl", "container.jxl", "oriented.jxl", "huge-header.jxl"] {
        let whole = fixture(name);
        // one flip a byte, the low bit, the high bit or all of them in turn (all three each took 40 s)
        for i in 0..whole.len() {
            let mut b = whole.clone();
            b[i] ^= [0x01, 0x80, 0xFF][i % 3];
            let _ = jxl::decode(&b);
        }
    }
}

#[test]
fn jxl_thumbnail_made() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images/alpha")).unwrap();
    let lib = Library::locate(d.path().to_path_buf(), &|_| None, None).unwrap();
    let file = "0123456789ab.jxl";
    std::fs::write(lib.images_dir.join("alpha").join(file), fixture("oriented.jxl")).unwrap();
    let webp = thumbnail(&lib, None, "alpha", file, Size::Normal).unwrap();
    let img = image::load_from_memory_with_format(&webp, image::ImageFormat::WebP).unwrap();
    assert_eq!(img.dimensions(), (12, 16), "upright, never enlarged");
}

#[test]
fn picture_mime_jxl() {
    assert_eq!(picture_mime(&fixture("small.jxl")), Some("image/jxl"));
    assert_eq!(picture_mime(&fixture("container.jxl")), Some("image/jxl"));
    assert_eq!(picture_mime(&fixture("exif.jpg")), Some("image/jpeg"));
}

#[test]
fn picture_mime_refuses_avif() {
    // an AVIF's ftyp box: nothing here decodes AVIF, so it isn't a picture the library takes
    let mut avif = vec![0, 0, 0, 0x1C];
    avif.extend_from_slice(b"ftypavif\0\0\0\0avifmif1miaf");
    avif.resize(64, 0);
    assert_eq!(image::guess_format(&avif).ok(), Some(image::ImageFormat::Avif));
    assert_eq!(picture_mime(&avif), None);
}

#[test]
fn import_takes_jxl() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.jxl"), fixture("small.jxl")).unwrap();
    std::fs::write(src.join("b.JXL"), fixture("container.jxl")).unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
    let plan = plan_import(&src).unwrap();
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    assert_eq!((r.imported, r.failed), (2, 0));
    let dir = data.join("images").join(&r.made[0]);
    let mut stored: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().into_string().ok())
        .filter(|n| Path::new(n).extension().is_some_and(|e| e == "jxl"))
        .collect();
    stored.sort();
    assert_eq!(stored.len(), 2, "{stored:?}");
    // stored as it came, its size from the header
    let bytes = std::fs::read(dir.join(&stored[0])).unwrap();
    assert!(bytes == fixture("small.jxl") || bytes == fixture("container.jxl"));
    let meta: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("gallery.json")).unwrap()).unwrap();
    let first = &meta["files"][0];
    assert_eq!(
        (first["width"].as_u64(), first["height"].as_u64()),
        (Some(16), Some(12))
    );
}

#[test]
fn jxl_not_converted_to_webp() {
    let bytes = fixture("exif.jxl");
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("images")).unwrap();
    let lib = Library::locate(dir.path().to_path_buf(), &|_| None, None).unwrap();
    let mut settings: DownloadSettings = read_settings(&lib, None).unwrap();
    settings.convert_to_webp = true;
    settings.strip_exif = true;
    let p = prepare_for_disk(bytes.clone(), "image/jxl", &settings).unwrap();
    assert_eq!(p.mime, "image/jxl");
    assert_eq!(p.bytes, bytes, "byte for byte");
    assert_eq!((p.width, p.height), (Some(16), Some(12)));
}

#[test]
fn jxl_exif_box_read() {
    let m = mezzotint_core::meta_read::read(&fixture("exif.jxl"));
    assert_eq!(m.camera.as_deref(), Some("Canon EOS R5"));
    assert_eq!(m.exposure.time.as_deref(), Some("1/250 s"));
    assert!(!m.stripped_hint, "the hint is a JPEG's");
    // the bare codestream carries none
    assert_eq!(
        mezzotint_core::meta_read::read(&fixture("small.jxl")),
        mezzotint_core::meta_read::PictureMeta::default()
    );
}

#[test]
fn jxl_gets_a_near_copy_hash() {
    let a = mezzotint_core::thumbs::dhash(&fixture("small.jxl")).unwrap();
    assert_eq!(a.len(), 16);
    assert_eq!(
        mezzotint_core::thumbs::dhash(&fixture("container.jxl")),
        Some(a),
        "the same pixels, the same hash"
    );
}

/// Only `jxl.rs` names the decoder, so its caps are the only way in.
#[test]
fn only_jxl_rs_names_jxl_oxide() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let mut stack = vec![std::path::PathBuf::from(root)];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs")
                && path.components().any(|c| c.as_os_str() == "src")
                && !path.ends_with("mezzotint-core/src/jxl.rs")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(!text.contains("jxl_oxide"), "{}", path.display());
            }
        }
    }
}

#[test]
fn import_leaves_out_jxl_with_exif() {
    assert!(jxl::carries_exif(&fixture("exif.jxl")));
    assert!(!jxl::carries_exif(&fixture("small.jxl")));
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.jxl"), fixture("exif.jxl")).unwrap();
    std::fs::write(src.join("b.jxl"), fixture("small.jxl")).unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    let plan = plan_import(&src).unwrap();
    let r = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    assert_eq!((r.imported, r.exif_kept_out, r.failed), (1, 1, 0));
}

#[test]
fn type_jxl_query() {
    use mezzotint_core::query::parse;
    use mezzotint_core::query_sql::PictureScope;
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.jxl"), fixture("small.jxl")).unwrap();
    std::fs::write(src.join("b.png"), fixture("a1111.png")).unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    let r = lib
        .import(&plan_import(&src).unwrap(), Mode::Copy, true, &Progress::default())
        .unwrap();
    assert_eq!(r.imported, 2);
    let now = jiff::Timestamp::from_second(1_796_036_400)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let files = |q: &str| -> Vec<String> {
        let q = parse(q).unwrap();
        let got = lib.pictures_matching(&PictureScope::Library, &q, &now).unwrap();
        got.into_iter().map(|(_, f)| f).collect()
    };
    let jxl = files("type:jxl");
    assert_eq!(jxl.len(), 1);
    assert!(Path::new(&jxl[0]).extension().is_some_and(|e| e == "jxl"), "{jxl:?}");
    assert_eq!(files("-type:jxl").len(), 1);
}

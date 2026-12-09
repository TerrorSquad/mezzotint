#![allow(clippy::unwrap_used)]
use crate::common;

use image::{DynamicImage, ImageFormat, RgbImage};
use mezzotint_core::key::{Key, KeyState};
use mezzotint_core::paths::{Library, LibraryError};
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::thumbs::{Size, decode_oriented, thumb_path, thumbnail};
use std::io::Cursor;
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const G: &str = "alpha";
const F: &str = "0123456789ab.png";

fn lib(data: &Path) -> Library {
    Library::locate(data.to_path_buf(), &|_| None, None).unwrap()
}

fn picture(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([x.to_le_bytes()[0], y.to_le_bytes()[0], 90])
    }));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// A library holding one picture in gallery `alpha`, sealed with `key` when given.
fn library_with(bytes: &[u8], file: &str, key: Option<&Key>) -> (tempfile::TempDir, Library) {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images").join(G)).unwrap();
    let lib = lib(d.path());
    mezzotint_core::stored::write_stored(&lib.images_dir.join(G).join(file), bytes, key).unwrap();
    (d, lib)
}

fn dims(webp: &[u8]) -> (u32, u32) {
    let img = image::load_from_memory_with_format(webp, ImageFormat::WebP).unwrap();
    (img.width(), img.height())
}

#[test]
fn names_are_the_librarys() {
    // thumbnails already in a library are found by these names
    let d = tempfile::tempdir().unwrap();
    let lib = lib(d.path());
    for (size, name) in [
        (Size::Normal, "0123456789ab.webp"),
        (Size::Double, "0123456789ab@2x.webp"),
        (Size::Lqip, "0123456789ab@lqip.webp"),
    ] {
        assert_eq!(thumb_path(&lib, G, F, size), lib.thumbs_dir.join(G).join(name));
    }
}

#[test]
fn makes_missing_thumbnail_sizes() {
    let (_d, lib) = library_with(&picture(1200, 600, ImageFormat::Png), F, None);
    for (size, w, h) in [(Size::Normal, 480, 240), (Size::Double, 960, 480), (Size::Lqip, 20, 10)] {
        assert_eq!(dims(&thumbnail(&lib, None, G, F, size).unwrap()), (w, h));
        assert!(thumb_path(&lib, G, F, size).is_file());
    }
    // never enlarged
    let (_d, lib) = library_with(&picture(300, 200, ImageFormat::Png), F, None);
    assert_eq!(dims(&thumbnail(&lib, None, G, F, Size::Normal).unwrap()), (300, 200));
    assert_eq!(dims(&thumbnail(&lib, None, G, F, Size::Double).unwrap()), (300, 200));
}

#[test]
fn existing_is_reused() {
    let (_d, lib) = library_with(&picture(1200, 600, ImageFormat::Png), F, None);
    let first = thumbnail(&lib, None, G, F, Size::Normal).unwrap();
    let path = thumb_path(&lib, G, F, Size::Normal);
    let mtime = path.metadata().unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(thumbnail(&lib, None, G, F, Size::Normal).unwrap(), first);
    assert_eq!(path.metadata().unwrap().modified().unwrap(), mtime);
    // one already there (any bytes) is served as it is
    std::fs::write(thumb_path(&lib, G, F, Size::Double), b"theirs").unwrap();
    assert_eq!(thumbnail(&lib, None, G, F, Size::Double).unwrap(), b"theirs");
}

#[test]
fn sealed_with_key() {
    let key = Key::parse(K1).unwrap();
    let (_d, lib) = library_with(&picture(1200, 600, ImageFormat::Png), F, Some(&key));
    let bytes = thumbnail(&lib, Some(&key), G, F, Size::Normal).unwrap();
    assert_eq!(dims(&bytes), (480, 240));
    assert!(is_sealed(&std::fs::read(thumb_path(&lib, G, F, Size::Normal)).unwrap()));
}

/// A JPEG whose EXIF says orientation 6 (rotate 90 clockwise): the APP1 segment goes right after the SOI marker.
fn jpeg_with_orientation_6(w: u32, h: u32) -> Vec<u8> {
    let jpeg = picture(w, h, ImageFormat::Jpeg);
    let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01".to_vec(); // big-endian, one entry
    tiff.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0]); // Orientation, SHORT, 1, 6; no next IFD
    let mut app1 = b"\xff\xe1".to_vec();
    app1.extend(u16::try_from(2 + 6 + tiff.len()).unwrap().to_be_bytes());
    app1.extend(b"Exif\0\0");
    app1.extend(tiff);
    [&jpeg[..2], &app1, &jpeg[2..]].concat()
}

#[test]
fn orientation_applied() {
    let (_d, lib) = library_with(&jpeg_with_orientation_6(1200, 600), "0123456789ab.jpg", None);
    // 1200x600 turned upright is 600x1200: a portrait, 480 wide
    assert_eq!(
        dims(&thumbnail(&lib, None, G, "0123456789ab.jpg", Size::Normal).unwrap()),
        (480, 960)
    );
}

#[test]
fn locked_library_is_read_only() {
    let good = Key::parse(K1).unwrap();
    let d = tempfile::tempdir().unwrap();
    let data = d.path();
    std::fs::create_dir_all(data.join("images").join(G)).unwrap();
    // key-check makes the library sealed
    std::fs::copy(common::fixture("key-check-k1"), data.join("key-check")).unwrap();
    let lib = Library::locate(data.to_path_buf(), &|_| None, Some(&good)).unwrap();
    mezzotint_core::stored::write_stored(
        &lib.images_dir.join(G).join(F),
        &picture(600, 600, ImageFormat::Png),
        Some(&good),
    )
    .unwrap();
    let wrong = Key::parse(K2).unwrap();
    for (key, state) in [(Some(&wrong), KeyState::Wrong), (None, KeyState::Missing)] {
        let e = thumbnail(&lib, key, G, F, Size::Normal).unwrap_err();
        assert!(matches!(e, LibraryError::Locked(s) if s == state), "{e:?}");
    }
    assert!(!lib.thumbs_dir.exists());
}

#[test]
fn missing_custom_thumbs_dir_is_not_created() {
    let (d, _) = library_with(&picture(600, 600, ImageFormat::Png), F, None);
    let gone = d.path().join("unplugged-thumbs");
    let thumbs = gone.to_str().unwrap().to_string();
    let lib = Library::locate(
        d.path().to_path_buf(),
        &|k| (k == "THUMBS_DIR").then(|| thumbs.clone()),
        None,
    )
    .unwrap();
    let e = thumbnail(&lib, None, G, F, Size::Normal).unwrap_err();
    assert!(matches!(e, LibraryError::Unplugged(ref p) if *p == gone), "{e:?}");
    assert!(!gone.exists());
}

#[test]
fn refuses_what_it_cannot_make() {
    let (d, lib) = library_with(&picture(600, 600, ImageFormat::Png), F, None);
    for (g, f) in [("../alpha", F), (G, "../x.png"), ("ALPHA", F)] {
        assert!(matches!(
            thumbnail(&lib, None, g, f, Size::Normal),
            Err(LibraryError::BadName(_))
        ));
    }
    // a video: no preview; a missing picture or gallery: not found, and no folder is made
    assert!(matches!(
        thumbnail(&lib, None, G, "0123456789ab.webm", Size::Normal),
        Err(LibraryError::NoPreview(_))
    ));
    assert!(thumbnail(&lib, None, G, "ffffffffffff.png", Size::Normal).is_err());
    assert!(thumbnail(&lib, None, "nope", F, Size::Normal).is_err());
    assert!(!d.path().join("images/nope").exists() && !d.path().join("thumbs/nope").exists());
    // not an image
    std::fs::write(lib.images_dir.join(G).join("aaaaaaaaaaaa.png"), b"junk").unwrap();
    assert!(matches!(
        thumbnail(&lib, None, G, "aaaaaaaaaaaa.png", Size::Normal),
        Err(LibraryError::NoPreview(_))
    ));
}

/// A PNG header claiming 30000 × 30000 (2.7 GB of pixels, under the pixel cap) is refused before decoding: the PNG
/// decoder doesn't hold its output to the image crate's allocation limit. The viewer decodes through here too.
#[test]
fn hostile_png_header_is_refused() {
    let huge = common::png_sized(picture(4, 4, ImageFormat::Png), 30_000, 30_000);
    let err = decode_oriented(huge).unwrap_err().to_string();
    assert!(err.contains("limit"), "{err}");
    assert!(decode_oriented(picture(4, 4, ImageFormat::Png)).is_ok());
}

/// An animated GIF's thumbnail is its first frame: grids never animate (M21).
#[test]
fn thumbnail_first_frame() {
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, Rgba, RgbaImage};
    let mut gif = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut gif);
        for c in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
            let f = Frame::from_parts(
                RgbaImage::from_pixel(32, 32, Rgba(c)),
                0,
                0,
                Delay::from_numer_denom_ms(100, 1),
            );
            enc.encode_frame(f).unwrap();
        }
    }
    let (_d, lib) = library_with(&gif, "0123456789ab.gif", None);
    let thumb = thumbnail(&lib, None, G, "0123456789ab.gif", Size::Normal).unwrap();
    let img = image::load_from_memory_with_format(&thumb, ImageFormat::WebP)
        .unwrap()
        .to_rgb8();
    let [r, g, b] = img.get_pixel(16, 16).0;
    assert!(r > 220 && g < 40 && b < 40, "the first frame, red: {r} {g} {b}");
}

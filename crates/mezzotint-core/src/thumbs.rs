//! Thumbnails: made on demand, named and kept in the library's `thumbs/` folder (WebP).

use crate::decoders::Decoders;
use crate::gallery::{gallery_name, is_video, picture_name, unlocked};
use crate::key::Key;
use crate::paths::{Library, LibraryError};
use crate::stored::{read_stored, write_stored};
use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::{DynamicImage, ImageDecoder};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Normal,
    Double,
    Lqip,
}

impl Size {
    fn suffix(self) -> &'static str {
        match self {
            Size::Normal => "",
            Size::Double => "@2x",
            Size::Lqip => "@lqip",
        }
    }

    /// Its width in pixels (its longer side).
    #[must_use]
    pub fn width(self) -> u32 {
        match self {
            Size::Normal => 480,
            Size::Double => 960,
            Size::Lqip => 20,
        }
    }
}

/// `thumbs/<gallery>/<hash><suffix>.webp`. Names are not checked here; `thumbnail` does.
#[must_use]
pub fn thumb_path(lib: &Library, gallery: &str, file: &str, size: Size) -> PathBuf {
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    lib.thumbs_dir
        .join(gallery)
        .join(format!("{stem}{}.webp", size.suffix()))
}

/// A picture this big decodes to about 100 MB or more (up to 400 MB at 100 megapixels).
pub const BIG_PIXELS: u64 = 25_000_000;

static BIG_DECODE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Held while a picture over `BIG_PIXELS` (by its header) is decoded and in memory, so the background work on many
/// threads (the looks indexer, near-copy hashing) holds one big picture at a time, not one per thread. None for a
/// smaller picture or one whose header won't read (its decode fails fast).
/// ponytail: one global turn; decode at reduced size (JPEG DCT scaling) if big pictures become common.
#[must_use]
pub fn big_picture_turn(bytes: &[u8]) -> Option<std::sync::MutexGuard<'static, ()>> {
    let (w, h) = crate::gallery::dims_of(bytes)?;
    (u64::from(w) * u64::from(h) > BIG_PIXELS)
        .then(|| BIG_DECODE.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// A picture's dHash (None when it won't read), a big picture taking its turn.
#[must_use]
pub fn dhash(bytes: &[u8]) -> Option<String> {
    let _turn = big_picture_turn(bytes);
    if crate::jxl::is_jxl(bytes) {
        // the hash reads formats the image crate knows: a JPEG XL goes in as a lossless PNG of its pixels
        let mut png = Vec::new();
        crate::jxl::decode(bytes)
            .ok()?
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .ok()?;
        return crate::ports::dhash::dhash(&png).ok();
    }
    crate::ports::dhash::dhash(bytes).ok()
}

/// Decoded, turned upright by its EXIF orientation (a JPEG XL by its header's). An animated GIF gives its first
/// frame, and so does an animated JPEG XL. Thumbnails and the app's full-size viewer both decode through here, so a
/// picture stands the same way in both.
#[allow(clippy::needless_pass_by_value)]
// callers hand their buffer over; kept so the viewer is unchanged
// fields skipped: names and queries never reach a profile
#[tracing::instrument(level = "debug", skip_all)]
pub fn decode_oriented(bytes: Vec<u8>) -> Result<DynamicImage, LibraryError> {
    decode(&bytes).map_err(LibraryError::NoPreview)
}

/// Every decode here: JPEG XL through `jxl.rs`, the rest through the image crate, both held to the same caps.
fn decode(bytes: &[u8]) -> Result<DynamicImage, String> {
    if crate::jxl::is_jxl(bytes) {
        return crate::jxl::decode(bytes).map_err(|e| e.to_string());
    }
    decode_image(bytes).map_err(|e| e.to_string())
}

fn decode_image(bytes: &[u8]) -> Result<DynamicImage, image::ImageError> {
    // the image crate's default limits don't hold every decoder's output: the same caps as a download's
    let mut decoder = crate::download::prepare::open(bytes)?;
    let orientation = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    Ok(img)
}

// fields skipped: names and queries never reach a profile
#[tracing::instrument(level = "debug", skip_all)]
fn encode(img: &DynamicImage, width: u32, quality: f32) -> Vec<u8> {
    // the encoder takes 8-bit RGB(A)
    let img = if img.color().has_alpha() {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    };
    // never enlarged: a small picture's thumbnail is the picture's own size
    let img = if img.width() > width {
        // rounded to the nearest pixel, at least 1; u64 so a huge picture can't overflow
        let (w0, h0) = (u64::from(img.width()), u64::from(img.height()));
        let h = ((h0 * u64::from(width) * 2 + w0) / (w0 * 2)).max(1);
        let h = u32::try_from(h).unwrap_or(u32::MAX);
        // fast_image_resize: the same Lanczos3, with SIMD, several times quicker than image's own
        let mut out = DynamicImage::new(width, h, img.color());
        let lanczos = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
        match Resizer::new().resize(&img, &mut out, &lanczos) {
            Ok(()) => out,
            // both sides are the same 8-bit layout, so this is never reached; image's own resize stays as a fallback
            Err(_) => img.resize_exact(width, h, image::imageops::FilterType::Lanczos3),
        }
    } else {
        img
    };
    let (w, h) = (img.width(), img.height());
    match &img {
        DynamicImage::ImageRgba8(rgba) => webp::Encoder::from_rgba(rgba, w, h),
        _ => webp::Encoder::from_rgb(img.as_bytes(), w, h),
    }
    .encode(quality)
    .to_vec()
}

/// The thumbnail's WebP bytes, made (and saved, sealed with a key) when it isn't there yet; never made twice.
/// Lqip comes from the 480 px one, which is made first if needed.
pub fn thumbnail(
    lib: &Library,
    key: Option<&Key>,
    gallery: &str,
    file: &str,
    size: Size,
) -> Result<Vec<u8>, LibraryError> {
    unlocked(lib, key)?;
    make_thumbnail(lib, key, None, gallery, file, size)
}

/// `thumbnail` once the key is known to open the library.
// fields skipped: names and queries never reach a profile
#[tracing::instrument(level = "debug", skip_all)]
pub(crate) fn make_thumbnail(
    lib: &Library,
    key: Option<&Key>,
    decoders: Option<&dyn Decoders>,
    gallery: &str,
    file: &str,
    size: Size,
) -> Result<Vec<u8>, LibraryError> {
    if !gallery_name(gallery) || !picture_name(file) {
        return Err(LibraryError::BadName(format!("{gallery}/{file}")));
    }
    let out = thumb_path(lib, gallery, file, size);
    match read_stored(&out, key) {
        Ok(bytes) => return Ok(bytes),
        Err(e) if e.not_found() => {}
        Err(e) => return Err(e.into()),
    }
    if is_video(file) {
        return Err(LibraryError::NoPreview(file.to_string()));
    }
    let (source, quality) = if size == Size::Lqip {
        (make_thumbnail(lib, key, decoders, gallery, file, Size::Normal)?, 40.0)
    } else {
        // read errors (not found, sealed with no key) pass through; the images folder is never created
        (read_stored(&lib.images_dir.join(gallery).join(file), key)?, 70.0)
    };
    let no_preview = || LibraryError::NoPreview(file.to_string());
    // a format only a plugin reads goes to its decoder at a reduced size, held to the caps; without one it has no
    // thumbnail, and nothing is written
    let route = decoders.and_then(|d| d.route(file, crate::decoders::head(&source)).map(|r| (d, r)));
    let img = match route {
        Some((d, route)) => DynamicImage::ImageRgba8(
            d.decode(&route, &source, Some(crate::decoders::THUMB_MAX_SIDE))
                .map_err(|_| no_preview())?,
        ),
        None => decode(&source).map_err(|_| no_preview())?,
    };
    let bytes = encode(&img, size.width(), quality);
    // a custom thumbnails folder (THUMBS_DIR) that's gone is an unplugged drive: never made again on the system disk
    if lib.thumbs_dir != lib.data_dir.join("thumbs") && !lib.thumbs_dir.is_dir() {
        return Err(LibraryError::Unplugged(lib.thumbs_dir.clone()));
    }
    crate::fsio::create_dir_all(&lib.thumbs_dir.join(gallery))?;
    write_stored(&out, &bytes, key)?;
    Ok(bytes)
}

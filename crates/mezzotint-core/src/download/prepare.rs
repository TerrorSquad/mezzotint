//! A downloaded picture as the settings want it on disk, as the reference's `prepareForDisk`
//! (server/utils/scraper.ts): re-encoded as WebP when that is smaller (`convertTo`), without EXIF (camera, GPS) when
//! asked (`stripExif`). Also `decodes` (a picture cut off on the way fails) and `withoutJpegExif`.
//!
//! Everything here is CPU-bound: callers run it on the blocking pool.

use super::settings::DownloadSettings;
use super::store::Prepared;
use crate::gallery::dims_of;
use crate::limits::{MAX_ALLOC, MAX_PIXELS};
use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::tiff::TiffEncoder;
use image::codecs::webp::WebPDecoder;
use image::error::{LimitError, LimitErrorKind};
use image::metadata::Orientation;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageError, ImageReader, Limits};
use std::io::Cursor;

/// The reference's `DECODABLE`, less AVIF (there is no AVIF decoder here, so AVIF is stored as it came), plus JPEG XL
/// (checked by `decodes`, never converted or re-encoded: see `prepare_for_disk`).
pub const DECODABLE: &[&str] = &[
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "image/tiff",
    "image/jxl",
];

/// The most the frames of an animated GIF may take, as RGBA canvases held for the WebP encoder; past it the GIF is
/// stored as it came.
const MAX_FRAMES_BYTES: u64 = 512 << 20;

/// libwebp's largest side.
const WEBP_MAX: u32 = 16383;

fn limits() -> Limits {
    let mut l = Limits::default();
    l.max_alloc = Some(MAX_ALLOC);
    l
}

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum PrepareError {
    /// `stripExif` is on and the EXIF couldn't be taken out: the picture is not stored with it.
    #[error("The picture's EXIF (camera, GPS) couldn't be removed")]
    Exif,
}

/// A decoder held to the pixel and allocation caps. Every decode of a picture that came from outside goes through
/// here (thumbnails and the viewer too), so a hostile header can't allocate gigabytes.
pub(crate) fn open(bytes: &[u8]) -> Result<impl ImageDecoder + '_, ImageError> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits());
    let decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(ImageError::Limits(LimitError::from_kind(
            LimitErrorKind::DimensionError,
        )));
    }
    // not every decoder holds its output to `max_alloc`: the decoded pixels are checked here
    if decoder.total_bytes() > MAX_ALLOC {
        return Err(ImageError::Limits(LimitError::from_kind(
            LimitErrorKind::InsufficientMemory,
        )));
    }
    Ok(decoder)
}

/// The reference's `decodes`: true when the picture decodes to the last pixel, so a file cut off or damaged on the
/// way fails. Types outside `DECODABLE` are taken as they come. An animated GIF is checked by its first frame, as
/// sharp does without `animated`. A picture too big to decode within `MAX_ALLOC` (but within the reference's pixel
/// cap) passes on its header alone, and a JPEG on its end marker.
#[must_use]
pub fn decodes(bytes: &[u8], mime: &str) -> bool {
    if !DECODABLE.contains(&mime) {
        return true;
    }
    // The JPEG decoder fills a cut-off scan with grey instead of failing (libjpeg warns, and sharp's
    // failOn: 'truncated' turns that warning into a failure): a JPEG must reach its end-of-image marker.
    if mime == "image/jpeg" && !ends_jpeg(bytes) {
        return false;
    }
    if mime == "image/jxl" {
        return crate::jxl::decode(bytes).is_ok();
    }
    match open(bytes).and_then(DynamicImage::from_decoder) {
        Ok(_) => true,
        Err(ImageError::Limits(e)) => matches!(e.kind(), LimitErrorKind::InsufficientMemory),
        Err(_) => false,
    }
}

/// Whether a JPEG's end-of-image marker (FF D9) comes after its first scan. Data after it is fine (motion photos
/// append a video there, and libjpeg stops at the marker); one inside an EXIF thumbnail, before the scan, doesn't
/// count. Inside the scan's coded data an FF is always followed by 00 or a restart marker, so it can't be mistaken.
fn ends_jpeg(b: &[u8]) -> bool {
    let mut i = 2;
    while i + 4 <= b.len() && b[i] == 0xff && b[i + 1] != 0xda {
        i += 2 + usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
    }
    b.get(i..).unwrap_or(&[]).windows(2).any(|w| w == [0xff, 0xd9])
}

/// The reference's `withoutJpegExif`, byte for byte: the EXIF and XMP (APP1) segments of a JPEG dropped without
/// re-encoding, up to the start of scan.
#[must_use]
pub fn without_jpeg_exif(buf: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(buf.len());
    out.extend_from_slice(&buf[..buf.len().min(2)]);
    let mut i = 2;
    while i + 4 <= buf.len() && buf[i] == 0xff && buf[i + 1] != 0xda {
        let end = i + 2 + usize::from(u16::from_be_bytes([buf[i + 2], buf[i + 3]]));
        if buf[i + 1] != 0xe1 {
            out.extend_from_slice(&buf[i..end.min(buf.len())]);
        }
        i = end;
    }
    // from the start of scan on: the picture itself (JS subarray past the end is empty)
    out.extend_from_slice(buf.get(i..).unwrap_or(&[]));
    out
}

fn prepared(bytes: Vec<u8>, mime: &str) -> Prepared {
    let dims = dims_of(&bytes);
    Prepared {
        bytes,
        mime: mime.to_string(),
        width: dims.map(|d| d.0),
        height: dims.map(|d| d.1),
    }
}

/// Decoded within the caps and turned upright by its EXIF orientation (an animation gives its first frame).
fn upright(bytes: &[u8]) -> Option<DynamicImage> {
    let mut decoder = open(bytes).ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    Some(img)
}

/// libwebp's lossy encoding of one still picture, as 8-bit RGB(A).
pub(crate) fn webp_still(img: &DynamicImage, quality: f32) -> Option<Vec<u8>> {
    let (w, h) = (img.width(), img.height());
    if w > WEBP_MAX || h > WEBP_MAX {
        return None;
    }
    let (rgb, rgba);
    let enc = if img.color().has_alpha() {
        rgba = img.to_rgba8();
        webp::Encoder::from_rgba(&rgba, w, h)
    } else {
        rgb = img.to_rgb8();
        webp::Encoder::from_rgb(&rgb, w, h)
    };
    enc.encode_simple(false, quality).ok().map(|m| m.to_vec())
}

/// What a GIF is for conversion.
enum Gif {
    Still,
    Animated(Vec<image::Frame>),
    /// Too big to hold, or a frame that won't decode: stored as it came, never flattened to a still.
    Skip,
}

/// The frames of a GIF, composited onto its canvas, read one at a time so a huge canvas or a flood of frames stops
/// at `MAX_FRAMES_BYTES` instead of filling the memory.
fn gif_frames(bytes: &[u8]) -> Gif {
    let Ok(mut decoder) = GifDecoder::new(Cursor::new(bytes)) else {
        return Gif::Skip;
    };
    if decoder.set_limits(limits()).is_err() {
        return Gif::Skip;
    }
    let (w, h) = decoder.dimensions();
    let frame_bytes = u64::from(w) * u64::from(h) * 4;
    let mut frames = Vec::new();
    let mut it = decoder.into_frames();
    loop {
        // checked before the next frame is decoded: its canvas is allocated then
        if frame_bytes.saturating_mul(frames.len() as u64 + 1) > MAX_FRAMES_BYTES {
            return Gif::Skip;
        }
        match it.next() {
            None => break,
            Some(Ok(f)) => frames.push(f),
            Some(Err(_)) => return Gif::Skip,
        }
    }
    match frames.len() {
        0 => Gif::Skip,
        1 => Gif::Still,
        _ => Gif::Animated(frames),
    }
}

/// An animated WebP at `quality`, with each frame's delay. libwebp gives the last frame the others' average delay
/// (the encoder wrapper sends no end time).
fn webp_animated(frames: &[image::Frame], quality: f32) -> Option<Vec<u8>> {
    let (w, h) = frames.first()?.buffer().dimensions();
    if w > WEBP_MAX || h > WEBP_MAX {
        return None;
    }
    let mut config = webp::WebPConfig::new().ok()?;
    config.quality = quality;
    let mut enc = webp::AnimEncoder::new(w, h, &config);
    let mut at = 0i32;
    for f in frames {
        enc.add_frame(webp::AnimFrame::from_rgba(f.buffer(), w, h, at));
        let (num, den) = f.delay().numer_denom_ms();
        at = at.saturating_add(i32::try_from(num / den.max(1)).unwrap_or(i32::MAX));
    }
    enc.try_encode().ok().map(|m| m.to_vec())
}

/// The upright pixels encoded again in `mime`'s format: JPEG at quality 92, PNG lossless, WebP at quality 92, TIFF as
/// the `image` crate writes it (sharp's `toFormat(format, { quality: 92 })`).
fn reencode(img: &DynamicImage, mime: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match mime {
        "image/jpeg" => {
            let img = match img {
                DynamicImage::ImageLuma8(_) => img.clone(),
                _ => DynamicImage::ImageRgb8(img.to_rgb8()),
            };
            img.write_with_encoder(JpegEncoder::new_with_quality(&mut out, 92))
                .ok()?;
        }
        "image/png" => img.write_with_encoder(PngEncoder::new(&mut out)).ok()?,
        "image/webp" => return webp_still(img, 92.0),
        "image/tiff" => img.write_with_encoder(TiffEncoder::new(Cursor::new(&mut out))).ok()?,
        _ => return None,
    }
    Some(out)
}

/// A WebP without its `EXIF` and `XMP ` chunks, cut from the RIFF without re-encoding (still or animated), the
/// VP8X flags for them cleared and the RIFF size written again. None when the file isn't a well-formed RIFF.
fn without_webp_exif(buf: &[u8]) -> Option<Vec<u8>> {
    if buf.len() < 12 || &buf[..4] != b"RIFF" || &buf[8..12] != b"WEBP" {
        return None;
    }
    // what the RIFF says it holds: anything after it isn't part of the picture
    let riff_end = usize::try_from(u32::from_le_bytes(buf[4..8].try_into().ok()?))
        .ok()?
        .saturating_add(8);
    let buf = &buf[..riff_end.min(buf.len())];
    let mut out = buf[..12].to_vec();
    let mut i = 12;
    while i < buf.len() {
        let head = buf.get(i..i + 8)?;
        let size = usize::try_from(u32::from_le_bytes(head[4..8].try_into().ok()?)).ok()?;
        let end = i.checked_add(8 + size)?;
        // chunks are padded to an even size; a missing last pad byte is tolerated, as decoders do
        let padded = (end + (size & 1)).min(buf.len());
        let chunk = buf.get(i..end).map(|_| &buf[i..padded])?;
        match &head[..4] {
            b"EXIF" | b"XMP " => {}
            b"VP8X" if size >= 1 => {
                let at = out.len() + 8;
                out.extend_from_slice(chunk);
                out[at] &= !0x0c; // EXIF (0x08) and XMP (0x04)
            }
            _ => out.extend_from_slice(chunk),
        }
        i = padded;
    }
    let riff = u32::try_from(out.len() - 8).ok()?;
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    Some(out)
}

/// When the EXIF can't be taken out the usual way: a JPEG loses its APP1 segments, a WebP its EXIF chunk (both
/// without decoding; a turned one stays turned). Anything else fails rather than be stored with its EXIF.
fn strip_by_cutting(bytes: &[u8], mime: &str) -> Result<Vec<u8>, PrepareError> {
    match mime {
        "image/jpeg" => Ok(without_jpeg_exif(bytes)),
        "image/webp" => without_webp_exif(bytes).ok_or(PrepareError::Exif),
        _ => Err(PrepareError::Exif),
    }
}

/// `stripExif`'s half of `prepareForDisk`: `Ok(None)` when there is no EXIF, else the bytes without it. It fails
/// closed: a picture whose EXIF can't be read or removed is cut by hand where possible, else it's an error.
///
/// TIFF holds EXIF and GPS as tags of its own, which neither the `image` crate nor the reference's sharp report as
/// EXIF (the reference stores such a TIFF with its GPS): here every TIFF is encoded again, which drops them.
fn without_exif(bytes: &[u8], mime: &str) -> Result<Option<Vec<u8>>, PrepareError> {
    let Ok(mut decoder) = open(bytes) else {
        return strip_by_cutting(bytes, mime).map(Some);
    };
    match decoder.exif_metadata() {
        Ok(Some(_)) => {}
        Ok(None) if mime == "image/tiff" => {}
        Ok(None) => return Ok(None),
        Err(_) => return strip_by_cutting(bytes, mime).map(Some),
    }
    let Ok(orientation) = decoder.orientation() else {
        return strip_by_cutting(bytes, mime).map(Some);
    };
    if mime == "image/jpeg" && orientation == Orientation::NoTransforms {
        return Ok(Some(without_jpeg_exif(bytes)));
    }
    // upright, or animated (sharp never turns an animation): the chunks are cut, the animation kept
    if mime == "image/webp"
        && (orientation == Orientation::NoTransforms
            || WebPDecoder::new(Cursor::new(bytes)).is_ok_and(|d| d.has_animation()))
    {
        return strip_by_cutting(bytes, mime).map(Some);
    }
    let Ok(mut img) = DynamicImage::from_decoder(decoder) else {
        return strip_by_cutting(bytes, mime).map(Some);
    };
    img.apply_orientation(orientation);
    match reencode(&img, mime) {
        Some(out) => Ok(Some(out)),
        None => strip_by_cutting(bytes, mime).map(Some),
    }
}

/// The reference's `prepareForDisk`, branch for branch:
/// - neither setting, or a type outside `DECODABLE`: the bytes as they came;
/// - `convert_to_webp` and not WebP already: WebP at quality 85 (an animated GIF stays animated; a still picture is
///   turned upright by its EXIF orientation first), kept only when smaller than the input;
/// - `strip_exif` and EXIF present: a JPEG standing upright loses its APP1 segments and a WebP its EXIF chunks
///   without re-encoding; anything else is turned upright and encoded again in its own format.
///
/// Width and height come from the output's header. With `strip_exif` on, a picture whose EXIF can't be removed is
/// an error, never stored with it.
pub fn prepare_for_disk(bytes: Vec<u8>, mime: &str, s: &DownloadSettings) -> Result<Prepared, PrepareError> {
    // JPEG XL is stored as it came: already smaller than WebP (converting would lose quality), and its `Exif` box is
    // left in place in M30 (ADR 0024, owner answer 1)
    if (!s.convert_to_webp && !s.strip_exif) || !DECODABLE.contains(&mime) || mime == "image/jxl" {
        return Ok(prepared(bytes, mime));
    }
    if s.convert_to_webp && mime != "image/webp" {
        let gif = if mime == "image/gif" {
            gif_frames(&bytes)
        } else {
            Gif::Still
        };
        let out = match gif {
            Gif::Animated(frames) => webp_animated(&frames, 85.0),
            Gif::Skip => None,
            Gif::Still => upright(&bytes).and_then(|img| webp_still(&img, 85.0)),
        };
        // a converted WebP carries no EXIF
        if let Some(out) = out.filter(|o| o.len() < bytes.len()) {
            return Ok(prepared(out, "image/webp"));
        }
    }
    if !s.strip_exif {
        return Ok(prepared(bytes, mime));
    }
    Ok(match without_exif(&bytes, mime)? {
        Some(out) => prepared(out, mime),
        None => prepared(bytes, mime),
    })
}

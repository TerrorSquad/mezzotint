//! JPEG XL (ADR 0024): the sniff, the header read and a capped decode. The only file naming `jxl_oxide`.
//!
//! The decoder is handed the codestream alone: a container's `jxlc` / `jxlp` boxes are joined here first, so
//! jxl-oxide never sees an auxiliary box (it inflates a Brotli-compressed `brob` box whole, with no cap). The header
//! is read on its own and checked against the same caps as every other format (`limits.rs`, `MAX_PICTURE_BYTES`)
//! before any frame is fed or a pixel buffer exists; jxl-oxide's own allocation tracker holds the decode to
//! `MAX_ALLOC` as well. The first frame only (an animation is a still), rendered to 8-bit sRGB, turned upright by the
//! header's orientation as `thumbs::decode_oriented` turns other formats by their EXIF.

use std::borrow::Cow;

use image::metadata::Orientation;
use image::{DynamicImage, GrayAlphaImage, GrayImage, RgbImage, RgbaImage};
use jxl_oxide::{
    AllocTracker, EnumColourEncoding, InitializeResult, JxlImage, JxlThreadPool, PixelFormat, RenderingIntent,
};

use crate::import::MAX_PICTURE_BYTES;
use crate::limits::{MAX_ALLOC, MAX_PIXELS};

/// A bare codestream's signature.
const CODESTREAM: [u8; 2] = [0xFF, 0x0A];
/// The ISO BMFF container's signature box.
const CONTAINER: [u8; 12] = [0, 0, 0, 0x0C, b'J', b'X', b'L', b' ', 0x0D, 0x0A, 0x87, 0x0A];
/// How much of the codestream is fed at a time while looking for the end of the header.
const STEP: usize = 4096;

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum JxlError {
    #[error("not a JPEG XL picture")]
    NotJxl,
    #[error("the JPEG XL picture is too big to open here")]
    TooBig,
    #[error("the JPEG XL picture is cut off")]
    Truncated,
    #[error("the JPEG XL picture is damaged: {0}")]
    Damaged(String),
    #[error("CMYK JPEG XL pictures can't be shown")]
    Unsupported,
}

fn damaged(e: &impl std::fmt::Display) -> JxlError {
    JxlError::Damaged(e.to_string())
}

/// Whether the bytes start as a JPEG XL codestream or container does.
#[must_use]
pub fn is_jxl(bytes: &[u8]) -> bool {
    bytes.starts_with(&CODESTREAM) || bytes.starts_with(&CONTAINER)
}

/// What the container's boxes hold: the codestream (joined from `jxlp` parts when split) and the first plain `Exif`
/// box's payload. A bare codestream is itself.
struct Parts<'a> {
    codestream: Cow<'a, [u8]>,
    exif: Option<&'a [u8]>,
    /// A Brotli-compressed box (`brob`), which may hold EXIF or XMP we don't read.
    compressed: bool,
}

fn parts(bytes: &[u8]) -> Result<Parts<'_>, JxlError> {
    if bytes.len() > MAX_PICTURE_BYTES {
        return Err(JxlError::TooBig);
    }
    if bytes.starts_with(&CODESTREAM) {
        return Ok(Parts {
            codestream: Cow::Borrowed(bytes),
            exif: None,
            compressed: false,
        });
    }
    if !bytes.starts_with(&CONTAINER) {
        return Err(JxlError::NotJxl);
    }
    let (mut whole, mut split, mut exif, mut compressed) = (None, Vec::new(), None, false);
    let mut at = 0usize;
    while at < bytes.len() {
        let head = bytes.get(at..at + 8).ok_or(JxlError::Truncated)?;
        let size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let kind = [head[4], head[5], head[6], head[7]];
        let (start, end) = match size {
            0 => (at + 8, bytes.len()),
            1 => {
                let large = bytes.get(at + 8..at + 16).ok_or(JxlError::Truncated)?;
                let large = u64::from_be_bytes(large.try_into().map_err(|_| JxlError::Truncated)?);
                let end = usize::try_from(large)
                    .ok()
                    .and_then(|l| at.checked_add(l))
                    .ok_or(JxlError::Truncated)?;
                (at + 16, end)
            }
            n => (
                at + 8,
                at.checked_add(usize::try_from(n).map_err(|_| JxlError::Truncated)?)
                    .ok_or(JxlError::Truncated)?,
            ),
        };
        if end < start || end > bytes.len() {
            return Err(JxlError::Truncated);
        }
        let payload = &bytes[start..end];
        match &kind {
            b"jxlc" => whole = Some(payload),
            // a part's index (4 bytes, the top bit marking the last) and then its bytes, in order
            b"jxlp" => split.push(payload.get(4..).ok_or(JxlError::Truncated)?),
            b"Exif" if exif.is_none() => exif = Some(payload),
            b"brob" => compressed = true,
            _ => {}
        }
        at = end;
    }
    let codestream = match (whole, split.is_empty()) {
        (Some(c), true) => Cow::Borrowed(c),
        (None, false) => Cow::Owned(split.concat()),
        (None, true) => return Err(JxlError::Truncated),
        (Some(_), false) => return Err(JxlError::Damaged("both jxlc and jxlp boxes".into())),
    };
    Ok(Parts {
        codestream,
        exif,
        compressed,
    })
}

/// Reads bits least significant first, as the codestream is written.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn read(&mut self, n: usize) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..n {
            let byte = self.bytes.get(self.at / 8)?;
            v |= u64::from((byte >> (self.at % 8)) & 1) << i;
            self.at += 1;
        }
        Some(v)
    }

    /// The `U32(1 + u(9), 1 + u(13), 1 + u(18), 1 + u(30))` distribution a side's length is written in.
    fn side(&mut self, small: bool) -> Option<u64> {
        if small {
            return Some((self.read(5)? + 1) * 8);
        }
        let bits = [9, 13, 18, 30][usize::try_from(self.read(2)?).ok()?];
        Some(self.read(bits)? + 1)
    }
}

/// A bare codestream's width and height from its `SizeHeader`, read here before the decoder is handed a byte, so a
/// hostile size is refused whatever the decoder would ask for next. `None` when the bytes run out.
fn size_header(codestream: &[u8]) -> Option<(u64, u64)> {
    let mut r = Bits {
        bytes: codestream.get(2..)?,
        at: 0,
    };
    let small = r.read(1)? == 1;
    let height = r.side(small)?;
    let width = match r.read(3)? {
        0 => r.side(small)?,
        1 => height,
        2 => height * 12 / 10,
        3 => height * 4 / 3,
        4 => height * 3 / 2,
        5 => height * 16 / 9,
        6 => height * 5 / 4,
        _ => height * 2,
    };
    Some((width, height))
}

/// Over the pixel cap, or over the allocation cap at `channels` f32 samples a pixel.
fn over_caps(pixels: u64, channels: u64) -> bool {
    pixels > MAX_PIXELS || pixels.saturating_mul(channels).saturating_mul(4) > MAX_ALLOC
}

/// The decoder with its header read and checked against the caps, and how much of `codestream` it has taken.
fn open(codestream: &[u8]) -> Result<(JxlImage, usize), JxlError> {
    // at least one channel; the decoder's own header gives the true count below
    let (w, h) = size_header(codestream).ok_or(JxlError::Truncated)?;
    if over_caps(w.saturating_mul(h), 1) {
        return Err(JxlError::TooBig);
    }
    let tracker = AllocTracker::with_limit(usize::try_from(MAX_ALLOC).unwrap_or(usize::MAX));
    let mut uninit = JxlImage::builder()
        .pool(JxlThreadPool::none())
        .alloc_tracker(tracker)
        .build_uninit();
    let (mut taken, mut end) = (0usize, 0usize);
    let image = loop {
        if end == codestream.len() && end != 0 {
            return Err(JxlError::Truncated);
        }
        end = (end + STEP).min(codestream.len());
        taken += uninit.feed_bytes(&codestream[taken..end]).map_err(|e| damaged(&e))?;
        match uninit.try_init().map_err(|e| damaged(&e))? {
            InitializeResult::NeedMoreData(u) => uninit = u,
            InitializeResult::Initialized(image) => break image,
        }
    };
    let header = image.image_header();
    let pixels = u64::from(header.width_with_orientation()) * u64::from(header.height_with_orientation());
    let colour = if header.metadata.grayscale() { 1 } else { 3 };
    let channels = colour + header.metadata.ec_info.len() as u64;
    // jxl-oxide renders every channel as f32 before our 8-bit copy
    if over_caps(pixels, channels) {
        return Err(JxlError::TooBig);
    }
    Ok((image, taken))
}

fn orientation(n: u32) -> Orientation {
    u8::try_from(n)
        .ok()
        .and_then(Orientation::from_exif)
        .unwrap_or(Orientation::NoTransforms)
}

/// The picture's width and height as stored (before its orientation is applied) and its orientation, from the
/// header alone. Refused when over the caps.
pub fn header(bytes: &[u8]) -> Result<(u32, u32, Orientation), JxlError> {
    let parts = parts(bytes)?;
    let (image, _) = open(&parts.codestream)?;
    let h = image.image_header();
    Ok((h.size.width, h.size.height, orientation(h.metadata.orientation)))
}

/// The first frame as 8-bit sRGB, upright.
pub fn decode(bytes: &[u8]) -> Result<DynamicImage, JxlError> {
    let parts = parts(bytes)?;
    let cs = &parts.codestream;
    let (mut image, mut taken) = open(cs)?;
    while taken < cs.len() {
        let n = image.feed_bytes(&cs[taken..]).map_err(|e| damaged(&e))?;
        if n == 0 {
            break;
        }
        taken += n;
    }
    if image.num_loaded_keyframes() == 0 {
        return Err(JxlError::Truncated);
    }
    let format = image.pixel_format();
    if format.has_black() {
        return Err(JxlError::Unsupported);
    }
    image.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    let render = image.render_frame(0).map_err(|e| damaged(&e))?;
    let mut stream = render.stream();
    let (w, h, c) = (stream.width(), stream.height(), stream.channels());
    let len = usize::try_from(u64::from(w) * u64::from(h) * u64::from(c)).map_err(|_| JxlError::TooBig)?;
    let mut buf = vec![0u8; len];
    stream.write_to_buffer(&mut buf);
    let bad = || JxlError::Damaged("the rendered frame's size doesn't match".into());
    Ok(match (format, c) {
        (PixelFormat::Gray, 1) => DynamicImage::ImageLuma8(GrayImage::from_raw(w, h, buf).ok_or_else(bad)?),
        (PixelFormat::Graya, 2) => DynamicImage::ImageLumaA8(GrayAlphaImage::from_raw(w, h, buf).ok_or_else(bad)?),
        (PixelFormat::Rgb, 3) => DynamicImage::ImageRgb8(RgbImage::from_raw(w, h, buf).ok_or_else(bad)?),
        (PixelFormat::Rgba, 4) => DynamicImage::ImageRgba8(RgbaImage::from_raw(w, h, buf).ok_or_else(bad)?),
        _ => return Err(bad()),
    })
}

/// The first plain `Exif` box's TIFF block (after its 4-byte offset), for `meta_read`. A Brotli-compressed (`brob`)
/// one isn't read: inflating it would need a cap jxl-oxide doesn't give.
#[must_use]
pub fn exif(bytes: &[u8]) -> Option<&[u8]> {
    let payload = parts(bytes).ok()?.exif?;
    let offset = u32::from_be_bytes(payload.get(..4)?.try_into().ok()?);
    payload.get(4..)?.get(usize::try_from(offset).ok()?..)
}

/// Whether a container carries an `Exif` box, or a compressed box that may hide one: an import (which promises EXIF
/// taken out) leaves such a picture out rather than store it with its camera data. A bare codestream carries none.
#[must_use]
pub fn carries_exif(bytes: &[u8]) -> bool {
    parts(bytes).is_ok_and(|p| p.exif.is_some() || p.compressed)
}

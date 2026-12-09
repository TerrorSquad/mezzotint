//! Copy picture (ADR 0019): the picture as a PNG on the clipboard, decoded in memory and never written to a file.
//! In an encrypted library it leaves again after `CLEAR_AFTER`, at a lock and at quit; the panic key takes it in any
//! library. Each time only while the clipboard still holds it: what is there is read back and its bytes compared by
//! digest (X11, Wayland and macOS all read an image back), so something copied since is never touched.

use gpui_kit::{App, ClipboardEntry, ClipboardItem, Image, ImageFormat};
use image::DynamicImage;
use sha2::{Digest as _, Sha256};
use std::io::Cursor;
use std::time::Duration;

/// How long a picture copied from an encrypted library stays on the clipboard.
pub const CLEAR_AFTER: Duration = Duration::from_secs(60);
/// The panic reads the clipboard only after the cover's frame; a window that draws no frame (minimised before its
/// next one) has it read after this instead.
pub const COVER_WAIT: Duration = Duration::from_secs(1);
/// The largest picture Copy picture takes: 64 megapixels (256 MB decoded).
pub const MAX_COPY_PIXELS: u64 = 64_000_000;

/// The toasts after a copy.
pub const COPIED_KEYED: &str = "Copied. It leaves the clipboard in a minute.";
pub const COPIED: &str = "Copied.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyError {
    /// Over `MAX_COPY_PIXELS`.
    TooLarge,
    /// Not a picture the decoders read (a video, a damaged file).
    NotAPicture,
    /// The file didn't read (unplugged, gone).
    Unreadable,
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CopyError::TooLarge => "This picture is too large to copy.",
            CopyError::NotAPicture => "Only a picture can be copied.",
            CopyError::Unreadable => "The picture couldn't be read, so nothing was copied.",
        })
    }
}

/// A copy asked for (`viewer.copy`, `selection.copy`): the app reads, decodes and puts it on the clipboard.
#[derive(Debug, Clone)]
pub struct CopyAsk {
    pub gallery: String,
    pub file: String,
}

/// The picture as PNG, upright as the viewer shows it; "too large to copy" above `MAX_COPY_PIXELS`, from its header
/// before anything is decoded. Blocking: off the UI thread.
pub fn png_of(bytes: &[u8]) -> Result<Vec<u8>, CopyError> {
    let (w, h) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| CopyError::NotAPicture)?
        .into_dimensions()
        .map_err(|_| CopyError::NotAPicture)?;
    if u64::from(w) * u64::from(h) > MAX_COPY_PIXELS {
        return Err(CopyError::TooLarge);
    }
    // the decoders' own pixel and memory caps hold here too
    let img = mezzotint_core::thumbs::decode_oriented(bytes.to_vec()).map_err(|_| CopyError::NotAPicture)?;
    // 8 bits a channel, which every app pasting a PNG reads
    let img = if img.color().has_alpha() {
        DynamicImage::from(img.into_rgba8())
    } else {
        DynamicImage::from(img.into_rgb8())
    };
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|_| CopyError::NotAPicture)?;
    Ok(out.into_inner())
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Puts `png` on the clipboard; the digest of what was written, for `clear_if_ours`.
pub fn write(cx: &mut App, png: Vec<u8>) -> [u8; 32] {
    let ours = digest(&png);
    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png)));
    ours
}

/// Clears the clipboard when it still holds `ours` (a digest of the bytes written); else leaves it.
pub fn clear_if_ours(cx: &mut App, ours: &[u8; 32]) {
    let held = cx.read_from_clipboard().is_some_and(|item| {
        item.entries()
            .iter()
            .any(|e| matches!(e, ClipboardEntry::Image(i) if digest(i.bytes()) == *ours))
    });
    if held {
        cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::{CopyError, MAX_COPY_PIXELS, png_of};

    /// A PNG's signature and header claiming `w`×`h`, and no pixels: enough for the size check.
    fn header_only(w: u32, h: u32) -> Vec<u8> {
        let mut chunk = b"IHDR".to_vec();
        chunk.extend(w.to_be_bytes());
        chunk.extend(h.to_be_bytes());
        chunk.extend([8, 0, 0, 0, 0]);
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(13u32.to_be_bytes());
        png.extend(&chunk);
        png.extend(crc32(&chunk).to_be_bytes());
        // an empty IDAT: the header is read up to the first pixel data
        png.extend(0u32.to_be_bytes());
        png.extend(b"IDAT");
        png.extend(crc32(b"IDAT").to_be_bytes());
        png
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for b in bytes {
            crc ^= u32::from(*b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn too_large_refused() {
        assert_eq!(png_of(&header_only(8001, 8000)), Err(CopyError::TooLarge));
        assert!(u64::from(8001u32) * 8000 > MAX_COPY_PIXELS);
        // at the cap it gets past the size check, and fails only for having no pixels
        assert_eq!(png_of(&header_only(8000, 8000)), Err(CopyError::NotAPicture));
        assert_eq!(png_of(b"not a picture"), Err(CopyError::NotAPicture));
    }

    #[test]
    fn png_is_the_picture() {
        let shade = |v: u32| u8::try_from(v * 40).unwrap();
        let picture = image::RgbImage::from_fn(5, 3, |x, y| image::Rgb([shade(x), shade(y), 7]));
        let mut bmp = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        let png = png_of(bmp.get_ref()).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert_eq!(image::load_from_memory(&png).unwrap().to_rgb8(), picture);
    }
}

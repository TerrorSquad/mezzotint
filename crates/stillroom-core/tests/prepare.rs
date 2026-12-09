//! Preparing pictures for disk: `convertTo` WebP, `stripExif` and `decodes`.
#![allow(clippy::unwrap_used)]
use crate::common;
use common::{crc32, png_sized};

use image::codecs::gif::{GifEncoder, Repeat};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, Delay, DynamicImage, Frame, ImageDecoder, ImageFormat, RgbImage, RgbaImage};
use std::io::Cursor;
use stillroom_core::download::prepare::{PrepareError, decodes, prepare_for_disk, without_jpeg_exif};
use stillroom_core::download::settings::{DownloadSettings, read_settings};
use stillroom_core::paths::Library;

fn settings(convert: bool, strip: bool) -> DownloadSettings {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("images")).unwrap();
    let lib = Library::locate(dir.path().to_path_buf(), &|_| None, None).unwrap();
    let mut s = read_settings(&lib, None, &|_| None).unwrap();
    s.convert_to_webp = convert;
    s.strip_exif = strip;
    s
}

/// A deterministic noisy picture: nothing compresses it much.
fn noise(w: u32, h: u32, seed: u32) -> RgbImage {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    RgbImage::from_fn(w, h, |_, _| {
        let mut px = [0u8; 3];
        for c in &mut px {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *c = x.to_le_bytes()[0];
        }
        image::Rgb(px)
    })
}

/// A smooth picture with a distinct left half, so a turn shows.
fn gradient(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let left = if x < w / 2 { 200 } else { 30 };
        image::Rgb([left, u8::try_from(y * 255 / h).unwrap(), 90])
    })
}

fn jpeg(img: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    img.write_with_encoder(JpegEncoder::new_with_quality(&mut out, 90))
        .unwrap();
    out
}

fn png(img: &DynamicImage) -> Vec<u8> {
    let mut out = Vec::new();
    img.write_with_encoder(PngEncoder::new(&mut out)).unwrap();
    out
}

/// An EXIF block ("Exif\0\0" + big-endian TIFF) with Orientation and a GPS IFD holding `GPSVersionID`.
fn exif(orientation: u16) -> Vec<u8> {
    let mut t: Vec<u8> = b"MM\0\x2a\0\0\0\x08".to_vec();
    // IFD0 at 8: two entries (2 + 2×12 + 4 = 30 bytes), the GPS IFD right after it at 38
    t.extend_from_slice(&2u16.to_be_bytes());
    t.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1]);
    t.extend_from_slice(&orientation.to_be_bytes());
    t.extend_from_slice(&[0, 0]);
    t.extend_from_slice(&[0x88, 0x25, 0, 4, 0, 0, 0, 1]);
    t.extend_from_slice(&38u32.to_be_bytes());
    t.extend_from_slice(&0u32.to_be_bytes());
    t.extend_from_slice(&1u16.to_be_bytes());
    t.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 4, 2, 2, 0, 0]);
    t.extend_from_slice(&0u32.to_be_bytes());
    [b"Exif\0\0".as_slice(), &t].concat()
}

/// A 40×20 JPEG with an APP1 EXIF segment (Orientation `orientation`, a GPS tag) right after SOI.
fn jpeg_with_exif(orientation: u16) -> Vec<u8> {
    let plain = jpeg(&gradient(40, 20));
    let body = exif(orientation);
    let mut out = plain[..2].to_vec();
    out.extend_from_slice(&[0xff, 0xe1]);
    out.extend_from_slice(&u16::try_from(body.len() + 2).unwrap().to_be_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&plain[2..]);
    out
}

/// A PNG with an `eXIf` chunk (TIFF bytes, no "Exif\0\0") right after IHDR.
fn png_with_exif(img: &DynamicImage, orientation: u16) -> Vec<u8> {
    let plain = png(img);
    let data = &exif(orientation)[6..];
    let mut chunk = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    let typed = [b"eXIf".as_slice(), data].concat();
    chunk.extend_from_slice(&typed);
    chunk.extend_from_slice(&crc32(&typed).to_be_bytes());
    [&plain[..33], chunk.as_slice(), &plain[33..]].concat()
}

fn has_exif(bytes: &[u8]) -> bool {
    let mut d = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .unwrap()
        .into_decoder()
        .unwrap();
    d.exif_metadata().unwrap().is_some()
}

#[test]
fn strip_exif_exact_cut() {
    let input = jpeg_with_exif(1);
    assert!(has_exif(&input));
    let out = prepare_for_disk(input.clone(), "image/jpeg", &settings(false, true)).unwrap();
    assert_eq!(out.mime, "image/jpeg");
    assert_eq!(out.bytes, without_jpeg_exif(&input));
    assert!(!has_exif(&out.bytes));
    assert_eq!((out.width, out.height), (Some(40), Some(20)));
}

#[test]
fn without_jpeg_exif_survives_damage() {
    // a segment length running past the end, and a buffer shorter than a marker: no panic, nothing invented
    assert_eq!(without_jpeg_exif(&[0xff]), vec![0xff]);
    assert_eq!(
        without_jpeg_exif(&[0xff, 0xd8, 0xff, 0xe0, 0xff, 0xff, 1]),
        vec![0xff, 0xd8, 0xff, 0xe0, 0xff, 0xff, 1]
    );
    assert_eq!(
        without_jpeg_exif(&[0xff, 0xd8, 0xff, 0xe1, 0xff, 0xff, 1]),
        vec![0xff, 0xd8]
    );
}

#[test]
fn strip_exif_turns_then_reencodes() {
    let s = settings(false, true);
    let input = jpeg_with_exif(6);
    let out = prepare_for_disk(input, "image/jpeg", &s).unwrap();
    assert_eq!(out.mime, "image/jpeg");
    assert_eq!((out.width, out.height), (Some(20), Some(40)));
    assert!(!has_exif(&out.bytes));
    // turned clockwise: the bright left half is now the top
    let img = image::load_from_memory(&out.bytes).unwrap().to_rgb8();
    assert!(img.get_pixel(10, 5)[0] > 150 && img.get_pixel(10, 35)[0] < 80);

    let pic = DynamicImage::ImageRgb8(gradient(40, 20));
    let input = png_with_exif(&pic, 6);
    assert!(has_exif(&input));
    let out = prepare_for_disk(input.clone(), "image/png", &s).unwrap();
    assert_eq!(out.mime, "image/png");
    assert!(!has_exif(&out.bytes));
    assert_eq!((out.width, out.height), (Some(20), Some(40)));
    assert_eq!(
        image::load_from_memory(&out.bytes).unwrap().to_rgba8(),
        pic.rotate90().to_rgba8(),
        "lossless"
    );
}

#[test]
fn convert_keeps_only_smaller() {
    let s = settings(true, false);
    let noisy = png(&DynamicImage::ImageRgb8(noise(96, 96, 1)));
    // black and white noise: a bit a pixel in PNG, far more as lossy WebP
    let bits = noise(64, 64, 5);
    let speckle = png(&DynamicImage::ImageLuma8(image::GrayImage::from_fn(64, 64, |x, y| {
        image::Luma([if bits.get_pixel(x, y)[0] & 1 == 0 { 0 } else { 255 }])
    })));
    let mut webp_in = Vec::new();
    DynamicImage::ImageRgb8(noise(32, 32, 2))
        .write_to(&mut Cursor::new(&mut webp_in), ImageFormat::WebP)
        .unwrap();
    let photo = jpeg(&gradient(300, 200));

    let a = prepare_for_disk(noisy.clone(), "image/png", &s).unwrap();
    assert_eq!(a.mime, "image/webp");
    assert!(a.bytes.len() < noisy.len());
    assert_eq!((a.width, a.height), (Some(96), Some(96)));
    let b = prepare_for_disk(speckle.clone(), "image/png", &s).unwrap();
    assert_eq!((b.mime.as_str(), &b.bytes), ("image/png", &speckle));
    let c = prepare_for_disk(webp_in.clone(), "image/webp", &s).unwrap();
    assert_eq!(c.bytes, webp_in);
    // a photo is smaller as WebP
    let smaller = prepare_for_disk(photo.clone(), "image/jpeg", &s).unwrap();
    assert_eq!(smaller.mime, "image/webp");
    assert!(smaller.bytes.len() < photo.len());
}

fn gif(frames: &[RgbaImage]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut out);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for f in frames {
            enc.encode_frame(Frame::from_parts(f.clone(), 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
        }
    }
    out
}

#[test]
fn animated_gif_stays_animated() {
    let s = settings(true, false);
    let frames: Vec<RgbaImage> = (0..3)
        .map(|i| DynamicImage::ImageRgb8(noise(64, 64, i + 10)).to_rgba8())
        .collect();
    let input = gif(&frames);
    let out = prepare_for_disk(input.clone(), "image/gif", &s).unwrap();
    assert_eq!(out.mime, "image/webp", "noise: smaller as WebP");
    let decoded = WebPDecoder::new(Cursor::new(&out.bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(decoded.len(), 3, "never a still WebP");
    for f in &decoded {
        assert_eq!(f.delay().numer_denom_ms().0 / f.delay().numer_denom_ms().1.max(1), 100);
    }

    // flat frames: a GIF of a few hundred bytes that WebP can't beat stays the GIF it was
    let flat: Vec<RgbaImage> = (0..3u8)
        .map(|i| RgbaImage::from_pixel(64, 64, image::Rgba([i * 80, 0, 0, 255])))
        .collect();
    let input = gif(&flat);
    let out = prepare_for_disk(input.clone(), "image/gif", &s).unwrap();
    if out.mime == "image/webp" {
        let n = WebPDecoder::new(Cursor::new(&out.bytes)).unwrap().into_frames().count();
        assert_eq!(n, 3);
    } else {
        assert_eq!((out.mime.as_str(), &out.bytes), ("image/gif", &input));
    }
}

#[test]
fn nothing_to_do_returns_input() {
    let input = jpeg_with_exif(6);
    let out = prepare_for_disk(input.clone(), "image/jpeg", &settings(false, false)).unwrap();
    assert_eq!((out.mime.as_str(), &out.bytes), ("image/jpeg", &input));
    let avif = b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf".to_vec();
    let out = prepare_for_disk(avif.clone(), "image/avif", &settings(true, true)).unwrap();
    assert_eq!((out.mime.as_str(), &out.bytes), ("image/avif", &avif));
    // stripExif with no EXIF there: as it came
    let plain = jpeg(&gradient(40, 20));
    assert_eq!(
        prepare_for_disk(plain.clone(), "image/jpeg", &settings(false, true))
            .unwrap()
            .bytes,
        plain
    );
}

#[test]
fn decodes_catches_truncation() {
    let whole = jpeg(&noise(200, 150, 3));
    assert!(decodes(&whole, "image/jpeg"));
    assert!(!decodes(&whole[..whole.len() * 6 / 10], "image/jpeg"));
    let p = png(&DynamicImage::ImageRgb8(noise(200, 150, 4)));
    assert!(decodes(&p, "image/png"));
    assert!(!decodes(&p[..p.len() * 6 / 10], "image/png"));
    // data after the end (a motion photo's video) is fine; an EXIF thumbnail's end marker doesn't make a cut file whole
    assert!(decodes(
        &[whole.as_slice(), b"ftypmp42 trailing video"].concat(),
        "image/jpeg"
    ));
    let thumb = jpeg(&gradient(8, 8));
    let mut with_thumb = whole[..2].to_vec();
    with_thumb.extend_from_slice(&[0xff, 0xe1]);
    with_thumb.extend_from_slice(&u16::try_from(thumb.len() + 8).unwrap().to_be_bytes());
    with_thumb.extend_from_slice(b"Exif\0\0");
    with_thumb.extend_from_slice(&thumb);
    with_thumb.extend_from_slice(&whole[2..]);
    assert!(decodes(&with_thumb, "image/jpeg"));
    assert!(!decodes(&with_thumb[..with_thumb.len() * 6 / 10], "image/jpeg"));
    // types it can't check are taken as they come
    assert!(decodes(b"not a picture", "image/avif"));
    assert!(!decodes(b"not a picture", "image/jpeg"));
}

/// A WebP with an `EXIF` chunk added at the end and its VP8X flag set (it must have a VP8X already).
fn webp_with_exif(webp: &[u8], orientation: u16) -> Vec<u8> {
    let mut out = webp.to_vec();
    let data = &exif(orientation)[6..];
    out.extend_from_slice(b"EXIF");
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    assert_eq!(&out[12..16], b"VP8X");
    out[20] |= 0x08;
    let riff = u32::try_from(out.len() - 8).unwrap();
    out[4..8].copy_from_slice(&riff.to_le_bytes());
    out
}

fn animated_webp(frames: u32) -> Vec<u8> {
    let imgs: Vec<RgbaImage> = (0..frames)
        .map(|i| DynamicImage::ImageRgb8(noise(32, 32, i + 20)).to_rgba8())
        .collect();
    let mut config = webp::WebPConfig::new().unwrap();
    config.quality = 80.0;
    let mut enc = webp::AnimEncoder::new(32, 32, &config);
    for (i, img) in imgs.iter().enumerate() {
        enc.add_frame(webp::AnimFrame::from_rgba(img, 32, 32, i32::try_from(i).unwrap() * 100));
    }
    enc.try_encode().unwrap().to_vec()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn webp_exif_cut_keeps_animation() {
    let s = settings(false, true);
    let input = webp_with_exif(&animated_webp(3), 6);
    assert!(has_exif(&input));
    let out = prepare_for_disk(input.clone(), "image/webp", &s).unwrap();
    assert_eq!(out.mime, "image/webp");
    assert!(!has_exif(&out.bytes) && !contains(&out.bytes, b"EXIF") && !contains(&out.bytes, b"MM\0*"));
    let n = WebPDecoder::new(Cursor::new(&out.bytes)).unwrap().into_frames().count();
    assert_eq!(n, 3, "the animation is kept");
    assert_eq!(out.bytes.len(), animated_webp(3).len(), "only the chunk went");
}

#[test]
fn strip_fails_closed() {
    let s = settings(false, true);
    // a JPEG whose header is past the pixel cap: its APP1 is cut by hand
    let mut huge = jpeg_with_exif(6);
    let sof = huge.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
    huge[sof + 5..sof + 9].copy_from_slice(&[0xfd, 0xe8, 0xfd, 0xe8]); // 65000 × 65000
    assert_eq!(
        prepare_for_disk(huge.clone(), "image/jpeg", &s).unwrap().bytes,
        without_jpeg_exif(&huge)
    );

    let pic = DynamicImage::ImageRgb8(gradient(40, 20));
    // a PNG past the pixel cap: refused, never stored with its EXIF
    let big = png_with_exif(&DynamicImage::ImageRgb8(png_sized_src()), 1);
    let big = png_sized(big, 40_000, 40_000);
    assert_eq!(prepare_for_disk(big, "image/png", &s), Err(PrepareError::Exif));
    // within the pixel cap but past the allocation limit (30000² × 16-bit RGBA): refused too, though it passes
    // `decodes` on its header
    let rgba16 = DynamicImage::ImageRgba16(image::ImageBuffer::from_pixel(2, 2, image::Rgba([1u16, 2, 3, 4])));
    let wide = png_sized(png_with_exif(&rgba16, 1), 30_000, 30_000);
    assert!(decodes(&wide, "image/png"));
    assert_eq!(prepare_for_disk(wide, "image/png", &s), Err(PrepareError::Exif));
    // EXIF there but the pixels cut off: refused
    let cut = png_with_exif(&DynamicImage::ImageRgb8(noise(64, 64, 9)), 6);
    let cut = cut[..cut.len() * 7 / 10].to_vec();
    assert_eq!(prepare_for_disk(cut, "image/png", &s), Err(PrepareError::Exif));
    // and a whole one still goes through
    assert!(prepare_for_disk(png_with_exif(&pic, 6), "image/png", &s).is_ok());
}

fn png_sized_src() -> RgbImage {
    gradient(4, 4)
}

/// A GIF by hand: a `w`×`h` canvas and `frames` one-pixel frames.
fn tiny_frames_gif(w: u16, h: u16, frames: usize) -> Vec<u8> {
    let mut g = b"GIF89a".to_vec();
    g.extend_from_slice(&w.to_le_bytes());
    g.extend_from_slice(&h.to_le_bytes());
    g.extend_from_slice(&[0, 0, 0]);
    for i in 0..frames {
        g.extend_from_slice(&[0x21, 0xf9, 4, 0, 10, 0, 0, 0]); // 100 ms
        g.push(0x2c);
        g.extend_from_slice(&[0, 0, 0, 0, 1, 0, 1, 0, 0x80]); // 1×1 at 0,0, a 2-colour local table
        g.extend_from_slice(&[u8::try_from(i * 100 % 256).unwrap(), 0, 0, 255, 255, 255]);
        g.extend_from_slice(&[2, 2, 0x44, 0x01, 0]); // clear, pixel 0, end
    }
    g.push(0x3b);
    g
}

#[test]
fn huge_gif_is_never_held() {
    let s = settings(true, false);
    // 12000² canvas: every composited frame would be 576 MB
    let input = tiny_frames_gif(12_000, 12_000, 40);
    let out = prepare_for_disk(input.clone(), "image/gif", &s).unwrap();
    assert_eq!((out.mime.as_str(), &out.bytes), ("image/gif", &input));
    // a small one of the same kind converts, with every frame
    let small = tiny_frames_gif(40, 40, 3);
    let out = prepare_for_disk(small.clone(), "image/gif", &s).unwrap();
    if out.mime == "image/webp" {
        assert_eq!(
            WebPDecoder::new(Cursor::new(&out.bytes)).unwrap().into_frames().count(),
            3
        );
    }
}

#[test]
fn gif_with_a_broken_frame_is_not_flattened() {
    let s = settings(true, false);
    let frames: Vec<RgbaImage> = (0..3)
        .map(|i| DynamicImage::ImageRgb8(noise(64, 64, i + 30)).to_rgba8())
        .collect();
    let whole = gif(&frames);
    let broken = whole[..whole.len() * 85 / 100].to_vec();
    let out = prepare_for_disk(broken.clone(), "image/gif", &s).unwrap();
    assert_eq!((out.mime.as_str(), &out.bytes), ("image/gif", &broken));
}

/// A 2×2 RGB TIFF by hand with Orientation 6 and a GPS IFD.
fn tiff_with_gps() -> Vec<u8> {
    let pix = [200u8, 10, 10, 10, 200, 10, 10, 10, 200, 250, 250, 250];
    let tags: [(u16, u16, u32, u32); 11] = [
        (256, 3, 1, 2),
        (257, 3, 1, 2),
        (258, 3, 3, 0),
        (259, 3, 1, 1),
        (262, 3, 1, 2),
        (273, 4, 1, 0),
        (274, 3, 1, 6),
        (277, 3, 1, 3),
        (278, 3, 1, 2),
        (279, 4, 1, 12),
        (34853, 4, 1, 0),
    ];
    let ifd = 2 + 12 * 11 + 4;
    let (bps, gps) = (8 + ifd, 8 + ifd + 6);
    let strip = gps + 18;
    let mut t = b"II*\0".to_vec();
    t.extend_from_slice(&8u32.to_le_bytes());
    t.extend_from_slice(&11u16.to_le_bytes());
    for (tag, ty, count, v) in tags {
        let v = match tag {
            258 => bps,
            273 => strip,
            34853 => gps,
            _ => v,
        };
        t.extend_from_slice(&tag.to_le_bytes());
        t.extend_from_slice(&ty.to_le_bytes());
        t.extend_from_slice(&count.to_le_bytes());
        if ty == 3 && count == 1 {
            t.extend_from_slice(&u16::try_from(v).unwrap().to_le_bytes());
            t.extend_from_slice(&[0, 0]);
        } else {
            t.extend_from_slice(&v.to_le_bytes());
        }
    }
    t.extend_from_slice(&0u32.to_le_bytes());
    t.extend_from_slice(&[8, 0, 8, 0, 8, 0]);
    t.extend_from_slice(&1u16.to_le_bytes());
    t.extend_from_slice(&[0, 0, 1, 0, 4, 0, 0, 0, 2, 2, 0, 0]);
    t.extend_from_slice(&0u32.to_le_bytes());
    t.extend_from_slice(&pix);
    t
}

#[test]
fn tiff_gps_is_dropped() {
    // The reference stores this TIFF as it came (sharp reports no EXIF for TIFF tags); here it's encoded again
    let input = tiff_with_gps();
    assert!(decodes(&input, "image/tiff"));
    let out = prepare_for_disk(input.clone(), "image/tiff", &settings(false, true)).unwrap();
    assert_eq!(out.mime, "image/tiff");
    assert!(!contains(&out.bytes, &[0x25, 0x88]), "no GPS IFD tag");
    assert_eq!((out.width, out.height), (Some(2), Some(2)));
    // untouched without stripExif
    assert_eq!(
        prepare_for_disk(input.clone(), "image/tiff", &settings(false, false))
            .unwrap()
            .bytes,
        input
    );
}

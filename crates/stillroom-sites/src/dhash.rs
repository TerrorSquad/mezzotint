//! A picture's dHash, the 64-bit hash `hashes.json` keeps and skip-similar compares. tests/dhash.rs holds it
//! within 2 bits of the expected hashes in tests/dhash-cases, so hashes already in a library stay comparable.
//!
//! The hash compares neighbouring pixels of a 9×8 thumbnail, so it is only as stable as that thumbnail. The steps follow sharp 0.35 / libvips 8.18 rather than a generic resize: JPEG and
//! WebP are shrunk while loading, the picture turns grey in linear light, then libvips' `resize` (a box shrink
//! by the whole part, then a fixed-point Lanczos 3 for the rest, rows before columns), and the EXIF turn last.

#![forbid(unsafe_code)]

use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, GrayImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Pixel, Rgba32FImage};

#[derive(Debug, thiserror::Error)]
pub enum DhashError {
    #[error("can't read the picture: {0}")]
    Decode(String),
}

fn decode_error(e: impl std::fmt::Display) -> DhashError {
    DhashError::Decode(e.to_string())
}

/// A 64-bit difference hash as 16 hex digits: 9×8 grey pixels, one bit per pixel saying whether it is darker
/// than its right neighbour.
pub fn dhash(bytes: &[u8]) -> Result<String, DhashError> {
    let small = thumbnail(bytes)?;
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            h = (h << 1) | u64::from(small.get_pixel(x, y)[0] < small.get_pixel(x + 1, y)[0]);
        }
    }
    Ok(format!("{h:016x}"))
}

/// The 9×8 grey thumbnail sharp makes in `hashWith`.
fn thumbnail(bytes: &[u8]) -> Result<GrayImage, DhashError> {
    let format = image::guess_format(bytes).ok();
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(decode_error)?;
    // The size is checked below, before decoding, in place of the image crate's allocation limit.
    reader.no_limits();
    let mut decoder = reader.into_decoder().map_err(decode_error)?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(DhashError::Decode(format!("{w}×{h} is more than {MAX_PIXELS} pixels")));
    }
    let orientation = decoder.orientation().map_err(decode_error)?;
    // the first frame of an animation (animated: false)
    let picture = DynamicImage::from_decoder(decoder).map_err(decode_error)?;

    // sharp turns the picture after resizing, so a quarter turn asks for an 8×9 thumbnail first.
    let turned = matches!(
        orientation,
        Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH
    );
    let (tw, th) = if turned { (8, 9) } else { (9, 8) };

    // Only the shrunk picture is ever held as floats: the decoded one is read pixel by pixel.
    let px = pixels(&picture);
    let shrink = (f64::from(w) / f64::from(tw)).min(f64::from(h) / f64::from(th));
    let shrunk = match format {
        Some(ImageFormat::Jpeg) => {
            // libjpeg's shrink-on-load (1/2, 1/4 or 1/8), one step less when the shrink is that very number;
            // a block average stands in for its scaled IDCT.
            let mut by = [8, 4, 2].into_iter().find(|&s| shrink >= f64::from(s)).unwrap_or(1);
            if by > 1 && shrink as u32 == by {
                by /= 2;
            }
            (by > 1).then(|| block_average(&px, w, h, by))
        }
        Some(ImageFormat::WebP) if shrink > 1.0 => {
            // libwebp's scaled decode, an area average
            let sw = (f64::from(w) / shrink).round().max(1.0) as u32;
            let sh = (f64::from(h) / shrink).round().max(1.0) as u32;
            Some(area_average(&px, w, h, sw, sh))
        }
        _ => None,
    };
    let grey = match &shrunk {
        Some(s) => grey(s.width(), s.height(), &|x, y| s.get_pixel(x, y).0),
        None => grey(w, h, &*px),
    };
    drop(px);
    drop(picture);

    let mut small = DynamicImage::ImageLuma8(resize(grey, tw, th));
    small.apply_orientation(orientation);
    Ok(small.into_luma8())
}

/// The largest picture hashed. sharp goes to a billion pixels; decoded, that would be 3 to 8 GB here.
/// ponytail: a fixed cap; decode in strips (JPEG shrink-on-load proper) if pictures past it turn up.
pub const MAX_PIXELS: u64 = 128_000_000;

/// A pixel of the decoded picture as RGBA from 0 to 1, read in place.
type Pixels<'a> = Box<dyn Fn(u32, u32) -> [f32; 4] + 'a>;

fn pixels(picture: &DynamicImage) -> Pixels<'_> {
    fn read<P: Pixel + 'static>(img: &ImageBuffer<P, Vec<P::Subpixel>>, max: f32) -> Pixels<'_>
    where
        P::Subpixel: Into<f32>,
    {
        Box::new(move |x, y| img.get_pixel(x, y).to_rgba().0.map(|c| c.into() / max))
    }
    match picture {
        DynamicImage::ImageLuma8(i) => read(i, 255.0),
        DynamicImage::ImageLumaA8(i) => read(i, 255.0),
        DynamicImage::ImageRgb8(i) => read(i, 255.0),
        DynamicImage::ImageRgba8(i) => read(i, 255.0),
        DynamicImage::ImageLuma16(i) => read(i, 65535.0),
        DynamicImage::ImageLumaA16(i) => read(i, 65535.0),
        DynamicImage::ImageRgb16(i) => read(i, 65535.0),
        DynamicImage::ImageRgba16(i) => read(i, 65535.0),
        DynamicImage::ImageRgb32F(i) => read(i, 1.0),
        DynamicImage::ImageRgba32F(i) => read(i, 1.0),
        // a layout added to the image crate later: converted, at the cost of a copy
        other => {
            let rgba = other.to_rgba32f();
            Box::new(move |x, y| rgba.get_pixel(x, y).0)
        }
    }
}

/// sRGB's transfer curve, both ways.
fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// 8-bit grey as sharp makes it: on white where the picture is see-through, then libvips' grey (luminance in
/// linear light, back to sRGB).
fn grey(w: u32, h: u32, px: &dyn Fn(u32, u32) -> [f32; 4]) -> GrayImage {
    GrayImage::from_fn(w, h, |x, y| {
        let [r, g, b, a] = px(x, y);
        let flat = |c: f32| to_linear(c * a + (1.0 - a));
        let luminance = 0.2126 * flat(r) + 0.7152 * flat(g) + 0.0722 * flat(b);
        image::Luma([(to_srgb(luminance) * 255.0).round().clamp(0.0, 255.0) as u8])
    })
}

/// Each `by`×`by` block as one pixel. libvips crops the partial blocks at the right and bottom edges.
fn block_average(px: &Pixels, w: u32, h: u32, by: u32) -> Rgba32FImage {
    Rgba32FImage::from_fn((w / by).max(1), (h / by).max(1), |x, y| {
        let mut sum = [0f32; 4];
        for dy in 0..by {
            for dx in 0..by {
                let p = px((x * by + dx).min(w - 1), (y * by + dy).min(h - 1));
                sum.iter_mut().zip(p).for_each(|(s, c)| *s += c);
            }
        }
        image::Rgba(sum.map(|s| s / (by * by) as f32))
    })
}

/// A resize where each new pixel is the average of the old area it covers.
fn area_average(px: &Pixels, from_w: u32, from_h: u32, w: u32, h: u32) -> Rgba32FImage {
    // the weight of each old pixel in each new one, along one axis
    let weights = |from: u32, to: u32| -> Vec<Vec<(u32, f32)>> {
        let step = f64::from(from) / f64::from(to);
        (0..to)
            .map(|i| {
                let (a, b) = (f64::from(i) * step, f64::from(i + 1) * step);
                (a.floor() as u32..(b.ceil() as u32).min(from))
                    .map(|j| (j, ((b.min(f64::from(j + 1)) - a.max(f64::from(j))) / step) as f32))
                    .collect()
            })
            .collect()
    };
    let (wx, wy) = (weights(from_w, w), weights(from_h, h));
    Rgba32FImage::from_fn(w, h, |x, y| {
        let mut sum = [0f32; 4];
        for &(sy, ky) in &wy[y as usize] {
            for &(sx, kx) in &wx[x as usize] {
                let p = px(sx, sy);
                sum.iter_mut().zip(p).for_each(|(s, c)| *s += c * kx * ky);
            }
        }
        image::Rgba(sum)
    })
}

/// libvips' `resize` with sharp's scales (`1 / (from / to)` per axis): columns are reduced first, then rows.
/// Enlarging (a picture under 9×8 on an axis) is libvips' bicubic affine.
fn resize(grey: GrayImage, tw: u32, th: u32) -> GrayImage {
    let (w, h) = grey.dimensions();
    let hscale = 1.0 / (f64::from(w) / f64::from(tw));
    let vscale = 1.0 / (f64::from(h) / f64::from(th));
    let mut img = grey;
    if vscale < 1.0 {
        img = transpose(&reduce_rows(&transpose(&img), 1.0 / vscale));
    }
    if hscale < 1.0 {
        img = reduce_rows(&img, 1.0 / hscale);
    }
    if img.dimensions() != (tw, th) {
        img = enlarge(&img, tw, th);
    }
    img
}

/// Catmull-Rom weights for a point `t` of the way between the middle two of four pixels.
fn catmull_rom(t: f64) -> [f64; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        (-t3 + 2.0 * t2 - t) / 2.0,
        (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0,
        (-3.0 * t3 + 4.0 * t2 + t) / 2.0,
        (t3 - t2) / 2.0,
    ]
}

/// libvips' enlarging step: an affine resize with its bicubic (Catmull-Rom) interpolator, edges copied.
fn enlarge(img: &GrayImage, tw: u32, th: u32) -> GrayImage {
    let (w, h) = img.dimensions();
    let (sx, sy) = (f64::from(tw) / f64::from(w), f64::from(th) / f64::from(h));
    let at = |i: i64, j: i64| {
        f64::from(img.get_pixel(i.clamp(0, i64::from(w) - 1) as u32, j.clamp(0, i64::from(h) - 1) as u32)[0])
    };
    GrayImage::from_fn(tw, th, |x, y| {
        // libvips' input displacement of half a pixel: output x samples input x / scale - 0.5. It applies to an
        // axis already at its size too (libvips' affine is given scale 1 there), which blurs it by half a pixel:
        // the thin-* cases match sharp only with it.
        let (fx, fy) = (f64::from(x) / sx - 0.5, f64::from(y) / sy - 0.5);
        let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
        let (cx, cy) = (catmull_rom(fx - fx.floor()), catmull_rom(fy - fy.floor()));
        let mut sum = 0.0;
        for (j, ky) in cy.iter().enumerate() {
            for (i, kx) in cx.iter().enumerate() {
                sum += kx * ky * at(ix + i as i64 - 1, iy + j as i64 - 1);
            }
        }
        image::Luma([sum.round().clamp(0.0, 255.0) as u8])
    })
}

fn transpose(img: &GrayImage) -> GrayImage {
    GrayImage::from_fn(img.height(), img.width(), |x, y| *img.get_pixel(y, x))
}

/// Lanczos 3 as libvips writes it.
fn lanczos3(x: f64) -> f64 {
    let sinc = |x: f64| {
        if x == 0.0 {
            1.0
        } else {
            (x * std::f64::consts::PI).sin() / (x * std::f64::consts::PI)
        }
    };
    if (-3.0..=3.0).contains(&x) {
        sinc(x) * sinc(x / 3.0)
    } else {
        0.0
    }
}

/// libvips' `reduceh` on 8-bit grey: each row shrunk by `factor`. A box shrink by the whole part of
/// `factor / 2` first (`shrinkh`), then Lanczos 3 for the rest, with 12-bit coefficients picked from 65
/// sub-pixel positions.
fn reduce_rows(img: &GrayImage, factor: f64) -> GrayImage {
    let mut img = img.clone();
    let width = (f64::from(img.width()) / factor + 0.5) as u32;
    let mut extra = f64::from(width) * factor - f64::from(img.width());
    let mut residual = factor;
    let by = ((f64::from(img.width()) / f64::from(width) / 2.0).floor() as u32).max(1);
    if by > 1 {
        img = shrink_rows(&img, by);
        residual /= f64::from(by);
        extra /= f64::from(by);
    }
    if residual == 1.0 {
        return img;
    }
    let n = 2 * (3.0 * residual).round_ties_even() as usize + 1;
    let offset = (1.0 + extra) / 2.0 - 1.0;
    let masks: Vec<Vec<i32>> = (0..=64)
        .map(|t| {
            let x = f64::from(t as f32 / 64.0);
            let half = x + n as f64 / 2.0 - 1.0;
            let c: Vec<f64> = (0..n).map(|i| lanczos3((i as f64 - half) / residual)).collect();
            let sum: f64 = c.iter().sum();
            c.iter().map(|c| i32::from((c / sum * 4096.0) as i16)).collect()
        })
        .collect();
    // the row is extended by copying its edge pixels, with this many in front
    let before = n.div_ceil(2) as i64 - 1;
    let last = i64::from(img.width()) - 1;
    let mut out = GrayImage::new(width, img.height());
    for y in 0..img.height() {
        let mut at = 0.5 * residual - 0.5 - offset;
        for x in 0..width {
            let ix = at as i64;
            let mask = &masks[((((at * 128.0) as i32) & 127) + 1) as usize >> 1];
            let sum: i32 = (0..n)
                .map(|i| mask[i] * i32::from(img.get_pixel((ix + i as i64 - before).clamp(0, last) as u32, y)[0]))
                .sum();
            out.put_pixel(x, y, image::Luma([((sum + 2048) >> 12).clamp(0, 255) as u8]));
            at += residual;
        }
    }
    out
}

/// libvips' `shrinkh` with `ceil`: each run of `by` pixels averaged, the last run padded with the edge pixel.
fn shrink_rows(img: &GrayImage, by: u32) -> GrayImage {
    let (w, h) = img.dimensions();
    let multiplier = ((1u64 << 32) / (256 * u64::from(by))) as u32;
    GrayImage::from_fn(w.div_ceil(by), h, |x, y| {
        let sum: u32 = by / 2
            + (0..by)
                .map(|i| u32::from(img.get_pixel((x * by + i).min(w - 1), y)[0]))
                .sum::<u32>();
        image::Luma([(sum.wrapping_mul(multiplier) >> 24) as u8])
    })
}

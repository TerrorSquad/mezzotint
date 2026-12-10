//! Where the eye goes in a picture, for Ken Burns to aim at: a port of libvips' `smartcrop` "attention" strategy
//! (what Loupe used through sharp). Fine detail, skin tones and saturated colour are scored on a 32 x 32 copy,
//! blurred, and the strongest cell is the focus, as fractions of the width and height. Pure.

// every index and count here is within a 32 x 32 map
#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use image::RgbaImage;
use image::imageops::{self, FilterType};

/// The side of the map the scores are worked out on, as libvips' attention does.
pub const SIDE: u32 = 32;

/// The blur over the summed map. libvips takes `max(hypot(crop_w * hscale, crop_h * vscale) / 10, 1)`; Loupe asked
/// sharp for a 256 x 64 crop of the picture scaled to cover it, which always spans the whole width (any shape up to
/// 4:1), so the crop is 32 cells wide on the map and 6 to 11 tall: sigma 3.26 to 3.37. One fixed value in between.
pub const SIGMA: f32 = 3.3;

/// The point skin tones sit near once XYZ is normalised (smartcrop.js, through libvips).
const SKIN: [f32; 3] = [0.78, 0.57, 0.44];

/// D65's white in XYZ, scaled 0-100.
const WHITE: [f32; 3] = [95.047, 100.0, 108.883];

const N: usize = (SIDE * SIDE) as usize;

/// The picture's focus, each 0..=1 (0.5, 0.5 is the middle); `None` for a picture with no pixels.
#[must_use]
pub fn focus(img: &RgbaImage) -> Option<(f32, f32)> {
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    let small = imageops::resize(img, SIDE, SIDE, FilterType::Triangle);
    let xyz: Vec<[f32; 3]> = small.pixels().map(|p| xyz(p.0)).collect();
    let y: Vec<f32> = xyz.iter().map(|c| c[1]).collect();
    let edges = edges(&y);
    let mut sum = vec![0.0; N];
    for (i, c) in xyz.iter().enumerate() {
        // libvips scores skin and saturation only where it isn't dark
        let lit = c[1] > 5.0;
        sum[i] = edges[i] + if lit { skin(*c) + a_star(*c) } else { 0.0 };
    }
    let blurred = blur(&sum, SIGMA);
    let mut best = 0;
    for (i, v) in blurred.iter().enumerate() {
        // the first maximum, scanning rows
        if *v > blurred[best] {
            best = i;
        }
    }
    let (x, y) = ((best % SIDE as usize) as f32, (best / SIDE as usize) as f32);
    let side = SIDE as f32;
    Some(((x / side).clamp(0.0, 1.0), (y / side).clamp(0.0, 1.0)))
}

/// An sRGB pixel in XYZ (D65), scaled 0-100.
fn xyz(p: [u8; 4]) -> [f32; 3] {
    let lin = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(p[0]), lin(p[1]), lin(p[2]));
    [
        100.0 * (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b),
        100.0 * (0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b),
        100.0 * (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b),
    ]
}

fn at(map: &[f32], x: i32, y: i32) -> f32 {
    let side = SIDE as i32;
    // edges repeat outward, as libvips extends them
    map[(y.clamp(0, side - 1) * side + x.clamp(0, side - 1)) as usize]
}

/// `|5 * (4 Y - the four neighbours)|`: libvips' edge kernel over luminance.
fn edges(y: &[f32]) -> Vec<f32> {
    let side = SIDE as i32;
    (0..side * side)
        .map(|i| {
            let (x, y0) = (i % side, i / side);
            let lap = 4.0 * at(y, x, y0) - at(y, x - 1, y0) - at(y, x + 1, y0) - at(y, x, y0 - 1) - at(y, x, y0 + 1);
            (5.0 * lap).abs()
        })
        .collect()
}

/// 100 for a colour exactly at the skin point, less the further its direction in XYZ is from it.
fn skin(c: [f32; 3]) -> f32 {
    let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    if len == 0.0 {
        return 0.0;
    }
    let d: f32 = (0..3).map(|i| (c[i] / len - SKIN[i]).powi(2)).sum::<f32>().sqrt();
    100.0 - 100.0 * d
}

/// CIELAB's a*, signed: reds score, greens count against.
fn a_star(c: [f32; 3]) -> f32 {
    let f = |t: f32| {
        const D: f32 = 6.0 / 29.0;
        if t > D * D * D {
            t.cbrt()
        } else {
            t / (3.0 * D * D) + 4.0 / 29.0
        }
    };
    500.0 * (f(c[0] / WHITE[0]) - f(c[1] / WHITE[1]))
}

/// A Gaussian blur, rows then columns, edges repeated.
fn blur(map: &[f32], sigma: f32) -> Vec<f32> {
    let r = (3.0 * sigma).ceil() as i32;
    let weights: Vec<f32> = (-r..=r)
        .map(|k| (-((k * k) as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f32 = weights.iter().sum();
    let side = SIDE as i32;
    let pass = |src: &[f32], dx: i32, dy: i32| -> Vec<f32> {
        (0..side * side)
            .map(|i| {
                let (x, y) = (i % side, i / side);
                (-r..=r)
                    .zip(&weights)
                    .map(|(k, w)| w * at(src, x + k * dx, y + k * dy))
                    .sum::<f32>()
                    / total
            })
            .collect()
    };
    pass(&pass(map, 1, 0), 0, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    use proptest::prelude::*;

    const GREY: Rgba<u8> = Rgba([128, 128, 128, 255]);
    const SKIN_RGB: Rgba<u8> = Rgba([224, 172, 140, 255]);

    fn close(a: f32, b: f32, by: f32) -> bool {
        (a - b).abs() <= by
    }

    #[test]
    fn xyz_of_white_and_black() {
        let w = xyz([255, 255, 255, 255]);
        assert!(
            close(w[0], 95.05, 0.1) && close(w[1], 100.0, 0.1) && close(w[2], 108.9, 0.1),
            "{w:?}"
        );
        assert_eq!(xyz([0, 0, 0, 255]), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn edges_of_flat_and_a_spot() {
        assert!(edges(&[50.0; N]).iter().all(|v| *v == 0.0));
        let mut spot = vec![0.0; N];
        spot[5 * 32 + 5] = 10.0;
        let e = edges(&spot);
        assert!(close(e[5 * 32 + 5], 200.0, 1e-3), "5 * 4 * 10");
        assert!(close(e[5 * 32 + 6], 50.0, 1e-3), "a neighbour: 5 * 10");
        assert!(close(e[7 * 32 + 7], 0.0, 1e-3));
    }

    #[test]
    fn skin_scores_skin_over_grey_and_blue() {
        let s = skin(xyz(SKIN_RGB.0));
        assert!(s > 85.0, "{s}");
        assert!(
            skin(xyz(GREY.0)) < s - 10.0,
            "grey scores about 70: libvips scores any lit grey"
        );
        assert!(skin(xyz([30, 60, 220, 255])) < 30.0);
        assert!(skin([0.0; 3]).abs() < f32::EPSILON);
    }

    #[test]
    fn a_star_signs() {
        assert!(a_star(xyz([255, 0, 0, 255])) > 70.0, "red");
        assert!(a_star(xyz([0, 255, 0, 255])) < -70.0, "green");
        assert!(close(a_star(xyz(GREY.0)), 0.0, 0.5), "grey");
    }

    #[test]
    fn blur_keeps_flat_and_spreads_a_spot() {
        assert!(blur(&[7.0; N], SIGMA).iter().all(|v| close(*v, 7.0, 1e-3)));
        let mut spot = vec![0.0; N];
        spot[16 * 32 + 16] = 1.0;
        let b = blur(&spot, SIGMA);
        assert!(b[16 * 32 + 16] > b[16 * 32 + 18] && b[16 * 32 + 18] > b[16 * 32 + 22]);
        assert!(close(b.iter().sum(), 1.0, 1e-3), "nothing lost away from the edges");
    }

    #[test]
    fn a_skin_blob_on_grey_is_the_focus() {
        // a blob centred at (0.75, 0.25)
        let img = RgbaImage::from_fn(320, 240, |x, y| {
            let (dx, dy) = (f64::from(x) - 240.0, f64::from(y) - 60.0);
            if dx.hypot(dy) < 40.0 { SKIN_RGB } else { GREY }
        });
        let (x, y) = focus(&img).unwrap();
        assert!(close(x, 0.75, 2.0 / 32.0) && close(y, 0.25, 2.0 / 32.0), "{x} {y}");
    }

    #[test]
    fn fine_detail_is_the_focus() {
        // a checkerboard of 4 px squares in the lower left quarter, centred at (0.25, 0.75)
        let img = RgbaImage::from_fn(256, 256, |x, y| {
            let inside = (32..96).contains(&x) && (160..224).contains(&y);
            if inside && (x / 4 + y / 4) % 2 == 0 {
                Rgba([255, 255, 255, 255])
            } else {
                GREY
            }
        });
        let (x, y) = focus(&img).unwrap();
        assert!(close(x, 0.25, 2.0 / 32.0) && close(y, 0.75, 2.0 / 32.0), "{x} {y}");
    }

    #[test]
    fn nothing_to_look_at() {
        assert_eq!(focus(&RgbaImage::new(0, 4)), None);
        let (x, y) = focus(&RgbaImage::from_pixel(3, 2, GREY)).unwrap();
        assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
    }

    proptest! {
        #[test]
        fn focus_is_inside(w in 1u32..70, h in 1u32..70, seed: u64) {
            let img = RgbaImage::from_fn(w, h, |x, y| {
                let v = seed.wrapping_mul(u64::from(x * 131 + y * 7 + 1)).to_le_bytes();
                Rgba([v[1], v[3], v[5], 255])
            });
            let (x, y) = focus(&img).unwrap();
            prop_assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
        }
    }
}

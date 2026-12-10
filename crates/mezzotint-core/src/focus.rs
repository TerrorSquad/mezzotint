//! Where the eye goes in a picture, for Ken Burns to aim at: a port of libvips' `smartcrop` "attention" strategy
//! (8.18, what Loupe used through sharp), resizes included, so it picks the cell sharp picks. Fine detail, skin
//! tones and saturated colour are scored on a 32 x 32 copy, blurred, and the strongest cell is the focus, as
//! fractions of the width and height. Pure.

// every index, count and size here is a picture's, far inside each type's exact range
#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::f64::consts::PI;

use image::RgbaImage;

/// The side of the map the scores are worked out on, as libvips' attention does.
pub const SIDE: u32 = 32;

/// The crop libvips is asked for (Loupe's 256 x 64 of the picture scaled to cover it): only its blur depends on it.
const CROP: (f32, f32) = (256.0, 64.0);

/// The blur over the summed map, as libvips works it out for the crop of the `w` x `h` covering picture:
/// `max(hypot(crop_w * hscale, crop_h * vscale) / 10, 1)` with the scales that take it to 32 x 32.
fn sigma(w: u32, h: u32) -> f32 {
    let side = SIDE as f32;
    ((CROP.0 * side / w as f32).hypot(CROP.1 * side / h as f32) / 10.0).max(1.0)
}

/// The point skin tones sit near once XYZ is normalised (smartcrop.js, through libvips).
const SKIN: [f32; 3] = [0.78, 0.57, 0.44];

/// D65's white in XYZ, scaled 0-100.
const WHITE: [f32; 3] = [95.047, 100.0, 108.883];

const N: usize = (SIDE * SIDE) as usize;

/// The picture's focus, each 0..=1 (0.5, 0.5 is the middle); `None` for a picture with no pixels.
#[must_use]
pub fn focus(img: &RgbaImage) -> Option<(f32, f32)> {
    focus_with(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y).0;
        [p[0], p[1], p[2]]
    })
}

/// `focus` over a `w` x `h` picture read through `px(x, y)` as sRGB, so a caller holding other pixels (GPUI's BGRA
/// frame) needn't copy them. Loupe's steps: the picture fitted inside 512 px, scaled to cover a 256 x 64 crop, then
/// down to the 32 x 32 map; each through `resize`, so it lands on the cell libvips picks.
pub fn focus_with(w: u32, h: u32, px: impl Fn(u32, u32) -> [u8; 3]) -> Option<(f32, f32)> {
    if w == 0 || h == 0 {
        return None;
    }
    let fit = (512.0 / f64::from(w.max(h))).min(1.0);
    let (w1, h1) = (size(w, fit), size(h, fit));
    let small = resize(w, h, &|x, y| px(x, y).map(i32::from), w1, h1);
    let cover = (f64::from(CROP.0) / f64::from(w1)).max(f64::from(CROP.1) / f64::from(h1));
    let (w2, h2) = (size(w1, cover), size(h1, cover));
    let covered = resize(w1, h1, &|x, y| small[(y * w1 + x) as usize], w2, h2);
    let map = resize(w2, h2, &|x, y| covered[(y * w2 + x) as usize], SIDE, SIDE);
    // the last pass clamps to 0..=255
    let map: Vec<[u8; 3]> = map.iter().map(|p| p.map(|v| v as u8)).collect();
    Some(attend(&map, sigma(w2, h2)))
}

fn size(n: u32, scale: f64) -> u32 {
    ((f64::from(n) * scale).round() as u32).max(1)
}

/// libvips' attention over the 32 x 32 map: edges, skin and a* summed, blurred, the strongest cell.
fn attend(map: &[[u8; 3]], sigma: f32) -> (f32, f32) {
    let xyz: Vec<[f32; 3]> = map.iter().map(|p| xyz(*p)).collect();
    let y: Vec<f32> = xyz.iter().map(|c| c[1]).collect();
    let edges = edges(&y);
    let mut sum = vec![0.0; N];
    for (i, c) in xyz.iter().enumerate() {
        // libvips scores skin and saturation only where it isn't dark
        let lit = c[1] > 5.0;
        sum[i] = edges[i] + if lit { skin(*c) + a_star(*c) } else { 0.0 };
    }
    let blurred = blur(&sum, sigma);
    let mut best = 0;
    for (i, v) in blurred.iter().enumerate() {
        // the first maximum, scanning rows
        if *v > blurred[best] {
            best = i;
        }
    }
    let (x, y) = ((best % SIDE as usize) as f32, (best / SIDE as usize) as f32);
    let side = SIDE as f32;
    ((x / side).clamp(0.0, 1.0), (y / side).clamp(0.0, 1.0))
}

/// A `w` x `h` picture at `tw` x `th`, as libvips' `vips_resize` makes it: down the columns, then along the rows,
/// except that its upsizing comes last, along the rows first, and when both sides grow the rows' pass isn't clamped
/// to 0..=255 (its bicubic is one 2D step).
fn resize(w: u32, h: u32, px: &dyn Fn(u32, u32) -> Px, tw: u32, th: u32) -> Vec<Px> {
    if th > h {
        let rows = across(w, h, px, tw, tw <= w);
        down(tw, h, &|x, y| rows[(y * tw + x) as usize], th, true)
    } else {
        let columns = down(w, h, px, th, true);
        across(w, th, &|x, y| columns[(y * w + x) as usize], tw, true)
    }
}

/// A pixel between passes: libvips' bicubic keeps its first pass unclamped.
type Px = [i32; 3];

/// Each column of a `w` x `h` picture at `th`, row by row.
fn down(w: u32, h: u32, px: &dyn Fn(u32, u32) -> Px, th: u32, clamp: bool) -> Vec<Px> {
    let plan = Plan::new(h as usize, th as usize);
    let mut line = Vec::with_capacity(h as usize);
    let mut out = vec![[0; 3]; (w * th) as usize];
    for x in 0..w {
        line.clear();
        line.extend((0..h).map(|y| px(x, y)));
        for (y, p) in plan.apply(&line, clamp).into_iter().enumerate() {
            out[y * w as usize + x as usize] = p;
        }
    }
    out
}

/// Each row of a `w` x `h` picture at `tw`.
fn across(w: u32, h: u32, px: &dyn Fn(u32, u32) -> Px, tw: u32, clamp: bool) -> Vec<Px> {
    let plan = Plan::new(w as usize, tw as usize);
    let mut line = Vec::with_capacity(w as usize);
    let mut out = Vec::with_capacity((tw * h) as usize);
    for y in 0..h {
        line.clear();
        line.extend((0..w).map(|x| px(x, y)));
        out.extend(plan.apply(&line, clamp));
    }
    out
}

/// How one line of `n` pixels becomes `m`, worked out once for every line of a pass: a box shrink by `by` (1 for
/// none), then each output pixel's taps, fixed point over 4096, from its first source pixel on.
struct Plan {
    by: usize,
    taps: Vec<(i64, Vec<i64>)>,
}

impl Plan {
    /// Down: libvips' `shrinkh` (with `ceil`) by `floor(n / m / 2)`, then `reduceh` with Lanczos 3 for the rest. Up
    /// (a small or narrow picture scaled to cover the crop): its affine with the bicubic (Catmull-Rom) interpolator.
    /// Either way the fraction is taken to the nearest 1/64, as libvips' tables are.
    #[allow(clippy::many_single_char_names)] // libvips' own names, to read beside it
    fn new(n: usize, m: usize) -> Plan {
        let snapped = |at: f64| f64::from(((((at - at.floor()) * 128.0) as i32 & 127) + 1) >> 1) / 64.0;
        let fixed = |taps: Vec<f64>| {
            let total: f64 = taps.iter().sum();
            taps.into_iter().map(|t| (t / total * 4096.0) as i64).collect()
        };
        if n <= m {
            let taps = (0..m)
                .map(|x| {
                    // libvips maps output x to input x / scale - 0.5 (its `idx`)
                    let at = x as f64 * n as f64 / m as f64 - 0.5;
                    let t = snapped(at);
                    let (a, b) = (1.0 - t, -0.5 * t);
                    let (one, four) = (a * a * b, t * a * b);
                    let (two, three) = (a - one + (four - one), t - four - (four - one));
                    (at.floor() as i64 - 1, fixed(vec![one, two, three, four]))
                })
                .collect();
            return Plan { by: 1, taps };
        }
        let shrink = n as f64 / m as f64;
        let by = ((shrink / 2.0).floor() as usize).max(1);
        let residual = shrink / by as f64;
        if (residual - 1.0).abs() < 1e-9 {
            return Plan {
                by,
                taps: (0..m).map(|x| (x as i64, vec![4096])).collect(),
            };
        }
        let points = 2 * (3.0 * residual).round() as i64 + 1;
        let lanczos = |x: f64| {
            let sinc = |x: f64| if x == 0.0 { 1.0 } else { (x * PI).sin() / (x * PI) };
            if (-3.0..=3.0).contains(&x) {
                sinc(x) * sinc(x / 3.0)
            } else {
                0.0
            }
        };
        let left = (points + 1) / 2 - 1;
        let taps = (0..m)
            .map(|x| {
                let at = (x as f64 + 0.5) * residual;
                let half = snapped(at) + points as f64 / 2.0 - 1.0;
                let taps = (0..points).map(|i| lanczos((i as f64 - half) / residual)).collect();
                (at as i64 - left, fixed(taps))
            })
            .collect();
        Plan { by, taps }
    }

    fn apply(&self, line: &[Px], clamp: bool) -> Vec<Px> {
        let by = self.by;
        let boxed: Vec<Px>;
        let line = if by > 1 {
            // libvips divides by multiplying by 2^32 / (256 * by), in 32 bits, then shifting by 24
            let times = ((1u64 << 32) / (256 * by as u64)) as u32;
            boxed = (0..line.len().div_ceil(by))
                .map(|x| {
                    let mut sum = [(by / 2) as u32; 3];
                    for k in 0..by {
                        let p = line[(x * by + k).min(line.len() - 1)];
                        (0..3).for_each(|c| sum[c] += p[c] as u32);
                    }
                    sum.map(|v| (v.wrapping_mul(times) >> 24) as i32)
                })
                .collect();
            &boxed
        } else {
            line
        };
        let last = line.len() as i64 - 1;
        self.taps
            .iter()
            .map(|(from, taps)| {
                let mut sum = [0i64; 3];
                for (i, t) in taps.iter().enumerate() {
                    let p = line[(from + i as i64).clamp(0, last) as usize];
                    (0..3).for_each(|c| sum[c] += t * i64::from(p[c]));
                }
                let v = sum.map(|v| ((v + 2048) >> 12) as i32);
                if clamp { v.map(|v| v.clamp(0, 255)) } else { v }
            })
            .collect()
    }
}

/// An sRGB pixel in XYZ (D65), scaled 0-100.
fn xyz(p: [u8; 3]) -> [f32; 3] {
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

/// libvips' `gaussblur`: a separable mask cut where it falls below 0.2 of its peak, its taps rounded to twentieths
/// (the default integer precision), rows then columns, edges repeated.
fn blur(map: &[f32], sigma: f32) -> Vec<f32> {
    let gauss = |k: i32| (-((k * k) as f32) / (2.0 * sigma * sigma)).exp();
    let most = (8.0 * sigma) as i32;
    let reach = (0..most).find(|&k| gauss(k) < 0.2).unwrap_or(most);
    let r = (reach - 1).max(0);
    let weights: Vec<f32> = (-r..=r).map(|k| (20.0 * gauss(k)).round()).collect();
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

    fn rgb(p: Rgba<u8>) -> [u8; 3] {
        [p.0[0], p.0[1], p.0[2]]
    }

    fn close(a: f32, b: f32, by: f32) -> bool {
        (a - b).abs() <= by
    }

    #[test]
    fn xyz_of_white_and_black() {
        let w = xyz([255, 255, 255]);
        assert!(
            close(w[0], 95.05, 0.1) && close(w[1], 100.0, 0.1) && close(w[2], 108.9, 0.1),
            "{w:?}"
        );
        assert_eq!(xyz([0, 0, 0]), [0.0, 0.0, 0.0]);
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
        let s = skin(xyz(rgb(SKIN_RGB)));
        assert!(s > 85.0, "{s}");
        assert!(
            skin(xyz(rgb(GREY))) < s - 10.0,
            "grey scores about 70: libvips scores any lit grey"
        );
        assert!(skin(xyz([30, 60, 220])) < 30.0);
        assert!(skin([0.0; 3]).abs() < f32::EPSILON);
    }

    #[test]
    fn a_star_signs() {
        assert!(a_star(xyz([255, 0, 0])) > 70.0, "red");
        assert!(a_star(xyz([0, 255, 0])) < -70.0, "green");
        assert!(close(a_star(xyz(rgb(GREY))), 0.0, 0.5), "grey");
    }

    #[test]
    fn blur_keeps_flat_and_spreads_a_spot() {
        assert!(blur(&[7.0; N], 3.3).iter().all(|v| close(*v, 7.0, 1e-3)));
        let mut spot = vec![0.0; N];
        spot[16 * 32 + 16] = 1.0;
        let b = blur(&spot, 3.3);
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

    /// Pictures whose focus sharp has been asked for (`SHARP`): a smooth ground with a few things on it, in shapes
    /// that take each resize path (down, up to cover a narrow one, a wide one).
    fn scene(k: usize) -> RgbaImage {
        let (w, h) = [(800, 600), (300, 900), (1600, 300), (640, 640)][k];
        RgbaImage::from_fn(w, h, |x, y| {
            let (fx, fy) = (f64::from(x) / f64::from(w), f64::from(y) / f64::from(h));
            let near = |cx: f64, cy: f64, r: f64| (fx - cx).hypot((fy - cy) * f64::from(h) / f64::from(w)) < r;
            let ground = [
                (60.0 + 120.0 * fx) as u8,
                (90.0 + 60.0 * fy) as u8,
                (150.0 - 50.0 * fx) as u8,
                255,
            ];
            let fine = (x / 3 + y / 3) % 2 == 0;
            Rgba(match k {
                0 if near(0.7, 0.3, 0.09) => [224, 172, 140, 255],
                0 if near(0.2, 0.75, 0.08) && fine => [250, 250, 250, 255],
                1 if near(0.3, 0.72, 0.15) => [210, 40, 30, 255],
                1 if fx > 0.6 && fy < 0.2 && fine => [20, 20, 20, 255],
                2 if near(0.15, 0.5, 0.05) => [40, 200, 60, 255],
                2 if near(0.82, 0.4, 0.04) => [240, 140, 40, 255],
                3 if near(0.35, 0.6, 0.12) => [200, 150, 120, 255],
                3 if near(0.75, 0.25, 0.1) && fine => [0, 0, 0, 255],
                3 => [128, 128, 128, 255],
                _ => ground,
            })
        })
    }

    /// What sharp 0.35.5 (libvips 8.18.7) gives for `scene(k)` the way Loupe asked it (`server/utils/focus.ts`: fitted
    /// inside 512 px, a 256 x 64 cover crop with `strategy.attention`, `attentionX / (w * scale)`). To make them
    /// again: `FOCUS_SCENES=<folder> cargo nextest run -p mezzotint-core --lib sharp_agrees` writes `<k>.png` there,
    /// then run that script's steps in Node over them.
    const SHARP: [(f32, f32); 4] = [(0.719, 0.281), (0.969, 0.218), (0.873, 0.281), (0.344, 0.594)];

    #[test]
    fn sharp_agrees() {
        let dir = std::env::var("FOCUS_SCENES").ok();
        for (k, (sx, sy)) in SHARP.into_iter().enumerate() {
            if let Some(dir) = &dir {
                scene(k).save(format!("{dir}/{k}.png")).unwrap();
            }
            // sharp's number is the cell's left edge in its own scale, rounded down: within a cell's rounding
            let (x, y) = focus(&scene(k)).unwrap();
            assert!(
                close(x, sx, 0.01) && close(y, sy, 0.01),
                "scene {k}: {x} {y}, sharp {sx} {sy}"
            );
        }
    }

    proptest! {
        // each case scales a picture up to cover 256 px wide: a few dozen keep it quick in a debug build
        #![proptest_config(ProptestConfig::with_cases(32))]
        #[test]
        fn focus_is_inside(w in 4u32..70, h in 4u32..70, seed: u64) {
            let img = RgbaImage::from_fn(w, h, |x, y| {
                let v = seed.wrapping_mul(u64::from(x * 131 + y * 7 + 1)).to_le_bytes();
                Rgba([v[1], v[3], v[5], 255])
            });
            let (x, y) = focus(&img).unwrap();
            prop_assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
        }
    }
}

//! Blur faces (ADR 0032): YuNet 2023mar finds the faces in a picture, run in tract; each one found is blurred past
//! recognition. The model is one small pinned file, fetched only on Settings' button like CLIP's. Nothing here
//! keeps a face: the boxes live only for the call, and nothing is written, indexed or logged but the new picture the
//! window adds through `Edit::AddPictures`.

use super::LooksError;
use super::model::{ModelFile, ModelState, Plan, read_pinned, state_of};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageEncoder as _, RgbaImage};
use std::path::Path;
use tract_onnx::prelude::*;

/// OpenCV Zoo's YuNet (MIT), pinned by commit, size and digest.
pub static FILES: &[ModelFile] = &[ModelFile {
    name: "face_detection_yunet_2023mar.onnx",
    url: "https://huggingface.co/opencv/face_detection_yunet/resolve/3cc26e7f1014a5ee5d74a42acee58bafc9d0a310/\
          face_detection_yunet_2023mar.onnx",
    bytes: 232_589,
    sha256: "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4",
}];

/// The model's folder under `<data>/mezzotint/`.
pub const DIR: &str = "models/yunet";
const WHAT: &str = "face model";
/// The side the model reads: the picture fitted inside it at the top left, the rest black.
const SIDE: usize = 640;
const STRIDES: [usize; 3] = [8, 16, 32];
/// The least score a face is kept at: lower finds more faces, and more that are none.
pub const MIN_SCORE: f32 = 0.6;
/// Two faces overlapping more than this are one (the surer kept).
const SAME_FACE: f32 = 0.3;

/// A test stand-in for the model: what it "finds" in any picture. Only with the `test-pace` feature, which only the
/// crates' own dev-dependencies turn on (as `model::FILES_FOR_TESTS`): a shipped build always runs the model.
/// What finds faces in a picture (a test's stand-in for the model).
pub type Find = fn(&RgbaImage) -> Vec<FaceBox>;

#[cfg(feature = "test-pace")]
#[doc(hidden)]
pub static FIND_FOR_TESTS: std::sync::RwLock<Option<Find>> = std::sync::RwLock::new(None);

#[cfg(feature = "test-pace")]
fn stand_in() -> Option<Find> {
    *FIND_FOR_TESTS.read().unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[cfg(not(feature = "test-pace"))]
fn stand_in() -> Option<Find> {
    None
}

/// A face found, in the picture's pixels. Never kept past the call that found it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
}

/// Whether the model is in place at its pinned size (Settings' row; the action's check).
#[must_use]
pub fn model_state(own_dir: &Path) -> ModelState {
    state_of(&own_dir.join(DIR), FILES)
}

/// The loaded model.
pub struct Finder {
    plan: Option<Arc<Plan>>,
}

impl Finder {
    /// Reads the file (its digest checked; a damaged one is removed) and builds the plan.
    pub fn load(own_dir: &Path) -> Result<Finder, LooksError> {
        if stand_in().is_some() {
            return Ok(Finder { plan: None });
        }
        let onnx = read_pinned(&own_dir.join(DIR), &FILES[0], WHAT)?;
        let run = || -> TractResult<Arc<Plan>> {
            let names = STRIDES
                .iter()
                .flat_map(|s| ["cls", "obj", "bbox"].map(|k| format!("{k}_{s}")));
            tract_onnx::onnx()
                .model_for_read(&mut &onnx[..])?
                .with_input_fact(0, f32::fact([1, 3, SIDE, SIDE]).into())?
                .with_outputs_by_name(names)?
                .into_optimized()?
                .into_runnable()
        };
        let plan = run().map_err(|e| LooksError::Model(format!("The face model won't run: {e}")))?;
        Ok(Finder { plan: Some(plan) })
    }

    /// The faces in `img`, surest first.
    pub fn find(&self, img: &RgbaImage) -> Result<Vec<FaceBox>, LooksError> {
        if let Some(f) = stand_in() {
            return Ok(f(img));
        }
        let plan = self
            .plan
            .as_ref()
            .ok_or_else(|| LooksError::Model("No face model loaded".into()))?;
        let (input, scale) = preprocess(img);
        let fail = |e: &dyn std::fmt::Display| LooksError::Model(format!("The face model failed: {e}"));
        let out = plan.run(tvec!(input.into_tensor().into())).map_err(|e| fail(&e))?;
        let arrays = out
            .iter()
            .map(|t| t.to_plain_array_view::<f32>())
            .collect::<TractResult<Vec<_>>>()
            .map_err(|e| fail(&e))?;
        let views: Option<Vec<&[f32]>> = arrays.iter().map(|a| a.as_slice()).collect();
        views
            .and_then(|v| decode(&v, scale))
            .ok_or_else(|| fail(&"an answer of the wrong shape"))
    }
}

/// The picture fitted inside 640 × 640 at the top left (enlarged or shrunk), the rest black; BGR 0–255, channels
/// first, as OpenCV feeds YuNet. Transparent pixels go over black. Returns the tensor and the fit's scale.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn preprocess(img: &RgbaImage) -> (tract_ndarray::Array4<f32>, f32) {
    let scale = SIDE as f32 / img.width().max(img.height()).max(1) as f32;
    let (w, h) = (
        ((img.width() as f32 * scale).round() as u32).clamp(1, SIDE as u32),
        ((img.height() as f32 * scale).round() as u32).clamp(1, SIDE as u32),
    );
    let small = imageops::resize(img, w, h, FilterType::Triangle);
    let mut t = tract_ndarray::Array4::<f32>::zeros((1, 3, SIDE, SIDE));
    for (x, y, p) in small.enumerate_pixels() {
        let a = f32::from(p[3]) / 255.0;
        for (c, from) in [2, 1, 0].into_iter().enumerate() {
            t[[0, c, y as usize, x as usize]] = f32::from(p[from]) * a;
        }
    }
    (t, scale)
}

/// The faces in YuNet's answer (`cls`, `obj`, `bbox` per stride 8, 16, 32, in that order), back in the picture's
/// pixels (`scale` is the fit's), at least `MIN_SCORE`, overlapping ones merged. As OpenCV's `FaceDetectorYN` reads
/// it: per grid cell a score (the square root of class × objectness), a centre offset within the cell and a log
/// size. `None` when the tensors aren't the model's shape.
#[allow(clippy::cast_precision_loss)]
#[must_use]
pub fn decode(outputs: &[&[f32]], scale: f32) -> Option<Vec<FaceBox>> {
    if outputs.len() != 3 * STRIDES.len() {
        return None;
    }
    let mut found = Vec::new();
    for (k, stride) in STRIDES.into_iter().enumerate() {
        let side = SIDE / stride;
        let cells = side * side;
        let (class, object, boxes) = (outputs[3 * k], outputs[3 * k + 1], outputs[3 * k + 2]);
        if class.len() != cells || object.len() != cells || boxes.len() != 4 * cells {
            return None;
        }
        let step = stride as f32;
        for i in 0..cells {
            let score = (class[i].clamp(0.0, 1.0) * object[i].clamp(0.0, 1.0)).sqrt();
            if score < MIN_SCORE {
                continue;
            }
            let b = &boxes[4 * i..4 * i + 4];
            let cx = ((i % side) as f32 + b[0]) * step;
            let cy = ((i / side) as f32 + b[1]) * step;
            let (w, h) = (b[2].exp() * step, b[3].exp() * step);
            found.push(FaceBox {
                x: (cx - w / 2.0) / scale,
                y: (cy - h / 2.0) / scale,
                w: w / scale,
                h: h / scale,
                score,
            });
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<FaceBox> = Vec::new();
    for f in found {
        if kept.iter().all(|k| overlap(k, &f) < SAME_FACE) {
            kept.push(f);
        }
    }
    Some(kept)
}

/// Intersection over union.
fn overlap(a: &FaceBox, b: &FaceBox) -> f32 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if w <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    w * h / (a.w * a.h + b.w * b.h - w * h)
}

/// Each side of a face's box grows by this share of its size, so hair, ears and chin go too.
const PAD: f32 = 0.25;
/// The ellipse's outer share that fades into the picture, so no edge shows.
const FEATHER: f32 = 0.2;
/// The blur keeps one sample per this many pixels across a face: far too few to tell who it was.
const COARSE: u32 = 16;

/// `img` with every face in `boxes` blurred past recognition: the padded box shrunk to a sixteenth, enlarged back
/// smoothly and blurred again, drawn through an ellipse that fades out over its outer fifth.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap
)]
#[must_use]
pub fn blur_faces(img: &RgbaImage, boxes: &[FaceBox]) -> RgbaImage {
    let mut out = img.clone();
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    for b in boxes {
        let x0 = (b.x - b.w * PAD).clamp(0.0, iw).floor();
        let y0 = (b.y - b.h * PAD).clamp(0.0, ih).floor();
        let x1 = (b.x + b.w * (1.0 + PAD)).clamp(0.0, iw).ceil();
        let y1 = (b.y + b.h * (1.0 + PAD)).clamp(0.0, ih).ceil();
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        if w < 2 || h < 2 {
            continue;
        }
        let cut = imageops::crop_imm(img, x0 as u32, y0 as u32, w, h).to_image();
        let tiny = imageops::resize(&cut, (w / COARSE).max(1), (h / COARSE).max(1), FilterType::Triangle);
        let back = imageops::resize(&tiny, w, h, FilterType::Triangle);
        let smooth = imageops::fast_blur(&back, w.max(h) as f32 / 24.0);
        // the ellipse inside the padded box (its centre the face's, clamped boxes too)
        let (cx, cy) = (b.x + b.w / 2.0 - x0, b.y + b.h / 2.0 - y0);
        let (rx, ry) = (b.w * (0.5 + PAD), b.h * (0.5 + PAD));
        for (x, y, p) in smooth.enumerate_pixels() {
            let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
            let a = ((1.0 - (dx * dx + dy * dy).sqrt()) / FEATHER).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            let q = out.get_pixel_mut(x0 as u32 + x, y0 as u32 + y);
            for c in 0..4 {
                q[c] = (f32::from(q[c]) * (1.0 - a) + f32::from(p[c]) * a).round() as u8;
            }
        }
    }
    out
}

/// `img` as a file of the picture `file`'s kind where Mezzotint writes it (JPEG, WebP), else PNG (a WebP too big
/// for libwebp too).
pub fn encode_like(file: &str, img: &RgbaImage) -> Result<Vec<u8>, image::ImageError> {
    let ext = Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let mut out = Vec::new();
    match ext.as_deref() {
        Some("jpg" | "jpeg") => {
            let rgb = DynamicImage::ImageRgba8(img.clone()).to_rgb8();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).write_image(
                &rgb,
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )?;
            return Ok(out);
        }
        Some("webp") => {
            if let Some(w) = crate::download::prepare::webp_still(&DynamicImage::ImageRgba8(img.clone()), 92.0) {
                return Ok(w);
            }
        }
        _ => {}
    }
    image::codecs::png::PngEncoder::new(&mut out).write_image(
        img,
        img.width(),
        img.height(),
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// An answer with nothing in it but `faces` (centre, size, score) on the 32 px grid, as YuNet gives them.
    #[allow(clippy::many_single_char_names)]
    fn answer(faces: &[(f32, f32, f32, f32, f32)]) -> Vec<Vec<f32>> {
        let mut o = Vec::new();
        for s in STRIDES {
            let n = (SIDE / s).pow(2);
            o.extend([vec![0.0; n], vec![0.0; n], vec![0.0; 4 * n]]);
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        for &(cx, cy, w, h, score) in faces {
            let s = 32.0;
            let (c, r) = ((cx / s).floor(), (cy / s).floor());
            let i = r as usize * (SIDE / 32) + c as usize;
            o[6][i] = score;
            o[7][i] = score;
            o[8][4 * i..4 * i + 4].copy_from_slice(&[cx / s - c, cy / s - r, (w / s).ln(), (h / s).ln()]);
        }
        o
    }

    fn views(o: &[Vec<f32>]) -> Vec<&[f32]> {
        o.iter().map(Vec::as_slice).collect()
    }

    #[test]
    fn decode_reads_boxes_back() {
        let o = answer(&[(320.0, 200.0, 100.0, 120.0, 0.9)]);
        let faces = decode(&views(&o), 0.5).unwrap();
        assert_eq!(faces.len(), 1);
        let f = faces[0];
        // back in the picture's pixels: everything doubled
        for (got, want) in [(f.x, 540.0), (f.y, 280.0), (f.w, 200.0), (f.h, 240.0), (f.score, 0.9)] {
            assert!((got - want).abs() < 1e-3, "{got} != {want}");
        }
    }

    #[test]
    fn decode_drops_unsure_and_merges_overlaps() {
        let o = answer(&[
            (100.0, 100.0, 80.0, 80.0, 0.95),
            // the same face again, a little to the side and less sure: merged
            (130.0, 104.0, 80.0, 80.0, 0.8),
            // another face
            (500.0, 400.0, 60.0, 60.0, 0.7),
            // too unsure
            (300.0, 500.0, 60.0, 60.0, 0.5),
        ]);
        let faces = decode(&views(&o), 1.0).unwrap();
        assert_eq!(faces.len(), 2);
        assert!((faces[0].score - 0.95).abs() < 1e-6 && (faces[1].score - 0.7).abs() < 1e-6);
        // class and objectness both count: a sure class with no object is no face
        let mut o = answer(&[(100.0, 100.0, 80.0, 80.0, 0.9)]);
        o[7].iter_mut().for_each(|v| *v = 0.0);
        assert_eq!(decode(&views(&o), 1.0).unwrap(), Vec::new());
    }

    #[test]
    fn decode_refuses_wrong_shapes() {
        let o = answer(&[]);
        assert!(decode(&views(&o[..8]), 1.0).is_none());
        let mut o = answer(&[]);
        o[0].pop();
        assert!(decode(&views(&o), 1.0).is_none());
    }

    #[test]
    fn preprocess_fits_top_left_bgr() {
        let img = RgbaImage::from_pixel(1280, 320, Rgba([10, 20, 30, 255]));
        let (t, scale) = preprocess(&img);
        assert!((scale - 0.5).abs() < 1e-6);
        assert_eq!(t.shape(), &[1, 3, 640, 640]);
        assert_eq!([t[[0, 0, 5, 5]], t[[0, 1, 5, 5]], t[[0, 2, 5, 5]]], [30.0, 20.0, 10.0]);
        // below the fitted picture: black
        assert_eq!(t[[0, 0, 200, 5]], 0.0);
    }

    /// Mean difference between neighbouring pixels (all channels) inside `r` of (cx, cy): the picture's fine detail.
    #[allow(clippy::cast_precision_loss, clippy::many_single_char_names)]
    fn detail(img: &RgbaImage, cx: u32, cy: u32, r: u32) -> f32 {
        let (mut sum, mut n) = (0.0, 0.0);
        for y in cy - r..cy + r {
            for x in cx - r..cx + r {
                let (p, q, d) = (img.get_pixel(x, y), img.get_pixel(x + 1, y), img.get_pixel(x, y + 1));
                for c in 0..3 {
                    sum += (f32::from(p[c]) - f32::from(q[c])).abs() + (f32::from(p[c]) - f32::from(d[c])).abs();
                }
                n += 6.0;
            }
        }
        sum / n
    }

    #[test]
    fn blur_leaves_no_detail_and_nothing_else_changes() {
        // noise everywhere: all detail
        let mut seed = 7u32;
        let img = RgbaImage::from_fn(400, 300, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_le_bytes();
            Rgba([a, b, c, 255])
        });
        let face = FaceBox {
            x: 150.0,
            y: 100.0,
            w: 100.0,
            h: 100.0,
            score: 0.9,
        };
        let out = blur_faces(&img, &[face]);
        let before = detail(&img, 200, 150, 45);
        let after = detail(&out, 200, 150, 45);
        assert!(before > 50.0, "noise has detail: {before}");
        assert!(after < before / 50.0, "the face keeps no detail: {after} of {before}");
        // outside the padded ellipse nothing moved
        assert_eq!(out.get_pixel(10, 10), img.get_pixel(10, 10));
        assert_eq!(out.get_pixel(390, 290), img.get_pixel(390, 290));
        assert_eq!(
            out.get_pixel(120, 70),
            img.get_pixel(120, 70),
            "a padded box's corner is outside the ellipse"
        );
        // a face over the edge is clamped, not a panic
        let edge = FaceBox {
            x: -40.0,
            y: 250.0,
            ..face
        };
        let _ = blur_faces(&img, &[edge, FaceBox { w: 0.5, h: 0.5, ..face }]);
    }

    #[test]
    fn encode_like_keeps_the_kind() {
        let img = RgbaImage::from_pixel(8, 8, Rgba([200, 10, 10, 255]));
        let sniff = |b: &[u8]| crate::import::picture_mime(b);
        assert_eq!(sniff(&encode_like("a.jpg", &img).unwrap()), Some("image/jpeg"));
        assert_eq!(sniff(&encode_like("a.JPEG", &img).unwrap()), Some("image/jpeg"));
        assert_eq!(sniff(&encode_like("a.webp", &img).unwrap()), Some("image/webp"));
        for other in ["a.png", "a.gif", "a.jxl", "a.bmp", "a"] {
            assert_eq!(sniff(&encode_like(other, &img).unwrap()), Some("image/png"), "{other}");
        }
    }

    #[test]
    fn file_is_pinned() {
        let f = &FILES[0];
        assert!(
            f.url
                .starts_with("https://huggingface.co/opencv/face_detection_yunet/resolve/3cc26e7f")
        );
        assert!(f.url.ends_with(f.name));
        assert_eq!(f.sha256.len(), 64);
    }
}

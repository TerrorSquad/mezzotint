//! Blur faces while browsing (ADR 0038): three pinned models, run in tract, find each face in a picture and its
//! outline (head and hair), and `hide` draws the picture with those outlines blurred or pixelated. The finder is
//! YOLOv11l-face; the outline is the selfie multiclass segmenter (`MediaPipe`) on a crop round each face, with the
//! face landmarker's (`MediaPipe`) face oval when the face is mostly covered. The models are fetched only on Settings' button.
//! Nothing here keeps a face: what is found goes to `face_blur`'s store and nowhere else.

use super::LooksError;
use super::model::{ModelFile, ModelState, Plan, read_pinned, state_of};
use image::imageops::{self, FilterType};
use image::{GrayImage, Luma, RgbaImage};
use std::path::Path;
use tract_onnx::prelude::*;

/// The finder, the outline and the outline's fallback, pinned by address, size and digest.
pub static FILES: &[ModelFile] = &[
    // YOLOv11l-face (akanametov/yolo-face 1.0.0, AGPL-3.0 as trained with Ultralytics), exported to ONNX by
    // `tools/face-model.sh` and hosted on Mezzotint's own `models-1` release
    ModelFile {
        name: "yolov11l-face.onnx",
        url: "https://github.com/TerrorSquad/mezzotint/releases/download/models-1/yolov11l-face.onnx",
        bytes: 101_723_926,
        sha256: "f4c8bbba8d6a5021daf6fb67e501e823c68179b856f546ce98eedb175beee490",
    },
    // MediaPipe selfie multiclass 256 × 256 (Apache-2.0), an ONNX conversion pinned by commit
    ModelFile {
        name: "selfie_multiclass_256x256.onnx",
        url: "https://huggingface.co/senty-au/selfie_multiclass_256x256-ONNX/resolve/\
              6db8421a7150ac20558f2c24675078eb3a1a04d0/onnx/model.onnx",
        bytes: 16_454_560,
        sha256: "35ec1ecd9ee7f85073c99c00020b7f6751b69506eeacf683bc8665f6117f85b0",
    },
    // MediaPipe face landmarker (Apache-2.0), yakhyo/mediapipe-face-mesh-onnx's `weights` release
    ModelFile {
        name: "face_landmarker_Nx3x256x256.onnx",
        url: "https://github.com/yakhyo/mediapipe-face-mesh-onnx/releases/download/weights/\
              face_landmarker_Nx3x256x256.onnx",
        bytes: 4_864_717,
        sha256: "111795f8703cdeb6d0c68a9f3cc966a0f23f8786bb00f4577a11f461fc4276ac",
    },
];

/// The models' folder under `<data>/mezzotint/`.
pub const DIR: &str = "models/faces";
const WHAT: &str = "face model";
/// The finder's side: the picture's longer side fitted to it, centred on grey.
const SIDE: usize = 640;
const GREY: f32 = 114.0 / 255.0;
/// The least score a face is kept at: at this score the finder was right nine times in ten on WIDER FACE (ADR 0038).
pub const MIN_SCORE: f32 = 0.16;
/// Two faces overlapping more than this are one (the surer kept).
const SAME_FACE: f32 = 0.5;
/// The outline model's side.
const SEG: usize = 256;
const SEG_PX: u32 = 256;
/// The outline's crop grows the face's box by this share of its size on each side, so hair and ears fit.
const GROW: f32 = 0.6;
/// The landmarker's crop grows the box by this share on each side, as its reference code feeds it.
const MARGIN: f32 = 0.25;
/// Below this share of the face's box as face skin, the face is mostly covered: the landmarker's oval is added.
const SKIN_SHARE: f32 = 0.25;
/// A stored mask is at most this many pixels on a side (it is drawn soft-edged, so more adds nothing).
pub const MASK_SIDE: u32 = 96;
/// The face landmarker's face oval, in order round the face (its 478 landmarks' indices).
const FACE_OVAL: [usize; 36] = [
    10, 338, 297, 332, 284, 251, 389, 356, 454, 323, 361, 288, 397, 365, 379, 378, 400, 377, 152, 148, 176, 149, 150,
    136, 172, 58, 132, 93, 234, 127, 162, 21, 54, 103, 67, 109,
];

/// What finds faces in a picture (a test's stand-in for the models).
pub type Find = fn(&RgbaImage) -> Vec<FaceBox>;

/// A test stand-in for the models: what it "finds" in any picture, each outlined by its box's oval. Only with the
/// `test-pace` feature, which only the crates' own dev-dependencies turn on: a shipped build always runs the models.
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

/// A face found, in the picture's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
}

/// A face's outline: where it is, in fractions of the upright picture (it may reach past an edge), and its alpha
/// over that rectangle (255 hidden, 0 untouched). No `Debug`: a face's shape is never printed.
#[derive(Clone, PartialEq)]
pub struct Mask {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub alpha: GrayImage,
}

/// How a face is hidden (`prefs.json` `faceBlur.style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Blur,
    Pixelate,
}

impl Style {
    /// The word `prefs.json` keeps; anything else reads as Blur.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Style::Blur => "blur",
            Style::Pixelate => "pixelate",
        }
    }

    #[must_use]
    pub fn from_word(w: &str) -> Style {
        if w == "pixelate" { Style::Pixelate } else { Style::Blur }
    }
}

/// Whether the three models are in place at their pinned sizes (Settings' row; the actions' check).
#[must_use]
pub fn model_state(own_dir: &Path) -> ModelState {
    state_of(&own_dir.join(DIR), FILES)
}

/// The whole download, in bytes (what Settings' button says).
#[must_use]
pub fn download_bytes() -> u64 {
    FILES.iter().map(|f| f.bytes).sum()
}

fn plan(onnx: &[u8], input: InferenceFact) -> Result<Arc<Plan>, LooksError> {
    super::model::use_threads();
    let run = || -> TractResult<Arc<Plan>> {
        tract_onnx::onnx()
            // the exports' value_info names symbolic sizes that won't unify with the fixed input
            .with_ignore_value_info(true)
            .model_for_read(&mut &onnx[..])?
            .with_input_fact(0, input)?
            .into_optimized()?
            .into_runnable()
    };
    run().map_err(|e| LooksError::Model(format!("The face models won't run: {e}")))
}

fn fail(e: &dyn std::fmt::Display) -> LooksError {
    LooksError::Model(format!("The face models failed: {e}"))
}

/// The finder, loaded.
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
        Ok(Finder {
            plan: Some(plan(&onnx, f32::fact([1, 3, SIDE, SIDE]).into())?),
        })
    }

    /// The faces in `img`, surest first.
    pub fn find(&self, img: &RgbaImage) -> Result<Vec<FaceBox>, LooksError> {
        if let Some(f) = stand_in() {
            return Ok(f(img));
        }
        let plan = self.plan.as_ref().ok_or_else(|| fail(&"not loaded"))?;
        let (input, fit) = letterbox(img);
        let out = plan.run(tvec!(input.into_tensor().into())).map_err(|e| fail(&e))?;
        let view = out[0].to_plain_array_view::<f32>().map_err(|e| fail(&e))?;
        let shape = view.shape().to_vec();
        let slice = view.as_slice().ok_or_else(|| fail(&"an answer out of order"))?;
        match shape[..] {
            [1, 5, n] => decode(slice, n, fit).ok_or_else(|| fail(&"an answer of the wrong shape")),
            _ => Err(fail(&"an answer of the wrong shape")),
        }
    }
}

/// How the picture was fitted into the finder's square: scaled by `scale`, then moved by `dx`, `dy`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub scale: f32,
    pub dx: f32,
    pub dy: f32,
}

/// The picture's longer side fitted to 640, centred on grey 114, RGB 0–1, channels first, as the finder was trained
/// (Ultralytics' letterbox). Transparent pixels go over the grey.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn letterbox(img: &RgbaImage) -> (tract_ndarray::Array4<f32>, Fit) {
    let scale = SIDE as f32 / img.width().max(img.height()).max(1) as f32;
    let (w, h) = (
        ((img.width() as f32 * scale).round() as u32).clamp(1, SIDE as u32),
        ((img.height() as f32 * scale).round() as u32).clamp(1, SIDE as u32),
    );
    let small = imageops::resize(img, w, h, FilterType::Triangle);
    let (dx, dy) = ((SIDE as u32 - w) / 2, (SIDE as u32 - h) / 2);
    let mut t = tract_ndarray::Array4::<f32>::from_elem((1, 3, SIDE, SIDE), GREY);
    for (x, y, p) in small.enumerate_pixels() {
        let a = f32::from(p[3]) / 255.0;
        for c in 0..3 {
            t[[0, c, (y + dy) as usize, (x + dx) as usize]] = f32::from(p[c]) / 255.0 * a + GREY * (1.0 - a);
        }
    }
    (
        t,
        Fit {
            scale,
            dx: dx as f32,
            dy: dy as f32,
        },
    )
}

/// The faces in the finder's answer, `(1, 5, n)` laid out row by row (centre x, centre y, width, height, score per
/// candidate), back in the picture's pixels, at least `MIN_SCORE`, overlapping ones merged (the surer kept).
/// `None` when the answer isn't that shape.
#[must_use]
pub fn decode(out: &[f32], n: usize, fit: Fit) -> Option<Vec<FaceBox>> {
    if out.len() != 5 * n || fit.scale <= 0.0 {
        return None;
    }
    let mut found: Vec<FaceBox> = (0..n)
        .filter(|&i| out[4 * n + i] >= MIN_SCORE)
        .map(|i| {
            let (cx, cy, w, h) = (out[i], out[n + i], out[2 * n + i], out[3 * n + i]);
            FaceBox {
                x: (cx - w / 2.0 - fit.dx) / fit.scale,
                y: (cy - h / 2.0 - fit.dy) / fit.scale,
                w: w / fit.scale,
                h: h / fit.scale,
                score: out[4 * n + i],
            }
        })
        .filter(|f| f.w > 0.0 && f.h > 0.0)
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<FaceBox> = Vec::new();
    for f in found {
        if kept.iter().all(|k| overlap(k, &f) <= SAME_FACE) {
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

/// The outline models, loaded.
pub struct Outliner {
    plans: Option<(Arc<Plan>, Arc<Plan>)>,
}

/// A square round a face's box, in the picture's pixels (it may reach past an edge).
#[derive(Debug, Clone, Copy)]
struct Square {
    x: f32,
    y: f32,
    side: f32,
}

impl Square {
    fn round(b: &FaceBox, grow: f32) -> Square {
        let side = b.w.max(b.h) * (1.0 + 2.0 * grow);
        Square {
            x: b.x + b.w / 2.0 - side / 2.0,
            y: b.y + b.h / 2.0 - side / 2.0,
            side,
        }
    }

    /// The picture inside the square at `n` × `n` (black past the picture's edges).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        clippy::cast_possible_wrap
    )]
    fn crop(&self, img: &RgbaImage, n: u32) -> RgbaImage {
        let (iw, ih) = (img.width() as f32, img.height() as f32);
        let (x0, y0) = (self.x.max(0.0).floor(), self.y.max(0.0).floor());
        let (x1, y1) = ((self.x + self.side).min(iw).ceil(), (self.y + self.side).min(ih).ceil());
        let mut out = RgbaImage::new(n, n);
        if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
            return out;
        }
        let inside = imageops::crop_imm(img, x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32).to_image();
        let k = n as f32 / self.side;
        let (w, h) = (
            (((x1 - x0) * k).round() as u32).clamp(1, n),
            (((y1 - y0) * k).round() as u32).clamp(1, n),
        );
        let small = imageops::resize(&inside, w, h, FilterType::Triangle);
        imageops::overlay(
            &mut out,
            &small,
            ((x0 - self.x) * k).round() as i64,
            ((y0 - self.y) * k).round() as i64,
        );
        out
    }
}

impl Outliner {
    /// Reads both files (their digests checked; a damaged one is removed) and builds the plans.
    pub fn load(own_dir: &Path) -> Result<Outliner, LooksError> {
        if stand_in().is_some() {
            return Ok(Outliner { plans: None });
        }
        let dir = own_dir.join(DIR);
        let seg = plan(&read_pinned(&dir, &FILES[1], WHAT)?, f32::fact([1, SEG, SEG, 3]).into())?;
        let marks = plan(&read_pinned(&dir, &FILES[2], WHAT)?, f32::fact([1, 3, SEG, SEG]).into())?;
        Ok(Outliner {
            plans: Some((seg, marks)),
        })
    }

    /// The outline of the face in box `b` of `img`: hair, face skin and what is worn on the head, joined to the box's
    /// oval, holes filled, the edge softened (the stand-in: the box's oval alone).
    #[allow(clippy::cast_precision_loss)]
    pub fn outline(&self, img: &RgbaImage, b: &FaceBox) -> Result<Mask, LooksError> {
        let sq = Square::round(b, GROW);
        let k = SEG as f32 / sq.side;
        // the face's box inside the square, in the model's pixels
        let inner = [(b.x - sq.x) * k, (b.y - sq.y) * k, b.w * k, b.h * k];
        let mut on = oval(SEG_PX, inner);
        if let Some((seg, marks)) = &self.plans {
            let crop = sq.crop(img, SEG_PX);
            let classes = segment(seg, &crop)?;
            let (head, skin) = head_of(&classes, inner);
            for (o, h) in on.pixels_mut().zip(head.pixels()) {
                o.0[0] = o.0[0].max(h.0[0]);
            }
            let box_px = (inner[2] * inner[3]).max(1.0);
            if (skin as f32) < SKIN_SHARE * box_px
                && let Some(points) = face_oval(marks, img, b)?
            {
                // the landmarks are in the picture's pixels: into the square's
                let pts: Vec<(f32, f32)> = points.iter().map(|&(x, y)| ((x - sq.x) * k, (y - sq.y) * k)).collect();
                fill_polygon(&mut on, &pts);
            }
        }
        fill_holes(&mut on);
        Ok(to_mask(&feather(&on), sq, img.width(), img.height()))
    }
}

/// Each pixel's class (0 background, 1 hair, 2 body skin, 3 face skin, 4 clothes, 5 others) for a 256 × 256 crop.
fn segment(plan: &Arc<Plan>, crop: &RgbaImage) -> Result<Vec<u8>, LooksError> {
    let mut t = tract_ndarray::Array4::<f32>::zeros((1, SEG, SEG, 3));
    for (x, y, p) in crop.enumerate_pixels() {
        for c in 0..3 {
            t[[0, y as usize, x as usize, c]] = f32::from(p[c]) / 255.0;
        }
    }
    let out = plan.run(tvec!(t.into_tensor().into())).map_err(|e| fail(&e))?;
    let view = out[0].to_plain_array_view::<f32>().map_err(|e| fail(&e))?;
    let s = view.as_slice().ok_or_else(|| fail(&"an answer out of order"))?;
    if s.len() != SEG * SEG * 6 {
        return Err(fail(&"an answer of the wrong shape"));
    }
    Ok(s.as_chunks::<6>()
        .0
        .iter()
        .map(|c| {
            let best = (0..6).max_by(|&a, &b| c[a].total_cmp(&c[b])).unwrap_or(0);
            u8::try_from(best).unwrap_or(0)
        })
        .collect())
}

/// The head: hair, face skin and others (glasses, hats) joined into regions, those that touch the face's box
/// (`inner`: x, y, w, h in the crop) kept; and how many face-skin pixels fall inside the box.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn head_of(classes: &[u8], inner: [f32; 4]) -> (GrayImage, usize) {
    let n = SEG;
    let head = |i: usize| matches!(classes[i], 1 | 3 | 5);
    let in_box = |x: usize, y: usize| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        x >= inner[0] && x < inner[0] + inner[2] && y >= inner[1] && y < inner[1] + inner[3]
    };
    let skin = (0..n * n).filter(|&i| classes[i] == 3 && in_box(i % n, i / n)).count();
    let mut out = GrayImage::new(n as u32, n as u32);
    let mut seen = vec![false; n * n];
    let mut stack = Vec::new();
    for start in 0..n * n {
        if seen[start] || !head(start) {
            continue;
        }
        // one region, flood filled; kept when any of it lies in the face's box
        let mut region = Vec::new();
        let mut touches = false;
        seen[start] = true;
        stack.push(start);
        while let Some(i) = stack.pop() {
            region.push(i);
            touches |= in_box(i % n, i / n);
            let (x, y) = (i % n, i / n);
            let near = [
                (x > 0).then(|| i - 1),
                (x + 1 < n).then(|| i + 1),
                (y > 0).then(|| i - n),
                (y + 1 < n).then(|| i + n),
            ];
            for j in near.into_iter().flatten() {
                if !seen[j] && head(j) {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if touches {
            for i in region {
                out.put_pixel((i % n) as u32, (i / n) as u32, Luma([255]));
            }
        }
    }
    (out, skin)
}

/// The face oval's points in the picture's pixels, from the landmarker on a square crop round the face; `None` when
/// the landmarker sees no face there.
#[allow(clippy::cast_precision_loss)]
fn face_oval(plan: &Arc<Plan>, img: &RgbaImage, b: &FaceBox) -> Result<Option<Vec<(f32, f32)>>, LooksError> {
    let sq = Square::round(b, MARGIN);
    let crop = sq.crop(img, SEG_PX);
    let mut t = tract_ndarray::Array4::<f32>::zeros((1, 3, SEG, SEG));
    for (x, y, p) in crop.enumerate_pixels() {
        for c in 0..3 {
            t[[0, c, y as usize, x as usize]] = f32::from(p[c]) / 255.0;
        }
    }
    let out = plan.run(tvec!(t.into_tensor().into())).map_err(|e| fail(&e))?;
    let read = |i: usize| -> Result<Vec<f32>, LooksError> {
        let v = out
            .get(i)
            .ok_or_else(|| fail(&"an answer missing"))?
            .to_plain_array_view::<f32>()
            .map_err(|e| fail(&e))?;
        Ok(v.iter().copied().collect())
    };
    let (marks, logit) = (read(0)?, read(1)?);
    if marks.len() != 478 * 3 || logit.len() != 1 {
        return Err(fail(&"an answer of the wrong shape"));
    }
    // the score is a logit: below 0 the landmarker sees no face
    if logit[0] < 0.0 {
        return Ok(None);
    }
    let k = sq.side / SEG as f32;
    Ok(Some(
        FACE_OVAL
            .iter()
            .map(|&i| (sq.x + marks[3 * i] * k, sq.y + marks[3 * i + 1] * k))
            .collect(),
    ))
}

/// A filled oval inside `r` (x, y, w, h) on an `n` × `n` mask.
#[allow(clippy::cast_precision_loss)]
fn oval(n: u32, r: [f32; 4]) -> GrayImage {
    let (cx, cy, rx, ry) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0, r[2] / 2.0, r[3] / 2.0);
    GrayImage::from_fn(n, n, |x, y| {
        let (dx, dy) = ((x as f32 + 0.5 - cx) / rx.max(0.5), (y as f32 + 0.5 - cy) / ry.max(0.5));
        Luma([if dx * dx + dy * dy <= 1.0 { 255 } else { 0 }])
    })
}

/// Fills a polygon (even-odd, by pixel centres) into `m`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn fill_polygon(m: &mut GrayImage, pts: &[(f32, f32)]) {
    if pts.len() < 3 {
        return;
    }
    for y in 0..m.height() {
        let fy = y as f32 + 0.5;
        let mut xs: Vec<f32> = Vec::new();
        for (i, &(x0, y0)) in pts.iter().enumerate() {
            let (x1, y1) = pts[(i + 1) % pts.len()];
            if (y0 <= fy) != (y1 <= fy) {
                xs.push(x0 + (fy - y0) / (y1 - y0) * (x1 - x0));
            }
        }
        xs.sort_by(f32::total_cmp);
        for pair in xs.as_chunks::<2>().0 {
            let from = (pair[0] - 0.5).ceil().max(0.0) as u32;
            let to = ((pair[1] - 0.5).floor().min(m.width() as f32 - 1.0)).max(-1.0);
            if to < 0.0 {
                continue;
            }
            for x in from..=to as u32 {
                m.put_pixel(x, y, Luma([255]));
            }
        }
    }
}

/// Every pixel the outside can't reach (4-neighbours, from the border through off pixels) turned on.
#[allow(clippy::many_single_char_names, clippy::needless_range_loop)]
fn fill_holes(m: &mut GrayImage) {
    let (w, h) = (m.width() as usize, m.height() as usize);
    let mut outside = vec![false; w * h];
    let mut stack: Vec<usize> = Vec::new();
    for i in 0..w * h {
        let (x, y) = (i % w, i / w);
        if (x == 0 || y == 0 || x + 1 == w || y + 1 == h) && m.as_raw()[i] == 0 {
            outside[i] = true;
            stack.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        let near = [
            (x > 0).then(|| i - 1),
            (x + 1 < w).then(|| i + 1),
            (y > 0).then(|| i - w),
            (y + 1 < h).then(|| i + w),
        ];
        for j in near.into_iter().flatten() {
            if !outside[j] && m.as_raw()[j] == 0 {
                outside[j] = true;
                stack.push(j);
            }
        }
    }
    for (p, out) in m.pixels_mut().zip(outside) {
        if !out {
            p.0[0] = 255;
        }
    }
}

/// The edge softened outward only: what was on stays fully on, a fade spreads round it.
#[allow(clippy::cast_precision_loss)]
fn feather(m: &GrayImage) -> GrayImage {
    let soft = imageops::blur(m, m.width() as f32 / 64.0);
    let mut out = m.clone();
    for (o, s) in out.pixels_mut().zip(soft.pixels()) {
        // doubled so the fade starts at the edge rather than halfway through it
        o.0[0] = o.0[0].max(s.0[0].saturating_mul(2));
    }
    out
}

/// A crop mask over `sq` into a stored `Mask`: cut to what is on, at most `MASK_SIDE` a side, in fractions of the
/// picture.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn to_mask(m: &GrayImage, sq: Square, iw: u32, ih: u32) -> Mask {
    let (mut x0, mut y0, mut x1, mut y1) = (m.width(), m.height(), 0, 0);
    for (x, y, p) in m.enumerate_pixels() {
        if p.0[0] > 0 {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x1 <= x0 || y1 <= y0 {
        (x0, y0, x1, y1) = (0, 0, m.width(), m.height());
    }
    let cut = imageops::crop_imm(m, x0, y0, x1 - x0, y1 - y0).to_image();
    let shrink = (MASK_SIDE as f32 / cut.width().max(cut.height()) as f32).min(1.0);
    let alpha = if shrink < 1.0 {
        imageops::resize(
            &cut,
            ((cut.width() as f32 * shrink).round() as u32).max(1),
            ((cut.height() as f32 * shrink).round() as u32).max(1),
            FilterType::Triangle,
        )
    } else {
        cut
    };
    let k = sq.side / m.width() as f32;
    let (iw, ih) = (iw.max(1) as f32, ih.max(1) as f32);
    Mask {
        x: (sq.x + x0 as f32 * k) / iw,
        y: (sq.y + y0 as f32 * k) / ih,
        w: (x1 - x0) as f32 * k / iw,
        h: (y1 - y0) as f32 * k / ih,
        alpha,
    }
}

/// An oval mask filling a box given in fractions of the picture (a hand area with no outline found in it).
#[must_use]
#[allow(clippy::many_single_char_names)]
pub fn oval_mask(x: f32, y: f32, w: f32, h: f32) -> Mask {
    let n = MASK_SIDE;
    #[allow(clippy::cast_precision_loss)]
    let side = n as f32;
    Mask {
        x,
        y,
        w,
        h,
        alpha: feather(&oval(n, [side * 0.05, side * 0.05, side * 0.9, side * 0.9])),
    }
}

/// A mask under this many pixels a side covers nothing worth hiding.
const LEAST_SIDE: f32 = 2.0;

/// The blur keeps one sample per this many pixels across a face: far too few to tell who it was.
const COARSE: u32 = 16;
/// Pixelate draws a face this many blocks across.
const BLOCKS: u32 = 16;
/// A picture not looked at yet is drawn this many samples (or blocks) across, whole.
const WHOLE: u32 = 24;

/// `img` with every mask hidden in `style`: the region shrunk and enlarged back (blurred again for Blur, as blocks
/// for Pixelate), drawn through the mask's alpha. Nothing outside a mask changes; a mask past an edge is clamped.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names
)]
pub fn hide(img: &mut RgbaImage, masks: &[Mask], style: Style) {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    for m in masks {
        let (rx, ry, rw, rh) = (m.x * iw, m.y * ih, m.w * iw, m.h * ih);
        let x0 = rx.clamp(0.0, iw).floor();
        let y0 = ry.clamp(0.0, ih).floor();
        let x1 = (rx + rw).clamp(0.0, iw).ceil();
        let y1 = (ry + rh).clamp(0.0, ih).ceil();
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        if w < 1 || h < 1 || rw < LEAST_SIDE || rh < LEAST_SIDE || m.alpha.width() == 0 || m.alpha.height() == 0 {
            continue;
        }
        let cut = imageops::crop_imm(img, x0 as u32, y0 as u32, w, h).to_image();
        // the face's own size sets the coarseness, so a face cut by the edge is as hidden as a whole one
        let across = rw.max(rh);
        let hidden = coarse(&cut, across, style, COARSE, BLOCKS);
        let (aw, ah) = (m.alpha.width() as f32, m.alpha.height() as f32);
        for (x, y, p) in hidden.enumerate_pixels() {
            // the alpha sampled at this pixel's centre (bilinear)
            let u = ((x0 + x as f32 + 0.5 - rx) / rw * aw - 0.5).clamp(0.0, aw - 1.0);
            let v = ((y0 + y as f32 + 0.5 - ry) / rh * ah - 0.5).clamp(0.0, ah - 1.0);
            let a = bilinear(&m.alpha, u, v) / 255.0;
            if a <= 0.0 {
                continue;
            }
            let q = img.get_pixel_mut(x0 as u32 + x, y0 as u32 + y);
            for c in 0..4 {
                q[c] = (f32::from(q[c]) * (1.0 - a) + f32::from(p[c]) * a).round() as u8;
            }
        }
    }
}

/// `img` hidden whole: a picture whose faces aren't known yet.
#[allow(clippy::cast_precision_loss)]
pub fn hide_whole(img: &mut RgbaImage, style: Style) {
    let across = img.width().max(img.height()) as f32;
    *img = coarse(
        img,
        across,
        style,
        (img.width().max(img.height()) / WHOLE).max(1),
        WHOLE,
    );
}

/// `cut` made coarse: Blur shrinks it by `per` and enlarges it back smoothly, then blurs it; Pixelate draws it
/// `blocks` across `across` pixels.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn coarse(cut: &RgbaImage, across: f32, style: Style, per: u32, blocks: u32) -> RgbaImage {
    let (w, h) = (cut.width(), cut.height());
    match style {
        Style::Blur => {
            let tiny = imageops::resize(cut, (w / per).max(1), (h / per).max(1), FilterType::Triangle);
            let back = imageops::resize(&tiny, w, h, FilterType::Triangle);
            imageops::fast_blur(&back, (across / 24.0).max(1.0))
        }
        Style::Pixelate => {
            let block = (across / blocks as f32).max(1.0);
            let (bw, bh) = (
                ((w as f32 / block).round() as u32).max(1),
                ((h as f32 / block).round() as u32).max(1),
            );
            let tiny = imageops::resize(cut, bw, bh, FilterType::Triangle);
            imageops::resize(&tiny, w, h, FilterType::Nearest)
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn bilinear(m: &GrayImage, u: f32, v: f32) -> f32 {
    let (x0, y0) = (u.floor() as u32, v.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(m.width() - 1), (y0 + 1).min(m.height() - 1));
    let (fx, fy) = (u - x0 as f32, v - y0 as f32);
    let p = |x, y| f32::from(m.get_pixel(x, y).0[0]);
    let top = p(x0, y0) * (1.0 - fx) + p(x1, y0) * fx;
    let bottom = p(x0, y1) * (1.0 - fx) + p(x1, y1) * fx;
    top * (1.0 - fy) + bottom * fy
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    const FIT: Fit = Fit {
        scale: 0.5,
        dx: 0.0,
        dy: 80.0,
    };

    /// An answer laid out as the finder's `(1, 5, n)`: each face (centre, size, score) one candidate.
    fn answer(faces: &[(f32, f32, f32, f32, f32)], n: usize) -> Vec<f32> {
        let mut o = vec![0.0; 5 * n];
        for (i, &(cx, cy, w, h, s)) in faces.iter().enumerate() {
            for (row, v) in [cx, cy, w, h, s].into_iter().enumerate() {
                o[row * n + i] = v;
            }
        }
        o
    }

    #[test]
    fn decode_undoes_the_letterbox() {
        let o = answer(&[(320.0, 280.0, 100.0, 120.0, 0.9)], 8);
        let faces = decode(&o, 8, FIT).unwrap();
        assert_eq!(faces.len(), 1);
        let f = faces[0];
        // (centre - size / 2 - pad) / scale
        for (got, want) in [(f.x, 540.0), (f.y, 280.0), (f.w, 200.0), (f.h, 240.0), (f.score, 0.9)] {
            assert!((got - want).abs() < 1e-3, "{got} != {want}");
        }
    }

    #[test]
    fn decode_drops_unsure_and_merges_overlaps() {
        let o = answer(
            &[
                (100.0, 100.0, 80.0, 80.0, 0.95),
                // the same face, a little to the side and less sure: merged (IoU about 0.6)
                (112.0, 104.0, 80.0, 80.0, 0.8),
                // overlapping less than half: kept (IoU about 0.33)
                (140.0, 100.0, 80.0, 80.0, 0.7),
                (500.0, 400.0, 60.0, 60.0, 0.2),
                // too unsure
                (300.0, 500.0, 60.0, 60.0, MIN_SCORE - 0.01),
            ],
            16,
        );
        let fit = Fit {
            scale: 1.0,
            dx: 0.0,
            dy: 0.0,
        };
        let scores: Vec<f32> = decode(&o, 16, fit).unwrap().iter().map(|f| f.score).collect();
        assert_eq!(scores, vec![0.95, 0.7, 0.2]);
    }

    #[test]
    fn decode_refuses_wrong_shapes() {
        assert!(decode(&[0.0; 9], 2, FIT).is_none());
        assert!(decode(&[0.0; 10], 2, Fit { scale: 0.0, ..FIT }).is_none());
        assert_eq!(decode(&[0.0; 10], 2, FIT), Some(Vec::new()));
    }

    #[test]
    fn letterbox_centres_on_grey() {
        let img = RgbaImage::from_pixel(1280, 320, Rgba([255, 0, 51, 255]));
        let (t, fit) = letterbox(&img);
        assert_eq!(
            fit,
            Fit {
                scale: 0.5,
                dx: 0.0,
                dy: 240.0
            }
        );
        assert_eq!(t.shape(), &[1, 3, 640, 640]);
        assert_eq!(
            [t[[0, 0, 300, 5]], t[[0, 1, 300, 5]], t[[0, 2, 300, 5]]],
            [1.0, 0.0, 0.2]
        );
        // above the fitted picture: grey
        assert!((t[[0, 0, 100, 5]] - GREY).abs() < 1e-6);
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

    #[allow(clippy::many_single_char_names)]
    fn noise(w: u32, h: u32) -> RgbaImage {
        let mut seed = 7u32;
        RgbaImage::from_fn(w, h, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_le_bytes();
            Rgba([a, b, c, 255])
        })
    }

    #[test]
    fn hide_leaves_no_detail_and_nothing_else_changes() {
        let img = noise(400, 300);
        // a 100 × 100 px oval at (150, 100)
        let m = oval_mask(150.0 / 400.0, 100.0 / 300.0, 100.0 / 400.0, 100.0 / 300.0);
        for style in [Style::Blur, Style::Pixelate] {
            let mut out = img.clone();
            hide(&mut out, std::slice::from_ref(&m), style);
            let before = detail(&img, 200, 150, 30);
            let after = detail(&out, 200, 150, 30);
            assert!(before > 50.0, "noise has detail: {before}");
            // pixelate keeps block edges (a few in 60 px), nothing of the face
            assert!(
                after < before / 10.0,
                "{style:?}: the face keeps no detail: {after} of {before}"
            );
            for (x, y) in [(10, 10), (390, 290), (149, 150), (252, 150), (155, 105)] {
                assert_eq!(
                    out.get_pixel(x, y),
                    img.get_pixel(x, y),
                    "{style:?}: ({x}, {y}) is outside"
                );
            }
        }
        // a mask past the edge and one too small: clamped, never a panic
        let mut out = img.clone();
        let edge = oval_mask(-0.1, 0.8, 0.3, 0.4);
        hide(&mut out, &[edge, oval_mask(0.5, 0.5, 0.001, 0.001)], Style::Blur);
        // a 1-pixel picture
        let mut one = RgbaImage::from_pixel(1, 1, Rgba([1, 2, 3, 255]));
        hide(&mut one, &[oval_mask(0.0, 0.0, 1.0, 1.0)], Style::Pixelate);
        hide_whole(&mut one, Style::Blur);
    }

    #[test]
    fn hide_whole_leaves_no_detail() {
        for style in [Style::Blur, Style::Pixelate] {
            let mut img = noise(480, 360);
            let before = detail(&img, 240, 180, 100);
            hide_whole(&mut img, style);
            assert_eq!(img.dimensions(), (480, 360));
            assert!(detail(&img, 240, 180, 100) < before / 10.0, "{style:?}");
        }
    }

    #[test]
    fn holes_fill_and_edges_soften_outward() {
        // a ring: its middle is a hole
        let mut m = GrayImage::from_fn(64, 64, |x, y| {
            let d = ((f64::from(x) - 32.0).powi(2) + (f64::from(y) - 32.0).powi(2)).sqrt();
            Luma([if (10.0..20.0).contains(&d) { 255 } else { 0 }])
        });
        fill_holes(&mut m);
        assert_eq!(m.get_pixel(32, 32).0[0], 255, "the hole is filled");
        assert_eq!(m.get_pixel(2, 2).0[0], 0, "the outside stays");
        let f = feather(&m);
        assert_eq!(f.get_pixel(32, 32).0[0], 255);
        assert_eq!(f.get_pixel(32, 13).0[0], 255, "on stays fully on");
        let just_out = f.get_pixel(32, 32 - 21).0[0];
        assert!(just_out > 0 && just_out < 255, "a soft edge outside: {just_out}");
        assert_eq!(f.get_pixel(2, 2).0[0], 0);
    }

    #[test]
    fn head_keeps_regions_touching_the_face() {
        let n = SEG;
        let mut classes = vec![0u8; n * n];
        // the face's skin with hair above it, and another head apart
        for y in 100..160 {
            for x in 100..150 {
                classes[y * n + x] = 3;
            }
        }
        for y in 80..100 {
            for x in 95..155 {
                classes[y * n + x] = 1;
            }
        }
        for y in 10..40 {
            for x in 200..240 {
                classes[y * n + x] = 3;
            }
        }
        let (head, skin) = head_of(&classes, [110.0, 110.0, 30.0, 40.0]);
        assert_eq!(skin, 30 * 40);
        assert_eq!(head.get_pixel(120, 90).0[0], 255, "the hair joined to the face");
        assert_eq!(head.get_pixel(220, 20).0[0], 0, "a region apart from the face");
    }

    #[test]
    fn polygon_fills_inside() {
        let mut m = GrayImage::new(20, 20);
        fill_polygon(&mut m, &[(2.0, 2.0), (18.0, 2.0), (18.0, 18.0), (2.0, 18.0)]);
        assert_eq!(m.get_pixel(10, 10).0[0], 255);
        assert_eq!(m.get_pixel(0, 0).0[0], 0);
        assert_eq!(m.get_pixel(19, 19).0[0], 0);
    }

    #[test]
    fn stored_masks_are_small_and_placed() {
        let sq = Square {
            x: -10.0,
            y: 20.0,
            side: 512.0,
        };
        let on = oval(SEG_PX, [64.0, 64.0, 128.0, 128.0]);
        let m = to_mask(&on, sq, 1000, 500);
        assert!(m.alpha.width() <= MASK_SIDE && m.alpha.height() <= MASK_SIDE);
        // the oval's box: from 64 to 192 of 256, so 128..384 px of the square
        assert!((m.x - (-10.0 + 128.0) / 1000.0).abs() < 0.005, "{}", m.x);
        assert!((m.w - 256.0 / 1000.0).abs() < 0.005, "{}", m.w);
        assert!((m.y - (20.0 + 128.0) / 500.0).abs() < 0.005, "{}", m.y);
    }

    #[test]
    fn styles_read_back() {
        for s in [Style::Blur, Style::Pixelate] {
            assert_eq!(Style::from_word(s.word()), s);
        }
        assert_eq!(Style::from_word("anything"), Style::Blur);
    }

    #[test]
    fn files_are_pinned() {
        assert_eq!(FILES.len(), 3);
        for f in FILES {
            assert!(f.url.starts_with("https://"), "{}", f.url);
            assert_eq!(f.sha256.len(), 64);
            assert!(!f.url.contains(char::is_whitespace), "{}", f.url);
        }
        assert_eq!(
            FILES[0].url,
            "https://github.com/TerrorSquad/mezzotint/releases/download/models-1/yolov11l-face.onnx"
        );
        assert!(
            FILES[1]
                .url
                .contains("/resolve/6db8421a7150ac20558f2c24675078eb3a1a04d0/")
        );
        assert!(FILES[2].url.ends_with(FILES[2].name));
        assert_eq!(download_bytes(), 101_723_926 + 16_454_560 + 4_864_717);
    }
}

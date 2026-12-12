//! Upscale (ADR 0033): Real-ESRGAN General x4v3 makes a picture four times as big, run in tract on tiles of 128 px
//! on a few background threads. The model is one pinned zip from Qualcomm AI Hub, fetched only on Settings' button
//! like CLIP's; it is read whole and checked against its digest at every load, and its two files (the graph and its
//! weights) are taken out of it in memory, never unpacked to disk. The window adds the result through
//! `Edit::AddPictures`: the original is never touched.

use super::LooksError;
use super::model::{ModelFile, ModelState, Plan, read_pinned, state_of};
use crate::limits::{MAX_ALLOC, MAX_PIXELS};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageEncoder as _, Rgb, RgbImage, RgbaImage};
use std::io::Read as _;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tract_onnx::prelude::*;

/// Qualcomm AI Hub's ONNX export of Real-ESRGAN General x4v3 (BSD-3-Clause), pinned by release, size and digest.
pub static FILES: &[ModelFile] = &[ModelFile {
    name: "real_esrgan_general_x4v3-onnx-float.zip",
    url: "https://qaihub-public-assets.s3.us-west-2.amazonaws.com/qai-hub-models/models/real_esrgan_general_x4v3/\
          releases/v0.66.0/real_esrgan_general_x4v3-onnx-float.zip",
    bytes: 4_540_895,
    sha256: "fc094329b24a00c936ebc1cc4c51bc59633e7dc36f4a553344342171cbd3c7cf",
}];

/// The model's folder under `<data>/mezzotint/`.
pub const DIR: &str = "models/real-esrgan";
const WHAT: &str = "upscale model";
/// The graph and its weights inside the zip (under its one folder).
const GRAPH: &str = "real_esrgan_general_x4v3.onnx";
const WEIGHTS: &str = "real_esrgan_general_x4v3.data";
/// Neither file of the zip is near this; a bigger entry is refused before it is read.
const MAX_ENTRY: u64 = 16 << 20;

/// The side of a tile the model reads.
pub const TILE: u32 = 128;
/// Each tile reaches this far past its core on every side, so seams fall where both neighbours had context.
pub const MARGIN: u32 = 16;
/// The part of each tile kept.
pub const CORE: u32 = TILE - 2 * MARGIN;
/// The model's own factor.
const MODEL_X: u32 = 4;
/// The model's share of each pixel; the rest is the original enlarged (Lanczos), which keeps its grain (a balance:
/// the model alone paints photos smooth).
pub const MODEL_SHARE: f32 = 0.75;
/// A tile's time on one thread in a release build, for the dialog's estimate.
pub const SECS_PER_TILE: f32 = 0.6;

/// A test stand-in for the model: one tile's answer (3 × 512 × 512, 0–1) from its input (3 × 128 × 128, 0–1). Only
/// with the `test-pace` feature, which only the crates' own dev-dependencies turn on (as `faces::FIND_FOR_TESTS`):
/// a shipped build always runs the model.
pub type Run = fn(&[f32]) -> Vec<f32>;

#[cfg(feature = "test-pace")]
#[doc(hidden)]
pub static RUN_FOR_TESTS: std::sync::RwLock<Option<Run>> = std::sync::RwLock::new(None);

#[cfg(feature = "test-pace")]
fn stand_in() -> Option<Run> {
    *RUN_FOR_TESTS.read().unwrap_or_else(std::sync::PoisonError::into_inner)
}
#[cfg(not(feature = "test-pace"))]
fn stand_in() -> Option<Run> {
    None
}

/// Whether the model is in place at its pinned size (Settings' row; the action's check).
#[must_use]
pub fn model_state(own_dir: &Path) -> ModelState {
    state_of(&own_dir.join(DIR), FILES)
}

/// Columns and rows of tiles over a `w` × `h` picture.
#[must_use]
pub fn tiles(w: u32, h: u32) -> (u32, u32) {
    (w.div_ceil(CORE), h.div_ceil(CORE))
}

/// The copy of a `w` × `h` picture `factor` times as big stays within the decode caps: its pixels under
/// `MAX_PIXELS`, and the two copy-sized buffers the upscale holds (the model's and the plain enlargement) under
/// `MAX_ALLOC`.
#[must_use]
pub fn fits(w: u32, h: u32, factor: u32) -> bool {
    let px = u64::from(w) * u64::from(factor) * u64::from(h) * u64::from(factor);
    w > 0 && h > 0 && px <= MAX_PIXELS && px * 8 <= MAX_ALLOC
}

/// The threads an upscale runs on: all but one of the computer's, at most 4.
#[must_use]
pub fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).clamp(1, 4))
}

/// About how long an upscale of a `w` × `h` picture takes, in seconds (the same for × 2 and × 4: the model runs
/// the same tiles).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
#[must_use]
pub fn estimate_secs(w: u32, h: u32) -> u64 {
    let (c, r) = tiles(w, h);
    (f64::from(c * r) * f64::from(SECS_PER_TILE) / threads() as f64).ceil() as u64
}

/// The two files out of the (checked) zip: the graph and its weights. Only those two names are read, each a regular
/// file of plain names at most `MAX_ENTRY`, read to exactly its stated size (its CRC checked as the read ends), as
/// `demo::unpack` holds its entries.
fn unzip(bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>), LooksError> {
    let bad = |m: &dyn std::fmt::Display| LooksError::Model(format!("The {WHAT} won't open: {m}"));
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| bad(&e))?;
    let (mut graph, mut weights) = (None, None);
    for i in 0..zip.len() {
        let mut e = zip.by_index(i).map_err(|e| bad(&e))?;
        let name = e.name().map_err(|e| bad(&e))?.into_owned();
        let file = name.rsplit('/').next().unwrap_or_default();
        let slot = match file {
            GRAPH => &mut graph,
            WEIGHTS => &mut weights,
            _ => continue,
        };
        let plain = name
            .split('/')
            .all(|p| !p.is_empty() && !p.starts_with('.') && !p.contains('\\'));
        if !plain || !e.is_file() || e.is_symlink() || e.size() > MAX_ENTRY {
            return Err(bad(&format!("{name} isn't a plain file")));
        }
        let size = e.size();
        let mut body = Vec::new();
        e.by_ref().take(size + 1).read_to_end(&mut body).map_err(|e| bad(&e))?;
        if body.len() as u64 != size {
            return Err(bad(&format!("{name} isn't the size it says")));
        }
        *slot = Some(body);
    }
    graph.zip(weights).ok_or_else(|| bad(&"a file is missing"))
}

/// The weights served to tract from memory: the graph names them by location, offset and length.
struct Weights(Vec<u8>);

impl tract_onnx::data_resolver::ModelDataResolver for Weights {
    fn read_bytes_from_path(&self, _: &mut Vec<u8>, p: &Path, _: usize, _: Option<usize>) -> TractResult<()> {
        Err(TractError::msg(format!("no file is read: {}", p.display())))
    }

    fn read_external(
        &self,
        buf: &mut Vec<u8>,
        _: &str,
        location: &str,
        offset: usize,
        length: Option<usize>,
    ) -> TractResult<()> {
        let end = length.map_or(Some(self.0.len()), |l| offset.checked_add(l));
        let part = end
            .and_then(|end| self.0.get(offset..end))
            .filter(|_| location == WEIGHTS)
            .ok_or_else(|| TractError::msg("weights not in the model's file"))?;
        buf.extend_from_slice(part);
        Ok(())
    }
}

/// The loaded model.
pub struct Upscaler {
    plan: Option<Arc<Plan>>,
}

impl Upscaler {
    /// Reads the zip (its digest checked; a damaged one is removed), takes its two files out in memory and builds
    /// the plan.
    pub fn load(own_dir: &Path) -> Result<Upscaler, LooksError> {
        if stand_in().is_some() {
            return Ok(Upscaler { plan: None });
        }
        let zip = read_pinned(&own_dir.join(DIR), &FILES[0], WHAT)?;
        let (graph, weights) = unzip(&zip)?;
        drop(zip);
        super::model::use_threads();
        let run = || -> TractResult<Arc<Plan>> {
            let onnx = tract_onnx::Onnx {
                provider: Arc::new(Weights(weights)),
                ..tract_onnx::onnx()
            };
            let proto = onnx.proto_model_for_read(&mut &graph[..])?;
            // a model folder must be named for external weights to be read at all; `Weights` ignores it
            let parsed = onnx.parse(&proto, Some("."))?;
            parsed
                .model
                .with_input_fact(0, f32::fact([1, 3, TILE as usize, TILE as usize]).into())?
                .into_optimized()?
                .into_runnable()
        };
        let plan = run().map_err(|e| LooksError::Model(format!("The {WHAT} won't run: {e}")))?;
        Ok(Upscaler { plan: Some(plan) })
    }

    /// One tile's answer: 3 × 512 × 512, 0–1.
    fn run(&self, input: Vec<f32>) -> Result<Vec<f32>, LooksError> {
        if let Some(f) = stand_in() {
            return Ok(f(&input));
        }
        let fail = |e: &dyn std::fmt::Display| LooksError::Model(format!("The {WHAT} failed: {e}"));
        let plan = self.plan.as_ref().ok_or_else(|| fail(&"not loaded"))?;
        let side = TILE as usize;
        let t = tract_ndarray::Array4::from_shape_vec((1, 3, side, side), input).map_err(|e| fail(&e))?;
        let out = plan.run(tvec!(t.into_tensor().into())).map_err(|e| fail(&e))?;
        let a = out[0].to_plain_array_view::<f32>().map_err(|e| fail(&e))?;
        let want = 3 * (TILE * MODEL_X) as usize * (TILE * MODEL_X) as usize;
        match a.as_slice() {
            Some(s) if s.len() == want => Ok(s.to_vec()),
            _ => Err(fail(&"an answer of the wrong shape")),
        }
    }

    /// `img` `factor` (2 or 4) times as big. Tiles run on `threads()` threads; `done` counts tiles as they finish
    /// (of `tiles(w, h)`); `stop` is read before each tile, and a stopped upscale returns `None`. Refused, before any
    /// tile runs, when the copy would break the decode caps (`fits`).
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn upscale(
        &self,
        img: &RgbaImage,
        factor: u32,
        stop: &AtomicBool,
        done: &AtomicUsize,
    ) -> Result<Option<RgbaImage>, LooksError> {
        let (w, h) = img.dimensions();
        if !matches!(factor, 2 | 4) {
            return Err(LooksError::Model("Upscale makes pictures 2 or 4 times as big".into()));
        }
        if !fits(w, h, factor) {
            return Err(LooksError::Model(TOO_BIG.into()));
        }
        let (cols, rows) = tiles(w, h);
        let total = (cols * rows) as usize;
        let out = Mutex::new(RgbaImage::new(w * factor, h * factor));
        let next = AtomicUsize::new(0);
        let failed: Mutex<Option<LooksError>> = Mutex::new(None);
        let quit = AtomicBool::new(false);
        std::thread::scope(|s| {
            for _ in 0..threads().min(total) {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::SeqCst);
                        if i >= total || stop.load(Ordering::SeqCst) || quit.load(Ordering::SeqCst) {
                            return;
                        }
                        let (tx, ty) = (i as u32 % cols, i as u32 / cols);
                        match self.run(tile_input(img, tx, ty)) {
                            Ok(answer) => {
                                let core = tile_core(&answer, factor);
                                let mut out = out.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                place(&mut out, &core, tx, ty, factor);
                                done.fetch_add(1, Ordering::SeqCst);
                            }
                            Err(e) => {
                                quit.store(true, Ordering::SeqCst);
                                *failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(e);
                                return;
                            }
                        }
                    }
                });
            }
        });
        if let Some(e) = failed.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner) {
            return Err(e);
        }
        if stop.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let mut out = out.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
        blend(&mut out, img);
        Ok(Some(out))
    }
}

/// Said when a picture's copy would be past the caps.
pub const TOO_BIG: &str = "This picture is too big to upscale";

/// The model's input for tile (`tx`, `ty`): 128 × 128 starting `MARGIN` before the tile's core, the picture's edge
/// pixels repeated outward where it reaches past them; RGB 0–1, channels first. Transparency is ignored (the alpha
/// channel is enlarged on its own, `blend`).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)]
#[must_use]
pub fn tile_input(img: &RgbaImage, tx: u32, ty: u32) -> Vec<f32> {
    let (w, h) = (i64::from(img.width()), i64::from(img.height()));
    let n = (TILE * TILE) as usize;
    let mut input = vec![0.0; 3 * n];
    for y in 0..TILE {
        let sy = (i64::from(ty * CORE + y) - i64::from(MARGIN)).clamp(0, h - 1) as u32;
        for x in 0..TILE {
            let sx = (i64::from(tx * CORE + x) - i64::from(MARGIN)).clamp(0, w - 1) as u32;
            let p = img.get_pixel(sx, sy);
            let q = (y * TILE + x) as usize;
            for c in 0..3 {
                input[c * n + q] = f32::from(p[c]) / 255.0;
            }
        }
    }
    input
}

/// A tile's answer (3 × 512 × 512, 0–1) as the part kept: its core, `CORE × factor` square, the answer shrunk first
/// (Lanczos) for × 2.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)]
#[must_use]
pub fn tile_core(answer: &[f32], factor: u32) -> RgbImage {
    let side = TILE * MODEL_X;
    let n = (side * side) as usize;
    let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
    let big = RgbImage::from_fn(side, side, |x, y| {
        let k = (y * side + x) as usize;
        Rgb([byte(answer[k]), byte(answer[n + k]), byte(answer[2 * n + k])])
    });
    let scaled = if factor == MODEL_X {
        big
    } else {
        imageops::resize(&big, TILE * factor, TILE * factor, FilterType::Lanczos3)
    };
    imageops::crop_imm(&scaled, MARGIN * factor, MARGIN * factor, CORE * factor, CORE * factor).to_image()
}

/// A tile's core into the copy at its place; the part past the picture's edge is left out.
fn place(out: &mut RgbaImage, core: &RgbImage, tx: u32, ty: u32, factor: u32) {
    let (x0, y0) = (tx * CORE * factor, ty * CORE * factor);
    for (x, y, p) in core.enumerate_pixels() {
        if let Some(q) = out.get_pixel_mut_checked(x0 + x, y0 + y) {
            *q = image::Rgba([p[0], p[1], p[2], 255]);
        }
    }
}

/// The model's colours mixed with a plain enlargement of the original (`MODEL_SHARE` the model's), whose
/// transparency the copy takes as it is.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn blend(out: &mut RgbaImage, original: &RgbaImage) {
    let plain = imageops::resize(original, out.width(), out.height(), FilterType::Lanczos3);
    for (q, p) in out.pixels_mut().zip(plain.pixels()) {
        for c in 0..3 {
            q[c] = (f32::from(q[c]) * MODEL_SHARE + f32::from(p[c]) * (1.0 - MODEL_SHARE)).round() as u8;
        }
        q[3] = p[3];
    }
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

    /// A stand-in model: each input pixel repeated 4 × 4 (nearest neighbour).
    fn nearest(input: &[f32]) -> Vec<f32> {
        let (s, o) = (TILE as usize, (TILE * MODEL_X) as usize);
        let mut out = vec![0.0; 3 * o * o];
        for c in 0..3 {
            for y in 0..o {
                for x in 0..o {
                    out[c * o * o + y * o + x] = input[c * s * s + (y / 4) * s + x / 4];
                }
            }
        }
        out
    }

    #[allow(clippy::many_single_char_names)]
    fn noise(w: u32, h: u32) -> RgbaImage {
        let mut seed = 11u32;
        RgbaImage::from_fn(w, h, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, d] = seed.to_le_bytes();
            Rgba([a, b, c, d])
        })
    }

    #[test]
    fn tiles_cover_the_picture() {
        assert_eq!(tiles(96, 96), (1, 1));
        assert_eq!(tiles(97, 1), (2, 1));
        assert_eq!(tiles(300, 200), (4, 3));
        for (w, h) in [(1, 1), (95, 200), (96, 97), (500, 333)] {
            let (c, r) = tiles(w, h);
            assert!(c * CORE >= w && (c - 1) * CORE < w, "{w}");
            assert!(r * CORE >= h && (r - 1) * CORE < h, "{h}");
        }
    }

    #[test]
    fn tile_input_repeats_the_edges() {
        let img = noise(50, 40);
        let t = tile_input(&img, 0, 0);
        let n = (TILE * TILE) as usize;
        let at = |x: u32, y: u32, c: usize| t[c * n + (y * TILE + x) as usize];
        let px = |x: u32, y: u32, c: usize| f32::from(img.get_pixel(x, y)[c]) / 255.0;
        // the margin before the picture is its first row and column repeated
        assert_eq!(at(0, 0, 0), px(0, 0, 0));
        assert_eq!(at(3, MARGIN + 5, 1), px(0, 5, 1));
        // the core starts at the picture's corner
        assert_eq!(at(MARGIN + 7, MARGIN + 9, 2), px(7, 9, 2));
        // past the far edge: its last pixels repeated
        assert_eq!(at(TILE - 1, TILE - 1, 0), px(49, 39, 0));
        // a later tile's margin reaches back into the one before
        let t = tile_input(&noise(300, 40), 1, 0);
        let img = noise(300, 40);
        assert_eq!(t[0], f32::from(img.get_pixel(CORE - MARGIN, 0)[0]) / 255.0);
    }

    /// The stand-in model through the real tiling: a nearest-neighbour enlargement is what it must make, so a seam
    /// or a misplaced core would show.
    #[test]
    fn seams_use_only_cores() {
        let img = noise(250, 130);
        let mut out = RgbaImage::new(1000, 520);
        let (c, r) = tiles(250, 130);
        for ty in 0..r {
            for tx in 0..c {
                let core = tile_core(&nearest(&tile_input(&img, tx, ty)), 4);
                place(&mut out, &core, tx, ty, 4);
            }
        }
        for (x, y, p) in out.enumerate_pixels() {
            let q = img.get_pixel(x / 4, y / 4);
            assert_eq!(&p.0[..3], &q.0[..3], "at {x},{y}");
        }
        // × 2: the answer halved, still in place (a flat picture stays flat)
        let flat = RgbaImage::from_pixel(200, 100, Rgba([40, 90, 200, 255]));
        let core = tile_core(&nearest(&tile_input(&flat, 1, 0)), 2);
        assert_eq!(core.dimensions(), (CORE * 2, CORE * 2));
        assert!(core.pixels().all(|p| p.0 == [40, 90, 200]));
    }

    #[test]
    fn blend_mixes_in_the_original_and_keeps_its_alpha() {
        let original = RgbaImage::from_pixel(10, 10, Rgba([200, 0, 100, 77]));
        let mut out = RgbaImage::from_pixel(20, 20, Rgba([0, 200, 100, 255]));
        blend(&mut out, &original);
        assert!(
            out.pixels().all(|p| p.0 == [50, 150, 100, 77]),
            "{:?}",
            out.get_pixel(5, 5)
        );
    }

    #[test]
    fn fits_holds_the_caps() {
        assert!(fits(1000, 1000, 4));
        assert!(fits(4096, 4096, 4), "exactly two copy-sized buffers under MAX_ALLOC");
        assert!(!fits(4097, 4096, 4));
        assert!(fits(8192, 8192, 2));
        assert!(!fits(8193, 8192, 2));
        assert!(!fits(0, 10, 2));
        assert!(estimate_secs(96, 96) >= 1);
    }

    #[cfg(feature = "test-pace")]
    #[test]
    fn upscale_runs_the_stand_in_and_stops() {
        *RUN_FOR_TESTS.write().unwrap() = Some(nearest);
        let up = Upscaler::load(Path::new("/nowhere")).unwrap();
        let img = noise(150, 100);
        let done = AtomicUsize::new(0);
        let out = up.upscale(&img, 2, &AtomicBool::new(false), &done).unwrap().unwrap();
        assert_eq!(out.dimensions(), (300, 200));
        assert_eq!(done.load(Ordering::SeqCst), 4);
        assert!(up.upscale(&img, 4, &AtomicBool::new(true), &done).unwrap().is_none());
        assert!(up.upscale(&img, 3, &AtomicBool::new(false), &done).is_err());
        assert_eq!(
            up.upscale(&RgbaImage::new(5000, 5000), 4, &AtomicBool::new(false), &done)
                .err(),
            Some(LooksError::Model(TOO_BIG.into()))
        );
    }

    #[test]
    fn unzip_takes_only_the_two_files() {
        use std::io::Write as _;
        let zip = |entries: &[(&str, &[u8])]| {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, body) in entries {
                w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                w.write_all(body).unwrap();
            }
            w.finish().unwrap().into_inner()
        };
        let ok = zip(&[
            ("m/metadata.json", b"{}"),
            ("m/real_esrgan_general_x4v3.onnx", b"graph"),
            ("m/real_esrgan_general_x4v3.data", b"weights"),
        ]);
        assert_eq!(unzip(&ok).unwrap(), (b"graph".to_vec(), b"weights".to_vec()));
        assert!(unzip(&zip(&[("m/real_esrgan_general_x4v3.onnx", b"graph")])).is_err());
        let sneaky = zip(&[
            ("../real_esrgan_general_x4v3.onnx", b"graph"),
            ("m/real_esrgan_general_x4v3.data", b"weights"),
        ]);
        assert!(unzip(&sneaky).is_err());
        assert!(unzip(b"not a zip").is_err());
    }

    #[test]
    fn file_is_pinned() {
        let f = &FILES[0];
        assert!(
            f.url
                .starts_with("https://qaihub-public-assets.s3.us-west-2.amazonaws.com/")
        );
        assert!(f.url.ends_with(f.name));
        assert_eq!(f.sha256.len(), 64);
    }

    #[test]
    fn encode_like_keeps_the_kind() {
        let img = RgbaImage::from_pixel(8, 8, image::Rgba([200, 10, 10, 255]));
        let sniff = |b: &[u8]| crate::import::picture_mime(b);
        assert_eq!(sniff(&encode_like("a.jpg", &img).unwrap()), Some("image/jpeg"));
        assert_eq!(sniff(&encode_like("a.JPEG", &img).unwrap()), Some("image/jpeg"));
        assert_eq!(sniff(&encode_like("a.webp", &img).unwrap()), Some("image/webp"));
        for other in ["a.png", "a.gif", "a.jxl", "a.bmp", "a"] {
            assert_eq!(sniff(&encode_like(other, &img).unwrap()), Some("image/png"), "{other}");
        }
    }
}

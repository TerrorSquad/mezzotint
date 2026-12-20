//! The CLIP ViT-B/32 model (ADR 0015): its four pinned files, their download on request, and the two towers run in
//! tract. The fp16 export is converted to f32 at load: tract runs the 8-bit export about 60 times slower, and the
//! f32 graph gives the same scores as the fp32 export at half its download.

use super::LooksError;
use super::tokenizer::{CONTEXT, END, Tokenizer};
use crate::download::Stop;
use crate::download::net::{Net, NetError};
use image::DynamicImage;
use image::imageops::FilterType;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use tract_onnx::prelude::*;

pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

macro_rules! pinned {
    ($path:literal) => {
        concat!(
            "https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/6b7c523703ae26e39be4b03774966f8571c7f523/",
            $path
        )
    };
}

/// The vision and text towers, then the tokenizer's files; about 300 MB in all.
pub static FILES: &[ModelFile] = &[
    ModelFile {
        name: "vision_model_fp16.onnx",
        url: pinned!("onnx/vision_model_fp16.onnx"),
        bytes: 176_080_659,
        sha256: "35c4e0fb0aeee527dcde1693520b214a34424a786babd530f35366bad5844efd",
    },
    ModelFile {
        name: "text_model_fp16.onnx",
        url: pinned!("onnx/text_model_fp16.onnx"),
        bytes: 127_339_794,
        sha256: "df587ffbf248bf20d44fa6e16adc5ebc27ead691860e5333dbdaab5fd6bf3f6e",
    },
    ModelFile {
        name: "vocab.json",
        url: pinned!("vocab.json"),
        bytes: 862_328,
        sha256: "5047b556ce86ccaf6aa22b3ffccfc52d391ea4accdab9c2f2407da5b742d4363",
    },
    ModelFile {
        name: "merges.txt",
        url: pinned!("merges.txt"),
        bytes: 524_619,
        sha256: "9fd691f7c8039210e0fced15865466c65820d09b63988b0174bfe25de299051a",
    },
];

/// Test-only stand-ins for `FILES` (a fake model host's addresses and digests), read by `model_state` and
/// `fetch_missing`. It exists only with the `test-pace` feature, which only the crates' own dev-dependencies turn on,
/// as `net::PACE_PER_MILLE` does: a shipped build can only fetch the pinned files.
#[cfg(feature = "test-pace")]
#[doc(hidden)]
pub static FILES_FOR_TESTS: std::sync::RwLock<Option<&'static [ModelFile]>> = std::sync::RwLock::new(None);

/// The files to fetch: `FILES`, always, outside tests.
#[must_use]
pub fn files() -> &'static [ModelFile] {
    #[cfg(feature = "test-pace")]
    if let Some(f) = *FILES_FOR_TESTS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        return f;
    }
    FILES
}

/// The whole download, in bytes (what Settings' button says).
#[must_use]
pub fn download_bytes() -> u64 {
    files().iter().map(|f| f.bytes).sum()
}

/// The model's folder under `<data>/mezzotint/`.
pub const DIR: &str = "models/clip-vit-b32";
/// The length of an embedding.
pub const DIM: usize = 512;
const SIDE: usize = 224;
// CLIP's published values, verbatim
#[allow(clippy::excessive_precision)]
const MEAN: [f32; 3] = [0.481_454_66, 0.457_827_5, 0.408_210_73];
#[allow(clippy::excessive_precision)]
const STD: [f32; 3] = [0.268_629_54, 0.261_302_58, 0.275_777_11];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelState {
    Missing,
    Partial,
    Ready,
}

fn file_len(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok().map(|m| m.len())
}

/// Ready only when every file has its pinned size; Missing when nothing (not even a piece) is there yet.
#[must_use]
pub fn model_state(own_dir: &Path) -> ModelState {
    state_of(&own_dir.join(DIR), files())
}

/// `model_state` for any pinned files in `dir` (the face model's too, `faces.rs`).
#[must_use]
pub fn state_of(dir: &Path, files: &[ModelFile]) -> ModelState {
    let ready = files
        .iter()
        .filter(|f| file_len(&dir.join(f.name)) == Some(f.bytes))
        .count();
    let started = files
        .iter()
        .any(|f| file_len(&dir.join(f.name)).is_some() || file_len(&dir.join(format!("{}.part", f.name))).is_some());
    match (ready, started) {
        (n, _) if n == files.len() => ModelState::Ready,
        (_, false) => ModelState::Missing,
        _ => ModelState::Partial,
    }
}

/// Removes `files` (and a piece of one) from `dir`, then the folder when that leaves it empty.
pub fn remove_files(dir: &Path, files: &[ModelFile]) -> std::io::Result<()> {
    for f in files {
        for name in [f.name.to_string(), format!("{}.part", f.name)] {
            match crate::fsio::remove_file(&dir.join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    // anything else in it isn't ours to remove
    let _ = crate::fsio::remove_dir(dir);
    Ok(())
}

/// Fetches each of `files` into `dir` that isn't at its pinned size, one after another. `done` and `total` count
/// bytes over all the files (files already in place count as done).
pub async fn fetch_missing(
    net: &Net,
    dir: &Path,
    files: &[ModelFile],
    done: &AtomicU64,
    total: &AtomicU64,
    stop: &Stop,
) -> Result<(), NetError> {
    use std::sync::atomic::Ordering::SeqCst;
    std::fs::create_dir_all(dir).map_err(|e| NetError::Network(e.to_string()))?;
    total.store(files.iter().map(|f| f.bytes).sum(), SeqCst);
    let todo: Vec<&ModelFile> = files
        .iter()
        .filter(|f| file_len(&dir.join(f.name)) != Some(f.bytes))
        .collect();
    done.store(total.load(SeqCst) - todo.iter().map(|f| f.bytes).sum::<u64>(), SeqCst);
    for f in todo {
        net.fetch_file(f.url, f.bytes, f.sha256, &dir.join(f.name), done, stop)
            .await?;
    }
    Ok(())
}

/// Reads a file and checks it against its pin; a damaged one is removed, so Settings offers the download again.
/// `what` names the model in the error ("look-search model").
pub(super) fn read_pinned(dir: &Path, f: &ModelFile, what: &str) -> Result<Vec<u8>, LooksError> {
    let path: PathBuf = dir.join(f.name);
    let bytes = std::fs::read(&path).map_err(|_| LooksError::Model(format!("The {what} isn't downloaded yet")))?;
    if bytes.len() as u64 != f.bytes || crate::key::hex(&Sha256::digest(&bytes)) != f.sha256 {
        let _ = std::fs::remove_file(&path);
        return Err(LooksError::Model(format!(
            "A file of the {what} was damaged and has been removed: download it again in Settings"
        )));
    }
    Ok(bytes)
}

const WHAT: &str = "look-search model";

pub(super) type Plan = TypedRunnableModel;

/// Puts tract's matrix maths on a pool of half the computer's threads, 1 to 4, once per process. tract runs
/// single-threaded by default, which leaves every model 3-4 times slower than it need be; half the threads (the
/// face pass's rule) leaves the rest for the window and the indexer's own threads. The pool is one for the whole
/// process: the indexer's threads, a face pass's and an upscale's tiles all queue on it, so they share these
/// threads rather than each starting its own.
pub(super) fn use_threads() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let n = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
        tract_linalg::multithread::set_default_executor(tract_linalg::multithread::Executor::multithread(n));
    });
}

fn plan(onnx: &[u8], input: InferenceFact) -> Result<Arc<Plan>, LooksError> {
    use_threads();
    let run = || -> TractResult<Arc<Plan>> {
        let to_f32 = tract_onnx::tract_core::transform::get_transform("f16_to_f32")?
            .ok_or_else(|| TractError::msg("no f16_to_f32 transform"))?;
        // the export's value_info names a symbolic batch that won't unify with our fixed batch of one
        let typed = tract_onnx::onnx()
            .with_ignore_value_info(true)
            .model_for_read(&mut &onnx[..])?
            .with_input_fact(0, input)?
            .into_typed()?
            .into_decluttered()?;
        to_f32.transform_into(typed)?.into_optimized()?.into_runnable()
    };
    run().map_err(|e| LooksError::Model(format!("The look-search model won't run: {e}")))
}

/// One or both towers. The app loads the vision half for an indexer round that has pictures to look at and the text
/// half for a words search, and lets each go when idle.
pub struct Model {
    vision: Option<Arc<Plan>>,
    text: Option<(Arc<Plan>, Tokenizer)>,
}

fn vision_plan(dir: &Path) -> Result<Arc<Plan>, LooksError> {
    // the file's bytes go as soon as the plan is built
    plan(
        &read_pinned(dir, &FILES[0], WHAT)?,
        f32::fact([1, 3, SIDE, SIDE]).into(),
    )
}

fn text_plan(dir: &Path) -> Result<(Arc<Plan>, Tokenizer), LooksError> {
    // every file read before any error returns: each damaged one is removed in the same go
    let [text, vocab, merges] = [1, 2, 3].map(|i| read_pinned(dir, &FILES[i], WHAT));
    let tokenizer = Tokenizer::from_files(&vocab?, &merges?)?;
    Ok((plan(&text?, i64::fact([1, CONTEXT]).into())?, tokenizer))
}

fn not_loaded() -> LooksError {
    LooksError::Model("That half of the look-search model isn't loaded".into())
}

impl Model {
    /// Both towers; each file's digest is checked as it is read.
    pub fn load(own_dir: &Path) -> Result<Model, LooksError> {
        let dir = own_dir.join(DIR);
        // both halves tried before an error returns, so every damaged file is removed at once
        let (vision, text) = (vision_plan(&dir), text_plan(&dir));
        Ok(Model {
            vision: Some(vision?),
            text: Some(text?),
        })
    }

    /// The picture tower only (the indexer, a dropped picture).
    pub fn load_vision(own_dir: &Path) -> Result<Model, LooksError> {
        Ok(Model {
            vision: Some(vision_plan(&own_dir.join(DIR))?),
            text: None,
        })
    }

    /// The words tower and tokenizer only (a words search).
    pub fn load_text(own_dir: &Path) -> Result<Model, LooksError> {
        Ok(Model {
            vision: None,
            text: Some(text_plan(&own_dir.join(DIR))?),
        })
    }

    /// Unit-length embedding of a decoded picture (centre square, 224 bicubic, CLIP mean/std).
    pub fn embed_image(&self, img: &DynamicImage) -> Result<[f32; DIM], LooksError> {
        run(
            self.vision.as_ref().ok_or_else(not_loaded)?,
            preprocess(img).into_tensor(),
        )
    }

    /// Unit-length embedding of words (lower case, at most 77 tokens with start and end).
    pub fn embed_text(&self, text: &str) -> Result<[f32; DIM], LooksError> {
        let (plan, tokenizer) = self.text.as_ref().ok_or_else(not_loaded)?;
        let mut ids = tokenizer.encode(text);
        // padded with the end token: the tower reads the first end, and its mask hides what follows
        ids.resize(CONTEXT, END);
        let input =
            tract_ndarray::Array2::from_shape_vec((1, CONTEXT), ids).map_err(|e| LooksError::Model(e.to_string()))?;
        run(plan, input.into_tensor())
    }
}

fn run(plan: &Arc<Plan>, input: Tensor) -> Result<[f32; DIM], LooksError> {
    let fail = |e: &dyn std::fmt::Display| LooksError::Model(format!("The look-search model failed: {e}"));
    let out = plan.run(tvec!(input.into())).map_err(|e| fail(&e))?;
    let view = out[0].to_plain_array_view::<f32>().map_err(|e| fail(&e))?;
    let mut v = [0.0; DIM];
    if view.len() != DIM {
        return Err(fail(&"an embedding of the wrong length"));
    }
    for (o, x) in v.iter_mut().zip(view.iter()) {
        *o = *x;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(f32::MIN_POSITIVE);
    for x in &mut v {
        *x /= norm;
    }
    Ok(v)
}

/// CLIP's preprocessing: the centred square (side min(w, h)) cut out, resized to 224×224 (bicubic), each channel
/// scaled to 0..1 and normalised by CLIP's mean and standard deviation. 1×3×224×224, channels first. Cutting first
/// means a very long picture is never enlarged along its long side.
#[allow(clippy::cast_possible_truncation)]
fn preprocess(img: &DynamicImage) -> tract_ndarray::Array4<f32> {
    let side = img.width().min(img.height()).max(1);
    let (x0, y0) = (
        img.width().saturating_sub(side) / 2,
        img.height().saturating_sub(side) / 2,
    );
    let small = img
        .crop_imm(x0, y0, side, side)
        .resize_exact(SIDE as u32, SIDE as u32, FilterType::CatmullRom)
        .to_rgb8();
    tract_ndarray::Array4::from_shape_fn((1, 3, SIDE, SIDE), |(_, c, y, x)| {
        let p = small.get_pixel(x as u32, y as u32);
        (f32::from(p[c]) / 255.0 - MEAN[c]) / STD[c]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn preprocess_table() {
        for (w, h) in [(640, 480), (100, 1000), (1, 5000), (2, 20000)] {
            let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(w, h, Rgb([255, 128, 0])));
            let t = preprocess(&img);
            assert_eq!(t.shape(), &[1, 3, 224, 224]);
            // a flat picture keeps its colour through the resize: (v / 255 - mean) / std per channel
            for (c, v) in [255.0f32, 128.0, 0.0].into_iter().enumerate() {
                let want = (v / 255.0 - MEAN[c]) / STD[c];
                assert!((t[[0, c, 100, 37]] - want).abs() < 1e-5, "{w}x{h} channel {c}");
            }
        }
        // the centre crop: a picture split left/right keeps its middle column in the middle
        let mut img = RgbImage::from_pixel(448, 224, Rgb([0, 0, 0]));
        for x in 224..448 {
            for y in 0..224 {
                img.put_pixel(x, y, Rgb([255, 255, 255]));
            }
        }
        let t = preprocess(&DynamicImage::ImageRgb8(img));
        assert!(t[[0, 0, 5, 0]] < 0.0 && t[[0, 0, 5, 223]] > 0.0);
    }

    #[test]
    fn files_are_pinned() {
        for f in FILES {
            assert!(
                f.url
                    .starts_with("https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/6b7c5237")
            );
            assert!(f.url.ends_with(f.name));
            assert_eq!(f.sha256.len(), 64);
        }
        let total: u64 = FILES.iter().map(|f| f.bytes).sum();
        assert!((290_000_000..320_000_000).contains(&total), "about 300 MB: {total}");
    }
}

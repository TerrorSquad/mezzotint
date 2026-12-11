//! Thumbnails for the grids: made (when missing) and decoded on background threads, nearest the viewport first,
//! kept in a bounded cache whose evictions leave the GPU atlas too.

use crate::schedule::Lru;
use gpui_kit::{AppContext as _, AsyncApp, Context, RenderImage, WeakEntity, Window};
use image::{Frame, ImageFormat, RgbaImage};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::thumbs::Size;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// (gallery folder, picture file)
type Item = (String, String);

const FULL_CAP: usize = 1500;
/// Decoded full thumbnails take at most this many bytes. A 960 px one (on high-density screens) is about 2.5 MB, so the count
/// cap alone let the cache reach 6 GB at 50k pictures; 512 MB still holds about 200, a 4K screen of tiles and more.
const FULL_BUDGET: usize = 512 << 20;
const PLACEHOLDER_CAP: usize = 20000;

/// Knobs the screenshot tests turn so a shot never depends on the machine (a GPUI global, test builds only). With
/// it set, a grid also holds back the thumbnails it loads until all it wants have loaded, then shows them together.
/// GPUI's atlas packs images unpadded in the order they are first painted, and a tile's edge pixels are filtered
/// against its atlas neighbours: tiles arriving over several frames (how many per frame follows the loader width,
/// from the cores) left the same screen's edges different on a 1-core container and an 8-core one. Shown together,
/// they are painted, so packed, in the grid's own order. Upstream: <https://github.com/zed-industries/zed/issues/67729>
/// (padding the atlas would make this hold unnecessary).
#[cfg(feature = "test-support")]
#[derive(Clone, Default)]
pub struct QaKnobs {
    /// Thumbnail loads at once in every grid, instead of one fewer than the cores.
    pub thumb_loaders: Option<usize>,
    /// Thumbnail jobs started by every grid so far: a shot is settled once a frame starts none.
    pub thumb_jobs: Arc<AtomicUsize>,
    /// The ☰ menu's button drawn (and `app.menu` handled) or not, whatever the system: tests run Linux's menu on a
    /// Mac with it (`app_menu::shown`). None is the system's own answer.
    pub menu_button: Option<bool>,
}

#[cfg(feature = "test-support")]
impl gpui_kit::Global for QaKnobs {}

#[derive(Clone)]
pub enum Tile {
    Ready(Arc<RenderImage>),
    /// The 20 px placeholder, while the full thumbnail is on its way.
    Placeholder(Arc<RenderImage>),
    Pending,
    /// A video or a file that doesn't decode.
    NoPreview,
}

pub struct Thumbs {
    lib: Arc<OpenLibrary>,
    full: Lru<Item, Arc<RenderImage>>,
    /// Bytes of decoded pixels in `full`, kept under `budget`.
    full_bytes: usize,
    budget: usize,
    placeholders: Lru<Item, Arc<RenderImage>>,
    /// The face blur key each cached image was drawn under (`face_blur::key`), by (item, full): a stale one loads
    /// again, and one drawn unhidden is never shown for a picture now hidden.
    made: HashMap<(Item, bool), u64>,
    queue: VecDeque<Item>,
    in_flight: HashSet<Item>,
    // ponytail: every error sticks until the library is reopened (a new Thumbs); retry I/O errors if that bites
    failed: HashSet<Item>,
    /// Evicted images, dropped from the atlas on the next frame: one may still be painted in this one.
    evicted: Vec<Arc<RenderImage>>,
    double: bool,
    max_in_flight: usize,
    /// Thumbnail loads started by jobs (a test hook: dropped wants must never reach here).
    pub loads: Arc<AtomicUsize>,
    /// The most jobs ever in flight at once (the bench checks it never passes `max_in_flight`).
    pub peak_in_flight: usize,
    #[cfg(feature = "test-support")]
    jobs: Option<Arc<AtomicUsize>>,
    /// Loaded thumbnails held back until the last job ends (only with `QaKnobs`): (item, image, face blur key, full).
    #[cfg(feature = "test-support")]
    held: Vec<(Item, Arc<RenderImage>, u64, bool)>,
}

/// One thumbnail, made if needed and decoded to the BGRA GPUI wants. Runs on a background thread.
/// Whether a grid whose widest tile is `widest` logical pixels wants the double-size thumbnails at `scale`: only
/// when the normal size would be drawn larger than it is.
#[must_use]
pub fn double(widest: f32, scale: f32) -> bool {
    #[allow(clippy::cast_precision_loss)] // 480
    let normal = Size::Normal.width() as f32;
    widest * scale > normal
}

/// A loaded thumbnail and the face blur key it was drawn under.
type Loaded = (Arc<RenderImage>, u64);

fn load(lib: &OpenLibrary, (gallery, file): &Item, size: Size, loads: &AtomicUsize) -> Result<Loaded, LibraryError> {
    loads.fetch_add(1, Ordering::SeqCst);
    let bytes = lib.thumbnail(gallery, file, size)?;
    let mut img = image::load_from_memory_with_format(&bytes, ImageFormat::WebP)
        .map_err(|_| LibraryError::NoPreview(file.clone()))?
        .into_rgba8();
    let key = crate::face_blur::apply(lib, gallery, file, &mut img);
    Ok((render_image(img), key))
}

/// Bytes of an image's decoded pixels.
fn bytes(img: &RenderImage) -> usize {
    img.as_bytes(0).map_or(0, <[u8]>::len)
}

/// An image GPUI can paint: it wants BGRA, so red and blue swap.
#[must_use]
pub fn render_image(mut img: RgbaImage) -> Arc<RenderImage> {
    for px in img.pixels_mut() {
        px.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([Frame::new(img)]))
}

impl Thumbs {
    #[must_use]
    pub fn new(lib: Arc<OpenLibrary>) -> Self {
        Self::with_caps(lib, FULL_CAP, PLACEHOLDER_CAP)
    }

    /// Smaller caches, for tests.
    #[must_use]
    pub fn with_caps(lib: Arc<OpenLibrary>, full: usize, placeholders: usize) -> Self {
        // one core left for the UI thread
        let cores = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
        Thumbs {
            lib,
            full: Lru::new(full),
            full_bytes: 0,
            budget: FULL_BUDGET,
            placeholders: Lru::new(placeholders),
            made: HashMap::new(),
            queue: VecDeque::new(),
            in_flight: HashSet::new(),
            failed: HashSet::new(),
            evicted: Vec::new(),
            double: false,
            max_in_flight: cores.saturating_sub(1).max(2),
            loads: Arc::new(AtomicUsize::new(0)),
            peak_in_flight: 0,
            #[cfg(feature = "test-support")]
            jobs: None,
            #[cfg(feature = "test-support")]
            held: Vec::new(),
        }
    }

    /// Takes the screenshot tests' `QaKnobs` when they set one; nothing otherwise (and nothing in a release build).
    #[must_use]
    #[cfg_attr(
        not(feature = "test-support"),
        allow(unused_variables, unused_mut, clippy::missing_const_for_fn)
    )]
    pub fn knobs(mut self, cx: &gpui_kit::App) -> Self {
        #[cfg(feature = "test-support")]
        // only the screenshot tests' knobs, which set the loaders: a test turning the menu knob alone keeps its grids
        if let Some(knobs) = cx.try_global::<QaKnobs>().filter(|k| k.thumb_loaders.is_some()) {
            if let Some(width) = knobs.thumb_loaders {
                self.max_in_flight = width.max(1);
            }
            self.jobs = Some(knobs.thumb_jobs.clone());
        }
        self
    }

    #[must_use]
    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight
    }

    /// A smaller byte budget for the full thumbnails, for tests.
    #[must_use]
    pub fn with_budget(mut self, bytes: usize) -> Self {
        self.budget = bytes;
        self
    }

    /// Bytes of decoded full thumbnails held now.
    #[must_use]
    pub fn full_bytes(&self) -> usize {
        self.full_bytes
    }

    /// Images waiting to leave the atlas on the next frame.
    #[must_use]
    pub fn evicted_len(&self) -> usize {
        self.evicted.len()
    }

    /// Lets every image go from the GPU atlas: the evicted ones and both caches. The grid calls it when it goes away;
    /// without it up to 21500 images would stay in the atlas.
    pub fn release(&mut self, window: &mut Window) {
        for img in self.take_images() {
            let _ = window.drop_image(img);
        }
    }

    /// Empties both caches and the evicted list, for an owner that has no window at hand (the library changing):
    /// it drops the images from the atlas on its next frame.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        let mut all = std::mem::take(&mut self.evicted);
        self.full_bytes = 0;
        self.made.clear();
        all.extend(self.full.drain());
        all.extend(self.placeholders.drain());
        all
    }

    /// What to paint for this picture now. Marks it as just used.
    pub fn get(&mut self, gallery: &str, file: &str) -> Tile {
        let key = (gallery.to_string(), file.to_string());
        let now = crate::face_blur::key(&self.lib, gallery, file);
        let ok = |made: &HashMap<(Item, bool), u64>, full| {
            made.get(&(key.clone(), full))
                .is_some_and(|m| crate::face_blur::drawable(*m, now))
        };
        if let Some(img) = self.full.get(&key).filter(|_| ok(&self.made, true)) {
            Tile::Ready(img.clone())
        } else if let Some(img) = self.placeholders.get(&key).filter(|_| ok(&self.made, false)) {
            Tile::Placeholder(img.clone())
        } else if self.failed.contains(&key) {
            Tile::NoPreview
        } else {
            Tile::Pending
        }
    }

    /// The 20 px placeholder alone, even when the full thumbnail is ready (thumbnail blur). Marks it as just used.
    pub fn placeholder(&mut self, gallery: &str, file: &str) -> Option<Arc<RenderImage>> {
        let key = (gallery.to_string(), file.to_string());
        let now = crate::face_blur::key(&self.lib, gallery, file);
        let made = *self.made.get(&(key.clone(), false))?;
        crate::face_blur::drawable(made, now)
            .then(|| self.placeholders.get(&key).cloned())
            .flatten()
    }

    /// The grid's wanted pictures this frame, nearest first (`near_to_far`). It replaces the queue, so pictures
    /// scrolled past and not yet started are never loaded; jobs already running finish. `widest` is the widest
    /// tile the grid draws now, in logical pixels: the double size only when the normal one would be stretched on
    /// this screen (a 2x screen's default square tiles are ~420 px: the 960 px ones held four times the pixels, M29).
    pub fn want(&mut self, wanted: Vec<Item>, widest: f32, window: &mut Window, cx: &mut Context<Self>) {
        for img in self.evicted.drain(..) {
            // the atlas only forgets the image; there is nothing to recover from
            let _ = window.drop_image(img);
        }
        self.double = double(widest, window.scale_factor());
        let (full, in_flight, failed, made, lib) =
            (&mut self.full, &self.in_flight, &self.failed, &self.made, &self.lib);
        // a thumbnail drawn under another face blur key than the picture's now loads again
        let fresh = |i: &Item| made.get(&(i.clone(), true)) == Some(&crate::face_blur::key(lib, &i.0, &i.1));
        let queue: VecDeque<Item> = wanted
            .into_iter()
            .filter(|i| !in_flight.contains(i) && !failed.contains(i) && (full.get(i).is_none() || !fresh(i)))
            .collect();
        // held thumbnails (screenshot tests only) are loaded already
        self.queue = queue.into_iter().filter(|i| !self.is_held(i)).collect();
        self.start_jobs(cx);
    }

    #[cfg(feature = "test-support")]
    fn is_held(&self, item: &Item) -> bool {
        self.held.iter().any(|(i, _, _, full)| *full && i == item)
    }

    #[cfg(not(feature = "test-support"))]
    #[allow(clippy::unused_self)]
    const fn is_held(&self, _: &Item) -> bool {
        false
    }

    fn start_jobs(&mut self, cx: &mut Context<Self>) {
        while self.in_flight.len() < self.max_in_flight {
            let Some(item) = self.queue.pop_front() else { return };
            if !self.in_flight.insert(item.clone()) {
                continue;
            }
            self.peak_in_flight = self.peak_in_flight.max(self.in_flight.len());
            #[cfg(feature = "test-support")]
            if let Some(jobs) = &self.jobs {
                jobs.fetch_add(1, Ordering::Relaxed);
            }
            let need_placeholder = self.placeholders.get(&item).is_none()
                || self.made.get(&(item.clone(), false)) != Some(&crate::face_blur::key(&self.lib, &item.0, &item.1));
            let size = if self.double { Size::Double } else { Size::Normal };
            let (lib, loads) = (self.lib.clone(), self.loads.clone());
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let run = |size, cx: &mut AsyncApp| {
                    let (lib, loads, item) = (lib.clone(), loads.clone(), item.clone());
                    cx.background_spawn(async move { load(&lib, &item, size, &loads) })
                };
                if need_placeholder {
                    let got = run(Size::Lqip, cx).await;
                    if !this.update(cx, |t, cx| t.done(&item, got, false, cx)).unwrap_or(false) {
                        return;
                    }
                }
                let got = run(size, cx).await;
                let _ = this.update(cx, |t, cx| t.done(&item, got, true, cx));
            })
            .detach();
        }
    }

    /// A job's result: cached (what it evicts waits for the next frame) or remembered as no preview. The job ends
    /// with its full thumbnail or its first error, and the next one starts. Returns whether it loaded.
    fn done(&mut self, item: &Item, got: Result<Loaded, LibraryError>, full: bool, cx: &mut Context<Self>) -> bool {
        #[cfg(feature = "test-support")]
        let got = match got {
            Ok(img) if self.jobs.is_some() => {
                self.held.push((item.clone(), img.0, img.1, full));
                if full {
                    self.in_flight.remove(item);
                    self.start_jobs(cx);
                    self.release_held(cx);
                }
                return true;
            }
            got => got,
        };
        // NoPreview (videos, broken files), Locked or anything else: a tile without a picture, never a panic
        let ok = if let Ok((img, key)) = got {
            self.keep(item, img, key, full);
            true
        } else {
            self.failed.insert(item.clone());
            false
        };
        if full || !ok {
            self.in_flight.remove(item);
            self.start_jobs(cx);
            #[cfg(feature = "test-support")]
            self.release_held(cx);
        }
        cx.notify();
        ok
    }

    /// The held thumbnails into their caches together, once no job is left (`QaKnobs`).
    #[cfg(feature = "test-support")]
    fn release_held(&mut self, cx: &mut Context<Self>) {
        if !self.in_flight.is_empty() || self.held.is_empty() {
            return;
        }
        let mut held = std::mem::take(&mut self.held);
        held.sort_by(|a, b| (&a.0, a.3).cmp(&(&b.0, b.3)));
        for (item, img, key, full) in held {
            self.keep(&item, img, key, full);
        }
        cx.notify();
    }

    /// A loaded thumbnail into its cache; what it evicts leaves the atlas on the next frame.
    fn keep(&mut self, item: &Item, img: Arc<RenderImage>, key: u64, full: bool) {
        self.made.insert((item.clone(), full), key);
        if full {
            self.full_bytes += bytes(&img);
            let mut out = self.full.insert(item.clone(), img);
            self.full_bytes -= out.iter().map(|i| bytes(i)).sum::<usize>();
            // over budget: the oldest go too, never the one just loaded (it's the newest)
            while self.full_bytes > self.budget
                && self.full.len() > 1
                && let Some(old) = self.full.pop_oldest()
            {
                self.full_bytes -= bytes(&old);
                out.push(old);
            }
            self.evicted.extend(out);
        } else {
            self.evicted.extend(self.placeholders.insert(item.clone(), img));
        }
    }
}

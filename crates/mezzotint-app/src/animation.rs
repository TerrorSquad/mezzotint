//! Animated pictures (GIF, animated WebP, APNG) in the viewer, on our own frame loop (ADR 0020): `img()` would
//! animate a many-frame `RenderImage` by itself, but it times frames with the real clock and holds every frame. Here
//! a decoder thread composes frames one at a time (through `image`) into a small ring, each frame its own one-frame
//! `RenderImage`, and the viewer swaps them on the executor's timer.

use crate::preload::MAX_PIXELS;
use crate::thumbs::render_image;
use crate::viewer::fit_texture;
use crate::zoom::{Orient, oriented};
use gpui_kit::RenderImage;
use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageResult, Limits};
use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

pub const DEFAULT_DELAY: Duration = Duration::from_millis(100);
/// Shorter delays (GIF's 0 and 10 ms) play at `DEFAULT_DELAY`, as browsers do.
pub const MIN_DELAY: Duration = Duration::from_millis(20);
/// The most frames held at once, however small they are.
pub const MAX_RING: usize = 16;
/// The decoder thread's name: at most 15 bytes, as Linux keeps it (`/proc/<pid>/task/<tid>/comm`).
pub const THREAD: &str = "mezzotint-anim";
/// The most frames a file's headers may claim for the counter: a lying `acTL` shows no more.
const MAX_COUNT: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Gif,
    WebP,
    Apng,
}

/// Some when the bytes are an animation of more than one frame; a still or a one-frame GIF is None. Reads only the
/// file's block and chunk headers, never a pixel.
///
/// Also None when the animation's canvas is too big to play (see `playable`): that one is shown as a still.
#[must_use]
pub fn animated(bytes: &[u8]) -> Option<Format> {
    let (format, n) = frame_count(bytes)?;
    (n > 1 && canvas(bytes, format).is_some_and(playable)).then_some(format)
}

/// Whether a picture's first bytes (`OpenLibrary::picture_head`) say it animates, for a grid's ▶ badge: a GIF's
/// or APNG's frames counted in them, a WebP's animation flag, and a canvas that plays. A GIF whose first frame
/// outruns the head counts as a still.
// ponytail: the head only; read the whole GIF if big first frames hide badges people miss
#[must_use]
pub fn animated_head(head: &[u8]) -> bool {
    let Some((format, n)) = frame_count(head) else {
        return false;
    };
    let flagged =
        format == Format::WebP && head.get(12..16) == Some(b"VP8X") && head.get(20).is_some_and(|f| f & 0x02 != 0);
    (n > 1 || flagged) && canvas(head, format).is_some_and(playable)
}

/// The longest side of an animation's canvas that plays. Every frame the decoders hand back is a whole canvas, and
/// the WebP decoder takes no allocation limit, so a bigger one is refused here, before any decode.
pub const MAX_CANVAS_SIDE: u32 = 4096;

/// A canvas whose frame, ring and the still beside them fit a quarter of the viewer's budget: at least the two
/// frames of `ring_len`'s floor and the still.
fn playable((w, h): (u32, u32)) -> bool {
    w > 0 && h > 0 && w <= MAX_CANVAS_SIDE && h <= MAX_CANVAS_SIDE && u64::from(w) * u64::from(h) <= MAX_PIXELS / 12
}

/// The canvas the file's headers declare (a GIF's logical screen, an APNG's `IHDR`, a WebP's `VP8X`).
fn canvas(b: &[u8], format: Format) -> Option<(u32, u32)> {
    let le16 = |i: usize| b.get(i..i + 2).map(|s| u32::from(u16::from_le_bytes([s[0], s[1]])));
    let be32 = |i: usize| b.get(i..i + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]));
    let le24 = |i: usize| b.get(i..i + 3).map(|s| u32::from_le_bytes([s[0], s[1], s[2], 0]) + 1);
    match format {
        Format::Gif => Some((le16(6)?, le16(8)?)),
        // IHDR is the first chunk: length, name, then width and height
        Format::Apng => (b.get(12..16) == Some(b"IHDR")).then_some((be32(16)?, be32(20)?)),
        // the first chunk of an animated file is VP8X: flags and three reserved bytes, then width - 1, height - 1
        Format::WebP => (b.get(12..16) == Some(b"VP8X")).then_some((le24(24)?, le24(27)?)),
    }
}

/// The frame count the file's headers give, for the formats that animate.
fn frame_count(b: &[u8]) -> Option<(Format, usize)> {
    if b.starts_with(b"GIF8") {
        Some((Format::Gif, gif_frames(b)))
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some((Format::Apng, apng_frames(b)))
    } else if b.get(..4) == Some(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        Some((Format::WebP, webp_frames(b)))
    } else {
        None
    }
}

/// A GIF's image descriptors, counted by walking its blocks (a cut-off file counts what it has). None when a frame
/// reaches past the logical screen: the decoder would allocate it whole at its own size, outside the canvas cap,
/// so such a file is shown as a still.
fn gif_frames(b: &[u8]) -> usize {
    let le16 = |i: usize| b.get(i..i + 2).map(|s| u32::from(u16::from_le_bytes([s[0], s[1]])));
    let (Some(sw), Some(sh)) = (le16(6), le16(8)) else {
        return 0;
    };
    // a colour table's size from a packed field: 3 * 2^(n+1) bytes, when its flag is set
    let table = |flags: u8| if flags & 0x80 == 0 { 0 } else { 3 << ((flags & 7) + 1) };
    // data sub-blocks, each led by its length, up to the empty one
    let blocks = |mut i: usize| -> Option<usize> {
        loop {
            let len = usize::from(*b.get(i)?);
            i += 1 + len;
            if len == 0 {
                return Some(i);
            }
        }
    };
    let Some(&screen) = b.get(10) else { return 0 };
    let (mut i, mut n) = (13 + table(screen), 0);
    loop {
        let next = match b.get(i) {
            // an extension: its label, then its sub-blocks
            Some(0x21) => blocks(i + 2),
            // an image: its descriptor, a local colour table, the LZW code size, then the data
            Some(0x2C) => {
                let inside = matches!(
                    (le16(i + 1), le16(i + 3), le16(i + 5), le16(i + 7)),
                    (Some(left), Some(top), Some(wide), Some(high)) if left + wide <= sw && top + high <= sh
                );
                if !inside {
                    return 0;
                }
                n += 1;
                b.get(i + 9).and_then(|&flags| blocks(i + 10 + table(flags) + 1))
            }
            _ => None,
        };
        match next {
            Some(at) => i = at,
            None => return n,
        }
    }
}

/// An APNG's frame count, from its `acTL` chunk before the image data; a plain PNG has none.
fn apng_frames(b: &[u8]) -> usize {
    let u32_at = |i: usize| b.get(i..i + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]));
    let mut i = 8;
    while let (Some(len), Some(kind)) = (u32_at(i), b.get(i + 4..i + 8)) {
        match kind {
            b"acTL" => return u32_at(i + 8).map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX)),
            b"IDAT" => return 0,
            _ => {
                i = i
                    .saturating_add(12)
                    .saturating_add(usize::try_from(len).unwrap_or(usize::MAX));
            }
        }
    }
    0
}

/// An animated WebP's `ANMF` chunks; none unless its `VP8X` header says it animates.
fn webp_frames(b: &[u8]) -> usize {
    let (mut i, mut n, mut animates) = (12, 0, false);
    while let (Some(kind), Some(len)) = (b.get(i..i + 4), b.get(i + 4..i + 8)) {
        let len = usize::try_from(u32::from_le_bytes([len[0], len[1], len[2], len[3]])).unwrap_or(usize::MAX);
        match kind {
            b"VP8X" => animates = b.get(i + 8).is_some_and(|f| f & 0x02 != 0),
            b"ANMF" => n += 1,
            _ => {}
        }
        // chunks are padded to an even length
        i = i.saturating_add(8).saturating_add(len).saturating_add(len & 1);
    }
    if animates { n } else { 0 }
}

/// Frames held at once: a quarter of `MAX_PIXELS` less the still beside them, over one frame's pixels, clamped to
/// 2..=`MAX_RING`. So the frames and the picture's still together take a quarter of the viewer's decoded budget at
/// most (for a canvas that `playable` lets through), and the pictures around it still fit.
#[must_use]
pub fn ring_len(frame_pixels: u64) -> usize {
    let n = (MAX_PIXELS / 4 / frame_pixels.max(1)).saturating_sub(1);
    usize::try_from(n).unwrap_or(MAX_RING).clamp(2, MAX_RING)
}

/// How long a frame stays, with the browsers' floor.
#[must_use]
pub fn delay(d: image::Delay) -> Duration {
    let d = Duration::from(d);
    if d < MIN_DELAY { DEFAULT_DELAY } else { d }
}

/// One decoded frame: its number in the animation, its picture and how long it stays.
struct Shown {
    /// Which seek the thread was on when it made it: a frame from before the latest seek is dropped.
    epoch: usize,
    n: usize,
    /// The animation's frame count, once the thread has made a whole pass unbroken by a seek.
    count: Option<usize>,
    image: Arc<RenderImage>,
    delay: Duration,
}

/// One playing animation: a decoder thread (frames composed by `image`, fitted to `MAX_TEXTURE`) handing frames over
/// one at a time; behind the current frame the ring keeps about `ring_len / 2` frames, ahead the rest, and the thread
/// holds the next one ready. Dropping it ends the thread.
pub struct Frames {
    ring: VecDeque<Shown>,
    /// The frame shown, an index into `ring`.
    at: usize,
    ring_len: usize,
    frame_pixels: u64,
    total: usize,
    rx: Receiver<Shown>,
    /// Set when the thread should stop at its next frame (it also stops when a hand-over finds nobody there).
    stop: Arc<AtomicBool>,
    /// Where the one thread is told to seek to; the thread's own counterpart of `epoch`.
    seek: Arc<Seek>,
    /// The latest seek's number: frames the thread made before it are dropped.
    epoch: usize,
    /// A step back past the ring: the decoder is seeking and this frame is coming; the current one shows meanwhile.
    skip_to: Option<usize>,
    /// The animation can't play: the file won't give a frame, the canvas is too big, or the thread ended.
    failed: bool,
    /// Frames let go, for the viewer to drop from the atlas.
    gone: Vec<Arc<RenderImage>>,
}

impl Frames {
    /// Starts the decoder thread on `bytes`. Cheap: it reads the headers only, the thread does the decoding.
    #[must_use]
    pub fn start(bytes: Arc<[u8]>, format: Format, turn: Orient) -> Frames {
        Frames::start_fitted(bytes, format, turn, None)
    }

    /// A grid tile's animation: each frame shrunk to fit `side` and the ring held to `ring` frames, so a grid's
    /// playing tiles take a small, fixed budget.
    #[must_use]
    pub fn start_small(bytes: Arc<[u8]>, format: Format, side: u32, ring: usize) -> Frames {
        let mut frames = Frames::start_fitted(bytes, format, Orient::default(), Some(side));
        frames.ring_len = frames.ring_len.min(ring).max(2);
        let (w, h) = (frames.frame_pixels, u64::from(side) * u64::from(side));
        frames.frame_pixels = w.min(h);
        frames
    }

    fn start_fitted(bytes: Arc<[u8]>, format: Format, turn: Orient, fit: Option<u32>) -> Frames {
        // the declared total is the file's word; the frames are the canvas's size (`playable` keeps it under
        // `fit_texture`'s cap, so the frames are never shrunk). A canvas that doesn't play starts no thread at all.
        let total = frame_count(&bytes).map_or(0, |(_, n)| n.min(MAX_COUNT));
        let canvas = canvas(&bytes, format).filter(|&c| playable(c));
        let frame_pixels = canvas.map_or(0, |(w, h)| u64::from(w) * u64::from(h));
        let (rx, stop, seek) = if canvas.is_some() {
            spawn(bytes, format, turn, fit)
        } else {
            // a sender that is already gone: the first poll finds nothing and the animation has failed
            (sync_channel(0).1, Arc::default(), Arc::default())
        };
        Frames {
            ring: VecDeque::new(),
            at: 0,
            ring_len: ring_len(frame_pixels),
            frame_pixels,
            total,
            rx,
            stop,
            seek,
            epoch: 0,
            skip_to: None,
            failed: false,
            gone: Vec::new(),
        }
    }

    /// The frame on screen and how long it stays.
    #[must_use]
    pub fn shown(&self) -> Option<(Arc<RenderImage>, Duration)> {
        self.ring.get(self.at).map(|s| (s.image.clone(), s.delay))
    }

    /// The number of the frame on screen, from 0.
    #[must_use]
    pub fn index(&self) -> Option<usize> {
        self.ring.get(self.at).map(|s| s.n)
    }

    /// The animation's frame count: the file's word for it, until a full pass shows the real one.
    #[must_use]
    pub fn total(&self) -> usize {
        self.total
    }

    /// No frame to show yet, or a step back is waiting for its frame.
    #[must_use]
    pub fn waiting(&self) -> bool {
        !self.failed && (self.ring.is_empty() || self.skip_to.is_some())
    }

    /// Nothing in the file decoded: the viewer shows the still instead.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Frames decoded ahead of the one shown.
    #[must_use]
    pub fn ahead(&self) -> usize {
        self.ring.len().saturating_sub(self.at + 1)
    }

    /// Frames held: the ring and the one the thread holds ready.
    #[must_use]
    pub fn held(&self) -> usize {
        self.ring.len() + 1
    }

    #[must_use]
    pub fn held_pixels(&self) -> u64 {
        self.held() as u64 * self.frame_pixels
    }

    /// The ring's frames, a test hook.
    #[must_use]
    pub fn images(&self) -> Vec<Arc<RenderImage>> {
        self.ring.iter().map(|s| s.image.clone()).collect()
    }

    /// The decoder thread, alive while this upgrades: a test hook for "dropping it ends the thread".
    #[must_use]
    pub fn thread(&self) -> Weak<AtomicBool> {
        Arc::downgrade(&self.stop)
    }

    /// The most kept behind the frame shown, and ahead of it (the thread's frame in hand makes up `ring_len`).
    fn behind_max(&self) -> usize {
        (self.ring_len - 1) / 2
    }

    fn ahead_max(&self) -> usize {
        self.ring_len - 2 - self.behind_max()
    }

    /// Takes the frames the thread has ready, up to the ring's room ahead.
    pub fn poll(&mut self) {
        if self.skip_to.is_some() {
            match self.rx.try_recv() {
                // from before the seek: a frame the thread had in hand; the seek's own comes on a later poll
                Ok(f) if f.epoch != self.epoch => {
                    self.gone.push(f.image);
                    return;
                }
                Ok(f) => {
                    // the step back's frame: the ring starts again from it
                    self.skip_to = None;
                    self.gone.extend(self.ring.drain(..).map(|s| s.image));
                    self.at = 0;
                    self.take(f);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.skip_to = None;
                    self.failed = true;
                    return;
                }
            }
        }
        while self.ahead() < self.ahead_max() || self.ring.is_empty() {
            match self.rx.try_recv() {
                Ok(f) if f.epoch != self.epoch => self.gone.push(f.image),
                Ok(f) => self.take(f),
                Err(TryRecvError::Empty) => break,
                // the thread only ends when the file won't decode (or it couldn't start): the viewer shows the still
                Err(TryRecvError::Disconnected) => {
                    self.failed = true;
                    break;
                }
            }
        }
    }

    fn take(&mut self, f: Shown) {
        // the thread's count once it has made a whole pass; till then the file's word, or more if frames say so
        self.total = f.count.unwrap_or(self.total.max(f.n + 1));
        self.ring.push_back(f);
    }

    /// Frames moved past beyond what the ring keeps behind go.
    fn trim(&mut self) {
        while self.at > self.behind_max() {
            if let Some(s) = self.ring.pop_front() {
                self.gone.push(s.image);
            }
            self.at -= 1;
        }
    }

    /// The next frame (after the last, the first again); false while it isn't decoded yet (the timer waits for it).
    // a step that may not move, not an iterator
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> bool {
        self.poll();
        if let Some(t) = self.skip_to {
            self.restart((t + 1) % self.total.max(1));
            return false;
        }
        if self.ring.is_empty() {
            return false;
        }
        if self.ahead() == 0 {
            // the ring had no room ahead: the thread's frame in hand comes in now
            match self.rx.try_recv() {
                Ok(f) if f.epoch == self.epoch => self.take(f),
                Ok(f) => {
                    self.gone.push(f.image);
                    return false;
                }
                Err(_) => return false,
            }
        }
        self.at += 1;
        self.trim();
        self.poll();
        true
    }

    /// The previous frame (before the first, the last); false when it must be decoded again first. Past the ring's
    /// back end the decoder restarts from frame 0 and skips ahead to it.
    // ponytail: a step back past the ring decodes from the start again; keyframe seeking if long animations are common
    pub fn prev(&mut self) -> bool {
        self.poll();
        let target = |n: usize, total: usize| (n + total.max(1) - 1) % total.max(1);
        if let Some(t) = self.skip_to {
            self.restart(target(t, self.total));
            return false;
        }
        let Some(n) = self.index() else { return false };
        if self.at > 0 {
            self.at -= 1;
            return true;
        }
        self.restart(target(n, self.total));
        false
    }

    /// Tells the one decoder thread to seek: it starts again from frame 0 and hands over from `from` on; the frame
    /// shown stays until then. A thread that has ended (it never did give a frame) is not started again.
    fn restart(&mut self, from: usize) {
        self.epoch += 1;
        self.seek.to(from, self.epoch);
        self.skip_to = Some(from);
        // only the frame shown stays
        if let Some(shown) = self.ring.remove(self.at) {
            self.gone.extend(self.ring.drain(..).map(|s| s.image));
            self.ring.push_back(shown);
        }
        self.at = 0;
    }

    /// Frames let go since the last call, for the atlas.
    pub fn take_gone(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.gone)
    }

    /// Every frame held, let go (the thread stops when this is dropped).
    pub fn take_all(&mut self) -> Vec<Arc<RenderImage>> {
        let mut all = self.take_gone();
        all.extend(self.ring.drain(..).map(|s| s.image));
        all
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// A seek for the decoder thread: the frame to hand over from and the seek's number, or none. One lock, so the
/// thread never reads one seek's target with another's number.
#[derive(Default)]
struct Seek(Mutex<Option<(usize, usize)>>);

impl Seek {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(usize, usize)>> {
        // a panic while holding it can only leave a whole value
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn to(&self, from: usize, epoch: usize) {
        *self.lock() = Some((from, epoch));
    }

    /// The pending seek, taken: where to, and its number.
    fn take(&self) -> Option<(usize, usize)> {
        self.lock().take()
    }

    fn pending(&self) -> bool {
        self.lock().is_some()
    }
}

/// The decoder thread: frames in play order from frame 0, round and round, each handed over when the ring takes it
/// (a channel with no room of its own, so the thread holds one frame at most and never sleeps: it waits on the
/// hand-over). It is the animation's only thread: a seek (a step back past the ring) is told to it, never answered
/// with another thread. It ends when stopped, when nobody takes its frames, or when no frame decodes.
fn spawn(
    bytes: Arc<[u8]>,
    format: Format,
    turn: Orient,
    fit: Option<u32>,
) -> (Receiver<Shown>, Arc<AtomicBool>, Arc<Seek>) {
    let (tx, rx) = sync_channel(0);
    let stop = Arc::new(AtomicBool::new(false));
    let seek = Arc::new(Seek::default());
    let (flag, told) = (stop.clone(), seek.clone());
    let run = move || decode_loop(&bytes, format, turn, fit, &tx, &flag, &told);
    // a thread that won't start leaves the animation failed (its sender is dropped), showing the still
    let _ = std::thread::Builder::new().name(THREAD.into()).spawn(run);
    (rx, stop, seek)
}

fn decode_loop(
    bytes: &[u8],
    format: Format,
    turn: Orient,
    fit: Option<u32>,
    tx: &SyncSender<Shown>,
    stop: &AtomicBool,
    seek: &Seek,
) {
    let (mut skip, mut epoch) = (0, 0);
    // the frame count, once a whole pass has run without a seek breaking it
    let mut count = None;
    loop {
        let Ok(frames) = frames_of(bytes, format) else { return };
        let mut n = 0;
        for frame in frames {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            // told to seek: the pass starts again, from the frame asked for
            if seek.pending() {
                break;
            }
            // a frame that won't decode ends the pass: the animation is the frames before it
            let Ok(frame) = frame else { break };
            if n >= skip {
                let delay = delay(frame.delay());
                let mut fitted = fit_texture(DynamicImage::ImageRgba8(frame.into_buffer()));
                // a grid tile's frames: no bigger than the tile's thumbnail
                if let Some(side) = fit.filter(|&s| fitted.width().max(fitted.height()) > s) {
                    fitted = fitted.thumbnail(side, side);
                }
                let fitted = fitted.into_rgba8();
                let image = render_image(oriented(fitted, turn));
                if tx
                    .send(Shown {
                        epoch,
                        n,
                        count,
                        image,
                        delay,
                    })
                    .is_err()
                {
                    return;
                }
            }
            n += 1;
        }
        if let Some((to, number)) = seek.take() {
            (skip, epoch) = (to, number);
            continue;
        }
        if n == 0 {
            return;
        }
        // a whole pass: n is the real count
        count = Some(n);
        // round again from the first frame
        skip = 0;
    }
}

/// The format's decoder, held to `image`'s default allocation limit where it takes one (GIF and APNG: the WebP
/// decoder ignores it, which is why `animated` refuses a big canvas up front).
fn frames_of(bytes: &[u8], format: Format) -> ImageResult<image::Frames<'_>> {
    let r = Cursor::new(bytes);
    Ok(match format {
        Format::Gif => {
            let mut d = GifDecoder::new(r)?;
            d.set_limits(Limits::default())?;
            d.into_frames()
        }
        Format::WebP => {
            let mut d = WebPDecoder::new(r)?;
            d.set_limits(Limits::default())?;
            d.into_frames()
        }
        Format::Apng => PngDecoder::with_limits(r, Limits::default())?.apng()?.into_frames(),
    })
}

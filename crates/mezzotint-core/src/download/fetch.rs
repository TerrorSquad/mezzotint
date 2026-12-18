//! One picture: fetched at full size (resumed from a kept piece with Range / If-Range), held to the size limits,
//! measured, filtered, checked against near-copies and stored; retried on network and server errors, and its gallery
//! page read again once when its address goes stale.
//!
//! A thumbnail is never asked for and never saved: a picture that has only one, or whose full-size address leads to
//! one, waits (`ONLY_THUMB`) for a later try.

use super::archive::{ARCHIVED, Archive, archive_ids};
use super::job::{ATTEMPTS, FailReason, ItemStatus, Job, JobItem, ONLY_THUMB, Similar, TOO_SMALL, is_video_type};
use super::log::{self as steps, Step};
use super::meta::{MetaUpdate, update_meta};
use super::net::HeaderMap;
use super::net::{MAX_PAGE_BYTES, Net, NetError, Refusal, captcha_sign};
use super::own_prefs::Smallest;
use super::pace::{LIMITS, Pace, ease_pace, raise_gap, save_own_pace};
use super::prepare::{DECODABLE, decodes, prepare_for_disk};
use super::settings::{AutoPace, DownloadSettings};
use super::similar::{NearIndex, NearPicture, nearest, pixels};
use super::sites::def::SiteDef;
use super::sites::walk::{GUESTS, full_from_post};
use super::store::{
    EXT, StoreError, Stored, StoredPicture, extension, free_bytes, set_aside, store_picture, store_video,
};
use super::walk::{GalleryOptions, WalkError, gallery_items, pictures_on_page};
use super::{Kind, Stop, StopWhy};
use crate::gallery::{dims_of, is_video, read_exact_at};
use crate::key::hex;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::http::{is_challenge, is_thumbnail_address};
use crate::ports::port_util::{site_of, small_address};
use crate::ports::scraper::{big_address, full_size_guesses, is_placeholder, stem};
use crate::sealed::{CHUNK, Sealer, is_sealed, open_range};
use crate::stored::{StoredError, read_stored, read_stored_json, stored_size, write_stored};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

const MB: u64 = 1 << 20;
/// Pictures; videos have a setting of their own (`maxVideoMB`).
const MAX_DOWNLOAD_BYTES: u64 = 100 * MB;
/// `probe` stops reading a header after this much.
const PROBE_LIMIT: usize = 4 << 20;
/// The last saved files a job shows.
const RECENT: usize = 12;

/// The pause before a picture's next try is this × its tries so far (`jobLimits.retryDelayMs`); tests shorten it.
#[doc(hidden)]
pub static RETRY_DELAY_MS: AtomicU64 = AtomicU64::new(2000);

/// What a picture is, measured (`kind`: the MIME subtype, or a video's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageInfo {
    pub src: String,
    pub kind: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bytes: Option<u64>,
}

/// A downloaded picture. A video stays on disk (`piece`, sealed with a key) and `bytes` is empty.
#[derive(Debug)]
pub struct FetchedImage {
    pub info: ImageInfo,
    pub bytes: Vec<u8>,
    pub mime: String,
    pub piece: Option<PathBuf>,
}

/// What an address gave: a picture, or why not (no point asking again).
#[derive(Debug)]
pub enum Got {
    Image(FetchedImage),
    Missing,
    NotImage,
    /// It is, or leads to, a thumbnail address: never asked for.
    Thumbnail,
    /// Smaller than `downloads.smallest`, told by its first bytes: the rest was never read, nothing was written.
    TooSmall {
        width: u32,
        height: u32,
    },
}

/// How much of a picture's start is read for its size before the smallest picture is let be and it downloads as
/// usual (a JPEG's size can come after a big EXIF block).
pub const SIZE_PREFIX: usize = 256 << 10;

/// A picture's width and height from its first bytes, once they tell (`None` while they don't).
#[must_use]
pub fn size_from_prefix(prefix: &[u8]) -> Option<(u32, u32)> {
    dims_of(prefix).filter(|(w, h)| *w > 0 && *h > 0)
}

/// What `write_piece` does with a body's start: written first when the size check let it through.
type Head = Vec<u8>;

/// A picture's first bytes, read until they tell its size (at most `SIZE_PREFIX`, or the whole body when shorter):
/// its size when they told it, and the bytes read, to be written ahead of the rest.
async fn read_head(res: &mut super::net::Response, stop: &Stop) -> Result<(Option<(u32, u32)>, Head), FetchError> {
    let mut head = Vec::new();
    while head.len() < SIZE_PREFIX {
        match res.chunk(stop).await {
            Ok(Some(c)) => {
                head.extend_from_slice(&c);
                if let Some(d) = size_from_prefix(&head) {
                    return Ok((Some(d), head));
                }
            }
            Ok(None) => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok((None, head))
}

/// A failure worth another try, or (`disk-full`, `folder`) one that stops the job.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct FetchError {
    pub message: String,
    pub reason: FailReason,
}

fn fail(message: impl Into<String>, reason: FailReason) -> FetchError {
    FetchError {
        message: message.into(),
        reason,
    }
}

impl From<NetError> for FetchError {
    fn from(e: NetError) -> FetchError {
        let reason = match &e {
            NetError::Blocked(_, Refusal::RateLimit) => FailReason::SlowDown,
            NetError::Blocked(..) | NetError::BotCheck { .. } | NetError::Thumbnail(_) | NetError::NotGranted(_) => {
                FailReason::Blocked
            }
            NetError::Timeout { .. } => FailReason::Timeout,
            NetError::TooManyRedirects
            | NetError::Network(_)
            | NetError::Status(_)
            | NetError::Stopped
            | NetError::OffSite(_) => FailReason::Network,
        };
        fail(e.to_string(), reason)
    }
}

fn io_fail(e: &std::io::Error) -> FetchError {
    if rustix::io::Errno::from_io_error(e) == Some(rustix::io::Errno::NOSPC) {
        fail("The disk is full", FailReason::DiskFull)
    } else {
        fail(e.to_string(), FailReason::Network)
    }
}

fn stored_fail(e: StoredError) -> FetchError {
    match e {
        StoredError::Io(io) => io_fail(&io),
        e => fail(e.to_string(), FailReason::Corrupt),
    }
}

fn store_fail(e: StoreError) -> FetchError {
    match e {
        StoreError::DiskFull => fail("The disk is full", FailReason::DiskFull),
        StoreError::Library(e @ LibraryError::Unplugged(_)) => fail(e.to_string(), FailReason::Folder),
        StoreError::Library(LibraryError::Stored(e)) => stored_fail(e),
        StoreError::Library(e) => fail(e.to_string(), FailReason::Network),
    }
}

/// CPU or disk work on tokio's blocking pool.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, FetchError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| fail(e.to_string(), FailReason::Corrupt))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The engine's shared parts.
pub struct Ctx {
    pub lib: Arc<OpenLibrary>,
    pub net: Net,
    pub settings: Arc<RwLock<DownloadSettings>>,
    /// Mezzotint's own slow-downs (`prefs.json`), shared with `net`.
    pub own_pace: Arc<Mutex<BTreeMap<String, AutoPace>>>,
    /// Pictures in a row each slowed-down site gave without a refusal (`streaks`).
    pub streaks: Mutex<HashMap<String, u32>>,
    /// `prefs.json` `downloads.smallest`: pictures under it aren't downloaded (`Downloads::apply_prefs`).
    pub smallest: Mutex<Smallest>,
}

impl Ctx {
    fn settings(&self) -> DownloadSettings {
        self.settings.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    #[must_use]
    pub fn smallest(&self) -> Smallest {
        *lock(&self.smallest)
    }
}

// --- pieces kept between tries ---------------------------------------------------------------------

fn without_hash(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

fn suffixed(p: &Path, ext: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(".");
    s.push(ext);
    PathBuf::from(s)
}

/// `partOf`: `<own>/partial/<name>`, named by a keyed hash with a key so the names don't say what was downloaded,
/// else by 16 hex of sha1.
fn piece_of(lib: &OpenLibrary, url: &str) -> PathBuf {
    let name = match lib.key() {
        Some(k) => k.name_hmac(url.as_bytes()),
        None => hex(&Sha1::digest(url.as_bytes()))[..16].to_string(),
    };
    lib.paths().own_dir.join("partial").join(name)
}

/// `dropPart`: the piece and its validator.
fn drop_piece(part: &Path) {
    let _ = std::fs::remove_file(part);
    let _ = std::fs::remove_file(suffixed(part, "json"));
}

/// How long a piece is kept for a picture that never came back (`purgePartials`' week).
const PIECE_MAX_AGE: Duration = Duration::from_hours(7 * 24);

/// `purgePartials`: pieces (and their validators) not touched for a week are removed, as the engine starts. Anything
/// unreadable is left alone.
pub fn purge_partials(lib: &OpenLibrary) {
    let Ok(dir) = std::fs::read_dir(lib.paths().own_dir.join("partial")) else {
        return;
    };
    for entry in dir.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > PIECE_MAX_AGE);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Whether the piece is sealed; `None` when it can't be read (no piece).
fn piece_sealed(part: &Path) -> Option<bool> {
    let mut head = Vec::new();
    std::fs::File::open(part).ok()?.take(8).read_to_end(&mut head).ok()?;
    Some(is_sealed(&head))
}

/// The folder for pieces, made inside Mezzotint's own folder (never a data folder that went away).
fn pieces_dir(lib: &OpenLibrary) -> Result<(), FetchError> {
    for dir in [lib.paths().own_dir.clone(), lib.paths().own_dir.join("partial")] {
        match crate::fsio::create_dir(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(io_fail(&e)),
            _ => {}
        }
    }
    Ok(())
}

// --- answers ---------------------------------------------------------------------------------------

fn header<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

/// The MIME type without parameters, lower case.
fn mime_of(h: &HeaderMap) -> String {
    header(h, "content-type")
        .and_then(|t| t.split(';').next())
        .map_or_else(String::new, |t| t.trim().to_ascii_lowercase())
}

/// Plain bytes from a `.jxl` address are taken as JPEG XL (servers that don't know the type send them so); the
/// decode check (`prepare::decodes`) then holds them to it.
fn jxl_by_name(mime: String, url: &str) -> String {
    let path = url::Url::parse(url).map_or_default(|u| u.path().to_owned());
    let jxl = std::path::Path::new(&path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jxl"));
    if mime == "application/octet-stream" && jxl {
        "image/jxl".to_owned()
    } else {
        mime
    }
}

/// JS's `Number(content-length)`: a missing header is 0, a bad one NaN (never more than the limit).
fn content_length(h: &HeaderMap) -> Option<u64> {
    match header(h, "content-length") {
        None => Some(0),
        Some(v) => v.trim().parse().ok(),
    }
}

/// The start of a 206's `Content-Range` (`/^bytes (\d+)-/`).
fn range_start(h: &HeaderMap) -> Option<u64> {
    let rest = header(h, "content-range")?.strip_prefix("bytes ")?;
    let digits = rest.split('-').next()?;
    (rest.len() > digits.len() && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Media {
    Image,
    Video,
}

/// `mediaKind`: a picture, a video, or neither. Some servers send videos as plain bytes: the address's extension
/// says.
fn media_kind(mime: &str, url: &str) -> Option<Media> {
    if mime.starts_with("image/") {
        return Some(Media::Image);
    }
    if mime.starts_with("video/") {
        return Some(Media::Video);
    }
    let path = url::Url::parse(url).map_or_default(|u| u.path().to_string());
    (mime == "application/octet-stream" && is_video(&path)).then_some(Media::Video)
}

/// `videoType`: the MIME subtype, else the address's extension.
fn video_type(mime: &str, url: &str) -> String {
    mime.strip_prefix("video/").map_or_else(
        || extension(mime, url).trim_start_matches('.').to_string(),
        String::from,
    )
}

/// A picture's `type`: `type.slice(6).replace('+xml', '')`.
fn subtype(mime: &str) -> String {
    mime.get(6..).unwrap_or("").replacen("+xml", "", 1)
}

// --- fetchImage ------------------------------------------------------------------------------------

/// The body into the piece: appended to a plain one; a sealed one is sealed again, the kept part plus the rest, into
/// `<piece>.tmp`, then put in place (`writeSealedPiece`). A body cut off mid-way still leaves a whole piece the next
/// try resumes from, then its error is passed on. A kept piece that won't open is dropped, as corrupt.
///
/// The disk side runs on the blocking pool, fed chunk by chunk: a slow disk or a long re-seal never holds up the
/// engine's two workers, so other jobs keep their progress and Stop.
async fn write_piece(
    lib: &Arc<OpenLibrary>,
    part: &Path,
    resumed: bool,
    res: &mut super::net::Response,
    stop: &Stop,
    head: Head,
    (n, max): (&mut u64, u64),
) -> Result<(), FetchError> {
    let (tx, rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(8);
    let disk = blocking({
        let (lib, part) = (lib.clone(), part.to_path_buf());
        move || piece_to_disk(&lib, &part, resumed, rx)
    });
    // `tx` goes with the feed: when the body ends (or fails) the disk side sees the end and finishes the piece
    let feed = async move {
        if !head.is_empty() {
            *n += head.len() as u64;
            if *n > max {
                return Some(fail(format!("larger than {} MB", max / MB), FailReason::TooBig));
            }
            if tx.send(head.into()).await.is_err() {
                return None;
            }
        }
        loop {
            match res.chunk(stop).await {
                Ok(Some(c)) => {
                    *n += c.len() as u64;
                    if *n > max {
                        return Some(fail(format!("larger than {} MB", max / MB), FailReason::TooBig));
                    }
                    if tx.send(c).await.is_err() {
                        return None; // the disk side gave up: its error is the one told
                    }
                }
                Ok(None) => return None,
                Err(e) => return Some(FetchError::from(e)),
            }
        }
    };
    let (failed, written) = tokio::join!(feed, disk);
    written??;
    failed.map_or(Ok(()), Err)
}

/// `write_piece`'s disk side: the chunks `rx` brings, until it closes.
fn piece_to_disk(
    lib: &OpenLibrary,
    part: &Path,
    resumed: bool,
    mut rx: tokio::sync::mpsc::Receiver<bytes::Bytes>,
) -> Result<(), FetchError> {
    let Some(key) = lib.key() else {
        let mut f = if resumed {
            crate::fsio::open(part, std::fs::OpenOptions::new().append(true))
        } else {
            crate::fsio::create(part)
        }
        .map_err(|e| io_fail(&e))?;
        while let Some(c) = rx.blocking_recv() {
            f.write_all(&c).map_err(|e| io_fail(&e))?;
        }
        return Ok(());
    };
    let tmp = suffixed(part, "tmp");
    let written = (|| -> Result<(), Result<FetchError, ()>> {
        let file = crate::fsio::create(&tmp).map_err(|e| Ok(io_fail(&e)))?;
        let mut sealer = Sealer::new(std::io::BufWriter::new(file), key.content()).map_err(|e| Ok(io_fail(&e)))?;
        if resumed {
            // the kept part, a chunk at a time; one that won't open is `Err(())`
            let f = std::fs::File::open(part).map_err(|_| Err(()))?;
            let total = f.metadata().map_err(|_| Err(()))?.len();
            let have = crate::sealed::plain_size(total).map_err(|_| Err(()))?;
            for start in (0..have).step_by(CHUNK) {
                let plain = open_range(
                    |o, b| read_exact_at(&f, o, b),
                    total,
                    key.content(),
                    start,
                    start + CHUNK as u64 - 1,
                )
                .map_err(|_| Err(()))?;
                sealer.write(&plain).map_err(|e| Ok(io_fail(&e)))?;
            }
        }
        while let Some(c) = rx.blocking_recv() {
            sealer.write(&c).map_err(|e| Ok(io_fail(&e)))?;
        }
        let mut out = sealer.finish().map_err(|e| Ok(io_fail(&e)))?;
        out.flush().map_err(|e| Ok(io_fail(&e)))?;
        drop(out);
        crate::fsio::rename(&tmp, part).map_err(|e| Ok(io_fail(&e)))
    })();
    match written {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            if let Ok(e) = e {
                return Err(e);
            }
            drop_piece(part);
            Err(fail("The piece kept was damaged", FailReason::Corrupt))
        }
    }
}

/// `fetchImage`: one address downloaded and measured. `from` is the page it was found on, sent as the Referer (many
/// picture servers refuse requests without one). A picture cut off mid-way keeps its bytes in a piece, by address,
/// with the strong `ETag` or `Last-Modified` they came with, and the next try asks only for the rest (`If-Range`: the
/// whole new file if it changed).
///
/// A captcha instead of the picture stops the run (`stop` gets `StopWhy::BotCheck`) and comes back as a refusal; a
/// stop comes back as an error too: callers look at `stop` first.
pub async fn fetch_image(ctx: &Ctx, url: &str, from: Option<&str>, stop: &Stop) -> Result<Got, FetchError> {
    fetch_sized(ctx, url, from, stop, Smallest::default()).await
}

/// `fetch_image`, a picture under `smallest` stopped as soon as its first bytes tell its size (`Got::TooSmall`): the
/// connection dropped, nothing written. A resumed piece, a video or a size its first `SIZE_PREFIX` bytes don't tell
/// downloads as usual; the check after the decode still holds it.
#[allow(clippy::too_many_lines)] // one fetch, its steps in order
pub async fn fetch_sized(
    ctx: &Ctx,
    url: &str,
    from: Option<&str>,
    stop: &Stop,
    smallest: Smallest,
) -> Result<Got, FetchError> {
    let part = piece_of(&ctx.lib, url);
    let json = suffixed(&part, "json");
    let (kept, have) = blocking({
        let (lib, part, json) = (ctx.lib.clone(), part.clone(), json.clone());
        move || {
            let key = lib.key();
            let kept: Option<String> = read_stored_json(&json, key, Value::Null)
                .ok()
                .and_then(|v| v.get("validator").and_then(Value::as_str).map(String::from));
            // the plain length kept; only a piece sealed the way this write will be is resumed
            let have = match &kept {
                Some(_) if piece_sealed(&part) == Some(key.is_some()) => stored_size(&part).unwrap_or(0),
                _ => 0,
            };
            (kept, have)
        }
    })
    .await?;
    let mut headers = Vec::new();
    if let Some(f) = from {
        headers.push(("referer", without_hash(f).to_string()));
    }
    if let (true, Some(v)) = (have > 0, &kept) {
        headers.push(("range", format!("bytes={have}-")));
        headers.push(("if-range", v.clone()));
    }
    let res = match ctx.net.polite_get(url, Kind::Image, stop, &headers, true).await {
        Err(NetError::Thumbnail(_)) => return Ok(Got::Thumbnail),
        Err(e) => return Err(e.into()),
        Ok(r) => r,
    };
    let (status, ok) = (res.status, (200..300).contains(&res.status));
    let mime = jxl_by_name(mime_of(&res.headers), url);
    // a captcha or bot check instead of the picture; an error page is taken by its status unless it is a known
    // challenge page
    let res = if mime == "text/html" {
        let html = res.text_capped(stop, MAX_PAGE_BYTES).await.unwrap_or_default();
        let sign = if ok {
            captcha_sign(&html)
        } else {
            is_challenge(&html).then(|| "a bot check page".to_string())
        };
        if let Some(sign) = sign {
            stop.log(|| Step::Check {
                url: steps::kept(url),
                words: format!("found {sign} instead of the picture"),
            });
            stop.stop(StopWhy::BotCheck {
                url: url.to_string(),
                kind: Kind::Image,
                sign_in: false,
            });
            return Err(fail(
                format!("The site showed a captcha instead of the picture (found {sign})"),
                FailReason::Blocked,
            ));
        }
        None
    } else {
        Some(res)
    };
    if !ok {
        drop(res);
        return match status {
            404 => Ok(Got::Missing),
            // on sites with signed addresses the address expired, not the picture: read its page again
            410 => Err(fail("The address has expired (HTTP 410)", FailReason::Blocked)),
            s => {
                if s == 416 {
                    drop_piece(&part); // the piece kept doesn't fit any more: start over
                }
                let reason = match s {
                    401 | 403 => FailReason::Blocked,
                    429 => FailReason::SlowDown,
                    _ => FailReason::Server,
                };
                Err(fail(format!("HTTP {s}"), reason))
            }
        };
    }
    let Some(mut res) = res else {
        return Ok(Got::NotImage); // a page, not a picture
    };
    let Some(media) = media_kind(&mime, url) else {
        return Ok(Got::NotImage);
    };
    let max = match media {
        Media::Video => ctx.settings().max_video_mb.saturating_mul(MB),
        Media::Image => MAX_DOWNLOAD_BYTES,
    };
    // only an answer to the Range asked for continues the piece: a 206 nobody asked for is never spliced onto a stale
    // one
    let resumed = status == 206 && have > 0;
    if resumed && range_start(&res.headers) != Some(have) {
        drop(res);
        drop_piece(&part);
        return Err(fail("The server sent the wrong part of the file", FailReason::Server));
    }
    if content_length(&res.headers).is_some_and(|len| (if resumed { have } else { 0 }).saturating_add(len) > max) {
        return Err(fail(format!("larger than {} MB", max / MB), FailReason::TooBig));
    }
    // its size from its first bytes, before anything is written: too small, and the rest is never read
    let head = if media == Media::Image && !resumed && !smallest.is_off() {
        let (size, head) = read_head(&mut res, stop).await?;
        if let Some((width, height)) = size.filter(|(w, h)| !smallest.holds(*w, *h)) {
            drop(res);
            return Ok(Got::TooSmall { width, height });
        }
        head
    } else {
        Head::new()
    };
    // weak ETags can't vouch for byte ranges; without a validator a piece isn't resumed
    let validator = if resumed {
        kept
    } else {
        header(&res.headers, "etag")
            .filter(|e| !e.starts_with("W/"))
            .or_else(|| header(&res.headers, "last-modified"))
            .map(String::from)
    };
    blocking({
        let (lib, part, validator) = (ctx.lib.clone(), part.clone(), validator.clone());
        move || {
            pieces_dir(&lib)?;
            if !resumed {
                drop_piece(&part);
                if let Some(v) = &validator {
                    let text = serde_json::json!({ "validator": v }).to_string();
                    write_stored(&json, text.as_bytes(), lib.key()).map_err(stored_fail)?;
                }
            }
            Ok::<(), FetchError>(())
        }
    })
    .await??;
    let src = res.url.clone();
    let mut n = if resumed { have } else { 0 };
    write_piece(&ctx.lib, &part, resumed, &mut res, stop, head, (&mut n, max)).await?;
    let limited_ms = u64::try_from(res.limited.as_millis()).unwrap_or(u64::MAX);
    drop(res);
    stop.log(|| Step::Received {
        url: steps::kept(url),
        bytes: n,
        limited_ms,
    });
    if media == Media::Video {
        // kept on disk, never read into memory, not decoded
        let path = suffixed(&part, "video");
        blocking({
            let (part, path) = (part.clone(), path.clone());
            move || {
                crate::fsio::rename(&part, &path).map_err(|e| io_fail(&e))?;
                drop_piece(&part);
                Ok::<(), FetchError>(())
            }
        })
        .await??;
        let kind = video_type(&mime, url);
        return Ok(Got::Image(FetchedImage {
            mime: if mime.starts_with("video/") {
                mime
            } else {
                format!("video/{kind}")
            },
            info: ImageInfo {
                src,
                kind,
                width: None,
                height: None,
                bytes: Some(n),
            },
            bytes: Vec::new(),
            piece: Some(path),
        }));
    }
    let check = mime.clone();
    let lib = ctx.lib.clone();
    let (whole, dims, buf) = blocking(move || {
        let buf = read_stored(&part, lib.key()).map_err(stored_fail)?;
        drop_piece(&part);
        let whole = !DECODABLE.contains(&check.as_str()) || decodes(&buf, &check);
        Ok::<_, FetchError>((whole, dims_of(&buf), buf))
    })
    .await??;
    if !whole {
        return Err(fail("The picture arrived damaged or cut off", FailReason::Corrupt));
    }
    Ok(Got::Image(FetchedImage {
        info: ImageInfo {
            src,
            kind: subtype(&mime),
            width: dims.map(|d| d.0),
            height: dims.map(|d| d.1),
            bytes: Some(buf.len() as u64),
        },
        bytes: buf,
        mime,
        piece: None,
    }))
}

/// `probe`: just enough of a picture for its size (until its header tells, or 4 MB), then it hangs up. A video's size
/// isn't in its first bytes: only its length. `None` for anything that isn't a picture or video, or fails.
pub async fn probe(ctx: &Ctx, src: &str, from: Option<&str>, stop: &Stop) -> Option<ImageInfo> {
    let headers: Vec<(&str, String)> = from.map_or_default(|f| vec![("referer", without_hash(f).to_string())]);
    let mut res = ctx.net.polite_get(src, Kind::Image, stop, &headers, true).await.ok()?;
    let mime = jxl_by_name(mime_of(&res.headers), src);
    if !(200..300).contains(&res.status) || is_thumbnail_address(&res.url).unwrap_or(true) {
        return None;
    }
    let media = media_kind(&mime, src)?;
    let mut bytes = content_length(&res.headers).filter(|&n| n > 0);
    if media == Media::Video {
        return Some(ImageInfo {
            src: src.to_string(),
            kind: video_type(&mime, src),
            width: None,
            height: None,
            bytes,
        });
    }
    let mut buf = Vec::new();
    let mut dims = None;
    let mut complete = true;
    while let Some(c) = res.chunk(stop).await.ok()? {
        buf.extend_from_slice(&c);
        if let Some(d) = dims_of(&buf) {
            dims = Some(d);
        }
        if dims.is_some_and(|d| d.0 > 0) || buf.len() > PROBE_LIMIT {
            complete = false;
            break;
        }
    }
    if complete {
        bytes = bytes.or(Some(buf.len() as u64));
        dims = dims.or_else(|| dims_of(&buf));
    }
    Some(ImageInfo {
        src: src.to_string(),
        kind: subtype(&mime),
        width: dims.map(|d| d.0),
        height: dims.map(|d| d.1),
        bytes,
    })
}

// --- a run's shared state --------------------------------------------------------------------------

/// A picture's fresh addresses from its gallery page, and the picture page that lists it.
type Fresh = (Vec<String>, Option<String>);

/// A gallery page read again: its pictures by thumbnail file name, and by place.
#[derive(Clone, Default)]
struct PageRead {
    by_thumb: HashMap<String, Fresh>,
    by_offset: HashMap<u32, Fresh>,
}

type PageCell = Arc<tokio::sync::OnceCell<Result<PageRead, WalkError>>>;

/// One run of a job: the job itself, and what the run remembers (pictures refreshed, gallery pages read again,
/// sites slowed down).
pub struct JobRun {
    /// Shared with the engine's list, so the screen sees the run's progress.
    pub job: Arc<Mutex<Job>>,
    /// Pictures whose gallery page was read again this run, by offset: once each.
    pub refreshed: Mutex<HashSet<u32>>,
    pages: Mutex<HashMap<String, PageCell>>,
    /// Sites a refused picture slowed down this run: once each.
    pub slowed_this_run: Mutex<HashSet<String>>,
    /// The gallery folder is new: its first saved picture writes the job's title (`newGalleries`).
    pub new_gallery: AtomicBool,
    /// The engine's download archive: checked before a picture is asked for, told of every picture saved.
    pub archive: Option<Arc<Mutex<Archive>>>,
    /// The site definition reading this job: its `[post]` pages give missing full sizes, and a picture without one
    /// fails rather than being guessed from its thumbnail.
    pub site: Mutex<Option<Arc<SiteDef>>>,
    /// The job's `refetch` as the run starts (a repair's lost pictures, by archive id): a set, read per picture.
    pub refetch: HashSet<String>,
}

impl JobRun {
    /// The definition reading this run's gallery, as it stands (a fallback may have taken over).
    #[must_use]
    pub fn site(&self) -> Option<Arc<SiteDef>> {
        lock(&self.site).clone()
    }

    #[must_use]
    pub fn new(job: Job) -> JobRun {
        JobRun::shared(Arc::new(Mutex::new(job)))
    }

    /// A run of a job the engine keeps in its list.
    #[must_use]
    pub fn shared(job: Arc<Mutex<Job>>) -> JobRun {
        let refetch = lock(&job).refetch.iter().cloned().collect();
        JobRun {
            refetch,
            job,
            refreshed: Mutex::default(),
            pages: Mutex::default(),
            slowed_this_run: Mutex::default(),
            new_gallery: AtomicBool::new(false),
            archive: None,
            site: Mutex::new(None),
        }
    }
}

// --- pace notes ------------------------------------------------------------------------------------

/// `duration`: `850 ms`, `1.5 s`, `2 s`.
fn duration(ms: u64) -> String {
    if ms < 1000 {
        return format!("{ms} ms");
    }
    #[allow(clippy::cast_precision_loss)]
    let s = format!("{:.1}", ms as f64 / 1000.0);
    format!("{} s", s.strip_suffix(".0").unwrap_or(&s))
}

/// `dropPaceNote`: the job's note about a site's pace, replaced when the pace changes again.
fn drop_pace_note(notes: &mut Vec<String>, site: &str) {
    let lead = format!("{site} ");
    notes.retain(|n| !(n.starts_with(&lead) && n.contains(", so Mezzotint ")));
}

fn note(run: Option<&JobRun>, site: &str, text: Option<String>) {
    if let Some(run) = run {
        let mut job = lock(&run.job);
        drop_pace_note(&mut job.notes, site);
        job.notes.extend(text);
    }
}

/// `slowSite`: a site that refused a picture gets a longer gap and its pictures one at a time, said in the job's
/// notes; only with `autoSlowDown` on. Returns the new gap.
pub async fn slow_site(ctx: &Ctx, run: Option<&JobRun>, site: &str, kind: Kind, why: &str) -> Option<u64> {
    lock(&ctx.streaks).remove(site);
    let settings = ctx.settings();
    if !settings.auto_slow_down {
        return None;
    }
    let (auto, gap) = raise_gap(
        &Pace {
            settings: &settings,
            own: &lock(&ctx.own_pace),
            hints: None,
        },
        site,
        kind,
    );
    if !saved_own_pace(ctx, site, Some(auto.clone())).await {
        note(run, site, None);
        return None;
    }
    lock(&ctx.own_pace).insert(site.to_string(), auto);
    let text = match kind {
        Kind::Page => format!(
            "{site} {why}, so Mezzotint now waits {} between its pages.",
            duration(gap)
        ),
        Kind::Image => format!(
            "{site} {why}, so Mezzotint now asks for its pictures one at a time and waits {} between them.",
            duration(gap)
        ),
    };
    note(run, site, Some(text));
    Some(gap)
}

/// `answered`: every `ease_after` pictures in a row a slowed-down site gives without a refusal, it eases back a step
/// towards your pace (saved to `prefs.json`), said in the job's notes.
pub async fn answered(ctx: &Ctx, run: Option<&JobRun>, site: &str) {
    let slowed = lock(&ctx.own_pace).contains_key(site);
    let n = {
        let mut streaks = lock(&ctx.streaks);
        if !slowed {
            streaks.remove(site);
            return;
        }
        let n = streaks.get(site).copied().unwrap_or(0) + 1;
        streaks.insert(site.to_string(), n % LIMITS.ease_after);
        n
    };
    if n < LIMITS.ease_after {
        return;
    }
    let settings = ctx.settings();
    let eased = ease_pace(
        &Pace {
            settings: &settings,
            own: &lock(&ctx.own_pace),
            hints: None,
        },
        site,
    );
    let Some((left, eased)) = eased else { return };
    if !saved_own_pace(ctx, site, left.clone()).await {
        return;
    }
    match left {
        Some(a) => lock(&ctx.own_pace).insert(site.to_string(), a),
        None => lock(&ctx.own_pace).remove(site),
    };
    let after = LIMITS.ease_after;
    let text = if eased.done {
        format!(
            "{site} gave {after} pictures in a row without refusing, so Mezzotint is back to its usual pace for it."
        )
    } else {
        let at = if eased.image_concurrency == 1 {
            "one at a time".to_string()
        } else {
            format!("{} at once", eased.image_concurrency)
        };
        format!(
            "{site} gave {after} pictures in a row without refusing, so Mezzotint eases back: its pictures {at}, {} apart.",
            duration(eased.image_delay_ms)
        )
    };
    note(run, site, Some(text));
}

/// `refused`: pictures refused in one run slow their site down once, not once per picture.
async fn refused(ctx: &Ctx, run: &JobRun, site: &str, e: &FetchError) {
    lock(&ctx.streaks).remove(site);
    if !lock(&run.slowed_this_run).insert(site.to_string()) {
        return;
    }
    slow_site(
        ctx,
        Some(run),
        site,
        Kind::Image,
        &format!("refused a picture ({})", e.message),
    )
    .await;
}

/// `save_own_pace` on the blocking pool (`prefs.json` is read, changed and written); whether it was saved.
async fn saved_own_pace(ctx: &Ctx, site: &str, auto: Option<AutoPace>) -> bool {
    let (lib, site) = (ctx.lib.clone(), site.to_string());
    matches!(
        blocking(move || save_own_pace(&lib, &site, auto.as_ref())).await,
        Ok(Ok(()))
    )
}

fn site(url: &str) -> String {
    site_of(url).unwrap_or_default()
}

// --- fresh addresses -------------------------------------------------------------------------------

/// `canRefresh`: the picture can still be refreshed from its gallery page in this run.
fn can_refresh(run: &JobRun, item: &JobItem) -> bool {
    item.item.page.is_some() && !lock(&run.refreshed).contains(&item.item.offset)
}

/// `freshAddresses`: the picture's gallery page read again (once per page and run, that page alone) for new
/// addresses, found by its thumbnail's file name (its `?secure=` token is new on every view), else by its place.
/// `None` when nothing changed. A refusal or a bot check reading the page is the job's to handle.
async fn fresh_addresses(ctx: &Ctx, run: &JobRun, item: &JobItem, stop: &Stop) -> Result<Option<Fresh>, WalkError> {
    let Some(page) = item.item.page.clone() else {
        return Ok(None);
    };
    // a definition's list page is an API answer or a list, not a gallery page the scraper could read again
    if run.site().is_some() {
        return Ok(None);
    }
    if !lock(&run.refreshed).insert(item.item.offset) {
        return Ok(None);
    }
    let cell = lock(&run.pages).entry(page.clone()).or_default().clone();
    let options = {
        let job = lock(&run.job);
        GalleryOptions {
            selector: job.selector.clone(),
            slideshow_selector: Some(job.slideshow_selector.clone()),
            max_pages: Some(1),
            ..GalleryOptions::default()
        }
    };
    let read = cell
        .get_or_init(|| async {
            let batch = gallery_items(&ctx.net, &page, &options, stop).await?;
            let mut r = PageRead::default();
            for it in batch.items.into_iter().filter(|it| !it.variants.is_empty()) {
                let fresh = (it.variants.clone(), it.shown_on.clone());
                if let Some(s) = it.thumb.as_deref().and_then(|t| stem(t).ok()) {
                    r.by_thumb.insert(s, fresh.clone());
                }
                r.by_offset.insert(it.on_page.unwrap_or(it.offset), fresh);
            }
            Ok(r)
        })
        .await;
    let found = match read {
        Ok(r) => r.clone(),
        Err(e @ WalkError::Net(NetError::Blocked(..) | NetError::BotCheck { .. })) => return Err(e.clone()),
        Err(_) => PageRead::default(),
    };
    let fresh = match &item.item.thumb {
        Some(t) => stem(t).ok().and_then(|s| found.by_thumb.get(&s)),
        None => found.by_offset.get(&item.item.on_page.unwrap_or(item.item.offset)),
    };
    Ok(fresh
        .filter(|(v, s)| *v != item.item.variants || *s != item.item.shown_on)
        .cloned())
}

/// A refusal or bot check from reading a page, as the run stops for it.
fn walk_stop(e: WalkError, stop: &Stop) -> StopWhy {
    if let Some(why) = stop.reason() {
        return why;
    }
    match e {
        WalkError::Net(NetError::BotCheck {
            url,
            kind,
            message,
            sign_in,
            ..
        }) => {
            stop.log(|| Step::Check {
                url: steps::kept(&url),
                words: message,
            });
            let why = StopWhy::BotCheck { url, kind, sign_in };
            stop.stop(why.clone());
            why
        }
        e => StopWhy::Failed {
            message: e.to_string(),
            reason: Some(
                if matches!(e, WalkError::Net(NetError::Blocked(_, Refusal::RateLimit))) {
                    FailReason::SlowDown
                } else {
                    FailReason::Blocked
                },
            ),
        },
    }
}

/// A refusal or bot check from reading a picture's link page: passed on, a bot check stopping the run.
fn page_refused(e: NetError, stop: &Stop) -> FetchError {
    if let NetError::BotCheck {
        url,
        kind,
        message,
        sign_in,
        ..
    } = &e
    {
        stop.log(|| Step::Check {
            url: steps::kept(url),
            words: message.clone(),
        });
        stop.stop(StopWhy::BotCheck {
            url: url.clone(),
            kind: *kind,
            sign_in: *sign_in,
        });
    }
    e.into()
}

// --- downloadItem ----------------------------------------------------------------------------------

/// A thumbnail address (mini, thumbs, small…): never asked for.
fn left_out(u: &str) -> bool {
    small_address(u).unwrap_or(false) || is_thumbnail_address(u).unwrap_or(false)
}

/// `notFull`: asked for the full size and answered with a thumbnail (its final address is in a thumbnail folder).
fn not_full(asked: &str, got: &str) -> bool {
    big_address(asked).unwrap_or(false) && small_address(got).unwrap_or(false)
}

enum Once {
    Done(Option<String>),
    /// Its gallery page gave new addresses: tried again from the start.
    Again,
}

/// `downloadItem`: one picture, the largest full-size candidate, measured, filtered, checked against near-copies and
/// stored; retried on network and server errors. Returns the file name when a new picture was saved. `Err` when the
/// run (a bot check, a stop) or the job (a full disk, an unplugged folder, a refused page) can't go on.
///
/// The caller syncs the library's index once per run first, so an address saved in another gallery is seen.
pub async fn download_item(
    ctx: &Ctx,
    run: &JobRun,
    item: &mut JobItem,
    near: Option<&Mutex<NearIndex>>,
    stop: &Stop,
) -> Result<Option<String>, StopWhy> {
    loop {
        match download_once(ctx, run, item, near, stop).await? {
            Once::Done(saved) => return Ok(saved),
            Once::Again => item.reset(),
        }
    }
}

/// Under `downloads.smallest`: filtered, its size kept for Details ("Too small (640 × 480)"). Not archived: a lower
/// setting downloads it on a later try.
fn too_small(item: &mut JobItem, width: u32, height: u32) {
    item.status = ItemStatus::Filtered;
    item.width = Some(width);
    item.height = Some(height);
    item.error = Some(TOO_SMALL.into());
    item.reason = None;
}

fn wait(item: &mut JobItem, error: &str) -> Once {
    item.status = ItemStatus::Waiting;
    item.error = Some(error.to_string());
    Once::Done(None)
}

#[allow(clippy::too_many_lines)] // one picture, its steps in order
async fn download_once(
    ctx: &Ctx,
    run: &JobRun,
    item: &mut JobItem,
    near: Option<&Mutex<NearIndex>>,
    stop: &Stop,
) -> Result<Once, StopWhy> {
    let (name, slideshow, ignore_archive): (Option<String>, String, bool) = {
        let job = lock(&run.job);
        (job.name.clone(), job.slideshow_selector.clone(), job.ignore_archive)
    };
    let smallest = ctx.smallest();
    let Some(name) = name else {
        return Err(StopWhy::Failed {
            message: "The download has no gallery folder yet".into(),
            reason: Some(FailReason::Folder),
        });
    };
    if let Some(def) = run.site()
        && item.item.variants.is_empty()
    {
        // the full size is on the picture's own page ([post]), read now that the picture is still missing
        if def.post.is_some()
            && let Some(page) = item.item.shown_on.clone()
        {
            // ponytail: read even when its picture was saved and deleted since (the archive check below needs the
            // address); one page per such picture. Archiving the page too would also hold back a picture still in
            // the library, which must be told apart (Similar, not Removed) by its address first.
            let address = lock(&run.job).url.clone();
            loop {
                match full_from_post(&ctx.net, &def, &address, &page, stop).await {
                    Ok(found) => {
                        item.item.variants = found;
                        break;
                    }
                    Err(e @ WalkError::Net(NetError::Blocked(..) | NetError::BotCheck { .. } | NetError::Stopped)) => {
                        return Err(walk_stop(e, stop));
                    }
                    // a timeout or a server error on the post page: tried again as a picture's would be, and
                    // failed with a reason a later try can fix
                    Err(WalkError::Net(e)) => {
                        let e = FetchError::from(e);
                        item.attempts += 1;
                        item.error = Some(e.message);
                        item.reason = Some(e.reason);
                        if item.attempts >= ATTEMPTS {
                            item.status = ItemStatus::Failed;
                            return Ok(Once::Done(None));
                        }
                        let pause = RETRY_DELAY_MS.load(Ordering::Relaxed) * u64::from(item.attempts);
                        tokio::select! {
                            () = tokio::time::sleep(Duration::from_millis(pause)) => {}
                            () = stop.stopped() => return Err(stop.reason().unwrap_or(StopWhy::Stop)),
                        }
                    }
                    Err(e) => {
                        item.status = ItemStatus::Failed;
                        item.attempts = ATTEMPTS;
                        item.reason = Some(FailReason::Missing);
                        item.error = Some(e.to_string());
                        return Ok(Once::Done(None));
                    }
                }
            }
        }
        // never a sample or a guess from the thumbnail in its place
        if item.item.variants.is_empty() {
            item.status = ItemStatus::Failed;
            item.attempts = ATTEMPTS;
            item.reason = Some(FailReason::Missing);
            item.error = Some(GUESTS.into());
            return Ok(Once::Done(None));
        }
    }
    // downloaded into another gallery from this very address before: not asked for again
    let from_before = match item.item.variants.first() {
        Some(first) if item.replaces.is_none() => {
            let (lib, first, name) = (ctx.lib.clone(), first.clone(), name.clone());
            blocking(move || lib.picture_from(&first, &name).ok().flatten())
                .await
                .ok()
                .flatten()
        }
        _ => None,
    };
    if let Some((gallery, file)) = from_before {
        stop.log(|| Step::InLibrary {
            url: steps::kept(item.item.variants.first().map_or("", String::as_str)),
        });
        item.status = ItemStatus::Similar;
        item.similar = Some(Similar { gallery, file });
        item.same_address = Some(true);
        return Ok(Once::Done(None));
    }
    // saved once and deleted since (the library no longer has it): never asked for again, unless the owner ticked
    // the archive off for this download. A full size taking a small copy's place shares its identity, so it's let by.
    // a repair's picture lost on disk (never set aside) is fetched past the archive; every other stays away
    let ids = archive_ids(item.item.variants.iter().map(String::as_str));
    if !ignore_archive
        && item.replaces.is_none()
        && !ids.iter().any(|i| run.refetch.contains(i))
        && let Some(archive) = &run.archive
        && lock(archive).has_any(&ids, ctx.lib.key())
    {
        stop.log(|| Step::InArchive {
            url: steps::kept(item.item.variants.first().map_or("", String::as_str)),
        });
        item.status = ItemStatus::Removed;
        item.error = Some(ARCHIVED.into());
        return Ok(Once::Done(None));
    }
    let mut seen = HashSet::new();
    let mut order: Vec<String> = item
        .item
        .variants
        .iter()
        .filter(|u| seen.insert(u.as_str()) && !is_placeholder(u))
        .cloned()
        .collect();
    // only a loading placeholder where a picture should be: not a picture
    if order.is_empty() && (!item.item.variants.is_empty() || item.item.thumb.as_deref().is_some_and(is_placeholder)) {
        item.status = ItemStatus::Filtered;
        item.error = Some("A loading placeholder, not a picture".into());
        return Ok(Once::Done(None));
    }
    // A thumbnail address is never asked for. When that is all it had, its gallery page is read again for the full
    // one.
    if order.iter().any(|u| left_out(u)) {
        order.retain(|u| !left_out(u));
        if order.is_empty() && can_refresh(run, item) {
            let fresh = fresh_addresses(ctx, run, item, stop)
                .await
                .map_err(|e| walk_stop(e, stop))?;
            if let Some((variants, shown_on)) = fresh {
                let full: Vec<String> = variants.iter().filter(|u| !left_out(u)).cloned().collect();
                if !full.is_empty() {
                    item.item.variants = variants;
                    item.item.shown_on = shown_on;
                    order = full;
                }
            }
        }
        if order.is_empty() {
            return Ok(wait(
                item,
                "Only a thumbnail address was found; the full-size one is looked for on a later try",
            ));
        }
    }
    let guessed = order.is_empty();
    if guessed && let Some(thumb) = item.item.thumb.clone() {
        order = full_size_guesses(&thumb)
            .unwrap_or_default()
            .into_iter()
            .filter(|u| *u != thumb && !left_out(u))
            .collect();
    }
    if order.is_empty() {
        // only a thumbnail to be had (the slideshow page was empty, often a bot check): later
        return Ok(wait(item, ONLY_THUMB));
    }
    let from = item.item.shown_on.clone().unwrap_or_else(|| item.item.via.clone());
    if order.len() > 1 && (guessed || item.item.measure) {
        // ponytail: measured one after another; the site's lane would space them anyway
        let mut sizes = Vec::new();
        for u in &order {
            sizes.extend(probe(ctx, u, Some(&from), stop).await);
        }
        // a video first (the slide is a video; a picture beside it is its poster), then the most pixels
        #[allow(clippy::cast_precision_loss)]
        let area = |p: &ImageInfo| {
            if is_video_type(&p.kind) {
                f64::INFINITY
            } else {
                pixels(p.width, p.height) as f64
            }
        };
        if !sizes.is_empty() {
            sizes.sort_by(|a, b| area(b).partial_cmp(&area(a)).unwrap_or(std::cmp::Ordering::Equal));
            order = sizes.into_iter().map(|p| p.src).collect();
        }
    }

    let mut refusal: Option<FetchError> = None; // refused, before a fresh address was tried
    let mut asked = order[0].clone();
    let mut led_to_thumb = false; // an address redirected to a thumbnail's (never followed)
    let mut saved = None;
    while item.status == ItemStatus::Pending {
        let mut piece: Option<PathBuf> = None; // a video's file, removed unless stored
        let tried_now: Result<Option<String>, FetchError> = async {
            let mut img: Option<FetchedImage> = None;
            let mut why: Option<FailReason> = None; // the best candidate's
            let mut tried: HashSet<String> = HashSet::new();
            let mut k = 0;
            while k < order.len() {
                let url = order[k].clone();
                k += 1;
                if !tried.insert(url.clone()) {
                    continue;
                }
                asked.clone_from(&url);
                match fetch_sized(ctx, &url, Some(&from), stop, smallest).await? {
                    Got::Image(i) => {
                        piece.clone_from(&i.piece);
                        img = Some(i);
                        break;
                    }
                    Got::TooSmall { width, height } => {
                        stop.log(|| Step::TooSmall {
                            url: steps::kept(&asked),
                            width,
                            height,
                        });
                        answered(ctx, Some(run), &site(&asked)).await;
                        too_small(item, width, height);
                        return Ok(None);
                    }
                    Got::Thumbnail => led_to_thumb = true,
                    Got::Missing => {
                        why.get_or_insert(FailReason::Missing);
                    }
                    Got::NotImage => {
                        why.get_or_insert(FailReason::NotImage);
                        // the link led to a web page: the picture is on it, as a person clicking it would find it
                        // (not for a definition: its pages are only the ones it names, on its own site)
                        if !guessed && run.site().is_none() && tried.insert(format!("page:{url}")) {
                            let found = match pictures_on_page(
                                &ctx.net,
                                &url,
                                Some(&slideshow),
                                item.item.thumb.as_deref(),
                                stop,
                            )
                            .await
                            {
                                Ok(f) => f,
                                Err(WalkError::Net(e @ (NetError::Blocked(..) | NetError::BotCheck { .. }))) => {
                                    return Err(page_refused(e, stop));
                                }
                                Err(_) => Vec::new(),
                            };
                            let found: Vec<String> = found
                                .into_iter()
                                .filter(|u| !tried.contains(u) && !left_out(u))
                                .collect();
                            order.splice(k..k, found);
                        }
                    }
                }
            }
            if img.is_some() {
                answered(ctx, Some(run), &site(&asked)).await;
            }
            // the full size led back to the gallery's thumbnail: it waits, never saved
            let thumb_only = img
                .as_ref()
                .is_some_and(|i| not_full(&asked, &i.info.src) || item.item.thumb.as_ref() == Some(&i.info.src));
            if thumb_only {
                img = None;
            }
            let Some(img) = img else {
                if item.item.variants.is_empty() || thumb_only || led_to_thumb {
                    item.status = ItemStatus::Waiting;
                    item.error = Some(ONLY_THUMB.into());
                } else {
                    let reason = why.unwrap_or(FailReason::Missing);
                    item.status = ItemStatus::Failed;
                    item.attempts = ATTEMPTS;
                    item.reason = Some(reason);
                    item.error = Some(if reason == FailReason::Missing {
                        "No longer there (HTTP 404)".into()
                    } else {
                        "Not an image".into()
                    });
                }
                return Ok(None);
            };
            // ended at a small copy although a bigger address was tried (or this was replacing one)
            let small = |u: &str| small_address(u).unwrap_or(false);
            item.tried_full = (small(&img.info.src)
                && (item.replaces.is_some() || order.iter().any(|u| *u != asked && !small(u))))
            .then_some(true);
            item.src = Some(img.info.src.clone());
            item.width = img.info.width;
            item.height = img.info.height;
            item.bytes = img.info.bytes;
            if let (Some(w), Some(h)) = (img.info.width, img.info.height)
                && !smallest.holds(w, h)
            {
                stop.log(|| Step::TooSmall {
                    url: steps::kept(&img.info.src),
                    width: w,
                    height: h,
                });
                too_small(item, w, h);
                return Ok(None);
            }
            let settings = ctx.settings();
            let min_free = settings.min_free_mb;
            // a disk that can't be asked is tried again like a network error, never let past the check
            let free = free_bytes(&ctx.lib.paths().images_dir).map_err(|e| fail(e.to_string(), FailReason::Network))?;
            if free < min_free.saturating_mul(MB) {
                return Err(fail(
                    format!("Disk almost full (under {min_free} MB free). Free some space, then resume."),
                    FailReason::DiskFull,
                ));
            }
            // a near-copy of a picture already in the library: skipped, unless this one has more pixels (then it's
            // saved, and the smaller one is set aside)
            let FetchedImage { info, bytes, mime, .. } = img;
            let mut bytes = bytes;
            let mut swap: Option<NearPicture> = None;
            let mut hash: Option<String> = None;
            if let Some(near) = near
                && item.replaces.is_none()
                && piece.is_none()
            {
                let (h, b) = blocking(move || (crate::thumbs::dhash(&bytes), bytes)).await?;
                bytes = b;
                hash = h;
                let matched = hash.as_ref().and_then(|h| nearest(&lock(near), h).cloned());
                if let Some(m) = &matched
                    && pixels(info.width, info.height) <= pixels(m.width, m.height)
                {
                    stop.log(|| Step::Similar {
                        url: steps::kept(&info.src),
                    });
                    item.status = ItemStatus::Similar;
                    item.similar = Some(Similar {
                        gallery: m.gallery.clone(),
                        file: m.file.clone(),
                    });
                    item.error = None;
                    item.reason = None;
                    return Ok(None);
                }
                swap = matched;
            }
            let lib = ctx.lib.clone();
            let gallery = name.clone();
            let mut arrival_hash: Option<String> = None;
            let stored: StoredPicture = if let Some(p) = piece.clone() {
                let ext = EXT
                    .iter()
                    .find(|(m, _)| *m == mime)
                    .map_or_else(|| format!(".{}", info.kind), |(_, e)| (*e).to_string());
                let len = info.bytes.unwrap_or(0);
                blocking(move || store_video(&lib, &gallery, &p, &ext, len))
                    .await?
                    .map_err(store_fail)?
            } else {
                let src = info.src.clone();
                let (stored, hash) = blocking(move || {
                    let p = prepare_for_disk(bytes, &mime, &settings)
                        .map_err(|e| fail(e.to_string(), FailReason::Corrupt))?;
                    // hashed as it arrives, from the bytes that go to disk, so the first More like this (or
                    // Duplicates, or a near-copy check) finds it hashed rather than decoding the whole library
                    let hash = crate::thumbs::dhash(&p.bytes);
                    store_picture(&lib, &gallery, &p, &src)
                        .map(|s| (s, hash))
                        .map_err(store_fail)
                })
                .await??;
                arrival_hash = hash;
                stored
            };
            // the full size takes the small copy's place, and a bigger near-copy the smaller one's: a set-aside that
            // fails is tried again with the picture, which is then left as it was
            let set_aside_fail = |e: LibraryError| store_fail(StoreError::Library(e));
            if let Some(was) = &item.replaces
                && *was != stored.file
            {
                let (lib, gallery, was) = (ctx.lib.clone(), name.clone(), was.clone());
                blocking(move || set_aside(&lib, &gallery, &was))
                    .await?
                    .map_err(set_aside_fail)?;
            }
            item.replaces = None;
            let mut replaced = None;
            if let Some(s) = swap
                && !(s.gallery == name && s.file == stored.file)
            {
                let (lib, gallery, file) = (ctx.lib.clone(), s.gallery.clone(), s.file.clone());
                blocking(move || {
                    set_aside(&lib, &gallery, &file)?;
                    let _ = lib.sync_gallery(&gallery);
                    Ok(())
                })
                .await?
                .map_err(set_aside_fail)?;
                if let Some(near) = near {
                    lock(near)
                        .pictures
                        .retain(|p| !(p.gallery == s.gallery && p.file == s.file));
                }
                replaced = Some(Similar {
                    gallery: s.gallery,
                    file: s.file,
                });
            }
            let is_new = stored.status == Stored::Saved;
            item.status = if is_new {
                ItemStatus::Saved
            } else {
                ItemStatus::Duplicate
            };
            item.file = Some(stored.file.clone());
            item.bytes = Some(stored.bytes);
            if stored.width.is_some() {
                // turned upright
                item.width = stored.width;
                item.height = stored.height;
            }
            item.error = None;
            item.reason = None;
            if replaced.is_some() {
                item.similar = replaced;
            }
            if let (Some(near), Some(hash), true) = (near, hash, is_new) {
                lock(near).pictures.push(NearPicture {
                    gallery: name.clone(),
                    file: stored.file.clone(),
                    width: item.width,
                    height: item.height,
                    hash,
                });
            }
            if !is_new {
                return Ok(None);
            }
            if let Some(h) = arrival_hash {
                // a cache: a failed write only means the first look search hashes this one itself
                let (lib, gallery, file) = (ctx.lib.clone(), name.clone(), stored.file.clone());
                let _ = blocking(move || super::similar::record_hash(&lib, &gallery, &file, h)).await;
            }
            if let Some(archive) = &run.archive {
                // only the address actually fetched: another variant listed may be some other picture
                let ids = archive_ids(item.src.as_deref());
                lock(archive).record(&ids, ctx.lib.key());
            }
            let title = {
                let mut job = lock(&run.job);
                job.recent.push(stored.file.clone());
                let cut = job.recent.len().saturating_sub(RECENT);
                job.recent.drain(..cut);
                job.added = Some(job.added.unwrap_or(0) + 1);
                job.title.clone()
            };
            // a new folder has no title yet (with a key its name is an id); a failed write leaves the picture saved
            if run.new_gallery.swap(false, Ordering::SeqCst)
                && let Some(title) = title
            {
                let update = MetaUpdate {
                    title: Some(title),
                    ..MetaUpdate::default()
                };
                let (lib, gallery) = (ctx.lib.clone(), name.clone());
                let _ = blocking(move || update_meta(lib.paths(), lib.key(), &gallery, update)).await;
            }
            Ok(Some(stored.file))
        }
        .await;
        if let Some(p) = piece.take() {
            let _ = std::fs::remove_file(p); // a video not kept; a stored one was moved
        }
        let e = match tried_now {
            Ok(file) => {
                saved = saved.or(file);
                continue;
            }
            Err(e) => e,
        };
        // a bot check or a stop: the run ends, nothing burnt
        if let Some(why) = stop.reason() {
            return Err(why);
        }
        // the whole job stops, nothing to retry
        if matches!(e.reason, FailReason::DiskFull | FailReason::Folder) {
            return Err(StopWhy::Failed {
                message: e.message,
                reason: Some(e.reason),
            });
        }
        // asked to slow down is a refusal too: the site slows down and a saved address is read again, as before
        let refused_now = matches!(e.reason, FailReason::Blocked | FailReason::SlowDown);
        // A saved address refused is most often an expired token: no retries of the dead address and no slowing
        // the site down; its gallery page is read again for a fresh one (below), once.
        if refused_now && can_refresh(run, item) {
            item.error = Some(e.message.clone());
            item.reason = Some(e.reason);
            item.status = ItemStatus::Failed;
            refusal = Some(e);
            break;
        }
        if refused_now {
            refused(ctx, run, &site(&asked), &e).await;
        }
        item.attempts += 1;
        stop.log(|| Step::Failed {
            url: steps::kept(&asked),
            why: super::job::plain_error(&e.message),
            again: item.attempts < ATTEMPTS,
        });
        item.error = Some(e.message);
        item.reason = Some(e.reason);
        if item.attempts >= ATTEMPTS {
            item.status = ItemStatus::Failed;
        } else {
            let pause = RETRY_DELAY_MS.load(Ordering::Relaxed) * u64::from(item.attempts);
            tokio::select! {
                () = tokio::time::sleep(Duration::from_millis(pause)) => {}
                () = stop.stopped() => return Err(stop.reason().unwrap_or(StopWhy::Stop)),
            }
        }
    }
    // A saved address that stopped working (refused, gone, now a page, or leading to a thumbnail): its gallery page
    // is read again, alone, for a fresh one, once per run.
    let stale = match item.status {
        ItemStatus::Failed => matches!(
            item.reason,
            Some(FailReason::Blocked | FailReason::SlowDown | FailReason::Missing | FailReason::NotImage)
        ),
        ItemStatus::Waiting => led_to_thumb,
        _ => false,
    };
    if stale && item.item.page.is_some() && !stop.is_stopped() {
        let fresh = fresh_addresses(ctx, run, item, stop)
            .await
            .map_err(|e| walk_stop(e, stop))?;
        if let Some((variants, shown_on)) = fresh {
            item.item.variants = variants;
            item.item.shown_on = shown_on;
            return Ok(Once::Again);
        }
        // refused, and its page gives the same address: a real refusal
        if let Some(r) = refusal {
            refused(ctx, run, &site(&asked), &r).await;
        }
    }
    Ok(Once::Done(saved))
}

#[cfg(test)]
mod tests {
    use super::drop_pace_note;

    #[test]
    fn drop_pace_note_drops_only_that_sites_pace_note() {
        let mut notes = vec![
            "a.com showed a check, so Mezzotint now waits 2 s between its pages.".to_string(),
            "a.com refused, so Mezzotint now waits 3 s between its pages.".to_string(),
            "b.com refused, so Mezzotint now waits 2 s between its pages.".to_string(),
            "a.com something else".to_string(),
        ];
        drop_pace_note(&mut notes, "a.com");
        assert_eq!(
            notes,
            [
                "b.com refused, so Mezzotint now waits 2 s between its pages.",
                "a.com something else"
            ]
        );
    }
}

//! The download engine: the job queue, one per open library. It owns a
//! small tokio runtime; the app only calls the plain API here (`add`, `act`, `snapshot`, `shutdown`) and reads
//! in-memory snapshots, never tokio.
//!
//! Jobs live in `<own>/jobs/<id>.json`, written as they go, so a restart loses nothing: a job that was running comes
//! back queued and fetches only what it still lacks. The oldest queued jobs run first, up to `galleriesAtOnce` in all
//! and `galleriesPerSite` per site, never two into one gallery, and a site that showed a bot check waits.

use super::archive::{Archive, archive_ids, archived, note_archived};
use super::cookies::Jar;
use super::favourites::read::{ReadCtx, Run, read_favourites};
use super::favourites::state::{
    TitleWords, Where, forget_folder_file, list_folders, load_folder, peek_folder, relabel, restore_folder_file,
    title_words_skip, view, where_in,
};
use super::favourites::{FavouritesRead, FindHow, FolderState, FolderSummary, KEEP};
use super::fetch::{Ctx, JobRun, download_item, probe, purge_partials, slow_site};
use super::health;
use super::history::{self, History, Outcome};
use super::job::{
    Ask, Confirm, Estimate, FailReason, FailedPicture, ItemStatus, Job, JobItem, JobStatus, JobSummary, SAMPLE,
    estimate_of, failed_pictures, iso, iso_now, job_id, load_jobs, remove_job_file, summarize, write_job,
};
use super::log::{self, Line, Step};
use super::merge::{identities, merge_batch, seed_from_gallery};
use super::meta::{FileRecord, MetaUpdate, file_entry, read_meta, source_entry, update_meta};
use super::net::{HostGrants, Net, NetConfig, NetError, PluginNetError, PluginPage, Refusal, Timeouts, allow_from_env};
use super::own_prefs;
use super::pace::{LIMITS, Pace, load_own_pace, next_retry_at};
use super::settings::{AutoRetry, DownloadSettings, RetryMode, read_settings};
use super::similar::{NearIndex, near_index};
use super::sites::def::{DefError, DefKind, SiteDef, Source, redact};
use super::sites::edit::{self, TestPages};
use super::sites::hook::{self, PluginRead, SiteHook};
use super::sites::walk::{Probed, SiteTest, TestCache, listing_titled, probe_counted};
use super::sites::{self, Registry, Resolved, SitesView};
use super::store::new_gallery_name;
use super::walk::{GalleryItem, GalleryOptions, PageRead, WalkError, gallery_items};
use super::watch::{self, SELF_PAUSE_AFTER, Subscription, WatchKind, kind_of, next_check, snap_hours, watch_id};
use super::{Kind, Stop, StopWhy};
use crate::gallery::{UNTITLED, title_from_url};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::favourites::folder_id;
use crate::ports::list_pages::{ListPage, list_page_of};
use crate::ports::naming::same_gallery;
use crate::ports::port_util::site_of;
use crate::ports::retry;
use crate::rules::events::{Event, How};
use crate::text::plural;
use crate::thumbs::Size;
use jiff::{ToSpan, ZonedDateTime};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;

/// The environment, as the engine reads it (cookie file, user agent, the private-network switch, setting defaults).
pub type Env = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// An address added: its job, and whether that job was there already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedJob {
    pub id: String,
    pub existed: bool,
    /// The job that was there: its status, and whether its last walk read every page, before this add.
    pub before: Option<(JobStatus, bool)>,
}

/// `Err` holds a plain reason the address wasn't taken.
pub type Added = Result<AddedJob, String>;

/// How addresses are added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddOptions {
    /// Fetch pictures the archive says were saved before and deleted since (for these downloads only).
    pub ignore_archive: bool,
    /// Archive ids (`archive_ids`) of pictures fetched again although the archive holds them: a repair's pictures
    /// lost on disk. Every other picture the archive holds stays away.
    pub refetch: HashSet<String>,
}

/// What a Repair started: its downloads, and how many pictures lost on disk they fetch again past the archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repaired {
    pub downloads: usize,
    pub lost: usize,
}

/// What can be done to a subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchAction {
    Pause,
    /// Also forgets the failures in a row and why it paused itself.
    Resume,
    /// Due now: started on the next tick, by the queue's rules.
    CheckNow,
    /// The subscription goes; its gallery and job stay.
    Remove,
    Every(u32),
    NightOnly(bool),
    /// A listing's held galleries (`Subscription::held`, beyond `watch::PER_CHECK` a check) queued now, all of them.
    FetchRest,
}

/// The page requests one Test may make (a probe, the first list page, one `[post]` page).
const TEST_BUDGET: usize = 3;
const CLOSING: &str = "Downloads are closing; add it again in a moment";
const CLOSING_TRY: &str = "Downloads are closing; try again in a moment";
/// Why a Find read (or a listing's read) won't start while Pause everything is on.
pub const PAUSED: &str = "Everything paused: resume to read sites again";
/// Why Repair can't start (the gallery menu greys its row out with the same words).
pub const REPAIR_IN_USE: &str = "Wait for its download to finish";
pub const REPAIR_IN_TRASH: &str = "Restore it from the Trash first";
pub const REPAIR_NO_SOURCE: &str = "This gallery has no source address";
/// A picture Repair fetches again: not on disk, not set aside, not purged (a record that won't open, `purged` None,
/// counts nothing as lost: fetching a picture the owner let go is worse than leaving one missing).
fn lost_on_disk(lib: &OpenLibrary, gallery: &str, file: &str, purged: Option<&HashSet<String>>) -> bool {
    purged.is_some_and(|p| !p.contains(file))
        && lib
            .picture_path(gallery, file)
            .is_ok_and(|p| !p.exists() && !p.with_file_name(format!("{file}{}", crate::trash::SUFFIX)).exists())
}

/// A download writing, queued, or waiting on a check or the owner's yes: Repair leaves its gallery alone.
fn in_use(j: &Job) -> bool {
    let waiting = (j.status == JobStatus::Failed && j.bot_check.is_some())
        || (j.status == JobStatus::Stopped && j.confirm == Some(Confirm::Ask));
    matches!(j.status, JobStatus::Queued | JobStatus::Running) || waiting
}

/// A resume or retry of a download whose gallery is set aside: it would make a new, empty folder of that name.
pub const IN_TRASH: &str = "This gallery is in the Trash. Restore it first.";

/// How a subscription's check ended, as its job (or listing read) left it.
enum Checked {
    /// It went through: this many new pictures, or galleries queued.
    Done(u32),
    /// Stopped by the owner or waiting for a yes: no failure, no success.
    Stopped(u32),
    Failed(String),
    /// A listing read the site stopped with a bot check: the site is held until the owner gets past it.
    BotCheck(String),
}

/// What **Retry all** did: downloads tried again, and downloads left waiting on their site's check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetriedAll {
    pub retried: usize,
    pub held: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Stop,
    /// Also "Download anyway" for a big download that asked first.
    Resume,
    Retry,
    /// The job's record goes; its pictures stay.
    Remove,
}

/// Pictures of one job on the way at once (`jobLimits.itemConcurrency`).
const ITEM_CONCURRENCY: usize = 4;
/// How long a shutdown lets a read finish the page in hand before dropping it (a photo page answers well within).
const READ_GRACE_MS: u64 = 5000;
/// Pictures on their way across every job; tests turn it down.
#[doc(hidden)]
pub static PICTURES_AT_ONCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(12);
// The three test hooks below (and `MAX_PAGES_NOW` in favourites/read.rs) are process-wide: they assume the tests run
// one process per test, as nextest does. Under plain `cargo test` threads they would leak between tests.
/// A pause inside each view `refresh_known` republishes; tests widen it to show a read's last view is never lost.
#[doc(hidden)]
pub static REFRESH_PAUSE_MS: AtomicU64 = AtomicU64::new(0);
/// A pause between a read's last view and its end (the state put away); tests widen it to show a start or a stop
/// in that moment sees the read as over.
#[doc(hidden)]
pub static END_PAUSE_MS: AtomicU64 = AtomicU64::new(0);
/// A pause before a read's health record lands; tests widen it to show one that ends during a shutdown is dropped.
#[doc(hidden)]
pub static HEALTH_PAUSE_MS: AtomicU64 = AtomicU64::new(0);
/// Smaller downloads go ahead without probing a few pictures for their size (`WORTH_SAMPLING`).
const WORTH_SAMPLING: u64 = 20;
const MB: u64 = 1 << 20;
/// Saves of a job's progress are gathered into one this often (`saveJobSoon`).
const SAVE_EVERY: Duration = Duration::from_millis(500);
/// Notes a read of the gallery's pages writes: replaced by each new read (`READ_NOTE`).
const READ_NOTES: [&str; 6] = [
    "is drawn by JavaScript",
    "refused its API to guests",
    "were read in a browser",
    "adds its pictures with JavaScript",
    "slideshow lists all",
    "had the same number as another one",
];
/// The note a download that met a bot check keeps; the window leaves it out where the row says it its own way.
pub const BOT_CHECK_NOTE: &str = "The site showed a check Mezzotint can't answer. Try again later with Retry; if the site \
                              lets people signed in past it, add your sign-in in Settings › Sign-ins.";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<T>(m: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    m.read().unwrap_or_else(PoisonError::into_inner)
}

/// A `[post]` picture's full size, found on its own page in an earlier run, given back to the picture just read
/// (by its own page): it is then known by its address, and its page isn't read again.
fn carry_post_fulls(job: &Job, batch: &mut [super::walk::GalleryItem]) {
    let found: HashMap<&str, &Vec<String>> = job
        .items
        .iter()
        .filter(|i| !i.item.variants.is_empty())
        .map(|i| (i.item.via.as_str(), &i.item.variants))
        .collect();
    for it in batch.iter_mut().filter(|it| it.variants.is_empty()) {
        if let Some(v) = found.get(it.via.as_str()) {
            it.variants = (*v).clone();
        }
    }
}

fn site(url: &str) -> String {
    site_of(url).unwrap_or_default()
}

/// The page reader's selectors: the gallery's links, and its slideshow's data.
const GALLERY_SELECTOR: &str = "#gallery";
const SLIDESHOW_SELECTOR: &str = "#slideshow";

const LISTING_NOT_GALLERY: &str = "That's a listing of galleries, not a gallery: press Find its galleries to pick them";

fn clock_ms() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap_or(0)
}

fn random() -> f64 {
    rand::random()
}

/// A retry rule, which reads and changes a job as its JSON.
fn with_value<T>(job: &mut Job, f: impl FnOnce(&mut Value) -> T) -> T {
    let mut v = serde_json::to_value(&*job).unwrap_or(Value::Null);
    let out = f(&mut v);
    if let Ok(j) = serde_json::from_value(v) {
        *job = j;
    }
    out
}

/// `unfinishedJob`: something is still missing that a later try could bring.
fn unfinished(job: &Job) -> bool {
    retry::unfinished_job(&serde_json::to_value(job).unwrap_or(Value::Null))
}

/// `scheduleRetry`: after a run, when it is tried again by itself, if at all.
fn schedule_retry(job: &mut Job, r: &AutoRetry, now: &ZonedDateTime) {
    let next = if unfinished(job) && job.retries.unwrap_or(0) < r.max_tries {
        next_retry_at(now, r)
    } else {
        None
    };
    job.retry_at = next.map(|t| iso(t.timestamp()));
}

/// `tooBigToStart`: more pictures, or more megabytes, than the size that asks first (0 = never).
fn too_big_to_start(job: &Job, s: &DownloadSettings) -> bool {
    estimate_of(job).is_some_and(|e| over(&e, s))
}

/// The job's pictures and bytes in all: what is left, and what it saved.
fn whole_of(job: &Job) -> Ask {
    let saved: u64 = job
        .items
        .iter()
        .filter(|i| i.status == ItemStatus::Saved)
        .filter_map(|i| i.bytes)
        .sum();
    Ask {
        pictures: job.stated.unwrap_or(0).max(job.items.len() as u64),
        bytes: estimate_of(job).and_then(|e| e.bytes).map(|b| b + saved),
    }
}

/// The pictures a job has still to download, by number.
fn pending_of(job: &Job) -> Vec<u32> {
    job.items
        .iter()
        .filter(|i| i.status == ItemStatus::Pending)
        .map(|i| i.item.offset)
        .collect()
}

/// Pictures just read into a job whose others came from the same walk: those it lacks, in the gallery's order.
fn add_read(job: &mut Job, items: Vec<GalleryItem>) {
    let have: HashSet<u32> = job.items.iter().map(|i| i.item.offset).collect();
    job.items.extend(
        items
            .into_iter()
            .filter(|i| !have.contains(&i.offset))
            .map(JobItem::new),
    );
    job.items.sort_by_key(|i| i.item.offset);
}

fn over(e: &Ask, s: &DownloadSettings) -> bool {
    (s.confirm_pictures > 0 && e.pictures > s.confirm_pictures)
        || (s.confirm_mb > 0 && e.bytes.is_some_and(|b| b > s.confirm_mb.saturating_mul(MB)))
}

fn failed(message: &impl ToString, reason: Option<FailReason>) -> StopWhy {
    StopWhy::Failed {
        message: message.to_string(),
        reason,
    }
}

/// A library error ending a job: an unplugged folder says so (`failReason`).
fn lib_failed(e: &LibraryError) -> StopWhy {
    let reason = match e {
        LibraryError::Unplugged(_) => Some(FailReason::Folder),
        _ => None,
    };
    failed(&e, reason)
}

/// CPU or disk work on tokio's blocking pool.
async fn off<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, StopWhy> {
    tokio::task::spawn_blocking(f).await.map_err(|e| failed(&e, None))
}

/// A failed read of the gallery's pages, as the run ends for it: a stop or a bot check wins, a refusal is `blocked`.
fn walk_failed(e: WalkError, stop: &Stop) -> StopWhy {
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
                url: log::kept(&url),
                words: message,
            });
            let why = StopWhy::BotCheck { url, kind, sign_in };
            stop.stop(why.clone());
            stop.reason().unwrap_or(why)
        }
        // a site plugin's call stopped by the plugin host (lock, cover, panic) while the job's own stop wasn't: the
        // job is held, never failed
        WalkError::Net(NetError::Stopped) => StopWhy::Stop,
        WalkError::Net(e) => {
            let reason = match &e {
                NetError::Blocked(_, Refusal::Robots) => FailReason::Robots,
                NetError::Blocked(_, Refusal::RateLimit) => FailReason::SlowDown,
                NetError::Blocked(..) | NetError::Thumbnail(_) => FailReason::Blocked,
                NetError::Timeout { .. } => FailReason::Timeout,
                NetError::Status(404 | 410) => FailReason::Missing,
                _ => FailReason::Network,
            };
            failed(&e, Some(reason))
        }
        WalkError::Read(m, cause) => failed(&m, health::fail_reason(cause)),
        WalkError::Page(m) => failed(&m, None),
    }
}

/// A run's gallery recorded and synced, then rules hear of its end (ADR 0025): a gallery new to the library once, a finished download once per run that
/// finished. Only when the run left the gallery on disk.
fn publish_ended(lib: &OpenLibrary, job: &Job, name: &str, new_gallery: bool) {
    let _ = record_gallery(lib, job);
    let _ = lib.sync_gallery(name);
    let status = job.status;
    if !lib.paths().images_dir.join(name).is_dir() {
        return;
    }
    if new_gallery && status != JobStatus::Queued {
        lib.publish(Event::GalleryAdded {
            gallery: name.to_string(),
            how: How::Download,
            depth: 0,
        });
    }
    if status == JobStatus::Done {
        lib.publish(Event::DownloadDone {
            gallery: name.to_string(),
        });
    }
}

/// How a Find read went, for the history: none while it runs.
fn read_outcome(v: &FavouritesRead) -> Option<Outcome> {
    if !v.finished {
        return None;
    }
    Some(if let Some(why) = &v.error {
        Outcome::Failed { why: why.clone() }
    } else if v.check.is_some() {
        Outcome::Failed {
            why: "The site showed a check".into(),
        }
    } else if v.cancelled {
        Outcome::Stopped
    } else {
        Outcome::Found {
            galleries: u32::try_from(v.galleries.len()).unwrap_or(u32::MAX),
        }
    })
}

/// How a run ended, for the history: none when a shutdown cut it off (it is queued again).
fn job_outcome(job: &Job) -> Option<Outcome> {
    match job.status {
        JobStatus::Done => Some(Outcome::Downloaded {
            pictures: u32::try_from(
                job.items
                    .iter()
                    .filter(|i| i.file.is_some() && matches!(i.status, ItemStatus::Saved | ItemStatus::Duplicate))
                    .count(),
            )
            .unwrap_or(u32::MAX),
        }),
        JobStatus::Failed => Some(Outcome::Failed {
            why: job.error.clone().unwrap_or_default(),
        }),
        JobStatus::Stopped => Some(Outcome::Stopped),
        JobStatus::Queued | JobStatus::Running => None,
    }
}

/// The title a job's new gallery is given: its page's, else a name from its address, else `UNTITLED`.
fn job_title(job: &Job) -> String {
    job.title
        .clone()
        .or_else(|| job.page_title.clone())
        .filter(|t| !t.trim().is_empty())
        .or_else(|| title_from_url(&job.url))
        .unwrap_or_else(|| UNTITLED.to_string())
}

/// `recordGallery`: each kept picture's offset and size in `gallery.json` (so the gallery shows in the site's order)
/// and, once the job is done, where the gallery came from; a gallery with no title gets `job_title`. A job that saved
/// nothing into a folder not there leaves no empty gallery.
fn record_gallery(lib: &OpenLibrary, job: &Job) -> Result<(), LibraryError> {
    let Some(name) = job.name.as_deref() else {
        return Ok(());
    };
    let kept: Vec<&JobItem> = job
        .items
        .iter()
        .filter(|i| i.file.is_some() && matches!(i.status, ItemStatus::Saved | ItemStatus::Duplicate))
        .collect();
    if kept.is_empty() && !lib.paths().images_dir.join(name).exists() {
        return Ok(());
    }
    let source = (job.status == JobStatus::Done)
        .then(|| source_entry(&job.url, Some(&job.selector), &iso_now(), kept.len() as u64, job.stated));
    let files = kept
        .iter()
        .map(|i| {
            file_entry(&FileRecord {
                file: i.file.clone().unwrap_or_default(),
                offset: u64::from(i.item.offset),
                via: i.item.via.clone(),
                width: i.width,
                height: i.height,
                bytes: i.bytes,
                src: i.src.clone(),
                page: i.item.page.clone(),
            })
        })
        .collect();
    update_meta(
        lib.paths(),
        lib.key(),
        name,
        MetaUpdate {
            title: None,
            fill_title: Some(job_title(job)),
            source,
            files,
            renumber: false,
        },
    )
}

/// Save the source's tags at a job's end: what its definition read, added to the gallery's own (never replacing
/// them), when the site's switch is on. A write that fails is left: the next download of it tries again.
fn save_source_tags(lib: &OpenLibrary, job: &Job, closing: &AtomicBool) {
    // an engine on its way out (a lock, a quit) writes nothing more to the library, as `note_health`
    if !closing.load(Ordering::SeqCst)
        && let Some(name) = &job.name
        && job.status == JobStatus::Done
        && !job.source_tags.is_empty()
        && sites::remembered(lib, &site(&job.url)).source_tags
    {
        let _ = lib.add_tags(name, &job.source_tags);
    }
}

/// An address a job can be made of: a web address, and not a list page (its galleries are picked in the
/// Find panel).
pub(crate) fn downloadable(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url).map_err(|_| format!("Not a web address: {url}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only web addresses (http or https) can be downloaded".into());
    }
    if let Some(kind) = list_page_of(url) {
        return Err(format!(
            "That's a {}, not a gallery: press Find its galleries to pick its galleries ({url})",
            kind.what
        ));
    }
    Ok(())
}

/// A site's pictures at once count whole pictures, body included: the request lane alone frees its slot once the
/// headers are in.
#[derive(Default)]
struct Gate {
    busy: Mutex<usize>,
    freed: Notify,
}

impl Gate {
    /// Waits for a slot under the site's pictures at once; `false` when the run stopped meanwhile.
    async fn enter(&self, ctx: &Ctx, site: &str, stop: &Stop) -> bool {
        loop {
            // made before the check: a slot freed between the two still wakes it
            let freed = self.freed.notified();
            let limit = {
                let hints = ctx.net.hints(site);
                let settings = ctx.settings.read().unwrap_or_else(PoisonError::into_inner);
                let own = lock(&ctx.own_pace);
                Pace {
                    settings: &settings,
                    own: &own,
                    hints: hints.as_ref(),
                }
                .pictures_at_once(site)
                .clamp(1, LIMITS.image_concurrency)
            };
            {
                let mut busy = lock(&self.busy);
                if *busy < limit {
                    *busy += 1;
                    return true;
                }
            }
            tokio::select! {
                () = freed => {}
                () = stop.stopped() => return false,
            }
        }
    }

    fn leave(&self) {
        *lock(&self.busy) -= 1;
        self.freed.notify_waiters();
    }
}

struct Active {
    stop: Stop,
    site: String,
}

type Shared = Arc<Mutex<Job>>;

/// One read of a favourites folder: the view it last published (an `Arc`, so a poll copies nothing) and its stop.
struct FindRun {
    id: String,
    key: String,
    stop: Stop,
    /// `Run::hard`: also drops the page in hand.
    hard: Stop,
    words: TitleWords,
    view: Mutex<Arc<FavouritesRead>>,
    /// Its task is over and its last save is on disk.
    ended: AtomicBool,
    /// Pause everything stopped it (not the owner, not a shutdown): a listing check it was is still due.
    paused: AtomicBool,
}

impl FindRun {
    /// Stopped at once, the page in hand dropped.
    fn stop_now(&self, why: StopWhy) {
        self.stop.stop(why.clone());
        self.hard.stop(why);
    }

    fn view(&self) -> Arc<FavouritesRead> {
        lock(&self.view).clone()
    }
}

/// The reads in the order they started, the folders being started (one start per folder at a time) and each
/// folder's state as its last read left it.
#[derive(Default)]
struct Finds {
    runs: Vec<Arc<FindRun>>,
    starting: HashSet<String>,
    cache: HashMap<String, FolderState>,
    /// When each folder was last forgotten here, while its Undo may still be pressed (`FORGET_HOLD_MS`).
    forgot: HashMap<String, Instant>,
}

/// How long (ms) a forgotten folder keeps its set-aside read: a second forget in that time (a double press of Read
/// again, whose new read has only just begun) is refused rather than putting that new read over the one Undo brings
/// back. Short, as the app's own `forgetting` guard handles double clicks; tests shorten it (process-wide).
// ponytail: a time window, not the app's Undo state; an engine-side undo token if the app ever needs exactness
#[doc(hidden)]
pub static FORGET_HOLD_MS: AtomicU64 = AtomicU64::new(5000);

/// The jobs in the order they were added (or read from disk): jobs added at the same millisecond still start in
/// that order.
#[derive(Default)]
struct Jobs(Vec<(String, Shared)>);

impl Jobs {
    fn get(&self, id: &str) -> Option<&Shared> {
        self.0.iter().find(|(k, _)| k == id).map(|(_, j)| j)
    }

    fn iter(&self) -> impl Iterator<Item = (&String, &Shared)> {
        self.0.iter().map(|(k, j)| (k, j))
    }

    fn values(&self) -> impl Iterator<Item = &Shared> {
        self.0.iter().map(|(_, j)| j)
    }

    fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.iter().map(|(k, _)| k)
    }

    fn insert(&mut self, id: String, job: Shared) {
        self.remove(&id);
        self.0.push((id, job));
    }

    fn remove(&mut self, id: &str) {
        self.0.retain(|(k, _)| k != id);
    }
}

struct Inner {
    ctx: Ctx,
    /// `prefs.json`'s `downloads` as last given (`apply_prefs`), laid over the built-in settings at each read.
    prefs: Mutex<own_prefs::DownloadPrefs>,
    jar: Arc<Jar>,
    jobs: Mutex<Jobs>,
    /// Running jobs; `changed` is told whenever one starts or ends.
    active: Mutex<HashMap<String, Active>>,
    changed: Condvar,
    /// One write at a time per job.
    writers: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Jobs with a gathered save on its way.
    soon: Mutex<HashSet<String>>,
    closing: AtomicBool,
    handle: Handle,
    /// Whole pictures on their way across every job.
    pictures: Arc<tokio::sync::Semaphore>,
    finds: Mutex<Finds>,
    /// The stops of the reads the app waits on (a Test, a listing's galleries): shutdown stops them, and Pause
    /// everything the ones marked as Find reads.
    waited: Mutex<Vec<(Stop, bool)>>,
    /// `prefs.json`'s `sites`, as `remembered` last read it.
    site_prefs: Mutex<Option<Value>>,
    /// One family probe per site at a time: a second job on the site waits for the first one's answer.
    probing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Told when a read ends or a folder's start is over.
    finds_changed: Condvar,
    /// Where a found gallery already is, as of the last `refresh_known`.
    known: Mutex<Arc<Where>>,
    /// Read ids and view numbers, from the clock so they keep growing across a restart.
    find_count: AtomicU64,
    find_seq: AtomicU64,
    /// Every address saved before (the download archive).
    archive: Arc<Mutex<Archive>>,
    /// The archive's one-time import: `None` while it runs. Jobs wait for it before their first request.
    imported: tokio::sync::watch::Sender<Option<Result<(), String>>>,
    /// The subscriptions (`subscriptions.json`), saved after each change.
    subs: Mutex<Vec<Subscription>>,
    /// Subscriptions whose listing check (a Find read) is under way.
    listing_checks: Mutex<HashSet<String>>,
    /// Entries of `subscriptions.json` that couldn't be read at start, and `gallery.json` files the archive's import
    /// couldn't read: said on the Downloads screen (`start_notes`).
    subs_skipped: usize,
    import_skipped: AtomicUsize,
    /// The site definitions (built-in, the owner's files) and which are on.
    sites: RwLock<Registry>,
    /// The site plugins (ADR 0025), set by the app at open; the CLI sets none, so it never runs a plugin.
    site_hook: RwLock<Option<Arc<dyn SiteHook>>>,
    /// The history (ADR 0035): changed only through `note`, written a moment later or at shutdown.
    history: Mutex<History>,
    history_soon: AtomicBool,
    /// The session's log: every download's and read's steps, the last `log::SESSION`, in memory only (gone with the
    /// engine: a lock, a close, quit).
    log: Mutex<std::collections::VecDeque<log::Line>>,
}

/// Holds a folder's start slot; let go on drop.
struct Claim<'a> {
    inner: &'a Inner,
    key: String,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        lock(&self.inner.finds).starting.remove(&self.key);
        self.inner.finds_changed.notify_all();
    }
}

/// A second model download asked for while one runs.
pub const MODEL_RUNNING: &str = "The look-search model is already downloading";

/// A model download's progress (`Downloads::fetch_model`): bytes done of total, then its outcome.
#[derive(Default)]
pub struct ModelFetch {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub result: Mutex<Option<Result<(), String>>>,
}

/// The download engine of one open library.
pub struct Downloads {
    inner: Arc<Inner>,
    runtime: Mutex<Option<Runtime>>,
    /// A model download is running: a second one is refused, never two writers on one `.part`.
    model_running: Arc<AtomicBool>,
}

impl Downloads {
    /// Starts the engine on the app's open library: its runtime (two worker threads, `mezzotint-dl`), the settings, its
    /// own paces, the cookie jar and the jobs. Pieces left for a week are cleared, the queue starts, and the night
    /// retry is checked every minute. A sealed file that won't open (settings, cookies, a job) is an error and nothing
    /// starts.
    #[allow(clippy::too_many_lines)] // one line per piece of the engine's state, in the order `Inner` lists them
    pub fn start(lib: Arc<OpenLibrary>, env: &Env) -> Result<Arc<Downloads>, LibraryError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("mezzotint-dl")
            .enable_all()
            .build()?;
        let env_fn = |k: &str| env(k);
        // a pause or limits saved earlier hold the engine before its first request
        let own = own_prefs::read(&lib)?;
        #[cfg(feature = "test-pace")]
        let own = super::settings::yield_to_test_file(&lib, own);
        let settings = Arc::new(RwLock::new(own.over(read_settings(lib.paths(), lib.key())?)));
        // before anything is written: a segment that won't open stops the start
        let archive = Arc::new(Mutex::new(Archive::open(&lib)?));
        let own_pace = Arc::new(Mutex::new(load_own_pace(&lib)));
        let jar = Arc::new(Jar::load(&lib)?);
        let history = History::open(&lib)?;
        let net = {
            let _in = runtime.enter();
            Net::new(NetConfig {
                allow: allow_from_env(&env_fn),
                timeouts: Timeouts::default(),
                settings: settings.clone(),
                own_pace: own_pace.clone(),
                jar: jar.clone(),
                random,
            })
        }
        .map_err(|e| std::io::Error::other(e.to_string()))?;
        let (kbps, hours) = own.limits();
        net.set_rate(kbps.saturating_mul(1024));
        net.set_hours(hours);
        let (page_gap, image_gap) = own.request_gaps();
        net.set_request_gaps(page_gap, image_gap);
        net.set_paused(own.pause_all);
        let (mut subs, subs_skipped) = watch::load(&lib)?;
        let (now, window) = (
            ZonedDateTime::now(),
            settings.read().unwrap_or_else(PoisonError::into_inner).auto_retry,
        );
        // a night-only check missed while the app was closed waits for tonight, and one a lock cut off stays at night
        watch::at_start(&now, &mut subs, &window);
        let mut loaded = load_jobs(&lib)?;
        watch::hold_night_checks(&now, &subs, &mut loaded, &window);
        let jobs = Jobs(
            loaded
                .into_iter()
                .map(|j| (j.id.clone(), Arc::new(Mutex::new(j))))
                .collect(),
        );
        purge_partials(&lib);
        let lib_for_sites = lib.clone();
        let inner = Arc::new(Inner {
            ctx: Ctx {
                lib,
                net,
                settings,
                own_pace,
                streaks: Mutex::default(),
                smallest: Mutex::new(own.smallest),
            },
            prefs: Mutex::new(own),
            jar,
            jobs: Mutex::new(jobs),
            active: Mutex::default(),
            changed: Condvar::new(),
            writers: Mutex::default(),
            soon: Mutex::default(),
            closing: AtomicBool::new(false),
            handle: runtime.handle().clone(),
            pictures: Arc::new(tokio::sync::Semaphore::new(
                PICTURES_AT_ONCE.load(Ordering::Relaxed).max(1),
            )),
            finds: Mutex::default(),
            waited: Mutex::default(),
            site_prefs: Mutex::default(),
            probing: Mutex::default(),
            finds_changed: Condvar::new(),
            known: Mutex::default(),
            find_count: AtomicU64::new(clock_ms()),
            find_seq: AtomicU64::new(clock_ms()),
            archive,
            imported: tokio::sync::watch::Sender::new(None),
            subs: Mutex::new(subs),
            listing_checks: Mutex::default(),
            subs_skipped,
            import_skipped: AtomicUsize::new(0),
            sites: RwLock::new(sites::load(&lib_for_sites)),
            site_hook: RwLock::new(None),
            history: Mutex::new(history),
            history_soon: AtomicBool::new(false),
            log: Mutex::default(),
        });
        // reads gallery.json files only, so it takes seconds even on a big library; jobs wait for it
        let me = inner.clone();
        runtime.spawn_blocking(move || {
            let done = lock(&me.archive)
                .import_until(&me.ctx.lib, &me.closing)
                .map(|r| me.import_skipped.store(r.skipped, Ordering::SeqCst))
                .map_err(|e| e.to_string());
            me.imported.send_replace(Some(done));
        });
        inner.run_queue();
        let ticker = inner.clone();
        runtime.spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(60));
            every.tick().await;
            loop {
                every.tick().await;
                let me = ticker.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let now = ZonedDateTime::now();
                    me.auto_retry_due(&now);
                    me.watch_due(&now);
                })
                .await;
            }
        });
        Ok(Arc::new(Downloads {
            inner,
            runtime: Mutex::new(Some(runtime)),
            model_running: Arc::new(AtomicBool::new(false)),
        }))
    }

    /// `queueDownloads` + `addJobs`: one job per address. An address already in the list (or the same gallery at
    /// another of its addresses) is picked up again: its failed pictures are tried again, saved ones kept. A new
    /// address already in the library goes into that gallery, seeded from its `gallery.json`.
    pub fn add(&self, urls: &[String]) -> Vec<Added> {
        self.add_with(urls, AddOptions::default())
    }

    /// `add`, with options. `ignore_archive` on a download already listed sets it there too, and its pictures the
    /// archive kept back are tried again.
    #[allow(clippy::needless_pass_by_value)] // built inline by every caller, as before `refetch` made it not Copy
    pub fn add_with(&self, urls: &[String], o: AddOptions) -> Vec<Added> {
        // an engine on its way out: a job written now would be one the next engine never hears of
        if self.inner.closing.load(Ordering::SeqCst) {
            return urls.iter().map(|_| Err(CLOSING.into())).collect();
        }
        let out = urls.iter().map(|u| self.inner.add_one(u.trim(), &o, None)).collect();
        self.inner.refresh_known();
        self.inner.run_queue();
        out
    }

    /// One job per source of `gallery` into the same gallery: what is there is settled from gallery.json, what was
    /// set aside stays away (the archive), failed and waiting pictures are tried again, and pictures gallery.json
    /// records whose file is gone with no `.deleted` copy are fetched again. Refused while the gallery is in use, in
    /// the Trash, or has no source. How many downloads started and lost pictures they fetch (the notice says both:
    /// a picture purged before tombstones existed looks lost too). Reads the library: off the UI thread.
    pub fn repair(&self, gallery: &str) -> Result<Repaired, String> {
        if self.inner.closing.load(Ordering::SeqCst) {
            return Err(CLOSING_TRY.into());
        }
        let lib = &self.inner.ctx.lib;
        if self.repair_busy(gallery) {
            return Err(REPAIR_IN_USE.into());
        }
        if lib.gallery_in_trash(gallery) || !lib.paths().images_dir.join(gallery).is_dir() {
            return Err(REPAIR_IN_TRASH.into());
        }
        let meta = read_meta(lib.paths(), lib.key(), gallery).map_err(|e| e.to_string())?;
        let sources: Vec<String> = meta
            .sources
            .iter()
            .filter_map(|s| s.get("url").and_then(Value::as_str))
            .filter(|u| downloadable(u).is_ok())
            .map(String::from)
            .collect();
        if sources.is_empty() {
            return Err(REPAIR_NO_SOURCE.into());
        }
        if self.repair_busy_for(gallery, &sources) {
            return Err(REPAIR_IN_USE.into());
        }
        // recorded, but neither there nor set aside nor purged: lost (removed by hand, a failed disk), so fetched
        // past the archive. A `.deleted` copy or a purge's tombstone is the owner's choice and stays away.
        let purged = lib.purged(gallery);
        let lost = |f: &serde_json::Map<String, Value>| match f.get("file").and_then(Value::as_str) {
            Some(file) => lost_on_disk(lib, gallery, file, purged.as_ref()),
            // a rebuild's record (ADR 0031): an address with no picture yet, never fetched into this gallery
            None => true,
        };
        let srcs = meta
            .files
            .iter()
            .filter(|f| lost(f))
            .filter_map(|f| f.get("src").and_then(Value::as_str));
        let o = AddOptions {
            ignore_archive: false,
            refetch: archive_ids(srcs).into_iter().collect(),
        };
        let mut started = 0;
        let mut refused = None;
        for url in &sources {
            match self.inner.add_one(url, &o, Some(gallery)) {
                Ok(_) => started += 1,
                Err(e) => refused = Some(e),
            }
        }
        self.inner.refresh_known();
        self.inner.run_queue();
        match refused {
            Some(e) if started == 0 => Err(e),
            _ => Ok(Repaired {
                downloads: started,
                lost: o.refetch.len(),
            }),
        }
    }

    /// Stops every download writing to these galleries and waits (at most `wait`) for each to let go: an Undo of
    /// galleries just added (a rebuild's, whose Repairs were queued at once) sets them aside, which a download
    /// writing to them would refuse. Returns whether all let go in time.
    pub fn stop_galleries(&self, names: &[String], wait: std::time::Duration) -> bool {
        let writing = |j: &Job| j.name.as_ref().is_some_and(|n| names.contains(n)) && in_use(j);
        let ids: Vec<String> = lock(&self.inner.jobs)
            .iter()
            .filter(|(_, j)| writing(&lock(j)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            self.inner.act(id, Action::Stop);
        }
        let until = std::time::Instant::now() + wait;
        loop {
            if !names.iter().any(|n| self.repair_busy(n)) {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// Why Repair can't start for `gallery` now, from memory only (the menu row asks as it draws): a download
    /// writing to it, queued or waiting on a check or a yes.
    #[must_use]
    pub fn repair_busy(&self, gallery: &str) -> bool {
        lock(&self.inner.jobs).values().any(|j| {
            let j = lock(j);
            j.name.as_deref() == Some(gallery) && in_use(&j)
        })
    }

    /// `repair_busy`, or a download of one of `sources` in use whose folder isn't chosen yet (it would pick this
    /// gallery by its source).
    fn repair_busy_for(&self, gallery: &str, sources: &[String]) -> bool {
        self.repair_busy(gallery)
            || lock(&self.inner.jobs).values().any(|j| {
                let j = lock(j);
                j.name.is_none() && in_use(&j) && sources.iter().any(|u| *u == j.url || same_gallery(&j.url, u))
            })
    }

    /// `startFavourites`: starts reading a favourites folder or organizer in the background, or answers the read of
    /// it already running (or one the site stopped with a check, unless `carry_on` or `retry`). It reads disk, so
    /// the app calls it off the UI thread.
    pub fn find(&self, url: &str, how: FindHow) -> Result<Arc<FavouritesRead>, String> {
        self.inner.find(url.trim(), how)
    }

    /// A read as it last published itself: memory only. `None` when it is gone (a restart, or dropped).
    #[must_use]
    pub fn find_view(&self, id: &str) -> Option<Arc<FavouritesRead>> {
        self.inner.find_run(id).map(|r| r.view())
    }

    /// `cancelFavourites`: stops a running read. What was read stays, on disk too. `false` when it isn't running.
    pub fn find_stop(&self, id: &str) -> bool {
        match self.inner.find_run(id) {
            // a read whose last view is out has nothing left to stop, though its task may still be saving
            Some(r) if !r.ended.load(Ordering::SeqCst) && !r.view().finished => {
                r.stop_now(StopWhy::Stop);
                true
            }
            _ => false,
        }
    }

    /// `forgetFavourites`: what was read of the folder is set aside (`.forgotten`) for Undo. A read of it is stopped
    /// first and its last save waited for. `false` when nothing was there.
    pub fn forget_folder(&self, url: &str) -> bool {
        self.inner.forget_or_restore(url.trim(), true)
    }

    /// `restoreFavourites`: Undo of Forget. A read started since is stopped first, so its saves don't land on what
    /// comes back.
    pub fn restore_folder(&self, url: &str) -> bool {
        self.inner.forget_or_restore(url.trim(), false)
    }

    /// A folder read before, as saved, without reading it: its galleries labelled like `refresh_known` (where they
    /// are now, skipped under Settings' words now), `finished`, and no read started or request made. `None` when
    /// nothing of it is saved. Reads disk: off the UI thread.
    pub fn folder_view(&self, url: &str) -> Result<Option<FavouritesRead>, LibraryError> {
        self.inner.folder_view(url.trim())
    }

    /// `favouriteFolders`: the folders read before, newest first. Reads disk: off the UI thread.
    pub fn folders(&self) -> Result<Vec<FolderSummary>, LibraryError> {
        list_folders(&self.inner.ctx.lib)
    }

    /// Where found galleries already are, worked out again from the library's index and the download list, and
    /// each read's view published again with it. The app calls it after it reloads the galleries.
    pub fn refresh_known(&self) {
        self.inner.refresh_known();
    }

    /// `jobAction`. `false` when there is no such job, or the engine is shutting down.
    pub fn act(&self, id: &str, a: Action) -> bool {
        self.inner.act(id, a)
    }

    /// **Retry all**: each download's Retry for every one with something to try again (`retryable`), on the same
    /// queue, lanes and pace as one Retry. Downloads waiting on their site's check are left for the owner to get past
    /// it. Writes job files: off the UI thread.
    pub fn retry_all(&self) -> RetriedAll {
        let mut out = RetriedAll::default();
        for s in self.snapshot() {
            if s.status == JobStatus::Failed && s.bot_check.is_some() {
                out.held += 1;
            } else if super::job::retryable(&s) && self.act(&s.id, Action::Retry) {
                out.retried += 1;
            }
        }
        out
    }

    /// The free space (MB) the engine keeps on the library's disk: a picture isn't saved under it.
    #[must_use]
    pub fn min_free_mb(&self) -> u64 {
        self.inner.settings().min_free_mb
    }

    /// Settings › Sign-ins: each site in the cookie jar, its cookie count and soonest expiry. In memory only, and
    /// never a cookie's name or value.
    #[must_use]
    pub fn sign_ins(&self) -> Vec<super::cookies::SignIn> {
        self.inner.jar.sign_ins()
    }

    /// **Import cookies.txt…**: the file's cookies into the jar, each under its own site, then the jar written
    /// (`cookies.json`, 0600, sealed with a key). Reads and writes: off the UI thread. The error is plain words with
    /// nothing of the file in it.
    pub fn import_cookies(&self, path: &Path, now_ms: u64) -> Result<super::cookies::Imported, String> {
        let (cookies, ignored) = super::cookies::read_cookies_txt(path, now_ms).map_err(|e| e.to_string())?;
        let mut got = self.inner.jar.import(cookies, now_ms);
        got.ignored += ignored;
        if got.cookies == 0 {
            return Err(super::cookies::ImportError::Empty.to_string());
        }
        self.inner
            .jar
            .save(&self.inner.ctx.lib)
            .map_err(|e| format!("Couldn't save the sign-ins: {e}"))?;
        Ok(got)
    }

    /// **Forget**: every cookie of `site` out of the jar, then the jar written. Off the UI thread.
    pub fn forget_sign_in(&self, site: &str) -> Result<(), String> {
        self.inner.jar.forget(site);
        self.inner
            .jar
            .save(&self.inner.ctx.lib)
            .map_err(|e| format!("Couldn't save the sign-ins: {e}"))
    }

    /// How many cookies in the jar have expired, and across how many sites. In memory: no disk read.
    #[must_use]
    pub fn expired_sign_ins(&self, now_ms: u64) -> (usize, usize) {
        self.inner.jar.expired(now_ms)
    }

    /// **Forget all expired**: every expired cookie out of the jar, then the jar written. Off the UI thread.
    pub fn forget_expired_sign_ins(&self, now_ms: u64) -> Result<(usize, usize), String> {
        let gone = self.inner.jar.forget_expired(now_ms);
        self.inner
            .jar
            .save(&self.inner.ctx.lib)
            .map_err(|e| format!("Couldn't save the sign-ins: {e}"))?;
        Ok(gone)
    }

    /// What the screen shows, newest first. An in-memory copy: no file, index or network is read.
    #[must_use]
    pub fn snapshot(&self) -> Vec<JobSummary> {
        let jobs: Vec<Arc<Mutex<Job>>> = lock(&self.inner.jobs).values().cloned().collect();
        let mut out: Vec<(String, JobSummary)> = jobs
            .iter()
            .map(|j| {
                let j = lock(j);
                (j.created_at.clone(), summarize(&j))
            })
            .collect();
        out.sort_by(|a, b| b.0.cmp(&a.0));
        out.into_iter().map(|(_, s)| s).collect()
    }

    /// Which of `urls` look like a gallery Mezzotint can read: a site definition (or families to probe) claims it for
    /// a gallery, or its path matches the owner's gallery pattern for the page reader. Pasted addresses come ticked
    /// when recognised. Reads prefs.json once: off the UI thread.
    #[must_use]
    pub fn recognised(&self, urls: &[String]) -> Vec<bool> {
        let pattern = sites::gallery_re(&self.inner.ctx.lib);
        urls.iter()
            .map(|u| match self.inner.resolve(u) {
                // a gallery definition
                Resolved::Def(d) => d.listing.is_none(),
                Resolved::Probe(c) => !c.is_empty(),
                Resolved::Plugin(_) => true,
                Resolved::Scraper => {
                    url::Url::parse(u).is_ok_and(|p| pattern.as_ref().is_some_and(|re| re.is_match(p.path())))
                }
            })
            .collect()
    }

    /// The speed limit (KB/s, 1024 bytes each; 0 for none) and the download hours (`from`, `to`; `None` or
    /// `from == to` for always), live: they only ever slow or hold the engine's own requests, never a site's pace,
    /// robots.txt or Retry-After. The owner's own reads (Find, a Test) aren't held to the hours.
    pub fn set_limits(&self, max_kbps: u64, hours: Option<(u32, u32)>) {
        self.inner.ctx.net.set_rate(max_kbps.saturating_mul(1024));
        self.inner.ctx.net.set_hours(hours);
    }

    /// The owner's requests a minute as the shortest gaps (ms) between two page and two picture requests to one
    /// server, 0 for none, live (`DownloadPrefs::request_gaps`). Like the speed limit they apply to every request
    /// (Find, a Test, a probe too) and only ever slow one down, never past a site's pace, Crawl-delay or Retry-After.
    pub fn set_request_gaps(&self, page_ms: u64, image_ms: u64) {
        self.inner.ctx.net.set_request_gaps(page_ms, image_ms);
    }

    /// The settings the engine runs with now: the built-in ones with Settings › Downloads' laid over.
    #[must_use]
    pub fn settings(&self) -> DownloadSettings {
        self.inner.settings()
    }

    /// The smallest picture the engine downloads now (`apply_prefs`).
    #[must_use]
    pub fn smallest(&self) -> own_prefs::Smallest {
        self.inner.ctx.smallest()
    }

    /// The speed limit `set_limits` gave: bytes per second, 0 for none.
    #[must_use]
    pub fn rate(&self) -> u64 {
        self.inner.ctx.net.rate()
    }

    /// What `set_request_gaps` gave: pages, then pictures (ms, 0 for none).
    #[must_use]
    pub fn request_gaps(&self) -> (u64, u64) {
        self.inner.ctx.net.request_gaps()
    }

    /// The night window automatic retries run in (`AutoRetry`), `None` when they aren't held to it.
    /// Settings says so when the download hours never meet it. In memory: fine on the UI thread.
    #[must_use]
    pub fn retry_window(&self) -> Option<(u32, u32)> {
        let r = self.inner.settings().auto_retry;
        (r.mode == RetryMode::Night).then_some((r.from, r.to))
    }

    /// Outside the download hours now: queued and running downloads wait ("Waiting for download hours").
    #[must_use]
    pub fn outside_hours(&self) -> bool {
        self.inner.ctx.net.outside_hours()
    }

    /// Pause everything (ADR 0022), live, in memory (the window saves it as `downloads.pauseAll`). On: downloads and
    /// subscription checks are held (a picture already coming finishes; no request starts after), every Find read is
    /// stopped and new ones are refused (`PAUSED`), due checks and night retries wait. Off: what was held goes on,
    /// and what fell due meanwhile starts at the next minute's tick. A held check is no failure.
    pub fn set_paused_all(&self, on: bool) {
        let inner = &self.inner;
        // the flag first: a read listed after the sweep below sees it and is refused
        inner.ctx.net.set_paused(on);
        if !on {
            return;
        }
        let reads: Vec<Arc<FindRun>> = lock(&inner.finds).runs.clone();
        for r in reads {
            // one the owner stopped already stays the owner's
            if !r.ended.load(Ordering::SeqCst) && !r.view().finished && !r.stop.is_stopped() {
                r.paused.store(true, Ordering::SeqCst);
                r.stop_now(StopWhy::Stop);
            }
        }
        for (s, find) in lock(&inner.waited).iter() {
            if *find {
                s.stop(StopWhy::Stop);
            }
        }
    }

    #[must_use]
    pub fn paused_all(&self) -> bool {
        self.inner.ctx.net.paused()
    }

    /// `prefs.json`'s `downloads` (`own_prefs`) given to the running engine at once: the limits, the requests a
    /// minute, the smallest picture, Pause everything and the rest of Settings › Downloads (`DownloadPrefs::over`).
    /// A job already running keeps the gallery counts it started under; the queue looks again now.
    pub fn apply_prefs(&self, p: &own_prefs::DownloadPrefs) {
        #[cfg(feature = "test-pace")]
        let p = &super::settings::yield_to_test_file(&self.inner.ctx.lib, p.clone());
        *lock(&self.inner.ctx.smallest) = p.smallest;
        *lock(&self.inner.prefs) = p.clone();
        let counts = |s: &DownloadSettings| (s.galleries_at_once, s.galleries_per_site);
        let was = counts(&self.inner.settings());
        // a test build's overlay file that won't read keeps the settings as they were
        let more = self.inner.fresh_settings().is_ok_and(|s| counts(&s) != was);
        let (kbps, hours) = p.limits();
        self.set_limits(kbps, hours);
        let (page_gap, image_gap) = p.request_gaps();
        self.set_request_gaps(page_gap, image_gap);
        self.set_paused_all(p.pause_all);
        if more {
            // galleries waiting for a free place may start now
            self.inner.run_queue();
        }
    }

    /// A copy of one job as it is now.
    #[must_use]
    pub fn job(&self, id: &str) -> Option<Job> {
        self.inner.job(id).map(|j| lock(&j).clone())
    }

    /// A job's pictures that didn't arrive, as its Details lists them (`job::failed_pictures`), and how many in
    /// all; none for a job that is gone.
    #[must_use]
    pub fn failed_pictures(&self, id: &str) -> (Vec<FailedPicture>, usize) {
        self.inner.job(id).map_or_default(|j| failed_pictures(&lock(&j)))
    }

    /// Folder names of galleries a job or a watch check is writing to now or will on its own (queued, running, a
    /// check under way, waiting on a bot check or a confirm): the window refuses to set those aside.
    #[must_use]
    pub fn galleries_in_use(&self) -> HashSet<String> {
        lock(&self.inner.jobs)
            .values()
            .filter_map(|j| writing_to(&lock(j)).map(String::from))
            .collect()
    }

    /// After galleries were set aside: their downloads lose any automatic retry, so none writes into a folder that
    /// moved (a resume by hand is refused while the gallery is in the Trash). Writes job files: off the UI thread.
    pub fn galleries_set_aside(&self, names: &[String]) {
        let jobs: Vec<(String, Arc<Mutex<Job>>)> = lock(&self.inner.jobs)
            .iter()
            .map(|(id, j)| (id.clone(), j.clone()))
            .collect();
        for (id, job) in jobs {
            let cleared = {
                let mut j = lock(&job);
                let theirs = j.name.as_ref().is_some_and(|n| names.contains(n));
                theirs && j.retry_at.take().is_some()
            };
            if cleared {
                self.inner.save_now(&id);
            }
        }
    }

    /// Waits until nothing runs and nothing that could run is queued (`whenIdle`); `false` on timeout.
    #[must_use]
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut active = lock(&self.inner.active);
        loop {
            if !self.inner.busy(&active) {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            active = self
                .inner
                .changed
                .wait_timeout(active, left.min(Duration::from_millis(50)))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// `autoRetryDue`: unfinished downloads that are due run again (each counts as one of `maxTries`); a night
    /// missed while the app was closed moves to tonight.
    pub fn auto_retry_due(&self, now: &ZonedDateTime) {
        self.inner.auto_retry_due(now);
    }

    /// Watches an address: adds its subscription, or changes the one already there. The first check is the next
    /// tick's (its `next_at` is now); nothing is fetched here. `every_hours` is taken as one of `CHOICES_HOURS`.
    /// Reads disk: off the UI thread.
    pub fn watch(&self, url: &str, every_hours: u32, night_only: bool) -> Result<String, String> {
        self.inner.watch(url.trim(), every_hours, night_only, false)
    }

    /// Watches any page as a listing of galleries (the owner says it is one, as with Find its galleries): its site's
    /// own `[listing]` reads it, else the links that match the owner's gallery pattern.
    pub fn watch_listing(&self, url: &str, every_hours: u32, night_only: bool) -> Result<String, String> {
        self.inner.watch(url.trim(), every_hours, night_only, true)
    }

    /// Puts back a subscription just removed (Remove's Undo), as it was: its schedule, failures and last check
    /// stay, so it isn't checked at once. One already there for the address is left as it is.
    pub fn watch_restore(&self, sub: Subscription) -> Result<String, String> {
        self.inner.watch_restore(sub)
    }

    /// The subscriptions: an in-memory copy.
    #[must_use]
    pub fn watches(&self) -> Vec<Subscription> {
        lock(&self.inner.subs).clone()
    }

    /// The night window night-only subscriptions keep to (`AutoRetry::from`/`to`, hours): memory only.
    #[must_use]
    pub fn night_window(&self) -> (u32, u32) {
        let r = self.inner.settings().auto_retry;
        (r.from, r.to)
    }

    /// Changes one subscription; `false` when there is none, or the engine is shutting down.
    pub fn watch_act(&self, id: &str, a: WatchAction) -> bool {
        self.inner.watch_act(id, a)
    }

    /// What couldn't be read at start and was left out, in plain words (none when everything read).
    #[must_use]
    pub fn start_notes(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.inner.subs_skipped > 0 {
            out.push(format!(
                "{} in subscriptions.json couldn't be read and left out",
                plural(self.inner.subs_skipped, "subscription was", "subscriptions were")
            ));
        }
        let n = self.inner.import_skipped.load(Ordering::SeqCst);
        if n > 0 {
            out.push(format!(
                "{} couldn't be read for the download archive: pictures deleted from those galleries may be fetched again",
                plural(n, "gallery.json file", "gallery.json files")
            ));
        }
        out
    }

    /// Reads the site definitions again (the owner's folder, the on/off state); the problems of
    /// files that didn't load. Reads disk: off the UI thread.
    pub fn reload_sites(&self) -> Vec<DefError> {
        self.inner.reload_sites()
    }

    /// The site plugins (ADR 0025): the app sets its plugin host's at open and `None` when it lets go of it (lock,
    /// close). Their sites take their place in `resolve` at once. The CLI never sets one. Reads `plugins.json`
    /// through the hook: off the UI thread.
    pub fn set_site_hook(&self, hook: Option<Arc<dyn SiteHook>>) {
        let sites = hook.as_ref().map_or_else(Vec::new, |h| h.sites());
        *self.inner.site_hook.write().unwrap_or_else(PoisonError::into_inner) = hook;
        self.inner
            .sites
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .set_plugin_sites(sites);
    }

    /// The Sites list. Reads `prefs.json`: off the UI thread.
    #[must_use]
    pub fn sites(&self) -> SitesView {
        sites::view(&read(&self.inner.sites), &self.inner.ctx.lib)
    }

    /// Each site downloaded from, how it went lately (`site-health.json`; one that won't open is none). Reads the
    /// library: off the UI thread.
    #[must_use]
    pub fn site_health(&self) -> Vec<health::SiteHealth> {
        health::health(&self.inner.ctx.lib).unwrap_or_default()
    }

    /// Switches a definition on or off (`prefs.json` `siteDefinitions.off`) and reads the definitions again. Writes:
    /// off the UI thread.
    pub fn set_site_on(&self, id: &str, on: bool) -> Result<(), String> {
        sites::set_on(&self.inner.ctx.lib, id, on).map_err(|e| e.to_string())?;
        // the registry holds the off set, so it is read again for the switch to take effect
        self.inner.reload_sites();
        Ok(())
    }

    /// Save the source's tags for `site` (a `site_of` key, as the health rows name it): its downloads' ends add the
    /// tags its definition reads to the gallery. Writes: off the UI thread.
    pub fn set_source_tags(&self, site: &str, on: bool) -> Result<(), String> {
        sites::set_source_tags(&self.inner.ctx.lib, site, on).map_err(|e| e.to_string())?;
        self.inner.forget_site_prefs();
        Ok(())
    }

    /// The sites with Save the source's tags on. Reads the library: off the UI thread.
    #[must_use]
    pub fn source_tag_sites(&self) -> HashSet<String> {
        let all = sites::site_prefs(&self.inner.ctx.lib);
        all.as_object()
            .into_iter()
            .flatten()
            .filter(|(site, _)| sites::remembered_in(&all, site).source_tags)
            .map(|(site, _)| site.clone())
            .collect()
    }

    /// Assigns definition `id` to the site of `address` (a host, or any address on it), or clears it with `None`;
    /// the site, as `prefs.json` keys it. The engine's copy of the sites' remembered state is dropped, so the next
    /// add reads it again. Writes: off the UI thread.
    pub fn assign_site(&self, address: &str, id: Option<&str>) -> Result<String, String> {
        if id == Some(sites::GENERIC_LISTING) {
            return Err(
                "The listing page reader is used only by Find its galleries and Watch this page, never for a site"
                    .into(),
            );
        }
        let a = address.trim();
        let url = if a.contains("://") {
            a.to_string()
        } else {
            format!("https://{a}")
        };
        let s = site_of(&url)
            .ok()
            .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
            .ok_or_else(|| "That isn't a site's address".to_string())?;
        let assigned = sites::assign(&self.inner.ctx.lib, &s, id).map_err(|e| e.to_string());
        self.inner.forget_site_prefs();
        assigned?;
        Ok(s)
    }

    /// `<own>/sites/`, where the owner's definitions go: made when missing, inside the own folder only (never its
    /// parents). Mezzotint writes a definition there only from the editor or an import (`save_site`).
    pub fn sites_folder(&self) -> Result<PathBuf, String> {
        let dir = self.inner.ctx.lib.paths().own_dir.join(sites::USER_DIR);
        match std::fs::create_dir(&dir) {
            Ok(()) => Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && dir.is_dir() => Ok(dir),
            Err(e) => Err(format!("The sites folder couldn't be made: {e}")),
        }
    }

    /// The library is encrypted (a key is loaded): the Sites section says definitions aren't.
    #[must_use]
    pub fn encrypted(&self) -> bool {
        self.inner.ctx.lib.key_state() == crate::key::KeyState::Ok
    }

    /// Tests the definition that reads `url`: at most three page requests (a probe if needed, the first list page,
    /// one `[post]` page), never a picture or thumbnail. Blocks: the app calls it on the background, never on the
    /// engine's own threads.
    pub fn test_site(&self, url: &str) -> Result<SiteTest, String> {
        let url = url.trim().to_string();
        self.waited_read(false, async move |inner, stop| inner.test_site(&url, &stop).await)
    }

    /// Tests definition text the editor holds against `url`. `fetch` false: the walk reads only `pages` (no
    /// request); true: the Test's budget through `Net`, pages kept. Errors in the text come back as the validator
    /// gives them (the definition's own id, when a file already has it, is no clash). Blocks, as `test_site`.
    pub fn test_text(&self, text: &str, url: &str, pages: &TestPages, fetch: bool) -> Result<SiteTest, Vec<DefError>> {
        let def = edit::check_with(text, Source::User("this definition".into()), |d| {
            read(&self.inner.sites)
                .defs()
                .iter()
                // an owner's file of the same id is the one being edited; a built-in's id is still a clash
                .filter(|o| !(o.id == d.id && matches!(o.source, Source::User(_))))
                .map(|o| o.id.clone())
                .collect()
        })?;
        let (url, kept) = (url.trim().to_string(), pages.copy(url.trim()));
        let got = self.waited_read(false, async move |inner, stop| {
            Ok(inner.test_text(def, &url, kept, fetch, &stop).await)
        });
        Ok(match got {
            Ok((t, seen)) => {
                pages.keep(seen);
                t
            }
            Err(e) => SiteTest {
                problem: Some(e),
                ..SiteTest::default()
            },
        })
    }

    /// Saves definition text as `<own>/sites/<id>.toml` (`edit::save`: plain, atomic, never through a link, over
    /// an existing file only when it is `replacing`), then reads the definitions again. Writes: off the UI thread.
    pub fn save_site(&self, text: &str, replacing: Option<&Path>) -> Result<PathBuf, String> {
        let dir = self.sites_folder()?;
        let def = edit::check_with(text, Source::User("this definition".into()), |d| {
            read(&self.inner.sites)
                .defs()
                .iter()
                // the file being replaced is no clash, whatever id it had
                .filter(|o| !(o.id == d.id && replacing.is_some_and(|r| o.source == Source::User(r.to_path_buf()))))
                .map(|o| o.id.clone())
                .collect()
        })
        .map_err(|e| e.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"))?;
        let path = edit::save(&dir, text, &def.id, replacing)?;
        self.inner.reload_sites();
        Ok(path)
    }

    /// Deletes the owner's definition `id` (its file, for good), then reads the definitions again. A site it was used for
    /// goes back to whatever reads it by itself, unless a built-in of that id takes its place. Writes: off the UI thread.
    pub fn remove_site(&self, id: &str) -> Result<(), String> {
        let Some(Source::User(path)) = read(&self.inner.sites).get(id).map(|d| d.source.clone()) else {
            return Err(format!("No definition of yours is called {id}"));
        };
        let used: Vec<String> = self
            .sites()
            .defs
            .into_iter()
            .filter(|d| d.id == id)
            .flat_map(|d| d.assigned)
            .collect();
        edit::remove(&self.sites_folder()?, &path)?;
        self.inner.reload_sites();
        if read(&self.inner.sites).get(id).is_none() {
            for site in used {
                self.assign_site(&site, None)?;
            }
        }
        Ok(())
    }

    /// Forgets how every site's downloads went (`health::clear`). Writes: off the UI thread.
    pub fn clear_site_health(&self) -> Result<(), LibraryError> {
        health::clear(&self.inner.ctx.lib)
    }

    /// Forgets every picture saved before (`Archive::clear`): those deleted since can be fetched again. Waits for the
    /// archive's import and writes: off the UI thread.
    pub fn clear_archive(&self) -> Result<(), LibraryError> {
        lock(&self.inner.archive).clear()
    }

    /// A definition's text for the editor, and the owner's file it came from: the file's text read again, or a
    /// built-in's embedded text (no file: Save makes a copy). Reads disk: off the UI thread.
    pub fn site_text(&self, id: &str) -> Result<(String, Option<PathBuf>), String> {
        let source = read(&self.inner.sites).get(id).map(|d| d.source.clone());
        match source {
            Some(Source::User(path)) => sites::read_text(&path)
                .map(|t| (t, Some(path.clone())))
                .map_err(|m| format!("{}: {m}", path.file_name().unwrap_or_default().to_string_lossy())),
            Some(Source::Builtin) => sites::builtin_text(id)
                .map(|t| (t.to_string(), None))
                .ok_or_else(|| format!("No built-in definition is called {id}")),
            None => Err(format!("No definition is called {id}")),
        }
    }

    /// A definition file to import, read once: its preview and the text Add would save. Reads the file only (no
    /// address, nothing written). Off the UI thread.
    pub fn preview_site(&self, path: &Path) -> Result<(edit::Preview, String), String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let text = sites::read_text(path).map_err(|m| format!("{name}: {m}"))?;
        let dir = self.inner.ctx.lib.paths().own_dir.join(sites::USER_DIR);
        let preview = edit::preview_text(path, &text, &read(&self.inner.sites), &dir);
        Ok((preview, text))
    }

    /// Whether Find its galleries can read `url` as a list: a favourites folder or organizer, an address a site
    /// definition's `[listing]` claims, or any web address while the generic listing definition is on. Asks
    /// nothing of the network; it reads what the engine remembers of the site, so off the UI thread.
    #[must_use]
    pub fn lists(&self, url: &str) -> bool {
        let url = url.trim();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return false;
        }
        list_page_of(url).is_some()
            || self.inner.site_listing(url).is_some()
            || self.inner.plugin_read(url).is_some()
            || read(&self.inner.sites).on(sites::GENERIC_LISTING).is_some()
    }

    /// A listing's gallery addresses, by its definition's `[listing]`: pages only. Blocks, as `test_site`.
    pub fn read_listing(&self, url: &str) -> Result<Vec<String>, String> {
        let url = url.trim().to_string();
        let kind = history::Kind::List;
        let now = clock_ms();
        self.inner.note(|h| h.record(kind, &url, None, Outcome::Queued, now));
        let u = url.clone();
        let id = format!("listing-{now}");
        // Find its galleries on a listing: a Find read, which Pause everything stops and refuses
        let got = self.waited_read(true, async move |inner, stop| {
            Ok(inner
                .read_listing(&id, &u, &stop, None)
                .await
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|(u, _)| u)
                .collect::<Vec<String>>())
        });
        let o = match &got {
            Ok(found) => Outcome::Found {
                galleries: u32::try_from(found.len()).unwrap_or(u32::MAX),
            },
            Err(why) => Outcome::Failed { why: why.clone() },
        };
        self.inner.note(|h| h.settle(kind, &url, None, o));
        got
    }

    /// Runs a read the caller waits for as a task on the engine's runtime, its stop known to `shutdown`: a lock ends
    /// it promptly, and the task (with its hold on the library) is gone once the runtime is, never left running
    /// against a runtime shut down. `find`: a Find read, stopped and refused while everything is paused.
    fn waited_read<T, F>(&self, find: bool, read: impl FnOnce(Arc<Inner>, Stop) -> F) -> Result<T, String>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, String>> + Send + 'static,
    {
        self.waited_read_under(&Stop::new(), find, read)
    }

    /// `waited_read` under the caller's stop signal (which also says whether it waits for a pause or the hours).
    fn waited_read_under<T, F>(
        &self,
        stop: &Stop,
        find: bool,
        read: impl FnOnce(Arc<Inner>, Stop) -> F,
    ) -> Result<T, String>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, String>> + Send + 'static,
    {
        {
            let mut waited = lock(&self.inner.waited);
            // shutdown sets `closing` before it stops the reads listed here: one listed after that never starts
            if self.inner.closing.load(Ordering::SeqCst) {
                return Err(CLOSING_TRY.into());
            }
            // `set_paused_all` sets the flag before it stops the reads listed here
            if find && self.paused_all() {
                return Err(PAUSED.into());
            }
            waited.push((stop.clone(), find));
        }
        let task = self.inner.handle.spawn(read(self.inner.clone(), stop.clone()));
        let got = self.inner.handle.block_on(task);
        lock(&self.inner.waited).retain(|(s, _)| !s.same(stop));
        match got {
            Ok(r) if !stop.is_stopped() => r,
            _ if find && self.paused_all() => Err(PAUSED.into()),
            _ => Err(CLOSING_TRY.into()),
        }
    }

    /// A plugin's `net.get` (ADR 0025): `Net::plugin_get` on the engine's runtime, so it shares every lane, gap,
    /// robots.txt rule and the speed limit with downloads. `stop` is the caller's: a download job's
    /// (`Stop::held_to_hours`) waits for the hours and a pause, a picture action's (`Stop::held_to_pause`) for a pause
    /// only; either way it ends after `deadline` (the plugin's call deadline), and a lock or quit stops it. Blocks:
    /// never on the UI thread or the engine's own threads.
    pub fn plugin_get(
        &self,
        url: &str,
        hosts: &HostGrants,
        json: bool,
        stop: &Stop,
        deadline: Duration,
    ) -> Result<PluginPage, PluginNetError> {
        let (url, hosts) = (url.to_string(), hosts.clone());
        self.waited_read_under(stop, false, async move |inner, stop| {
            let get = inner.ctx.net.plugin_get(&url, &hosts, json, &stop);
            Ok(tokio::time::timeout(deadline, get)
                .await
                .unwrap_or(Err(PluginNetError::Stopped)))
        })
        .unwrap_or(Err(PluginNetError::Stopped))
    }

    /// Fetches every missing file of a pinned model (`files`, into `dir`: CLIP's or the face model's) on the
    /// engine's runtime, one after another; returns at once. The app polls
    /// `fetch` (done and total bytes, then `result` once finished) on the executor clock. A lock or quit stops it
    /// like the other waited reads; a stopped fetch leaves no partial file. One at a time: a call while one runs is
    /// refused (its `result` says so at once).
    pub fn fetch_model(
        &self,
        dir: PathBuf,
        files: &'static [crate::looks::model::ModelFile],
        fetch: Arc<ModelFetch>,
        stop: Stop,
    ) {
        if self.model_running.swap(true, Ordering::SeqCst) {
            *lock(&fetch.result) = Some(Err(MODEL_RUNNING.into()));
            return;
        }
        {
            let mut waited = lock(&self.inner.waited);
            if self.inner.closing.load(Ordering::SeqCst) {
                *lock(&fetch.result) = Some(Err(CLOSING_TRY.into()));
                self.model_running.store(false, Ordering::SeqCst);
                return;
            }
            waited.push((stop.clone(), false));
        }
        let (me, running) = (self.inner.clone(), Running(self.model_running.clone()));
        self.inner.handle.spawn(async move {
            // `running` frees the slot however the task ends, a panic too
            let got = crate::looks::model::fetch_missing(&me.ctx.net, &dir, files, &fetch.done, &fetch.total, &stop)
                .await
                .map_err(|e| e.to_string());
            lock(&me.waited).retain(|(s, _)| !s.same(&stop));
            drop(running);
            *lock(&fetch.result) = Some(got);
        });
    }

    /// The plugin directory's list (`directory::fetch_index` from `Source::current()`), on the engine's lanes; the
    /// owner's click only. Blocks, as `test_site`; a lock or quit stops it. Held by the caller in memory only.
    pub fn directory_index(&self) -> Result<crate::directory::Index, String> {
        self.waited_read(false, async move |inner, stop| {
            crate::directory::fetch_index(&inner.ctx.net, &crate::directory::Source::current(), &stop)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// The update check (`update::check`), on the engine's lanes; asks nothing while it is off. Blocks, as
    /// `directory_index`; a lock or quit stops it. The window decides when (`update::due`) and keeps the answer.
    pub fn update_check(&self) -> Result<crate::update::Outcome, String> {
        self.waited_read(false, async move |inner, stop| {
            crate::update::check(&inner.ctx.net, &stop)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// The sample pictures' zip (`demo::fetch` from `Source::current()`), on the engine's lanes; the owner's click
    /// only. Blocks, as `directory_index`; a lock or quit stops it. Held in memory, checked before it is returned.
    pub fn demo_asset(&self) -> Result<Vec<u8>, String> {
        self.waited_read(false, async move |inner, stop| {
            crate::demo::fetch(&inner.ctx.net, &crate::demo::Source::current(), &stop)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// One listed plugin's file, in memory, its size and SHA-256 checked against `entry` before it is returned.
    pub fn directory_wasm(&self, entry: &crate::directory::Entry) -> Result<Vec<u8>, String> {
        let entry = entry.clone();
        self.waited_read(false, async move |inner, stop| {
            crate::directory::fetch_wasm(&inner.ctx.net, &crate::directory::Source::current(), &entry, &stop)
                .await
                .map_err(|e| e.to_string())
        })
    }

    /// Starts at most one due subscription check (the ticker calls it each minute after `auto_retry_due`).
    pub fn watch_due(&self, now: &ZonedDateTime) {
        self.inner.watch_due(now);
    }

    /// The history's rows the window may show, newest first (ADR 0035): an entry whose gallery is out of sight has
    /// no address. Reads the index: off the UI thread.
    pub fn history(&self) -> Result<Vec<history::Row>, LibraryError> {
        // a copy, so a long read of the marks doesn't hold the engine's recording
        let entries: Vec<history::Entry> = lock(&self.inner.history).entries().cloned().collect();
        history::rows(&self.inner.ctx.lib, entries.iter())
    }

    /// The log's lines the window may show, newest first: one download's (its job file's last steps, or the
    /// session's when it is gone from the list), or the session's. A line whose gallery is out of sight now is hidden.
    /// Reads the index: off the UI thread.
    pub fn log(&self, job: Option<&str>) -> Result<Vec<log::Row>, LibraryError> {
        let jobs: HashMap<String, Option<String>> = lock(&self.inner.jobs)
            .iter()
            .map(|(id, j)| (id.clone(), lock(j).name.clone()))
            .collect();
        let gallery_of = |l: &Line| {
            l.job
                .as_ref()
                .and_then(|id| jobs.get(id).cloned().flatten())
                .or_else(|| l.gallery.clone())
        };
        let own: Option<Vec<Line>> = job.and_then(|id| {
            let j = self.inner.job(id)?;
            let j = lock(&j);
            Some(
                j.log
                    .iter()
                    .map(|l| Line {
                        job: Some(id.to_string()),
                        gallery: j.name.clone(),
                        ..l.clone()
                    })
                    .collect(),
            )
        });
        let lines: Vec<Line> = match own {
            Some(own) => own,
            None => lock(&self.inner.log)
                .iter()
                .filter(|l| job.is_none_or(|id| l.job.as_deref() == Some(id)))
                .cloned()
                .collect(),
        };
        log::rows(&self.inner.ctx.lib, lines.iter(), gallery_of)
    }

    /// Clears the log: every download's steps and the session's, or one download's. Its job files are written now, so the
    /// steps leave the disk at once.
    pub fn clear_log(&self, job: Option<&str>) {
        // the job's lock, then the session's, never both (`recorder`)
        let jobs: Vec<(String, Arc<Mutex<Job>>)> = lock(&self.inner.jobs)
            .iter()
            .filter(|(id, _)| job.is_none_or(|j| j == id.as_str()))
            .map(|(id, j)| (id.clone(), j.clone()))
            .collect();
        for (id, j) in jobs {
            let had = !std::mem::take(&mut lock(&j).log).is_empty();
            if had {
                self.inner.save_now(&id);
            }
        }
        lock(&self.inner.log).retain(|l| job.is_some_and(|j| l.job.as_deref() != Some(j)));
    }

    /// Clears the history, or one site's entries (a `site_of` key), and writes it now: the addresses leave the disk
    /// at once.
    pub fn clear_history(&self, site: Option<&str>) {
        lock(&self.inner.history).clear(site);
        self.inner.save_history();
    }

    /// Stops the running jobs so they resume on the next start (saved as queued), writes every job and the cookie
    /// jar, and shuts the runtime down. Called by `Drop`; a second call does nothing.
    pub fn shutdown(&self) {
        let Some(runtime) = lock(&self.runtime).take() else {
            return;
        };
        let inner = &self.inner;
        inner.closing.store(true, Ordering::SeqCst);
        for a in lock(&inner.active).values() {
            a.stop.stop(StopWhy::Shutdown);
        }
        // a read finishes the page in hand (asked for once, answered and kept), then stops; one still waiting after
        // the grace is stopped outright
        let reads: Vec<Arc<FindRun>> = lock(&inner.finds).runs.clone();
        for r in &reads {
            r.stop.stop(StopWhy::Shutdown);
        }
        for (s, _) in lock(&inner.waited).iter() {
            s.stop(StopWhy::Shutdown);
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut active = lock(&inner.active);
        while !active.is_empty() && Instant::now() < deadline {
            active = inner
                .changed
                .wait_timeout(active, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(active);
        let grace = (Instant::now() + Duration::from_millis(READ_GRACE_MS)).min(deadline);
        for r in &reads {
            if !inner.wait_ended(r, grace) {
                r.stop_now(StopWhy::Shutdown);
            }
        }
        // the reads' walks are on disk once they end: Carry on after the next start goes on from there
        for r in &reads {
            let _ = inner.wait_ended(r, deadline);
        }
        let ids: Vec<String> = lock(&inner.jobs).keys().cloned().collect();
        for id in ids {
            inner.save_now(&id);
        }
        // after the last job save: every picture they saved is in the archive, merged when there are many segments
        let _ = lock(&inner.archive).compact(&inner.ctx.lib);
        let _ = inner.jar.save(&inner.ctx.lib);
        let _ = watch::save(&inner.ctx.lib, &lock(&inner.subs));
        inner.save_history();
        // the session's log is memory only: a lock or a close lets it go with the engine
        lock(&inner.log).clear();
        if Handle::try_current().is_ok() {
            runtime.shutdown_background();
        } else {
            runtime.shutdown_timeout(Duration::from_secs(2));
        }
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A Find read's id is this and its number. Numbers start at the engine's start time in ms, so a read started later
/// (also after a restart) has a larger one.
const READ_PREFIX: &str = "favourites ";

/// The number in a Find read's id; 0 for an id that isn't one.
fn read_number(id: &str) -> u64 {
    id.strip_prefix(READ_PREFIX).and_then(|n| n.parse().ok()).unwrap_or(0)
}

impl Inner {
    fn job(&self, id: &str) -> Option<Arc<Mutex<Job>>> {
        lock(&self.jobs).get(id).cloned()
    }

    fn settings(&self) -> DownloadSettings {
        self.ctx.settings.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The settings read again at each job start (a test may change them meanwhile), Settings › Downloads' laid
    /// over; the lanes see a new pace on their next request.
    fn fresh_settings(&self) -> Result<DownloadSettings, LibraryError> {
        let lib = &self.ctx.lib;
        let s = lock(&self.prefs).over(read_settings(lib.paths(), lib.key())?);
        *self.ctx.settings.write().unwrap_or_else(PoisonError::into_inner) = s.clone();
        Ok(s)
    }

    fn writer(&self, id: &str) -> Arc<Mutex<()>> {
        lock(&self.writers).entry(id.to_string()).or_default().clone()
    }

    /// `saveJob`: written now, one write at a time per job. A job no longer listed (removed) is not written again.
    fn save_now(&self, id: &str) {
        lock(&self.soon).remove(id);
        let writer = self.writer(id);
        let _one = lock(&writer);
        let Some(job) = self.job(id) else {
            return;
        };
        let copy = {
            let mut j = lock(&job);
            j.updated_at = iso_now();
            j.clone()
        };
        // ponytail: a failed write (a full disk) is tried again with the next save; nothing logs it yet
        let _ = write_job(&self.ctx.lib, &copy);
        // the pictures saved lately, as one segment once enough wait or a few seconds went by; busy (the import,
        // another flush): a later save
        if let Ok(mut a) = self.archive.try_lock()
            && a.flush_due()
        {
            let _ = a.flush(&self.ctx.lib);
        }
    }

    /// `saveJobSoon`: progress saves of a job gathered into one every 500 ms.
    fn save_soon(self: &Arc<Self>, id: &str) {
        if !lock(&self.soon).insert(id.to_string()) {
            return;
        }
        let me = self.clone();
        let id = id.to_string();
        self.handle.spawn(async move {
            tokio::time::sleep(SAVE_EVERY).await;
            if lock(&me.soon).contains(&id) {
                let _ = tokio::task::spawn_blocking(move || me.save_now(&id)).await;
            }
        });
    }

    /// `dropJob`: off the list, then its file off the disk once a write under way is done.
    fn drop_job(&self, id: &str) {
        lock(&self.jobs).remove(id);
        lock(&self.soon).remove(id);
        let writer = self.writer(id);
        {
            let _one = lock(&writer);
            let _ = remove_job_file(&self.ctx.lib, id);
        }
        lock(&self.writers).remove(id);
    }

    /// The one way the history changes: in memory now, on disk `SAVE_EVERY` later (one write for a paste of many
    /// addresses), or at shutdown.
    fn note(self: &Arc<Self>, f: impl FnOnce(&mut History)) {
        f(&mut lock(&self.history));
        if self.closing.load(Ordering::SeqCst) || self.history_soon.swap(true, Ordering::SeqCst) {
            return; // shutdown writes it, or a write is on its way
        }
        let me = self.clone();
        self.handle.spawn(async move {
            tokio::time::sleep(SAVE_EVERY).await;
            let _ = tokio::task::spawn_blocking(move || me.save_history()).await;
        });
    }

    /// Where a download's (`job`) or a Find read's steps go: its job file's last `log::PER_JOB` and the session's
    /// last `log::SESSION`. Holds the engine weakly: a stop kept in the engine's own lists must not keep it alive.
    fn recorder(self: &Arc<Self>, id: String, job: Option<Shared>) -> log::Recorder {
        let me = Arc::downgrade(self);
        Arc::new(move |step: Step| {
            let Some(me) = me.upgrade() else {
                return;
            };
            let at = clock_ms();
            // the job's lock, then the session's, never both: a step is recorded with neither held by the caller
            let gallery = job.as_ref().and_then(|j| {
                let mut j = lock(j);
                let line = Line {
                    at,
                    step: step.clone(),
                    job: None,
                    gallery: None,
                };
                log::push(&mut j.log, line, log::PER_JOB);
                j.name.clone()
            });
            let line = Line {
                at,
                step,
                job: Some(id.clone()),
                gallery,
            };
            log::push(&mut lock(&me.log), line, log::SESSION);
        })
    }

    fn save_history(&self) {
        self.history_soon.store(false, Ordering::SeqCst);
        let mut h = lock(&self.history);
        if h.dirty() {
            // ponytail: a failed write (a full disk) is tried again with the next change or at shutdown
            let _ = h.save(&self.ctx.lib);
        }
    }

    /// Sites with a bot check nobody got past yet: their other downloads wait (`pausedSites`).
    fn paused_sites(jobs: &Jobs) -> HashSet<String> {
        jobs.values()
            .filter_map(|j| lock(j).bot_check.as_deref().map(site))
            .collect()
    }

    /// Something runs, or something queued could run.
    fn busy(&self, active: &HashMap<String, Active>) -> bool {
        if !active.is_empty() {
            return true;
        }
        if self.closing.load(Ordering::SeqCst) {
            return false;
        }
        let jobs = lock(&self.jobs);
        let paused = Inner::paused_sites(&jobs);
        jobs.values().any(|j| {
            let j = lock(j);
            j.status == JobStatus::Queued && !paused.contains(&site(&j.url))
        })
    }

    /// `runQueue`: starts the oldest queued jobs, up to `galleriesAtOnce` in all and `galleriesPerSite` per site
    /// (they share its pace), never two into the same gallery, none for a site waiting on a bot check.
    #[allow(clippy::too_many_lines)] // one pass of the queue, its steps in order
    fn run_queue(self: &Arc<Self>) {
        if self.closing.load(Ordering::SeqCst) {
            self.changed.notify_all();
            return;
        }
        let settings = self.settings();
        let mut active = lock(&self.active);
        // shutdown sets `closing` before it stops what is active: checked again under the lock, nothing starts after
        if self.closing.load(Ordering::SeqCst) {
            drop(active);
            self.changed.notify_all();
            return;
        }
        let jobs = lock(&self.jobs);
        let paused = Inner::paused_sites(&jobs);
        // (created, id, site, gallery, job)
        #[allow(clippy::type_complexity)]
        let mut queued: Vec<(String, String, String, Option<String>, Arc<Mutex<Job>>)> = jobs
            .iter()
            .filter_map(|(id, j)| {
                let g = lock(j);
                (g.status == JobStatus::Queued).then(|| {
                    (
                        g.created_at.clone(),
                        id.clone(),
                        site(&g.url),
                        g.name.clone(),
                        j.clone(),
                    )
                })
            })
            .collect();
        queued.sort_by(|a, b| a.0.cmp(&b.0));
        let mut per_site: HashMap<String, usize> = HashMap::new();
        for a in active.values() {
            *per_site.entry(a.site.clone()).or_default() += 1;
        }
        let mut galleries: HashSet<String> = active
            .keys()
            .filter_map(|id| jobs.get(id).and_then(|j| lock(j).name.clone()))
            .collect();
        // "Galleries at once" stays between 1 and 6
        let at_once = settings.galleries_at_once.clamp(1, 6);
        for (_, id, site, name, job) in queued {
            if active.len() >= at_once {
                break;
            }
            // still winding down (stopped, or removed and added again): never two runs of one job
            if active.contains_key(&id) {
                continue;
            }
            if per_site.get(&site).copied().unwrap_or(0) >= settings.galleries_per_site.max(1)
                || paused.contains(&site)
                || name.as_ref().is_some_and(|n| galleries.contains(n))
            {
                continue;
            }
            *per_site.entry(site.clone()).or_default() += 1;
            galleries.extend(name);
            // running from now, marked before anything else can look
            lock(&job).status = JobStatus::Running;
            // its requests wait for the download hours (`Net::set_hours`)
            let stop = Stop::held_to_hours();
            active.insert(
                id.clone(),
                Active {
                    stop: stop.clone(),
                    site,
                },
            );
            let me = self.clone();
            self.handle.spawn(async move {
                let run = tokio::spawn({
                    let me = me.clone();
                    let (id, job) = (id.clone(), job.clone());
                    let stop = stop.logged(me.recorder(id.clone(), Some(job.clone())));
                    async move { me.run_job(&id, job, stop).await }
                });
                if run.await.is_err() {
                    // a run that panicked still ends as a failed job, not one left running
                    let mut j = lock(&job);
                    j.status = JobStatus::Failed;
                    j.error = Some("The download stopped on an internal error".into());
                }
                // a subscription's check tells it how it went
                let _ = tokio::task::spawn_blocking({
                    let (me, job) = (me.clone(), job.clone());
                    move || me.check_ended(&job)
                })
                .await;
                // saved before it counts as ended, so a job seen ended is on disk as it ended
                let _ = tokio::task::spawn_blocking({
                    let (me, id) = (me.clone(), id.clone());
                    move || me.save_now(&id)
                })
                .await;
                let idle = {
                    let mut active = lock(&me.active);
                    active.remove(&id);
                    active.is_empty()
                };
                me.changed.notify_all();
                me.run_queue();
                if idle {
                    // nothing running: a good moment to merge the archive's segments
                    let me = me.clone();
                    let _ = tokio::task::spawn_blocking(move || lock(&me.archive).compact(&me.ctx.lib)).await;
                }
                // a gallery downloaded (or failed) changes what the reads' galleries say
                let _ = tokio::task::spawn_blocking(move || me.refresh_known()).await;
            });
        }
        drop(jobs);
        drop(active);
        self.changed.notify_all();
    }

    /// One address: a new job, or the one already downloading it queued again.
    #[allow(clippy::too_many_lines)] // one address: its job found or made, in that order
    fn add_one(self: &Arc<Self>, url: &str, o: &AddOptions, into: Option<&str>) -> Added {
        downloadable(url)?;
        let lib = &self.ctx.lib;
        let (selector, slideshow) = (GALLERY_SELECTOR.to_string(), SLIDESHOW_SELECTOR.to_string());
        let id = job_id(url, &selector, &slideshow, lib.key());
        // which walk reads it: a definition, families to probe at its first run, or the page reader
        // (families to probe are asked at the run, while the job has no definition: `job_definition`)
        let definition = match self.resolve(url) {
            Resolved::Def(d) if d.listing.is_some() => return Err(LISTING_NOT_GALLERY.into()),
            Resolved::Def(d) => Some(d.id.clone()),
            Resolved::Plugin(p) => Some(p.id().to_string()),
            Resolved::Probe(_) | Resolved::Scraper => None,
        };

        let existing = {
            let jobs = lock(&self.jobs);
            jobs.get(&id).cloned().or_else(|| {
                let mut same: Vec<(String, Arc<Mutex<Job>>)> = jobs
                    .values()
                    .filter_map(|j| {
                        let g = lock(j);
                        let ours = if g.url == url {
                            g.selector == selector
                        } else {
                            same_gallery(&g.url, url)
                        };
                        ours.then(|| (g.created_at.clone(), j.clone()))
                    })
                    .collect();
                same.sort_by(|a, b| b.0.cmp(&a.0));
                same.into_iter().next().map(|(_, j)| j)
            })
        };
        if let Some(job) = existing {
            let (id, before, url, name) = {
                let mut j = lock(&job);
                // a repair goes into its own gallery: a download of this address into another one isn't it
                if into.is_some_and(|g| j.name.as_deref().is_some_and(|n| n != g)) {
                    return Err("This address downloads into another gallery".into());
                }
                // checked again under the job's lock: a download of this address queued since `repair_busy` looked
                // (its folder perhaps not chosen yet) is in use
                if into.is_some() && in_use(&j) {
                    return Err(REPAIR_IN_USE.into());
                }
                j.repair = into.is_some();
                j.refetch.extend(o.refetch.iter().cloned());
                j.refetch.sort();
                j.refetch.dedup();
                if j.name.is_none() {
                    j.name = into.map(String::from);
                }
                let before = (j.status, j.complete);
                j.slideshow_selector = slideshow;
                if j.status != JobStatus::Running {
                    j.definition = definition;
                }
                j.ignore_archive |= o.ignore_archive;
                let repair = j.repair;
                for i in &mut j.items {
                    if i.status == ItemStatus::Failed
                        || (repair && i.status == ItemStatus::Waiting)
                        || (o.ignore_archive && archived(i))
                    {
                        i.reset();
                    }
                }
                note_archived(&mut j);
                if j.status != JobStatus::Running {
                    j.status = JobStatus::Queued;
                    j.error = None;
                    j.complete = false;
                }
                (j.id.clone(), before, j.url.clone(), j.name.clone())
            };
            if self.closing.load(Ordering::SeqCst) {
                return Err(CLOSING.into());
            }
            self.save_now(&id);
            if into.is_none() {
                self.note_added(&url, name.as_deref());
            }
            return Ok(AddedJob {
                id,
                existed: true,
                before: Some(before),
            });
        }
        let now = iso_now();
        let mut job = Job {
            id: id.clone(),
            url: url.to_string(),
            selector,
            slideshow_selector: slideshow,
            name: None,
            title: None,
            page_title: None,
            status: JobStatus::Queued,
            error: None,
            reason: None,
            stated: None,
            pages_read: 0,
            complete: false,
            retry_at: None,
            retries: None,
            bot_check: None,
            bot_sign_in: false,
            estimate: None,
            confirm: None,
            items: Vec::new(),
            recent: Vec::new(),
            added: None,
            notes: Vec::new(),
            warnings: Vec::new(),
            ignore_archive: o.ignore_archive,
            watch: None,
            fresh: false,
            definition,
            repair: into.is_some(),
            refetch: {
                let mut r: Vec<String> = o.refetch.iter().cloned().collect();
                r.sort();
                r
            },
            source_tags: Vec::new(),
            created_at: now.clone(),
            updated_at: now,
            log: std::collections::VecDeque::new(),
            rest: serde_json::Map::new(),
        };
        // a page already in the library goes into its gallery, which says what it has already
        job.name = match into {
            Some(g) => Some(g.to_string()),
            None => lib.gallery_with_source(url).ok().flatten(),
        };
        if let Some(name) = &job.name {
            let meta = read_meta(lib.paths(), lib.key(), name).map_err(|e| e.to_string())?;
            seed_from_gallery(&mut job, &meta);
        }
        // shutdown's last save may be done (it sets `closing` first, then lists the jobs): a job added now would be
        // written after it, so it is taken back
        let name = job.name.clone();
        lock(&self.jobs).insert(id.clone(), Arc::new(Mutex::new(job)));
        if self.closing.load(Ordering::SeqCst) {
            lock(&self.jobs).remove(&id);
            return Err(CLOSING.into());
        }
        self.save_now(&id);
        if into.is_none() {
            self.note_added(url, name.as_deref());
        }
        Ok(AddedJob {
            id,
            existed: false,
            before: None,
        })
    }

    /// A download added (by the owner, or a subscription's check): on the history, queued. A Repair isn't.
    fn note_added(self: &Arc<Self>, url: &str, gallery: Option<&str>) {
        let now = clock_ms();
        self.note(|h| h.record(history::Kind::Gallery, url, gallery, Outcome::Queued, now));
    }

    fn act(self: &Arc<Self>, id: &str, a: Action) -> bool {
        if self.closing.load(Ordering::SeqCst) {
            return false; // shutting down: nothing changes after the last save
        }
        let Some(job) = self.job(id) else {
            return false;
        };
        // A run being stopped still finishes on its own (saving, then marking itself stopped): a resume right after a
        // stop waits for that, else the run would mark the download stopped after the resume.
        if matches!(a, Action::Resume | Action::Retry) {
            let deadline = Instant::now() + Duration::from_secs(30);
            let mut active = lock(&self.active);
            while active.get(id).is_some_and(|r| r.stop.is_stopped()) && Instant::now() < deadline {
                active = self
                    .changed
                    .wait_timeout(active, Duration::from_millis(50))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
        let running = lock(&self.active).get(id).map(|r| r.stop.clone());
        match a {
            Action::Stop => {
                if let Some(stop) = &running {
                    stop.stop(StopWhy::Stop);
                } else {
                    let mut j = lock(&job);
                    if j.status == JobStatus::Queued {
                        j.status = JobStatus::Stopped;
                    }
                }
            }
            Action::Resume | Action::Retry => {
                let mut j = lock(&job);
                if running.is_none() && j.name.as_deref().is_some_and(|n| self.ctx.lib.gallery_in_trash(n)) {
                    j.error = Some(IN_TRASH.into());
                    drop(j);
                    self.save_now(id);
                    return false;
                }
                if a == Action::Retry {
                    j.retries = Some(0); // tried by hand: the automatic tries start over
                    let mut reset = false;
                    for i in &mut j.items {
                        if i.status == ItemStatus::Failed {
                            i.reset();
                            reset = true;
                        }
                    }
                    // pictures from before they knew their page: all pages are read again
                    if reset
                        && j.items
                            .iter()
                            .any(|i| i.status == ItemStatus::Pending && i.item.page.is_none())
                    {
                        j.complete = false;
                    }
                    with_value(&mut j, retry::retry_waiting);
                }
                if a == Action::Resume && j.confirm == Some(Confirm::Ask) {
                    j.confirm = Some(Confirm::Yes); // the big download: yes
                }
                j.bot_check = None; // tried again by hand: if the check is still there, it shows again
                j.bot_sign_in = false;
                if running.is_none() {
                    j.status = JobStatus::Queued;
                    j.error = None;
                }
            }
            Action::Remove => {
                if let Some(stop) = &running {
                    stop.stop(StopWhy::Remove);
                }
                // a download that hadn't ended reads Removed on the history; a done or failed one keeps how it went
                let (url, status) = {
                    let j = lock(&job);
                    (j.url.clone(), j.status)
                };
                if matches!(status, JobStatus::Queued | JobStatus::Running | JobStatus::Stopped) {
                    self.note(|h| h.settle(history::Kind::Gallery, &url, None, Outcome::Removed));
                }
                self.drop_job(id);
                self.run_queue();
                return true;
            }
        }
        self.save_now(id);
        self.run_queue();
        true
    }

    fn auto_retry_due(self: &Arc<Self>, now: &ZonedDateTime) {
        // paused: a retry due now isn't used up on a held run; it is still due at the first tick after Resume
        if self.ctx.net.paused() {
            return;
        }
        let settings = self.fresh_settings().unwrap_or_else(|_| self.settings());
        let r = settings.auto_retry;
        let running: HashSet<String> = lock(&self.active).keys().cloned().collect();
        let jobs: Vec<(String, Arc<Mutex<Job>>)> =
            lock(&self.jobs).iter().map(|(id, j)| (id.clone(), j.clone())).collect();
        for (id, job) in jobs {
            if running.contains(&id) {
                continue;
            }
            {
                let mut j = lock(&job);
                let due = j.retry_at.as_deref().and_then(|t| t.parse::<jiff::Timestamp>().ok());
                if j.status == JobStatus::Queued || due.is_none_or(|t| t > now.timestamp()) {
                    continue;
                }
                if r.mode == RetryMode::Off
                    || j.confirm == Some(Confirm::Ask)
                    || j.retries.unwrap_or(0) >= r.max_tries
                    || !unfinished(&j)
                {
                    j.retry_at = None;
                } else {
                    // night only, and the night went by while the app was closed (started at 09:00): tonight
                    let window = now
                        .checked_sub(i64::from(r.every_min).minutes())
                        .ok()
                        .and_then(|t| next_retry_at(&t, &r));
                    if window.as_ref().map(ZonedDateTime::timestamp) == Some(now.timestamp()) {
                        for i in &mut j.items {
                            if retry::fixable_item(&serde_json::to_value(&*i).unwrap_or(Value::Null)) {
                                i.reset();
                            }
                        }
                        with_value(&mut j, |v| {
                            retry::upgrade_thumbs(v);
                            // thumbnail-only pictures need the pages read again; the rest try their saved addresses
                            retry::retry_waiting(v);
                        });
                        if j.items
                            .iter()
                            .any(|i| i.status == ItemStatus::Pending && i.item.page.is_none())
                        {
                            j.complete = false;
                        }
                        j.retries = Some(j.retries.unwrap_or(0) + 1);
                        j.status = JobStatus::Queued;
                        j.error = None;
                        j.retry_at = None;
                    } else {
                        j.retry_at = window.map(|w| iso(w.timestamp()));
                    }
                }
            }
            self.save_now(&id);
        }
        self.run_queue();
    }

    /// Its gallery was set aside since it was queued (a subscription's check, a retry): the job fails with
    /// `IN_TRASH` rather than make a new folder of that name.
    async fn refused_in_trash(self: &Arc<Self>, id: &str, job: &Arc<Mutex<Job>>) -> bool {
        let name = lock(job).name.clone();
        let Some(name) = name else { return false };
        let lib = self.ctx.lib.clone();
        if !off(move || lib.gallery_in_trash(&name)).await.unwrap_or(false) {
            return false;
        }
        {
            let mut j = lock(job);
            j.status = JobStatus::Failed;
            j.error = Some(IN_TRASH.into());
            j.retry_at = None;
        }
        let me = self.clone();
        let owned = id.to_string();
        let _ = off(move || me.save_now(&owned)).await;
        true
    }

    /// `runJob`: reads the gallery's pages (from where it left off), asks first when it's big, downloads what is
    /// still pending, then records the gallery and when to try again.
    /// Whether a run starting now makes its gallery: none named yet, or not on disk (for rules: `publish_ended`).
    fn gallery_is_new(&self, job: &Shared) -> bool {
        lock(job)
            .name
            .as_ref()
            .is_none_or(|n| !self.ctx.lib.paths().images_dir.join(n).exists())
    }

    #[allow(clippy::too_many_lines)] // a run's steps in order, start to end: one reads easier than pieces
    async fn run_job(self: &Arc<Self>, id: &str, job: Arc<Mutex<Job>>, stop: Stop) {
        let mut run = JobRun::shared(job.clone());
        run.archive = Some(self.archive.clone());
        let run = Arc::new(run);
        let mut defined = Ok(());
        // the definition's [pace] hints, held for this run alone
        let mut _hints = None;
        if self.refused_in_trash(id, &job).await {
            return;
        }
        {
            let mut j = lock(&job);
            j.status = JobStatus::Running;
            j.error = None;
            j.reason = None;
            j.added = Some(0); // "new this time" on its card
            // added again, retried or resumed: what the smallest picture no longer keeps out is fetched this time
            super::job::let_back_too_small(&mut j, self.ctx.smallest());
        }
        let me = self.clone();
        let owned = id.to_string();
        let _ = off(move || me.save_now(&owned)).await;
        let new_gallery = self.gallery_is_new(&job);
        let began = lock(&job).url.clone();
        stop.log(|| Step::Began { url: log::kept(&began) });

        match self.job_definition(&job, &stop).await {
            Ok(Some(def)) => {
                let url = lock(&job).url.clone();
                _hints = Some(self.ctx.net.hold_hints(&site(&url), sites::hints(&def)));
                *lock(&run.site) = Some(def);
            }
            Ok(None) => {}
            Err(why) => defined = Err(why),
        }
        // a site plugin reads it: the addresses it asks for and returns are the plugin's, never logged
        let plugin = run.site().is_some_and(|d| self.plugin_by_id(&d.id).is_some());
        if plugin {
            stop.log(|| Step::Plugin);
        }
        let logged = stop.clone();
        let stop = if plugin { stop.unlogged() } else { stop };
        let outcome = match defined {
            Ok(()) => self.walk_and_download(id, &run, &stop).await,
            Err(why) => Err(why),
        };
        if let Err(StopWhy::BotCheck { url, kind, .. }) = &outcome {
            slow_site(&self.ctx, Some(&run), &site(url), *kind, "showed a bot check").await;
        }
        // a Remove already settled it as Removed (`act`); the run it stopped ending after mustn't overwrite that
        let removed = matches!(outcome, Err(StopWhy::Remove));
        let settings = self.settings();
        let snapshot = {
            let mut j = lock(&job);
            match outcome {
                Ok(()) => {
                    j.status = JobStatus::Done;
                    if !unfinished(&j) {
                        j.retries = Some(0); // complete: a later problem gets a fresh set of tries
                    }
                }
                Err(StopWhy::BotCheck { url, sign_in, .. }) => {
                    j.status = JobStatus::Failed;
                    j.error = Some(format!("{} showed a bot check", site(&url)));
                    j.reason = Some(FailReason::Blocked);
                    j.bot_check = Some(url);
                    j.bot_sign_in = sign_in;
                    if !j.notes.iter().any(|n| n == BOT_CHECK_NOTE) {
                        j.notes.push(BOT_CHECK_NOTE.into());
                    }
                }
                Err(StopWhy::Shutdown) => j.status = JobStatus::Queued,
                Err(StopWhy::Stop | StopWhy::Remove) => j.status = JobStatus::Stopped,
                Err(StopWhy::Ask) => {
                    j.status = JobStatus::Stopped;
                    // waiting for your yes: never tried again by itself into downloading without asking
                    j.retry_at = None;
                }
                Err(StopWhy::Failed { message, reason }) => {
                    j.status = JobStatus::Failed;
                    j.error = Some(message);
                    j.reason = reason;
                }
            }
            if matches!(j.status, JobStatus::Done | JobStatus::Failed) {
                schedule_retry(&mut j, &settings.auto_retry, &ZonedDateTime::now());
            }
            // the archive's tick is for one download: once it ends (done or failed), a later run (the night retry, a
            // subscription's check) honours the archive again. A run cut off by a shutdown or any Stop (the owner's,
            // or the panic key's pause) isn't over, so it keeps the tick, whether Resume or Retry carries it on; so
            // does one waiting on a bot check.
            let waiting = j.status == JobStatus::Stopped || (j.status == JobStatus::Failed && j.bot_check.is_some());
            if j.status != JobStatus::Queued && !waiting {
                j.ignore_archive = false;
            }
            // a Repair's lost pictures stay fetchable until a run finishes it: a Resume, a Retry or the night
            // retry of a stopped, failed or part-done Repair fetches them, never leaves them to the archive
            if j.status == JobStatus::Done && !unfinished(&j) {
                (j.refetch, j.repair) = (Vec::new(), false);
            }
            j.clone()
        };
        if let Some(o) = job_outcome(&snapshot) {
            logged.log(|| Step::Ended {
                why: match &o {
                    Outcome::Failed { why } => Some(super::job::plain_error(why)),
                    _ => None,
                },
            });
            if !removed {
                self.note(|h| h.settle(history::Kind::Gallery, &snapshot.url, snapshot.name.as_deref(), o));
            }
        }
        let lib = self.ctx.lib.clone();
        let jar = self.jar.clone();
        let archive = self.archive.clone();
        let me = self.clone();
        let _ = off(move || {
            let closing = &me.closing;
            if let Some(name) = &snapshot.name {
                // its order and sources in gallery.json, then the grids see it at once, then rules hear of it
                publish_ended(&lib, &snapshot, name, new_gallery);
            }
            // the pictures this run saved are on disk in the archive as it ends, not up to `FLUSH_EVERY` later: a
            // crash then can't lose them. Busy (the import): its own flush writes them.
            if let Ok(mut a) = archive.try_lock() {
                let _ = a.flush(&lib);
            }
            let _ = jar.save(&lib);
            save_source_tags(&lib, &snapshot, closing);
            // one record per job (a subscription's gallery check is one), never per picture
            if let Some(o) = health::job_outcome(&snapshot) {
                let _ = health::record(&lib, &site(&snapshot.url), o, clock_ms());
            }
        })
        .await;
    }

    async fn walk_and_download(self: &Arc<Self>, id: &str, run: &Arc<JobRun>, stop: &Stop) -> Result<(), StopWhy> {
        // the archive's import first, so a picture deleted before this start isn't fetched again
        let mut imported = self.imported.subscribe();
        let done = tokio::select! {
            d = imported.wait_for(Option::is_some) => d.ok().and_then(|d| d.clone()),
            () = stop.stopped() => return Err(stop.reason().unwrap_or(StopWhy::Stop)),
        };
        if let Some(Err(e)) = done {
            return Err(failed(&format!("The download archive couldn't be read: {e}"), None));
        }
        let lib = self.ctx.lib.clone();
        // a chosen folder on an unplugged drive: fail, don't fill the system disk
        lib.paths().assert_available().map_err(|e| lib_failed(&e))?;
        let me = self.clone();
        let settings = off(move || me.fresh_settings()).await?.map_err(|e| lib_failed(&e))?;
        let threshold = settings.skip_similar;
        let near = off({
            let (lib, stop) = (lib.clone(), stop.clone());
            move || near_index(&lib, threshold, &stop)
        })
        .await?
        .map_err(|e| lib_failed(&e))?
        .map(|n| Arc::new(Mutex::new(n)));
        let mut first = true;
        let mut synced = false;
        loop {
            if let Some(why) = stop.reason() {
                return Err(why);
            }
            if !lock(&run.job).complete {
                self.read_pages(id, run, stop, &mut first, &settings, near.as_ref(), &mut synced)
                    .await?;
            }
            let pending = pending_of(&lock(&run.job));
            self.download_pictures(id, run, pending, near.clone(), stop, &mut synced, &Arc::default())
                .await?;
            if let Some(why) = stop.reason() {
                return Err(why);
            }
            // a retry during the run adds more
            if !lock(&run.job).items.iter().any(|i| i.status == ItemStatus::Pending) {
                return Ok(());
            }
        }
    }

    /// A fallback read the pages: its rules ([post], full sizes) are the ones the pictures follow this run.
    fn follow_site(&self, run: &JobRun, used: &str) {
        if run.site().is_some_and(|d| d.id != used) {
            let fallback = read(&self.sites).on(used).cloned();
            if let Some(d) = fallback {
                *lock(&run.site) = Some(d);
            }
        }
    }

    /// The job's gallery folder, chosen the first time, and its title as the pages read so far say it.
    async fn settle_name(
        &self,
        id: &str,
        run: &JobRun,
        from: &str,
        title: Option<&str>,
        first: &mut bool,
    ) -> Result<String, StopWhy> {
        let lib = self.ctx.lib.clone();
        let url = lock(&run.job).url.clone();
        let taken: HashSet<String> = {
            let jobs = lock(&self.jobs);
            jobs.iter()
                .filter(|(other, _)| other.as_str() != id)
                .filter_map(|(_, j)| {
                    let j = lock(j);
                    j.name.clone().filter(|_| j.url != url)
                })
                .collect()
        };
        if lock(&run.job).name.is_none() {
            let (l, t, from, u) = (lib.clone(), title.map(String::from), from.to_string(), url.clone());
            let name = off(move || new_gallery_name(&l, t.as_deref(), &from, &u, &|n| taken.contains(n)))
                .await?
                .map_err(|e| lib_failed(&e))?;
            let mut j = lock(&run.job);
            j.name = Some(name);
            j.page_title = title.map(String::from);
        }
        let name = {
            let mut j = lock(&run.job);
            // the gallery's first picture writes this inside, as its title (with a key the folder is an id); the run's
            // end writes it again when that write was lost
            j.title = title.filter(|t| !t.trim().is_empty()).map(String::from);
            j.title = Some(job_title(&j));
            j.name.clone().unwrap_or_default()
        };
        if *first && !lib.paths().images_dir.join(&name).exists() {
            run.new_gallery.store(true, Ordering::SeqCst);
        }
        *first = false;
        Ok(name)
    }

    /// A first download's pictures while its gallery's later pages are still being read, on the pictures' own lane:
    /// each page's join the job as they come and are downloaded, until the walk ends (the rest is `read_pages`' and the
    /// run's own). Once the gallery is bigger than the size that asks first, its pages are only listed, and the question
    /// comes with the whole count. `ended` holds the walk's own failure: the pictures on their way finish, then this
    /// returns it. `true`: the job took the pages.
    #[allow(clippy::too_many_arguments)] // one caller, whose state this is
    async fn download_while_reading(
        self: &Arc<Self>,
        id: &str,
        run: &Arc<JobRun>,
        mut pages: UnboundedReceiver<PageRead>,
        ended: &Arc<Mutex<Option<StopWhy>>>,
        near: Option<&Arc<Mutex<NearIndex>>>,
        stop: &Stop,
        first: &mut bool,
        synced: &mut bool,
        settings: &DownloadSettings,
    ) -> Result<bool, StopWhy> {
        let mut took = false;
        while let Some(page) = pages.recv().await {
            // the walk is over (a one-page gallery's is at once): its whole batch goes the ordinary way
            if pages.is_closed() {
                break;
            }
            if !took {
                if let Some(used) = &page.site_used {
                    self.follow_site(run, used);
                }
                let name = self
                    .settle_name(id, run, &page.name, page.title.as_deref(), first)
                    .await?;
                let lib = self.ctx.lib.clone();
                let meta = off(move || read_meta(lib.paths(), lib.key(), &name))
                    .await?
                    .map_err(|e| lib_failed(&e))?;
                if !meta.files.is_empty() {
                    return Ok(false); // pictures to match with the whole list: merged once it is read
                }
                took = true;
            }
            {
                let mut j = lock(&run.job);
                j.stated = page.stated;
                add_read(&mut j, page.items);
                while let Ok(more) = pages.try_recv() {
                    add_read(&mut j, more.items);
                }
            }
            self.save_soon(id);
            if self.asks_first(run, stop, settings).await? {
                continue;
            }
            let pending = pending_of(&lock(&run.job));
            self.download_pictures(id, run, pending, near.cloned(), stop, synced, ended)
                .await?;
        }
        lock(ended).take().map_or(Ok(took), Err)
    }

    /// Whether a gallery still being read is bigger already, its saved pictures counted, than the size that asks first.
    /// Called with no picture on its way, so the size sample never asks for one twice.
    async fn asks_first(&self, run: &JobRun, stop: &Stop, settings: &DownloadSettings) -> Result<bool, StopWhy> {
        let sample = {
            let j = lock(&run.job);
            if j.confirm == Some(Confirm::Yes) {
                return Ok(false);
            }
            j.estimate.is_none() && settings.confirm_mb > 0 && whole_of(&j).pictures >= WORTH_SAMPLING
        };
        if sample {
            self.sample_sizes(run, stop).await?;
        }
        Ok(over(&whole_of(&lock(&run.job)), settings))
    }

    /// The gallery's pages read (from where they were left), the gallery named, the pictures merged in, and a big
    /// download stopped to ask first.
    #[allow(clippy::too_many_lines, clippy::too_many_arguments)] // one step of a job, its parts in order
    async fn read_pages(
        self: &Arc<Self>,
        id: &str,
        run: &Arc<JobRun>,
        stop: &Stop,
        first: &mut bool,
        settings: &DownloadSettings,
        near: Option<&Arc<Mutex<NearIndex>>>,
        synced: &mut bool,
    ) -> Result<(), StopWhy> {
        let lib = self.ctx.lib.clone();
        // a first download needn't wait for the last page; one with pictures already (a check, a repair, a resumed
        // run) does, since matching them, and their numbers, takes the whole list
        let (sender, pages) = tokio::sync::mpsc::unbounded_channel();
        let (url, options) = {
            let mut j = lock(&run.job);
            // a fresh read of the pages: last time's warnings, and notes about how they were read, may not hold
            j.warnings.clear();
            j.notes.retain(|n| !READ_NOTES.iter().any(|r| n.contains(r)));
            // a subscription's check reads from the first page (pictures are often added at the top). It stops early
            // only once a page with something new is followed by two pages it already knows, so a gallery with nothing
            // new, or one that adds at the end, is read to its last page (`gallery_items`)
            let known = if j.fresh {
                j.items
                    .iter()
                    .flat_map(|i| identities(i.src.as_deref(), &i.item.variants, i.item.thumb.as_deref()))
                    .collect()
            } else {
                HashSet::new()
            };
            let options = GalleryOptions {
                selector: j.selector.clone(),
                slideshow_selector: Some(j.slideshow_selector.clone()),
                max_pages: None,
                stop_after_known: j.fresh.then_some(2),
                known,
                site: run.site(),
                site_fallback: run
                    .site()
                    .and_then(|d| d.fallback.clone())
                    .as_deref()
                    .and_then(|f| read(&self.sites).on(f).cloned()),
                plugin: run.site().and_then(|d| self.plugin_by_id(&d.id)),
                pages: (j.items.is_empty() && !j.fresh && !j.repair).then_some(sender),
            };
            (j.url.clone(), options)
        };
        let ended: Arc<Mutex<Option<StopWhy>>> = Arc::default();
        let walk = async {
            let options = options; // dropped with the walk, which tells the downloads beside it that it is over
            match gallery_items(&self.ctx.net, &url, &options, stop).await {
                Ok(batch) => Ok(Some(batch)),
                Err(e) => {
                    // said by the downloads once the pictures on their way are done
                    *lock(&ended) = Some(walk_failed(e, stop));
                    Ok(None)
                }
            }
        };
        let beside = self.download_while_reading(id, run, pages, &ended, near, stop, first, synced, settings);
        // a download that ends the job (a full disk, a check) drops the walk too
        let (batch, took) = tokio::try_join!(walk, beside)?;
        let Some(mut batch) = batch else {
            return Err(lock(&ended).take().unwrap_or(StopWhy::Stop));
        };
        if let Some(used) = batch.site_used.clone() {
            self.follow_site(run, &used);
        }
        if run.site().is_some_and(|d| d.post.is_some()) {
            carry_post_fulls(&lock(&run.job), &mut batch.items);
        }
        let name = self
            .settle_name(id, run, &batch.name, batch.title.as_deref(), first)
            .await?;
        // the pictures the gallery already has (a cleared job): not downloaded again
        let files = off({
            let (lib, name) = (lib.clone(), name.clone());
            move || read_meta(lib.paths(), lib.key(), &name)
        })
        .await?
        .map_err(|e| lib_failed(&e))?
        .files;
        // pictures another tool sharing the folder saved since the import join the archive
        lock(&self.archive).absorb(&files, lib.key());
        let fixed = {
            let mut j = lock(&run.job);
            j.stated = batch.stated;
            j.source_tags = std::mem::take(&mut batch.tags);
            j.pages_read = 1;
            for n in batch.notes {
                if !j.notes.contains(&n) {
                    j.notes.push(n);
                }
            }
            for w in batch.warnings {
                if !j.warnings.contains(&w) {
                    j.warnings.push(w);
                }
            }
            if took {
                add_read(&mut j, batch.items);
                Vec::new()
            } else {
                merge_batch(&mut j, batch.items, &files, batch.stopped_early)
            }
        };
        if !fixed.is_empty() {
            let (lib, name) = (lib.clone(), name.clone());
            let update = MetaUpdate {
                files: fixed,
                renumber: true,
                ..MetaUpdate::default()
            };
            off(move || update_meta(lib.paths(), lib.key(), &name, update))
                .await?
                .map_err(|e| lib_failed(&e))?;
        }
        if lock(&run.job).repair {
            self.lost_again(run, &name).await?;
        }
        self.save_soon(id);
        // A big download asks first (once): its size estimated from a few of its pictures (only when there is a size
        // limit to ask about), and the run stops before they download, until you say yes on its card.
        let sample = {
            let j = lock(&run.job);
            let sampled = j.estimate.as_ref().and_then(|e| e.avg_bytes).is_some_and(|a| a != 0.0);
            !sampled && settings.confirm_mb > 0 && estimate_of(&j).is_some_and(|e| e.pictures >= WORTH_SAMPLING)
        };
        if sample {
            self.sample_sizes(run, stop).await?;
        }
        let mut j = lock(&run.job);
        // a download begun while its pages were read counts whole, what it saved too: the question it was held for
        let big = if took {
            over(&whole_of(&j), settings) && !pending_of(&j).is_empty()
        } else {
            too_big_to_start(&j, settings)
        };
        if j.confirm != Some(Confirm::Yes) && big {
            j.confirm = Some(Confirm::Ask);
            j.complete = true; // the question is on the card; a yes needs no second read of the pages
            stop.stop(StopWhy::Ask);
            return Err(stop.reason().unwrap_or(StopWhy::Ask));
        }
        j.complete = true;
        Ok(())
    }

    /// A repair's pictures the job counts as there (saved, or already in the gallery) whose file is gone with no
    /// `.deleted` copy and no tombstone: fetched again. One set aside stays as it is.
    async fn lost_again(&self, run: &JobRun, name: &str) -> Result<(), StopWhy> {
        let files: Vec<String> = lock(&run.job)
            .items
            .iter()
            .filter(|i| matches!(i.status, ItemStatus::Saved | ItemStatus::Duplicate))
            .filter_map(|i| i.file.clone())
            .collect();
        let (lib, name) = (self.ctx.lib.clone(), name.to_string());
        let lost: HashSet<String> = off(move || {
            let purged = lib.purged(&name);
            files
                .into_iter()
                .filter(|f| lost_on_disk(&lib, &name, f, purged.as_ref()))
                .collect()
        })
        .await?;
        for i in &mut lock(&run.job).items {
            if matches!(i.status, ItemStatus::Saved | ItemStatus::Duplicate)
                && i.file.as_ref().is_some_and(|f| lost.contains(f))
            {
                i.reset();
            }
        }
        Ok(())
    }

    /// `sampleSizes`: a few pictures' sizes (the start of each is read, then it hangs up) and how long they took at
    /// the site's pace.
    async fn sample_sizes(&self, run: &JobRun, stop: &Stop) -> Result<(), StopWhy> {
        let picks: Vec<(String, String)> = {
            let j = lock(&run.job);
            let archive = run.archive.as_ref().filter(|_| !j.ignore_archive).map(|a| lock(a));
            // a picture the archive keeps back is never asked for, not even for its size
            let kept_back = |i: &JobItem| {
                i.replaces.is_none()
                    && archive.as_ref().is_some_and(|a| {
                        a.has_any(
                            &archive_ids(i.item.variants.iter().map(String::as_str)),
                            self.ctx.lib.key(),
                        )
                    })
            };
            j.items
                .iter()
                .filter(|i| i.status == ItemStatus::Pending && !kept_back(i))
                .filter_map(|i| {
                    let u = i.item.variants.first()?;
                    Some((u.clone(), i.item.shown_on.clone().unwrap_or_else(|| i.item.via.clone())))
                })
                .take(SAMPLE)
                .collect()
        };
        let Some((first, _)) = picks.first() else {
            return Ok(());
        };
        let started = Instant::now();
        let mut sizes = Vec::new();
        // ponytail: probed one after another; the site's lane spaces them anyway
        for (u, from) in &picks {
            if let Some(b) = probe(&self.ctx, u, Some(from), stop)
                .await
                .and_then(|p| p.bytes)
                .filter(|b| *b > 0)
            {
                sizes.push(b);
            }
        }
        if let Some(why) = stop.reason() {
            return Err(why);
        }
        let gap = {
            let hints = self.ctx.net.hints(&site(first));
            let settings = self.ctx.settings.read().unwrap_or_else(PoisonError::into_inner);
            let own = lock(&self.ctx.own_pace);
            Pace {
                settings: &settings,
                own: &own,
                hints: hints.as_ref(),
            }
            .gap_for(&site(first), Kind::Image)
        };
        #[allow(clippy::cast_precision_loss)]
        let (avg, took) = (
            (!sizes.is_empty()).then(|| sizes.iter().sum::<u64>() as f64 / sizes.len() as f64),
            started.elapsed().as_secs_f64() * 1000.0 / picks.len() as f64,
        );
        let mut j = lock(&run.job);
        #[allow(clippy::cast_precision_loss)]
        let ms_per_picture = j.estimate.as_ref().map_or((gap as f64).max(took), |e| e.ms_per_picture);
        j.estimate = Some(Estimate {
            avg_bytes: avg,
            ms_per_picture,
        });
        Ok(())
    }

    /// `downloadPictures`: the pending pictures, four at a time and whole pictures per site at most its pictures at
    /// once. The library's index is synced once per run before the first picture (an address saved in another gallery
    /// is then seen). After each save its 480 px thumbnail is made, outside the picture's slot. A job-ending error
    /// lets the pictures on their way finish, then ends the run; so does one the caller puts in `ended`.
    #[allow(clippy::too_many_arguments)] // two callers, each with the run's state
    async fn download_pictures(
        self: &Arc<Self>,
        id: &str,
        run: &Arc<JobRun>,
        offsets: Vec<u32>,
        near: Option<Arc<Mutex<NearIndex>>>,
        stop: &Stop,
        synced: &mut bool,
        ended: &Arc<Mutex<Option<StopWhy>>>,
    ) -> Result<(), StopWhy> {
        if offsets.is_empty() {
            return Ok(());
        }
        if !*synced {
            let lib = self.ctx.lib.clone();
            let _ = off(move || lib.sync()).await?;
            *synced = true;
        }
        let queue = Arc::new(Mutex::new(VecDeque::from(offsets)));
        let gate = Arc::new(Gate::default());
        let mut workers = tokio::task::JoinSet::new();
        for _ in 0..ITEM_CONCURRENCY {
            let (me, run, queue, gate, ended, near, stop) = (
                self.clone(),
                run.clone(),
                queue.clone(),
                gate.clone(),
                ended.clone(),
                near.clone(),
                stop.clone(),
            );
            let id = id.to_string();
            workers.spawn(async move {
                loop {
                    if stop.is_stopped() || lock(&ended).is_some() {
                        return;
                    }
                    let Some(offset) = lock(&queue).pop_front() else {
                        return;
                    };
                    let picked = {
                        let j = lock(&run.job);
                        let url = j.url.clone();
                        j.items
                            .iter()
                            .find(|i| i.item.offset == offset && i.status == ItemStatus::Pending)
                            .cloned()
                            .map(|i| (site(i.item.variants.first().unwrap_or(&url)), i))
                    };
                    let Some((at, mut item)) = picked else {
                        continue;
                    };
                    if !gate.enter(&me.ctx, &at, &stop).await {
                        return;
                    }
                    let permit = tokio::select! {
                        p = me.pictures.clone().acquire_owned() => p.ok(),
                        () = stop.stopped() => None,
                    };
                    let Some(permit) = permit else {
                        gate.leave();
                        return;
                    };
                    let got = download_item(&me.ctx, &run, &mut item, near.as_deref(), &stop).await;
                    drop(permit);
                    gate.leave();
                    let saved = match got {
                        Ok(saved) => saved,
                        Err(why) => {
                            lock(&ended).get_or_insert(why);
                            return;
                        }
                    };
                    let name = {
                        let mut j = lock(&run.job);
                        let kept_back = archived(&item);
                        if let Some(slot) = j.items.iter_mut().find(|i| i.item.offset == offset) {
                            *slot = item;
                        }
                        if kept_back {
                            note_archived(&mut j);
                        }
                        j.name.clone()
                    };
                    me.save_soon(&id);
                    if let (Some(file), Some(name)) = (saved, name) {
                        let lib = me.ctx.lib.clone();
                        // else made on first view
                        let _ = tokio::task::spawn_blocking(move || lib.thumbnail(&name, &file, Size::Normal)).await;
                    }
                }
            });
        }
        while workers.join_next().await.is_some() {}
        if let Some(why) = stop.reason() {
            return Err(why);
        }
        lock(ended).take().map_or(Ok(()), Err)
    }
}

/// Favourites reads: they share the engine's `Net` (the per-host page lanes), own pace and job list.
impl Inner {
    fn find_run(&self, id: &str) -> Option<Arc<FindRun>> {
        lock(&self.finds).runs.iter().find(|r| r.id == id).cloned()
    }

    /// Waits until no other start of the folder is under way, then holds its slot.
    fn claim(&self, key: &str) -> Claim<'_> {
        let mut finds = lock(&self.finds);
        while finds.starting.contains(key) {
            finds = self
                .finds_changed
                .wait_timeout(finds, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        finds.starting.insert(key.to_string());
        Claim {
            inner: self,
            key: key.to_string(),
        }
    }

    /// Waits (until `deadline`) for a read's task to end, its last save done; `false` when it didn't.
    fn wait_ended(&self, run: &FindRun, deadline: Instant) -> bool {
        let mut finds = lock(&self.finds);
        while !run.ended.load(Ordering::SeqCst) {
            if Instant::now() >= deadline {
                return false;
            }
            finds = self
                .finds_changed
                .wait_timeout(finds, Duration::from_millis(50))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }

    /// The view as the app sees it: with where its galleries are now, and a newer number.
    fn publish(&self, run: &FindRun, read: &FavouritesRead) {
        self.edit_view(run, |v| *v = read.clone());
    }

    /// The published view changed in one step under its slot's lock, so a newer view (a read's last) landing
    /// meanwhile is never written over by an older copy: then relabelled and numbered anew.
    fn edit_view(&self, run: &FindRun, f: impl FnOnce(&mut FavouritesRead)) {
        let mut slot = lock(&run.view);
        let mut v = (**slot).clone();
        f(&mut v);
        relabel(&mut v, &lock(&self.known), &run.words);
        v.seq = self.find_seq.fetch_add(1, Ordering::SeqCst) + 1;
        *slot = Arc::new(v);
    }

    /// `knownWhere`: the library's sources (as indexed) and the download list's addresses, and every kept read's view
    /// published again with them.
    fn refresh_known(&self) {
        let runs: Vec<Arc<FindRun>> = lock(&self.finds).runs.clone();
        if runs.is_empty() {
            return; // each start works it out afresh
        }
        self.store_known();
        for r in runs {
            self.edit_view(&r, |_| {
                let pause = REFRESH_PAUSE_MS.load(Ordering::Relaxed);
                if pause > 0 {
                    std::thread::sleep(Duration::from_millis(pause));
                }
            });
        }
    }

    fn store_known(&self) -> Arc<Where> {
        // an index that can't be read now: what was known before stands, rather than "nowhere" for everything
        // the engine's view: a hidden gallery's address is in the library too
        let Ok(galleries) = self.ctx.lib.every_gallery() else {
            return lock(&self.known).clone();
        };
        let library: Vec<String> = galleries.into_iter().flat_map(|g| g.sources).collect();
        let list: Vec<String> = lock(&self.jobs).values().map(|j| lock(j).url.clone()).collect();
        let w = Arc::new(where_in(&library, &list));
        *lock(&self.known) = w.clone();
        w
    }

    fn folder_view(&self, url: &str) -> Result<Option<FavouritesRead>, LibraryError> {
        let Some(kind) = list_page_of(url) else {
            return Ok(None);
        };
        let Ok(key) = folder_id(url, kind) else {
            return Ok(None);
        };
        // a kept read's state is newer than its file while it puts it away
        let cached = lock(&self.finds).cache.get(&key).cloned();
        let state = match cached {
            Some(s) => s,
            None => match peek_folder(&self.ctx.lib, url, kind)? {
                Some(s) => s,
                None => return Ok(None),
            },
        };
        let settings = self.fresh_settings()?;
        let words = TitleWords {
            skip: settings.skip_words,
            only: settings.only_words,
        };
        let known = self.store_known();
        let Ok(run) = Run::new(url, state, false, (*known).clone(), words) else {
            return Ok(None);
        };
        let mut read = run.read;
        view(&run.state, &mut read, &run.where_, &run.words);
        read.seq = self.find_seq.fetch_add(1, Ordering::SeqCst) + 1;
        read.finished = true;
        Ok(Some(read))
    }

    fn find(self: &Arc<Self>, url: &str, how: FindHow) -> Result<Arc<FavouritesRead>, String> {
        if self.closing.load(Ordering::SeqCst) {
            return Err(CLOSING_TRY.into());
        }
        if self.ctx.net.paused() {
            return Err(PAUSED.into());
        }
        let kind = list_page_of(url).ok_or_else(|| format!("Not a favourites folder or organizer: {url}"))?;
        let key = folder_id(url, kind)?;
        let _claim = self.claim(&key);
        let v = self.begin(url, kind, &key, how)?;
        // a read still running (or held by a check) answers with its view: only a new read is noted
        if !v.finished || v.error.is_some() {
            let (k, now) = (history::Kind::of_list_page(kind.what), clock_ms());
            let o = read_outcome(&v);
            self.note(|h| h.record(k, url, None, o.unwrap_or(Outcome::Queued), now));
        }
        Ok(v)
    }

    /// `begin`: the folder's last read answered when it still runs or the site stopped it (unless told to go on);
    /// else a new read of the folder as kept, spawned on the engine's runtime.
    fn begin(
        self: &Arc<Self>,
        url: &str,
        kind: &'static ListPage,
        key: &str,
        how: FindHow,
    ) -> Result<Arc<FavouritesRead>, String> {
        let last = lock(&self.finds).runs.iter().rev().find(|r| r.key == key).cloned();
        if let Some(last) = last {
            let mut v = last.view();
            // its last view is out but its task is still putting the state away: a start in that moment waits for
            // it, else Carry on would be answered with the old read
            if v.finished && !last.ended.load(Ordering::SeqCst) {
                self.wait_ended(&last, Instant::now() + Duration::from_secs(5));
                v = last.view();
            }
            if !last.ended.load(Ordering::SeqCst) || (v.check.is_some() && !how.carry_on && !how.retry) {
                return Ok(v);
            }
        }
        let cached = lock(&self.finds).cache.get(key).cloned();
        let (state, problem) = match cached {
            Some(s) => (s, None),
            None => load_folder(&self.ctx.lib, url, kind).map_err(|e| e.to_string())?,
        };
        let settings = self.fresh_settings().map_err(|e| e.to_string())?;
        let words = TitleWords {
            skip: settings.skip_words,
            only: settings.only_words,
        };
        let known = self.store_known();
        let mut run = Run::new(url, state, how.retry, (*known).clone(), words.clone())?;
        run.read.id = format!("{READ_PREFIX}{}", self.find_count.fetch_add(1, Ordering::SeqCst) + 1);
        if let Some(problem) = &problem {
            // nothing to read from: said, and no request made
            run.read.finished = true;
            run.read.error = Some(problem.clone());
        }
        view(&run.state, &mut run.read, &run.where_, &run.words);
        let fr = Arc::new(FindRun {
            id: run.read.id.clone(),
            key: key.to_string(),
            stop: run.stop.clone(),
            hard: run.hard.clone(),
            words,
            view: Mutex::new(Arc::new(FavouritesRead::default())),
            ended: AtomicBool::new(problem.is_some()),
            paused: AtomicBool::new(false),
        });
        self.publish(&fr, &run.read);
        {
            let mut finds = lock(&self.finds);
            // shutdown sets `closing` before it gathers the reads under this lock: a read listed here is one it stops
            if self.closing.load(Ordering::SeqCst) {
                return Err(CLOSING_TRY.into());
            }
            // likewise `set_paused_all` sets its flag before it gathers the reads to stop
            if self.ctx.net.paused() {
                return Err(PAUSED.into());
            }
            finds.runs.push(fr.clone());
            // at most KEEP finished reads stay, the newest
            let ended: Vec<String> = finds
                .runs
                .iter()
                .filter(|r| r.ended.load(Ordering::SeqCst) && r.id != fr.id)
                .map(|r| r.id.clone())
                .collect();
            let drop: HashSet<&String> = ended.iter().take(ended.len().saturating_sub(KEEP)).collect();
            finds.runs.retain(|r| !drop.contains(&r.id));
            // an evicted read's folder state goes too, unless another kept read is of that folder: a later save to
            // disk then wins over a stale copy
            let kept: HashSet<String> = finds.runs.iter().map(|r| r.key.clone()).collect();
            finds.cache.retain(|k, _| kept.contains(k));
        }
        if problem.is_none() {
            self.spawn_read(run, fr.clone());
        }
        Ok(fr.view())
    }

    fn spawn_read(self: &Arc<Self>, mut run: Run, fr: Arc<FindRun>) {
        let to = self.recorder(fr.id.clone(), None);
        run.stop = run.stop.logged(to.clone());
        run.hard = run.hard.logged(to);
        run.hard.log(|| Step::Began {
            url: log::kept(&run.url),
        });
        let logged = run.hard.clone();
        let ended = move |v: &FavouritesRead| {
            if v.finished {
                logged.log(|| Step::Ended {
                    why: v.error.clone().filter(|_| !v.cancelled),
                });
            }
        };
        let me = self.clone();
        self.handle.spawn(async move {
            let task = tokio::spawn({
                let (me, fr) = (me.clone(), fr.clone());
                async move {
                    let tell = |r: &Run| me.publish(&fr, &r.read);
                    let rc = ReadCtx {
                        ctx: &me.ctx,
                        tell: &tell,
                    };
                    read_favourites(&rc, &mut run).await;
                    run.state
                }
            });
            if let Ok(state) = task.await {
                lock(&me.finds).cache.insert(fr.key.clone(), state);
                // the read's end on its site's health (a listing check's read too): stopped by the owner, nothing
                let v = fr.view();
                ended(&v);
                if let Some(o) = read_outcome(&v) {
                    me.note(|h| h.settle(history::Kind::of_list_page(v.what), &v.url, None, o));
                }
                // a read that failed on the library (a save) isn't the site's failure
                if let Some(o) = health::find_outcome(&v) {
                    me.note_health(site(&v.url), o).await;
                }
            } else {
                // a read that panicked still ends, as a finished read that says so; its state is not trusted
                lock(&me.finds).cache.remove(&fr.key);
                me.edit_view(&fr, |v| {
                    v.finished = true;
                    v.error = Some("The read stopped on an internal error".into());
                });
                let v = fr.view();
                ended(&v);
                if let Some(o) = read_outcome(&v) {
                    me.note(|h| h.settle(history::Kind::of_list_page(v.what), &v.url, None, o));
                }
            }
            let pause = END_PAUSE_MS.load(Ordering::Relaxed);
            if pause > 0 {
                tokio::time::sleep(Duration::from_millis(pause)).await;
            }
            fr.ended.store(true, Ordering::SeqCst);
            let _finds = lock(&me.finds);
            me.finds_changed.notify_all();
        });
    }

    /// `forgetFavourites` / `restoreFavourites`: the folder's start waited for, its running read stopped and its last
    /// save waited for, its cached state dropped, then the file set aside (or brought back).
    fn forget_or_restore(&self, url: &str, forget: bool) -> bool {
        let Some(kind) = list_page_of(url) else {
            return false;
        };
        let Ok(key) = folder_id(url, kind) else {
            return false;
        };
        let _claim = self.claim(&key);
        if forget
            && lock(&self.finds)
                .forgot
                .get(&key)
                .is_some_and(|at| at.elapsed() < Duration::from_millis(FORGET_HOLD_MS.load(Ordering::Relaxed)))
        {
            return false;
        }
        let runs: Vec<Arc<FindRun>> = lock(&self.finds)
            .runs
            .iter()
            .filter(|r| r.key == key)
            .cloned()
            .collect();
        let deadline = Instant::now() + Duration::from_secs(30);
        for r in &runs {
            if !r.ended.load(Ordering::SeqCst) {
                r.stop_now(StopWhy::Stop);
                // a read that may still save: the file isn't moved under it
                if !self.wait_ended(r, deadline) {
                    return false;
                }
            }
        }
        lock(&self.finds).cache.remove(&key);
        // nothing to answer for now: the next Find reads the folder as it now is
        for r in &runs {
            if r.view().check.is_some() {
                self.edit_view(r, |v| v.check = None);
            }
        }
        let done = if forget {
            forget_folder_file(&self.ctx.lib, url)
        } else {
            restore_folder_file(&self.ctx.lib, url)
        };
        let mut finds = lock(&self.finds);
        if forget && done {
            finds.forgot.insert(key, Instant::now());
        } else if !forget {
            finds.forgot.remove(&key);
        }
        done
    }
}

/// The gallery folder a job is writing to now or will on its own: queued, running, a subscription's check under
/// way, or waiting on a bot check or a big download's confirm (both go on from where they are). Done, failed and
/// stopped jobs aren't listed: setting their gallery aside clears their automatic retry (`galleries_set_aside`), and
/// a resume or retry by hand is refused while the gallery is in the Trash.
fn writing_to(j: &Job) -> Option<&str> {
    let waiting = (j.status == JobStatus::Failed && j.bot_check.is_some())
        || (j.status == JobStatus::Stopped && j.confirm == Some(Confirm::Ask));
    let live = matches!(j.status, JobStatus::Queued | JobStatus::Running) || j.watch.is_some() || waiting;
    j.name.as_deref().filter(|_| live)
}

/// Subscriptions: each check is an ordinary job (a gallery) or Find read (a listing) on the same lanes.
impl Inner {
    fn save_subs(&self, subs: &[Subscription]) {
        // ponytail: a failed write (a full disk) is tried again with the next change or at shutdown; nothing logs it
        let _ = watch::save(&self.ctx.lib, subs);
    }

    fn watch(
        self: &Arc<Self>,
        url: &str,
        every_hours: u32,
        night_only: bool,
        as_listing: bool,
    ) -> Result<String, String> {
        if self.closing.load(Ordering::SeqCst) {
            return Err(CLOSING_TRY.into());
        }
        let listing = self.site_listing(url);
        let kind = kind_of(url, as_listing || listing.is_some())?;
        let id = watch_id(url, self.ctx.lib.key());
        let every_hours = snap_hours(every_hours);
        let mut subs = lock(&self.subs);
        if let Some(s) = subs.iter_mut().find(|s| s.id == id) {
            s.every_hours = every_hours;
            s.night_only = night_only;
            s.next_at = Some(iso(watch::reschedule(
                &ZonedDateTime::now(),
                s,
                &self.settings().auto_retry,
                random(),
            )
            .timestamp()));
        } else {
            let now = iso_now();
            subs.push(Subscription {
                id: id.clone(),
                url: url.to_string(),
                kind,
                every_hours,
                night_only,
                paused: false,
                paused_why: None,
                last_checked: None,
                last_new: None,
                next_at: Some(now.clone()),
                fails: 0,
                bot_check: None,
                bot_check_seq: 0,
                seen: None,
                definition: listing.map(|d| d.id.clone()),
                held: Vec::new(),
                created_at: now,
            });
        }
        self.save_subs(&subs);
        drop(subs);
        let now = clock_ms();
        self.note(|h| h.record(history::Kind::Subscription, url, None, Outcome::Watching, now));
        Ok(id)
    }

    fn watch_restore(&self, mut sub: Subscription) -> Result<String, String> {
        if self.closing.load(Ordering::SeqCst) {
            return Err(CLOSING_TRY.into());
        }
        // what the engine would have made for the address, whatever the copy says
        // a page watched as a listing on the owner's word stays one
        let as_listing = sub.kind == WatchKind::Listing;
        sub.kind = kind_of(&sub.url, as_listing || self.site_listing(&sub.url).is_some())?;
        sub.id = watch_id(&sub.url, self.ctx.lib.key());
        sub.every_hours = snap_hours(sub.every_hours);
        let id = sub.id.clone();
        let mut subs = lock(&self.subs);
        if !subs.iter().any(|s| s.id == id) {
            subs.push(sub);
            self.save_subs(&subs);
        }
        Ok(id)
    }

    fn watch_act(self: &Arc<Self>, id: &str, a: WatchAction) -> bool {
        if self.closing.load(Ordering::SeqCst) {
            return false;
        }
        if a == WatchAction::FetchRest {
            return self.fetch_rest(id);
        }
        let mut subs = lock(&self.subs);
        let Some(at) = subs.iter().position(|s| s.id == id) else {
            return false;
        };
        if a == WatchAction::Remove {
            let url = subs[at].url.clone();
            self.note(|h| h.settle(history::Kind::Subscription, &url, None, Outcome::Removed));
        }
        let window = self.settings().auto_retry;
        watch::apply(&mut subs, at, a);
        match a {
            WatchAction::CheckNow => subs[at].next_at = Some(iso_now()),
            WatchAction::Every(_) | WatchAction::NightOnly(_) => {
                let s = &mut subs[at];
                s.next_at = Some(iso(
                    watch::reschedule(&ZonedDateTime::now(), s, &window, random()).timestamp()
                ));
            }
            WatchAction::Pause | WatchAction::Resume | WatchAction::Remove | WatchAction::FetchRest => {}
        }
        self.save_subs(&subs);
        true
    }

    /// **Fetch the rest**: every gallery a listing's checks held back, queued now (the owner's click, ADR 0041).
    fn fetch_rest(self: &Arc<Self>, id: &str) -> bool {
        if !lock(&self.subs).iter().any(|s| s.id == id) {
            return false;
        }
        self.queue_from(id, Vec::new(), None);
        self.save_subs(&lock(&self.subs));
        true
    }

    /// A listing check's new galleries, queued (ADR 0041): the ones earlier checks held back first, then `fresh`,
    /// until `watch::PER_CHECK` are queued new; the rest wait in the subscription's `held` for the next checks or
    /// **Fetch the rest**. Its count is the check's `last_new`.
    fn queue_found(self: &Arc<Self>, sid: &str, fresh: Vec<String>) -> u32 {
        self.queue_from(sid, fresh, Some(watch::PER_CHECK))
    }

    /// Queues the subscription's held galleries, then `fresh`, until `limit` are queued new (all with `None`), and
    /// publishes the queued ones as found; their count. `held` is never taken out while `add_one` runs (without the
    /// subscriptions' lock): the write-back drops what was tried and adds only `fresh` ones untried, so a check or a
    /// Fetch the rest meanwhile loses nothing and gets nothing it queued back (`watch::held_after`). One a shutdown
    /// took back stays held.
    fn queue_from(self: &Arc<Self>, sid: &str, fresh: Vec<String>, limit: Option<usize>) -> u32 {
        let held = lock(&self.subs)
            .iter()
            .find(|s| s.id == sid)
            .map_or_else(Vec::new, |s| s.held.clone());
        let all = watch::candidates(&held, fresh.clone());
        let (mut queued, mut done) = (Vec::new(), HashSet::new());
        for u in &all {
            if limit.is_some_and(|l| queued.len() >= l) {
                break;
            }
            match self.add_one(u, &AddOptions::default(), None) {
                Ok(a) if !a.existed => {
                    queued.push(u.clone());
                    done.insert(u.clone());
                }
                // a shutdown under way took it back: still waiting
                Err(e) if e == CLOSING => {}
                _ => {
                    done.insert(u.clone());
                }
            }
        }
        if let Some(s) = lock(&self.subs).iter_mut().find(|s| s.id == sid) {
            s.held = watch::held_after(&s.held, &held, fresh, &done);
        }
        let n = u32::try_from(queued.len()).unwrap_or(u32::MAX);
        if !queued.is_empty() {
            self.ctx.lib.publish(Event::SubscriptionFound {
                subscription: sid.to_string(),
                galleries: queued,
            });
        }
        self.refresh_known();
        self.run_queue();
        n
    }

    /// Sites holding their subscriptions: a download waiting on a bot check, a Find read the site stopped with one,
    /// or a listing check that met one (kept on the subscription, so a restart doesn't forget it). A query only:
    /// `clear_got_past` lets a subscription's record go.
    fn held_sites(&self) -> HashSet<String> {
        let mut held = Inner::paused_sites(&lock(&self.jobs));
        // only the newest read of each site counts: an older one that met a check stays listed (Carry on starts a new
        // read), but a newer read of the site means the owner got past it
        let mut newest: HashMap<String, (u64, Option<String>)> = HashMap::new();
        for r in &lock(&self.finds).runs {
            let v = r.view();
            let n = read_number(&v.id);
            let at = newest.entry(site(&v.url)).or_insert((n, None));
            if n >= at.0 {
                *at = (n, v.check.as_ref().map(|c| c.site.clone()));
            }
        }
        held.extend(newest.into_values().filter_map(|(_, check)| check));
        held.extend(lock(&self.subs).iter().filter_map(|s| s.bot_check.clone()));
        held
    }

    /// A Find read on a held site that started after the check was met and ended cleanly means the owner got past
    /// the check: the subscription's record goes (the tick calls it before asking what is due).
    fn clear_got_past(&self) {
        // by site, the newest read that ended cleanly
        let mut clean: HashMap<String, u64> = HashMap::new();
        for r in &lock(&self.finds).runs {
            let v = r.view();
            if v.check.is_none() && v.finished && v.error.is_none() && !v.cancelled {
                let at = clean.entry(site(&v.url)).or_default();
                *at = (*at).max(read_number(&v.id));
            }
        }
        let mut subs = lock(&self.subs);
        let mut cleared = false;
        for s in subs.iter_mut() {
            if s.bot_check
                .as_ref()
                .is_some_and(|b| clean.get(b).is_some_and(|&n| n > s.bot_check_seq))
            {
                s.bot_check = None;
                cleared = true;
            }
        }
        if cleared {
            self.save_subs(&subs);
        }
    }

    /// Subscriptions whose check is under way: a job carrying its id (queued, running, or waiting on a bot check), or
    /// a listing read.
    fn checks_running(&self) -> HashSet<String> {
        let mut out: HashSet<String> = lock(&self.jobs)
            .values()
            .filter_map(|j| lock(j).watch.clone())
            .collect();
        out.extend(lock(&self.listing_checks).iter().cloned());
        out
    }

    fn watch_due(self: &Arc<Self>, now: &ZonedDateTime) {
        // paused: a due check waits, its schedule and failures as they are, for the first tick after Resume
        if self.closing.load(Ordering::SeqCst) || self.ctx.net.paused() {
            return;
        }
        self.clear_got_past();
        let (held, running) = (self.held_sites(), self.checks_running());
        let Some(s) = watch::due(&now.timestamp(), &lock(&self.subs), &held, &running).cloned() else {
            return;
        };
        match s.kind {
            WatchKind::Gallery => self.check_gallery(&s),
            // a page that is neither a favourites folder nor an organizer was watched as a listing of galleries
            WatchKind::Listing if self.site_listing(&s.url).is_some() || list_page_of(&s.url).is_none() => {
                self.check_site_listing(&s);
            }
            WatchKind::Listing => self.check_listing(&s),
        }
    }

    /// A gallery check: the gallery's own job picked up again (one job per address), read from the first page for
    /// what is new. The archive is honoured, whatever a past download ticked.
    fn check_gallery(self: &Arc<Self>, s: &Subscription) {
        let added = match self.add_one(&s.url, &AddOptions::default(), None) {
            Ok(a) => a,
            Err(e) => {
                self.report(&s.id, Checked::Failed(e), &ZonedDateTime::now());
                return;
            }
        };
        if let Some(job) = self.job(&added.id) {
            let mut j = lock(&job);
            j.watch = Some(s.id.clone());
            let (status, complete) = added.before.unwrap_or((JobStatus::Queued, false));
            // a download already running, or queued and not yet run, is left as it is (its archive tick too): its end
            // counts as the check
            if added.before.is_none() || !matches!(status, JobStatus::Running | JobStatus::Queued) {
                // stopping after known pages only when the last walk reached the end: after one that was cut off,
                // the whole gallery is read, so its unread end isn't skipped for good
                j.fresh = complete;
                j.ignore_archive = false;
                j.complete = false;
                j.status = JobStatus::Queued;
                j.error = None;
            }
        }
        // shutdown's last save may be done: a job file written now would outlive it
        if self.closing.load(Ordering::SeqCst) {
            return;
        }
        self.save_now(&added.id);
        self.refresh_known();
        self.run_queue();
    }

    /// A listing check: a new read of the folder through Find (known photos aren't read again). When it ends, the
    /// galleries it found that the subscription hasn't seen, that aren't in the library or the list, and no skip word
    /// holds back, are queued, at most `watch::PER_CHECK` a check (`queue_found`). The first clean check is the
    /// baseline: it queues nothing.
    fn check_listing(self: &Arc<Self>, s: &Subscription) {
        let read = match self.find(&s.url, FindHow::default()) {
            Ok(r) => r,
            // paused as it began: not a failure, still due
            Err(e) if e == PAUSED => return,
            Err(e) => {
                self.report(&s.id, Checked::Failed(e), &ZonedDateTime::now());
                return;
            }
        };
        lock(&self.listing_checks).insert(s.id.clone());
        let (me, sid) = (self.clone(), s.id.clone());
        self.handle.spawn_blocking(move || {
            let run = me.find_run(&read.id);
            if let Some(r) = &run {
                while !me.wait_ended(r, Instant::now() + Duration::from_secs(1)) {
                    if me.closing.load(Ordering::SeqCst) {
                        break;
                    }
                }
            }
            // asked of the read itself, not of the pause now: a Resume since, or an owner's Stop before, changes
            // nothing
            let paused = run.as_ref().is_some_and(|r| r.paused.load(Ordering::SeqCst));
            let view = run.map_or(read, |r| r.view());
            // stopped by a shutdown: checked again after the next start; by Pause everything: still due, checked at
            // the first tick after Resume; a check: the site is held until the owner gets past it; stopped by the
            // owner: no failure, the next check at its usual time
            let outcome = if me.closing.load(Ordering::SeqCst) || (view.cancelled && paused) {
                None
            } else if let Some(c) = &view.check {
                Some(Checked::BotCheck(c.site.clone()))
            } else if view.cancelled && view.error.is_none() {
                Some(Checked::Stopped(0))
            } else if let Some(e) = &view.error {
                Some(Checked::Failed(e.clone()))
            } else {
                // the first clean check is the baseline: what the folder lists when watching starts counts as seen,
                // so only galleries added after it are queued
                let seen = lock(&me.subs).iter().find(|s| s.id == sid).and_then(|s| s.seen.clone());
                let listed: Vec<String> = view.galleries.iter().map(|g| g.url.clone()).collect();
                let urls: Vec<String> = match &seen {
                    None => Vec::new(),
                    Some(seen) => {
                        let seen: HashSet<&String> = seen.iter().collect();
                        view.galleries
                            .iter()
                            .filter(|g| g.known.is_none() && g.skipped.is_none() && !seen.contains(&g.url))
                            .map(|g| g.url.clone())
                            .collect()
                    }
                };
                {
                    let mut subs = lock(&me.subs);
                    if let Some(s) = subs.iter_mut().find(|s| s.id == sid) {
                        let all = s.seen.get_or_insert_with(Vec::new);
                        let had: HashSet<String> = all.iter().cloned().collect();
                        all.extend(listed.into_iter().filter(|u| !had.contains(u)));
                    }
                }
                Some(Checked::Done(me.queue_found(&sid, urls)))
            };
            if let Some(o) = outcome {
                if let Checked::BotCheck(_) = o {
                    let mut subs = lock(&me.subs);
                    if let Some(s) = subs.iter_mut().find(|s| s.id == sid) {
                        s.bot_check_seq = read_number(&view.id);
                    }
                }
                me.report(&sid, o, &ZonedDateTime::now());
            }
            lock(&me.listing_checks).remove(&sid);
        });
    }

    /// A job's end: when it was a subscription's check, the subscription hears how it went, then the job is an
    /// ordinary download again. A shutdown or a bot check reports nothing: the check goes on after the next start, or
    /// once the owner got past the check and pressed Retry.
    fn check_ended(&self, job: &Shared) {
        let (sid, outcome) = {
            let j = lock(job);
            let Some(sid) = j.watch.clone() else { return };
            let added = j.added.unwrap_or(0);
            let outcome = match j.status {
                JobStatus::Queued => return,
                JobStatus::Failed if j.bot_check.is_some() => return,
                JobStatus::Done => Checked::Done(added),
                JobStatus::Failed => Checked::Failed(
                    j.error
                        .clone()
                        .unwrap_or_else(|| "The check stopped on an error".into()),
                ),
                JobStatus::Stopped | JobStatus::Running => Checked::Stopped(added),
            };
            (sid, outcome)
        };
        self.report(&sid, outcome, &ZonedDateTime::now());
        let mut j = lock(job);
        j.watch = None;
        j.fresh = false;
    }

    /// A check's end on its subscription: when it ran, what it found, failures in a row (paused at
    /// `SELF_PAUSE_AFTER`, with the reason) and when the next check is due. Then saved.
    fn report(&self, sid: &str, outcome: Checked, now: &ZonedDateTime) {
        let window = self.settings().auto_retry;
        let mut subs = lock(&self.subs);
        let Some(s) = subs.iter_mut().find(|s| s.id == sid) else {
            return; // removed meanwhile
        };
        s.last_checked = Some(iso(now.timestamp()));
        match outcome {
            Checked::Done(n) => {
                s.last_new = Some(n);
                s.fails = 0;
            }
            Checked::Stopped(n) => s.last_new = Some(n),
            // not a failure, and no new check is due until the owner got past it (`held_sites`)
            Checked::BotCheck(site) => {
                s.bot_check = Some(site);
                s.last_new = Some(0);
            }
            Checked::Failed(why) => {
                s.last_new = Some(0);
                s.fails = s.fails.saturating_add(1);
                if s.fails >= SELF_PAUSE_AFTER {
                    s.paused = true;
                    s.paused_why = Some(format!(
                        "Paused after {SELF_PAUSE_AFTER} checks in a row went wrong. The last one: {why}"
                    ));
                }
            }
        }
        s.next_at = Some(iso(next_check(now, s, &window, random()).timestamp()));
        self.save_subs(&subs);
    }
}

/// Site definitions: which one reads an address, a family probed once per site, Tests and listings.
impl Inner {
    /// What `prefs.json` remembers for `url`'s site, from a copy read once and dropped whenever the engine writes
    /// it (`forget_site_prefs`): a batch of a thousand addresses doesn't decrypt the file a thousand times.
    fn remembered(&self, url: &str) -> sites::Remembered {
        let mut cached = lock(&self.site_prefs);
        let all = cached.get_or_insert_with(|| sites::site_prefs(&self.ctx.lib));
        sites::remembered_in(all, &site(url))
    }

    fn forget_site_prefs(&self) {
        *lock(&self.site_prefs) = None;
    }

    fn hook(&self) -> Option<Arc<dyn SiteHook>> {
        self.site_hook.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The plugin site with this id, on, with its hook: `None` without a hook (the CLI), or when it is off or gone.
    fn plugin_by_id(&self, id: &str) -> Option<PluginRead> {
        let hook = self.hook()?;
        let site = read(&self.sites).plugin_on(id)?.clone();
        Some(PluginRead { hook, site })
    }

    /// The plugin site that reads `url`, when one does.
    fn plugin_read(&self, url: &str) -> Option<PluginRead> {
        match self.resolve(url) {
            Resolved::Plugin(p) => self.plugin_by_id(p.id()),
            _ => None,
        }
    }

    /// Which definition reads `url`. A family that answered on the site before reads it; families asked there that
    /// didn't answer aren't asked again, and when none is left the page reader reads it (a Test asks anew:
    /// `resolve_fresh`).
    fn resolve(&self, url: &str) -> Resolved {
        let r = self.remembered(url);
        match read(&self.sites).resolve(url, r.definition.as_deref()) {
            Resolved::Probe(candidates) => {
                if let Some(d) = candidates.iter().find(|d| r.families.get(&d.id) == Some(&true)) {
                    return Resolved::Def(d.clone());
                }
                // an older library remembered one "not here" for every family
                if r.detected && r.families.is_empty() {
                    return Resolved::Scraper;
                }
                let left: Vec<_> = candidates
                    .into_iter()
                    .filter(|d| !r.families.contains_key(&d.id))
                    .collect();
                if left.is_empty() {
                    Resolved::Scraper
                } else {
                    Resolved::Probe(left)
                }
            }
            r => r,
        }
    }

    fn resolve_fresh(&self, url: &str) -> Resolved {
        read(&self.sites).resolve(url, self.remembered(url).definition.as_deref())
    }

    /// The definition that reads `url` when it lists galleries (`[listing]`).
    fn site_listing(&self, url: &str) -> Option<Arc<SiteDef>> {
        match self.resolve(url) {
            Resolved::Def(d) if d.listing.is_some() => Some(d),
            _ => None,
        }
    }

    fn reload_sites(&self) -> Vec<DefError> {
        self.forget_site_prefs();
        let lib = &self.ctx.lib;
        let mut reg = sites::load(lib);
        if let Some(h) = self.hook() {
            reg.set_plugin_sites(h.sites());
        }
        let errors = reg.errors().to_vec();
        *self.sites.write().unwrap_or_else(PoisonError::into_inner) = reg;
        errors
    }

    /// The definition a run reads its gallery with. A job without one whose site's families haven't been asked
    /// asks them now (one request each, at most two), and the answer is remembered for the site, a match or none;
    /// a bot check or a rate limit ends the run as the walk's would, deciding nothing. A definition switched off or
    /// gone since fails the job, saying so.
    async fn job_definition(&self, job: &Shared, stop: &Stop) -> Result<Option<Arc<SiteDef>>, StopWhy> {
        let (url, id) = {
            let j = lock(job);
            (j.url.clone(), j.definition.clone())
        };
        if id.is_none() {
            // one probe per site at a time: a job starting beside another on a new site waits for its answer, then
            // resolves again (remembered by then)
            let gate = lock(&self.probing).entry(site(&url)).or_default().clone();
            let _probing = tokio::select! {
                g = gate.lock_owned() => g,
                () = stop.stopped() => return Err(stop.reason().unwrap_or(StopWhy::Stop)),
            };
            let (found, asked) = match self.resolve(&url) {
                Resolved::Probe(candidates) => {
                    let ids = |n: usize| candidates.iter().take(n).map(|d| d.id.clone()).collect::<Vec<_>>();
                    match sites::walk::probe(&self.ctx.net, &candidates, &url, stop)
                        .await
                        .map_err(|e| walk_failed(e, stop))?
                    {
                        // the ones before it answered no; one after it wasn't asked
                        Probed::Found(d) => {
                            let at = candidates.iter().position(|c| c.id == d.id).unwrap_or(0);
                            (Some(d), ids(at + 1))
                        }
                        Probed::NotThere => (None, ids(2)),
                        // a server error or a refusal isn't an answer: the page reader this time, and asked again
                        // next
                        Probed::Unsure => return Ok(None),
                    }
                }
                // a family assigned to (or detected for) the site since it was added; a site definition written
                // later doesn't take over a download the page reader started
                Resolved::Def(d) if d.kind == DefKind::Family && d.list.is_some() => {
                    lock(job).definition = Some(d.id.clone());
                    return Ok(Some(d));
                }
                _ => return Ok(None),
            };
            if let Some(why) = stop.reason() {
                return Err(why);
            }
            let (lib, s, found_id) = (self.ctx.lib.clone(), site(&url), found.as_ref().map(|d| d.id.clone()));
            off(move || sites::remember_detected(&lib, &s, found_id.as_deref(), &asked))
                .await?
                .map_err(|e| lib_failed(&e))?;
            self.forget_site_prefs();
            let Some(d) = found else { return Ok(None) };
            lock(job).definition = Some(d.id.clone());
            return Ok(Some(d));
        }
        let Some(id) = id else { return Ok(None) };
        if id.starts_with(hook::PREFIX) {
            if let Some(p) = self.plugin_by_id(&id) {
                return Ok(Some(p.site.as_def()));
            }
            let reg = read(&self.sites);
            let name = reg
                .plugin_sites()
                .iter()
                .find(|p| p.id() == id)
                .map_or(id.as_str(), |p| p.name.as_str());
            return Err(failed(
                &format!(
                    "The plugin site {name} is off or gone. Turn it on in Plugins or Sites, or remove this download"
                ),
                Some(FailReason::Plugin),
            ));
        }
        let reg = read(&self.sites);
        if let Some(d) = reg.on(&id) {
            return Ok(Some(d.clone()));
        }
        let name = reg.get(&id).map_or(id.as_str(), |d| d.name.as_str());
        Err(failed(
            &format!("The site definition {name} is off or gone. Turn it on in Sites, or remove this download"),
            None,
        ))
    }

    /// `Downloads::test_text`'s walk: the definition must read `url`; with `fetch`, the Test's budget at the site's
    /// pace, else no request.
    async fn test_text(
        &self,
        def: SiteDef,
        url: &str,
        kept: TestCache,
        fetch: bool,
        stop: &Stop,
    ) -> (SiteTest, TestCache) {
        let said = |problem: String| SiteTest {
            definition: Some(def.id.clone()),
            problem: Some(problem),
            ..SiteTest::default()
        };
        if let Err(e) = downloadable(url) {
            return (said(e.replace(url, &redact(url))), kept);
        }
        let reads = url::Url::parse(url).is_ok_and(|u| {
            (def.kind == DefKind::Family || def.matches_host(u.host_str().unwrap_or(""))) && def.matches_path(&u)
        });
        if !reads {
            return (
                said(format!(
                    "This definition doesn't read {}: its `hosts` or `paths` don't match it",
                    redact(url)
                )),
                kept,
            );
        }
        let _hints = fetch.then(|| self.ctx.net.hold_hints(&site(url), sites::hints(&def)));
        sites::walk::test(&self.ctx.net, &def, url, stop, TEST_BUDGET, !fetch, kept).await
    }

    async fn test_site(&self, url: &str, stop: &Stop) -> Result<SiteTest, String> {
        downloadable(url)?;
        let (def, asked) = match self.resolve_fresh(url) {
            Resolved::Def(d) => (d, 0),
            Resolved::Plugin(p) => {
                let Some(r) = self.plugin_by_id(p.id()) else {
                    return Ok(SiteTest {
                        definition: Some(p.id().to_string()),
                        problem: Some("The plugin isn't running".into()),
                        ..SiteTest::default()
                    });
                };
                // a Test writes nothing: no health, no remembered site
                return Ok(hook::test(&self.ctx.net, &r, url, stop).await);
            }
            Resolved::Probe(candidates) => match probe_counted(&self.ctx.net, &candidates, url, stop).await {
                // a Test only reports: what it finds is never remembered for the site (the owner assigns it)
                (Ok(Probed::Found(d)), asked) => (d, asked),
                (Err(e), _) => {
                    return Ok(SiteTest {
                        problem: Some(e.to_string()),
                        ..SiteTest::default()
                    });
                }
                (Ok(Probed::Unsure), _) => {
                    return Ok(SiteTest {
                        problem: Some("The site didn't answer clearly whether a site family runs there".into()),
                        ..SiteTest::default()
                    });
                }
                (Ok(Probed::NotThere), _) => {
                    return Ok(SiteTest {
                        problem: Some("None of the site families answered at this address".into()),
                        ..SiteTest::default()
                    });
                }
            },
            Resolved::Scraper => {
                return Ok(SiteTest {
                    page_reader: true,
                    ..SiteTest::default()
                });
            }
        };
        let _hints = self.ctx.net.hold_hints(&site(url), sites::hints(&def));
        Ok(sites::walk::test(
            &self.ctx.net,
            &def,
            url,
            stop,
            TEST_BUDGET.saturating_sub(asked),
            false,
            TestCache::new(),
        )
        .await
        .0)
    }

    /// A listing's galleries: by its site's own `[listing]`, else (the owner asked for this page's galleries) by the
    /// generic listing, the links matching the owner's gallery pattern.
    /// One outcome on a site's health, off the async threads. None once the engine is closing: a lock, quit or
    /// conversion may have the library elsewhere by the time it would land.
    async fn note_health(self: &Arc<Self>, at: String, o: Result<(), health::Cause>) {
        let me = self.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let pause = HEALTH_PAUSE_MS.load(Ordering::Relaxed);
            if pause > 0 {
                std::thread::sleep(Duration::from_millis(pause));
            }
            if !me.closing.load(Ordering::SeqCst) {
                let _ = health::record(&me.ctx.lib, &at, o, clock_ms());
            }
        })
        .await;
    }

    /// A listing's galleries, its steps in the Log under `id` (the subscription's, or the read's own).
    async fn read_listing(
        self: &Arc<Self>,
        id: &str,
        url: &str,
        stop: &Stop,
        seen: Option<&HashSet<String>>,
    ) -> Result<Vec<(String, Option<String>)>, WalkError> {
        let stop = &stop.logged(self.recorder(id.to_string(), None));
        stop.log(|| Step::Began { url: log::kept(url) });
        let got = self.read_listing_logged(url, stop, seen).await;
        if let Err(WalkError::Net(NetError::BotCheck { url, message, .. })) = &got {
            stop.log(|| Step::Check {
                url: log::kept(url),
                words: message.clone(),
            });
        }
        stop.log(|| Step::Ended {
            why: got
                .as_ref()
                .err()
                .filter(|_| !stop.is_stopped())
                .map(ToString::to_string),
        });
        got
    }

    async fn read_listing_logged(
        self: &Arc<Self>,
        url: &str,
        stop: &Stop,
        seen: Option<&HashSet<String>>,
    ) -> Result<Vec<(String, Option<String>)>, WalkError> {
        if let Some(p) = self.plugin_read(url) {
            // nothing a plugin returns is logged: only that a plugin read it
            stop.log(|| Step::Plugin);
            let got = hook::listing(&self.ctx.net, &p, url, &stop.unlogged()).await;
            if let Some(o) = health::walk_outcome(&got).filter(|_| !stop.is_stopped()) {
                self.note_health(site(url), o).await;
            }
            return Ok(got?.into_iter().map(|u| (u, None)).collect());
        }
        let def = self
            .site_listing(url)
            .or_else(|| read(&self.sites).on(sites::GENERIC_LISTING).cloned());
        let Some(def) = def else {
            return Err(WalkError::Page(
                "No site definition lists galleries at this address".into(),
            ));
        };
        let re = sites::gallery_re(&self.ctx.lib);
        let _hints = self.ctx.net.hold_hints(&site(url), sites::hints(&def));
        let got = listing_titled(&self.ctx.net, &def, url, re.as_ref(), stop, seen).await;
        // a listing read's (or listing check's) end on its site's health; a stopped one isn't an outcome
        if let Some(o) = health::walk_outcome(&got).filter(|_| !stop.is_stopped()) {
            self.note_health(site(url), o).await;
        }
        got
    }

    /// A listing check through its site definition: the galleries it lists that aren't in the library or the
    /// download list, and no title word holds back, are queued, at most `watch::PER_CHECK` a check (`queue_found`).
    fn check_site_listing(self: &Arc<Self>, s: &Subscription) {
        lock(&self.listing_checks).insert(s.id.clone());
        let (me, sid, url) = (self.clone(), s.id.clone(), s.url.clone());
        // watched through a definition that is off or gone since: said, never read with the generic listing
        let gone = s
            .definition
            .as_ref()
            .filter(|id| self.site_listing(&url).is_none_or(|d| d.id != **id));
        if let Some(id) = gone {
            let reg = read(&self.sites);
            let name = reg.get(id).map_or(id.as_str(), |d| d.name.as_str());
            let why = format!("The site definition {name} is off or gone. Turn it on in Sites, or stop watching");
            drop(reg);
            lock(&self.listing_checks).remove(&sid);
            self.report(&sid, Checked::Failed(why), &ZonedDateTime::now());
            return;
        }
        self.handle.spawn(async move {
            // a subscription's check waits for the download hours, as a download does
            let stop = Stop::held_to_hours();
            // what earlier checks listed: a page of nothing but those ends this one's read
            let seen: Option<HashSet<String>> = lock(&me.subs)
                .iter()
                .find(|s| s.id == sid)
                .and_then(|s| s.seen.as_ref().map(|v| v.iter().cloned().collect()));
            let found = me.read_listing(&sid, &url, &stop, seen.as_ref()).await;
            let me2 = me.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let me = me2;
                if me.closing.load(Ordering::SeqCst) {
                    lock(&me.listing_checks).remove(&sid);
                    return;
                }
                let outcome = match found {
                    Ok(listed) => {
                        let settings = me.settings();
                        let words = TitleWords {
                            skip: settings.skip_words,
                            only: settings.only_words,
                        };
                        let known = me.store_known();
                        // the first clean check is the baseline, as for a favourites folder: what the listing shows
                        // when watching starts counts as seen, so only galleries added after it are queued
                        let seen: Option<HashSet<String>> = lock(&me.subs)
                            .iter()
                            .find(|s| s.id == sid)
                            .and_then(|s| s.seen.as_ref().map(|v| v.iter().cloned().collect()));
                        let fresh: Vec<String> = match &seen {
                            None => Vec::new(),
                            Some(seen) => listed
                                .iter()
                                .filter(|(u, t)| {
                                    !seen.contains(u)
                                        && known.known(u).is_none()
                                        && title_words_skip(t.as_deref(), &words).is_none()
                                })
                                .map(|(u, _)| u.clone())
                                .collect(),
                        };
                        {
                            let mut subs = lock(&me.subs);
                            // an empty first read (a maintenance page) is no baseline: the whole listing would
                            // be new at the next check
                            if let Some(s) = subs.iter_mut().find(|s| s.id == sid)
                                && (s.seen.is_some() || !listed.is_empty())
                            {
                                let all = s.seen.get_or_insert_with(Vec::new);
                                let had: HashSet<String> = all.iter().cloned().collect();
                                all.extend(listed.into_iter().map(|(u, _)| u).filter(|u| !had.contains(u)));
                            }
                        }
                        Checked::Done(me.queue_found(&sid, fresh))
                    }
                    // the site is held until the owner gets past its check, as a Find read's would be
                    Err(WalkError::Net(NetError::BotCheck { url, .. })) => Checked::BotCheck(site(&url)),
                    Err(e) => Checked::Failed(e.to_string()),
                };
                me.report(&sid, outcome, &ZonedDateTime::now());
                lock(&me.listing_checks).remove(&sid);
            })
            .await;
        });
    }
}

/// The model download's slot, freed when dropped.
struct Running(Arc<AtomicBool>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn model_slot_freed_on_panic() {
        let flag = Arc::new(AtomicBool::new(true));
        let held = Running(flag.clone());
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _held = held;
            panic!("the download task failed");
        }));
        assert!(!flag.load(Ordering::SeqCst));
    }

    /// An engine closing (a lock, a quit) writes no source tags, as it records no health.
    #[test]
    fn source_tags_not_saved_while_closing() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images/cats")).unwrap();
        let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
        sites::set_source_tags(&lib, "a.example", true).unwrap();
        let job: Job = serde_json::from_value(serde_json::json!({
            "id": "1", "url": "https://a.example/g", "selector": "#gallery", "slideshowSelector": "#slideshow",
            "name": "cats", "status": "done", "error": null, "stated": null, "items": [],
            "createdAt": "t", "updatedAt": "t", "sourceTags": ["red"]
        }))
        .unwrap();
        assert_eq!(job.source_tags, ["red"]);
        save_source_tags(&lib, &job, &AtomicBool::new(true));
        assert!(!data.join("images/cats/tags.json").exists(), "closing: nothing written");
        save_source_tags(&lib, &job, &AtomicBool::new(false));
        assert!(data.join("images/cats/tags.json").exists());
    }

    /// A run's end gives a gallery with no title one (the first picture's write lost, a run resumed after a
    /// crash, a plain library): the page's title, else a name from the address; a title already there stays.
    #[test]
    fn a_run_end_titles_an_untitled_gallery() {
        const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
        let job = |page: Option<&str>| -> Job {
            serde_json::from_value(serde_json::json!({
                "id": "1", "url": "https://a.example/albums/cats-at-home", "selector": "#gallery",
                "slideshowSelector": "#slideshow", "name": "ab12cd34ef", "status": "done", "error": null,
                "stated": null, "items": [], "createdAt": "t", "updatedAt": "t", "pageTitle": page
            }))
            .unwrap()
        };
        for (key, page, want) in [
            (None, None, "cats at home (a.example)"),
            (Some(K1), None, "cats at home (a.example)"),
            (None, Some("Cats at home"), "Cats at home"),
            (Some(K1), Some("Cats at home"), "Cats at home"),
        ] {
            let d = tempfile::tempdir().unwrap();
            let data = d.path().join("data");
            std::fs::create_dir_all(data.join("images/ab12cd34ef")).unwrap();
            let key = key.map(|k| crate::key::Key::parse(k).unwrap());
            let lib = OpenLibrary::open(data, &|_| None, key).unwrap();
            let title = || read_meta(lib.paths(), lib.key(), "ab12cd34ef").unwrap().title;
            record_gallery(&lib, &job(page)).unwrap();
            assert_eq!(title().as_deref(), Some(want), "{page:?}");
            let mine = MetaUpdate {
                title: Some("Mine".into()),
                ..MetaUpdate::default()
            };
            update_meta(lib.paths(), lib.key(), "ab12cd34ef", mine).unwrap();
            record_gallery(&lib, &job(page)).unwrap();
            assert_eq!(title().as_deref(), Some("Mine"), "a title there stays");
        }
    }

    #[test]
    fn galleries_in_use_table() {
        let job = |status: &str| -> Job {
            serde_json::from_value(serde_json::json!({
                "id": "1", "url": "https://a.example/g", "selector": "#gallery", "slideshowSelector": "#slideshow",
                "name": "cats", "status": status, "error": null, "stated": null, "items": [],
                "createdAt": "t", "updatedAt": "t"
            }))
            .unwrap()
        };
        assert_eq!(writing_to(&job("queued")), Some("cats"));
        assert_eq!(writing_to(&job("running")), Some("cats"));
        for status in ["done", "failed", "stopped"] {
            assert_eq!(writing_to(&job(status)), None, "{status}");
        }
        let mut check = job("done");
        check.watch = Some("sub".into());
        assert_eq!(writing_to(&check), Some("cats"), "a check under way");
        let mut bot = job("failed");
        bot.bot_check = Some("a.example".into());
        assert_eq!(writing_to(&bot), Some("cats"), "waiting on a bot check");
        let mut ask = job("stopped");
        ask.confirm = Some(Confirm::Ask);
        assert_eq!(writing_to(&ask), Some("cats"), "waiting on a confirm");
        let mut unnamed = job("running");
        unnamed.name = None;
        assert_eq!(writing_to(&unnamed), None, "no folder yet");
    }

    #[test]
    fn one_model_download_at_a_time() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images")).unwrap();
        let lib = Arc::new(OpenLibrary::open(data, &|_| None, None).unwrap());
        let env: Env = Arc::new(|_: &str| None);
        let dl = Downloads::start(lib, &env).unwrap();
        let own = d.path().join("own");
        // one running: the next is refused at once, and nothing is spawned for it
        dl.model_running.store(true, Ordering::SeqCst);
        let second = Arc::new(ModelFetch::default());
        dl.fetch_model(own.clone(), crate::looks::model::FILES, second.clone(), Stop::new());
        assert_eq!(*lock(&second.result), Some(Err(MODEL_RUNNING.into())));
        assert_eq!(second.total.load(Ordering::SeqCst), 0);
        // once it ends, the next one runs (stopped at once here) and frees the slot again
        dl.model_running.store(false, Ordering::SeqCst);
        let third = Arc::new(ModelFetch::default());
        let stop = Stop::new();
        stop.stop(StopWhy::Stop);
        dl.fetch_model(own, crate::looks::faces::FILES, third.clone(), stop);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while lock(&third.result).is_none() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_ne!(*lock(&third.result), Some(Err(MODEL_RUNNING.into())));
        assert!(!dl.model_running.load(Ordering::SeqCst));
        dl.shutdown();
    }
}

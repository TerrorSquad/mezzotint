//! A download job and its pictures, in the reference's job JSON (server/utils/jobs/store.ts `Job`, `JobItem`), so a
//! job file round-trips and the vendored retry rules read `serde_json::to_value(&job)` as they are. Also the
//! download filter (`matchesFilter`, shared/utils/filter.ts), the job files in `<own>/jobs/` (store.ts) and what the
//! screen sees of a job (summary.ts, estimate.ts). The queue that runs jobs is `queue.rs`.

use super::fetch::ImageInfo;
use super::own_prefs::Smallest;
use super::walk::GalleryItem;
use crate::key::{Key, hex};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::sealed::{is_sealed, unseal};
use crate::stored::{StoredError, write_stored};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A waiting picture's error (the reference's `ONLY_THUMB`): what it says on the download card.
pub const ONLY_THUMB: &str = "Only a thumbnail was there; the full-size picture is fetched on a later try";

/// A picture under `downloads.smallest`'s item error: how `summarize` and Details tell it from other filtered ones.
pub const TOO_SMALL: &str = "Too small";

/// How many tries a picture gets (`jobLimits.attempts`).
pub const ATTEMPTS: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    Pending,
    Saved,
    Duplicate,
    Filtered,
    Failed,
    /// Only a thumbnail was there: never saved, fetched at full size on a later try.
    Waiting,
    /// Saved, then deleted on disk outside the app: never fetched again.
    Removed,
    /// Already in the library: a near-copy, or downloaded into another gallery from the same address.
    Similar,
}

/// Why a picture couldn't be saved (the reference's `FailReason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailReason {
    Blocked,
    /// A job's page that robots.txt keeps scrapers from (pictures say `Blocked`).
    Robots,
    Missing,
    Timeout,
    NotImage,
    TooBig,
    DiskFull,
    Folder,
    Corrupt,
    Server,
    Network,
    /// A site plugin's error or trap reading the gallery (ADR 0025).
    Plugin,
    /// A site plugin past a cap (rounds, pages, deadline, memory).
    PluginLimit,
}

impl FailReason {
    /// Every reason, in the order a tie between two is settled.
    pub const ALL: [FailReason; 13] = [
        FailReason::Missing,
        FailReason::Blocked,
        FailReason::Robots,
        FailReason::Timeout,
        FailReason::NotImage,
        FailReason::TooBig,
        FailReason::DiskFull,
        FailReason::Folder,
        FailReason::Corrupt,
        FailReason::Server,
        FailReason::Network,
        FailReason::Plugin,
        FailReason::PluginLimit,
    ];

    /// What happened to `n` pictures, in plain words that follow their count ("3 not found on the site"). Never a
    /// status code: the row says what went wrong, Details adds the code when there was one.
    #[must_use]
    pub fn words(self, n: u64) -> &'static str {
        match self {
            FailReason::Missing => "not found on the site",
            FailReason::Blocked => "refused by the site",
            FailReason::Robots => "kept out by the site's robots.txt",
            FailReason::Timeout => "timed out",
            FailReason::NotImage if n == 1 => "not a picture",
            FailReason::NotImage => "not pictures",
            FailReason::TooBig => "too large to save",
            FailReason::DiskFull => "not saved: the disk is full",
            FailReason::Folder => "not saved: the library folder is missing",
            FailReason::Corrupt => "damaged on the way",
            FailReason::Server => "failed on the site's side",
            FailReason::Network => "cut off by the network",
            FailReason::Plugin => "failed in a site plugin",
            FailReason::PluginLimit => "stopped at a site plugin's limits",
        }
    }

    /// `words` for one picture, as a sentence's start ("Not found on the site").
    #[must_use]
    pub fn sentence(self) -> String {
        capitalised(self.words(1))
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_default(|f| f.to_uppercase().chain(c).collect())
}

/// What an error status means, in words for the screen; the code goes after them.
#[must_use]
pub fn status_words(code: u16) -> &'static str {
    match code {
        404 | 410 => "not found on the site",
        401 | 403 => "the site refused it",
        429 => "the site asked us to slow down",
        500..=599 => "the site had a problem",
        _ => "the site answered with an error",
    }
}

/// The status code a message names last ("No longer there (HTTP 404)": 404).
fn status_in(message: &str) -> Option<u16> {
    let at = message.rfind("HTTP ")?;
    let digits: String = message[at + 5..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The status code a message ends with ("…HTTP 404"), and the text before it.
fn ending_status(message: &str) -> Option<(&str, u16)> {
    let at = message.rfind("HTTP ")?;
    let code = message[at + 5..].parse::<u16>().ok()?;
    Some((&message[..at], code))
}

/// An engine's error with plain words ahead of a bare status code: "HTTP 404" reads "Not found on the site (HTTP
/// 404)", "Couldn't read …: HTTP 500" reads "Couldn't read …: the site had a problem (HTTP 500)". Anything else, a
/// code already after words included, is kept as it is. Also for job files written before the words were added.
#[must_use]
pub fn plain_error(message: &str) -> String {
    match ending_status(message) {
        Some(("", code)) => format!("{} ({message})", capitalised(status_words(code))),
        Some((before, code)) if before.ends_with(": ") => {
            format!("{before}{} (HTTP {code})", status_words(code))
        }
        _ => message.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Similar {
    pub gallery: String,
    pub file: String,
}

/// One picture of a job (`JobItem`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobItem {
    #[serde(flatten)]
    pub item: GalleryItem,
    pub status: ItemStatus,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<FailReason>,
    /// The stored file's name in the gallery folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// A small copy saved earlier, set aside once the full size arrives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    /// The address actually downloaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
    /// Saved from a small copy's address because no full-size one was there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried_full: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// The picture it was skipped for, or the near-copy it replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similar: Option<Similar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_address: Option<bool>,
}

impl JobItem {
    /// A picture not tried yet.
    #[must_use]
    pub fn new(item: GalleryItem) -> JobItem {
        JobItem {
            item,
            status: ItemStatus::Pending,
            attempts: 0,
            error: None,
            reason: None,
            file: None,
            replaces: None,
            src: None,
            tried_full: None,
            width: None,
            height: None,
            bytes: None,
            similar: None,
            same_address: None,
        }
    }

    /// `resetItem`: pending again, its tries and error forgotten.
    pub fn reset(&mut self) {
        self.status = ItemStatus::Pending;
        self.attempts = 0;
        self.error = None;
        self.reason = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Running,
    Stopped,
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confirm {
    Ask,
    Yes,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub avg_bytes: Option<f64>,
    pub ms_per_picture: f64,
}

/// A download (`Job`). Fields this version doesn't know are kept in `rest`, so a job file round-trips.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // the job file's own flags, each independent
pub struct Job {
    pub id: String,
    pub url: String,
    pub selector: String,
    pub slideshow_selector: String,
    #[serde(default)]
    pub filter: ImageFilter,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_param: Option<String>,
    /// The gallery folder, known once the first gallery page is read.
    pub name: Option<String>,
    /// With a key: the name its page shows, written as a new gallery's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The name its page showed when the gallery was first read, in any library: what the Downloads row calls it
    /// when the gallery has no title of its own. Mezzotint's own job file only (sealed with a key, as the job is).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_title: Option<String>,
    pub status: JobStatus,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<FailReason>,
    pub stated: Option<u64>,
    #[serde(default)]
    pub pages_read: u32,
    #[serde(default)]
    pub complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_check: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<Estimate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<Confirm>,
    pub items: Vec<JobItem>,
    #[serde(default)]
    pub recent: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// This download fetches pictures the archive says were saved before and deleted since (the owner's tick for
    /// one download). Mezzotint's own job file only, so the shared format is untouched.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_archive: bool,
    /// The subscription whose check this run is (its id): the run's end reports to it. Mezzotint's own file only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<String>,
    /// Read every gallery page from the first, ignoring where the last walk stopped (a subscription's check:
    /// galleries often add at the top). Mezzotint's own file only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
    /// The site definition that reads this download (its id); none for the scraper walk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    /// A repair (the gallery's Repair): its card says so, and pictures its gallery records but lost on disk (no
    /// `.deleted` copy) are fetched again. Mezzotint's own file only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repair: bool,
    /// Archive ids of pictures a repair fetches again although the archive holds them (lost on disk, never set
    /// aside). Gone when the run ends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refetch: Vec<String>,
    /// The tags (and artists) the site definition read from the gallery's page, added to its tags at the run's end
    /// when the site's Save the source's tags is on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// JavaScript's `new Date().toISOString()`: UTC to the millisecond, as every time in a job file.
#[must_use]
pub fn iso(t: jiff::Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[must_use]
pub fn iso_now() -> String {
    iso(jiff::Timestamp::now())
}

/// `jobId`: 12 hex of `sha1(url\nselector\nslideshow)`; with a key the keyed name of the same text, so job file
/// names don't say what was downloaded.
#[must_use]
pub fn job_id(url: &str, selector: &str, slideshow: &str, key: Option<&Key>) -> String {
    let text = format!("{url}\n{selector}\n{slideshow}");
    match key {
        Some(k) => k.name_hmac(text.as_bytes()),
        None => hex(&Sha1::digest(text.as_bytes()))[..12].to_string(),
    }
}

/// `<own>/jobs/`.
pub(crate) fn jobs_dir(lib: &OpenLibrary) -> PathBuf {
    lib.paths().own_dir.join("jobs")
}

/// A job id as a file name: what `job_id` makes, so a hand-edited id can't point outside the folder.
fn safe_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// `loadJobs`: every job file. Bad JSON (a write cut off) or something that isn't a job is skipped; a sealed file that
/// won't open is an error, so a job is never written over by a new one. A job that was running when the app stopped
/// reads as queued, and a picture an older version gave up on as only a thumbnail waits for its full size again.
pub fn load_jobs(lib: &OpenLibrary) -> Result<Vec<Job>, LibraryError> {
    let Ok(dir) = std::fs::read_dir(jobs_dir(lib)) else {
        return Ok(Vec::new());
    };
    let mut names: Vec<PathBuf> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    names.sort();
    let mut jobs = Vec::new();
    for path in names {
        // a folder or a file that won't read is not a job; a sealed one that won't open is a key problem
        let Ok(raw) = std::fs::read(&path) else {
            continue;
        };
        let bytes = if is_sealed(&raw) {
            let key = lib.key().ok_or(StoredError::Sealed)?;
            unseal(&raw, key.content()).map_err(StoredError::from)?
        } else {
            raw
        };
        let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if !(v.get("id").is_some_and(Value::is_string) && v.get("items").is_some_and(Value::is_array)) {
            continue;
        }
        for i in v["items"].as_array_mut().into_iter().flatten() {
            if i.get("reason").and_then(Value::as_str) == Some("thumb")
                && let Some(i) = i.as_object_mut()
            {
                i.insert("status".into(), "waiting".into());
                i.insert("error".into(), ONLY_THUMB.into());
                i.remove("reason");
                i.remove("thumbTries");
            }
        }
        let Ok(mut job) = serde_json::from_value::<Job>(v) else {
            continue;
        };
        if !safe_id(&job.id) {
            continue;
        }
        if job.status == JobStatus::Running {
            job.status = JobStatus::Queued;
        }
        jobs.push(job);
    }
    Ok(jobs)
}

/// Writes one job file, atomically, sealed with a key. The folder is made with `create_dir`, inside Mezzotint's own,
/// so a data folder that went away is never made again around it.
pub(crate) fn write_job(lib: &OpenLibrary, job: &Job) -> Result<(), LibraryError> {
    if !safe_id(&job.id) {
        return Err(LibraryError::BadName(job.id.clone()));
    }
    for dir in [lib.paths().own_dir.clone(), jobs_dir(lib)] {
        match std::fs::create_dir(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
    }
    let json = serde_json::to_vec(job).map_err(std::io::Error::other)?;
    Ok(write_stored(
        &jobs_dir(lib).join(format!("{}.json", job.id)),
        &json,
        lib.key(),
    )?)
}

/// Removes a job's file; one already gone is fine.
pub(crate) fn remove_job_file(lib: &OpenLibrary, id: &str) -> Result<(), LibraryError> {
    if !safe_id(id) {
        return Ok(());
    }
    match std::fs::remove_file(jobs_dir(lib).join(format!("{id}.json"))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// How many of a job's pictures are in each state (`summarize`'s counts), and how many the gallery has in all.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub saved: u64,
    pub duplicate: u64,
    pub similar: u64,
    pub filtered: u64,
    /// Of `filtered`, the pictures under `downloads.smallest`.
    pub too_small: u64,
    pub failed: u64,
    pub waiting: u64,
    pub pending: u64,
    /// The count the gallery states, or the pictures found when that is more.
    pub total: u64,
    /// The failed pictures by why they failed (one failed before reasons were kept has none, and isn't here).
    pub failed_by: BTreeMap<FailReason, u64>,
}

impl Counts {
    /// The reason most failed pictures share, and how many; a tie goes to the reason first in `FailReason::ALL`.
    #[must_use]
    pub fn main_failure(&self) -> Option<(FailReason, u64)> {
        FailReason::ALL
            .iter()
            .filter_map(|r| self.failed_by.get(r).map(|n| (*r, *n)))
            .filter(|(_, n)| *n > 0)
            .fold(None, |best, (r, n)| match best {
                Some((_, m)) if m >= n => best,
                _ => Some((r, n)),
            })
    }
}

/// A picture of a job that didn't arrive, as Details lists it: never a cookie, a query value or a file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedPicture {
    /// The address it was asked for at, without its query values (a site may put a session in one).
    pub address: String,
    pub reason: Option<FailReason>,
    /// The status code the site answered with, when that was the failure.
    pub code: Option<u16>,
    /// Only a thumbnail was there: tried again later, not failed for good.
    pub waiting: bool,
    /// Under `downloads.smallest`: its width and height, as its first bytes told them.
    pub too_small: Option<(u32, u32)>,
}

impl FailedPicture {
    /// Why, in plain words, the code after them.
    #[must_use]
    pub fn why(&self) -> String {
        if let Some((w, h)) = self.too_small {
            return format!("{TOO_SMALL} ({w} × {h})");
        }
        let words = if self.waiting {
            "Only a thumbnail was there: tried again later".to_string()
        } else {
            self.reason
                .map_or_else(|| "Didn't download".to_string(), FailReason::sentence)
        };
        match self.code {
            Some(code) if !self.waiting => format!("{words} (HTTP {code})"),
            _ => words,
        }
    }
}

/// The most pictures Details lists for one job; the rest are counted.
pub const FAILED_LISTED: usize = 200;

/// A job's failed pictures, then the ones waiting for their full size, then the ones too small, at most
/// `FAILED_LISTED`, and how many there are in all.
#[must_use]
pub fn failed_pictures(job: &Job) -> (Vec<FailedPicture>, usize) {
    let picked = |status: ItemStatus| job.items.iter().filter(move |i| i.status == status);
    let small = picked(ItemStatus::Filtered).filter(|i| i.error.as_deref() == Some(TOO_SMALL));
    let all = picked(ItemStatus::Failed)
        .chain(picked(ItemStatus::Waiting))
        .chain(small);
    let total = all.clone().count();
    let list = all
        .take(FAILED_LISTED)
        .map(|i| {
            let asked = i
                .src
                .as_deref()
                .or(i.item.variants.first().map(String::as_str))
                .unwrap_or(&i.item.via);
            FailedPicture {
                address: crate::download::sites::def::redact(asked),
                reason: i.reason,
                code: i.error.as_deref().and_then(status_in),
                waiting: i.status == ItemStatus::Waiting,
                too_small: (i.status == ItemStatus::Filtered)
                    .then(|| i.width.zip(i.height))
                    .flatten(),
            }
        })
        .collect();
    (list, total)
}

/// Pictures held back as too small that `smallest` lets through now (it was lowered, or turned off): pending again,
/// as new, so this run fetches them. One still too small stays as it is, asked for nothing. How many came back.
pub fn let_back_too_small(job: &mut Job, smallest: Smallest) -> usize {
    let mut back = 0;
    for i in &mut job.items {
        if i.status == ItemStatus::Filtered
            && i.error.as_deref() == Some(TOO_SMALL)
            && let (Some(w), Some(h)) = (i.width, i.height)
            && smallest.holds(w, h)
        {
            i.reset();
            back += 1;
        }
    }
    back
}

/// A big download waiting for your yes: what is left of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask {
    pub pictures: u64,
    pub bytes: Option<u64>,
}

/// What the Downloads screen shows of a job (`summarize`).
#[derive(Clone, Debug, PartialEq)]
pub struct JobSummary {
    pub id: String,
    pub url: String,
    /// The gallery's name as people see it, else the address.
    pub title: String,
    pub status: JobStatus,
    pub error: Option<String>,
    pub reason: Option<FailReason>,
    pub stated: Option<u64>,
    pub counts: Counts,
    pub confirm: Option<Ask>,
    /// The address that showed a bot check: the job waits for you to get past it.
    pub bot_check: Option<String>,
    pub retry_at: Option<String>,
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
    pub updated_at: String,
    /// A gallery's Repair: its card says so.
    pub repair: bool,
}

/// Pictures probed for their size as a big download starts (`SAMPLE`).
pub const SAMPLE: usize = 4;

/// What is left to download (`estimateOf`, without the time): pictures (the gallery's own count if it states more
/// than were found), and bytes from the average of what was saved, else of the sample. `None` for a job with no
/// pictures yet.
#[must_use]
pub fn estimate_of(job: &Job) -> Option<Ask> {
    if job.items.is_empty() {
        return None;
    }
    let total = job.stated.unwrap_or(0).max(job.items.len() as u64);
    let dealt = job
        .items
        .iter()
        .filter(|i| !matches!(i.status, ItemStatus::Pending | ItemStatus::Waiting))
        .count() as u64;
    let left = total.saturating_sub(dealt);
    let saved: Vec<u64> = job
        .items
        .iter()
        .filter(|i| i.status == ItemStatus::Saved)
        .filter_map(|i| i.bytes.filter(|b| *b > 0))
        .collect();
    let sampled = job.estimate.as_ref().and_then(|e| e.avg_bytes).filter(|a| *a != 0.0);
    #[allow(clippy::cast_precision_loss)]
    let avg = if saved.len() >= SAMPLE || (!saved.is_empty() && sampled.is_none()) {
        Some(saved.iter().sum::<u64>() as f64 / saved.len() as f64)
    } else {
        sampled
    };
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let bytes = avg.map(|a| (a * left as f64).round() as u64);
    Some(Ask { pictures: left, bytes })
}

/// `summarize`, the parts the screen shows.
#[must_use]
pub fn summarize(job: &Job) -> JobSummary {
    let mut c = Counts::default();
    for i in &job.items {
        match i.status {
            ItemStatus::Saved => c.saved += 1,
            ItemStatus::Duplicate => c.duplicate += 1,
            ItemStatus::Similar => c.similar += 1,
            ItemStatus::Filtered => {
                c.filtered += 1;
                if i.error.as_deref() == Some(TOO_SMALL) {
                    c.too_small += 1;
                }
            }
            ItemStatus::Failed => {
                c.failed += 1;
                if let Some(r) = i.reason {
                    *c.failed_by.entry(r).or_default() += 1;
                }
            }
            ItemStatus::Waiting => c.waiting += 1,
            ItemStatus::Pending => c.pending += 1,
            ItemStatus::Removed => {}
        }
    }
    c.total = job.stated.unwrap_or(0).max(job.items.len() as u64);
    JobSummary {
        id: job.id.clone(),
        url: job.url.clone(),
        title: job
            .title
            .clone()
            .or_else(|| job.name.clone())
            .unwrap_or_else(|| job.url.clone()),
        status: job.status,
        error: job.error.clone(),
        reason: job.reason,
        stated: job.stated,
        counts: c,
        confirm: if job.confirm == Some(Confirm::Ask) {
            estimate_of(job)
        } else {
            None
        },
        // shown on screen: without its query values (a site may put a session in one)
        bot_check: job.bot_check.as_deref().map(crate::download::sites::def::redact),
        retry_at: job.retry_at.clone(),
        notes: job.notes.clone(),
        warnings: job.warnings.clone(),
        updated_at: job.updated_at.clone(),
        repair: job.repair,
    }
}

/// Pictures that don't match are not saved (`ImageFilter`). The gallery-only fields a download can't meet are kept
/// as they are, so a filter round-trips.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_long_side: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_width: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_height: Option<Number>,
    #[serde(default, rename = "minKB", skip_serializing_if = "Option::is_none")]
    pub min_kb: Option<Number>,
    #[serde(default, rename = "maxKB", skip_serializing_if = "Option::is_none")]
    pub max_kb: Option<Number>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starred_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// The reference's `isVideoType`: an `ImageInfo` type that is a video.
#[must_use]
pub fn is_video_type(t: &str) -> bool {
    matches!(t, "mp4" | "webm" | "mov" | "m4v" | "quicktime" | "x-m4v")
}

/// A JS-truthy number: set and not 0. Kept as JSON's own number, so a job file round-trips as written.
fn set(n: Option<&Number>) -> Option<f64> {
    n.and_then(Number::as_f64).filter(|n| *n != 0.0)
}

/// `matchesFilter`, hand ported, for a picture being downloaded: it is never starred, hidden or tagged, so the
/// gallery-only filters leave it out when set.
#[must_use]
#[allow(clippy::float_cmp)]
pub fn matches_filter(img: &ImageInfo, f: &ImageFilter) -> bool {
    if f.starred_only == Some(true) || f.tag.as_deref().is_some_and(|t| !t.is_empty()) {
        return false;
    }
    if f.color.as_deref().is_some_and(|c| !c.is_empty()) {
        return false;
    }
    let orientation = f.orientation.as_deref().filter(|o| !o.is_empty());
    let sized = img.width.zip(img.height).map(|(w, h)| (f64::from(w), f64::from(h)));
    let (long, min_w, min_h) = (
        set(f.min_long_side.as_ref()),
        set(f.min_width.as_ref()),
        set(f.min_height.as_ref()),
    );
    // a video's size is often unknown (no ffprobe): it isn't held against it
    if (long.is_some() || min_w.is_some() || min_h.is_some() || orientation.is_some())
        && sized.is_none()
        && !is_video_type(&img.kind)
    {
        return false;
    }
    if let Some((w, h)) = sized
        && (long.is_some_and(|l| w.max(h) < l) || min_w.is_some_and(|m| w < m) || min_h.is_some_and(|m| h < m))
    {
        return false;
    }
    // an unknown byte size passes: it can't be judged without downloading
    #[allow(clippy::cast_precision_loss)]
    if let Some(b) = img.bytes.map(|b| b as f64)
        && (set(f.min_kb.as_ref()).is_some_and(|k| b < k * 1024.0)
            || set(f.max_kb.as_ref()).is_some_and(|k| b > k * 1024.0))
    {
        return false;
    }
    if let Some(types) = f.types.as_ref().filter(|t| !t.is_empty())
        && !types.contains(&img.kind)
    {
        return false;
    }
    if let (Some(o), Some((w, h))) = (orientation, sized) {
        let square = (w - h).abs() <= w.max(h) * 0.05;
        let is = if square {
            "square"
        } else if w > h {
            "landscape"
        } else {
            "portrait"
        };
        if is != o {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{ImageFilter, ImageInfo, Job, matches_filter};
    use serde_json::json;

    fn info(kind: &str, w: Option<u32>, h: Option<u32>, bytes: Option<u64>) -> ImageInfo {
        ImageInfo {
            src: "https://a.com/x.jpg".into(),
            kind: kind.into(),
            width: w,
            height: h,
            bytes,
        }
    }

    fn filter(v: serde_json::Value) -> ImageFilter {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn filter_as_reference() {
        let pic = info("jpeg", Some(800), Some(600), Some(50_000));
        assert!(matches_filter(&pic, &ImageFilter::default()));
        assert!(!matches_filter(&pic, &filter(json!({ "minWidth": 1000 }))));
        assert!(
            matches_filter(&pic, &filter(json!({ "minWidth": 0 }))),
            "0 is no filter"
        );
        assert!(!matches_filter(&pic, &filter(json!({ "minLongSide": 801 }))));
        assert!(!matches_filter(&pic, &filter(json!({ "minKB": 100 }))));
        assert!(!matches_filter(&pic, &filter(json!({ "maxKB": 10 }))));
        assert!(!matches_filter(&pic, &filter(json!({ "types": ["png"] }))));
        assert!(matches_filter(&pic, &filter(json!({ "types": [] }))));
        assert!(matches_filter(&pic, &filter(json!({ "orientation": "landscape" }))));
        assert!(!matches_filter(&pic, &filter(json!({ "orientation": "portrait" }))));
        let square = info("png", Some(100), Some(96), None);
        assert!(matches_filter(
            &square,
            &filter(json!({ "orientation": "square", "minKB": 5 }))
        ));
        // no size: a picture fails a size filter, a video passes
        assert!(!matches_filter(
            &info("jpeg", None, None, None),
            &filter(json!({ "minWidth": 1 }))
        ));
        assert!(matches_filter(
            &info("webm", None, None, None),
            &filter(json!({ "minWidth": 1 }))
        ));
        assert!(!matches_filter(&pic, &filter(json!({ "starredOnly": true }))));
        assert!(!matches_filter(&pic, &filter(json!({ "tag": "x" }))));
    }

    #[test]
    fn job_round_trips() {
        let v = json!({
            "id": "abc", "url": "https://a.com/g", "selector": "#gallery", "slideshowSelector": "#slideshow",
            "filter": { "minWidth": 500, "sort": "newest" }, "name": "g", "status": "running", "error": null,
            "stated": 3, "pagesRead": 1, "complete": false,
            "items": [{ "offset": 0, "via": "https://a.com/s#0", "thumb": null, "variants": ["https://a.com/p.jpg"],
                        "page": "https://a.com/g", "status": "waiting", "attempts": 1,
                        "error": "x", "reason": "not-image", "triedFull": true, "sameAddress": true,
                        "similar": { "gallery": "h", "file": "aaaaaaaaaaaa.jpg" } }],
            "recent": [], "notes": [], "warnings": [], "createdAt": "t", "updatedAt": "t", "future": { "a": 1 }
        });
        let job: Job = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(serde_json::to_value(&job).unwrap(), v);
        assert!(crate::ports::retry::unfinished_job(
            &serde_json::to_value(&job).unwrap()
        ));
    }
}

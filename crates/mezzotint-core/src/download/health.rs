//! Site health (ADR 0018): `<data>/mezzotint/site-health.json`, sealed with a key. One record per job, subscription
//! check or Find read (never per picture), from what the engine already knows: its error or its pictures. The last
//! `KEPT` outcomes per site, `MAX_SITES` sites (the least recently used go). Sites are `site_of` keys, as every
//! other stored site key; no address, cookie or folder is kept.

use super::job::{FailReason, ItemStatus, Job, JobStatus};
use super::net::{NetError, Refusal};
use super::walk::WalkError;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FILE: &str = "site-health.json";
/// Outcomes kept per site.
pub const KEPT: usize = 20;
/// Sites kept: the least recently used go.
pub const MAX_SITES: usize = 300;
/// The outcomes the likely cause is read from, and how many of them must have failed.
const WINDOW: usize = 10;
const FAILS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Cause {
    Robots,
    BotCheck,
    NotFound,
    OnlyThumbnails,
    Refused,
    Timeout,
    Other,
    /// A site plugin returned an error or trapped (ADR 0025): the plugin, not the site, is likely at fault.
    PluginError,
    /// A site plugin went past a cap: its rounds or pages, its deadline or its memory.
    PluginLimit,
}

/// One job's, check's or read's end: `cause` none is a success.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<Cause>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// When it last worked, and last failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<u64>,
    /// Oldest first.
    #[serde(default)]
    pub recent: Vec<Outcome>,
}

/// A site's row on the Sites section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteHealth {
    pub site: String,
    pub ok: Option<u64>,
    pub failed: Option<u64>,
    /// Of the last ten (or fewer), how many failed, and how many there are.
    pub failures: usize,
    pub of: usize,
    pub likely: Option<Cause>,
}

/// The file's site records: one that isn't a record's shape (another version's, a hand edit) is left out alone,
/// never taking the others with it.
fn records(v: &serde_json::Value) -> BTreeMap<String, Record> {
    v.get("sites")
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(site, r)| Some((site.clone(), serde_json::from_value(r.clone()).ok()?)))
        .collect()
}

fn last_used(r: &Record) -> u64 {
    r.ok.max(r.failed).unwrap_or(0)
}

/// Adds one outcome for `site` (a `site_of` key): blocks on the disk, so the engine calls it off its async threads.
pub fn record(lib: &OpenLibrary, site: &str, outcome: Result<(), Cause>, now_ms: u64) -> Result<(), LibraryError> {
    if site.is_empty() {
        return Ok(());
    }
    lib.update_own_json(FILE, |v| {
        let mut sites = records(v);
        let r = sites.entry(site.to_string()).or_default();
        match outcome {
            Ok(()) => r.ok = Some(now_ms),
            Err(_) => r.failed = Some(now_ms),
        }
        r.recent.push(Outcome {
            at: now_ms,
            cause: outcome.err(),
        });
        let extra = r.recent.len().saturating_sub(KEPT);
        r.recent.drain(..extra);
        while sites.len() > MAX_SITES {
            let Some(oldest) = sites.iter().min_by_key(|(_, r)| last_used(r)).map(|(k, _)| k.clone()) else {
                break;
            };
            sites.remove(&oldest);
        }
        v["sites"] = serde_json::to_value(sites).unwrap_or_default();
    })
}

/// Forgets how every site's downloads went; the next one starts the record again. Blocks on the disk.
pub fn clear(lib: &OpenLibrary) -> Result<(), LibraryError> {
    lib.update_own_json(FILE, |v| v["sites"] = serde_json::json!({}))
}

/// Every site's health, the most recently used first.
pub fn health(lib: &OpenLibrary) -> Result<Vec<SiteHealth>, LibraryError> {
    let v: serde_json::Value = lib.read_own_json(FILE, serde_json::Value::Null)?;
    let sites = records(&v);
    let mut out: Vec<SiteHealth> = sites
        .into_iter()
        .map(|(site, r)| {
            let last = &r.recent[r.recent.len().saturating_sub(WINDOW)..];
            SiteHealth {
                failures: last.iter().filter(|o| o.cause.is_some()).count(),
                of: last.len(),
                likely: likely_cause(&r.recent),
                ok: r.ok,
                failed: r.failed,
                site,
            }
        })
        .collect();
    out.sort_by_key(|h| std::cmp::Reverse(h.ok.max(h.failed)));
    Ok(out)
}

/// Of the last 10, when 3 or more failed: the most common cause (ties: the latest). Pure.
#[must_use]
pub fn likely_cause(recent: &[Outcome]) -> Option<Cause> {
    let last = &recent[recent.len().saturating_sub(WINDOW)..];
    let causes: Vec<Cause> = last.iter().filter_map(|o| o.cause).collect();
    if causes.len() < FAILS {
        return None;
    }
    let count = |c: Cause| causes.iter().filter(|&&x| x == c).count();
    // newest first: a cause takes the place of the one kept only when it is more common, so a tie keeps the latest
    causes
        .iter()
        .rev()
        .copied()
        .fold(None, |best: Option<Cause>, c| match best {
            Some(b) if count(b) >= count(c) => Some(b),
            _ => Some(c),
        })
}

/// A failed request's cause, from what kind of error it is (never its words).
#[must_use]
pub fn net_cause(e: &NetError) -> Cause {
    match e {
        NetError::Blocked(_, Refusal::Robots) => Cause::Robots,
        NetError::Blocked(_, Refusal::RateLimit) | NetError::BotCheck { refused: true, .. } => Cause::Refused,
        NetError::BotCheck { .. } => Cause::BotCheck,
        NetError::Status(404 | 410) => Cause::NotFound,
        NetError::Timeout { .. } => Cause::Timeout,
        _ => Cause::Other,
    }
}

/// The job's typed reason for a definition's page that failed with `cause` (`job_outcome` reads it back).
#[must_use]
pub fn fail_reason(cause: Cause) -> Option<FailReason> {
    match cause {
        Cause::Robots => Some(FailReason::Robots),
        Cause::Refused | Cause::BotCheck => Some(FailReason::Blocked),
        Cause::NotFound => Some(FailReason::Missing),
        Cause::Timeout => Some(FailReason::Timeout),
        Cause::PluginError => Some(FailReason::Plugin),
        Cause::PluginLimit => Some(FailReason::PluginLimit),
        Cause::OnlyThumbnails | Cause::Other => None,
    }
}

/// A walk's (a listing read's) end: none when it was stopped.
#[must_use]
pub fn walk_outcome(r: &Result<impl Sized, WalkError>) -> Option<Result<(), Cause>> {
    match r {
        Ok(_) => Some(Ok(())),
        Err(WalkError::Net(NetError::Stopped)) => None,
        Err(WalkError::Net(e)) => Some(Err(net_cause(e))),
        Err(WalkError::Read(_, c)) => Some(Err(*c)),
        Err(WalkError::Page(_)) => Some(Err(Cause::Other)),
    }
}

/// A Find read's end as its last view has it: none when the owner stopped it or it failed on the library (a save);
/// an error with no typed cause is `Other`, as a job's is, so no failure goes unrecorded.
#[must_use]
pub fn find_outcome(v: &super::favourites::FavouritesRead) -> Option<Result<(), Cause>> {
    if v.check.is_some() {
        Some(Err(Cause::BotCheck))
    } else if v.error.is_some() {
        (!v.on_library && !v.cancelled).then(|| Err(v.cause.unwrap_or(Cause::Other)))
    } else {
        (!v.cancelled).then_some(Ok(()))
    }
}

/// A job's end as its snapshot has it: none when it didn't end (stopped, queued again, waiting to be asked) or ended
/// on the library (an unplugged folder, a full disk), not on the site. Read from its typed reason, never its words.
#[must_use]
pub fn job_outcome(j: &Job) -> Option<Result<(), Cause>> {
    match j.status {
        JobStatus::Failed => {
            if j.bot_check.is_some() {
                return Some(Err(Cause::BotCheck));
            }
            match j.reason {
                Some(FailReason::Folder | FailReason::DiskFull) => None,
                Some(FailReason::Timeout) => Some(Err(Cause::Timeout)),
                Some(FailReason::Robots) => Some(Err(Cause::Robots)),
                // asked to slow down was a refusal before it had its own reason: health reads it as one still
                Some(FailReason::Blocked | FailReason::SlowDown) => Some(Err(Cause::Refused)),
                Some(FailReason::Missing) => Some(Err(Cause::NotFound)),
                Some(FailReason::Plugin) => Some(Err(Cause::PluginError)),
                Some(FailReason::PluginLimit) => Some(Err(Cause::PluginLimit)),
                _ => Some(Err(Cause::Other)),
            }
        }
        JobStatus::Done => {
            let bad = |s: ItemStatus| matches!(s, ItemStatus::Failed | ItemStatus::Waiting | ItemStatus::Pending);
            // anything saved (or already there) is a success; pictures that all failed say why
            if j.items.is_empty() || !j.items.iter().all(|i| bad(i.status)) {
                return Some(Ok(()));
            }
            let all = |f: &dyn Fn(&super::job::JobItem) -> bool| j.items.iter().all(f);
            Some(Err(if all(&|i| i.status == ItemStatus::Waiting) {
                Cause::OnlyThumbnails
            } else if all(&|i| i.reason == Some(FailReason::Missing)) {
                Cause::NotFound
            } else {
                match j.items.iter().find_map(|i| i.reason) {
                    Some(FailReason::Blocked | FailReason::SlowDown) => Cause::Refused,
                    Some(FailReason::Timeout) => Cause::Timeout,
                    Some(FailReason::Missing) => Cause::NotFound,
                    _ => Cause::Other,
                }
            }))
        }
        _ => None,
    }
}

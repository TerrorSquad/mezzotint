//! Reading a favourites folder or an organizer for the galleries its photos belong to. What was read is kept per folder in `<data>/mezzotint/favourites/`, as a
//! `FolderState`, so a stopped read carries on from where it stopped, also after a restart.

pub mod read;
pub mod state;

use crate::ports::favourites::{Gallery, Holds};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// `favouritesLimits.maxPages`: a guard against a folder whose pages never end; far above any real folder.
pub const MAX_PAGES: u32 = 2000;
/// `favouritesLimits.suspectsInARow`: photos in a row that show no gallery before the read stops as a check.
pub const SUSPECTS_IN_A_ROW: usize = 3;
/// `KEEP`: finished reads kept for the Find screen to come back to: as many as its session holds folders, so every
/// folder row's counts stay current.
pub const KEEP: usize = 60;

/// How a read is started: `carry_on` after getting past a check (a read the site stopped is otherwise answered as
/// it is), `retry` for only the failed photos again.
#[derive(Clone, Copy, Debug, Default)]
pub struct FindHow {
    pub carry_on: bool,
    pub retry: bool,
}

/// A photo as kept on disk (`Photo`): its gallery once read, or why it couldn't be had. `suspect`: it showed no
/// gallery in a way a check could, so it is read again next time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Photo {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gallery: Option<Gallery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suspect: Option<bool>,
}

/// The walk of the folder's pages under way (`Walk`), kept so Carry on goes on from the page it stopped at.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Walk {
    /// Pages still to read, the next first.
    pub todo: Vec<String>,
    /// Their keys (`page_key`), and those read.
    pub seen: Vec<String>,
    /// Photos seen on the pages read so far.
    pub photos: Vec<String>,
    pub pages: u32,
    /// The folder counts its pages from 0.
    pub zero: bool,
    /// The run of folder pages (not a lone first page) that showed no photos, the latest so far: the end of the
    /// folder when only empty pages follow (`END_AFTER_EMPTY` in a row ends the walk).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub empties: Vec<String>,
    /// An empty page followed by a page with photos: a hole in the middle, which a check looks like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hole: Option<String>,
}

/// One folder's file (`FolderState`). Photos are keyed by site + `/photo/N` (or by gallery address in a folder of
/// galleries) and kept in folder order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderState {
    // only `photos` must be there
    #[serde(default)]
    pub url: String,
    pub photos: IndexMap<String, Photo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk: Option<Walk>,
    /// When a walk last went through every page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
    /// The photos (key → how they failed) whose run stopped the last read as a check: failing the same way once
    /// more, they are photos without a gallery, not a check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_on: Option<IndexMap<String, String>>,
    /// The folder's first page showed no photos last time (said once, slowed down once).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emptied: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
}

/// Where a found gallery already is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Known {
    Library,
    List,
}

/// A gallery the folder's photos point at (`FoundGallery`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundGallery {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Favourite photos in this gallery.
    pub favourites: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known: Option<Known>,
    /// Why it starts unticked (`titleWordsSkip`), worked out here so the UI stays pure; `None` when `known`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FailedPhoto {
    pub url: String,
    pub reason: String,
}

/// The site showed a check: get past it, then carry on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    pub site: String,
    pub url: String,
}

/// The panel's view of a read (`FavouritesRead`): the folder as known so far, and how this read is going.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // a view's independent flags, not a state machine
pub struct FavouritesRead {
    pub id: String,
    /// Newer views have higher numbers.
    pub seq: u64,
    pub url: String,
    pub what: &'static str,
    /// The folder's numbers, to tell two reads apart (`list_label_of`).
    pub folder: String,
    /// Try failed again: only the failed photos are read.
    pub retry: bool,
    /// Folder pages read this time.
    pub pages: u32,
    /// Favourite photos known in the folder.
    pub photos: usize,
    /// Of those, read (a gallery found, or failed).
    pub done: usize,
    pub galleries: Vec<FoundGallery>,
    pub failed: Vec<FailedPhoto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_at: Option<String>,
    /// The walk stopped at this many folder pages (`MAX_PAGES`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capped: Option<u32>,
    pub finished: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
    /// The site was slowed down after the check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace: Option<String>,
    pub cancelled: bool,
    /// Why the read failed, typed, for site health (`health::find_outcome`).
    #[serde(skip)]
    pub cause: Option<crate::download::health::Cause>,
    /// The read failed on the library (a save), not the site: site health leaves it out.
    #[serde(skip)]
    pub on_library: bool,
}

/// A folder read before (`favouriteFolders`). `unfinished`: a walk is kept, so Carry on has pages to go on with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderSummary {
    pub url: String,
    pub site: String,
    pub what: &'static str,
    pub folder: String,
    pub holds: Option<Holds>,
    pub photos: usize,
    pub galleries: usize,
    pub read_at: Option<String>,
    pub unfinished: bool,
    pub changed_at: SystemTime,
}

//! The engine's part of Mezzotint's own `prefs.json`: `downloads` (the speed limit, the requests a minute, the
//! download hours, the smallest picture, Pause everything, ADR 0018 and 0022, and the rest of Settings › Downloads,
//! laid over the engine's built-in settings by `lay_over`). The window and `mezzotint-cli` read it alike, and the engine applies it as it
//! starts, so nothing goes out before a pause saved earlier holds it. Only the window writes it (through its
//! `Prefs`, which keeps this struct as its `downloads`).

use super::pace::per_minute_gap;
use super::settings::{DownloadSettings, RetryMode};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ops::RangeInclusive;

const FILE: &str = "prefs.json";

/// **Pages a minute**'s bounds: one a minute up to ten a second (the default pace is one a second).
pub const PAGES_PER_MINUTE: RangeInclusive<u32> = 1..=600;
/// **Pictures a minute**'s bounds: one a minute up to a hundred a second (the default gap is 100 ms).
pub const PICTURES_PER_MINUTE: RangeInclusive<u32> = 1..=6000;

/// Settings › Downloads and Pause everything: the speed limit (whole KB/s, none for no limit), the download hours
/// (`[from, to]`, whole hours by the local clock; none for any time) and `pause_all`, which holds every download,
/// read and subscription check until it is turned off. `pages_per_minute` and `pictures_per_minute` cap how many
/// requests of each kind go to one server a minute (none for no limit).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
#[allow(clippy::struct_excessive_bools)] // independent switches, each its own setting
pub struct DownloadPrefs {
    pub max_kbps: Option<u32>,
    pub hours: Option<[u32; 2]>,
    pub pause_all: bool,
    pub pages_per_minute: Option<u32>,
    pub pictures_per_minute: Option<u32>,
    /// **Smallest picture**: a picture under it isn't downloaded (`Smallest`).
    pub smallest: Smallest,
    /// **Galleries at once**, in all (`GALLERIES_AT_ONCE`).
    pub galleries_at_once: Option<u32>,
    /// **From one site**: galleries of one site at once (`GALLERIES_PER_SITE`). They share the site's pace, so more
    /// never asks it faster.
    pub galleries_per_site: Option<u32>,
    /// **Slow down when a site refuses**: a refused picture or a bot check doubles that site's gap.
    pub slow_down: bool,
    /// **Convert to WebP**.
    pub webp: bool,
    /// **Remove camera and location data** (EXIF).
    pub strip_exif: bool,
    /// **Skip similar pictures**: how many of 64 bits a near copy's dHash may differ by, 0 for off (`SIMILAR_BITS`).
    pub skip_similar: Option<u32>,
    /// **Largest video**, in MB (`VIDEO_MB`).
    pub max_video_mb: Option<u32>,
    /// **Keep free on the disk**, in GB (`FREE_GB`): a download stops before the disk has less.
    pub min_free_gb: Option<u32>,
    /// **Ask first** for more pictures than this, 0 for never.
    pub ask_pictures: Option<u32>,
    /// **Ask first** for more MB than this, 0 for never.
    pub ask_mb: Option<u32>,
    /// **Try failed downloads again**: off, at night (`retry_hours`) or any time.
    pub retry_mode: Option<RetryMode>,
    /// The night window for retries (`[from, to]`, whole hours by the local clock).
    pub retry_hours: Option<[u32; 2]>,
    /// **Every**: minutes between two tries (`RETRY_EVERY_MIN`).
    pub retry_every_min: Option<u32>,
    /// **At most**: tries before a download stays failed (`RETRY_TRIES`).
    pub retry_tries: Option<u32>,
    /// **Skip titles with**: Find and a watched folder leave a gallery whose title has one of these unticked.
    pub skip_words: Vec<String>,
    /// **Only titles with**: with any set, they leave unticked a gallery whose title has none of them.
    pub only_words: Vec<String>,
}

/// **Pages a minute** until the owner says otherwise: one every two seconds.
pub const PAGES_A_MINUTE: u32 = 30;

impl Default for DownloadPrefs {
    /// Nothing set, but a gentle page pace and **Slow down when a site refuses**. A library whose `prefs.json` already
    /// says something here (an empty field is a saved `null`) keeps it.
    fn default() -> Self {
        DownloadPrefs {
            pages_per_minute: Some(PAGES_A_MINUTE),
            slow_down: true,
            max_kbps: None,
            hours: None,
            pause_all: false,
            pictures_per_minute: None,
            smallest: Smallest::default(),
            galleries_at_once: None,
            galleries_per_site: None,
            webp: false,
            strip_exif: false,
            skip_similar: None,
            max_video_mb: None,
            min_free_gb: None,
            ask_pictures: None,
            ask_mb: None,
            retry_mode: None,
            retry_hours: None,
            retry_every_min: None,
            retry_tries: None,
            skip_words: Vec::new(),
            only_words: Vec::new(),
        }
    }
}

/// **Galleries at once**' bounds.
pub const GALLERIES_AT_ONCE: RangeInclusive<u32> = 1..=6;
/// **From one site**'s bounds.
pub const GALLERIES_PER_SITE: RangeInclusive<u32> = 1..=3;
/// **Skip similar pictures**' bounds, in bits of 64.
pub const SIMILAR_BITS: RangeInclusive<u32> = 0..=12;
/// **Largest video**'s bounds, in MB.
pub const VIDEO_MB: RangeInclusive<u32> = 16..=65_536;
/// **Keep free on the disk**'s bounds, in GB: never under the built-in 1 GB.
pub const FREE_GB: RangeInclusive<u32> = 1..=1000;
/// **Every**'s bounds, in minutes: no site is asked again sooner than a quarter of an hour.
pub const RETRY_EVERY_MIN: RangeInclusive<u32> = 15..=1440;
/// **At most**'s bounds.
pub const RETRY_TRIES: RangeInclusive<u32> = 1..=50;

/// The custom size's bounds, in pixels.
pub const SMALLEST_PX: RangeInclusive<u32> = 1..=100_000;

/// **Smallest picture** (`downloads.smallest`): the shortest long side, width and height a downloaded picture may
/// have, in pixels; none (or 0) for no limit on that side. Every one set must hold. Applied to every download job,
/// watched check and night retry, as soon as a picture's header tells its size.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Smallest {
    pub long_side: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl Smallest {
    /// No side set: every picture passes.
    #[must_use]
    pub fn is_off(self) -> bool {
        [self.long_side, self.width, self.height]
            .iter()
            .all(|n| n.unwrap_or(0) == 0)
    }

    /// Whether a `width` × `height` picture is big enough.
    #[must_use]
    pub fn holds(self, width: u32, height: u32) -> bool {
        let at_least = |n: u32, min: Option<u32>| n >= min.unwrap_or(0);
        at_least(width.max(height), self.long_side) && at_least(width, self.width) && at_least(height, self.height)
    }
}

fn within(n: u32, bounds: &RangeInclusive<u32>) -> u32 {
    n.clamp(*bounds.start(), *bounds.end())
}

/// A word list as saved: trimmed, empty ones dropped.
fn words(list: &[String]) -> Vec<String> {
    list.iter()
        .map(|w| w.trim().to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

impl DownloadPrefs {
    /// These settings laid over the engine's built-in ones (`base`, the defaults in a shipped build): what isn't set
    /// keeps the base's, and every number is clamped to its bounds, so a hand-edited file can't make Mezzotint ask
    /// a site faster than the base's gaps or more than four of its pictures at once (neither has a setting here:
    /// **Pages a minute** and **Pictures a minute** only ever slow them).
    pub fn lay_over(&self, base: &mut DownloadSettings) {
        let set = |n: Option<u32>, bounds: RangeInclusive<u32>| n.map(|n| within(n, &bounds));
        if let Some(n) = set(self.galleries_at_once, GALLERIES_AT_ONCE) {
            base.galleries_at_once = n as usize;
        }
        if let Some(n) = set(self.galleries_per_site, GALLERIES_PER_SITE) {
            base.galleries_per_site = n as usize;
        }
        base.auto_slow_down |= self.slow_down;
        base.convert_to_webp |= self.webp;
        base.strip_exif |= self.strip_exif;
        if let Some(n) = set(self.skip_similar, SIMILAR_BITS) {
            base.skip_similar = n;
        }
        if let Some(n) = set(self.max_video_mb, VIDEO_MB) {
            base.max_video_mb = n.into();
        }
        if let Some(n) = set(self.min_free_gb, FREE_GB) {
            base.min_free_mb = u64::from(n) * 1024;
        }
        if let Some(n) = self.ask_pictures {
            base.confirm_pictures = n.into();
        }
        if let Some(n) = self.ask_mb {
            base.confirm_mb = n.into();
        }
        let r = &mut base.auto_retry;
        if let Some(mode) = self.retry_mode {
            r.mode = mode;
        }
        if let Some([from, to]) = self.retry_hours.filter(|[f, t]| *f < 24 && *t < 24 && f != t) {
            (r.from, r.to) = (from, to);
        }
        if let Some(n) = set(self.retry_every_min, RETRY_EVERY_MIN) {
            r.every_min = n;
        }
        if let Some(n) = set(self.retry_tries, RETRY_TRIES) {
            r.max_tries = n;
        }
        let (skip, only) = (words(&self.skip_words), words(&self.only_words));
        if !skip.is_empty() {
            base.skip_words = skip;
        }
        if !only.is_empty() {
            base.only_words = only;
        }
    }

    /// The engine's settings: the built-in ones with these laid over (`lay_over`).
    #[must_use]
    pub fn over(&self, mut base: DownloadSettings) -> DownloadSettings {
        self.lay_over(&mut base);
        base
    }

    /// What the engine is given (`Downloads::set_limits`): a hand-edited value out of range counts as none.
    #[must_use]
    pub fn limits(&self) -> (u64, Option<(u32, u32)>) {
        let kbps = self.max_kbps.filter(|k| *k > 0).map_or(0, u64::from);
        let hours = self
            .hours
            .filter(|[f, t]| *f < 24 && *t < 24 && f != t)
            .map(|[f, t]| (f, t));
        (kbps, hours)
    }

    /// The shortest gaps (ms) between two page requests and two picture requests to one server
    /// (`Downloads::set_request_gaps`), 0 for none: a hand-edited value out of bounds counts as none.
    #[must_use]
    pub fn request_gaps(&self) -> (u64, u64) {
        let gap = |n: Option<u32>, bounds: RangeInclusive<u32>| per_minute_gap(n.filter(|n| bounds.contains(n)));
        (
            gap(self.pages_per_minute, PAGES_PER_MINUTE),
            gap(self.pictures_per_minute, PICTURES_PER_MINUTE),
        )
    }
}

/// `downloads` in `prefs.json`, field by field (a field that doesn't fit keeps its default). A missing file or one
/// that isn't JSON gives the defaults; one that won't open (sealed with another key) is an error, never a default.
pub fn read(lib: &OpenLibrary) -> Result<DownloadPrefs, LibraryError> {
    // named, so the engine's start says which file stopped it
    let raw: Value = lib
        .read_own_json(FILE, Value::Null)
        .map_err(|e| std::io::Error::other(format!("Mezzotint's {FILE} didn't open ({e})")))?;
    Ok(field_by_field(raw.get("downloads").cloned().unwrap_or(Value::Null)))
}

/// `T` from a JSON object one field at a time: a field that is unknown or doesn't fit (a number where a name goes)
/// keeps its default, and the rest are still read. A newer or hand-edited file then never costs the other settings.
#[must_use]
pub fn field_by_field<T: Serialize + DeserializeOwned + Default>(raw: Value) -> T {
    let (Ok(Value::Object(mut out)), Value::Object(fields)) = (serde_json::to_value(T::default()), raw) else {
        return T::default();
    };
    for (name, value) in fields {
        if let Some(was) = out.insert(name.clone(), value) {
            if serde_json::from_value::<T>(Value::Object(out.clone())).is_err() {
                out.insert(name, was);
            }
        } else {
            out.remove(&name);
        }
    }
    serde_json::from_value(Value::Object(out)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_a_minute_round_trip() {
        let p = DownloadPrefs {
            pages_per_minute: Some(30),
            pictures_per_minute: Some(600),
            ..DownloadPrefs::default()
        };
        let raw = serde_json::to_value(&p).unwrap();
        assert_eq!(raw["pagesPerMinute"], 30);
        assert_eq!(raw["picturesPerMinute"], 600);
        assert_eq!(field_by_field::<DownloadPrefs>(raw), p);
        assert_eq!(p.request_gaps(), (2000, 100));
        // a file without them: the defaults; one saved empty (null): no limit
        let old: DownloadPrefs = field_by_field(serde_json::json!({"maxKbps": 64}));
        assert_eq!((old.pages_per_minute, old.pictures_per_minute), (Some(30), None));
        assert_eq!(old.request_gaps(), (2000, 0));
        let off: DownloadPrefs = field_by_field(serde_json::json!({"pagesPerMinute": null, "slowDown": false}));
        assert_eq!((off.request_gaps(), off.slow_down), ((0, 0), false));
    }

    #[test]
    fn requests_a_minute_out_of_bounds_is_none() {
        let p: DownloadPrefs = field_by_field(serde_json::json!({
            "pagesPerMinute": 601, "picturesPerMinute": 0, "maxKbps": 8
        }));
        assert_eq!(p.request_gaps(), (0, 0), "kept as typed in the file, never applied");
        assert_eq!(p.max_kbps, Some(8), "the rest still read");
        // not a number at all: the field keeps its default, the others stay
        let p: DownloadPrefs = field_by_field(serde_json::json!({"pagesPerMinute": "lots", "picturesPerMinute": -3}));
        assert_eq!((p.pages_per_minute, p.pictures_per_minute), (Some(30), None));
        let edge = DownloadPrefs {
            pages_per_minute: Some(600),
            pictures_per_minute: Some(6000),
            ..DownloadPrefs::default()
        };
        assert_eq!(edge.request_gaps(), (100, 10));
    }

    #[test]
    fn smallest_round_trips_and_old_files_open() {
        let p = DownloadPrefs {
            smallest: Smallest {
                long_side: Some(1920),
                width: None,
                height: Some(800),
            },
            ..DownloadPrefs::default()
        };
        let raw = serde_json::to_value(&p).unwrap();
        assert_eq!(
            raw["smallest"],
            serde_json::json!({"longSide": 1920, "width": null, "height": 800})
        );
        assert_eq!(field_by_field::<DownloadPrefs>(raw), p);
        // a file from before the setting: unchanged, and nothing is held back
        let old: DownloadPrefs = field_by_field(serde_json::json!({"maxKbps": 64, "pauseAll": true}));
        assert_eq!(
            old,
            DownloadPrefs {
                max_kbps: Some(64),
                pause_all: true,
                ..DownloadPrefs::default()
            }
        );
        assert!(old.smallest.is_off() && old.smallest.holds(1, 1));
    }

    #[test]
    fn smallest_needs_every_side_set() {
        let s = Smallest {
            long_side: Some(1280),
            width: Some(800),
            height: None,
        };
        assert!(!s.is_off());
        assert!(s.holds(1280, 720) && s.holds(800, 1280));
        assert!(!s.holds(1279, 900), "long side short");
        assert!(!s.holds(700, 1300), "width short");
        let zero = Smallest {
            long_side: Some(0),
            ..Smallest::default()
        };
        assert!(zero.is_off() && zero.holds(1, 1), "0 is off");
    }
}

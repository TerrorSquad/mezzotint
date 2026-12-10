//! The engine's part of Mezzotint's own `prefs.json`: `downloads` (the speed limit, the requests a minute, the
//! download hours, the smallest picture and Pause everything, ADR 0018 and 0022). The window and `mezzotint-cli` read it alike, and the engine applies it as it
//! starts, so nothing goes out before a pause saved earlier holds it. Only the window writes it (through its
//! `Prefs`, which keeps this struct as its `downloads`).

use super::pace::per_minute_gap;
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
/// requests of each kind go to one server a minute (none for no limit). Mezzotint's own, never `settings.json`.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloadPrefs {
    pub max_kbps: Option<u32>,
    pub hours: Option<[u32; 2]>,
    pub pause_all: bool,
    pub pages_per_minute: Option<u32>,
    pub pictures_per_minute: Option<u32>,
    /// **Smallest picture**: a picture under it isn't downloaded (`Smallest`).
    pub smallest: Smallest,
}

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

impl DownloadPrefs {
    /// What the engine is given (`Downloads::set_limits`): a hand-edited value out of range counts as none.
    #[must_use]
    pub fn limits(self) -> (u64, Option<(u32, u32)>) {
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
    pub fn request_gaps(self) -> (u64, u64) {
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
        let raw = serde_json::to_value(p).unwrap();
        assert_eq!(raw["pagesPerMinute"], 30);
        assert_eq!(raw["picturesPerMinute"], 600);
        assert_eq!(field_by_field::<DownloadPrefs>(raw), p);
        assert_eq!(p.request_gaps(), (2000, 100));
        // an older file without them: no limit
        let old: DownloadPrefs = field_by_field(serde_json::json!({"maxKbps": 64}));
        assert_eq!((old.pages_per_minute, old.pictures_per_minute), (None, None));
        assert_eq!(old.request_gaps(), (0, 0));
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
        assert_eq!((p.pages_per_minute, p.pictures_per_minute), (None, None));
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
        let raw = serde_json::to_value(p).unwrap();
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

//! The engine's part of Stillroom's own `prefs.json`: `downloads` (the speed limit, the download hours and Pause
//! everything, ADR 0018 and 0022). The window and `stillroom-cli` read it alike, and the engine applies it as it
//! starts, so nothing goes out before a pause saved earlier holds it. Only the window writes it (through its
//! `Prefs`, which keeps this struct as its `downloads`).

use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const FILE: &str = "prefs.json";

/// Settings › Downloads and Pause everything: the speed limit (whole KB/s, none for no limit), the download hours
/// (`[from, to]`, whole hours by the local clock; none for any time) and `pause_all`, which holds every download,
/// read and subscription check until it is turned off. Stillroom's own, never `settings.json`.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DownloadPrefs {
    pub max_kbps: Option<u32>,
    pub hours: Option<[u32; 2]>,
    pub pause_all: bool,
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
}

/// `downloads` in `prefs.json`, field by field (a field that doesn't fit keeps its default). A missing file or one
/// that isn't JSON gives the defaults; one that won't open (sealed with another key) is an error, never a default.
pub fn read(lib: &OpenLibrary) -> Result<DownloadPrefs, LibraryError> {
    // named, so the engine's start says which file stopped it
    let raw: Value = lib
        .read_own_json(FILE, Value::Null)
        .map_err(|e| std::io::Error::other(format!("Stillroom's {FILE} didn't open ({e})")))?;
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

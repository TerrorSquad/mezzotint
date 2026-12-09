//! Where each gallery was left: `<data>/stillroom/places.json` `{"galleries":{"<folder>":{"file","mode"}}}`, the
//! picture a gallery's viewer last showed and how it showed it (ADR 0020). Viewing history, kept as seen is (ADR
//! 0017): sealed with a key, not an `Edit`, left out of backups, cleared with seen. Places are held in memory and
//! written in one go by `flush`; a lock, quick-hide or close drops what waits unwritten.

use crate::gallery::{gallery_name, picture_name};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) const FILE: &str = "places.json";

/// At most this many galleries keep a place: the least recently written go first.
pub const MAX_PLACES: usize = 10_000;

#[cfg(feature = "test-hooks")]
thread_local! {
    /// Writes of `places.json` on this thread, for the tests.
    #[doc(hidden)]
    pub static PLACE_WRITES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// How the viewer shows a gallery's pictures.
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    /// One picture, with zoom and pan.
    #[default]
    Single,
    /// Two pictures side by side, as a book's open pages.
    Spread,
    /// Every picture stacked top to bottom at the stage's width.
    Strip,
}

impl ViewMode {
    pub const ALL: [ViewMode; 3] = [ViewMode::Single, ViewMode::Spread, ViewMode::Strip];

    /// `V`: Single, Spread, Strip, and round again.
    #[must_use]
    pub fn next(self) -> ViewMode {
        match self {
            ViewMode::Single => ViewMode::Spread,
            ViewMode::Spread => ViewMode::Strip,
            ViewMode::Strip => ViewMode::Single,
        }
    }

    /// Its name in the viewer's View menu.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Single => "Single",
            ViewMode::Spread => "Spread",
            ViewMode::Strip => "Strip",
        }
    }
}

/// A gallery's place: the picture (its file name) and the mode.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub file: String,
    #[serde(default)]
    pub mode: ViewMode,
}

/// One entry as read: a file name the format allows, and a mode this version doesn't know read as Single.
fn place_of(v: &Value) -> Option<Place> {
    let file = v.get("file")?.as_str().filter(|f| picture_name(f))?;
    let mode = v
        .get("mode")
        .and_then(|m| serde_json::from_value(m.clone()).ok())
        .unwrap_or_default();
    Some(Place {
        file: file.to_string(),
        mode,
    })
}

#[derive(Default)]
struct State {
    /// Written or read at open: what is on disk, as far as this session knows.
    known: HashMap<String, Place>,
    /// Set since the last write, oldest first; kept until it is on disk, so a look-up between the two finds it.
    pending: Map<String, Value>,
    /// How many times what was pending was dropped: a write that ends after a drop changes nothing in memory.
    drops: u64,
}

/// Places waiting to be written, and the ones this session knows.
#[derive(Default)]
pub struct PlaceWriter {
    state: Mutex<State>,
}

impl PlaceWriter {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A gallery's viewer showed `place` (a name the format doesn't allow is ignored).
    pub fn set(&self, gallery: &str, place: &Place) {
        if !gallery_name(gallery) || !picture_name(&place.file) {
            return;
        }
        let v = serde_json::to_value(place).expect("a place serializes");
        let mut s = self.state();
        // set again, it is the most recent
        s.pending.shift_remove(gallery);
        s.pending.insert(gallery.to_string(), v);
    }

    /// A gallery's place: the one set last, else the one on disk when it was read or written.
    #[must_use]
    pub fn get(&self, gallery: &str) -> Option<Place> {
        let s = self.state();
        s.pending
            .get(gallery)
            .and_then(place_of)
            .or_else(|| s.known.get(gallery).cloned())
    }

    /// What `OpenLibrary::places` read at open; a place set since stays as set.
    pub fn load(&self, read: HashMap<String, Place>) {
        let mut s = self.state();
        for (g, p) in read {
            s.known.entry(g).or_insert(p);
        }
    }

    /// Writes what is pending (the app calls it every 30 s and when the viewer closes, off the UI thread), the most
    /// recent last, letting the oldest go past `MAX_PLACES`. Nothing pending writes nothing; a failed write keeps
    /// what waits for the next flush.
    pub fn flush(&self, lib: &OpenLibrary) -> Result<(), LibraryError> {
        // taken under the lock, written without it: setting never waits on the disk
        let (batch, drops) = {
            let s = self.state();
            (s.pending.clone(), s.drops)
        };
        if batch.is_empty() {
            return Ok(());
        }
        lib.update_own_json(FILE, |v| {
            if !v["galleries"].is_object() {
                v["galleries"] = Value::Object(Map::new());
            }
            if let Some(g) = v["galleries"].as_object_mut() {
                for (name, place) in &batch {
                    g.shift_remove(name);
                    g.insert(name.clone(), place.clone());
                }
                let extra = g.len().saturating_sub(MAX_PLACES);
                let oldest: Vec<String> = g.keys().take(extra).cloned().collect();
                for name in oldest {
                    g.shift_remove(&name);
                }
            }
        })?;
        #[cfg(feature = "test-hooks")]
        PLACE_WRITES.with(|w| w.set(w.get() + 1));
        let mut s = self.state();
        if s.drops == drops {
            for (name, place) in batch {
                // set again while writing: still pending
                if s.pending.get(&name) == Some(&place) {
                    s.pending.shift_remove(&name);
                }
                if let Some(p) = place_of(&place) {
                    s.known.insert(name, p);
                }
            }
        }
        Ok(())
    }

    /// Drops what is pending without writing (quick-hide), and what a flush under way would record.
    pub fn drop_pending(&self) {
        let mut s = self.state();
        s.pending.clear();
        s.drops += 1;
    }

    /// Lets go of every place held (a lock, a close, Clear what I've seen): pending and known.
    pub fn forget(&self) {
        let mut s = self.state();
        s.pending.clear();
        s.known.clear();
        s.drops += 1;
    }

    /// Nothing waits to be written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.state().pending.is_empty()
    }
}

impl OpenLibrary {
    /// Every gallery's place. Missing or not JSON is none; a sealed file that won't open is an error.
    pub fn places(&self) -> Result<HashMap<String, Place>, LibraryError> {
        let v: Value = self.read_own_json(FILE, Value::Null)?;
        Ok(v.get("galleries")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(g, _)| gallery_name(g))
            .filter_map(|(g, p)| Some((g.clone(), place_of(p)?)))
            .collect())
    }

    /// One gallery's place.
    pub fn place(&self, gallery: &str) -> Result<Option<Place>, LibraryError> {
        Ok(self.places()?.remove(gallery))
    }

    /// Forgets every place (Settings' Clear what I've seen): the galleries emptied, other keys kept.
    pub fn clear_places(&self) -> Result<(), LibraryError> {
        // nothing kept: no file is made just to say so
        let v: Value = self.read_own_json(FILE, Value::Null)?;
        if v.get("galleries").and_then(Value::as_object).is_none_or(Map::is_empty) {
            return Ok(());
        }
        self.update_own_json(FILE, |v| v["galleries"] = Value::Object(Map::new()))
    }
}

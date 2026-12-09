//! What the owner has opened: `<data>/stillroom/seen.json` `{"galleries":[…],"pictures":[…]}`, sorted, sealed with a
//! key (ADR 0017). History, not an owner's change: not an `Edit`, never undone, left out of backups. Marks are held
//! in memory and written in one go by `flush`; a lock, quick-hide or close drops them unwritten.

use crate::gallery::{gallery_name, picture_name};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Mutex;

pub(crate) const FILE: &str = "seen.json";

#[cfg(feature = "test-hooks")]
thread_local! {
    /// Writes of `seen.json` on this thread, for the tests.
    #[doc(hidden)]
    pub static SEEN_WRITES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
struct Pending {
    galleries: BTreeSet<String>,
    pictures: BTreeSet<String>,
    /// How many times what was pending was dropped: a failed flush puts its marks back only when no drop came in
    /// between, so a lock during a write that then fails leaves nothing behind.
    drops: u64,
}

/// Seen marks waiting to be written.
#[derive(Default)]
pub struct SeenWriter {
    pending: Mutex<Pending>,
}

fn names(v: &Value, section: &str) -> BTreeSet<String> {
    v.get(section)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect()
}

impl SeenWriter {
    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A gallery screen opened (a name the format doesn't allow is ignored).
    pub fn gallery(&self, name: &str) {
        if gallery_name(name) {
            self.pending().galleries.insert(name.to_string());
        }
    }

    /// The viewer showed a picture (its file name, wherever it is).
    pub fn picture(&self, file: &str) {
        if picture_name(file) {
            self.pending().pictures.insert(file.to_string());
        }
    }

    /// Writes what is pending (the app calls it every 30 s and when the viewer closes, off the UI thread). Nothing
    /// pending writes nothing; a failed write keeps the marks for the next flush.
    /// Then the index's seen table, so `unseen` answers at once.
    pub fn flush(&self, lib: &OpenLibrary) -> Result<(), LibraryError> {
        // taken under the lock, written without it: marking never waits on the disk
        let (galleries, pictures, drops) = {
            let mut p = self.pending();
            (
                std::mem::take(&mut p.galleries),
                std::mem::take(&mut p.pictures),
                p.drops,
            )
        };
        if galleries.is_empty() && pictures.is_empty() {
            return Ok(());
        }
        let result = lib.update_own_json(FILE, |v| {
            for (section, new) in [("galleries", &galleries), ("pictures", &pictures)] {
                let mut all = names(v, section);
                all.extend(new.iter().cloned());
                v[section] = all.into_iter().collect();
            }
        });
        if let Err(e) = result {
            let mut now = self.pending();
            if now.drops == drops {
                now.galleries.extend(galleries);
                now.pictures.extend(pictures);
            }
            return Err(e);
        }
        #[cfg(feature = "test-hooks")]
        SEEN_WRITES.with(|w| w.set(w.get() + 1));
        // only what this write added: the file holds those and what the cache already has
        lib.index().add_seen(&galleries, &pictures)
    }

    /// Drops what is pending without writing (lock, quick-hide, close), and what a flush under way would put back.
    pub fn drop_pending(&self) {
        let mut p = self.pending();
        p.galleries.clear();
        p.pictures.clear();
        p.drops += 1;
    }

    /// Nothing waits to be written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        let p = self.pending();
        p.galleries.is_empty() && p.pictures.is_empty()
    }
}

impl OpenLibrary {
    /// (galleries, pictures) seen. Missing or not JSON is nothing seen; a sealed file that won't open is an error.
    pub fn seen(&self) -> Result<(BTreeSet<String>, BTreeSet<String>), LibraryError> {
        let v: Value = self.read_own_json(FILE, Value::Null)?;
        Ok((names(&v, "galleries"), names(&v, "pictures")))
    }

    /// Forgets everything seen (Settings' Clear, which asks first): both lists emptied, other keys kept.
    pub fn clear_seen(&self) -> Result<(), LibraryError> {
        self.update_own_json(FILE, |v| {
            v["galleries"] = Value::Array(Vec::new());
            v["pictures"] = Value::Array(Vec::new());
        })?;
        self.mirror_seen()
    }

    /// The index's seen table filled again from `seen.json`.
    pub(crate) fn mirror_seen(&self) -> Result<(), LibraryError> {
        let (galleries, pictures) = self.seen()?;
        self.index().load_seen(&galleries, &pictures)
    }
}

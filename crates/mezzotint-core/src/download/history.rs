//! The history (ADR 0035): every address the owner worked with, recorded as it happens (a download added, a Find
//! read, a listing read, a subscription made) with its kind, when, and its outcome as it settles; kept after its
//! gallery is deleted or its download removed, until the owner clears it (all, or one site's).
//!
//! One own file, `<data>/mezzotint/history.json` (`{"v":1,"entries":[…]}`, oldest first), sealed with a key, 0600,
//! written whole and atomically. Not the index: a conversion and Repair rebuild the index, and the history must
//! outlive both. Not segments like the archive: entries change (an outcome settles, an address is worked again and
//! moves to the top), and a whole file is what a conversion seals again and renames folders in (`FOLDER_REFS`).
//! The engine holds it in memory and writes it a moment after a change (`Downloads`), so a paste of many addresses
//! is one write. One entry per kind and address: working it again moves it to the top. At most `MAX` entries, the
//! oldest go.
//!
//! It holds addresses, kinds, times, outcomes and the gallery folder an address became; never a cookie, a header or
//! picture bytes. Nothing here derives `Debug`: an entry never reaches a log or an error.

use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::port_util::site_of;
use crate::stored::{read_stored, write_stored_private};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

pub const FILE: &str = "history.json";
/// Entries kept: the oldest go past it.
pub const MAX: usize = 100_000;
const VERSION: u64 = 1;

/// What an address was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A download (a gallery, or a single picture's page).
    Gallery,
    Favourites,
    Organizer,
    /// A listing a site definition or plugin reads (Find its galleries).
    List,
    Subscription,
}

impl Kind {
    /// A Find read's kind, from its list page's name.
    #[must_use]
    pub fn of_list_page(what: &str) -> Kind {
        if what == "organizer" {
            Kind::Organizer
        } else {
            Kind::Favourites
        }
    }

    /// Worked again with **Find again** (its galleries are read), or **Download again**.
    #[must_use]
    pub fn finds(self) -> bool {
        matches!(self, Kind::Favourites | Kind::Organizer | Kind::List)
    }
}

/// How it went, as last settled.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case")]
pub enum Outcome {
    Queued,
    Downloaded { pictures: u32 },
    Found { galleries: u32 },
    Failed { why: String },
    Stopped,
    Removed,
    Watching,
}

/// One address worked with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub url: String,
    pub kind: Kind,
    /// Milliseconds since 1970, when it was last worked with.
    pub at: u64,
    pub outcome: Outcome,
    /// The gallery folder it became (for the hidden filter and Open).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gallery: Option<String>,
}

/// A row the window may show: an entry out of sight has no address, site or gallery.
#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: Kind,
    pub at: u64,
    pub outcome: Outcome,
    /// `None`: its gallery is out of sight now ("Hidden gallery").
    pub url: Option<String>,
    pub site: String,
    pub gallery: Option<String>,
}

#[derive(Default)]
pub struct History {
    /// By a number that grows with each record: oldest first.
    entries: BTreeMap<u64, Entry>,
    /// Each kind and address' number.
    by_url: HashMap<(Kind, String), u64>,
    next: u64,
    dirty: bool,
}

impl History {
    /// Reads the file: missing is empty; a sealed file that won't open, or one that isn't JSON, is an error (the
    /// engine doesn't start rather than write over it). An entry that isn't an entry's shape is left out alone.
    pub fn open(lib: &OpenLibrary) -> Result<History, LibraryError> {
        let path = lib.paths().own_dir.join(FILE);
        let bytes = match read_stored(&path, lib.key()) {
            Ok(b) => zeroize::Zeroizing::new(b),
            Err(e) if e.not_found() => return Ok(History::default()),
            Err(e) => return Err(e.into()),
        };
        let mut v: Value = serde_json::from_slice(&bytes)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "the history file is damaged"))?;
        let mut h = History::default();
        if let Some(Value::Array(a)) = v.get_mut("entries").map(Value::take) {
            for e in a.into_iter().filter_map(|e| serde_json::from_value::<Entry>(e).ok()) {
                h.put(e);
            }
        }
        h.dirty = false;
        Ok(h)
    }

    /// Oldest first.
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.entries.values()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// `e` on top, in place of its kind and address' entry; the oldest go past `MAX`.
    fn put(&mut self, e: Entry) {
        let n = self.next;
        self.next += 1;
        if let Some(old) = self.by_url.insert((e.kind, e.url.clone()), n) {
            self.entries.remove(&old);
        }
        self.entries.insert(n, e);
        while self.entries.len() > MAX {
            if let Some((_, gone)) = self.entries.pop_first() {
                self.by_url.remove(&(gone.kind, gone.url));
            }
        }
        self.dirty = true;
    }

    /// An address worked with now: its entry of that kind moves to the top with this outcome (and keeps the gallery
    /// it knew when none is given).
    pub fn record(&mut self, kind: Kind, url: &str, gallery: Option<&str>, outcome: Outcome, now_ms: u64) {
        let gallery = gallery.map(String::from).or_else(|| {
            let n = self.by_url.get(&(kind, url.to_string()))?;
            self.entries.get(n)?.gallery.clone()
        });
        self.put(Entry {
            url: url.to_string(),
            kind,
            at: now_ms,
            outcome,
            gallery,
        });
    }

    /// How an address' work ended: its entry of that kind takes the outcome (and the gallery, when known). An address
    /// not listed (cleared meanwhile) stays cleared.
    pub fn settle(&mut self, kind: Kind, url: &str, gallery: Option<&str>, outcome: Outcome) {
        let Some(e) = self
            .by_url
            .get(&(kind, url.to_string()))
            .and_then(|n| self.entries.get_mut(n))
        else {
            return;
        };
        e.outcome = outcome;
        if let Some(g) = gallery {
            e.gallery = Some(g.to_string());
        }
        self.dirty = true;
    }

    /// Everything, or one site's entries (`site_of` keys, as the rows name them).
    pub fn clear(&mut self, site: Option<&str>) {
        let before = self.entries.len();
        match site {
            None => self.entries.clear(),
            Some(s) => self.entries.retain(|_, e| site_of(&e.url).ok().as_deref() != Some(s)),
        }
        let kept = &self.entries;
        self.by_url.retain(|_, n| kept.contains_key(n));
        self.dirty |= self.entries.len() != before;
    }

    /// Written whole, sealed with a key and readable by the owner only. A failed write stays dirty for the next.
    pub fn save(&mut self, lib: &OpenLibrary) -> Result<(), LibraryError> {
        let json = zeroize::Zeroizing::new(
            serde_json::to_vec(
                &serde_json::json!({ "v": VERSION, "entries": self.entries.values().collect::<Vec<_>>() }),
            )
            .map_err(std::io::Error::other)?,
        );
        match std::fs::create_dir(&lib.paths().own_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        write_stored_private(&lib.paths().own_dir.join(FILE), &json, lib.key())?;
        self.dirty = false;
        Ok(())
    }
}

/// The one filter for the engine's own records (the history, the log): whether a record naming `gallery` (or none) is
/// out of sight now (`OpenLibrary::out_of_sight`, `in_sight`). In safe mode (or with the marks unknown and no reveal)
/// a record naming no gallery hides too, as only galleries marked safe show there.
pub(crate) struct Sight<'a> {
    lib: &'a OpenLibrary,
    narrowed: bool,
    out: std::collections::HashSet<String>,
    // ponytail: one index read per gallery named, only in safe mode; a set of the safe ones if that gets slow
    asked: HashMap<String, bool>,
}

impl<'a> Sight<'a> {
    pub(crate) fn new(lib: &'a OpenLibrary) -> Result<Sight<'a>, LibraryError> {
        let shown = lib.shown();
        Ok(Sight {
            lib,
            narrowed: shown.safe_only || (lib.marks_unknown() && !shown.reveal),
            out: lib.out_of_sight()?,
            asked: HashMap::new(),
        })
    }

    pub(crate) fn hides(&mut self, gallery: Option<&str>) -> Result<bool, LibraryError> {
        Ok(match gallery {
            Some(g) if self.narrowed => {
                if let Some(h) = self.asked.get(g) {
                    *h
                } else {
                    let h = !self.lib.in_sight(g)?;
                    self.asked.insert(g.to_string(), h);
                    h
                }
            }
            Some(g) => self.out.contains(g),
            None => self.narrowed,
        })
    }
}

/// The rows the window may show, newest first, through the one filter (`Sight`): an entry whose gallery is out of
/// sight now is a row with no address.
pub fn rows<'a>(
    lib: &OpenLibrary,
    entries: impl DoubleEndedIterator<Item = &'a Entry>,
) -> Result<Vec<Row>, LibraryError> {
    let mut sight = Sight::new(lib)?;
    // Open only while the gallery's folder is in the library (a trashed one has moved into `.trash`)
    let images = &lib.paths().images_dir;
    let mut live: HashMap<&str, bool> = HashMap::new();
    let mut rows = Vec::new();
    for e in entries.rev() {
        let hidden = sight.hides(e.gallery.as_deref())?;
        rows.push(if hidden {
            Row {
                kind: e.kind,
                at: e.at,
                outcome: e.outcome.clone(),
                url: None,
                site: String::new(),
                gallery: None,
            }
        } else {
            Row {
                kind: e.kind,
                at: e.at,
                outcome: e.outcome.clone(),
                site: site_of(&e.url).unwrap_or_default(),
                url: Some(e.url.clone()),
                gallery: e
                    .gallery
                    .as_deref()
                    .filter(|g| {
                        *live
                            .entry(g)
                            .or_insert_with(|| images.join(g).join("gallery.json").exists())
                    })
                    .map(str::to_string),
            }
        });
    }
    Ok(rows)
}

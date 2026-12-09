//! Collections: `<data>/collections.json`, a list of `{ id, name, galleries }` (sealed with a key), changed only
//! through `Edit::Collections`. Entries Mezzotint doesn't understand (smart ones with `rules`, anything without a
//! `galleries` list) and unknown fields stay where they are.

use crate::edits::{Applied, Edit};
use crate::gallery::gallery_name;
use crate::library::OpenLibrary;
use crate::organise::{read_json, strings, write_json};
use crate::paths::LibraryError;
use crate::stored::read_stored;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

const FILE: &str = "collections.json";
pub const MAX_COLLECTIONS: usize = 200;
/// In characters.
pub const MAX_NAME: usize = 60;
const ID_CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub name: String,
    /// Gallery folder names.
    pub galleries: Vec<String>,
}

/// A fresh id: 8 characters of a-z0-9, not in `taken`.
#[must_use]
pub fn new_collection_id(taken: &[Collection]) -> String {
    loop {
        let id: String = (0..8)
            .map(|_| char::from(ID_CHARS[rand::random_range(0..ID_CHARS.len())]))
            .collect();
        if !taken.iter().any(|c| c.id == id) {
            return id;
        }
    }
}

/// 8 characters of a-z0-9, as `new_collection_id` makes them.
#[must_use]
pub fn collection_id(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|b| ID_CHARS.contains(&b))
}

/// A plain entry: a collection id, a `galleries` list and no `rules`.
fn plain(e: &Value) -> Option<&str> {
    let id = e.get("id")?.as_str().filter(|id| collection_id(id))?;
    (e.get("galleries")?.is_array() && e.get("rules").is_none()).then_some(id)
}

/// Which entries Mezzotint owns: the plain ones, each id's first, the first `MAX_COLLECTIONS` of them. Every other
/// entry (smart, unknown, a repeated id, one past the limit) is never shown, changed or dropped.
fn owned(entries: &[Value]) -> Vec<Option<&str>> {
    let mut ids = HashSet::new();
    entries
        .iter()
        .map(|e| plain(e).filter(|id| ids.len() < MAX_COLLECTIONS && ids.insert(*id)))
        .collect()
}

/// `galleries` with each of `gone` (by its index in `old`) put back where it was, as far as the list reaches.
fn with_gone(mut galleries: Vec<String>, old: &[String], gone: impl Fn(&str) -> bool) -> Vec<String> {
    for (i, g) in old.iter().enumerate() {
        if gone(g) && !galleries.contains(g) {
            galleries.insert(i.min(galleries.len()), g.clone());
        }
    }
    galleries
}

fn tidy_name(name: &str) -> String {
    name.trim()
        .chars()
        .take(MAX_NAME)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Names tidied, gallery names the format allows (once each), an id seen before dropped, at most `MAX_COLLECTIONS`.
fn tidy(list: impl IntoIterator<Item = Collection>) -> Vec<Collection> {
    let mut ids = HashSet::new();
    list.into_iter()
        .filter(|c| !c.id.is_empty() && ids.insert(c.id.clone()))
        .take(MAX_COLLECTIONS)
        .map(|c| {
            let mut seen = HashSet::new();
            Collection {
                name: tidy_name(&c.name),
                galleries: c
                    .galleries
                    .into_iter()
                    .filter(|g| gallery_name(g) && seen.insert(g.clone()))
                    .collect(),
                id: c.id,
            }
        })
        .collect()
}

impl OpenLibrary {
    fn collections_path(&self) -> std::path::PathBuf {
        self.paths().data_dir.join(FILE)
    }

    /// A gallery folder that's there (a name the format doesn't allow is never looked up).
    fn live(&self, gallery: &str) -> bool {
        gallery_name(gallery) && self.paths().images_dir.join(gallery).is_dir()
    }

    /// The plain collections in `<data>/collections.json`, in file order; entries with no `galleries` array or with
    /// rules of their own (smart collections) are left out here and kept on disk. Missing file: none.
    pub fn collections(&self) -> Result<Vec<Collection>, LibraryError> {
        let entries = match read_stored(&self.collections_path(), self.key()) {
            Ok(b) => match serde_json::from_slice::<Value>(&b) {
                Ok(Value::Array(a)) => a,
                // not a list: nothing to show (and an edit refuses to replace it)
                _ => Vec::new(),
            },
            Err(e) if e.not_found() => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(self.listed(&entries))
    }

    fn listed(&self, entries: &[Value]) -> Vec<Collection> {
        tidy(entries.iter().zip(owned(entries)).filter_map(|(e, id)| {
            Some(Collection {
                id: id?.to_string(),
                name: e.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                galleries: strings(e.get("galleries")),
            })
        }))
        .into_iter()
        .map(|mut c| {
            c.galleries.retain(|g| self.live(g));
            c
        })
        .collect()
    }

    /// `Edit::Collections`: the owned entries' places are filled with the list in its order (each keeping the unknown
    /// fields its id had, and the galleries no longer in the library it named, where they were), the rest appended; an
    /// owned entry not listed is dropped; every other entry stays where it was. Its undo is the list before.
    pub(crate) fn apply_collections(&self, list: &[Collection]) -> Result<Applied, LibraryError> {
        let list = tidy(list.iter().cloned());
        // one writer of the file at a time
        let _index = self.index();
        let path = self.collections_path();
        let entries = match read_json(&path, self.key(), Value::is_array)? {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        };
        let before = self.listed(&entries);
        let mine = owned(&entries);
        let mut old: HashMap<String, Map<String, Value>> = HashMap::new();
        for (e, id) in entries.iter().zip(&mine) {
            if let (Some(id), Some(obj)) = (id, e.as_object()) {
                old.insert((*id).to_string(), obj.clone());
            }
        }
        let mut fill = list.into_iter().map(|c| {
            let mut entry = old.remove(&c.id).unwrap_or_default();
            // a gallery set aside keeps its place, so restoring it brings it back here
            let galleries = with_gone(c.galleries, &strings(entry.get("galleries")), |g| !self.live(g));
            entry.insert("id".into(), c.id.into());
            entry.insert("name".into(), c.name.into());
            entry.insert("galleries".into(), galleries.into());
            Value::Object(entry)
        });
        let mut out = Vec::with_capacity(entries.len());
        for (e, id) in entries.iter().zip(mine) {
            if id.is_none() {
                out.push(e.clone());
            } else if let Some(next) = fill.next() {
                out.push(next);
            }
        }
        out.extend(fill);
        write_json(&path, &out, self.key())?;
        Ok(Applied {
            undo: Edit::Collections(before),
            done: 1,
            skipped: 0,
            already: 0,
            stopped: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Collection, collection_id, new_collection_id, tidy, with_gone};

    #[test]
    fn ids_and_tidy() {
        let id = new_collection_id(&[]);
        assert!(collection_id(&id));
        assert!(!collection_id("abc") && !collection_id("ABCDEFGH") && !collection_id("abcdefg-"));
        let v = |s: &[&str]| s.iter().map(ToString::to_string).collect::<Vec<_>>();
        let gone = |g: &str| g.starts_with('x');
        assert_eq!(
            with_gone(v(&["a", "b"]), &v(&["x1", "a", "x2", "b", "x3"]), gone),
            v(&["x1", "a", "x2", "b", "x3"]),
            "gone galleries back where they were"
        );
        assert_eq!(with_gone(v(&[]), &v(&["a", "x1"]), gone), v(&["x1"]));
        let c = |id: &str, name: &str| Collection {
            id: id.into(),
            name: name.into(),
            galleries: vec!["ok".into(), "../x".into(), "ok".into()],
        };
        let got = tidy([
            c("a", &format!("  {}  ", "é".repeat(90))),
            c("a", "again"),
            c("", "no id"),
        ]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "é".repeat(60));
        assert_eq!(got[0].galleries, ["ok"]);
    }
}

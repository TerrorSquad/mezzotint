//! Saved searches: `<data>/stillroom/searches.json` `searches` (sealed with a key), changed only through
//! `Edit::Searches`, so saving, renaming and deleting one undo.

use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::query::MAX_QUERY;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) const FILE: &str = "searches.json";
pub const MAX_SEARCHES: usize = 100;
/// In characters.
pub const MAX_NAME: usize = 60;
const ID_CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub id: String,
    pub name: String,
    /// The query's canonical text.
    pub query: String,
    pub place: Place,
}

/// Where a saved search runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Galleries,
    /// Every picture of the library.
    Pictures,
    Starred,
}

/// A fresh id: 8 characters of a-z0-9, not in `taken`.
#[must_use]
pub fn new_id(taken: &[SavedSearch]) -> String {
    loop {
        let id: String = (0..8)
            .map(|_| char::from(ID_CHARS[rand::random_range(0..ID_CHARS.len())]))
            .collect();
        if !taken.iter().any(|s| s.id == id) {
            return id;
        }
    }
}

/// Names trimmed and cut to `MAX_NAME` characters, queries cut to `MAX_QUERY`, an id seen before dropped, at most
/// `MAX_SEARCHES` kept.
pub fn tidy(list: impl IntoIterator<Item = SavedSearch>) -> Vec<SavedSearch> {
    let mut ids = std::collections::HashSet::new();
    list.into_iter()
        .filter(|s| ids.insert(s.id.clone()))
        .take(MAX_SEARCHES)
        .map(|mut s| {
            s.query = s.query.chars().take(MAX_QUERY).collect();
            s.name = s
                .name
                .trim()
                .chars()
                .take(MAX_NAME)
                .collect::<String>()
                .trim_end()
                .to_string();
            s
        })
        .collect()
}

/// A `searches.json` value's list, entry by entry: one that doesn't read is dropped.
pub(crate) fn from_file(v: &Value) -> Vec<SavedSearch> {
    let entries = v
        .get("searches")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    tidy(entries.iter().filter_map(|e| SavedSearch::deserialize(e).ok()))
}

impl OpenLibrary {
    /// `searches.json`'s `searches`, read entry by entry: a bad entry is dropped, names trimmed and cut to 60
    /// characters, at most 100 kept; missing or not JSON is empty; a sealed file that won't open is an error.
    pub fn searches(&self) -> Result<Vec<SavedSearch>, LibraryError> {
        Ok(from_file(&self.read_own_json(FILE, Value::Null)?))
    }

    /// Replaces the list (only the `searches` key), returning the list before as read back (tidied): undoing restores
    /// that tidied list, not the file's raw bytes.
    pub(crate) fn replace_searches(&self, list: &[SavedSearch]) -> Result<Vec<SavedSearch>, LibraryError> {
        let mut before = Vec::new();
        let list = serde_json::to_value(tidy(list.iter().cloned())).map_err(std::io::Error::other)?;
        self.update_own_json(FILE, |v| {
            before = from_file(v);
            v["searches"] = list;
        })?;
        Ok(before)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::edits::Edit;
    use crate::key::Key;
    use crate::sealed::is_sealed;
    use serde_json::json;

    const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn library(keyed: bool) -> (tempfile::TempDir, OpenLibrary) {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let name = if keyed { "keyed" } else { "plain" };
        copy(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/library-{name}")),
            &data,
        );
        let key = keyed.then(|| Key::parse(K1).unwrap());
        let lib = OpenLibrary::open(data, &|_| None, key).unwrap();
        (d, lib)
    }

    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                copy(&e.path(), &to.join(e.file_name()));
            } else {
                std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }

    fn entry(i: usize) -> Value {
        json!({"id": format!("id{i:06}"), "name": format!("  search {i} "), "query": "w>10", "place": "galleries"})
    }

    fn lenient(keyed: bool) {
        let (_d, lib) = library(keyed);
        assert!(lib.searches().unwrap().is_empty(), "missing is empty");
        let mut list = vec![
            json!({"id": "x", "name": "no place", "query": "a"}),
            json!(7),
            json!({"id": "long", "name": "é".repeat(200), "query": "c".repeat(900), "place": "starred"}),
            json!({"id": "long", "name": "the same id again", "query": "dogs", "place": "galleries"}),
        ];
        list.extend((0..120).map(entry));
        lib.update_own_json(FILE, |v| {
            v["searches"] = Value::Array(list);
            v["other"] = json!({"kept": true});
        })
        .unwrap();
        let got = lib.searches().unwrap();
        assert_eq!(got.len(), MAX_SEARCHES);
        assert_eq!(got[0].name, "é".repeat(MAX_NAME));
        assert_eq!(got[0].place, Place::Starred);
        assert_eq!(got[0].query, "c".repeat(MAX_QUERY), "cut to what the box parses");
        assert!(
            got.iter().filter(|s| s.id == "long").count() == 1,
            "an id once: the first"
        );
        assert_eq!(got[1].name, "search 0");
        assert_eq!(got[99].id, "id000098");

        let path = lib.paths().own_dir.join(FILE);
        let raw = std::fs::read(&path).unwrap();
        assert_eq!(is_sealed(&raw), keyed);
        if keyed {
            assert!(!raw.windows(6).any(|w| w == b"search"), "names never plain on disk");
        }
        lib.replace_searches(&got[..2]).unwrap();
        let v: Value = lib.read_own_json(FILE, Value::Null).unwrap();
        assert_eq!(v["other"], json!({"kept": true}), "other keys survive a write");
        assert_eq!(lib.searches().unwrap(), got[..2].to_vec());
        assert_eq!(is_sealed(&std::fs::read(&path).unwrap()), keyed);
    }

    #[test]
    fn searches_lenient() {
        lenient(false);
        let (_d, lib) = library(false);
        std::fs::write(lib.paths().own_dir.join(FILE), b"not json").unwrap();
        assert!(lib.searches().unwrap().is_empty(), "not JSON is empty");
    }

    #[test]
    fn searches_sealed() {
        lenient(true);
        let (_d, lib) = library(true);
        // sealed under another key: an error, never an empty list that a write would then replace
        let other = Key::parse("AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
        crate::stored::write_stored(&lib.paths().own_dir.join(FILE), b"{}", Some(&other)).unwrap();
        assert!(lib.searches().is_err());
    }

    #[test]
    fn searches_edit_undoes() {
        for keyed in [false, true] {
            let (_d, lib) = library(keyed);
            let start = tidy((0..3).map(|i| SavedSearch::deserialize(entry(i)).unwrap()));
            lib.replace_searches(&start).unwrap();
            let path = lib.paths().own_dir.join(FILE);
            let before: Value = lib.read_own_json(FILE, Value::Null).unwrap();
            let mut next = start.clone();
            next.remove(1);
            next.push(SavedSearch {
                id: new_id(&next),
                name: "New".into(),
                query: "-starred".into(),
                place: Place::Pictures,
            });
            let applied = lib.apply(&Edit::Searches(next.clone()), 0).unwrap();
            assert_eq!(lib.searches().unwrap(), next);
            assert_eq!(applied.undo, Edit::Searches(start));
            lib.apply(&applied.undo, 0).unwrap();
            let after: Value = lib.read_own_json(FILE, Value::Null).unwrap();
            assert_eq!(after, before);
            assert_eq!(is_sealed(&std::fs::read(&path).unwrap()), keyed);
        }
    }

    #[test]
    fn new_ids() {
        let id = new_id(&[]);
        assert_eq!(id.len(), 8);
        assert!(id.bytes().all(|b| ID_CHARS.contains(&b)));
    }
}

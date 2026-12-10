//! Saved searches (M14) became smart folders on 2026-12-10 (ADR 0017's amendment): `<data>/mezzotint/searches.json`
//! `searches` (sealed with a key) is now only read, once, at open (`fold_searches`), and emptied after its entries are
//! smart folders. Nothing else reads or writes it.

use crate::collections::collection_id;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::query::MAX_QUERY;
use crate::smart::{MAX_SMART, Match, Place, SmartFolder, new_id, tidy};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) const FILE: &str = "searches.json";

/// An entry of `searches.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedSearch {
    pub id: String,
    pub name: String,
    /// The query's canonical text.
    pub query: String,
    pub place: Place,
}

/// A `searches.json` value's list, entry by entry: one that doesn't read is dropped, an id seen before too, queries
/// cut to `MAX_QUERY` (as the search box parsed them).
fn from_file(v: &Value) -> Vec<SavedSearch> {
    let mut ids = std::collections::HashSet::new();
    let entries = v
        .get("searches")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    entries
        .iter()
        .filter_map(|e| SavedSearch::deserialize(e).ok())
        .filter(|s| ids.insert(s.id.clone()))
        .map(|mut s| {
            s.query = s.query.chars().take(MAX_QUERY).collect();
            s
        })
        .collect()
}

impl OpenLibrary {
    /// Moves the saved searches into the smart folders, Match all, each at its place (its id kept when free and in a
    /// smart folder's form, else a fresh one); then `searches.json` keeps only what didn't fit under `MAX_SMART` (an
    /// empty list once all did: the file is never removed). A search already there as a folder (the same name, text
    /// and place) is left out, so a run cut short between the two writes never makes a folder twice. A format
    /// upgrade at open, not an edit: it has no undo step. Both files are written as their own writers write them
    /// (sealed with a key, atomic).
    pub(crate) fn fold_searches(&self) -> Result<(), LibraryError> {
        let searches = from_file(&self.read_own_json(FILE, Value::Null)?);
        if searches.is_empty() {
            return Ok(());
        }
        let mut folders = self.smart_folders()?;
        let mut left = Vec::new();
        for s in searches {
            let taken: Vec<&str> = folders.iter().map(|f| f.id.as_str()).collect();
            let id = if collection_id(&s.id) && !taken.contains(&s.id.as_str()) {
                s.id.clone()
            } else {
                new_id(&taken)
            };
            // as the file will hold it (the name trimmed and cut), so it compares with what a cut-short run wrote
            let f = tidy([SmartFolder {
                id,
                name: s.name.clone(),
                matches: Match::All,
                query: s.query.clone(),
                place: s.place,
            }])
            .remove(0);
            if folders
                .iter()
                .any(|o| o.name == f.name && o.query == f.query && o.place == f.place)
            {
                continue;
            }
            if folders.len() >= MAX_SMART {
                left.push(s);
            } else {
                folders.push(f);
            }
        }
        self.apply_smart(&folders)?;
        let left = serde_json::to_value(left).map_err(std::io::Error::other)?;
        self.update_own_json(FILE, |v| v["searches"] = left)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::key::Key;
    use crate::sealed::is_sealed;
    use serde_json::json;

    const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    /// A copy of the fixture library with `searches` and `folders` written as an older Mezzotint left them, then
    /// opened.
    fn library(keyed: bool, searches: &Value, folders: &Value) -> (tempfile::TempDir, OpenLibrary) {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let name = if keyed { "keyed" } else { "plain" };
        copy(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/library-{name}")),
            &data,
        );
        let key = keyed.then(|| Key::parse(K1).unwrap());
        let own = data.join("mezzotint");
        std::fs::create_dir_all(&own).unwrap();
        for (file, v) in [(FILE, searches), (crate::smart::FILE, folders)] {
            let bytes = serde_json::to_vec(v).unwrap();
            crate::stored::write_stored(&own.join(file), &bytes, key.as_ref()).unwrap();
        }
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

    fn left(lib: &OpenLibrary) -> Vec<SavedSearch> {
        from_file(&lib.read_own_json(FILE, Value::Null).unwrap())
    }

    fn old_files() -> (Value, Value) {
        let searches = json!({"searches": [
            {"id": "abcd1234", "name": "Big", "query": "w>1000", "place": "galleries"},
            {"id": "BAD id", "name": "Mine", "query": "starred", "place": "pictures"},
            {"id": "aaaaaaaa", "name": "Taken id", "query": "rating>=4", "place": "starred"},
            {"id": "x", "name": "no place", "query": "a"},
        ], "other": 1});
        // a folder from before places: no `place`
        let folders = json!({"folders": [{"id": "aaaaaaaa", "name": "Red", "matches": "any", "query": "label:red"}]});
        (searches, folders)
    }

    fn merges(keyed: bool) {
        let (searches, folders) = old_files();
        let (_d, lib) = library(keyed, &searches, &folders);
        let got = lib.smart_folders().unwrap();
        let shape: Vec<_> = got
            .iter()
            .map(|f| (f.name.as_str(), f.query.as_str(), f.place, f.matches))
            .collect();
        assert_eq!(
            shape,
            [
                ("Red", "label:red", Place::Galleries, Match::Any),
                ("Big", "w>1000", Place::Galleries, Match::All),
                ("Mine", "starred", Place::Pictures, Match::All),
                ("Taken id", "rating>=4", Place::Starred, Match::All),
            ],
            "the old folder reads as galleries; an entry that doesn't read was never a search"
        );
        assert_eq!(got[1].id, "abcd1234", "the id kept");
        assert!(collection_id(&got[2].id) && collection_id(&got[3].id) && got[3].id != "aaaaaaaa");
        assert_eq!(left(&lib), Vec::new());
        let raw = lib.read_own_json(FILE, Value::Null).unwrap();
        assert_eq!(raw["other"], json!(1), "emptied, its other keys kept");
        for file in [FILE, crate::smart::FILE] {
            let bytes = std::fs::read(lib.paths().own_dir.join(file)).unwrap();
            assert_eq!(is_sealed(&bytes), keyed, "{file}");
        }

        // again (a second open): nothing changes
        let before = std::fs::read(lib.paths().own_dir.join(crate::smart::FILE)).unwrap();
        lib.fold_searches().unwrap();
        assert_eq!(
            std::fs::read(lib.paths().own_dir.join(crate::smart::FILE)).unwrap(),
            before
        );
        // cut short after the folders were written: the searches back in the file make no second folder
        lib.update_own_json(FILE, |v| v["searches"] = searches["searches"].clone())
            .unwrap();
        lib.fold_searches().unwrap();
        assert_eq!(lib.smart_folders().unwrap(), got);
        assert_eq!(left(&lib), Vec::new());
    }

    #[test]
    fn searches_fold_into_smart() {
        merges(false);
    }

    #[test]
    fn searches_fold_into_smart_sealed() {
        merges(true);
    }

    #[test]
    fn searches_fold_keeps_what_doesnt_fit() {
        let folders: Vec<Value> = (0..MAX_SMART - 1)
            .map(|i| json!({"id": format!("f{i:07}"), "name": format!("F{i}"), "matches": "all", "query": ""}))
            .collect();
        let searches = json!({"searches": [
            {"id": "s0000001", "name": "One", "query": "a", "place": "galleries"},
            {"id": "s0000002", "name": "Two", "query": "b", "place": "pictures"},
        ]});
        let (_d, lib) = library(false, &searches, &json!({ "folders": folders }));
        let got = lib.smart_folders().unwrap();
        assert_eq!(got.len(), MAX_SMART);
        assert_eq!(got.last().unwrap().name, "One");
        let rest = left(&lib);
        assert_eq!(rest.len(), 1, "what didn't fit stays a saved search, never lost");
        assert_eq!(rest[0].name, "Two");
        // a folder deleted later: the next open takes it in
        lib.apply_smart(&got[1..]).unwrap();
        lib.fold_searches().unwrap();
        assert_eq!(lib.smart_folders().unwrap().last().unwrap().name, "Two");
        assert_eq!(left(&lib), Vec::new());
    }

    #[test]
    fn searches_fold_nothing_writes_nothing() {
        let (_d, lib) = library(false, &json!({"searches": []}), &json!({"folders": []}));
        let path = lib.paths().own_dir.join(crate::smart::FILE);
        std::fs::remove_file(&path).unwrap();
        lib.fold_searches().unwrap();
        assert!(!path.exists(), "no saved searches: no smart-folders.json made");
    }
}

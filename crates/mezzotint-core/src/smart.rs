//! Smart folders: `<data>/mezzotint/smart-folders.json` `{"folders":[{"id","name","matches","query","place"}]}`,
//! sealed with a key (ADR 0017), changed only through `Edit::SmartFolders`, so each change undoes. A folder is a
//! search's canonical text, where it runs (`place`: the galleries, every picture or the starred ones; a file from
//! before places is galleries) and Match all or any: its clauses joined by AND (as the search box) or OR, through the
//! one evaluator. The text is parsed when the folder is used; one that no longer parses holds nothing (`query::parse`
//! says why). Saved searches (`searches.rs`) were folded into these on 2026-12-10.

use crate::collections::{MAX_NAME, collection_id, new_collection_id};
use crate::edits::{Applied, Edit};
use crate::labels::replace_entries;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::query::{MAX_QUERY, parse};
use crate::query_sql::galleries_sql_any;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

pub(crate) const FILE: &str = "smart-folders.json";
pub const MAX_SMART: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Match {
    All,
    Any,
}

/// Where a smart folder runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// The galleries grid, its clauses joined by Match all or any.
    #[default]
    Galleries,
    /// Every picture of the library, the text in the search box.
    Pictures,
    /// The starred pictures, the text in the search box.
    Starred,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartFolder {
    /// 8 characters of a-z0-9 (`collections::collection_id`'s form).
    pub id: String,
    pub name: String,
    pub matches: Match,
    /// The query's canonical text, at most `MAX_QUERY` characters.
    pub query: String,
    /// Missing (a file from before places) is `Galleries`.
    #[serde(default)]
    pub place: Place,
}

/// A fresh id in `collection_id`'s form that isn't in `taken`: a new smart folder's or tag group's.
#[must_use]
pub fn new_id(taken: &[&str]) -> String {
    loop {
        let id = new_collection_id(&[]);
        if !taken.contains(&id.as_str()) {
            return id;
        }
    }
}

/// Names trimmed and cut to `MAX_NAME` characters (a query is never cut: one too long holds nothing, and an edit
/// refuses it), an id seen before dropped, at most
/// `MAX_SMART` kept.
#[must_use]
pub fn tidy(list: impl IntoIterator<Item = SmartFolder>) -> Vec<SmartFolder> {
    let mut ids = HashSet::new();
    list.into_iter()
        .filter(|f| ids.insert(f.id.clone()))
        .take(MAX_SMART)
        .map(|mut f| {
            f.name = f
                .name
                .trim()
                .chars()
                .take(MAX_NAME)
                .collect::<String>()
                .trim_end()
                .to_string();
            f
        })
        .collect()
}

/// A `smart-folders.json` value's folders: an entry that doesn't read is left out (and kept on disk by an edit).
fn folders_of(v: &Value) -> Vec<SmartFolder> {
    let entries = v
        .get("folders")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    tidy(entries.iter().filter_map(|e| SmartFolder::deserialize(e).ok()))
}

fn shaped(v: &Value) -> bool {
    v.is_object() && v.get("folders").is_none_or(Value::is_array)
}

/// The edit's ids and query lengths, before anything is written.
pub(crate) fn check(list: &[SmartFolder]) -> Result<(), LibraryError> {
    if !list.iter().all(|f| collection_id(&f.id)) {
        Err(LibraryError::BadName("smart folder".into()))
    } else if list.iter().any(|f| f.query.chars().count() > MAX_QUERY) {
        Err(LibraryError::BadValue("query".into()))
    } else {
        Ok(())
    }
}

impl OpenLibrary {
    /// The smart folders, tidied. Missing or not JSON is none; a sealed file that won't open is an error.
    pub fn smart_folders(&self) -> Result<Vec<SmartFolder>, LibraryError> {
        Ok(folders_of(&self.read_own_json(FILE, Value::Null)?))
    }

    /// The galleries shown (`shown`) a folder holds now: its clauses joined by AND or OR, through the one evaluator.
    /// A query that no longer parses holds nothing; Match any with no clause holds nothing, Match all everything (an
    /// empty search).
    pub fn smart_galleries(&self, f: &SmartFolder, now: &jiff::ZonedDateTime) -> Result<HashSet<String>, LibraryError> {
        let Ok(q) = parse(&f.query) else {
            return Ok(HashSet::new());
        };
        match f.matches {
            Match::All => self.galleries_matching(&q, now),
            Match::Any => self.index().galleries_where(self.view(), &galleries_sql_any(&q, now)),
        }
    }

    /// `Edit::SmartFolders`: the list replaced whole (entries that don't read stay where they were), its undo the list
    /// before as read back (tidied).
    pub(crate) fn apply_smart(&self, list: &[SmartFolder]) -> Result<Applied, LibraryError> {
        let mut before = Vec::new();
        let list = tidy(list.iter().cloned());
        self.update_own_json_strict(FILE, shaped, |v| {
            before = folders_of(v);
            let entries = v.get("folders").and_then(Value::as_array).cloned().unwrap_or_default();
            v["folders"] = Value::Array(replace_entries(&entries, list));
        })?;
        Ok(Applied {
            undo: Edit::SmartFolders(before),
            done: 1,
            skipped: 0,
            already: 0,
            stopped: None,
        })
    }
}

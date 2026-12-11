//! Ratings, colour labels, gallery stars and the hide and safe marks (`<data>/mezzotint/labels.json`) and tag groups
//! (`<data>/mezzotint/tag-groups.json`), Mezzotint's own files, sealed with a key (ADR 0017, 0019). Changed only
//! through `Edit::Ratings`, `ColourLabels`, `GalleryStars`, `Hide`, `Safe` and `TagGroups`, so each undoes. A
//! gallery's labels are keyed by its folder name, a picture's rating by its file name (its content id), so a picture carries its rating
//! into whichever gallery holds it. Entries for names no longer in the library stay on disk.

use crate::collections::collection_id;
use crate::edits::{Applied, Edit};
use crate::gallery::{gallery_name, picture_name};
use crate::library::OpenLibrary;
use crate::organise::clean_tag;
use crate::paths::LibraryError;
use crate::shown::Marks;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

pub(crate) const LABELS: &str = "labels.json";
pub(crate) const TAG_GROUPS: &str = "tag-groups.json";
pub const MAX_GROUPS: usize = 50;
/// In characters.
pub const MAX_GROUP_NAME: usize = 40;
pub const MAX_RATING: u8 = 5;

/// A gallery's entry in `labels.json`: rating (0: none), colour label, hide, safe and star marks.
pub(crate) type GalleryEntry = (u8, Option<Colour>, Marks);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colour {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Grey,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TagGroup {
    /// 8 characters of a-z0-9 (`collections::collection_id`'s form).
    pub id: String,
    pub name: String,
    pub colour: Colour,
    pub tags: Vec<String>,
}

/// What a rating is on: a gallery (folder name) or a picture (file name, wherever it is).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Rated {
    Gallery(String),
    Picture(String),
}

/// Names trimmed and cut to `MAX_GROUP_NAME`, tags cleaned (`clean_tag`) and each in one group only (a later group
/// loses it), an id seen before dropped, at most `MAX_GROUPS` kept.
#[must_use]
pub fn tidy_groups(list: impl IntoIterator<Item = TagGroup>) -> Vec<TagGroup> {
    let (mut ids, mut tags) = (HashSet::new(), HashSet::new());
    list.into_iter()
        .filter(|g| ids.insert(g.id.clone()))
        .take(MAX_GROUPS)
        .map(|mut g| {
            g.name = g
                .name
                .trim()
                .chars()
                .take(MAX_GROUP_NAME)
                .collect::<String>()
                .trim_end()
                .to_string();
            g.tags = g
                .tags
                .iter()
                .filter_map(|t| clean_tag(t))
                .filter(|t| tags.insert(t.clone()))
                .collect();
            g
        })
        .collect()
}

/// A `tag-groups.json` value's groups: an entry that doesn't read is left out (and kept on disk by an edit).
fn groups_of(v: &Value) -> Vec<TagGroup> {
    let entries = v.get("groups").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    tidy_groups(entries.iter().filter_map(|e| TagGroup::deserialize(e).ok()))
}

/// `entries` with the places of those that read as a `T` filled with `list` in its order (each keeping the fields
/// Mezzotint doesn't know that its `id` had), the rest appended; an entry that doesn't read (a colour from a later
/// version) stays where it was. Tag groups and smart folders.
pub(crate) fn replace_entries<T: Serialize + serde::de::DeserializeOwned>(
    entries: &[Value],
    list: Vec<T>,
) -> Vec<Value> {
    let reads = |e: &Value| T::deserialize(e).is_ok();
    let mut old: HashMap<String, Map<String, Value>> = entries
        .iter()
        .filter(|e| reads(e))
        .filter_map(|e| {
            let o = e.as_object()?;
            Some((o.get("id")?.as_str()?.to_string(), o.clone()))
        })
        .collect();
    let mut fill = list.into_iter().map(|item| {
        let new = match serde_json::to_value(item) {
            Ok(Value::Object(new)) => new,
            _ => Map::new(),
        };
        let mut entry = new
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| old.remove(id))
            .unwrap_or_default();
        entry.extend(new);
        Value::Object(entry)
    });
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        if !reads(e) {
            out.push(e.clone());
        } else if let Some(next) = fill.next() {
            out.push(next);
        }
    }
    out.extend(fill);
    out
}

/// `labels.json` as an edit reads it: its sections objects when there.
fn labels_shaped(v: &Value) -> bool {
    v.is_object()
        && ["galleries", "pictures"]
            .iter()
            .all(|k| v.get(k).is_none_or(Value::is_object))
}

fn groups_shaped(v: &Value) -> bool {
    v.is_object() && v.get("groups").is_none_or(Value::is_array)
}

/// A stored rating, 1 to 5; anything else is none.
fn rating_of(entry: Option<&Value>) -> u8 {
    entry
        .and_then(|e| e.get("rating"))
        .and_then(Value::as_u64)
        .and_then(|r| u8::try_from(r).ok())
        .filter(|r| (1..=MAX_RATING).contains(r))
        .unwrap_or(0)
}

/// The galleries a `labels.json` at `path` hides (a backup's copy): empty when there is none, None when it is there
/// but doesn't read (the caller then hides every gallery: it fails closed).
pub(crate) fn hidden_in(path: &std::path::Path, key: Option<&crate::key::Key>) -> Option<HashSet<String>> {
    let v = crate::organise::read_json(path, key, labels_shaped)
        .ok()?
        .unwrap_or(Value::Null);
    Some(
        v.get("galleries")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(_, e)| mark_of(Some(e), "hide"))
            .map(|(name, _)| name.clone())
            .collect(),
    )
}

/// A gallery's `hide`, `safe` or `star`: true only when it is `true`.
fn mark_of(entry: Option<&Value>, field: &str) -> bool {
    entry.and_then(|e| e.get(field)).and_then(Value::as_bool) == Some(true)
}

fn colour_of(entry: Option<&Value>) -> Option<Colour> {
    entry
        .and_then(|e| e.get("colour"))
        .and_then(|c| Colour::deserialize(c).ok())
}

/// `v[section][name]`, made an object when it isn't one.
fn entry<'a>(v: &'a mut Value, section: &str, name: &str) -> &'a mut Map<String, Value> {
    if !v[section].is_object() {
        v[section] = Value::Object(Map::new());
    }
    let e = v[section]
        .as_object_mut()
        .expect("made an object")
        .entry(name)
        .or_insert_with(|| Value::Object(Map::new()));
    if !e.is_object() {
        *e = Value::Object(Map::new());
    }
    e.as_object_mut().expect("made an object")
}

/// Sets or (with `None`) drops `field` of `v[section][name]`; an entry left empty drops itself.
fn set_field(v: &mut Value, section: &str, name: &str, field: &str, value: Option<Value>) {
    let e = entry(v, section, name);
    if let Some(x) = value {
        e.insert(field.to_string(), x);
    } else {
        e.shift_remove(field);
        if e.is_empty() {
            v[section].as_object_mut().expect("an object").shift_remove(name);
        }
    }
}

/// The label edits' names (`gallery_name`, `picture_name`, tag group ids as `collection_id`) and ratings (0 to 5),
/// before anything is written.
pub(crate) fn check(edit: &Edit) -> Result<(), LibraryError> {
    let bad = |field: &str| Err(LibraryError::BadName(field.to_string()));
    match edit {
        Edit::Ratings(v) => {
            if v.iter().any(|(_, r)| *r > MAX_RATING) {
                Err(LibraryError::BadValue("rating".into()))
            } else if v
                .iter()
                .any(|(r, _)| matches!(r, Rated::Gallery(g) if !gallery_name(g)))
            {
                bad("gallery")
            } else if v
                .iter()
                .any(|(r, _)| matches!(r, Rated::Picture(f) if !picture_name(f)))
            {
                bad("picture")
            } else {
                Ok(())
            }
        }
        Edit::ColourLabels(v) if v.iter().any(|(g, _)| !gallery_name(g)) => bad("gallery"),
        Edit::Hide(v) | Edit::Safe(v) | Edit::GalleryStars(v) if v.iter().any(|(g, _)| !gallery_name(g)) => {
            bad("gallery")
        }
        Edit::TagGroups(v) if !v.iter().all(|g| collection_id(&g.id)) => bad("tag group"),
        _ => Ok(()),
    }
}

fn applied(undo: Edit, asked: usize, done: usize) -> Applied {
    Applied {
        undo,
        done,
        skipped: asked.saturating_sub(done),
        already: 0,
        stopped: None,
    }
}

impl OpenLibrary {
    /// Each gallery's (rating, colour label) by folder name, entries with neither left out. Missing or not JSON is
    /// empty; a sealed file that won't open is an error.
    pub fn gallery_labels(&self) -> Result<HashMap<String, (u8, Option<Colour>)>, LibraryError> {
        Ok(self
            .gallery_entries()?
            .into_iter()
            .map(|(name, (rating, colour, _))| (name, (rating, colour)))
            .filter(|(_, l)| *l != (0, None))
            .collect())
    }

    /// Every gallery entry of `labels.json`: (rating, colour, marks), entries with nothing Mezzotint reads too. A
    /// file that isn't JSON or isn't in shape is an error, never "no marks": hiding fails closed.
    pub(crate) fn gallery_entries(&self) -> Result<HashMap<String, GalleryEntry>, LibraryError> {
        let path = self.paths().own_dir.join(LABELS);
        let v = crate::organise::read_json(&path, self.key(), labels_shaped)?.unwrap_or(Value::Null);
        Ok(v.get("galleries")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(name, e)| {
                let marks = Marks {
                    hide: mark_of(Some(e), "hide"),
                    safe: mark_of(Some(e), "safe"),
                    star: mark_of(Some(e), "star"),
                };
                (name.clone(), (rating_of(Some(e)), colour_of(Some(e)), marks))
            })
            .collect())
    }

    /// Each rated picture's rating, by file name.
    pub fn picture_ratings(&self) -> Result<HashMap<String, u8>, LibraryError> {
        let v: Value = self.read_own_json(LABELS, Value::Null)?;
        Ok(v.get("pictures")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(name, e)| (name.clone(), rating_of(Some(e))))
            .filter(|(_, r)| *r > 0)
            .collect())
    }

    /// The tag groups, tidied (`tidy_groups`).
    pub fn tag_groups(&self) -> Result<Vec<TagGroup>, LibraryError> {
        Ok(groups_of(&self.read_own_json(TAG_GROUPS, Value::Null)?))
    }

    /// Gallery `name` was purged for good: its labels, seen mark and place go, so a new gallery that takes the name later
    /// starts unlabelled and unseen (ADR 0017). Best effort: a file that won't read or write keeps the entry.
    pub(crate) fn forget_gallery_marks(&self, name: &str) {
        self.forget_gallery_view(name);
        self.forget_face_gallery(name);
        let mut changed = false;
        let _ = self.update_own_json_strict(LABELS, labels_shaped, |v| {
            if let Some(g) = v.get_mut("galleries").and_then(Value::as_object_mut) {
                changed |= g.shift_remove(name).is_some();
            }
        });
        if changed {
            let _ = self.mirror_labels();
        }
        changed = false;
        let _ = self.update_own_json_strict(crate::seen::FILE, Value::is_object, |v| {
            if let Some(g) = v.get_mut("galleries").and_then(Value::as_array_mut) {
                let before = g.len();
                g.retain(|n| n.as_str() != Some(name));
                changed = g.len() != before;
            }
        });
        if changed && self.mirror_seen().is_err() {
            self.index().clear_seen().ok();
        }
        // and where it was left (ADR 0020)
        let _ = self.update_own_json_strict(crate::places::FILE, Value::is_object, |v| {
            if let Some(g) = v.get_mut("galleries").and_then(Value::as_object_mut) {
                g.shift_remove(name);
            }
        });
    }

    /// The index's label tables filled again from `labels.json` (`index::LABELS`, `index::MARKS`). When they won't
    /// fill, the cache is cleared (`clear_labels`) and the marks are unknown, so nothing lists until they read:
    /// hiding fails closed (ADR 0019).
    pub(crate) fn mirror_labels(&self) -> Result<(), LibraryError> {
        let filled = (|| {
            let mut galleries = self.gallery_entries()?;
            galleries.retain(|_, (rating, colour, marks)| (*rating, *colour, *marks) != (0, None, Marks::default()));
            let pictures = self.picture_ratings()?;
            self.index().load_labels(&galleries, &pictures)
        })();
        if filled.is_err() {
            // unknown before the cache changes, so no listing sees a cleared cache as "nothing hidden"
            self.marks_unknown.store(true, Ordering::SeqCst);
            self.index().clear_labels().ok();
        } else {
            self.marks_unknown.store(false, Ordering::SeqCst);
        }
        self.sight_generation.fetch_add(1, Ordering::SeqCst);
        filled
    }

    /// A gallery restored from the Trash under another name keeps its hide and safe marks: a hidden one never shows
    /// because its name was taken meanwhile. Written for `to` before the folder moves there, so no listing sees it
    /// unmarked. Marks that don't read, or a carry that doesn't write, refuse the restore (it fails closed: the
    /// gallery stays in the Trash rather than come back unhidden). Returns the marks carried.
    pub(crate) fn carry_marks(&self, from: &str, to: &str) -> Result<Marks, LibraryError> {
        let marks = match self.gallery_entries() {
            // a star isn't carried: like a rating, it stays with the name
            Ok(mut e) => e
                .remove(from)
                .map_or_else(Marks::default, |(_, _, m)| Marks { star: false, ..m }),
            Err(e) => {
                // and the listings learn the marks are unknown too
                let _ = self.mirror_labels();
                return Err(e);
            }
        };
        if marks == Marks::default() {
            return Ok(marks);
        }
        self.update_own_json_strict(LABELS, labels_shaped, |v| {
            for (field, on) in [("hide", marks.hide), ("safe", marks.safe)] {
                if on {
                    set_field(v, "galleries", to, field, Some(true.into()));
                }
            }
        })?;
        let _ = self.mirror_labels();
        Ok(marks)
    }

    /// After a carry and the move: `from`'s safe mark goes, since the gallery holding that name now may not own it
    /// (a safe mark only lets a gallery show). Its `hide` stays: a mark left on the wrong gallery hides, never shows.
    pub(crate) fn drop_safe(&self, from: &str) {
        let wrote = self.update_own_json_strict(LABELS, labels_shaped, |v| {
            set_field(v, "galleries", from, "safe", None);
        });
        if wrote.is_ok() {
            let _ = self.mirror_labels();
        }
    }

    /// `Edit::Ratings`, `ColourLabels`, the marks and `TagGroups`: one write of the file, under the own files' lock (a file that
    /// won't read or isn't in shape is an error and stays as it is; nothing changed writes nothing), then the index's
    /// label tables, so a search sees it at once. The undo holds the old value of each item that changed, last first
    /// (so an item named twice undoes to its first value).
    pub(crate) fn apply_labels(&self, edit: &Edit) -> Result<Applied, LibraryError> {
        let a = self.write_labels(edit)?;
        // the file is written: the edit is whole and undoes even if the cache didn't fill; an empty cache is never a
        // stale one (the next open fills it again)
        if !matches!(edit, Edit::TagGroups(_)) && self.mirror_labels().is_err() {
            eprintln!("mezzotint: the index's label cache didn't fill; it fills again when the library opens");
        }
        Ok(a)
    }

    fn write_labels(&self, edit: &Edit) -> Result<Applied, LibraryError> {
        match edit {
            Edit::Ratings(items) => {
                let mut undo = Vec::new();
                self.update_own_json_strict(LABELS, labels_shaped, |v| {
                    for (rated, rating) in items {
                        let (section, name) = match rated {
                            Rated::Gallery(n) => ("galleries", n),
                            Rated::Picture(n) => ("pictures", n),
                        };
                        let old = rating_of(v.get(section).and_then(|s| s.get(name)));
                        if old != *rating {
                            set_field(v, section, name, "rating", (*rating > 0).then(|| (*rating).into()));
                            undo.push((rated.clone(), old));
                        }
                    }
                })?;
                undo.reverse();
                let done = undo.len();
                Ok(applied(Edit::Ratings(undo), items.len(), done))
            }
            Edit::ColourLabels(items) => {
                let mut undo = Vec::new();
                self.update_own_json_strict(LABELS, labels_shaped, |v| {
                    for (name, colour) in items {
                        let old = colour_of(v.get("galleries").and_then(|s| s.get(name)));
                        if old != *colour {
                            let new = colour.map(|c| serde_json::to_value(c).expect("a colour serializes"));
                            set_field(v, "galleries", name, "colour", new);
                            undo.push((name.clone(), old));
                        }
                    }
                })?;
                undo.reverse();
                let done = undo.len();
                Ok(applied(Edit::ColourLabels(undo), items.len(), done))
            }
            Edit::Hide(items) | Edit::Safe(items) | Edit::GalleryStars(items) => {
                let field = match edit {
                    Edit::Hide(_) => "hide",
                    Edit::Safe(_) => "safe",
                    _ => "star",
                };
                let mut undo = Vec::new();
                self.update_own_json_strict(LABELS, labels_shaped, |v| {
                    for (name, on) in items {
                        let old = mark_of(v.get("galleries").and_then(|s| s.get(name)), field);
                        if old != *on {
                            set_field(v, "galleries", name, field, on.then(|| true.into()));
                            undo.push((name.clone(), old));
                        }
                    }
                })?;
                undo.reverse();
                let done = undo.len();
                let undo = match field {
                    "hide" => Edit::Hide(undo),
                    "safe" => Edit::Safe(undo),
                    _ => Edit::GalleryStars(undo),
                };
                Ok(applied(undo, items.len(), done))
            }
            Edit::TagGroups(list) => {
                let mut before = Vec::new();
                let list = tidy_groups(list.iter().cloned());
                self.update_own_json_strict(TAG_GROUPS, groups_shaped, |v| {
                    before = groups_of(v);
                    let entries = v.get("groups").and_then(Value::as_array).cloned().unwrap_or_default();
                    v["groups"] = Value::Array(replace_entries(&entries, list));
                })?;
                Ok(applied(Edit::TagGroups(before), 1, 1))
            }
            _ => unreachable!("only label edits come here"),
        }
    }
}

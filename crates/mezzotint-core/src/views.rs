//! Each gallery's own view (ADR 0021): `<data>/mezzotint/views.json`
//! `{"galleries":{"<folder>":{"sort":"newest","size":"large","layout":"justified"}}}`, sealed with a key. The words
//! are the window's; core only stores them. View settings, not the owner's work: not an `Edit`, never undone.
//! A trashed gallery's entry stays (a restore brings its view back) and the 30-day purge forgets it; an entry the
//! window finds no gallery for is ignored. An Encrypt renames their keys (`convert::own::FOLDER_REFS`).

use crate::gallery::gallery_name;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;

pub(crate) const FILE: &str = "views.json";

/// One gallery's view: each field the window's own word, or none for the default.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GalleryView {
    pub sort: Option<String>,
    pub size: Option<String>,
    pub layout: Option<String>,
}

impl GalleryView {
    fn fields(&self) -> [(&'static str, Option<&String>); 3] {
        [
            ("sort", self.sort.as_ref()),
            ("size", self.size.as_ref()),
            ("layout", self.layout.as_ref()),
        ]
    }

    /// A stored entry: a field that isn't a word is none.
    fn read(entry: &Value) -> Self {
        let word = |k: &str| entry.get(k).and_then(Value::as_str).map(String::from);
        GalleryView {
            sort: word("sort"),
            size: word("size"),
            layout: word("layout"),
        }
    }
}

impl OpenLibrary {
    /// Every gallery's view by folder. Missing or not JSON is none saved; a sealed file that won't open is an error.
    pub fn gallery_views(&self) -> Result<HashMap<String, GalleryView>, LibraryError> {
        let v: Value = self.read_own_json(FILE, Value::Null)?;
        Ok(v.get("galleries")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(g, entry)| (g.clone(), GalleryView::read(entry)))
            .collect())
    }

    /// Saves `gallery`'s view: its fields set (keys this version doesn't know kept beside them); `None` (or all
    /// fields none) removes the gallery's entry.
    pub fn set_gallery_view(&self, gallery: &str, v: Option<GalleryView>) -> Result<(), LibraryError> {
        if !gallery_name(gallery) {
            return Err(LibraryError::BadName("gallery".into()));
        }
        let v = v.filter(|v| *v != GalleryView::default());
        // strict: a file that isn't JSON is an error, so a typo by hand never wipes every gallery's view
        self.update_own_json_strict(FILE, Value::is_object, |root| {
            if !root.get("galleries").is_some_and(Value::is_object) {
                root["galleries"] = Value::Object(Map::new());
            }
            let Some(galleries) = root["galleries"].as_object_mut() else {
                return;
            };
            let Some(v) = v else {
                galleries.remove(gallery);
                return;
            };
            let entry = galleries.entry(gallery).or_insert_with(|| Value::Object(Map::new()));
            if !entry.is_object() {
                *entry = Value::Object(Map::new());
            }
            let Some(entry) = entry.as_object_mut() else { return };
            for (k, word) in v.fields() {
                match word {
                    Some(w) => {
                        entry.insert(k.into(), Value::String(w.clone()));
                    }
                    None => {
                        entry.remove(k);
                    }
                }
            }
        })
    }

    /// Gallery `name` was purged for good: its view goes, so a new gallery that takes the name starts at the defaults.
    /// Best effort, like the labels.
    pub(crate) fn forget_gallery_view(&self, name: &str) {
        let _ = self.update_own_json_strict(FILE, Value::is_object, |root| {
            if let Some(g) = root.get_mut("galleries").and_then(Value::as_object_mut) {
                g.remove(name);
            }
        });
    }
}

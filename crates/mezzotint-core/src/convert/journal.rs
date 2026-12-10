//! The conversion's journal, `<data>/mezzotint/convert.json`: plain JSON holding nothing secret (gallery folder
//! names, which are ids or the plain library's own names), rewritten whole and atomically after each step it records.

use super::{ConvertError, Kind, sync_dir};
use crate::stored::{read_stored, write_stored};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const FILE: &str = "convert.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Own {
    Pending,
    Done,
}

/// `{"v":1,"kind":"encrypt","started":<ms>,"galleries":{"<old>":"<new>",…},"done":["<old>",…],"own":"pending"}`.
/// Gallery names are paths under the galleries folder: `alpha`, or `.trash/<ms>-alpha` for a trashed one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    pub v: u32,
    pub kind: Kind,
    pub started: i64,
    pub galleries: BTreeMap<String, String>,
    pub done: Vec<String>,
    pub own: Own,
    /// Files carried over unread (they were unreadable before): kept for the owner across stops.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<String>,
}

impl Journal {
    pub fn read(own_dir: &Path) -> Result<Option<Journal>, ConvertError> {
        match read_stored(&own_dir.join(FILE), None) {
            Ok(b) => {
                let j: Journal = serde_json::from_slice(&b).map_err(|_| ConvertError::Journal)?;
                // a hand-edited name must not reach outside the galleries folder
                let safe = |n: &String| {
                    !n.is_empty()
                        && Path::new(n)
                            .components()
                            .all(|c| matches!(c, std::path::Component::Normal(_)))
                };
                // a recorded gallery the map doesn't name would have nothing to finish
                if j.v != 1
                    || !j.galleries.iter().all(|(a, b)| safe(a) && safe(b))
                    || !j.done.iter().all(|d| j.galleries.contains_key(d))
                {
                    return Err(ConvertError::Journal);
                }
                Ok(Some(j))
            }
            Err(e) if e.not_found() => Ok(None),
            Err(_) => Err(ConvertError::Journal),
        }
    }

    /// On disk (file and folder entry) before anything that depends on it.
    pub fn write(&self, own_dir: &Path) -> Result<(), ConvertError> {
        let json = serde_json::to_vec(self).expect("plain fields serialize");
        write_stored(&own_dir.join(FILE), &json, None)?;
        sync_dir(own_dir)
    }
}

//! Automation rules (ADR 0025): `<data>/stillroom/rules.json` `{"version":1,"rules":[{id, name, on, when, match,
//! matchAll, actions, created}]}`, sealed with a key, unknown keys kept, changed only through `Edit::Rules` so every
//! change undoes. A rule reacts to arrivals (`events.rs`), matches through the one query evaluator in the usual view
//! (never a hidden gallery) and turns each event into one `Edit::Batch` (`plan.rs`). No action deletes, sets aside
//! or trashes. A file that won't open is an error: rules don't run (never a default).

pub mod events;
pub mod plan;

use crate::collections::collection_id;
use crate::edits::{Applied, Edit};
use crate::labels::{Colour, replace_entries};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::query::{MAX_QUERY, parse};
use crate::searches::MAX_NAME;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) const FILE: &str = "rules.json";
pub const MAX_RULES: usize = 100;
pub const MAX_ACTIONS: usize = 16;

/// Which arrivals a rule reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum When {
    /// A new gallery from a download or an import.
    Added,
    /// A new gallery a plugin made: only when listed.
    Plugin,
    /// A download's gallery finished.
    DownloadDone,
    /// A watched listing found new galleries.
    SubscriptionFound,
}

/// What a rule does to a gallery it matches. Nothing here deletes, sets aside or trashes (owner answer 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// Tags added to the gallery's own.
    Tag(Vec<String>),
    /// Added to the collection with this id.
    Collection(String),
    /// A rating, 1 to 5.
    Rate(u8),
    Label(Colour),
    Hide,
    Safe,
    /// An M24 picture action, run by the window as if clicked; its writes come back as their own edit.
    Plugin {
        plugin: String,
        action: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// 8 characters of a-z0-9 (`collections::collection_id`'s form).
    pub id: String,
    pub name: String,
    pub on: bool,
    pub when: Vec<When>,
    /// Query text (M14's), at most `MAX_QUERY` characters; empty matches every gallery the event names.
    #[serde(rename = "match", default)]
    pub matches: String,
    /// Its clauses joined by AND (true) or OR, as a smart folder's.
    #[serde(default = "yes")]
    pub match_all: bool,
    pub actions: Vec<Action>,
    /// Milliseconds since the epoch.
    #[serde(default)]
    pub created: u64,
}

fn yes() -> bool {
    true
}

/// Names trimmed and cut to `MAX_NAME`, an id seen before dropped, actions cut to `MAX_ACTIONS`, at most
/// `MAX_RULES` kept.
#[must_use]
pub fn tidy(list: impl IntoIterator<Item = Rule>) -> Vec<Rule> {
    let mut ids = HashSet::new();
    list.into_iter()
        .filter(|r| ids.insert(r.id.clone()))
        .take(MAX_RULES)
        .map(|mut r| {
            r.name = r
                .name
                .trim()
                .chars()
                .take(MAX_NAME)
                .collect::<String>()
                .trim_end()
                .to_string();
            r.actions.truncate(MAX_ACTIONS);
            r
        })
        .collect()
}

fn rules_of(v: &Value) -> Vec<Rule> {
    let entries = v.get("rules").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    tidy(entries.iter().filter_map(|e| Rule::deserialize(e).ok()))
}

fn shaped(v: &Value) -> bool {
    v.is_object() && v.get("rules").is_none_or(Value::is_array)
}

/// The edit's ids, query lengths and values, before anything is written.
pub(crate) fn check(list: &[Rule]) -> Result<(), LibraryError> {
    let bad = |f: &str| Err(LibraryError::BadValue(f.into()));
    if list.len() > MAX_RULES {
        return bad("rules");
    }
    for r in list {
        if !collection_id(&r.id) {
            return Err(LibraryError::BadName("rule".into()));
        }
        if r.matches.chars().count() > MAX_QUERY {
            return bad("query");
        }
        if r.actions.len() > MAX_ACTIONS {
            return bad("actions");
        }
        for a in &r.actions {
            match a {
                Action::Rate(n) if !(1..=5).contains(n) => return bad("rating"),
                Action::Collection(id) if !collection_id(id) => return Err(LibraryError::BadName("collection".into())),
                _ => {}
            }
        }
    }
    Ok(())
}

impl OpenLibrary {
    /// The rules, tidied. Missing is none; a sealed file that won't open, or one that isn't JSON of the right shape,
    /// is an error and no rule runs.
    pub fn rules(&self) -> Result<Vec<Rule>, LibraryError> {
        Ok(self
            .read_own_json_strict(FILE, shaped)?
            .map_or_else(Vec::new, |v| rules_of(&v)))
    }

    /// `Edit::Rules`: the list replaced whole (entries that don't read stay where they were), its undo the list
    /// before as read back.
    pub(crate) fn apply_rules(&self, list: &[Rule]) -> Result<Applied, LibraryError> {
        let mut before = Vec::new();
        let list = tidy(list.iter().cloned());
        self.update_own_json_strict(FILE, shaped, |v| {
            before = rules_of(v);
            let entries = v.get("rules").and_then(Value::as_array).cloned().unwrap_or_default();
            v["rules"] = Value::Array(replace_entries(&entries, list));
            if v.get("version").is_none() {
                v["version"] = json!(1);
            }
        })?;
        Ok(Applied {
            undo: Edit::Rules(before),
            done: 1,
            skipped: 0,
            already: 0,
            stopped: None,
        })
    }

    /// The window hands the library a bus while rules may run; `None` (the default, and the CLI's) publishes nothing.
    pub fn set_rules_bus(&self, bus: Option<Arc<events::Bus>>) {
        *self.rules_bus.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = bus;
    }

    /// Publishes `e` when a bus is set.
    pub(crate) fn publish(&self, e: events::Event) {
        if let Some(bus) = self
            .rules_bus
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            bus.publish(e);
        }
    }

    /// The galleries among `among` rule `r` matches now, through the one evaluator in the view a plugin has: never a
    /// hidden gallery, whatever the window reveals; in Safe mode only safe ones. A query that no longer parses
    /// matches nothing.
    pub fn rule_matches(
        &self,
        r: &Rule,
        among: Option<&HashSet<String>>,
        now: &jiff::ZonedDateTime,
    ) -> Result<HashSet<String>, LibraryError> {
        let Ok(q) = parse(&r.matches) else {
            return Ok(HashSet::new());
        };
        let sql = if r.match_all || r.matches.trim().is_empty() {
            crate::query_sql::galleries_sql(&q, now)
        } else {
            crate::query_sql::galleries_sql_any(&q, now)
        };
        let mut found = self.index().galleries_where(self.plugin_view(), &sql)?;
        if let Some(among) = among {
            found.retain(|g| among.contains(g));
        }
        Ok(found)
    }
}

//! An event turned into what the rules do about it: one `Edit::Batch` for every matching rule's actions (one Undo
//! takes it all back) and, beside it, the plugin actions the window runs after (each its own edit). A gallery is
//! acted on at most once per rule a session (`Acted`), and an event a rule's own plugin action caused past depth 1
//! is dropped: rules can't loop.

use super::events::{Event, How};
use super::{Action, Rule, When};
use crate::edits::Edit;
use crate::labels::{Colour, Rated};
use crate::library::OpenLibrary;
use crate::organise::clean_tags;
use crate::paths::LibraryError;
use indexmap::IndexMap;
use std::collections::{BTreeMap, HashSet};

/// The deepest event rules still react to: an owner's arrival is 0, one a rule's plugin action caused is 1.
pub const MAX_DEPTH: u8 = 1;

/// (rule id, gallery) pairs acted on this session; memory only, let go with the library.
#[derive(Debug, Default)]
pub struct Acted(HashSet<(String, String)>);

impl Acted {
    #[must_use]
    pub fn new() -> Acted {
        Acted::default()
    }
}

/// A plugin action to run on a gallery, after the batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRun {
    pub rule: String,
    pub gallery: String,
    pub plugin: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The matching rules' names, in rule order.
    pub rules: Vec<String>,
    /// "Rules: <names>", the undo's label.
    pub label: String,
    /// One `Edit::Batch` (empty when the rules only run plugin actions).
    pub edit: Edit,
    pub plugins: Vec<PluginRun>,
}

/// What the rules do about `event`: `None` when no on rule matches a gallery it hasn't acted on yet. Pure over the
/// library's listings; nothing is written (the window applies `edit` through `apply_edit`).
pub fn for_event(
    rules: &[Rule],
    event: &Event,
    lib: &OpenLibrary,
    acted: &mut Acted,
    now: &jiff::ZonedDateTime,
) -> Result<Option<Plan>, LibraryError> {
    let (when, galleries): (When, HashSet<String>) = match event {
        Event::GalleryAdded { depth, .. } if *depth > MAX_DEPTH => return Ok(None),
        Event::GalleryAdded { gallery, how, .. } => (
            if *how == How::Plugin { When::Plugin } else { When::Added },
            HashSet::from([gallery.clone()]),
        ),
        Event::DownloadDone { gallery } => (When::DownloadDone, HashSet::from([gallery.clone()])),
        // the addresses that already have a gallery here (an engine lookup: matching applies the view after)
        Event::SubscriptionFound { galleries, .. } => {
            let mut found = HashSet::new();
            for url in galleries {
                if let Some(g) = lib.gallery_with_source(url)? {
                    found.insert(g);
                }
            }
            (When::SubscriptionFound, found)
        }
    };
    let rules: Vec<&Rule> = rules.iter().filter(|r| r.on && r.when.contains(&when)).collect();
    build(&rules, &galleries, lib, Some(acted), now)
}

/// **Run now**: `rule` over every gallery it matches now, as one batch (on or off, whatever it acted on before).
pub fn run_now(rule: &Rule, lib: &OpenLibrary, now: &jiff::ZonedDateTime) -> Result<Option<Plan>, LibraryError> {
    let all = lib.rule_matches(rule, None, now)?;
    build(&[rule], &all, lib, None, now)
}

#[derive(Default)]
struct Pending {
    tags: BTreeMap<String, Vec<String>>,
    collections: Vec<(String, String)>,
    ratings: BTreeMap<String, u8>,
    colours: BTreeMap<String, Colour>,
    hide: Vec<String>,
    safe: Vec<String>,
}

fn build(
    rules: &[&Rule],
    galleries: &HashSet<String>,
    lib: &OpenLibrary,
    mut acted: Option<&mut Acted>,
    now: &jiff::ZonedDateTime,
) -> Result<Option<Plan>, LibraryError> {
    if galleries.is_empty() || rules.is_empty() {
        return Ok(None);
    }
    let mut names = Vec::new();
    let mut p = Pending::default();
    let mut plugins = Vec::new();
    for r in rules {
        let mut hit: Vec<String> = lib.rule_matches(r, Some(galleries), now)?.into_iter().collect();
        hit.sort();
        if let Some(acted) = acted.as_deref_mut() {
            hit.retain(|g| acted.0.insert((r.id.clone(), g.clone())));
        }
        if hit.is_empty() {
            continue;
        }
        names.push(r.name.clone());
        for g in &hit {
            for a in &r.actions {
                match a {
                    Action::Tag(t) => p.tags.entry(g.clone()).or_default().extend(t.iter().cloned()),
                    Action::Collection(id) => p.collections.push((id.clone(), g.clone())),
                    Action::Rate(n) => {
                        p.ratings.insert(g.clone(), *n);
                    }
                    Action::Label(c) => {
                        p.colours.insert(g.clone(), *c);
                    }
                    Action::Hide => p.hide.push(g.clone()),
                    Action::Safe => p.safe.push(g.clone()),
                    Action::Plugin { plugin, action } => plugins.push(PluginRun {
                        rule: r.id.clone(),
                        gallery: g.clone(),
                        plugin: plugin.clone(),
                        action: action.clone(),
                    }),
                }
            }
        }
    }
    if names.is_empty() {
        return Ok(None);
    }
    let edit = Edit::Batch(parts(lib, p)?);
    Ok(Some(Plan {
        label: format!("Rules: {}", names.join(", ")),
        rules: names,
        edit,
        plugins,
    }))
}

/// The batch's parts, each the whole new value its edit wants; a part that changes nothing is left out.
fn parts(lib: &OpenLibrary, p: Pending) -> Result<Vec<Edit>, LibraryError> {
    let mut out = Vec::new();
    if !p.tags.is_empty() {
        let have: IndexMap<String, Vec<String>> = lib
            .every_gallery()?
            .into_iter()
            .filter(|g| p.tags.contains_key(&g.name))
            .map(|g| (g.name, g.tags))
            .collect();
        let tags: Vec<(String, Vec<String>)> = p
            .tags
            .into_iter()
            .filter_map(|(g, add)| {
                let old = have.get(&g).cloned().unwrap_or_default();
                let new = clean_tags(old.iter().chain(&add).map(String::as_str));
                (new != old).then_some((g, new))
            })
            .collect();
        if !tags.is_empty() {
            out.push(Edit::Tags(tags));
        }
    }
    if !p.collections.is_empty() {
        let mut list = lib.collections()?;
        let before = list.clone();
        for (id, g) in p.collections {
            if let Some(c) = list.iter_mut().find(|c| c.id == id)
                && !c.galleries.contains(&g)
            {
                c.galleries.push(g);
            }
        }
        if list != before {
            out.push(Edit::Collections(list));
        }
    }
    if !p.ratings.is_empty() {
        out.push(Edit::Ratings(
            p.ratings.into_iter().map(|(g, n)| (Rated::Gallery(g), n)).collect(),
        ));
    }
    if !p.colours.is_empty() {
        out.push(Edit::ColourLabels(
            p.colours.into_iter().map(|(g, c)| (g, Some(c))).collect(),
        ));
    }
    if !p.safe.is_empty() {
        out.push(Edit::Safe(dedup(p.safe)));
    }
    // last: the batch's other parts land while the gallery still shows
    if !p.hide.is_empty() {
        out.push(Edit::Hide(dedup(p.hide)));
    }
    Ok(out)
}

fn dedup(mut v: Vec<String>) -> Vec<(String, bool)> {
    v.sort();
    v.dedup();
    v.into_iter().map(|g| (g, true)).collect()
}

//! Site definitions: which definition reads an address. The registry holds the built-in families, the owner's own
//! files in `<data>/stillroom/sites/` and the `profiles.json` profiles (read only), with each one's on/off state.
//!
//! Built-ins live in `builtin/*.toml`, each embedded with `include_str!` into `BUILTIN` below. They name software,
//! never a site, and a built-in that doesn't validate is a test failure, never a runtime one (`builtins_validate`).

pub mod def;
pub mod edit;
pub mod hook;
pub mod jpath;
pub mod psl;
pub mod walk;

use super::settings::SitePace;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use def::{DefError, DefKind, ProfileWalk, SiteDef, Source, fallback_cycle, parse, validate};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

pub const USER_DIR: &str = "sites";
pub const MAX_USER_DEFS: usize = 200;
const PREFS: &str = "prefs.json";

/// The built-in definitions' texts, in the order they are tried.
const BUILTIN: &[&str] = &[
    include_str!("builtin/piwigo.toml"),
    include_str!("builtin/wordpress.toml"),
    include_str!("builtin/wordpress-html.toml"),
    include_str!("builtin/lychee.toml"),
    include_str!("builtin/listing.toml"),
];

/// The generic listing's id: any page's links that match the owner's gallery pattern, read only when the owner asks
/// for a page's galleries (`read_listing`, `watch_listing`).
/// A built-in definition's text, by its id: the editor's "Edit a copy" starts from it.
#[must_use]
pub fn builtin_text(id: &str) -> Option<&'static str> {
    BUILTIN
        .iter()
        .copied()
        .find(|t| parse(t, Source::Builtin).is_ok_and(|d| d.id == id))
}

pub const GENERIC_LISTING: &str = "listing";

/// The "Gallery links look like" pattern when the owner has written none.
pub const DEFAULT_GALLERY_PATTERN: &str = "/gallery/{id}";

/// `galleryPattern` ("/gallery/{id}") as a regular expression for the path and query of a gallery address: `{id}` is
/// a number, everything else literal: the bookmarklet's list-page rule (which builds the same pattern in JavaScript's
/// syntax), run in the engine.
#[must_use]
pub fn gallery_pattern(pattern: &str) -> String {
    let parts: Vec<String> = pattern.trim().split("{id}").map(regex::escape).collect();
    format!("^{}/?$", parts.join(r"\d+"))
}

/// The owner's gallery pattern from `prefs.json`, compiled (the default when none is saved).
#[must_use]
pub fn gallery_re(lib: &OpenLibrary) -> Option<regex::Regex> {
    let prefs = lib.read_own_json(PREFS, Value::Null).unwrap_or(Value::Null);
    let pattern = prefs
        .get("galleryPattern")
        .and_then(Value::as_str)
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(DEFAULT_GALLERY_PATTERN);
    regex::RegexBuilder::new(&gallery_pattern(pattern))
        .size_limit(64 * 1024)
        .build()
        .ok()
}

#[derive(Debug, Default)]
pub struct Registry {
    defs: Vec<Arc<SiteDef>>,
    off: HashSet<String>,
    errors: Vec<DefError>,
    /// The sites of the plugins the hook offers (ADR 0025): none without a hook (the CLI).
    plugins: Vec<hook::PluginSite>,
}

/// Which definition reads an address.
#[derive(Clone, Debug)]
pub enum Resolved {
    Def(Arc<SiteDef>),
    /// Families whose paths match: one probe each, in order, decides.
    Probe(Vec<Arc<SiteDef>>),
    /// A site plugin reads it (ADR 0025).
    Plugin(hook::PluginSite),
    /// Nothing claims it: the scraper walk.
    Scraper,
}

impl Registry {
    /// Every definition that loaded, in load order: built-ins, the owner's files by name, then profiles.
    #[must_use]
    pub fn defs(&self) -> &[Arc<SiteDef>] {
        &self.defs
    }

    /// The problems that kept files from loading, to show beside the list.
    #[must_use]
    pub fn errors(&self) -> &[DefError] {
        &self.errors
    }

    #[must_use]
    pub fn is_on(&self, id: &str) -> bool {
        !self.off.contains(id)
    }

    /// A loaded definition by id, on or off.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Arc<SiteDef>> {
        self.defs.iter().find(|d| d.id == id)
    }

    /// A loaded definition by id, when it is on.
    #[must_use]
    pub fn on(&self, id: &str) -> Option<&Arc<SiteDef>> {
        self.get(id).filter(|d| self.is_on(&d.id))
    }

    /// The plugin sites the hook offers, on or off.
    #[must_use]
    pub fn plugin_sites(&self) -> &[hook::PluginSite] {
        &self.plugins
    }

    /// Replaces the plugin sites (the hook's, when it is set or the definitions are read again).
    pub fn set_plugin_sites(&mut self, sites: Vec<hook::PluginSite>) {
        self.plugins = sites;
    }

    /// A plugin site by id, when it is on.
    #[must_use]
    pub fn plugin_on(&self, id: &str) -> Option<&hook::PluginSite> {
        self.plugins.iter().find(|p| p.id() == id && self.is_on(id))
    }

    /// Which definition reads `url`: the one (or the plugin site) assigned to its site when its paths match, a user
    /// site definition, a plugin site, a profile, a built-in site definition, then families to probe (at most 2),
    /// else the scraper. Switched-off definitions and plugin sites are skipped. The owner's own file beats a plugin;
    /// a plugin beats the built-ins and the probes (ADR 0025).
    #[must_use]
    pub fn resolve(&self, url: &str, assigned: Option<&str>) -> Resolved {
        let Ok(u) = url::Url::parse(url) else {
            return Resolved::Scraper;
        };
        let host = u.host_str().unwrap_or("");
        let on = || self.defs.iter().filter(|d| self.is_on(&d.id));
        // an assigned family reads only the addresses its paths match: any other page of the
        // site must never become a walk with empty variables
        if let Some(id) = assigned
            && let Some(d) = on().find(|d| d.id == id && d.matches_path(&u))
        {
            return Resolved::Def(d.clone());
        }
        if let Some(id) = assigned
            && let Some(p) = self.plugin_on(id).filter(|p| p.matches_path(&u))
        {
            return Resolved::Plugin(p.clone());
        }
        let site_def = |from: fn(&Source) -> bool| {
            on().find(|d| d.kind == DefKind::Site && from(&d.source) && d.matches_host(host) && d.matches_path(&u))
        };
        if let Some(d) = site_def(|s| matches!(s, Source::User(_))) {
            return Resolved::Def(d.clone());
        }
        let plugin = self
            .plugins
            .iter()
            .find(|p| self.is_on(p.id()) && p.matches_host(host) && p.matches_path(&u));
        if let Some(p) = plugin {
            return Resolved::Plugin(p.clone());
        }
        let found = site_def(|s| *s == Source::Profile).or_else(|| site_def(|s| *s == Source::Builtin));
        if let Some(d) = found {
            return Resolved::Def(d.clone());
        }
        let families: Vec<_> = on()
            .filter(|d| d.kind == DefKind::Family && d.auto && d.matches_path(&u))
            .take(2)
            .cloned()
            .collect();
        if families.is_empty() {
            Resolved::Scraper
        } else {
            Resolved::Probe(families)
        }
    }
}

/// A definition's `[pace]` as the pace rules read a site's: one more source, which only slows it down.
#[must_use]
pub fn hints(def: &SiteDef) -> Option<SitePace> {
    let p = def.pace.as_ref()?;
    Some(SitePace {
        page_delay_ms: p.page_delay_ms,
        image_delay_ms: p.image_delay_ms,
        image_concurrency: p.pictures_at_once.and_then(|n| usize::try_from(n).ok()),
        auto: None,
    })
}

/// One definition as the Sites list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteEntry {
    pub id: String,
    pub name: String,
    pub source: Source,
    pub on: bool,
    /// Software many sites run (assignable to a site), not named hosts.
    pub family: bool,
    /// Its hosts, or for a family the address shapes it reads.
    pub covers: String,
    /// Sites it is assigned to (or was detected for).
    pub assigned: Vec<String>,
}

/// One plugin site as the Sites list shows it: source "Plugin: <name>".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginSiteEntry {
    /// `plugin:<plugin>/<site>`.
    pub id: String,
    pub name: String,
    pub plugin: String,
    /// "Read by plugin Example 1.2".
    pub read_by: String,
    pub on: bool,
    pub covers: String,
    pub assigned: Vec<String>,
}

/// The Sites list: every definition that loaded, and the problems of the files that didn't.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SitesView {
    pub defs: Vec<SiteEntry>,
    /// The plugin sites, each with the plugin that reads it.
    pub plugins: Vec<PluginSiteEntry>,
    pub errors: Vec<DefError>,
}

/// The list for the UI, with each definition's assigned sites from `prefs.json`.
#[must_use]
pub fn view(reg: &Registry, lib: &OpenLibrary) -> SitesView {
    let prefs = lib.read_own_json(PREFS, Value::Null).unwrap_or(Value::Null);
    let by_site: Vec<(String, String)> = prefs
        .get("sites")
        .and_then(Value::as_object)
        .map_or_else(Vec::new, |m| {
            m.iter()
                .filter_map(|(site, v)| Some((site.clone(), v.get("definition")?.as_str()?.to_string())))
                .collect()
        });
    SitesView {
        defs: reg
            .defs
            .iter()
            .map(|d| SiteEntry {
                id: d.id.clone(),
                name: d.name.clone(),
                source: d.source.clone(),
                on: reg.is_on(&d.id),
                family: d.kind == DefKind::Family,
                covers: if d.hosts.is_empty() {
                    d.paths.join(", ")
                } else {
                    d.hosts.join(", ")
                },
                assigned: by_site
                    .iter()
                    .filter(|(_, id)| *id == d.id)
                    .map(|(site, _)| site.clone())
                    .collect(),
            })
            .collect(),
        plugins: reg
            .plugins
            .iter()
            .map(|p| PluginSiteEntry {
                id: p.id().to_string(),
                name: p.name.clone(),
                plugin: p.plugin_name.clone(),
                read_by: p.read_by(),
                on: reg.is_on(p.id()),
                covers: p.hosts.join(", "),
                assigned: by_site
                    .iter()
                    .filter(|(_, id)| id == p.id())
                    .map(|(site, _)| site.clone())
                    .collect(),
            })
            .collect(),
        errors: reg.errors.clone(),
    }
}

/// Loads every definition. A file with errors is skipped and its errors kept; the rest still load.
#[must_use]
pub fn load(lib: &OpenLibrary, profiles: &Value) -> Registry {
    let mut errors = Vec::new();
    let mut parsed = Vec::new();
    for text in BUILTIN {
        match parse(text, Source::Builtin) {
            Ok(d) => parsed.push(d),
            Err(e) => errors.push(e),
        }
    }
    read_user(&lib.paths().own_dir.join(USER_DIR), &mut parsed, &mut errors);
    let mut defs = accept(&parsed, &mut errors);
    defs.extend(profile_defs(profiles));
    let prefs = lib.read_own_json(PREFS, Value::Null).unwrap_or(Value::Null);
    let off = prefs
        .pointer("/siteDefinitions/off")
        .and_then(Value::as_array)
        .map_or_else(HashSet::new, |a| {
            a.iter().filter_map(Value::as_str).map(String::from).collect()
        });
    Registry {
        defs,
        off,
        errors,
        plugins: Vec::new(),
    }
}

/// `<own>/sites/*.toml`, by name: other files ignored, links leaving the folder refused, at most `MAX_USER_DEFS`.
fn read_user(dir: &Path, parsed: &mut Vec<SiteDef>, errors: &mut Vec<DefError>) {
    let (Ok(entries), Ok(root)) = (std::fs::read_dir(dir), dir.canonicalize()) else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    if files.len() > MAX_USER_DEFS {
        errors.push(DefError {
            file: USER_DIR.into(),
            line: None,
            message: format!(
                "only the first {MAX_USER_DEFS} definitions are read; {} more were left out",
                files.len() - MAX_USER_DEFS
            ),
        });
        files.truncate(MAX_USER_DEFS);
    }
    for path in files {
        let err = |message: &str| DefError {
            file: def::file_label(&Source::User(path.clone())),
            line: None,
            message: message.into(),
        };
        let real = match path.canonicalize() {
            Ok(r) if !r.starts_with(&root) => {
                errors.push(err("it points outside the sites folder, so it isn't read"));
                continue;
            }
            Ok(r) => r,
            Err(_) => {
                errors.push(err("it couldn't be read"));
                continue;
            }
        };
        match read_text(&real) {
            Ok(text) => match parse(&text, Source::User(path)) {
                Ok(d) => parsed.push(d),
                Err(e) => errors.push(e),
            },
            Err(m) => errors.push(err(m)),
        }
    }
}

/// A definition file's text: a plain file (a pipe or device would block a read for good) of at most `MAX_FILE`
/// bytes of UTF-8, else why not.
pub(crate) fn read_text(path: &Path) -> Result<String, &'static str> {
    const NOT_PLAIN: &str = "it isn't a plain file, so it isn't read";
    // a link is never followed here (the folder's reader resolves its own first); the handle is checked again, as
    // the path could have changed between the look and the open
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(NOT_PLAIN);
    }
    let f = std::fs::File::open(path).map_err(|_| "it couldn't be read")?;
    if !f.metadata().is_ok_and(|m| m.is_file()) {
        return Err(NOT_PLAIN);
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(f, def::MAX_FILE as u64 + 1), &mut bytes)
        .map_err(|_| "it couldn't be read")?;
    if bytes.len() > def::MAX_FILE {
        return Err("the file is bigger than 64 KiB, the most a definition can be");
    }
    String::from_utf8(bytes).map_err(|_| "it couldn't be read as UTF-8 text")
}

/// Validates each definition against the others; the first valid one with an id keeps it. A fallback naming a
/// definition that didn't load is no fallback; fallback cycles drop every definition in them.
fn accept(parsed: &[SiteDef], errors: &mut Vec<DefError>) -> Vec<Arc<SiteDef>> {
    let mut ok: Vec<SiteDef> = Vec::new();
    for (i, d) in parsed.iter().enumerate() {
        // a duplicate is an id an accepted definition already has; a fallback may also name a later one
        let mut others: HashSet<String> = ok.iter().map(|d| d.id.clone()).collect();
        others.extend(parsed[i + 1..].iter().map(|d| d.id.clone()).filter(|id| *id != d.id));
        match validate(d, &others) {
            Ok(()) => ok.push(d.clone()),
            Err(e) => errors.extend(e),
        }
    }
    let loaded: HashSet<String> = ok.iter().map(|d| d.id.clone()).collect();
    for d in &mut ok {
        if d.fallback.as_ref().is_some_and(|f| !loaded.contains(f)) {
            d.fallback = None;
        }
    }
    let fallbacks: HashMap<String, String> = ok
        .iter()
        .filter_map(|d| Some((d.id.clone(), d.fallback.clone()?)))
        .collect();
    ok.into_iter()
        .filter_map(|d| match fallback_cycle(&d, &fallbacks) {
            Some(e) => {
                errors.push(e);
                None
            }
            None => Some(Arc::new(d)),
        })
        .collect()
}

/// Each `profiles.json` profile as a read-only site definition for its site (the scraper walk with its settings).
fn profile_defs(profiles: &Value) -> Vec<Arc<SiteDef>> {
    let Some(map) = profiles.as_object() else {
        return Vec::new();
    };
    map.iter()
        .filter(|(site, p)| !site.is_empty() && p.is_object())
        .map(|(site, p)| {
            let text = |k: &str| p.get(k).and_then(Value::as_str).map(String::from);
            Arc::new(SiteDef {
                format: 1,
                id: site.clone(),
                name: site.clone(),
                kind: DefKind::Site,
                hosts: vec![site.clone(), format!("*.{site}")],
                source: Source::Profile,
                profile: Some(ProfileWalk {
                    selector: text("selector"),
                    slideshow_selector: text("slideshowSelector"),
                    page_query: text("pageQuery"),
                    page_param: text("pageParam"),
                }),
                ..SiteDef::default()
            })
        })
        .collect()
}

/// `root[key]` as an object, made one if it is missing or something else.
fn object<'a>(root: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Map<String, Value>> {
    let v = root.entry(key).or_insert_with(|| json!({}));
    if !v.is_object() {
        *v = json!({});
    }
    v.as_object_mut()
}

/// Switches a definition on or off (`prefs.json` `siteDefinitions.off`).
pub fn set_on(lib: &OpenLibrary, id: &str, on: bool) -> Result<(), LibraryError> {
    lib.update_own_json(PREFS, |v| {
        let Some(sd) = v.as_object_mut().and_then(|r| object(r, "siteDefinitions")) else {
            return;
        };
        let off = sd.entry("off").or_insert_with(|| json!([]));
        if !off.is_array() {
            *off = json!([]);
        }
        if let Some(off) = off.as_array_mut() {
            off.retain(|x| x.as_str() != Some(id));
            if !on {
                off.push(id.into());
            }
        }
    })
}

/// Assigns a definition to a site (`prefs.json` `sites.<site>.definition`), or clears it; the site's other keys
/// (its own pace) stay. The owner's choice replaces one a probe detected.
/// The generic listing is refused: it reads only pages the owner names as listings, never a site's downloads.
pub fn assign(lib: &OpenLibrary, site: &str, id: Option<&str>) -> Result<(), LibraryError> {
    if id == Some(GENERIC_LISTING) {
        return Err(LibraryError::BadName(format!(
            "{GENERIC_LISTING} can't be assigned to a site"
        )));
    }
    remember(lib, site, id)
}

/// What a probe found for a site: each family asked, by whether it answered (`sites.<site>.families`), so none is
/// asked again there; `detected: true`; and the family that answered as the site's `definition` when it has none
/// yet (the Sites list shows it). Families of another address shape are still asked when such an address comes.
pub fn remember_detected(
    lib: &OpenLibrary,
    site: &str,
    found: Option<&str>,
    asked: &[String],
) -> Result<(), LibraryError> {
    lib.update_own_json(PREFS, |v| {
        let Some(sites) = v.as_object_mut().and_then(|r| object(r, "sites")) else {
            return;
        };
        let Some(entry) = object(sites, site) else { return };
        entry.insert("detected".into(), true.into());
        if let Some(families) = object(entry, "families") {
            for id in asked {
                families.insert(id.clone(), (found == Some(id.as_str())).into());
            }
        }
        if let Some(id) = found
            && !entry.contains_key("definition")
        {
            entry.insert("definition".into(), id.into());
        }
    })
}

/// What `prefs.json` remembers for a site: its assigned (or detected) definition and what probes found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Remembered {
    pub definition: Option<String>,
    /// Probed before (an older library's "not here" for every family, when `families` is empty).
    pub detected: bool,
    /// Each family asked there, by whether it answered.
    pub families: HashMap<String, bool>,
    /// Save the source's tags (`sourceTags`): off unless the owner switched it on.
    pub source_tags: bool,
}

/// `prefs.json`'s `sites`, read once for many `remembered_in` lookups.
#[must_use]
pub fn site_prefs(lib: &OpenLibrary) -> Value {
    let prefs = lib.read_own_json(PREFS, Value::Null).unwrap_or(Value::Null);
    prefs.get("sites").cloned().unwrap_or(Value::Null)
}

/// A site's remembered state from `site_prefs`.
#[must_use]
pub fn remembered_in(sites: &Value, site: &str) -> Remembered {
    let entry = sites.get(site);
    let field = |k: &str| entry.and_then(|e| e.get(k));
    Remembered {
        definition: field("definition").and_then(Value::as_str).map(String::from),
        detected: field("detected").and_then(Value::as_bool).unwrap_or(false),
        source_tags: field("sourceTags").and_then(Value::as_bool).unwrap_or(false),
        families: field("families").and_then(Value::as_object).map_or_default(|m| {
            m.iter()
                .filter_map(|(id, yes)| Some((id.clone(), yes.as_bool()?)))
                .collect()
        }),
    }
}

/// A site's remembered state.
#[must_use]
pub fn remembered(lib: &OpenLibrary, site: &str) -> Remembered {
    remembered_in(&site_prefs(lib), site)
}

/// Save the source's tags for a site (`prefs.json` `sites.<site>.sourceTags`), on or off; its other keys stay. Off
/// takes the key away (the default), and the site's entry with it when nothing else is left.
pub fn set_source_tags(lib: &OpenLibrary, site: &str, on: bool) -> Result<(), LibraryError> {
    lib.update_own_json(PREFS, |v| {
        let Some(sites) = v.as_object_mut().and_then(|r| object(r, "sites")) else {
            return;
        };
        let Some(entry) = object(sites, site) else { return };
        if on {
            entry.insert("sourceTags".into(), true.into());
        } else {
            entry.shift_remove("sourceTags");
            if entry.is_empty() {
                sites.shift_remove(site);
            }
        }
    })
}

/// The owner's choice for a site (`None` clears it): it replaces what probes found, which are asked anew.
fn remember(lib: &OpenLibrary, site: &str, id: Option<&str>) -> Result<(), LibraryError> {
    lib.update_own_json(PREFS, |v| {
        let Some(sites) = v.as_object_mut().and_then(|r| object(r, "sites")) else {
            return;
        };
        let Some(entry) = object(sites, site) else { return };
        entry.shift_remove("detected");
        entry.shift_remove("families");
        if let Some(id) = id {
            entry.insert("definition".into(), id.into());
        } else {
            entry.shift_remove("definition");
            if entry.is_empty() {
                sites.shift_remove(site);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{BUILTIN, Source, accept, parse};

    #[test]
    fn builtins_validate() {
        let mut errors = Vec::new();
        let parsed: Vec<_> = BUILTIN
            .iter()
            .filter_map(|t| parse(t, Source::Builtin).map_err(|e| errors.push(e)).ok())
            .collect();
        let n = parsed.len();
        assert_eq!(n, BUILTIN.len());
        let defs = accept(&parsed, &mut errors);
        assert_eq!(defs.len(), n);
        assert!(errors.is_empty(), "{errors:?}");
        // families name software, never a site
        for d in &defs {
            assert!(d.hosts.is_empty(), "{} names hosts", d.id);
        }
    }
}

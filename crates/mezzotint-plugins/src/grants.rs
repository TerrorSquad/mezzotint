//! Installed plugins and their grants, per library (ADR 0023): each component in `<data>/stillroom/plugins/<id>.wasm`
//! byte for byte as picked, and their list in `<data>/stillroom/plugins.json`, both sealed with the library's key and
//! written atomically. Unknown keys in `plugins.json` (the file's and each entry's) are kept. Nothing is granted by
//! default; an update keeps only the grants the new version still asks for. `net` comes with hosts (ADR 0025): the
//! entry's `askedHosts` is the manifest's `net-hosts`, its `netHosts` the subset the owner granted.

use crate::Manifest;
use crate::permission::Permission;
use crate::runtime::{LoadError, Runtime};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// The list of installed plugins under `<data>/stillroom/`.
pub const FILE: &str = "plugins.json";
/// The largest component Mezzotint installs.
pub const MAX_WASM: usize = 32 << 20;

#[derive(Debug, thiserror::Error)]
pub enum GrantsError {
    #[error("the plugin is larger than {} MiB", MAX_WASM >> 20)]
    TooLarge,
    #[error(transparent)]
    Load(#[from] LoadError),
    /// Another plugin (or another version of this one) is installed under the id: replaced only when the owner says.
    #[error("a plugin with the id \"{0}\" is already installed")]
    Exists(String),
    #[error("no plugin \"{0}\" is installed")]
    NotInstalled(String),
    #[error("the plugin doesn't ask for {0}")]
    NotAsked(Permission),
    #[error("the plugin doesn't ask to reach {0}")]
    HostNotAsked(String),
    #[error("the plugin is damaged; reinstall it")]
    Damaged,
    /// `plugins.json` or a component that won't open or read (a sealed file is never turned into a default).
    #[error(transparent)]
    Library(#[from] LibraryError),
}

/// Why an installed plugin can't run: shown as "Damaged, reinstall", never compiled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    /// Its entry in `plugins.json` doesn't read.
    Entry,
    /// Its component is gone.
    Missing,
    /// Its component doesn't open.
    Unreadable,
    /// Its component isn't the one installed (the stored digest differs).
    Digest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    /// The manifest's id; empty for an entry that doesn't read.
    pub id: String,
    pub version: String,
    /// SHA-256 of the plain component, hex.
    pub digest: String,
    pub on: bool,
    /// What its manifest asks for, as installed.
    pub asked: BTreeSet<Permission>,
    pub granted: BTreeSet<Permission>,
    /// The hosts its manifest's `net-hosts` asks for, as installed.
    pub asked_hosts: BTreeSet<String>,
    /// The hosts the owner granted `net` (a subset of `asked_hosts`); reached only while `net` is granted too.
    pub net_hosts: BTreeSet<String>,
    /// Milliseconds since the epoch.
    pub installed: i64,
    /// Where it was installed from: a picked file, or the plugin directory (its file checked against the signed list).
    pub source: Source,
    pub damage: Option<Damage>,
}

/// Where a plugin came from (`source` in `plugins.json`; missing, as in a file written before M25, is a file).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    File,
    /// The plugin directory: its size and SHA-256 matched the entry of a list signed with the pinned key (ADR 0025).
    Directory,
}

impl Source {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Source::File => "file",
            Source::Directory => "directory",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    pub plugins: Vec<Plugin>,
}

/// A component checked and ready to install: its manifest is shown, nothing is written yet.
pub struct Pending {
    bytes: Vec<u8>,
    manifest: Manifest,
    digest: String,
    source: Source,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn digest_of(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn shaped(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|o| o.get("plugins").is_none_or(Value::is_array))
}

fn permissions(v: Option<&Value>) -> Option<BTreeSet<Permission>> {
    v?.as_array()?.iter().map(|p| p.as_str()?.parse().ok()).collect()
}

/// A list of host names; missing (a file written before M25) is none, anything else unreadable is `None`.
fn hosts(v: Option<&Value>) -> Option<BTreeSet<String>> {
    match v {
        None => Some(BTreeSet::new()),
        Some(v) => v.as_array()?.iter().map(|h| h.as_str().map(str::to_owned)).collect(),
    }
}

fn host_names(set: &BTreeSet<String>) -> Value {
    Value::Array(set.iter().map(|h| Value::from(h.as_str())).collect())
}

fn names(set: &BTreeSet<Permission>) -> Value {
    Value::Array(set.iter().map(|p| Value::from(p.as_str())).collect())
}

/// One entry as written, or `None` when it doesn't read (listed as damaged).
fn entry(v: &Value) -> Option<Plugin> {
    let o = v.as_object()?;
    let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
    let asked = permissions(o.get("asked"))?;
    let granted = permissions(o.get("granted"))?;
    let asked_hosts = hosts(o.get("askedHosts"))?;
    let net_hosts = hosts(o.get("netHosts"))?;
    Some(Plugin {
        id: text("id")?,
        version: text("version")?,
        digest: text("digest")?,
        on: o.get("on")?.as_bool()?,
        granted: granted.intersection(&asked).copied().collect(),
        asked,
        net_hosts: net_hosts.intersection(&asked_hosts).cloned().collect(),
        asked_hosts,
        installed: o.get("installed").and_then(Value::as_i64).unwrap_or(0),
        source: match o.get("source").and_then(Value::as_str) {
            Some("directory") => Source::Directory,
            _ => Source::File,
        },
        damage: None,
    })
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The entries of `plugins.json` (missing is none); one that won't open, isn't JSON or isn't shaped is an error.
fn entries(lib: &OpenLibrary) -> Result<Vec<Value>, GrantsError> {
    Ok(lib
        .read_own_json_strict(FILE, shaped)?
        .and_then(|v| v.get("plugins").and_then(Value::as_array).cloned())
        .unwrap_or_default())
}

/// Changes the entry with `id` in place under the own-file lock; unknown keys stay. `NotInstalled` when none.
fn edit_entry(
    lib: &OpenLibrary,
    id: &str,
    f: impl FnOnce(&mut Map<String, Value>) -> Result<(), GrantsError>,
) -> Result<(), GrantsError> {
    let mut result = Err(GrantsError::NotInstalled(id.to_owned()));
    lib.update_own_json_strict(FILE, shaped, |v| {
        let Some(list) = v.get_mut("plugins").and_then(Value::as_array_mut) else {
            return;
        };
        if let Some(o) = list
            .iter_mut()
            .filter_map(Value::as_object_mut)
            .find(|o| o.get("id").and_then(Value::as_str) == Some(id))
        {
            result = f(o);
        }
    })?;
    result
}

impl Installed {
    /// Every installed plugin, leniently: an entry that doesn't read, or whose component is missing, won't open or
    /// doesn't match its digest, is listed as damaged. `plugins.json` itself that won't read is an error.
    pub fn read(lib: &OpenLibrary) -> Result<Installed, GrantsError> {
        let plugins = entries(lib)?
            .iter()
            .map(|v| {
                let Some(mut p) = entry(v) else {
                    return Plugin {
                        id: v.get("id").and_then(Value::as_str).unwrap_or("").to_owned(),
                        version: String::new(),
                        digest: String::new(),
                        on: false,
                        asked: BTreeSet::new(),
                        granted: BTreeSet::new(),
                        asked_hosts: BTreeSet::new(),
                        net_hosts: BTreeSet::new(),
                        installed: 0,
                        source: Source::File,
                        damage: Some(Damage::Entry),
                    };
                };
                p.damage = match lib.read_plugin_file(&p.id) {
                    Ok(Some(bytes)) if digest_of(&bytes) == p.digest => None,
                    Ok(Some(_)) => Some(Damage::Digest),
                    Ok(None) => Some(Damage::Missing),
                    Err(_) => Some(Damage::Unreadable),
                };
                p
            })
            .collect();
        Ok(Installed { plugins })
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Plugin> {
        self.plugins.iter().find(|p| p.id == id)
    }

    /// An installed plugin's component, checked against its stored digest: one that differs is never compiled.
    pub fn bytes(lib: &OpenLibrary, id: &str) -> Result<Vec<u8>, GrantsError> {
        let Some(p) = entries(lib)?.iter().filter_map(entry).find(|p| p.id == id) else {
            return Err(GrantsError::NotInstalled(id.to_owned()));
        };
        match lib.read_plugin_file(id) {
            Ok(Some(bytes)) if digest_of(&bytes) == p.digest => Ok(bytes),
            _ => Err(GrantsError::Damaged),
        }
    }
}

/// Checks a picked component: its size, its manifest and every import against what it declares (`Runtime::load`).
/// Nothing is written.
pub fn install(runtime: &Runtime, bytes: Vec<u8>) -> Result<Pending, GrantsError> {
    if bytes.len() > MAX_WASM {
        return Err(GrantsError::TooLarge);
    }
    let manifest = runtime.load(&bytes)?.manifest().clone();
    let digest = digest_of(&bytes);
    Ok(Pending {
        bytes,
        manifest,
        digest,
        source: Source::File,
    })
}

impl Pending {
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Marks a component fetched from the plugin directory and checked against its entry: recorded as `source:
    /// "directory"` at commit. Only the window's directory install calls it, after `directory::check_wasm`.
    #[must_use]
    pub fn from_directory(mut self) -> Pending {
        self.source = Source::Directory;
        self
    }

    #[must_use]
    pub fn source(&self) -> Source {
        self.source
    }

    /// For an update: the grants the installed version holds that this version still asks for (kept without
    /// asking). Anything else it asks for is asked again.
    #[must_use]
    pub fn carried(&self, installed: &Installed) -> BTreeSet<Permission> {
        installed.get(&self.manifest.id).map_or_else(BTreeSet::new, |p| {
            p.granted.intersection(&self.manifest.permissions).copied().collect()
        })
    }

    /// For an update: the hosts the installed version may reach that this version still asks for. A host it newly
    /// asks for starts unticked.
    #[must_use]
    pub fn carried_hosts(&self, installed: &Installed) -> BTreeSet<String> {
        installed.get(&self.manifest.id).map_or_else(BTreeSet::new, |p| {
            p.net_hosts
                .iter()
                .filter(|h| self.manifest.net_hosts.contains(h))
                .cloned()
                .collect()
        })
    }

    /// `commit_with_hosts` with the hosts an earlier version was granted that this one still asks for.
    pub fn commit(self, lib: &OpenLibrary, granted: &BTreeSet<Permission>, update: bool) -> Result<(), GrantsError> {
        let hosts = self.carried_hosts(&Installed::read(lib)?);
        self.commit_with_hosts(lib, granted, &hosts, update)
    }

    /// Writes `plugins/<id>.wasm` and then its entry, each atomically and sealed with a key. `granted` is limited to
    /// what the manifest asks for, `hosts` (the owner's ticks under **Reach these sites:**) to its `net-hosts`. A
    /// plugin already installed under the id (or another component in its file) is replaced only with `update` (the
    /// owner confirmed); an update keeps the plugin on or off as it was.
    pub fn commit_with_hosts(
        self,
        lib: &OpenLibrary,
        granted: &BTreeSet<Permission>,
        hosts: &BTreeSet<String>,
        update: bool,
    ) -> Result<(), GrantsError> {
        let id = self.manifest.id.clone();
        let list = entries(lib)?;
        let old = list
            .iter()
            .find(|v| v.get("id").and_then(Value::as_str) == Some(id.as_str()));
        if !update {
            let other_file = match lib.read_plugin_file(&id) {
                Ok(Some(b)) => digest_of(&b) != self.digest,
                Ok(None) => false,
                Err(_) => true,
            };
            if old.is_some() || other_file {
                return Err(GrantsError::Exists(id));
            }
        }
        let on = old.and_then(|v| v.get("on")).and_then(Value::as_bool).unwrap_or(true);
        let granted: BTreeSet<Permission> = granted.intersection(&self.manifest.permissions).copied().collect();
        let asked_hosts: BTreeSet<String> = self.manifest.net_hosts.iter().cloned().collect();
        let net_hosts: BTreeSet<String> = hosts.intersection(&asked_hosts).cloned().collect();
        lib.write_plugin_file(&id, &self.bytes)?;
        let fields = json!({
            "id": id,
            "version": self.manifest.version,
            "digest": self.digest,
            "on": on,
            "asked": names(&self.manifest.permissions),
            "granted": names(&granted),
            "askedHosts": host_names(&asked_hosts),
            "netHosts": host_names(&net_hosts),
            "installed": now_ms(),
            "source": self.source.as_str(),
        });
        lib.update_own_json_strict(FILE, shaped, |v| {
            let Some(o) = v.as_object_mut() else { return };
            let list = o.entry("plugins").or_insert_with(|| Value::Array(Vec::new()));
            let Some(list) = list.as_array_mut() else { return };
            let Value::Object(fields) = fields else { return };
            match list
                .iter_mut()
                .filter_map(Value::as_object_mut)
                .find(|e| e.get("id").and_then(Value::as_str) == Some(id.as_str()))
            {
                // an update: its own unknown keys stay
                Some(e) => e.extend(fields),
                None => list.push(Value::Object(fields)),
            }
        })?;
        Ok(())
    }
}

/// Turns an installed plugin on or off.
pub fn set_on(lib: &OpenLibrary, id: &str, on: bool) -> Result<(), GrantsError> {
    edit_entry(lib, id, |o| {
        o.insert("on".into(), Value::Bool(on));
        Ok(())
    })
}

fn change_grant(lib: &OpenLibrary, id: &str, p: Permission, on: bool) -> Result<(), GrantsError> {
    edit_entry(lib, id, |o| {
        let asked = permissions(o.get("asked")).unwrap_or_default();
        if on && !asked.contains(&p) {
            return Err(GrantsError::NotAsked(p));
        }
        let mut granted = permissions(o.get("granted")).unwrap_or_default();
        if on {
            granted.insert(p);
        } else {
            granted.remove(&p);
        }
        granted.retain(|g| asked.contains(g));
        o.insert("granted".into(), names(&granted));
        Ok(())
    })
}

/// Grants one permission the plugin asks for.
pub fn grant(lib: &OpenLibrary, id: &str, p: Permission) -> Result<(), GrantsError> {
    change_grant(lib, id, p, true)
}

/// Takes one permission back.
pub fn revoke(lib: &OpenLibrary, id: &str, p: Permission) -> Result<(), GrantsError> {
    change_grant(lib, id, p, false)
}

fn change_host(lib: &OpenLibrary, id: &str, host: &str, on: bool) -> Result<(), GrantsError> {
    edit_entry(lib, id, |o| {
        let asked = hosts(o.get("askedHosts")).unwrap_or_default();
        if on && !asked.contains(host) {
            return Err(GrantsError::HostNotAsked(host.to_owned()));
        }
        let mut granted = hosts(o.get("netHosts")).unwrap_or_default();
        if on {
            granted.insert(host.to_owned());
        } else {
            granted.remove(host);
        }
        granted.retain(|g| asked.contains(g));
        o.insert("netHosts".into(), host_names(&granted));
        Ok(())
    })
}

/// Lets the plugin reach one more of the hosts it asks for (with `net` granted).
pub fn grant_host(lib: &OpenLibrary, id: &str, host: &str) -> Result<(), GrantsError> {
    change_host(lib, id, host, true)
}

/// Takes one host back (the Plugins screen's Revoke beside it).
pub fn revoke_host(lib: &OpenLibrary, id: &str, host: &str) -> Result<(), GrantsError> {
    change_host(lib, id, host, false)
}

/// Removes an installed plugin: only its `plugins/<id>.wasm` and its entry, nothing else in the folder or the file.
pub fn remove(lib: &OpenLibrary, id: &str) -> Result<(), GrantsError> {
    let mut found = false;
    lib.update_own_json_strict(FILE, shaped, |v| {
        let Some(list) = v.get_mut("plugins").and_then(Value::as_array_mut) else {
            return;
        };
        let before = list.len();
        list.retain(|e| e.get("id").and_then(Value::as_str) != Some(id));
        found = list.len() != before;
    })?;
    if !found {
        return Err(GrantsError::NotInstalled(id.to_owned()));
    }
    lib.remove_plugin_file(id)?;
    Ok(())
}

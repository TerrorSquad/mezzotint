//! The manifest: TOML in the component's `stillroom-plugin` custom section, read before anything is compiled. Pure.

use std::collections::BTreeSet;

pub use mezzotint_core::download::net::MAX_NET_HOSTS;
use mezzotint_core::download::net::net_host_ok;
use mezzotint_core::download::sites::hook::path_ok;
use serde::Deserialize;

use crate::permission::{self, Need, PACKAGE, Permission};

/// The custom section's name.
pub const SECTION: &str = "stillroom-plugin";
/// The most bytes a manifest may take.
pub const MAX_BYTES: usize = 64 * 1024;
/// The longest id (the plugin's, an action's, an importer's or an exporter's).
pub const MAX_ID: usize = 40;
/// The longest name or label, in characters.
pub const MAX_LABEL: usize = 60;
/// The longest description, in characters.
pub const MAX_DESCRIPTION: usize = 500;
/// The longest version, in characters.
pub const MAX_VERSION: usize = 40;
/// The most actions, importers or exporters, each.
pub const MAX_ENTRIES: usize = 20;

/// The most decoders one plugin declares (M25).
pub const MAX_DECODERS: usize = 8;
/// The most extensions one decoder claims.
pub const MAX_EXTENSIONS: usize = 16;
/// The most magic patterns one decoder claims.
pub const MAX_MAGIC: usize = 8;
/// The longest magic pattern, in bytes.
pub const MAX_MAGIC_BYTES: usize = 16;
/// Every magic pattern lies within a file's first this many bytes.
pub const MAGIC_WITHIN: usize = 64;

/// What a plugin says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, deserialize_with = "permissions")]
    pub permissions: BTreeSet<Permission>,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default)]
    pub importers: Vec<Entry>,
    #[serde(default)]
    pub exporters: Vec<Entry>,
    /// The hosts `net` may reach (ADR 0025): `example.org` or `*.example.org`, at most `MAX_NET_HOSTS`. The owner
    /// grants any subset of them.
    #[serde(default)]
    pub net_hosts: Vec<String>,
    #[serde(default)]
    pub decoders: Vec<Decoder>,
    /// The sites it reads for downloads (ADR 0025), behind `sites.read`: at most `MAX_SITES`.
    #[serde(default)]
    pub sites: Vec<Site>,
}

/// A picture format the plugin reads (M25), routed to it by its magic first, then its extension.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decoder {
    pub id: String,
    pub name: String,
    /// Lower-case, without the dot: what the library can name a picture by (three or four letters).
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub magic: Vec<Magic>,
}

/// Bytes a file of the format holds at `offset`, as hex.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Magic {
    pub offset: usize,
    pub hex: String,
}

impl Magic {
    /// The pattern's bytes, or `None` when `hex` isn't an even run of hex digits.
    #[must_use]
    pub fn bytes(&self) -> Option<Vec<u8>> {
        let h = self.hex.as_bytes();
        if h.is_empty() || !h.len().is_multiple_of(2) {
            return None;
        }
        h.chunks(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
            .collect()
    }
}

/// A site a plugin reads: what `resolve` matches, as a site definition's hosts and paths. Its hosts aren't `net`
/// hosts: every request for it is Mezzotint's own.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub id: String,
    pub name: String,
    /// `example.org` or `*.example.org`, as `net-hosts`.
    pub hosts: Vec<String>,
    /// Regular expressions over the address' path and query, as a site definition's `paths`.
    pub paths: Vec<String>,
}

/// The most sites one plugin reads.
pub use mezzotint_core::download::sites::hook::MAX_SITES;
/// The most hosts or paths one site names.
pub const MAX_SITE_PATTERNS: usize = 16;

/// A picture action, shown in the right-click menus and the palette.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Action {
    pub id: String,
    pub label: String,
    pub applies_to: AppliesTo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppliesTo {
    Pictures,
    Galleries,
}

/// An importer (under Import from) or an exporter (under Export to).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub label: String,
}

fn permissions<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeSet<Permission>, D::Error> {
    let names = Vec::<String>::deserialize(d)?;
    names
        .iter()
        .map(|n| n.parse::<Permission>().map_err(serde::de::Error::custom))
        .collect()
}

/// Why a manifest was refused. Shown on the Plugins screen; it never carries more of the manifest than a name.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("the manifest is larger than {MAX_BYTES} bytes")]
    TooLarge,
    #[error("the manifest isn't text")]
    NotText,
    #[error("the manifest doesn't read: {0}")]
    Format(String),
    #[error("\"{0}\" isn't a valid id (a-z, 0-9 and -, at most {MAX_ID})")]
    BadId(String),
    #[error("the id \"{0}\" is used twice")]
    DuplicateId(String),
    #[error("a name or label is empty or longer than {MAX_LABEL} characters")]
    BadLabel,
    #[error("the description is longer than {MAX_DESCRIPTION} characters")]
    BadDescription,
    #[error("the version is empty or longer than {MAX_VERSION} characters")]
    BadVersion,
    #[error("more than {MAX_ENTRIES} {0}")]
    TooMany(&'static str),
    #[error("a decoder's extension or magic isn't one Mezzotint can route by")]
    BadClaim,
    #[error("{0} need the {1} permission")]
    Needs(&'static str, Permission),
    /// `net` with no `net-hosts`: there would be nothing to grant.
    #[error("the net permission needs net-hosts, the sites it reaches")]
    NetWithoutHosts,
    /// `sites.read` with no `sites`, or `sites` without `sites.read`.
    #[error("sites need the sites.read permission, and sites.read needs sites")]
    SitesWithoutPermission,
    #[error("the site \"{0}\" needs hosts and paths (at most {MAX_SITE_PATTERNS} each), each one valid")]
    BadSite(String),
    #[error("\"{0}\" isn't a site net may reach (example.org or *.example.org; no address, port or public suffix)")]
    BadHost(String),
}

/// An import the manifest doesn't cover.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Undeclared {
    /// One of our interfaces in a version this build doesn't know.
    #[error("made for a newer Mezzotint (it asks for {0})")]
    Newer(String),
    /// Anything else Mezzotint doesn't offer (WASI, sockets, ...).
    #[error("it asks for {0}, which Mezzotint doesn't offer")]
    NotOffered(String),
    /// One of our interfaces whose permission isn't declared.
    #[error("it uses {interface} without asking for {permission}")]
    NotDeclared { interface: String, permission: Permission },
}

/// An entry kind's ids and labels, for the checks shared by actions, importers and exporters.
type IdsAndLabels<'a> = Vec<(&'a str, &'a str)>;

fn valid_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_label(label: &str) -> bool {
    !label.trim().is_empty() && label.chars().count() <= MAX_LABEL
}

impl Manifest {
    /// Reads and checks a manifest section's bytes. Bad input is an error, never a panic.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, ManifestError> {
        if bytes.len() > MAX_BYTES {
            return Err(ManifestError::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| ManifestError::NotText)?;
        let manifest: Manifest = toml::from_str(text).map_err(|e| ManifestError::Format(e.message().to_owned()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    fn validate_decoders(&self) -> Result<(), ManifestError> {
        if self.decoders.len() > MAX_DECODERS {
            return Err(ManifestError::TooMany("decoders"));
        }
        for d in &self.decoders {
            if d.extensions.len() > MAX_EXTENSIONS || d.magic.len() > MAX_MAGIC {
                return Err(ManifestError::TooMany("extensions or magic patterns"));
            }
            // the library names a picture `<id>.<ext>` with three or four lower-case letters (`picture_name`)
            let ext_ok = |e: &String| (3..=4).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_lowercase());
            let magic_ok = |m: &Magic| {
                m.bytes()
                    .is_some_and(|b| b.len() <= MAX_MAGIC_BYTES && m.offset + b.len() <= MAGIC_WITHIN)
            };
            if (d.extensions.is_empty() && d.magic.is_empty())
                || !d.extensions.iter().all(ext_ok)
                || !d.magic.iter().all(magic_ok)
            {
                return Err(ManifestError::BadClaim);
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), ManifestError> {
        if !valid_id(&self.id) {
            return Err(ManifestError::BadId(self.id.clone()));
        }
        if !valid_label(&self.name) {
            return Err(ManifestError::BadLabel);
        }
        if self.version.trim().is_empty() || self.version.chars().count() > MAX_VERSION {
            return Err(ManifestError::BadVersion);
        }
        if self.description.chars().count() > MAX_DESCRIPTION {
            return Err(ManifestError::BadDescription);
        }
        self.validate_decoders()?;
        let kinds: [(&str, IdsAndLabels, Permission); 4] = [
            (
                "actions",
                self.actions.iter().map(|a| (a.id.as_str(), a.label.as_str())).collect(),
                Permission::UiMenu,
            ),
            (
                "importers",
                self.importers
                    .iter()
                    .map(|e| (e.id.as_str(), e.label.as_str()))
                    .collect(),
                Permission::LibraryWrite,
            ),
            (
                "exporters",
                self.exporters
                    .iter()
                    .map(|e| (e.id.as_str(), e.label.as_str()))
                    .collect(),
                Permission::FilesExport,
            ),
            (
                "decoders",
                self.decoders.iter().map(|d| (d.id.as_str(), d.name.as_str())).collect(),
                Permission::Decode,
            ),
        ];
        self.validate_hosts()?;
        self.validate_sites()?;
        let mut seen = BTreeSet::new();
        for (kind, entries, needs) in kinds {
            if entries.len() > MAX_ENTRIES {
                return Err(ManifestError::TooMany(kind));
            }
            if !entries.is_empty() && !self.permissions.contains(&needs) {
                return Err(ManifestError::Needs(kind, needs));
            }
            for (id, label) in entries {
                if !valid_id(id) {
                    return Err(ManifestError::BadId(id.to_owned()));
                }
                if !seen.insert(id) {
                    return Err(ManifestError::DuplicateId(id.to_owned()));
                }
                if !valid_label(label) {
                    return Err(ManifestError::BadLabel);
                }
            }
        }
        Ok(())
    }

    fn validate_sites(&self) -> Result<(), ManifestError> {
        if self.permissions.contains(&Permission::SitesRead) == self.sites.is_empty() {
            return Err(ManifestError::SitesWithoutPermission);
        }
        if self.sites.len() > MAX_SITES {
            return Err(ManifestError::TooMany("sites"));
        }
        let mut seen = BTreeSet::new();
        for s in &self.sites {
            if !valid_id(&s.id) {
                return Err(ManifestError::BadId(s.id.clone()));
            }
            if !seen.insert(&s.id) {
                return Err(ManifestError::DuplicateId(s.id.clone()));
            }
            if !valid_label(&s.name) {
                return Err(ManifestError::BadLabel);
            }
            let counts = |n: usize| (1..=MAX_SITE_PATTERNS).contains(&n);
            let ok = counts(s.hosts.len())
                && counts(s.paths.len())
                && s.hosts.iter().all(|h| net_host_ok(h))
                && s.paths.iter().all(|p| path_ok(p));
            if !ok {
                return Err(ManifestError::BadSite(s.id.clone()));
            }
        }
        Ok(())
    }

    fn validate_hosts(&self) -> Result<(), ManifestError> {
        let net = self.permissions.contains(&Permission::Net);
        if net && self.net_hosts.is_empty() {
            return Err(ManifestError::NetWithoutHosts);
        }
        if !net && !self.net_hosts.is_empty() {
            return Err(ManifestError::Needs("net-hosts", Permission::Net));
        }
        if self.net_hosts.len() > MAX_NET_HOSTS {
            return Err(ManifestError::TooMany("net-hosts"));
        }
        let mut seen = BTreeSet::new();
        for h in &self.net_hosts {
            if !net_host_ok(h) || !seen.insert(h) {
                return Err(ManifestError::BadHost(h.clone()));
            }
        }
        Ok(())
    }

    /// Checks every interface a component imports (full names, `stillroom:plugin/library@0.1.0`) against the
    /// declared permissions: anything we don't offer, or don't see declared, refuses the install.
    pub fn imports_allowed(&self, imports: &[&str]) -> Result<(), Undeclared> {
        for &name in imports {
            match permission::need_of(name) {
                Some(Need::Nothing) => {}
                Some(Need::Permission(p)) if self.permissions.contains(&p) => {}
                Some(Need::Permission(permission)) => {
                    return Err(Undeclared::NotDeclared {
                        interface: name.to_owned(),
                        permission,
                    });
                }
                None if name.starts_with(&format!("{PACKAGE}/")) => {
                    return Err(Undeclared::Newer(name.to_owned()));
                }
                None => return Err(Undeclared::NotOffered(name.to_owned())),
            }
        }
        Ok(())
    }
}

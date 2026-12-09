//! The permissions a plugin asks for, and which WIT interface each one opens.

use std::fmt;
use std::str::FromStr;

/// One permission a plugin declares and the owner grants or refuses. Nothing is granted by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Permission {
    /// Titles, tags, ratings, notes and sizes, through `library`.
    LibraryRead,
    /// A picture's plain bytes, through `pictures`.
    PicturesRead,
    /// Organising writes and new pictures, through `write`; an importer's source, through `import`.
    LibraryWrite,
    /// The plugin's actions in the right-click menus and the palette. No interface: the host draws them.
    UiMenu,
    /// Files into the folder picked in the Export dialog, through `export`.
    FilesExport,
    /// Pages from the hosts the owner granted (`net-hosts`), through `net` and Stillroom's polite downloader.
    Net,
    /// Pictures in formats Stillroom doesn't read, through the `decoder` hook (M25). No interface to import: it gates
    /// the export, and the host hands over only the bytes of the picture it decodes.
    Decode,
    /// Reading the manifest's `sites` for downloads (ADR 0025). No interface: it gates the `site` hook.
    SitesRead,
}

impl Permission {
    pub const ALL: [Permission; 8] = [
        Permission::LibraryRead,
        Permission::PicturesRead,
        Permission::LibraryWrite,
        Permission::UiMenu,
        Permission::FilesExport,
        Permission::Net,
        Permission::Decode,
        Permission::SitesRead,
    ];

    /// The name in a manifest and in `plugins.json`: a stable contract.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Permission::LibraryRead => "library.read",
            Permission::PicturesRead => "pictures.read",
            Permission::LibraryWrite => "library.write",
            Permission::UiMenu => "ui.menu",
            Permission::FilesExport => "files.export",
            Permission::Net => "net",
            Permission::Decode => "decode",
            Permission::SitesRead => "sites.read",
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A permission name Stillroom doesn't offer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown permission \"{0}\"")]
pub struct UnknownPermission(pub String);

impl FromStr for Permission {
    type Err = UnknownPermission;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Permission::ALL
            .into_iter()
            .find(|p| p.as_str() == s)
            .ok_or_else(|| UnknownPermission(s.to_owned()))
    }
}

/// The WIT package every interface lives in, and its version.
pub const PACKAGE: &str = "stillroom:plugin";
pub const VERSION: &str = "0.1.0";

/// What importing an interface needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Shared shapes only (`types`): nothing to grant.
    Nothing,
    /// The permission that opens it.
    Permission(Permission),
}

/// Every interface a plugin may import, by its bare WIT name, and what it needs. A new interface is a row here.
pub const IMPORTS: &[(&str, Need)] = &[
    ("types", Need::Nothing),
    ("library", Need::Permission(Permission::LibraryRead)),
    ("pictures", Need::Permission(Permission::PicturesRead)),
    ("write", Need::Permission(Permission::LibraryWrite)),
    ("import", Need::Permission(Permission::LibraryWrite)),
    ("export", Need::Permission(Permission::FilesExport)),
    ("net", Need::Permission(Permission::Net)),
];

/// The hooks a plugin exports (never imports).
pub const HOOKS: &[&str] = &["picture-action", "importer", "exporter", "decoder", "site"];

/// The full name a component uses for one of our interfaces: `stillroom:plugin/library@0.1.0`.
#[must_use]
pub fn qualified(interface: &str) -> String {
    format!("{PACKAGE}/{interface}@{VERSION}")
}

/// What importing `name` (a full interface name as a component lists it) needs, or `None` when Stillroom offers no
/// such interface (WASI, sockets, a version this build doesn't know).
#[must_use]
pub fn need_of(name: &str) -> Option<Need> {
    IMPORTS
        .iter()
        .find(|(bare, _)| qualified(bare) == name)
        .map(|&(_, need)| need)
}

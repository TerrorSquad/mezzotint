//! Sample pictures (M28, the plan's decision 3): a zip of public-domain artworks, fetched only on the empty
//! Galleries' **Add sample pictures** click and brought in as an ordinary import. Never bundled: the pictures are
//! tens of MB.
//!
//! The address, the hosts every hop may be on, and the file's size and SHA-256 are consts, never a pref, so nothing
//! that writes `prefs.json` can point Mezzotint at another file; changing them is a release. The order of checks is
//! the point: nothing of the zip is read before its size and digest match, and then each entry is held to the caps
//! below before a byte is written, into a fresh temporary folder outside the library. The import makes the galleries
//! under free names, as any import does, and the temporary folder goes when it is done.

use crate::download::Stop;
use crate::download::net::{Net, NetError};
use crate::download::queue::Downloads;
use crate::import::{ImportReport, Mode, plan_import};
use crate::library::OpenLibrary;
use crate::verify::Progress;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::Ordering;

/// On since the repository went public and the `demo-1` asset was uploaded. A test build never fetches the real asset
/// (`open`): a test reaches the path only through its own source (`TEST_SOURCE`).
pub const ENABLED: bool = true;

/// The release asset `tools/demo-asset.sh` builds.
pub const ASSET_URL: &str = "https://github.com/TerrorSquad/mezzotint/releases/download/demo-1/mezzotint-demo-1.zip";
/// github.com answers with a redirect to GitHub's asset hosts; every hop must be on one of these.
pub const ALLOWED_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
/// The asset's size and SHA-256, as `tools/demo-asset.sh` printed them for the zip it built from
/// `tools/demo-library/manifest.json` (92 pictures in 7 galleries, built 2026-12-08), and as uploaded to the `demo-1`
/// release (`real_asset_matches_the_pin` checks a built one).
pub const SIZE: u64 = 31_610_476;
pub const SHA256: &str = "40ca6e80c4bd3f8e1ce3df227a8178189c4ad3e3cb9d4ded6430b07f33a6ba7d";

/// The most the asset may be, whatever a source says.
pub const MAX_ASSET: u64 = 128 << 20;
/// The most entries the zip may hold.
pub const MAX_ENTRIES: usize = 300;
/// The most one entry may be.
pub const MAX_ENTRY_BYTES: u64 = 16 << 20;
/// The top-level file the asset carries for people and the import ignores.
pub const CREDITS: &str = "CREDITS.txt";

/// What a closed source says.
pub const CLOSED: &str = "Sample pictures aren't available in this build";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DemoError {
    #[error("{CLOSED}")]
    Closed,
    /// The file isn't the one pinned (size or digest), or the source's size is past `MAX_ASSET`.
    #[error("The sample pictures didn't match what this version expects; nothing was kept")]
    Mismatch,
    /// A checked file whose zip still breaks the caps or the name rules.
    #[error("The sample pictures can't be read: {0}")]
    Invalid(String),
    #[error("{0}")]
    Net(String),
    /// Unpacking or importing failed.
    #[error("The sample pictures couldn't be added: {0}")]
    Io(String),
}

impl From<NetError> for DemoError {
    fn from(e: NetError) -> Self {
        DemoError::Net(e.to_string())
    }
}

/// Where the asset comes from and what it must be. Outside tests there is one: `Source::pinned()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    url: String,
    hosts: Vec<String>,
    size: u64,
    sha256: String,
    test: bool,
}

/// The test seam: a zip on a local server. It exists only with the `test-demo` feature, which only dev-dependencies
/// turn on (`demo_url_knob_test_only`), so a shipped build fetches only the pinned file.
#[cfg(feature = "test-demo")]
#[doc(hidden)]
pub static TEST_SOURCE: std::sync::RwLock<Option<Source>> = std::sync::RwLock::new(None);

impl Source {
    /// The pinned address, hosts, size and digest.
    #[must_use]
    pub fn pinned() -> Source {
        Source {
            url: ASSET_URL.into(),
            hosts: ALLOWED_HOSTS.iter().map(|h| (*h).to_string()).collect(),
            size: SIZE,
            sha256: SHA256.into(),
            test: false,
        }
    }

    /// The test seam's source when a test set one, else the pinned one.
    #[must_use]
    pub fn current() -> Source {
        #[cfg(feature = "test-demo")]
        if let Some(s) = TEST_SOURCE
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return s;
        }
        Source::pinned()
    }

    /// A source for tests: its address, the hosts every hop may be on (`host` or `host:port`), and the file's size
    /// and lower-case hex SHA-256.
    #[cfg(feature = "test-demo")]
    #[must_use]
    pub fn for_tests(url: &str, hosts: &[&str], size: u64, sha256: &str) -> Source {
        Source {
            url: url.into(),
            hosts: hosts.iter().map(|h| (*h).to_string()).collect(),
            size,
            sha256: sha256.into(),
            test: true,
        }
    }

    /// Whether this source may be fetched: the pinned one once `ENABLED` and never in a test build (no test reaches
    /// the real GitHub), a test one always.
    #[must_use]
    pub fn open(&self) -> bool {
        (ENABLED && !cfg!(feature = "test-demo")) || self.test
    }
}

/// The bytes against the source: the size first, then the SHA-256.
pub fn check(source: &Source, bytes: &[u8]) -> Result<(), DemoError> {
    if bytes.len() as u64 != source.size || crate::key::hex(&Sha256::digest(bytes)) != source.sha256 {
        return Err(DemoError::Mismatch);
    }
    Ok(())
}

/// The asset, in memory, checked against the source before it is returned. Asks nothing while the source isn't
/// open. One GET through `Net` (the private-network guard, `download::UA`, no cookie), https on every hop, each hop
/// on the source's hosts, at most its size read.
pub async fn fetch(net: &Net, source: &Source, stop: &Stop) -> Result<Vec<u8>, DemoError> {
    if !source.open() {
        return Err(DemoError::Closed);
    }
    if source.size > MAX_ASSET {
        return Err(DemoError::Mismatch);
    }
    #[allow(clippy::cast_possible_truncation)] // at most MAX_ASSET
    let cap = source.size as usize;
    let (status, body, more) = net.pinned_hosts_get(&source.url, &source.hosts, stop, cap).await?;
    if status != 200 {
        return Err(DemoError::Net(format!("The server answered {status}")));
    }
    if more {
        return Err(DemoError::Mismatch);
    }
    check(source, &body)?;
    Ok(body)
}

/// One plain name: not empty, `.` or `..`, no dot-file, no separator or control character.
fn plain(part: &str) -> bool {
    !part.is_empty() && !part.starts_with('.') && !part.chars().any(|c| c == '/' || c == '\\' || c.is_control())
}

/// Unpacks a checked zip into `dir` (an empty folder outside the library): stored entries only, at most
/// `MAX_ENTRIES`, each a regular file named exactly `<folder>/<file>` of plain names and at most `MAX_ENTRY_BYTES`;
/// `CREDITS.txt` at the top is allowed and left out. Every entry is checked before any is written.
pub fn unpack(bytes: &[u8], dir: &Path) -> Result<(), DemoError> {
    let bad = |m: String| DemoError::Invalid(m);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(bad(format!("it holds more than {MAX_ENTRIES} files")));
    }
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let e = zip.by_index_raw(i).map_err(|e| bad(e.to_string()))?;
        let name = e.name().map_err(|e| bad(e.to_string()))?.into_owned();
        if name == CREDITS {
            continue;
        }
        let parts: Vec<&str> = name.split('/').collect();
        let [folder, file] = parts[..] else {
            return Err(bad(format!("{name} isn't a gallery's picture")));
        };
        if !plain(folder) || !plain(file) {
            return Err(bad(format!("{name} isn't a plain name")));
        }
        if !e.is_file() || e.is_symlink() {
            return Err(bad(format!("{name} isn't a file")));
        }
        if e.compression() != zip::CompressionMethod::Stored {
            return Err(bad(format!("{name} is compressed")));
        }
        if e.size() > MAX_ENTRY_BYTES {
            return Err(bad(format!("{name} is over {} MiB", MAX_ENTRY_BYTES >> 20)));
        }
        files.push((i, folder.to_string(), file.to_string(), e.size()));
    }
    let io = |e: std::io::Error| DemoError::Io(e.to_string());
    for (i, folder, file, size) in files {
        let mut e = zip.by_index(i).map_err(|e| bad(e.to_string()))?;
        let mut body = Vec::new();
        // never more than the entry says (and its CRC is checked as the read ends)
        e.by_ref()
            .take(size + 1)
            .read_to_end(&mut body)
            .map_err(|e| bad(e.to_string()))?;
        if body.len() as u64 != size {
            return Err(bad(format!("{folder}/{file} isn't the size it says")));
        }
        let folder = dir.join(&folder);
        if !folder.exists() {
            std::fs::create_dir(&folder).map_err(io)?;
        }
        let mut out = std::fs::File::create_new(folder.join(&file)).map_err(io)?;
        out.write_all(&body).map_err(io)?;
    }
    Ok(())
}

/// **Add sample pictures**: the asset fetched on the engine's lanes (`Downloads::demo_asset`), checked, unpacked
/// into a temporary folder and imported (Copy) like any folder. Blocks: never on the UI thread. A stop (the window's
/// lock, close or cover) before the import starts brings nothing in, and during it ends it between files, as an
/// import's does. The temporary folder goes whatever happens.
pub fn add_samples(dl: &Downloads, lib: &OpenLibrary, progress: &Progress) -> Result<ImportReport, DemoError> {
    let bytes = dl.demo_asset().map_err(DemoError::Net)?;
    let tmp = tempfile::Builder::new()
        .prefix("mezzotint-samples-")
        .tempdir()
        .map_err(|e| DemoError::Io(e.to_string()))?;
    unpack(&bytes, tmp.path())?;
    drop(bytes);
    let plan = plan_import(tmp.path()).map_err(|e| DemoError::Io(e.to_string()))?;
    if progress.stop.load(Ordering::SeqCst) {
        return Ok(ImportReport::default());
    }
    lib.import(&plan, Mode::Copy, false, progress)
        .map_err(|e| DemoError::Io(e.to_string()))
}

//! The plugin directory (ADR 0025, decision 5): a signed list of plugins in a public repository, read only when the
//! owner clicks. Its address, the hosts its plugins may come from and the key that signs it are pinned here, never a
//! pref, so nothing that writes `prefs.json` can point Stillroom at another list; changing them is a release.
//!
//! The order of checks is the point: the signature over the index's exact bytes is checked with the pinned key
//! before a byte of it is parsed, and every plugin file is checked against its signed size and SHA-256 before
//! anything else reads it. The index and the files are held in memory only; nothing here writes to disk.
//!
//! The owner signs the index offline (`tools/directory-sign.sh`); the private key is never in the repository.

use crate::download::net::{Net, NetError};
use crate::download::{Kind, Stop};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::{Host, Url};

/// Off until the directory repository is public (owner answer 1): with it false, a shipped build never fetches.
pub const ENABLED: bool = false;

/// The index, served raw from the directory repository.
pub const INDEX_URL: &str = "https://raw.githubusercontent.com/TerrorSquad/stillroom-plugins-directory/main/index.json";
/// Its detached ed25519 signature: the 64 raw signature bytes over `index.json`'s exact bytes.
pub const SIG_URL: &str =
    "https://raw.githubusercontent.com/TerrorSquad/stillroom-plugins-directory/main/index.json.sig";
/// The only hosts a listed plugin may be downloaded from: the repository's raw files and its release assets.
pub const ALLOWED_HOSTS: &[&str] = &["raw.githubusercontent.com", "github.com"];
/// The owner's ed25519 public key. A placeholder (a small-order point, which `verify_strict` never accepts) until
/// the owner makes the offline key (`tools/directory-sign.sh keygen`) and pastes its public half here, before
/// `ENABLED` is turned on.
pub const PUBLIC_KEY: [u8; 32] = [0; 32];

/// The most the index may be.
pub const MAX_INDEX_BYTES: usize = 1 << 20;
/// The most plugins it may list.
pub const MAX_ENTRIES: usize = 500;
/// The largest plugin file (M24's install cap, `grants::MAX_WASM`).
pub const MAX_WASM: u64 = 32 << 20;
/// An ed25519 signature's length.
pub const SIG_LEN: usize = 64;

/// What the directory says when anything about the list's signature is wrong; nothing else is shown.
pub const DIDNT_CHECK_OUT: &str = "The directory's list didn't check out";
/// What it says while `ENABLED` is false.
pub const CLOSED: &str = "The plugin directory isn't open yet";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DirectoryError {
    #[error("{CLOSED}")]
    Closed,
    /// A bad, missing or wrong-length signature.
    #[error("{DIDNT_CHECK_OUT}")]
    Signature,
    /// A signed index that still breaks the format's rules.
    #[error("The directory's list can't be read: {0}")]
    Invalid(String),
    /// A plugin file that isn't the one the list signed for.
    #[error("The plugin's file didn't match the directory's list; nothing was kept")]
    Mismatch,
    #[error("{0}")]
    Net(String),
}

impl From<NetError> for DirectoryError {
    fn from(e: NetError) -> Self {
        DirectoryError::Net(e.to_string())
    }
}

/// The signed list (`format` 1).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub format: u32,
    pub updated: String,
    pub plugins: Vec<Entry>,
}

/// One listed plugin. Its manifest is compared with `id`, `version` and `permissions` at install (Task 8).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    /// https only; shown as text and opened only through `listing::web_page`'s rules.
    pub homepage: String,
    pub permissions: Vec<String>,
    pub net_hosts: Vec<String>,
    /// The `.wasm`, https on an `ALLOWED_HOSTS` host.
    pub url: String,
    /// Lower-case hex SHA-256 of the file.
    pub sha256: String,
    pub size: u64,
    pub min_stillroom: String,
}

/// Where the list comes from and who signs it. Outside tests there is one: `Source::pinned()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    index_url: String,
    sig_url: String,
    hosts: Vec<String>,
    key: [u8; 32],
    test: bool,
}

/// The test seam: a local index signed with a test key. It exists only with the `test-directory` feature, which only
/// dev-dependencies turn on (`directory_url_knob_test_only`), so a shipped build reads only the pinned list.
#[cfg(feature = "test-directory")]
#[doc(hidden)]
pub static TEST_SOURCE: std::sync::RwLock<Option<Source>> = std::sync::RwLock::new(None);

impl Source {
    /// The pinned address, hosts and key.
    #[must_use]
    pub fn pinned() -> Source {
        Source {
            index_url: INDEX_URL.into(),
            sig_url: SIG_URL.into(),
            hosts: ALLOWED_HOSTS.iter().map(|h| (*h).to_string()).collect(),
            key: PUBLIC_KEY,
            test: false,
        }
    }

    /// The test seam's source when a test set one, else the pinned one.
    #[must_use]
    pub fn current() -> Source {
        #[cfg(feature = "test-directory")]
        if let Some(s) = TEST_SOURCE
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            return s;
        }
        Source::pinned()
    }

    /// A source for tests: its index and signature addresses, the hosts plugins may come from (`host` or
    /// `host:port`) and the test key.
    #[cfg(feature = "test-directory")]
    #[must_use]
    pub fn for_tests(index_url: &str, sig_url: &str, hosts: &[&str], key: [u8; 32]) -> Source {
        Source {
            index_url: index_url.into(),
            sig_url: sig_url.into(),
            hosts: hosts.iter().map(|h| (*h).to_string()).collect(),
            key,
            test: true,
        }
    }

    /// Whether this source may be fetched: the pinned one only once `ENABLED`, a test one always.
    #[must_use]
    pub fn open(&self) -> bool {
        ENABLED || self.test
    }
}

/// Checks `sig` over `index`'s exact bytes with `key`. Strict: a small-order key or a malleable signature fails.
pub fn verify(key: &[u8; 32], index: &[u8], sig: &[u8]) -> Result<(), DirectoryError> {
    let sig: &[u8; SIG_LEN] = sig.try_into().map_err(|_| DirectoryError::Signature)?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(key).map_err(|_| DirectoryError::Signature)?;
    key.verify_strict(index, &ed25519_dalek::Signature::from_bytes(sig))
        .map_err(|_| DirectoryError::Signature)
}

/// Reads a list whose signature was already checked, held to the format's caps; `hosts` are the hosts its plugin
/// files may be on.
pub fn parse(bytes: &[u8], hosts: &[String]) -> Result<Index, DirectoryError> {
    let bad = |m: String| DirectoryError::Invalid(m);
    if bytes.len() > MAX_INDEX_BYTES {
        return Err(bad(format!("it is over {} MiB", MAX_INDEX_BYTES >> 20)));
    }
    let index: Index = serde_json::from_slice(bytes).map_err(|e| bad(e.to_string()))?;
    if index.format != 1 {
        return Err(bad(format!("format {} isn't one this version reads", index.format)));
    }
    if index.plugins.len() > MAX_ENTRIES {
        return Err(bad(format!("it lists more than {MAX_ENTRIES} plugins")));
    }
    let mut seen = std::collections::HashSet::new();
    for e in &index.plugins {
        if e.id.is_empty() || !seen.insert(e.id.as_str()) {
            return Err(bad(format!("a plugin id is empty or listed twice: {}", e.id)));
        }
        if !allowed_file(&e.url, hosts) {
            return Err(bad(format!("{}'s file isn't on the directory's own hosts", e.id)));
        }
        if !e.homepage.is_empty() && !Url::parse(&e.homepage).is_ok_and(|u| u.scheme() == "https") {
            return Err(bad(format!("{}'s homepage isn't an https address", e.id)));
        }
        let hex = e.sha256.len() == 64 && e.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !hex {
            return Err(bad(format!("{}'s sha256 isn't 64 lower-case hex digits", e.id)));
        }
        if e.size == 0 || e.size > MAX_WASM {
            return Err(bad(format!(
                "{}'s size is outside 1 byte to {} MiB",
                e.id,
                MAX_WASM >> 20
            )));
        }
    }
    Ok(index)
}

/// `verify`, then `parse`: nothing is parsed before the signature checks out.
pub fn verified(source: &Source, index: &[u8], sig: &[u8]) -> Result<Index, DirectoryError> {
    verify(&source.key, index, sig)?;
    parse(index, &source.hosts)
}

/// A plugin file's address: https (plain http to a loopback address only in `test-http` builds, as the model fetch)
/// on one of `hosts`, no user-info.
#[must_use]
pub fn allowed_file(url: &str, hosts: &[String]) -> bool {
    let Ok(u) = Url::parse(url) else {
        return false;
    };
    let scheme = u.scheme() == "https"
        || (cfg!(feature = "test-http")
            && u.scheme() == "http"
            && matches!(u.host(), Some(Host::Ipv4(a)) if a.is_loopback()));
    let host = u.host_str().unwrap_or("");
    let host = u.port().map_or_else(|| host.to_string(), |p| format!("{host}:{p}"));
    scheme && u.username().is_empty() && u.password().is_none() && hosts.contains(&host)
}

/// A fetched file against its entry: the size first, then the SHA-256.
pub fn check_wasm(entry: &Entry, bytes: &[u8]) -> Result<(), DirectoryError> {
    if bytes.len() as u64 != entry.size {
        return Err(DirectoryError::Mismatch);
    }
    if crate::key::hex(&Sha256::digest(bytes)) != entry.sha256 {
        return Err(DirectoryError::Mismatch);
    }
    Ok(())
}

/// One pinned file on the picture lane (no robots.txt: these are files, not pages to crawl), 200 only; `None` when
/// it is longer than `cap`.
async fn get(net: &Net, url: &str, stop: &Stop, cap: usize) -> Result<Option<Vec<u8>>, DirectoryError> {
    let (status, body, more) = net.pinned_get(url, Kind::Image, stop, cap).await?;
    if status != 200 {
        return Err(DirectoryError::Net(format!("The directory's server answered {status}")));
    }
    Ok((!more).then_some(body))
}

/// The list, fetched (signature, then index), verified and read. Asks nothing while the source isn't open. Sends
/// only the two GETs: no cookie, no id, nothing about what is installed.
pub async fn fetch_index(net: &Net, source: &Source, stop: &Stop) -> Result<Index, DirectoryError> {
    if !source.open() {
        return Err(DirectoryError::Closed);
    }
    // a signature that won't come is the same "didn't check out" as a wrong one
    let sig = get(net, &source.sig_url, stop, SIG_LEN)
        .await
        .map_err(|_| DirectoryError::Signature)?
        .ok_or(DirectoryError::Signature)?;
    let index = get(net, &source.index_url, stop, MAX_INDEX_BYTES)
        .await?
        .ok_or_else(|| DirectoryError::Invalid(format!("it is over {} MiB", MAX_INDEX_BYTES >> 20)))?;
    verified(source, &index, &sig)
}

/// One listed plugin's file, in memory, checked against its entry before it is returned.
pub async fn fetch_wasm(net: &Net, source: &Source, entry: &Entry, stop: &Stop) -> Result<Vec<u8>, DirectoryError> {
    if !source.open() {
        return Err(DirectoryError::Closed);
    }
    // the entry came from a checked list, but a caller could build one: the host rule holds here as well
    if !allowed_file(&entry.url, &source.hosts) || entry.size > MAX_WASM {
        return Err(DirectoryError::Mismatch);
    }
    #[allow(clippy::cast_possible_truncation)] // at most MAX_WASM
    let cap = entry.size as usize;
    let bytes = get(net, &entry.url, stop, cap).await?.ok_or(DirectoryError::Mismatch)?;
    check_wasm(entry, &bytes)?;
    Ok(bytes)
}

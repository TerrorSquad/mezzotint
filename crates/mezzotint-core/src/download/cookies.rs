//! The cookie jar: what a request to a site is sent with, kept in Mezzotint's own `<data>/mezzotint/cookies.json`
//! (0600, sealed with a key). Only a site already in the jar is sent cookies, and only its answers' Set-Cookie
//! updates are kept: a site we hold nothing for never starts one. A cookie value never leaves the jar except as a
//! request header: `Debug` and errors show names and counts only.
//!
//! Settings › Sign-ins adds a site to the jar by importing a cookies.txt file the owner exported from their browser
//! (`read_cookies_txt`, `Jar::import`): each cookie goes under its own site, and is only ever sent where its domain
//! matches. The file is read once into memory, never changed, copied or kept.

use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::cookies::{
    Cookie, cookie_header, cookie_matches, merge_cookies, parse_cookies_txt, parse_set_cookie,
};
use crate::ports::port_util::site_of;
use crate::stored::write_stored_private;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt;
use std::io::Read as _;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

const OWN_FILE: &str = "cookies.json";
/// A cookies.txt bigger than this isn't read: a browser's whole export is a few hundred kilobytes.
pub const MAX_IMPORT_BYTES: u64 = 4 * 1024 * 1024;
/// At most this many cookies from one file.
pub const MAX_IMPORT_COOKIES: usize = 10_000;

/// Why a cookies.txt file wasn't taken, in plain words. Never anything of the file's text.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("That file is over 4 MB: a cookies.txt file is much smaller.")]
    TooBig,
    #[error("That file holds more than 10,000 cookies: export only the sites you need.")]
    TooMany,
    #[error("That file isn't a cookies.txt file.")]
    NotText,
    #[error("No cookies Mezzotint can use are in that file: export them again as cookies.txt.")]
    Empty,
    #[error("Couldn't read that file: {}.", crate::paths::io_words(.0))]
    Io(#[from] std::io::Error),
}

/// What Settings › Sign-ins shows of one site: its name and counts, never a cookie's name or value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub site: String,
    pub cookies: usize,
    /// When the soonest of its cookies expires (ms since 1970); `None` when none has an expiry date.
    pub soonest_ms: Option<u64>,
}

/// What an import brought into the jar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Imported {
    pub sites: usize,
    pub cookies: usize,
    /// Lines that weren't a cookie Mezzotint could use (malformed, expired, or for a whole domain ending).
    pub ignored: usize,
}

/// The cookies in a cookies.txt file, and how many of its cookie lines were left out. Read once, with a size cap,
/// into memory: the file is never changed or copied.
pub fn read_cookies_txt(path: &Path, now_ms: u64) -> Result<(Vec<Cookie>, usize), ImportError> {
    let mut raw = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut raw)?;
    if raw.len() as u64 > MAX_IMPORT_BYTES {
        return Err(ImportError::TooBig);
    }
    let text = String::from_utf8(raw).map_err(|_| ImportError::NotText)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    // the lines parse_cookies_txt looks at: not blank, not a comment (#HttpOnly_ marks a cookie)
    let lines = text
        .split('\n')
        .map(|l| l.strip_prefix("#HttpOnly_").unwrap_or(l).trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .count();
    #[allow(clippy::cast_precision_loss)] // ms since 1970 fit f64 exactly
    let cookies = parse_cookies_txt(text, now_ms as f64);
    if cookies.len() > MAX_IMPORT_COOKIES {
        return Err(ImportError::TooMany);
    }
    let ignored = lines.saturating_sub(cookies.len());
    Ok((cookies, ignored))
}

/// A whole domain ending rather than a site (`com`, `co.uk`): a cookie for one would go to every site under it, so
/// an import leaves it out. The same shape `site_of` keeps three labels for.
// ponytail: a heuristic, not the public-suffix list (`t.co` reads as an ending); add the list if that matters.
fn domain_ending(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() < 2 || (labels.len() == 2 && labels[0].len() <= 3 && labels[1].len() == 2)
}

#[derive(Default)]
struct JarState {
    /// Each site's cookies.
    sites: BTreeMap<String, Vec<Cookie>>,
    dirty: bool,
}

pub struct Jar {
    state: Mutex<JarState>,
}

impl fmt::Debug for Jar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let st = self.lock();
        let counts: BTreeMap<&String, usize> = st.sites.iter().map(|(k, c)| (k, c.len())).collect();
        f.debug_struct("Jar").field("cookies_per_site", &counts).finish()
    }
}

/// Host labels only, so a name can't climb out of a folder.
fn site_name(s: &str) -> bool {
    (1..=253).contains(&s.len())
        && s.split('.').all(|l| {
            !l.is_empty()
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// One site's `{ cookies }`. A cookie that lacks a name, domain or path is skipped on its own, so one bad entry
/// never costs the site its other cookies.
fn read_site(v: &Value) -> Vec<Cookie> {
    v.get("cookies").and_then(Value::as_array).map_or_default(|a| {
        a.iter()
            .filter_map(|c| serde_json::from_value(c.clone()).ok())
            .collect()
    })
}

impl JarState {
    /// The site that speaks for `url`: its own, else the first holding a cookie that matches (a CDN).
    fn speaking(&self, url: &str, now_ms: f64) -> Option<&String> {
        if self.sites.is_empty() {
            return None;
        }
        let site = site_of(url).ok()?;
        if let Some((k, _)) = self.sites.get_key_value(&site) {
            return Some(k);
        }
        self.sites
            .iter()
            .find(|(_, c)| c.iter().any(|c| cookie_matches(c, url, now_ms).unwrap_or(false)))
            .map(|(k, _)| k)
    }
}

/// A cookie whose expiry date is at or before `now_ms`; a session cookie (`expires` 0 or below) never is.
fn has_expired(c: &Cookie, now_ms: u64) -> bool {
    #[allow(clippy::cast_precision_loss)] // ms since 1970 fit f64 exactly
    let now = now_ms as f64;
    c.expires > 0.0 && c.expires * 1000.0 <= now
}

/// `Jar::load`, as a plain function.
pub fn load(lib: &OpenLibrary) -> Result<Jar, LibraryError> {
    Jar::load(lib)
}

impl Jar {
    fn lock(&self) -> MutexGuard<'_, JarState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Reads `cookies.json`. A sealed file that won't open is an error, never an empty jar.
    pub fn load(lib: &OpenLibrary) -> Result<Jar, LibraryError> {
        let own: Value = lib.read_own_json(OWN_FILE, Value::Null)?;
        let sites = own.as_object().map_or_default(|sites| {
            sites
                .iter()
                .filter(|(site, _)| site_name(site))
                .map(|(site, v)| (site.clone(), read_site(v)))
                .collect()
        });
        Ok(Jar {
            state: Mutex::new(JarState { sites, dirty: false }),
        })
    }

    /// The `Cookie` header for a request to `url`, from the site that speaks for it; `None` when none does or it
    /// holds no cookie for the address.
    #[must_use]
    pub fn header_for(&self, url: &str, now_ms: f64) -> Option<String> {
        let st = self.lock();
        let cookies = st.speaking(url, now_ms).and_then(|k| st.sites.get(k))?;
        cookie_header(cookies, url, now_ms).ok().filter(|c| !c.is_empty())
    }

    /// Keeps what a site's answer sets, but only where a site in the jar speaks for the URL. Written by the next
    /// `save`.
    pub fn store(&self, url: &str, set_cookie: &[String], now_ms: f64) {
        let updates: Vec<Cookie> = set_cookie
            .iter()
            .filter_map(|l| parse_set_cookie(l, url, now_ms).ok().flatten())
            .collect();
        if updates.is_empty() {
            return;
        }
        let mut st = self.lock();
        let Some(site) = st.speaking(url, now_ms).cloned() else {
            return;
        };
        let cookies = st.sites.get_mut(&site).expect("speaking names a site in the jar");
        // an expired update deletes its match
        let merged = merge_cookies(cookies, &updates, now_ms).unwrap_or_else(|| cookies.clone());
        if merged != *cookies {
            *cookies = merged;
            st.dirty = true;
        }
    }

    /// Each site in the jar, by name: how many cookies and the soonest expiry. No cookie's name or value.
    #[must_use]
    pub fn sign_ins(&self) -> Vec<SignIn> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // seconds since 1970, positive
        let ms = |c: &Cookie| (c.expires * 1000.0) as u64;
        let st = self.lock();
        st.sites
            .iter()
            .filter(|(_, c)| !c.is_empty())
            .map(|(site, c)| SignIn {
                site: site.clone(),
                cookies: c.len(),
                soonest_ms: c.iter().filter(|c| c.expires > 0.0).map(ms).min(),
            })
            .collect()
    }

    /// Puts `cookies` into the jar, each under its own site (its domain's), merged with what the site already holds
    /// (the same name, domain and path replaced). A cookie for a whole domain ending is left out and counted in
    /// `ignored`. Written by the next `save`.
    pub fn import(&self, cookies: Vec<Cookie>, now_ms: u64) -> Imported {
        let mut by_site: BTreeMap<String, Vec<Cookie>> = BTreeMap::new();
        let mut out = Imported::default();
        for c in cookies {
            let host = c.domain.trim_start_matches('.').to_lowercase();
            let site = (!domain_ending(&host))
                .then(|| site_of(&format!("https://{host}/")).ok())
                .flatten()
                .filter(|s| site_name(s) && !domain_ending(s));
            match site {
                Some(site) => by_site.entry(site).or_default().push(c),
                None => out.ignored += 1,
            }
        }
        #[allow(clippy::cast_precision_loss)] // ms since 1970 fit f64 exactly
        let now = now_ms as f64;
        let mut guard = self.lock();
        let st = &mut *guard;
        for (site, updates) in by_site {
            out.sites += 1;
            out.cookies += updates.len();
            let have = st.sites.entry(site).or_default();
            if let Some(merged) = merge_cookies(have, &updates, now) {
                *have = merged;
                st.dirty = true;
            }
        }
        out
    }

    /// Takes every cookie of `site` out of the jar; false when it held none. Written by the next `save`.
    pub fn forget(&self, site: &str) -> bool {
        let mut st = self.lock();
        let gone = st.sites.remove(site).is_some();
        st.dirty |= gone;
        gone
    }

    /// How many cookies have expired by `now_ms`, and across how many sites: `(cookies, sites)`. A session cookie (no
    /// expiry date) has never expired.
    #[must_use]
    pub fn expired(&self, now_ms: u64) -> (usize, usize) {
        let st = self.lock();
        st.sites.values().fold((0, 0), |(n, sites), c| {
            let gone = c.iter().filter(|c| has_expired(c, now_ms)).count();
            (n + gone, sites + usize::from(gone > 0))
        })
    }

    /// **Forget all expired**: every expired cookie out of the jar, a site with nothing left out with them; returns
    /// `(cookies, sites)` as `expired` counted them. Written by the next `save`.
    pub fn forget_expired(&self, now_ms: u64) -> (usize, usize) {
        let mut guard = self.lock();
        let st = &mut *guard;
        let mut out = (0, 0);
        for c in st.sites.values_mut() {
            let before = c.len();
            c.retain(|c| !has_expired(c, now_ms));
            let gone = before - c.len();
            out = (out.0 + gone, out.1 + usize::from(gone > 0));
        }
        st.sites.retain(|_, c| !c.is_empty());
        st.dirty |= out.0 > 0;
        out
    }

    /// Writes `cookies.json` (0600, sealed with a key) when something was stored since the last save.
    pub fn save(&self, lib: &OpenLibrary) -> Result<(), LibraryError> {
        let mut st = self.lock();
        if !st.dirty {
            return Ok(());
        }
        let doc: serde_json::Map<String, Value> = st
            .sites
            .iter()
            .map(|(site, c)| (site.clone(), json!({ "cookies": c })))
            .collect();
        let bytes = serde_json::to_vec(&doc).map_err(std::io::Error::other)?;
        let own_dir = &lib.paths().own_dir;
        match crate::fsio::create_dir(own_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        write_stored_private(&own_dir.join(OWN_FILE), &bytes, lib.key())?;
        st.dirty = false;
        Ok(())
    }
}

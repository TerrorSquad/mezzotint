//! The cookie jar: what a request to a site is sent with, kept in Mezzotint's own `<data>/mezzotint/cookies.json`
//! (0600, sealed with a key). Only a site already in the jar is sent cookies, and only its answers' Set-Cookie
//! updates are kept: a site we hold nothing for never starts one. A cookie value never leaves the jar except as a
//! request header: `Debug` and errors show names and counts only.

use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::cookies::{Cookie, cookie_header, cookie_matches, merge_cookies, parse_set_cookie};
use crate::ports::port_util::site_of;
use crate::stored::write_stored_private;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

const OWN_FILE: &str = "cookies.json";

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
        match std::fs::create_dir(own_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        write_stored_private(&own_dir.join(OWN_FILE), &bytes, lib.key())?;
        st.dirty = false;
        Ok(())
    }
}

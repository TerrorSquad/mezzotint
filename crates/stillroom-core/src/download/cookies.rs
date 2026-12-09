//! The cookie jar: what a request to a site is sent with. Per site, three layers, each over the one before:
//! the saved session (`sessions/*.json`, read only: the reference's "Solve the check" result), `cookies.txt` (the
//! reference's `importCookies`: imported wins), then Stillroom's own `<data>/stillroom/cookies.json`, which holds only
//! the Set-Cookie updates since. `sessions/` and `cookies.txt` are never written. A cookie value never leaves the
//! jar except as a request header: `Debug` and errors show names and counts only.

use super::UA;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::cookies::{
    Cookie, cookie_header, cookie_matches, merge_cookies, parse_cookies_txt, parse_set_cookie,
};
use crate::ports::port_util::site_of;
use crate::stored::{read_stored, write_stored_private};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

const OWN_FILE: &str = "cookies.json";

#[derive(Clone, Default)]
struct Site {
    user_agent: String,
    cookies: Vec<Cookie>,
}

#[derive(Default)]
struct JarState {
    session: BTreeMap<String, Site>,
    txt: BTreeMap<String, Vec<Cookie>>,
    txt_seen: Option<(PathBuf, SystemTime)>,
    env_ua: String,
    own: BTreeMap<String, Site>,
    /// The three layers laid over each other: what requests use.
    merged: BTreeMap<String, Site>,
    dirty: bool,
}

pub struct Jar {
    state: Mutex<JarState>,
}

impl fmt::Debug for Jar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let st = self.lock();
        let counts: BTreeMap<&String, usize> = st.merged.iter().map(|(k, s)| (k, s.cookies.len())).collect();
        f.debug_struct("Jar").field("cookies_per_site", &counts).finish()
    }
}

/// The reference's `SITE_NAME`: host labels only, so a name can't climb out of a folder.
fn site_name(s: &str) -> bool {
    (1..=253).contains(&s.len())
        && s.split('.').all(|l| {
            !l.is_empty()
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn non_empty(env: &impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    env(name).filter(|v| !v.is_empty())
}

/// `cookieFile()`: `STILLROOM_COOKIES`, else `cookies.txt` in the folder Stillroom was started from.
fn cookie_file(env: &impl Fn(&str) -> Option<String>, start_dir: &Path) -> PathBuf {
    start_dir.join(non_empty(env, "STILLROOM_COOKIES").unwrap_or_else(|| "cookies.txt".into()))
}

/// `base` with `over` laid on top (same name, domain and path: `over` wins).
fn layer(base: &[Cookie], over: &[Cookie], now_ms: f64) -> Vec<Cookie> {
    merge_cookies(base, over, now_ms).unwrap_or_else(|| base.to_vec())
}

/// One `{ userAgent, cookies }` object. A cookie that lacks a name, domain or path is skipped on its own (the
/// reference would fail on it at request time), so one bad entry never costs the site its other cookies.
fn read_site(v: &Value) -> Site {
    Site {
        user_agent: v
            .get("userAgent")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        cookies: v.get("cookies").and_then(Value::as_array).map_or_default(|a| {
            a.iter()
                .filter_map(|c| serde_json::from_value(c.clone()).ok())
                .collect()
        }),
    }
}

/// Every saved session, whatever the file is called (with a key the names are HMACs): the site comes from inside.
/// Bad JSON is skipped; a file that won't open (wrong key, read error) is an error, never a skipped session.
fn read_sessions(lib: &OpenLibrary) -> Result<BTreeMap<String, Site>, LibraryError> {
    let dir = lib.paths().data_dir.join("sessions");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map_or_default(|rd| rd.flatten().map(|e| e.path()).collect());
    files.sort();
    let mut out = BTreeMap::new();
    for path in files.iter().filter(|p| p.extension().is_some_and(|e| e == "json")) {
        let bytes = match read_stored(path, lib.key()) {
            Ok(b) => b,
            Err(e) if e.not_found() => continue,
            Err(e) => return Err(e.into()),
        };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if let Some(site) = v.get("site").and_then(Value::as_str).filter(|s| site_name(s)) {
            out.insert(site.to_string(), read_site(&v));
        }
    }
    Ok(out)
}

/// The cookies.txt file's cookies by site (`importCookies`' grouping; a domain no site can use is dropped).
fn read_txt(path: &Path, now_ms: f64) -> Option<(BTreeMap<String, Vec<Cookie>>, SystemTime)> {
    let md = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    let mut by_site: BTreeMap<String, Vec<Cookie>> = BTreeMap::new();
    for c in parse_cookies_txt(&text, now_ms) {
        let Ok(site) = site_of(&format!("http://{}/", c.domain.trim_start_matches('.'))) else {
            continue;
        };
        if site_name(&site) {
            by_site.entry(site).or_default().push(c);
        }
    }
    Some((by_site, md.modified().ok()?))
}

impl JarState {
    /// Lays the layers over each other. Only a site with a session or imported cookies speaks (`importCookies`
    /// saves one); a site holding nothing but our own updates doesn't. The user agent is `STILLROOM_USER_AGENT` for a
    /// site in cookies.txt (`importCookies` applies it only to what it imports), else the session's, else the one
    /// stored with our updates, else `UA`.
    fn rebuild(&mut self, now_ms: f64) {
        let sites: std::collections::BTreeSet<&String> = self.session.keys().chain(self.txt.keys()).collect();
        let mut merged = BTreeMap::new();
        for site in sites {
            let session = self.session.get(site);
            let own = self.own.get(site);
            let mut cookies = session.map_or_default(|s| s.cookies.clone());
            if let Some(t) = self.txt.get(site) {
                cookies = layer(&cookies, t, now_ms);
            }
            if let Some(o) = own {
                // our updates go over the lower layers as they are: an expired one (a tombstone) deletes its match
                cookies = layer(&cookies, &o.cookies, now_ms);
            }
            let ua = [
                self.txt.contains_key(site).then_some(self.env_ua.as_str()),
                session.map(|s| s.user_agent.as_str()),
                own.map(|s| s.user_agent.as_str()),
            ]
            .into_iter()
            .flatten()
            .find(|u| !u.is_empty())
            .unwrap_or(UA);
            merged.insert(
                site.clone(),
                Site {
                    user_agent: ua.to_string(),
                    cookies,
                },
            );
        }
        self.merged = merged;
    }

    /// `sessionFor`: the site's own session, else the first holding a cookie that matches (a CDN).
    fn speaking(&self, url: &str, now_ms: f64) -> Option<&String> {
        if self.merged.is_empty() {
            return None;
        }
        let site = site_of(url).ok()?;
        if let Some((k, _)) = self.merged.get_key_value(&site) {
            return Some(k);
        }
        self.merged
            .iter()
            .find(|(_, s)| {
                s.cookies
                    .iter()
                    .any(|c| cookie_matches(c, url, now_ms).unwrap_or(false))
            })
            .map(|(k, _)| k)
    }
}

/// `Jar::load`, as a plain function.
pub fn load(
    lib: &OpenLibrary,
    env: &impl Fn(&str) -> Option<String>,
    start_dir: &Path,
    now_ms: f64,
) -> Result<Jar, LibraryError> {
    Jar::load(lib, env, start_dir, now_ms)
}

impl Jar {
    fn lock(&self) -> MutexGuard<'_, JarState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Reads all three layers. A sealed file that won't open is an error, never an empty jar.
    pub fn load(
        lib: &OpenLibrary,
        env: &impl Fn(&str) -> Option<String>,
        start_dir: &Path,
        now_ms: f64,
    ) -> Result<Jar, LibraryError> {
        let mut st = JarState {
            session: read_sessions(lib)?,
            env_ua: non_empty(env, "STILLROOM_USER_AGENT").unwrap_or_default(),
            ..JarState::default()
        };
        let path = cookie_file(env, start_dir);
        if let Some((txt, mtime)) = read_txt(&path, now_ms) {
            st.txt = txt;
            st.txt_seen = Some((path, mtime));
        }
        let own: Value = lib.read_own_json(OWN_FILE, Value::Null)?;
        if let Some(sites) = own.as_object() {
            st.own = sites
                .iter()
                .filter(|(site, _)| site_name(site))
                .map(|(site, v)| (site.clone(), read_site(v)))
                .collect();
        }
        st.rebuild(now_ms);
        Ok(Jar { state: Mutex::new(st) })
    }

    /// `(cookie, user agent)` for a request to `url`, from the session that speaks for it; `(None, None)` when none
    /// does. A session with no matching cookie still gives its user agent.
    #[must_use]
    pub fn headers_for(&self, url: &str, now_ms: f64) -> (Option<String>, Option<String>) {
        let st = self.lock();
        let Some(site) = st.speaking(url, now_ms).and_then(|k| st.merged.get(k)) else {
            return (None, None);
        };
        let cookie = cookie_header(&site.cookies, url, now_ms).ok().filter(|c| !c.is_empty());
        (cookie, Some(site.user_agent.clone()))
    }

    /// `storeSetCookies`: keeps what a site's answer sets, but only where a session speaks for the URL (a site we
    /// have no cookies for never starts a jar). Written by the next `save`.
    // ponytail: a cookie the site deletes (expired) goes from the live jar but comes back from a lower layer at the
    // next load; keep tombstones in cookies.json if that ever matters.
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
        let session_ua = st.session.get(&site).map_or_default(|s| s.user_agent.clone());
        let live = st.merged.get_mut(&site).expect("speaking names a merged site");
        live.cookies = layer(&live.cookies, &updates, now_ms);
        // Our own list keeps deletions as expired entries (tombstones), so a cookie the site deleted stays deleted
        // when the session or cookies.txt layer still holds it. Setting it again replaces the tombstone.
        let own = st.own.entry(site).or_default();
        let before = own.cookies.clone();
        for u in updates {
            own.cookies
                .retain(|c| (&c.name, &c.domain, &c.path) != (&u.name, &u.domain, &u.path));
            own.cookies.push(u);
        }
        // never the STILLROOM_USER_AGENT override: that is the environment's, not the site's
        own.user_agent = session_ua;
        if own.cookies != before {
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
            .own
            .iter()
            .map(|(site, s)| (site.clone(), json!({ "userAgent": s.user_agent, "cookies": s.cookies })))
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

    /// Re-reads `cookies.txt` when its modification time changed (the reference watches the file; a check at each
    /// job start is enough). A missing or unreadable file changes nothing.
    pub fn reload_if_changed(&self, env: &impl Fn(&str) -> Option<String>, start_dir: &Path, now_ms: f64) {
        let path = cookie_file(env, start_dir);
        let mut st = self.lock();
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime.is_none() || st.txt_seen.as_ref() == mtime.map(|m| (path.clone(), m)).as_ref() {
            return;
        }
        let Some((txt, mtime)) = read_txt(&path, now_ms) else {
            return;
        };
        st.txt = txt;
        st.txt_seen = Some((path, mtime));
        st.env_ua = non_empty(env, "STILLROOM_USER_AGENT").unwrap_or_default();
        st.rebuild(now_ms);
    }

    /// Sites with cookies imported from `cookies.txt`, and how many each: for the screen. Never values.
    #[must_use]
    pub fn imported(&self) -> Vec<(String, usize)> {
        self.lock().txt.iter().map(|(s, c)| (s.clone(), c.len())).collect()
    }
}

//! A small cookie jar for saved site sessions. Cookies are in
//! Playwright's shape. Cookie values are secrets, so `Cookie`'s `Debug` never prints one.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::util::jsparse::{date_parse, js_number, js_trim};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: String,
    /// ".example.com": that site and its subdomains; "example.com": that host only
    pub domain: String,
    pub path: String,
    /// Seconds since 1970; -1: until the browser closes
    #[serde(with = "number")]
    pub expires: f64,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    /// A cookie from an older jar may lack it: Lax is what the browser assumes
    #[serde(default)]
    pub same_site: SameSite,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SameSite {
    Strict,
    #[default]
    Lax,
    None,
}

// By hand, so a value can never reach a log.
impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cookie")
            .field("name", &self.name)
            .field("value", &"…")
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("expires", &self.expires)
            .field("http_only", &self.http_only)
            .field("secure", &self.secure)
            .field("same_site", &self.same_site)
            .finish()
    }
}

fn parse_url(url: &str) -> Result<url::Url, String> {
    url::Url::parse(url).map_err(|_| "Invalid URL".to_string())
}

/// Whether a request to `url` carries this cookie: domain (leading dot = subdomains too), path prefix, https
/// only for secure cookies, and not expired.
pub fn cookie_matches(c: &Cookie, url: &str, now_ms: f64) -> Result<bool, String> {
    Ok(matches_url(c, &parse_url(url)?, now_ms))
}

fn matches_url(c: &Cookie, u: &url::Url, now_ms: f64) -> bool {
    let host = u.host_str().unwrap_or("").to_lowercase();
    let domain = c.domain.to_lowercase();
    let domain_ok = match domain.strip_prefix('.') {
        Some(bare) => host == bare || host.ends_with(&domain),
        None => host == domain,
    };
    let p = if c.path.is_empty() { "/" } else { &c.path };
    let dir = if p.ends_with('/') {
        p.to_string()
    } else {
        format!("{p}/")
    };
    let path_ok = u.path() == p || u.path().starts_with(&dir);
    domain_ok && path_ok && !(c.secure && u.scheme() != "https") && !(c.expires > 0.0 && c.expires * 1000.0 <= now_ms)
}

/// The Cookie header for a request, longest paths first as browsers send them; "" when none match.
pub fn cookie_header(cookies: &[Cookie], url: &str, now_ms: f64) -> Result<String, String> {
    let u = parse_url(url)?;
    let mut hits: Vec<&Cookie> = cookies.iter().filter(|c| matches_url(c, &u, now_ms)).collect();
    // a stable sort on JS's `.length` (UTF-16 units), as toSorted
    hits.sort_by_key(|c| std::cmp::Reverse(c.path.encode_utf16().count()));
    let pairs: Vec<String> = hits.iter().map(|c| format!("{}={}", c.name, c.value)).collect();
    Ok(pairs.join("; "))
}

/// One Set-Cookie line from a response to `url`, as a cookie to store; None when it may not be stored (a
/// Domain that isn't this host or one of its parents) or can't be read.
// ponytail: no public-suffix check (a site may set Domain=.co.uk), add the list if that matters.
pub fn parse_set_cookie(line: &str, url: &str, now_ms: f64) -> Result<Option<Cookie>, String> {
    let u = parse_url(url)?;
    let mut parts = line.split(';');
    let pair = parts.next().unwrap_or("");
    let Some(eq) = pair.find('=').filter(|&i| i >= 1) else {
        return Ok(None);
    };
    let path = u.path();
    let dir = path.rfind('/').map_or(path, |i| &path[..i]);
    let mut c = Cookie {
        name: js_trim(&pair[..eq]).to_string(),
        value: js_trim(&pair[eq + 1..]).to_string(),
        domain: u.host_str().unwrap_or("").to_lowercase(),
        // the default path: the request's "directory"
        path: if dir.is_empty() { "/" } else { dir }.to_string(),
        expires: -1.0,
        ..Cookie::default()
    };
    let mut max_age: Option<f64> = None;
    for a in parts {
        let (key, value) = match a.find('=') {
            Some(i) => (&a[..i], js_trim(&a[i + 1..])),
            None => (a, ""),
        };
        let key = js_trim(key).to_lowercase();
        match key.as_str() {
            "domain" if !value.is_empty() => {
                let d = value.strip_prefix('.').unwrap_or(value).to_lowercase();
                if c.domain != d && !c.domain.ends_with(&format!(".{d}")) {
                    return Ok(None); // another site's cookie
                }
                c.domain = format!(".{d}");
            }
            "path" if value.starts_with('/') => c.path = value.to_string(),
            "expires" if max_age.is_none() => {
                let t = date_parse(value);
                if !t.is_nan() {
                    c.expires = t / 1000.0;
                }
            }
            "max-age" if is_int(value) => {
                let n = js_number(value);
                max_age = Some(n);
                c.expires = if n <= 0.0 { 0.0 } else { now_ms / 1000.0 + n };
            }
            "secure" => c.secure = true,
            "httponly" => c.http_only = true,
            "samesite" => {
                // JS's /i without the u flag folds ASCII only
                for (word, same_site) in [
                    ("strict", SameSite::Strict),
                    ("lax", SameSite::Lax),
                    ("none", SameSite::None),
                ] {
                    if value.eq_ignore_ascii_case(word) {
                        c.same_site = same_site;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(Some(c))
}

/// `/^-?\d+$/`: JS's `\d` is ASCII only.
fn is_int(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Where a cookie in a merged jar came from, so a caller holding the originals can hand those back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Jar(usize),
    Update(usize),
}

/// The jar after a response's cookies: same name, domain and path replace the old one, and expired ones (a site
/// deleting a cookie) go. None when nothing changed.
pub fn merge_cookies(jar: &[Cookie], updates: &[Cookie], now_ms: f64) -> Option<Vec<Cookie>> {
    let merged = merge_sources(jar, updates, now_ms)?;
    Some(
        merged
            .into_iter()
            .map(|s| match s {
                Source::Jar(i) => jar[i].clone(),
                Source::Update(i) => updates[i].clone(),
            })
            .collect(),
    )
}

/// `merge_cookies`, naming each kept cookie by where it came from.
pub fn merge_sources(jar: &[Cookie], updates: &[Cookie], now_ms: f64) -> Option<Vec<Source>> {
    if updates.is_empty() {
        return None;
    }
    // an insertion-ordered map, as JS's Map: replacing a key keeps its place. A jar is small.
    let key = |c: &Cookie| format!("{}\n{}\n{}", c.name, c.domain, c.path);
    let cookie = |s: Source| match s {
        Source::Jar(i) => &jar[i],
        Source::Update(i) => &updates[i],
    };
    let mut next: Vec<(String, Source)> = Vec::new();
    fn set(next: &mut Vec<(String, Source)>, k: String, s: Source) {
        match next.iter_mut().find(|(old, _)| *old == k) {
            Some(slot) => slot.1 = s,
            None => next.push((k, s)),
        }
    }
    for (i, c) in jar.iter().enumerate() {
        set(&mut next, key(c), Source::Jar(i));
    }
    let mut changed = false;
    for (j, c) in updates.iter().enumerate() {
        let k = key(c);
        let at = next.iter().position(|(old, _)| *old == k);
        if c.expires == 0.0 || (c.expires > 0.0 && c.expires * 1000.0 <= now_ms) {
            if let Some(i) = at {
                next.remove(i);
                changed = true;
            }
        } else if at.is_none_or(|i| {
            let old = cookie(next[i].1);
            old.value != c.value || old.expires != c.expires
        }) {
            set(&mut next, k, Source::Update(j));
            changed = true;
        }
    }
    changed.then(|| next.into_iter().map(|(_, s)| s).collect())
}

/// A cookies.txt file (the Netscape format browser extensions export): one cookie per line, seven tab-separated
/// fields (domain, subdomains too, path, https only, expires, name, value). Lines starting with # are comments,
/// except #HttpOnly_ in front of the domain. Expired cookies are left out; expires 0 lasts until the browser
/// closes.
pub fn parse_cookies_txt(text: &str, now_ms: f64) -> Vec<Cookie> {
    use crate::util::jsparse::is_js_space;
    let mut out = Vec::new();
    for line in text.split('\n') {
        // \r?\n
        let mut line = line.strip_suffix('\r').unwrap_or(line);
        let mut http_only = false;
        if let Some(rest) = line.strip_prefix("#HttpOnly_") {
            http_only = true;
            line = rest;
        }
        if js_trim(line).is_empty() || line.starts_with('#') {
            continue;
        }
        // tabs, as written; a copy that turned them into spaces still reads (a value with spaces then can't)
        let mut f: Vec<&str> = line.split('\t').collect();
        let tabbed = f.len() >= 7;
        if !tabbed {
            f = js_trim(line).split(is_js_space).filter(|x| !x.is_empty()).collect();
        }
        if f.len() < 6 {
            continue; // a cookie with an empty value may lose its last field in a copy
        }
        let f: Vec<&str> = f.into_iter().map(js_trim).collect();
        let (domain, sub, path, secure, expires, name) = (f[0], f[1], f[2], f[3], f[4], f[5]);
        let value = f[6..].join(if tabbed { "\t" } else { " " });
        let host = domain.strip_prefix('.').unwrap_or(domain).to_lowercase();
        let exp = js_number(expires);
        if !is_host(&host) || name.is_empty() || !exp.is_finite() {
            continue;
        }
        if exp > 0.0 && exp * 1000.0 <= now_ms {
            continue;
        }
        out.push(Cookie {
            name: name.to_string(),
            value,
            domain: if sub.to_uppercase() == "TRUE" || domain.starts_with('.') {
                format!(".{host}")
            } else {
                host
            },
            path: if path.starts_with('/') { path } else { "/" }.to_string(),
            expires: if exp > 0.0 { exp } else { -1.0 },
            http_only,
            secure: secure.to_uppercase() == "TRUE",
            ..Cookie::default()
        });
    }
    out
}

/// `/^[a-z0-9-]+(\.[a-z0-9-]+)*$/`
fn is_host(host: &str) -> bool {
    host.split('.').all(|l| {
        !l.is_empty()
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

/// A number as JS holds it in a cookie: NaN, Infinity and -0 are written as `{"$num": ...}` (JSON has none of
/// them), and a saved jar may hold anything `Number()` reads.
mod number {
    use serde::{Deserialize, Deserializer, Serializer};
    use serde_json::Value;

    pub fn serialize<S: Serializer>(n: &f64, s: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&crate::js::number(*n), s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        Value::deserialize(d).map(|v| crate::util::jsparse::to_number(&v))
    }
}

//! The site definition format (version 1), its validator, and the rules a definition can't break: no credentials,
//! no headers, no user-info, and page requests only on the definition's own site.

use super::jpath;
use crate::ports::port_util::site_of;
use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::PathBuf;

/// The largest definition file read, and the largest compiled pattern in one.
pub const MAX_FILE: usize = 64 * 1024;
const REGEX_LIMIT: usize = 64 * 1024;
const MAX_HOSTS: usize = 20;
const MAX_DELAY_MS: u64 = 60_000;
const MAX_LIST_PAGES: u64 = 200;

/// Names a definition can't use for a key, a template variable or a query parameter, compared without case, `-`
/// and `_`: a file people share must never hold a secret.
const CREDENTIAL_NAMES: &[&str] = &[
    "apikey",
    "key",
    "token",
    "accesstoken",
    "password",
    "pass",
    "passhash",
    "passwd",
    "login",
    "userid",
    "username",
    "session",
    "sid",
    "auth",
    "authorization",
    "cookie",
    "secret",
    "signature",
];

/// Pieces that make any name a credential wherever they appear in it (`client_secret`, `x-api-key`, `phpsessid`).
/// A bare `key` stays an exact match, so `monkey` and `keyword` pass.
const CREDENTIAL_STEMS: &[&str] = &[
    "apikey",
    "accesskey",
    "token",
    "secret",
    "passw",
    "passhash",
    "session",
    "authorization",
    "cookie",
    "signature",
    "sessid",
];
/// The statuses `end_status` may name: the ones sites use for "past the last page".
const END_STATUSES: [u16; 3] = [400, 404, 410];
const MAX_PER_PAGE: u64 = 1000;
const MAX_PAGE_START: u64 = 1_000_000;

const CREDENTIAL_RULE: &str = "looks like a credential, and a definition can't carry passwords, keys, tokens or \
                               sessions (Mezzotint uses your own browser session for a site instead)";
const HEADERS_RULE: &str = "unknown key `headers`: a definition can't set request headers, since they could carry \
                            a login (Mezzotint uses your own browser session for a site instead)";

/// Where a definition came from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Builtin,
    User(PathBuf),
    Profile,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DefKind {
    /// Named hosts.
    #[default]
    Site,
    /// Software many sites run: any host.
    Family,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Paging {
    #[default]
    Number,
    Offset,
    Cursor,
    Next,
    /// One page: the gallery shows every picture at once.
    #[serde(rename = "none")]
    Single,
}

/// One definition, as the file says it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteDef {
    pub format: u32,
    pub id: String,
    pub name: String,
    pub kind: DefKind,
    #[serde(default)]
    pub hosts: Vec<String>,
    pub paths: Vec<String>,
    #[serde(default)]
    pub auto: bool,
    pub detect: Option<Detect>,
    #[serde(default)]
    pub vars: std::collections::BTreeMap<String, Var>,
    pub gallery: Option<Gallery>,
    pub list: Option<List>,
    pub post: Option<Post>,
    pub listing: Option<Listing>,
    pub pace: Option<Pace>,
    pub fallback: Option<String>,
    #[serde(skip)]
    pub source: Source,
    /// A `profiles.json` entry: the scraper walk with these settings.
    #[serde(skip)]
    pub profile: Option<ProfileWalk>,
    /// `paths`, compiled (the ones that compile; `validate` reports the others).
    #[serde(skip)]
    pub(crate) path_res: Vec<Regex>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detect {
    pub url: String,
    /// One JSON path, or a list: any one finding something is a match (software whose answer changed shape).
    #[serde(default, deserialize_with = "one_or_many")]
    pub json: Vec<String>,
    pub css: Option<String>,
}

fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(s) => vec![s],
        OneOrMany::Many(v) => v,
    })
}

/// A variable beside the path groups: from the address' query, or read from a page (the address' own, or `url`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Var {
    pub query: Option<String>,
    pub page: Option<String>,
    pub url: Option<String>,
    pub attr: Option<String>,
    pub regex: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gallery {
    pub title: Option<Title>,
    /// The tags the gallery's page lists: every match of every read is kept (Save the source's tags).
    pub tags: Option<Reads>,
    /// Who made it, as the page names them: kept as ordinary tags beside `tags`.
    pub artist: Option<Reads>,
}

/// One read or several, every match of each kept (`[gallery] tags` and `artist`).
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Reads {
    One(Read),
    Many(Vec<Read>),
}

impl Reads {
    #[must_use]
    pub fn reads(&self) -> &[Read] {
        match self {
            Reads::One(r) => std::slice::from_ref(r),
            Reads::Many(v) => v,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Title {
    Template(String),
    Read(Read),
    /// Reads tried in turn: the first that gives words is the title (a page's `h1`, else its `og:title`).
    Reads(Vec<Read>),
}

impl Title {
    /// The reads it makes, in order (none for a template).
    #[must_use]
    pub fn reads(&self) -> &[Read] {
        match self {
            Title::Template(_) => &[],
            Title::Read(r) => std::slice::from_ref(r),
            Title::Reads(v) => v,
        }
    }
}

/// A value read from a page: a CSS selector (with `attr`, else the text) or a JSON path, on `url` or the address.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub css: Option<String>,
    pub json: Option<String>,
    pub attr: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    pub url: String,
    pub first: Option<String>,
    #[serde(default)]
    pub paging: Paging,
    pub page_start: Option<u64>,
    pub per_page: Option<u64>,
    pub cursor: Option<String>,
    pub next_css: Option<String>,
    pub max_pages: Option<u64>,
    #[serde(default)]
    pub end_status: Vec<u16>,
    #[serde(default)]
    pub json: Vec<String>,
    pub css: Option<String>,
    pub attr: Option<String>,
    #[serde(default)]
    pub full: Vec<String>,
    /// A pattern each full-size value must match, else it isn't one (a link to an attachment page, not a file).
    pub full_match: Option<String>,
    /// The item field `full` values are resolved against, rather than the list page (a file name beside a file).
    pub full_base: Option<String>,
    /// One path or a list (software whose answer changed shape): the first that finds something.
    #[serde(default, deserialize_with = "one_or_many")]
    pub thumb: Vec<String>,
    pub page_url: Option<String>,
    pub item_title: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Post {
    pub css: Option<String>,
    pub attr: Option<String>,
    pub json: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    pub css: Option<String>,
    pub json: Option<String>,
    pub attr: Option<String>,
    /// `"gallery"`: the page's same-site links that match the owner's "Gallery links look like" pattern, the
    /// bookmarklet's list-page rule. The only value.
    pub pattern: Option<String>,
    /// The next listing page's link (`a[rel=next]`), followed up to 50 pages.
    pub next_css: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pace {
    pub page_delay_ms: Option<u64>,
    pub image_delay_ms: Option<u64>,
    pub pictures_at_once: Option<u64>,
}

/// A `profiles.json` profile's scraper settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileWalk {
    pub selector: Option<String>,
    pub slideshow_selector: Option<String>,
    pub page_query: Option<String>,
    pub page_param: Option<String>,
}

impl SiteDef {
    /// The address' host is one of `hosts` (exact, or under a `*.` one). A family names none.
    #[must_use]
    pub fn matches_host(&self, host: &str) -> bool {
        self.hosts.iter().any(|h| match h.strip_prefix("*.") {
            Some(base) => host
                .strip_suffix(base)
                .is_some_and(|sub| sub.ends_with('.') && sub.len() > 1),
            None => host == h,
        })
    }

    /// One of `paths` matches the address' path and query. A profile covers its whole site.
    #[must_use]
    pub fn matches_path(&self, url: &url::Url) -> bool {
        if self.profile.is_some() {
            return true;
        }
        let target = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        };
        self.path_res.iter().any(|r| r.is_match(&target))
    }
}

/// One problem with a definition, in plain words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefError {
    pub file: String,
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for DefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(n) => write!(f, "{} line {n}: {}", self.file, self.message),
            None => write!(f, "{}: {}", self.file, self.message),
        }
    }
}

/// How errors name where a definition came from.
#[must_use]
pub fn file_label(source: &Source) -> String {
    match source {
        Source::Builtin => "a built-in definition".into(),
        Source::User(p) => p
            .file_name()
            .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into()),
        Source::Profile => "profiles.json".into(),
    }
}

/// Reads one definition. TOML errors keep their line; a credential-like key or a `headers` table is refused here,
/// before anything else, with a sentence saying why.
pub fn parse(text: &str, source: Source) -> Result<SiteDef, DefError> {
    let file = file_label(&source);
    let err = |line, message| DefError {
        file: file.clone(),
        line,
        message,
    };
    if text.len() > MAX_FILE {
        return Err(err(
            None,
            format!(
                "the file is {} KiB, and a definition can be at most 64 KiB",
                text.len().div_ceil(1024)
            ),
        ));
    }
    let table: toml::Table = toml::from_str(text).map_err(|e| toml_error(&file, text, &e))?;
    if let Some((key, message)) = forbidden_key(&table) {
        return Err(err(line_of(text, &key), message));
    }
    let mut def: SiteDef = toml::from_str(text).map_err(|e| toml_error(&file, text, &e))?;
    def.path_res = def.paths.iter().filter_map(|p| compile(p).ok()).collect();
    def.source = source;
    Ok(def)
}

fn toml_error(file: &str, text: &str, e: &toml::de::Error) -> DefError {
    let line = e
        .span()
        .map(|s| text[..s.start.min(text.len())].matches('\n').count() + 1);
    let raw = e.message().trim();
    let message = if let Some(rest) = raw.strip_prefix("unknown field `") {
        let name = rest.split('`').next().unwrap_or("");
        format!("unknown key `{name}`")
    } else if let Some(rest) = raw.strip_prefix("missing field `") {
        format!("`{}` is missing", rest.split('`').next().unwrap_or(""))
    } else if raw.starts_with("invalid type") || raw.starts_with("invalid value") || raw.starts_with("unknown variant")
    {
        // these echo the value, which may be something the owner pasted by mistake: only what was expected
        let expected = raw.find("expected").map_or(String::new(), |i| {
            format!(" ({})", raw[i..].lines().next().unwrap_or(""))
        });
        format!("a value isn't what this key takes{expected}")
    } else if raw.contains("untagged enum Reads") {
        "`tags` and `artist` take a table like { css = \"a.tag\" } or a list of them".into()
    } else if raw.contains("untagged enum Title") {
        "`title` must be a template like \"{tags}\" or a table like { css = \"h1\" }".into()
    } else {
        raw.lines().next().unwrap_or(raw).to_string()
    };
    DefError {
        file: file.to_string(),
        line,
        message,
    }
}

/// The first key anywhere in the file that names a credential or is `headers`.
fn forbidden_key(table: &toml::Table) -> Option<(String, String)> {
    for (k, v) in table {
        if credential(k) {
            return Some((k.clone(), format!("`{k}` {CREDENTIAL_RULE}")));
        }
        if k == "headers" {
            return Some((k.clone(), HEADERS_RULE.into()));
        }
        let nested = match v {
            toml::Value::Table(t) => forbidden_key(t),
            toml::Value::Array(a) => a.iter().find_map(|v| v.as_table().and_then(forbidden_key)),
            _ => None,
        };
        if nested.is_some() {
            return nested;
        }
    }
    None
}

/// The first line that sets a key (`key =`, `"key" =`) or opens its table (`[key]`, `[a.key]`).
pub(crate) fn line_of(text: &str, key: &str) -> Option<usize> {
    let quoted = format!("\"{key}\"");
    let names = |name: &str| name == key || name == quoted;
    text.lines()
        .position(|l| {
            let l = l.trim();
            if let Some(header) = l.strip_prefix('[') {
                let header = header.trim_start_matches('[');
                let inner = header.split(']').next().unwrap_or("");
                return inner.split('.').any(|part| names(part.trim()));
            }
            l.split_once('=').is_some_and(|(name, _)| names(name.trim()))
        })
        .map(|i| i + 1)
}

fn credential(name: &str) -> bool {
    // %5F is `_`: names are compared as the site would read them
    let decoded = url::form_urlencoded::parse(format!("{name}=").as_bytes())
        .next()
        .map_or_else(|| name.to_string(), |(k, _)| k.into_owned());
    let n: String = decoded
        .chars()
        .filter(|c| *c != '-' && *c != '_')
        .collect::<String>()
        .to_lowercase();
    CREDENTIAL_NAMES.contains(&n.as_str()) || CREDENTIAL_STEMS.iter().any(|stem| n.contains(stem))
}

pub(crate) fn compile(p: &str) -> Result<Regex, String> {
    RegexBuilder::new(p)
        .size_limit(REGEX_LIMIT)
        .build()
        .map_err(|e| match e {
            regex::Error::CompiledTooBig(_) => "it is too big".to_string(),
            // the last line of a syntax error says what is wrong; the lines above draw a caret
            other => {
                let s = other.to_string();
                let last = s.lines().last().unwrap_or(&s).trim();
                last.strip_prefix("error: ").unwrap_or(last).to_string()
            }
        })
}

/// Every problem with a definition. `all_ids` holds the ids of the other definitions (so a duplicate is one
/// already there); a fallback must name one of them.
#[allow(clippy::implicit_hasher, clippy::too_many_lines)] // one checklist, in the format's order
pub fn validate(def: &SiteDef, all_ids: &HashSet<String>) -> Result<(), Vec<DefError>> {
    let mut problems: Vec<String> = Vec::new();
    let mut bad = |m: String| problems.push(m);

    if def.format != 1 {
        bad("`format` must be 1, the only version this Mezzotint reads".into());
    }
    let id_ok = (2..=40).contains(&def.id.len())
        && def
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !id_ok {
        bad("the id must be 2 to 40 characters of a-z, 0-9 and -".into());
    } else if all_ids.contains(&def.id) {
        bad(format!("the id `{}` is already used by another definition", def.id));
    }

    match def.kind {
        DefKind::Site => {
            if def.hosts.is_empty() || def.hosts.len() > MAX_HOSTS {
                bad(format!("a site lists 1 to {MAX_HOSTS} `hosts`"));
            }
            if def.auto || def.detect.is_some() {
                bad("`auto` and [detect] are for families only".into());
            }
        }
        DefKind::Family => {
            if !def.hosts.is_empty() {
                bad("a family works on any host, so it lists no `hosts`".into());
            }
            if def.auto != def.detect.is_some() {
                bad("a family with `auto = true` needs [detect], and [detect] needs `auto = true`".into());
            }
        }
    }
    for h in &def.hosts {
        if !host_ok(h) {
            bad(format!(
                "the host `{h}` isn't a host name (like photos.example.org or *.example.org)"
            ));
        }
    }

    // variables the templates may name: the path groups, [vars], and the walk's own
    let mut known: HashSet<String> = ["origin", "page", "offset", "cursor"].map(String::from).into();
    if def.paths.is_empty() {
        bad("`paths` needs at least one pattern".into());
    }
    for p in &def.paths {
        match compile(p) {
            Ok(r) => known.extend(r.capture_names().flatten().map(String::from)),
            Err(e) => bad(format!("the path pattern `{p}` doesn't compile: {e}")),
        }
    }
    known.extend(def.vars.keys().cloned());
    for name in &known {
        if credential(name) {
            bad(format!("`{name}` {CREDENTIAL_RULE}"));
        }
    }

    let mut css: Vec<&str> = Vec::new();
    let mut paths: Vec<&str> = Vec::new();
    let mut templates: Vec<&str> = Vec::new();
    let mut pages: Vec<&str> = Vec::new();
    let one_of = |what: &str, a: bool, b: bool, problems: &mut Vec<String>| {
        if a == b {
            problems.push(format!("{what} needs exactly one of `css` and `json`"));
        }
    };

    if let Some(d) = &def.detect {
        pages.push(&d.url);
        css.extend(d.css.as_deref());
        paths.extend(d.json.iter().map(String::as_str));
        one_of("[detect]", d.css.is_some(), !d.json.is_empty(), &mut problems);
    }
    for (name, v) in &def.vars {
        if v.query.is_some() == v.page.is_some() {
            problems.push(format!("the variable `{name}` needs exactly one of `query` and `page`"));
        }
        css.extend(v.page.as_deref());
        pages.extend(v.url.as_deref());
        if let Some(r) = &v.regex
            && let Err(e) = compile(r)
        {
            problems.push(format!("the pattern of `{name}` doesn't compile: {e}"));
        }
    }
    if let Some(title) = def.gallery.as_ref().and_then(|g| g.title.as_ref()) {
        if let Title::Template(t) = title {
            templates.push(t);
        }
        if matches!(title, Title::Reads(v) if v.is_empty()) {
            problems.push("`title` lists no reads".into());
        }
        for r in title.reads() {
            css.extend(r.css.as_deref());
            paths.extend(r.json.as_deref());
            pages.extend(r.url.as_deref());
            one_of("`title`", r.css.is_some(), r.json.is_some(), &mut problems);
        }
    }
    for (what, reads) in def
        .gallery
        .iter()
        .flat_map(|g| [("`tags`", &g.tags), ("`artist`", &g.artist)])
        .filter_map(|(w, r)| Some((w, r.as_ref()?)))
    {
        if reads.reads().is_empty() {
            problems.push(format!("{what} lists no reads"));
        }
        for r in reads.reads() {
            css.extend(r.css.as_deref());
            paths.extend(r.json.as_deref());
            one_of(what, r.css.is_some(), r.json.is_some(), &mut problems);
            // read only from pages the walk reads anyway: never a page of their own
            if r.url.is_some() {
                problems.push(format!(
                    "{what} reads the address' own page as the walk reads it, so it takes no `url`"
                ));
            }
        }
    }
    match (&def.list, &def.listing) {
        (Some(_), Some(_)) => {
            problems.push("a definition has [list] (pictures) or [listing] (galleries), not both".into());
        }
        (None, None) => problems.push("a definition needs [list] (pictures) or [listing] (galleries)".into()),
        _ => {}
    }
    if let Some(l) = &def.list {
        pages.push(&l.url);
        pages.extend(l.first.as_deref());
        pages.extend(l.page_url.as_deref());
        css.extend(l.css.as_deref());
        css.extend(l.next_css.as_deref());
        paths.extend(l.json.iter().map(String::as_str));
        paths.extend(l.full.iter().map(String::as_str));
        paths.extend(l.cursor.as_deref());
        paths.extend(l.thumb.iter().map(String::as_str));
        paths.extend(l.full_base.as_deref());
        if let Some(r) = &l.full_match
            && let Err(e) = compile(r)
        {
            problems.push(format!("the pattern of `full_match` doesn't compile: {e}"));
        }
        paths.extend(l.item_title.as_deref());
        one_of("[list]", l.css.is_some(), !l.json.is_empty(), &mut problems);
        let needs = match l.paging {
            Paging::Number => (!l.url.contains("{page}")).then_some("number paging needs `{page}` in `url`"),
            Paging::Offset => (!l.url.contains("{offset}") || l.per_page.is_none())
                .then_some("offset paging needs `{offset}` in `url` and `per_page`"),
            Paging::Cursor => (l.cursor.is_none() || !l.url.contains("{cursor}"))
                .then_some("cursor paging needs `cursor` (the JSON path of the next cursor) and `{cursor}` in `url`"),
            Paging::Next => l.next_css.is_none().then_some("next paging needs `next_css`"),
            Paging::Single => None,
        };
        problems.extend(needs.map(String::from));
        if l.max_pages.is_some_and(|m| !(1..=MAX_LIST_PAGES).contains(&m)) {
            problems.push(format!("`max_pages` must be 1 to {MAX_LIST_PAGES}"));
        }
        if l.per_page.is_some_and(|n| !(1..=MAX_PER_PAGE).contains(&n)) {
            problems.push(format!("`per_page` must be 1 to {MAX_PER_PAGE}"));
        }
        if l.page_start.is_some_and(|n| n > MAX_PAGE_START) {
            problems.push(format!("`page_start` can be at most {MAX_PAGE_START}"));
        }
        if l.end_status.iter().any(|s| !END_STATUSES.contains(s)) {
            problems.push("`end_status` can only name 400, 404 and 410".into());
        }
        if l.full.is_empty() && def.post.is_none() {
            problems.push("[list] needs `full` (where each picture's full size is) or [post]".into());
        }
    }
    if let Some(p) = &def.post {
        css.extend(p.css.as_deref());
        paths.extend(p.json.as_deref());
        one_of("[post]", p.css.is_some(), p.json.is_some(), &mut problems);
    }
    if let Some(l) = &def.listing {
        css.extend(l.css.as_deref());
        css.extend(l.next_css.as_deref());
        paths.extend(l.json.as_deref());
        let ways = [l.css.is_some(), l.json.is_some(), l.pattern.is_some()];
        if ways.iter().filter(|w| **w).count() != 1 {
            problems.push("[listing] needs exactly one of `css`, `json` and `pattern`".into());
        }
        if l.pattern.as_deref().is_some_and(|p| p != "gallery") {
            problems.push("[listing] `pattern` can only be \"gallery\" (the owner's gallery link pattern)".into());
        }
        if l.next_css.is_some() && l.json.is_some() {
            problems.push("[listing] `next_css` follows links on pages, so it can't go with `json`".into());
        }
    }
    if let Some(p) = &def.pace {
        if p.pictures_at_once.is_some_and(|n| !(1..=4).contains(&n)) {
            problems.push("`pictures_at_once` must be 1 to 4".into());
        }
        if [p.page_delay_ms, p.image_delay_ms]
            .iter()
            .flatten()
            .any(|d| *d > MAX_DELAY_MS)
        {
            problems.push(format!("a delay can be at most {MAX_DELAY_MS} ms"));
        }
    }
    match &def.fallback {
        Some(f) if *f == def.id => problems.push(format!("`fallback` goes round in a circle: {f} → {f}")),
        Some(f) if !all_ids.contains(f) => problems.push(format!("`fallback` names `{f}`, which isn't a definition")),
        _ => {}
    }

    for s in css {
        if scraper::Selector::parse(s).is_err() {
            problems.push(format!("the CSS selector `{s}` doesn't parse"));
        }
    }
    for p in paths {
        if let Err(e) = jpath::parse(p) {
            problems.push(format!("a JSON path doesn't parse: {e}"));
        }
    }
    // ponytail: `site_of` is a two-label heuristic, not the public suffix list (example.co.uk sites all share
    // co.uk); a PSL crate if definitions for such hosts turn up
    let sites: Vec<String> = def
        .hosts
        .iter()
        .filter_map(|h| site_of(&format!("https://{}/", h.trim_start_matches("*."))).ok())
        .collect();
    for t in &pages {
        problems.extend(page_problem(t, &sites));
    }
    // only an item's own page can name the item's fields; the gallery's title isn't an address
    let item_scoped = def.list.as_ref().and_then(|l| l.page_url.as_deref());
    for t in &pages {
        problems.extend(template_problems(t, &known, Some(*t) == item_scoped, true));
    }
    for t in &templates {
        problems.extend(template_problems(t, &known, false, false));
    }

    if problems.is_empty() {
        return Ok(());
    }
    let file = file_label(&def.source);
    Err(problems
        .into_iter()
        .map(|message| DefError {
            file: file.clone(),
            line: None,
            message,
        })
        .collect())
}

/// A fallback chain that comes back to this definition. `fallbacks` maps each loaded id to its fallback.
#[must_use]
#[allow(clippy::implicit_hasher)]
pub fn fallback_cycle(def: &SiteDef, fallbacks: &HashMap<String, String>) -> Option<DefError> {
    let mut chain = vec![def.id.as_str()];
    let mut at = def.fallback.as_deref()?;
    while chain.len() <= fallbacks.len() {
        chain.push(at);
        if at == def.id {
            return Some(DefError {
                file: file_label(&def.source),
                line: None,
                message: format!("`fallback` goes round in a circle: {}", chain.join(" → ")),
            });
        }
        at = fallbacks.get(at)?;
    }
    None
}

fn host_ok(h: &str) -> bool {
    let base = h.strip_prefix("*.").unwrap_or(h);
    !base.is_empty()
        && !base.starts_with(['.', '-'])
        && !base.ends_with('.')
        && base
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

/// A page template must stay on the definition's own site: `{origin}…`, or an http(s) address on a host whose
/// site is one of `hosts`' sites. No user-info, ever.
fn page_problem(t: &str, sites: &[String]) -> Option<String> {
    if let Some(rest) = t.strip_prefix("{origin}") {
        // anything but a path or query after the origin could change its host ({origin}.other.example)
        return (!rest.is_empty() && !rest.starts_with(['/', '?']))
            .then(|| format!("`{}` must go on from {{origin}} with / or ?", redact(t)));
    }
    let off_site = || {
        format!(
            "`{}` must start with {{origin}} or an address on the site's own hosts",
            redact(t)
        )
    };
    if t.starts_with("http://") {
        return Some(format!(
            "`{}` must use https:// or {{origin}}, so a page is never asked for less safely than the address",
            redact(t)
        ));
    }
    let Some(after) = t.strip_prefix("https://") else {
        return Some(off_site());
    };
    let authority = &after[..after.find(['/', '?', '#']).unwrap_or(after.len())];
    if authority.contains('@') {
        return Some(format!(
            "`{}` has a user name or password in it, and a definition can't carry credentials",
            redact(t)
        ));
    }
    if authority.contains(':') {
        return Some(format!(
            "`{}` names a port: use {{origin}} for the address' own, or the site's usual one",
            redact(t)
        ));
    }
    let same = !authority.contains('{') && site_of(&format!("https://{authority}/")).is_ok_and(|s| sites.contains(&s));
    (!same).then(off_site)
}

/// Unknown variables, a `{` left open, and credential-like variable or parameter names (query `&`/`;` and `;name=`
/// path parameters, when `address`). `{item.…}` only where `items` (an item's own page).
fn template_problems(t: &str, known: &HashSet<String>, items: bool, address: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = t;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open..].find('}') else {
            out.push(format!("`{}` has a `{{` without its `}}`", redact(t)));
            break;
        };
        let name = &rest[open + 1..open + len];
        if credential(name) {
            out.push(format!("`{name}` {CREDENTIAL_RULE}"));
        } else if name == "item" || name.starts_with("item.") {
            // `{item}` is the item itself (a list of bare ids), `{item.x}` one of its fields
            if name == "item." || !items {
                out.push(format!(
                    "`{{{name}}}` in `{}`: item fields can only be used in `page_url`",
                    redact(t)
                ));
            }
        } else if !known.contains(name) {
            out.push(format!("`{{{name}}}` in `{}` isn't a known variable", redact(t)));
        }
        rest = &rest[open + len + 1..];
    }
    if !address {
        return out;
    }
    // every `name=` after the path: query pairs split on & and ;, and ;name= path parameters (;jsessionid=)
    let no_fragment = t.split('#').next().unwrap_or("");
    for piece in no_fragment.split(['?', '&', ';']).skip(1) {
        let name = piece.split('=').next().unwrap_or("");
        if credential(name) {
            out.push(format!("the query parameter `{name}` {CREDENTIAL_RULE}"));
        }
    }
    out
}

/// An address fit to show: scheme, host and path, each query value replaced by `…`, no user-info, no fragment.
#[must_use]
pub fn redact(url: &str) -> String {
    let no_fragment = url.split('#').next().unwrap_or("");
    let (base, query) = match no_fragment.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (no_fragment, None),
    };
    let base = match base.split_once("://") {
        Some((scheme, rest)) => {
            let end = rest.find('/').unwrap_or(rest.len());
            let host = rest[..end].rsplit_once('@').map_or(&rest[..end], |(_, h)| h);
            format!("{scheme}://{host}{}", &rest[end..])
        }
        None => base.to_string(),
    };
    match query {
        Some(q) => {
            let names: Vec<String> = q
                .split('&')
                .filter(|p| !p.is_empty())
                .map(|p| format!("{}=…", p.split('=').next().unwrap_or("")))
                .collect();
            format!("{base}?{}", names.join("&"))
        }
        None => base,
    }
}

#[cfg(test)]
mod tests {
    use super::{credential, host_ok, redact, template_problems};
    use std::collections::HashSet;

    #[test]
    fn credential_parameters_anywhere_in_an_address() {
        let known: HashSet<String> = ["origin".to_string()].into();
        for t in [
            "{origin}/a?api%5Fkey=1",
            "{origin}/a?a=1;api_key=2",
            "{origin}/a;jsessionid=X",
            "{origin}/a?x-api-key=1",
        ] {
            let p = template_problems(t, &known, false, true);
            assert!(p.iter().any(|m| m.contains("looks like a credential")), "{t}: {p:?}");
        }
        assert_eq!(
            template_problems("{origin}/a?q=1;page=2", &known, false, true),
            Vec::<String>::new()
        );
        // a title isn't an address: its words are never query parameters
        assert_eq!(
            template_problems("Tokens and more", &known, false, false),
            Vec::<String>::new()
        );
    }

    #[test]
    fn item_itself_only_in_page_url() {
        let known: HashSet<String> = ["origin".to_string(), "items".to_string()].into();
        assert_eq!(
            template_problems("{origin}/objects/{item}", &known, true, true),
            Vec::<String>::new()
        );
        let p = template_problems("{origin}/objects/{item}", &known, false, true);
        assert!(p[0].contains("item fields can only be used in `page_url`"), "{p:?}");
        assert_eq!(template_problems("{origin}/x/{item.}", &known, true, true).len(), 1);
        // a variable that only starts with "item" is an ordinary one
        assert_eq!(
            template_problems("{origin}/x/{items}", &known, false, true),
            Vec::<String>::new()
        );
    }

    #[test]
    fn credential_names_fold_case_and_separators() {
        for n in [
            "api_key",
            "API-KEY",
            "ApiKey",
            "Pass-Hash",
            "pass_hash",
            "access_token",
            "SID",
            "user-id",
            "api_token",
            "auth_token",
            "access_key",
            "client_secret",
            "refresh_token",
            "sessionid",
            "phpsessid",
            "x-api-key",
            "apikey2",
            "api%5Fkey",
            "tokens",
        ] {
            assert!(credential(n), "{n}");
        }
        for n in ["monkey", "tags", "page", "keyword", "cursor", "offset", "album"] {
            assert!(!credential(n), "{n}");
        }
    }

    #[test]
    fn hosts_shape() {
        assert!(host_ok("photos.example.org"));
        assert!(host_ok("*.example.org"));
        assert!(host_ok("127.0.0.1"));
        for h in [
            "",
            "*.",
            "Example.org",
            "a b.org",
            "u@example.org",
            ".example.org",
            "example.org/x",
            "*.*.x",
        ] {
            assert!(!host_ok(h), "{h}");
        }
    }

    #[test]
    fn redact_drops_userinfo() {
        assert_eq!(redact("https://u:p@example.org/a?k=v"), "https://example.org/a?k=…");
    }
}

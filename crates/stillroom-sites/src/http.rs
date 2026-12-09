//! Politeness rules: robots.txt groups, rules and Crawl-delay, Retry-After, and the backoff limits.

use std::sync::LazyLock;

use regex::Regex;

use crate::util::jsparse::{date_parse, is_js_space, js_number, js_trim};

pub use crate::util::site_of;

/// The name a robots.txt group must contain to be ours (http.ts `UA_TOKEN`).
pub const UA_TOKEN: &str = "stillroom";
/// The longest wait a site can ask for (http.ts `limits.maxBackoffMs`).
pub const MAX_BACKOFF_MS: f64 = 60_000.0;

pub struct Robots {
    pub rules: Vec<RobotsRule>,
    pub crawl_delay_ms: f64,
}

pub struct RobotsRule {
    pub allow: bool,
    /// Matches as the JS RegExp `new RegExp('^' + rule)` would; `pattern.as_str()` is that RegExp's source.
    pub pattern: RulePattern,
    /// The rule's length in UTF-16 units, as JS counts it: the longest match wins.
    pub length: usize,
}

/// A robots rule as a JS RegExp reads it: anchored at the start, `*` matches anything, a trailing `$`
/// anchors the end. Matched by hand rather than compiled to a regex, so a huge rule can't blow the regex
/// size limit and matching stays linear in the rule and the path.
pub struct RulePattern {
    source: String,
    /// The literal text between the `*`s.
    parts: Vec<String>,
    anchored: bool,
}

impl RulePattern {
    /// From the rule's value in robots.txt.
    fn from_rule(value: &str) -> Self {
        let body = value.strip_suffix('$');
        Self {
            source: rule_source(value),
            parts: body.unwrap_or(value).split('*').map(String::from).collect(),
            anchored: body.is_some(),
        }
    }

    /// The JS RegExp's source, as `new RegExp('^' + rule).source` shows it.
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// Whether the RegExp matches `path`. Taking each middle part at its leftmost place is enough: any
    /// later place leaves less room for the rest.
    pub fn is_match(&self, path: &str) -> bool {
        let Some((first, rest)) = self.parts.split_first() else {
            return false;
        };
        let Some(mut tail) = path.strip_prefix(first.as_str()) else {
            return false;
        };
        let Some((last, middle)) = rest.split_last() else {
            return !self.anchored || tail.is_empty();
        };
        for part in middle {
            match tail.find(part.as_str()) {
                Some(i) => tail = &tail[i + part.len()..],
                None => return false,
            }
        }
        if self.anchored {
            tail.ends_with(last.as_str())
        } else {
            tail.contains(last.as_str())
        }
    }
}

/// One `key: value` line, as `/^([a-z-]+)\s*:\s*(.*)$/i` reads it: `.` stops at a line break, so a line
/// with a lone CR, U+2028 or U+2029 left in its value is no directive.
fn directive(line: &str) -> Option<(String, String)> {
    let key_end = line
        .find(|c: char| !(c.is_ascii_alphabetic() || c == '-'))
        .unwrap_or(line.len());
    if key_end == 0 {
        return None;
    }
    let rest = line[key_end..].trim_start_matches(is_js_space).strip_prefix(':')?;
    let value = rest.trim_start_matches(is_js_space);
    if value.contains(['\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    Some((line[..key_end].to_ascii_lowercase(), js_trim(value).to_string()))
}

/// `line.replace(/#.*/, '')`: `.` stops at a line break, so a comment ends at a lone CR, U+2028 or U+2029.
fn strip_comment(line: &str) -> std::borrow::Cow<'_, str> {
    let Some(start) = line.find('#') else {
        return line.into();
    };
    let end = line[start..]
        .find(['\r', '\u{2028}', '\u{2029}'])
        .map_or(line.len(), |i| start + i);
    format!("{}{}", &line[..start], &line[end..]).into()
}

/// The regex source `new RegExp('^' + rule).source` gives: metacharacters escaped, `*` as `.*`, a trailing
/// `$` anchors, and `/` escaped as JS's `source` shows it.
fn rule_source(value: &str) -> String {
    let mut re = String::new();
    for c in value.chars() {
        match c {
            '*' => re.push_str(".*"),
            '.' | '+' | '?' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\' => {
                re.push('\\');
                re.push(c);
            }
            // every backslash above starts a pair, so each slash here is unescaped
            '/' => re.push_str("\\/"),
            _ => re.push(c),
        }
    }
    if let Some(head) = re.strip_suffix("\\$") {
        re = format!("{head}$");
    }
    format!("^{re}")
}

/// The rules of the group meant for us (one naming `UA_TOKEN`, else `*`) and its Crawl-delay.
pub fn parse_robots(text: &str) -> Robots {
    struct Group {
        agents: Vec<String>,
        lines: Vec<(String, String)>,
    }
    let mut groups: Vec<Group> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let stripped = strip_comment(raw);
        let line = js_trim(&stripped);
        let Some((key, value)) = directive(line) else {
            continue;
        };
        if key == "user-agent" {
            if groups.last().is_none_or(|g| !g.lines.is_empty()) {
                groups.push(Group {
                    agents: Vec::new(),
                    lines: Vec::new(),
                });
            }
            if let Some(g) = groups.last_mut() {
                g.agents.push(value.to_lowercase());
            }
        } else if let Some(g) = groups.last_mut() {
            g.lines.push((key, value));
        }
    }
    let group = groups
        .iter()
        .find(|g| g.agents.iter().any(|a| a != "*" && UA_TOKEN.contains(a.as_str())))
        .or_else(|| groups.iter().find(|g| g.agents.iter().any(|a| a == "*")));
    let mut robots = Robots {
        rules: Vec::new(),
        crawl_delay_ms: 0.0,
    };
    for (key, value) in group.map(|g| g.lines.as_slice()).unwrap_or_default() {
        if key == "crawl-delay" {
            let ms = js_number(value) * 1000.0;
            // `|| 0`: NaN and -0 count as no delay
            robots.crawl_delay_ms = if ms.is_nan() || ms == 0.0 {
                0.0
            } else {
                ms.min(MAX_BACKOFF_MS)
            };
        }
        if (key == "allow" || key == "disallow") && !value.is_empty() {
            robots.rules.push(RobotsRule {
                allow: key == "allow",
                pattern: RulePattern::from_rule(value),
                length: value.encode_utf16().count(),
            });
        }
    }
    robots
}

/// Whether robots.txt lets us ask for this address: the longest matching rule wins, Allow wins ties.
pub fn robots_allows(robots: &Robots, url: &str) -> Result<bool, String> {
    let u = url::Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
    // JS's pathname + search: an empty query shows as nothing
    let path = match u.query() {
        Some(q) if !q.is_empty() => format!("{}?{q}", u.path()),
        _ => u.path().to_string(),
    };
    let mut best: Option<&RobotsRule> = None;
    for r in &robots.rules {
        if r.pattern.is_match(&path) && best.is_none_or(|b| r.length > b.length || (r.length == b.length && r.allow)) {
            best = Some(r);
        }
    }
    Ok(best.is_none_or(|b| b.allow))
}

/// How long to wait before asking again after a 429 or 503: Retry-After as seconds or a date, else 10 s a
/// try, from 1 s up to `MAX_BACKOFF_MS`.
pub fn retry_after_ms(header: Option<&str>, attempt: u32, now_ms: f64) -> f64 {
    wait_ms(header, f64::from(attempt), now_ms)
}

pub(crate) fn wait_ms(header: Option<&str>, attempt: f64, now_ms: f64) -> f64 {
    let ms = match header.filter(|h| !h.is_empty()) {
        Some(h) if !js_number(h).is_nan() => js_number(h) * 1000.0,
        Some(h) => date_parse(h) - now_ms,
        None => 10_000.0 * attempt,
    };
    let ms = if ms.is_nan() { 0.0 } else { ms };
    ms.clamp(1000.0, MAX_BACKOFF_MS)
}

// JS's /i without the u flag folds ASCII only, so these turn Unicode off for the letters
static THUMB: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?i-u:thumb)").expect("valid"));
static SMALL_FOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(?i-u:/(mini|small|medium|preview|sm|xs)/)").expect("valid"));

/// An address that says "thumb" (host or path) or sits in a small-size folder: never asked for.
pub fn is_thumbnail_address(url: &str) -> Result<bool, String> {
    let u = url::Url::parse(url).map_err(|_| "Invalid URL".to_string())?;
    let host = u.host_str().unwrap_or("");
    Ok(THUMB.is_match(&format!("{host}{}", u.path())) || SMALL_FOLDER.is_match(u.path()))
}

const JS_SPACE: &str =
    r"[\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";
static CHALLENGE: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        format!("(?i-u:<title>){JS_SPACE}*(?i-u:just a moment)"), // Cloudflare
        "(?i-u:cf-chl-|challenge-platform)".into(),
        "(?i-u:verify (that )?you are (a )?human)".into(),
        r"(?i-u:captcha-delivery\.com)".into(), // DataDome
        "(?i-u:px-captcha)".into(),             // PerimeterX
    ]
    .iter()
    .map(|re| Regex::new(re).expect("valid"))
    .collect()
});

/// The page is a captcha or bot check, by its first 50,000 UTF-16 units of HTML.
pub fn is_challenge(html: &str) -> bool {
    let mut units = 0;
    let end = html
        .char_indices()
        .find(|(_, c)| {
            units += c.len_utf16();
            units > 50_000
        })
        .map_or(html.len(), |(i, _)| i);
    CHALLENGE.iter().any(|re| re.is_match(&html[..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robots_our_group_or_star_longest_match_wins() {
        let r = parse_robots(
            "\n    User-agent: Googlebot\n    Disallow: /\n\n    User-agent: *\n    Disallow: /private\n    Allow: /private/ok\n    Disallow: /*.pdf$\n    Crawl-delay: 2\n  ",
        );
        assert_eq!(r.crawl_delay_ms, 2000.0);
        assert!(robots_allows(&r, "https://x.com/gallery").unwrap());
        assert!(!robots_allows(&r, "https://x.com/private/a").unwrap());
        assert!(robots_allows(&r, "https://x.com/private/ok/a").unwrap());
        assert!(!robots_allows(&r, "https://x.com/doc.pdf").unwrap());
        assert!(robots_allows(&r, "https://x.com/doc.pdf?x").unwrap());
        let ours = parse_robots("User-agent: stillroom\nDisallow: /");
        assert!(!robots_allows(&ours, "https://x.com/a").unwrap());
    }

    #[test]
    fn robots_ties_queries_and_escapes() {
        let tie = parse_robots("User-agent: *\nDisallow: /a\nAllow: /a");
        assert!(robots_allows(&tie, "https://x.com/abc").unwrap());
        let r = parse_robots("User-agent: *\nDisallow: /search?q=\nDisallow: /a.b$\nDisallow: /p/*/q");
        assert!(!robots_allows(&r, "https://x.com/search?q=cats").unwrap());
        assert!(robots_allows(&r, "https://x.com/search").unwrap());
        assert!(!robots_allows(&r, "https://x.com/a.b").unwrap());
        // the dot is literal, the $ anchors
        assert!(robots_allows(&r, "https://x.com/axb").unwrap());
        assert!(robots_allows(&r, "https://x.com/a.bc").unwrap());
        assert!(!robots_allows(&r, "https://x.com/p/1/2/q").unwrap());
        // an empty query is no query, as in JS
        let q = parse_robots("User-agent: *\nDisallow: /x$");
        assert!(!robots_allows(&q, "https://x.com/x?").unwrap());
        assert_eq!(robots_allows(&q, "not a url").unwrap_err(), "Invalid URL");
    }

    #[test]
    fn robots_rules_keep_js_source() {
        let r = parse_robots("User-agent: *\nDisallow: /a.b+c\nDisallow: /end\\$\nAllow: /x$");
        let sources: Vec<&str> = r.rules.iter().map(|r| r.pattern.as_str()).collect();
        assert_eq!(sources, [r"^\/a\.b\+c", r"^\/end\\$", r"^\/x$"]);
        assert_eq!(
            parse_robots("User-agent: *\nCrawl-delay: 999").crawl_delay_ms,
            MAX_BACKOFF_MS
        );
        assert_eq!(parse_robots("User-agent: *\nCrawl-delay: abc").crawl_delay_ms, 0.0);
    }

    #[test]
    fn robots_huge_rule_parses_and_matches() {
        // ~20 KB of wildcards once blew the regex size limit and panicked
        let rule = format!("/{}", "a*".repeat(10_000));
        let r = parse_robots(&format!("User-agent: *\nDisallow: {rule}"));
        assert_eq!(r.rules.len(), 1);
        assert_eq!(r.rules[0].length, 20_001);
        assert!(robots_allows(&r, "https://x.com/aaa").unwrap());
        let path = "a".repeat(10_000);
        assert!(!robots_allows(&r, &format!("https://x.com/{path}")).unwrap());
    }

    #[test]
    fn robots_wildcards_match_like_the_regexp() {
        let m = |rule: &str, path: &str| RulePattern::from_rule(rule).is_match(path);
        assert!(m("/a*b*c", "/a-b-b-c-x"));
        assert!(!m("/a*b*c", "/a-c-b"));
        assert!(m("/a*c$", "/abcc"));
        assert!(!m("/a*c$", "/abcd"));
        assert!(m("/a*$", "/a"));
        assert!(m("$", ""));
        assert!(!m("$", "/"));
        assert!(m("/*", "/anything"));
    }

    #[test]
    fn retry_after() {
        assert_eq!(retry_after_ms(Some("120"), 1, 0.0), MAX_BACKOFF_MS);
        assert_eq!(retry_after_ms(Some("5"), 1, 0.0), 5000.0);
        assert_eq!(
            retry_after_ms(Some("Wed, 21 Oct 2015 07:28:00 GMT"), 1, 1_445_412_475_000.0),
            5000.0
        );
        assert_eq!(retry_after_ms(Some("soon"), 1, 0.0), 1000.0);
        assert_eq!(retry_after_ms(None, 3, 0.0), 30_000.0);
        assert_eq!(retry_after_ms(Some(""), 2, 0.0), 20_000.0);
    }

    #[test]
    fn thumbnails_and_challenges() {
        assert!(is_thumbnail_address("https://thumbs.example.com/a.jpg").unwrap());
        assert!(is_thumbnail_address("https://example.com/x/MEDIUM/y.jpg").unwrap());
        assert!(!is_thumbnail_address("https://example.com/a.jpg?size=thumb").unwrap());
        assert_eq!(is_thumbnail_address("nope").unwrap_err(), "Invalid URL");
        assert!(is_challenge("<title>\n Just a moment...</title>"));
        assert!(!is_challenge(&format!(
            "{}<title>Just a moment</title>",
            "x".repeat(49_990)
        )));
        assert!(!is_challenge("<html><title>Gallery</title></html>"));
    }
}

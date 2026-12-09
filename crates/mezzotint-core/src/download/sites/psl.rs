//! The same-site rule by the public suffix list (ADR 0018): `psl.dat` is the list as published at
//! <https://publicsuffix.org/list/public_suffix_list.dat> (MPL-2.0; its version and commit are in its first lines),
//! vendored and pinned by its SHA-256 (checked by the tests below). It is used only where the walk decides whether a page may be asked for
//! or a redirect followed; every stored site key keeps `site_of`.

use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::LazyLock;

/// The list's bytes, as published.
const LIST: &str = include_str!("psl.dat");

struct Rules {
    /// Plain rules (`co.uk`, `github.io`).
    plain: HashSet<String>,
    /// `*.ck`: the part after `*.`.
    wild: HashSet<String>,
    /// `!www.ck`: the part after `!`.
    except: HashSet<String>,
}

/// A rule's labels in the ASCII form hosts arrive in (an internationalised rule as punycode), lower case.
fn ascii(rule: &str) -> Option<String> {
    if rule.is_ascii() {
        return Some(rule.to_ascii_lowercase());
    }
    url::Url::parse(&format!("http://{rule}/"))
        .ok()?
        .host_str()
        .map(str::to_string)
}

static RULES: LazyLock<Rules> = LazyLock::new(|| {
    let mut r = Rules {
        plain: HashSet::new(),
        wild: HashSet::new(),
        except: HashSet::new(),
    };
    // the ICANN and private sections alike: a rule is a line's first word, comments start with `//`
    for rule in LIST.lines().filter_map(|l| l.split_whitespace().next()) {
        if rule.starts_with("//") {
            continue;
        }
        if let Some(e) = rule.strip_prefix('!') {
            r.except.extend(ascii(e));
        } else if let Some(w) = rule.strip_prefix("*.") {
            r.wild.extend(ascii(w));
        } else {
            r.plain.extend(ascii(rule));
        }
    }
    r
});

/// The host of an address as the URL parser reads it (so `http:evil.com#.example.com` is evil.com), or `s` itself
/// when it is a bare host (none of `:/?#@`); otherwise none (empty). Lower case, no trailing dot.
fn host(s: &str) -> String {
    let h = match url::Url::parse(s) {
        Ok(u) if u.host_str().is_some() => u.host_str().unwrap_or_default().to_string(),
        _ if !s.contains([':', '/', '?', '#', '@']) => s.to_string(),
        _ => String::new(),
    };
    h.trim_end_matches('.').to_ascii_lowercase()
}

/// The registrable domain by the public suffix list (ICANN and private sections, wildcards, exceptions): the public
/// suffix and one label before it. None for an IP address, an empty host, or a host that is itself a public suffix
/// (`github.io`, `localhost` by the list's default rule).
#[must_use]
pub fn registrable(host: &str) -> Option<String> {
    let host = self::host(host);
    if host.is_empty() || host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok() {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.iter().any(|l| l.is_empty()) {
        return None;
    }
    let n = labels.len();
    let suffix = suffix_labels(&labels, &RULES);
    (n > suffix).then(|| labels[n - suffix - 1..].join("."))
}

/// How many of `labels`' last labels are the public suffix, by the list's algorithm: an exception rule that matches
/// wins over every other (its suffix is the rule less its first label); else the longest matching rule; else the
/// default rule `*` (one label).
fn suffix_labels(labels: &[&str], r: &Rules) -> usize {
    let n = labels.len();
    if let Some(i) = (0..n).find(|&i| r.except.contains(&labels[i..].join("."))) {
        return n - i - 1;
    }
    (0..n)
        .find(|&i| {
            r.plain.contains(&labels[i..].join(".")) || (i + 1 < n && r.wild.contains(&labels[i + 1..].join(".")))
        })
        .map_or(1, |i| n - i)
}

/// Two addresses (or hosts) are on one site: the same registrable domain, or, where there is none (an IP address,
/// `localhost`), the same host.
#[must_use]
pub fn same_site(a: &str, b: &str) -> bool {
    match (registrable(a), registrable(b)) {
        (Some(x), Some(y)) => x == y,
        (None, None) => {
            let (x, y) = (host(a), host(b));
            !x.is_empty() && x == y
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{LIST, registrable, same_site};
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;

    /// `psl.dat`'s SHA-256: a refresh changes both together (see ADR 0018).
    const LIST_SHA256: &str = "ea32cc08a4ce51c987b1f52d548ebb2c331c168c001b2a406b89104eebb66c19";

    #[test]
    fn list_is_the_pinned_one() {
        let sum = Sha256::digest(LIST.as_bytes()).iter().fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        });
        assert_eq!(
            sum, LIST_SHA256,
            "psl.dat changed: record its new checksum and date in ADR 0018"
        );
        assert!(LIST.lines().take(12).any(|l| l.starts_with("// VERSION: ")));
    }

    #[test]
    fn registrable_table() {
        for (host, want) in [
            ("www.example.co.uk", Some("example.co.uk")),
            ("example.com", Some("example.com")),
            ("a.b.example.com", Some("example.com")),
            ("a.github.io", Some("a.github.io")),
            ("github.io", None),
            ("co.uk", None),
            ("foo.bar.ck", Some("foo.bar.ck")), // *.ck
            ("www.ck", Some("www.ck")),         // !www.ck
            ("a.www.ck", Some("www.ck")),
            ("localhost", None),
            ("127.0.0.1", None),
            ("[::1]", None),
            ("https://Img.Example.COM./x", Some("example.com")),
            ("xn--85x722f.xn--55qx5d.cn", Some("xn--85x722f.xn--55qx5d.cn")), // 食狮.公司.cn
        ] {
            assert_eq!(registrable(host).as_deref(), want, "{host}");
        }
    }

    #[test]
    fn exception_beats_longer_rule() {
        let set = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect();
        // `*.www.ck` would make b.www.ck a suffix; the exception `!www.ck` still wins, as the list's algorithm says
        let r = super::Rules {
            plain: set(&[]),
            wild: set(&["ck", "www.ck"]),
            except: set(&["www.ck"]),
        };
        assert_eq!(super::suffix_labels(&["b", "www", "ck"], &r), 1);
        assert_eq!(super::suffix_labels(&["a", "foo", "ck"], &r), 2);
        assert_eq!(super::suffix_labels(&["example", "zz"], &r), 1);
    }

    #[test]
    fn same_site_by_address() {
        assert!(same_site("https://a.github.io/x", "https://a.github.io/y"));
        assert!(!same_site("https://a.github.io/x", "https://b.github.io/x"));
        assert!(same_site("http://127.0.0.1:8080/a", "http://127.0.0.1:9090/b"));
        assert!(!same_site("", ""));
    }
}

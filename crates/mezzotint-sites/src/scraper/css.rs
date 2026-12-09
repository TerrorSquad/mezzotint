//! A selector as cheerio reads it, turned into one the `selectors` crate reads the same way.
//!
//! cheerio's parser (css-what) is far looser than CSS: a name is any run of characters that aren't syntax, and
//! its first character may be almost anything, so "a..b" is the tag a with the class ".b", and "src/a/b.ts"
//! three tags and a class. The `selectors` crate refuses those. So the selector is read here with css-what's own rules
//! (lib/commonjs/parse.js, 6.2.2), and each name is written back escaped, which any CSS parser reads as that
//! exact name. What css-what refuses is an error here too. css-select's `[a!=b]` is written as `:not()`.
//! cheerio-select's positional `:first`, `:last` and `:eq(n)` split a selector into parts that `html.rs` runs one
//! after another, as cheerio-select does. css-select's other extras are
//! `UNSUPPORTED`: cheerio would match, this says it can't.

use std::sync::LazyLock;

use regex::Regex;

/// css-what's `reName`. JS reads it in UTF-16 units, where `[\u00b0-\uFFFF]` takes both halves of any
/// astral character, so here the class runs to the last code point.
static NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[^\\#]?(?:\\(?:[0-9a-f]{1,6}[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]?|[^\n\r\u{2028}\u{2029}])|[0-9A-Za-z_\-\u{B0}-\u{10FFFF}])+")
        .expect("a fixed pattern")
});

/// css-what's `unescapeCSS`.
fn unescape(s: &str) -> String {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\(?:([0-9a-fA-F]{1,6})[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}]?|((?s:.)))")
            .expect("a fixed pattern")
    });
    ESCAPE
        .replace_all(s, |c: &regex::Captures<'_>| match c.get(1) {
            // ponytail: a code point JS would turn into a lone surrogate or truncate reads as U+FFFD
            Some(hex) => u32::from_str_radix(hex.as_str(), 16)
                .ok()
                .and_then(char::from_u32)
                .unwrap_or('\u{FFFD}')
                .to_string(),
            None => c[2].to_string(),
        })
        .into_owned()
}

/// A name written so any CSS parser reads exactly it.
fn ident(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphabetic() || c == '_' || (c as u32) >= 0x80 {
            out.push(c);
        } else {
            out.push_str(&format!("\\{:x} ", c as u32));
        }
    }
    out
}

/// A value written as a quoted CSS string.
fn string(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        if c == '"' || c == '\\' || (c as u32) < 0x20 || c == '\u{7f}' {
            out.push_str(&format!("\\{:x} ", c as u32));
        } else {
            out.push(c);
        }
    }
    out.push('"');
    out
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')
}

#[derive(Clone, Copy, PartialEq)]
enum Token {
    Descendant,
    Child,
    Sibling,
    Adjacent,
    Other,
}

struct Reader<'a> {
    s: &'a str,
    i: usize,
    /// inside `:not()`, `:has()` and the like, where a filter isn't one that splits the selector
    depth: usize,
    /// something cheerio reads but this doesn't: an error once the whole selector reads (a syntax error
    /// later on is still JS's error)
    unsupported: bool,
}

const BAD: &str = "not a selector";
/// What cheerio reads but this doesn't.
pub(super) const UNSUPPORTED: &str = "not supported";

/// css-select's and cheerio-select's pseudo-classes this doesn't have (cheerio-select's `:first`, `:last`
/// and `:eq` only where they split a selector, not inside `:not()` or `:has()`).
const UNSUPPORTED_PSEUDOS: [&str; 34] = [
    "contains",
    "icontains",
    "scope",
    "hover",
    "visited",
    "active",
    "any-link",
    "link",
    "disabled",
    "enabled",
    "checked",
    "required",
    "optional",
    "selected",
    "checkbox",
    "file",
    "password",
    "radio",
    "reset",
    "image",
    "submit",
    "parent",
    "header",
    "button",
    "input",
    "text",
    "first",
    "last",
    "eq",
    "nth",
    "gt",
    "lt",
    "even",
    "odd",
];

/// Where in a selector cheerio-select picks by position from what the part before it matched.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Filter {
    First,
    Last,
    /// `:eq(n)`: JS's `parseInt(n, 10)`, None for NaN (it matches nothing).
    Eq(Option<f64>),
}

/// The selector between two filters. `scoped`: it has a combinator, so its leftmost part must be the element
/// the filter picked (cheerio-select's `rootFunc`), and `css` starts with `:scope` for that; otherwise it only
/// narrows the picked element down. The first part of a group is searched for over the whole page.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Part {
    pub css: String,
    pub scoped: bool,
}

/// One comma-separated selector: parts with a filter between each two (plain ones have one part, no filter).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Group {
    pub parts: Vec<Part>,
    pub filters: Vec<Filter>,
}

/// Stands for a filter in the selector text while it is read: `ident` and `string` escape every control
/// character, so it can't come from the selector itself.
const MARK: char = '\u{1}';

/// JS's `parseInt(s, 10)`, NaN as None.
fn parse_int(s: &str) -> Option<f64> {
    let s = s.trim_start_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}');
    let (minus, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let end = digits.bytes().take_while(u8::is_ascii_digit).count();
    let n: f64 = digits[..end].parse().ok()?;
    Some(if minus { -n } else { n })
}

impl Reader<'_> {
    fn at(&self, k: usize) -> Option<u8> {
        self.s.as_bytes().get(self.i + k).copied()
    }

    fn strip(&mut self, offset: usize) {
        self.i += offset;
        while self.at(0).is_some_and(is_space) {
            self.i += 1;
        }
    }

    fn name(&mut self, offset: usize) -> Result<String, String> {
        let rest = self.s.get(self.i + offset..).ok_or(BAD)?;
        let m = NAME.find(rest).ok_or(BAD)?;
        self.i += offset + m.end();
        Ok(unescape(m.as_str()))
    }

    fn escaped(&self, pos: usize) -> bool {
        self.s.as_bytes()[..pos]
            .iter()
            .rev()
            .take_while(|&&b| b == b'\\')
            .count()
            % 2
            == 1
    }

    /// `(...)` with nested parentheses, as css-what reads a pseudo's argument.
    fn parenthesised(&mut self) -> Result<String, String> {
        self.i += 1;
        let start = self.i;
        let mut depth = 1;
        let b = self.s.as_bytes();
        while depth > 0 && self.i < b.len() {
            if b[self.i] == b'(' && !self.escaped(self.i) {
                depth += 1;
            } else if b[self.i] == b')' && !self.escaped(self.i) {
                depth -= 1;
            }
            self.i += 1;
        }
        if depth > 0 {
            return Err(BAD.into());
        }
        Ok(unescape(&self.s[start..self.i - 1]))
    }

    /// css-what's `parseSelector`: a comma-separated list, each written for the `selectors` crate. A part
    /// css-select accepts but never matches (it ends on a combinator, or starts with one outside `:has`) is
    /// left out.
    fn list(&mut self, relative: bool) -> Result<Vec<Group>, String> {
        let mut out = Vec::new();
        let mut css = String::new();
        let mut tokens: Vec<Token> = Vec::new();
        // the filters met in this group, and whether each part between them has a combinator
        let mut filters: Vec<Filter> = Vec::new();
        let mut traversal: Vec<bool> = vec![false];
        let finish = |css: &mut String,
                      tokens: &mut Vec<Token>,
                      filters: &mut Vec<Filter>,
                      traversal: &mut Vec<bool>,
                      out: &mut Vec<Group>| {
            if tokens.last() == Some(&Token::Descendant) {
                tokens.pop();
                css.truncate(css.trim_end().len());
            }
            if tokens.is_empty() {
                return Err(BAD.to_string());
            }
            // css-select reads a trailing combinator as one before `*` ("#g >" is "#g > *"), and a leading
            // one (outside :has) as relative to the document, where it never matches
            if tokens.last() != Some(&Token::Other) {
                css.push('*');
            }
            if tokens[0] == Token::Other || relative {
                let n = filters.len();
                let parts = css
                    .split(MARK)
                    .zip(traversal.iter())
                    .enumerate()
                    .map(|(i, (text, &scoped))| {
                        let mut text = text.to_string();
                        // a part before a filter that ends on a combinator is one before `*`, as above
                        if i < n && (text.ends_with(' ') || text.ends_with(['>', '~', '+'])) {
                            text.push('*');
                        }
                        let scoped = i > 0 && scoped && !text.trim().is_empty();
                        Part {
                            css: if scoped { format!(":scope{text}") } else { text },
                            scoped,
                        }
                    })
                    .collect();
                out.push(Group {
                    parts,
                    filters: std::mem::take(filters),
                });
            }
            css.clear();
            tokens.clear();
            filters.clear();
            *traversal = vec![false];
            Ok(())
        };
        self.strip(0);
        if self.i == self.s.len() {
            return Ok(out);
        }
        while let Some(c) = self.at(0) {
            match c {
                b' ' | b'\t' | b'\n' | b'\x0c' | b'\r' => {
                    if tokens.first() != Some(&Token::Descendant) {
                        if tokens.last().is_some_and(|t| *t != Token::Other) {
                            return Err(BAD.into());
                        }
                        tokens.push(Token::Descendant);
                        css.push(' ');
                        *traversal.last_mut().expect("one part at least") = true;
                    }
                    self.strip(1);
                }
                b'>' | b'~' | b'+' | b'<' => {
                    // `<` is css-select's parent combinator, read as one so what follows still reads
                    self.unsupported |= c == b'<';
                    let (t, text) = match c {
                        b'>' | b'<' => (Token::Child, " > "),
                        b'~' => (Token::Sibling, " ~ "),
                        _ => (Token::Adjacent, " + "),
                    };
                    if tokens.last() == Some(&Token::Descendant) {
                        tokens.pop();
                        css.truncate(css.trim_end().len());
                    } else if tokens.last().is_some_and(|t| *t != Token::Other) {
                        return Err(BAD.into());
                    }
                    tokens.push(t);
                    css.push_str(text);
                    *traversal.last_mut().expect("one part at least") = true;
                    self.strip(1);
                }
                b'.' => {
                    let n = self.name(1)?;
                    tokens.push(Token::Other);
                    css.push('.');
                    css.push_str(&ident(&n));
                }
                b'#' => {
                    let n = self.name(1)?;
                    tokens.push(Token::Other);
                    css.push('#');
                    css.push_str(&ident(&n));
                }
                b'[' => {
                    css.push_str(&self.attribute()?);
                    tokens.push(Token::Other);
                }
                b':' => {
                    if self.at(1) == Some(b':') {
                        // pseudo-elements: css-select has none
                        return Err(BAD.into());
                    }
                    let name = self.name(1)?.to_lowercase();
                    let open = self.at(0) == Some(b'(');
                    if self.depth == 0 && matches!(name.as_str(), "first" | "last" | "eq") {
                        let data = if open { Some(self.parenthesised()?) } else { None };
                        filters.push(match name.as_str() {
                            "first" => Filter::First,
                            "last" => Filter::Last,
                            _ => Filter::Eq(data.as_deref().and_then(parse_int)),
                        });
                        css.push(MARK);
                        traversal.push(false);
                    } else if UNSUPPORTED_PSEUDOS.contains(&name.as_str()) {
                        self.unsupported = true;
                        if open {
                            self.parenthesised()?;
                        }
                    } else {
                        css.push_str(&self.pseudo(&name)?);
                    }
                    tokens.push(Token::Other);
                }
                b',' => {
                    finish(&mut css, &mut tokens, &mut filters, &mut traversal, &mut out)?;
                    self.strip(1);
                }
                b'|' => return Err(BAD.into()), // namespaces: css-select refuses them
                _ => {
                    if self.s[self.i..].starts_with("/*") {
                        let end = self.s[self.i + 2..].find("*/").ok_or(BAD)?;
                        self.i += 2 + end + 2;
                        if tokens.is_empty() {
                            self.strip(0);
                        }
                        continue;
                    }
                    let name = if c == b'*' {
                        self.i += 1;
                        "*".to_string()
                    } else if NAME.is_match(&self.s[self.i..]) {
                        self.name(0)?
                    } else {
                        break;
                    };
                    if self.at(0) == Some(b'|') {
                        return Err(BAD.into()); // namespaced tags: css-select refuses them
                    }
                    let tag = if name == "*" {
                        "*".to_string()
                    } else {
                        ident(&name.to_lowercase())
                    };
                    // css-select takes a compound's parts in any order ("./x/**/*.json" is a class, then
                    // `*`); CSS wants the tag first, so a later one goes inside :is()
                    if tokens.last() == Some(&Token::Other) {
                        css.push_str(&format!(":is({tag})"));
                    } else {
                        css.push_str(&tag);
                    }
                    tokens.push(Token::Other);
                }
            }
        }
        finish(&mut css, &mut tokens, &mut filters, &mut traversal, &mut out)?;
        Ok(out)
    }

    fn attribute(&mut self) -> Result<String, String> {
        self.strip(1);
        if self.at(0) == Some(b'|') || self.s[self.i..].starts_with("*|") {
            return Err(BAD.into());
        }
        let name = self.name(0)?;
        if self.at(0) == Some(b'|') && self.at(1) != Some(b'=') {
            return Err(BAD.into());
        }
        self.strip(0);
        let op = match self.at(0) {
            Some(b'~') => Some("~="),
            Some(b'^') => Some("^="),
            Some(b'$') => Some("$="),
            Some(b'*') => Some("*="),
            Some(b'|') => Some("|="),
            Some(b'!') => Some("!="), // css-select's: not equal (or missing)
            _ => None,
        };
        let op = match op {
            Some(op) => {
                if self.at(1) != Some(b'=') {
                    return Err(BAD.into());
                }
                self.strip(2);
                Some(op)
            }
            None if self.at(0) == Some(b'=') => {
                self.strip(1);
                Some("=")
            }
            None => None,
        };
        let name = ident(&name.to_lowercase());
        let mut out = format!("[{name}");
        let mut not = false;
        if let Some(op) = op {
            let value = match self.at(0) {
                Some(q @ (b'"' | b'\'')) => {
                    let b = self.s.as_bytes();
                    let mut end = self.i + 1;
                    while end < b.len() && (b[end] != q || self.escaped(end)) {
                        end += 1;
                    }
                    if b.get(end) != Some(&q) {
                        return Err(BAD.into());
                    }
                    let v = unescape(&self.s[self.i + 1..end]);
                    self.i = end + 1;
                    v
                }
                _ => {
                    let start = self.i;
                    let b = self.s.as_bytes();
                    while self.i < b.len() && ((!is_space(b[self.i]) && b[self.i] != b']') || self.escaped(self.i)) {
                        self.i += 1;
                    }
                    unescape(&self.s[start..self.i])
                }
            };
            self.strip(0);
            if op == "!=" {
                if value.is_empty() {
                    // css-select: the attribute is there and isn't empty
                    out = format!("[{name}]:not([{name}");
                }
                not = true;
            }
            out.push_str(if not { "=" } else { op });
            out.push_str(&string(&value));
            match self.at(0).map(|c| c | 0x20) {
                Some(b's') => {
                    out.push_str(" s");
                    self.strip(1);
                }
                Some(b'i') => {
                    out.push_str(" i");
                    self.strip(1);
                }
                _ => {}
            }
        }
        if self.at(0) != Some(b']') {
            return Err(BAD.into());
        }
        self.i += 1;
        out.push(']');
        Ok(if not && out.starts_with(&format!("[{name}]:not(")) {
            out + ")"
        } else if not {
            format!(":not({out})")
        } else {
            out
        })
    }

    fn pseudo(&mut self, name: &str) -> Result<String, String> {
        const PLAIN: [&str; 8] = [
            "first-child",
            "last-child",
            "only-child",
            "first-of-type",
            "last-of-type",
            "only-of-type",
            "empty",
            "root",
        ];
        const NTH: [&str; 4] = ["nth-child", "nth-last-child", "nth-of-type", "nth-last-of-type"];
        let open = self.at(0) == Some(b'(');
        if !open {
            return if PLAIN.contains(&name) {
                Ok(format!(":{name}"))
            } else {
                Err(BAD.into())
            };
        }
        match name {
            "has" | "not" | "matches" | "is" | "where" => {
                if matches!(self.at(1), Some(b'"' | b'\'')) {
                    return Err(BAD.into());
                }
                self.i += 1;
                self.depth += 1;
                let inner = self.list(name == "has")?;
                self.depth -= 1;
                // no filter splits a selector in here, so each is one part
                let inner: Vec<String> = inner
                    .into_iter()
                    .map(|g| g.parts.into_iter().map(|p| p.css).collect())
                    .collect();
                if self.at(0) != Some(b')') {
                    return Err(BAD.into());
                }
                self.i += 1;
                let name = if name == "matches" { "is" } else { name };
                if inner.is_empty() {
                    // css-select: a list that never matches; `:not` of it matches everything
                    return Ok(if name == "not" { ":is(*)" } else { ":not(*)" }.to_string());
                }
                Ok(format!(":{name}({})", inner.join(", ")))
            }
            n if NTH.contains(&n) => Ok(format!(":{n}({})", self.parenthesised()?)),
            _ => Err(BAD.into()),
        }
    }
}

/// cheerio's reading of `selector`, written for the `selectors` crate. Empty: css-select matches nothing (an
/// empty list, or only parts that never match). Err: css-select throws (`BAD`), or this can't
/// (`UNSUPPORTED`).
pub(super) fn translate(selector: &str) -> Result<Vec<Group>, String> {
    let mut r = Reader {
        s: selector,
        i: 0,
        depth: 0,
        unsupported: false,
    };
    let list = r.list(false)?;
    if r.i < selector.len() {
        return Err(BAD.into());
    }
    if r.unsupported {
        return Err(UNSUPPORTED.into());
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::{Filter, Part, translate};

    /// A selector without filters, as one string.
    fn plain(s: &str) -> Option<String> {
        let groups = translate(s).unwrap();
        assert!(groups.iter().all(|g| g.filters.is_empty()));
        let css: Vec<String> = groups.into_iter().map(|mut g| g.parts.remove(0).css).collect();
        (!css.is_empty()).then(|| css.join(", "))
    }

    #[test]
    fn reads_names_as_css_what_does() {
        assert_eq!(plain("a..b").as_deref(), Some(r"a.\2e b"));
        assert_eq!(plain("#1").as_deref(), Some(r"#\31 "));
        assert_eq!(plain(" "), None);
        assert_eq!(plain("a > ").as_deref(), Some("a > *"));
        assert_eq!(plain("> a"), None);
        assert_eq!(plain("[a!=b]").as_deref(), Some(r#":not([a="b"])"#));
        assert_eq!(plain("[a!='']").as_deref(), Some(r#"[a]:not([a=""])"#));
        assert_eq!(plain("#g:not(> ul)").as_deref(), Some("#g:is(*)"));
        assert_eq!(plain("./x/**/*.json").as_deref(), Some(r".\2f x:is(*).json"));
        assert!(translate("trailing.").is_err());
        assert!(translate("a:b").is_err());
        assert!(translate("{x}").is_err());
        assert_eq!(translate(":contains(x)"), Err(super::UNSUPPORTED.into()));
        assert_eq!(translate("ul < div"), Err(super::UNSUPPORTED.into()));
        assert_eq!(translate(":contains(x):foo"), Err(super::BAD.into()));
        assert_eq!(translate("*|li"), Err(super::BAD.into()));
        assert_eq!(
            plain("div#g > img[alt^='x' i], li:nth-child(2n+1)").as_deref(),
            Some(r#"div#g > img[alt^="x" i], li:nth-child(2n+1)"#)
        );
    }

    #[test]
    fn positionals_split_the_selector() {
        let g = translate("ul:first > li:eq( 2x), p:last.x, li:eq").unwrap();
        let css = |g: &super::Group| g.parts.iter().map(|p| (p.css.clone(), p.scoped)).collect::<Vec<_>>();
        assert_eq!(
            css(&g[0]),
            [("ul".into(), false), (":scope > li".into(), true), ("".into(), false)]
        );
        assert_eq!(g[0].filters, [Filter::First, Filter::Eq(Some(2.0))]);
        assert_eq!(css(&g[1]), [("p".into(), false), (".x".into(), false)]);
        assert_eq!(g[2].filters, [Filter::Eq(None)]);
        assert_eq!(
            translate("ul > :first").unwrap()[0].parts[0],
            Part {
                css: "ul > *".into(),
                scoped: false
            }
        );
        assert_eq!(translate(":not(li:first)"), Err(super::UNSUPPORTED.into()));
    }
}

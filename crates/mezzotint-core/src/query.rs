//! One search query for every grid: its terms, the parser of its text and its canonical text. The text is the one
//! source of truth: the filter bar edits clauses through `Query::set` and writes `to_string()` back into the box.
//! Pure: no disk, no clock. AND of every clause, `-` negates one; no OR, no parentheses (a smart folder's Match any
//! joins its clauses by OR, `query_sql::galleries_sql_any`).

use crate::labels::{Colour, MAX_RATING};
use crate::ports::port_util::site_of;
use std::fmt::{self, Write as _};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Lt,
    Le,
    Eq,
    Ge,
    Gt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Portrait,
    Landscape,
    Square,
    Panorama,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    /// Folded (Unicode lower case); a quoted phrase is one word. Matches a gallery's title, tags, sources or note.
    Word(String),
    /// A registrable domain (`site_of` of `https://<value>/`), so `www.example.org` is `example.org`.
    Site(String),
    Width(Cmp, u32),
    Height(Cmp, u32),
    /// Bytes as stored, from `500kb`, `2mb`, `1.5gb` (1024-based, as `size_label` shows them), at most `i64::MAX`.
    Size(Cmp, u64),
    /// Pictures in the gallery.
    Count(Cmp, u32),
    /// A lower-case extension (`jpeg` is `jpg`), or `video` for every video extension `is_video` knows.
    Type(String),
    /// `added>=2026-11-01`: a local calendar date.
    Added(Cmp, jiff::civil::Date),
    /// `added:7d` / `added:2w`: in the last N days.
    AddedWithin(u32),
    Starred,
    /// `starred:yes`: the gallery's own star (`labels.json`), on every grid.
    GalleryStarred,
    Shape(Shape),
    /// A tag as `organise::clean_tag` leaves it: the picture's own tags or its gallery's.
    Tag(String),
    /// Folded (Unicode lower case), never empty: inside the gallery's note.
    Note(String),
    /// 0 (unrated) to `MAX_RATING`: the gallery's own rating on Galleries, the picture's own on a picture grid.
    Rating(Cmp, u8),
    /// The gallery's colour label, on every grid.
    Label(Colour),
    /// On Galleries a gallery never opened, on a picture grid a picture never shown in the viewer.
    Unseen,
    /// The gallery has a non-empty note.
    HasNote,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clause {
    pub not: bool,
    pub term: Term,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Query {
    pub clauses: Vec<Clause>,
}

/// What a filter bar chip edits: every clause of one field at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Word,
    Site,
    Width,
    Height,
    Size,
    Count,
    Type,
    Added,
    Starred,
    GalleryStarred,
    Shape,
    Tag,
    Note,
    Rating,
    Label,
    Unseen,
    HasNote,
}

/// Positions are byte offsets into the text (the UI converts them to characters): the field's name for `Reserved` /
/// `Unknown`, its value for `BadValue`, the opening quote for `Unclosed`. The text itself is never in an error.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ParseError {
    #[error("{field}: isn't searchable yet")]
    Reserved { field: String, at: usize },
    /// A near miss of a field name (`sitee:`), with the name it is closest to. A name far from every field is a
    /// plain word instead (`Re:Zero`).
    #[error("there's no {field}: field, did you mean {suggestion}:?")]
    Unknown {
        field: String,
        at: usize,
        suggestion: &'static str,
    },
    #[error("{field}: can't use that value")]
    BadValue { field: String, at: usize },
    #[error("a quote isn't closed")]
    Unclosed { at: usize },
    #[error("the search is too long")]
    TooLong,
}

/// In characters.
pub const MAX_QUERY: usize = 500;
pub const MAX_CLAUSES: usize = 32;
/// Fields a later milestone fills in: parsed as `Reserved`. None now.
pub const RESERVED: &[&str] = &[];

/// One row per field: name, the forms it takes, an example and a plain sentence. The parser reads it, and Help's
/// syntax table is generated from it.
pub struct FieldDoc {
    pub name: &'static str,
    pub forms: &'static str,
    pub example: &'static str,
    pub meaning: &'static str,
}

pub static FIELDS: &[FieldDoc] = &[
    FieldDoc {
        name: "",
        forms: "word, \"two words\"",
        example: "\"blue hour\"",
        meaning: "A gallery whose title, tags, sources or note contain it, in any case.",
    },
    FieldDoc {
        name: "site",
        forms: "site:example.org",
        example: "site:www.example.org",
        meaning: "From that site; www. and other sub-domains count as the same site.",
    },
    FieldDoc {
        name: "width",
        forms: "w>N, width<=N (also <, =, >=)",
        example: "w>=2000",
        meaning: "Pictures that many pixels wide.",
    },
    FieldDoc {
        name: "height",
        forms: "h>N, height<=N (also <, =, >=)",
        example: "h<800",
        meaning: "Pictures that many pixels tall.",
    },
    FieldDoc {
        name: "size",
        forms: "size>500kb, size<2mb, size>=1.5gb",
        example: "size>2mb",
        meaning: "Size on disk, 1024-based as Mezzotint shows sizes.",
    },
    FieldDoc {
        name: "count",
        forms: "count>N, count<=N (also <, =, >=)",
        example: "count>=100",
        meaning: "Galleries with that many pictures.",
    },
    FieldDoc {
        name: "type",
        forms: "type:png, type:jxl, type:video",
        example: "type:jpeg",
        meaning: "Pictures of that file type; video means every video.",
    },
    FieldDoc {
        name: "added",
        forms: "added>=2026-11-01, added:7d, added:2w",
        example: "added:2w",
        meaning: "Saved in the library on or around that date, or in the last days or weeks.",
    },
    // first of the two `starred` rows: a value `starred:` can't take names its valued form
    FieldDoc {
        name: "starred",
        forms: "starred:yes",
        example: "starred:yes",
        meaning: "Starred galleries; in a gallery or on Starred, the pictures of starred galleries.",
    },
    FieldDoc {
        name: "starred",
        forms: "starred",
        example: "starred",
        meaning: "Starred pictures.",
    },
    FieldDoc {
        name: "shape",
        forms: "shape:portrait, shape:landscape, shape:square, shape:panorama",
        example: "shape:portrait",
        meaning: "Taller, wider, square within 10 %, or at least twice as wide as tall (or tall as wide).",
    },
    FieldDoc {
        name: "tag",
        forms: "tag:cats, tag:\"red car\"",
        example: "tag:cats",
        meaning: "Tagged so, in any case: a picture or its gallery; on Galleries, the gallery or a picture in it.",
    },
    FieldDoc {
        name: "note",
        forms: "note:summer, note:\"two words\"",
        example: "note:summer",
        meaning: "A gallery whose note contains it, in any case.",
    },
    FieldDoc {
        name: "rating",
        forms: "rating:3, rating>=4, rating:>=4, rating:0 (unrated)",
        example: "rating>=4",
        meaning: "Rated so: on Galleries the gallery's own rating, on a picture grid the picture's own.",
    },
    FieldDoc {
        name: "label",
        forms: "label:red, orange, yellow, green, blue, purple, grey",
        example: "label:red",
        meaning: "The gallery's colour label, on every grid.",
    },
    FieldDoc {
        name: "unseen",
        forms: "unseen",
        example: "unseen",
        meaning: "On Galleries a gallery never opened, on a picture grid a picture never shown in the viewer.",
    },
    FieldDoc {
        name: "has",
        forms: "has:note",
        example: "has:note",
        meaning: "The gallery has a note.",
    },
];

/// Every field name the parser accepts (ASCII, any case), aliases included.
const NAMES: &[(&str, Field)] = &[
    ("site", Field::Site),
    ("w", Field::Width),
    ("width", Field::Width),
    ("h", Field::Height),
    ("height", Field::Height),
    ("size", Field::Size),
    ("count", Field::Count),
    ("type", Field::Type),
    ("added", Field::Added),
    ("starred", Field::Starred),
    ("shape", Field::Shape),
    ("tag", Field::Tag),
    ("note", Field::Note),
    ("rating", Field::Rating),
    ("label", Field::Label),
    ("unseen", Field::Unseen),
    ("has", Field::HasNote),
];

/// What a `BadValue` on `field` (as typed, an alias too) asks for, with its `FIELDS` example: "Width needs a
/// number, for example w>=2000". None for a name that isn't a field.
#[must_use]
pub fn value_hint(field: &str) -> Option<String> {
    let lower = field.to_ascii_lowercase();
    let f = NAMES.iter().find(|(n, _)| *n == lower)?.1;
    let doc = FIELDS
        .iter()
        .find(|d| NAMES.iter().any(|(n, g)| *n == d.name && *g == f))?;
    let needs = match f {
        Field::Width | Field::Height | Field::Count | Field::Rating => "a number",
        Field::Size => "a size",
        Field::Added => "a date or an age",
        Field::Type => "a file type",
        Field::Shape => "a shape",
        Field::Label => "a colour",
        Field::Site => "a site's address",
        _ => "another value",
    };
    let mut name = doc.name.to_string();
    if let Some(first) = name.get(..1) {
        name.replace_range(..1, &first.to_uppercase());
    }
    Some(format!("{name} needs {needs}, for example {}", doc.example))
}

/// The longest term an error line quotes, in characters; a longer one ends in `…`.
const TERM_SHOWN: usize = 30;

/// The clause of `text` that `e` is about, as typed (`w>`, `sitee:x`, `"open`), cut to `TERM_SHOWN` characters: what
/// an error line names, so the owner finds it in the box without counting characters. None for `TooLong`.
#[must_use]
pub fn error_term(text: &str, e: &ParseError) -> Option<String> {
    let at = match e {
        ParseError::Reserved { at, .. }
        | ParseError::Unknown { at, .. }
        | ParseError::BadValue { at, .. }
        | ParseError::Unclosed { at } => *at,
        ParseError::TooLong => return None,
    };
    let before = text.get(..at)?;
    // a field name has no space in it, so the clause starts after the last space before the error
    let start = before
        .rfind(char::is_whitespace)
        .map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let rest = &text[at..];
    let len = if rest.starts_with('"') {
        // a quoted value runs to its closing quote (none: to the end, as an unclosed quote does)
        let mut escaped = false;
        rest.char_indices()
            .skip(1)
            .find(|&(_, c)| {
                let close = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                close
            })
            .map_or(rest.len(), |(i, _)| i + 1)
    } else {
        rest.find(char::is_whitespace).unwrap_or(rest.len())
    };
    let term = &text[start..at + len];
    let mut shown: String = term.chars().take(TERM_SHOWN).collect();
    if term.chars().count() > TERM_SHOWN {
        shown.push('…');
    }
    Some(shown)
}

/// What the line under a search box says about `e` in `text`: the term it is about, then what is wrong in plain
/// words (a value a field can't take says what it takes, by its `FIELDS` example).
#[must_use]
pub fn error_message(text: &str, e: &ParseError) -> String {
    let words = match e {
        ParseError::BadValue { field, .. } => value_hint(field).unwrap_or_else(|| e.to_string()),
        e => e.to_string(),
    };
    let mut words = words;
    if let Some(first) = words.get(..1) {
        words.replace_range(..1, &first.to_uppercase());
    }
    match error_term(text, e) {
        Some(term) => format!("In \u{201c}{term}\u{201d}: {words}"),
        None => words,
    }
}

/// Square within this many tenths either way (ratio 0.9-1.1).
const SQUARE_TENTHS: u64 = 1;
/// Panorama at this ratio or wider (or taller).
const PANORAMA: u64 = 2;

const KIB: u64 = 1024;
const SIZE_UNITS: &[(&str, u64)] = &[("gb", KIB * KIB * KIB), ("mb", KIB * KIB), ("kb", KIB), ("b", 1)];

/// The shape of a picture: square within 10 % (ratio 0.9-1.1); panorama at 2:1 or wider (ratio >= 2 or <= 0.5);
/// otherwise landscape (wider) or portrait (taller).
#[must_use]
pub fn shape_of(width: u32, height: u32) -> Option<Shape> {
    if width == 0 || height == 0 {
        return None;
    }
    // integers, so 1100x1000 is square exactly rather than by float luck
    let (w, h) = (u64::from(width), u64::from(height));
    Some(if w >= PANORAMA * h || h >= PANORAMA * w {
        Shape::Panorama
    } else if 10 * w <= (10 + SQUARE_TENTHS) * h && 10 * w >= (10 - SQUARE_TENTHS) * h {
        Shape::Square
    } else if w > h {
        Shape::Landscape
    } else {
        Shape::Portrait
    })
}

/// Reads a search's text.
///
/// # Errors
///
/// `TooLong` past `MAX_QUERY` characters or `MAX_CLAUSES` clauses; otherwise the first clause that doesn't parse.
pub fn parse(text: &str) -> Result<Query, ParseError> {
    if text.chars().count() > MAX_QUERY {
        return Err(ParseError::TooLong);
    }
    let mut clauses = Vec::new();
    let mut rest = text.char_indices().peekable();
    loop {
        while rest.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        let Some(&(start, _)) = rest.peek() else { break };
        if clauses.len() == MAX_CLAUSES {
            return Err(ParseError::TooLong);
        }
        let not = text[start..].starts_with('-') && text[start + 1..].starts_with(|c: char| !c.is_whitespace());
        if not {
            rest.next();
        }
        let at = if not { start + 1 } else { start };
        // `tag:"red car"`: a quoted value after a text field's name
        let quoted_field = [("tag:\"", Field::Tag), ("note:\"", Field::Note)]
            .into_iter()
            .find(|(p, _)| text.get(at..at + p.len()).is_some_and(|t| t.eq_ignore_ascii_case(p)));
        let term = if text[at..].starts_with('"') {
            rest.next();
            Term::Word(quoted(&mut rest, at)?.to_lowercase())
        } else if let Some((prefix, field)) = quoted_field {
            let name_len = prefix.len() - 2;
            for _ in 0..prefix.len() {
                rest.next();
            }
            let value = quoted(&mut rest, at + name_len + 1)?;
            text_term(field, &value).ok_or_else(|| ParseError::BadValue {
                field: text[at..at + name_len].to_ascii_lowercase(),
                at: at + name_len + 1,
            })?
        } else {
            let mut end = at;
            while let Some((i, c)) = rest.next_if(|(_, c)| !c.is_whitespace()) {
                end = i + c.len_utf8();
            }
            bare(&text[at..end], at)?
        };
        clauses.push(Clause { not, term });
    }
    Ok(Query { clauses })
}

/// The rest of a quoted string, its opening quote (at `at`) already read: `\"` and `\\` escape.
fn quoted(rest: &mut std::iter::Peekable<std::str::CharIndices<'_>>, at: usize) -> Result<String, ParseError> {
    let mut word = String::new();
    loop {
        match rest.next() {
            None => return Err(ParseError::Unclosed { at }),
            Some((_, '"')) => return Ok(word),
            Some((_, '\\')) if rest.peek().is_some_and(|&(_, c)| c == '"' || c == '\\') => {
                word.push(rest.next().map_or('"', |(_, c)| c));
            }
            Some((_, c)) => word.push(c),
        }
    }
}

/// `tag:` and `note:` values, quoted or not: None when nothing is left to search for.
fn text_term(field: Field, value: &str) -> Option<Term> {
    match field {
        Field::Tag => crate::organise::clean_tag(value).map(Term::Tag),
        Field::Note => Some(value.to_lowercase()).filter(|n| !n.is_empty()).map(Term::Note),
        _ => None,
    }
}

/// One unquoted token (no `-`), `at` its position in the text.
fn bare(tok: &str, at: usize) -> Result<Term, ParseError> {
    let word = || Ok(Term::Word(tok.to_lowercase()));
    // a pasted address is a word, whatever colons it holds
    if tok.contains("://") {
        return word();
    }
    let name_len = tok.bytes().take_while(u8::is_ascii_alphabetic).count();
    let name = tok[..name_len].to_ascii_lowercase();
    let after = &tok[name_len..];
    let sep = [
        ("<=", Some(Cmp::Le)),
        (">=", Some(Cmp::Ge)),
        ("<", Some(Cmp::Lt)),
        (">", Some(Cmp::Gt)),
        ("=", Some(Cmp::Eq)),
        (":", None),
    ]
    .into_iter()
    .find(|(s, _)| after.starts_with(s));
    let Some((sep, op)) = sep.filter(|_| name_len > 0) else {
        return match name.as_str() {
            _ if name_len != tok.len() => word(),
            "starred" => Ok(Term::Starred),
            "unseen" => Ok(Term::Unseen),
            _ => word(),
        };
    };
    let value = &after[sep.len()..];
    let field = NAMES.iter().find(|(n, _)| *n == name).map(|&(_, f)| f);
    let Some(field) = field else {
        if RESERVED.contains(&name.as_str()) {
            return Err(ParseError::Reserved { field: name, at });
        }
        return match near_miss(&name) {
            Some(suggestion) => Err(ParseError::Unknown {
                field: name,
                at,
                suggestion,
            }),
            None => word(),
        };
    };
    let bad = || ParseError::BadValue {
        field: name.clone(),
        at: at + name_len + sep.len(),
    };
    // numbers read `:` as `=`
    let cmp = op.unwrap_or(Cmp::Eq);
    let term = match field {
        Field::Width => Term::Width(cmp, digits(value).ok_or_else(bad)?),
        Field::Height => Term::Height(cmp, digits(value).ok_or_else(bad)?),
        Field::Count => Term::Count(cmp, digits(value).ok_or_else(bad)?),
        Field::Size => Term::Size(cmp, size(value).ok_or_else(bad)?),
        Field::Added if op.is_some() => Term::Added(cmp, date(value).ok_or_else(bad)?),
        Field::Added => Term::AddedWithin(within(value).ok_or_else(bad)?),
        Field::Rating => {
            // `rating:>=4` as well as `rating>=4`
            let (cmp, value) = match op {
                Some(c) => (c, value),
                None => [
                    ("<=", Cmp::Le),
                    (">=", Cmp::Ge),
                    ("<", Cmp::Lt),
                    (">", Cmp::Gt),
                    ("=", Cmp::Eq),
                ]
                .into_iter()
                .find_map(|(s, c)| value.strip_prefix(s).map(|v| (c, v)))
                .unwrap_or((Cmp::Eq, value)),
            };
            let n: u8 = digits(value).filter(|n| *n <= MAX_RATING).ok_or_else(bad)?;
            Term::Rating(cmp, n)
        }
        _ if op.is_some() => return Err(bad()),
        Field::Label => Term::Label(colour(value).ok_or_else(bad)?),
        Field::HasNote if value.eq_ignore_ascii_case("note") => Term::HasNote,
        Field::Starred if value.eq_ignore_ascii_case("yes") => Term::GalleryStarred,
        Field::Site => Term::Site(site(value).ok_or_else(bad)?),
        Field::Type => Term::Type(file_type(value).ok_or_else(bad)?),
        Field::Shape => Term::Shape(shape(value).ok_or_else(bad)?),
        Field::Tag | Field::Note => text_term(field, value).ok_or_else(bad)?,
        Field::Starred | Field::GalleryStarred | Field::Word | Field::Unseen | Field::HasNote => return Err(bad()),
    };
    Ok(term)
}

/// The field name `name` is a typo of: within 2 edits of it, 1 for three-letter names, never a one-letter alias (or
/// "re" in `Re:Zero` would be a typo of `w`). None: `name` is no field at all, and its token is a word.
fn near_miss(name: &str) -> Option<&'static str> {
    NAMES
        .iter()
        .map(|(n, _)| *n)
        .chain(RESERVED.iter().copied())
        // `has` is one edit from everyday words (`was:`, `had:`, `hat:`): those stay words, as saved searches had them
        .filter(|&n| n != "has")
        .map(|n| (edits(name, n), n))
        .filter(|&(d, n)| d <= n.len().saturating_sub(2).min(2))
        .min_by_key(|&(d, _)| d)
        .map(|(_, n)| n)
}

/// Levenshtein distance between two ASCII names.
fn edits(a: &str, b: &str) -> usize {
    let b = b.as_bytes();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.bytes().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = (diag + usize::from(ca != cb)).min(up + 1).min(row[j] + 1);
            diag = up;
        }
    }
    row[b.len()]
}

fn digits<T: std::str::FromStr>(v: &str) -> Option<T> {
    // `parse` alone would take `+5`
    (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .then(|| v.parse().ok())
        .flatten()
}

/// `500kb`, `1.5gb`, `300` (bytes): rounded down to whole bytes.
fn size(v: &str) -> Option<u64> {
    let num_len = v.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
    let (num, unit) = v.split_at(num_len);
    let mult = if unit.is_empty() {
        1
    } else {
        SIZE_UNITS.iter().find(|(u, _)| unit.eq_ignore_ascii_case(u))?.1
    };
    let (int, frac) = num.split_once('.').unwrap_or((num, "0"));
    // nine places is finer than a byte of a gigabyte; longer is a typo
    if frac.len() > 9 {
        return None;
    }
    let int: u64 = digits(int)?;
    let frac_val: u64 = digits(frac)?;
    let scale = 10u128.pow(u32::try_from(frac.len()).ok()?);
    let bytes = u128::from(int) * u128::from(mult) + u128::from(frac_val) * u128::from(mult) / scale;
    // at most i64::MAX, so every size binds as an SQLite integer
    i64::try_from(bytes).ok().and_then(|b| u64::try_from(b).ok())
}

/// Strictly `YYYY-MM-DD`, so the canonical text is the only spelling.
fn date(v: &str) -> Option<jiff::civil::Date> {
    let bytes = v.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    // the dashes are ASCII, so these are character boundaries
    jiff::civil::Date::new(digits(&v[..4])?, digits(&v[5..7])?, digits(&v[8..])?).ok()
}

/// `7d` or `2w`, in days.
fn within(v: &str) -> Option<u32> {
    let (last, _) = v.char_indices().last()?;
    let (n, unit) = v.split_at(last);
    let n: u32 = digits(n)?;
    match unit.to_ascii_lowercase().as_str() {
        "d" => Some(n),
        "w" => n.checked_mul(7),
        _ => None,
    }
}

fn site(v: &str) -> Option<String> {
    // a fully qualified `example.org.` is `example.org`
    let v = v.strip_suffix('.').unwrap_or(v);
    if v.is_empty() {
        return None;
    }
    // the address parser ends the host at a `\` too, so `example.org.\x` leaves a host with its dot: trimmed here as
    // well, so the value prints back to text that reads as the same site (found by the `query_parse` fuzz target)
    site_of(&format!("https://{v}/"))
        .ok()
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty())
}

fn file_type(v: &str) -> Option<String> {
    let t = v.to_ascii_lowercase();
    if !(1..=10).contains(&t.len()) || !t.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(if t == "jpeg" { "jpg".into() } else { t })
}

fn colour(v: &str) -> Option<Colour> {
    COLOURS.iter().find(|(n, _)| v.eq_ignore_ascii_case(n)).map(|&(_, c)| c)
}

/// A colour label's word in the text, as `labels.json` writes it.
#[must_use]
pub fn colour_word(c: Colour) -> &'static str {
    COLOURS.iter().find(|(_, x)| *x == c).map_or("", |(n, _)| n)
}

/// Each colour label's word in the text (as `labels.json` writes it).
pub const COLOURS: &[(&str, Colour)] = &[
    ("red", Colour::Red),
    ("orange", Colour::Orange),
    ("yellow", Colour::Yellow),
    ("green", Colour::Green),
    ("blue", Colour::Blue),
    ("purple", Colour::Purple),
    ("grey", Colour::Grey),
];

fn shape(v: &str) -> Option<Shape> {
    [
        ("portrait", Shape::Portrait),
        ("landscape", Shape::Landscape),
        ("square", Shape::Square),
        ("panorama", Shape::Panorama),
    ]
    .into_iter()
    .find(|(n, _)| v.eq_ignore_ascii_case(n))
    .map(|(_, s)| s)
}

impl Term {
    #[must_use]
    pub fn field(&self) -> Field {
        match self {
            Term::Word(_) => Field::Word,
            Term::Site(_) => Field::Site,
            Term::Width(..) => Field::Width,
            Term::Height(..) => Field::Height,
            Term::Size(..) => Field::Size,
            Term::Count(..) => Field::Count,
            Term::Type(_) => Field::Type,
            Term::Added(..) | Term::AddedWithin(_) => Field::Added,
            Term::Starred => Field::Starred,
            Term::GalleryStarred => Field::GalleryStarred,
            Term::Shape(_) => Field::Shape,
            Term::Tag(_) => Field::Tag,
            Term::Note(_) => Field::Note,
            Term::Rating(..) => Field::Rating,
            Term::Label(_) => Field::Label,
            Term::Unseen => Field::Unseen,
            Term::HasNote => Field::HasNote,
        }
    }
}

impl Query {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }

    pub fn of(&self, field: Field) -> impl Iterator<Item = &Clause> {
        self.clauses.iter().filter(move |c| c.term.field() == field)
    }

    /// Replaces every clause of `field` with `clauses` (the filter bar), keeping the others in place. The new ones
    /// go where the field's first clause was, else at the end.
    pub fn set(&mut self, field: Field, clauses: Vec<Clause>) {
        let at = self.clauses.iter().position(|c| c.term.field() == field);
        self.clauses.retain(|c| c.term.field() != field);
        let at = at.unwrap_or(self.clauses.len());
        self.clauses.splice(at..at, clauses);
    }
}

/// A shape's word in the text: also what Debug would print, lower-cased.
fn shape_word(s: Shape) -> &'static str {
    match s {
        Shape::Portrait => "portrait",
        Shape::Landscape => "landscape",
        Shape::Square => "square",
        Shape::Panorama => "panorama",
    }
}

fn op(c: Cmp) -> &'static str {
    match c {
        Cmp::Lt => "<",
        Cmp::Le => "<=",
        Cmp::Eq => "=",
        Cmp::Ge => ">=",
        Cmp::Gt => ">",
    }
}

fn write_word(f: &mut fmt::Formatter<'_>, w: &str) -> fmt::Result {
    // bare only when reading it back bare gives the same word
    let plain = !w.starts_with(['"', '-'])
        && !w.contains(char::is_whitespace)
        && !w.is_empty()
        && bare(w, 0).as_ref() == Ok(&Term::Word(w.to_string()));
    if plain {
        return f.write_str(w);
    }
    write_quoted(f, w)
}

/// `name:value`, the value quoted unless reading it back bare gives the same term.
fn write_field(f: &mut fmt::Formatter<'_>, name: &str, field: Field, v: &str, term: &Term) -> fmt::Result {
    write!(f, "{name}:")?;
    // the whole token, as `write_word`: `tag:a://b` would read back as a word
    let plain = !v.starts_with('"')
        && !v.contains(char::is_whitespace)
        && text_term(field, v).as_ref() == Some(term)
        && bare(&format!("{name}:{v}"), 0).as_ref() == Ok(term);
    if plain { f.write_str(v) } else { write_quoted(f, v) }
}

fn write_quoted(f: &mut fmt::Formatter<'_>, w: &str) -> fmt::Result {
    f.write_str("\"")?;
    for c in w.chars() {
        if c == '"' || c == '\\' {
            f.write_str("\\")?;
        }
        f.write_char(c)?;
    }
    f.write_str("\"")
}

impl fmt::Display for Clause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.not {
            f.write_str("-")?;
        }
        match &self.term {
            Term::Word(w) => write_word(f, w),
            Term::Site(s) => write!(f, "site:{s}"),
            Term::Width(c, n) => write!(f, "w{}{n}", op(*c)),
            Term::Height(c, n) => write!(f, "h{}{n}", op(*c)),
            Term::Count(c, n) => write!(f, "count{}{n}", op(*c)),
            Term::Size(c, n) => {
                // the largest unit that keeps it whole
                let (unit, mult) = SIZE_UNITS
                    .iter()
                    .find(|(_, m)| *n > 0 && n % m == 0)
                    .copied()
                    .unwrap_or(("b", 1));
                write!(f, "size{}{}{unit}", op(*c), n / mult)
            }
            Term::Type(t) => write!(f, "type:{t}"),
            Term::Added(c, d) => write!(f, "added{}{:04}-{:02}-{:02}", op(*c), d.year(), d.month(), d.day()),
            Term::AddedWithin(n) => write!(f, "added:{n}d"),
            Term::Starred => f.write_str("starred"),
            Term::GalleryStarred => f.write_str("starred:yes"),
            Term::Shape(s) => write!(f, "shape:{}", shape_word(*s)),
            Term::Tag(t) => write_field(f, "tag", Field::Tag, t, &self.term),
            Term::Note(n) => write_field(f, "note", Field::Note, n, &self.term),
            Term::Rating(Cmp::Eq, n) => write!(f, "rating:{n}"),
            Term::Rating(c, n) => write!(f, "rating{}{n}", op(*c)),
            Term::Label(c) => write!(f, "label:{}", colour_word(*c)),
            Term::Unseen => f.write_str("unseen"),
            Term::HasNote => f.write_str("has:note"),
        }
    }
}

/// Canonical text: clauses in order, single spaces, words quoted only when they need it, sizes in the largest
/// whole unit, dates `YYYY-MM-DD`. `parse(&q.to_string()) == Ok(q)`.
impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, c) in self.clauses.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn clause(text: &str) -> Clause {
        parse(text).unwrap().clauses.remove(0)
    }

    #[test]
    fn parse_table() {
        let inputs = [
            "",
            "   cats   dogs ",
            "Cats",
            "\"Blue Hour\"",
            "\"say \\\"hi\\\"\"",
            "\"back\\\\slash\"",
            "-cats",
            "-\"two words\"",
            "-",
            "site:example.org",
            "site:WWW.Example.org",
            "SITE:photos.example.co.uk",
            "-site:example.org",
            "w>2000",
            "width>=2000",
            "W<10",
            "h<=800",
            "height=600",
            "w:1200",
            "size>500kb",
            "size<2mb",
            "size>=1.5gb",
            "size=300",
            "size<1.5MB",
            "count>100",
            "count:3",
            "type:png",
            "type:jxl",
            "type:JPEG",
            "type:video",
            "added>=2026-11-01",
            "added<2025-01-31",
            "added:7d",
            "added:2w",
            "starred",
            "-STARRED",
            "shape:portrait",
            "shape:Landscape",
            "-shape:square",
            "shape:panorama",
            "https://example.org/a:b",
            "10:30",
            "a1:b",
            "site:example.org -starred w>2000 shape:portrait",
            "tag:cats",
            "tag:\"red car\"",
            "-tag:x",
            "note:summer",
            "TAG:Cats",
            "tag:\"  Red   Car \"",
            "Note:\"Two Words\"",
            "tag:cats,dogs",
            "rating:3",
            "rating>=4",
            "rating:>=4",
            "Rating:0",
            "-rating<2",
            "label:red",
            "LABEL:Grey",
            "-label:blue",
            "unseen",
            "-UNSEEN",
            "has:note",
            "-has:NOTE",
            "has",
            "starred:yes",
            "-Starred:YES",
        ];
        let mut out = String::new();
        for i in inputs {
            writeln!(out, "{i:?} => {:?}", parse(i)).unwrap();
        }
        insta::assert_snapshot!("parse_table", out);
    }

    #[test]
    fn errors_table() {
        let bad = |field: &str, at| ParseError::BadValue {
            field: field.into(),
            at,
        };
        let cases = [
            ("rating:6", bad("rating", 7)),
            ("rating>=9", bad("rating", 8)),
            ("rating:>=x", bad("rating", 7)),
            ("rating:", bad("rating", 7)),
            ("starred:no", bad("starred", 8)),
            ("label:pink", bad("label", 6)),
            ("label>red", bad("label", 6)),
            ("unseen:yes", bad("unseen", 7)),
            ("has:tags", bad("has", 4)),
            ("has>note", bad("has", 4)),
            (
                "a sitee:x",
                ParseError::Unknown {
                    field: "sitee".into(),
                    at: 2,
                    suggestion: "site",
                },
            ),
            (
                "Widht>5",
                ParseError::Unknown {
                    field: "widht".into(),
                    at: 0,
                    suggestion: "width",
                },
            ),
            ("size=9223372036854775808", bad("size", 5)),
            ("size>8589934592gb", bad("size", 5)),
            // byte offsets: `é` is two bytes
            ("é w>x", bad("w", 5)),
            ("w>wide", bad("w", 2)),
            ("a size>5zb", bad("size", 7)),
            ("added>2026-13-01", bad("added", 6)),
            ("added:7y", bad("added", 6)),
            ("shape:round", bad("shape", 6)),
            ("shape>square", bad("shape", 6)),
            ("w>+5", bad("w", 2)),
            ("w>99999999999", bad("w", 2)),
            ("type:.png", bad("type", 5)),
            ("site:", bad("site", 5)),
            ("tag:", bad("tag", 4)),
            ("a -tag:\"\"", bad("tag", 7)),
            ("tag:\" , \"", bad("tag", 4)),
            ("note:", bad("note", 5)),
            ("NOTE:\"\"", bad("note", 5)),
            ("tag>x", bad("tag", 4)),
            ("tag:\"open", ParseError::Unclosed { at: 4 }),
            ("\"open", ParseError::Unclosed { at: 0 }),
            ("cats -\"open", ParseError::Unclosed { at: 6 }),
        ];
        for (text, want) in cases {
            assert_eq!(parse(text), Err(want), "{text}");
        }
        assert_eq!(
            ParseError::Reserved {
                field: "tag".into(),
                at: 0
            }
            .to_string(),
            "tag: isn't searchable yet"
        );
        assert_eq!(RESERVED, [""; 0]);
        let typo = parse("sitee:x").unwrap_err().to_string();
        assert_eq!(typo, "there's no sitee: field, did you mean site:?");
    }

    #[test]
    fn colour_words_are_the_files() {
        for &(word, c) in COLOURS {
            assert_eq!(serde_json::to_value(c).unwrap(), word);
        }
        assert_eq!(COLOURS.len(), 7);
    }

    #[test]
    fn far_names_are_words() {
        for text in ["Re:Zero", "colour:red", "ch:5", "vol:3", "x=y", "ab>cd"] {
            assert_eq!(
                parse(text),
                Ok(Query {
                    clauses: vec![Clause {
                        not: false,
                        term: Term::Word(text.to_lowercase())
                    }]
                }),
                "{text}"
            );
        }
        for (name, want) in [
            ("sitee", Some("site")),
            ("ta", Some("tag")),
            ("tg", Some("tag")),
            ("re", None),
            ("ww", None),
            ("hh", None),
            ("countt", Some("count")),
            ("strred", Some("starred")),
            ("was", None),
            ("had", None),
            ("hat", None),
        ] {
            assert_eq!(near_miss(name), want, "{name}");
        }
    }

    #[test]
    fn value_hints_from_fields() {
        assert_eq!(
            value_hint("w").as_deref(),
            Some("Width needs a number, for example w>=2000")
        );
        assert_eq!(
            value_hint("HEIGHT").as_deref(),
            Some("Height needs a number, for example h<800")
        );
        assert_eq!(
            value_hint("size").as_deref(),
            Some("Size needs a size, for example size>2mb")
        );
        assert_eq!(
            value_hint("has").as_deref(),
            Some("Has needs another value, for example has:note")
        );
        assert_eq!(value_hint("nope"), None);
        // every field the parser knows has one, in the copy lint's words (no "e.g.": M32 review 2026-12-17)
        for (n, _) in NAMES {
            let hint = value_hint(n);
            assert!(hint.as_deref().is_some_and(|h| !h.contains("e.g.")), "{n}: {hint:?}");
        }
    }

    /// The line under a search box names the term that is wrong, never a character count (M32 review finding 6).
    #[test]
    fn error_messages_name_the_term() {
        let inputs = [
            "w>",
            "cats w>wide dogs",
            "a sitee:x",
            "Widht>5",
            "é w>x",
            "rating:6 starred",
            "tag:\"open",
            "cats -\"open quote",
            "tag:\" , \" cats",
            "note:\"a \\\" b\" w>x",
            "a size>5zbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        ];
        let mut out = String::new();
        for i in inputs {
            let e = parse(i).expect_err(i);
            writeln!(out, "{i:?} => {}", error_message(i, &e)).unwrap();
        }
        let long = "x ".repeat(MAX_QUERY);
        writeln!(
            out,
            "(too long) => {}",
            error_message(&long, &parse(&long).unwrap_err())
        )
        .unwrap();
        insta::assert_snapshot!("error_messages", out);
        assert!(!out.contains("character"), "{out}");
    }

    #[test]
    fn site_trailing_dot() {
        assert_eq!(clause("site:www.example.org.").term, Term::Site("example.org".into()));
        // a host ended by `\` keeps no dot, so the text prints back to the same query
        let q = parse("site:example3.\\\0").unwrap();
        assert_eq!(parse(&q.to_string()), Ok(q));
        assert_eq!(clause("site:example.org").to_string(), "site:example.org");
        assert!(matches!(parse("site:."), Err(ParseError::BadValue { .. })));
    }

    #[test]
    fn size_capped_at_i64() {
        let max = u64::try_from(i64::MAX).unwrap();
        assert_eq!(clause("size=9223372036854775807").term, Term::Size(Cmp::Eq, max));
    }

    #[test]
    fn limits() {
        assert_eq!(parse(&"a".repeat(MAX_QUERY + 1)), Err(ParseError::TooLong));
        assert_eq!(
            parse(&"é".repeat(MAX_QUERY)).map(|q| q.clauses.len()),
            Ok(1),
            "characters, not bytes"
        );
        let many = vec!["a"; MAX_CLAUSES + 1].join(" ");
        assert_eq!(parse(&many), Err(ParseError::TooLong));
        assert_eq!(
            parse(&vec!["a"; MAX_CLAUSES].join(" ")).map(|q| q.clauses.len()),
            Ok(MAX_CLAUSES)
        );
        let long = format!("{} b", "x".repeat(MAX_QUERY - 2));
        assert_eq!(long.chars().count(), MAX_QUERY);
        assert!(parse(&long).is_ok());
    }

    #[test]
    fn set_replaces_field() {
        let mut q = parse("site:a w>10 cats").unwrap();
        q.set(Field::Width, vec![clause("w>=2000")]);
        assert_eq!(q.to_string(), "site:a w>=2000 cats");
        q.set(Field::Width, vec![]);
        assert_eq!(q.to_string(), "site:a cats");
        q.set(Field::Starred, vec![clause("-starred")]);
        assert_eq!(q.to_string(), "site:a cats -starred");
        assert_eq!(q.of(Field::Word).count(), 1);
        assert!(!q.is_empty());
        assert!(Query::default().is_empty());
    }

    #[test]
    fn shape_table() {
        let cases = [
            ((1000, 1000), Some(Shape::Square)),
            ((1050, 1000), Some(Shape::Square)),
            ((1100, 1000), Some(Shape::Square)),
            ((900, 1000), Some(Shape::Square)),
            ((1101, 1000), Some(Shape::Landscape)),
            ((1200, 1000), Some(Shape::Landscape)),
            ((2000, 1000), Some(Shape::Panorama)),
            ((1000, 2000), Some(Shape::Panorama)),
            ((800, 1000), Some(Shape::Portrait)),
            ((0, 100), None),
            ((100, 0), None),
            ((u32::MAX, u32::MAX), Some(Shape::Square)),
        ];
        for ((w, h), want) in cases {
            assert_eq!(shape_of(w, h), want, "{w}x{h}");
        }
    }

    #[test]
    fn fields_doc_matches_parser() {
        let mut documented = Vec::new();
        for row in FIELDS {
            let q = parse(row.example).unwrap_or_else(|e| panic!("{}: {e}", row.example));
            let field = q.clauses[0].term.field();
            documented.push(field);
            // `starred:yes` is the `starred` name's valued form
            if !row.name.is_empty() && field != Field::GalleryStarred {
                assert_eq!(
                    NAMES.iter().find(|(n, _)| *n == row.name).map(|p| p.1),
                    Some(field),
                    "{}",
                    row.name
                );
            }
        }
        for (name, field) in NAMES {
            assert!(documented.contains(field), "{name} has no row");
        }
        assert!(documented.contains(&Field::Word));
        for r in RESERVED {
            assert!(!NAMES.iter().any(|(n, _)| n == r), "{r} is reserved and accepted");
        }
    }

    fn cmp_any() -> impl Strategy<Value = Cmp> {
        prop_oneof![
            Just(Cmp::Lt),
            Just(Cmp::Le),
            Just(Cmp::Eq),
            Just(Cmp::Ge),
            Just(Cmp::Gt)
        ]
    }

    fn term() -> impl Strategy<Value = Term> {
        let cmp = prop_oneof![
            Just(Cmp::Lt),
            Just(Cmp::Le),
            Just(Cmp::Eq),
            Just(Cmp::Ge),
            Just(Cmp::Gt)
        ];
        let shape = prop_oneof![
            Just(Shape::Portrait),
            Just(Shape::Landscape),
            Just(Shape::Square),
            Just(Shape::Panorama)
        ];
        let date = (0i16..=9999, 1i8..=12, 1i8..=28).prop_map(|(y, m, d)| jiff::civil::Date::new(y, m, d).unwrap());
        prop_oneof![
            ".{0,12}".prop_map(|s| Term::Word(s.to_lowercase())),
            any::<String>().prop_map(|s| Term::Word(s.chars().take(10).collect::<String>().to_lowercase())),
            // `089` and the like are no site: the address parser reads a leading 0 as an octal IP and refuses 8 and 9
            "[a-z0-9]{1,8}(\\.[a-z]{2,4}){0,3}".prop_filter_map("a site", |s| site(&s).map(Term::Site)),
            (cmp.clone(), any::<u32>()).prop_map(|(c, n)| Term::Width(c, n)),
            (cmp.clone(), any::<u32>()).prop_map(|(c, n)| Term::Height(c, n)),
            (cmp.clone(), 0..=u64::try_from(i64::MAX).unwrap()).prop_map(|(c, n)| Term::Size(c, n)),
            (cmp.clone(), 0u64..4).prop_map(|(c, k)| Term::Size(c, 3 * KIB.pow(u32::try_from(k).unwrap()))),
            (cmp.clone(), any::<u32>()).prop_map(|(c, n)| Term::Count(c, n)),
            "[a-z0-9]{1,8}"
                .prop_filter("jpeg reads as jpg", |t| t != "jpeg")
                .prop_map(Term::Type),
            (cmp, date).prop_map(|(c, d)| Term::Added(c, d)),
            any::<u32>().prop_map(Term::AddedWithin),
            Just(Term::Starred),
            Just(Term::GalleryStarred),
            shape.prop_map(Term::Shape),
            any::<String>().prop_filter_map("a tag", |s| crate::organise::clean_tag(&s).map(Term::Tag)),
            "[-\"\\\\ :,a-zA-Z]{0,10}".prop_filter_map("a tag", |s| crate::organise::clean_tag(&s).map(Term::Tag)),
            ".{1,12}".prop_map(|s| Term::Note(s.to_lowercase())),
            (cmp_any(), 0..=MAX_RATING).prop_map(|(c, n)| Term::Rating(c, n)),
            prop::sample::select(COLOURS).prop_map(|(_, c)| Term::Label(c)),
            Just(Term::Unseen),
            Just(Term::HasNote),
            "[-\"\\\\ :a-z]{1,8}".prop_map(Term::Note),
            // values holding `://` read back bare as a word: they must be written quoted
            "[a-z]{0,3}://[a-z/:]{0,5}".prop_filter_map("a tag", |s| crate::organise::clean_tag(&s).map(Term::Tag)),
            "[a-z]{0,4}://[a-z.]{0,5}".prop_map(Term::Note),
        ]
    }

    proptest! {
        #[test]
        fn parse_never_panics(s in any::<String>().prop_map(|s| s.chars().take(2048).collect::<String>())) {
            let _ = parse(&s);
        }

        #[test]
        fn parse_never_panics_on_near_syntax(s in "[-\"\\\\ :<>=a-z0-9.\u{3000}\u{0}\u{301}é]{0,600}") {
            let _ = parse(&s);
        }

        #[test]
        fn address_values_roundtrip(v in prop_oneof![Just("a://b"), Just("http://x"), Just("x://")]) {
            for term in [Term::Tag(v.to_string()), Term::Note(v.to_string())] {
                let q = Query { clauses: vec![Clause { not: false, term }] };
                let text = q.to_string();
                prop_assert_eq!(parse(&text), Ok(q), "{}", text);
            }
        }

        #[test]
        fn canonical_roundtrip(clauses in prop::collection::vec((any::<bool>(), term()), 0..8)) {
            let q = Query { clauses: clauses.into_iter().map(|(not, term)| Clause { not, term }).collect() };
            let text = q.to_string();
            prop_assert_eq!(parse(&text), Ok(q), "{}", text);
        }

        #[test]
        fn hostile_words_roundtrip(words in prop::collection::vec((any::<bool>(), (prop_oneof![
            Just("starred"), Just("w>5"), Just("-x"), Just("site:x"), Just("tag:x"), Just("unseen"), Just("http://a"),
            Just("tag:\""), Just("note:"), Just("note:\"x"),
            Just("\""), Just("\\"), Just("-"), Just(""),
        ], "[-\"\\\\:<>=a-z0-9 ]{0,8}").prop_map(|(a, b)| format!("{a}{b}"))), 0..6)) {
            let q = Query { clauses: words.into_iter().map(|(not, w)| Clause { not, term: Term::Word(w) }).collect() };
            let text = q.to_string();
            prop_assert_eq!(parse(&text), Ok(q), "{}", text);
        }

        #[test]
        fn parsed_text_is_stable(parts in prop::collection::vec(prop_oneof![
            Just("w>10".to_string()), Just("-starred".to_string()), Just("site:WWW.Example.org".to_string()),
            Just("size>1.5mb".to_string()), Just("added:2w".to_string()), Just("\"a \\\" b\"".to_string()),
            Just("type:JPEG".to_string()), Just("https://x.org/a:b".to_string()),
            Just("tag:\"Red Car\"".to_string()), Just("-note:Summer".to_string()), Just("tag:\"a\\\"b\"".to_string()),
            "[-\"\\\\:<>=a-zA-Z0-9.é]{0,12}",
        ], 0..10)) {
            let text = parts.join(" ");
            if let Ok(q) = parse(&text) {
                prop_assert_eq!(parse(&q.to_string()), Ok(q));
            }
        }
    }
}

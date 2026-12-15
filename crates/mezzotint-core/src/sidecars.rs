//! Tags, ratings and notes that travel beside pictures (ADR 0042): Mezzotint's own XMP sidecars, which digiKam,
//! darktable and Lightroom read too, and the shapes other programs leave (Hydrus `.txt`, gallery-dl `.json`, an
//! Eagle library's JSON). Pure: bytes in, values out, no disk. Every file is untrusted: size-capped, never an
//! error, every text cleaned the way the window's own fields are, every address kept only as `http(s)`.

use crate::organise::{clean_note, clean_tags, clean_title};
use crate::send::web_address;
use roxmltree::{Document, Node};
use serde_json::Value;
use std::fmt::Write;

/// The namespace of Mezzotint's own XMP property (`mezzotint:Starred`).
pub const NS: &str = "https://mezzotint.goranninkovic.com/ns/xmp/1.0/";
/// The most bytes read from one sidecar or one Eagle item file.
pub const MAX_SIDECAR: usize = 1 << 20;
/// The most bytes read from an Eagle library's own `metadata.json`.
pub const MAX_EAGLE_LIBRARY: usize = 16 << 20;
/// The most folders read from an Eagle library.
pub const MAX_EAGLE_FOLDERS: usize = 10_000;
/// The deepest nesting of Eagle folders read (deeper ones are left out).
pub const MAX_EAGLE_DEPTH: usize = 32;

const DC: &str = "http://purl.org/dc/elements/1.1/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// What a picture carries along: its tags, its 1-5 rating (0 for none), its star and where it came from.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct PictureCarried {
    pub tags: Vec<String>,
    pub rating: u8,
    pub starred: bool,
    pub source: Option<String>,
}

impl PictureCarried {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.rating == 0 && !self.starred && self.source.is_none()
    }

    /// Adds what `other` carries: tags joined in order, a rating, star and source kept when already set.
    pub fn join(&mut self, other: Self) {
        self.tags = join_tags(&self.tags, &other.tags);
        if self.rating == 0 {
            self.rating = other.rating;
        }
        self.starred |= other.starred;
        if self.source.is_none() {
            self.source = other.source;
        }
    }
}

/// What a gallery carries along.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct GalleryCarried {
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub note: Option<String>,
    pub rating: u8,
    pub source: Option<String>,
}

impl GalleryCarried {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.tags.is_empty() && self.note.is_none() && self.rating == 0 && self.source.is_none()
    }

    /// Adds what `other` carries: tags joined in order, the rest kept when already set.
    pub fn join(&mut self, other: Self) {
        self.tags = join_tags(&self.tags, &other.tags);
        if self.title.is_none() {
            self.title = other.title;
        }
        if self.note.is_none() {
            self.note = other.note;
        }
        if self.rating == 0 {
            self.rating = other.rating;
        }
        if self.source.is_none() {
            self.source = other.source;
        }
    }
}

fn join_tags(a: &[String], b: &[String]) -> Vec<String> {
    clean_tags(a.iter().chain(b).map(String::as_str))
}

// ---- writing XMP ----

/// Text safe inside XML content or a double-quoted attribute: markup escaped, characters XML 1.0 forbids dropped.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

fn bag(out: &mut String, tag: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    let _ = write!(out, "   <{tag}>\n    <rdf:Bag>\n");
    for i in items {
        let _ = writeln!(out, "     <rdf:li>{}</rdf:li>", escape(i));
    }
    let _ = write!(out, "    </rdf:Bag>\n   </{tag}>\n");
}

fn alt(out: &mut String, tag: &str, text: &str) {
    let _ = write!(
        out,
        "   <{tag}>\n    <rdf:Alt>\n     <rdf:li xml:lang=\"x-default\">{}</rdf:li>\n    </rdf:Alt>\n   </{tag}>\n",
        escape(text)
    );
}

fn rating_line(out: &mut String, rating: u8) {
    if rating > 0 {
        let _ = writeln!(out, "   <xmp:Rating>{}</xmp:Rating>", rating.min(5));
    }
}

fn source_line(out: &mut String, source: Option<&String>) {
    if let Some(s) = source {
        let _ = writeln!(out, "   <dc:source>{}</dc:source>", escape(s));
    }
}

fn wrap(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n \
         <rdf:RDF xmlns:rdf=\"{RDF}\">\n  <rdf:Description rdf:about=\"\" xmlns:dc=\"{DC}\" xmlns:xmp=\"{XMP}\" \
         xmlns:mezzotint=\"{NS}\">\n{body}  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n"
    )
}

/// A picture's `<file>.xmp`, or None when it carries nothing (no file is written then).
#[must_use]
pub fn write_picture_xmp(p: &PictureCarried) -> Option<String> {
    if p.is_empty() {
        return None;
    }
    let mut body = String::new();
    bag(&mut body, "dc:subject", &p.tags);
    rating_line(&mut body, p.rating);
    source_line(&mut body, p.source.as_ref());
    if p.starred {
        body.push_str("   <mezzotint:Starred>True</mezzotint:Starred>\n");
    }
    Some(wrap(&body))
}

/// A gallery's `gallery.xmp`.
#[must_use]
pub fn write_gallery_xmp(g: &GalleryCarried) -> String {
    let mut body = String::new();
    if let Some(t) = &g.title {
        alt(&mut body, "dc:title", t);
    }
    bag(&mut body, "dc:subject", &g.tags);
    if let Some(n) = &g.note {
        alt(&mut body, "dc:description", n);
    }
    rating_line(&mut body, g.rating);
    source_line(&mut body, g.source.as_ref());
    wrap(&body)
}

// ---- reading XMP ----

fn parse(bytes: &[u8]) -> Option<Document<'_>> {
    if bytes.len() > MAX_SIDECAR {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // default options: a DOCTYPE (so any entity) is an error
    Document::parse(text).ok()
}

fn elements<'a, 'i>(doc: &'a Document<'i>, ns: &'a str, local: &'a str) -> impl Iterator<Item = Node<'a, 'i>> {
    doc.descendants()
        .filter(move |n| n.is_element() && n.tag_name().namespace() == Some(ns) && n.tag_name().name() == local)
}

/// The text of a property in either form: its own text, or the `rdf:li` inside (an `x-default` one first).
fn text_of(n: Node) -> Option<String> {
    let li = |n: &Node| n.is_element() && n.tag_name().namespace() == Some(RDF) && n.tag_name().name() == "li";
    let items: Vec<Node> = n.descendants().filter(li).collect();
    let chosen = items
        .iter()
        .find(|i| i.attribute((XML, "lang")) == Some("x-default"))
        .or_else(|| items.first());
    let text = match chosen {
        Some(i) => i.text(),
        None => n.text(),
    }?;
    Some(text.to_string())
}

fn list_of(n: Node) -> Vec<String> {
    n.descendants()
        .filter(|i| i.is_element() && i.tag_name().namespace() == Some(RDF) && i.tag_name().name() == "li")
        .filter_map(|i| i.text().map(String::from))
        .collect()
}

/// Element form first, then the attribute form on any element (darktable's `xmp:Rating="3"`).
fn property(doc: &Document, ns: &str, local: &str) -> Option<String> {
    elements(doc, ns, local).find_map(text_of).or_else(|| {
        doc.descendants()
            .filter(Node::is_element)
            .find_map(|n| n.attribute((ns, local)).map(String::from))
    })
}

/// 0-5: the rejected mark (-1) and anything unreadable is 0, anything above 5 is 5.
fn rating_of(text: &str) -> u8 {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|r| r.is_finite() && *r >= 1.0)
        .map_or(0, |r| (1..=5u8).find(|n| f64::from(*n) >= r.round()).unwrap_or(5))
}

fn subjects(doc: &Document) -> Vec<String> {
    let all: Vec<String> = elements(doc, DC, "subject").flat_map(list_of).collect();
    clean_tags(all.iter().map(String::as_str))
}

fn address(doc: &Document) -> Option<String> {
    property(doc, DC, "source").and_then(|s| web_address(s.trim()))
}

fn rating(doc: &Document) -> u8 {
    property(doc, XMP, "Rating").map_or(0, |r| rating_of(&r))
}

/// A picture's sidecar; None when it is not XML, over `MAX_SIDECAR`, or carries a DTD.
#[must_use]
pub fn read_xmp_picture(bytes: &[u8]) -> Option<PictureCarried> {
    let doc = parse(bytes)?;
    Some(PictureCarried {
        tags: subjects(&doc),
        rating: rating(&doc),
        starred: property(&doc, NS, "Starred")
            .is_some_and(|s| matches!(s.trim().to_lowercase().as_str(), "true" | "1")),
        source: address(&doc),
    })
}

/// A gallery's `gallery.xmp`; None as `read_xmp_picture`.
#[must_use]
pub fn read_xmp_gallery(bytes: &[u8]) -> Option<GalleryCarried> {
    let doc = parse(bytes)?;
    let title = property(&doc, DC, "title")
        .map(|t| clean_title(&t))
        .filter(|t| !t.is_empty());
    let note = property(&doc, DC, "description")
        .map(|n| clean_note(&n).0)
        .filter(|n| !n.trim().is_empty());
    Some(GalleryCarried {
        title,
        tags: subjects(&doc),
        note,
        rating: rating(&doc),
        source: address(&doc),
    })
}

// ---- Hydrus, gallery-dl ----

/// Hydrus's `<file>.txt`: UTF-8 (lossy), one tag or address a line. The first line `web_address` accepts is the
/// source (later addresses are dropped); every other non-empty line is a tag, so `javascript:` and `file:` lines
/// are only ever words.
#[must_use]
pub fn read_txt(bytes: &[u8]) -> PictureCarried {
    let bytes = &bytes[..bytes.len().min(MAX_SIDECAR)];
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut out = PictureCarried::default();
    let mut tags = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(a) = web_address(line) {
            out.source.get_or_insert(a);
        } else {
            tags.push(line);
        }
    }
    out.tags = clean_tags(tags);
    out
}

/// gallery-dl's `<file>.json`: only `tags`, an array of strings or one whitespace-separated string. None when
/// there are none to read.
#[must_use]
pub fn read_json_tags(bytes: &[u8]) -> Option<PictureCarried> {
    if bytes.len() > MAX_SIDECAR {
        return None;
    }
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let tags = match v.get("tags")? {
        Value::Array(a) => clean_tags(a.iter().filter_map(Value::as_str)),
        Value::String(s) => clean_tags(s.split_whitespace()),
        _ => return None,
    };
    Some(PictureCarried {
        tags,
        ..PictureCarried::default()
    })
}

// ---- Eagle ----

/// One picture of an Eagle library (`images/<id>.info/metadata.json`).
#[derive(Clone, Debug, PartialEq)]
pub struct EagleItem {
    pub id: String,
    /// `<name>.<ext>`, a plain file name inside the item's folder.
    pub file: String,
    pub tags: Vec<String>,
    pub rating: u8,
    pub source: Option<String>,
    /// Folder ids, in the order listed.
    pub folders: Vec<String>,
    pub deleted: bool,
    /// Eagle's `btime`, milliseconds.
    pub added: u64,
    /// It has an annotation, which Mezzotint doesn't keep (the import counts it).
    pub annotated: bool,
}

/// A file or folder name that is one plain component: no separators, no NUL, not `.` or `..`.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && !name.chars().any(char::is_control)
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str()
}

/// An Eagle item's metadata; None when it isn't one or its names aren't plain.
#[must_use]
pub fn read_eagle_item(bytes: &[u8]) -> Option<EagleItem> {
    if bytes.len() > MAX_SIDECAR {
        return None;
    }
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let id = text(&v, "id")?;
    let name = text(&v, "name")?;
    let ext = text(&v, "ext")?;
    if !plain(id) || !plain(name) || ext.is_empty() || ext.len() > 16 || !ext.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let tags = v
        .get("tags")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |a| clean_tags(a.iter().filter_map(Value::as_str)));
    let folders = v.get("folders").and_then(Value::as_array).map_or_else(Vec::new, |a| {
        a.iter().filter_map(Value::as_str).map(String::from).collect()
    });
    Some(EagleItem {
        id: id.to_string(),
        file: format!("{name}.{ext}"),
        tags,
        rating: v
            .get("star")
            .and_then(Value::as_u64)
            .map_or(0, |s| u8::try_from(s.min(5)).unwrap_or(0)),
        source: text(&v, "url").and_then(|u| web_address(u.trim())),
        folders,
        deleted: v.get("isDeleted").and_then(Value::as_bool).unwrap_or(false),
        added: v.get("btime").and_then(Value::as_u64).unwrap_or(0),
        annotated: text(&v, "annotation").is_some_and(|a| !a.trim().is_empty()),
    })
}

/// One folder of an Eagle library.
#[derive(Clone, Debug, PartialEq)]
pub struct EagleFolder {
    pub id: String,
    /// "Parent / Child".
    pub title: String,
    pub note: Option<String>,
}

/// An Eagle library's folders (its `metadata.json`), depth first. None when it isn't one or is over
/// `MAX_EAGLE_LIBRARY`; folders past `MAX_EAGLE_FOLDERS` or `MAX_EAGLE_DEPTH` are left out.
#[must_use]
pub fn read_eagle_folders(bytes: &[u8]) -> Option<Vec<EagleFolder>> {
    if bytes.len() > MAX_EAGLE_LIBRARY {
        return None;
    }
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let mut out = Vec::new();
    walk_folders(v.get("folders")?.as_array()?, "", 1, &mut out);
    Some(out)
}

fn walk_folders(list: &[Value], parent: &str, depth: usize, out: &mut Vec<EagleFolder>) {
    for f in list {
        if out.len() >= MAX_EAGLE_FOLDERS {
            return;
        }
        let Some(id) = text(f, "id").filter(|i| plain(i)) else {
            continue;
        };
        let name = clean_title(text(f, "name").unwrap_or_default());
        let name = if name.is_empty() { "Untitled".to_string() } else { name };
        let title = if parent.is_empty() {
            name
        } else {
            clean_title(&format!("{parent} / {name}"))
        };
        out.push(EagleFolder {
            id: id.to_string(),
            title: title.clone(),
            note: text(f, "description")
                .map(|d| clean_note(d).0)
                .filter(|d| !d.trim().is_empty()),
        });
        if depth < MAX_EAGLE_DEPTH
            && let Some(children) = f.get("children").and_then(Value::as_array)
        {
            walk_folders(children, &title, depth + 1, out);
        }
    }
}

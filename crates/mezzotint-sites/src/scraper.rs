//! Reading a gallery: picture addresses, big and small variants, names, page addresses, and (in `html`) what a
//! page links. Errors read as JS's: "Invalid URL" from `new URL`.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use regex::bytes::Regex as BytesRegex;
use sha1::{Digest, Sha1};
use unicode_normalization::UnicodeNormalization;
use url::Url;

mod css;
mod html;
pub use html::*;

pub use crate::util::small_address;
use crate::util::{folders, is_small_dir};

// JS's /i without the u flag folds ASCII only, so these are `(?i-u)`.
/// A link straight to a picture or video file.
static IMAGE_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i-u)\.(jpe?g|pjpeg|png|gif|webp|avif|svg|mp4|webm|mov|m4v)(\?|#|$)").expect("a fixed pattern")
});
/// A loading placeholder's address. Bytes, because `[^/?#]` must also run over any non-ASCII character.
static PLACEHOLDER: LazyLock<BytesRegex> = LazyLock::new(|| {
    BytesRegex::new(
        r"(?i-u)(^|/)[^/?#]*(ajax[-_]?loader|loader|loading|spinner|placeholder|blank|spacer|pixel|transparent)[^/?#]*\.(gif|png|svg|webp)(\?|#|$)",
    )
    .expect("a fixed pattern")
});
static LEFT_OUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i-u)\.jfif(\?|#|$)").expect("a fixed pattern"));

/// JS's `.` stops at these four line terminators.
const DOT: &str = r"[^\n\r\u{2028}\u{2029}]";

fn parse(url: &str) -> Result<Url, String> {
    Url::parse(url).map_err(|_| "Invalid URL".to_string())
}

/// `url.host`: the host, and the port when it isn't the scheme's own.
fn host(u: &Url) -> String {
    let h = u.host_str().unwrap_or("");
    match u.port() {
        Some(p) => format!("{h}:{p}"),
        None => h.to_string(),
    }
}

/// `url.search`: "" for no query or an empty one.
fn search(u: &Url) -> String {
    match u.query() {
        Some(q) if !q.is_empty() => format!("?{q}"),
        _ => String::new(),
    }
}

/// JS `decodeURIComponent`, which throws (None here) on a stray `%` or bytes that aren't UTF-8.
fn decode_uri_component(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok().filter(|_| !hex.starts_with('+'))?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn big_address(url: &str) -> Result<bool, String> {
    Ok(folders(url)?.iter().any(|d| is_big_dir(d)))
}

/// Folders that say a picture is the original: full, orig, original, large, big, hd.
fn is_big_dir(dir: &str) -> bool {
    ["full", "orig", "original", "large", "big", "hd"]
        .iter()
        .any(|w| dir.eq_ignore_ascii_case(w))
}

/// A link around a picture leads to its full size: a picture file, an address in a full-size folder, or the
/// picture's own address with its small folder swapped (/images/mini/x.jpg -> /images/full/x).
pub fn links_full_size(link: &str, shown: &str) -> Result<bool, String> {
    if IMAGE_LINK.is_match(link) || big_address(link)? {
        return Ok(true);
    }
    let (a, b) = (parse(link)?, parse(shown)?);
    let (p, q): (Vec<&str>, Vec<&str>) = (a.path().split('/').collect(), b.path().split('/').collect());
    // the file name without its extension
    static EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i-u)\.[a-z0-9]+$").expect("a fixed pattern"));
    let bare = |name: &str| EXT.replace(name, "").into_owned();
    if host(&a) != host(&b) || p.len() != q.len() || bare(p[p.len() - 1]) != bare(q[q.len() - 1]) {
        return Ok(false);
    }
    let differ: Vec<usize> = (0..p.len() - 1).filter(|&i| p[i] != q[i]).collect();
    Ok(differ.len() == 1 && is_small_dir(q[differ[0]]))
}

/// Letters that NFKD doesn't split into a plain letter and an accent, and Cyrillic, in Latin letters.
const SPELLED: &str = "đ:dj ð:d ø:o ł:l ß:ss æ:ae œ:oe þ:th ı:i а:a б:b в:v г:g ґ:g д:d ђ:dj е:e є:ye ж:zh з:z и:i і:i ј:j к:k л:l љ:lj м:m н:n њ:nj о:o п:p р:r с:s т:t ћ:c у:u ф:f х:h ц:c ч:ch џ:dz ш:sh щ:shch ъ: ы:y ь: э:e ю:yu я:ya";

static SPELLED_MAP: LazyLock<HashMap<char, &'static str>> = LazyLock::new(|| {
    SPELLED
        .split(' ')
        .filter_map(|pair| {
            let (from, to) = pair.split_once(':')?;
            Some((from.chars().next()?, to))
        })
        .collect()
});

/// A folder name from a title: accents dropped ("Ünïcødé" is unicode, "Đorđe" djordje), Cyrillic spelled out,
/// other scripts left out ("" when nothing is left: callers fall back to a name of their own).
pub fn slug(s: &str) -> String {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{M}").expect("a fixed pattern"));
    static OTHER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-z0-9]+").expect("a fixed pattern"));
    let decomposed: String = s.to_lowercase().nfkd().collect();
    let spelled: String = MARKS
        .replace_all(&decomposed, "")
        .chars()
        .map(|c| SPELLED_MAP.get(&c).map_or_else(|| c.to_string(), |s| (*s).to_string()))
        .collect();
    let dashed = OTHER.replace_all(&spelled, "-");
    // Only a-z, 0-9 and "-" are left, so 80 characters are 80 UTF-16 units too
    let cut: String = dashed.trim_matches('-').chars().take(80).collect();
    cut.trim_end_matches('-').to_string()
}

/// A gallery's folder name from its address: host, path and query, so gallery.php?gid=1 and ?gid=2 differ.
pub fn name_from_url(url: &str) -> Result<String, String> {
    let u = parse(url)?;
    let path = decode_uri_component(u.path()).unwrap_or_else(|| u.path().to_string());
    let host = host(&u);
    Ok(slug(
        &(host.strip_prefix("www.").unwrap_or(&host).to_string() + &path + &search(&u)),
    ))
}

/// The file name with size markers removed, so a thumbnail and its original compare equal:
/// cat-300x200.jpg, 250px-Cat.jpg, cat_thumb.webp and cat@2x.png all become "cat".
pub fn stem(url: &str) -> Result<String, String> {
    static EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.[a-z0-9]+$").expect("a fixed pattern"));
    static PX: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^((?:lossy-|lossless-)?page[0-9]+-)?[0-9]+px-").expect("a fixed pattern"));
    static SIZE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[-_]([0-9]+x[0-9]+|thumb|thumbnail|small|medium|large|scaled|preview)$").expect("a fixed pattern")
    });
    static DENSITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"@[0-9]x$").expect("a fixed pattern"));
    let u = parse(url)?;
    let mut name = u.path().rsplit('/').next().unwrap_or("").to_string();
    // view.php?img=cat.jpg: the picture's name is in the query, not the path
    if !IMAGE_LINK.is_match(&name)
        && let Some(v) = u.query_pairs().map(|(_, v)| v).find(|v| IMAGE_LINK.is_match(v))
    {
        name = v.rsplit('/').next().unwrap_or("").to_string();
    }
    if let Some(d) = decode_uri_component(&name) {
        name = d;
    }
    let name = name.to_lowercase();
    let name = EXT.replace(&name, "");
    let name = PX.replace(&name, "${1}");
    let name = SIZE.replace(&name, "");
    Ok(DENSITY.replace(&name, "").into_owned())
}

const SIZE_PARAMS: [&str; 12] = [
    "w",
    "h",
    "width",
    "height",
    "resize",
    "fit",
    "crop",
    "dpr",
    "maxwidth",
    "maxheight",
    "mw",
    "mh",
];

/// Likely addresses of the original file, from common resizing conventions.
pub fn full_size_guesses(src: &str) -> Result<Vec<String>, String> {
    static WIKI: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"^({DOT}*)/thumb/({DOT}+)/[0-9]+px-[^/]+$")).expect("a fixed pattern"));
    // ASCII-only folding just where JS's /i has letters (`(?i-u)` can't cover `DOT`, which is Unicode)
    static WORDPRESS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"^({DOT}*?)-([0-9]+(?i-u:x)[0-9]+|(?i-u:scaled))(\.[a-zA-Z0-9]+)$"
        ))
        .expect("a fixed pattern")
    });
    let u = parse(src)?;
    let origin = u.origin().ascii_serialization();
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if !out.contains(&s) {
            out.push(s);
        }
    };
    if let Some(c) = WIKI.captures(u.path()) {
        add(format!("{origin}{}/{}", &c[1], &c[2])); // Wikimedia
    }
    if let Some(c) = WORDPRESS.captures(u.path()) {
        add(format!("{origin}{}{}{}", &c[1], &c[3], search(&u))); // WordPress
    }
    // searchParams.delete re-serializes the query whether or not a name was there
    let kept: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| !SIZE_PARAMS.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let mut q = u.clone();
    set_pairs(&mut q, &kept);
    if search(&q) != search(&u) {
        add(q.to_string());
    }
    out.retain(|s| s != src);
    Ok(out)
}

/// `url.searchParams` after a change: the query is written again from the pairs, none left meaning no query.
fn set_pairs(u: &mut Url, pairs: &[(String, String)]) {
    if pairs.is_empty() {
        u.set_query(None);
    } else {
        let q = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish();
        u.set_query(Some(&q));
    }
}

/// A loading placeholder shown until the real thumbnail loads (ajax-loader.gif, a spinner, a blank or 1-pixel
/// image, an inline data: image), or a .jfif (left out by the user's choice): never a picture.
pub fn is_placeholder(src: &str) -> bool {
    src.starts_with("data:") || PLACEHOLDER.is_match(src.as_bytes()) || LEFT_OUT.is_match(src)
}

/// A gallery page's address with the site's extra parts (pageQuery) and, with pageParam, page k. Only touched
/// when there is something to add, so other sites' addresses stay byte for byte.
pub fn page_address(url: &str, page_query: Option<&str>, page_param: Option<&str>, k: u32) -> Result<String, String> {
    page_address_k(url, page_query, page_param, &k.to_string())
}

/// `page_address` with the page number already as JS prints it (callers may pass any number).
pub(crate) fn page_address_k(
    url: &str,
    page_query: Option<&str>,
    page_param: Option<&str>,
    k: &str,
) -> Result<String, String> {
    let (page_query, page_param) = (
        page_query.filter(|s| !s.is_empty()),
        page_param.filter(|s| !s.is_empty()),
    );
    if page_query.is_none() && page_param.is_none() {
        return Ok(url.to_string());
    }
    let mut u = parse(url)?;
    let mut pairs: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    // Only a set re-serializes the query: a pageQuery of no pairs ("&") leaves the address byte for byte
    let mut touched = false;
    // searchParams.set: the first with the name takes the value, the others go; else it is added
    let mut set = |key: &str, value: &str| match pairs.iter().position(|(k, _)| k == key) {
        Some(i) => {
            touched = true;
            pairs[i].1 = value.to_string();
            let mut at = 0;
            pairs.retain(|(k, _)| {
                at += 1;
                k != key || at - 1 == i
            });
        }
        None => {
            touched = true;
            pairs.push((key.to_string(), value.to_string()));
        }
    };
    if let Some(q) = page_query {
        for (key, v) in url::form_urlencoded::parse(q.strip_prefix('?').unwrap_or(q).as_bytes()) {
            set(&key, &v);
        }
    }
    if let Some(p) = page_param {
        set(p, k);
    }
    // `u.href` still: parsing alone normalizes (case, default port), as in JS
    if !touched {
        return Ok(u.to_string());
    }
    set_pairs(&mut u, &pairs);
    Ok(u.to_string())
}

/// Which picture an address is, whatever size or page view it was read at: its folders without the size ones
/// and its file name without size marks or query. /images/thumbs/68/710/87126471.jpeg?secure=a,1 and
/// /images/full/68/710/87126471.jpeg?secure=b,2 are both /images/68/710/87126471. The host is left out:
/// thumbnails and full sizes are often on different servers of the same site. None for an invalid address.
pub fn picture_identity(url: &str) -> Option<String> {
    let mut parts: Vec<String> = folders(url)
        .ok()?
        .into_iter()
        .filter(|d| !is_small_dir(d) && !is_big_dir(d))
        .collect();
    parts.push(stem(url).ok()?);
    Some(parts.join("/"))
}

/// A picture's file name: the first 12 hex digits of the sha1 of its bytes, then its extension (with the
/// dot). With a key set, mezzotint-core names by a keyed hash instead (`Key::content_id`).
pub fn content_name(buf: &[u8], ext: &str) -> String {
    format!("{}{ext}", &hex::encode(Sha1::digest(buf))[..12])
}

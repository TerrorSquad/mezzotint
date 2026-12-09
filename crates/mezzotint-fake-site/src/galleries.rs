//! Gallery software for the built-in families (`start_as`): a WordPress post, a Lychee album, a Piwigo album and a
//! plain listing page, each answering at its root the way that software answers a guest (ADR 0011 lists the
//! sources). Full sizes are pictures from the `picture()` generator; every smaller copy (WordPress's `-WxH` and
//! `-scaled` files, Lychee's `medium`/`thumb`, Piwigo's `i.php` derivatives) answers 403 and is counted like every
//! request, so a test can show it was never asked for.

use super::{FORMATS, Knobs, Reply, json_reply, page, picture, reply, typed};

/// The software a fake site answers as (`start_as`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// A WordPress post with a gallery block, its REST API (`/wp-json/wp/v2/media`), closed with `api_closed`.
    WordPress,
    /// Lychee's `/gallery/<album>` and its GET API (`/api/v2/Album::photos`, `Album::head`).
    Lychee,
    /// Piwigo's `/index.php?/category/<n>` and its web API (`/ws.php`).
    Piwigo,
    /// A plain listing page of galleries, two pages long (`/list`).
    Listing,
}

/// What a family's site holds beyond its fixed content.
#[derive(Clone, Debug, Default)]
pub struct Content {
    /// New galleries at the top of the listing's first page (a subscription's check finds them).
    pub added: u32,
}

/// WordPress: the post's attached pictures, how many the REST API gives a page whatever `per_page` asks, and the
/// one WordPress scaled down (its `source_url` is the `-scaled` copy, `media_details.original_image` the upload).
const WP_PICTURES: u32 = 9;
const WP_CAP: u32 = 5;
const WP_POST: u32 = 42;
const WP_SCALED: u32 = 3;
/// Lychee and Piwigo: an album of 10, one hidden from guests (Lychee's original without its address, Piwigo's
/// image without `element_url`), 4 a page.
const ALBUM: u32 = 10;
const ALBUM_CAP: u32 = 4;
const ALBUM_HIDDEN: u32 = 7;

fn ext(i: u32) -> &'static str {
    FORMATS[(i % 3) as usize]
}

fn param(query: &str, name: &str) -> Option<String> {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

fn num(query: &str, name: &str) -> Option<u32> {
    param(query, name).and_then(|v| v.parse().ok())
}

/// A full-size picture at `/<dir>/<i>.<ext>`.
fn full_picture(seed: &str, rest: &str) -> Option<Reply> {
    let (name, e) = rest.rsplit_once('.')?;
    let i: u32 = name.parse().ok()?;
    FORMATS
        .contains(&e)
        .then(|| typed(picture(seed, i, 800), &format!("image/{e}")))
}

/// The family's answer for `target`, `None` when it isn't one of its addresses.
pub(crate) fn route(f: Family, target: &str, k: &Knobs) -> Option<Reply> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    match f {
        Family::WordPress => wordpress(path, query, k),
        Family::Lychee => lychee(path, query),
        Family::Piwigo => piwigo(path, query),
        Family::Listing => listing(path, query, k),
    }
}

fn wordpress(path: &str, query: &str, k: &Knobs) -> Option<Reply> {
    const UPLOADS: &str = "/wp-content/uploads/2024/05/";
    if let Some(file) = path.strip_prefix(UPLOADS) {
        // `p3-scaled.jpg`, `p1-300x200.jpg`: the smaller copies WordPress makes, never the full size
        let stem = file.split('.').next().unwrap_or("");
        if stem.contains('-') {
            return Some(reply(403, "never asked for"));
        }
        return full_picture("wp", file.strip_prefix('p')?);
    }
    if path == "/wp-json/wp/v2/media" {
        if k.api_closed {
            return Some(json_reply(
                401,
                r#"{"code":"rest_not_logged_in","message":"You are not currently logged in.","data":{"status":401}}"#
                    .into(),
            ));
        }
        if num(query, "parent") != Some(WP_POST) {
            return Some(json_reply(200, "[]".into()));
        }
        let page_no = num(query, "page").unwrap_or(1).max(1);
        let ids: Vec<u32> = (1..=WP_PICTURES)
            .skip(((page_no - 1) * WP_CAP) as usize)
            .take(WP_CAP as usize)
            .collect();
        if ids.is_empty() {
            return Some(json_reply(
                400,
                r#"{"code":"rest_post_invalid_page_number","message":"The page number requested is larger than the number of pages available.","data":{"status":400}}"#.into(),
            ));
        }
        let items: Vec<String> = ids
            .iter()
            .map(|&i| {
                let e = ext(i);
                let (source, original) = if i == WP_SCALED {
                    (format!("{UPLOADS}p{i}-scaled.{e}"), format!(r#","original_image":"p{i}.{e}""#))
                } else {
                    (format!("{UPLOADS}p{i}.{e}"), String::new())
                };
                format!(
                    r#"{{"id":{},"media_type":"image","source_url":"{source}","media_details":{{"width":800,"height":600,"file":"2024/05/p{i}.{e}"{original},"sizes":{{"thumbnail":{{"source_url":"{UPLOADS}p{i}-150x150.{e}"}},"medium":{{"source_url":"{UPLOADS}p{i}-300x225.{e}"}}}}}}}}"#,
                    100 + i
                )
            })
            .collect();
        return Some(json_reply(200, format!("[{}]", items.join(","))));
    }
    if path.starts_with("/wp-json/") {
        return Some(json_reply(404, r#"{"code":"rest_no_route"}"#.into()));
    }
    // the post: its shortlink, its titles, and a gallery block whose links go straight to the files, except the
    // last, which goes to its attachment page
    let figures: String = (1..=WP_PICTURES)
        .map(|i| {
            let e = ext(i);
            let href = if i == WP_PICTURES {
                format!("/2024/05/a-day-out/p{i}/")
            } else {
                format!("{UPLOADS}p{i}.{e}")
            };
            format!(
                r#"<figure class="wp-block-image size-large"><a href="{href}"><img src="{UPLOADS}p{i}-300x225.{e}" alt=""></a></figure>"#
            )
        })
        .collect();
    Some(page(format!(
        r#"<html><head><meta property="og:title" content="A day out - Example blog"><link rel="shortlink" href="/?p={WP_POST}"></head><body><article><h1 class="entry-title">By the sea</h1><figure class="wp-block-gallery has-nested-images columns-3">{figures}</figure></article></body></html>"#
    )))
}

fn lychee(path: &str, query: &str) -> Option<Reply> {
    if let Some(rest) = path.strip_prefix("/uploads/original/") {
        return full_picture("lychee", rest);
    }
    if path.starts_with("/uploads/") {
        return Some(reply(403, "never asked for"));
    }
    if path.starts_with("/gallery/") {
        // a single-page app: the album is read through the API
        return Some(page(
            r#"<div id="app"></div><script src="/build/app.js"></script>"#.into(),
        ));
    }
    let album = param(query, "album_id");
    match path {
        "/api/v2/Album::head" => Some(match album.as_deref() {
            Some("summer24") => json_reply(
                200,
                r#"{"config":{"is_base_album":true},"resource":{"id":"summer24","title":"Summer walk","num_photos":10}}"#
                    .into(),
            ),
            _ => json_reply(404, r#"{"message":"Album not found"}"#.into()),
        }),
        "/api/v2/Album::photos" => {
            if album.as_deref() != Some("summer24") {
                return Some(json_reply(404, r#"{"message":"Album not found"}"#.into()));
            }
            let page_no = num(query, "page").unwrap_or(1).max(1);
            let photos: Vec<String> = (1..=ALBUM)
                .skip(((page_no - 1) * ALBUM_CAP) as usize)
                .take(ALBUM_CAP as usize)
                .map(|i| {
                    let e = ext(i);
                    let original = if i == ALBUM_HIDDEN {
                        "null".to_string()
                    } else {
                        format!(r#""/uploads/original/{i}.{e}""#)
                    };
                    format!(
                        r#"{{"id":"ph{i}","title":"Photo {i}","size_variants":{{"original":{{"type":0,"url":{original},"width":800,"height":600}},"medium":{{"type":3,"url":"/uploads/medium/{i}.jpg"}},"thumb":{{"type":6,"url":"/uploads/thumb/{i}.jpg"}}}}}}"#
                    )
                })
                .collect();
            let last = ALBUM.div_ceil(ALBUM_CAP);
            Some(json_reply(
                200,
                format!(
                    r#"{{"photos":[{}],"current_page":{page_no},"last_page":{last},"per_page":{ALBUM_CAP},"total":{ALBUM}}}"#,
                    photos.join(",")
                ),
            ))
        }
        _ => None,
    }
}

fn piwigo(path: &str, query: &str) -> Option<Reply> {
    if let Some(rest) = path.strip_prefix("/upload/2024/05/01/") {
        return full_picture("piwigo", rest);
    }
    if path == "/i.php" {
        return Some(reply(403, "never asked for"));
    }
    if path == "/index.php" && query.starts_with("/category/") {
        return Some(page(r#"<div id="thumbnails"><h2>Harbour</h2></div>"#.into()));
    }
    if path != "/ws.php" || param(query, "format").as_deref() != Some("json") {
        return None;
    }
    match param(query, "method").as_deref() {
        Some("pwg.session.getStatus") => Some(json_reply(
            200,
            r#"{"stat":"ok","result":{"username":"guest","status":"guest","theme":"modus","language":"en_GB","version":"15.0.0"}}"#.into(),
        )),
        Some("pwg.categories.getImages") => {
            if num(query, "cat_id") != Some(5) {
                return Some(json_reply(200, r#"{"stat":"fail","err":1002,"message":"Invalid parameters"}"#.into()));
            }
            let per = num(query, "per_page").unwrap_or(100).clamp(1, ALBUM_CAP);
            let page_no = num(query, "page").unwrap_or(0);
            let ids: Vec<u32> = (1..=ALBUM).skip((page_no * per) as usize).take(per as usize).collect();
            let images: Vec<String> = ids
                .iter()
                .map(|&i| {
                    let e = ext(i);
                    // an original guests may not see: no `element_url`, only the smaller sizes
                    let element = if i == ALBUM_HIDDEN {
                        String::new()
                    } else {
                        format!(r#""element_url":"/upload/2024/05/01/{i}.{e}","#)
                    };
                    let d = |t: &str| format!(r#""{t}":{{"url":"/i.php?/upload/2024/05/01/{i}-{t}.{e}","width":200,"height":150}}"#);
                    format!(
                        r#"{{"id":{i},"width":800,"height":600,{element}"name":"Photo {i}","derivatives":{{{},{},{}}}}}"#,
                        d("square"),
                        d("thumb"),
                        d("medium")
                    )
                })
                .collect();
            Some(json_reply(
                200,
                format!(
                    r#"{{"stat":"ok","result":{{"paging":{{"page":{page_no},"per_page":{per},"count":{},"total_count":"{ALBUM}"}},"images":[{}]}}}}"#,
                    ids.len(),
                    images.join(",")
                ),
            ))
        }
        _ => Some(json_reply(200, r#"{"stat":"fail","err":501,"message":"Missing parameters"}"#.into())),
    }
}

/// `/list` and `/list?page=2`: five galleries (`/gallery/1` … `/gallery/5`) among a repeat, a link with a fragment,
/// links that don't look like galleries and one to another site; `Content::added` more at the top of page 1
/// (`/gallery/101`, …).
fn listing(path: &str, query: &str, k: &Knobs) -> Option<Reply> {
    if path != "/list" {
        return path.starts_with("/gallery/").then(|| page("<h1>A gallery</h1>".into()));
    }
    let a = |href: &str, text: &str| format!(r#"<a href="{href}">{text}</a>"#);
    let body = if param(query, "page").as_deref() == Some("2") {
        [
            a("/gallery/4", "Four"),
            a("/gallery/1", "One again"),
            a("/gallery/5?ref=list", "not this shape"),
            a("/gallery/5", "Five"),
            r#"<a rel="prev" href="/list">Back</a>"#.to_string(),
        ]
        .concat()
    } else {
        let added: String = (0..k.content.added.min(50))
            .map(|n| a(&format!("/gallery/{}", 101 + n), "New"))
            .collect();
        [
            a("/about", "About"),
            added,
            a("/gallery/1", "One"),
            a("/gallery/2#comments", "Two"),
            a("/gallery/2", "Two"),
            a("/gallery/2/comments", "Comments"),
            a("http://other.example.com/gallery/9", "Elsewhere"),
            a("/gallery/3", "Three"),
            r#"<a rel="next" href="/list?page=2">Next</a>"#.to_string(),
        ]
        .concat()
    };
    Some(page(format!("<main>{body}</main>")))
}

//! Stillroom's sample plugin (ADR 0023): the one every plugin test runs, and the shape `docs/plugins.md` shows.
//! Two picture actions ("Tag as landscape", "Mirror copy"), a gallery action reading one page through `net`
//! ("Fetch example.org"), an importer of a `list.txt` folder, an exporter writing an `index.html` page and a toy
//! decoder for binary PPM (`P6`, plain and tiny, M25). Built by `tools/plugin-fixture.sh`.
//! ("Fetch example.org"), an importer of a `list.txt` folder and an exporter
//! writing an `index.html` page, and a site hook reading the fake site's plain albums (`/album/<n>`, `/albums`).
//! Built by `tools/plugin-fixture.sh`.

use std::fmt::Write as _;
use std::io::Cursor;

use exports::stillroom::plugin::decoder::{self, Image};
use exports::stillroom::plugin::exporter;
use exports::stillroom::plugin::importer::{self, NewGallery, PictureFrom};
use exports::stillroom::plugin::picture_action::{self, Target};
use exports::stillroom::plugin::site::{self, GalleryAnswer, Page, PageRequest, PictureRef, SiteAnswer};
use stillroom::plugin::net::{self, FetchKind, NetError};
use stillroom::plugin::types::{Error, Gallery};
use stillroom::plugin::{export, import, library, pictures, write};

wit_bindgen::generate!({
    path: "../../crates/mezzotint-plugins/wit",
    world: "plugin-decoder",
});

struct Sample;

fn why(e: Error) -> String {
    format!("{e:?}")
}

impl picture_action::Guest for Sample {
    fn run(action: String, target: Target) -> Result<(), String> {
        if action == "fetch-page" {
            return fetch_page();
        }
        let pictures = match target {
            Target::Pictures(p) => p,
            Target::Galleries(_) => return Err("this action works on pictures".into()),
        };
        match action.as_str() {
            "tag-landscape" => tag_landscape(&pictures),
            "mirror-copy" => mirror_copy(&pictures),
            _ => Err(format!("no action {action}")),
        }
    }
}

/// One page from the one host the manifest asks for; says which way it failed.
fn fetch_page() -> Result<(), String> {
    match net::get("https://example.org/", FetchKind::Page) {
        Ok(_) => Ok(()),
        Err(NetError::Denied) => Err("net denied".into()),
        Err(e) => Err(format!("net {e:?}")),
    }
}

/// Adds "landscape" to every picture wider than tall, keeping its other tags.
fn tag_landscape(pictures: &[u64]) -> Result<(), String> {
    for &p in pictures {
        let info = library::describe_picture(p).map_err(why)?;
        if info.width > info.height && !info.tags.iter().any(|t| t == "landscape") {
            let mut tags = info.tags;
            tags.push("landscape".into());
            write::set_picture_tags(p, &tags).map_err(why)?;
        }
    }
    Ok(())
}

/// A left-right mirrored copy of each picture, added (as PNG) to the picture's own gallery.
fn mirror_copy(pictures: &[u64]) -> Result<(), String> {
    for &p in pictures {
        let info = library::describe_picture(p).map_err(why)?;
        let bytes = pictures::read(p).map_err(why)?;
        let picture = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        picture
            .fliph()
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        write::add_picture(info.gallery, &out, "mirrored.png").map_err(why)?;
    }
    Ok(())
}

impl importer::Guest for Sample {
    /// `list.txt`: the gallery's title on the first line, then one picture name per line, in order.
    fn run(importer: String) -> Result<Vec<NewGallery>, String> {
        if importer != "list-txt" {
            return Err(format!("no importer {importer}"));
        }
        let list = import::read("list.txt").map_err(why)?;
        let list = String::from_utf8(list).map_err(|_| "list.txt isn't text".to_owned())?;
        let mut lines = list.lines().map(str::trim).filter(|l| !l.is_empty());
        let title = lines.next().ok_or("list.txt is empty")?.to_owned();
        let names: Vec<String> = import::entries().map_err(why)?.into_iter().map(|e| e.name).collect();
        let mut pictures = Vec::new();
        for name in lines {
            if !names.iter().any(|n| n == name) {
                return Err(format!("list.txt names {name}, which isn't there"));
            }
            pictures.push(PictureFrom::Entry(name.to_owned()));
        }
        Ok(vec![NewGallery {
            title,
            tags: vec!["imported".into()],
            pictures,
        }])
    }
}

impl exporter::Guest for Sample {
    /// Every picture of the chosen galleries, and an `index.html` listing them under their galleries' titles.
    fn run(exporter: String, galleries: Vec<Gallery>) -> Result<(), String> {
        if exporter != "index-html" {
            return Err(format!("no exporter {exporter}"));
        }
        let mut html = String::from("<!doctype html>\n<meta charset=\"utf-8\">\n<title>Galleries</title>\n");
        for (g, &gallery) in galleries.iter().enumerate() {
            let info = library::describe_gallery(gallery).map_err(why)?;
            let _ = writeln!(html, "<h2>{}</h2>", escape(&info.title));
            for (i, picture) in library::pictures(gallery).map_err(why)?.into_iter().enumerate() {
                let name = format!("g{}-{}.{}", g + 1, i + 1, extension(&picture.kind));
                export::write(&name, &pictures::read(picture.handle).map_err(why)?).map_err(why)?;
                let _ = writeln!(
                    html,
                    "<img src=\"{name}\" width=\"{}\" height=\"{}\">",
                    picture.width, picture.height
                );
            }
        }
        export::write("index.html", html.as_bytes()).map_err(why)
    }
}

/// A file extension from the library's kind, kept to plain letters and digits.
fn extension(kind: &str) -> String {
    let ext: String = kind.chars().filter(char::is_ascii_alphanumeric).take(8).collect();
    if ext.is_empty() { "bin".into() } else { ext }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

impl decoder::Guest for Sample {
    fn probe(format: String, head: Vec<u8>) -> bool {
        format == "ppm" && head.starts_with(b"P6")
    }

    /// A binary PPM with a maximum of 255: `P6`, width, height, 255, one whitespace, then RGB rows.
    fn decode(format: String, bytes: Vec<u8>, _max_side: Option<u32>) -> Result<Image, String> {
        if format != "ppm" {
            return Err(format!("no decoder {format}"));
        }
        let (fields, rest) = ppm_header(&bytes).ok_or("not a binary PPM")?;
        let [width, height, max] = fields;
        if max != 255 {
            return Err("only 8-bit PPM".into());
        }
        let pixels = (width as usize)
            .checked_mul(height as usize)
            .filter(|&n| n.checked_mul(3).is_some_and(|b| b <= rest.len()))
            .ok_or("the PPM is cut short")?;
        let mut rgba = Vec::with_capacity(pixels * 4);
        for px in rest[..pixels * 3].chunks_exact(3) {
            rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
        }
        Ok(Image { width, height, rgba })
    }
}

/// `P6`'s three numbers (width, height, maximum) and the bytes after the one whitespace that ends them. Comments
/// (`#` to the line's end) may come between the numbers.
fn ppm_header(bytes: &[u8]) -> Option<([u32; 3], &[u8])> {
    let mut at = bytes.strip_prefix(b"P6")?;
    let mut fields = [0u32; 3];
    for field in &mut fields {
        loop {
            match at.first()? {
                b'#' => at = &at[at.iter().position(|&b| b == b'\n')?..],
                b if b.is_ascii_whitespace() => at = &at[1..],
                _ => break,
            }
        }
        let digits = at.iter().take_while(|b| b.is_ascii_digit()).count();
        *field = std::str::from_utf8(&at[..digits]).ok()?.parse().ok()?;
        at = &at[digits..];
    }
    // exactly one whitespace byte before the pixels
    at.first().filter(|b| b.is_ascii_whitespace())?;
    Some((fields, &at[1..]))
}

impl site::Guest for Sample {
    /// The fake site's plain album: its page first, then the pictures it links (a photo `a<n>-<i>` is
    /// `/p/album<n>-<i>-800-0.<jpeg|png|webp>` at full size) and its next page; `/albums` lists the albums.
    fn read(site: String, address: String, pages: Vec<Page>) -> Result<SiteAnswer, String> {
        if site != "albums" {
            return Err(format!("no site {site}"));
        }
        let Some(page) = pages.into_iter().next() else {
            return Ok(SiteAnswer::Fetch(vec![PageRequest {
                url: address,
                json: false,
            }]));
        };
        let got = page.got?;
        if got.status != 200 {
            return Err(format!("the page answered {}", got.status));
        }
        let origin = origin(&got.url);
        let html = got.body;
        if address.ends_with("/albums") {
            let albums = attr_after(&html, "class=\"album\" href=\"")
                .into_iter()
                .map(|h| format!("{origin}{h}"))
                .collect();
            return Ok(SiteAnswer::Listing(albums));
        }
        const FORMATS: [&str; 3] = ["jpeg", "png", "webp"];
        let thumbs = attr_after(&html, "<img src=\"");
        let mut pictures = Vec::new();
        for (k, href) in attr_after(&html, "class=\"photo\" href=\"").into_iter().enumerate() {
            let Some((n, i)) = href.strip_prefix("/photo/a").and_then(|r| r.split_once('-')) else {
                continue;
            };
            let Ok(i_num) = i.parse::<usize>() else { continue };
            pictures.push(PictureRef {
                full: format!("{origin}/p/album{n}-{i}-800-0.{}", FORMATS[i_num % 3]),
                thumb: thumbs.get(k).map(|t| format!("{origin}{t}")),
                name: None,
            });
        }
        let title = html
            .split("<h1 class=\"title\">")
            .nth(1)
            .and_then(|r| r.split("</h1>").next())
            .map(str::to_owned);
        let next = attr_after(&html, "rel=\"next\" href=\"")
            .into_iter()
            .next()
            .map(|h| format!("{origin}{h}"));
        Ok(SiteAnswer::Gallery(GalleryAnswer {
            title,
            tags: vec!["sample".into()],
            pictures,
            next,
        }))
    }
}

/// `scheme://host[:port]` of an address.
fn origin(url: &str) -> String {
    let after = url.find("://").map_or(0, |i| i + 3);
    let end = url[after..].find('/').map_or(url.len(), |i| after + i);
    url[..end].to_owned()
}

/// Every attribute value that follows `marker` (which ends with the opening quote).
fn attr_after(html: &str, marker: &str) -> Vec<String> {
    html.split(marker)
        .skip(1)
        .filter_map(|r| r.split('"').next())
        .map(str::to_owned)
        .collect()
}

export!(Sample);

//! Folders other programs leave, written into a temporary folder for Import's tests (M48 Task 3): an Eagle library,
//! a Hydrus export with `.txt` sidecars and a gallery-dl folder with `.json` ones. Shared with mezzotint-app's tests
//! (its `tests/common` includes this file), so the window and the walks plan the same shapes the core tests read.
#![allow(dead_code, clippy::unwrap_used)]

use serde_json::json;
use std::path::{Path, PathBuf};

/// A small PNG of its own colour.
pub fn shade_png(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(9, 7, image::Rgb([shade, 255 - shade, 120]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// The source address of the Eagle picture `one`.
pub const EAGLE_URL: &str = "https://example.org/eagle/one";

/// `<dir>/Pictures.library`: folders Trips (with a note) and Trips / Beach inside it, and an empty one; items `one`
/// (Trips, btime 300, tags sea and sun, star 4, an `url` and an annotation), `two` (Trips, btime 100), `three` (in
/// Beach and Trips: lands in Beach only), `four` (in no folder: the "Pictures" gallery), `gone` (Trips, deleted)
/// and `words` (Trips, a text file, not a picture).
pub fn eagle_library(dir: &Path) -> PathBuf {
    let lib = dir.join("Pictures.library");
    std::fs::create_dir_all(lib.join("images")).unwrap();
    let folders = json!({
        "folders": [
            { "id": "F1", "name": "Trips", "description": "Summer trips", "children": [
                { "id": "F2", "name": "Beach", "children": [] }
            ] },
            { "id": "F3", "name": "Empty", "children": [] }
        ],
        "smartFolders": [],
        "applicationVersion": "4.0.0"
    });
    std::fs::write(lib.join("metadata.json"), folders.to_string()).unwrap();
    let items = [
        json!({ "id": "ONE", "name": "one", "ext": "png", "btime": 300, "tags": ["sea", "sun"], "star": 4,
                "url": EAGLE_URL, "annotation": "Taken at dawn", "folders": ["F1"], "isDeleted": false }),
        json!({ "id": "TWO", "name": "two", "ext": "png", "btime": 100, "tags": [], "folders": ["F1"],
                "isDeleted": false }),
        json!({ "id": "THREE", "name": "three", "ext": "png", "btime": 200, "tags": ["sand"],
                "folders": ["F2", "F1"], "isDeleted": false }),
        json!({ "id": "FOUR", "name": "four", "ext": "png", "btime": 400, "folders": [], "isDeleted": false }),
        json!({ "id": "GONE", "name": "gone", "ext": "png", "btime": 50, "folders": ["F1"], "isDeleted": true }),
        json!({ "id": "WORDS", "name": "words", "ext": "txt", "btime": 60, "folders": ["F1"], "isDeleted": false }),
    ];
    for (i, item) in items.iter().enumerate() {
        let id = item["id"].as_str().unwrap();
        let info = lib.join("images").join(format!("{id}.info"));
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(info.join("metadata.json"), item.to_string()).unwrap();
        let file = format!("{}.{}", item["name"].as_str().unwrap(), item["ext"].as_str().unwrap());
        let bytes = if item["ext"] == "txt" {
            b"just words".to_vec()
        } else {
            shade_png(u8::try_from(30 + i * 30).unwrap())
        };
        std::fs::write(info.join(file), bytes).unwrap();
    }
    lib
}

/// `<dir>/Hydrus`: `a.png` with `a.png.txt` (two tags and a source address), `b.png` with `b.png.txt` (one tag).
pub fn hydrus_folder(dir: &Path) -> PathBuf {
    let src = dir.join("Hydrus");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), shade_png(11)).unwrap();
    std::fs::write(
        src.join("a.png.txt"),
        "creator:someone\nblue sky\nhttps://example.org/post/1\n\n",
    )
    .unwrap();
    std::fs::write(src.join("b.png"), shade_png(12)).unwrap();
    std::fs::write(src.join("b.png.txt"), "meadow\n").unwrap();
    src
}

/// `<dir>/site`: `a.png` with `a.png.json` (tags as a list, and other keys), `b.png` with `b.png.json` (tags as one
/// string).
pub fn gallery_dl_folder(dir: &Path) -> PathBuf {
    let src = dir.join("site");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.png"), shade_png(21)).unwrap();
    let a = json!({ "id": 5, "tags": ["cat", "dog"], "title": "Not a tag", "url": "https://example.org/a.png",
                    "category": "example" });
    std::fs::write(src.join("a.png.json"), a.to_string()).unwrap();
    std::fs::write(src.join("b.png"), shade_png(22)).unwrap();
    std::fs::write(src.join("b.png.json"), json!({ "tags": "red green" }).to_string()).unwrap();
    src
}

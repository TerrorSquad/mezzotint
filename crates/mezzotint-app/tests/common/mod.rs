//! A small library written through `write_stored`, in the library format, for the window tests.
#![allow(dead_code, clippy::unwrap_used)]

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{Env, MezzotintApp};
use mezzotint_core::key::{Key, content_id};
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The folders other programs leave (an Eagle library, Hydrus and gallery-dl sidecars): core's own helpers, so the
/// window plans the same shapes core's tests read.
#[path = "../../../mezzotint-core/tests/common/ways_in.rs"]
pub mod ways_in;

/// `<dir>/data` with `galleries` (name, picture count): small solid-colour PNGs named by content id, a
/// `gallery.json` with a source and each file's offset and size, and `key-check` when `key` is given. With a key,
/// a gallery's folder is a 10-character id and its name the `title`, as the library format has them.
pub fn library(dir: &Path, key: Option<&str>, galleries: &[(&str, usize)]) -> PathBuf {
    library_painted(dir, key, galleries, &|i, rgb| {
        image::RgbImage::from_pixel(8 + u32::try_from(i % 5).unwrap(), 6, image::Rgb(rgb))
    })
}

/// `library`, with each picture drawn by `paint(index in its gallery, its own colour)`.
pub fn library_painted(
    dir: &Path,
    key: Option<&str>,
    galleries: &[(&str, usize)],
    paint: &dyn Fn(usize, [u8; 3]) -> image::RgbImage,
) -> PathBuf {
    let key = key.map(|k| Key::parse(k).unwrap());
    let key = key.as_ref();
    let data = dir.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    if let Some(k) = key {
        write_stored(&data.join("key-check"), mezzotint_core::key::CHECK_TEXT, Some(k)).unwrap();
    }
    let mut shade = 0u8;
    for (g, (name, count)) in galleries.iter().enumerate() {
        let folder = key.map_or_else(
            || (*name).to_string(),
            |k| k.name_hmac(name.as_bytes())[..10].to_string(),
        );
        let gdir = data.join("images").join(&folder);
        std::fs::create_dir_all(&gdir).unwrap();
        let files: Vec<_> = (0..*count)
            .map(|i| {
                shade = shade.wrapping_add(7);
                let picture = paint(i, [shade, 255 - shade, 90]);
                let (w, h) = picture.dimensions();
                let png = png(&picture);
                let file = format!("{}.png", content_id(&png, key));
                write_stored(&gdir.join(&file), &png, key).unwrap();
                json!({ "file": file, "width": w, "height": h, "offset": i,
                        "src": format!("https://example.com/{name}/{i}.png") })
            })
            .collect();
        let mut meta = json!({
            "sources": [{ "url": format!("https://example.com/{name}"),
                          "scrapedAt": format!("2026-01-{:02}T10:00:00.000Z", g + 1) }],
            "files": files,
        });
        if key.is_some() {
            meta["title"] = json!(name);
        }
        write_stored(&gdir.join("gallery.json"), meta.to_string().as_bytes(), key).unwrap();
    }
    data
}

fn png(picture: &image::RgbImage) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// An environment with only these variables, plus a temp `HOME` and `XDG_CONFIG_HOME` so the remembered folder is the
/// test's own.
pub fn env(home: &Path, vars: &[(&str, &str)]) -> Env {
    let mut map: HashMap<String, String> = vars.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
    map.insert("HOME".into(), home.to_str().unwrap().into());
    map.insert("XDG_CONFIG_HOME".into(), home.join("config").to_str().unwrap().into());
    // never the developer's own .env: an empty one stands in
    let empty = home.join("empty.env");
    std::fs::write(&empty, "").unwrap();
    map.entry("MEZZOTINT_ENV_FILE".into())
        .or_insert_with(|| empty.to_str().unwrap().into());
    Arc::new(move |k| map.get(k).cloned())
}

pub fn start(cx: &mut TestAppContext, env: Env) -> (Entity<MezzotintApp>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        mezzotint_app::app::bind_keys(cx);
    });
    let (view, cx) = cx.add_window_view(|window, cx| {
        let mut app = MezzotintApp::new(env, cx);
        app.attach(window, cx);
        app
    });
    cx.run_until_parked();
    (view, cx)
}

/// Scrolls Settings until the control `id` is wholly in the window (rows grow as milestones add them).
pub fn settings_into_view(cx: &mut VisualTestContext, id: &'static str) {
    use gpui_kit::test::TestWindowExt as _;
    for _ in 0..40 {
        let (bottom, height) =
            cx.update(|window, _| (window.find(id).bounds().bottom(), window.viewport_size().height));
        if bottom <= height {
            return;
        }
        cx.update(|window, cx| {
            window.scroll(
                "settings",
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-100.))),
                cx,
            );
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
    panic!("{id} never came into view");
}

/// Opens the bulk bar's More menu (the … beside Done) and clicks its row `label` (a greyed-out row does nothing);
/// false when there is no such row. The menu is closed after.
pub fn bulk_more(cx: &mut VisualTestContext, label: &str) -> bool {
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("bulk-more", cx);
    });
    cx.run_until_parked();
    let row = cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some(label))
            .map(|e| e.bounds().center())
    });
    if let Some(at) = row {
        cx.simulate_click(at, gpui_kit::Modifiers::none());
        cx.run_until_parked();
    }
    // a greyed-out row leaves the menu open: close it, so the next Esc stops picking as it would
    let open = cx.update(|window, cx| {
        window.render_frame(cx);
        !window.find_all_by_role(gpui_kit::Role::MenuItem).is_empty()
    });
    if open {
        cx.simulate_keystrokes("escape");
    }
    for _ in 0..2 {
        cx.update(gpui_kit::test::TestWindowExt::render_frame);
        cx.run_until_parked();
    }
    row.is_some()
}

/// Whether the system's real platform (its text system and headless renderer) can start in this test. GPUI's Mac
/// platform must be made on the process's main thread, which a test thread never is, so on a Mac it says why and
/// the test passes without drawing; Linux (CI, `mise run screens`) always runs it. Upstream:
/// <https://github.com/zed-industries/zed/issues/67713> (drop the Mac skip once that is fixed).
pub fn real_platform_here(test: &str) -> bool {
    if cfg!(target_os = "macos") {
        println!(
            "{test}: skipped, GPUI's Mac platform can't start on a test thread (Linux CI and `mise run screens` run it)"
        );
        return false;
    }
    true
}

/// Adds `bytes` as the last picture of gallery `name` in a plain `library` (named by content id, with `ext`), its
/// listed size `w` x `h`.
pub fn add_picture(data: &Path, name: &str, bytes: &[u8], ext: &str, (w, h): (u32, u32)) {
    let gdir = data.join("images").join(name);
    let file = format!("{}.{ext}", content_id(bytes, None));
    std::fs::write(gdir.join(&file), bytes).unwrap();
    let meta_path = gdir.join("gallery.json");
    let mut meta: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta_path).unwrap()).unwrap();
    let files = meta["files"].as_array_mut().unwrap();
    let offset = files.len();
    files.push(json!({ "file": file, "width": w, "height": h, "offset": offset }));
    std::fs::write(&meta_path, meta.to_string()).unwrap();
}

/// `gpui_kit::open_window` on a headless context, run to the end: since gpui-kit 0.13 it opens on a task.
pub fn open_headless<V: gpui_kit::Render>(
    cx: &mut gpui_kit::HeadlessAppContext,
    options: gpui_kit::WindowOptions,
    build: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> gpui_kit::Entity<V> + 'static,
) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<V>) {
    let opening = cx.update(|cx| gpui_kit::open_window(options, cx, build));
    cx.run_until_parked();
    cx.foreground_executor().block_on(opening).unwrap()
}

/// Right-clicks `id` and returns the rows of the menu it opens (none when it offers no menu), then closes it.
pub fn menu_rows(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Vec<String> {
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    });
    cx.run_until_parked();
    let rows: Vec<String> = cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(gpui_kit::Role::MenuItem)
            .into_iter()
            .filter_map(|e| e.label().map(String::from))
            .collect()
    });
    if !rows.is_empty() {
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
    rows
}

/// Right-clicks `id` and clicks its menu's row `label`; false when there is no such row (the menu is closed then).
pub fn menu_pick(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>, label: &str) -> bool {
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(id, cx);
    });
    cx.run_until_parked();
    let row = cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some(label))
            .map(|e| e.bounds().center())
    });
    match row {
        Some(at) => cx.simulate_click(at, gpui_kit::Modifiers::none()),
        None => cx.simulate_keystrokes("escape"),
    }
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(gpui_kit::test::TestWindowExt::render_frame);
    }
    row.is_some()
}

/// The address row `id`'s menu run both ways: what **Open in browser** opened and what **Copy address** copied.
pub fn open_and_copy(
    cx: &mut VisualTestContext,
    id: impl Into<gpui_kit::ElementId>,
) -> (Option<String>, Option<String>) {
    let id = id.into();
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
    let opened = menu_pick(cx, id.clone(), "Open in browser")
        .then(|| cx.opened_url())
        .flatten();
    let copied = menu_pick(cx, id, "Copy address")
        .then(|| cx.read_from_clipboard().and_then(|c| c.text()))
        .flatten()
        .filter(|t| !t.is_empty());
    (opened, copied)
}

//! The search boxes: fields and negation on every grid, the error line, the pause before asking and newest-wins
//! answers, Show pictures across the library, "Starred only" as the query, and the Help table from the parser's own.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::component::input::InputState;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::listing::SEARCH_PAUSE;
use mezzotint_app::pictures::PicturesView;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::query::{FIELDS, parse};
use mezzotint_core::query_sql::PictureScope;
use std::path::Path;
use std::time::Duration;

fn open_lib(data: &Path) -> OpenLibrary {
    let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, None).unwrap();
    lib.sync().unwrap();
    lib
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// The app on `data`, showing `screen`, drawn.
fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    screen: Screen,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    view.update(cx, |app, cx| app.go(screen, cx));
    frames(cx);
    (view, cx)
}

fn galleries(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.read_with(cx, |app, _| app.galleries.clone()).unwrap()
}

fn pictures(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PicturesView> {
    view.read_with(cx, |app, _| app.pictures.clone()).unwrap()
}

/// Replaces the box's text by typing `text` into it (no pause waited).
fn type_into(input: &Entity<InputState>, text: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
    });
    cx.simulate_input(text);
}

/// Types `text` and waits the pause out, so the answer is in.
fn search(input: &Entity<InputState>, text: &str, cx: &mut VisualTestContext) {
    type_into(input, text, cx);
    cx.executor().advance_clock(SEARCH_PAUSE);
    frames(cx);
}

fn shown_galleries(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<String> {
    let mut names: Vec<String> = grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect());
    names.sort();
    names
}

fn shown_pictures(grid: &Entity<PicturesView>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    grid.read_with(cx, |g, _| {
        g.shown
            .iter()
            .map(|&i| (g.items[i].0.clone(), g.items[i].1.file.clone()))
            .collect()
    })
}

/// alpha (title, plus a tag), beta (from www.example.org, a note) and gamma.
fn three(dir: &Path) -> std::path::PathBuf {
    let data = common::library(dir, None, &[("alpha", 2), ("beta", 2), ("gamma", 2)]);
    let images = data.join("images");
    let meta = images.join("beta/gallery.json");
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta).unwrap()).unwrap();
    v["sources"][0]["url"] = "https://www.example.org/b".into();
    std::fs::write(&meta, v.to_string()).unwrap();
    std::fs::write(images.join("beta/note.txt"), "By the sea").unwrap();
    std::fs::write(images.join("gamma/tags.json"), r#"["Sunset"]"#).unwrap();
    data
}

#[gpui_kit::test]
fn galleries_search_syntax(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = three(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    for (text, want) in [
        ("site:example.org", &["beta"][..]),
        ("-site:example.org", &["alpha", "gamma"]),
        // a plain word, as the galleries search always had it: title, tag, source, note
        ("ALP", &["alpha"]),
        ("sunset", &["gamma"]),
        ("example.com/gamma", &["gamma"]),
        ("sea", &["beta"]),
        ("-sea a", &["alpha", "gamma"]),
    ] {
        search(&input, text, cx);
        assert_eq!(shown_galleries(&grid, cx), want, "{text:?}");
    }
}

/// alpha's fifth picture is 2400 px wide; beta's are small.
fn wide(dir: &Path) -> std::path::PathBuf {
    common::library_painted(dir, None, &[("alpha", 5), ("beta", 2)], &|i, rgb| {
        image::RgbImage::from_pixel(if i == 4 { 2400 } else { 8 }, 6, image::Rgb(rgb))
    })
}

#[gpui_kit::test]
fn parse_error_keeps_last_result(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = wide(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "w>2000", cx);
    assert_eq!(shown_galleries(&grid, cx), ["alpha"]);
    // "2000" taken away in one edit
    cx.simulate_keystrokes("shift-left shift-left shift-left shift-left backspace");
    cx.executor().advance_clock(SEARCH_PAUSE);
    frames(cx);
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "w>");
    let line = grid.read_with(cx, |g, _| g.filter.error_line()).unwrap();
    assert_eq!(line, "In \u{201c}w>\u{201d}: Width needs a number, for example w>=2000");
    cx.update(|window, _| assert!(window.try_find("search-error").is_some()));
    assert_eq!(shown_galleries(&grid, cx), ["alpha"], "the last good result stays");
    // Show pictures waits for a search that reads
    assert!(!grid.read_with(cx, |g, _| g.available("galleries.show_pictures")));
    cx.simulate_input("5");
    cx.executor().advance_clock(SEARCH_PAUSE);
    frames(cx);
    assert_eq!(shown_galleries(&grid, cx), ["alpha", "beta"], "w>5: fixed, asked again");
    cx.update(|window, _| assert!(window.try_find("search-error").is_none()));
}

/// The line under the box names the term that is wrong, as typed, never "at character 11" (M32 review finding 6).
#[gpui_kit::test]
fn search_error_names_term(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = wide(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "alpha sitee:x", cx);
    let line = grid.read_with(cx, |g, _| g.filter.error_line()).unwrap();
    assert!(line.contains("\u{201c}sitee:x\u{201d}"), "{line}");
    assert!(line.contains("did you mean site:?"), "{line}");
    assert!(!line.contains("character"), "{line}");
    cx.update(|window, _| assert!(window.try_find("search-error").is_some()));
}

#[gpui_kit::test]
fn stale_result_dropped(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = three(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    // the first query answers last
    grid.update(cx, |g, _| g.filter.delay_next = Some(Duration::from_millis(500)));
    search(&input, "alpha", cx);
    search(&input, "gamma", cx);
    assert_eq!(shown_galleries(&grid, cx), ["gamma"]);
    cx.executor().advance_clock(Duration::from_millis(500));
    frames(cx);
    assert_eq!(grid.read_with(cx, |g, _| g.filter.runs), 2, "both ran");
    assert_eq!(
        shown_galleries(&grid, cx),
        ["gamma"],
        "the late answer for alpha was dropped"
    );
}

#[gpui_kit::test]
fn debounce(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = three(d.path());
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    type_into(&input, "", cx);
    for c in ["g", "a", "m", "m", "a"] {
        cx.simulate_input(c);
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
    }
    assert_eq!(grid.read_with(cx, |g, _| g.filter.runs), 0, "still typing");
    assert_eq!(shown_galleries(&grid, cx).len(), 3, "nothing asked yet");
    cx.executor().advance_clock(SEARCH_PAUSE);
    frames(cx);
    assert_eq!(
        grid.read_with(cx, |g, _| g.filter.runs),
        1,
        "one query for five characters"
    );
    assert_eq!(shown_galleries(&grid, cx), ["gamma"]);
}

/// alpha: 4 pictures, the even ones portrait.
fn shapes(dir: &Path) -> std::path::PathBuf {
    common::library_painted(dir, None, &[("alpha", 4), ("beta", 2)], &|i, rgb| {
        let (w, h) = if i % 2 == 0 { (8, 12) } else { (12, 8) };
        image::RgbImage::from_pixel(w, h, image::Rgb(rgb))
    })
}

fn portraits(lib: &OpenLibrary, gallery: &str) -> Vec<(String, String)> {
    lib.pictures(gallery)
        .unwrap()
        .into_iter()
        .filter(|p| p.height > p.width)
        .map(|p| (gallery.to_string(), p.file))
        .collect()
}

#[gpui_kit::test]
fn pictures_search_in_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let want = portraits(&open_lib(&data), "alpha");
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    assert_eq!(shown_pictures(&grid, cx).len(), 4);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "shape:portrait", cx);
    assert_eq!(shown_pictures(&grid, cx), want);
    search(&input, "-shape:portrait", cx);
    assert_eq!(shown_pictures(&grid, cx).len(), 2);
    search(&input, "shape:square", cx);
    cx.update(|window, _| assert!(window.try_find("empty-search").is_some()));
    cx.update(|window, cx| window.click("clear-search", cx));
    frames(cx);
    assert_eq!(shown_pictures(&grid, cx).len(), 4);
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "");
}

#[gpui_kit::test]
fn in_starred(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let want = {
        let lib = open_lib(&data);
        for g in ["alpha", "beta"] {
            for p in lib.pictures(g).unwrap() {
                lib.set_starred(g, &p.file, true).unwrap();
            }
        }
        portraits(&lib, "alpha")
    };
    let (view, cx) = open(cx, &data, d.path(), Screen::Starred);
    let grid = pictures(&view, cx);
    assert_eq!(shown_pictures(&grid, cx).len(), 6);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "shape:portrait", cx);
    let mut got = shown_pictures(&grid, cx);
    got.sort();
    let mut want = want;
    want.extend(portraits(&open_lib(&data), "beta"));
    want.sort();
    assert_eq!(got, want);
}

#[gpui_kit::test]
fn show_pictures_library_wide(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2), ("beta", 3)]);
    // one JPEG among beta's PNGs
    let mut jpg = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(9, 9, image::Rgb([1, 2, 3]))
        .write_to(&mut jpg, image::ImageFormat::Jpeg)
        .unwrap();
    std::fs::write(data.join("images/beta/abcdef012345.jpg"), jpg.into_inner()).unwrap();
    let want = open_lib(&data)
        .pictures_matching(
            &PictureScope::Library,
            &parse("type:png").unwrap(),
            &jiff::ZonedDateTime::now(),
        )
        .unwrap();
    assert_eq!(want.len(), 5);
    let (view, cx) = open(cx, &data, d.path(), Screen::Galleries);
    let grid = galleries(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "type:png", cx);
    // in the toolbar's More menu
    cx.update(|window, cx| window.click("galleries-more", cx));
    frames(cx);
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        let row = window
            .find_all_by_role(gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some("Show pictures"))
            .unwrap();
        row.bounds().center()
    });
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Search("type:png".into())
    );
    let grid = pictures(&view, cx);
    assert_eq!(shown_pictures(&grid, cx), want, "every PNG, in library order");
    grid.read_with(cx, |g, cx| {
        assert_eq!(g.title, mezzotint_app::app::SEARCH_TITLE);
        assert_eq!(g.search.read(cx).value(), "type:png", "its box holds the search");
    });
    // the box there searches the library too
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "type:jpg", cx);
    assert_eq!(
        shown_pictures(&grid, cx),
        [("beta".to_string(), "abcdef012345.jpg".to_string())]
    );
}

/// Show pictures for "starred" keeps the screen's name as its title, typed again or not: the query reads in the box
/// and its chips, never as a lower-case title beside "27 starred" (M32 review finding 9).
#[gpui_kit::test]
fn starred_search_title(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), Screen::Search("starred".into()));
    let grid = pictures(&view, cx);
    let title = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            gpui_kit::base::test_support::texts(window)
                .iter()
                .any(|t| t.text() == mezzotint_app::app::SEARCH_TITLE)
        })
    };
    assert_eq!(
        grid.read_with(cx, |g, _| g.title.clone()),
        mezzotint_app::app::SEARCH_TITLE
    );
    assert!(title(cx), "drawn as the title");
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "starred w>10", cx);
    assert_eq!(
        grid.read_with(cx, |g, _| g.title.clone()),
        mezzotint_app::app::SEARCH_TITLE
    );
    assert!(title(cx), "still the title after typing");
}

#[gpui_kit::test]
fn starred_toggle_is_the_query(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let first = {
        let lib = open_lib(&data);
        let first = lib.pictures("alpha").unwrap()[0].file.clone();
        lib.set_starred("alpha", &first, true).unwrap();
        first
    };
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| window.click("filter-toggle", cx));
    frames(cx);
    cx.update(|window, cx| window.click("filter-starred", cx));
    frames(cx);
    assert_eq!(
        input.read_with(cx, |s, _| s.value().to_string()),
        "starred",
        "the toggle wrote it"
    );
    assert_eq!(shown_pictures(&grid, cx), [("alpha".to_string(), first)]);
    search(&input, "-starred", cx);
    assert!(!grid.read_with(cx, |g, _| g.starred_only()));
    cx.update(|window, _| assert_eq!(window.find("filter-starred").checked(), Some(false)));
    assert_eq!(shown_pictures(&grid, cx).len(), 2);
    search(&input, "starred", cx);
    cx.update(|window, _| {
        assert_eq!(
            window.find("filter-starred").checked(),
            Some(true),
            "typed: the toggle follows"
        );
    });
}

#[gpui_kit::test]
fn select_all_acts_on_filtered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = shapes(d.path());
    let want = portraits(&open_lib(&data), "alpha");
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "shape:portrait", cx);
    cx.update(|window, cx| grid.update(cx, |g, cx| g.pick_all(window, cx)));
    frames(cx);
    cx.update(|window, cx| window.click("bulk-star", cx));
    frames(cx);
    let mut starred: Vec<String> = open_lib(&data)
        .pictures("alpha")
        .unwrap()
        .into_iter()
        .filter(|p| p.starred)
        .map(|p| p.file)
        .collect();
    starred.sort();
    let mut want: Vec<String> = want.into_iter().map(|(_, f)| f).collect();
    want.sort();
    assert_eq!(starred, want, "only the shown pictures");
}

#[test]
fn search_syntax_topic_generated() {
    let table = mezzotint_app::help::syntax_table();
    let rows: Vec<&str> = table.lines().filter(|l| l.starts_with("| ")).skip(2).collect();
    assert_eq!(rows.len(), FIELDS.len());
    for (row, f) in rows.iter().zip(FIELDS) {
        assert!(row.contains(f.example) && row.contains(f.meaning), "{row}");
    }
    assert!(mezzotint_app::help::topic("search-syntax").is_some());
}

#[gpui_kit::test]
fn unstarred_only_drops_a_new_star(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    let input = grid.read_with(cx, |g, _| g.search.clone());
    search(&input, "-starred", cx);
    assert_eq!(shown_pictures(&grid, cx).len(), 3);
    let first = grid.read_with(cx, |g, _| g.shown[0]);
    grid.update(cx, |g, cx| g.toggle_star(first, cx));
    // at once, before the index is asked again
    assert_eq!(shown_pictures(&grid, cx).len(), 2);
}

#[gpui_kit::test]
fn search_box_stays_while_selecting(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    cx.update(|window, cx| grid.update(cx, |g, cx| g.start_selecting(window, cx)));
    frames(cx);
    assert!(grid.read_with(cx, |g, _| g.selecting));
    cx.update(|window, _| {
        assert!(window.try_find("bulk-star").is_some(), "picking");
        assert!(
            window
                .elements()
                .iter()
                .any(|e| e.placeholder() == Some("Search pictures")),
            "the search box stays"
        );
    });
}

#[gpui_kit::test]
fn play_mix_keys_leave_out_search(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), Screen::Gallery("alpha".into()));
    let texts = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.update(cx, |app, cx| {
            app.cheat_sheet = true;
            cx.notify();
        });
        frames(cx);
        let all: Vec<String> = cx.update(|window, cx| {
            // the app isn't inside gpui-kit's Root, which would forget the last frame's text
            gpui_kit::base::test_support::begin_frame(window);
            window.render_frame(cx);
            gpui_kit::base::test_support::texts(window)
                .iter()
                .map(|t| t.text().to_string())
                .collect()
        });
        view.update(cx, |app, cx| {
            app.cheat_sheet = false;
            cx.notify();
        });
        frames(cx);
        all
    };
    assert!(
        texts(&view, cx).iter().any(|t| t == "Search pictures"),
        "a gallery has a search"
    );
    let mix = mezzotint_app::pictures::PlaySource::Galleries(vec!["alpha".into()]);
    view.update(cx, |app, cx| app.go(Screen::Play(mix), cx));
    frames(cx);
    assert!(
        !texts(&view, cx).iter().any(|t| t == "Search pictures"),
        "a mix has none"
    );
}

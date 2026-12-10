//! The window's zoom: its keys step and stop at the ends, it is saved and read back, it sits in the View menu and
//! the palette, and the toolbars still fit at either end.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use mezzotint_app::actions;
use mezzotint_app::app::MezzotintApp;
use mezzotint_app::look::{TextSize, Zoom};
use std::path::Path;

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn zoom(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> u16 {
    view.read_with(cx, |a, _| a.prefs.appearance.zoom.get())
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    frames(cx);
}

/// Zoom in and out step by 10 % from 100 %, stop at 200 % and 50 %, say so in a toast, scale the rem, and Actual
/// size goes back to 100 %. `+` (shift-=) zooms in as `=` does.
#[gpui_kit::test]
fn keys_step_clamp_and_toast(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    // wide enough that no zoom here is fitted down (`Zoom::fitted`)
    cx.simulate_resize(size(px(2048.), px(900.)));
    frames(cx);
    assert_eq!(zoom(&view, cx), 100);
    let rem = cx.update(|window, _| window.rem_size());
    keys("secondary-=", cx);
    assert_eq!(zoom(&view, cx), 110);
    assert_eq!(toast(&view, cx).as_deref(), Some("Zoom 110%"));
    assert_eq!(cx.update(|window, _| window.rem_size()), rem * 1.1);
    keys("secondary-shift-=", cx);
    assert_eq!(zoom(&view, cx), 120, "+ zooms in too");
    for _ in 0..12 {
        keys("secondary-=", cx);
    }
    assert_eq!(zoom(&view, cx), 200);
    assert_eq!(toast(&view, cx).as_deref(), Some("Zoom 200%"));
    keys("secondary-0", cx);
    assert_eq!(zoom(&view, cx), 100);
    assert_eq!(cx.update(|window, _| window.rem_size()), rem);
    for _ in 0..8 {
        keys("secondary--", cx);
    }
    assert_eq!(zoom(&view, cx), 50);
    assert_eq!(toast(&view, cx).as_deref(), Some("Zoom 50%"));
}

/// In a window too narrow for the asked zoom, the toast says what is drawn: 200 % asked at 1024 px reads "Zoom 200%
/// (fits as N% at this width)", never a bare 200 %.
#[gpui_kit::test]
fn toast_says_fitted_zoom(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    cx.simulate_resize(size(px(1024.), px(700.)));
    frames(cx);
    for _ in 0..10 {
        keys("secondary-=", cx);
    }
    assert_eq!(zoom(&view, cx), 200);
    let said = toast(&view, cx).unwrap();
    assert!(said.starts_with("Zoom 200% (fits as "), "{said}");
    assert!(said.ends_with("% at this width)"), "{said}");
}

/// The zoom lands in `prefs.json` under `appearance`, and a restart draws at it.
#[gpui_kit::test]
fn zoom_saved_and_restored(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    keys("secondary-= secondary-=", cx);
    // the save runs off the UI thread
    std::thread::sleep(std::time::Duration::from_millis(150));
    cx.run_until_parked();
    let raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("mezzotint/prefs.json")).unwrap()).unwrap();
    assert_eq!(raw["appearance"]["zoom"], serde_json::json!(1.2));
    let prefs = view.read_with(cx, |a, _| {
        mezzotint_app::prefs::Prefs::load(a.library.as_ref().unwrap())
    });
    assert_eq!(prefs.appearance.zoom, Zoom::percent(120));
}

/// The View menu and the palette hold zoom in, zoom out and actual size.
#[gpui_kit::test]
fn in_menu_bar_and_palette(cx: &mut TestAppContext) {
    let ids = ["app.zoom_in", "app.zoom_out", "app.zoom_reset"];
    let view_menu = actions::MENU_BAR.iter().find(|(name, _)| *name == "View").unwrap().1;
    for id in ids {
        assert!(view_menu.contains(&id), "{id} in the View menu");
    }
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (_view, cx) = open(cx, &data, d.path());
    let available: Vec<&str> = cx.update(|window, cx| actions::available(window, cx).iter().map(|a| a.id).collect());
    for id in ids {
        assert!(available.contains(&id), "{id} in the palette");
    }
}

/// The Galleries toolbar `width` px wide at `zoom_pct`: Select and More's bounds, and the window's width.
fn galleries_bar_at(
    zoom_pct: u16,
    text: TextSize,
    width: f32,
    cx: &mut TestAppContext,
) -> Vec<(String, f32, f32, f32)> {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    cx.simulate_resize(size(px(width), px(700.)));
    view.update(cx, |app, cx| {
        let mut look = app.prefs.appearance.clone();
        look.text_size = text;
        app.set_look(look, cx);
        app.set_zoom(Zoom::percent(zoom_pct), cx);
    });
    frames(cx);
    assert_eq!(
        zoom(&view, cx),
        zoom_pct,
        "the asked zoom is what's saved, whatever is drawn"
    );
    cx.update(|window, cx| {
        window.render_frame(cx);
        let width = f32::from(window.viewport_size().width);
        ["select", "galleries-more"]
            .into_iter()
            .map(|id| {
                let b = window.find(id).bounds();
                (id.to_string(), f32::from(b.left()), f32::from(b.right()), width)
            })
            .collect()
    })
}

fn assert_on_screen(bars: &[(String, f32, f32, f32)]) {
    for (id, left, right, width) in bars {
        assert!(
            *left >= 0. && right <= width,
            "{id} off screen: {left}..{right} in {width}"
        );
        assert!(right - left > 12., "{id} squeezed: {left}..{right}");
    }
}

/// 200 % at 1024 px: drawn at Larger text's rem there (121 % of Default), so the bar fits as `toolbar_fits_full`
/// holds it.
#[gpui_kit::test]
fn toolbar_fits_at_200(cx: &mut TestAppContext) {
    assert_on_screen(&galleries_bar_at(200, TextSize::Default, 1024., cx));
}

/// 200 % in a window twice the smallest: drawn at the full 200 %, and the bar fits.
#[gpui_kit::test]
fn toolbar_fits_at_200_wide(cx: &mut TestAppContext) {
    assert_on_screen(&galleries_bar_at(200, TextSize::Default, 2048., cx));
}

/// 50 % at Larger text in the smallest window: everything smaller, the bar whole.
#[gpui_kit::test]
fn toolbar_fits_at_50(cx: &mut TestAppContext) {
    assert_on_screen(&galleries_bar_at(50, TextSize::Larger, 1024., cx));
}

/// 200 % with Larger text, the most there is, at 1024 px: Larger is already the fitting rem there, so it draws at
/// 100 % and the bar fits; at 2048 px it draws at 200 % and still fits.
#[gpui_kit::test]
fn toolbar_fits_at_200_larger(cx: &mut TestAppContext) {
    assert_on_screen(&galleries_bar_at(200, TextSize::Larger, 1024., cx));
}

#[gpui_kit::test]
fn toolbar_fits_at_200_larger_wide(cx: &mut TestAppContext) {
    assert_on_screen(&galleries_bar_at(200, TextSize::Larger, 2048., cx));
}

/// At 150 % with Larger text in the smallest window (M32 review finding 1), the Galleries bar is short of room: the
/// count gives way first, to nothing, and the title's first word is drawn whole, never "Gall…" beside a whole count.
#[gpui_kit::test]
fn toolbar_title_whole_at_zoom(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    cx.simulate_resize(size(px(1024.), px(700.)));
    view.update(cx, |app, cx| {
        let mut look = app.prefs.appearance.clone();
        look.text_size = TextSize::Larger;
        app.set_look(look, cx);
        app.set_zoom(Zoom::percent(150), cx);
    });
    frames(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let title = window.find("toolbar-title").bounds();
        let meta = window.find("toolbar-meta").bounds();
        let mut font = gpui_kit::font(cx.theme().font_family.clone());
        font.weight = gpui_kit::FontWeight::SEMIBOLD;
        let run = gpui_kit::TextRun {
            len: "Galleries".len(),
            font,
            color: cx.theme().foreground,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let whole = window
            .text_system()
            .shape_line("Galleries".into(), window.rem_size() * 1.125, &[run], None)
            .width;
        assert!(
            title.size.width >= whole - px(0.5),
            "the title's word whole: {title:?}, needs {whole:?}"
        );
        assert!(title.left() >= px(0.) && title.right() <= window.viewport_size().width);
        assert!(meta.size.width < px(1.), "the count gave way first: {meta:?}");
    });
    assert_on_screen(&{
        cx.update(|window, cx| {
            window.render_frame(cx);
            let width = f32::from(window.viewport_size().width);
            ["select", "galleries-more"]
                .into_iter()
                .map(|id| {
                    let b = window.find(id).bounds();
                    (id.to_string(), f32::from(b.left()), f32::from(b.right()), width)
                })
                .collect::<Vec<_>>()
        })
    });
}

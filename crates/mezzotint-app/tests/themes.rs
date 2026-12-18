//! Themes from a file and any accent colour: a theme file is checked whole (a bad one changes
//! nothing), kept sealed in `themes.json`, drawn, written back out, and removed; a custom accent keeps its text
//! readable and survives a restart.
#![allow(clippy::unwrap_used, clippy::unreadable_literal)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::component::{ActiveTheme as _, ThemeMode, ThemeRegistry};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Hsla, TestAppContext, VisualTestContext, rgb};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::look::{self, Accent, Look, TEXT_CONTRAST, ThemePref};
use mezzotint_app::prefs::Prefs;
use mezzotint_app::themes::{self, Installed, MAX_THEME_FILE, MAX_THEMES, ThemeError};
use mezzotint_core::convert::{Done, Kind, Progress, begin, finish_commit, resume};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::SEALED_MAGIC;
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=";
const OURS: &str = include_str!("../assets/theme.json");

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/themes")
        .join(name)
}

fn harbour() -> themes::Imported {
    themes::read_file(&fixture("harbour.json")).unwrap()
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn open_lib(data: &Path, key: Option<&str>) -> OpenLibrary {
    OpenLibrary::open(data.to_path_buf(), &no_env, key.map(|k| Key::parse(k).unwrap())).unwrap()
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn near(a: Hsla, b: Hsla) -> bool {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    (a.r - b.r).abs() < 0.004 && (a.g - b.g).abs() < 0.004 && (a.b - b.b).abs() < 0.004 && (a.a - b.a).abs() < 0.004
}

/// A plain library open on Settings.
fn settings<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Settings, cx));
    frames(cx);
    (view, cx)
}

/// **Import…** answered with `file`.
fn import(cx: &mut VisualTestContext, file: &Path) {
    cx.update(|window, cx| window.click("theme-import", cx));
    cx.run_until_parked();
    let file = file.to_path_buf();
    cx.simulate_path_prompt_response(move |_| Some(vec![file]));
    frames(cx);
}

fn shows(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn background(cx: &mut VisualTestContext) -> Hsla {
    cx.update(|_, cx| cx.theme().background)
}

#[gpui_kit::test]
fn check_accepts_good(cx: &mut TestAppContext) {
    let ours = themes::check(OURS).unwrap();
    assert_eq!(ours.name, "Mezzotint");
    assert!(ours.light.is_some() && ours.dark.is_some());
    let h = harbour();
    assert_eq!(h.name, "Harbour");
    assert_eq!(h.light.as_ref().unwrap().name.as_ref(), "Harbour Light");
    assert_eq!(h.dark.as_ref().unwrap().mode, ThemeMode::Dark);
    // the radius and a colour key gpui-kit doesn't have; `$schema` and `author` are about the file
    assert_eq!(h.unused_keys, 2);
    assert_eq!(
        themes::summary(&h),
        "Harbour: light and dark. 2 settings this version doesn't use"
    );
    assert!(
        h.light.as_ref().unwrap().radius.is_none(),
        "only colours, fonts and names come in"
    );
    // gpui-kit's own default pair, as its registry holds it
    cx.update(gpui_kit::init);
    let file = cx.update(|cx| {
        let r = ThemeRegistry::global(cx);
        let set = serde_json::json!({
            "name": "Default",
            "themes": [&**r.default_light_theme(), &**r.default_dark_theme()],
        });
        set.to_string()
    });
    let kit = themes::check(&file).unwrap();
    assert!(kit.light.is_some() && kit.dark.is_some());
}

#[test]
fn check_rejects() {
    let table = [
        ("not-json.txt", ThemeError::NotJson),
        ("no-themes.json", ThemeError::NoThemes),
        ("three-themes.json", ThemeError::TooMany),
        ("two-light.json", ThemeError::TwoOfAMode),
        ("bad-colour.json", ThemeError::BadColour("border".into())),
        ("empty-name.json", ThemeError::BadName),
        ("control-char.json", ThemeError::BadName),
        ("font-size.json", ThemeError::BadFontSize),
    ];
    for (file, want) in table {
        assert_eq!(themes::read_file(&fixture(file)).unwrap_err(), want, "{file}");
    }
    // too big: refused by its size before it is read, and as text
    let d = tempfile::tempdir().unwrap();
    let big = d.path().join("big.json");
    let padding = " ".repeat(usize::try_from(MAX_THEME_FILE).unwrap());
    std::fs::write(&big, format!("{OURS}{padding}")).unwrap();
    assert_eq!(themes::read_file(&big).unwrap_err(), ThemeError::TooBig);
    assert_eq!(
        themes::check(&format!("{OURS}{padding}")).unwrap_err(),
        ThemeError::TooBig
    );
    // a colour that parses to nothing anyone chose
    let nan = OURS.replacen("\"#ffffff\"", "\"red/NaN\"", 1);
    assert!(matches!(themes::check(&nan), Err(ThemeError::BadColour(_))));
    // not a plain file: never opened (a pipe would wait)
    assert_eq!(themes::read_file(d.path()).unwrap_err(), ThemeError::Unreadable);
    // the 21st theme
    let data = library(d.path(), None, &[("alpha", 1)]);
    let lib = open_lib(&data, None);
    for _ in 0..MAX_THEMES {
        themes::store(&lib, &harbour()).unwrap();
    }
    let before = std::fs::read(data.join("mezzotint/themes.json")).unwrap();
    let full = themes::store(&lib, &harbour()).unwrap_err();
    assert!(themes::is_full(&full));
    assert_eq!(
        std::fs::read(data.join("mezzotint/themes.json")).unwrap(),
        before,
        "nothing written"
    );
    let names: Vec<String> = themes::stored(&lib).unwrap().into_iter().map(|t| t.name).collect();
    assert_eq!(names.len(), MAX_THEMES);
    assert_eq!(
        &names[..3],
        ["Harbour", "Harbour 2", "Harbour 3"],
        "a taken name gets a number"
    );
}

/// After each refused file, `themes.json` and the theme drawn are as they were, and the row says why.
#[gpui_kit::test]
fn bad_file_changes_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    import(cx, &fixture("harbour.json"));
    assert!(shows(cx, "theme-preview"));
    click(cx, "theme-use");
    let kept = std::fs::read(data.join("mezzotint/themes.json")).unwrap();
    let drawn = background(cx);
    assert!(near(drawn, rgb(0xf6f3ea).into()), "Harbour is drawn");
    let big = d.path().join("big.json");
    std::fs::write(&big, vec![b' '; usize::try_from(MAX_THEME_FILE).unwrap() + 1]).unwrap();
    let mut bad: Vec<PathBuf> = [
        "not-json.txt",
        "no-themes.json",
        "three-themes.json",
        "two-light.json",
        "bad-colour.json",
        "empty-name.json",
        "control-char.json",
        "font-size.json",
    ]
    .map(fixture)
    .to_vec();
    bad.push(big);
    for file in bad {
        import(cx, &file);
        assert!(shows(cx, "theme-message"), "{file:?} says why");
        assert!(!shows(cx, "theme-preview"), "{file:?} isn't offered");
        assert_eq!(
            std::fs::read(data.join("mezzotint/themes.json")).unwrap(),
            kept,
            "{file:?}"
        );
        assert_eq!(background(cx), drawn, "{file:?}");
    }
    assert_eq!(
        view.read_with(cx, |app, cx| cx.global::<Installed>().0.len()
            + usize::from(app.prefs.appearance.theme_id.is_none())),
        1
    );
}

/// The look written out and read back in draws the same colours, in both modes.
#[gpui_kit::test]
fn export_roundtrip(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    let colours = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let t = cx.theme();
            [
                t.background,
                t.foreground,
                t.border,
                t.muted,
                t.sidebar,
                t.primary,
                t.primary_foreground,
                t.ring,
                t.link,
                t.selection,
            ]
        })
    };
    for theme in [ThemePref::Light, ThemePref::Dark] {
        for (accent, custom) in [(Accent::Teal, None), (Accent::Blue, Some("#c0ffee".to_string()))] {
            let look = Look {
                theme,
                accent,
                accent_custom: custom.clone(),
                theme_id: None,
                ..Look::default()
            };
            view.update(cx, |app, cx| app.set_look(look.clone(), cx));
            let before = colours(cx);
            let file = cx.update(|_, cx| themes::export(&look, cx));
            let back = themes::check(&file).unwrap();
            assert_eq!(back.unused_keys, 0, "{theme:?} {custom:?}");
            // the accent is written into the file itself, not only applied over it afterwards
            let mode = if theme == ThemePref::Dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let want = look::to_hex(look::accent_steps(&look, mode)[0]);
            let json: serde_json::Value = serde_json::from_str(&file).unwrap();
            let in_file = json["themes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| (t["mode"] == "dark") == (mode == ThemeMode::Dark))
                .unwrap();
            assert_eq!(in_file["colors"]["primary.background"], want, "{theme:?} {custom:?}");
            let lib = view.read_with(cx, |app, _| app.library.clone().unwrap());
            let id = themes::store(&lib, &back).unwrap();
            let list = themes::stored(&lib).unwrap();
            cx.update(|_, cx| cx.set_global(Installed(list)));
            view.update(cx, |app, cx| {
                app.set_look(
                    Look {
                        theme_id: Some(id.clone()),
                        // whatever preset: the file's own accent is what comes back, since the look's goes over it
                        ..look.clone()
                    },
                    cx,
                );
            });
            let after = colours(cx);
            for (i, (a, b)) in before.iter().zip(&after).enumerate() {
                assert!(near(*a, *b), "{theme:?} {custom:?} colour {i}: {a:?} vs {b:?}");
            }
            themes::remove(&lib, &id).unwrap();
        }
    }
}

/// With a key `themes.json` is sealed and reads back; an Encrypt seals a plain one (`nothing_plain_left` for it).
#[test]
fn themes_store_keyed() {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let lib = open_lib(&data, Some(K1));
    let id = themes::store(&lib, &harbour()).unwrap();
    let raw = std::fs::read(data.join("mezzotint/themes.json")).unwrap();
    assert!(raw.starts_with(SEALED_MAGIC));
    let back = themes::stored(&lib).unwrap();
    assert_eq!((back[0].id.as_str(), back[0].name.as_str()), (id.as_str(), "Harbour"));

    let e = tempfile::tempdir().unwrap();
    let data = library(e.path(), None, &[("alpha", 1)]);
    let lib = open_lib(&data, None);
    themes::store(&lib, &harbour()).unwrap();
    drop(lib);
    let new = Key::parse(K2).unwrap();
    begin(&data, &no_env, Kind::Encrypt, None, &new).unwrap();
    assert_eq!(
        resume(&data, &no_env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    finish_commit(&data, &new).unwrap();
    let raw = std::fs::read(data.join("mezzotint/themes.json")).unwrap();
    assert!(raw.starts_with(SEALED_MAGIC), "sealed by the Encrypt");
    let lib = open_lib(&data, Some(K2));
    assert_eq!(themes::stored(&lib).unwrap()[0].name, "Harbour");
}

/// **Remove** asks first, then the look goes back to Mezzotint's own.
#[gpui_kit::test]
fn remove_falls_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    import(cx, &fixture("harbour.json"));
    click(cx, "theme-use");
    assert!(view.read_with(cx, |app, _| app.prefs.appearance.theme_id.is_some()));
    click(cx, "theme-remove");
    assert!(shows(cx, "theme-remove-ask"));
    assert!(near(background(cx), rgb(0xf6f3ea).into()), "nothing yet");
    click(cx, "theme-remove-yes");
    assert_eq!(view.read_with(cx, |app, _| app.prefs.appearance.theme_id.clone()), None);
    assert!(near(background(cx), rgb(0xffffff).into()), "Mezzotint's own again");
    assert!(themes::stored(&open_lib(&data, None)).unwrap().is_empty());
    assert!(!shows(cx, "theme-remove"), "nothing to remove now");
}

#[test]
fn parse_hex_table() {
    let some = |s: &str| look::parse_hex(s).map(look::to_hex);
    assert_eq!(some("#c0ffee").as_deref(), Some("#c0ffee"));
    assert_eq!(some("#C0FFEE").as_deref(), Some("#c0ffee"));
    assert_eq!(some("#000000").as_deref(), Some("#000000"));
    for bad in [
        "",
        "#",
        "c0ffee",
        "#c0ffe",
        "#c0ffee0",
        "#c0ffeg",
        "#fff",
        "#c0ffeeff",
        " #c0ffee",
        "#ｃ0ffee",
        "red",
    ] {
        assert_eq!(look::parse_hex(bad), None, "{bad:?}");
    }
}

/// Whatever fill is picked, the text on it holds WCAG's 4.5:1 in both modes; the fill is the one picked in Light.
#[test]
fn custom_accent_contrast() {
    let mut fills: Vec<u32> = vec![
        0x000000, 0xffffff, 0x777777, 0x767676, 0x808080, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00,
    ];
    fills.extend((0..=255u32).step_by(17).map(|v| v << 16 | v << 8 | v));
    fills.extend((0..64u32).map(|i| i.wrapping_mul(0x0004_1a7f) & 0xffffff));
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        for hex in &fills {
            let fill: Hsla = rgb(*hex).into();
            let (f, on) = look::custom_accent(fill, mode);
            // dark mode lifts a fill that vanishes on the stage (`custom_accent_holds_on_the_stage`)
            assert!(mode.is_dark() || near(f, fill), "{hex:06x} kept as picked");
            let ratio = look::contrast(on.to_rgb(), f.to_rgb());
            assert!(ratio >= TEXT_CONTRAST, "{hex:06x} {mode:?}: {ratio}");
        }
    }
}

/// A custom colour from the picker is drawn and saved; a restart draws it again; a preset clears it.
#[gpui_kit::test]
fn custom_accent_saved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    let picker = view.read_with(cx, |app, _| app.settings.as_ref().unwrap().accent_picker.clone());
    let pick: Hsla = rgb(0xc0ffee).into();
    cx.update(|window, cx| picker.update(cx, |s, cx| s.select_color(pick, window, cx)));
    frames(cx);
    assert!(near(cx.update(|_, cx| cx.theme().primary), pick));
    let on_disk = || Prefs::load(&open_lib(&data, None)).appearance.accent_custom;
    // the save runs on a real thread: `run_until_parked` can't wait for it, a short real wait can
    for _ in 0..100 {
        cx.run_until_parked();
        if on_disk().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(on_disk().as_deref(), Some("#c0ffee"));
    // a pale colour on the white background: allowed, with a note
    assert!(shows(cx, "accent-hard-to-see"));
    // a restart: what was drawn is forgotten, then the library opens again from disk
    view.update(cx, |app, cx| {
        app.prefs.appearance = Look::default();
        app.open(data.clone(), cx);
    });
    frames(cx);
    assert!(near(cx.update(|_, cx| cx.theme().primary), pick), "kept");
    view.update(cx, |app, cx| app.go(Screen::Settings, cx));
    frames(cx);
    click(cx, "accent-teal");
    assert_eq!(
        view.read_with(cx, |app, _| app.prefs.appearance.accent_custom.clone()),
        None
    );
    let teal = look::accent(Accent::Teal, ThemeMode::Light).0;
    assert_eq!(cx.update(|_, cx| cx.theme().primary), teal);
    assert!(!shows(cx, "accent-hard-to-see"));
}

/// An imported light theme leaves the viewer's dark stage as it is.
#[gpui_kit::test]
fn viewer_stays_dark_with_imported(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let lib = open_lib(&data, None);
    let id = themes::store(&lib, &harbour()).unwrap();
    drop(lib);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    view.update(cx, |app, cx| {
        let look = Look {
            theme: ThemePref::Light,
            theme_id: Some(id),
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
        app.go(Screen::Gallery("alpha".into()), cx);
    });
    frames(cx);
    assert!(
        near(background(cx), rgb(0xf6f3ea).into()),
        "the imported theme is drawn"
    );
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_some()));
    let size = cx.update(|window, _| window.viewport_size());
    let quads = cx.update(|window, cx| {
        window.render_frame(cx);
        window.painted_quads()
    });
    // the widest quad of a colour, and where it is in the paint order
    let widest = |colour: Hsla| {
        quads
            .iter()
            .enumerate()
            .filter(|(_, q)| q.background.as_solid().is_some_and(|c| near(c, colour)))
            .max_by(|(_, a), (_, b)| a.bounds.size.width.0.total_cmp(&b.bounds.size.width.0))
            .map(|(i, q)| (i, q.bounds))
    };
    let (stage_at, stage) = widest(look::STAGE).expect("the stage is painted dark");
    let scale = cx.update(|window, _| window.scale_factor());
    assert!(stage.size.width.0 >= f32::from(size.width) * scale * 0.5);
    // the window's own background (the imported theme's) is painted before the stage, so it is under it
    if let Some((page_at, _)) = widest(rgb(0xf6f3ea).into()) {
        assert!(page_at < stage_at, "the theme stays under the stage");
    }
}

/// Export writes one file, at the path picked, and nothing in the data folder.
#[gpui_kit::test]
fn export_writes_only_picked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (_view, cx) = settings(cx, &data, d.path());
    exports_only_the_picked_file(cx, &data, d.path());
}

/// The same with a key loaded: the exported file is still plain, never sealed.
#[gpui_kit::test]
fn export_writes_only_picked_keyed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(
        cx,
        env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Settings, cx));
    frames(cx);
    exports_only_the_picked_file(cx, &data, d.path());
}

fn exports_only_the_picked_file(cx: &mut VisualTestContext, data: &Path, home: &Path) {
    let (d, data) = (home, data.to_path_buf());
    let listing = |dir: &Path| {
        let mut out = Vec::new();
        for e in walkdir(dir) {
            let bytes = std::fs::read(&e).unwrap_or_default();
            out.push((e, bytes));
        }
        out.sort();
        out
    };
    let before = listing(&data);
    let out = d.join("out");
    std::fs::create_dir(&out).unwrap();
    let to = out.join("mine.json");
    cx.update(|window, cx| window.click("theme-export", cx));
    cx.run_until_parked();
    let picked = to.clone();
    cx.simulate_new_path_selection(move |_| Some(picked));
    frames(cx);
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1, "one file");
    let written = std::fs::read_to_string(&to).unwrap();
    assert!(themes::check(&written).is_ok());
    assert!(!written.as_bytes().starts_with(SEALED_MAGIC), "plain");
    assert_eq!(listing(&data), before, "the data folder unchanged");
}

fn walkdir(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walkdir(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// Export refuses a path inside the library: a plain file there would land among sealed ones, or over one.
#[gpui_kit::test]
fn export_refused_inside_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (_view, cx) = settings(cx, &data, d.path());
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    let themes_json = data.join("mezzotint/themes.json");
    std::fs::write(&themes_json, b"{\"themes\":[]}").unwrap();
    let before = {
        let mut all: Vec<_> = walkdir(&data)
            .into_iter()
            .map(|p| (std::fs::read(&p).unwrap(), p))
            .collect();
        all.sort();
        all
    };
    for to in [
        themes_json.clone(),
        data.join("images/x.json"),
        data.join("mezzotint/mine.json"),
    ] {
        cx.update(|window, cx| window.click("theme-export", cx));
        cx.run_until_parked();
        let picked = to.clone();
        cx.simulate_new_path_selection(move |_| Some(picked));
        frames(cx);
        let mut after: Vec<_> = walkdir(&data)
            .into_iter()
            .map(|p| (std::fs::read(&p).unwrap(), p))
            .collect();
        after.sort();
        assert_eq!(after, before, "nothing written for {}", to.display());
    }
}

/// A damaged plain `themes.json` is an error, never replaced.
#[test]
fn damaged_themes_file_never_replaced() {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    let file = data.join("mezzotint/themes.json");
    for damaged in [&b"{"[..], b"[1,2]", b"{\"themes\": 5}"] {
        std::fs::write(&file, damaged).unwrap();
        let lib = open_lib(&data, None);
        assert!(themes::store(&lib, &harbour()).is_err());
        assert!(themes::remove(&lib, "abcd").is_err());
        assert!(themes::stored(&lib).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), damaged, "untouched");
    }
    // missing is an empty list
    std::fs::remove_file(&file).unwrap();
    assert!(themes::stored(&open_lib(&data, None)).unwrap().is_empty());
}

/// The picker's alpha slider never reaches the saved colour.
#[gpui_kit::test]
fn custom_accent_alpha_forced_opaque(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    let picker = view.read_with(cx, |app, _| app.settings.as_ref().unwrap().accent_picker.clone());
    let pick = Hsla {
        a: 0.5,
        ..rgb(0x2255aa).into()
    };
    cx.update(|window, cx| picker.update(cx, |s, cx| s.select_color(pick, window, cx)));
    frames(cx);
    assert_eq!(
        view.read_with(cx, |app, _| app.prefs.appearance.accent_custom.clone())
            .as_deref(),
        Some("#2255aa")
    );
    assert!(
        near(cx.update(|_, cx| cx.theme().primary), rgb(0x2255aa).into()),
        "drawn opaque"
    );
}

/// A dark custom accent still shows on the viewer's stage, and its text reads on it.
#[test]
fn custom_accent_holds_on_the_stage() {
    for hex in ["#000000", "#1c1c1c", "#202040", "#c0ffee", "#ff0000"] {
        let fill = look::parse_hex(hex).unwrap();
        let (f, on) = look::custom_accent(fill, ThemeMode::Dark);
        assert!(
            look::contrast(f.to_rgb(), look::STAGE.to_rgb()) >= 3.,
            "{hex} on the stage"
        );
        assert!(look::contrast(on.to_rgb(), f.to_rgb()) >= TEXT_CONTRAST, "{hex}'s text");
        let (light, _) = look::custom_accent(fill, ThemeMode::Light);
        assert!(near(light, fill), "{hex}: the window keeps it as picked");
    }
}

/// A name can't hide behind direction or zero-width characters.
#[test]
fn format_characters_in_names_refused() {
    for bad in ["\u{202e}Mezzotint", "a\u{200b}b", "x\u{feff}", "\u{2066}n"] {
        let text = OURS.replacen(
            "\"name\": \"Mezzotint\"",
            &format!("\"name\": {}", serde_json::json!(bad)),
            1,
        );
        assert_ne!(text, OURS);
        assert_eq!(themes::check(&text).unwrap_err(), ThemeError::BadName, "{bad:?}");
    }
}

/// A pipe is never opened for reading (it would wait for ever).
#[cfg(unix)]
#[test]
fn pipe_never_blocks() {
    let d = tempfile::tempdir().unwrap();
    let fifo = d.path().join("theme.json");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    if !made.is_ok_and(|s| s.success()) {
        eprintln!("SKIPPED pipe_never_blocks: no mkfifo here");
        return;
    }
    assert_eq!(themes::read_file(&fifo).unwrap_err(), ThemeError::Unreadable);
}

/// A theme chosen in `prefs.json` is the first frame's.
#[gpui_kit::test]
fn first_frame_in_the_chosen_theme(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let lib = open_lib(&data, None);
    let id = themes::store(&lib, &harbour()).unwrap();
    std::fs::write(
        data.join("mezzotint/prefs.json"),
        serde_json::json!({"appearance": {"theme": "light", "themeId": id}}).to_string(),
    )
    .unwrap();
    drop(lib);
    let (_view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    cx.run_until_parked();
    assert!(
        near(background(cx), rgb(0xf6f3ea).into()),
        "drawn in Harbour before anything else"
    );
}

/// Picking a one-mode import in the select shows it, as Use does.
#[gpui_kit::test]
fn one_mode_import_from_the_select_switches_mode(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let dark_only = serde_json::json!({"name": "Midnight", "themes": [{
        "name": "Midnight", "mode": "dark", "colors": {"background": "#101820"}}]});
    let one = themes::check(&dark_only.to_string()).unwrap();
    let lib = open_lib(&data, None);
    let id = themes::store(&lib, &one).unwrap();
    drop(lib);
    let (view, cx) = settings(cx, &data, d.path());
    view.update(cx, |app, cx| {
        let look = Look {
            theme: ThemePref::Light,
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
    });
    frames(cx);
    // the Theme row's own state, already made by the frame above
    let select = cx.update(|_, cx| cx.global::<themes::SelectHandle>().0.clone());
    select.update(cx, |_, cx| {
        cx.emit(gpui_kit::component::select::SelectEvent::Confirm(Some(
            id.clone().into(),
        )));
    });
    frames(cx);
    let look = view.read_with(cx, |app, _| app.prefs.appearance.clone());
    assert_eq!(look.theme_id.as_deref(), Some(id.as_str()));
    assert_eq!(look.theme, ThemePref::Dark);
}

// Zed theme files (M31 T10, ADR 0028). `zed-tidewater.json` was written for these tests (no Zed theme is copied).

fn tidewater_text() -> String {
    std::fs::read_to_string(fixture("zed-tidewater.json")).unwrap()
}

/// The fixture with `f` applied to it, as text.
fn tidewater_with(f: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut v: serde_json::Value = serde_json::from_str(&tidewater_text()).unwrap();
    f(&mut v);
    v.to_string()
}

/// A Zed theme family with a light and a dark theme comes in as both modes, previewed as a Zed theme, kept and drawn
/// in each.
#[gpui_kit::test]
fn zed_family_imports(cx: &mut TestAppContext) {
    let t = themes::read_file(&fixture("zed-tidewater.json")).unwrap();
    assert!(t.zed);
    assert_eq!(t.name, "Tidewater");
    let (light, dark) = (t.light.as_ref().unwrap(), t.dark.as_ref().unwrap());
    assert_eq!(light.name.as_ref(), "Tidewater Light");
    assert_eq!(light.mode, ThemeMode::Light);
    assert_eq!(dark.name.as_ref(), "Tidewater Dark");
    assert_eq!(dark.mode, ThemeMode::Dark);
    assert_eq!(
        themes::summary(&t),
        "Tidewater: Zed theme, light and dark. 8 settings left out"
    );
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    view.update(cx, |app, cx| {
        let look = Look {
            theme: ThemePref::Light,
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
    });
    frames(cx);
    import(cx, &fixture("zed-tidewater.json"));
    assert!(shows(cx, "theme-preview"));
    click(cx, "theme-use");
    assert!(near(background(cx), rgb(0xf4f1ea).into()), "the light theme is drawn");
    assert!(near(cx.update(|_, cx| cx.theme().foreground), rgb(0x1f2a30).into()));
    view.update(cx, |app, cx| {
        let look = Look {
            theme: ThemePref::Dark,
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
    });
    frames(cx);
    assert!(near(background(cx), rgb(0x17232a).into()), "the dark theme is drawn");
    assert!(near(cx.update(|_, cx| cx.theme().popover), rgb(0x24353e).into()));
    // kept in gpui-kit's own schema, which reads back by the one checker
    let lib = open_lib(&data, None);
    let kept = themes::stored(&lib).unwrap();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].light.is_some() && kept[0].dark.is_some());
}

/// Zed's see-through colours are laid over the theme's background, itself over white or black by mode: what is kept
/// is opaque.
#[test]
fn zed_alpha_composited() {
    let file = serde_json::json!({
        "name": "Glass",
        "themes": [
            {"name": "Glass Dark", "appearance": "dark", "style": {
                "background": "#000000", "element.hover": "#ffffff80", "border": "#ffffff80"}},
            {"name": "Glass Light", "appearance": "light", "style": {
                "background": "#00000000", "element.hover": "#00000080"}},
        ],
    });
    let (set, left) = themes::from_zed(&file).unwrap();
    assert_eq!(left, 0);
    let colours = |i: usize| set["themes"][i]["colors"].as_object().unwrap().clone();
    let dark = colours(0);
    assert_eq!(
        dark["secondary.hover.background"], "#808080",
        "white at half over black"
    );
    assert_eq!(dark["input.border"], "#808080");
    let light = colours(1);
    assert_eq!(light["background"], "#ffffff", "a clear background is the mode's own");
    assert_eq!(
        light["secondary.hover.background"], "#7f7f7f",
        "black at half over white"
    );
    for (key, value) in dark.iter().chain(light.iter()) {
        assert_eq!(value.as_str().unwrap().len(), 7, "{key} is opaque: {value}");
    }
    let t = themes::check(&file.to_string()).unwrap();
    let hover = serde_json::to_value(&t.dark.unwrap().colors).unwrap()["secondary.hover.background"].clone();
    assert_eq!(hover, "#808080");
}

/// `players`, `syntax`, the editor's and the terminal's keys are counted as left out and never kept.
#[test]
fn zed_unknown_keys_counted() {
    let t = themes::check(&tidewater_text()).unwrap();
    assert_eq!(
        t.unused_keys, 8,
        "players, syntax, editor and terminal, in each of two themes"
    );
    let known = serde_json::to_value(gpui_kit::component::ThemeConfigColors::default()).unwrap();
    for c in [t.light.as_ref().unwrap(), t.dark.as_ref().unwrap()] {
        let colours = serde_json::to_value(&c.colors).unwrap();
        for (key, value) in colours.as_object().unwrap() {
            if !value.is_null() {
                assert!(known.get(key).is_some(), "{key} is gpui-kit's");
            }
        }
        assert!(c.radius.is_none() && c.font_family.is_none());
    }
    // one more unknown key on the file itself and on a theme
    let more = tidewater_with(|v| {
        v["version"] = 2.into();
        v["themes"][0]["extra"] = true.into();
    });
    assert_eq!(themes::check(&more).unwrap().unused_keys, 10);
    // and nothing of them in themes.json
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let lib = open_lib(&data, None);
    themes::store(&lib, &t).unwrap();
    let file = std::fs::read_to_string(data.join("mezzotint/themes.json")).unwrap();
    for word in ["players", "syntax", "terminal", "editor", "appearance", "style"] {
        assert!(!file.contains(word), "{word} kept");
    }
}

/// One colour `from_zed` reads that doesn't parse refuses the whole file, named by its Zed key; nothing is kept or
/// drawn of it.
#[gpui_kit::test]
fn zed_bad_colour_refused_whole(cx: &mut TestAppContext) {
    for (bad, key) in [
        (serde_json::json!("#e0727z"), "error"),
        (serde_json::json!(12), "error"),
        (serde_json::json!("red/NaN"), "error"),
    ] {
        let text = tidewater_with(|v| v["themes"][1]["style"]["error"] = bad.clone());
        assert_eq!(
            themes::check(&text).unwrap_err(),
            ThemeError::BadColour(key.into()),
            "{bad}"
        );
    }
    let appearance = tidewater_with(|v| v["themes"][0]["appearance"] = "sepia".into());
    assert_eq!(themes::check(&appearance).unwrap_err(), ThemeError::NotJson);
    // a colour of a key Mezzotint doesn't read (the code's) is left out, not read
    let code = tidewater_with(|v| v["themes"][0]["style"]["syntax"]["keyword"]["color"] = "nope".into());
    assert!(themes::check(&code).is_ok());
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let file = d.path().join("bad-zed.json");
    std::fs::write(
        &file,
        tidewater_with(|v| v["themes"][0]["style"]["text"] = "#12".into()),
    )
    .unwrap();
    let (view, cx) = settings(cx, &data, d.path());
    let drawn = background(cx);
    import(cx, &file);
    assert!(shows(cx, "theme-message"));
    assert!(!shows(cx, "theme-preview"));
    assert!(!data.join("mezzotint/themes.json").exists());
    assert_eq!(background(cx), drawn);
    assert!(view.read_with(cx, |app, _| app.prefs.appearance.theme_id.is_none()));
}

/// A Zed family holds many themes; Mezzotint takes one light and one dark, and refuses a file with more.
#[test]
fn zed_too_many_themes_refused() {
    let three = tidewater_with(|v| {
        let extra = v["themes"][1].clone();
        v["themes"].as_array_mut().unwrap().push(extra);
    });
    assert_eq!(themes::check(&three).unwrap_err(), ThemeError::TooMany);
    let two_dark = tidewater_with(|v| v["themes"][0]["appearance"] = "dark".into());
    assert_eq!(themes::check(&two_dark).unwrap_err(), ThemeError::TwoOfAMode);
    let one = tidewater_with(|v| {
        v["themes"].as_array_mut().unwrap().remove(1);
    });
    let t = themes::check(&one).unwrap();
    assert!(t.light.is_some() && t.dark.is_none());
}

/// An imported Zed theme's faint field edge is drawn lifted to 3:1 on every surface a field sits on.
#[gpui_kit::test]
fn zed_field_border_lifted(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let lib = open_lib(&data, None);
    let id = themes::store(&lib, &themes::read_file(&fixture("zed-tidewater.json")).unwrap()).unwrap();
    drop(lib);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    for mode in [ThemePref::Light, ThemePref::Dark] {
        view.update(cx, |app, cx| {
            let look = Look {
                theme: mode,
                theme_id: Some(id.clone()),
                ..app.prefs.appearance.clone()
            };
            app.set_look(look, cx);
        });
        frames(cx);
        let (input, surfaces) = cx.update(|_, cx| {
            let t = cx.theme();
            (t.input, [t.background, t.secondary, t.popover, t.muted])
        });
        for s in surfaces {
            let ratio = look::contrast(input.to_rgb(), s.to_rgb());
            assert!(ratio >= 3., "{mode:?}: {input:?} on {s:?} is {ratio}");
        }
    }
    // the dark theme's own edge (#2c3d46) didn't hold, so it was lifted
    assert!(!near(cx.update(|_, cx| cx.theme().input), rgb(0x2c3d46).into()));
}

const BUILTIN_NAMES: [&str; 3] = ["Catppuccin", "Gruvbox", "One Dark Pro"];

/// The three built-ins pass the one checker (a failed one would be left out), in the Theme row's order.
#[test]
fn builtin_themes_check() {
    let ids: Vec<&str> = themes::BUILTIN.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["builtin:catppuccin", "builtin:gruvbox", "builtin:one-dark-pro"]);
    let names: Vec<&str> = themes::BUILTIN.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, BUILTIN_NAMES);
    for t in themes::BUILTIN.iter() {
        assert_eq!(t.unused_keys, 0, "{} carries only what an import keeps", t.name);
    }
    let modes: Vec<(bool, bool)> = themes::BUILTIN
        .iter()
        .map(|t| (t.light.is_some(), t.dark.is_some()))
        .collect();
    assert_eq!(
        modes,
        [(true, true), (true, true), (false, true)],
        "One Dark Pro is dark only"
    );
}

/// Every `CONTRAST_PAIRS` pair, in both modes of every built-in, at AA (the field edge at 3:1).
#[test]
fn builtin_contrast() {
    for t in themes::BUILTIN.iter() {
        for config in [&t.light, &t.dark].into_iter().flatten() {
            let colours = serde_json::to_value(&config.colors).unwrap();
            let bad = look::contrast::failures(&colours);
            assert!(bad.is_empty(), "{} under WCAG AA:\n{}", config.name, bad.join("\n"));
        }
    }
}

/// A sidebar count's text holds AA on its soft fill (`warmth::count_tag`) in Mezzotint's two themes and every
/// built-in.
#[test]
fn count_contrast() {
    use mezzotint_app::warmth::{COUNT_FILL, tint};
    let ours: serde_json::Value = serde_json::from_str(OURS).unwrap();
    let mut all: Vec<(String, serde_json::Value)> = ours["themes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap().to_string(), t["colors"].clone()))
        .collect();
    for t in themes::BUILTIN.iter() {
        for c in [&t.light, &t.dark].into_iter().flatten() {
            all.push((c.name.to_string(), serde_json::to_value(&c.colors).unwrap()));
        }
    }
    let bad: Vec<String> = all
        .iter()
        .filter_map(|(name, colours)| {
            let get = |k: &str| -> Hsla { rgb(look::contrast::hex(colours[k].as_str().unwrap()).unwrap()).into() };
            let text = get("sidebar.foreground");
            let fill = tint(get("sidebar.background"), text, COUNT_FILL);
            let r = look::contrast(text.to_rgb(), fill.to_rgb());
            (r < TEXT_CONTRAST).then(|| format!("{name}: {r:.2}"))
        })
        .collect();
    assert!(bad.is_empty(), "a count under AA on its fill:\n{}", bad.join("\n"));
}

/// The warmer look's rows (`warmth::glow`): the selected row's label and its muted count hold AA on the glow's
/// strongest end, and a hovered row's on its tint, over the sidebar and Settings' page alike, with every preset accent
/// in Mezzotint's two themes and every built-in, and a dialog's title on its band. Where the full glow would cost that, it is laid on thinner, but in
/// Mezzotint's own themes the default accent keeps most of it.
#[test]
fn glow_contrast() {
    use mezzotint_app::warmth::{BAND, GLOW, glow, held, tint};
    let ours: serde_json::Value = serde_json::from_str(OURS).unwrap();
    let mut all: Vec<(String, ThemeMode, serde_json::Value)> = ours["themes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let mode = if t["mode"] == "dark" {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            (t["name"].as_str().unwrap().to_string(), mode, t["colors"].clone())
        })
        .collect();
    for t in themes::BUILTIN.iter() {
        for c in [&t.light, &t.dark].into_iter().flatten() {
            all.push((c.name.to_string(), c.mode, serde_json::to_value(&c.colors).unwrap()));
        }
    }
    assert_eq!(all.len(), 7, "two of ours and five built-in");
    let mut bad = Vec::new();
    for (name, mode, colours) in &all {
        let get = |k: &str| -> Hsla { rgb(look::contrast::hex(colours[k].as_str().unwrap()).unwrap()).into() };
        let texts = ["foreground", "sidebar.foreground", "muted.foreground"].map(get);
        for accent in Accent::ALL {
            let (fill, _) = look::accent(accent, *mode);
            // a dialog's title on the band across its top
            let banded = tint(get("popover.background"), fill, BAND);
            let r = look::contrast(get("popover.foreground").to_rgb(), banded.to_rgb());
            if r < TEXT_CONTRAST {
                bad.push(format!("{name} {accent:?} a dialog's title on its band: {r:.2}"));
            }
            for surface in ["sidebar.background", "background"] {
                let base = get(surface);
                for under in glow(base, fill, &texts) {
                    for text in texts {
                        let r = look::contrast(text.to_rgb(), under.to_rgb());
                        if r < TEXT_CONTRAST {
                            bad.push(format!("{name} {accent:?} on {surface}: {r:.2}"));
                        }
                    }
                }
                if name.starts_with("Mezzotint") && accent == Accent::Blue {
                    let share = held(base, fill, GLOW.0, &texts);
                    assert!(share >= 0.15, "{name} on {surface}: the glow down to {share}");
                }
            }
        }
    }
    assert!(bad.is_empty(), "under WCAG AA:\n{}", bad.join("\n"));
}

/// A built-in is chosen, never kept: the Theme row offers no **Remove** for it, and `themes.json` stays empty.
#[gpui_kit::test]
fn builtin_not_removable(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    view.update(cx, |app, cx| {
        let look = Look {
            theme: ThemePref::Light,
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
    });
    frames(cx);
    let select = cx.update(|_, cx| cx.global::<themes::SelectHandle>().0.clone());
    select.update(cx, |_, cx| {
        cx.emit(gpui_kit::component::select::SelectEvent::Confirm(Some(
            "builtin:gruvbox".into(),
        )));
    });
    frames(cx);
    let look = view.read_with(cx, |app, _| app.prefs.appearance.clone());
    assert_eq!(look.theme_id.as_deref(), Some("builtin:gruvbox"));
    assert!(near(background(cx), rgb(0xfbf1c7).into()), "drawn in Gruvbox light");
    assert!(!shows(cx, "theme-remove"), "nothing to remove");
    assert!(themes::stored(&open_lib(&data, None)).unwrap().is_empty());
}

/// An import stored before the built-ins came, under a name one of them now has ("Gruvbox"), is listed under it
/// beside the built-in, and picking it from the Theme list draws the import, not the built-in.
#[gpui_kit::test]
fn import_named_like_a_builtin_picks_itself(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let dark_only = serde_json::json!({"name": "Midnight", "themes": [{
        "name": "Midnight", "mode": "dark", "colors": {"background": "#101820"}}]});
    let lib = open_lib(&data, None);
    let id = themes::store(&lib, &themes::check(&dark_only.to_string()).unwrap()).unwrap();
    drop(lib);
    // as an earlier version stored it, when no built-in had the name
    let file = data.join("mezzotint/themes.json");
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    v["themes"][0]["name"] = "Gruvbox".into();
    std::fs::write(&file, v.to_string()).unwrap();
    let lib = open_lib(&data, None);
    let names: Vec<String> = themes::stored(&lib).unwrap().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["Gruvbox"], "stored under the built-in's name");
    drop(lib);
    let (view, cx) = settings(cx, &data, d.path());
    // Mezzotint's own, the three built-ins, then the import: the fifth row, picked by the keyboard
    let select = cx.update(|_, cx| cx.global::<themes::SelectHandle>().0.clone());
    cx.update(|window, cx| select.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_keystrokes("enter down down down down enter");
    frames(cx);
    let look = view.read_with(cx, |app, _| app.prefs.appearance.clone());
    assert_eq!(
        look.theme_id.as_deref(),
        Some(id.as_str()),
        "the import, not the built-in"
    );
    assert_eq!(look.theme, ThemePref::Dark, "drawn in its one mode");
}

/// An import can't take a built-in's name, in any case: it is kept under a free one, as with Mezzotint's own.
#[test]
fn import_cant_take_builtin_name() {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let lib = open_lib(&data, None);
    for name in BUILTIN_NAMES {
        let text = serde_json::json!({"name": name.to_uppercase(), "themes": [{
            "name": name, "mode": "dark", "colors": {"background": "#101820"}}]});
        let one = themes::check(&text.to_string()).unwrap();
        themes::store(&lib, &one).unwrap();
    }
    let kept: Vec<String> = themes::stored(&lib).unwrap().into_iter().map(|t| t.name).collect();
    for (name, kept) in BUILTIN_NAMES.iter().zip(&kept) {
        assert_ne!(kept.to_lowercase(), name.to_lowercase());
        assert!(kept.ends_with(" 2"), "{kept}");
    }
}

/// A built-in chosen in `prefs.json` is the first frame's after a restart, with no imports in the library.
#[gpui_kit::test]
fn builtin_chosen_survives_restart(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(
        data.join("mezzotint/prefs.json"),
        serde_json::json!({"appearance": {"theme": "dark", "themeId": "builtin:one-dark-pro"}}).to_string(),
    )
    .unwrap();
    let (_view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    cx.run_until_parked();
    assert!(near(background(cx), rgb(0x282c34).into()), "drawn in One Dark Pro");
}

/// Every theme file shipped has a notice block in `NOTICE`, and About's licences end with it.
#[test]
fn builtin_theme_notices() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/themes");
    let notice = std::fs::read_to_string(dir.join("NOTICE")).unwrap();
    let mut seen = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let name = e.unwrap().file_name().into_string().unwrap();
        if Path::new(&name)
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("json"))
        {
            seen += 1;
            assert!(
                notice.contains(&format!("== {name} ==")),
                "{name} has no block in NOTICE"
            );
        }
    }
    assert_eq!(seen, themes::BUILTIN.len());
    assert!(notice.contains("Permission is hereby granted"), "the MIT text is there");
    assert_eq!(mezzotint_app::about::THEME_NOTICE, notice);
}

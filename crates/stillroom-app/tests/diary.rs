//! The usage diary (M32 Task 15, `src/diary.rs`): off unless built and asked for, never in a release, nothing of
//! the library in it, and nothing recorded under the cover or while locked.
#![allow(clippy::unwrap_used)]

use crate::common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use std::path::{Path, PathBuf};
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::{actions, diary};
use stillroom_core::edits::Edit;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
/// In every gallery name, tag and typed text: none of it may reach the diary.
const MARK: &str = "zqxmarker";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    key: Option<&str>,
) -> (Entity<StillroomApp>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("STILLROOM_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn record(cx: &mut VisualTestContext, dir: &Path) {
    let dir = dir.to_path_buf();
    cx.update(|_, cx| diary::start_at(dir, cx));
    frames(cx);
}

/// Every line written so far, from every day's file.
fn lines(dir: &Path) -> Vec<serde_json::Value> {
    let Ok(files) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(f.unwrap().path()).unwrap();
        out.extend(text.lines().map(|l| serde_json::from_str(l).unwrap()));
    }
    out
}

fn dispatch(cx: &mut VisualTestContext, id: &str) {
    let def = actions::find(id).unwrap();
    cx.update(|window, cx| window.dispatch_action((def.make)(), cx));
    frames(cx);
}

fn tag(gallery: &str) -> Edit {
    Edit::Tags(vec![(gallery.into(), vec![format!("{MARK}-tag")])])
}

/// Built without the feature and not started, nothing records; with it, only `STILLROOM_DIARY=1` starts one. The
/// folder is the state folder (Logs on macOS), never the library's.
#[gpui_kit::test]
fn diary_off_by_default(cx: &mut TestAppContext) {
    assert!(diary::wanted(Some("1")));
    for v in [None, Some(""), Some("0"), Some("true"), Some("yes")] {
        assert!(!diary::wanted(v), "{v:?}");
    }
    let home = Path::new("/home/me");
    assert_eq!(
        diary::dir_for(true, Some(home), None),
        Some(PathBuf::from("/home/me/Library/Logs/Stillroom/diary"))
    );
    assert_eq!(
        diary::dir_for(false, Some(home), Some(Path::new("/state"))),
        Some(PathBuf::from("/state/stillroom/diary"))
    );
    assert_eq!(
        diary::dir_for(false, Some(home), Some(Path::new("relative"))),
        Some(PathBuf::from("/home/me/.local/state/stillroom/diary"))
    );
    assert_eq!(diary::dir_for(false, None, None), None);

    let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    let default = manifest.lines().find(|l| l.starts_with("default =")).unwrap();
    assert!(!default.contains("diary"), "{default}");

    // an app that never started one, even with the variable set: the test build has no `diary` feature
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[("alpha", 1)]);
    let home = dir.path();
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("STILLROOM_DIARY", "1")];
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    view.update(cx, |app, cx| app.apply_edit(tag("alpha"), cx));
    frames(cx);
    assert!(!cx.update(|_, _| diary::on()));
    for sub in [".local/state", "Library/Logs"] {
        assert!(!home.join(sub).exists(), "{sub} written");
    }
}

/// A release build refuses the feature, and nothing that builds a release turns it on.
#[test]
fn diary_never_in_release() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/diary.rs")).unwrap();
    assert!(
        src.contains("#[cfg(all(feature = \"diary\", not(debug_assertions)))]\ncompile_error!("),
        "the release refusal is gone"
    );
    let dist = std::fs::read_to_string(format!("{root}/dist-workspace.toml")).unwrap();
    assert!(!dist.contains("diary"), "dist-workspace.toml names the diary");
    for f in std::fs::read_dir(format!("{root}/.github/workflows")).unwrap() {
        let path = f.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("diary"), "{} names the diary", path.display());
    }
    let mise = std::fs::read_to_string(format!("{root}/mise.toml")).unwrap();
    assert!(
        !mise.lines().any(|l| l.contains("--release") && l.contains("diary")),
        "a mise release task builds the diary"
    );
}

/// A library whose names and tags carry a marker, driven through keys, the palette (with the marker typed into
/// it), an edit, an undo and a gallery: the file has none of it, and every text field is one of the fixed words.
#[gpui_kit::test]
#[allow(clippy::too_many_lines)] // one walk through the window, then every line checked
fn diary_records_no_text(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gallery = format!("{MARK}-gallery");
    let data = library(dir.path(), None, &[(&gallery, 2), ("plain", 1)]);
    let (view, cx) = open(cx, &data, dir.path(), None);
    let book = dir.path().join("diary");
    record(cx, &book);

    view.update(cx, |app, cx| app.go(Screen::Gallery(gallery.clone()), cx));
    frames(cx);
    cx.simulate_keystrokes("secondary-,");
    frames(cx);
    cx.simulate_keystrokes("secondary-k");
    frames(cx);
    cx.simulate_input(MARK);
    frames(cx);
    cx.simulate_keystrokes("escape");
    frames(cx);
    view.update_in(cx, StillroomApp::close_palette);
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    view.update(cx, |app, cx| app.apply_edit(tag(&gallery), cx));
    frames(cx);
    cx.simulate_keystrokes("secondary-z");
    frames(cx);

    let files: Vec<_> = std::fs::read_dir(&book).unwrap().map(|f| f.unwrap().path()).collect();
    assert_eq!(files.len(), 1, "one file a day");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&files[0]).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let raw = std::fs::read_to_string(&files[0]).unwrap();
    assert!(!raw.contains(MARK), "library text in the diary:\n{raw}");
    assert!(!raw.contains(data.to_str().unwrap()), "a path in the diary");

    let all = lines(&book);
    let words = [
        // events
        "screen",
        "action",
        "escape",
        "edit",
        "undo",
        "redo",
        "dialog-open",
        "dialog-close",
        // sources
        "key",
        "menu",
        "palette",
        "click",
        // screens
        "choose-folder",
        "key-needed",
        "problem",
        "galleries",
        "gallery",
        "starred",
        "play",
        "search",
        "downloads",
        "settings",
        "help",
        "trash",
        "looks",
        "duplicates",
        "converting",
        "import",
        "collection",
        "smart-folder",
        "statistics",
        "rules",
        "plugins",
        "site-editor",
        "viewer",
        // dialogs
        "tag-editor",
        "collection-name",
        "collection-picker",
        "regroup",
        "rename-search",
        "tag-group-name",
        "export",
        "colour-picker",
        "reveal-prompt",
    ];
    for line in &all {
        for (field, value) in line.as_object().unwrap() {
            match value {
                serde_json::Value::String(s) => assert!(
                    words.contains(&s.as_str()) || actions::find(s).is_some(),
                    "{field}: {s:?} isn't a fixed word"
                ),
                serde_json::Value::Number(_) | serde_json::Value::Bool(_) => {}
                other => panic!("{field}: {other:?}"),
            }
        }
    }
    let has = |ev: &str, k: &str, v: &str| all.iter().any(|l| l["ev"] == ev && l[k] == v);
    assert!(has("screen", "screen", "gallery"), "{raw}");
    assert!(
        has("action", "id", "app.settings") && has("action", "from", "key"),
        "{raw}"
    );
    assert!(has("dialog-open", "dialog", "palette"), "{raw}");
    assert!(
        all.iter()
            .any(|l| l["ev"] == "dialog-close" && l["dialog"] == "palette" && l["acted"] == false),
        "the palette closed without acting: {raw}"
    );
    assert!(has("escape", "dialog", "palette"), "{raw}");
    assert!(all.iter().any(|l| l["ev"] == "edit"), "{raw}");
    assert!(all.iter().any(|l| l["ev"] == "undo" && l["undo"] == 1), "{raw}");
    assert!(all.iter().all(|l| l["t"].is_number() && l["gap_s"].is_number()));
}

/// Under quick-hide's cover and while locked nothing is written: not a key, an action, an edit or a screen.
#[gpui_kit::test]
fn diary_pauses_under_cover_and_lock(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, dir.path(), Some(K1));
    let book = dir.path().join("diary");
    record(cx, &book);
    dispatch(cx, "app.settings");
    let before = lines(&book).len();
    assert!(before >= 2, "a screen and an action");

    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    dispatch(cx, "app.help");
    cx.simulate_keystrokes("escape");
    view.update(cx, |app, cx| app.apply_edit(tag("alpha"), cx));
    frames(cx);
    assert_eq!(lines(&book).len(), before, "written under the cover");

    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    let after_cover = lines(&book).len();
    assert!(after_cover > before, "recording resumes with the cover down");

    view.update(cx, StillroomApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()));
    dispatch(cx, "app.help");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert_eq!(lines(&book).len(), after_cover, "written while locked");
}

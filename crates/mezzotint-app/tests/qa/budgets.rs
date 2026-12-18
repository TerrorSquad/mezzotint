//! Click budgets (M32 decision 6, Task 14): the walkthrough scripts in tools/qa/walks/ run here in the harness, no
//! Xvfb, so CI counts them. The driver reads the same language (`qa::steps`), finds each control exactly as the real
//! window's driver does (`qa::socket::where_in`, the answer to `where <id>`) and clicks its middle; keys are the
//! scripts' xdotool names turned into GPUI's; the desktop's folder picker (`pick`) is answered with
//! `simulate_path_prompt_response`, so the whole task counts.
//!
//! Each task's clicks and keys are held to tools/qa/budgets.toml: more fails, fewer prints a note to lower the
//! budget. Changing a budget is a reviewed diff with a reason.

use super::walks::TASKS;
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use crate::common::{env, start};
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};
use mezzotint_app::qa::socket;
use mezzotint_app::qa::steps::{self, Step};
use std::path::{Path, PathBuf};
use std::time::Duration;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../mezzotint-core/tests/fixtures");
const BUDGETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/qa/budgets.toml");
const WALKS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/qa/walks");

/// `visited`'s places.json, the same in `walk.py`: alpha left at a picture in its viewer.
const VISITED_PLACES: &str = r#"{"galleries":{"alpha":{"file":"ebd65cf2998e.jpg","mode":"single"}}}"#;

/// A task's budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Budget {
    clicks: usize,
    keys: usize,
}

fn budgets() -> Vec<(String, Budget)> {
    let text = std::fs::read_to_string(BUDGETS).unwrap();
    let table: toml::Table = text.parse().unwrap();
    table
        .into_iter()
        .map(|(task, v)| {
            let n = |k: &str| {
                let v = v.get(k).and_then(toml::Value::as_integer);
                usize::try_from(v.unwrap_or_else(|| panic!("[{task}] has no {k}"))).unwrap()
            };
            let b = Budget {
                clicks: n("clicks"),
                keys: n("keys"),
            };
            (task, b)
        })
        .collect()
}

/// Every task's script has a budget, and every budget a script.
#[test]
fn every_walk_has_a_budget() {
    let mut have: Vec<String> = budgets().into_iter().map(|(t, _)| t).collect();
    have.sort();
    let mut want: Vec<String> = TASKS.iter().map(|t| (*t).to_string()).collect();
    want.sort();
    assert_eq!(have, want, "tools/qa/budgets.toml and tools/qa/walks/ disagree");
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// `walk.py`'s fixtures, made the same way: a copy of the core's fixture library (its files' times as written) with
/// short site gaps, past the
/// welcome for `plain` (and `copies`, with its gallery of near copies, and `visited`, with a place in alpha), its key in the environment for `keyed` (and nowhere for `keyless`).
fn fixture(name: &str, work: &Path, site: &str) -> Vec<(String, String)> {
    let mut vars = vec![
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK".to_string(), "1".to_string()),
        ("SITE".into(), site.into()),
    ];
    if name == "none" {
        return vars;
    }
    let data = work.join("library");
    let src = if name.starts_with("key") {
        "library-keyed"
    } else {
        "library-plain"
    };
    copy_tree(&Path::new(FIXTURES).join(src), &data);
    // each file's time as written (git keeps none), as core's `fixture_library` sets them: the fixture's pictures
    // are years old, so only what a walk downloads or adds is on New pictures (M47 D2)
    let times = std::fs::read_to_string(Path::new(FIXTURES).join(format!("{src}.mtimes"))).unwrap();
    for line in times.lines() {
        let (path, secs) = line.split_once('\t').unwrap();
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(secs.parse().unwrap());
        if let Ok(f) = std::fs::File::open(data.join(path)) {
            f.set_modified(t).unwrap();
        }
    }
    std::fs::write(
        data.join("test-downloads.json"),
        r#"{"pageDelayMs":50,"imageDelayMs":10}"#,
    )
    .unwrap();
    if name == "copies" {
        // plain, with a gallery of two near copies for the Duplicates screen
        copy_tree(
            &Path::new(WALKS).join("../fixtures/copies"),
            &data.join("images/copies"),
        );
    }
    if name == "plain" || name == "copies" || name == "visited" {
        std::fs::create_dir_all(data.join("mezzotint")).unwrap();
        std::fs::write(data.join("mezzotint/prefs.json"), r#"{"welcomed":true}"#).unwrap();
    }
    if name == "visited" {
        // a place left in alpha's viewer, as an owner who looked at it before: Home's Continue shelf
        std::fs::write(data.join("mezzotint/places.json"), VISITED_PLACES).unwrap();
    }
    if name == "keyed" {
        vars.push(("MEZZOTINT_KEY".into(), super::crawl::K1.into()));
    }
    vars.push(("DATA_DIR".into(), data.to_string_lossy().into_owned()));
    vars
}

/// An xdotool key name as GPUI's keystroke (the walks run on Linux, where `ctrl` is GPUI's `secondary`).
fn gpui_key(xdo: &str) -> String {
    xdo.split('+')
        .map(|part| match part {
            "ctrl" => "secondary".to_string(),
            "Return" | "KP_Enter" => "enter".into(),
            "Escape" => "escape".into(),
            "BackSpace" => "backspace".into(),
            "Tab" => "tab".into(),
            "Delete" => "delete".into(),
            "grave" => "`".into(),
            "Up" | "Down" | "Left" | "Right" | "Home" | "End" => part.to_lowercase(),
            p => p.to_lowercase(),
        })
        .collect::<Vec<_>>()
        .join("-")
}

/// Draws a frame and lets background work and short timers (a search's pause) land.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.background_executor.advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
    }
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
    });
}

fn find(cx: &mut VisualTestContext, id: &str) -> Option<gpui_kit::Point<gpui_kit::Pixels>> {
    let b = cx.update(|window, _| socket::where_in(window, id))?;
    Some(point(px(b[0] + b[2] / 2.), px(b[1] + b[3] / 2.)))
}

/// Runs `task`'s script in the harness: its clicks and keys, or the step it stopped at.
/// `pick rebuild-file`: a rebuild file of one gallery on the fake site, sealed with `correct horse battery` (cheaply:
/// a file's own header says how hard its passphrase is to try).
fn rebuild_file(dir: &Path, site_url: &str) -> PathBuf {
    use mezzotint_core::rebuild::{self, Contents, Gallery, RebuildKey};
    mezzotint_core::passphrase::CHEAP_NEW_WRAPS.store(true, std::sync::atomic::Ordering::SeqCst);
    let c = Contents {
        version: rebuild::VERSION,
        galleries: vec![Gallery {
            title: "Sea".into(),
            sources: vec![format!("{site_url}/g/sea-3-800-0")],
            ..Gallery::default()
        }],
        ..Contents::default()
    };
    let file = dir.join("mezzotint-rebuild-20261210-101010.mzrebuild");
    let key = RebuildKey::new("correct horse battery").unwrap();
    std::fs::write(&file, rebuild::seal(&serde_json::to_vec(&c).unwrap(), &key)).unwrap();
    file
}

#[allow(clippy::too_many_lines)] // one step language, one arm each
fn walk(cx: &mut TestAppContext, task: &str) -> Result<(usize, usize), String> {
    let text = std::fs::read_to_string(Path::new(WALKS).join(format!("{task}.walk"))).unwrap();
    let script = steps::parse(&text)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let work = tempfile::tempdir().unwrap();
    let home = work.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let Step::Open(fixture_name) = &script[0] else {
        unreachable!("parse puts open first")
    };
    let vars = fixture(fixture_name, work.path(), &site.url(""));
    let site_url = site.url("").trim_end_matches('/').to_string();
    let borrowed: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (view, cx) = start(cx, env(&home, &borrowed));
    // the walks run on Linux: its ☰ menu too, on whatever system the harness runs
    cx.update(|_, cx| {
        cx.set_global(mezzotint_app::thumbs::QaKnobs {
            menu_button: Some(true),
            ..Default::default()
        });
    });
    cx.simulate_resize(gpui_kit::size(px(1280.), px(800.)));
    settle(cx);
    let (mut clicks, mut keys) = (0, 0);
    for (n, step) in script.iter().enumerate().skip(1) {
        let at = |what: &str| format!("{task}: step {} (`{step:?}`): {what}", n + 1);
        let (c, k) = step.cost();
        clicks += c;
        keys += k;
        match step {
            Step::Click(id) | Step::RightClick(id) => {
                let Some(p) = find(cx, id) else {
                    return Err(at("isn't drawn"));
                };
                if matches!(step, Step::Click(_)) {
                    cx.simulate_click(p, Modifiers::none());
                } else {
                    cx.simulate_mouse_down(p, MouseButton::Right, Modifiers::none());
                    cx.simulate_mouse_up(p, MouseButton::Right, Modifiers::none());
                }
            }
            Step::Key(names) => {
                for name in names {
                    cx.simulate_keystrokes(&gpui_key(name));
                    settle(cx);
                }
            }
            Step::Type(text) => cx.simulate_input(&text.replace("$SITE", &site_url)),
            Step::Clip(text) => {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.replace("$SITE", &site_url)));
            }
            Step::Pick(what) => {
                if !cx.did_prompt_for_paths() {
                    return Err(at("no folder picker is open"));
                }
                let folder = work.path().join(format!("picked-{n}"));
                if what == "zed-theme" {
                    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/themes/zed-tidewater.json");
                    cx.simulate_path_prompt_response(move |_| Some(vec![file]));
                    settle(cx);
                    continue;
                }
                if what == "cookies" {
                    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cookies.txt");
                    cx.simulate_path_prompt_response(move |_| Some(vec![file]));
                    settle(cx);
                    continue;
                }
                if what == "rebuild-file" {
                    let file = rebuild_file(work.path(), &site_url);
                    cx.simulate_path_prompt_response(move |_| Some(vec![file]));
                    settle(cx);
                    continue;
                }
                if what == "eagle" {
                    // the same Eagle library core's import tests read
                    let lib = crate::common::ways_in::eagle_library(&folder);
                    cx.simulate_path_prompt_response(move |_| Some(vec![lib]));
                    settle(cx);
                    continue;
                }
                if what == "library" {
                    copy_tree(&Path::new(FIXTURES).join("library-plain"), &folder);
                } else {
                    std::fs::create_dir_all(&folder).unwrap();
                }
                cx.simulate_path_prompt_response(move |_| Some(vec![folder]));
            }
            Step::Launch(what) => {
                // `loose`: the first of the fixture's three pictures, copied outside the library, handed over as
                // the socket hands a later launch's `file://` line
                debug_assert_eq!(what, "loose");
                let folder = work.path().join("loose");
                copy_tree(&Path::new(WALKS).join("../fixtures/loose"), &folder);
                let url = url::Url::from_file_path(folder.join("a.png")).unwrap().to_string();
                let arrival = mezzotint_app::send::parse_args(&[url]);
                view.update_in(cx, |app, window, cx| app.receive(arrival, window, cx));
            }
            Step::Wait(id) => {
                let mut seen = find(cx, id).is_some();
                // up to 5 s of real time: a download from the fake site lands on its own clock, slower while the
                // whole suite runs beside it
                for _ in 0..250 {
                    if seen {
                        break;
                    }
                    settle(cx);
                    std::thread::sleep(Duration::from_millis(20));
                    seen = find(cx, id).is_some();
                }
                if !seen {
                    return Err(at("never appeared"));
                }
            }
            Step::Expect(id) if find(cx, id).is_none() => return Err(at("isn't drawn")),
            Step::ExpectNot(id) if find(cx, id).is_some() => return Err(at("is still drawn")),
            _ => {}
        }
        settle(cx);
    }
    drop(rt);
    Ok((clicks, keys))
}

/// Runs a task's walk in the harness and holds it to its budget.
fn hold(cx: &mut TestAppContext, task: &str) {
    let budget = budgets()
        .into_iter()
        .find(|(t, _)| t == task)
        .unwrap_or_else(|| panic!("{task} has no budget in tools/qa/budgets.toml"))
        .1;
    let (clicks, keys) = walk(cx, task).unwrap_or_else(|e| panic!("the walk didn't finish: {e}"));
    assert!(
        clicks <= budget.clicks && keys <= budget.keys,
        "{task} got longer than its budget: {clicks} clicks, {keys} keys (budget {}, {}). Shorten the task, or \
         raise its budget in tools/qa/budgets.toml with a reason.",
        budget.clicks,
        budget.keys
    );
    if (clicks, keys) != (budget.clicks, budget.keys) {
        println!(
            "note: {task} now takes {clicks} clicks, {keys} keys (budget {}, {}): lower its budget in \
             tools/qa/budgets.toml",
            budget.clicks, budget.keys
        );
    }
}

/// The xdotool names the scripts use, as GPUI's.
#[test]
fn keys_translate() {
    assert_eq!(gpui_key("ctrl+k"), "secondary-k");
    assert_eq!(gpui_key("ctrl+shift+h"), "secondary-shift-h");
    assert_eq!(gpui_key("Return"), "enter");
    assert_eq!(gpui_key("grave"), "`");
    assert_eq!(gpui_key("4"), "4");
    let _: PathBuf = PathBuf::from(WALKS);
}

/// One test per task, so a long walk fails on its own: `click_budgets_hold::<task>`.
mod click_budgets_hold {
    use super::hold;
    use gpui_kit::TestAppContext;

    macro_rules! tasks {
        ($($name:ident => $task:literal),* $(,)?) => {
            $(
                #[gpui_kit::test]
                fn $name(cx: &mut TestAppContext) {
                    hold(cx, $task);
                }
            )*

            /// Every task in the walks has its test here.
            #[test]
            fn every_task_tested() {
                let mut here = vec![$($task),*];
                here.sort_unstable();
                let mut all = super::TASKS.to_vec();
                all.sort_unstable();
                assert_eq!(here, all);
            }
        };
    }

    tasks! {
        first_library => "first-library",
        first_start => "first-start",
        download_gallery => "download-gallery",
        failed_download => "failed-download",
        find_decide => "find-decide",
        find_by_tag => "find-by-tag",
        rate_picture => "rate-picture",
        tag_gallery => "tag-gallery",
        add_to_collection => "add-to-collection",
        undo_trash => "undo-trash",
        blur_gallery => "blur-gallery",
        make_collages => "make-collages",
        go_through => "go-through",
        compare_picked => "compare-picked",
        restore_trash => "restore-trash",
        empty_trash => "empty-trash",
        trash_ticks => "trash-ticks",
        search_picture => "search-picture",
        slideshow => "slideshow",
        backup => "backup",
        lock_unlock => "lock-unlock",
        lock_now => "lock-now",
        hide_reveal => "hide-reveal",
        switch_library => "switch-library",
        install_plugin => "install-plugin",
        make_rule => "make-rule",
        close_dialogs => "close-dialogs",
        start_over => "start-over",
        start_over_confirm => "start-over-confirm",
        lost_key => "lost-key",
        linux_menu => "linux-menu",
        take_tour => "take-tour",
        import_zed_theme => "import-zed-theme",
        fold_sidebar => "fold-sidebar",
        keep_bigger => "keep-bigger",
        keep_duplicate => "keep-duplicate",
        rebuild => "rebuild",
        sign_in_help => "sign-in-help",
        paste_address => "paste-address",
        go_back => "go-back",
        open_home => "open-home",
        try_recovery_key => "try-recovery-key",
        sort_what_arrives => "sort-what-arrives",
        import_eagle => "import-eagle",
        open_picture => "open-picture",
        report_site => "report-site",
    }
}

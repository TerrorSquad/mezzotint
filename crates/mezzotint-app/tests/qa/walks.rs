//! The walkthrough driver (M32 Task 13): its step language, its scripts in tools/qa/walks/, and the socket question it
//! asks the window (`where <id>`), which a shipped build doesn't have.

use super::{frames, open};
use crate::common::library;
use gpui_kit::TestAppContext;
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt as _;
use mezzotint_app::instance;
use mezzotint_app::qa::socket;
use mezzotint_app::qa::steps::{self, Step};
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

/// The plan's tasks (decision 6), one script each.
pub(super) const TASKS: &[&str] = &[
    "first-library",
    "first-start",
    "download-gallery",
    "failed-download",
    "find-decide",
    "find-by-tag",
    "rate-picture",
    "tag-gallery",
    "add-to-collection",
    "undo-trash",
    "blur-gallery",
    "make-collages",
    "go-through",
    "compare-picked",
    "restore-trash",
    "empty-trash",
    "trash-ticks",
    "search-picture",
    "slideshow",
    "backup",
    "lock-unlock",
    "lock-now",
    "hide-reveal",
    "switch-library",
    "install-plugin",
    "make-rule",
    "close-dialogs",
    "start-over",
    "start-over-confirm",
    "lost-key",
    "linux-menu",
    "take-tour",
    "import-zed-theme",
    "fold-sidebar",
    "keep-bigger",
    "keep-duplicate",
    "rebuild",
    "sign-in-help",
    "paste-address",
    "go-back",
    "open-home",
    "try-recovery-key",
    "sort-what-arrives",
    "import-eagle",
    "open-picture",
    "report-site",
];

fn walks() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/qa/walks"))
}

/// The language parses what it should and refuses the rest with the line, and every task's script parses, opens
/// first and does something.
#[test]
fn walk_dsl_parses() {
    let ok = steps::parse("# a comment\nopen plain\nnote find it\nclick nav-trash\nkey ctrl+k Return\ntype alpha\n")
        .unwrap();
    assert_eq!(ok[0], Step::Open("plain".into()));
    assert_eq!(ok[3], Step::Key(vec!["ctrl+k".into(), "Return".into()]));
    assert_eq!(steps::cost(&ok), (1, 3));
    let picked = steps::parse("open plain\nclick backup-choose\npick empty\n").unwrap();
    assert_eq!(picked[2], Step::Pick("empty".into()));
    assert_eq!(steps::cost(&picked), (2, 0), "the picker's own button is a click");
    let clipped = steps::parse("open plain\nclip $SITE/g/a-3-800-0 and more\nkey ctrl+v\n").unwrap();
    assert_eq!(clipped[1], Step::Clip("$SITE/g/a-3-800-0 and more".into()));
    assert_eq!(steps::cost(&clipped), (0, 1), "the clipboard costs no click and no key");
    let launched = steps::parse("open plain\nlaunch loose\nkey Right\n").unwrap();
    assert_eq!(launched[1], Step::Launch("loose".into()));
    assert_eq!(
        steps::cost(&launched),
        (1, 1),
        "the file manager's double-click is a click"
    );
    for (bad, why) in [
        ("click nav-trash\n", "first"),
        ("open plain\nopen plain\n", "first"),
        ("open somewhere\n", "unknown fixture"),
        ("open plain\nclick\n", "argument"),
        ("open plain\nclip\n", "argument"),
        ("open plain\nclick two ids\n", "one id"),
        ("open plain\ntap x\n", "unknown step"),
        ("open plain\npick somewhere\n", "unknown folder"),
        ("open plain\nlaunch somewhere\n", "unknown launch"),
        ("open plain\nlaunch\n", "argument"),
        ("# nothing\n", "no steps"),
    ] {
        let e = steps::parse(bad).unwrap_err();
        assert!(e.contains(why), "{bad:?}: {e}");
    }
    let mut found: Vec<String> = std::fs::read_dir(walks())
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            (p.extension()? == "walk").then(|| p.file_stem().unwrap().to_string_lossy().into_owned())
        })
        .collect();
    found.sort();
    let mut want: Vec<String> = TASKS.iter().map(|t| (*t).to_string()).collect();
    want.sort();
    assert_eq!(found, want, "one script per task");
    for task in TASKS {
        let text = std::fs::read_to_string(walks().join(format!("{task}.walk"))).unwrap();
        let s = steps::parse(&text).unwrap_or_else(|e| panic!("{task}: {e}"));
        assert!(steps::cost(&s) != (0, 0), "{task} does nothing");
        assert!(
            s.iter().any(|s| matches!(s, Step::Note(_))),
            "{task} says what the newcomer wants"
        );
    }
}

fn ask(dir: &std::path::Path, lines: &[&str]) -> String {
    let mut s = UnixStream::connect(instance::socket_path(dir)).unwrap();
    let mut msg = String::from(instance::HELLO);
    for l in lines {
        msg.push_str(l);
        msg.push('\n');
    }
    s.write_all(msg.as_bytes()).unwrap();
    s.shutdown(std::net::Shutdown::Write).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

/// With the questions on, the socket answers `where` with a drawn control's bounds (a registry id, an observed card,
/// an accessible name), `none` for one not drawn, and `screen`; nothing is handed on. Off, the same message is an
/// ordinary hand-off.
#[gpui_kit::test]
fn qa_socket_answers_where(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let data = library(dir.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (_view, cx) = open(cx, &data, dir.path());
    frames(cx);
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        socket::publish(window);
    });
    let run = tempfile::tempdir().unwrap();
    let (tx, rx) = async_channel::unbounded();
    let _listener = instance::listen(run.path(), tx).unwrap();
    socket::enable(true);
    for id in ["filter-toggle", "gallery-card-0", "label:Filter"] {
        let reply = ask(run.path(), &["where", id]);
        let n: Vec<f32> = reply.split_whitespace().map(|v| v.parse().unwrap()).collect();
        assert!(n.len() == 4 && n[2] > 0. && n[3] > 0., "{id}: {reply:?}");
    }
    assert_eq!(ask(run.path(), &["where", "no-such-control"]), "none\n");
    assert_eq!(ask(run.path(), &["screen"]), "galleries\n");
    assert!(ask(run.path(), &["controls"]).contains("filter-toggle\tFilter"));
    assert!(rx.try_recv().is_err(), "a question isn't handed on");
    socket::enable(false);
    assert_eq!(ask(run.path(), &["where", "filter-toggle"]).as_bytes(), instance::OK);
    // the listener answers before it hands the message on: wait for it, a little
    let handed = (0..200).find_map(|_| {
        rx.try_recv().ok().or_else(|| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            None
        })
    });
    assert_eq!(handed, Some(vec!["where".to_string(), "filter-toggle".into()]));
}

/// The question exists only with `test-support`, which a dist build never has: the module and its one call are
/// gated, the feature isn't a default, and dist's features don't name it.
#[test]
fn qa_socket_absent_in_release() {
    let root = env!("CARGO_MANIFEST_DIR");
    let read = |p: &str| std::fs::read_to_string(format!("{root}/{p}")).unwrap();
    let gate = "#[cfg(feature = \"test-support\")]\n";
    assert!(read("src/qa/mod.rs").contains(&format!("{gate}pub mod socket;")));
    let instance = read("src/instance.rs");
    let calls: Vec<_> = instance.match_indices("qa::socket").collect();
    assert_eq!(calls.len(), 1, "one call into the questions");
    let before = &instance[..calls[0].0];
    let line_start = before.rfind("\n    if let").unwrap();
    assert!(
        before[..=line_start].ends_with(&format!("\n    {gate}")),
        "the call is gated"
    );
    let main = read("src/main.rs");
    for (at, _) in main.match_indices("qa::socket") {
        let line_start = main[..at].rfind('\n').unwrap();
        assert!(
            main[..=line_start].ends_with(&format!("    {gate}")),
            "main's call is gated"
        );
    }
    let manifest = read("Cargo.toml");
    assert!(
        !manifest
            .lines()
            .any(|l| l.starts_with("default") && l.contains("test-support")),
        "test-support on by default"
    );
    let dist = read("../../dist-workspace.toml");
    // dist builds the default features (no `features` line) or a list without test-support
    let features = dist.lines().find(|l| l.starts_with("features")).unwrap_or_default();
    assert!(
        !features.contains("test-support"),
        "dist builds with test-support: {features}"
    );
}

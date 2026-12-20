//! The crawler's view of the window (M32 decision 1): a `Place` (the screen, the overlays open over it and what is
//! picked) to check that Esc unwinds what a click opened, and `tree_digest` to check that what a click wrote to the
//! library undoes. Test builds only: the module exists only with `test-support`.

use crate::app::MezzotintApp;
use gpui_kit::App;
use mezzotint_core::key::Key;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Where the window stands, scroll-free: the crawler compares one before a click with one after Esc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// `qa::screen_name` of the screen.
    pub screen: &'static str,
    /// What is drawn over the screen, by name, in a fixed order (the root's own overlays and the viewer).
    pub overlays: Vec<&'static str>,
    /// The picked galleries' or pictures' ids or the ticked Trash entries, sorted, and whether a grid is picking.
    pub selection: Vec<String>,
}

/// The window's `Place` now.
#[must_use]
pub fn place(app: &MezzotintApp, cx: &App) -> Place {
    let mut overlays = Vec::new();
    let mut on = |shown: bool, name: &'static str| {
        if shown {
            overlays.push(name);
        }
    };
    // the same name the diary and the control registry give a frame with the viewer open
    on(app.viewer.is_some(), crate::qa::frame_name(&app.screen, true));
    on(app.viewer.as_ref().is_some_and(|v| v.read(cx).pass_card), "pass-card");
    on(app.survey.is_some(), "survey");
    on(app.loose.is_some(), "loose-viewer");
    on(app.cheat_sheet, "cheat-sheet");
    on(app.export.is_some(), "export");
    on(app.choosing.is_some(), "plugin-chooser");
    on(app.palette.is_some(), "palette");
    on(app.tag_editor.is_some(), "tag-editor");
    on(app.regroup.is_some(), "regroup");
    on(app.collage.dialog_open(), "collages");
    on(app.smart_dialog.is_some(), "smart-dialog");
    on(app.colour_picker.is_some(), "colour-picker");
    on(app.clear_seen_ask, "clear-seen");
    on(app.delete_now_ask.is_some(), "delete-now");
    on(app.keep_bigger_ask.is_some(), "keep-bigger");
    on(app.start_over.is_some(), "start-over");
    on(app.rebuild.is_some(), "rebuild");
    on(app.reveal_prompt.is_some(), "reveal-prompt");
    on(app.collection_picker.is_some(), "collection-picker");
    on(app.collection_naming.is_some(), "collection-naming");
    on(app.tag_group_naming.is_some(), "tag-group-naming");
    on(app.sign_in_help.is_some(), "sign-in-help");
    on(app.report.is_some(), "report-site");
    on(app.recovery.is_some(), "recovery-check");
    on(app.tour.is_some(), "tour");
    on(app.hidden, "cover");
    let mut selection = Vec::new();
    // the grid on screen: the other keeps its own state for when it comes back
    let grid = matches!(
        app.screen,
        crate::app::Screen::Galleries | crate::app::Screen::Collection(_) | crate::app::Screen::SmartFolder(_)
    );
    if let Some(g) = app.galleries.as_ref().filter(|_| grid) {
        let g = g.read(cx);
        if g.selecting {
            selection.push("galleries:selecting".to_string());
        }
        selection.extend(g.selected.keys().map(|k| format!("gallery:{k}")));
    }
    if let Some(p) = app.pictures.as_ref().filter(|_| !grid) {
        let p = p.read(cx);
        if p.selecting {
            selection.push("pictures:selecting".to_string());
        }
        selection.extend(p.selected.keys().map(|(g, f)| format!("picture:{g}/{f}")));
    }
    if let Some(t) = app.trash.as_ref().filter(|_| app.screen == crate::app::Screen::Trash) {
        // a gallery entry by its gallery's name: an undone restore trashes it again under a new time
        selection.extend(t.read(cx).picked.keys().map(|e| match e {
            crate::trash_screen::Entry::Gallery(dir) => {
                format!("trash:gallery:{}", dir.split_once('-').map_or(dir.as_str(), |(_, n)| n))
            }
            crate::trash_screen::Entry::Picture(g, f) => format!("trash:picture:{g}/{f}"),
        }));
    }
    selection.sort();
    Place {
        screen: crate::qa::screen_name(&app.screen),
        overlays,
        selection,
    }
}

/// One file of the library: its path under the data folder, its length and the SHA-256 of its content (opened,
/// when it is sealed and a key is given: a re-seal changes the bytes, not what they hold). An empty file, `[]` or
/// JSON holding nothing (`[]`, `{}`, `{"pairs": []}`) is left out: the format never deletes an organising file, so
/// an undone first star leaves `[]` behind. JSON is hashed by what it holds, not its layout or
/// the order of an object's keys.
pub type Entry = (String, u64, [u8; 32]);

/// What `tree_digest` leaves out, relative to the data folder: caches and viewing history, which a click may change
/// without an undo (CLAUDE.md keeps them out of backups too). A prefix matches a folder or a file name's start.
pub const DIGEST_SKIP: &[&str] = &[
    "mezzotint/index",
    "mezzotint/seen.json",
    "mezzotint/places.json",
    "mezzotint/prefs.json",
    "mezzotint/site-health.json",
    // the engine's record of addresses (ADR 0035), written half a second after the work it records, so after a
    // later click; cleared only on its own screen, never an edit
    "mezzotint/history.json",
    // and the temporary file it is written through
    "mezzotint/.history.json.",
    "mezzotint/lock",
    // the Search by look model: a download, not library content (backups leave it out too)
    "mezzotint/models/",
    "thumbs/",
    "images/.staging",
];

/// Every file under `data` but the skipped ones, sorted by path.
///
/// # Panics
/// When the folder can't be read (a test helper).
#[must_use]
pub fn tree_digest(data: &Path, key: Option<&Key>) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut todo: Vec<PathBuf> = vec![data.to_path_buf()];
    while let Some(dir) = todo.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.flatten() {
            let path = entry.path();
            let rel = path
                .strip_prefix(data)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if DIGEST_SKIP.iter().any(|s| rel.starts_with(s)) {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                todo.push(path);
                continue;
            }
            let Ok(raw) = std::fs::read(&path) else { continue };
            let bytes = mezzotint_core::stored::open_stored(raw.clone(), key).unwrap_or(raw);
            // an organising file emptied by an undo stays as `[]` or `{}` (the format deletes nothing): the same as
            // no file
            let json = serde_json::from_slice::<serde_json::Value>(&bytes).ok();
            if bytes.trim_ascii().is_empty() || json.as_ref().is_some_and(empty) {
                continue;
            }
            // JSON by what it holds, not its layout: a file another tool wrote compact reads the same once Mezzotint
            // has written it back pretty (a merge's undo puts back the content, in Mezzotint's own layout)
            let bytes = json
                .and_then(|v| serde_json::to_vec(&sorted_keys(v)).ok())
                .unwrap_or(bytes);
            let len = bytes.len() as u64;
            out.push((rel, len, Sha256::digest(&bytes).into()));
        }
    }
    out.sort();
    out
}

/// What differs between two digests, as `+ path`, `- path` and `~ path` lines.
#[must_use]
pub fn digest_diff(before: &[Entry], after: &[Entry]) -> Vec<String> {
    let mut lines = Vec::new();
    for b in before {
        match after.iter().find(|a| a.0 == b.0) {
            None => lines.push(format!("- {}", b.0)),
            Some(a) if a != b => lines.push(format!("~ {}", b.0)),
            Some(_) => {}
        }
    }
    for a in after {
        if !before.iter().any(|b| b.0 == a.0) {
            lines.push(format!("+ {}", a.0));
        }
    }
    lines
}

/// `v` with every object's keys in order: a map's order means nothing (an undone rating puts its gallery back last in
/// `labels.json`).
fn sorted_keys(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Object(o) => {
            let mut pairs: Vec<(String, serde_json::Value)> = o.into_iter().collect();
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            serde_json::Value::Object(pairs.into_iter().map(|(k, v)| (k, sorted_keys(v))).collect())
        }
        serde_json::Value::Array(a) => serde_json::Value::Array(a.into_iter().map(sorted_keys).collect()),
        v => v,
    }
}

/// JSON that holds nothing: null, an empty list or text, or an object of such.
fn empty(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Null => true,
        serde_json::Value::Array(a) => a.is_empty(),
        serde_json::Value::String(t) => t.is_empty(),
        serde_json::Value::Object(o) => o.values().all(empty),
        _ => false,
    }
}

/// One step of a monkey walk (M32 decision 2), by what it names rather than where it was drawn, so a replay survives
/// a layout change: a control by its registry id (a menu row by its label), a registry action by id, a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// `click <id>`: the noted control with this id (`qa::controls`), or an observed element's.
    Click(String),
    /// `menu <label>`: the open menu's row with this label.
    Menu(String),
    /// `action <id>`: a registry action (`actions::run`).
    Action(String),
    /// `key <keystroke>`: one keystroke in GPUI's syntax.
    Key(String),
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Step::Click(id) => write!(f, "click {id}"),
            Step::Menu(label) => write!(f, "menu {label}"),
            Step::Action(id) => write!(f, "action {id}"),
            Step::Key(key) => write!(f, "key {key}"),
        }
    }
}

/// A walk as a `.walk` file: a comment heading, then one step per line.
#[must_use]
pub fn walk_text(heading: &str, steps: &[Step]) -> String {
    let mut out = String::new();
    for l in heading.lines() {
        out.push_str("# ");
        out.push_str(l);
        out.push('\n');
    }
    for s in steps {
        out.push_str(&s.to_string());
        out.push('\n');
    }
    out
}

/// A `.walk` file's steps (`#` lines and blank ones skipped), or the first bad line (1-based) and why.
///
/// # Errors
/// A line that isn't `click`, `menu`, `action` or `key` followed by its argument.
pub fn parse_walk(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(' ').map_or((line, ""), |(w, r)| (w, r.trim()));
        if rest.is_empty() {
            return Err(format!("line {}: needs an argument: {line}", n + 1));
        }
        steps.push(match word {
            "click" => Step::Click(rest.into()),
            "menu" => Step::Menu(rest.into()),
            "action" => Step::Action(rest.into()),
            "key" => Step::Key(rest.into()),
            _ => return Err(format!("line {}: unknown step: {line}", n + 1)),
        });
    }
    Ok(steps)
}

/// Zeller's ddmin: the shortest sublist of `steps` (order kept) that `fails` still fails on, found by dropping
/// chunks (halves, then quarters, down to single steps) while the rest still fails. `fails(steps)` must be true.
/// Each call of `fails` is one replay, so it is asked at most `budget` times; past that the shortest found so far
/// is kept.
pub fn ddmin<T: Clone>(steps: &[T], budget: usize, fails: &mut dyn FnMut(&[T]) -> bool) -> Vec<T> {
    let mut list = steps.to_vec();
    let mut asked = 0;
    let mut chunks = 2usize;
    while list.len() >= 2 && asked < budget {
        let size = list.len().div_ceil(chunks);
        let mut shrunk = false;
        let mut start = 0;
        while start < list.len() && asked < budget {
            // the complement of one chunk: a chunk alone rarely fails, so ddmin's subset pass is left out
            let rest: Vec<T> = list[..start]
                .iter()
                .chain(list[(start + size).min(list.len())..].iter())
                .cloned()
                .collect();
            asked += 1;
            if !rest.is_empty() && fails(&rest) {
                list = rest;
                chunks = (chunks - 1).max(2);
                shrunk = true;
                break;
            }
            start += size;
        }
        if !shrunk {
            if size == 1 {
                break;
            }
            chunks = (chunks * 2).min(list.len());
        }
    }
    list
}

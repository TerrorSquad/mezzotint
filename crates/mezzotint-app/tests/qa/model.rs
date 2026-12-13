//! Model-based tests (M32 decision 9, Task 11): seeded walks of ops (screens, picks, edits, undo and redo, the
//! palette, a reveal, a lock) run on the real window over the encrypted crawl fixture and on `qa::model::Model`
//! side by side; after every op the window's state and its library (read through `OpenLibrary`'s listings) must be
//! the model's, and an undo must bring back the files as they were before the edit. A failing walk is shrunk with
//! the monkey's ddmin and written to `target/qa/model-<seed>.walk`; `MEZZOTINT_MODEL_REPLAY=<file>` replays one.
//!
//! `MEZZOTINT_MODEL_SEED`, `MEZZOTINT_MODEL_SEEDS` and `MEZZOTINT_MODEL_STEPS` (CI: 4 x 200) set the run.

use super::crawl::{K1, TRASHED_BY_UNDO, Trail, World, open_world, trash_free};
use super::monkey::{first_seed, number, qa_dir, settle};
use gpui_kit::TestAppContext;
use mezzotint_app::actions;
use mezzotint_app::qa::model::{self, Model, Op};
use mezzotint_app::qa::walk::{self, Entry};
use mezzotint_app::undo;
use mezzotint_core::collections::Collection;
use mezzotint_core::edits::Edit;
use mezzotint_core::labels::Rated;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::{RngCore as _, SeedableRng as _};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

const TAGS: &[&str] = &["red", "sea", "sky"];

/// The library's files (`walk::tree_digest`, a Trash folder by the gallery's name alone: an undone restore trashes
/// it again under a new time) and the text of its JSON files, to say what an undo left changed.
struct Files {
    digest: Vec<Entry>,
    texts: BTreeMap<String, String>,
}

fn files(w: &World) -> Files {
    let mut texts = BTreeMap::new();
    let digest = w
        .digest()
        .into_iter()
        .map(|(path, len, mut hash)| {
            if std::path::Path::new(&path).extension().is_some_and(|e| e == "json") {
                let raw = std::fs::read(w.data.join(&path)).unwrap_or_default();
                let bytes = mezzotint_core::stored::open_stored(raw.clone(), w.key.as_ref()).unwrap_or(raw);
                // a set kept as a list: an undone unstar stars the picture again, at the end of the list
                if path.ends_with("/starred.json")
                    && let Ok(mut list) = serde_json::from_slice::<Vec<String>>(&bytes)
                {
                    list.sort();
                    let mut h = std::hash::DefaultHasher::new();
                    std::hash::Hash::hash(&list, &mut h);
                    hash = [0; 32];
                    hash[..8].copy_from_slice(&std::hash::Hasher::finish(&h).to_le_bytes());
                }
                texts.insert(trash_free(&path), String::from_utf8_lossy(&bytes).into_owned());
            }
            (trash_free(&path), len, hash)
        })
        .collect();
    Files { digest, texts }
}

/// A window on the encrypted crawl fixture and the model of it.
struct Run<'a> {
    w: World<'a>,
    model: Model,
    /// Folder name -> the gallery's first title (the name a walk records), and back.
    alias: BTreeMap<String, String>,
    name: BTreeMap<String, String>,
    /// The files before each step the model's undo stack holds.
    digests: Vec<Files>,
}

fn start<'a>(cx: &'a mut TestAppContext, dir: &std::path::Path) -> Run<'a> {
    let w = open_world(cx, dir, Some(K1));
    // the fixture's own made state is the walk's start: nothing before it to undo
    w.view.update(w.cx, |a, _| a.undo.clear());
    settle(w.cx);
    let lib = w.view.read_with(w.cx, model::library_of);
    let alias: BTreeMap<String, String> = lib.live.iter().map(|(n, g)| (n.clone(), g.title.clone())).collect();
    let name = alias.iter().map(|(n, t)| (t.clone(), n.clone())).collect();
    Run {
        w,
        model: Model::new(lib),
        alias,
        name,
        digests: Vec::new(),
    }
}

impl Run<'_> {
    /// Whether `op` can be done now; one that can't (a shrunk walk's, its earlier steps dropped) is skipped by both.
    fn doable(&self, op: &Op) -> bool {
        let m = &self.model;
        let live = |g: &str| m.lib.live.contains_key(g);
        let sight = |g: &String| m.in_sight().contains(g);
        match op {
            Op::Pick(g) => m.screen == "galleries" && !m.palette && sight(g),
            Op::EndPicking => m.screen == "galleries" && !m.palette && m.picking,
            Op::Open(g) => !m.palette && sight(g),
            Op::Star(g, p, _) => m.lib.live.get(g).is_some_and(|x| x.pictures.contains(p)),
            Op::Rate(g, _) | Op::Tag(g, _) | Op::Title(g, _) | Op::Hide(g, _) => live(g),
            Op::Collect(g) => live(g) && m.lib.collections.values().next().is_some_and(|c| !c.contains(g)),
            Op::Trash(g) => live(g) && m.lib.live.len() > 1,
            // only a gallery the walk trashed: the model knows what it held
            // and one the Trash lists: a hidden one only under a reveal
            Op::Restore(g) => {
                !live(g)
                    && m.lib
                        .trash
                        .iter()
                        .rev()
                        .find(|(n, _)| n == g)
                        .is_some_and(|(_, x)| !x.title.is_empty() && (!x.hidden || m.revealed))
            }
            Op::Merge(a, b) => a != b && live(a) && live(b),
            // the palette holds the keyboard: a tour starts only with no dialog open
            Op::Tour => !m.palette,
            // a step to a gallery since gone or out of sight says it isn't available: the model leaves that out
            Op::Step(back) => m
                .step_target(*back)
                .is_some_and(|(_, open)| open.as_ref().is_none_or(|g| live(g) && sight(g))),
            _ => true,
        }
    }

    /// The next op from `rng`, one that can be done now.
    fn choose(&self, rng: &mut ChaCha8Rng) -> Op {
        let pick =
            |v: &[String], rng: &mut ChaCha8Rng| v[usize::try_from(rng.next_u64() % v.len() as u64).unwrap()].clone();
        let m = &self.model;
        let live: Vec<String> = m.lib.live.keys().cloned().collect();
        let sight = m.in_sight();
        loop {
            let roll = rng.next_u32() % 106;
            let g = pick(&live, rng);
            let op = match roll {
                0..10 => Op::Go(["galleries", "starred", "trash"][usize::try_from(rng.next_u32() % 3).unwrap()]),
                10..16 if !sight.is_empty() => Op::Open(pick(&sight, rng)),
                16..26 if !sight.is_empty() => Op::Pick(pick(&sight, rng)),
                26..29 => Op::EndPicking,
                29..39 => {
                    let files: Vec<String> = m.lib.live[&g].pictures.iter().cloned().collect();
                    let p = pick(&files, rng);
                    let on = !m.lib.live[&g].starred.contains(&p);
                    Op::Star(g, p, on)
                }
                39..45 => Op::Rate(g, u8::try_from(rng.next_u32() % 6).unwrap()),
                45..51 => Op::Tag(
                    g,
                    TAGS.iter()
                        .filter(|_| rng.next_u32().is_multiple_of(2))
                        .map(|t| (*t).to_string())
                        .collect(),
                ),
                51..56 => Op::Title(g, format!("Title {}", rng.next_u32() % 10)),
                56..61 => Op::Trash(g),
                61..65 => match m.lib.trash.last() {
                    Some((n, _)) => Op::Restore(n.clone()),
                    None => continue,
                },
                65..71 => {
                    let on = !m.lib.live[&g].hidden;
                    Op::Hide(g, on)
                }
                71..74 => Op::Collect(g),
                74..77 => Op::Merge(g, pick(&live, rng)),
                77..87 => Op::Undo,
                87..92 => Op::Redo,
                92..96 => Op::Reveal(!m.revealed),
                96..98 => Op::Palette,
                98 => Op::Tour,
                99 => Op::Lock,
                100..103 => Op::Step(true),
                103..106 => Op::Step(false),
                _ => continue,
            };
            if self.doable(&op) {
                return op;
            }
        }
    }

    fn run_action(&mut self, id: &str) {
        self.w.cx.update(|window, cx| actions::run(id, window, cx));
    }

    /// The edit the window is asked for, for an editing op.
    fn edit(&mut self, op: &Op) -> Edit {
        match op {
            Op::Star(g, p, on) => Edit::Stars(vec![(g.clone(), p.clone(), *on)]),
            Op::Rate(g, n) => Edit::Ratings(vec![(Rated::Gallery(g.clone()), *n)]),
            Op::Tag(g, t) => Edit::Tags(vec![(g.clone(), t.clone())]),
            Op::Title(g, t) => Edit::Title(g.clone(), t.clone()),
            Op::Trash(g) => Edit::TrashGalleries(vec![g.clone()]),
            Op::Hide(g, on) => Edit::Hide(vec![(g.clone(), *on)]),
            Op::Merge(a, b) => Edit::Merge {
                from: a.clone(),
                into: b.clone(),
            },
            Op::Restore(g) => {
                let dir = self.w.view.read_with(self.w.cx, |a, _| {
                    let list = a.library.as_ref().unwrap().trash().unwrap().galleries;
                    // newest first: the one the walk trashed last
                    list.into_iter().find(|t| t.name == *g).unwrap().dir
                });
                Edit::RestoreGalleries(vec![dir])
            }
            Op::Collect(g) => {
                let mut list: Vec<Collection> = self
                    .w
                    .view
                    .read_with(self.w.cx, |a, _| a.library.as_ref().unwrap().collections().unwrap());
                list[0].galleries.push(g.clone());
                Edit::Collections(list)
            }
            _ => unreachable!("not an edit: {op}"),
        }
    }

    /// Does `op` on the real window; the label of the edit it asked for, if any.
    fn act(&mut self, op: &Op) -> String {
        let mut label = String::new();
        match op {
            Op::Go(s) => self.run_action(&format!("app.go_{s}")),
            Op::Open(g) => {
                let g = g.clone();
                self.w
                    .view
                    .update(self.w.cx, |a, cx| a.go(mezzotint_app::app::Screen::Gallery(g), cx));
            }
            Op::Pick(g) => {
                let grid = self.w.view.read_with(self.w.cx, |a, _| a.galleries.clone()).unwrap();
                grid.update(self.w.cx, |v, cx| {
                    if !v.selecting {
                        v.set_selecting(true, cx);
                    }
                    let at = (0..v.shown.len()).find(|&i| v.list[v.shown[i]].name == *g).unwrap();
                    v.pick(at, cx);
                });
            }
            Op::EndPicking => {
                let grid = self.w.view.read_with(self.w.cx, |a, _| a.galleries.clone()).unwrap();
                grid.update(self.w.cx, |v, cx| v.set_selecting(false, cx));
            }
            Op::Undo => self.run_action("edit.undo"),
            Op::Redo => self.run_action("edit.redo"),
            Op::Reveal(true) => self.run_action("library.reveal_hidden"),
            Op::Reveal(false) => self.run_action("library.hide_again"),
            Op::Palette => self.run_action("app.palette"),
            Op::Step(true) => self.run_action("app.go_back"),
            Op::Step(false) => self.run_action("app.go_forward"),
            Op::Tour => {
                let start = mezzotint_app::actions::StartTour {
                    id: "first-look".into(),
                };
                self.w
                    .cx
                    .update(|window, cx| window.dispatch_action(Box::new(start), cx));
                settle(self.w.cx);
                self.w
                    .view
                    .update(self.w.cx, mezzotint_app::app::MezzotintApp::tour_next);
                settle(self.w.cx);
                self.run_action("app.back");
            }
            Op::Lock => {
                self.w.view.update(self.w.cx, mezzotint_app::app::MezzotintApp::lock);
                settle(self.w.cx);
                self.w.view.update_in(self.w.cx, |a, window, cx| {
                    a.key_input()
                        .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
                    a.unlock(window, cx);
                });
                for _ in 0..3 {
                    settle(self.w.cx);
                }
            }
            op => {
                let edit = self.edit(op);
                label = undo::describe(&edit);
                self.w.view.update(self.w.cx, |a, cx| a.apply_edit(edit, cx));
            }
        }
        settle(self.w.cx);
        label
    }

    /// One op on both, then the checks: the shots match, and an undo brought the files back.
    fn step(&mut self, op: &Op) -> Result<(), String> {
        let before = files(&self.w);
        let undo_before = self.model.undo.len();
        let redo_before = self.model.redo.len();
        let label = self.act(op);
        self.model.apply(op, &label);
        let real = self.w.view.read_with(self.w.cx, model::shot);
        let want = self.model.expect();
        // the files kept for each undo step, as the model's stacks moved
        let undone = matches!(op, Op::Undo) && self.model.undo.len() < undo_before;
        let redone = matches!(op, Op::Redo) && self.model.redo.len() < redo_before;
        if matches!(op, Op::Lock) {
            self.digests.clear();
        } else if undone && let Some(was) = self.digests.pop() {
            let now = files(&self.w);
            let left: Vec<String> = walk::digest_diff(&was.digest, &now.digest)
                .into_iter()
                .filter(|l| !l.starts_with(TRASHED_BY_UNDO))
                .collect();
            if !left.is_empty() {
                let shown: Vec<String> = left
                    .iter()
                    .filter_map(|l| l.strip_prefix("~ "))
                    .map(|p| {
                        let text = |f: &Files| f.texts.get(p).cloned().unwrap_or_default();
                        format!(
                            "{p}\n  before the edit: {}\n  after its undo: {}",
                            text(&was),
                            text(&now)
                        )
                    })
                    .collect();
                return Err(format!("undo left the files changed: {left:?}\n{}", shown.join("\n")));
            }
        } else if redone || self.model.undo.len() > undo_before {
            self.digests.push(before);
            self.digests.truncate(self.model.undo.len());
        }
        if real != want {
            return Err(differences(&real, &want));
        }
        Ok(())
    }
}

/// The fields of two shots that differ, each as `field: real != model`.
fn differences(real: &model::Shot, want: &model::Shot) -> String {
    let mut out = Vec::new();
    macro_rules! field {
        ($($f:ident),*) => {$(
            if real.$f != want.$f {
                out.push(format!("{}: real {:?}\n  model {:?}", stringify!($f), real.$f, want.$f));
            }
        )*};
    }
    field!(
        screen,
        overlays,
        selection,
        undo,
        redo,
        revealed,
        seen,
        grid,
        live,
        hidden,
        trash,
        collections
    );
    out.join("\n")
}

/// Where a walk's ops come from.
enum Source<'s> {
    Seed(u64, usize),
    Replay(&'s [Op]),
}

/// A walk on a fresh window: the ops done (by alias) and the first mismatch, at which it stops.
fn walk_once(cx: &mut TestAppContext, source: &Source) -> (Vec<Op>, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let mut run = start(cx, dir.path());
    let mut rng = match source {
        Source::Seed(seed, _) => ChaCha8Rng::seed_from_u64(*seed),
        Source::Replay(_) => ChaCha8Rng::seed_from_u64(0),
    };
    let trace = std::env::var_os("MEZZOTINT_MODEL_TRACE").is_some();
    let mut done = Vec::new();
    let mut i = 0;
    let failure = loop {
        let op = match source {
            Source::Seed(_, n) if i < *n => run.choose(&mut rng),
            Source::Replay(ops) if i < ops.len() => {
                let name = run.name.clone();
                ops[i].map_names(&|a| name.get(a).cloned().unwrap_or_else(|| a.to_string()))
            }
            _ => break None,
        };
        i += 1;
        if !run.doable(&op) {
            continue;
        }
        let alias = run.alias.clone();
        done.push(op.map_names(&|n| alias.get(n).cloned().unwrap_or_else(|| n.to_string())));
        let result = run.step(&op);
        if trace {
            println!("{i:>4} {op:<40} {result:?}");
        }
        if let Err(e) = result {
            break Some(format!("after {}: {e}", done.last().unwrap()));
        }
    };
    run.w.cx.update(|window, _| window.remove_window());
    (done, failure)
}

/// Shrinks a failing walk with ddmin (each candidate a fresh window in this process) and writes it.
fn shrink_and_write(cx: &mut TestAppContext, seed: u64, ops: &[Op], failure: &str) -> String {
    let started = Instant::now();
    let mut asked = 0;
    let minimal = walk::ddmin(ops, 60, &mut |s| {
        asked += 1;
        walk_once(cx, &Source::Replay(s)).1.is_some()
    });
    let out = qa_dir().join(format!("model-{seed}.walk"));
    let text = model::ops_text(
        &format!(
            "model seed {seed}, failed after {} ops; shrunk in {asked} replays\nreplay: MEZZOTINT_MODEL_REPLAY={}",
            ops.len(),
            out.display()
        ),
        &minimal,
    );
    std::fs::write(&out, &text).unwrap();
    let again = walk_once(cx, &Source::Replay(&minimal)).1.unwrap_or_default();
    format!(
        "model seed {seed}: {failure}\nshrunk to {} ops ({asked} replays, {:?}), {}:\n{text}\nthe shrunk walk: {again}",
        minimal.len(),
        started.elapsed(),
        out.display()
    )
}

/// The CI run: 4 seeds x 200 ops (`MEZZOTINT_MODEL_SEEDS`, `MEZZOTINT_MODEL_STEPS` for more by hand), each from a
/// fresh window; `MEZZOTINT_MODEL_REPLAY=<file>` replays one walk instead.
#[gpui_kit::test]
fn model_matches_app(cx: &mut TestAppContext) {
    let _trail = Trail;
    if let Some(file) = std::env::var_os("MEZZOTINT_MODEL_REPLAY") {
        let ops = model::parse_ops(&std::fs::read_to_string(PathBuf::from(file)).unwrap()).unwrap();
        let (_, failure) = walk_once(cx, &Source::Replay(&ops));
        assert!(failure.is_none(), "{}", failure.unwrap_or_default());
        return;
    }
    let first = std::env::var("MEZZOTINT_MODEL_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| first_seed("model_matches_app"));
    let seeds = number("MEZZOTINT_MODEL_SEEDS", 4);
    let steps = usize::try_from(number("MEZZOTINT_MODEL_STEPS", 200)).unwrap();
    let mut failures = Vec::new();
    for seed in first..first + seeds {
        let at = Instant::now();
        let (done, failure) = walk_once(cx, &Source::Seed(seed, steps));
        println!("model seed {seed}: {} ops in {:?}", done.len(), at.elapsed());
        if let Some(f) = failure {
            println!("model seed {seed} failed: {f}");
            // `MEZZOTINT_MODEL_SHRINK=0`: the whole walk only, for a quick look
            if number("MEZZOTINT_MODEL_SHRINK", 1) == 0 {
                let out = qa_dir().join(format!("model-{seed}.full.walk"));
                std::fs::write(&out, model::ops_text(&format!("model seed {seed}: {f}"), &done)).unwrap();
                failures.push(format!("model seed {seed}: {f}\n{}", out.display()));
                continue;
            }
            failures.push(shrink_and_write(cx, seed, &done, &f));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// A lock is a full close (ADR 0008): the undo and redo stacks, a reveal, the picks and the palette all go, and a
/// gallery hidden before it is out of sight again once the library opens; the model says the same.
#[gpui_kit::test]
fn model_lock_drops_undo_and_reveal(cx: &mut TestAppContext) {
    let _trail = Trail;
    let dir = tempfile::tempdir().unwrap();
    let mut run = start(cx, dir.path());
    let names: Vec<String> = run.model.lib.live.keys().cloned().collect();
    let (a, b) = (names[0].clone(), names[1].clone());
    let file = run.model.lib.live[&a].pictures.iter().next().unwrap().clone();
    let ops = [
        Op::Star(a.clone(), file, true),
        Op::Hide(b.clone(), true),
        Op::Rate(a.clone(), 4),
        Op::Undo,
        Op::Reveal(true),
        Op::Pick(b.clone()),
        Op::Palette,
        Op::Lock,
    ];
    for op in &ops {
        if let Err(e) = run.step(op) {
            panic!("after {op}: {e}");
        }
    }
    let s = run.w.view.read_with(run.w.cx, model::shot);
    assert!(s.undo.is_empty() && s.redo.is_empty(), "{s:?}");
    assert!(!s.revealed && s.selection.is_empty() && s.overlays.is_empty(), "{s:?}");
    assert!(s.hidden.contains(&b) && !s.seen.iter().any(|g| g.name == b), "{s:?}");
    assert!(
        s.seen
            .iter()
            .any(|g| g.name == a && g.starred.len() == 1 && g.rating == 0),
        "{s:?}"
    );
}

/// A model walk's text reads back as the same ops.
#[test]
fn model_ops_round_trip() {
    let ops = vec![
        Op::Go("starred"),
        Op::Star("alpha".into(), "abc.png".into(), true),
        Op::Tag("beta".into(), vec!["red".into(), "sea".into()]),
        Op::Tag("beta".into(), vec![]),
        Op::Title("gamma".into(), "Title 3".into()),
        Op::Merge("alpha".into(), "beta".into()),
        Op::Reveal(false),
        Op::Tour,
        Op::Lock,
        Op::Step(true),
        Op::Step(false),
    ];
    let text = model::ops_text("seed 1", &ops);
    assert_eq!(model::parse_ops(&text).unwrap(), ops);
    assert!(model::parse_ops("fly away").is_err());
}

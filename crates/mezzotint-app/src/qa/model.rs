//! The model-based tests' model (M32 decision 9): a deliberately small picture of the window and the library, the
//! current screen, the overlays, the picked galleries, the undo and redo stacks, whether hidden galleries are
//! revealed, and every gallery's title, pictures, stars, tags, rating, hidden mark and Trash. `Model::apply` says
//! what an `Op` should do; `shot` reads what the real window did, in the same shape (`Model::expect`), so a test
//! compares the two after every step. Downloads, plugins, looks and the viewer's zoom are left out on purpose.
//! Test builds only: the module exists only with `test-support`.

// a test helper: a listing that fails is the test's failure
#![allow(clippy::unwrap_used)]

use crate::app::{MezzotintApp, Screen};
use gpui_kit::App;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// One gallery as the model holds it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Gallery {
    pub title: String,
    pub pictures: BTreeSet<String>,
    pub starred: BTreeSet<String>,
    /// In the file's order: the model writes only cleaned tags, and a merge appends the ones `into` lacks.
    pub tags: Vec<String>,
    pub rating: u8,
    pub hidden: bool,
}

/// The library's contents: live galleries by folder name, the Trash (oldest first) and the collections.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Library {
    pub live: BTreeMap<String, Gallery>,
    pub trash: Vec<(String, Gallery)>,
    pub collections: BTreeMap<String, Vec<String>>,
}

/// A step of a model walk. Galleries and pictures by name, so a shrunk walk still names the same ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// `go galleries|starred|trash`: by the registry's key action.
    Go(&'static str),
    /// `open <gallery>`: its screen.
    Open(String),
    /// `pick <gallery>`: picks it on the Galleries grid (picking starts first), or unpicks it.
    Pick(String),
    /// `end-picking`: the grid stops picking.
    EndPicking,
    Star(String, String, bool),
    Rate(String, u8),
    Tag(String, Vec<String>),
    Title(String, String),
    Trash(String),
    Restore(String),
    Hide(String, bool),
    /// `collect <gallery>`: into the first collection.
    Collect(String),
    Merge(String, String),
    Undo,
    Redo,
    /// `reveal on|off`: Reveal hidden galleries, or Hide them again.
    Reveal(bool),
    /// `palette`: the palette's key, which opens it or closes it.
    Palette,
    /// `lock`: locks the library and opens it again with the typed key.
    Lock,
    /// `tour`: starts the first-look tour, goes on a step and ends it with Esc: a tour is a look around, so the
    /// window is back where it stood, nothing picked or changed.
    Tour,
    /// `back` / `forward`: Go back or Go forward (M46 decision 6), by the registry's action.
    Step(bool),
}

impl Op {
    /// The same op with every gallery name passed through `f` (a walk is recorded by the galleries' first titles,
    /// since an encrypted library's folder names are new in every fixture).
    #[must_use]
    pub fn map_names(&self, f: &dyn Fn(&str) -> String) -> Op {
        match self {
            Op::Open(g) => Op::Open(f(g)),
            Op::Pick(g) => Op::Pick(f(g)),
            Op::Star(g, p, on) => Op::Star(f(g), p.clone(), *on),
            Op::Rate(g, n) => Op::Rate(f(g), *n),
            Op::Tag(g, t) => Op::Tag(f(g), t.clone()),
            Op::Title(g, t) => Op::Title(f(g), t.clone()),
            Op::Trash(g) => Op::Trash(f(g)),
            Op::Restore(g) => Op::Restore(f(g)),
            Op::Hide(g, on) => Op::Hide(f(g), *on),
            Op::Collect(g) => Op::Collect(f(g)),
            Op::Merge(a, b) => Op::Merge(f(a), f(b)),
            op => op.clone(),
        }
    }
}

const GO: &[&str] = &["galleries", "starred", "trash"];

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Op::Go(s) => write!(f, "go {s}"),
            Op::Open(g) => write!(f, "open {g}"),
            Op::Pick(g) => write!(f, "pick {g}"),
            Op::EndPicking => write!(f, "end-picking"),
            Op::Star(g, p, on) => write!(f, "star {g} {p} {}", on_off(*on)),
            Op::Rate(g, n) => write!(f, "rate {g} {n}"),
            Op::Tag(g, t) => write!(f, "tag {g} {}", t.join(",")),
            Op::Title(g, t) => write!(f, "title {g} {t}"),
            Op::Trash(g) => write!(f, "trash {g}"),
            Op::Restore(g) => write!(f, "restore {g}"),
            Op::Hide(g, on) => write!(f, "hide {g} {}", on_off(*on)),
            Op::Collect(g) => write!(f, "collect {g}"),
            Op::Merge(a, b) => write!(f, "merge {a} {b}"),
            Op::Undo => write!(f, "undo"),
            Op::Redo => write!(f, "redo"),
            Op::Reveal(on) => write!(f, "reveal {}", on_off(*on)),
            Op::Palette => write!(f, "palette"),
            Op::Lock => write!(f, "lock"),
            Op::Tour => write!(f, "tour"),
            Op::Step(true) => write!(f, "back"),
            Op::Step(false) => write!(f, "forward"),
        }
    }
}

impl std::str::FromStr for Op {
    type Err = String;

    fn from_str(line: &str) -> Result<Self, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let bad = || format!("not a model step: {line}");
        let on = |w: &str| match w {
            "on" => Ok(true),
            "off" => Ok(false),
            _ => Err(bad()),
        };
        let s = |i: usize| words.get(i).map(|w| (*w).to_string()).ok_or_else(bad);
        Ok(match *words.first().ok_or_else(bad)? {
            "go" => Op::Go(GO.iter().find(|g| Some(**g) == words.get(1).copied()).ok_or_else(bad)?),
            "open" => Op::Open(s(1)?),
            "pick" => Op::Pick(s(1)?),
            "end-picking" => Op::EndPicking,
            "star" => Op::Star(s(1)?, s(2)?, on(&s(3)?)?),
            "rate" => Op::Rate(s(1)?, s(2)?.parse().map_err(|_| bad())?),
            "tag" => Op::Tag(
                s(1)?,
                words
                    .get(2)
                    .map_or_else(Vec::new, |t| t.split(',').map(str::to_string).collect()),
            ),
            "title" => Op::Title(s(1)?, words.get(2..).ok_or_else(bad)?.join(" ")),
            "trash" => Op::Trash(s(1)?),
            "restore" => Op::Restore(s(1)?),
            "hide" => Op::Hide(s(1)?, on(&s(2)?)?),
            "collect" => Op::Collect(s(1)?),
            "merge" => Op::Merge(s(1)?, s(2)?),
            "undo" => Op::Undo,
            "redo" => Op::Redo,
            "reveal" => Op::Reveal(on(&s(1)?)?),
            "palette" => Op::Palette,
            "lock" => Op::Lock,
            "tour" => Op::Tour,
            "back" => Op::Step(true),
            "forward" => Op::Step(false),
            _ => return Err(bad()),
        })
    }
}

/// A walk's text: a comment heading, then one op per line.
#[must_use]
pub fn ops_text(heading: &str, ops: &[Op]) -> String {
    let mut out = String::new();
    for l in heading.lines() {
        out.push_str("# ");
        out.push_str(l);
        out.push('\n');
    }
    for op in ops {
        out.push_str(&op.to_string());
        out.push('\n');
    }
    out
}

/// A walk's ops (`#` and blank lines skipped).
///
/// # Errors
/// The first line that isn't an op.
pub fn parse_ops(text: &str) -> Result<Vec<Op>, String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::parse)
        .collect()
}

/// A gallery in sight as a grid would list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub name: String,
    pub title: String,
    pub tags: Vec<String>,
    pub rating: u8,
    pub pictures: Vec<String>,
    pub starred: Vec<String>,
}

/// What the window and the library show, read the same way from the real app (`shot`) and the model (`expect`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    /// `qa::screen_name`, with the gallery's name for a gallery's screen.
    pub screen: String,
    pub overlays: Vec<&'static str>,
    /// As `walk::place` reads it.
    pub selection: Vec<String>,
    pub undo: Vec<String>,
    pub redo: Vec<String>,
    pub revealed: bool,
    /// `galleries()`, by name.
    pub seen: Vec<Seen>,
    /// The Galleries grid's list on a grid screen, by name.
    pub grid: Option<Vec<String>>,
    /// Every live gallery, in sight or not.
    pub live: Vec<String>,
    pub hidden: Vec<String>,
    /// The Trash's galleries by the name they had, sorted.
    pub trash: Vec<String>,
    pub collections: Vec<(String, Vec<String>)>,
}

/// The model: what the window and the library should be after each op.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// `qa::screen_name`, and the gallery for a gallery's screen.
    pub screen: &'static str,
    pub open: Option<String>,
    pub palette: bool,
    pub picking: bool,
    pub picked: BTreeSet<String>,
    pub revealed: bool,
    pub lib: Library,
    /// Each step's words and the library before it.
    pub undo: Vec<(String, Library)>,
    pub redo: Vec<(String, Library)>,
    /// Go back's and Go forward's trails: each a screen and its gallery, newest last.
    pub trail_back: Vec<(&'static str, Option<String>)>,
    pub trail_fwd: Vec<(&'static str, Option<String>)>,
}

/// The model's `TRAIL_MAX`.
const TRAIL_MAX: usize = crate::app::TRAIL_MAX;

impl Model {
    /// A model of the Galleries screen over `lib`, nothing picked, nothing to undo.
    #[must_use]
    pub fn new(lib: Library) -> Self {
        Model {
            screen: "galleries",
            open: None,
            palette: false,
            picking: false,
            picked: BTreeSet::new(),
            revealed: false,
            lib,
            undo: Vec::new(),
            redo: Vec::new(),
            trail_back: Vec::new(),
            trail_fwd: Vec::new(),
        }
    }

    /// Where Go back (`back`) or Go forward would land: the newest step of its trail that isn't the screen on show.
    #[must_use]
    pub fn step_target(&self, back: bool) -> Option<&(&'static str, Option<String>)> {
        let trail = if back { &self.trail_back } else { &self.trail_fwd };
        trail.iter().rev().find(|(s, o)| *s != self.screen || *o != self.open)
    }

    /// Go back or Go forward: the screen on show goes on the other trail.
    fn step(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.trail_back, &mut self.trail_fwd)
        } else {
            (&mut self.trail_fwd, &mut self.trail_back)
        };
        let here = (self.screen, self.open.clone());
        let Some(visit) = std::iter::from_fn(|| from.pop()).find(|v| *v != here) else {
            return;
        };
        to.push(here);
        if to.len() > TRAIL_MAX {
            to.remove(0);
        }
        self.screen = visit.0;
        self.open = visit.1;
    }

    /// The live galleries a listing shows now.
    #[must_use]
    pub fn in_sight(&self) -> Vec<String> {
        self.lib
            .live
            .iter()
            .filter(|(_, g)| !g.hidden || self.revealed)
            .map(|(n, _)| n.clone())
            .collect()
    }

    /// Whether `op` changes the library (and so records an undo step).
    #[must_use]
    pub fn edits(op: &Op) -> bool {
        matches!(
            op,
            Op::Star(..)
                | Op::Rate(..)
                | Op::Tag(..)
                | Op::Title(..)
                | Op::Trash(_)
                | Op::Restore(_)
                | Op::Hide(..)
                | Op::Collect(_)
                | Op::Merge(..)
        )
    }

    /// The library after an edit `op`.
    fn edited(lib: &Library, op: &Op) -> Library {
        let mut lib = lib.clone();
        let mut gallery = |name: &str, f: &mut dyn FnMut(&mut Gallery)| {
            if let Some(g) = lib.live.get_mut(name) {
                f(g);
            }
        };
        match op {
            Op::Star(g, p, on) => gallery(g, &mut |g| {
                if *on {
                    g.starred.insert(p.clone());
                } else {
                    g.starred.remove(p);
                }
            }),
            Op::Rate(g, n) => gallery(g, &mut |g| g.rating = *n),
            Op::Tag(g, t) => gallery(g, &mut |g| g.tags.clone_from(t)),
            Op::Title(g, t) => gallery(g, &mut |g| g.title.clone_from(t)),
            Op::Hide(g, on) => gallery(g, &mut |g| g.hidden = *on),
            Op::Trash(g) => {
                if let Some(gone) = lib.live.remove(g) {
                    lib.trash.push((g.clone(), gone));
                }
            }
            Op::Restore(g) => {
                if let Some(at) = lib.trash.iter().rposition(|(n, _)| n == g) {
                    let (n, back) = lib.trash.remove(at);
                    lib.live.insert(n, back);
                }
            }
            Op::Collect(g) => {
                if let Some(list) = lib.collections.values_mut().next() {
                    list.push(g.clone());
                }
            }
            Op::Merge(from, into) => {
                if let Some(gone) = lib.live.remove(from) {
                    if let Some(to) = lib.live.get_mut(into) {
                        to.pictures.extend(gone.pictures.iter().cloned());
                        to.starred.extend(gone.starred.iter().cloned());
                        // the tags `into` hasn't got join it, after its own
                        for t in &gone.tags {
                            if !to.tags.contains(t) {
                                to.tags.push(t.clone());
                            }
                        }
                    }
                    // a collection holding `from` holds `into` too, just after it
                    for list in lib.collections.values_mut() {
                        if let Some(at) = list.iter().position(|g| g == from)
                            && !list.contains(into)
                        {
                            list.insert(at + 1, into.clone());
                        }
                    }
                    lib.trash.push((from.clone(), gone));
                }
            }
            _ => {}
        }
        lib
    }

    /// After the library changed from `before`: a gallery newly hidden narrows the view when nothing is revealed
    /// (the palette closes, a gallery's screen goes back to Galleries), the gallery on screen gone to the Trash
    /// leaves its screen, and the picks keep only what the grid still lists.
    fn after_change(&mut self, before: &Library) {
        let narrowed = !self.revealed
            && self
                .lib
                .live
                .iter()
                .any(|(n, g)| g.hidden && before.live.get(n).is_some_and(|b| !b.hidden));
        // the window leaves a gallery gone to the Trash before it narrows (which forgets the trails)
        if self.open.as_ref().is_some_and(|g| !self.lib.live.contains_key(g)) {
            self.go("galleries", None);
        }
        if narrowed {
            self.narrow();
        }
        let sight: BTreeSet<String> = self.in_sight().into_iter().collect();
        self.picked.retain(|g| sight.contains(g));
    }

    fn narrow(&mut self) {
        self.palette = false;
        if self.open.is_some() {
            self.go("galleries", None);
        }
        // a step back may name a gallery now out of sight: both trails go
        self.trail_back.clear();
        self.trail_fwd.clear();
    }

    /// The Galleries grid is kept while another screen shows, its picks with it (they show again on the way back).
    /// A move to another screen goes on Go back's trail and forgets Go forward's.
    fn go(&mut self, screen: &'static str, open: Option<String>) {
        if (screen, &open) != (self.screen, &self.open) {
            self.trail_back.push((self.screen, self.open.clone()));
            if self.trail_back.len() > TRAIL_MAX {
                self.trail_back.remove(0);
            }
            self.trail_fwd.clear();
        }
        self.screen = screen;
        self.open = open;
    }

    /// Does `op` to the model. `label` is the undo step's words for an edit (`undo::describe` of the edit the
    /// window was asked for).
    pub fn apply(&mut self, op: &Op, label: &str) {
        // a dialog holds the keyboard: the keys' actions wait (the palette's own key closes it)
        let held = self.palette;
        match op {
            Op::Go(s) if !held => self.go(s, None),
            Op::Open(g) if !held => self.go("gallery", Some(g.clone())),
            Op::Pick(g) => {
                self.picking = true;
                if !self.picked.remove(g) {
                    self.picked.insert(g.clone());
                }
            }
            Op::EndPicking => {
                self.picking = false;
                self.picked.clear();
            }
            Op::Undo if !held => {
                if let Some((label, lib)) = self.undo.pop() {
                    let before = std::mem::replace(&mut self.lib, lib);
                    self.redo.push((label, before.clone()));
                    self.after_change(&before);
                }
            }
            Op::Redo if !held => {
                if let Some((label, lib)) = self.redo.pop() {
                    let before = std::mem::replace(&mut self.lib, lib);
                    self.undo.push((label, before.clone()));
                    self.after_change(&before);
                }
            }
            // Hide again is never held: it only narrows, closing the palette
            Op::Reveal(on) if (!held || !on) && *on != self.revealed => {
                self.revealed = *on;
                if !on {
                    self.narrow();
                }
                let sight: BTreeSet<String> = self.in_sight().into_iter().collect();
                self.picked.retain(|g| sight.contains(g));
            }
            Op::Palette => self.palette = !self.palette,
            Op::Step(back) if !held => self.step(*back),
            Op::Lock => {
                *self = Model::new(self.lib.clone());
            }
            op if Self::edits(op) => {
                let before = self.lib.clone();
                self.lib = Self::edited(&before, op);
                // an edit that changes nothing has nothing to undo, and records no step
                if self.lib == before {
                    return;
                }
                self.redo.clear();
                self.undo.push((label.to_string(), before.clone()));
                self.after_change(&before);
            }
            _ => {}
        }
    }

    /// The `Shot` the real window should match.
    #[must_use]
    pub fn expect(&self) -> Shot {
        let mut selection = Vec::new();
        if self.picking && self.screen == "galleries" {
            selection.push("galleries:selecting".to_string());
        }
        if self.screen == "galleries" {
            selection.extend(self.picked.iter().map(|g| format!("gallery:{g}")));
        }
        selection.sort();
        let seen = self
            .in_sight()
            .into_iter()
            .map(|name| {
                let g = &self.lib.live[&name];
                Seen {
                    title: g.title.clone(),
                    tags: g.tags.clone(),
                    rating: g.rating,
                    pictures: g.pictures.iter().cloned().collect(),
                    starred: g.starred.iter().cloned().collect(),
                    name,
                }
            })
            .collect();
        // the Trash is a listing too: a hidden gallery's mark goes with it (by name), out of sight there as well
        let mut trash: Vec<String> = self
            .lib
            .trash
            .iter()
            .filter(|(_, g)| !g.hidden || self.revealed)
            .map(|(n, _)| n.clone())
            .collect();
        trash.sort();
        Shot {
            screen: self
                .open
                .as_ref()
                .map_or_else(|| self.screen.to_string(), |g| format!("gallery:{g}")),
            overlays: if self.palette { vec!["palette"] } else { Vec::new() },
            selection,
            undo: self.undo.iter().map(|(l, _)| l.clone()).collect(),
            redo: self.redo.iter().map(|(l, _)| l.clone()).collect(),
            revealed: self.revealed,
            seen,
            grid: (self.screen == "galleries").then(|| self.in_sight()),
            live: self.lib.live.keys().cloned().collect(),
            hidden: self
                .lib
                .live
                .iter()
                .filter(|(_, g)| g.hidden)
                .map(|(n, _)| n.clone())
                .collect(),
            trash,
            collections: self
                .lib
                .collections
                .iter()
                // a collection lists only the galleries there now; one in the Trash keeps its place in the file
                .map(|(id, l)| {
                    let live = l.iter().filter(|g| self.lib.live.contains_key(*g)).cloned().collect();
                    (id.clone(), live)
                })
                .collect(),
        }
    }
}

/// What the real window and its library show now.
///
/// # Panics
/// When no library is open, or a listing fails (a test helper).
#[must_use]
pub fn shot(app: &MezzotintApp, cx: &App) -> Shot {
    let lib = app.library.as_ref().expect("a library is open");
    let place = crate::qa::walk::place(app, cx);
    let labels = lib.gallery_labels().unwrap();
    let marks = lib.gallery_marks().unwrap();
    let mut seen: Vec<Seen> = lib
        .galleries()
        .unwrap()
        .into_iter()
        .map(|g| {
            let pictures = lib.pictures(&g.name).unwrap();
            Seen {
                rating: labels.get(&g.name).map_or(0, |l| l.0),
                pictures: sorted(pictures.iter().map(|p| p.file.clone())),
                starred: sorted(pictures.iter().filter(|p| p.starred).map(|p| p.file.clone())),
                title: g.title,
                tags: g.tags,
                name: g.name,
            }
        })
        .collect();
    seen.sort_by(|a, b| a.name.cmp(&b.name));
    let live = sorted(lib.every_gallery().unwrap().into_iter().map(|g| g.name));
    let grid_screen = matches!(app.screen, Screen::Galleries);
    Shot {
        screen: match &app.screen {
            Screen::Gallery(g) => format!("gallery:{g}"),
            s => crate::qa::screen_name(s).to_string(),
        },
        overlays: place.overlays,
        selection: place.selection,
        undo: app.undo.labels().0,
        redo: app.undo.labels().1,
        revealed: lib.shown().reveal,
        seen,
        grid: app
            .galleries
            .as_ref()
            .filter(|_| grid_screen)
            .map(|g| sorted(g.read(cx).list.iter().map(|s| s.name.clone()))),
        hidden: live
            .iter()
            .filter(|n| marks.get(*n).is_some_and(|m| m.hide))
            .cloned()
            .collect(),
        live,
        trash: sorted(lib.trash().unwrap().galleries.into_iter().map(|g| g.name)),
        collections: lib
            .collections()
            .unwrap()
            .into_iter()
            .map(|c| (c.id, c.galleries))
            .collect(),
    }
}

/// The library as the real one holds it now, for a model's start.
///
/// # Panics
/// As `shot`.
#[must_use]
pub fn library_of(app: &MezzotintApp, cx: &App) -> Library {
    let s = shot(app, cx);
    assert!(s.hidden.is_empty() && !s.revealed, "a model starts with nothing hidden");
    let lib = app.library.as_ref().expect("a library is open");
    let trash = lib
        .trash()
        .unwrap()
        .galleries
        .into_iter()
        .rev()
        .map(|t| (t.name, Gallery::default()))
        .collect();
    Library {
        live: s
            .seen
            .into_iter()
            .map(|g| {
                (
                    g.name,
                    Gallery {
                        title: g.title,
                        pictures: g.pictures.into_iter().collect(),
                        starred: g.starred.into_iter().collect(),
                        tags: g.tags,
                        rating: g.rating,
                        hidden: false,
                    },
                )
            })
            .collect(),
        trash,
        collections: s.collections.into_iter().collect(),
    }
}

fn sorted(it: impl Iterator<Item = String>) -> Vec<String> {
    let mut v: Vec<String> = it.collect();
    v.sort();
    v
}

//! Reachability (M32 decision 8, Task 10): every registry action is in the palette or says why not, and none is
//! buried: from each screen it applies to (`ActionDef::applies`) it is at most `N` clicks away, or `N - 1` clicks and
//! its own key, through the controls the window draws and the menus they open. Measured by a breadth-first search
//! over the crawler's routes: each place the window can stand in (a screen, what is open over it, what is picked) is
//! reached once by its first path and its controls clicked once, so a place shared by many routes is walked once.

use super::crawl::{
    self, NEVER_CLICK, NEVER_RUN, Route, SWITCHES, Trail, World, everything, first, open_world, route, show, trail,
};
use super::frames;
use gpui_kit::TestAppContext;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use mezzotint_app::actions::{self, ActionDef, ScreenKind};
use mezzotint_app::app::Screen;
use mezzotint_app::palette;
use mezzotint_app::pictures::PicturesView;
use mezzotint_app::qa::{Control, Kind};
use mezzotint_core::edits::Edit;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

/// The most clicks an action may take (the owner's answer 1): or one fewer and a key.
const N: usize = 3;

/// Actions over `N` from a screen they apply to, kept where they are, each with its reason.
const BURIED_OK: &[(&str, &str)] = &[
    (
        "viewer.keep",
        "only while going through one by one: its bar's Keep and Enter",
    ),
    (
        "find.tick",
        "Space on the Find screen's list ticks the row the keyboard is on; a click on any row ticks that row, one \
         click, though the row isn't the action's own control",
    ),
    (
        "app.tours",
        "Take a tour… only opens the Tours card, whose rows start a tour; the palette, the ☰ menu's Help group and \
         the first start's welcome run it from anywhere",
    ),
    (
        "about.open",
        "Settings › About is 2 clicks from anywhere (the gear, then About), but a Settings category row names no \
         action, so the walk can't credit it; the palette has it too",
    ),
];

/// The routes each kind of screen is measured from.
fn roots(kind: ScreenKind) -> &'static [&'static str] {
    match kind {
        ScreenKind::Library => &["galleries", "gallery", "downloads", "settings appearance"],
        ScreenKind::Galleries => &["galleries"],
        ScreenKind::Search => &["galleries searched"],
        ScreenKind::Gallery => &["gallery"],
        ScreenKind::Picking => &["galleries picking", "gallery picking", "collection picking"],
        ScreenKind::Viewer => &["viewer"],
        ScreenKind::Downloads => &["downloads"],
        ScreenKind::SiteEditor => &["site editor open"],
        ScreenKind::Duplicates => &["duplicates"],
        ScreenKind::Compare => &["compare"],
        ScreenKind::Rules => &["rules"],
        ScreenKind::Plugins => &["plugins"],
        ScreenKind::Trash => &["trash"],
        ScreenKind::History => &["history"],
        ScreenKind::Log => &["log"],
        ScreenKind::Find => &["find several folders"],
        ScreenKind::NewPictures => &["new pictures"],
        ScreenKind::Survey => &["survey"],
        ScreenKind::Loose => &["loose"],
    }
}

/// Actions only a state the routes don't stand in turns on: measured (and looked for in the palette) from the
/// route that makes it, as well as from the screens they apply to.
const ENABLED_BY: &[(&str, &str)] = &[
    ("edit.redo", "undone"),
    ("app.back", "keys"),
    ("library.hide_again", "revealed"),
    ("selection.unhide", "marked picked"),
    ("selection.unmark_safe", "marked picked"),
    ("viewer.strip_down", "viewer strip"),
    ("viewer.strip_up", "viewer strip"),
    ("pictures.open", "gallery cursor"),
    ("pictures.go_gallery", "search picking"),
    ("viewer.go_gallery", "search viewer"),
    ("gallery.continue", "continued picked"),
    ("trash.restore_picked", "trash picked"),
    ("trash.delete_picked", "trash picked"),
    ("trash.clear_picks", "trash picked"),
];

/// Actions no route's fixture turns on, each with the state it needs and the tests that hold it there. Their
/// handlers may be registered (so the palette lists them), but the control that runs them is drawn only in that state.
const NOT_ENABLED_HERE: &[(&str, &str)] = &[
    (
        "duplicates.undo_choice",
        "Undo this choice shows only on a pair settled already; the fixture has none (tests/duplicates.rs, \
         settled_pairs_shown_and_undone)",
    ),
    (
        "pictures.compare",
        "Compare needs 2 to 6 pictures picked and the picking routes pick one; the survey route picks two and opens \
         it (tests/survey.rs)",
    ),
    (
        "gallery.unstar",
        "Unstar gallery shows only on a starred gallery; the fixture's galleries have no star (tests/star_gallery.rs)",
    ),
    (
        "app.pause_everything",
        "the sidebar's Pause everything shows only while downloads run; the fixture has none (pause.rs)",
    ),
    (
        "downloads.clear_finished",
        "Clear finished shows only with finished downloads; the fixture has none (downloads.rs)",
    ),
    (
        "downloads.retry_all",
        "Retry all runs only with a failed download or picture; the fixture has none (downloads.rs, \
         retry_all_from_strip_and_toolbar)",
    ),
    (
        "downloads.sign_in_help",
        "Set up sign-in…'s button is drawn only on a failed download's row that needs a sign-in, and the fixture \
         has no download; its handler is on Downloads whatever the rows, so the palette offers it there \
         (sign_in_help.rs)",
    ),
    (
        "downloads.report_site",
        "Report this site…'s button is drawn only on a failed download's row whose site may have changed (or that \
         failed for another reason), and the fixture has no download; the palette offers it on Downloads, for the \
         newest such row (report_site.rs)",
    ),
    (
        "looks.similar_colour",
        "the look controls show only with Search by look on and its model fetched (looks.rs)",
    ),
    (
        "viewer.show_location",
        "Show location shows in the details panel only for a picture with a place; the fixture's have none \
         (picture_facts.rs)",
    ),
    (
        "plugins.directory",
        "the plugin directory is off in this build (directory::ENABLED): no tab, no action (tests/directory.rs drives \
         it through TEST_SOURCE)",
    ),
    (
        "plugins.directory_refresh",
        "the plugin directory is off in this build (directory::ENABLED): no tab, no action (tests/directory.rs drives \
         it through TEST_SOURCE)",
    ),
    ("plugins.cancel", "Cancel shows only while a plugin runs (plugins.rs)"),
    (
        "viewer.anim_toggle",
        "needs an animated picture; the fixture's are stills (tests/animation.rs)",
    ),
    (
        "viewer.anim_prev",
        "needs an animated picture; the fixture's are stills (tests/animation.rs)",
    ),
    (
        "viewer.anim_next",
        "needs an animated picture; the fixture's are stills (tests/animation.rs)",
    ),
    (
        "history.clear",
        "Clear history… runs only with addresses listed; the crawl library's history is empty (history.rs)",
    ),
    (
        "gallery.unblur_faces",
        "Stop blurring faces applies only to a blurred gallery, and turning one on needs the face models; the crawl \
         library has neither (faces.rs, on_looks_through_and_off_forgets checks the palette offers it)",
    ),
    (
        "app.lock",
        "Lock now is handled only for an encrypted library; the fixture is plain (onboarding.rs checks the palette \
         lists it for one)",
    ),
];

/// The crawler's routes, then the states `ENABLED_BY` names. The extra ones leave state behind them (a search, a
/// reveal), so they are walked last.
fn routes() -> BTreeMap<&'static str, Route> {
    [
        crawl::galleries_routes(),
        crawl::viewer_routes(),
        crawl::search_routes(),
        crawl::settings_routes(),
        crawl::downloads_routes(),
        crawl::plugins_rules_routes(),
        extra_routes(),
    ]
    .concat()
    .into_iter()
    .map(|r| (r.name, r))
    .collect()
}

/// The routes measured last: they leave something behind.
const LAST: &[&str] = &["revealed", "marked picked", "compare", "galleries searched"];

/// What a right-click on the grids' tiles and the viewer's stage opens: drawn without a noted control of their own.
const MENU_SURFACES: &[&str] = &["gallery-card", "picture-tile", "viewer-stage"];

fn surface(name: &str) -> gpui_kit::ElementId {
    match name {
        "viewer-stage" => "viewer-stage".into(),
        _ => (gpui_kit::SharedString::from(name.to_string()), 0usize).into(),
    }
}

/// Right-clicks the control called `id` (or the first of a menu surface); false when it isn't drawn.
fn right_click_named(w: &mut World, id: &str) -> bool {
    if MENU_SURFACES.contains(&id) {
        // on a picked card when there is one: its menu then acts on the picks, as a person would use it
        let picked = (id == "gallery-card")
            .then(|| w.view.read_with(w.cx, |a, _| a.galleries.clone()))
            .flatten()
            .and_then(|g| {
                g.read_with(w.cx, |g, _| {
                    (0..g.shown.len()).find(|&i| g.selected.contains(&g.list[g.shown[i]].name))
                })
            });
        let el = match picked {
            Some(i) => ("gallery-card", i).into(),
            None => surface(id),
        };
        if w.cx.update(|window, _| window.try_find(el.clone()).is_none()) {
            return false;
        }
        trail(format!("right-click {id}"));
        w.cx.update(|window, cx| {
            window.render_frame(cx);
            gpui_kit::test::TestWindowExt::right_click(window, el, cx);
        });
        frames(w.cx);
        return true;
    }
    let Some(c) = everything(w.cx).into_iter().find(|c| show(c) == id) else {
        return false;
    };
    // a card's star is drawn hidden unless hovered or set: shown on one visit (the pointer over the card), not on
    // the next
    if !w
        .cx
        .update(|window, _| window.try_find(c.id.clone()).is_some_and(|e| e.visible()))
    {
        return false;
    }
    right_click(w, &c);
    true
}

fn right_click(w: &mut World, c: &Control) {
    trail(format!("right-click {}", show(c)));
    let id = c.id.clone();
    w.cx.update(|window, cx| {
        window.render_frame(cx);
        gpui_kit::test::TestWindowExt::right_click(window, id, cx);
    });
    frames(w.cx);
}

fn pick_named(w: &mut World, name: &str) {
    let grid = w.view.read_with(w.cx, |a, _| a.galleries.clone()).unwrap();
    grid.update(w.cx, |g, cx| {
        g.set_selecting(true, cx);
        let at = (0..g.shown.len()).find(|&i| g.list[g.shown[i]].name == name);
        if let Some(at) = at
            && !g.selected.contains(&g.list[g.shown[at]].name)
        {
            g.pick(at, cx);
        }
    });
    frames(w.cx);
}

fn run(w: &mut World, id: &str) {
    trail(format!("run {id}"));
    w.cx.update(|window, cx| actions::run(id, window, cx));
    frames(w.cx);
}

#[allow(clippy::too_many_lines)] // one table of routes, read top to bottom
fn extra_routes() -> Vec<Route> {
    vec![
        // the cheat-sheet up over Galleries: what Esc (`app.back`) closes
        route("keys", |w| {
            w.go(Screen::Galleries);
            run(w, "app.keys");
        }),
        // `go` alone shows the editor's placeholder: New definition makes it
        route("site editor open", |w| {
            w.go(Screen::Downloads);
            run(w, "sites.new");
        }),
        route("galleries searched", |w| {
            w.go(Screen::Galleries);
            trail("search the galleries for alpha");
            let grid = w.view.read_with(w.cx, |a, _| a.galleries.clone()).unwrap();
            w.cx.update(|window, cx| grid.update(cx, |g, cx| g.set_search("alpha", window, cx)));
            w.cx.executor().advance_clock(Duration::from_secs(1));
            frames(w.cx);
        }),
        route("collection picking", |w| {
            w.go(Screen::Collection("trips000".into()));
            let g = first(w);
            trail(format!("pick {g}"));
            pick_named(w, &g);
        }),
        route("compare", |w| {
            crawl::duplicates(w);
            run(w, "duplicates.compare");
        }),
        // Compare what you picked (M47 C3): the survey over the first gallery's two first pictures
        route("survey", |w| {
            crawl::picking_two(w);
            run(w, "pictures.compare");
        }),
        // the plain viewer (M48) over Galleries, on a picture outside the library
        route("loose", crawl::loose_viewer),
        route("undone", |w| {
            w.go(Screen::Galleries);
            let g = first(w);
            let file = w.view.read_with(w.cx, |a, _| {
                a.library.as_ref().unwrap().pictures(&g).unwrap()[0].file.clone()
            });
            trail("star a picture, then undo");
            w.view
                .update(w.cx, |a, cx| a.apply_edit(Edit::Stars(vec![(g, file, true)]), cx));
            frames(w.cx);
            w.undo();
        }),
        route("viewer strip", |w| {
            crawl::viewer(w);
            for _ in 0..4 {
                let strip = w.cx.update(|window, cx| {
                    actions::available(window, cx)
                        .iter()
                        .any(|d| d.id == "viewer.strip_down")
                });
                if strip {
                    break;
                }
                run(w, "viewer.next_mode");
            }
        }),
        route("gallery cursor", |w| {
            crawl::gallery(w);
            w.press("right");
        }),
        route("continued picked", |w| {
            crawl::viewer(w);
            w.press("right");
            w.press("escape");
            w.go(Screen::Galleries);
            let g = first(w);
            pick_named(w, &g);
        }),
        route("revealed", |w| {
            w.go(Screen::Galleries);
            if !w
                .view
                .read_with(w.cx, |a, _| a.library.as_ref().is_some_and(|l| l.shown().reveal))
            {
                run(w, "library.reveal_hidden");
            }
        }),
        route("marked picked", |w| {
            w.go(Screen::Galleries);
            // the first card's: a right-click lands there
            let grid = w.view.read_with(w.cx, |a, _| a.galleries.clone()).unwrap();
            let g = grid.read_with(w.cx, |g, _| g.list[g.shown[0]].name.clone());
            trail(format!("hide {g} and mark it safe, reveal, pick it"));
            w.view.update(w.cx, |a, cx| {
                a.apply_edit(
                    Edit::Batch(vec![
                        Edit::Hide(vec![(g.clone(), true)]),
                        Edit::Safe(vec![(g.clone(), true)]),
                    ]),
                    cx,
                );
            });
            frames(w.cx);
            if !w
                .view
                .read_with(w.cx, |a, _| a.library.as_ref().is_some_and(|l| l.shown().reveal))
            {
                run(w, "library.reveal_hidden");
            }
            pick_named(w, &g);
        }),
    ]
}

#[derive(Clone, Debug)]
enum Step {
    Click(String),
    /// A right-click on a control with a menu of its own (a tile, a sidebar row).
    RightClick(String),
    Esc,
}

/// How to stand on a place: a route, then steps.
#[derive(Clone)]
struct Path {
    root: &'static str,
    steps: Vec<Step>,
}

/// What a place offers: its controls' actions (a click each), the actions its keys run, and the controls to click.
struct Visit {
    actions: Vec<&'static str>,
    keyed: Vec<&'static str>,
    clickable: Vec<Control>,
    /// The controls a right-click opens a menu on.
    menus: BTreeSet<String>,
    /// The clickable controls in the sidebar: the same everywhere, each landing on the same place from any screen.
    sidebar: BTreeSet<String>,
}

struct Graph<'w, 'a> {
    w: &'w mut World<'a>,
    routes: BTreeMap<&'static str, Route>,
    paths: BTreeMap<String, Path>,
    visits: BTreeMap<String, Visit>,
    edges: BTreeMap<String, Vec<(Step, String)>>,
    /// Where each sidebar control lands, once clicked from somewhere: not clicked again.
    sidebar: BTreeMap<String, Option<String>>,
    /// Per root: what is available there before anything is clicked.
    at_root: BTreeMap<&'static str, (String, BTreeSet<&'static str>)>,
}

/// The place's name: its `Place`, and the control that opened a menu (two menus are two places).
fn key_now(w: &mut World, last: Option<&str>) -> String {
    let place = w.place();
    // what `Place` leaves out but a click changes: the sidebar's Privacy popover, the Settings page
    let (privacy, page, menu) = w.view.read_with(w.cx, |a, cx| {
        let page = (a.screen == Screen::Settings).then(|| format!(" {:?}", a.settings_category));
        let menu = a.viewer.as_ref().is_some_and(|v| v.read(cx).menu.is_some());
        // the compare view's mode: Overlay shows Split and Fade
        let compare = a
            .duplicates
            .as_ref()
            .and_then(|d| {
                d.read(cx)
                    .compare
                    .as_ref()
                    .map(|c| format!(" compare {:?}", c.state.mode))
            })
            .unwrap_or_default();
        (a.privacy_open, format!("{}{compare}", page.unwrap_or_default()), menu)
    });
    let page = if menu { format!("{page} viewer-menu") } else { page };
    let privacy = if privacy { " privacy" } else { "" };
    match last {
        Some(id) if place.overlays.contains(&"menu") => format!("{place:?}{privacy}{page} via {id}"),
        _ => format!("{place:?}{privacy}{page}"),
    }
}

impl Graph<'_, '_> {
    /// Stands on `path`'s place; its name, or `None` when a step's control isn't there.
    fn reach(&mut self, path: &Path) -> Option<String> {
        let route = self.routes[path.root];
        self.reset();
        self.w.enter(&route);
        let mut last = None;
        for s in &path.steps {
            match s {
                Step::Click(id) => {
                    let c = everything(self.w.cx).into_iter().find(|c| show(c) == *id)?;
                    if !self.w.click(&c) {
                        return None;
                    }
                    frames(self.w.cx);
                    self.w.answer_prompts();
                    last = Some(id.as_str());
                }
                Step::RightClick(id) => {
                    if !right_click_named(self.w, id) {
                        return None;
                    }
                    last = Some(id.as_str());
                }
                Step::Esc => {
                    self.w.press("escape");
                    last = None;
                }
            }
        }
        let key = key_now(self.w, last);
        // a state the routes' places don't tell apart (the compare view, an undone edit, a reveal) is its own place
        if path.steps.is_empty() && extra_routes().iter().any(|r| r.name == path.root) {
            return Some(format!("{key} @{}", path.root));
        }
        Some(key)
    }

    /// A search or Starred only typed by an earlier step goes: a filtered grid would hide what a route stands on.
    fn reset(&mut self) {
        // Settings opens on the page it showed last: on its first, as a route expects
        self.w.view.update(self.w.cx, |a, _| {
            a.settings_category = mezzotint_app::settings::Category::default();
        });
        // Safe mode switched on by a step (a switch is memory and prefs, not the library): off again
        let safe = self.w.view.read_with(self.w.cx, |a, _| {
            a.library.as_ref().is_some_and(|l| l.shown().safe_only)
        });
        if safe {
            run(self.w, "library.safe_mode");
        }
        // the compare view left open by a step: its own Back
        let compare = self
            .w
            .cx
            .update(|window, cx| actions::available(window, cx).iter().any(|d| d.id == "compare.back"));
        if compare {
            run(self.w, "compare.back");
        }
        // and the survey: its Done
        let survey = self.w.view.read_with(self.w.cx, |a, _| a.survey.is_some());
        if survey {
            run(self.w, "survey.done");
        }
        self.w.view.update(self.w.cx, |a, cx| {
            if a.privacy_open {
                a.privacy_open = false;
                cx.notify();
            }
        });
        // Settings › Customise's Sidebar rows hide and move the sidebar's entries (prefs, not the library, so no undo):
        // shown and in order again, or every later stand loses the entries a route clicks
        self.w.view.update(self.w.cx, |a, cx| {
            let s = &a.prefs.sidebar;
            if !s.hidden.is_empty() || !s.order.is_empty() {
                let back = mezzotint_app::customise::SidebarPrefs {
                    hidden: Vec::new(),
                    order: Vec::new(),
                    ..s.clone()
                };
                a.set_sidebar(back, cx);
            }
        });
        let (galleries, pictures) = self
            .w
            .view
            .read_with(self.w.cx, |a, _| (a.galleries.clone(), a.pictures.clone()));
        if let Some(g) = galleries
            && !g.read_with(self.w.cx, |g, _| g.filter.query.to_string().is_empty())
        {
            self.w
                .cx
                .update(|window, cx| g.update(cx, |g, cx| g.clear_search(window, cx)));
        }
        if let Some(p) = pictures
            && !p.read_with(self.w.cx, |p, _| p.filter.query.to_string().is_empty())
        {
            p.update(self.w.cx, PicturesView::clear_search);
        }
        frames(self.w.cx);
    }

    fn root(&mut self, name: &'static str) -> String {
        if let Some((key, _)) = self.at_root.get(name) {
            return key.clone();
        }
        let path = Path {
            root: name,
            steps: Vec::new(),
        };
        let key = self.reach(&path).unwrap();
        let available = self
            .w
            .cx
            .update(|window, cx| actions::available(window, cx))
            .into_iter()
            .map(|d| d.id)
            .collect();
        self.paths.entry(key.clone()).or_insert(path);
        self.at_root.insert(name, (key.clone(), available));
        key
    }

    #[allow(clippy::too_many_lines)] // the place's controls, their actions by id or label, and what to click
    fn visit(&mut self, key: &str) -> Option<&Visit> {
        if !self.visits.contains_key(key) {
            let path = self.paths[key].clone();
            if self.reach(&path).as_deref() != Some(key) {
                return None;
            }
            let list = everything(self.w.cx);
            let bar = self
                .w
                .cx
                .update(|window, _| window.try_find("sidebar").map(|e| e.bounds()));
            let sidebar = list
                .iter()
                .filter(|c| matches!((bar, c.bounds), (Some(s), Some(b)) if s.contains(&b.center())))
                .map(show)
                .collect();
            let (available, keyed): (Vec<&'static ActionDef>, Vec<&'static str>) = self.w.cx.update(|window, cx| {
                let available = actions::available(window, cx);
                let keyed = available
                    .iter()
                    .filter(|d| !actions::keystrokes_now(d, window).is_empty())
                    .map(|d| d.id)
                    .collect();
                (available, keyed)
            });
            // a control that runs an action without naming it (a menu row, a plain button) is known by its label
            // (or as the start of it: Select is Select galleries here, Select pictures in a gallery)
            // the labels drawn inside each noted id (an anchor's button, a row's switch)
            let inside: BTreeMap<String, Vec<String>> = self.w.cx.update(|window, _| {
                let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
                for e in window.elements() {
                    let Some(label) = e.label().filter(|l| !l.is_empty()) else {
                        continue;
                    };
                    for p in e.path() {
                        m.entry(format!("{p}").trim_matches('"').to_string())
                            .or_default()
                            .push(label.to_string());
                    }
                }
                m
            });
            let by_label = |label: &str| {
                let exact = available.iter().find(|d| d.label == label);
                let starts = || {
                    let mut m = available
                        .iter()
                        .filter(|d| d.label.strip_prefix(label).is_some_and(|r| r.starts_with(' ')));
                    m.next().filter(|_| m.next().is_none())
                };
                exact.or_else(starts).map(|d| d.id)
            };
            let list: Vec<Control> = list
                .into_iter()
                .map(|mut c| {
                    c.action = c.action.or_else(|| {
                        let own = c.label.iter().cloned();
                        let drawn = inside.get(&show(&c)).into_iter().flatten().cloned();
                        own.chain(drawn).filter(|l| !l.is_empty()).find_map(|l| by_label(&l))
                    });
                    c
                })
                .collect();
            // an open menu's rows as the frame noted them, drawn or past the window's edge (the registry keeps the
            // last menu's rows after it closes, so only while one is open)
            let open = key.contains(" via ") || key.contains("viewer-menu");
            let rows: Vec<&'static str> = self.w.cx.update(|window, cx| {
                if !open {
                    return Vec::new();
                }
                gpui_kit::base::test_support::begin_frame(window);
                window.render_frame(cx);
                mezzotint_app::qa::noted()
                    .into_iter()
                    .filter(|c| c.kind == Kind::MenuItem)
                    .filter_map(|c| c.action)
                    .collect()
            });
            let actions = list.iter().filter_map(|c| c.action).chain(rows).collect();
            let menus = self.w.cx.update(|window, _| {
                window
                    .elements()
                    .into_iter()
                    // drawn and shown: a tile's star is drawn hidden until hovered or set, and can't be clicked
                    .filter(|e| e.visible() && e.path().iter().any(|p| format!("{p:?}").contains("context-menu-")))
                    .filter_map(|e| e.path().last().map(|id| format!("{id}").trim_matches('"').to_string()))
                    .collect::<BTreeSet<String>>()
            });
            let mut seen: BTreeMap<String, usize> = BTreeMap::new();
            let mut clickable: Vec<Control> = Vec::new();
            // an anchor stands for its control when that control isn't noted on its own (Select, Privacy)
            let noted: BTreeSet<String> = list.iter().filter(|c| c.kind != Kind::Anchor).map(show).collect();
            for c in list {
                let id = show(&c);
                if c.kind == Kind::Field
                    || (c.kind == Kind::Anchor && (noted.contains(&id) || c.bounds.is_none()))
                    || NEVER_CLICK.iter().any(|(n, _)| id == *n)
                    || c.action.is_some_and(|a| NEVER_RUN.iter().any(|(n, _)| *n == a))
                    || clickable.iter().any(|o| show(o) == id)
                {
                    continue;
                }
                // two of a repeated control (tiles, rows) stand for the rest
                let family: String = id.chars().filter(|ch| !ch.is_ascii_digit()).collect();
                let n = seen.entry(family).or_default();
                *n += 1;
                if *n <= 2 {
                    clickable.push(c);
                }
            }
            self.visits.insert(
                key.to_string(),
                Visit {
                    actions,
                    keyed,
                    clickable,
                    menus,
                    sidebar,
                },
            );
        }
        self.visits.get(key)
    }

    /// Clicks each of the place's controls (and presses Esc) once, from a fresh stand each time: where each lands.
    #[allow(clippy::too_many_lines)] // each step from a fresh stand, then the library and the switches put back
    fn expand(&mut self, key: &str) -> Vec<(Step, String)> {
        if let Some(e) = self.edges.get(key) {
            return e.clone();
        }
        let Some(visit) = self.visit(key) else {
            return Vec::new();
        };
        let ids: Vec<(String, Kind, Option<&'static str>)> =
            visit.clickable.iter().map(|c| (show(c), c.kind, c.action)).collect();
        let in_bar = visit.sidebar.clone();
        let menus = visit.menus.clone();
        let path = self.paths[key].clone();
        let mut out = Vec::new();
        let mut steps: Vec<(Step, Kind, Option<&'static str>)> = Vec::new();
        let mut families = BTreeSet::new();
        // from an open menu only its rows lead on (a click elsewhere closes it, as from the place under it); a dialog
        // is a last stop: its buttons finish what opened it
        let in_menu = key.contains(" via ");
        let dialog = key.contains("overlays: [\"") && !in_menu && !key.contains("overlays: [\"viewer\"]");
        if dialog {
            self.edges.insert(key.to_string(), Vec::new());
            return Vec::new();
        }
        for (id, kind, a) in ids {
            if in_menu && kind != Kind::MenuItem {
                continue;
            }
            // one right-click per family: two tiles' menus are the same menu
            let family: String = id.chars().filter(|ch| !ch.is_ascii_digit()).collect();
            if menus.contains(&id) && families.insert(family) {
                steps.push((Step::RightClick(id.clone()), Kind::Menu, None));
            }
            // a switch, or a control that runs its action where it is, leads nowhere new: what it does is already
            // counted here, so only what opens or goes somewhere is followed
            let acts_here = kind == Kind::Toggle
                || a.and_then(actions::find).is_some_and(|d| {
                    // what goes to another screen (Settings, Help, Rules) is an app-wide action
                    d.group != actions::Group::Everywhere
                        && !d.opens_dialog
                        && !matches!(kind, Kind::Menu | Kind::Navigates | Kind::MenuItem | Kind::Row)
                });
            if !acts_here {
                steps.push((Step::Click(id), kind, a));
            }
        }
        if !in_menu {
            for name in MENU_SURFACES {
                steps.insert(0, (Step::RightClick((*name).to_string()), Kind::Menu, None));
            }
            steps.push((Step::Esc, Kind::Button, None));
        }
        // standing on the place already (the last step came back to it): no need to walk there again
        let mut here = false;
        for (step, kind, action) in steps {
            let bar = match &step {
                Step::Click(id) if in_bar.contains(id) => Some(id.clone()),
                _ => None,
            };
            if let Some(landed) = bar.as_ref().and_then(|id| self.sidebar.get(id)) {
                if let Some(landed) = landed.clone() {
                    out.push((step.clone(), landed));
                }
                continue;
            }
            if !std::mem::take(&mut here) && self.reach(&path).as_deref() != Some(key) {
                continue;
            }
            if let Some(id) = &bar {
                // not landed anywhere new unless it says so below
                self.sidebar.insert(id.clone(), None);
            }
            let before = self.w.digest();
            let top = self.w.undo_top();
            let mut next = path.clone();
            next.steps.push(step.clone());
            let landed = match &step {
                Step::Click(id) => {
                    let Some(c) = everything(self.w.cx).into_iter().find(|c| show(c) == *id) else {
                        continue;
                    };
                    if !self.w.click(&c) {
                        continue;
                    }
                    frames(self.w.cx);
                    self.w.answer_prompts();
                    key_now(self.w, Some(id))
                }
                Step::RightClick(id) => {
                    if !right_click_named(self.w, id) {
                        continue;
                    }
                    key_now(self.w, Some(id))
                }
                Step::Esc => {
                    self.w.press("escape");
                    key_now(self.w, None)
                }
            };
            // leave the library and the switches as they were, for the next stand; a step that changed the library
            // did its job there and leads nowhere new (a path through it would change it again on every stand)
            if self.w.digest() != before {
                if self.w.undo_top() != top {
                    self.w.undo();
                }
                continue;
            }
            self.paths.entry(landed.clone()).or_insert(next);
            if let Some(id) = &bar {
                self.sidebar.insert(id.clone(), Some(landed.clone()));
            }
            out.push((step.clone(), landed));
            if let Some((_, back)) = SWITCHES.iter().find(|(a, _)| Some(*a) == action) {
                trail(format!("run {back} (switch back)"));
                self.w.cx.update(|window, cx| actions::run(back, window, cx));
                frames(self.w.cx);
            } else if let (Kind::Toggle, Step::Click(id)) = (kind, &step)
                && let Some(c) = everything(self.w.cx).into_iter().find(|c| show(c) == *id)
            {
                self.w.click(&c);
                frames(self.w.cx);
            }
            // a menu or a dialog the step opened closes with Esc, which may be all it takes to stand here again
            if self.w.place().overlays.iter().any(|o| *o != "viewer") {
                self.w.press("escape");
            }
            here = !key.contains(" via ") && key_now(self.w, None) == key && self.w.digest() == before;
        }
        self.edges.insert(key.to_string(), out.clone());
        out
    }

    /// The fewest clicks and keys (at most one) to each action from the root, with the steps taken: a 0-1
    /// breadth-first search, clicks counted, one key allowed.
    fn measure(
        &mut self,
        root: &'static str,
        targets: &BTreeSet<&'static str>,
    ) -> BTreeMap<&'static str, (usize, String)> {
        let start = self.root(root);
        let mut best: BTreeMap<&'static str, (usize, String)> = BTreeMap::new();
        let mut done: BTreeSet<(String, usize)> = BTreeSet::new();
        // (place, keys used, clicks, the steps as text)
        let mut queue: VecDeque<(String, usize, usize, String)> = VecDeque::new();
        queue.push_back((start, 0, 0, String::new()));
        while let Some((key, keys, clicks, how)) = queue.pop_front() {
            // every action measured from here found: the rest of the walk can't change a verdict
            if targets.iter().all(|t| best.contains_key(t)) {
                break;
            }
            if !done.insert((key.clone(), keys)) {
                continue;
            }
            let Some(visit) = self.visit(&key) else { continue };
            let mut found: Vec<(&'static str, usize, String)> = visit
                .actions
                .iter()
                .map(|a| (*a, clicks + keys + 1, format!("{how}click")))
                .collect();
            if keys == 0 {
                found.extend(visit.keyed.iter().map(|a| (*a, clicks + 1, format!("{how}its key"))));
            }
            for (a, cost, how) in found {
                if best.get(a).is_none_or(|(c, _)| cost < *c) {
                    best.insert(a, (cost, how));
                }
            }
            if targets.iter().all(|t| best.contains_key(t)) {
                break;
            }
            // a place's children can still offer an action within N
            if clicks + keys + 2 <= N {
                for (step, child) in self.expand(&key) {
                    match step {
                        Step::Click(id) => {
                            queue.push_back((child, keys, clicks + 1, format!("{how}{id} › ")));
                        }
                        Step::RightClick(id) => {
                            queue.push_back((child, keys, clicks + 1, format!("{how}right-click {id} › ")));
                        }
                        Step::Esc if keys == 0 => {
                            queue.push_front((child, 1, clicks, format!("{how}Esc › ")));
                        }
                        Step::Esc => {}
                    }
                }
            }
        }
        best
    }
}

/// The routes `def` is measured from: its screens' and the state that turns it on.
fn kinds_of(def: &ActionDef) -> Vec<&'static str> {
    def.applies
        .iter()
        .flat_map(|k| roots(*k).iter().copied())
        .chain(ENABLED_BY.iter().filter(|(id, _)| *id == def.id).map(|(_, r)| *r))
        .collect()
}

/// Every route some action is measured from, the ones in `LAST` last.
fn wanted() -> Vec<&'static str> {
    let all: BTreeSet<&'static str> = actions::ACTIONS.iter().flat_map(kinds_of).collect();
    let mut list: Vec<&'static str> = all.iter().copied().filter(|r| !LAST.contains(r)).collect();
    list.extend(LAST.iter().copied().filter(|r| all.contains(r)));
    list
}

fn not_enabled_here(id: &str) -> bool {
    NOT_ENABLED_HERE.iter().any(|(n, _)| *n == id)
}

fn exists(id: &str) -> bool {
    actions::ACTIONS.iter().any(|d| d.id == id)
}

/// Every registry action is in the palette on a screen it applies to, or in `palette::NOT_LISTED` with a reason.
#[gpui_kit::test]
fn everything_in_palette(cx: &mut TestAppContext) {
    let _trail = Trail;
    for (id, why) in palette::NOT_LISTED {
        assert!(!why.trim().is_empty(), "{id}: NOT_LISTED without a reason");
        assert!(
            exists(id) || id.starts_with("plugins."),
            "{id}: in NOT_LISTED but not in the registry"
        );
    }
    for (id, why) in NOT_ENABLED_HERE {
        assert!(
            !why.trim().is_empty() && exists(id),
            "{id}: NOT_ENABLED_HERE needs a registry id and a reason"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    // `open_world` draws Linux's ☰ menu whatever the system (`QaKnobs::menu_button`): `app.menu` is in the palette
    // where it is handled; on macOS there is no handler and the menu bar holds its commands
    let mut w = open_world(cx, dir.path(), None);
    let routes = routes();
    let mut available: BTreeMap<&'static str, BTreeSet<&'static str>> = BTreeMap::new();
    for name in wanted() {
        let Some(route) = routes.get(name) else { continue };
        w.enter(route);
        let ids = w.cx.update(|window, cx| actions::available(window, cx));
        available.insert(name, ids.into_iter().map(|d| d.id).collect());
    }
    let missing: Vec<String> = actions::ACTIONS
        .iter()
        .filter(|d| !palette::not_listed(d.id) && !not_enabled_here(d.id))
        // macOS only (`sharing::AVAILABLE`): elsewhere nothing handles it, so nothing offers it
        .filter(|d| mezzotint_app::sharing::AVAILABLE || d.id != "app.hide_from_sharing")
        .filter(|d| {
            !kinds_of(d)
                .iter()
                .any(|r| available.get(r).is_some_and(|ids| ids.contains(d.id)))
        })
        .map(|d| format!("{} (applies {:?})", d.id, d.applies))
        .collect();
    assert!(
        missing.is_empty(),
        "not in the palette on any screen they apply to, nor in NOT_LISTED:\n{}",
        missing.join("\n")
    );
}

/// The actions `nothing_buried_*` measure. The palette's unlisted rows act on one item by its id (a collection, a
/// rule, a guide page): each is reached at that item's row or link, not as a command of its own.
fn measured_ids() -> impl Iterator<Item = &'static ActionDef> {
    actions::ACTIONS
        .iter()
        .filter(|d| !NEVER_RUN.iter().any(|(n, _)| *n == d.id) && !palette::not_listed(d.id))
}

/// The groups of routes `nothing_buried_*` measure, one test each so each stays short; every route an action is
/// measured from is in one group (`buried_groups_cover_every_route`).
const GROUPS: &[(&str, &[&str])] = &[
    (
        "library",
        &[
            "galleries",
            "gallery",
            "keys",
            "undone",
            "revealed",
            "trash",
            "trash picked",
        ],
    ),
    (
        "downloads",
        &[
            "downloads",
            "history",
            "log",
            "find several folders",
            "site editor open",
        ],
    ),
    ("settings", &["settings appearance"]),
    ("picking", &["galleries picking", "marked picked"]),
    (
        "picking more",
        &["gallery picking", "collection picking", "continued picked", "survey"],
    ),
    (
        "screens",
        &[
            "viewer",
            "viewer strip",
            "gallery cursor",
            "rules",
            "plugins",
            "galleries searched",
            "search picking",
            "search viewer",
            "new pictures",
        ],
    ),
    ("duplicates", &["duplicates", "compare"]),
    ("plain viewer", &["loose"]),
];

fn group(name: &str) -> &'static [&'static str] {
    GROUPS.iter().find(|(n, _)| *n == name).unwrap().1
}

/// Every route some action is measured from is in exactly one group.
#[test]
fn buried_groups_cover_every_route() {
    for route in wanted() {
        let n = GROUPS.iter().filter(|(_, r)| r.contains(&route)).count();
        assert_eq!(n, 1, "{route} is in {n} groups");
    }
}

/// Galleries' More menu's row labels, the menu left open.
fn more_rows(w: &mut World) -> Vec<String> {
    let more = everything(w.cx)
        .into_iter()
        .find(|c| show(c) == "galleries-more")
        .unwrap();
    w.click(&more);
    frames(w.cx);
    everything(w.cx)
        .into_iter()
        .filter(|c| c.kind == Kind::MenuItem)
        .filter_map(|c| c.label)
        .collect()
}

/// Every action is within `N` clicks (or `N - 1` and its key) of each screen it applies to where the fixture makes
/// it available, unless `BURIED_OK` says why it isn't: the actions whose routes are `group`'s.
fn buried(cx: &mut TestAppContext, name: &str) {
    let _trail = Trail;
    for (id, why) in BURIED_OK {
        assert!(
            !why.trim().is_empty() && exists(id),
            "{id}: BURIED_OK needs a registry id and a reason"
        );
    }
    let roots = group(name);
    let dir = tempfile::tempdir().unwrap();
    let mut w = open_world(cx, dir.path(), None);
    let mut g = Graph {
        w: &mut w,
        routes: routes(),
        paths: BTreeMap::new(),
        visits: BTreeMap::new(),
        edges: BTreeMap::new(),
        sidebar: BTreeMap::new(),
        at_root: BTreeMap::new(),
    };
    let mut measured: BTreeMap<&'static str, BTreeMap<&'static str, (usize, String)>> = BTreeMap::new();
    for root in wanted().into_iter().filter(|r| roots.contains(r)) {
        let started = std::time::Instant::now();
        let targets: BTreeSet<&'static str> = measured_ids()
            .filter(|d| kinds_of(d).contains(&root))
            .map(|d| d.id)
            .collect();
        let best = g.measure(root, &targets);
        println!(
            "reach {name}: {root} measured in {:?} ({} places so far)",
            started.elapsed(),
            g.visits.len()
        );
        measured.insert(root, best);
    }
    let mut buried = Vec::new();
    let mut deepest: BTreeMap<&'static str, Vec<(usize, &'static str, String)>> = BTreeMap::new();
    for def in measured_ids() {
        let routes = kinds_of(def);
        // "found nowhere" is said by the group holding every route it is measured from
        let whole = routes.iter().all(|r| roots.contains(r));
        let ok = BURIED_OK.iter().any(|(n, _)| *n == def.id) || not_enabled_here(def.id);
        let mut anywhere = false;
        for root in routes {
            let Some(best) = measured.get(root) else { continue };
            let available = g.at_root.get(root).is_some_and(|(_, ids)| ids.contains(def.id));
            match best.get(def.id) {
                Some((cost, how)) => {
                    anywhere = true;
                    deepest.entry(root).or_default().push((*cost, def.id, how.clone()));
                }
                None if available => {
                    anywhere = true;
                    if !ok {
                        buried.push(format!("{}: not within {N} of {root}", def.id));
                    }
                }
                None => {}
            }
        }
        if whole && !anywhere && !ok && !not_enabled_here(def.id) {
            buried.push(format!(
                "{}: not found from any screen it applies to ({:?})",
                def.id, def.applies
            ));
        }
    }
    for (root, mut list) in deepest {
        list.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        let top: Vec<String> = list
            .iter()
            .take_while(|(c, ..)| *c == list[0].0)
            .map(|(c, id, how)| format!("{id} {c} ({how})"))
            .collect();
        println!(
            "reach {name}: from {root}, {} actions; deepest: {}",
            list.len(),
            top.join("; ")
        );
    }
    println!("reach {name}: {} places, {} expanded", g.visits.len(), g.edges.len());
    assert!(buried.is_empty(), "buried (over {N}):\n{}", buried.join("\n"));
}

#[gpui_kit::test]
fn nothing_buried_library(cx: &mut TestAppContext) {
    buried(cx, "library");
}

#[gpui_kit::test]
fn nothing_buried_picking(cx: &mut TestAppContext) {
    buried(cx, "picking");
}

#[gpui_kit::test]
fn nothing_buried_downloads(cx: &mut TestAppContext) {
    buried(cx, "downloads");
}

#[gpui_kit::test]
fn nothing_buried_settings(cx: &mut TestAppContext) {
    buried(cx, "settings");
}

#[gpui_kit::test]
fn nothing_buried_picking_more(cx: &mut TestAppContext) {
    buried(cx, "picking more");
}

#[gpui_kit::test]
fn nothing_buried_screens(cx: &mut TestAppContext) {
    buried(cx, "screens");
}

#[gpui_kit::test]
fn nothing_buried_duplicates(cx: &mut TestAppContext) {
    buried(cx, "duplicates");
}

#[gpui_kit::test]
fn nothing_buried_plain_viewer(cx: &mut TestAppContext) {
    buried(cx, "plain viewer");
}

/// Esc closes Export to…'s chooser opened from Galleries' More menu, as it closes every other overlay (it had no
/// Esc: only its Cancel closed it). Import from… is the same chooser; More lists it only once a plugin imports.
#[cfg(feature = "plugins")]
#[gpui_kit::test]
fn chooser_closes_with_esc(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut w = open_world(cx, dir.path(), None);
    let r = routes();
    {
        let row = "Export to…";
        w.enter(&r["galleries"]);
        let more = everything(w.cx)
            .into_iter()
            .find(|c| show(c) == "galleries-more")
            .unwrap();
        w.click(&more);
        frames(w.cx);
        let c = everything(w.cx)
            .into_iter()
            .find(|c| c.kind == Kind::MenuItem && c.label.as_deref() == Some(row))
            .unwrap();
        w.click(&c);
        frames(w.cx);
        assert_eq!(w.place().overlays, vec!["plugin-chooser"], "{row} opened its chooser");
        w.press("escape");
        assert!(w.place().overlays.is_empty(), "{row}: Esc closed it: {:?}", w.place());
    }
}

/// Every row of Galleries' More menu runs: Import from… and Export to… were greyed out (the grid's `available` didn't
/// know them), so the menu offered them and a click did nothing. Rules and Plugins left the menu for the sidebar's
/// Automate rows (review 2026-12-11 N1): each row there lands on its screen.
#[gpui_kit::test]
fn galleries_more_rows_run(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut w = open_world(cx, dir.path(), None);
    let r = routes();
    // with no plugin that imports, More's one Import row is Import a folder (Import from… stands in once one does)
    let mut rows = vec![("Rules", Some("rules"))];
    if cfg!(feature = "plugins") {
        rows.push(("Plugins", Some("plugins")));
    }
    for (row, screen) in rows {
        w.enter(&r["galleries"]);
        assert!(
            !more_rows(&mut w).iter().any(|l| l == row),
            "{row} left Galleries' More menu"
        );
        w.press("escape");
        let nav = everything(w.cx)
            .into_iter()
            .find(|c| c.kind == Kind::Navigates && c.label.as_deref() == Some(row))
            .unwrap_or_else(|| panic!("{row} not in the sidebar"));
        w.click(&nav);
        frames(w.cx);
        assert_eq!(w.place().screen, screen.unwrap(), "{row}");
    }
    // Import a folder stays in More
    let row = "Import a folder";
    w.enter(&r["galleries"]);
    let more = everything(w.cx)
        .into_iter()
        .find(|c| show(c) == "galleries-more")
        .unwrap();
    w.click(&more);
    frames(w.cx);
    let c = everything(w.cx)
        .into_iter()
        .find(|c| c.kind == Kind::MenuItem && c.label.as_deref() == Some(row))
        .unwrap_or_else(|| panic!("{row} not in More"));
    w.click(&c);
    frames(w.cx);
    w.answer_prompts();
    let place = w.place();
    assert!(!place.overlays.contains(&"menu"), "{row} did nothing: {place:?}");
    assert_eq!(place.screen, "import", "{row}");
}

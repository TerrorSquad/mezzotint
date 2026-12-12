//! Collages (ADR 0039): a gallery's **Make collages…** dialog, options on the left and a small preview of the first
//! collage on the right, drawn by the same code as the pictures made; **Make** draws every collage off the UI thread
//! and lands them as one `Edit::Collage` (a new gallery beside the source, or a rebuilt collage gallery filled), so
//! one Undo takes them. Nothing runs under the cover, while locked or converting; a stopped make writes nothing.

use crate::app::MezzotintApp;
use crate::chrome::meta;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Div, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ObjectFit, ParentElement as _, RenderImage, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task, TestSupportExt as _, WeakEntity, Window, div,
    img, rems,
};
use mezzotint_core::collage::{
    self, Background, CANVASES, Canvas, CollageError, Corners, Layout, Order, Recipe, clean,
};
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::face_blur::Shield;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

/// The preview's longer side, in pixels.
pub const PREVIEW_PX: u32 = 640;
/// The preview waits this long after the last change, so a run of clicks draws once.
pub const PREVIEW_PAUSE: Duration = Duration::from_millis(250);
/// The progress row's redraws.
const POLL: Duration = Duration::from_millis(250);
const DARK: u32 = 0x11_1111;
const LIGHT: u32 = 0xf2_f2f2;

/// **Make collages…** asked for, from a gallery or its card: the gallery and its title, and a recipe to start from
/// (Edit recipe…) with the gallery to fill (Make again on an empty collage gallery).
#[derive(Clone, Debug)]
pub struct CollageAsk {
    pub gallery: String,
    pub title: String,
    pub recipe: Option<Recipe>,
    pub into: Option<String>,
    /// Make at once (Make again): the dialog shows only the make's progress and Stop.
    pub now: bool,
}

impl CollageAsk {
    #[must_use]
    pub fn new(gallery: String, title: String) -> Self {
        CollageAsk {
            gallery,
            title,
            recipe: None,
            into: None,
            now: false,
        }
    }
}

/// Where a collage gallery's pictures came from, as its banner says it.
#[derive(Clone, Debug, PartialEq)]
pub enum MadeFrom {
    /// A gallery shown now, by folder and title.
    Gallery { name: String, title: String },
    /// One out of sight (hidden, or not safe in Safe mode).
    Hidden,
    /// One no longer in the library (or not known, after a rebuild without it).
    Gone,
    /// The recipe won't read (damaged, or a newer Mezzotint's).
    Problem(String),
}

/// A collage gallery's recipe and where it came from; none for any other gallery.
#[derive(Clone, Debug)]
pub struct Made {
    pub from: MadeFrom,
    pub recipe: Option<Recipe>,
}

/// `gallery`'s collage recipe and its source, read off the UI thread with the gallery's listing. `shown` is the
/// galleries the window shows now: a source folder still on disk but not among them is out of sight.
#[must_use]
pub fn made_from(lib: &OpenLibrary, gallery: &str, shown: &[mezzotint_core::gallery::GallerySummary]) -> Option<Made> {
    let (source, recipe) = match collage::read_recipe(lib, gallery) {
        Ok(None) => return None,
        Ok(Some(found)) => found,
        Err(e) => {
            return Some(Made {
                from: MadeFrom::Problem(e.to_string()),
                recipe: None,
            });
        }
    };
    let from = match source {
        Some(name) => match shown.iter().find(|g| g.name == name) {
            Some(g) => MadeFrom::Gallery {
                name,
                title: g.title.clone(),
            },
            None if lib.paths().images_dir.join(&name).is_dir() => MadeFrom::Hidden,
            None => MadeFrom::Gone,
        },
        None => MadeFrom::Gone,
    };
    Some(Made {
        from,
        recipe: Some(recipe),
    })
}

/// What **Make again** asks for: an empty collage gallery (a rebuilt one) is filled with its own recipe; one with
/// pictures makes a new gallery with a new seed (the same seed would make pictures the library already holds).
#[must_use]
pub fn make_again(gallery: &str, empty: bool, made: &Made) -> Option<CollageAsk> {
    let (MadeFrom::Gallery { name, title }, Some(recipe)) = (&made.from, &made.recipe) else {
        return None;
    };
    let mut recipe = recipe.clone();
    if !empty {
        recipe.seed = rand::random();
    }
    Some(CollageAsk {
        gallery: name.clone(),
        title: title.clone(),
        recipe: Some(recipe),
        into: empty.then(|| gallery.to_string()),
        now: true,
    })
}

/// What **Edit recipe…** asks for: the dialog over the source with the recipe; Make makes a new gallery.
#[must_use]
pub fn edit_recipe(made: &Made) -> Option<CollageAsk> {
    let (MadeFrom::Gallery { name, title }, Some(recipe)) = (&made.from, &made.recipe) else {
        return None;
    };
    Some(CollageAsk {
        recipe: Some(recipe.clone()),
        ..CollageAsk::new(name.clone(), title.clone())
    })
}

/// The banner over a collage gallery: where it came from, **Make again** and **Edit recipe…**.
pub fn banner(made: &Made, cx: &mut Context<crate::pictures::PicturesView>) -> AnyElement {
    let theme = cx.theme().clone();
    let words = match &made.from {
        MadeFrom::Gallery { title, .. } => format!("Made from {title}"),
        MadeFrom::Hidden => "Made from a hidden gallery".into(),
        MadeFrom::Gone => "Its gallery is gone".into(),
        MadeFrom::Problem(p) => p.clone(),
    };
    let can = matches!(made.from, MadeFrom::Gallery { .. }) && made.recipe.is_some();
    div()
        .id("collage-banner")
        .test_support()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .bg(theme.muted)
        .border_b_1()
        .border_color(theme.border)
        .child(div().flex_1().child(crate::chrome::text(words)))
        .child(
            crate::chrome::button("collage-make-again", crate::qa::Kind::Button)
                .label("Make again")
                .outline()
                .small()
                .disabled(!can)
                .on_click(cx.listener(|v, _, _, cx| v.collage_again(cx))),
        )
        .child(
            crate::chrome::button("collage-edit-recipe", crate::qa::Kind::Button)
                .label("Edit recipe…")
                .outline()
                .small()
                .disabled(!can)
                .on_click(cx.listener(|v, _, _, cx| v.collage_edit(cx))),
        )
        .into_any_element()
}

/// The open dialog: what it makes from, the recipe as set, and the preview of its first collage.
pub struct Asked {
    pub gallery: String,
    pub title: String,
    pub recipe: Recipe,
    pub into: Option<String>,
    /// The first collage, at most `PREVIEW_PX`; none until the first lands.
    pub preview: Option<Arc<RenderImage>>,
    /// Why there is no preview (no starred pictures, none readable).
    pub problem: Option<String>,
    /// Each change's number: only the newest one's preview lands.
    pub generation: u64,
    /// The generation the preview shown was drawn for, and how many previews have landed.
    pub shown: u64,
    pub landed: u32,
    /// With face blur on: the pictures its pass hasn't looked at, left out.
    pub not_looked: Option<usize>,
    drawing: Option<Task<()>>,
}

/// A make under way: the dialog's row reads its count; Stop, the cover, a lock or a close set `stop` and drop the
/// task, so nothing is written.
pub struct Run {
    pub stop: Arc<AtomicBool>,
    pub done: Arc<AtomicU32>,
    pub total: u32,
    _task: Task<()>,
}

/// Everything collages hold, in the app's one field.
#[derive(Default)]
pub struct State {
    pub asked: Option<Asked>,
    focus: Option<FocusHandle>,
    back: Option<FocusHandle>,
    pub run: Option<Run>,
}

impl State {
    /// The dialog and any make go, the make stopped before its next collage (the cover, a lock, a close, a narrowing).
    pub fn drop_work(&mut self) {
        if let Some(run) = self.run.take() {
            run.stop.store(true, Ordering::SeqCst);
        }
        self.asked = None;
        self.back = None;
    }

    #[must_use]
    pub fn dialog_open(&self) -> bool {
        self.asked.is_some()
    }
}

/// A picture as the collage takes it: in a blurred gallery drawn as blur shows it, and left out when the face pass
/// hasn't looked at it yet (it would be a blurred block).
fn keep(lib: &OpenLibrary, gallery: &str, file: &str, img: &mut image::RgbaImage) -> bool {
    if matches!(lib.face_shield(gallery, file).0, Shield::Whole) {
        return false;
    }
    crate::face_blur::apply(lib, gallery, file, img);
    true
}

/// The pictures of a blurred gallery not looked at yet; none when its blur is off.
fn not_looked(lib: &OpenLibrary, gallery: &str) -> Option<usize> {
    lib.face_blur_on(gallery).then(|| {
        lib.face_todo(gallery).map_or(0, |t| {
            t.iter().filter(|f| !mezzotint_core::gallery::is_video(f)).count()
        })
    })
}

fn preview(lib: &OpenLibrary, gallery: &str, r: &Recipe) -> Result<image::RgbaImage, CollageError> {
    let sources = collage::sources(lib, gallery, r)?;
    collage::draw(lib, gallery, r, &sources, 0, Some(PREVIEW_PX), &|g, f, img| {
        keep(lib, g, f, img)
    })
}

/// An error's words as a sentence on their own.
fn sentence(e: &CollageError) -> String {
    let words = e.to_string();
    let mut c = words.chars();
    c.next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(c).collect())
}

/// The made gallery's title.
#[must_use]
pub fn made_title(source: &str) -> String {
    format!("{source} collages")
}

impl MezzotintApp {
    /// **Make collages…**: the dialog, its preview drawing. Refused under the cover, while locked or converting, while
    /// a make runs.
    pub fn ask_collage(&mut self, ask: CollageAsk, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden || self.collage.run.is_some() || self.collage.dialog_open() {
            return;
        }
        let Some(lib) = self.library.clone() else { return };
        let now = ask.now;
        let focus = self.collage.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        self.collage.back = window.focused(cx);
        self.collage.asked = Some(Asked {
            not_looked: not_looked(&lib, &ask.gallery),
            gallery: ask.gallery,
            title: ask.title,
            recipe: clean(ask.recipe.unwrap_or_default()),
            into: ask.into,
            preview: None,
            problem: None,
            generation: 0,
            shown: 0,
            landed: 0,
            drawing: None,
        });
        focus.focus(window, cx);
        self.redraw_preview(cx);
        if now {
            self.start_collage(window, cx);
        }
    }

    /// A change to the recipe: kept in range, and the preview drawn again after the pause.
    pub fn change_collage(&mut self, change: impl FnOnce(&mut Recipe), cx: &mut Context<Self>) {
        if self.collage.run.is_some() {
            return;
        }
        if let Some(a) = &mut self.collage.asked {
            change(&mut a.recipe);
            a.recipe = clean(a.recipe.clone());
            self.redraw_preview(cx);
        }
    }

    /// The preview of the recipe as it is now, `PREVIEW_PAUSE` after the last change; an older one still drawing is
    /// dropped, and one that finishes late never lands.
    fn redraw_preview(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let Some(a) = &mut self.collage.asked else { return };
        a.generation += 1;
        let (generation, gallery, recipe) = (a.generation, a.gallery.clone(), a.recipe.clone());
        a.drawing = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(PREVIEW_PAUSE).await;
            let got = cx
                .background_spawn(async move { preview(&lib, &gallery, &recipe) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(a) = app.collage.asked.as_mut().filter(|a| a.generation == generation) else {
                    return;
                };
                a.shown = generation;
                a.landed += 1;
                match got {
                    Ok(image) => {
                        a.preview = Some(crate::thumbs::render_image(image));
                        a.problem = None;
                    }
                    Err(e) => {
                        a.preview = None;
                        a.problem = Some(sentence(&e));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn collage_refocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(back) = self.collage.back.take() {
            back.focus(window, cx);
        }
    }

    /// Cancel, Esc or a click outside: the dialog closes, and a make under way stops with nothing written.
    pub fn cancel_collage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.collage_refocus(window, cx);
        self.collage.drop_work();
        cx.notify();
    }

    /// **Make**: every collage drawn off the UI thread, then landed as one edit; the dialog shows the count meanwhile
    /// and closes when they land.
    pub fn start_collage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hidden || self.collage.run.is_some() {
            return;
        }
        let Some(lib) = self.library.clone() else { return };
        let Some(a) = &self.collage.asked else { return };
        let (gallery, title, recipe, into) = (a.gallery.clone(), a.title.clone(), a.recipe.clone(), a.into.clone());
        let (stop, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let (stopped, counted) = (stop.clone(), done.clone());
        let total = recipe.count;
        let task = cx.spawn_in(window, async move |this: WeakEntity<Self>, cx| {
            let (g, r) = (gallery.clone(), recipe.clone());
            let ran = cx.background_spawn(async move {
                collage::make(
                    &lib,
                    &g,
                    &r,
                    &|g, f, img| keep(&lib, g, f, img),
                    &|n| counted.store(n, Ordering::SeqCst),
                    &|| stopped.load(Ordering::SeqCst),
                )
            });
            let poll = this.clone();
            let ticks = cx.spawn(async move |cx: &mut gpui_kit::AsyncWindowContext| {
                loop {
                    cx.background_executor().timer(POLL).await;
                    if poll.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            });
            let got = ran.await;
            drop(ticks);
            let _ = this.update_in(cx, |app, window, cx| {
                app.collage.run = None;
                cx.notify();
                if app.hidden || app.library.is_none() || !app.collage.dialog_open() {
                    return;
                }
                match got {
                    Ok(pictures) => {
                        app.collage.asked = None;
                        app.collage_refocus(window, cx);
                        app.apply_edit(
                            Edit::Collage {
                                source: gallery,
                                title: made_title(&title),
                                recipe: Box::new(recipe),
                                pictures,
                                into,
                            },
                            cx,
                        );
                    }
                    Err(CollageError::Stopped) => {}
                    Err(e) => {
                        if let Some(a) = &mut app.collage.asked {
                            a.problem = Some(sentence(&e));
                        }
                    }
                }
            });
        });
        self.collage.run = Some(Run {
            stop,
            done,
            total,
            _task: task,
        });
        cx.notify();
    }
}

/// A row of the options: its name, then its control.
fn option(name: &'static str, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().w(rems(6.)).flex_shrink_0().child(crate::chrome::text(name)))
        .child(div().flex().flex_wrap().gap_1().child(control))
}

/// One choice of a row: selected when it is the recipe's.
fn choice(
    id: &'static str,
    label: &'static str,
    on: bool,
    change: impl Fn(&mut Recipe) + 'static,
    cx: &mut Context<MezzotintApp>,
) -> Button {
    crate::chrome::button(id, crate::qa::Kind::Toggle)
        .label(label)
        .outline()
        .small()
        .selected(on)
        .on_click(cx.listener(move |app, _, _, cx| app.change_collage(&change, cx)))
}

/// A number with less and more beside it.
fn stepper(
    id: &'static str,
    names: [&'static str; 2],
    value: String,
    step: fn(&mut Recipe, bool),
    cx: &mut Context<MezzotintApp>,
) -> Div {
    let button = |more: bool, cx: &mut Context<MezzotintApp>| {
        let (suffix, icon, name) = if more {
            ("more", gpui_kit::assets::IconName::Plus, names[1])
        } else {
            ("less", gpui_kit::assets::IconName::Minus, names[0])
        };
        crate::chrome::icon_button(SharedString::from(format!("{id}-{suffix}")), icon, name)
            .on_click(cx.listener(move |app, _, _, cx| app.change_collage(|r| step(r, more), cx)))
    };
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(button(false, cx))
        .child(
            div()
                .id(SharedString::from(format!("{id}-value")))
                .test_support()
                .min_w(rems(3.))
                .flex()
                .justify_center()
                .child(crate::chrome::text(value)),
        )
        .child(button(true, cx))
}

fn by(v: &mut u32, step: u32, more: bool) {
    *v = if more {
        v.saturating_add(step)
    } else {
        v.saturating_sub(step)
    };
}

#[allow(clippy::too_many_lines)] // one option row after another
fn options(r: &Recipe, cx: &mut Context<MezzotintApp>) -> Div {
    let l = r.look;
    let kind = r.kind;
    let mut layouts = div().flex().flex_wrap().gap_1();
    for (id, label, k) in [
        ("collage-grid", "Grid", Layout::Grid),
        ("collage-mosaic", "Mosaic", Layout::Mosaic),
        ("collage-scatter", "Scatter", Layout::Scatter),
        ("collage-ring", "Ring", Layout::Ring { centre: false }),
        ("collage-repeat", "Repeat", Layout::Repeat),
    ] {
        let on = std::mem::discriminant(&kind) == std::mem::discriminant(&k);
        layouts = layouts.child(choice(id, label, on, move |r| r.kind = k, cx));
    }
    let mut canvases = div().flex().flex_wrap().gap_1();
    for (i, (c, label)) in CANVASES.iter().enumerate() {
        let c = *c;
        let ids = ["collage-phone", "collage-desktop", "collage-square", "collage-portrait"];
        canvases = canvases.child(choice(ids[i], label, r.canvas == c, move |r| r.canvas = c, cx));
    }
    let (w, h) = r.canvas.size();
    if let Canvas::Custom { .. } = r.canvas {
        canvases = canvases.child(crate::chrome::text(format!("{w} × {h}")));
    }
    let background = div()
        .flex()
        .gap_1()
        .child(choice(
            "collage-bg-dark",
            "Dark",
            l.background == Background::Colour(DARK),
            |r| r.look.background = Background::Colour(DARK),
            cx,
        ))
        .child(choice(
            "collage-bg-light",
            "Light",
            l.background == Background::Colour(LIGHT),
            |r| r.look.background = Background::Colour(LIGHT),
            cx,
        ))
        .child(choice(
            "collage-bg-blurred",
            "Blurred",
            l.background == Background::Blurred,
            |r| r.look.background = Background::Blurred,
            cx,
        ));
    let corners = div()
        .flex()
        .gap_1()
        .child(choice(
            "collage-square-corners",
            "Square",
            l.corners == Corners::Square,
            |r| r.look.corners = Corners::Square,
            cx,
        ))
        .child(choice(
            "collage-rounded",
            "Rounded",
            matches!(l.corners, Corners::Rounded(_)),
            |r| r.look.corners = Corners::Rounded(10),
            cx,
        ))
        .child(choice(
            "collage-circle",
            "Circles",
            l.corners == Corners::Circle,
            |r| r.look.corners = Corners::Circle,
            cx,
        ));
    let shadow = crate::chrome::switch("collage-shadow")
        .checked(l.shadow)
        .accessibility_label("Shadow")
        .on_click(cx.listener(|app, on: &bool, _, cx| {
            let on = *on;
            app.change_collage(|r| r.look.shadow = on, cx);
        }));
    let turns = matches!(kind, Layout::Scatter | Layout::Ring { .. });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(crate::chrome::section_title("Pieces"))
        .child(option("", choice("collage-whole", "Whole pictures", true, |_| {}, cx)))
        .child(crate::chrome::section_title("Layout"))
        .child(option("", layouts))
        .when(matches!(kind, Layout::Ring { .. }), |d| {
            let centre = matches!(kind, Layout::Ring { centre: true });
            d.child(option(
                "Middle",
                div()
                    .flex()
                    .gap_1()
                    .child(choice(
                        "collage-ring-empty",
                        "Empty",
                        !centre,
                        |r| r.kind = Layout::Ring { centre: false },
                        cx,
                    ))
                    .child(choice(
                        "collage-ring-centre",
                        "One picture",
                        centre,
                        |r| r.kind = Layout::Ring { centre: true },
                        cx,
                    )),
            ))
        })
        .child(option("Canvas", canvases))
        .child(crate::chrome::section_title("Look"))
        .child(option("Background", background))
        .child(option(
            "Gap",
            stepper(
                "collage-gap",
                ["Less gap", "More gap"],
                l.gap.to_string(),
                |r, m| by(&mut r.look.gap, 5, m),
                cx,
            ),
        ))
        .child(option(
            "Border",
            stepper(
                "collage-border",
                ["Thinner border", "Thicker border"],
                l.border.to_string(),
                |r, m| by(&mut r.look.border, 5, m),
                cx,
            ),
        ))
        .child(option("Corners", corners))
        .child(option("Shadow", shadow))
        .when(turns, |d| {
            d.child(option(
                "Turn",
                stepper(
                    "collage-rotation",
                    ["Turn less", "Turn more"],
                    format!("{}°", l.rotation),
                    |r, m| by(&mut r.look.rotation, 5, m),
                    cx,
                ),
            ))
        })
        .when(kind == Layout::Scatter, |d| {
            d.child(option(
                "Sizes",
                stepper(
                    "collage-variety",
                    ["Sizes more alike", "Sizes less alike"],
                    format!("{} %", l.variety),
                    |r, m| by(&mut r.look.variety, 10, m),
                    cx,
                ),
            ))
        })
        .child(crate::chrome::section_title("Pictures"))
        .child(option(
            "Which",
            div()
                .flex()
                .gap_1()
                .child(choice(
                    "collage-all",
                    "All",
                    !r.only_starred,
                    |r| r.only_starred = false,
                    cx,
                ))
                .child(choice(
                    "collage-starred",
                    "Starred",
                    r.only_starred,
                    |r| r.only_starred = true,
                    cx,
                )),
        ))
        .child(option(
            "Order",
            div()
                .flex()
                .gap_1()
                .child(choice(
                    "collage-random",
                    "Random",
                    r.order == Order::Random,
                    |r| r.order = Order::Random,
                    cx,
                ))
                .child(choice(
                    "collage-gallery-order",
                    "Gallery order",
                    r.order == Order::Gallery,
                    |r| r.order = Order::Gallery,
                    cx,
                )),
        ))
        .child(option(
            "Seed",
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("collage-seed")
                        .test_support()
                        .child(crate::chrome::text(r.seed.to_string())),
                )
                .child(
                    crate::chrome::button("collage-shuffle", crate::qa::Kind::Button)
                        .label("Shuffle")
                        .outline()
                        .small()
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.change_collage(|r| r.seed = rand::random(), cx);
                        })),
                ),
        ))
        .child(crate::chrome::section_title("How many"))
        .child(option(
            "Collages",
            stepper(
                "collage-count",
                ["Fewer collages", "More collages"],
                r.count.to_string(),
                |r, m| by(&mut r.count, 1, m),
                cx,
            ),
        ))
        .when(kind != Layout::Repeat, |d| {
            d.child(option(
                "Pieces each",
                stepper(
                    "collage-pieces",
                    ["Fewer pieces", "More pieces"],
                    r.pieces.to_string(),
                    |r, m| by(&mut r.pieces, 1, m),
                    cx,
                ),
            ))
        })
}

/// The make's count, its bar and Stop.
fn progress_row(run: &Run, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let done = run.done.load(Ordering::SeqCst).min(run.total);
    #[allow(clippy::cast_precision_loss)] // a percentage
    let pct = done as f32 * 100. / run.total.max(1) as f32;
    let words = format!("Making collages… {done} of {}", run.total);
    div()
        .id("collage-running")
        .test_support()
        .flex()
        .flex_1()
        .items_center()
        .gap_3()
        .child(div().flex_1().child(crate::chrome::text(words.clone())))
        .child(
            div()
                .w(rems(8.))
                .child(Progress::new("collage-progress").value(pct).accessibility_label(words)),
        )
        .child(
            crate::chrome::button("collage-stop", crate::qa::Kind::Button)
                .label("Stop")
                .outline()
                .on_click(cx.listener(|app, _, window, cx| app.cancel_collage(window, cx))),
        )
        .into_any_element()
}

/// The dialog over the window while it is open.
#[allow(clippy::too_many_lines)] // the dialog in drawing order
pub fn dialog(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let a = app.collage.asked.as_ref()?;
    let focus = app.collage.focus.clone()?;
    let theme = cx.theme().clone();
    let (w, h) = a.recipe.canvas.size();
    let preview = div()
        .id("collage-preview")
        .test_support()
        .w(rems(22.))
        .h(rems(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.radius)
        .bg(theme.muted)
        .map(|d| match (&a.preview, &a.problem) {
            (Some(image), _) => d.child(img(image.clone()).size_full().object_fit(ObjectFit::Contain)),
            (None, Some(p)) => d.child(meta(p.clone(), cx)),
            (None, None) => d.child(meta("Drawing the preview…", cx)),
        });
    let left_out = a.not_looked.map(|n| {
        let said = if n > 0 {
            format!("Faces stay blurred in the collages. {n} not looked at yet are left out.")
        } else {
            "Faces stay blurred in the collages.".to_string()
        };
        meta(said, cx)
    });
    let foot: AnyElement = if let Some(run) = &app.collage.run {
        progress_row(run, cx)
    } else {
        div()
            .flex()
            .flex_1()
            .justify_end()
            .gap_2()
            .child(
                crate::chrome::button("collage-cancel", crate::qa::Kind::Button)
                    .label("Cancel")
                    .outline()
                    .on_click(cx.listener(|app, _, window, cx| app.cancel_collage(window, cx))),
            )
            .child(
                crate::chrome::button("collage-make", crate::qa::Kind::Button)
                    .label("Make")
                    .primary()
                    .disabled(a.problem.is_some())
                    .on_click(cx.listener(|app, _, window, cx| app.start_collage(window, cx))),
            )
            .into_any_element()
    };
    Some(
        div()
            .id("collage-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| {
                    cx.stop_propagation();
                    app.cancel_collage(window, cx);
                }),
            )
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .child(
                div()
                    .id("collage-dialog")
                    .track_focus(&focus)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| {
                        match e.keystroke.key.as_str() {
                            "escape" => app.cancel_collage(window, cx),
                            "enter" => app.start_collage(window, cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .max_w_full()
                    .max_h_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .shadow_lg()
                    .child(crate::chrome::section_title(format!("Make collages of {}", a.title)))
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .min_h_0()
                            .child(
                                div()
                                    .id("collage-options")
                                    .overflow_y_scroll()
                                    .w(rems(24.))
                                    .max_h(rems(30.))
                                    .child(options(&a.recipe, cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(preview)
                                    .child(meta(
                                        format!("The first of {}, {w} × {h} pixels each.", a.recipe.count),
                                        cx,
                                    ))
                                    .children(left_out),
                            ),
                    )
                    .child(div().flex().child(foot))
                    .test_support(),
            )
            .into_any_element(),
    )
}

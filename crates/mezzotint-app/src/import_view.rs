//! The Import screen (ADR 0016): pick a folder, see the galleries it would make (the folder and each folder in it
//! with pictures), untick any, Copy or Move, Import. The import runs off the UI thread and stops between files; the
//! app records its undo (the new galleries set aside) and says what it made in the toast.

use crate::chrome;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    TestSupportExt as _, WeakEntity, Window, div, rems,
};
use mezzotint_core::gallery::size_label;
use mezzotint_core::import::{ImportReport, Mode, PlannedGallery, plan_import_claiming};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::text::plural;
use mezzotint_core::verify::Progress;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Under Copy and Move, whichever is picked: what each does to the originals (M32 review finding 10: Move's used to
/// show only once Move was picked).
pub const MOVE_NOTE: &str = "Copy leaves the originals where they are; Move removes them once they're copied.";
pub const NOTHING_TO_IMPORT: &str = "That folder has no pictures, and neither do the folders in it.";
/// Over the rows when the plan is an Eagle library's.
pub const EAGLE_LINE: &str =
    "Read as an Eagle library: its folders become galleries, with their tags, ratings, notes and addresses.";
/// Under Copy and Move when Move is off for an Eagle library.
pub const COPY_ONLY_LINE: &str = "Eagle libraries are copied, never moved: Eagle would lose track of its pictures.";
/// The switch beside what comes along.
pub const BRING: &str = "Bring tags, ratings and notes";

/// The line over the rows about what comes along with `plan`, when anything does.
#[must_use]
pub fn carried_line(plan: &[PlannedGallery]) -> Option<String> {
    if plan.iter().any(|g| g.copy_only) {
        return Some(EAGLE_LINE.into());
    }
    if !plan.iter().any(PlannedGallery::carries) {
        return None;
    }
    let n: usize = plan.iter().map(|g| g.pictures_carried.len()).sum();
    Some(if n == 0 {
        // only the galleries' own `gallery.xmp`
        "Tags, ratings and notes come along with the galleries.".into()
    } else {
        format!(
            "Tags, ratings and notes come along for {}.",
            plural(n, "picture", "pictures")
        )
    })
}

/// An import finished (or stopped): the galleries it made and what the toast says.
pub struct Imported {
    pub made: Vec<String>,
    pub text: String,
}

/// "Made 3 galleries, 412 pictures (9 already in the library)." and what didn't come in; after a Move, that the
/// originals are gone (Undo sets the galleries aside, it doesn't put the files back).
#[must_use]
pub fn done_text(r: &ImportReport, mode: Mode, stopped: bool) -> String {
    let n = |k: usize, one: &str, many: &str| format!("{k} {}", if k == 1 { one } else { many });
    let mut text = format!(
        "{} {}, {}",
        if stopped { "Stopped: made" } else { "Made" },
        n(r.made.len(), "gallery", "galleries"),
        n(r.imported, "picture", "pictures")
    );
    if r.duplicates > 0 {
        let _ = write!(text, " ({} already in the library)", r.duplicates);
    }
    text.push('.');
    if r.failed > 0 {
        let _ = write!(text, " {} couldn't be imported and stayed where they were.", r.failed);
    }
    if r.carried > 0 {
        let _ = write!(
            text,
            " Tags and ratings came along for {}.",
            plural(r.carried, "picture", "pictures")
        );
    }
    if r.notes_left_out > 0 {
        let _ = write!(
            text,
            " {} left out: Mezzotint keeps notes per gallery.",
            plural(r.notes_left_out, "Eagle picture note", "Eagle picture notes")
        );
    }
    if r.sidecars_unread > 0 {
        let _ = write!(
            text,
            " {} couldn't be read and {} skipped.",
            plural(r.sidecars_unread, "tag file", "tag files"),
            if r.sidecars_unread == 1 { "was" } else { "were" }
        );
    }
    if r.exif_kept_out > 0 {
        let _ = write!(
            text,
            " {} {} left out: {} camera and place details can't be removed.",
            r.exif_kept_out,
            if r.exif_kept_out == 1 { "was" } else { "were" },
            if r.exif_kept_out == 1 { "its" } else { "their" }
        );
    }
    if mode == Mode::Move && r.removed > 0 {
        if r.removed == r.imported {
            text.push_str(" The originals were removed.");
        } else {
            let _ = write!(text, " {} of the originals were removed.", r.removed);
        }
    }
    if let Some(e) = &r.error {
        let _ = write!(text, " It stopped early: {e}.");
    }
    text
}

pub struct ImportView {
    lib: Arc<OpenLibrary>,
    /// Told when an import ends even if this view went meanwhile, so its galleries keep their toast and Undo.
    app: WeakEntity<crate::app::MezzotintApp>,
    pub plan: Vec<PlannedGallery>,
    pub ticked: Vec<bool>,
    pub mode: Mode,
    /// **Bring tags, ratings and notes** (on; memory only, for this screen).
    pub bring: bool,
    /// Set while an import runs.
    pub progress: Option<Arc<Progress>>,
    pub message: Option<SharedString>,
    poll: Option<Task<()>>,
    /// Counts plans asked for (a folder chosen, folders dropped): only the newest lands.
    plans: u64,
}

impl EventEmitter<Imported> for ImportView {}

impl Drop for ImportView {
    /// A lock or close lets the view go: a running import stops between files, letting the library go too.
    fn drop(&mut self) {
        if let Some(p) = &self.progress {
            p.stop.store(true, Ordering::SeqCst);
        }
    }
}

impl ImportView {
    pub fn new(lib: Arc<OpenLibrary>, app: WeakEntity<crate::app::MezzotintApp>) -> Self {
        ImportView {
            lib,
            app,
            plan: Vec::new(),
            ticked: Vec::new(),
            mode: Mode::Copy,
            bring: true,
            progress: None,
            message: None,
            poll: None,
            plans: 0,
        }
    }

    /// **Choose folder…**: the platform's folder picker, then the plan.
    pub fn choose(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Import this folder".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(mut paths))) = picked.await
                && let Some(dir) = paths.pop()
            {
                let _ = this.update(cx, |v, cx| v.plan(dir, cx));
            }
        })
        .detach();
    }

    /// Lists what `dir` would make, off the UI thread. Ignored while an import runs, and a plan that lands once one has
    /// started is dropped: the running import's rows stay as they are.
    pub fn plan(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if self.progress.is_some() {
            return;
        }
        self.message = Some("Looking in the folder…".into());
        self.plans += 1;
        let at = self.plans;
        // a format an on decoder plugin reads is taken too, only while that decoder is on
        let claimed = self.lib.decoders().map_or_else(Default::default, |d| d.extensions());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let plan = cx
                .background_spawn(async move { plan_import_claiming(&dir, &claimed) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if at != v.plans || v.progress.is_some() {
                    return;
                }
                match plan {
                    Ok(plan) => {
                        v.message = plan.is_empty().then(|| NOTHING_TO_IMPORT.into());
                        v.ticked = vec![true; plan.len()];
                        v.set_plan(plan);
                    }
                    Err(e) => {
                        v.message = Some(format!("That folder can't be read: {e}").into());
                        v.plan.clear();
                        v.ticked.clear();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Folders dropped on the window (M46 decision 5): each folder's plan, off the UI thread, joined into one (a
    /// gallery two folders both list, one inside the other, once), and the folders that won't read named by their
    /// names alone. Import still waits for its own click. Ignored while an import runs, and dropped if one starts
    /// before it lands.
    pub fn plan_many(&mut self, dirs: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.progress.is_some() {
            return;
        }
        self.message = Some("Looking in the folders…".into());
        self.plans += 1;
        let at = self.plans;
        let claimed = self.lib.decoders().map_or_else(Default::default, |d| d.extensions());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (plan, unread) = cx
                .background_spawn(async move {
                    let (mut plan, mut unread) = (Vec::<PlannedGallery>::new(), Vec::new());
                    for dir in &dirs {
                        match plan_import_claiming(dir, &claimed) {
                            Ok(found) => {
                                for g in found {
                                    // an Eagle library's galleries share its folder: told apart by their files
                                    if !plan.iter().any(|p| p.source == g.source && p.files == g.files) {
                                        plan.push(g);
                                    }
                                }
                            }
                            Err(_) => unread.push(
                                dir.file_name()
                                    .map_or_else(|| "a folder".into(), |n| n.to_string_lossy().into_owned()),
                            ),
                        }
                    }
                    (plan, unread)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                // an older drop's plan, slower than a newer one: the newer stands; an import started meanwhile keeps
                // its rows
                if at != v.plans || v.progress.is_some() {
                    return;
                }
                v.message = match (unread.as_slice(), plan.is_empty()) {
                    ([], true) => Some(NOTHING_TO_IMPORT.into()),
                    ([], false) => None,
                    ([one], _) => Some(format!("{one} can't be read.").into()),
                    (many, _) => Some(format!("These folders can't be read: {}.", many.join(", ")).into()),
                };
                v.ticked = vec![true; plan.len()];
                v.set_plan(plan);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// A plan landed: an Eagle library's is copied, never moved, so Move goes off with it; **Bring tags, ratings and
    /// notes** is on again for every new plan.
    fn set_plan(&mut self, plan: Vec<PlannedGallery>) {
        self.bring = true;
        if plan.iter().any(|g| g.copy_only) {
            self.mode = Mode::Copy;
        }
        self.plan = plan;
    }

    /// **Import**: the ticked galleries, off the UI thread; the bar follows on the executor's clock.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if self.progress.is_some() {
            return;
        }
        let plan: Vec<PlannedGallery> = self
            .plan
            .iter()
            .zip(&self.ticked)
            .filter(|(_, t)| **t)
            .map(|(g, _)| g.clone())
            .collect();
        if plan.is_empty() {
            return;
        }
        let progress = Arc::new(Progress::default());
        self.progress = Some(progress.clone());
        let (lib, mode, bring, app) = (self.lib.clone(), self.mode, self.bring, self.app.clone());
        let same = Arc::downgrade(&lib);
        let timer = cx.background_executor().clone();
        self.poll = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                timer.timer(Duration::from_millis(250)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        }));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let p = progress.clone();
            let got = cx
                .background_spawn(async move { lib.import(&plan, mode, bring, &p) })
                .await;
            let stopped = progress.stop.load(Ordering::SeqCst);
            let alive = this.update(cx, |v, cx| {
                v.poll = None;
                v.progress = None;
                // the plan was this run's: what it made is in the library now, and a second Import would copy again
                v.plan.clear();
                v.ticked.clear();
                v.message = None;
                match &got {
                    Ok(r) => cx.emit(Imported {
                        made: r.made.clone(),
                        text: done_text(r, mode, stopped),
                    }),
                    Err(e) => v.message = Some(format!("The import stopped: {e}").into()),
                }
                cx.notify();
            });
            // the view went mid-run (Settings, the library closing): the app still hears of what was made, unless
            // the library it was made in has closed since
            if alive.is_err()
                && let Ok(r) = got
                && !r.made.is_empty()
            {
                let _ = app.update(cx, |app, cx| {
                    let open = app
                        .library
                        .as_ref()
                        .is_some_and(|l| std::ptr::eq(Arc::as_ptr(l), same.as_ptr()));
                    if open {
                        app.galleries_added("Import", r.made.clone(), done_text(&r, mode, stopped), cx);
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &self.progress {
            p.stop.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    /// What comes along: the line over the rows and **Bring tags, ratings and notes**, each only when it applies.
    fn carried_parts(&self, running: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut body = Vec::new();
        if let Some(line) = carried_line(&self.plan) {
            body.push(
                div()
                    .id("import-carried")
                    .test_support()
                    .child(chrome::meta(line, cx))
                    .into_any_element(),
            );
        }
        if self.plan.iter().any(PlannedGallery::carries) {
            body.push(
                chrome::switch("import-bring")
                    .label(BRING)
                    .accessibility_label(BRING)
                    .checked(self.bring)
                    .disabled(running)
                    .on_click(cx.listener(|v, on: &bool, _, cx| {
                        v.bring = *on;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        body
    }

    /// **Copy** and **Move**, and the line under them: what each does, or why Move is off for an Eagle library.
    fn mode_choice(&self, running: bool, cx: &mut Context<Self>) -> AnyElement {
        let copy_only = self.plan.iter().any(|g| g.copy_only);
        let choice = |id: &'static str, label: &'static str, mode: Mode| {
            Button::new(id)
                .label(label)
                .outline()
                .selected(self.mode == mode)
                .disabled(running || (copy_only && mode == Mode::Move))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.mode = mode;
                    cx.notify();
                }))
        };
        let mode = div()
            .id("import-mode")
            .flex()
            .gap_2()
            .child(choice("import-copy", "Copy", Mode::Copy))
            .child(choice("import-move", "Move", Mode::Move));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(mode)
            .child(if copy_only {
                div()
                    .id("import-copy-only")
                    .test_support()
                    .child(chrome::meta(COPY_ONLY_LINE, cx))
                    .into_any_element()
            } else {
                chrome::meta(MOVE_NOTE, cx)
            })
            .into_any_element()
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let g = &self.plan[i];
        let running = self.progress.is_some();
        let mut detail = format!(
            "{} {}, {}",
            g.pictures,
            if g.pictures == 1 { "picture" } else { "pictures" },
            size_label(g.bytes)
        );
        if g.skipped > 0 {
            let _ = write!(detail, " ({} other files left out)", g.skipped);
        }
        chrome::list_row(("import-gallery", i), cx)
            .justify_start()
            .child(
                Checkbox::new(("import-row", i))
                    .checked(self.ticked[i])
                    .disabled(running)
                    .on_click(cx.listener(move |v, on: &bool, _, cx| {
                        v.ticked[i] = *on;
                        cx.notify();
                    })),
            )
            // a `gallery.xmp`'s title names the gallery when it is brought
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(chrome::text(g.title_to_make(self.bring))),
            )
            .child(div().flex_1())
            .child(chrome::meta(detail, cx))
            .into_any_element()
    }
}

impl Render for ImportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.progress.clone();
        let choose = crate::chrome::button("import-choose", crate::qa::Kind::Button)
            .label("Choose folder…")
            .outline()
            .disabled(running.is_some())
            .on_click(cx.listener(|v, _, _, cx| v.choose(cx)))
            .into_any_element();
        let toolbar = chrome::toolbar("Import a folder", None, [choose], cx);
        let mut body: Vec<AnyElement> = Vec::new();
        if self.plan.is_empty() && self.message.is_none() {
            body.push(chrome::meta(
                "Pick a folder: it, and each folder in it that holds pictures, becomes a gallery. The pictures are \
                 copied into the library; the folder stays as it is unless you choose Move.",
                cx,
            ));
        }
        if let Some(m) = &self.message {
            body.push(div().child(chrome::text(m.clone())).into_any_element());
        }
        if !self.plan.is_empty() {
            body.extend(self.carried_parts(running.is_some(), cx));
            let rows: Vec<AnyElement> = (0..self.plan.len()).map(|i| self.row(i, cx)).collect();
            body.push(chrome::boxed_list(Some("Galleries to make"), rows, cx).into_any_element());
            body.push(self.mode_choice(running.is_some(), cx));
            let any = self.ticked.iter().any(|t| *t);
            let buttons = match &running {
                Some(p) => {
                    let (done, total) = (p.done.load(Ordering::SeqCst), p.total.load(Ordering::SeqCst));
                    body.push(
                        div()
                            .id("import-progress")
                            .test_support()
                            .child(chrome::meta(format!("{done} of {total} pictures"), cx))
                            .into_any_element(),
                    );
                    vec![
                        Button::new("import-stop")
                            .label("Stop")
                            .outline()
                            .on_click(cx.listener(|v, _, _, cx| v.stop(cx))),
                    ]
                }
                None => vec![
                    Button::new("import-start")
                        .label("Import")
                        .primary()
                        .disabled(!any)
                        .on_click(cx.listener(|v, _, _, cx| v.start(cx))),
                ],
            };
            body.push(chrome::button_row(buttons));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .child(toolbar)
            .child(
                div()
                    .id("import-body")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .max_w(rems(48.))
                    .children(body),
            )
    }
}

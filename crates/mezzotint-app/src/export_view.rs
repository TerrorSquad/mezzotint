//! The Export dialog (ADR 0016): Folder, ZIP or CBZ, **Choose where…**, and for an encrypted library the warning
//! that the copy is plain and **Export anyway**, every time (each export opens a fresh dialog, so nothing remembers
//! a yes). Several galleries export one after another, a row each, off the UI thread.

use crate::chrome;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _, WeakEntity, Window, div, rems,
};
use mezzotint_core::export::Format;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::verify::Progress;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub const WARNING: &str = "This copy is not encrypted. Anyone who can open the folder can see these pictures.";

/// Shown after `WARNING` while the XMP files are ticked.
pub const WARNING_SIDECARS: &str =
    "Its tags, ratings, notes and the addresses they came from go with it, in plain XMP files.";

/// A grid asks for the export dialog: (folder name, title) of each gallery, in order.
pub struct ExportRequest(pub Vec<(String, String)>);

/// The dialog is done with: the app lets it go.
pub struct ExportClosed;

/// The plugin exporter this dialog runs instead of the built-in formats (**Export to**, ADR 0023).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginExport {
    pub plugin: String,
    pub exporter: String,
    /// "Plugin name: label".
    pub label: String,
}

/// A plugin export may start: the folder is picked, outside the library, and (encrypted) **Export anyway** pressed.
/// The app runs the plugin and lets the dialog go.
pub struct PluginExportStart {
    pub exporter: PluginExport,
    /// Folder names, in order.
    pub galleries: Vec<String>,
    pub dest: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowState {
    Waiting,
    Running,
    Done(PathBuf),
    Failed(String),
    Stopped,
}

pub struct ExportView {
    lib: Arc<OpenLibrary>,
    /// (folder name, title) of each gallery to export, in order.
    pub galleries: Vec<(String, String)>,
    pub rows: Vec<RowState>,
    pub format: Format,
    /// Write tags, ratings, notes and sources as XMP files beside a folder's pictures (on by default; Folder only).
    pub sidecars: bool,
    /// The library is encrypted: the warning shows and **Export anyway** starts it.
    pub encrypted: bool,
    pub dest: Option<PathBuf>,
    /// A plugin's exporter instead of Folder, ZIP or CBZ.
    pub plugin: Option<PluginExport>,
    progress: Option<Arc<Progress>>,
    poll: Option<Task<()>>,
    /// Held while one gallery's export runs: a quit stops it and waits on this, so the `.part` the stop removes is
    /// gone before the process ends.
    running_one: Arc<std::sync::Mutex<()>>,
    /// The dialog has the keyboard while it shows, so Esc closes it and a key meant for the grid under it doesn't
    /// act (`export_dialog_takes_esc`). Taken on its first frame.
    focus: Option<FocusHandle>,
}

impl EventEmitter<ExportClosed> for ExportView {}
impl EventEmitter<PluginExportStart> for ExportView {}

impl Drop for ExportView {
    /// A lock or close lets the dialog go: a running export stops (and removes its `.part`).
    fn drop(&mut self) {
        if let Some(p) = &self.progress {
            p.stop.store(true, Ordering::SeqCst);
        }
    }
}

impl ExportView {
    pub fn new(lib: Arc<OpenLibrary>, galleries: Vec<(String, String)>, encrypted: bool) -> Self {
        ExportView {
            lib,
            rows: vec![RowState::Waiting; galleries.len()],
            galleries,
            format: Format::Folder,
            sidecars: true,
            encrypted,
            dest: None,
            plugin: None,
            progress: None,
            poll: None,
            running_one: Arc::default(),
            focus: None,
        }
    }

    /// For a quit: stops a running export; waiting on the lock returned lets its `.part` be removed first.
    #[must_use]
    pub fn stop_for_quit(&self) -> Arc<std::sync::Mutex<()>> {
        self.stop();
        self.running_one.clone()
    }

    #[must_use]
    pub fn running(&self) -> bool {
        self.progress.is_some()
    }

    /// **Choose where…**: the folder picker; a plain library starts at once, an encrypted one waits for **Export
    /// anyway**.
    pub fn choose(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Export here".into()),
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            if let Ok(Ok(Some(mut paths))) = picked.await
                && let Some(dir) = paths.pop()
            {
                let _ = this.update(cx, |v, cx| {
                    v.dest = Some(dir);
                    if !v.encrypted {
                        v.start(cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Exports the galleries one after another into `dest`.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        let Some(dest) = self.dest.clone() else { return };
        if self.running() {
            return;
        }
        if let Some(exporter) = self.plugin.clone() {
            // plain copies never land among the library's sealed files (the host refuses it too)
            if self.lib.holds(&dest) {
                self.rows = vec![RowState::Failed(mezzotint_core::export::INSIDE_LIBRARY.into()); self.galleries.len()];
                cx.notify();
                return;
            }
            cx.emit(PluginExportStart {
                exporter,
                galleries: self.galleries.iter().map(|g| g.0.clone()).collect(),
                dest,
            });
            return;
        }
        let progress = Arc::new(Progress::default());
        self.progress = Some(progress.clone());
        self.rows = vec![RowState::Waiting; self.galleries.len()];
        let running_one = self.running_one.clone();
        let (lib, format, sidecars, names) = (
            self.lib.clone(),
            self.format,
            self.sidecars,
            self.galleries.iter().map(|g| g.0.clone()).collect::<Vec<_>>(),
        );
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
            for (i, name) in names.into_iter().enumerate() {
                if progress.stop.load(Ordering::SeqCst) {
                    let _ = this.update(cx, |v, _| v.rows[i] = RowState::Stopped);
                    continue;
                }
                if this
                    .update(cx, |v, cx| {
                        v.rows[i] = RowState::Running;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
                progress.done.store(0, Ordering::SeqCst);
                let (lib, dest, p, one) = (lib.clone(), dest.clone(), progress.clone(), running_one.clone());
                let got = cx
                    .background_spawn(async move {
                        let _held = one.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        lib.export(&name, &dest, format, sidecars, &p)
                    })
                    .await;
                let stopped = progress.stop.load(Ordering::SeqCst);
                let _ = this.update(cx, |v, _| {
                    v.rows[i] = match got {
                        Ok(path) => RowState::Done(path),
                        Err(_) if stopped => RowState::Stopped,
                        Err(e) => RowState::Failed(e.to_string()),
                    };
                });
            }
            let _ = this.update(cx, |v, cx| {
                v.progress = None;
                v.poll = None;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn stop(&self) {
        if let Some(p) = &self.progress {
            p.stop.store(true, Ordering::SeqCst);
        }
    }

    fn row(&self, i: usize, cx: &Context<Self>) -> AnyElement {
        let state = match &self.rows[i] {
            RowState::Waiting => String::new(),
            RowState::Running => self.progress.as_ref().map_or_else(String::new, |p| {
                format!(
                    "{} of {}",
                    p.done.load(Ordering::SeqCst),
                    p.total.load(Ordering::SeqCst)
                )
            }),
            RowState::Done(path) => format!(
                "Saved as {}",
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ),
            RowState::Failed(why) => format!("Couldn't export: {why}"),
            RowState::Stopped => "Stopped".into(),
        };
        chrome::list_row(("export-row", i), cx)
            .child(div().min_w_0().truncate().child(self.galleries[i].1.clone()))
            .child(chrome::meta(state, cx))
            .into_any_element()
    }
}

impl Render for ExportView {
    #[allow(clippy::too_many_lines)] // one element per line of the dialog, top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus.get_or_insert_with(|| {
            let focus = cx.focus_handle();
            let take = focus.clone();
            window.defer(cx, move |window, cx| take.focus(window, cx));
            focus
        });
        let focus = focus.clone();
        let theme = cx.theme();
        let running = self.running();
        let choices = [
            ("export-folder", "Folder", Format::Folder),
            ("export-zip", "ZIP", Format::Zip),
            ("export-cbz", "CBZ", Format::Cbz),
        ];
        let format = div()
            .id("export-format")
            .flex()
            .gap_2()
            .children(choices.map(|(id, label, f)| {
                chrome::button(id, crate::qa::Kind::Toggle)
                    .label(label)
                    .outline()
                    .selected(self.format == f)
                    .disabled(running)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.format = f;
                        cx.notify();
                    }))
            }));
        let n = self.galleries.len();
        let title = if n == 1 {
            "Export a gallery".to_string()
        } else {
            format!("Export {n} galleries")
        };
        let mut body: Vec<AnyElement> = vec![chrome::section_title(title).into_any_element()];
        if let Some(p) = &self.plugin {
            body.push(chrome::meta(
                format!(
                    "{} writes its files into the folder you choose, and nowhere else.",
                    p.label
                ),
                cx,
            ));
        } else {
            body.push(chrome::meta(
                "The pictures are copied as plain files named by their place (0001.jpg, 0002.jpg…), as a folder, a \
                 ZIP, or a CBZ that comic readers open.",
                cx,
            ));
            body.push(div().child(format).into_any_element());
            if self.format == Format::Folder {
                crate::qa::note(&"export-sidecars".into(), crate::qa::Kind::Toggle, None);
                body.push(
                    Checkbox::new("export-sidecars")
                        .checked(self.sidecars)
                        .label("Write tags, ratings, notes and sources as XMP files")
                        .disabled(running)
                        .on_click(cx.listener(|v, on: &bool, _, cx| {
                            v.sidecars = *on;
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }
        // the galleries scroll in a list of their own: a big library's 500 rows put Close 26,000 px down, out of the
        // window (found by the soak, M29)
        body.push(
            div()
                .id("export-rows")
                .flex()
                .flex_col()
                .gap_3()
                .max_h(rems(16.))
                .overflow_y_scroll()
                .children((0..n).map(|i| self.row(i, cx)))
                .into_any_element(),
        );
        if let Some(dest) = &self.dest {
            body.push(chrome::path_box(SharedString::from(dest.display().to_string()), cx));
        }
        if self.encrypted {
            let sidecars = self.sidecars && self.format == Format::Folder && self.plugin.is_none();
            body.push(
                div()
                    .id("export-warning")
                    .test_support()
                    .flex()
                    .flex_col()
                    .text_color(theme.danger)
                    .child(chrome::text(WARNING))
                    .when(sidecars, |d| d.child(chrome::text(WARNING_SIDECARS)))
                    .into_any_element(),
            );
        }
        let mut buttons = vec![
            chrome::button("export-choose", crate::qa::Kind::Button)
                .label("Choose where…")
                .outline()
                .disabled(running)
                .on_click(cx.listener(|v, _, _, cx| v.choose(cx))),
        ];
        if self.encrypted {
            buttons.push(
                chrome::button("export-confirm", crate::qa::Kind::Button)
                    .label("Export anyway")
                    .danger()
                    .disabled(running || self.dest.is_none())
                    .on_click(cx.listener(|v, _, _, cx| v.start(cx))),
            );
        }
        buttons.push(if running {
            chrome::button("export-stop", crate::qa::Kind::Button)
                .label("Stop")
                .ghost()
                .on_click(cx.listener(|v, _, _, cx| {
                    v.stop();
                    cx.notify();
                }))
        } else {
            chrome::button("export-close", crate::qa::Kind::Button)
                .label("Close")
                .ghost()
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ExportClosed)))
        });
        body.push(chrome::button_row(buttons));
        div()
            .id("export-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .flex()
            .items_start()
            .justify_center()
            .pt(rems(6.))
            .child(
                div()
                    .id("export-dialog")
                    .test_support()
                    .track_focus(&focus)
                    // Esc is Close (a running export goes on: Stop is its own button)
                    .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            if !v.running() {
                                cx.emit(ExportClosed);
                            }
                        }
                    }))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(rems(32.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_6()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background)
                    .children(body),
            )
    }
}

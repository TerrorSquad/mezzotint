//! Plugins in the window's menus (ADR 0023, M24): the `plugins.actions` slot of the right-click menus and the
//! palette, expanded to each on plugin's actions once `ui.menu` is granted; **Import from** and **Export to**, the
//! built-in "A folder…" beside each on importer (with `library.write`) and exporter (with `files.export`,
//! `pictures.read` and `library.read`); and a run under way, which the banner shows with **Stop**. What the plugins
//! offer is read off the UI thread (`PluginHost::offered`) and kept here as a GPUI global, let go with the library.

use std::sync::Arc;

use gpui_kit::{Action, App, AppContext as _, AsyncApp, Global, Task};
use stillroom_plugins::Permission;
use stillroom_plugins::host::Offered;
use stillroom_plugins::host::PluginHost;
use stillroom_plugins::manifest::AppliesTo;

/// Runs one plugin action on what the menu was opened on (the picked tiles, or the picture the viewer shows).
#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = plugins, no_json)]
pub struct RunPluginAction {
    pub plugin: String,
    pub action: String,
}

/// What the open library's on plugins offer; empty with no library, before the first read, and after a lock.
#[derive(Default, Clone)]
pub struct Offers(pub Arc<Vec<Offered>>);

impl Global for Offers {}

/// Reads what `host`'s plugins offer, off the UI thread, and keeps it for the menus.
pub fn refresh(host: Arc<PluginHost>, cx: &mut App) {
    cx.spawn(async move |cx: &mut AsyncApp| {
        let got = cx.background_spawn(async move { host.offered() }).await;
        // a list that won't read offers nothing (the Plugins screen says why)
        let offers = Offers(Arc::new(got.unwrap_or_default()));
        cx.update(|cx| cx.set_global(offers));
    })
    .detach();
}

/// The offers now (none before any were read).
#[must_use]
pub fn offers(cx: &App) -> Arc<Vec<Offered>> {
    cx.try_global::<Offers>().map_or_default(|o| Arc::clone(&o.0))
}

/// One plugin row of a menu or the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub plugin: String,
    pub id: String,
    /// The label in a menu: the plugin's own words.
    pub label: String,
    /// In the palette: "*Plugin name*: *label*".
    pub palette: String,
}

fn item(o: &Offered, id: &str, label: &str) -> Item {
    Item {
        plugin: o.plugin.clone(),
        id: id.to_owned(),
        label: label.to_owned(),
        palette: format!("{}: {label}", o.manifest.name),
    }
}

/// The actions the slot expands to for `on` (pictures or galleries): only plugins granted `ui.menu`.
#[must_use]
pub fn actions(offers: &[Offered], on: AppliesTo) -> Vec<Item> {
    offers
        .iter()
        .filter(|o| o.granted.contains(&Permission::UiMenu))
        .flat_map(|o| {
            o.manifest
                .actions
                .iter()
                .filter(move |a| a.applies_to == on)
                .map(move |a| item(o, &a.id, &a.label))
        })
        .collect()
}

/// The importers **Import from** lists after "A folder…": plugins granted `library.write`.
#[must_use]
pub fn importers(offers: &[Offered]) -> Vec<Item> {
    offers
        .iter()
        .filter(|o| o.granted.contains(&Permission::LibraryWrite))
        .flat_map(|o| o.manifest.importers.iter().map(move |e| item(o, &e.id, &e.label)))
        .collect()
}

/// The exporters **Export to** lists after "A folder…": plugins granted all three permissions an export needs.
#[must_use]
pub fn exporters(offers: &[Offered]) -> Vec<Item> {
    const NEEDS: [Permission; 3] = [
        Permission::FilesExport,
        Permission::PicturesRead,
        Permission::LibraryRead,
    ];
    offers
        .iter()
        .filter(|o| NEEDS.iter().all(|p| o.granted.contains(p)))
        .flat_map(|o| o.manifest.exporters.iter().map(move |e| item(o, &e.id, &e.label)))
        .collect()
}

/// Which plugin actions a menu of registry ids takes: the galleries grid's (it has `galleries.*` rows) takes those
/// that apply to galleries, the picture grid's and the viewer's those that apply to pictures.
#[must_use]
pub fn slot_applies_to(ids: &[&str]) -> AppliesTo {
    if ids.iter().any(|id| id.starts_with("galleries.")) {
        AppliesTo::Galleries
    } else {
        AppliesTo::Pictures
    }
}

/// The menu rows the `plugins.actions` slot stands for in a menu of `ids`.
#[must_use]
pub fn slot_rows(ids: &[&str], cx: &App) -> Vec<(String, Box<dyn Action>)> {
    actions(&offers(cx), slot_applies_to(ids))
        .into_iter()
        .map(|i| {
            let a: Box<dyn Action> = Box::new(RunPluginAction {
                plugin: i.plugin,
                action: i.id,
            });
            (i.label, a)
        })
        .collect()
}

/// The palette's plugin rows: every on plugin's actions with `ui.menu` granted, as "Plugin name: label".
#[must_use]
pub fn palette_entries(cx: &App) -> Vec<crate::palette::Entry> {
    let offers = offers(cx);
    [AppliesTo::Pictures, AppliesTo::Galleries]
        .into_iter()
        .flat_map(|on| actions(&offers, on))
        .map(|i| crate::palette::Entry::Plugin {
            plugin: i.plugin,
            action: i.id,
            text: i.palette,
        })
        .collect()
}

/// **Import from** or **Export to**: the chooser that shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choosing {
    Import,
    Export,
}

/// A plugin call under way: the banner names it, with **Stop**. Dropping it drops the wait for its result, so a stop
/// leaves nothing to apply.
pub struct PluginRun {
    pub label: String,
    /// 0 for the owner's own click; one more than the event for a rule's plugin action (ADR 0025): a gallery the run
    /// makes reaches the rules at this depth.
    pub depth: u8,
    pub task: Task<()>,
}

/// **Import from** / **Export to**: "A folder…" (the built-in Import screen, or Export dialog) and each plugin's
/// importer or exporter, by its plugin's name; Cancel. A row closes the chooser and goes on.
pub fn chooser(
    kind: Choosing,
    focus: &gpui_kit::FocusHandle,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::Context<crate::app::StillroomApp>,
) -> gpui_kit::AnyElement {
    use crate::chrome;
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::{
        InteractiveElement as _, IntoElement as _, MouseButton, ParentElement as _, StatefulInteractiveElement as _,
        Styled as _, TestSupportExt as _, div, rems,
    };
    let offers = offers(cx);
    let (title, id, items) = match kind {
        Choosing::Import => ("Import from", "import-from", importers(&offers)),
        Choosing::Export => ("Export to", "export-to", exporters(&offers)),
    };
    let folder = chrome::pressable_row(format!("{id}-folder"), "A folder…", window, cx)
        .child(chrome::text("A folder…"))
        .on_click(cx.listener(move |app, _, _, cx| {
            app.choosing = None;
            match kind {
                Choosing::Import => app.go(crate::app::Screen::Import, cx),
                Choosing::Export => app.run_exporter(None, cx),
            }
            cx.notify();
        }))
        .into_any_element();
    let rows: Vec<_> = items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            chrome::pressable_row((id, i), item.palette.clone(), window, cx)
                .child(chrome::text(item.palette.clone()))
                .on_click(cx.listener(move |app, _, _, cx| match kind {
                    Choosing::Import => app.run_importer(item.plugin.clone(), item.id.clone(), cx),
                    Choosing::Export => app.run_exporter(Some((item.plugin.clone(), item.id.clone())), cx),
                }))
                .into_any_element()
        })
        .collect();
    let list = chrome::boxed_list(None, std::iter::once(folder).chain(rows), cx);
    let cancel = Button::new(format!("{id}-cancel"))
        .label("Cancel")
        .ghost()
        .on_click(cx.listener(|app, _, _, cx| {
            app.choosing = None;
            cx.notify();
        }));
    let theme = cx.theme();
    div()
        .id("chooser-backdrop")
        .absolute()
        .size_full()
        .occlude()
        .flex()
        .items_start()
        .justify_center()
        .pt(rems(6.))
        .child(
            div()
                .id(id)
                .test_support()
                .track_focus(focus)
                // Esc is Cancel, as on every other overlay
                .on_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        app.choosing = None;
                        cx.notify();
                    }
                }))
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .w(rems(28.))
                .max_w_full()
                .flex()
                .flex_col()
                .gap_3()
                .p_6()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .child(chrome::section_title(title, cx))
                .child(list)
                .child(chrome::button_row([cancel])),
        )
        .into_any_element()
}

//! The ☰ menu (ADR 0028): on every system but macOS, a **Menu** button first in the sidebar's foot (and F10,
//! `app.menu`) opens a popup with one submenu per `actions::MENU_BAR` entry, so Linux gets every command a Mac has in
//! its menu bar. The rows are `actions::menu_checked`'s: the same labels and keys, the same separators, greyed where
//! nothing on screen handles them now and checked for the switches that are on. A command added to `MENU_BAR` reaches
//! both systems by that one row. On macOS the menu bar exists, so the button isn't drawn and `app.menu` has no
//! handler (the palette leaves it out). gpui-kit's `AppMenuBar` isn't used: a row of height on every screen, not
//! GNOME's pattern, and its items wouldn't pass through `qa::note`.

use crate::actions::{self, MENU_BAR};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Selectable as _, Sizable as _};
use gpui_kit::{App, ElementId, Entity, FocusHandle, OperatingSystem, Subscription, Window};
use std::rc::Rc;

/// The registry id the button and F10 run.
pub const ACTION: &str = "app.menu";

/// The button's element id (and its Show me anchor's).
pub const BUTTON: &str = "app-menu";

/// Whether a system gets the ☰ button: every one but macOS, which has its menu bar.
#[must_use]
pub fn shown_on(os: OperatingSystem) -> bool {
    os != OperatingSystem::Mac
}

/// Whether this window draws the ☰ button and handles `app.menu`: the system's answer, or the tests' knob
/// (`QaKnobs::menu_button`), so a Mac runs Linux's menu in tests.
#[must_use]
#[cfg_attr(not(feature = "test-support"), allow(unused_variables))]
pub fn shown(cx: &App) -> bool {
    #[cfg(feature = "test-support")]
    if let Some(on) = cx.try_global::<crate::thumbs::QaKnobs>().and_then(|k| k.menu_button) {
        return on;
    }
    shown_on(if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    })
}

/// Whether the window draws its own title bar, with the ☰ button at its start and the window's buttons at its end,
/// as Zed does: on Linux when the desktop lets the window decorate itself. Where the window manager draws its own bar
/// (X11 without a compositor, a Wayland compositor that keeps server-side decorations) the ☰ stays in the sidebar's
/// foot, and on macOS the bars are the title bar (`chrome::UNIFIED`).
#[must_use]
#[cfg_attr(not(feature = "test-support"), allow(unused_variables))]
pub fn title_bar(window: &Window, cx: &App) -> bool {
    #[cfg(feature = "test-support")]
    if let Some(on) = cx.try_global::<crate::thumbs::QaKnobs>().and_then(|k| k.title_bar) {
        return on;
    }
    cfg!(target_os = "linux") && matches!(window.window_decorations(), gpui_kit::Decorations::Client { .. })
}

/// The menu while it is open.
pub struct Open {
    pub menu: Entity<PopupMenu>,
    /// What had the keyboard when it opened: the rows run there, and closing it with F10 again goes back there.
    pub target: FocusHandle,
    /// Where Esc hands the keyboard: the button, when the menu opened from it (with F10, Esc leaves it where it was).
    pub back: Option<FocusHandle>,
    /// Esc closed it (rather than a row or a click elsewhere).
    pub escaped: bool,
    /// Its dismissal's watch, dropped with it.
    pub dismissed: Subscription,
}

/// The menu for what has the keyboard now (`target`): one submenu per `MENU_BAR` entry, in order. A row is greyed
/// when nothing on screen handles its action now (read here, before the menu takes the keyboard), and checked when
/// `checked` names it (the switches that are on, as the menu bar shows them).
pub fn build(target: &FocusHandle, checked: Vec<&'static str>, window: &mut Window, cx: &mut App) -> Entity<PopupMenu> {
    let enabled: Rc<Vec<&'static str>> = Rc::new(actions::available(window, cx).iter().map(|d| d.id).collect());
    let checked = Rc::new(checked);
    let target = target.clone();
    PopupMenu::build(window, cx, move |menu, window, cx| {
        let mut menu = menu.action_context(target.clone());
        for (name, ids) in MENU_BAR {
            let (target, enabled, checked) = (target.clone(), enabled.clone(), checked.clone());
            menu = menu.submenu(*name, window, cx, move |m, _, cx| {
                actions::menu_checked(
                    m,
                    ids,
                    &target,
                    |id| enabled.contains(&id),
                    |id| checked.contains(&id),
                    cx,
                )
            });
        }
        // the menu's own rows are the submenus (each submenu noted its rows as it was built, the last one kept)
        crate::qa::note_menu(&MENU_BAR.iter().map(|(name, _)| (*name, None)).collect::<Vec<_>>());
        menu
    })
}

/// The ☰ button, its tooltip and accessible name the registry's label, its keyboard `focus` (Esc comes back to it).
/// `side`: drawn that square at the sidebar's foot (`chrome::foot_icon`); a toolbar's small button otherwise.
#[must_use]
pub fn button(open: bool, focus: &FocusHandle, side: Option<gpui_kit::Pixels>) -> Button {
    let id = ElementId::from(BUTTON);
    crate::qa::note(&id, crate::qa::Kind::Menu, Some(ACTION));
    let def = actions::find(ACTION).expect("a registry id");
    let button = Button::new(id)
        .ghost()
        .compact()
        .selected(open)
        .track_focus(focus)
        .tooltip_with_action(def.label, &*(def.make)(), def.context)
        .accessibility_label(def.label);
    match side {
        Some(side) => crate::chrome::foot_icon(button, gpui_kit::assets::IconName::Menu, side),
        None => button.small().icon(gpui_kit::assets::IconName::Menu),
    }
}

#[cfg(test)]
mod tests {
    use super::shown_on;
    use gpui_kit::OperatingSystem;

    #[test]
    fn not_on_a_mac() {
        assert!(!shown_on(OperatingSystem::Mac));
        assert!(shown_on(OperatingSystem::Linux));
        assert!(shown_on(OperatingSystem::Windows));
    }
}

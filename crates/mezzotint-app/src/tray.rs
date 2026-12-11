//! The tray (Linux) and menu-bar (macOS) icon: a menu made from counts and flags only (`TrayState` can't hold a
//! name), and two small backends that show it. Linux: a `StatusNotifierItem` with its D-Bus menu (`ksni`, pure Rust
//! over the session bus, on a thread of its own). macOS: an `NSStatusItem` (`tray-icon`), made and changed on the
//! main thread. Both only send `Command`s down a channel; the window applies them (`app::follow_tray`).
//!
//! The title and tooltip are always `TITLE`. Under quick-hide's cover, and with no library open (locked or not),
//! the menu has no status line, so no count shows.

/// The tray's title and tooltip, always: the window's title.
pub const TITLE: &str = crate::privacy::TITLE;

/// What the tray shows, from the app: counts and flags only, so nothing here can carry a gallery's name, an address
/// or a site.
// the flags are independent states of the app
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrayState {
    pub library_open: bool,
    pub encrypted: bool,
    pub locked: bool,
    pub covered: bool,
    pub window_open: bool,
    pub running: usize,
    pub waiting: usize,
    pub paused_all: bool,
    pub plain_icon: bool,
}

/// One row of the tray's menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Open,
    /// What is downloading, greyed out (not a button).
    Status(String),
    /// Pause everything, a check: on while paused.
    PauseAll(bool),
    QuickHide,
    Lock,
    Quit,
    Separator,
}

impl Entry {
    /// The row's text: one of a fixed set of sentences (the status line's with numbers in it).
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Entry::Open => "Open Mezzotint".into(),
            Entry::Status(text) => text.clone(),
            Entry::PauseAll(_) => "Pause everything".into(),
            Entry::QuickHide => "Quick-hide".into(),
            Entry::Lock => "Lock".into(),
            Entry::Quit => "Quit".into(),
            Entry::Separator => String::new(),
        }
    }

    /// Whether the row can be clicked: all but the status line (and separators).
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.command().is_some()
    }

    /// What a click on the row asks of the window.
    #[must_use]
    pub fn command(&self) -> Option<Command> {
        match self {
            Entry::Open => Some(Command::Open),
            Entry::PauseAll(on) => Some(Command::PauseAll(!on)),
            Entry::QuickHide => Some(Command::QuickHide),
            Entry::Lock => Some(Command::Lock),
            Entry::Quit => Some(Command::Quit),
            Entry::Status(_) | Entry::Separator => None,
        }
    }
}

/// The status line: "Everything paused", what runs and waits, or "Nothing downloading".
fn status(s: &TrayState) -> String {
    match (s.paused_all, s.running, s.waiting) {
        (true, ..) => crate::app::PAUSED_LABEL.into(),
        (false, 0, 0) => "Nothing downloading".into(),
        (false, 0, w) => format!("{w} waiting"),
        (false, r, 0) => format!("Downloading {r}"),
        (false, r, w) => format!("Downloading {r} · {w} waiting"),
    }
}

/// The menu for `s`: Open, the status and Pause everything, Quick-hide and Lock where they apply, Quit. Under the
/// cover only Open, Lock and Quit; with no library open (Key needed, locked) only Open and Quit.
#[must_use]
pub fn menu(s: &TrayState) -> Vec<Entry> {
    let groups = if !s.library_open {
        vec![vec![Entry::Open], vec![Entry::Quit]]
    } else if s.covered {
        vec![
            vec![Entry::Open],
            s.encrypted.then_some(Entry::Lock).into_iter().collect(),
            vec![Entry::Quit],
        ]
    } else {
        vec![
            vec![Entry::Open],
            vec![Entry::Status(status(s)), Entry::PauseAll(s.paused_all)],
            [
                s.window_open.then_some(Entry::QuickHide),
                s.encrypted.then_some(Entry::Lock),
            ]
            .into_iter()
            .flatten()
            .collect(),
            vec![Entry::Quit],
        ]
    };
    let mut out = Vec::new();
    for group in groups.into_iter().filter(|g| !g.is_empty()) {
        if !out.is_empty() {
            out.push(Entry::Separator);
        }
        out.extend(group);
    }
    out
}

/// What a click in the tray asks the window to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Bring the window to the front (the cover, if up, stays up).
    Open,
    /// Pause everything on or off.
    PauseAll(bool),
    /// Raise quick-hide's cover (never lowers it).
    QuickHide,
    Lock,
    Quit,
}

/// The tray glyph's icon name, as `--install-desktop` puts it in hicolor's symbolic apps (a panel recolours it).
#[must_use]
pub fn icon_name(plain: bool) -> &'static str {
    if plain {
        "mezzotint-tray-plain-symbolic"
    } else {
        "mezzotint-tray-symbolic"
    }
}

/// The glyph's PNGs at the tray's sizes (`make_icon`).
fn pngs(plain: bool) -> [&'static [u8]; 4] {
    if plain {
        [
            include_bytes!("../assets/tray-plain-16.png"),
            include_bytes!("../assets/tray-plain-22.png"),
            include_bytes!("../assets/tray-plain-24.png"),
            include_bytes!("../assets/tray-plain-44.png"),
        ]
    } else {
        [
            include_bytes!("../assets/tray-16.png"),
            include_bytes!("../assets/tray-22.png"),
            include_bytes!("../assets/tray-24.png"),
            include_bytes!("../assets/tray-44.png"),
        ]
    }
}

/// The tray while it shows. Dropping it leaves the icon until the process ends.
///
/// Showing a new state never waits: on Linux the ksni handle lives on a thread of its own, which takes the newest
/// state sent (`Out::Thread`), so a panel that is slow or hung can't hold up the window (quick-hide's cover paints
/// whatever the bus does). macOS changes its `NSStatusItem` on the main thread, which doesn't wait on anyone.
pub struct Tray {
    /// The menu and icon last sent, so a state whose menu is unchanged (new counts under the cover) sends nothing.
    sent: std::cell::RefCell<(Vec<Entry>, bool)>,
    /// Whether a panel shows the item now: 0 not known yet, 1 shown, 2 no panel (`shown`).
    shown: std::sync::Arc<std::sync::atomic::AtomicU8>,
    out: Out,
}

enum Out {
    /// A thread of its own applies the newest state sent (Linux's ksni handle; a test's receiver).
    Thread(std::sync::mpsc::Sender<TrayState>),
    #[cfg(target_os = "macos")]
    Menu(tray_icon::TrayIcon),
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // only Linux starts not knowing
const UNKNOWN: u8 = 0;
const SHOWN: u8 = 1;
const NO_PANEL: u8 = 2;

/// Starts the platform's tray showing `state`; its clicks arrive on `tx`. Returns at once: on Linux the item is
/// made on its own thread, and shows whenever a panel's `StatusNotifierWatcher` is (or later comes) on the bus, so a
/// Mezzotint started at login before the panel still gets its icon. None on other platforms (and on macOS when the
/// status item can't be made).
#[must_use]
pub fn start(state: &TrayState, tx: async_channel::Sender<Command>) -> Option<Tray> {
    #[cfg(target_os = "linux")]
    {
        let (out, rx) = std::sync::mpsc::channel();
        let tray = Tray::new(state, UNKNOWN, Out::Thread(out));
        let (first, shown) = (state.clone(), tray.shown.clone());
        std::thread::Builder::new()
            .name("mezzotint-tray".into())
            .spawn(move || linux::run(first, tx, &shown, &rx))
            .ok()?;
        Some(tray)
    }
    #[cfg(target_os = "macos")]
    {
        let item = macos::start(state, tx)?;
        Some(Tray::new(state, SHOWN, Out::Menu(item)))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (state, tx);
        None
    }
}

impl Tray {
    fn new(state: &TrayState, shown: u8, out: Out) -> Self {
        Tray {
            sent: std::cell::RefCell::new((menu(state), state.plain_icon)),
            shown: std::sync::Arc::new(std::sync::atomic::AtomicU8::new(shown)),
            out,
        }
    }

    /// A tray whose states go to the returned receiver, nothing shown anywhere: what the window sends, for tests.
    #[doc(hidden)]
    #[must_use]
    pub fn to_channel(state: &TrayState, shown: bool) -> (Tray, std::sync::mpsc::Receiver<TrayState>) {
        let (out, rx) = std::sync::mpsc::channel();
        let tray = Tray::new(state, if shown { SHOWN } else { NO_PANEL }, Out::Thread(out));
        (tray, rx)
    }

    /// Whether a panel shows it now: closing the window keeps Mezzotint running only then (`background`).
    #[must_use]
    pub fn shown(&self) -> bool {
        self.shown.load(std::sync::atomic::Ordering::Relaxed) == SHOWN
    }

    /// Shows `state`, without waiting: a no-op when its menu and icon are what shows already.
    pub fn update(&self, state: &TrayState) {
        let now = (menu(state), state.plain_icon);
        if *self.sent.borrow() == now {
            return;
        }
        self.sent.replace(now);
        match &self.out {
            Out::Thread(tx) => {
                let _ = tx.send(state.clone());
            }
            #[cfg(target_os = "macos")]
            Out::Menu(item) => macos::update(item, state),
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{Command, Entry, NO_PANEL, SHOWN, TITLE, TrayState, UNKNOWN, icon_name, menu, pngs};
    use ksni::blocking::TrayMethods as _;
    use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Arc, mpsc};

    /// The item ksni serves: the state to show, where clicks go, and whether a panel's watcher has it.
    pub struct Item {
        pub state: TrayState,
        tx: async_channel::Sender<Command>,
        shown: Arc<AtomicU8>,
    }

    /// The tray thread: makes the item (no watcher yet is fine: it registers when one comes), then shows each newest
    /// state sent until the `Tray` goes. Only this thread ever waits on ksni or the bus.
    pub fn run(
        state: TrayState,
        tx: async_channel::Sender<Command>,
        shown: &Arc<AtomicU8>,
        rx: &mpsc::Receiver<TrayState>,
    ) {
        let item = Item {
            state,
            tx,
            shown: shown.clone(),
        };
        let Ok(handle) = item.assume_sni_available(true).spawn() else {
            // no session bus at all
            shown.store(NO_PANEL, Ordering::Relaxed);
            return;
        };
        // registered, unless the watcher said it was missing meanwhile (`watcher_offline`)
        let _ = shown.compare_exchange(UNKNOWN, SHOWN, Ordering::Relaxed, Ordering::Relaxed);
        while let Ok(mut state) = rx.recv() {
            // only the newest matters
            while let Ok(newer) = rx.try_recv() {
                state = newer;
            }
            handle.update(move |item| item.state = state);
        }
    }

    /// A row's click: its command down the channel (an unbounded one never blocks the bus thread).
    fn sends(command: Command) -> Box<dyn Fn(&mut Item) + Send> {
        Box::new(move |item: &mut Item| {
            let _ = item.tx.try_send(command);
        })
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "mezzotint".into()
        }

        fn title(&self) -> String {
            TITLE.into()
        }

        fn tool_tip(&self) -> ksni::ToolTip {
            ksni::ToolTip {
                title: TITLE.into(),
                ..ksni::ToolTip::default()
            }
        }

        fn icon_name(&self) -> String {
            icon_name(self.state.plain_icon).into()
        }

        /// For a panel without the installed icon: the glyph in mid grey, which reads on a light panel and a dark
        /// one alike (black, the template's colour, would vanish on a dark one).
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            pngs(self.state.plain_icon)
                .iter()
                .filter_map(|png| image::load_from_memory(png).ok())
                .map(|img| {
                    let rgba = img.into_rgba8();
                    let (w, h) = rgba.dimensions();
                    let data = rgba.pixels().flat_map(|p| [p.0[3], 0x88, 0x88, 0x88]).collect();
                    ksni::Icon {
                        width: i32::try_from(w).unwrap_or(0),
                        height: i32::try_from(h).unwrap_or(0),
                        data,
                    }
                })
                .collect()
        }

        /// A panel's watcher came (back): the item registers with it and shows.
        fn watcher_online(&self) {
            self.shown.store(SHOWN, Ordering::Relaxed);
        }

        /// No watcher (none yet at login, or the panel went): nothing shows until one comes; the item stays ready.
        fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
            self.shown.store(NO_PANEL, Ordering::Relaxed);
            true
        }

        /// A click on the icon itself opens the window.
        fn activate(&mut self, _x: i32, _y: i32) {
            let _ = self.tx.try_send(Command::Open);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            menu(&self.state)
                .into_iter()
                .map(|e| match (&e, e.command()) {
                    (Entry::Separator, _) => MenuItem::Separator,
                    (Entry::PauseAll(on), Some(c)) => CheckmarkItem {
                        label: e.label(),
                        checked: *on,
                        activate: sends(c),
                        ..CheckmarkItem::default()
                    }
                    .into(),
                    (_, Some(c)) => StandardItem {
                        label: e.label(),
                        activate: sends(c),
                        ..StandardItem::default()
                    }
                    .into(),
                    (_, None) => StandardItem {
                        label: e.label(),
                        enabled: false,
                        ..StandardItem::default()
                    }
                    .into(),
                })
                .collect()
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{Command, Entry, TITLE, TrayState, menu, pngs};
    use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    /// The menu rows' ids: what a click's event names.
    const IDS: [(Command, &str); 6] = [
        (Command::Open, "open"),
        (Command::PauseAll(true), "pause"),
        (Command::PauseAll(false), "resume"),
        (Command::QuickHide, "quick-hide"),
        (Command::Lock, "lock"),
        (Command::Quit, "quit"),
    ];

    fn id(command: Command) -> &'static str {
        IDS.iter().find(|(c, _)| *c == command).map_or("", |(_, id)| id)
    }

    /// The glyph at 44 px (crisp on a Retina menu bar), as a template image: the menu bar colours it.
    fn icon(plain: bool) -> Option<Icon> {
        let rgba = image::load_from_memory(pngs(plain)[3]).ok()?.into_rgba8();
        let (w, h) = rgba.dimensions();
        Icon::from_rgba(rgba.into_raw(), w, h).ok()
    }

    fn native_menu(state: &TrayState) -> Menu {
        let out = Menu::new();
        for e in menu(state) {
            let _ = match (&e, e.command()) {
                (Entry::Separator, _) => out.append(&PredefinedMenuItem::separator()),
                (Entry::PauseAll(on), Some(c)) => {
                    out.append(&CheckMenuItem::with_id(id(c), e.label(), true, *on, None))
                }
                (_, Some(c)) => out.append(&MenuItem::with_id(id(c), e.label(), true, None)),
                (_, None) => out.append(&MenuItem::new(e.label(), false, None)),
            };
        }
        out
    }

    /// Made on the main thread (inside `app.run`); a click opens the menu, and a row's click sends its command.
    pub fn start(state: &TrayState, tx: async_channel::Sender<Command>) -> Option<TrayIcon> {
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            if let Some((c, _)) = IDS.iter().find(|(_, id)| event.id.as_ref() == *id) {
                let _ = tx.try_send(*c);
            }
        })));
        TrayIconBuilder::new()
            .with_icon_templated(icon(state.plain_icon)?)
            .with_tooltip(TITLE)
            .with_menu(Box::new(native_menu(state)))
            .with_menu_on_left_click(true)
            .build()
            .ok()
    }

    pub fn update(item: &TrayIcon, state: &TrayState) {
        item.set_menu(Some(Box::new(native_menu(state))));
        let _ = item.set_icon_templated(icon(state.plain_icon));
    }
}

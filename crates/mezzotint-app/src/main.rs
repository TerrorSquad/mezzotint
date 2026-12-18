//! The Mezzotint window. One runs per user (ADR 0005): a later launch hands its addresses to it and exits before GPUI
//! starts.

use gpui_kit::AppContext as _;
use mezzotint_app::app::{MainApp, MezzotintApp, bind_keys, follow_socket, follow_tray, show_window, start_windowless};
use mezzotint_app::assets::AppAssets;
use mezzotint_app::install;
use mezzotint_app::instance::{self, HandOff, InstanceError};
use mezzotint_app::startup::{self, DataDir};
use mezzotint_app::tray;
use mezzotint_core::native_host;
use mezzotint_core::paths::remembered_data_dir;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const USAGE: &str = "usage: mezzotint [address, mezzotint:// link or picture file]...
  --help                     show this
  --version                  print the version
  --background               start in the tray with no window (what Start at login runs); a Mezzotint already
                             running is left alone
  --install-desktop          Linux: add Mezzotint to the app menu, opening mezzotint:// links
  --uninstall-desktop        Linux: remove what --install-desktop added
  --install-app [--to DIR]   macOS: write Mezzotint.app to ~/Applications (or DIR), opening mezzotint:// links

Addresses are listed in the running Mezzotint window for a click to confirm; nothing downloads by itself.
A picture file opens in the plain viewer.";

const HUNG: &str = "Mezzotint is already running but didn't answer; close it and try again";

/// Started as `mezzotint-cli` (the release's symlink or script), this program is the command line and nothing else:
/// one program in a release, not a second copy of the library beside it.
fn main() -> std::process::ExitCode {
    let name = std::env::args_os().next().map(PathBuf::from);
    if name.as_deref().and_then(Path::file_stem).is_some_and(|n| n == CLI_NAME) {
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        return mezzotint_core::cli::main(&args);
    }
    window();
    std::process::ExitCode::SUCCESS
}

/// The name a release gives the command line: a symlink to this program, or the archive's script.
const CLI_NAME: &str = "mezzotint-cli";

fn window() {
    #[cfg(feature = "profile")]
    {
        use tracing_subscriber::{layer::SubscriberExt as _, util::SubscriberInitExt as _};
        tracing_subscriber::registry()
            .with(tracing_tracy::TracyLayer::default())
            .try_init()
            .ok();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // a browser starting the extension's host: one framed message handed over the socket, one framed answer, and
    // nothing else on stdout (it is the browser's channel); before anything else reads the arguments or prints
    if native_host::launched_by_browser(&args) {
        let dir = instance::runtime_dir(&|k: &str| std::env::var(k).ok()).ok();
        std::process::exit(native_host::serve(
            std::io::stdin().lock(),
            std::io::stdout().lock(),
            dir.as_deref(),
        ));
    }
    if args.iter().any(|a| a == "--help") {
        println!("{USAGE}");
        return;
    }
    if args == ["--version"] {
        println!("mezzotint {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if let Some(code) = install(&args) {
        std::process::exit(code);
    }
    // only on its own: Start at login runs exactly this
    let background = args == ["--background"];
    let args = if background { Vec::new() } else { args };
    // `-psn_…` (old macOS launches) and other single-dash text goes to parse_args, which counts it as ignored
    if let Some(flag) = args.iter().find(|a| a.starts_with("--")) {
        eprintln!("mezzotint: unknown option {flag}\n{USAGE}");
        std::process::exit(2);
    }
    // a picture file the file manager passed: its absolute file:// URL, since the running window has another folder
    let args = mezzotint_app::send::local_args(args);
    let dir = match instance::runtime_dir(&|k: &str| std::env::var(k).ok()) {
        Ok(dir) => Some(dir),
        Err(e) => {
            eprintln!("mezzotint: starting without handing over to a running window: {e}");
            None
        }
    };
    if let Some(dir) = &dir {
        if background {
            // quietly: an empty hand-off would bring the running window forward
            if instance::running(dir) {
                return;
            }
        } else {
            match instance::hand_off(dir, &args) {
                #[cfg(target_os = "macos")]
                HandOff::Delivered if args.is_empty() => return forward_open_urls(dir.clone()),
                HandOff::Delivered => return,
                HandOff::NoAnswer => {
                    eprintln!("{HUNG}");
                    std::process::exit(1);
                }
                HandOff::NotRunning => {}
            }
        }
    }
    run(dir, args, background);
}

/// The install flags, run without a window: what was written and what each helper did, then the exit code. None when
/// the arguments aren't an install.
fn install(args: &[String]) -> Option<i32> {
    let env = |k: &str| std::env::var(k).ok();
    let exe = || std::env::current_exe();
    let (verb, result) = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["--install-desktop"] => ("wrote", exe().and_then(|exe| install::install_desktop(&env, &exe))),
        ["--uninstall-desktop"] => ("removed", install::uninstall_desktop(&env)),
        ["--install-app"] => ("wrote", exe().and_then(|exe| install::install_app(&env, &exe, None))),
        ["--install-app", "--to", dir] => (
            "wrote",
            exe().and_then(|exe| install::install_app(&env, &exe, Some(Path::new(dir)))),
        ),
        _ => return None,
    };
    match result {
        Ok(done) => {
            for path in done.written {
                println!("{verb} {}", path.display());
            }
            for note in done.notes {
                println!("{note}");
            }
            Some(0)
        }
        Err(e) => {
            eprintln!("mezzotint: {e}");
            Some(1)
        }
    }
}

/// The one instance: the window, fed by the socket and (macOS) the OS's open-URL events through one channel.
fn run(dir: Option<PathBuf>, args: Vec<String>, background: bool) {
    // the walkthrough driver asks where controls are (tools/qa/walk.sh): test-support builds only
    #[cfg(feature = "test-support")]
    mezzotint_app::qa::socket::enable(std::env::var_os("MEZZOTINT_QA_SOCKET").is_some());
    let (tx, rx) = async_channel::unbounded::<Vec<String>>();
    let listener = dir.and_then(|dir| match instance::listen(&dir, tx.clone()) {
        Ok(l) => Some(l),
        Err(InstanceError::Running) => {
            // another launch started between our hand-off and now: hand over to it, never a second engine (at login,
            // leave it alone)
            if background || instance::hand_off(&dir, &args) == HandOff::Delivered {
                std::process::exit(0);
            }
            eprintln!("{HUNG}");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("mezzotint: later launches won't reach this window: {e}");
            None
        }
    });
    // with no socket a later launch can't reach this window, so links meant for a library another Mezzotint has open
    // are refused here rather than shown in a window that can't open it
    if listener.is_none() && !args.is_empty() && library_busy() {
        eprintln!("mezzotint: {}", instance::LIBRARY_BUSY);
        std::process::exit(1);
    }
    // the command line's own addresses are the first message
    if !args.is_empty() {
        let _ = tx.try_send(args);
    }
    // the icons: without them every icon, the checkbox tick among them, is blank
    let app = gpui_kit::application().with_assets(AppAssets);
    app.on_open_urls(move |urls| {
        let _ = tx.try_send(urls);
    });
    // macOS: a click on the Dock icon with the window closed opens it
    app.on_reopen(|cx| {
        if let Some(main) = cx.try_global::<MainApp>() {
            let app = main.0.clone();
            if let Some(opening) = show_window(&app, cx) {
                opening.detach();
            }
        }
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        bind_keys(cx);
        cx.set_menus(mezzotint_app::actions::menus(&[]));
        // closing the window doesn't end the app by itself: `MezzotintApp` quits or runs on in the tray
        cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
        // the socket lives as long as the app; dropped on quit so the socket file goes with it
        let mut listener = listener;
        cx.on_app_quit(move |_| {
            drop(listener.take());
            async {}
        })
        .detach();
        let env = Arc::new(|k: &str| std::env::var(k).ok());
        let app = cx.new(|cx| MezzotintApp::new(env, cx));
        // kept for the whole run: the window may close with Mezzotint running on
        cx.set_global(MainApp(app.clone()));
        // the tray or menu-bar icon where the desktop has one (made here: macOS wants it on the main thread, once the
        // app runs); its clicks come back through the channel
        let (clicks, clicked) = async_channel::unbounded();
        let state = app.read(cx).tray_state(cx);
        let tray = tray::start(&state, clicks);
        let has_tray = tray.is_some();
        if let Some(icon) = tray {
            app.update(cx, |app, cx| app.set_tray(icon, cx));
            follow_tray(clicked, app.clone(), cx);
        }
        if background && has_tray {
            start_windowless(app.clone(), cx);
        } else {
            // the window opens later (gpui-kit 0.13): checking `window_open` at once quit every launch
            if let Some(opening) = show_window(&app, cx) {
                cx.spawn(async move |_| {
                    if !opening.await {
                        // no display to show it on: nothing would ever show it
                        std::process::exit(1);
                    }
                })
                .detach();
            }
        }
        follow_socket(rx, app, cx);
    });
}

/// Whether the library this launch would open is held by another Mezzotint process.
fn library_busy() -> bool {
    let env = |k: &str| std::env::var(k).ok();
    match startup::data_dir(&env, remembered_data_dir(&env)) {
        DataDir::Found(dir) => instance::library_busy(&dir),
        DataDir::Ask { .. } => false,
    }
}

/// macOS: a bundle launch that finds a Mezzotint already running (one started from a terminal) and has nothing on its
/// command line may have been started for a `mezzotint://` link, which comes as an Apple Event once GPUI runs. It
/// forwards that link over the socket, with no window, and quits after the first event or 2 s.
#[cfg(target_os = "macos")]
fn forward_open_urls(dir: PathBuf) {
    let (done, finished) = async_channel::bounded::<()>(1);
    let app = gpui_kit::application();
    app.on_open_urls(move |urls| {
        let _ = instance::hand_off(&dir, &urls);
        let _ = done.try_send(());
    });
    app.run(move |cx| {
        cx.spawn(async move |cx| {
            let _ = finished.recv().await;
            cx.update(|cx| cx.quit());
        })
        .detach();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(instance::TIMEOUT).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

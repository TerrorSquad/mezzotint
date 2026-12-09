//! Installing as a desktop app: the icons fresh from their SVG, the Linux desktop entry and the macOS bundle written
//! only where they belong and undone cleanly, the install flags run without a window, and the window matched to the
//! entry.
#![allow(clippy::unwrap_used)]

#[path = "../examples/make_icon.rs"]
#[allow(dead_code)]
mod make_icon;

#[cfg(target_os = "linux")]
use mezzotint_app::install::ICON_SYMBOLIC;
use mezzotint_app::install::{self, ICNS, ICON_PNGS, ICON_SVG, TRAY_PLAIN_SVG, TRAY_SVG};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The same pixels, give or take rounding: on x86-64 (where the icons are made) the bytes are identical; another
/// CPU's float rounding may move an edge pixel by a step or two.
fn same_png(made: &[u8], committed: &[u8], what: &str) {
    if cfg!(target_arch = "x86_64") {
        assert!(
            made == committed,
            "{what} is stale: run cargo run -p mezzotint-app --example make_icon"
        );
        return;
    }
    let a = image::load_from_memory(made).unwrap().to_rgba8();
    let b = image::load_from_memory(committed).unwrap().to_rgba8();
    assert_eq!(a.dimensions(), b.dimensions(), "{what}");
    let off = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap();
    assert!(off <= 4, "{what} is stale (off by {off})");
}

/// The installed tray glyphs recolour on any panel: one filled shape each (GTK's symbolic loader fills every shape,
/// so a stroked ring would fill in) carrying Plasma's `ColorScheme-Text` class with `currentColor`.
#[test]
fn tray_glyphs_are_symbolic() {
    for svg in [TRAY_SVG, TRAY_PLAIN_SVG] {
        let text = std::str::from_utf8(svg).unwrap();
        assert!(!text.contains("stroke="), "{text}");
        assert!(!text.contains("<circle"), "{text}");
        assert!(text.contains(".ColorScheme-Text{color:#000}"), "{text}");
        assert_eq!(text.matches("<path ").count(), 1, "{text}");
        assert!(
            text.contains(r#"class="ColorScheme-Text" fill="currentColor""#),
            "{text}"
        );
    }
}

#[test]
fn icons_fresh() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let small = std::fs::read(assets.join("icon-small.svg")).unwrap();
    for size in make_icon::SIZES {
        let name = format!("icon-{size}.png");
        let svg = if size <= make_icon::SMALL_UP_TO {
            &small[..]
        } else {
            ICON_SVG
        };
        same_png(
            &make_icon::render(svg, size),
            &std::fs::read(assets.join(&name)).unwrap(),
            &name,
        );
    }
    // the tray glyph and its plain alternative (a dot in a ring), each at the tray's sizes
    for glyph in ["tray", "tray-plain"] {
        let svg = std::fs::read(assets.join(format!("{glyph}.svg"))).unwrap();
        for size in make_icon::TRAY_SIZES {
            let name = format!("{glyph}-{size}.png");
            same_png(
                &make_icon::render(&svg, size),
                &std::fs::read(assets.join(&name)).unwrap(),
                &name,
            );
        }
    }
    assert_eq!(TRAY_SVG, std::fs::read(assets.join("tray.svg")).unwrap());
    assert_eq!(TRAY_PLAIN_SVG, std::fs::read(assets.join("tray-plain.svg")).unwrap());
    // the embedded hicolor set is the committed one, every size but 1024
    let embedded: Vec<u32> = ICON_PNGS.iter().map(|&(size, _)| size).collect();
    assert_eq!(embedded, make_icon::SIZES[..9]);
    for (size, png) in ICON_PNGS {
        assert_eq!(
            png,
            std::fs::read(assets.join(format!("icon-{size}.png"))).unwrap(),
            "{size}"
        );
    }
    assert_eq!(&ICNS[..4], b"icns");
    assert_eq!(u32::from_be_bytes(ICNS[4..8].try_into().unwrap()) as usize, ICNS.len());
    let mut at = 8;
    for (kind, size) in make_icon::ICNS_CHUNKS {
        assert_eq!(&ICNS[at..at + 4], kind);
        let len = u32::from_be_bytes(ICNS[at + 4..at + 8].try_into().unwrap()) as usize;
        let png = &ICNS[at + 8..at + len];
        let decoded = image::load_from_memory(png).unwrap();
        assert_eq!(
            (decoded.width(), decoded.height()),
            (size, size),
            "{}",
            String::from_utf8_lossy(kind)
        );
        same_png(&make_icon::render(ICON_SVG, size), png, "Mezzotint.icns");
        at += len;
    }
    assert_eq!(at, ICNS.len(), "eight chunks and nothing after");
}

/// The user's folders, all inside a temporary one: what install sees, and what its helpers are handed.
fn env(home: &Path) -> impl Fn(&str) -> Option<String> {
    let home = home.to_path_buf();
    move |k: &str| match k {
        "HOME" => Some(home.display().to_string()),
        "XDG_DATA_HOME" => Some(home.join("data").display().to_string()),
        "XDG_CONFIG_HOME" => Some(home.join("config").display().to_string()),
        "XDG_CACHE_HOME" => Some(home.join("cache").display().to_string()),
        _ => None,
    }
}

/// What isn't the data folder or the helpers' own config and cache folders (KDE's `xdg-mime` rebuilds a cache).
fn outside_data(home: &Path) -> Vec<std::ffi::OsString> {
    std::fs::read_dir(home)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .filter(|n| !["data", "config", "cache"].contains(&n.to_str().unwrap()))
        .collect()
}

/// Every file under `dir` with its bytes, but the caches and handler lists the desktop's own helpers keep there.
fn ours(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else if !matches!(
                p.file_name().unwrap().to_str(),
                Some("mimeinfo.cache" | "mimeapps.list" | "defaults.list")
            ) {
                out.insert(p.strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn expected(exe: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    [
        (
            format!("applications/{}", install::desktop_name()),
            install::desktop_entry(exe).into_bytes(),
        ),
        (
            "icons/hicolor/scalable/apps/mezzotint.svg".to_owned(),
            ICON_SVG.to_vec(),
        ),
        (
            "icons/hicolor/symbolic/apps/mezzotint-symbolic.svg".to_owned(),
            ICON_SYMBOLIC.to_vec(),
        ),
        (
            "icons/hicolor/symbolic/apps/mezzotint-tray-symbolic.svg".to_owned(),
            TRAY_SVG.to_vec(),
        ),
        (
            "icons/hicolor/symbolic/apps/mezzotint-tray-plain-symbolic.svg".to_owned(),
            TRAY_PLAIN_SVG.to_vec(),
        ),
    ]
    .into_iter()
    .chain(ICON_PNGS.map(|(size, png)| (format!("icons/hicolor/{size}x{size}/apps/mezzotint.png"), png.to_vec())))
    .map(|(p, b)| (PathBuf::from(p), b))
    .collect()
}

#[cfg(target_os = "linux")]
#[test]
fn install_desktop_writes_only_these() {
    let d = tempfile::tempdir().unwrap();
    let exe = Path::new("/opt/still room/mezzotint");
    let done = install::install_desktop(&env(d.path()), exe).unwrap();
    assert_eq!(done.written.len(), 14);
    assert_eq!(done.notes.len(), 2, "{:?}", done.notes);
    let data = d.path().join("data");
    assert_eq!(ours(&data), expected(exe));
    assert!(outside_data(d.path()).is_empty(), "{:?}", outside_data(d.path()));
    install::install_desktop(&env(d.path()), exe).unwrap();
    assert_eq!(ours(&data), expected(exe), "a second run changes nothing");
}

/// The tray's glyphs go where a panel looks for the name the tray sends (`hicolor/symbolic/apps`), so the panel
/// recolours them; uninstall takes them away by name.
#[cfg(target_os = "linux")]
#[test]
fn install_writes_tray_icons() {
    let d = tempfile::tempdir().unwrap();
    install::install_desktop(&env(d.path()), Path::new("/usr/bin/mezzotint")).unwrap();
    let symbolic = d.path().join("data/icons/hicolor/symbolic/apps");
    for (name, svg) in [
        (mezzotint_app::tray::icon_name(false), TRAY_SVG),
        (mezzotint_app::tray::icon_name(true), TRAY_PLAIN_SVG),
    ] {
        assert_eq!(
            std::fs::read(symbolic.join(format!("{name}.svg"))).unwrap(),
            svg,
            "{name}"
        );
    }
    install::uninstall_desktop(&env(d.path())).unwrap();
    assert!(!symbolic.join("mezzotint-tray-symbolic.svg").exists());
    assert!(!symbolic.join("mezzotint-tray-plain-symbolic.svg").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn install_desktop_refused_on_macos() {
    let d = tempfile::tempdir().unwrap();
    let e = install::install_desktop(&env(d.path()), Path::new("/x")).unwrap_err();
    assert_eq!(e.to_string(), "On macOS use --install-app");
    assert!(ours(d.path()).is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn install_app_refused_on_linux() {
    let d = tempfile::tempdir().unwrap();
    let e = install::install_app(&env(d.path()), Path::new("/x"), Some(&d.path().join("apps"))).unwrap_err();
    assert_eq!(e.to_string(), "On Linux use --install-desktop");
    assert!(ours(d.path()).is_empty());
    let e = install::install_app(&env(d.path()), Path::new("/x"), None).unwrap_err();
    assert_eq!(e.to_string(), "On Linux use --install-desktop");
    assert!(!d.path().join("Applications").exists());
}

/// A dotfiles setup links `mimeapps.list` elsewhere: uninstall changes the file it points to and keeps the link.
#[cfg(target_os = "linux")]
#[test]
fn uninstall_writes_through_linked_mimeapps() {
    let d = tempfile::tempdir().unwrap();
    let config = d.path().join("config");
    let dotfiles = d.path().join("dotfiles");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(&dotfiles).unwrap();
    let real = dotfiles.join("mimeapps.list");
    let theirs = "[Default Applications]\nimage/png=viewer.desktop;\n";
    std::fs::write(
        &real,
        format!("{theirs}x-scheme-handler/mezzotint=mezzotint.desktop;\n"),
    )
    .unwrap();
    let link = config.join("mimeapps.list");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    install::uninstall_desktop(&env(d.path())).unwrap();
    assert!(
        std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(),
        "the link stays"
    );
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        theirs,
        "only our handler line goes"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn uninstall_removes_only_ours() {
    let d = tempfile::tempdir().unwrap();
    let apps = d.path().join("data/applications");
    std::fs::create_dir_all(&apps).unwrap();
    let mine = "[Desktop Entry]\nType=Application\nName=Mine\nExec=mine %u\n";
    let entry = apps.join(install::desktop_name());
    std::fs::write(&entry, mine).unwrap();
    let done = install::uninstall_desktop(&env(d.path())).unwrap();
    assert!(done.written.is_empty(), "{:?}", done.written);
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), mine, "a hand-made one stays");
    let e = install::install_desktop(&env(d.path()), Path::new("/usr/bin/mezzotint")).unwrap_err();
    assert!(e.to_string().contains("didn't write it"), "{e}");
    assert_eq!(
        ours(&d.path().join("data")).len(),
        1,
        "install over a hand-made entry writes nothing"
    );
    assert_eq!(std::fs::read_to_string(&entry).unwrap(), mine);
    std::fs::remove_file(&entry).unwrap();
    install::install_desktop(&env(d.path()), Path::new("/usr/bin/mezzotint")).unwrap();
    // the handler line as `xdg-mime default` records it (written here, so the test doesn't depend on the desktop's
    // own xdg-mime having run), beside one of the user's own
    let list = d.path().join("config/mimeapps.list");
    std::fs::create_dir_all(list.parent().unwrap()).unwrap();
    let theirs = "[Default Applications]\nimage/png=viewer.desktop;\n";
    std::fs::write(
        &list,
        format!("{theirs}x-scheme-handler/mezzotint=io.github.TerrorSquad.Mezzotint.desktop;\n"),
    )
    .unwrap();
    let done = install::uninstall_desktop(&env(d.path())).unwrap();
    assert_eq!(done.written.len(), 15, "{:?}", done.written);
    assert!(ours(&d.path().join("data")).is_empty(), "{:?}", ours(d.path()).keys());
    assert_eq!(
        std::fs::read_to_string(&list).unwrap(),
        theirs,
        "only our handler line goes"
    );
    install::uninstall_desktop(&env(d.path())).unwrap();
}

#[test]
fn install_app_bundle_layout() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("mezzotint-bin");
    std::fs::write(&exe, b"\x7fELF not really").unwrap();
    let to = d.path().join("Applications");
    let app = install::write_app_bundle(&exe, &to).unwrap();
    assert_eq!(app, to.join("Mezzotint.app"));
    let check = |bin_bytes: &[u8]| {
        let contents = app.join("Contents");
        let plist = std::fs::read_to_string(contents.join("Info.plist")).unwrap();
        assert_eq!(plist, install::info_plist(env!("CARGO_PKG_VERSION")));
        let bin = contents.join("MacOS/mezzotint");
        assert_eq!(std::fs::read(&bin).unwrap(), bin_bytes);
        assert_eq!(std::fs::metadata(&bin).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(std::fs::read(contents.join("Resources/Mezzotint.icns")).unwrap(), ICNS);
        let names: Vec<_> = std::fs::read_dir(&to)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["Mezzotint.app"], "no .tmp or .old left");
    };
    check(b"\x7fELF not really");
    std::fs::write(&exe, b"newer").unwrap();
    std::fs::write(app.join("Contents/stale"), b"").unwrap();
    install::write_app_bundle(&exe, &to).unwrap();
    check(b"newer");
    assert!(
        !app.join("Contents/stale").exists(),
        "the bundle is replaced, not merged"
    );
}

#[test]
fn app_id_set() {
    let options = mezzotint_app::app::window_options();
    assert_eq!(options.app_id.as_deref(), Some("mezzotint"));
    assert_eq!(options.titlebar.unwrap().title.unwrap().as_ref(), "Mezzotint");
    let icon = options.icon.expect("the window icon decodes");
    assert_eq!(icon.dimensions(), (128, 128));
}

#[test]
fn no_recent_documents() {
    let mut stack = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    let mut read = 0;
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let text = std::fs::read_to_string(&p).unwrap();
                assert!(!text.contains("add_recent_document"), "{}", p.display());
                read += 1;
            }
        }
    }
    assert!(read > 10, "the sources were read");
}

#[test]
fn install_flags_run_headless() {
    let d = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_mezzotint"))
            .args(args)
            .env("HOME", d.path())
            .env("XDG_DATA_HOME", d.path().join("data"))
            .env("XDG_CONFIG_HOME", d.path().join("config"))
            .env("XDG_CACHE_HOME", d.path().join("cache"))
            // no display: a window opening would fail the run
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap()
    };
    if cfg!(target_os = "linux") {
        let out = run(&["--install-desktop"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains(&install::desktop_name()));
        assert_eq!(ours(&d.path().join("data")).len(), 14);
        let out = run(&["--uninstall-desktop"]);
        assert!(out.status.success());
        assert!(ours(&d.path().join("data")).is_empty());
        // whatever the desktop's xdg-mime recorded, our handler line is gone with the entry
        let list = std::fs::read_to_string(d.path().join("config/mimeapps.list")).unwrap_or_default();
        assert!(!list.contains("x-scheme-handler/mezzotint="), "{list}");
        assert!(outside_data(d.path()).is_empty(), "{:?}", outside_data(d.path()));
    }
    let to = d.path().join("apps");
    let out = run(&["--install-app", "--to", to.to_str().unwrap()]);
    if cfg!(target_os = "macos") {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        // signing the bundle rewrites the copy's signature (its own identifier), so its bytes differ from the build's:
        // the bundle's program answers as the built one does
        let help = |exe: &Path| Command::new(exe).arg("--help").output().unwrap().stdout;
        let bin = to.join("Mezzotint.app/Contents/MacOS/mezzotint");
        assert_eq!(help(&bin), help(Path::new(env!("CARGO_BIN_EXE_mezzotint"))));
    } else {
        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&out.stderr).contains("On Linux use --install-desktop"));
        assert!(!to.exists(), "nothing written");
    }
    let out = run(&["--install-app", "--to"]);
    assert_eq!(out.status.code(), Some(2), "a half flag is refused, not a window");
}

/// From an AppImage the entry runs the AppImage itself (`$APPIMAGE`), not the program inside its mount, which goes
/// when it quits.
#[test]
fn appimage_exec_is_its_path() {
    let d = tempfile::tempdir().unwrap();
    let home = env(d.path());
    let image = "/home/u/Apps/Still room.AppImage";
    let appimage = move |k: &str| match k {
        "APPIMAGE" => Some(image.to_string()),
        _ => home(k),
    };
    let inside = Path::new("/tmp/.mount_StillX/usr/bin/mezzotint");
    assert_eq!(install::entry_program(&appimage, inside), Path::new(image));
    let entry = install::desktop_entry(&install::entry_program(&appimage, inside));
    assert!(
        entry.contains("\nExec=\"/home/u/Apps/Still room.AppImage\" %u\n"),
        "{entry}"
    );
    assert_eq!(
        install::entry_program(&env(d.path()), inside),
        inside,
        "no AppImage: the program"
    );
    if cfg!(target_os = "linux") {
        install::install_desktop(&appimage, inside).unwrap();
        let written =
            std::fs::read_to_string(d.path().join("data/applications").join(install::desktop_name())).unwrap();
        assert_eq!(written, entry);
    }
}

/// The entry before M26 was `mezzotint.desktop`: uninstall takes it too when it is marked ours, and keeps one the
/// user made.
#[test]
fn uninstall_removes_old_desktop_name() {
    let d = tempfile::tempdir().unwrap();
    let apps = d.path().join("data/applications");
    std::fs::create_dir_all(&apps).unwrap();
    let old = apps.join(install::OLD_DESKTOP);
    std::fs::write(&old, install::desktop_entry(Path::new("/usr/bin/mezzotint"))).unwrap();
    let done = install::uninstall_desktop(&env(d.path())).unwrap();
    assert!(!old.exists());
    assert!(done.written.contains(&old), "{:?}", done.written);
    let mine = "[Desktop Entry]\nType=Application\nName=Mine\nExec=mine %u\n";
    std::fs::write(&old, mine).unwrap();
    install::uninstall_desktop(&env(d.path())).unwrap();
    assert_eq!(std::fs::read_to_string(&old).unwrap(), mine, "a hand-made one stays");
}

/// Installing over a library installed before M26: the old marked entry goes, the new name is written, and a
/// second run changes nothing.
#[cfg(target_os = "linux")]
#[test]
fn install_idempotent_with_new_name() {
    let d = tempfile::tempdir().unwrap();
    let exe = Path::new("/usr/bin/mezzotint");
    let apps = d.path().join("data/applications");
    std::fs::create_dir_all(&apps).unwrap();
    let old = apps.join(install::OLD_DESKTOP);
    std::fs::write(&old, install::desktop_entry(exe)).unwrap();
    install::install_desktop(&env(d.path()), exe).unwrap();
    assert!(!old.exists(), "the old entry is gone");
    let data = d.path().join("data");
    assert_eq!(ours(&data), expected(exe));
    install::install_desktop(&env(d.path()), exe).unwrap();
    assert_eq!(ours(&data), expected(exe), "a second run changes nothing");
}

/// `--version` prints the name and the version and starts nothing (the AppImage smoke runs it from the image).
#[test]
fn version_prints_and_exits() {
    let out = Command::new(env!("CARGO_BIN_EXE_mezzotint"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("mezzotint {}\n", env!("CARGO_PKG_VERSION"))
    );
}

/// The shared metainfo's newest `<release>` is this version, dated with What's new's newest entry, so the
/// `AppStream` data the Linux packages install keeps in step with the app.
#[test]
fn metainfo_releases_match_whats_new() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packaging/linux/io.github.TerrorSquad.Mezzotint.metainfo.xml");
    let xml = std::fs::read_to_string(&path).unwrap();
    let release = xml
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("<release "))
        .expect("a <release> in the metainfo");
    let attr = |name: &str| {
        let key = format!("{name}=\"");
        let from = release.find(&key).unwrap_or_else(|| panic!("no {name} in {release}")) + key.len();
        release[from..].split('"').next().unwrap().to_owned()
    };
    assert_eq!(attr("version"), env!("CARGO_PKG_VERSION"));
    assert_eq!(
        attr("date"),
        mezzotint_app::help::WHATS_NEW[0].date,
        "the newest release is What's new's newest date"
    );
}

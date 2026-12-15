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
    // the browser extension's icons, from the same two SVGs
    let extension = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extension/icons");
    for size in make_icon::EXTENSION_SIZES {
        let name = format!("icon-{size}.png");
        let svg = if size <= make_icon::SMALL_UP_TO {
            &small[..]
        } else {
            ICON_SVG
        };
        same_png(
            &make_icon::render(svg, size),
            &std::fs::read(extension.join(&name)).unwrap(),
            &format!("extension/icons/{name}"),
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
    // the two helpers, and the three browsers not found here
    assert_eq!(done.notes.len(), 5, "{:?}", done.notes);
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
        format!("{theirs}x-scheme-handler/mezzotint={};\n", install::desktop_name()),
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

/// The desktop entry lists the scheme and every picture type the plain viewer reads (`send::VIEWABLE`), so a file
/// manager offers Mezzotint in "Open with" for them; `Exec` still takes one `%u`.
#[test]
fn desktop_entry_lists_picture_types() {
    let entry = install::desktop_entry(Path::new("/usr/bin/mezzotint"));
    let line = entry.lines().find_map(|l| l.strip_prefix("MimeType=")).unwrap();
    assert_eq!(
        line,
        "x-scheme-handler/mezzotint;image/jpeg;image/png;image/gif;image/webp;image/jxl;"
    );
    assert!(entry.contains("\nExec=/usr/bin/mezzotint %u\n"), "{entry}");
    // one type per viewable extension, and no type the viewer doesn't read
    let mime = |ext: &str| match ext {
        "jpg" | "jpeg" => "image/jpeg".to_string(),
        other => format!("image/{other}"),
    };
    let mut wanted: Vec<String> = mezzotint_app::send::VIEWABLE.iter().map(|e| mime(e)).collect();
    wanted.dedup();
    let listed: Vec<String> = install::PICTURE_TYPES.iter().map(ToString::to_string).collect();
    assert_eq!(listed, wanted);
    assert_eq!(install::PICTURE_UTIS.len(), install::PICTURE_TYPES.len());
}

/// The AppImage's own entry (`packaging/linux/`) offers "Open with" for the same pictures as the installed one: the
/// same `MimeType` line, and nothing in it that would set a default.
#[test]
fn packaged_entry_lists_same_types() {
    let packaged = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packaging/linux")
            .join(install::desktop_name()),
    )
    .unwrap();
    let installed = install::desktop_entry(Path::new("/usr/bin/mezzotint"));
    let mime = |entry: &str| -> Vec<String> {
        entry
            .lines()
            .filter_map(|l| l.strip_prefix("MimeType="))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(mime(&packaged), mime(&installed));
    assert_eq!(mime(&packaged).len(), 1, "one MimeType line");
    // a desktop entry can't make itself the default; nothing here tries (no mimeapps keys, no InitialPreference)
    for key in ["InitialPreference", "Default Applications", "Added Associations"] {
        assert!(!packaged.contains(key), "{key}");
    }
}

/// A program on `PATH` standing in for a desktop helper: it appends its name and arguments to `log`.
#[cfg(target_os = "linux")]
fn fake_helper(bin: &Path, name: &str, log: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let path = bin.join(name);
    std::fs::write(&path, format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n", log.display())).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Install makes Mezzotint the default for its scheme and nothing else: `xdg-mime default` runs once, for
/// `x-scheme-handler/mezzotint`, and no picture type gets a `mimeapps.list` line.
#[cfg(target_os = "linux")]
#[test]
fn install_never_defaults_picture_types() {
    let d = tempfile::tempdir().unwrap();
    let bin = d.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = d.path().join("helpers.log");
    fake_helper(&bin, "xdg-mime", &log);
    fake_helper(&bin, "update-desktop-database", &log);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let out = Command::new(env!("CARGO_BIN_EXE_mezzotint"))
        .arg("--install-desktop")
        .env("PATH", path)
        .env("HOME", d.path())
        .env("XDG_DATA_HOME", d.path().join("data"))
        .env("XDG_CONFIG_HOME", d.path().join("config"))
        .env("XDG_CACHE_HOME", d.path().join("cache"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let logged = std::fs::read_to_string(&log).unwrap();
    let defaults: Vec<&str> = logged.lines().filter(|l| l.starts_with("xdg-mime")).collect();
    assert_eq!(
        defaults,
        [format!(
            "xdg-mime default {} x-scheme-handler/mezzotint",
            install::desktop_name()
        )],
        "{logged}"
    );
    assert!(!logged.contains("image/"), "{logged}");
    let list = std::fs::read_to_string(d.path().join("config/mimeapps.list")).unwrap_or_default();
    assert!(!list.contains("image/"), "{list}");
}

/// The bundle declares the pictures once, as a `Viewer` ranked `Alternate`: Finder's "Open With" lists Mezzotint and
/// never makes it the default.
#[test]
fn info_plist_alternate_document_types() {
    let plist = install::info_plist("1.2.3");
    let at = plist.find("<key>CFBundleDocumentTypes</key>").expect("document types");
    let types = &plist[at..];
    let types = &types[..types.find("\n\t</array>").unwrap()];
    for (key, want) in [
        ("CFBundleTypeName", "Picture"),
        ("CFBundleTypeRole", "Viewer"),
        ("LSHandlerRank", "Alternate"),
    ] {
        assert!(
            types.contains(&format!("<key>{key}</key>\n\t\t\t<string>{want}</string>")),
            "{key}: {types}"
        );
    }
    assert_eq!(types.matches("<dict>").count(), 1, "one document type");
    let utis: Vec<&str> = types
        .lines()
        .filter_map(|l| l.trim().strip_prefix("<string>")?.strip_suffix("</string>"))
        .filter(|s| s.contains('.'))
        .collect();
    assert_eq!(
        utis,
        [
            "public.jpeg",
            "public.png",
            "com.compuserve.gif",
            "org.webmproject.webp",
            "public.jpeg-xl"
        ]
    );
    if cfg!(target_os = "macos") {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("Info.plist");
        std::fs::write(&path, &plist).unwrap();
        let out = Command::new("plutil")
            .args(["-extract", "CFBundleDocumentTypes.0.LSHandlerRank", "raw", "-o", "-"])
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "Alternate");
    }
}

/// Uninstall is as before: the entry, the icons and our scheme line go; a picture type the owner pointed at Mezzotint
/// themselves (in the file manager) and the owner's other lines stay, since install never wrote them.
#[cfg(target_os = "linux")]
#[test]
fn uninstall_unchanged() {
    let d = tempfile::tempdir().unwrap();
    install::install_desktop(&env(d.path()), Path::new("/usr/bin/mezzotint")).unwrap();
    let list = d.path().join("config/mimeapps.list");
    std::fs::create_dir_all(list.parent().unwrap()).unwrap();
    let theirs = format!(
        "[Default Applications]\nimage/jpeg=viewer.desktop;\nimage/png={};\n",
        install::desktop_name()
    );
    std::fs::write(
        &list,
        format!("{theirs}x-scheme-handler/mezzotint={};\n", install::desktop_name()),
    )
    .unwrap();
    let done = install::uninstall_desktop(&env(d.path())).unwrap();
    assert_eq!(done.written.len(), 15, "{:?}", done.written);
    assert!(ours(&d.path().join("data")).is_empty());
    assert_eq!(
        std::fs::read_to_string(&list).unwrap(),
        theirs,
        "only our scheme line goes"
    );
}

/// Installing twice: the second run changes nothing.
#[cfg(target_os = "linux")]
#[test]
fn install_idempotent() {
    let d = tempfile::tempdir().unwrap();
    let exe = Path::new("/usr/bin/mezzotint");
    install::install_desktop(&env(d.path()), exe).unwrap();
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

/// The shared metainfo's newest `<release>` is this version, dated as the changelog's newest release: release-please
/// bumps the version on its marked line, never the date, so a release whose date wasn't set fails here.
#[test]
fn metainfo_releases_match_changelog() {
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
    let changelog = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHANGELOG.md")).unwrap();
    let newest = changelog
        .lines()
        .find(|l| l.starts_with("## "))
        .expect("a release in the changelog");
    assert!(
        newest.starts_with(&format!("## [{}]", attr("version"))) && newest.ends_with(&format!("({})", attr("date"))),
        "the newest release is the changelog's newest: {newest}"
    );
}

/// A browser's own folder, as it is once the browser has run here.
fn browser_there(home: &Path, b: install::Browser) {
    std::fs::create_dir_all(b.root(&env(home)).unwrap()).unwrap();
}

fn manifest(home: &Path, b: install::Browser) -> serde_json::Value {
    let path = b.manifest_path(&env(home)).unwrap();
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// Connect browsers writes a manifest only into a browser folder that is already there, each in that browser's own
/// host folder; the rest get a note. Again, the same bytes.
#[test]
fn connect_writes_only_for_present_browsers() {
    use install::Browser;
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    browser_there(home, Browser::Firefox);
    browser_there(home, Browser::Chromium);
    let before = ours(home);
    let exe = Path::new("/usr/bin/mezzotint");
    let done = install::connect_browsers(&env(home), exe).unwrap();
    let want = [Browser::Firefox, Browser::Chromium].map(|b| b.manifest_path(&env(home)).unwrap());
    assert_eq!(done.written, want);
    assert_eq!(done.notes, ["Chrome not found; skipped"]);
    assert!(
        !Browser::Chrome.root(&env(home)).unwrap().exists(),
        "no folder made for a browser not here"
    );
    if cfg!(target_os = "macos") {
        assert!(want[0].ends_with(
            "Library/Application Support/Mozilla/NativeMessagingHosts/io.github.terrorsquad.mezzotint.json"
        ));
        assert!(want[1].ends_with(
            "Library/Application Support/Chromium/NativeMessagingHosts/io.github.terrorsquad.mezzotint.json"
        ));
    } else {
        assert_eq!(
            want[0],
            home.join(".mozilla/native-messaging-hosts/io.github.terrorsquad.mezzotint.json")
        );
        assert_eq!(
            want[1],
            home.join("config/chromium/NativeMessagingHosts/io.github.terrorsquad.mezzotint.json")
        );
    }
    let after = ours(home);
    assert_eq!(
        after.len(),
        before.len() + 2,
        "only the two manifests: {:?}",
        after.keys()
    );
    assert_eq!(
        install::browsers_connected(&env(home)),
        [Browser::Firefox, Browser::Chromium]
    );
    install::connect_browsers(&env(home), exe).unwrap();
    assert_eq!(ours(home), after, "a second run changes nothing");
    // no browser at all: nothing written, three notes
    let bare = tempfile::tempdir().unwrap();
    let done = install::connect_browsers(&env(bare.path()), exe).unwrap();
    assert_eq!(done.written, Vec::<PathBuf>::new());
    assert_eq!(done.notes.len(), 3);
    assert!(ours(bare.path()).is_empty());
}

/// Each manifest names the host, the program and the one extension allowed: Firefox's by id, Chrome's and
/// Chromium's by origin.
#[test]
fn host_manifests_name_program_and_ids() {
    use install::Browser;
    let program = Path::new("/opt/my apps/mezzotint");
    let firefox: serde_json::Value = serde_json::from_str(&install::host_manifest(Browser::Firefox, program)).unwrap();
    assert_eq!(
        firefox,
        serde_json::json!({
            "name": "io.github.terrorsquad.mezzotint",
            "description": "Hands addresses from the Mezzotint extension to Mezzotint",
            "path": "/opt/my apps/mezzotint",
            "type": "stdio",
            "allowed_extensions": ["mezzotint@terrorsquad.github.io"],
        })
    );
    assert_eq!(install::CHROME_EXTENSION_ID.len(), 32);
    for b in [Browser::Chrome, Browser::Chromium] {
        let m: serde_json::Value = serde_json::from_str(&install::host_manifest(b, program)).unwrap();
        assert_eq!(m["name"], mezzotint_core::native_host::HOST_NAME);
        assert_eq!(m["path"], "/opt/my apps/mezzotint");
        assert_eq!(m["type"], "stdio");
        assert_eq!(
            m["allowed_origins"],
            serde_json::json!([format!("chrome-extension://{}/", install::CHROME_EXTENSION_ID)])
        );
        assert!(m.get("allowed_extensions").is_none());
    }
    // what connect writes names the program it was given when there is no stable link to it (stable_exe's own
    // cases are `stable_exe_prefers_path_link`'s)
    let d = tempfile::tempdir().unwrap();
    browser_there(d.path(), Browser::Chrome);
    install::connect_browsers(&env(d.path()), Path::new("/nowhere/mezzotint")).unwrap();
    assert_eq!(manifest(d.path(), Browser::Chrome)["path"], "/nowhere/mezzotint");
}

/// From an AppImage the browsers start the AppImage itself, not the program inside its mount.
#[test]
fn appimage_manifest_names_the_appimage() {
    let d = tempfile::tempdir().unwrap();
    browser_there(d.path(), install::Browser::Firefox);
    let home = env(d.path());
    let image = "/home/u/Apps/Mezzotint.AppImage";
    let appimage = move |k: &str| match k {
        "APPIMAGE" => Some(image.to_string()),
        _ => home(k),
    };
    install::connect_browsers(&appimage, Path::new("/tmp/.mount_MezX/usr/bin/mezzotint")).unwrap();
    assert_eq!(manifest(d.path(), install::Browser::Firefox)["path"], image);
}

/// `--install-desktop` connects the browsers found too, and says which weren't.
#[cfg(target_os = "linux")]
#[test]
fn install_desktop_connects_browsers() {
    let d = tempfile::tempdir().unwrap();
    browser_there(d.path(), install::Browser::Chrome);
    let done = install::install_desktop(&env(d.path()), Path::new("/usr/bin/mezzotint")).unwrap();
    let chrome = install::Browser::Chrome.manifest_path(&env(d.path())).unwrap();
    assert!(done.written.contains(&chrome), "{:?}", done.written);
    assert!(
        done.notes.contains(&"Firefox not found; skipped".to_owned()),
        "{:?}",
        done.notes
    );
    assert_eq!(
        manifest(d.path(), install::Browser::Chrome)["path"],
        "/usr/bin/mezzotint"
    );
}

/// The release bundle is built with `--install-app --to`: that connects no browser of the machine building it.
#[cfg(target_os = "macos")]
#[test]
fn install_app_to_folder_connects_none() {
    let d = tempfile::tempdir().unwrap();
    for b in install::Browser::ALL {
        browser_there(d.path(), b);
    }
    let exe = d.path().join("mezzotint-bin");
    std::fs::write(&exe, b"not really").unwrap();
    let done = install::install_app(&env(d.path()), &exe, Some(&d.path().join("apps"))).unwrap();
    assert_eq!(done.written, [d.path().join("apps/Mezzotint.app")]);
    assert_eq!(install::browsers_connected(&env(d.path())), []);
}

/// Disconnect removes our manifest only: a file under our name that another program wrote (another `name`, or not
/// JSON) is kept, and Connect doesn't write over it either.
#[test]
fn disconnect_removes_only_ours() {
    use install::Browser;
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    for b in Browser::ALL {
        browser_there(home, b);
    }
    let foreign = Browser::Chrome.manifest_path(&env(home)).unwrap();
    std::fs::create_dir_all(foreign.parent().unwrap()).unwrap();
    let theirs = r#"{"name":"com.example.other","path":"/x","type":"stdio"}"#;
    std::fs::write(&foreign, theirs).unwrap();
    let done = install::connect_browsers(&env(home), Path::new("/usr/bin/mezzotint")).unwrap();
    assert_eq!(done.written.len(), 2);
    assert_eq!(std::fs::read_to_string(&foreign).unwrap(), theirs, "connect keeps it");
    assert_eq!(
        install::browsers_connected(&env(home)),
        [Browser::Firefox, Browser::Chromium]
    );
    let done = install::disconnect_browsers(&env(home)).unwrap();
    assert_eq!(
        done.written,
        [Browser::Firefox, Browser::Chromium].map(|b| b.manifest_path(&env(home)).unwrap())
    );
    assert_eq!(done.notes.len(), 1, "{:?}", done.notes);
    assert_eq!(
        std::fs::read_to_string(&foreign).unwrap(),
        theirs,
        "disconnect keeps it"
    );
    assert_eq!(install::browsers_connected(&env(home)), []);
    // nothing left: a second run removes nothing
    std::fs::write(&foreign, b"not json").unwrap();
    let done = install::disconnect_browsers(&env(home)).unwrap();
    assert_eq!(done.written, Vec::<PathBuf>::new());
    assert_eq!(std::fs::read(&foreign).unwrap(), b"not json");
}

/// `--uninstall-desktop` disconnects the browsers too.
#[test]
fn uninstall_disconnects() {
    use install::Browser;
    let d = tempfile::tempdir().unwrap();
    browser_there(d.path(), Browser::Firefox);
    install::connect_browsers(&env(d.path()), Path::new("/usr/bin/mezzotint")).unwrap();
    let path = Browser::Firefox.manifest_path(&env(d.path())).unwrap();
    assert!(path.exists());
    let done = install::uninstall_desktop(&env(d.path())).unwrap();
    assert!(done.written.contains(&path), "{:?}", done.written);
    assert!(!path.exists());
    assert!(
        Browser::Firefox.root(&env(d.path())).unwrap().is_dir(),
        "the browser's own folder stays"
    );
}

/// A browser folder Mezzotint can't change is a note, never a stop: the uninstall still removes the rest (the
/// `mezzotint://` handler line here), and the install still writes the desktop entry. Skipped as root, which
/// permissions don't stop.
#[cfg(unix)]
#[test]
fn browser_folder_error_is_a_note() {
    use install::Browser;
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let home = d.path();
    browser_there(home, Browser::Firefox);
    install::connect_browsers(&env(home), Path::new("/usr/bin/mezzotint")).unwrap();
    let manifest = Browser::Firefox.manifest_path(&env(home)).unwrap();
    let hosts = manifest.parent().unwrap().to_path_buf();
    let config = home.join("config");
    std::fs::create_dir_all(&config).unwrap();
    let list = config.join("mimeapps.list");
    std::fs::write(
        &list,
        format!(
            "[Default Applications]\nx-scheme-handler/mezzotint={};\n",
            install::desktop_name()
        ),
    )
    .unwrap();
    // the host folder read only: our manifest can't be removed (nor, below, written)
    std::fs::set_permissions(&hosts, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(hosts.join(".probe"), b"").is_ok() {
        std::fs::remove_file(hosts.join(".probe")).unwrap();
        std::fs::set_permissions(&hosts, std::fs::Permissions::from_mode(0o755)).unwrap();
        eprintln!("skipped: running as root, which a read-only folder doesn't stop");
        return;
    }
    let done = install::uninstall_desktop(&env(home));
    let after = std::fs::read_to_string(&list).unwrap();
    std::fs::set_permissions(&hosts, std::fs::Permissions::from_mode(0o755)).unwrap();
    let done = done.unwrap();
    assert!(
        done.notes
            .iter()
            .any(|n| n.starts_with("couldn't disconnect the browsers")),
        "{:?}",
        done.notes
    );
    assert!(!after.contains("mezzotint"), "the handler line still went: {after}");
    assert!(manifest.exists(), "the manifest it couldn't remove is still there");
    #[cfg(target_os = "linux")]
    {
        std::fs::remove_file(&manifest).unwrap();
        std::fs::set_permissions(&hosts, std::fs::Permissions::from_mode(0o555)).unwrap();
        let done = install::install_desktop(&env(home), Path::new("/usr/bin/mezzotint"));
        std::fs::set_permissions(&hosts, std::fs::Permissions::from_mode(0o755)).unwrap();
        let done = done.unwrap();
        assert!(
            done.notes
                .iter()
                .any(|n| n.starts_with("couldn't connect the browsers")),
            "{:?}",
            done.notes
        );
        assert!(done.written.iter().any(|p| p.ends_with(install::desktop_name())));
    }
}

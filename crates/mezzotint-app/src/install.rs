//! Installing Mezzotint as a desktop app, from files built into the binary: on Linux a desktop entry handling
//! `mezzotint://` links, with the icon; on macOS a `Mezzotint.app` bundle owning the scheme. Only the user's own
//! folders are written (the XDG data folder, `~/Applications` or the folder named with `--to`), never a system one,
//! and the helpers run afterwards (`update-desktop-database`, `xdg-mime`, `codesign`, `lsregister`) are best effort.

use mezzotint_core::native_host::{FIREFOX_ID, HOST_NAME};
use mezzotint_core::packaging::Install;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub use mezzotint_core::send::SCHEME;
pub const BUNDLE_ID: &str = "io.github.TerrorSquad.Mezzotint";
pub const APP_NAME: &str = "Mezzotint";

/// The app id (ADR 0026): the desktop file is named after it (`<app id>.desktop`).
#[must_use]
pub const fn app_id() -> &'static str {
    BUNDLE_ID
}

/// The desktop file's name: `io.github.TerrorSquad.Mezzotint.desktop`.
#[must_use]
pub fn desktop_name() -> String {
    format!("{}.desktop", app_id())
}

/// The line that marks a desktop file as ours: uninstall removes nothing without it.
pub(crate) const MARKER: &str = "X-Mezzotint-Installed=true";

pub const ICON_SVG: &[u8] = include_bytes!("../assets/icon.svg");
/// The one-colour doorway GNOME shows where it wants a symbolic icon (`hicolor/symbolic/apps`).
pub const ICON_SYMBOLIC: &[u8] = include_bytes!("../assets/icon-symbolic.svg");
/// The tray glyphs (`tray.rs`), installed as the symbolic icons the tray names (`tray::icon_name`): a panel finds them
/// by name and recolours them for its own light or dark.
pub const TRAY_SVG: &[u8] = include_bytes!("../assets/tray.svg");
pub const TRAY_PLAIN_SVG: &[u8] = include_bytes!("../assets/tray-plain.svg");
/// The hicolor sizes, rendered from `ICON_SVG` (`icon-small.svg` up to 32 px) by `examples/make_icon.rs`; 1024 goes
/// only into the `.icns`.
pub const ICON_PNGS: [(u32, &[u8]); 9] = [
    (16, include_bytes!("../assets/icon-16.png")),
    (22, include_bytes!("../assets/icon-22.png")),
    (24, include_bytes!("../assets/icon-24.png")),
    (32, include_bytes!("../assets/icon-32.png")),
    (48, include_bytes!("../assets/icon-48.png")),
    (64, include_bytes!("../assets/icon-64.png")),
    (128, include_bytes!("../assets/icon-128.png")),
    (256, include_bytes!("../assets/icon-256.png")),
    (512, include_bytes!("../assets/icon-512.png")),
];
/// The window's own icon (X11 `_NET_WM_ICON`; Wayland and macOS take it from the desktop entry or the bundle).
pub const WINDOW_ICON: &[u8] = ICON_PNGS[6].1;
pub const ICNS: &[u8] = include_bytes!("../assets/Mezzotint.icns");

const LSREGISTER: &str =
    "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/// What an install or uninstall did: the files written (or removed), and what each helper did or that it wasn't found.
#[derive(Debug, Default)]
pub struct Installed {
    pub written: Vec<PathBuf>,
    pub notes: Vec<String>,
}

/// One argument by the Desktop Entry spec's rules. A plain path goes in bare: xdg-open's own fallback (no desktop
/// session) takes the Exec line's first word as the program, quotes and all, and would hand a quoted one's link to the
/// browser instead. Anything else is in double quotes with `"`, `` ` ``, `$` and `\` escaped by a backslash, `%`
/// doubled (it starts field codes), and then the string value's own escapes (`\\`, `\n`) on top.
pub(crate) fn exec_arg(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._+-,:@".contains(&b))
    {
        return arg.to_owned();
    }
    let mut quoted = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\").replace('\n', "\\n")
}

/// The picture types "Open with" offers Mezzotint for: those of `send::VIEWABLE`. Never made the default handler.
pub const PICTURE_TYPES: &[&str] = &["image/jpeg", "image/png", "image/gif", "image/webp", "image/jxl"];

/// The same pictures as macOS names them (UTIs), for the bundle's one `Alternate` document type.
pub const PICTURE_UTIS: &[&str] = &[
    "public.jpeg",
    "public.png",
    "com.compuserve.gif",
    "org.webmproject.webp",
    "public.jpeg-xl",
];

/// The `.desktop` file: it opens `exe` with a `mezzotint://` link (`%u`). It handles that scheme, and lists the
/// picture types so a file manager offers Mezzotint in "Open with" for them (`%u` then names the file); install
/// makes it the default for the scheme only, and nothing lands in a recent-files list.
#[must_use]
pub fn desktop_entry(exe: &Path) -> String {
    let pictures: String = PICTURE_TYPES.iter().flat_map(|t| [t, ";"]).collect();
    format!(
        "[Desktop Entry]
Type=Application
Name={APP_NAME}
Comment=Browse, view and download image galleries
Exec={} %u
Icon={SCHEME}
Terminal=false
Categories=Graphics;Viewer;
MimeType=x-scheme-handler/{SCHEME};{pictures}
StartupWMClass={SCHEME}
{MARKER}
",
        exec_arg(&exe.to_string_lossy())
    )
}

/// `$XDG_DATA_HOME` when it is an absolute path (the spec ignores a relative one), else `~/.local/share`.
fn data_home(env: &impl Fn(&str) -> Option<String>) -> io::Result<PathBuf> {
    if let Some(dir) = env("XDG_DATA_HOME").map(PathBuf::from).filter(|d| d.is_absolute()) {
        return Ok(dir);
    }
    home(env).map(|h| h.join(".local/share"))
}

pub(crate) fn home(env: &impl Fn(&str) -> Option<String>) -> io::Result<PathBuf> {
    env("HOME")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .ok_or_else(|| io::Error::other("HOME is not set"))
}

/// The files the desktop install owns, by their fixed names under the data folder (`name`: the scheme they are
/// named after).
fn desktop_files(data: &Path, name: &str) -> Vec<(PathBuf, &'static [u8])> {
    let icons = data.join("icons/hicolor");
    let mut files: Vec<_> = ICON_PNGS
        .iter()
        .map(|&(size, png)| (icons.join(format!("{size}x{size}/apps/{name}.png")), png))
        .collect();
    files.push((icons.join(format!("scalable/apps/{name}.svg")), ICON_SVG));
    files.push((icons.join(format!("symbolic/apps/{name}-symbolic.svg")), ICON_SYMBOLIC));
    files.push((icons.join(format!("symbolic/apps/{name}-tray-symbolic.svg")), TRAY_SVG));
    files.push((
        icons.join(format!("symbolic/apps/{name}-tray-plain-symbolic.svg")),
        TRAY_PLAIN_SVG,
    ));
    files
}

/// Writes through a temporary file beside `path` and a rename, so a reader never sees half a file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let written = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// The path the desktop entry should name for `exe`. `current_exe` follows symlinks, so under Homebrew it is the
/// versioned `Cellar/<name>/<version>/bin` copy, gone after `brew upgrade`. So: the first absolute `PATH` entry with a
/// file of that name that is the same file (Homebrew's `bin/` link, `~/.cargo/bin`, a nix profile), else Homebrew's
/// own `bin/` for a Cellar path, else `exe` itself.
#[must_use]
pub fn stable_exe(env: &impl Fn(&str) -> Option<String>, exe: &Path) -> PathBuf {
    let (Some(name), Ok(real)) = (exe.file_name(), std::fs::canonicalize(exe)) else {
        return exe.to_path_buf();
    };
    let mut candidates: Vec<PathBuf> = env("PATH").map_or_else(Vec::new, |p| std::env::split_paths(&p).collect());
    // Homebrew's prefix is the folder holding Cellar; $HOMEBREW_PREFIX says the same when it is set
    if let Some(i) = exe.components().position(|c| c.as_os_str() == "Cellar") {
        candidates.extend(env("HOMEBREW_PREFIX").map(|p| PathBuf::from(p).join("bin")));
        candidates.push(exe.components().take(i).collect::<PathBuf>().join("bin"));
    }
    candidates
        .into_iter()
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| std::fs::canonicalize(path).is_ok_and(|c| c == real))
        .unwrap_or_else(|| exe.to_path_buf())
}

/// `$XDG_CONFIG_HOME` when absolute, else `~/.config`: where `xdg-mime default` records the link handler.
pub(crate) fn config_home(env: &impl Fn(&str) -> Option<String>) -> io::Result<PathBuf> {
    if let Some(dir) = env("XDG_CONFIG_HOME").map(PathBuf::from).filter(|d| d.is_absolute()) {
        return Ok(dir);
    }
    home(env).map(|h| h.join(".config"))
}

/// `mimeapps.list` without the lines `xdg-mime default` wrote for us (`x-scheme-handler/mezzotint=` our desktop
/// file), or None when there is no such line. A handler the user
/// pointed elsewhere, and every other line, stays.
fn without_our_handler(text: &str) -> Option<String> {
    let ours = |line: &str| {
        line.split_once('=').is_some_and(|(key, value)| {
            key.trim() == format!("x-scheme-handler/{SCHEME}") && value.trim().trim_end_matches(';') == desktop_name()
        })
    };
    if !text.lines().any(ours) {
        return None;
    }
    let mut out: String = text.lines().filter(|l| !ours(l)).collect::<Vec<_>>().join("\n");
    out.push('\n');
    Some(out)
}

/// Runs a helper, best effort: the note says what it did, or that it is missing or failed; never an error. It gets
/// our own idea of the user's folders, so a test's temporary ones are what it changes too.
fn helper(env: &impl Fn(&str) -> Option<String>, program: &str, args: &[&OsStr]) -> String {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for key in ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
        if let Some(value) = env(key) {
            cmd.env(key, value);
        }
    }
    let name = Path::new(program)
        .file_name()
        .map_or(program.into(), |n| n.to_string_lossy());
    match cmd.status() {
        Ok(status) if status.success() => format!("ran {name}"),
        Ok(status) => format!("{name} failed ({status}); the install itself is done"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => format!("{name} not found; skipped"),
        Err(e) => format!("{name} didn't run ({}); skipped", e.kind()),
    }
}

/// Which install this is, by `env` and the real Homebrew marks.
fn install_kind(env: &impl Fn(&str) -> Option<String>, exe: &Path) -> Install {
    mezzotint_core::packaging::detect(env, exe, &|p: &Path| p.exists())
}

/// The program the desktop entry runs: an AppImage's own path (`$APPIMAGE`: the program inside it lives in a mount
/// that goes when it quits), else `stable_exe`. An AppImage moved later needs `--install-desktop` again.
#[must_use]
pub fn entry_program(env: &impl Fn(&str) -> Option<String>, exe: &Path) -> PathBuf {
    match install_kind(env, exe) {
        Install::AppImage { path } => path,
        _ => stable_exe(env, exe),
    }
}

/// The Chrome extension's id, the one origin Chrome's and Chromium's host manifests allow. A placeholder until the
/// owner pins it from the Chrome Web Store's key (M48's Owner steps 1); until then no store extension reaches the host
/// through Chrome, and the extension falls back to the `mezzotint://` link.
pub const CHROME_EXTENSION_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The browsers whose native-messaging folder Mezzotint registers its host in (M48 decision 6). Others (Brave, Edge,
/// Vivaldi, Safari, Flatpak or Snap browsers) use the extension's fallback link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Firefox,
    Chrome,
    Chromium,
}

impl Browser {
    pub const ALL: [Browser; 3] = [Browser::Firefox, Browser::Chrome, Browser::Chromium];

    /// The name people know it by.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Browser::Firefox => "Firefox",
            Browser::Chrome => "Chrome",
            Browser::Chromium => "Chromium",
        }
    }

    /// The browser's own folder for this user: present once it has run here. Nothing is written for a browser
    /// without one.
    pub fn root(self, env: &impl Fn(&str) -> Option<String>) -> io::Result<PathBuf> {
        if cfg!(target_os = "macos") {
            let support = home(env)?.join("Library/Application Support");
            return Ok(support.join(match self {
                Browser::Firefox => "Mozilla",
                Browser::Chrome => "Google/Chrome",
                Browser::Chromium => "Chromium",
            }));
        }
        Ok(match self {
            Browser::Firefox => home(env)?.join(".mozilla"),
            Browser::Chrome => config_home(env)?.join("google-chrome"),
            Browser::Chromium => config_home(env)?.join("chromium"),
        })
    }

    /// Where the browser looks for host manifests.
    pub fn host_dir(self, env: &impl Fn(&str) -> Option<String>) -> io::Result<PathBuf> {
        let root = self.root(env)?;
        Ok(match self {
            Browser::Firefox if !cfg!(target_os = "macos") => root.join("native-messaging-hosts"),
            _ => root.join("NativeMessagingHosts"),
        })
    }

    /// Our manifest's path in `host_dir`.
    pub fn manifest_path(self, env: &impl Fn(&str) -> Option<String>) -> io::Result<PathBuf> {
        Ok(self.host_dir(env)?.join(format!("{HOST_NAME}.json")))
    }
}

/// The host manifest for `b`: the program the browser starts (`entry_program`'s, the AppImage itself from one) and
/// the one extension allowed to (Firefox's by id, Chrome's and Chromium's by origin).
#[must_use]
pub fn host_manifest(b: Browser, program: &Path) -> String {
    let mut manifest = serde_json::json!({
        "name": HOST_NAME,
        "description": "Hands addresses from the Mezzotint extension to Mezzotint",
        "path": program.to_string_lossy(),
        "type": "stdio",
    });
    if b == Browser::Firefox {
        manifest["allowed_extensions"] = serde_json::json!([FIREFOX_ID]);
    } else {
        manifest["allowed_origins"] = serde_json::json!([format!("chrome-extension://{CHROME_EXTENSION_ID}/")]);
    }
    let mut text = serde_json::to_string_pretty(&manifest).unwrap_or_default();
    text.push('\n');
    text
}

/// What is at `path`: nothing (None), our manifest (`Some(true)`), or another file under our name (`Some(false)`,
/// kept).
fn manifest_there(path: &Path) -> io::Result<Option<bool>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(
            serde_json::from_slice::<serde_json::Value>(&bytes).is_ok_and(|v| v["name"] == HOST_NAME),
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Registers the host with every browser whose folder exists (`Browser::root`), one manifest each, atomically; a
/// note for each browser not found, and a file under our name that isn't ours is kept with a note. Running it again
/// rewrites the same bytes.
pub fn connect_browsers(env: &impl Fn(&str) -> Option<String>, exe: &Path) -> io::Result<Installed> {
    if exe.to_str().is_none() {
        return Err(io::Error::other("the program's path isn't valid text"));
    }
    let program = entry_program(env, exe);
    let mut out = Installed::default();
    for b in Browser::ALL {
        if !b.root(env)?.is_dir() {
            out.notes.push(format!("{} not found; skipped", b.name()));
            continue;
        }
        let path = b.manifest_path(env)?;
        if manifest_there(&path)? == Some(false) {
            out.notes
                .push(format!("kept {}: Mezzotint didn't write it", path.display()));
            continue;
        }
        write_atomic(&path, host_manifest(b, &program).as_bytes())?;
        out.written.push(path);
    }
    Ok(out)
}

/// Removes our manifest from every browser's folder: only a file that parses with our `name` (another is kept, with
/// a note). `written` lists what was removed.
pub fn disconnect_browsers(env: &impl Fn(&str) -> Option<String>) -> io::Result<Installed> {
    let mut out = Installed::default();
    for b in Browser::ALL {
        let path = b.manifest_path(env)?;
        match manifest_there(&path)? {
            Some(true) => {
                std::fs::remove_file(&path)?;
                out.written.push(path);
            }
            Some(false) => out
                .notes
                .push(format!("kept {}: Mezzotint didn't write it", path.display())),
            None => {}
        }
    }
    Ok(out)
}

/// The browsers our manifest is registered with now.
#[must_use]
pub fn browsers_connected(env: &impl Fn(&str) -> Option<String>) -> Vec<Browser> {
    Browser::ALL
        .into_iter()
        .filter(|b| {
            b.manifest_path(env)
                .is_ok_and(|p| manifest_there(&p).ok().flatten() == Some(true))
        })
        .collect()
}

/// `--install-desktop`: the desktop entry and the icons under the user's data folder, then the desktop database and
/// the `mezzotint://` handler updated, and the browsers found connected (`connect_browsers`). Running it again
/// rewrites the same bytes.
pub fn install_desktop(env: &impl Fn(&str) -> Option<String>, exe: &Path) -> io::Result<Installed> {
    if cfg!(target_os = "macos") {
        return Err(io::Error::other("On macOS use --install-app"));
    }
    // a path that isn't text can't be written into the entry faithfully
    if exe.to_str().is_none() {
        return Err(io::Error::other("the program's path isn't valid text"));
    }
    let data = data_home(env)?;
    let apps = data.join("applications");
    let desktop = apps.join(desktop_name());
    match std::fs::read_to_string(&desktop) {
        Ok(text) if !text.lines().any(|l| l.trim() == MARKER) => {
            return Err(io::Error::other(format!(
                "{} is there and Mezzotint didn't write it; move it away to install",
                desktop.display()
            )));
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut out = Installed::default();
    write_atomic(&desktop, desktop_entry(&entry_program(env, exe)).as_bytes())?;
    out.written.push(desktop);
    for (path, bytes) in desktop_files(&data, SCHEME) {
        write_atomic(&path, bytes)?;
        out.written.push(path);
    }
    out.notes
        .push(helper(env, "update-desktop-database", &[apps.as_os_str()]));
    let handler = format!("x-scheme-handler/{SCHEME}");
    let file = desktop_name();
    out.notes.push(helper(
        env,
        "xdg-mime",
        &["default".as_ref(), file.as_ref(), handler.as_ref()],
    ));
    browsers_step(connect_browsers(env, exe), "connect", &mut out);
    Ok(out)
}

/// The browsers' part of an install or uninstall, folded into `out`: a browser folder that can't be written or
/// read is a note, never a stop, so the rest of the install (or uninstall) still happens.
fn browsers_step(done: io::Result<Installed>, what: &str, out: &mut Installed) {
    match done {
        Ok(browsers) => {
            out.written.extend(browsers.written);
            out.notes.extend(browsers.notes);
        }
        Err(e) => out.notes.push(format!("couldn't {what} the browsers: {e}")),
    }
}

/// Removes a desktop file only when it carries `marker` (one the user made by hand is kept, with a note).
pub(crate) fn remove_entry(desktop: &Path, marker: &str, out: &mut Installed) -> io::Result<()> {
    match std::fs::read_to_string(desktop) {
        Ok(text) if text.lines().any(|l| l.trim() == marker) => {
            std::fs::remove_file(desktop)?;
            out.written.push(desktop.to_path_buf());
        }
        Ok(_) => out
            .notes
            .push(format!("kept {}: Mezzotint didn't install it", desktop.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok(())
}

/// Removes the icons named after `name`, by their fixed names.
fn remove_files(data: &Path, name: &str, out: &mut Installed) -> io::Result<()> {
    for (path, _) in desktop_files(data, name) {
        match std::fs::remove_file(&path) {
            Ok(()) => out.written.push(path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// `--uninstall-desktop`: removes what the install wrote. The desktop file only when it carries our marker (one the
/// user made by hand is kept), Start at login's autostart entry the same way, the icons by their fixed names, and the `mezzotint://` handler line in
/// `mimeapps.list` when it still names our entry. `written` lists what was removed or changed.
pub fn uninstall_desktop(env: &impl Fn(&str) -> Option<String>) -> io::Result<Installed> {
    let data = data_home(env)?;
    let apps = data.join("applications");
    let mut out = Installed::default();
    remove_entry(&apps.join(desktop_name()), MARKER, &mut out)?;
    remove_files(&data, SCHEME, &mut out)?;
    browsers_step(disconnect_browsers(env), "disconnect", &mut out);
    // Start at login's autostart entry, when it is ours
    if let Some(login) = crate::background::login_item(env) {
        remove_entry(&login, crate::background::login_mark(), &mut out)?;
    }
    let list = config_home(env)?.join("mimeapps.list");
    // a dotfiles setup links mimeapps.list: the file it points to is changed, the link kept
    let list = std::fs::canonicalize(&list).unwrap_or(list);
    match std::fs::read_to_string(&list) {
        Ok(text) => {
            if let Some(kept) = without_our_handler(&text) {
                write_atomic(&list, kept.as_bytes())?;
                out.written.push(list);
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    out.notes
        .push(helper(env, "update-desktop-database", &[apps.as_os_str()]));
    Ok(out)
}

/// The bundle's `Info.plist`: it owns `mezzotint://`, and declares the pictures as one document type with the role
/// `Viewer` and the rank `Alternate`, so Finder lists Mezzotint in "Open With" and never makes it the default. Nothing
/// goes in a recent-documents list: the window never adds one.
#[must_use]
pub fn info_plist(version: &str) -> String {
    let utis: String = PICTURE_UTIS
        .iter()
        .flat_map(|u| ["\n\t\t\t\t<string>", u, "</string>"])
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleExecutable</key>
	<string>{SCHEME}</string>
	<key>CFBundleIdentifier</key>
	<string>{BUNDLE_ID}</string>
	<key>CFBundleName</key>
	<string>{APP_NAME}</string>
	<key>CFBundleDisplayName</key>
	<string>{APP_NAME}</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>{version}</string>
	<key>CFBundleVersion</key>
	<string>{version}</string>
	<key>CFBundleIconFile</key>
	<string>{APP_NAME}</string>
	<key>LSMinimumSystemVersion</key>
	<string>11.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.photography</string>
	<key>CFBundleURLTypes</key>
	<array>
		<dict>
			<key>CFBundleURLName</key>
			<string>{BUNDLE_ID}.send</string>
			<key>CFBundleURLSchemes</key>
			<array>
				<string>{SCHEME}</string>
			</array>
		</dict>
	</array>
	<key>CFBundleDocumentTypes</key>
	<array>
		<dict>
			<key>CFBundleTypeName</key>
			<string>Picture</string>
			<key>CFBundleTypeRole</key>
			<string>Viewer</string>
			<key>LSHandlerRank</key>
			<string>Alternate</string>
			<key>LSItemContentTypes</key>
			<array>{utis}
			</array>
		</dict>
	</array>
</dict>
</plist>
"#
    )
}

/// Builds `<to>/Mezzotint.app` with a copy of `exe`: first complete in `<to>/.Mezzotint.app.tmp`, then swapped in, so an
/// old bundle goes only once the new one is whole. Plain files, so it runs (and is tested) on Linux too.
pub fn write_app_bundle(exe: &Path, to: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let app = to.join(format!("{APP_NAME}.app"));
    let tmp = to.join(format!(".{APP_NAME}.app.tmp"));
    let old = to.join(format!(".{APP_NAME}.app.old"));
    for leftover in [&tmp, &old] {
        remove_dir_if_there(leftover)?;
    }
    let contents = tmp.join("Contents");
    std::fs::create_dir_all(contents.join("MacOS"))?;
    std::fs::create_dir_all(contents.join("Resources"))?;
    std::fs::write(contents.join("Info.plist"), info_plist(env!("CARGO_PKG_VERSION")))?;
    let bin = contents.join("MacOS").join(SCHEME);
    std::fs::copy(exe, &bin)?;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))?;
    std::fs::write(contents.join("Resources").join(format!("{APP_NAME}.icns")), ICNS)?;
    if std::fs::symlink_metadata(&app).is_ok() {
        std::fs::rename(&app, &old)?;
        if let Err(e) = std::fs::rename(&tmp, &app) {
            // the old bundle goes back: a failed install never leaves no app at all
            let _ = std::fs::rename(&old, &app);
            return Err(e);
        }
        remove_dir_if_there(&old)?;
    } else {
        std::fs::rename(&tmp, &app)?;
    }
    Ok(app)
}

fn remove_dir_if_there(dir: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// `--install-app` (macOS only; Linux has `--install-desktop`): the bundle in `to`, else `~/Applications`, then signed ad hoc and, in
/// `~/Applications` only, registered with the system's link register (`lsregister`), so `mezzotint://` links open it at
/// once. A bundle put elsewhere with `--to` (a test's folder, one about to be moved) is left unregistered.
pub fn install_app(env: &impl Fn(&str) -> Option<String>, exe: &Path, to: Option<&Path>) -> io::Result<Installed> {
    if !cfg!(target_os = "macos") {
        return Err(io::Error::other("On Linux use --install-desktop"));
    }
    let register = to.is_none();
    let to = match to {
        Some(dir) => dir.to_path_buf(),
        None => home(env)?.join("Applications"),
    };
    let app = write_app_bundle(exe, &to)?;
    let mut out = Installed::default();
    let flags: [&OsStr; 4] = ["--force".as_ref(), "--sign".as_ref(), "-".as_ref(), app.as_os_str()];
    out.notes.push(helper(env, "codesign", &flags));
    if register {
        out.notes
            .push(helper(env, LSREGISTER, &["-f".as_ref(), app.as_os_str()]));
    }
    let program = app.join("Contents/MacOS").join(SCHEME);
    out.written.push(app);
    // the release bundle is built with --to: only an install for this user connects its browsers, to the bundle's
    // own program (the one run here may be a build folder's)
    if register {
        browsers_step(connect_browsers(env, &program), "connect", &mut out);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str, key: &str) -> Vec<String> {
        let prefix = format!("{key}=");
        text.lines()
            .filter_map(|l| l.strip_prefix(&prefix).map(str::to_string))
            .collect()
    }

    #[test]
    fn desktop_entry_fields() {
        let entry = desktop_entry(Path::new("/opt/my apps/$HOME/mezzotint"));
        assert!(entry.starts_with("[Desktop Entry]\n"));
        for (key, want) in [
            ("Type", "Application"),
            ("Name", "Mezzotint"),
            ("Comment", "Browse, view and download image galleries"),
            ("Icon", "mezzotint"),
            ("Terminal", "false"),
            ("Categories", "Graphics;Viewer;"),
            ("StartupWMClass", "mezzotint"),
            ("X-Mezzotint-Installed", "true"),
        ] {
            assert_eq!(value(&entry, key), [want], "{key}");
        }
        // quoted, `$` escaped by the quoting rules, and that backslash doubled by the string rules
        assert_eq!(value(&entry, "Exec"), [r#""/opt/my apps/\\$HOME/mezzotint" %u"#]);
        assert_eq!(exec_arg(r#"a"b\c`d%e"#), r#""a\\"b\\\\c\\`d%%e""#);
        // a plain path goes in bare, so xdg-open without a desktop session finds the program (install smoke)
        assert_eq!(
            value(&desktop_entry(Path::new("/home/me/.cargo/bin/mezzotint")), "Exec"),
            ["/home/me/.cargo/bin/mezzotint %u"]
        );
        assert_eq!(exec_arg("/a b"), r#""/a b""#);
        assert_eq!(exec_arg(""), r#""""#);
    }

    #[test]
    fn desktop_entry_validates() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("mezzotint.desktop");
        std::fs::write(&path, desktop_entry(Path::new("/opt/my apps/$x/mezzotint"))).unwrap();
        match Command::new("desktop-file-validate").arg(&path).output() {
            Ok(out) => assert!(
                out.status.success() && out.stdout.is_empty(),
                "{}",
                String::from_utf8_lossy(&out.stdout)
            ),
            Err(_) => println!("skipped: desktop-file-validate not on PATH"),
        }
    }

    #[test]
    fn desktop_entry_scheme_and_pictures() {
        let entry = desktop_entry(Path::new("/usr/bin/mezzotint"));
        assert_eq!(
            value(&entry, "MimeType"),
            ["x-scheme-handler/mezzotint;image/jpeg;image/png;image/gif;image/webp;image/jxl;"]
        );
    }

    #[test]
    fn plist_has_scheme_and_alternate_documents() {
        let plist = info_plist("1.2.3");
        // balanced tags: every opening tag has its close, in order
        let mut open = Vec::new();
        for tag in plist.split('<').skip(1).map(|t| t.split('>').next().unwrap()) {
            if tag.starts_with('?') || tag.starts_with('!') || tag.ends_with('/') {
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                assert_eq!(open.pop(), Some(name.to_string()), "{plist}");
            } else {
                open.push(tag.split(' ').next().unwrap().to_string());
            }
        }
        assert!(open.is_empty(), "{open:?}");
        let pair = |k: &str, v: &str| format!("<key>{k}</key>\n\t<string>{v}</string>");
        for (k, v) in [
            ("CFBundleExecutable", "mezzotint"),
            ("CFBundleIdentifier", BUNDLE_ID),
            ("CFBundleName", "Mezzotint"),
            ("CFBundleDisplayName", "Mezzotint"),
            ("CFBundlePackageType", "APPL"),
            ("CFBundleShortVersionString", "1.2.3"),
            ("CFBundleVersion", "1.2.3"),
            ("CFBundleIconFile", "Mezzotint"),
            ("LSMinimumSystemVersion", "11.0"),
            ("LSApplicationCategoryType", "public.app-category.photography"),
        ] {
            assert!(plist.contains(&pair(k, v)), "{k}");
        }
        assert!(plist.contains("<key>NSHighResolutionCapable</key>\n\t<true/>"));
        assert!(plist.contains(&format!(
            "<key>CFBundleURLName</key>\n\t\t\t<string>{BUNDLE_ID}.send</string>"
        )));
        assert!(plist.contains(
            "<key>CFBundleURLSchemes</key>\n\t\t\t<array>\n\t\t\t\t<string>mezzotint</string>\n\t\t\t</array>"
        ));
        assert_eq!(plist.matches("<key>CFBundleDocumentTypes</key>").count(), 1);
        assert!(plist.contains("<key>LSHandlerRank</key>\n\t\t\t<string>Alternate</string>"));
        assert!(!plist.contains("<string>Owner</string>") && !plist.contains("<string>Default</string>"));
        if cfg!(target_os = "macos") {
            let d = tempfile::tempdir().unwrap();
            let path = d.path().join("Info.plist");
            std::fs::write(&path, &plist).unwrap();
            assert!(
                Command::new("plutil")
                    .arg("-lint")
                    .arg(&path)
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }

    #[test]
    fn handler_line_removed_only_when_ours() {
        let text = "[Default Applications]\nimage/png=viewer.desktop;\nx-scheme-handler/mezzotint=io.github.TerrorSquad.Mezzotint.desktop;\n";
        assert_eq!(
            without_our_handler(text).unwrap(),
            "[Default Applications]\nimage/png=viewer.desktop;\n"
        );
        assert_eq!(without_our_handler("x-scheme-handler/mezzotint=other.desktop;\n"), None);
        assert_eq!(
            without_our_handler("image/png=io.github.TerrorSquad.Mezzotint.desktop;\n"),
            None
        );
    }

    #[test]
    fn stable_exe_prefers_path_link() {
        use std::os::unix::fs::symlink;
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        let cellar = root.join("brew/Cellar/mezzotint/1.0/bin");
        std::fs::create_dir_all(&cellar).unwrap();
        let exe = cellar.join("mezzotint");
        std::fs::write(&exe, b"bin").unwrap();
        let (other, linked) = (root.join("other"), root.join("linked"));
        std::fs::create_dir_all(&other).unwrap();
        std::fs::create_dir_all(&linked).unwrap();
        std::fs::write(other.join("mezzotint"), b"bin").unwrap();
        symlink(&exe, linked.join("mezzotint")).unwrap();
        let path = std::env::join_paths(["relative".as_ref(), other.as_path(), linked.as_path()]).unwrap();
        let path = path.into_string().unwrap();
        let env = |k: &str| (k == "PATH").then(|| path.clone());
        assert_eq!(
            stable_exe(&env, &exe),
            linked.join("mezzotint"),
            "a same-named other file is skipped"
        );
        let only_other = other.display().to_string();
        let env = |k: &str| (k == "PATH").then(|| only_other.clone());
        let bin = root.join("brew/bin");
        assert_eq!(stable_exe(&env, &exe), exe, "no link to it: the program itself");
        std::fs::create_dir_all(&bin).unwrap();
        symlink(&exe, bin.join("mezzotint")).unwrap();
        assert_eq!(
            stable_exe(&env, &exe),
            bin.join("mezzotint"),
            "Homebrew's bin/ for a Cellar path"
        );
        assert_eq!(
            stable_exe(&env, Path::new("/nowhere/mezzotint")),
            Path::new("/nowhere/mezzotint")
        );
    }

    #[test]
    fn data_home_needs_absolute() {
        let env = |k: &str| match k {
            "XDG_DATA_HOME" => Some("relative".to_string()),
            "HOME" => Some("/home/u".to_string()),
            _ => None,
        };
        assert_eq!(data_home(&env).unwrap(), Path::new("/home/u/.local/share"));
        assert!(data_home(&|_: &str| None).is_err());
    }
}

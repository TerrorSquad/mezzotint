//! Running with the window closed (ADR 0022): when closing the window keeps Mezzotint running, the per-user
//! `desktop.json`, and start at login.
//!
//! `desktop.json` is plain on purpose: the tray shows before any library opens, so its settings can't wait for a key.
//! It holds two switches and nothing else: no library's name, path, count or anything it contains.
//! The start-at-login file is ours only when it carries our mark; one without it is never changed or removed.

use crate::install::{self, MARKER};
use mezzotint_core::paths::{OWN_DIR, config_dir};
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};

/// The desktop settings: per user, plain, beside the remembered data folder.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesktopPrefs {
    /// Closing the window keeps Mezzotint running in the tray (where there is one, with a library open).
    pub keep_running: bool,
    /// The tray shows the plain dot in a ring instead of Mezzotint's glyph.
    pub plain_tray_icon: bool,
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        DesktopPrefs {
            keep_running: true,
            plain_tray_icon: false,
        }
    }
}

fn file(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(config_dir(env)?.join(OWN_DIR).join("desktop.json"))
}

/// `<config>/mezzotint/desktop.json`, field by field: a missing or bad file or field is its default.
pub fn load(env: &impl Fn(&str) -> Option<String>) -> DesktopPrefs {
    let d = DesktopPrefs::default();
    let Some(v) = file(env)
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    else {
        return d;
    };
    let flag = |k: &str, default: bool| v.get(k).and_then(serde_json::Value::as_bool).unwrap_or(default);
    DesktopPrefs {
        keep_running: flag("keepRunning", d.keep_running),
        plain_tray_icon: flag("plainTrayIcon", d.plain_tray_icon),
    }
}

/// Writes `desktop.json` atomically, plain.
pub fn save(env: &impl Fn(&str) -> Option<String>, p: DesktopPrefs) -> io::Result<()> {
    let f = file(env).ok_or_else(|| io::Error::other("no HOME to keep the desktop settings in"))?;
    install::write_atomic(&f, &serde_json::to_vec(&p).map_err(io::Error::other)?)
}

/// Closing the window keeps Mezzotint running only with a tray a panel shows, the setting on and a library open:
/// with no tray there would be no way back but a new launch, and with no library (Key needed, locked, a
/// conversion) there is nothing to run.
#[must_use]
pub fn keep_running(tray: bool, setting: bool, library_open: bool) -> bool {
    tray && setting && library_open
}

/// The mark in a launch agent, on a line of its own.
const PLIST_MARK: &str = "<key>MezzotintInstalled</key>";
/// The launch agent's label (and file name).
pub const LAUNCH_AGENT: &str = "app.mezzotint.login";

/// Where our start-at-login file goes: Linux's XDG autostart folder, macOS's launch agents. None elsewhere.
#[must_use]
pub fn login_item(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(
            install::home(env)
                .ok()?
                .join(format!("Library/LaunchAgents/{LAUNCH_AGENT}.plist")),
        )
    } else if cfg!(target_os = "linux") {
        Some(install::config_home(env).ok()?.join("autostart/mezzotint.desktop"))
    } else {
        None
    }
}

/// The XDG autostart entry: `exe --background`, marked ours.
#[must_use]
pub fn autostart_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]
Type=Application
Name=Mezzotint
Comment=Starts Mezzotint in the tray
Exec={} --background
Icon=mezzotint
Terminal=false
NoDisplay=true
X-GNOME-Autostart-enabled=true
{MARKER}
",
        install::exec_arg(&exe.to_string_lossy())
    )
}

/// The launch agent: runs `exe --background` at login, marked ours.
#[must_use]
pub fn launch_agent(exe: &Path) -> String {
    let exe = exe
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LAUNCH_AGENT}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{exe}</string>
		<string>--background</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	{PLIST_MARK}
	<true/>
</dict>
</plist>
"#
    )
}

/// The line that marks the start-at-login file as ours, on this platform.
#[must_use]
pub fn login_mark() -> &'static str {
    if cfg!(target_os = "macos") { PLIST_MARK } else { MARKER }
}

fn ours(text: &str) -> bool {
    text.lines().any(|l| l.trim() == login_mark())
}

/// Start at login on or off: our file written (again, the same bytes) or removed. A file there without our mark is
/// never touched: turning it on is refused, turning it off leaves it.
pub fn set_start_at_login(env: &impl Fn(&str) -> Option<String>, exe: &Path, on: bool) -> io::Result<()> {
    let path = login_item(env).ok_or_else(|| io::Error::other("Start at login isn't available here"))?;
    let there = match std::fs::read_to_string(&path) {
        Ok(text) => Some(ours(&text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        // a file that isn't text isn't ours
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Some(false),
        Err(e) => return Err(e),
    };
    match (on, there) {
        (true, Some(false)) => Err(io::Error::other(format!(
            "{} is there and Mezzotint didn't write it",
            path.display()
        ))),
        (true, _) => {
            if exe.to_str().is_none() {
                return Err(io::Error::other("the program's path isn't valid text"));
            }
            let exe = install::stable_exe(env, exe);
            let text = if cfg!(target_os = "macos") {
                launch_agent(&exe)
            } else {
                autostart_entry(&exe)
            };
            install::write_atomic(&path, text.as_bytes())
        }
        (false, Some(true)) => std::fs::remove_file(&path),
        (false, _) => Ok(()),
    }
}

/// Our start-at-login file is there.
#[must_use]
pub fn starts_at_login(env: &impl Fn(&str) -> Option<String>) -> bool {
    login_item(env)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|t| ours(&t))
}

/// Start over (ADR 0028): `desktop.json` goes, and the start-at-login file only when it carries our mark (one
/// without it is never touched). Each is idempotent: gone already is fine.
pub fn forget(env: &impl Fn(&str) -> Option<String>) -> io::Result<()> {
    let gone = |r: io::Result<()>| match r {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    };
    if let Some(f) = file(env) {
        gone(std::fs::remove_file(f))?;
    }
    if let Some(item) = login_item(env)
        && std::fs::read_to_string(&item).is_ok_and(|t| ours(&t))
    {
        gone(std::fs::remove_file(item))?;
    }
    Ok(())
}

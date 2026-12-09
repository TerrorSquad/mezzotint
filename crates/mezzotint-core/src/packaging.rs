//! Which install this is (ADR 0026): native, an AppImage, Homebrew or a build from the source tree.
//! Pure: the environment, the program's path and the file check are passed in, so a test can be any of them. `here`
//! asks the real system.

use std::path::{Path, PathBuf};

/// How Mezzotint was installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// Anything else: `cargo install`, a release archive unpacked by hand, a distribution's own package.
    Native,
    /// Run from an AppImage: `$APPIMAGE`, the image's own path (where it was when it started).
    AppImage { path: PathBuf },
    /// Homebrew's: a formula's program (its `Cellar/` copy) or the cask's app.
    Homebrew,
    /// A build in a source tree's `target/` folder.
    Dev,
}

/// Where Homebrew records the cask, on Apple silicon and on Intel: its program lives in `/Applications/Mezzotint.app`,
/// so only this folder tells a cask install from one copied there by hand.
pub const CASK_MARKS: [&str; 2] = ["/opt/homebrew/Caskroom/mezzotint", "/usr/local/Caskroom/mezzotint"];
/// Which install this is. `exists` says whether a path is there (the cask's marks). An AppImage wins, then
/// the program's own path decides.
pub fn detect(env: &impl Fn(&str) -> Option<String>, exe: &Path, exists: &impl Fn(&Path) -> bool) -> Install {
    if let Some(path) = env("APPIMAGE").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Install::AppImage { path };
    }
    let has = |name: &str| exe.components().any(|c| c.as_os_str() == name);
    if has("Cellar") || (has("Mezzotint.app") && CASK_MARKS.iter().any(|m| exists(Path::new(m)))) {
        return Install::Homebrew;
    }
    let in_target = exe
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|n| n == "target");
    if in_target {
        return Install::Dev;
    }
    Install::Native
}

/// `detect` on the real system: this process's environment and program.
#[must_use]
pub fn here() -> Install {
    let exe = std::env::current_exe().unwrap_or_default();
    detect(&|k: &str| std::env::var(k).ok(), &exe, &|p: &Path| p.exists())
}

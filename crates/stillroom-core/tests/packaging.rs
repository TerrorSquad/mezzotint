//! Which install this is (ADR 0026): `packaging::detect` from an environment, a program path and a file check passed
//! in.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use stillroom_core::packaging::{AUR_MARK, CASK_MARKS, Install, detect};

fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
    let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
    move |k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())
}

fn absent(_: &Path) -> bool {
    false
}

#[test]
fn detect_appimage_homebrew_aur_dev() {
    let usr = Path::new("/usr/bin/stillroom");
    let mount = Path::new("/tmp/.mount_StillXY/usr/bin/stillroom");
    assert_eq!(
        detect(&env(&[("APPIMAGE", "/home/u/Stillroom.AppImage")]), mount, &absent),
        Install::AppImage {
            path: "/home/u/Stillroom.AppImage".into()
        }
    );
    assert_eq!(
        detect(&env(&[("APPIMAGE", "relative.AppImage")]), usr, &absent),
        Install::Native
    );
    let cellar = Path::new("/opt/homebrew/Cellar/stillroom/1.0/bin/stillroom");
    assert_eq!(detect(&env(&[]), cellar, &absent), Install::Homebrew);
    // the cask's app is in /Applications: Homebrew's Caskroom record says it's Homebrew's, not copied by hand
    let app = Path::new("/Applications/Stillroom.app/Contents/MacOS/stillroom");
    let cask = |p: &Path| p == Path::new(CASK_MARKS[0]);
    assert_eq!(detect(&env(&[]), app, &cask), Install::Homebrew);
    assert_eq!(detect(&env(&[]), app, &absent), Install::Native);
    assert_eq!(detect(&env(&[]), usr, &cask), Install::Native, "only the app's program");
    let aur = |p: &Path| p == Path::new(AUR_MARK);
    assert_eq!(detect(&env(&[]), usr, &aur), Install::Aur);
    assert_eq!(detect(&env(&[]), usr, &absent), Install::Native);
    assert_eq!(
        detect(&env(&[]), Path::new("/opt/stillroom"), &aur),
        Install::Native,
        "the mark counts only for /usr/bin's program"
    );
    let dev = Path::new("/home/u/src/stillroom/target/release/stillroom");
    assert_eq!(detect(&env(&[]), dev, &absent), Install::Dev);
    assert_eq!(
        detect(&env(&[]), Path::new("/home/u/.cargo/bin/stillroom"), &absent),
        Install::Native
    );
}

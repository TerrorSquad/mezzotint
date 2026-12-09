//! The AUR package (packaging/aur/stillroom-bin, tools/aur.sh): release-please bumps its `pkgver` with the
//! workspace version (the `x-release-please-version` mark), so a release can't leave it behind.

use std::path::Path;

#[test]
fn pkgbuild_version_matches() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/aur/stillroom-bin/PKGBUILD");
    let text = std::fs::read_to_string(path).unwrap();
    let line = text.lines().find(|l| l.starts_with("pkgver=")).expect("a pkgver line");
    assert!(
        line.ends_with("# x-release-please-version"),
        "release-please finds pkgver by its mark: {line}"
    );
    let version = line["pkgver=".len()..].split([' ', '#']).next().unwrap();
    assert_eq!(version, env!("CARGO_PKG_VERSION"));
}

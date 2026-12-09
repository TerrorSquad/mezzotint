#!/usr/bin/env bash
# The AUR package stillroom-bin (packaging/aur/stillroom-bin/, ADR 0026), from the release's Linux archive.
#   tools/aur.sh bump <tag>        pkgver from the tag, pkgrel 1, the sums (the archive's from the release's .sha256,
#                                  the rest from the tag's own files), .SRCINFO regenerated, then makepkg
#                                  --verifysource against the published release (once the repository is public)
#   tools/aur.sh check [archive]   makepkg and namcap on a local archive (default target/distrib/'s), the working
#                                  tree's desktop file, metainfo, icons and licence list; checksums skipped, and
#                                  .SRCINFO must match the PKGBUILD
# Runs makepkg in an archlinux:base-devel container (Docker: OrbStack, Docker Desktop). The owner pushes the folder to
# ssh://aur@aur.archlinux.org/stillroom-bin.git.
set -euo pipefail
cd "$(dirname "$0")/.."
pkg=packaging/aur/stillroom-bin
appid=io.github.TerrorSquad.Stillroom
assets=crates/stillroom-app/assets
archive_name=stillroom-app-x86_64-unknown-linux-gnu.tar.xz
# The PKGBUILD's `source` (the archive is `source_x86_64`), in its order: repository paths.
files=("packaging/linux/$appid.desktop" "packaging/linux/$appid.metainfo.xml" "$assets/third-party.txt"
  "$assets/icon.svg" "$assets/icon-symbolic.svg")
for s in 16 32 48 64 128 256 512; do files+=("$assets/icon-$s.png"); done

# Runs $1 as an unprivileged user (makepkg refuses root) in an Arch container with $2 mounted at /pkg.
# pacman 7 sandboxes its downloads with seccomp and Landlock, which an emulated amd64 container refuses.
arch() {
  docker run --rm --platform linux/amd64 -v "$2":/pkg archlinux:base-devel bash -euc "
    pacman -Syu --noconfirm --needed --disable-sandbox namcap >/dev/null
    (source /pkg/PKGBUILD && pacman -S --noconfirm --needed --disable-sandbox \"\${depends[@]}\" >/dev/null)
    useradd -m b && cp -r /pkg /home/b/pkg && chown -R b /home/b/pkg && cd /home/b/pkg
    su b -c '$1'
    cp -f .SRCINFO.new /pkg/ 2>/dev/null || true"
}

pkgver() { sed -n 's/^pkgver=\([^ #]*\).*/\1/p' "$pkg/PKGBUILD"; }

case "${1:-}" in
bump)
  tag=${2:?usage: tools/aur.sh bump <tag>}
  version=${tag#v}
  archive_sum=$(gh release download "$tag" -p "$archive_name.sha256" -O - | cut -d' ' -f1)
  sums=()
  for f in "${files[@]}"; do sums+=("$(git show "$tag:$f" | shasum -a 256 | cut -d' ' -f1)"); done
  ARCHIVE="$archive_sum" SUMS="${sums[*]}" VERSION="$version" perl -0pi -e '
    s/^pkgver=[^ #]*/pkgver=$ENV{VERSION}/m; s/^pkgrel=.*$/pkgrel=1/m;
    my @s = split / /, $ENV{SUMS};
    my $list = join("\n" . " " x 12, map { "\x27$_\x27" } @s);
    s/^sha256sums=\([^)]*\)/sha256sums=($list)/m;
    s/^sha256sums_x86_64=\([^)]*\)/sha256sums_x86_64=(\x27$ENV{ARCHIVE}\x27)/m;' "$pkg/PKGBUILD"
  arch 'makepkg --printsrcinfo > .SRCINFO.new && makepkg --verifysource' "$PWD/$pkg"
  mv "$pkg/.SRCINFO.new" "$pkg/.SRCINFO"
  echo "stillroom-bin $version: review git diff $pkg, then push it to the AUR"
  ;;
check)
  archive=${2:-target/distrib/$archive_name}
  [ -f "$archive" ] || { echo "no archive at $archive (dist build, or pass one)" >&2; exit 1; }
  version=$(pkgver)
  stage=$PWD/target/aur
  rm -rf "$stage" && mkdir -p "$stage"
  cp "$pkg/PKGBUILD" "$pkg/.SRCINFO" "$stage/"
  cp "$archive" "$stage/stillroom-bin-$version-x86_64.tar.xz"
  # the PKGBUILD's local names for each source, in the same order as $files
  names=("$appid-$version.desktop" "$appid-$version.metainfo.xml" "third-party-$version.txt" "icon-$version.svg"
    "icon-symbolic-$version.svg")
  for s in 16 32 48 64 128 256 512; do names+=("icon-$s-$version.png"); done
  for i in "${!files[@]}"; do
    if [ -f "${files[$i]}" ]; then
      cp "${files[$i]}" "$stage/${names[$i]}"
    else
      echo "warning: ${files[$i]} doesn't exist yet: an empty stand-in is packaged" >&2
      : >"$stage/${names[$i]}"
    fi
  done
  arch 'set -e; makepkg --printsrcinfo | diff -u .SRCINFO - && echo ".SRCINFO matches"
    makepkg -f --skipchecksums --noconfirm >/dev/null
    echo "== namcap PKGBUILD"; namcap PKGBUILD
    echo "== namcap package"; namcap -i ./*.pkg.tar.zst
    echo "== files"; tar -tf ./*.pkg.tar.zst | grep -v "/$" | sort' "$stage"
  ;;
*)
  echo "usage: tools/aur.sh bump <tag> | check [archive]" >&2
  exit 2
  ;;
esac

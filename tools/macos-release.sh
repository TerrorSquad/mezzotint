#!/usr/bin/env bash
# The macOS half of a release, run by hand on a Mac once the Release workflow has published the tag (CI builds only
# Linux, to spare macOS minutes): builds Stillroom for Apple silicon and Intel from the tag, packs Stillroom.app per
# architecture (signed ad hoc, ADR 0026), uploads Stillroom-<version>-macos-<arch>.zip and its .sha256 to the release,
# adds the macOS rows to the release notes and pushes the filled cask to TerrorSquad/homebrew-tap.
#   tools/macos-release.sh v1.2.3
# Needs: rustup, gh (signed in, write access here), git with push access to the tap. Builds in a clean worktree of
# the tag under target/macos-release/, so the checkout you work in is left alone.
set -euo pipefail
tag=${1:?usage: tools/macos-release.sh v1.2.3}
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "macos-release: '$tag' isn't a release tag" >&2; exit 2; }
[ "$(uname -s)" = Darwin ] || { echo "macos-release: run it on a Mac" >&2; exit 2; }
version=${tag#v}
repo=TerrorSquad/stillroom
cd "$(dirname "$0")/.."
root=$PWD
work=$root/target/macos-release/$tag
rm -rf "$work"
mkdir -p "$work/out"
git fetch -q origin "refs/tags/$tag:refs/tags/$tag"
git worktree add -q --detach "$work/src" "$tag"
trap 'git -C "$root" worktree remove --force "$work/src" 2>/dev/null || true' EXIT

# the Rust mise.toml pins, both targets
rust=$(sed -n 's/^rust = { version = "\([^"]*\)".*/\1/p' "$work/src/mise.toml")
rustup toolchain install "$rust" --profile minimal --no-self-update \
  --target aarch64-apple-darwin --target x86_64-apple-darwin
export RUSTUP_TOOLCHAIN=$rust
STILLROOM_BUILD_COMMIT=$(git rev-parse "$tag^{commit}")
export STILLROOM_BUILD_COMMIT

for arch in aarch64 x86_64; do
  target=$arch-apple-darwin
  (cd "$work/src" && cargo build --release --locked --target "$target" -p stillroom-app --bin stillroom --bin stillroom-cli)
done

# Stillroom.app per architecture: the bundle `stillroom --install-app` writes (by this Mac's own build), each
# architecture's two binaries put in, then signed ad hoc again, the CLI first (nested code)
host=$(uname -m | sed 's/arm64/aarch64/')
for arch in aarch64 x86_64; do
  bins=$work/src/target/$arch-apple-darwin/release
  "$work/src/target/$host-apple-darwin/release/stillroom" --install-app --to "$work/out/$arch"
  app=$work/out/$arch/Stillroom.app
  install -m 755 "$bins/stillroom" "$bins/stillroom-cli" "$app/Contents/MacOS/"
  codesign --force --sign - "$app/Contents/MacOS/stillroom-cli"
  codesign --force --sign - "$app"
  codesign --verify --strict --deep "$app"
  lipo -archs "$app/Contents/MacOS/stillroom" | grep -qx "${arch/aarch64/arm64}"
  zip=Stillroom-$version-macos-$arch.zip
  ditto -c -k --keepParent "$app" "$work/out/$zip"
  (cd "$work/out" && shasum -a 256 "$zip" >"$zip.sha256")
done
gh release upload "$tag" --repo "$repo" --clobber "$work"/out/Stillroom-*-macos-*.zip*

# the release notes: the macOS rows above the Linux one, once
notes=$(gh release view "$tag" --repo "$repo" --json body --jq .body)
if ! grep -q "macos-aarch64.zip" <<<"$notes"; then
  url="https://github.com/$repo/releases/download/$tag"
  rows="| macOS, Apple silicon | \`brew install --cask terrorsquad/tap/stillroom\`, or [Stillroom-$version-macos-aarch64.zip]($url/Stillroom-$version-macos-aarch64.zip) |
| macOS, Intel | \`brew install --cask terrorsquad/tap/stillroom\`, or [Stillroom-$version-macos-x86_64.zip]($url/Stillroom-$version-macos-x86_64.zip) |"
  awk -v rows="$rows" '{ print } /^\| --- \| --- \|$/ && !done { print rows; done = 1 }' <<<"$notes" \
    | sed 's/^Every file has/The macOS app isn'"'"'t signed by an Apple Developer ID: open it the first time with right-click › Open. Every file has/' \
    >"$work/notes.md"
  gh release edit "$tag" --repo "$repo" --notes-file "$work/notes.md"
fi

# the cask
sha() { cut -d' ' -f1 "$work/out/Stillroom-$version-macos-$1.zip.sha256"; }
git clone -q git@github.com:TerrorSquad/homebrew-tap.git "$work/tap"
mkdir -p "$work/tap/Casks"
sed -e '/^#/d' -e "s/@VERSION@/$version/" -e "s/@SHA256_AARCH64@/$(sha aarch64)/" -e "s/@SHA256_X86_64@/$(sha x86_64)/" \
  "$work/src/packaging/homebrew/stillroom.rb.in" >"$work/tap/Casks/stillroom.rb"
if grep -n '@[A-Z0-9_]*@' "$work/tap/Casks/stillroom.rb"; then echo "macos-release: an unfilled placeholder" >&2; exit 1; fi
cd "$work/tap"
git add Casks/stillroom.rb
if git diff --cached --quiet; then
  echo "macos-release: the cask is already $version"
else
  git commit -q -m "stillroom $version"
  git push -q
fi
echo "macos-release: $tag's macOS zips are on the release and the cask is $version"

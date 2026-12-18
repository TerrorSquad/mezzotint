#!/usr/bin/env bash
# The macOS half of a release, once the Release workflow has published the tag: builds Mezzotint for Apple silicon
# from the tag (no Intel build since 0.5.0: ADR 0026, amended 2026-12-10), packs Mezzotint.app (signed ad hoc), uploads
# Mezzotint-<version>-macos-aarch64.zip and its .sha256 to the release, adds the macOS rows to the release notes and
# pushes the filled cask to TerrorSquad/homebrew-tap.
#   tools/macos-release.sh v1.2.3
# Release extras' macos job runs it on GitHub's macos-15 runner (ADR 0026, amended 2026-12-12); by hand on a Mac it is
# the fallback. Needs: rustup, gh (signed in, write access here) and push access to the tap: with TAP_DEPLOY_KEY set (CI's
# secret, the private half of homebrew-tap's write deploy key), else git's own SSH access. Builds in a clean
# worktree of the tag under target/macos-release/, so the checkout it runs from is left alone.
set -euo pipefail
tag=${1:?usage: tools/macos-release.sh v1.2.3}
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "macos-release: '$tag' isn't a release tag" >&2; exit 2; }
[ "$(uname -s)" = Darwin ] || { echo "macos-release: run it on a Mac" >&2; exit 2; }
version=${tag#v}
repo=TerrorSquad/mezzotint
cd "$(dirname "$0")/.."
root=$PWD
work=$root/target/macos-release/$tag
rm -rf "$work"
git worktree prune
mkdir -p "$work/out"
git fetch -q origin "refs/tags/$tag:refs/tags/$tag"
git worktree add -q --detach "$work/src" "$tag"
trap 'git -C "$root" worktree remove --force "$work/src" 2>/dev/null || true' EXIT

# the Rust mise.toml pins, for Apple silicon
rust=$(sed -n 's/^rust = { version = "\([^"]*\)".*/\1/p' "$work/src/mise.toml")
rustup toolchain install "$rust" --profile minimal --no-self-update \
  --target aarch64-apple-darwin
export RUSTUP_TOOLCHAIN=$rust
MEZZOTINT_BUILD_COMMIT=$(git rev-parse "$tag^{commit}")
export MEZZOTINT_BUILD_COMMIT

# Not --locked, like dist's Linux build: every dependency stays as Cargo.lock pins it, but a lock whose workspace
# crates lag the tag's version (v0.2.0's: release-please bumped only two of them then) is brought up to date in place
# instead of stopping the build.
# the `dist` profile, as dist's Linux build: fat LTO and stripped (131 MB unstripped `--release`, 75 MB so)
for arch in aarch64; do
  target=$arch-apple-darwin
  (cd "$work/src" && cargo build --profile dist --target "$target" -p mezzotint-app --bin mezzotint)
done

# Mezzotint.app: the bundle `mezzotint --install-app` writes (by this Mac's own build), the program put in and
# `mezzotint-cli` beside it as a symlink (the same program is the command line under that name: one copy of the
# library, not two), then signed ad hoc again
host=$(uname -m | sed 's/arm64/aarch64/')
for arch in aarch64; do
  bins=$work/src/target/$arch-apple-darwin/dist
  "$work/src/target/$host-apple-darwin/dist/mezzotint" --install-app --to "$work/out/$arch"
  app=$work/out/$arch/Mezzotint.app
  install -m 755 "$bins/mezzotint" "$app/Contents/MacOS/"
  ln -sf mezzotint "$app/Contents/MacOS/mezzotint-cli"
  codesign --force --sign - "$app"
  codesign --verify --strict --deep "$app"
  lipo -archs "$app/Contents/MacOS/mezzotint" | grep -qx "${arch/aarch64/arm64}"
  zip=Mezzotint-$version-macos-$arch.zip
  ditto -c -k --keepParent "$app" "$work/out/$zip"
  (cd "$work/out" && shasum -a 256 "$zip" >"$zip.sha256")
  # the disk image for people who don't use Homebrew: the app beside a link to Applications, one drag to install
  # (no styled window: that needs Finder scripting, unreliable on a CI runner); LZFSE-compressed, macOS 10.11 on
  stage=$work/out/dmg-$arch
  rm -rf "$stage" && mkdir -p "$stage"
  ditto "$app" "$stage/Mezzotint.app"
  ln -s /Applications "$stage/Applications"
  dmg=Mezzotint-$version-macos-$arch.dmg
  hdiutil create -quiet -volname Mezzotint -srcfolder "$stage" -ov -format ULFO "$work/out/$dmg"
  hdiutil verify -quiet "$work/out/$dmg"
  # and under a name without the version, so the site can always link the newest (as the AppImage's)
  cp "$work/out/$dmg" "$work/out/Mezzotint-macos-$arch.dmg"
  (cd "$work/out" && for f in "$dmg" "Mezzotint-macos-$arch.dmg"; do shasum -a 256 "$f" >"$f.sha256"; done)
done
gh release upload "$tag" --repo "$repo" --clobber "$work"/out/Mezzotint-*-macos-*.zip* "$work"/out/Mezzotint-*macos-*.dmg*

# the release notes: the macOS rows above the Linux one, once
notes=$(gh release view "$tag" --repo "$repo" --json body --jq .body)
if ! grep -q "macos-aarch64.zip" <<<"$notes"; then
  url="https://github.com/$repo/releases/download/$tag"
  rows="| macOS, Apple silicon | [Mezzotint-$version-macos-aarch64.dmg]($url/Mezzotint-$version-macos-aarch64.dmg) (open it, drag Mezzotint to Applications), \`brew install --cask terrorsquad/tap/mezzotint\`, or [the zip]($url/Mezzotint-$version-macos-aarch64.zip) |"
  # through the environment: macOS's awk refuses a newline in a -v value
  ROWS=$rows awk '{ print } /^\| --- \| --- \|$/ && !done { print ENVIRON["ROWS"]; done = 1 }' <<<"$notes" \
    | sed 's|^Every file has|The macOS app isn'"'"'t signed by an Apple Developer ID: the first time, click Open Anyway in System Settings › Privacy \& Security, or run `xattr -dr com.apple.quarantine /Applications/Mezzotint.app`. Every file has|' \
    >"$work/notes.md"
  gh release edit "$tag" --repo "$repo" --notes-file "$work/notes.md"
fi

# the cask, from this checkout's template (packaging, not the build: a fix to it reaches an existing tag)
sha() { cut -d' ' -f1 "$work/out/Mezzotint-$version-macos-$1.zip.sha256"; }
tap=git@github.com:TerrorSquad/homebrew-tap.git
if [ -n "${TAP_DEPLOY_KEY:-}" ]; then
  # CI: the tap's write deploy key, in a 0600 file only for this push, and only GitHub's published ed25519 host key
  # (docs.github.com, "GitHub's SSH key fingerprints") trusted
  sshdir=$(mktemp -d)
  trap 'rm -rf "$sshdir"; git -C "$root" worktree remove --force "$work/src" 2>/dev/null || true' EXIT
  (umask 077 && printf '%s\n' "$TAP_DEPLOY_KEY" >"$sshdir/key")
  echo "github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl" >"$sshdir/known_hosts"
  export GIT_SSH_COMMAND="ssh -i $sshdir/key -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$sshdir/known_hosts"
elif [ "${GITHUB_ACTIONS:-}" = true ]; then
  echo "macos-release: the zip and notes are on the release, but the cask can't be pushed: no TAP_DEPLOY_KEY secret." >&2
  echo "Add the private half of homebrew-tap's write deploy key:" >&2
  echo "  gh secret set TAP_DEPLOY_KEY -R $repo < <key file>" >&2
  echo "then run Release extras again with $tag." >&2
  exit 1
fi
git clone -q "$tap" "$work/tap"
if ! git -C "$work/tap" config user.email >/dev/null; then # a fresh runner has no identity
  git -C "$work/tap" config user.name "github-actions[bot]"
  git -C "$work/tap" config user.email "41898282+github-actions[bot]@users.noreply.github.com"
fi
mkdir -p "$work/tap/Casks"
sed -e '/^#/d' -e "s/@VERSION@/$version/" -e "s/@SHA256_AARCH64@/$(sha aarch64)/" \
  "$root/packaging/homebrew/mezzotint.rb.in" >"$work/tap/Casks/mezzotint.rb"
if grep -n '@[A-Z0-9_]*@' "$work/tap/Casks/mezzotint.rb"; then echo "macos-release: an unfilled placeholder" >&2; exit 1; fi
cd "$work/tap"
git add Casks/mezzotint.rb
if git diff --cached --quiet; then
  echo "macos-release: the cask is already $version"
else
  git commit -q -m "mezzotint $version"
  git push -q
fi
echo "macos-release: $tag's macOS zips are on the release and the cask is $version"

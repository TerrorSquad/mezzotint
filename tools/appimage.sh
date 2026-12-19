#!/usr/bin/env bash
# The AppImage (ADR 0026, decision 2): target/appimage/Mezzotint-<version>-x86_64.AppImage and its .sha256.
#
#   tools/appimage.sh            compiles `mezzotint` and `mezzotint-cli` (release, the `cli` feature as dist builds
#                                them) in an Ubuntu 22.04 container, so glibc 2.35 is the floor whatever this machine
#                                runs, into target/linux-2204/ (kept: reruns compile only what changed; sccache shared
#                                with tools/smoke/linux.sh), then packs them here
#   tools/appimage.sh build      the same where it runs (CI on ubuntu-22.04); with MEZZOTINT_BIN_DIR set it packs the
#                                binaries found there (dist's) instead of compiling
#   tools/appimage.sh metainfo   appstreamcli validate --pedantic on packaging/linux/ (appstream 1.0 or later: this
#                                machine's, else an Ubuntu 24.04 container's)
#   tools/appimage.sh pins       appimage_tool_digest_pinned: the tool and runtime are tagged releases with a SHA-256
#   tools/appimage.sh stage BINS OUT  the program from BINS into OUT/usr/bin with the libraries below in OUT/usr/lib
#                                (this system's, as the program finds them: Ubuntu 22.04's), found through its RUNPATH
#   tools/appimage.sh in-2204 'cmd'  runs cmd in that 22.04 build image over this checkout (tools/smoke/appimage.sh
#                                builds the fake site and the fixture library with it)
#
# appimagetool and the type 2 runtime are downloaded once from their pinned release addresses into
# ~/.cache/mezzotint/appimage/ ($XDG_CACHE_HOME) and checked against their pinned SHA-256 every time they are used.
# AppDir: AppRun (a link to usr/bin/mezzotint; the runtime sets $APPIMAGE, which --install-desktop writes into the
# entry's Exec), usr/bin/{mezzotint,mezzotint-cli}, the desktop file and metainfo from packaging/linux/, the icons
# under the app id. The Vulkan loader, Mesa, libxcb and the Wayland libraries are the host's; libxkbcommon,
# libxkbcommon-x11 and libxcb-xkb come inside (`bundled`): not every system has the x11 one (the AppImage catalog's
# test system hasn't), and they read the host's keyboard data. No update information (no
# zsync): the update check tells the owner a release exists. Nothing is written on the owner's machine on first run.
set -euo pipefail
cd "$(dirname "$0")/.."

app_id=io.github.TerrorSquad.Mezzotint
# pinned: a tagged release each, never `continuous`; a new pin's digest is GitHub's own for the asset
# (`gh api repos/AppImage/appimagetool/releases/tags/<tag>`, `.assets[].digest`)
tool_url=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
tool_sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
runtime_url=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
cache=${XDG_CACHE_HOME:-$HOME/.cache}/mezzotint/appimage

fail() { echo "appimage: $*" >&2; exit 1; }

# appimage_tool_digest_pinned
pins() {
  local url sha
  for url in "$tool_url" "$runtime_url"; do
    [[ $url =~ ^https://github\.com/AppImage/[a-z0-9-]+/releases/download/[0-9.]+/[A-Za-z0-9._-]+$ ]] ||
      fail "$url is not a pinned release"
  done
  for sha in "$tool_sha" "$runtime_sha"; do
    [[ $sha =~ ^[0-9a-f]{64}$ ]] || fail "'$sha' is not a SHA-256"
  done
  echo "appimage: appimage_tool_digest_pinned ok" >&2
}

# downloads once into the cache, and checks the digest every time it is used
fetch() {
  local url=$1 sha=$2 file
  file=$cache/$(basename "$url")
  if [ ! -f "$file" ]; then
    mkdir -p "$cache"
    curl -fsSL --retry 3 -o "$file.part" "$url"
    mv "$file.part" "$file"
  fi
  echo "$sha  $file" | sha256sum -c --quiet - >&2 || { rm -f "$file"; fail "$file doesn't match its pinned SHA-256"; }
  chmod +x "$file"
  printf '%s' "$file"
}

# what the program links that a system may lack, as their sonames (libxcb-xkb: libxkbcommon-x11's own)
bundled=(libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1)

# the program from $1 into $2/usr/bin, the bundled libraries beside it in $2/usr/lib, each finding the others there
stage() {
  local bins=$1 out=$2 lib path
  [ -x "$bins/mezzotint" ] || fail "no $bins/mezzotint"
  rm -rf "$out"
  mkdir -p "$out/usr/bin" "$out/usr/lib"
  install -m755 "$bins/mezzotint" "$out/usr/bin/"
  patchelf --set-rpath '$ORIGIN/../lib' "$out/usr/bin/mezzotint"
  for lib in "${bundled[@]}"; do
    # where the program itself finds it (ldd lists what its libraries need too)
    path=$(ldd "$bins/mezzotint" | awk -v l="$lib" '$1 == l { print $3; exit }')
    [ -f "$path" ] || fail "$lib isn't installed here"
    install -m644 "$(readlink -f "$path")" "$out/usr/lib/$lib"
    patchelf --set-rpath '$ORIGIN' "$out/usr/lib/$lib"
  done
}

# a file into place, its folder made first (BSD install has no -D)
put() { mkdir -p "$(dirname "$2")" && install -m644 "$1" "$2"; }

# the AppDir from a staged tree in $1 (`stage`), then the image
pack() {
  local staged=$1 version out=target/appimage dir=target/appimage/AppDir b s
  version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
  [ -x "$staged/usr/bin/mezzotint" ] || fail "no $staged/usr/bin/mezzotint"
  rm -rf "$dir"
  mkdir -p "$dir/usr/bin" "$dir/usr/lib" "$dir/usr/share/applications" "$dir/usr/share/metainfo"
  install -m755 "$staged/usr/bin/mezzotint" "$dir/usr/bin/"
  cp -a "$staged/usr/lib/." "$dir/usr/lib/"
  # the command line is the same program under another name (docs/cli.md): no second copy of the library
  ln -s mezzotint "$dir/usr/bin/mezzotint-cli"
  ln -s usr/bin/mezzotint "$dir/AppRun"
  install -m644 "packaging/linux/$app_id.desktop" "$dir/usr/share/applications/"
  install -m644 "packaging/linux/$app_id.metainfo.xml" "$dir/usr/share/metainfo/"
  ln -s "usr/share/applications/$app_id.desktop" "$dir/$app_id.desktop"
  local assets=crates/mezzotint-app/assets
  for s in 16 22 24 32 48 64 128 256 512; do
    put "$assets/icon-$s.png" "$dir/usr/share/icons/hicolor/${s}x$s/apps/$app_id.png"
  done
  put "$assets/icon.svg" "$dir/usr/share/icons/hicolor/scalable/apps/$app_id.svg"
  put "$assets/icon-symbolic.svg" "$dir/usr/share/icons/hicolor/symbolic/apps/$app_id-symbolic.svg"
  ln -s "usr/share/icons/hicolor/256x256/apps/$app_id.png" "$dir/$app_id.png"
  ln -s "$app_id.png" "$dir/.DirIcon"
  desktop-file-validate "$dir/usr/share/applications/$app_id.desktop"

  local tool runtime image=$out/Mezzotint-$version-x86_64.AppImage
  tool=$(fetch "$tool_url" "$tool_sha")
  runtime=$(fetch "$runtime_url" "$runtime_sha")
  rm -f "$image" "$image.sha256"
  # Run without FUSE (a container has none): the tool from its own extracted copy. ARCH, or it reads the ELF and stops
  # at two binaries. --no-appstream: `metainfo` validates with a newer appstream than the tool's. On GitHub Actions the
  # tool would guess zsync update information from GITHUB_REPOSITORY: unset, there is none (decision 2).
  env -u GITHUB_ACTIONS -u GITHUB_REPOSITORY ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 \
    "$tool" --no-appstream --runtime-file "$runtime" "$dir" "$image" >&2
  (cd "$out" && sha256sum "$(basename "$image")" >"$(basename "$image").sha256")
  echo "appimage: $image ($(du -h "$image" | cut -f1))"
}

metainfo() {
  local p=packaging/linux
  if command -v appstreamcli >/dev/null && appstreamcli --version | grep -q 'version: [1-9]'; then
    appstreamcli validate --pedantic --no-net "$p/$app_id.metainfo.xml"
    desktop-file-validate "$p/$app_id.desktop"
  else
    # 22.04's appstream (0.15) predates <developer>
    docker run --rm -v "$PWD/$p":/p:ro ubuntu:24.04 bash -euc '
      apt-get update -qq >/dev/null && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq appstream \
        desktop-file-utils >/dev/null 2>&1
      appstreamcli validate --pedantic --no-net /p/'"$app_id"'.metainfo.xml
      desktop-file-validate /p/'"$app_id"'.desktop'
  fi
}

# tools/smoke/Dockerfile on Ubuntu 22.04: the same packages and toolchain as the window smoke's
image() {
  local ctx=target/appimage/image name=mezzotint-smoke-2204
  mkdir -p "$ctx"
  awk '/^\[/{p=($0=="[tools]")} p' mise.toml >"$ctx/mise.toml"
  docker build -q --build-arg BASE=ubuntu:22.04 -t "$name" -f tools/smoke/Dockerfile "$ctx" >/dev/null
  printf '%s' "$name"
}

# runs $1 (a bash script) in the 22.04 image over this checkout; what it builds lands in target/linux-2204/, handed
# back to this machine's user
in_2204() {
  local name
  name=$(image)
  mkdir -p target/linux-2204
  docker run --rm -v "$PWD":/src -w /src -v mezzotint-cargo:/root/.cargo/registry -v mezzotint-sccache:/sccache \
    -e SCCACHE_DIR=/sccache -e SCCACHE_CACHE_SIZE=20G -e MEZZOTINT_SCCACHE=1 -e CI=1 \
    -e CARGO_TARGET_DIR=/src/target/linux-2204 -e MISE_IGNORED_CONFIG_PATHS=/src/mise.local.toml \
    "$name" bash -euc "mise trust -q; trap 'chown -R $(id -u):$(id -g) /src/target/linux-2204' EXIT; $1"
}

compile='cargo build -q --release -p mezzotint-app --bins'

case ${1:-} in
  build)
    pins
    if [ -n "${MEZZOTINT_BIN_DIR:-}" ]; then
      stage "$MEZZOTINT_BIN_DIR" target/appimage/staged
    else
      $compile
      stage "${CARGO_TARGET_DIR:-target}/release" target/appimage/staged
    fi
    pack target/appimage/staged
    ;;
  stage) stage "$2" "$3" ;;
  pins) pins ;;
  metainfo) metainfo ;;
  image) image ;;
  in-2204) in_2204 "$2" ;;
  "")
    pins
    metainfo
    in_2204 "mise exec -- $compile && tools/appimage.sh stage target/linux-2204/release target/linux-2204/staged"
    pack target/linux-2204/staged
    ;;
  *) fail "usage: tools/appimage.sh [build|stage|metainfo|pins|image]" ;;
esac

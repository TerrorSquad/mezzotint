#!/usr/bin/env bash
# The AppImage under Xvfb (ADR 0026, decision 2), in ubuntu:22.04 and debian:12 containers with lavapipe: the
# image's binaries load on that system's libraries, `--version` and `--help` answer, the window opens on the smoke
# fixture library (target/smoke/x-appimage-<distro>.png) and integrates nothing by itself (no desktop entry, icons,
# scheme handler or autostart entry until the owner asks), `--install-desktop` from it writes the image's own path
# into the entry's Exec, a mezzotint:// link through xdg-open reaches the one window as one ticked arrival row and
# asks the site for nothing (x-appimage-arrival-<distro>.png), and `--uninstall-desktop` takes the entry away. No FUSE
# in a container: everything runs with APPIMAGE_EXTRACT_AND_RUN=1, as `--appimage-extract-and-run` does.
#
# Needs Docker. The AppImage is built first when missing (tools/appimage.sh); the fake site and the fixture library
# are built in that script's Ubuntu 22.04 image, into target/linux-2204/. The two run images
# (mezzotint-appimage-run:<distro>: the distro, its X, Vulkan and font libraries, Xvfb, xdotool, ImageMagick and
# xdg-utils, nothing of Mezzotint's build) are kept between runs, one tag each.
# VK_ICD_FILENAMES beside VK_DRIVER_FILES: 22.04's Vulkan loader (1.3.204) predates the newer name.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -f "target/appimage/Mezzotint-$version-x86_64.AppImage" ] || tools/appimage.sh
out=target/smoke
smoke=target/appimage/smoke
mkdir -p "$out"
rm -rf "$smoke"
mkdir -p "$smoke"

tools/appimage.sh in-2204 '
  mise exec -- cargo build -q -p mezzotint-fake-site --example serve
  rm -rf target/linux-2204/appimage-fixture && mkdir -p target/linux-2204/appimage-fixture
  SMOKE_FIXTURE=/src/target/linux-2204/appimage-fixture mise exec -- \
    cargo test -q -p mezzotint-app --test smoke -- --ignored make_fixture >/dev/null'

# runs inside each container, under xvfb-run, as this machine's user
cat >"$smoke/run.sh" <<'INNER'
#!/usr/bin/env bash
set -euo pipefail
distro=$1 out=/src/target/smoke
fail() { echo "appimage[$distro]: $*" >&2; exit 1; }
say() { echo "appimage[$distro]: $*"; }
work=$(mktemp -d)
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true; wait 2>/dev/null || true; rm -rf "$work"' EXIT
cp /src/target/appimage/Mezzotint-*-x86_64.AppImage "$work/"
app=$(ls "$work"/Mezzotint-*-x86_64.AppImage)
cp -r /src/target/linux-2204/appimage-fixture "$work/lib"
data=$work/lib/data
home=$work/home
mkdir -p "$home/data" "$home/config" "$home/cache" "$home/run"
chmod 700 "$home/run"
: >"$work/empty.env"
lvp=$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' | head -1)
[ -n "$lvp" ] || fail "lavapipe not found"

export HOME=$home XDG_DATA_HOME=$home/data XDG_CONFIG_HOME=$home/config XDG_CACHE_HOME=$home/cache \
  XDG_RUNTIME_DIR=$home/run XDG_DATA_DIRS=/usr/local/share:/usr/share XDG_CONFIG_DIRS=/etc/xdg \
  MEZZOTINT_DATA_DIR=$data MEZZOTINT_ENV_FILE=$work/empty.env MEZZOTINT_ALLOW_PRIVATE_NETWORK=1 \
  VK_DRIVER_FILES=$lvp VK_ICD_FILENAMES=$lvp BROWSER=false APPIMAGE_EXTRACT_AND_RUN=1 TMPDIR=$work \
  MESA_SHADER_CACHE_DISABLE=true

# the desktop integration an AppImage must not do by itself: a menu entry, icons, a scheme handler, start at login
# (Mezzotint's own config, the remembered data folder, is written as by any install)
written() { find "$home/data" "$home/config" -mindepth 1 -not -type d -not -path "$home/config/mezzotint/*" | sort; }
# the Mezzotint processes: the runtime (the image's path) and the program it extracted
count() { pgrep -fc "$app|$work/appimage_extracted_" || true; }

# 1. the binaries load on this system's libraries
(cd "$work" && "$app" --appimage-extract >/dev/null)
for b in "$work"/squashfs-root/usr/bin/mezzotint "$work"/squashfs-root/usr/bin/mezzotint-cli; do
  missing=$(ldd "$b" | grep 'not found' || true)
  [ -z "$missing" ] || fail "$(basename "$b"): $missing"
  # the bundled ones from inside the image (this system lacks libxkbcommon-x11, as the catalog's test system does)
  ldd "$b" | grep -q 'libxkbcommon-x11.so.0 => .*/squashfs-root/usr/lib/' || fail "$(basename "$b"): libxkbcommon-x11 isn't the bundled one"
done
rm -rf "$work/squashfs-root"

# 2. --version and --help, from the image
v=$("$app" --version) || fail "--version failed"
[ "$v" = "mezzotint $(basename "$app" | sed 's/^Mezzotint-\(.*\)-x86_64.AppImage$/\1/')" ] || fail "--version said '$v'"
"$app" --help | grep -q -- '--install-desktop' || fail "--help doesn't list --install-desktop"
# the command line: the same program, run by its symlink's name
(cd "$work" && "$app" --appimage-extract >/dev/null)
"$work"/squashfs-root/usr/bin/mezzotint-cli --help | grep -q '^usage: mezzotint-cli' || fail "mezzotint-cli isn't the command line"
rm -rf "$work/squashfs-root"
say "$v; --help ok; mezzotint-cli ok"

# 3. the window, on the fixture library
"$app" >"$out/x-appimage-$distro.log" 2>&1 &
pids+=($!)
wid=$(timeout 90 xdotool search --sync --name '^Mezzotint$' | head -1) || fail "the window never appeared"
xdotool windowmove "$wid" 0 0 windowsize "$wid" 1280 800
sleep 4
import -window root "$out/x-appimage-$distro.png"
# a drawn window has the sidebar, tiles and text: far from one flat colour
spread=$(convert "$out/x-appimage-$distro.png" -colorspace gray -format '%[fx:int(1000*standard_deviation)]' info:)
[ "$spread" -gt 20 ] || fail "the window looks blank (spread $spread)"
say "window drawn (x-appimage-$distro.png, spread $spread)"

# 4. no desktop integration before the owner asks
w=$(written)
[ -z "$w" ] || fail "running it wrote: $w"
say "no menu entry, icons or handler written on first run"

# 5. --install-desktop from the image: the entry runs the AppImage itself
"$app" --install-desktop >/dev/null
entry=$XDG_DATA_HOME/applications/io.github.TerrorSquad.Mezzotint.desktop
[ -f "$entry" ] || fail "no entry at $entry"
desktop-file-validate "$entry" || fail "the entry doesn't validate"
exec_line=$(sed -n 's/^Exec=//p' "$entry")
# quoted only when the path needs it (install::exec_arg)
[ "$exec_line" = "$app %u" ] || [ "$exec_line" = "\"$app\" %u" ] || fail "the entry's Exec is '$exec_line', not $app %u"
handler=$(xdg-mime query default x-scheme-handler/mezzotint)
[ "$handler" = io.github.TerrorSquad.Mezzotint.desktop ] || fail "the mezzotint:// handler is '$handler'"
say "--install-desktop: Exec=$exec_line"

# 6. a link through xdg-open reaches the one window, as one ticked row, with no request
/src/target/linux-2204/debug/examples/serve >"$work/site.txt" &
pids+=($!)
for _ in $(seq 100); do [ -s "$work/site.txt" ] && break; sleep 0.1; done
site=$(head -1 "$work/site.txt")
[ -n "$site" ] || fail "the fake site didn't start"
encoded=$(printf '%s' "$site/g/smoke-3-800-0" | sed 's/%/%25/g; s/:/%3A/g; s/\//%2F/g')
before=$(count)
xdg-open "mezzotint://send?urls=$encoded" || fail "xdg-open couldn't open the link"
# xdg-open may return before the program it started does: wait for every Mezzotint but the first to be gone
for _ in $(seq 100); do [ "$(count)" -le "$before" ] && break; sleep 0.1; done
[ "$(count)" -le "$before" ] || fail "the second Mezzotint was still running after 10 s"
sleep 2
n=$(xdotool search --name '^Mezzotint$' | wc -l)
[ "$n" -eq 1 ] || fail "$n windows named Mezzotint, not one"
import -window root "$out/x-appimage-arrival-$distro.png"
# the row's box is ticked (filled with the accent), at its place as in tools/smoke/install.sh's x-arrivals.png
tick=$(convert "$out/x-appimage-arrival-$distro.png" -crop 3x3+245+152 +repage -colorspace gray \
  -format '%[fx:int(255*mean)]' info:)
[ "$tick" -lt 200 ] || fail "no ticked arrival row (its box is $tick of 255 bright)"
[ "$(tail -n +2 "$work/site.txt" | wc -l)" -eq 0 ] || fail "the arrival alone made requests"
say "xdg-open: one window, one ticked row, no request (x-appimage-arrival-$distro.png)"

# 7. --uninstall-desktop
kill "${pids[@]}" 2>/dev/null || true
wait 2>/dev/null || true
pids=()
"$app" --uninstall-desktop >/dev/null
[ ! -e "$entry" ] || fail "the entry is still there"
say "--uninstall-desktop: the entry is gone"
say ok
INNER
chmod +x "$smoke/run.sh"

for distro in ubuntu:22.04 debian:12; do
  tag=${distro/:/-}
  name=mezzotint-appimage-run:$tag
  docker build -q -t "$name" --build-arg BASE="$distro" - >/dev/null <<'EOF'
ARG BASE
FROM $BASE
ARG DEBIAN_FRONTEND=noninteractive
RUN apt-get update -qq && apt-get install -y -qq libfontconfig1 libxcb1 libx11-xcb1 \
    libwayland-client0 libvulkan1 mesa-vulkan-drivers xvfb xauth xdotool imagemagick xdg-utils desktop-file-utils \
    procps \
    && rm -rf /var/lib/apt/lists/*
EOF
  # --init: xvfb-run as PID 1 never gets the signal Xvfb sends when ready. Xvfb without Composite has no 32-bit
  # (ARGB) visual, so GPUI takes the 24-bit one: these distros' lavapipe (Mesa 22.3 and 23.2; 24.04's 24.0 is fine)
  # presents nothing into an ARGB window through its software X11 path, and the window stays black.
  docker run --rm --init --user "$(id -u):$(id -g)" -v "$PWD":/src "$name" \
    xvfb-run -a -s '-screen 0 1280x800x24 -extension Composite' /src/$smoke/run.sh "$tag"
done
echo "appimage: $out/x-appimage-ubuntu-22.04.png $out/x-appimage-debian-12.png"

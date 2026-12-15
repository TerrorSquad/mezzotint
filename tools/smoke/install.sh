#!/usr/bin/env bash
# The desktop install under Xvfb: `--install-desktop` writes an entry that validates and owns mezzotint://, the
# installed program opens the one window, a mezzotint:// link opened the way a browser opens it (xdg-open, through the
# entry) reaches that window as one ticked row and asks the site for nothing, Download fetches only that gallery,
# `--background` beside a running Mezzotint leaves it alone, and `--uninstall-desktop` removes it all (Start at
# login's autostart entry too, only when marked ours). The install never makes Mezzotint the default for pictures, a
# picture opened through the installed entry shows the plain viewer once, and Firefox's host manifest is written only
# when ~/.mozilla is there, and goes with the uninstall. Screenshots: target/smoke/x-arrivals.png,
# x-arrived-done.png, x-open-with.png.
# Everything runs in a temporary HOME and XDG folders, so the machine's own desktop is never touched.
# Needs xvfb, xdotool, imagemagick, mesa-vulkan-drivers, desktop-file-utils and xdg-utils.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=target/smoke
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo build -q -p mezzotint-app --release
cargo build -q -p mezzotint-fake-site --example serve
SMOKE_FIXTURE="$work" cargo test -q -p mezzotint-app --test smoke -- --ignored make_fixture >/dev/null

lvp=${LVP_ICD:-/usr/share/vulkan/icd.d/lvp_icd.json}
[ -f "$lvp" ] || lvp=$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' | head -1)
[ -n "$lvp" ] || { echo "install: lavapipe not found (install mesa-vulkan-drivers)" >&2; exit 1; }

home=$work/home
mkdir -p "$home/data" "$home/config" "$home/cache" "$home/run"
chmod 700 "$home/run"
: >"$home/empty.env"

# runs inside xvfb-run; its own exit code is the script's
cat >"$work/run.sh" <<'INNER'
#!/usr/bin/env bash
set -euo pipefail
exe=$1 data=$2 out=$3 serve=$4 work=$5
fail() { echo "install: $*" >&2; exit 1; }
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true' EXIT
apps=$XDG_DATA_HOME/applications
entry=$apps/io.github.TerrorSquad.Mezzotint.desktop
icons=$XDG_DATA_HOME/icons/hicolor

# 1. the install: an entry that validates, the handler for the scheme (the entry under the name before M26 is no
# longer tidied: a91e8e7)
mkdir -p "$apps"
"$exe" --install-desktop
[ -f "$entry" ] || fail "no desktop entry at $entry"
desktop-file-validate "$entry" || fail "the desktop entry doesn't validate"
for f in 16x16/apps/mezzotint.png 512x512/apps/mezzotint.png symbolic/apps/mezzotint-symbolic.svg; do
  [ -f "$icons/$f" ] || fail "no icon $f"
done
handler=$(xdg-mime query default x-scheme-handler/mezzotint)
[ "$handler" = io.github.TerrorSquad.Mezzotint.desktop ] || fail "xdg-mime says the mezzotint:// handler is '$handler'"
# listed for pictures (Open with), never their default: no picture type in the mimeapps.list the install writes to
# (`xdg-mime query default image/png` can't say this: with no other viewer installed it falls back to the one
# entry listing the type, which is the desktop's own pick, not a default written)
! grep -qs '^image/' "${XDG_CONFIG_HOME:-$HOME/.config}/mimeapps.list" "$XDG_DATA_HOME/applications/mimeapps.list" ||
  fail "the install wrote a default for a picture type"

# 1b. the browsers: Firefox's host manifest only once its folder is there, written by installing again
firefox=$HOME/.mozilla/native-messaging-hosts/io.github.terrorsquad.mezzotint.json
[ ! -e "$firefox" ] || fail "a Firefox host manifest with no ~/.mozilla"
[ ! -e "$HOME/.mozilla" ] || fail "the install made ~/.mozilla"
mkdir -p "$HOME/.mozilla"
"$exe" --install-desktop >/dev/null
[ -f "$firefox" ] || fail "no Firefox host manifest with ~/.mozilla there"

# 2. the installed program, as the entry names it (the Exec line without its %u)
exec_line=$(sed -n 's/^Exec=//p' "$entry")
prog=$(eval "printf '%s' ${exec_line% %u}")
[ -x "$prog" ] || fail "the entry's program '$prog' isn't there"
"$prog" >"$out/x-install-app.log" 2>&1 &
pids+=($!)
wid=$(timeout 60 xdotool search --sync --name '^Mezzotint$' | head -1) || fail "the window never appeared"
xdotool windowmove "$wid" 0 0 windowsize "$wid" 1280 800
sleep 3

# 2b. what Start at login runs, with Mezzotint already running: it leaves it alone, quietly (no second window)
timeout 10 "$prog" --background || fail "--background beside a running Mezzotint didn't exit cleanly"
n=$(xdotool search --name '^Mezzotint$' | wc -l)
[ "$n" = 1 ] || fail "--background beside a running Mezzotint made $n windows"

# 3. the fake site: its first line is its address, then one line per request
"$serve" >"$work/site.txt" &
pids+=($!)
for _ in $(seq 100); do [ -s "$work/site.txt" ] && break; sleep 0.1; done
site=$(head -1 "$work/site.txt")
[ -n "$site" ] || fail "the fake site didn't start"
gallery="$site/g/smoke-3-800-0"
encoded=$(printf '%s' "$gallery" | sed 's/%/%25/g; s/:/%3A/g; s/\//%2F/g')
link="mezzotint://send?urls=$encoded"

# 4. the link the way a browser opens it: xdg-open, which runs the entry's Exec with it; that second process hands
# the link to the running window and exits
start=$(date +%s%N)
if ! xdg-open "$link"; then
  echo "install: xdg-open couldn't resolve the link; running the entry's Exec line by hand" >&2
  "$prog" "$link"
fi
# xdg-open may return before the program it started does: wait for every Mezzotint but the first to be gone
for _ in $(seq 20); do
  [ "$(pgrep -fc "^$prog( |$)" || true)" -le 1 ] && break
  sleep 0.1
done
took=$((($(date +%s%N) - start) / 1000000))
[ "$(pgrep -fc "^$prog( |$)" || true)" -le 1 ] || fail "the second Mezzotint was still running after 2 s"
[ "$took" -le 2000 ] || fail "the hand-off took $took ms"
echo "install: xdg-open handed the link over in $took ms"

# 5. install_smoke_arrival_confirms: still one window, the arrivals panel shows the row, and the site saw nothing
sleep 2
windows=$(xdotool search --name '^Mezzotint$' | wc -l)
[ "$windows" -eq 1 ] || fail "$windows windows named Mezzotint, not one"
import -window root "$out/x-arrivals.png"
# the row's box is ticked: filled with the accent (an unticked one is white inside). Its top-left corner, clear of
# the tick mark, at its place in x-arrivals.png (the sidebar is 203 px, the arrivals card first on Downloads)
tick=$(convert "$out/x-arrivals.png" -crop 3x3+245+152 +repage -colorspace gray -format '%[fx:int(255*mean)]' info:)
[ "$tick" -lt 200 ] || fail "the arrived row isn't ticked (its box is $tick of 255 bright)"
[ "$(tail -n +2 "$work/site.txt" | wc -l)" -eq 0 ] || fail "the arrival alone made requests: $(tail -n +2 "$work/site.txt")"
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || fail "the window is named '$name', not Mezzotint"
echo "install: install_smoke_arrival_confirms ok"

# 6. Download: the gallery, and only it, then Done. The arrivals card's "Download 1 gallery" sits at its bottom
# right (x-arrivals.png), at this position in a 1280x800 window.
xdotool mousemove "${ARRIVED_DOWNLOAD_X:-1177}" "${ARRIVED_DOWNLOAD_Y:-201}" click 1
for _ in $(seq 120); do
  grep -qsE '"status": ?"done"' "$data"/mezzotint/jobs/*.json && break
  sleep 0.5
done
grep -qsE '"status": ?"done"' "$data"/mezzotint/jobs/*.json || fail "the download never got to Done"
sleep 2
import -window root "$out/x-arrived-done.png"
stray=$(tail -n +2 "$work/site.txt" |
  grep -vE '^/(robots\.txt|g/smoke-3-800-0|s/smoke-3-800-0/[0-9]+|p/smoke-[0-9]+-800-0\.[a-z]+)$' || true)
[ -z "$stray" ] || fail "the site saw requests outside the gallery: $stray"
grep -q '^/p/' "$work/site.txt" || fail "no picture was fetched"

# 6b. Open with: a picture handed to the installed entry's program (as a file manager runs its Exec line) reaches the
# running window, which shows it in the plain viewer (dark over the light screen), and the second process exits
convert -size 320x200 xc:steelblue "$work/picture.png"
"$prog" "$work/picture.png"
for _ in $(seq 20); do
  [ "$(pgrep -fc "^$prog( |$)" || true)" -le 1 ] && break
  sleep 0.1
done
[ "$(pgrep -fc "^$prog( |$)" || true)" -le 1 ] || fail "the second Mezzotint was still running after 2 s"
sleep 2
windows=$(xdotool search --name '^Mezzotint$' | wc -l)
[ "$windows" -eq 1 ] || fail "Open with made $windows windows named Mezzotint, not one"
import -window root "$out/x-open-with.png"
# the plain viewer's top bar between the count and its buttons, where Downloads' toolbar is light (the picture
# itself fills the stage, so the stage can't tell)
dark=$(convert "$out/x-open-with.png" -crop 300x16+400+12 +repage -colorspace gray -format '%[fx:int(255*mean)]' info:)
[ "$dark" -lt 100 ] || fail "no plain viewer over the window (its bar is $dark of 255 bright)"
xdotool key --window "$wid" Escape

# 7. the uninstall: the entry, the icons and Start at login's autostart entry (marked ours, as Settings writes it)
# are gone
kill "${pids[@]}" 2>/dev/null || true
autostart=$XDG_CONFIG_HOME/autostart/mezzotint.desktop
mkdir -p "$(dirname "$autostart")"
printf '[Desktop Entry]\nType=Application\nName=Mezzotint\nExec=%s --background\nX-Mezzotint-Installed=true\n' "$prog" >"$autostart"
"$exe" --uninstall-desktop
[ ! -e "$entry" ] || fail "the entry is still there"
[ ! -e "$autostart" ] || fail "our autostart entry is still there"
[ ! -e "$firefox" ] || fail "the Firefox host manifest is still there"
[ -d "$HOME/.mozilla" ] || fail "the uninstall removed ~/.mozilla"
# one without our mark is left alone
printf '[Desktop Entry]\nType=Application\nName=Mine\nExec=mezzotint\n' >"$autostart"
"$exe" --uninstall-desktop >/dev/null
[ -e "$autostart" ] || fail "an autostart entry Mezzotint didn't write was removed"
for f in scalable/apps/mezzotint.svg symbolic/apps/mezzotint-symbolic.svg \
  $(for s in 16 22 24 32 48 64 128 256 512; do echo "${s}x$s/apps/mezzotint.png"; done); do
  [ ! -e "$icons/$f" ] || fail "the icon $f is still there"
done
INNER
chmod +x "$work/run.sh"

# a clean environment: no desktop session to hand the link to (xdg-open would use the machine's own KDE or GNOME
# opener), so it goes through the desktop entry in these folders the way a bare X session does. BROWSER=false: a
# link xdg-open can't place fails instead of opening the machine's browser
env -i PATH="$PATH" VK_DRIVER_FILES="$lvp" BROWSER=false \
  HOME="$home" XDG_DATA_HOME="$home/data" XDG_CONFIG_HOME="$home/config" XDG_CACHE_HOME="$home/cache" \
  XDG_RUNTIME_DIR="$home/run" XDG_DATA_DIRS=/usr/local/share:/usr/share XDG_CONFIG_DIRS=/etc/xdg \
  MEZZOTINT_DATA_DIR="$work/data" MEZZOTINT_ENV_FILE="$home/empty.env" MEZZOTINT_ALLOW_PRIVATE_NETWORK=1 \
  xvfb-run -a -s '-screen 0 1280x800x24' \
  "$work/run.sh" "$PWD/target/release/mezzotint" "$work/data" "$PWD/$out" "$PWD/target/debug/examples/serve" "$work"
echo "install: $out/x-arrivals.png $out/x-arrived-done.png $out/x-open-with.png"

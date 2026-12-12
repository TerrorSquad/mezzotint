#!/usr/bin/env bash
# The README's and website's clips: the real release window under Xvfb (lavapipe, as tools/shots.sh) on the demo
# library (tools/demo-library.sh), recorded with ffmpeg's x11grab and made into animated WebP clips, 960 px wide at 12 fps (smaller until each is under 2 MB).
# Usage: tools/clips.sh [demo-image-cache]   (default target/demo-images; the first run downloads ~90 pictures)
# Writes docs/clips/browse.webp (the galleries, a gallery, the viewer), slideshow.webp (a Ken Burns slideshow) and
# quick-hide.webp (the cover up and down), and site/img/browse.webp. Each must stay under 2 MB: the script fails rather than write a bigger one.
# Needs xvfb, xdotool, ffmpeg, imagemagick, python3 and mesa-vulkan-drivers. Clicks are coordinates in the 1280x800
# window, as tools/smoke/xvfb.sh's: move them when the layout moves, and watch every clip.
set -euo pipefail
cd "$(dirname "$0")/.."
cache=${1:-target/demo-images}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo build -q -p mezzotint-app --release
tools/demo-library.sh "$work/data" "$cache"
mkdir -p "$work/data/mezzotint" docs/clips
# light, the welcome and the first-time hints put away, a Ken Burns slideshow at 3 s a picture
cat >"$work/data/mezzotint/prefs.json" <<'JSON'
{"welcomed":true,"hintsSeen":["downloads","find","viewer","duplicates","trash"],"appearance":{"theme":"light"},"viewer":{"interval":3000,"transition":"kenburns","loop":true}}
JSON

lvp=${LVP_ICD:-/usr/share/vulkan/icd.d/lvp_icd.json}
[ -f "$lvp" ] || lvp=$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' | head -1)
[ -n "$lvp" ] || { echo "clips: lavapipe not found (install mesa-vulkan-drivers)" >&2; exit 1; }

cat >"$work/run.sh" <<'INNER'
#!/usr/bin/env bash
set -euo pipefail
app=$1 data=$2 home=$3 out=$4
mkdir -p -m 700 "$home/runtime"
: >"$home/empty.env"
env MEZZOTINT_RUNTIME_DIR="$home/runtime" HOME="$home" XDG_CONFIG_HOME="$home/config" MEZZOTINT_DATA_DIR="$data" \
  MEZZOTINT_ENV_FILE="$home/empty.env" "$app" >"$out/app.log" 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
wid=$(timeout 60 xdotool search --sync --name '^Mezzotint$' | head -1) || { echo "clips: the window never appeared" >&2; exit 1; }
xdotool windowmove "$wid" 0 0 windowsize "$wid" 1280 800
# rec <name> <seconds>: records the screen in the background while the steps after it run
rec() { ffmpeg -loglevel error -y -f x11grab -framerate 12 -video_size 1280x800 -i "$DISPLAY" -t "$2" "$out/$1.mkv" & rec_pid=$!; sleep 0.3; }
done_rec() { wait $rec_pid; }
glide() { xdotool mousemove --sync "$1" "$2"; }
card=(380 160) # the first gallery card, as tools/shots.sh
tile=(320 160) # the first picture tile
sleep 8 # every thumbnail in
rec browse 9
glide 600 400; sleep 0.6; glide "${card[@]}"; sleep 0.6; xdotool click 1; sleep 2
glide "${tile[@]}"; sleep 0.6; xdotool click 1; sleep 1.5
xdotool key Right; sleep 1.2; xdotool key Right; sleep 1
done_rec
xdotool mousemove 1279 799
rec slideshow 8
xdotool key space; sleep 0.5; xdotool key h
done_rec
xdotool key h space Escape Escape; sleep 2
rec quick-hide 5
sleep 1.2; xdotool key grave; sleep 1.6; xdotool key grave
done_rec
INNER
chmod +x "$work/run.sh"
env -u WAYLAND_DISPLAY -u DISPLAY VK_DRIVER_FILES="$lvp" xvfb-run -a -s "-screen 0 1280x800x24" \
  "$work/run.sh" "$PWD/target/release/mezzotint" "$work/data" "$work/home" "$work"

for clip in browse slideshow quick-hide; do
  # lossy animated WebP: a Ken Burns slideshow changes every pixel every frame, which a GIF palette can't hold under
  # 2 MB at any useful size. 960 px wide at 12 fps; lower quality, then narrower, in steps until it is under 2 MB
  for step in 960:90 960:75 960:60 800:50 720:40 640:35; do
    w=${step%:*} q=${step#*:}
    ffmpeg -loglevel error -y -i "$work/$clip.mkv" -vf "fps=12,scale=$w:-1:flags=lanczos" -c:v libwebp_anim \
      -lossless 0 -quality $q -compression_level 6 -loop 0 "$work/$clip.webp"
    size=$(stat -c %s "$work/$clip.webp")
    [ "$size" -lt 2097152 ] && break
  done
  [ "$size" -lt 2097152 ] || { echo "clips: $clip.webp is $((size / 1024)) KB at 640 px, over 2 MB" >&2; exit 1; }
  cp "$work/$clip.webp" "docs/clips/$clip.webp"
  echo "clips: docs/clips/$clip.webp $w px, quality $q, $((size / 1024)) KB"
done
# the site loads only what is in its own folder
cp docs/clips/browse.webp site/img/browse.webp

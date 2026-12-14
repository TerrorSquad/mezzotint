#!/usr/bin/env bash
# The showcase screenshots: the real release window under Xvfb (lavapipe, as tools/smoke/xvfb.sh) on the demo
# library (tools/demo-library.sh), each screen in Light and Dark, at 1280x875 and at scale 2 (2560x1750).
# Usage: tools/shots.sh [demo-image-cache]   (default target/demo-images; the first run downloads ~90 pictures)
# Writes target/shots/<name>-{light,dark}[@2x].png, then docs/screenshots/<name>[-dark].png (1x, compressed) and
# site/img/<name>-{light,dark}[@2x].webp for the screens the site shows.
# Settings is shot twice: at the top, and at its Security page (security).
# The Trash and palette shots set a gallery aside and put it back with Ctrl+Z; the filter shot searches Galleries;
# the home shot is Home after the viewer, so Continue has the gallery just looked at; the tags shot tags a gallery and takes it back with Ctrl+Z; the smart shot opens a smart folder written by hand
# with a few galleries' ratings and colour labels;
# the Duplicates shot finds without choosing; the site-editor shot pastes a definition (xclip) and Tests it on the
# fake site; the safe-mode shot turns Safe mode on over three galleries marked safe; the collages shot opens Make
# collages… from the palette over a gallery and shoots its preview without making any; the overview shot is Library
# overview from the palette.
# Downloads, Watching and the Find panel need state: the jobs and subscriptions are written by hand (made-up
# example.org addresses, nothing is fetched for them), Find reads an organizer on the local fake site, and the
# Sites section Tests an album on a second one answering as Piwigo.
# Needs xvfb, xdotool, xclip, imagemagick, python3 and mesa-vulkan-drivers. Clicks are coordinates in the 1280x875 window
# (doubled at scale 2): move them when the layout moves, and look at every PNG.
set -euo pipefail
cd "$(dirname "$0")/.."
cache=${1:-target/demo-images}
out=target/shots
# builds where cargo puts them (tools/smoke/linux.sh shots sets CARGO_TARGET_DIR)
tgt=${CARGO_TARGET_DIR:-$PWD/target}
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo build -q -p mezzotint-app --release
cargo build -q -p mezzotint-fake-site --example serve
tools/demo-library.sh "$work/data" "$cache"
data=$work/data

# The Downloads screen's jobs and the Watching section's subscriptions, pointing at the demo galleries
python3 -I - "$data" <<'PY'
import hashlib, json, os, re, sys
from datetime import datetime, timedelta, timezone
data = sys.argv[1]
# times relative to now, so the screen says "10 hours ago" and "in about 14 hours" whenever it runs
def ago(hours): return (datetime.now(timezone.utc) - timedelta(hours=hours)).strftime("%Y-%m-%dT%H:%M:%S.000Z")
own = os.path.join(data, "mezzotint")
os.makedirs(os.path.join(own, "jobs"), exist_ok=True)
def sha(s): return hashlib.sha1(s.encode()).hexdigest()[:12]
def job(url, title, status, saved, when):
    gallery = re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-")
    meta = json.load(open(os.path.join(data, "images", gallery, "gallery.json")))
    items = []
    for i, f in enumerate(meta["files"]):
        src = f"{url}/{i + 1}.jpg"
        it = {"offset": i, "via": f"{url}/{i + 1}#{i}", "thumb": None, "variants": [src]}
        if i < saved:
            it.update(status="saved", attempts=1, file=f["file"], src=src, width=f["width"], height=f["height"],
                      bytes=os.path.getsize(os.path.join(data, "images", gallery, f["file"])))
        else:
            it.update(status="pending", attempts=0)
        items.append(it)
    j = {"id": sha(f"{url}\n\n"), "url": url, "selector": "", "slideshowSelector": "", "name": gallery, "title": title,
         "status": status, "error": None, "stated": len(items), "pagesRead": 1, "complete": status == "done",
         "items": items, "recent": [], "notes": [], "warnings": [], "createdAt": when, "updatedAt": when}
    json.dump(j, open(os.path.join(own, "jobs", j["id"] + ".json"), "w"))
    return url
site = "https://prints.example.org"
job(f"{site}/gallery/egyptian-art", "Egyptian art", "stopped", 7, ago(1))
hokusai = job(f"{site}/gallery/hokusai-prints", "Hokusai prints", "done", 99, ago(10))
job(f"{site}/gallery/sea-and-shore", "Sea and shore", "done", 99, ago(26))
job(f"{site}/gallery/still-lifes", "Still lifes", "done", 99, ago(27))
def sub(url, kind, every, last_new, created, last, nxt):
    return {"id": sha(url), "url": url, "kind": kind, "everyHours": every, "nightOnly": kind == "listing",
            "paused": False, "pausedWhy": None, "lastChecked": last, "lastNew": last_new, "nextAt": nxt,
            "fails": 0, "botCheck": None, "botCheckSeq": 0, "createdAt": created,
            **({"seen": []} if kind == "listing" else {})}
subs = [
    sub(hokusai, "gallery", 24, 2, ago(240), ago(10), ago(-14)),
    sub(f"{site}/organizer/1840/ukiyo-e", "listing", 168, 3, ago(700), ago(48), ago(-120)),
]
json.dump(subs, open(os.path.join(own, "subscriptions.json"), "w"))
# ratings and colour labels on a few galleries, and a smart folder of the best (the smart shot); three marked safe
# (the safe-mode shot)
labels = {"galleries": {"hokusai-prints": {"rating": 5, "colour": "blue", "safe": True},
                        "sea-and-shore": {"rating": 4, "safe": True},
                        "still-lifes": {"rating": 4, "colour": "orange", "safe": True},
                        "egyptian-art": {"colour": "green"}}}
json.dump(labels, open(os.path.join(own, "labels.json"), "w"))
smart = {"folders": [{"id": "best0001", "name": "Four stars and up", "matches": "all", "query": "rating>=4"}]}
json.dump(smart, open(os.path.join(own, "smart-folders.json"), "w"))
PY

# the fake site, for the Find panel: an organizer whose galleries have tidy titles
FAKE_SITE_HOST=localhost FAKE_SITE_ORGANIZER="Thirty-six Views of Mount Fuji|Eight Views of Ōmi|Famous Places of Kyōto|One Hundred Poems|Birds and Flowers|Fifty-three Stations of the Tōkaidō" \
  "$tgt"/debug/examples/serve >"$work/site.txt" &
site_pid=$!
trap 'kill $site_pid 2>/dev/null || true; rm -rf "$work"' EXIT
for _ in $(seq 100); do [ -s "$work/site.txt" ] && break; sleep 0.1; done
site=$(head -1 "$work/site.txt")
[ -n "$site" ] || { echo "shots: the fake site didn't start" >&2; exit 1; }
# and one answering as Piwigo, for the Sites section's Test line
FAKE_SITE_HOST=localhost "$tgt"/debug/examples/serve --family piwigo >"$work/family.txt" &
family_pid=$!
trap 'kill $site_pid $family_pid 2>/dev/null || true; rm -rf "$work"' EXIT
for _ in $(seq 100); do [ -s "$work/family.txt" ] && break; sleep 0.1; done
family=$(head -1 "$work/family.txt")
[ -n "$family" ] || { echo "shots: the fake Piwigo site didn't start" >&2; exit 1; }

lvp=${LVP_ICD:-/usr/share/vulkan/icd.d/lvp_icd.json}
[ -f "$lvp" ] || lvp=$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' | head -1)
[ -n "$lvp" ] || { echo "shots: lavapipe not found (install mesa-vulkan-drivers)" >&2; exit 1; }

cat >"$work/run.sh" <<'INNER'
#!/usr/bin/env bash
set -euo pipefail
app=$1 data=$2 out=$3 home=$4 site=$5 scale=$6 suffix=$7 family=$8
theme() {
  python3 -I - "$data/mezzotint/prefs.json" "$@" <<'PY'
import json, os, sys
path, theme = sys.argv[1], sys.argv[2]
prefs = json.load(open(path)) if os.path.exists(path) else {}
prefs.setdefault("appearance", {})["theme"] = theme
if len(sys.argv) > 3:
    prefs["appearance"]["layout"] = sys.argv[3]
prefs["welcomed"] = True  # the first-run welcome would push every shot's clicks down
prefs["hintsSeen"] = ["downloads", "find", "viewer", "duplicates", "trash"]  # and so would the first-time hints (hints::HINTS)
os.makedirs(os.path.dirname(path), exist_ok=True)
json.dump(prefs, open(path, "w"))
PY
}
start() {
  # its own socket folder: a Mezzotint already open elsewhere (another checkout's run) would take the hand-off
  mkdir -p -m 700 "$home/runtime"
  env GPUI_X11_SCALE_FACTOR="$scale" MEZZOTINT_RUNTIME_DIR="$home/runtime" MEZZOTINT_ALLOW_PRIVATE_NETWORK=1 HOME="$home" XDG_CONFIG_HOME="$home/config" \
    MEZZOTINT_DATA_DIR="$data" MEZZOTINT_ENV_FILE="$home/empty.env" "$app" >>"$out/app.log" 2>&1 &
  pid=$!
  wid=$(timeout 60 xdotool search --sync --name '^Mezzotint$' | head -1) || { echo "shots: the window never appeared" >&2; exit 1; }
  xdotool windowmove "$wid" 0 0 windowsize "$wid" $((1280 * scale)) $((875 * scale))
}
stop() { kill $pid; wait $pid 2>/dev/null || true; }
# a click at 1x coordinates
at() { xdotool mousemove $(($1 * scale)) $(($2 * scale)) click 1; }
# the pointer out of the way, so no hover shows
away() { xdotool mousemove $((1279 * scale)) $((874 * scale)); }
shot() { away; sleep "${2:-3}"; import -window root "$out/$1-$theme$suffix.png"; }
# Where things are in the 1280x875 window: the sidebar's rows under their Library, Get and Tidy labels, its foot
# two rows (the ☰ beside Find anything, then Privacy, the sharing switch, ? and the gear)
nav_galleries=(70 49)
nav_home=(70 84)    # Home, under Galleries
nav_downloads=(70 253) # under Library's Galleries, Home, New pictures, Starred and Overview and Get's label
nav_settings=(181 853)
nav_duplicates=(70 387) # under Home, New pictures, Overview, Get's Downloads, Sites and Import and Tidy's label (New pictures added a row)
settings_security=(250 250) # Settings' Security page in its list on the left
duplicates_find=(1207 24) # the Duplicates toolbar's Find duplicates
card=(380 160)      # the first gallery card
tile=(320 160)      # the first picture tile
paste=(600 110)     # the Downloads address box
download=(1188 166) # its Download button
watch_sea=(1110 394) # the Sea and shore job's Watch (bell, with its word) between Open and Show log
nav_sites=(70 288)  # the sidebar's Sites row, under Get's Downloads
site_test_address=(600 80) # the Sites screen's "Try an address" box, first under its toolbar
site_test=(1240 80) # and its Test button
edit_tags=(260 68)  # a gallery's Edit tags, first in its header row while it has no tags
smart_0=(100 645)   # the first smart folder's row in the sidebar (New pictures added a row), under Home, New pictures, Overview, Get's Sites, Automate's Rules and Plugins, Collections (its hint) and Smart folders
editor_text=(580 250) # the definition editor's text
editor_address=(1115 105) # and its Address box
: >"$out/app.log"
trap 'kill $pid 2>/dev/null || true' EXIT
# each pass starts from the same state (the light pass's Watch and Find would show in the dark one)
[ -d "$data.own" ] || cp -a "$data/mezzotint" "$data.own"
for theme in light dark; do
  rm -rf "$data/mezzotint" && cp -a "$data.own" "$data/mezzotint"
  theme $theme
  start
  shot galleries 8
  at "${card[@]}"
  shot gallery 8
  at "${tile[@]}"
  shot viewer 4
  # V twice: past a spread to the long strip (the demo gallery's pictures one under another)
  xdotool key v v
  shot strip 4
  xdotool key v
  # playing, its controls hidden (H): between two pictures' fades (3 s each)
  xdotool key space
  sleep 1
  xdotool key h
  shot slideshow 6.5
  xdotool key h space
  sleep 0.5
  xdotool key Escape
  sleep 1
  # Home: the gallery just viewed under Continue, the rest under New since you last looked
  at "${nav_home[@]}"
  shot home 5
  at "${nav_settings[@]}"
  shot settings 2
  # Appearance, from its top: Theme, Light or dark, Accent, the text and Layout rows
  shot settings-appearance 1
  # Security, from Settings' list of pages
  at "${settings_security[@]}"
  shot security 2
  at "${nav_downloads[@]}"
  shot downloads 3
  # Pause everything from the palette: the banner and "Paused" on the rows; the same entry resumes, so
  # the Watch click below finds the layout it expects
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 "pause everything"
  xdotool key Return
  shot downloads-paused 2
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 "pause everything"
  xdotool key Return
  sleep 1
  # Watch a finished download from its row: it joins the Watching section
  at "${watch_sea[@]}"
  shot watching 3
  # a watch is checked at once (and fails: its address is made up), so Find starts again from the staged state
  stop
  rm -rf "$data/mezzotint" && cp -a "$data.own" "$data/mezzotint"
  theme $theme
  start
  sleep 2
  at "${nav_downloads[@]}"
  sleep 1
  # Sites: its screen, and a Test of an album on the fake Piwigo site (it reads one page, never a picture), then
  # back to Downloads for Find
  at "${nav_sites[@]}"
  sleep 1
  at "${site_test_address[@]}"
  xdotool type --delay 20 "$family/index.php?/category/5"
  at "${site_test[@]}"
  shot sites 4
  at "${nav_downloads[@]}"
  sleep 1
  # Find its galleries: an organizer address; the read is over once the folder file says it went through every page
  at "${paste[@]}"
  xdotool type --delay 20 "$site/organizer/1830/hokusai"
  at "${download[@]}"
  for _ in $(seq 60); do
    grep -qs '"readAt"' "$data"/mezzotint/favourites/* && break
    sleep 0.5
  done
  shot find 3
  # the Trash (a gallery set aside from the grid) and the palette finding it; Ctrl+Z puts the gallery back, so the
  # next pass starts from the same library
  xdotool key ctrl+1
  sleep 2
  xdotool keydown ctrl mousemove $((card[0] * scale)) $((card[1] * scale)) click 1 keyup ctrl
  xdotool key Delete
  sleep 1
  xdotool key ctrl+4
  shot trash 3
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 trash
  shot palette 2
  xdotool key Escape ctrl+z
  # the "Undone" toast goes after 5 s, before the next pass's shots
  sleep 6
  [ -z "$(ls -A "$data/images/.trash" 2>/dev/null)" ] || { echo "shots: Ctrl+Z left a gallery in the Trash" >&2; exit 1; }
  # the filter bar: a search with conditions on Galleries opens it under the box
  xdotool key ctrl+1
  sleep 1
  xdotool key ctrl+f
  xdotool type --delay 20 "shape:landscape w>1000"
  shot filter 3
  # tags in a gallery's header: typed with commas, Enter in the empty field is Done; Ctrl+Z takes them back so the
  # next pass starts from the same library
  # the search emptied first: the filter bar would push the cards down
  xdotool key ctrl+a BackSpace
  sleep 1
  at "${card[@]}"
  sleep 3
  at "${edit_tags[@]}"
  sleep 1
  xdotool type --delay 20 "ukiyo-e, landscape, mount fuji, "
  xdotool key Return
  shot tags 3
  xdotool key ctrl+z
  sleep 6
  ! grep -qs '"mount fuji"' "$data"/images/*/tags.json || { echo "shots: Ctrl+Z left the tags" >&2; exit 1; }
  # a smart folder: rated 4 stars and up, its row marked in the sidebar
  at "${smart_0[@]}"
  shot smart 4
  # Safe mode on: only the three galleries marked safe show; then off again
  at "${nav_galleries[@]}"
  sleep 1
  # Safe mode from the palette (the sidebar's foot shows it only while on)
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 "safe mode"
  xdotool key Return
  shot safe-mode 3
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 "safe mode"
  xdotool key Return
  sleep 1
  # Duplicates: the finder over the demo library, the first pair (or that there are none)
  at "${nav_duplicates[@]}"
  sleep 1
  at "${duplicates_find[@]}"
  shot duplicates 6
  # the definition editor from the palette: an album definition pasted over the template (through the clipboard),
  # then Test on the fake site's album
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 "new definition"
  xdotool key Return
  sleep 2
  # the fake site's host, as its address names it (localhost here)
  host=${site#*://}
  host=${host%%:*}
  printf '%s\n' 'format = 1' 'id = "album"' 'name = "Album pages"' 'kind = "site"' "hosts = [\"$host\"]" \
    "paths = ['^/album/(?<album>\\d+)\$']" '' '[gallery]' 'title = { css = "h1.title" }' '' '[list]' \
    'url = "{origin}/album/{album}?page={page}"' 'css = "a.photo"' 'attr = "href"' 'per_page = 7' '' '[post]' \
    'css = "#full"' 'attr = "src"' | xclip -selection clipboard
  at "${editor_text[@]}"
  xdotool key ctrl+a ctrl+v
  at "${editor_address[@]}"
  xdotool type --delay 20 "$site/album/3"
  xdotool key ctrl+Return
  shot site-editor 4
  stop
  # a gallery in justified rows (Settings' Layout): the grid the View button picks
  rm -rf "$data/mezzotint" && cp -a "$data.own" "$data/mezzotint"
  theme $theme justified
  start
  sleep 2
  at "${card[@]}"
  shot layouts 8
  # Make collages… over that gallery, from the palette: the dialog and its preview of the first collage; Esc
  # closes it with nothing made
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 "make collages"
  xdotool key Return
  shot collages 5
  xdotool key Escape
  sleep 1
  # Library overview from the palette: where the library came from (the demo's galleries all name one museum)
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 "library overview"
  xdotool key Return
  shot overview 4
  stop
done
INNER
chmod +x "$work/run.sh"
mkdir -p "$work/home" && : >"$work/home/empty.env"
for scale in ${SHOTS_SCALES:-1 2}; do
  suffix=$([ "$scale" = 2 ] && echo @2x || true)
  env -u WAYLAND_DISPLAY -u DISPLAY VK_DRIVER_FILES="$lvp" \
    xvfb-run -a -s "-screen 0 $((1280 * scale))x$((875 * scale))x24" \
    "$work/run.sh" "$tgt/release/mezzotint" "$data" "$PWD/$out" "$work/home" "$site" $scale "$suffix" "$family"
done
[ "${SHOTS_SCALES:-1 2}" = "1 2" ] || { echo "shots: $out/ (SHOTS_SCALES set: docs and site left alone)"; exit 0; }
# docs/screenshots: the 1x shots, light without a suffix (the names the README uses)
for f in "$out"/*-light.png "$out"/*-dark.png; do
  name=$(basename "$f" .png)
  # 256 colours, dithered: a third of the size, and the paintings still read at README size
  convert "$f" -strip -dither FloydSteinberg -colors 256 "PNG8:docs/screenshots/${name%-light}.png"
done
# site/img: the screens the site shows, WebP
for name in galleries gallery home viewer slideshow settings overview collages downloads find trash filter security; do
  for t in light dark; do
    for s in "" @2x; do
      # quality 82, lower in steps until the file is under 250 KB (the site's budget per picture)
      for q in 82 76 70 64 58 52 46 40 34; do
        convert "$out/$name-$t$s.png" -quality $q -define webp:method=6 "site/img/$name-$t$s.webp"
        [ "$(stat -c %s "site/img/$name-$t$s.webp")" -lt 250000 ] && break
      done
    done
  done
done
echo "shots: $out/, docs/screenshots/, site/img/"

#!/usr/bin/env bash
# The real window under Xvfb, drawn by lavapipe (Mesa's software Vulkan): opens the smoke fixture, takes four
# screenshots into target/smoke/ (galleries, a gallery, its Make collages dialog (x-collage.png), the viewer, a spread and a strip, its details, quick-hide, the slideshow
# with Ken Burns), downloads a gallery
# from the local fake site on the Downloads screen (x-downloads.png), finds an organizer's galleries on the Find screen (x-find.png) and
# checks the window's title, then downloads an album from a second fake site answering as Piwigo
# (x-family-done.png) and Tests the same address in the Sites section (x-sites-test.png), then shows the
# keyboard cheat-sheet on Galleries (x-keys.png), Settings at its Security page (x-security.png) and the Import screen from the
# palette (x-import.png: the folder picker itself is the desktop's, which Xvfb has none of; tests/smoke.rs draws
# the screen with a folder's galleries), then a search opening the filter bar (x-filter.png) and saved to the
# sidebar as a smart folder (x-saved.png), a gallery tagged from its header (x-tags.png), a collection made and opened
# (x-collections.png), a picture rated and a smart folder made (x-smart.png), Galleries' More menu (x-more.png) and
# Library overview
# (x-overview.png), then a gallery hidden, revealed and shown again (x-hide-menu.png, x-hid.png, x-revealed.png,
# x-unhidden.png), Safe mode (x-safe.png) and the panic key (x-panic.png), then Downloads paused by the panic
# (x-paused.png), resumed from the palette, Settings at Desktop (x-desktop.png) and About (x-about.png), Start over's
# dialog from there, cancelled (x-start-over.png), and a tour's first card (x-tour.png). That pass is in the Light theme;
# then the window opens again in Dark for
# x-galleries-dark.png, x-gallery-dark.png, x-viewer-dark.png and x-downloads-dark.png. The finished download is
# watched from its row (x-watching.png).
# Between the slideshow and Downloads: two tiles picked (x-selected.png), set aside with Delete, the Trash screen
# (x-trash.png), the palette finding it (x-palette.png), then Ctrl+Z puts them back. With Search by look on (set in
# prefs.json), Find this colour (from the palette; it sits in More) finds the start colour (x-colour.png), and the Duplicates screen
# finds the fixture's look-alike pictures (x-duplicates.png) and C compares the first pair (x-compare.png).
# Last, with SMOKE_LOCK=1 only, a keyed library: first with no key anywhere, its passphrase typed on Key needed
# (x-passphrase.png); then opened with MEZZOTINT_KEY, "Lock after" 5 minutes in Settings, five real minutes with no
# input (x-locked.png), then the key typed and Unlock (x-unlocked.png).
# Before the Dark pass: a block of text pasted into the Downloads box lands in the arrivals panel (x-paste.png), and
# the definition editor, opened from the palette, Tests an album definition on the fake site (x-site-editor.png).
# After the Make it yours pass: the Rules screen (x-rules.png) and the Plugins screen with an installed plugin's
# host grant (x-plugin-hosts.png).
# Needs xvfb, xdotool, xclip, imagemagick, python3 and mesa-vulkan-drivers. Exits non-zero if the window never appears.
set -euo pipefail
cd "$(dirname "$0")/../.."
# a Mac has no Xvfb: the same script in the Linux container (tools/smoke/linux.sh)
[ "$(uname -s)" = Darwin ] && exec tools/smoke/linux.sh smoke
out=target/smoke
# the build folder (the container's is target/linux-<arch>)
tgt=${CARGO_TARGET_DIR:-$PWD/target}
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo build -q -p mezzotint-app --release
cargo build -q -p mezzotint-fake-site --example serve
SMOKE_FIXTURE="$work" cargo test -q -p mezzotint-app --test smoke -- --ignored make_fixture >/dev/null
# the lock step's library, sealed with a throwaway key (typed into the window, never on its command line)
smoke_key=AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=
smoke_pass='a smoke passphrase'
mkdir -p "$work/keyed"
SMOKE_FIXTURE="$work/keyed" SMOKE_KEY="$smoke_key" SMOKE_PASS="$smoke_pass" cargo test -q -p mezzotint-app --test smoke -- --ignored make_keyed_fixture >/dev/null
# the fake site, for the Downloads step: it prints its address first
"$tgt"/debug/examples/serve >"$work/site.txt" &
site_pid=$!
trap 'kill $site_pid 2>/dev/null || true; rm -rf "$work"' EXIT
# and a second one answering as Piwigo does for guests, for the site family step
"$tgt"/debug/examples/serve --family piwigo >"$work/family.txt" &
family_pid=$!
trap 'kill $site_pid $family_pid 2>/dev/null || true; rm -rf "$work"' EXIT
for _ in $(seq 100); do [ -s "$work/site.txt" ] && [ -s "$work/family.txt" ] && break; sleep 0.1; done
site=$(head -1 "$work/site.txt")
[ -n "$site" ] || { echo "xvfb: the fake site didn't start" >&2; exit 1; }
family=$(head -1 "$work/family.txt")
[ -n "$family" ] || { echo "xvfb: the fake Piwigo site didn't start" >&2; exit 1; }

lvp=${LVP_ICD:-/usr/share/vulkan/icd.d/lvp_icd.json}
[ -f "$lvp" ] || lvp=$(find /usr/share/vulkan/icd.d -name 'lvp_icd*.json' | head -1)
[ -n "$lvp" ] || { echo "xvfb: lavapipe not found (install mesa-vulkan-drivers)" >&2; exit 1; }

# runs inside xvfb-run; its own exit code is the script's
cat >"$work/run.sh" <<'INNER'
#!/usr/bin/env bash
set -euo pipefail
app=$1 data=$2 out=$3 home=$4 site=$5 keyed=$6 smoke_key=$7 family=$8 family_log=$9 smoke_pass=${10} repo=${11}
# The theme, set in the library's prefs.json before the window opens. The desktop's own appearance (System, the
# default) would otherwise pick it. The fixture is unencrypted, so the file is plain JSON; a sealed one can't be
# written from here and stops the run.
theme() {
  python3 -I - "$data/mezzotint/prefs.json" "$1" <<'PY' || { echo "xvfb: can't set the theme in prefs.json (sealed?)" >&2; exit 1; }
import json, os, sys
path, theme = sys.argv[1], sys.argv[2]
prefs = json.load(open(path)) if os.path.exists(path) else {}
prefs.setdefault("appearance", {})["theme"] = theme
prefs["looks"] = True
os.makedirs(os.path.dirname(path), exist_ok=True)
json.dump(prefs, open(path, "w"))
PY
}
# Sets (or, with null, removes) appearance keys in prefs.json before a start: the imported theme and the layout.
look() {
  python3 -I - "$data/mezzotint/prefs.json" "$1" <<'PY' || { echo "xvfb: can't set the look in prefs.json" >&2; exit 1; }
import json, sys
path, patch = sys.argv[1], json.loads(sys.argv[2])
prefs = json.load(open(path))
a = prefs.setdefault("appearance", {})
for k, v in patch.items():
    if v is None:
        a.pop(k, None)
    else:
        a[k] = v
json.dump(prefs, open(path, "w"))
PY
}
start() {
  # the fake site is on the loopback, which the private-network guard lets through only with this; `extra` adds to
  # the environment (the keyed run's MEZZOTINT_KEY)
  # its own socket folder: a Mezzotint already open elsewhere (another checkout's run) would take the hand-off
  mkdir -p -m 700 "$home/runtime"
  env "${extra[@]}" MEZZOTINT_RUNTIME_DIR="$home/runtime" MEZZOTINT_ALLOW_PRIVATE_NETWORK=1 HOME="$home" XDG_CONFIG_HOME="$home/config" MEZZOTINT_DATA_DIR="$data" \
    MEZZOTINT_ENV_FILE="$home/empty.env" "$app" >>"$out/x-app.log" 2>&1 &
  pid=$!
  wid=$(timeout 60 xdotool search --sync --name '^Mezzotint$' | head -1) || { echo "xvfb: the window never appeared" >&2; exit 1; }
  # the window as big as the screen, so clicks land where the layout puts things
  xdotool windowmove "$wid" 0 0 windowsize "$wid" 1280 800
}
shot() { sleep "${2:-3}"; import -window root "$out/$1"; }
# Where things are in the 1280x800 window: the sidebar is 14.5 rem at the 14 px rem (203 px), each screen's
# toolbar 48 px tall, the grids below it. Galleries, Downloads and Settings are reached by their keys (Ctrl+1, Ctrl+3,
# Ctrl+,) and Hide again, Safe mode, Start over and the tours from the palette, so the sidebar's rows can move; the
# sidebar's rows under their Library, Get, Tidy and Automate labels (each label about 29 px, each row 35), its foot two rows (Find anything, then the ☰, Privacy,
# Hide now, ? and the gear), with Safe mode's or a reveal's row above it while on
card=(380 150)      # the first gallery card
tile=(310 150)      # the first picture tile
tile2=(480 150)     # the second
next_arrow=(1255 400) # the viewer's arrow to the next picture: its 40 px button at the stage's right, halfway down
paste=(600 130)     # the Downloads address box (inside it with or without the Needs attention strip)
download=(1205 166) # its Download button
job_watch=(1121 264) # the first job row's Watch (bell) button, left of Show log (Sites left the column for its own screen)
nav_overview=(70 189) # the sidebar's Overview row, under Library's Galleries, Home, New pictures and Starred (New pictures added a row: +35)
nav_sites=(70 288)  # the sidebar's Sites row, under Get's Downloads (Overview, Home and New pictures each added a row above it)
site_test_address=(600 80) # the Sites screen's "Try an address" box, first under its toolbar
site_test=(1240 80) # and its Test button
nav_duplicates=(70 387) # under Home, New pictures, Overview, Get's Downloads, Sites and Import and Tidy's label (New pictures added a row)
duplicates_find=(1207 24) # the Duplicates toolbar's Find duplicates
plugin_row=(330 130) # the Plugins screen's first installed plugin (under the Installed / Directory tabs)
search_save=(973 23) # Galleries' Save (the bookmark) beside the search, left of the sort
edit_tags=(260 68)  # a gallery's Edit tags, first in its header row while it has no tags
collection_new=(179 557) # the + beside Collections, under Home, New pictures, Overview, Tidy's Duplicates and Trash and Automate's Rules and Plugins (New pictures added a row)
collection_0=(100 586) # the first collection's row (New pictures added a row)
smart_as_text=(853 182) # the new smart folder dialog's Edit as text (the dialog sits under the toolbar)
smart_text=(640 216) # and its text field then
galleries_more=(1255 24) # Galleries' More (the … button), last on its toolbar
editor_text=(580 250) # the definition editor's text
editor_address=(1115 105) # and its Address box
lock_5=(850 372)    # Settings > Security > Lock after > 5 min, under the Security rows (SMOKE_LOCK only)
# M34 moved the SMOKE_LOCK coordinates below and lock_5: the keyed library has a passphrase, so its Passphrase and
# Recovery key rows are taller (Lock after 40 px lower), and both key cards carry Use the recovery key under the
# field (Locked 13 px taller, Key needed's field higher). Each is the earlier coordinate plus the change measured in
# a 1280x800 test window on the same library, before and after M34.
# Review 2026-12-11 item 9 gave both cards Remember on this computer over the buttons (about 32 px) and Locked a Lost
# the key? under them (about 36 px); Key needed lost its Save in keychain button (same row). Reasoned, not measured:
# the centred Locked card rises 34 px (Unlock 2 px up), Key needed's 16 px.
unlock=(813 490)    # the Locked screen's Unlock button, its card centred in the window
key_field=(640 370) # its passphrase field once a message line shows (the card stays centred, so it rises)
key_field_first=(640 363) # Key needed's field on the first start (read off x-passphrase.png)
menu_hide=(420 405) # Hide in the first card's right-click menu (opened at the card), after Play, Continue and the Star, Tag... group
# Settings is a list of pages on its left: Security, Desktop and Customise there
settings_security=(250 250)
settings_desktop=(250 426)
settings_customise=(250 496)
tour_first=(640 330) # the Tours card's first row, First look (the card is centred in the window)
# a palette entry run: Ctrl+K, the words, Enter
palette() {
  xdotool key ctrl+k
  sleep 1
  xdotool type --delay 20 "$1"
  xdotool key Return
}
# how many colours the sidebar's strip shows: one (the background) when no sidebar is drawn, as on the Locked screen
strip() { convert "$1" -crop 200x700+0+0 +repage -unique-colors -format "%[fx:w]" info:; }
extra=()
: >"$out/x-app.log"
trap 'kill $pid 2>/dev/null || true' EXIT
theme light
start
shot x-galleries.png 4
# M33: the sidebar folded away (Ctrl+B), the unfold button first in the toolbar (x-folded.png), then back
xdotool key ctrl+b
shot x-folded.png 2
xdotool key ctrl+b
sleep 1
xdotool mousemove "${card[@]}" click 1
shot x-gallery.png 4
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || { echo "xvfb: the window is named '$name', not Mezzotint" >&2; exit 1; }
# Make collages… on the gallery, from the palette (so no coordinate moves with its More menu): the dialog with its
# preview drawn (x-collage.png), then Esc closes it with nothing made
palette "make collages"
shot x-collage.png 4
xdotool key Escape
sleep 1
xdotool mousemove "${tile[@]}" click 1
shot x-viewer.png
# M33: the pointer on the side arrow to the next picture (the first picture has none back), x-arrows.png
xdotool mousemove "${next_arrow[@]}"
shot x-arrows.png 1
xdotool mousemove 640 400
# V reads the gallery as a spread, then a strip, then one picture again
xdotool key v
shot x-spread.png 2
xdotool key v
shot x-strip.png 2
xdotool key v
# I opens the details: the aspect ratio and the histogram of the picture shown (x-details.png)
xdotool key i
shot x-details.png 2
xdotool key i
xdotool key grave
shot x-hidden.png 1
xdotool key grave
# Space plays the open viewer; real time is fine here, this is the real window. The show must move on.
xdotool key space
shot x-play-1.png 4
shot x-play-2.png 3
[ "$(compare -metric AE "$out/x-play-1.png" "$out/x-play-2.png" null: 2>&1 | cut -d" " -f1 || true)" -gt 0 ] ||
  { echo "xvfb: the slideshow didn't move on" >&2; exit 1; }
# quick-hide pauses: nothing of the show under the cover, and showing it again doesn't resume
# pause and play again restarts the clock, so the next step is 3 s away and the capture below can't straddle one
xdotool key space space
import -window root "$out/x-play-pre.png"
xdotool key grave
shot x-play-hidden.png 4
xdotool key grave
shot x-play-back.png 1
# the cover's left third, clear of its centred clock and hint (their antialiased text alone is ~1000 colours): one
# colour there, where a picture fitted to the stage (~1067 px wide) shows hundreds
cover_ok=$(HIDDEN="$out/x-play-hidden.png" bash -c 'convert "$HIDDEN" -crop 420x800+0+0 +repage -unique-colors -format "%[fx:w]" info:')
[ "$cover_ok" -le 16 ] || { echo "xvfb: the cover shows $cover_ok colours beside its text (a picture is hundreds)" >&2; exit 1; }
# the picture between the viewer's overlay bars: hiding pauses, and a paused windowed viewer shows its bars (Play,
# no progress hairline) where the playing one had faded them, and the pre capture can land before or after the
# second Space is handled
below() { convert "$1" -crop 1280x560+0+100 +repage "$2"; }
below "$out/x-play-pre.png" "$out/x-play-pre-below.png"
below "$out/x-play-back.png" "$out/x-play-back-below.png"
[ "$(compare -metric AE "$out/x-play-pre-below.png" "$out/x-play-back-below.png" null: 2>&1 | cut -d" " -f1 || true)" -eq 0 ] ||
  { echo "xvfb: the picture changed under the cover" >&2; exit 1; }
# T moves the transition on to Ken Burns and Space plays again (the cover paused it): the picture moves under the
# show, so two captures a moment apart differ below the bars, and the last is kept as x-kenburns.png. Both land
# well inside the 3 s slide (Space starts its time afresh), so no slide change's crossfade can make the difference
xdotool key t space
shot x-kenburns-1.png 0.5
shot x-kenburns.png 0.5
below "$out/x-kenburns-1.png" "$out/x-kenburns-1-below.png"
below "$out/x-kenburns.png" "$out/x-kenburns-2-below.png"
[ "$(compare -metric AE "$out/x-kenburns-1-below.png" "$out/x-kenburns-2-below.png" null: 2>&1 | cut -d" " -f1 || true)" -gt 0 ] ||
  { echo "xvfb: Ken Burns didn't move the picture" >&2; exit 1; }
xdotool key space
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || { echo "xvfb: the window is named '$name', not Mezzotint" >&2; exit 1; }
# Picking: leave the viewer, Ctrl-click two tiles, set them aside, see them in the Trash, find it in the palette, and
# take it back with Ctrl+Z
xdotool key Escape
sleep 1
xdotool keydown ctrl mousemove "${tile[@]}" click 1 mousemove "${tile2[@]}" click 1 keyup ctrl
shot x-selected.png 1
xdotool key Delete
sleep 1
aside() { find "$data/images" -name '*.deleted' | wc -l; }
[ "$(aside)" -eq 2 ] || { echo "xvfb: Delete set aside $(aside) pictures, not 2" >&2; exit 1; }
xdotool key ctrl+4
shot x-trash.png 2
xdotool key ctrl+k
sleep 1
xdotool type --delay 20 trash
shot x-palette.png 1
xdotool key Escape ctrl+z
# the "Undone" toast floats over the foot of the screen while it shows (5 s): the clicks and shots below expect it gone
sleep 6
[ "$(aside)" -eq 0 ] || { echo "xvfb: Ctrl+Z left $(aside) pictures set aside" >&2; exit 1; }
# Search by look: a colour search from Galleries, then the Duplicates screen's first pair; nothing is set aside
xdotool key ctrl+1
sleep 2
xdotool key ctrl+k
sleep 1
xdotool type --delay 20 "find this colour"
xdotool key Return
shot x-colour.png 3
xdotool mousemove "${nav_duplicates[@]}" click 1
sleep 1
xdotool mousemove "${duplicates_find[@]}" click 1
xdotool mousemove 700 700
shot x-duplicates.png 6
# C opens the first pair's compare view, both pictures at full size side by side (x-compare.png); Esc goes back
xdotool key c
shot x-compare.png 5
xdotool key Escape
sleep 1
[ "$(aside)" -eq 0 ] || { echo "xvfb: the Duplicates screen set $(aside) pictures aside" >&2; exit 1; }
# Suggested tags need the CLIP model, which the smoke library never downloads: x-suggest.png is skipped here (the
# offscreen suite's tags-suggest.png draws the row with stand-in towers)
[ -d "$data/mezzotint/models" ] || echo "xvfb: x-suggest.png skipped, no model"

# Downloads: open the screen from the sidebar, paste an address, press Download, wait for Done
xdotool key ctrl+3
sleep 2
xdotool mousemove "${paste[@]}" click 1
xdotool type --delay 20 "$site/g/smoke-3-800-0"
xdotool mousemove "${download[@]}" click 1
for _ in $(seq 120); do
  grep -qsE '"status": ?"done"' "$data"/mezzotint/jobs/*.json && break
  sleep 0.5
done
grep -qsE '"status": ?"done"' "$data"/mezzotint/jobs/*.json || { echo "xvfb: the download never got to Done" >&2; exit 1; }
# the screen polls every 500 ms
shot x-downloads.png 2
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || { echo "xvfb: the window is named '$name', not Mezzotint" >&2; exit 1; }
# Watch the finished download from its row: the subscription is written, and the Watching section lists it
xdotool mousemove "${job_watch[@]}" click 1
for _ in $(seq 20); do
  [ -s "$data/mezzotint/subscriptions.json" ] && break
  sleep 0.5
done
grep -qs '"url"' "$data/mezzotint/subscriptions.json" || { echo "xvfb: Watch wrote no subscription" >&2; exit 1; }
xdotool mousemove 700 700
shot x-watching.png 2
# Find its galleries: an organizer address turns the button into "Find its galleries", which shows the Find screen;
# its read is over once the folder file says when it went through every page
xdotool mousemove "${paste[@]}" click 1
xdotool type --delay 20 "$site/organizer/10/name"
xdotool mousemove "${download[@]}" click 1
for _ in $(seq 60); do
  grep -qs '"readAt"' "$data"/mezzotint/favourites/* && break
  sleep 0.5
done
grep -qs '"readAt"' "$data"/mezzotint/favourites/* || { echo "xvfb: the organizer's read never finished" >&2; exit 1; }
shot x-find.png 2
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || { echo "xvfb: the window is named '$name', not Mezzotint" >&2; exit 1; }
# A site family: the fake Piwigo album downloads through the built-in definition (its probe finds the family; the
# site's real Crawl-delay: 1 is kept, so this takes a few seconds). Nine pictures are saved; the one hidden from
# guests fails, so the job ends Done with a failed picture.
# back to Downloads (Ctrl+3): the Find screen keeps its read
xdotool key ctrl+3
sleep 1
xdotool mousemove "${paste[@]}" click 1
xdotool type --delay 20 "$family/index.php?/category/5"
xdotool mousemove "${download[@]}" click 1
family_job() { grep -lsE '"definition": ?"piwigo"' "$data"/mezzotint/jobs/*.json | head -1 || true; }
for _ in $(seq 120); do
  job=$(family_job)
  [ -n "$job" ] && grep -qsE '"status": ?"done"' "$job" && break
  sleep 0.5
done
job=$(family_job)
[ -n "$job" ] && grep -qsE '"status": ?"done"' "$job" || { echo "xvfb: the Piwigo album never got to Done" >&2; exit 1; }
shot x-family-done.png 2
# Sites: its screen from the sidebar, Test the same address; the Test reads the album's first page (never a picture)
before=$(wc -l <"$family_log")
xdotool mousemove "${nav_sites[@]}" click 1
sleep 1
xdotool mousemove "${site_test_address[@]}" click 1
xdotool type --delay 20 "$family/index.php?/category/5"
xdotool mousemove "${site_test[@]}" click 1
for _ in $(seq 40); do
  tail -n +"$((before + 1))" "$family_log" | grep -qs 'method=pwg.categories.getImages' && break
  sleep 0.5
done
tail -n +"$((before + 1))" "$family_log" | grep -qs 'method=pwg.categories.getImages' || { echo "xvfb: the Test read nothing from the album" >&2; exit 1; }
! tail -n +"$((before + 1))" "$family_log" | grep -qs '^/upload/' || { echo "xvfb: the Test fetched a picture" >&2; exit 1; }
xdotool mousemove 700 700
shot x-sites-test.png 2
# the keyboard cheat-sheet on Galleries: its keys first, then Everywhere; Esc puts it away
xdotool key ctrl+1
sleep 1
xdotool key question
shot x-keys.png 2
xdotool key Escape
# Settings at its Security page (Encrypt, Verify)
xdotool key ctrl+comma
sleep 1
xdotool mousemove "${settings_security[@]}" click 1
xdotool mousemove 700 700
shot x-security.png 2
# the Import screen, found in the palette
xdotool key ctrl+k
sleep 1
xdotool type --delay 20 "import a folder"
xdotool key Return
shot x-import.png 2
xdotool key ctrl+1
sleep 1
# the filter bar: a search with conditions opens it under the box (x-filter.png); Save names it (Enter keeps the
# search's own text as its name) and it shows in the sidebar under Smart folders (x-saved.png)
xdotool key ctrl+f
xdotool type --delay 20 "w>500 shape:landscape"
xdotool mousemove 700 700
shot x-filter.png 2
xdotool mousemove "${search_save[@]}" click 1
sleep 1
xdotool key Return
xdotool mousemove 700 700
shot x-saved.png 2
grep -qs 'shape:landscape' "$data/mezzotint/smart-folders.json" ||
  { echo "xvfb: the saved search wasn't written as a smart folder" >&2; exit 1; }
# a gallery tagged from its header: Edit tags, a tag and Enter, then Enter in the empty field is Done (x-tags.png)
xdotool mousemove "${card[@]}" click 1
sleep 3
xdotool mousemove "${edit_tags[@]}" click 1
sleep 1
xdotool type --delay 20 beach
xdotool key Return
sleep 0.5
xdotool key Return
xdotool mousemove 700 700
shot x-tags.png 2
grep -l '"beach"' "$data"/images/*/tags.json >/dev/null || { echo "xvfb: the tag wasn't written" >&2; exit 1; }
# a collection made with the + beside Collections, then opened from its row (x-collections.png)
xdotool key ctrl+1
sleep 1
xdotool mousemove "${collection_new[@]}" click 1
sleep 1
xdotool type --delay 20 Trips
xdotool key Return
sleep 1
xdotool mousemove "${collection_0[@]}" click 1
xdotool mousemove 700 700
shot x-collections.png 2
grep -q '"Trips"' "$data/collections.json" || { echo "xvfb: the collection wasn't written" >&2; exit 1; }
xdotool key ctrl+z
sleep 1
xdotool key ctrl+z
sleep 2
# a picture rated 4 in the viewer (x-rated.png), then a smart folder made from the palette (x-smart-dialog.png),
# written as text, -unseen: the galleries opened so far (x-smart-text.png); Enter saves it, and it opens on its own
# screen with its sidebar row (x-smart.png). On Galleries first, with the filter step's search emptied (its bar
# would push the cards down)
xdotool key ctrl+1
sleep 1
xdotool key ctrl+f ctrl+a BackSpace
sleep 2
xdotool mousemove "${card[@]}" click 1
sleep 3
xdotool mousemove "${tile[@]}" click 1
sleep 2
xdotool key 4
shot x-rated.png 2
xdotool key Escape
sleep 1
grep -qs '"pictures"' "$data/mezzotint/labels.json" || { echo "xvfb: the rating wasn't written" >&2; exit 1; }
xdotool key ctrl+k
sleep 1
xdotool type --delay 20 "new smart folder"
xdotool key Return
sleep 1
xdotool type --delay 20 Opened
shot x-smart-dialog.png 1
xdotool mousemove "${smart_as_text[@]}" click 1
sleep 1
xdotool mousemove "${smart_text[@]}" click 1
xdotool key ctrl+a
xdotool type --delay 20 -- -unseen
shot x-smart-text.png 1
xdotool key Return
xdotool mousemove 700 700
shot x-smart.png 2
grep -qs '"Opened"' "$data/mezzotint/smart-folders.json" || { echo "xvfb: the smart folder wasn't written" >&2; exit 1; }
# Galleries' More menu (x-more.png), then Library overview from the sidebar (x-overview.png)
# (after the "Made a smart folder" notice goes)
sleep 5
xdotool key ctrl+1
sleep 1
xdotool mousemove "${galleries_more[@]}" click 1
shot x-more.png 1
xdotool key Escape
sleep 1
xdotool mousemove "${nav_overview[@]}" click 1
xdotool mousemove 700 700
shot x-overview.png 2
# Out of sight: the first gallery hidden from its right-click menu (x-hide-menu.png, then x-hid.png without it),
# revealed with its key (x-revealed.png: the sidebar's chip, the gallery back with its mark), hidden again, the hide
# undone; Safe mode on with nothing marked safe (x-safe.png) and off; then the panic key (x-panic.png: only the
# cover; nothing to lock in a plain library, and no window manager to minimise to), and the cover lowered
xdotool key ctrl+1
sleep 1
xdotool mousemove "${card[@]}" click 3
shot x-hide-menu.png 1
xdotool mousemove "${menu_hide[@]}" click 1
xdotool mousemove 700 700
shot x-hid.png 2
xdotool key ctrl+shift+h
shot x-revealed.png 2
palette "hide again"
sleep 1
xdotool key ctrl+z
xdotool mousemove 700 700
shot x-unhidden.png 2
palette "safe mode"
xdotool mousemove 700 700
shot x-safe.png 2
palette "safe mode"
sleep 1
xdotool key ctrl+shift+l
shot x-panic.png 1
[ "$(strip "$out/x-panic.png")" -eq 1 ] || { echo "xvfb: the panic key left the sidebar showing" >&2; exit 1; }
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || { echo "xvfb: the window is named '$name' after the panic, not Mezzotint" >&2; exit 1; }
xdotool key grave
sleep 1
# The panic paused everything, and prefs.json remembers it: Downloads shows its banner (x-paused.png); the palette's
# Pause everything (it has no key) resumes, as everything after needs. Then Settings at its Desktop page
# (x-desktop.png)
sleep 4
xdotool key ctrl+3
sleep 2
grep -q '"pauseAll": *true' "$data/mezzotint/prefs.json" || { echo "xvfb: the panic didn't save Pause everything" >&2; exit 1; }
xdotool mousemove 700 700
shot x-paused.png 2
# (the entry is named Pause everything; it resumes too)
palette "pause everything"
sleep 1
grep -q '"pauseAll": *true' "$data/mezzotint/prefs.json" && { echo "xvfb: Resume everything wasn't saved" >&2; exit 1; }
xdotool key ctrl+comma
sleep 1
xdotool mousemove "${settings_desktop[@]}" click 1
xdotool mousemove 700 700
shot x-desktop.png 2
# Settings › About from the palette's About Mezzotint: the version, build and licences (x-about.png)
xdotool key ctrl+k
sleep 1
xdotool type --delay 20 "version and licences"
xdotool key Return
sleep 1
shot x-about.png 2
# Start over from About: the dialog with its typed phrase and choices (x-start-over.png), then Cancel (Esc). Never
# confirmed: nothing may go
palette "start over"
xdotool mousemove 700 700
shot x-start-over.png 2
xdotool key Escape
sleep 1
[ -f "$data/mezzotint/prefs.json" ] && [ -z "$(find "$data" -maxdepth 1 -name '.mezzotint-start-over-*')" ] ||
  { echo "xvfb: Start over's Cancel removed something" >&2; exit 1; }
# A tour: Take a tour... opens the Tours card, the first (First look) starts with its card beside the control it
# rings (x-tour.png); Esc ends it where it began
palette "take a tour"
sleep 1
xdotool mousemove "${tour_first[@]}" click 1
xdotool mousemove 1270 790
shot x-tour.png 2
xdotool key Escape
sleep 1
# Paste many: a block of text with two addresses in it, pasted into the Downloads box (through the clipboard, as a
# person pastes), goes to the arrivals panel instead of the box, and nothing is asked of the site (x-paste.png).
# The "Undone" toast above floats over the screen while it shows: gone first
sleep 5
xdotool key ctrl+3
sleep 2
printf 'Two to look at: <%s/gallery/41>, and %s/gallery/42. Thanks!' "$site" "$site" | xclip -selection clipboard
xdotool mousemove "${paste[@]}" click 1
sleep 1
xdotool key ctrl+v
xdotool mousemove 700 700
shot x-paste.png 4
! grep -qs 'gallery/4[12]' "$data"/mezzotint/jobs/*.json || { echo "xvfb: a pasted address was downloaded before Download" >&2; exit 1; }
# The definition editor from the palette: an album definition pasted over the template, then Test on the fake
# site's album (x-site-editor.png)
xdotool key ctrl+k
sleep 1
xdotool type --delay 20 "new definition"
xdotool key Return
sleep 2
printf '%s\n' 'format = 1' 'id = "album"' 'name = "Album pages"' 'kind = "site"' 'hosts = ["127.0.0.1"]' \
  "paths = ['^/album/(?<album>\\d+)\$']" '' '[gallery]' 'title = { css = "h1.title" }' '' '[list]' \
  'url = "{origin}/album/{album}?page={page}"' 'css = "a.photo"' 'attr = "href"' 'per_page = 7' '' '[post]' \
  'css = "#full"' 'attr = "src"' | xclip -selection clipboard
xdotool mousemove "${editor_text[@]}" click 1
xdotool key ctrl+a ctrl+v
xdotool mousemove "${editor_address[@]}" click 1
xdotool type --delay 20 "$site/album/3"
xdotool key ctrl+Return
xdotool mousemove 700 700
shot x-site-editor.png 4
# Make it yours: an imported theme (put into themes.json here, as the native file picker can't be driven) chosen,
# and a gallery in Justified rows; then Settings at Customise (toolbars, sidebar, start screen) (x-customise.png; the Keys editor is in tests/smoke.rs)
kill $pid
wait $pid 2>/dev/null || true
python3 -I - "$data/mezzotint/themes.json" "$repo/crates/mezzotint-app/tests/fixtures/themes/harbour.json" <<'PY'
import json, sys
json.dump({"themes": [{"id": "aaaa0001", "name": "Harbour", "set": json.load(open(sys.argv[2]))}]}, open(sys.argv[1], "w"))
PY
look '{"themeId":"aaaa0001","layout":"justified"}'
start
shot x-justified-before.png 3
xdotool mousemove "${card[@]}" click 1
shot x-justified.png 4
xdotool key ctrl+comma
shot x-theme.png 2
xdotool mousemove "${settings_customise[@]}" click 1
xdotool mousemove 700 700
shot x-customise.png 2
kill $pid
wait $pid 2>/dev/null || true
rm -f "$data/mezzotint/themes.json"
look '{"themeId":null,"layout":null}'
# The sample plugin installed as the install card would leave it (the native file picker can't be driven here): net
# asked for example.org and granted, the host ticked
mkdir -p "$data/mezzotint/plugins"
cp "$repo/crates/mezzotint-plugins/tests/fixtures/sample.wasm" "$data/mezzotint/plugins/sample.wasm"
python3 -I - "$data/mezzotint/plugins.json" "$data/mezzotint/plugins/sample.wasm" <<'PY'
import hashlib, json, sys
digest = hashlib.sha256(open(sys.argv[2], "rb").read()).hexdigest()
asked = ["library.read", "pictures.read", "library.write", "ui.menu", "files.export", "net", "decode", "sites.read"]
json.dump({"plugins": [{"id": "sample", "version": "0.1.0", "digest": digest, "on": True, "asked": asked,
  "granted": ["net", "ui.menu"], "askedHosts": ["example.org"], "netHosts": ["example.org"], "installed": 0,
  "source": "file"}]}, open(sys.argv[1], "w"))
PY
start
# M25: the Rules screen from the palette (x-rules.png), then Plugins from the palette with the sample opened to its
# permissions and the site it may read pages from, with Revoke (x-plugin-hosts.png)
xdotool key ctrl+k
sleep 1
xdotool type --delay 20 "rules"
xdotool key Return
xdotool mousemove 700 700
shot x-rules.png 2
xdotool key ctrl+k
sleep 1
xdotool type --delay 20 "plugins"
xdotool key Return
sleep 2
xdotool mousemove "${plugin_row[@]}" click 1
xdotool mousemove 700 700
shot x-plugin-hosts.png 2
# The same screens in Dark: the window closes, the theme changes in prefs.json, and it opens again
kill $pid
wait $pid 2>/dev/null || true
theme dark
start
shot x-galleries-dark.png 4
xdotool mousemove "${card[@]}" click 1
shot x-gallery-dark.png 4
xdotool mousemove "${tile[@]}" click 1
shot x-viewer-dark.png
xdotool key Escape
sleep 1
xdotool key ctrl+3
shot x-downloads-dark.png 2
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || { echo "xvfb: the window is named '$name', not Mezzotint" >&2; exit 1; }
# The lock, only with SMOKE_LOCK=1 (it takes five real minutes; run it before a release): a keyed library opened
# with MEZZOTINT_KEY, Lock after 5 minutes, then five real minutes without input (no test hook shortens it in the
# release build)
if [ "${SMOKE_LOCK:-}" != 1 ]; then
  echo "xvfb: the 5-minute lock step skipped (SMOKE_LOCK=1 runs it)"
  exit 0
fi
# the passphrase first: no key anywhere Mezzotint looks, so Key needed asks; the passphrase typed into its field
# opens it
kill $pid
wait $pid 2>/dev/null || true
data=$keyed
extra=()
start
sleep 3
xdotool mousemove "${key_field_first[@]}" click 1
xdotool type --delay 20 "$smoke_pass"
# Enter in the field opens, as Open does: one coordinate fewer to keep in step with the card
xdotool key Return
shot x-passphrase.png 6
[ "$(strip "$out/x-passphrase.png")" -gt 1 ] || { echo "xvfb: the passphrase didn't open it" >&2; exit 1; }
kill $pid
wait $pid 2>/dev/null || true
extra=(MEZZOTINT_KEY="$smoke_key")
start
sleep 4
xdotool key ctrl+comma
sleep 1
xdotool mousemove "${settings_security[@]}" click 1
sleep 1
xdotool mousemove "${lock_5[@]}" click 1
shot x-lock-set.png 1
[ "$(strip "$out/x-lock-set.png")" -gt 1 ] || { echo "xvfb: the keyed library didn't open" >&2; exit 1; }
sleep 305
import -window root "$out/x-locked.png"
[ "$(strip "$out/x-locked.png")" -eq 1 ] || { echo "xvfb: still open after 5 idle minutes" >&2; exit 1; }
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || { echo "xvfb: the locked window is named '$name', not Mezzotint" >&2; exit 1; }
# MEZZOTINT_KEY is still in the environment: only the typed key opens it
xdotool mousemove "${unlock[@]}" click 1
shot x-locked-empty.png 2
[ "$(strip "$out/x-locked-empty.png")" -eq 1 ] || { echo "xvfb: Unlock with an empty field opened it" >&2; exit 1; }
xdotool mousemove "${key_field[@]}" click 1
xdotool type --delay 20 "$smoke_key"
xdotool key Return
shot x-unlocked.png 4
[ "$(strip "$out/x-unlocked.png")" -gt 1 ] || { echo "xvfb: the typed key didn't unlock it" >&2; exit 1; }
name=$(xdotool getwindowname "$wid")
[ "$name" = Mezzotint ] || { echo "xvfb: the window is named '$name', not Mezzotint" >&2; exit 1; }
INNER
chmod +x "$work/run.sh"
mkdir -p "$work/home" && : >"$work/home/empty.env"

env -u WAYLAND_DISPLAY -u DISPLAY VK_DRIVER_FILES="$lvp" \
  xvfb-run -a -s '-screen 0 1280x800x24' "$work/run.sh" "$tgt/release/mezzotint" "$work/data" "$PWD/$out" "$work/home" "$site" "$work/keyed/data" "$smoke_key" "$family" "$work/family.txt" "$smoke_pass" "$PWD"
echo "xvfb: $out/x-galleries.png x-folded.png x-gallery.png x-viewer.png x-arrows.png x-spread.png x-strip.png x-details.png x-hidden.png x-play-{1,2,pre,hidden,back}.png x-kenburns.png x-selected.png x-trash.png x-palette.png x-colour.png x-duplicates.png x-compare.png x-downloads.png x-watching.png x-find.png x-family-done.png x-sites-test.png x-keys.png x-filter.png x-saved.png x-security.png x-import.png x-tags.png x-collections.png x-rated.png x-smart-dialog.png x-smart-text.png x-smart.png x-more.png x-overview.png x-hide-menu.png x-hid.png x-revealed.png x-unhidden.png x-safe.png x-panic.png x-paused.png x-desktop.png x-about.png x-start-over.png x-tour.png x-paste.png x-site-editor.png x-justified.png x-theme.png x-customise.png x-rules.png x-plugin-hosts.png x-{galleries,gallery,viewer,downloads}-dark.png"
[ "${SMOKE_LOCK:-}" = 1 ] && echo "xvfb: $out/x-lock-set.png x-locked.png x-locked-empty.png x-unlocked.png x-passphrase.png"
exit 0

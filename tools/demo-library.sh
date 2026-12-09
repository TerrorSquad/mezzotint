#!/usr/bin/env bash
# Builds the demo library the showcase screenshots use, from tools/demo-library/manifest.json: public-domain
# artworks (CC0) from The Metropolitan Museum of Art's Open Access images, grouped into galleries.
# Usage: tools/demo-library.sh <data-dir> [cache-dir]
# Pictures are downloaded once into the cache (default target/demo-images), one request at a time about a second
# apart, then copied into <data-dir>/images/<gallery>/ in the library format: named by content id, at most 2400 px on
# the long side, with a gallery.json. The data folder is unencrypted. Needs python3 and imagemagick.
set -euo pipefail
cd "$(dirname "$0")/.."
data=${1:?usage: tools/demo-library.sh <data-dir> [cache-dir]}
cache=${2:-target/demo-images}
mkdir -p "$data/images" "$cache"
python3 -I - tools/demo-library/manifest.json "$data" "$cache" <<'PY'
import hashlib, json, os, re, subprocess, sys, time, urllib.request

manifest, data, cache = sys.argv[1:4]
m = json.load(open(manifest))
# a generic name, as the museums ask of API clients; nothing about who runs it
ua = {"User-Agent": "mezzotint-demo-library-builder"}
for g, gallery in enumerate(m["galleries"]):
    # the folder is a slug (the format's gallery names: a-z, 0-9 and -); the title is in gallery.json
    folder = os.path.join(data, "images", re.sub(r"[^a-z0-9]+", "-", gallery["title"].lower()).strip("-"))
    os.makedirs(folder, exist_ok=True)
    files, starred = [], []
    for i, item in enumerate(gallery["items"]):
        raw = os.path.join(cache, hashlib.sha1(item["image"].encode()).hexdigest()[:16] + ".jpg")
        if not os.path.exists(raw):
            print(f"demo-library: {item['image']}", file=sys.stderr)
            req = urllib.request.Request(item["image"], headers=ua)
            with urllib.request.urlopen(req, timeout=120) as r:
                body = r.read()
            open(raw + ".part", "wb").write(body)
            os.replace(raw + ".part", raw)
            time.sleep(1)
        jpg = subprocess.run(["convert", raw, "-auto-orient", "-resize", "2400x2400>", "-strip", "-quality", "88",
                              "jpg:-"], check=True, capture_output=True).stdout
        w, h = subprocess.run(["identify", "-format", "%w %h", "-"], input=jpg, check=True,
                              capture_output=True).stdout.split()
        name = hashlib.sha1(jpg).hexdigest()[:12] + ".jpg"
        open(os.path.join(folder, name), "wb").write(jpg)
        files.append({"file": name, "width": int(w), "height": int(h), "offset": i, "src": item["image"]})
        # a few stars, so the grid looks lived in
        if i % 5 == 1:
            starred.append(name)
    meta = {
        "title": gallery["title"],
        "sources": [{"url": gallery["source"], "scrapedAt": f"2026-11-{20 - g:02}T10:00:00.000Z"}],
        "files": files,
    }
    json.dump(meta, open(os.path.join(folder, "gallery.json"), "w"))
    json.dump(starred, open(os.path.join(folder, "starred.json"), "w"), separators=(",", ":"))
    print(f"demo-library: {gallery['title']}: {len(files)} pictures", file=sys.stderr)
PY

#!/usr/bin/env bash
# Builds the sample pictures' release asset, stillroom-demo-1.zip (M28, decision 3), from
# tools/demo-library/manifest.json: the same public-domain Met artworks (CC0) the screenshots use.
# Usage: tools/demo-asset.sh [cache-dir] [out-file]
# The pictures come from demo-library.sh's cache (default target/demo-images); any missing are fetched first by
# running demo-library.sh into a throwaway folder. Each gallery is a folder named by its title, its pictures numbered
# in the manifest's order, at most 1600 px on the long side, stripped, quality 85; CREDITS.txt at the top lists every
# artwork. Entries are stored (not compressed), sorted, with fixed times and modes, so the same cache and
# ImageMagick build the same bytes. Prints the size and SHA-256 to pin in crates/stillroom-core/src/demo.rs; the owner
# uploads that exact file to the `demo-1` release. Needs python3 and imagemagick.
set -euo pipefail
cd "$(dirname "$0")/.."
cache=${1:-target/demo-images}
out=${2:-target/demo/stillroom-demo-1.zip}
mkdir -p "$(dirname "$out")" "$cache"

missing=$(python3 -I - tools/demo-library/manifest.json "$cache" <<'PY'
import hashlib, json, os, sys
m = json.load(open(sys.argv[1]))
print(sum(not os.path.exists(os.path.join(sys.argv[2], hashlib.sha1(i["image"].encode()).hexdigest()[:16] + ".jpg"))
          for g in m["galleries"] for i in g["items"]))
PY
)
if [ "$missing" != 0 ]; then
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  tools/demo-library.sh "$tmp/data" "$cache"
fi

python3 -I - tools/demo-library/manifest.json "$cache" "$out" <<'PY'
import hashlib, json, os, subprocess, sys, zipfile

manifest, cache, out = sys.argv[1:4]
m = json.load(open(manifest))
entries = {}
credits = [
    "Stillroom's sample pictures",
    "",
    "Public-domain artworks from The Metropolitan Museum of Art's Open Access collection,",
    f"released under {m['licence']}: https://creativecommons.org/publicdomain/zero/1.0/",
    "",
]
for gallery in m["galleries"]:
    # the folder's name becomes the gallery's title on import: a plain name, no separator or leading dot
    folder = gallery["title"].replace("/", "-").replace("\\", "-").lstrip(".")
    credits += [folder, "=" * len(folder)]
    for i, item in enumerate(gallery["items"]):
        raw = os.path.join(cache, hashlib.sha1(item["image"].encode()).hexdigest()[:16] + ".jpg")
        jpg = subprocess.run(["convert", raw, "-auto-orient", "-resize", "1600x1600>", "-strip", "-quality", "85",
                              "jpg:-"], check=True, capture_output=True).stdout
        name = f"{folder}/{i + 1:02}.jpg"
        entries[name] = jpg
        credits += [
            f"{i + 1:02}.jpg: {item['title']}",
            f"    {item['artist']}, {item['date']}",
            f"    {item['credit']}",
            f"    {item['page']}",
            f"    {m['licence']}",
        ]
    credits.append("")
entries["CREDITS.txt"] = ("\n".join(credits)).encode()

with zipfile.ZipFile(out + ".part", "w", zipfile.ZIP_STORED) as z:
    for name in sorted(entries):
        info = zipfile.ZipInfo(name, date_time=(2026, 1, 1, 0, 0, 0))
        info.create_system = 3
        info.external_attr = 0o100644 << 16
        info.compress_type = zipfile.ZIP_STORED
        z.writestr(info, entries[name])
os.replace(out + ".part", out)
body = open(out, "rb").read()
print(f"{out}: {len(entries) - 1} pictures in {len(m['galleries'])} galleries")
print(f"SIZE: u64 = {len(body)};")
print(f'SHA256: &str = "{hashlib.sha256(body).hexdigest()}";')
PY

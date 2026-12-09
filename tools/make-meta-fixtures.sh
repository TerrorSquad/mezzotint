#!/bin/sh
# Makes the metadata and JPEG XL test pictures in crates/mezzotint-core/tests/fixtures/pictures/ (ADR 0024). Run
# once by hand; the files are checked in, so tests never need these tools. Needs exiftool, cjxl and djxl (libjxl) and
# python3 (standard library only). Every text in them is written here by hand: no generator's real output.
#
#   exif.jpg        camera, lens, exposure, the date taken, software, orientation 6
#   gps.jpg         GPS only (latitude, longitude, altitude)
#   a1111.jpg       A1111 parameters in EXIF UserComment (as A1111 saves a JPEG)
#   a1111.png       A1111 parameters in a tEXt `parameters` chunk
#   comfy.png       ComfyUI `prompt` (API graph) and `workflow` tEXt chunks
#   small.jxl       a bare JPEG XL codestream, 16x12, lossless
#   container.jxl   the same in the ISO BMFF container
#   oriented.jxl    a JPEG transcoded to JPEG XL with EXIF orientation 6 in its header
#   exif.jxl        exif.jpg transcoded, its EXIF in a plain `Exif` box
#   details.jpg     (crates/mezzotint-app/tests/fixtures/) exif.jpg's camera data, the A1111 UserComment and GPS
#                   together, for the window's details panel and its smoke screen
#   huge-header.jxl a hand-built codestream header claiming 100000 x 100000 pixels, no picture after it
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/crates/mezzotint-core/tests/fixtures/pictures"
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# A 16x12 gradient as PPM, then PNG and JPEG through libjxl's own tools.
python3 -I - "$work/base.ppm" <<'EOF'
import sys
w, h = 16, 12
px = bytearray()
for y in range(h):
    for x in range(w):
        px += bytes([x * 16, y * 20, 128])
open(sys.argv[1], "wb").write(b"P6\n%d %d\n255\n" % (w, h) + px)
EOF
cjxl --quiet "$work/base.ppm" "$out/small.jxl" -d 0
cjxl --quiet "$work/base.ppm" "$out/container.jxl" -d 0 --container=1
djxl --quiet "$out/small.jxl" "$work/base.png"
djxl --quiet "$out/small.jxl" "$work/base.jpg"

et() { exiftool -q -overwrite_original "$@"; }

cp "$work/base.jpg" "$out/exif.jpg"
et -all= -Make=Canon -Model="Canon EOS R5" -LensModel="RF24-70mm F2.8 L IS USM" -ExposureTime=1/250 -FNumber=2.8 \
  -ISO=400 -FocalLength=35 -FocalLengthIn35mmFormat=52 -EXIF:Flash#=1 -DateTimeOriginal="2024:05:01 12:34:56" \
  -OffsetTimeOriginal="+02:00" -Software="Test Software 1.0" -Orientation#=6 "$out/exif.jpg"

cp "$work/base.jpg" "$out/gps.jpg"
et -all= -GPSLatitude=48.858222 -GPSLatitudeRef=N -GPSLongitude=2.2945 -GPSLongitudeRef=W -GPSAltitude=35.5 \
  -GPSAltitudeRef=0 "$out/gps.jpg"

params='a lighthouse on a cliff, (sunset:1.2), oil painting
Negative prompt: blurry, lowres
Steps: 20, Sampler: DPM++ 2M Karras, CFG scale: 7, Seed: 1234567890, Size: 512x512, Model hash: abc123, Model: dreamy_v1, Lora hashes: "one: 1a, two: 2b", Version: v1.0'

cp "$work/base.jpg" "$out/a1111.jpg"
et -all= -UserComment="$params" "$out/a1111.jpg"

app="$root/crates/mezzotint-app/tests/fixtures"
cp "$out/exif.jpg" "$app/details.jpg"
et -Orientation#=1 -UserComment="$params" -GPSLatitude=48.858222 -GPSLatitudeRef=N -GPSLongitude=2.2945 \
  -GPSLongitudeRef=W -GPSAltitude=35.5 -GPSAltitudeRef=0 "$app/details.jpg"

oriented="$work/oriented.jpg"
cp "$work/base.jpg" "$oriented"
et -Orientation#=6 "$oriented"
cjxl --quiet --lossless_jpeg=1 "$oriented" "$out/oriented.jxl"
# exif.jpg's EXIF in a plain (not Brotli-compressed) `Exif` box, beside the picture's own pixels
cjxl --quiet --lossless_jpeg=1 --compress_boxes=0 "$out/exif.jpg" "$out/exif.jxl"

# PNG text chunks: tEXt written straight after IHDR (where generators put them), CRCs from zlib.
python3 -I - "$work/base.png" "$out" "$params" <<'EOF'
import json, struct, sys, zlib
base, out, params = sys.argv[1], sys.argv[2], sys.argv[3]
png = open(base, "rb").read()
ihdr_end = 8 + 8 + 13 + 4

def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

def with_text(pairs):
    extra = b"".join(chunk(b"tEXt", k.encode("latin-1") + b"\0" + v.encode("latin-1")) for k, v in pairs)
    return png[:ihdr_end] + extra + png[ihdr_end:]

open(out + "/a1111.png", "wb").write(with_text([("parameters", params)]))
prompt = {
    "3": {"class_type": "KSampler", "inputs": {"seed": 42, "steps": 25, "cfg": 6.5, "sampler_name": "euler",
          "scheduler": "normal", "model": ["4", 0], "positive": ["6", 0], "negative": ["7", 0],
          "latent_image": ["5", 0]}},
    "4": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "dreamy_v1.safetensors"}},
    "5": {"class_type": "EmptyLatentImage", "inputs": {"width": 512, "height": 512, "batch_size": 1}},
    "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "a red fox in snow", "clip": ["4", 1]}},
    "7": {"class_type": "CLIPTextEncode", "inputs": {"text": "watermark, text", "clip": ["4", 1]}},
}
workflow = {"nodes": [], "links": []}
open(out + "/comfy.png", "wb").write(with_text([("prompt", json.dumps(prompt)), ("workflow", json.dumps(workflow))]))
EOF

# A JPEG XL codestream header by hand: FF 0A, then the SizeHeader with both sides as U32 selector 3 (30 bits + 1)
# and the image metadata's all_default bit. Bits are written least significant first.
python3 -I - "$out/huge-header.jxl" <<'EOF'
import sys
bits = []
def put(value, n):
    for i in range(n):
        bits.append((value >> i) & 1)
put(0, 1)            # not small
put(3, 2); put(100000 - 1, 30)   # height
put(0, 3)            # no ratio
put(3, 2); put(100000 - 1, 30)   # width
put(1, 1)            # metadata: all default
while len(bits) % 8:
    bits.append(0)
body = bytes(sum(b << i for i, b in enumerate(bits[k:k + 8])) for k in range(0, len(bits), 8))
open(sys.argv[1], "wb").write(b"\xff\x0a" + body + bytes(32))
EOF

ls -l "$out"

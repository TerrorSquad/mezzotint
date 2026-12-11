#!/usr/bin/env bash
# Exports the face finder Blur faces uses (ADR 0038) to ONNX: YOLOv11l-face from akanametov/yolo-face's 1.0.0
# release (AGPL-3.0, as trained with Ultralytics), opset 17, dynamic height and width, no NMS, one output (1, 5, N):
# centre x, centre y, width, height, score. Mezzotint letterboxes the picture itself (RGB / 255, grey 114) and merges
# overlaps (IoU 0.5) in `looks/faces.rs`.
# Usage: tools/face-model.sh [out-dir]   (default target/face-model)
# Runs in a throwaway venv with pinned Ultralytics and PyTorch (CPU), checks the weights' SHA-256 first, and prints
# the ONNX file's size and SHA-256. The file Mezzotint pins is the one on the `models-1` release, made this way; an
# export on another machine or library build may differ in bytes but answers the same (checked against onnxruntime
# on that file). Needs python3 (3.12) and curl.
set -euo pipefail
out=${1:-target/face-model}
weights_url=https://github.com/akanametov/yolo-face/releases/download/1.0.0/yolov11l-face.pt
weights_sha=ba0000a5945ef6c4b5841b06478ff9a55649073d01cf98f382dd4991100c9514
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

curl -fsSL -o "$work/yolov11l-face.pt" "$weights_url"
echo "$weights_sha  $work/yolov11l-face.pt" | sha256sum -c --quiet

python3 -m venv "$work/venv"
"$work/venv/bin/pip" install -q --index-url https://download.pytorch.org/whl/cpu torch==2.15.0
"$work/venv/bin/pip" install -q ultralytics==8.4.233 onnx==1.23.2 onnxslim==0.1.99

(cd "$work" && "$work/venv/bin/python" -I - <<'PY'
from ultralytics import YOLO
YOLO("yolov11l-face.pt").export(format="onnx", dynamic=True, nms=False, simplify=True, opset=17, imgsz=640)
PY
)
cp "$work/yolov11l-face.onnx" "$out/"
printf 'size %s bytes\n' "$(stat -c %s "$out/yolov11l-face.onnx")"
sha256sum "$out/yolov11l-face.onnx"

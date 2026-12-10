# 0032. Face blur: YuNet in tract, a blurred copy beside the original

- Date: 2026-12-10
- Status: Accepted

## Context

The owner asked for Loupe's AI features built into Mezzotint (plan `drafting-table/mezzotint/plans/2026-12-09-m36-ai-from-loupe.md`).
They can't be plugins: the plugin sandbox (512 MiB, 30 s a call, no files) can't hold these models. The first with
a model is **Blur faces**: a copy of a picture with every face blurred, for sharing a picture without the people in
it.

## Decision

- **The model: YuNet 2023mar** from the OpenCV Zoo (`face_detection_yunet_2023mar.onnx`, 232,589 bytes), MIT licence
  (OpenCV Zoo's `models/face_detection_yunet/LICENSE`). MIT is compatible with Mezzotint's GPL-3.0-or-later. It is
  pinned like CLIP's files (ADR 0015): the address on Hugging Face at commit
  `3cc26e7f1014a5ee5d74a42acee58bafc9d0a310`
  (`https://huggingface.co/opencv/face_detection_yunet/resolve/3cc26e7f…/face_detection_yunet_2023mar.onnx`), its
  size and its SHA-256 `8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4` in `looks/faces.rs`,
  checked on download and again on every load (a damaged file is removed).
- **The download only on a click.** Settings › Search by look's **Blur faces** section has its own button; the
  file comes through `Downloads::fetch_model` (the same `Net`, the same one-at-a-time slot as CLIP's) into
  `<data>/stillroom/models/yunet/`. Never at start, never by itself, never by the action: without the model
  **Blur faces** says where to get it and does nothing. It needn't have Search by look turned on. Settings names the
  model and its licence beside the button.
- **Running it.** tract (the pinned 0.23.11), the picture fitted inside 640 × 640 at the top left as OpenCV feeds it
  (BGR 0–255), the three strides decoded as OpenCV's `FaceDetectorYN` reads them (score the square root of class ×
  objectness, at least 0.6; overlaps above 0.3 IoU merged). Off the UI thread, about 30 ms in a release build. The
  viewer's own full-size decode is used when it holds one upright and whole; otherwise the file is decoded once on
  the same path as everywhere (`decode_oriented`).
- **The blur.** Each face's box grows by a quarter each side; that region is shrunk to a sixteenth, enlarged back
  smoothly and blurred again, then drawn through an ellipse that fades over its outer fifth. A test holds that no
  fine detail is left inside (`blur_leaves_no_detail_and_nothing_else_changes`).
- **What it writes: a new picture, never over the original.** The copy goes into the same gallery through
  `Edit::AddPictures` (an import's path: content-id name, temporary file then hard link, sealed with a key, a
  `gallery.json` `files` entry with no source), encoded as the original's kind where Mezzotint writes it (JPEG,
  WebP), else PNG. With a custom Gallery order (`order.json`) it goes right after the original (`after`). Undo
  sets it aside (and puts the order back), like any added picture. No face found: a toast, nothing written.
- **What it never does.** Face boxes live only for the call: never stored, indexed, logged or sent anywhere, never
  in `Debug` of anything kept. No face search, no face grouping. Nothing runs under quick-hide's cover, while locked
  or converting; one still running when the cover goes up, the library locks or closes is dropped and writes
  nothing.

## Consequences

- One more pinned model file and one more own folder under `stillroom/models/`; like CLIP's it isn't sealed (it is
  public), so its presence shows the button was pressed.
- A face turned away, very small or half hidden can be missed; Help says to look the copy over before sharing it.
- Upscale (Real-ESRGAN, the plan's third step) follows the same rules; it amends this ADR or gets 0033.

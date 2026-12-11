# 0038. Blur faces while browsing

- Date: 2026-12-11
- Status: Accepted (supersedes 0032)

## Context

ADR 0032's **Blur faces** added a blurred copy of one picture beside the original. What the owner wanted was to
browse a gallery without seeing the faces in it: every thumbnail and every viewer frame, with faces partly covered
found too, hidden by their outline (head and hair) rather than a box, as blur or as pixels. YuNet, 0032's model,
missed most partly hidden faces.

## Decision

- **Look once, remember the outlines** (approach A; drawing a blur at every decode by running the models then was
  slow and would flash faces). A gallery's menu has **Blur faces in this gallery** and **Stop blurring faces**. On,
  the gallery is looked through once in the background, one gallery at a time, on up to four threads, saving every
  20 answers, so a stop (the cover, a lock, a close, quitting) carries on where it was next time. Pictures that
  arrive later (a download, an import, a merge) have no answer yet and are looked at on the next round (a check a
  minute while nothing runs).
- **Models**, fetched only on Settings › Search by look's Blur faces button (one button, their total size), each
  pinned by address, size and SHA-256 in `looks/faces.rs` and checked on download and on load:
  - Finder **YOLOv11l-face** (akanametov/yolo-face 1.0.0, trained with Ultralytics, so treated as AGPL-3.0, which
    GPL-3.0-or-later can combine with). Its release has no ONNX: `tools/face-model.sh` exports it (pinned
    ultralytics in a throwaway environment, opset 17, dynamic size, no NMS, output cx, cy, w, h, score) and the file
    is hosted as an asset of Mezzotint's own `models-1` release. Letterboxed to 640 on grey 114, score 0.16, NMS 0.5.
    Measured on a 1,000-picture WIDER FACE validation subset and a masked-face set at precision 0.90: heavily
    hidden faces 76% (YuNet 26%), partly hidden 90% (55%), masked 97% (83%), all 93% (71%). About 1 s a picture on
    one thread in tract.
  - Outline **MediaPipe selfie multiclass 256** (Apache-2.0, an ONNX conversion checked against Google's tflite to
    within 1e-4, labels identical on public photos): hair, face skin and accessories on the face's box grown 60%
    each side, joined to the box's oval, holes filled, the edge feathered outward.
  - Fallback **MediaPipe face landmarker** (Apache-2.0): its face-oval polygon joins the outline when face skin
    covers under a quarter of the box (a face mostly covered).
  - About lists the three with their licences. The finder was trained on WIDER FACE, whose terms are labelled
    non-commercial; the weights' own licence is what Mezzotint follows, as with YuNet before.
- **Stored** in `<data>/mezzotint/face-blur.json`, an own file (`OWN_FILES`, `FOLDER_REFS` for gallery names,
  sealed with a key, atomic, through `fsio`): the blurred galleries, and per picture whether it was looked at and its
  areas (box fractions of the upright picture, the alpha as a small PNG, `found` or `hand`); a found area removed by
  hand leaves its box so a later look never brings it back. Backed up; not in the rebuild file; removed by Start
  over; a gallery's entries go with **Stop blurring faces** and the purge, a picture's when it is purged; merges,
  splits and links carry them to the new gallery. A file that won't read hides everything and is never written.
- **Never shown unhidden**: every decode of a blurred gallery's picture (the thumbnail loader, the viewer's full
  size, thumbnail and strip, the compare view, Duplicates, the Trash) is hidden in memory before it is uploaded; a
  picture not looked at yet is hidden whole. A decode remembers what it was drawn under, so a change loads it again
  and one drawn unhidden never stands in for a picture now hidden. An animation in a blurred gallery shows as its
  hidden still. Copy picture there asks first ("This copies the picture without its blur"). The pictures on disk
  and the thumbnails cache never change.
- **By hand** in the viewer: **Add a blur** (drag a box: the outline found inside it, or the box's oval) and
  **Remove a blur** (click it). Adding in a gallery not blurred yet turns it on.
- **Style**: `prefs.json` `faceBlur.style`, `blur` or `pixelate`, one choice for the library, on Settings.
- Nothing runs under the cover, while locked or converting. Face data is never searchable, grouped, logged, in
  `Debug`, or sent anywhere.

## Consequences

- Turning a gallery on is not an `Edit`: like `seen.json`, the file is the window's own record, and **Stop blurring
  faces** forgets the faces with no undo (they can be found again by turning it back on).
- About 123 MB of models; finding takes about a second a picture per thread.
- A restore into another library doesn't bring a gallery's blur with it (`face-blur.json` is the library's own,
  restored only with the library's own files).

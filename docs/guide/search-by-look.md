# Search by look

Turn on **Search by look** in Settings and Mezzotint looks at each picture, on this computer only, to find them by
colour and by likeness. It works on two pictures at a time in the background, pauses while a slideshow plays, and
can be paused in Settings. It is off at first.

- **Colour**: a colour button sits beside the search. Pick a colour, then **Find this colour** for pictures mostly
  that colour (it counts when it covers about a fifth of the picture). Pictures not looked at yet are left out, and
  the results say how many are still to go.
- **A picture file**: drop one on the search box to find pictures like it. It is only read, never kept or copied.
- **More like this** (right-click a picture, or M in the viewer) shows the pictures most like it. It works with the
  switch off too, from each picture's fingerprint.
- **Words** ("red car at night") need a model, downloaded once from Settings when you ask. Then the By look button
  beside the Galleries search sends the typed words there. With the model, the tag editor and the viewer's details
  also offer **Suggested** tags; nothing is added until you click one.

Results are rankings by likeness and can be wrong. What it notes of each picture stays in the library's index,
sealed in an encrypted library. The model files are public and not sealed, so their presence in `mezzotint/models`
shows the feature was on; remove that folder to remove them.

## Blur faces

**Blur faces**, in a picture's menu, adds a copy with every face it finds blurred. The original stays; Undo takes
the copy away. It needs the face model (under 1 MB, **Face model** under **Blur faces** in Settings); faces are
found on this computer and nothing about them is kept. A face turned away, very small or half hidden may be
missed: look the copy over before you share it.

## Upscale

**Upscale…**, in a picture's menu, adds a copy two or four times as big, its detail filled in by a model. The dialog
says how big and about how long; Stop ends it and adds nothing. It needs the upscale model (about 5 MB, **Upscale
model** under **Upscale** in Settings). The model guesses at detail the picture never had: the copy isn't a truer
record than the original.

# Search by look

Turn on **Search by look** in Settings and Mezzotint looks at each picture, on this computer only, to find them by
colour and by likeness. It works on two pictures at a time in the background, pauses while a slideshow plays, and
can be paused in Settings. It is off at first.

- Colour: a colour button sits beside the search. Pick a colour, then **Find this colour** for pictures mostly
  that colour (it counts when it covers about a fifth of the picture). Pictures not looked at yet are left out, and
  the results say how many are still to go.
- A picture file: drop one on the search box to find pictures like it. It is only read, never kept or copied.
- **More like this** (right-click a picture, or M in the viewer) shows the pictures most like it. It works with the
  switch off too, from each picture's fingerprint.
- Words ("red car at night") need a model, downloaded once from Settings when you ask. Then the By look button
  beside the Galleries search sends the typed words there. With the model, the tag editor and the viewer's details
  also offer **Suggested** tags; nothing is added until you click one.

Results are rankings by likeness and can be wrong. What it notes of each picture stays in the library's index,
sealed in an encrypted library. The model files are public and not sealed, so their presence in `mezzotint/models`
shows the feature was on; **Remove the model** (and **Remove the models** under Blur faces) deletes them, and they can
be downloaded again.

## Blur faces

**Blur faces in this gallery**, in a gallery's **More** menu (the … button) or its right-click menu on Galleries,
hides every face in it: in thumbnails, the viewer, slideshows, Duplicates and the Trash. Mezzotint looks through
the gallery once in the background ("Looking for faces… 120 of 800" over the gallery) and remembers where each face
is, its head and hair traced round. A picture not looked at yet is hidden whole until its turn; pictures that arrive
later (a download, an import) are looked at too. The pictures themselves never change. **Stop blurring faces** shows
them again and forgets where the faces were.

In the viewer, **Add a blur** (right-click the picture) hides a face Mezzotint missed: drag a box round it. **Remove
a blur** shows a face hidden by mistake: click its blur. Esc cancels either. A face you added stays, and one you
removed stays shown, when the gallery is looked through again. **Copy picture** in a blurred gallery asks first: it
copies the picture without its blur.

It needs the face models (about 124 MB, **Face models** under **Blur faces** on Settings' Privacy page, one
button). **Style**
there hides faces with a **Blur** or a **Pixelate**, for the whole library. Faces are found on this computer only;
where they are is kept in the library (sealed in an encrypted one), never searchable and never sent anywhere. A
face turned right away or very small may still be missed: look a gallery over before you show it to someone. The
models' names and licences are under **Third-party licences** in Settings' About page.

## Upscale

**Upscale…**, in a picture's menu, adds a copy two or four times as big, its detail filled in by a model. The dialog
says how big and about how long; Stop ends it and adds nothing. It needs the upscale model (about 5 MB, **Upscale
model** under **Upscale** on Settings' Viewer & Slideshow page; its name and licence are in About). The model guesses at detail the picture never had: the copy isn't a truer
record than the original.

<!-- shot: viewer | The viewer: a Hokusai print filling a dark stage, with Back, a 1 of 20 counter, play, timer, star
and details controls at the top and a filmstrip of thumbnails below. -->

# The viewer

Click a picture in a gallery to open it. The viewer is always dark, whatever the theme, and the sidebar folds away
while it shows (B brings it back). The picture grows out of its tile as it opens, unless your system asks for reduced
motion.

- Left and Right show the previous and next picture, Home and End the first and last; Shift with an arrow goes to
  the previous or next gallery. Pointing at a side shows an arrow for the same step.
- Scroll to zoom and drag to move round. F switches between fitting, filling and the picture's own size.
- I shows the details, Shift+F full screen, H hides the controls, Esc closes a panel, zooms out or leaves.
- Right-click for the star, the details, tags, **Copy picture**, **Open the source page**, setting aside and more.
- R and Shift+R turn the picture, X mirrors it: only what you see, never the file, and the next picture opens
  upright.

Press **?** in the viewer for every key.

## Details

The details show the **Aspect ratio**, when it was **Taken**, the **Camera**, the **Exposure**, a generated
picture's **Generation** data (prompt, seed, model) and a **Histogram**. Where a picture was taken shows only after
**Show location**, as text, until the next picture. Mezzotint reads this only while the details show and never
saves, searches or sends it. Downloads and imports have their camera data removed, so most show none.

## Animations

GIF, animated WebP and animated PNG play while on screen; grids play them as **Play animations in grids** says
([Appearance](appearance.md)). K pauses or plays, comma and
full stop step a frame. When the system asks for less motion, animations start paused. A very large one shows as a
still.

## Spread and strip

V goes through **Single**, **Spread** (two pages side by side, like a book) and **Strip** (every picture one under
another); the **View** button in the top bar names them too. A spread can read **Right to left** and show the
**Cover alone**. Both draw stills at fit: no zoom, turning or animation.

## Trackpad, mouse and bars

A sideways swipe shows the next or previous picture, once per swipe; a pinch zooms; the mouse's side buttons step.
A click on the picture hides the top bar and the filmstrip, another brings them back. On the Viewer & Slideshow
page of Settings choose what the **Filmstrip and bars** do (fade when idle, or stay), what happens **At the last
picture** (stop, or go back to the first), what the **Mouse wheel** and a **Double-click** do and whether **Swipe
to change pictures** is on.

Three more rows there set how the viewer zooms and moves on. **Opens at** is **Fit** (the whole picture) or
**Actual size** (one picture pixel to one screen pixel); a slideshow still starts at fit. **Zoom when you move on**
is **Back to fit**, or **Keep**: a picture you zoomed into by hand keeps that zoom on the next one, centred on the
same part of the picture (not while a slideshow plays). **After a star or rating** is **Stay**, or **Show the next
picture**: a star or a rating moves on to the next picture, stopping at the last one unless **At the last picture**
goes back to the first. **Move to Trash** always shows the next picture.

## Copy picture

**Copy picture** (Ctrl+C in the viewer, or a picked picture in a gallery) puts it on the clipboard as a PNG, never
through a file. From an encrypted library it leaves the clipboard after a minute, at a lock, at the panic key and
when Mezzotint quits, unless you copied something else since. A clipboard manager may keep its own copy. On
Wayland other programs can't paste it yet.

## Go to gallery

From a picture listed outside its gallery (Starred, a picture search, a smart folder of pictures, a slideshow of
many galleries or a look search), right-click it and choose **Go to gallery**, in the grid or the viewer: its
gallery opens with that picture in view and the keyboard on it. A gallery's own pictures don't offer it.

## The source page

**Open the source page** opens the web page a picture or gallery was downloaded from in your browser: only web
pages, one per click, never under the cover. In the details panel, right-click the **Source** address for
**Open in browser** and **Copy address**.

# Importing and exporting

## Import

Choose **Import** in the sidebar, then **Choose folder…**. The folder becomes a gallery, and so does each folder
directly inside it that holds pictures. Untick any you don't want, choose **Copy** or **Move**, and press
**Import**.

- Copy leaves your folder as it was. Move removes each original only after its copy has been written and read back.
- A picture already in the library is skipped.
- Camera and place details (EXIF) are removed; a picture whose details can't be removed is left out and named.
  Videos come in as they are.
- Undo sets the new galleries aside; it doesn't put moved files back.

With a [plugin](plugins.md) that imports, **Import from…** offers "A folder…" beside the plugin's importers.

## Bring tags and ratings along

Files that other programs leave beside pictures come along with them. For a picture `photo.jpg`, Mezzotint reads:

- `photo.jpg.xmp` or `photo.xmp`: tags, rating, star and source address (what digiKam, darktable, Lightroom and
  Mezzotint's own export write);
- `photo.jpg.txt`: one tag a line, and a web address on its own line as the source address (Hydrus);
- `photo.jpg.json`: only its tags (gallery-dl).

A folder's `gallery.xmp` gives the gallery its title, tags, note, rating and source address. Tags from several files
are joined. A file that won't read is skipped and counted, and these files aren't counted as left where they are. A
**Move** import moves the pictures only: these files stay where they were.

When anything comes along, a line over the galleries says how many pictures it is for, with a switch,
**Bring tags, ratings and notes** (on). Turn it off to bring the pictures only. A picture already in the library is skipped, and so
is what came with it.

A gallery's or a picture's web address comes along as its source, so a later download of the same gallery adds to the
gallery you imported instead of making another. The folder you picked is never recorded.

## From Eagle

Pick the Eagle library (the `.library` folder), or the folder that holds it: on a Mac, where Eagle's library can look
like a single file, pick the folder around it. When the folder you pick holds an Eagle library, only the library is
read: import ordinary folders beside it on their own. Each Eagle folder becomes a gallery (a folder inside another is named
"Parent / Child"), and pictures in no folder go to a gallery named after the library. A picture in several folders
goes into the first one only; pictures in Eagle's trash are left out. Tags, star ratings, web addresses and a folder's
description come along.

**Import** copies, never moves: **Move** is off for an Eagle library, since Eagle would lose track of its pictures.
Eagle's notes on single pictures aren't kept, because Mezzotint keeps notes per gallery; the notice counts them.

## From Hydrus

In Hydrus, export the files with their tags written to `.txt` files beside them, then import that folder.

## From gallery-dl

Run gallery-dl with its option to write metadata files, then import the folder of the site you downloaded from: each
picture's `.json` file brings its tags.

## Drop or paste

Drag folders from your file manager onto the window: **Import** opens with them listed, and waits for you to press
**Import**. Several folders are listed together.

Drag picture files onto the window and they become one new gallery, named after their folder; on a gallery's screen
they go into that gallery instead. Files that aren't pictures Mezzotint reads are left out and counted. One drop
takes at most 200 files and 512 MB: for more, import their folder.

**Paste** (Ctrl+V on Galleries or a gallery) does the same with a copied picture: a new gallery called Pasted picture,
or into the gallery you are in. Copied web addresses go to the panel above the Downloads box instead, and wait there
for **Download**. In a text field, Ctrl+V pastes into the field as usual.

Either way it is one step Ctrl+Z (or the notice's **Undo**) takes back. The pictures are read in memory: nothing is
written outside the library, and Mezzotint keeps no record of where they came from. Nothing comes in under the cover,
while locked or in the viewer. In Safe mode a new gallery isn't marked safe, so it is hidden until you mark it.

## Export

Pick galleries and choose **Export…** from the bar's More menu (or a right-click, or **Export gallery…** in a
gallery's More menu). Choose a folder, a ZIP or a CBZ and where to put it. Pictures are numbered in the gallery's
order, hidden ones are left out, and nothing already there is overwritten.

An export is a plain copy anyone who can open the folder can see. From an encrypted library Mezzotint says so every
time, and **Export anyway** goes ahead. **Export to…** does the same with a plugin that exports.

## Tags and notes in XMP files

A folder export also has **Write tags, ratings, notes and sources as XMP files**, on by default and shown only while
Folder is chosen. Each picture that has tags, a rating, a star or a source address gets a file named after it (`0001.jpg.xmp`
beside `0001.jpg`), and the gallery gets `gallery.xmp` with its title, tags, note, rating and source address. A picture
with none of those gets no file.

Programs that read XMP files beside pictures, such as digiKam, darktable and Lightroom, pick up the tags and the
rating. A ZIP or CBZ has no XMP files: those formats hold only the pictures.

What is never written: whether a gallery or picture is hidden or safe, what you have seen, a collection, a colour label,
face blur, or where the library is. Pictures left out of the export (hidden or set aside) get no file.

The files are plain text, and a source address is the web page the picture or gallery came from. From an encrypted
library the warning says so too: its tags, ratings, notes and the addresses they came from go with the copy, readable
by anyone who can open the folder. Untick the box to export pictures only.

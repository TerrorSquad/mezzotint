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

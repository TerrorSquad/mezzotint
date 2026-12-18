<!-- shot: galleries | The Galleries screen: a sidebar with Galleries, Home, Starred and Downloads, and a grid of
gallery covers with picture counts, sizes and dates. -->

# Getting started

Mezzotint keeps your galleries in a library: a folder on your computer.

## The first start

Mezzotint offers three choices: **Start a new library** makes the folder it suggests and opens it, **Open a
library…** picks one you already have, and **Rebuild from a file…** makes a new library from a
[rebuild file](backup.md#the-rebuild-file).

A new library's empty Galleries offers **Add sample pictures**: 92 public-domain artworks in 7 galleries (about 30 MB), downloaded from Mezzotint's release page only when you click it, checked against a fixed size and fingerprint, then imported like any folder; Undo takes them out.

## When the library isn't there

Mezzotint opens the library it used last. When that folder isn't where it was left, it says so: "Mezzotint can't
find" and the folder, since it may have been moved, renamed or deleted, or its drive isn't plugged in. Only a folder
on a removable drive whose drive is gone reads "The library is on a drive that isn't plugged in".

- **Find it…**: pick the folder where the library is now. When it is the same library, it opens and Mezzotint
  remembers its new place. Another library says "This is another library." and waits for **Open anyway**; a folder
  that holds no library says so and nothing changes. Mezzotint reads only the folder you pick: it never searches
  your disk.
- **Try again**: for a drive you have just plugged in.

## Recent libraries

Once you have opened two libraries or more, they are listed under **Recent libraries**, the newest first: click one
(or move to it with the arrow keys and press Enter) to open it. An encrypted library's row reads **Encrypted
library**, its folder hidden until **Show path** on that row. **Remove from this list** forgets the row; the
library's folder is never touched. The list holds the last ten and lives beside Mezzotint's other settings, outside
every library.

To use another library later, choose **Switch library…** (the More menu on Galleries, the File menu or the palette):
it shows the same choices and the recent libraries. The library open now stays open until you pick another, then
closes as a lock closes it.

A new library isn't encrypted. While Galleries is empty it offers to encrypt it: the easiest time to do it. See
[Encryption](encryption.md).

## Getting around

The sidebar takes you round: **Galleries** (every gallery), **Home** (where you left off and what's new: see
[Home](home.md)), **New pictures** (what you haven't opened yet: see [Deciding what to keep](deciding.md)), **Starred**
(every starred picture), **Overview** (where the library came from), **Downloads** (paste
gallery addresses), **Sites** (how each site is read), **Import**, **Duplicates**, **Trash**, **Rules** and **Plugins**
(under Automate) and **Settings**. Privacy, Help and **Find anything** sit at its foot. **Find anything** (Ctrl+K) finds an action, a gallery or a setting by typing: see
[Keyboard](keyboard.md).

A new library's sidebar starts with **Galleries**, **Home**, **Starred**, **Downloads**, **Import**, **Collections**
and **Smart folders**; **New pictures**, **Overview**, **Sites**, **Duplicates**, **Trash**, **Rules** and **Plugins**
appear once you have something there (or open them from **Find anything**), and stay. Settings › Customise shows or hides any row.

A screen opened from another (History and Log from Downloads, a picture search, the definition editor, a rule being
edited) has a **Back** arrow at the start of its toolbar, and the sidebar keeps the
row it came from highlighted.

**Go back**, Alt+Left or Ctrl+[ (Cmd+[ on a Mac), and **Go forward**, Alt+Right or Ctrl+] (Cmd+] on a Mac), step
through the screens you visited, as a browser does; the mouse's side buttons do the same outside the viewer. Esc
still goes up a level.

On a Mac every command is also in the menu bar. On Linux the same commands are under the ☰ Menu button, or F10: at the
start of Mezzotint's own title bar, or at the foot of the sidebar where the desktop draws the window's title bar
itself.

The first time a library opens, a welcome shows the defaults, each one changeable there or later in Settings:
**Light or dark**; for a library that isn't encrypted, **Encrypt this library…**, which opens Settings › Security's
Encrypt; **How downloads behave**, one line on the pace and hours, with **Change…** for Settings › Downloads; and
**Search by look**, off, which downloads nothing when you turn it on. **Take the tour** shows you round and
**Start** puts the welcome away. Nothing on it asks the internet for anything.

The first time you open Downloads, Find, the viewer, Duplicates and the Trash, a short tip shows at the top:
**Show me** rings the control it is about, and **Got it** puts it away for good. Tips never show under the cover,
while the library is locked or during a tour. **Show tips again**, in Settings › About, brings them all back.

## Tours

A tour shows you round one part of Mezzotint a control at a time: it goes where the control is, rings it, and a
card says what it does. There are four: First look, Downloading, Privacy and Organising. Start one with **Take a
tour…** (the Help menu, ☰ or the palette). Next, the right arrow or Enter go on; Back or the left arrow go back;
Skip tour or Esc ends it, and you are back where you began. The cover, the panic key and a lock end a tour at once.

## Where your files are

Inside the library folder, `images` holds a folder per gallery with its pictures (named by their content) and small
files for stars, order and details; `thumbs` holds thumbnails; `mezzotint` holds Mezzotint's own files (the index,
settings, downloads in progress, watched sites and your site definitions). Back up the whole folder to keep
everything. To use another folder, start Mezzotint with `MEZZOTINT_DATA_DIR` set to it.

Mezzotint never deletes a picture you have by itself: deleting sets it aside in the [Trash](trash-and-undo.md) for
30 days.

## What it opens

JPEG, PNG, GIF, WebP, TIFF, BMP and JPEG XL. Animated GIF, WebP and PNG play; an animated JPEG XL shows its first
frame. HEIC and AVIF aren't supported. A [plugin](plugins.md) can add a format.

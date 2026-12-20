# What's new, in plain words

Each release's summary for people, shown first on the site's What's new above the release's full list of changes
(`tools/site.py`). Write the new version's summary here on the release pull request, before it merges: `python3
tools/site.py --check` fails while the newest release in `CHANGELOG.md` has none. A few short lines, newest first,
saying what you can do now; labels in **bold** as the guide writes them.

## 0.16.0

- A gallery's pictures start downloading while its later pages are still being read. On Find galleries, **Download as
  found** does the same for a whole folder: new galleries are queued as they show.
- A new library is gentler on sites from the start: 30 pages a minute from each, and slower after a refusal. A library
  with saved settings keeps them; set **Pages a minute** on the Downloads page of Settings to change yours.
- Deleting a gallery or picture for good now removes its thumbnails too, and leftovers from earlier deletions are
  cleared.
- Rename or delete a tag on every gallery and picture at once, on the Browsing page of Settings.
- Change your mind: **Use the automatic cover**, **Reset the picture order**, and **Show pairs settled before** on
  Duplicates.
- Clean up after yourself: **Clear log**, **Delete** on your own site definitions, **Turn off** for rebuild files, and
  buttons that remove the downloaded search and face models.
- Museums and libraries that publish IIIF manifests, and Omeka S sites, are known without a definition of your own.

## 0.15.0

- On Linux the window draws its own title bar, as Zed does, with the ☰ menu at its start.
- The Linux AppImage starts on more systems: the keyboard libraries it needs now come inside it.
- **More like this** and Duplicates answer about ten times faster after their first run, and pictures you download
  are ready for them as they arrive. **Verify the library**, **Import** and encrypting a library are faster too.
- Encrypting a library, or changing its key, keeps each picture's save time, so **Newest first** stays as it was.
- Downloads now prefer post-quantum encryption with the sites that offer it.
- **Needs attention** on Downloads groups several problems under one heading, and the four choices on Duplicates
  look like the buttons they are.

## 0.14.0

- On a Mac, download the disk image, open it and drag Mezzotint to Applications: no Terminal needed. Homebrew still
  works as before.
- Mezzotint on a Mac takes far less room: about 75 MB installed instead of about 190 MB. The command line,
  `mezzotint-cli`, is now the same program under another name.
- Gallery titles keep the bottom of their letters (the g in "gamma" no longer reads as an o).
- **Start over** keeps its buttons in view however long its lists get, and **Paste addresses** on an empty Downloads
  screen looks like the button it is.

## 0.13.0

- On macOS the window has no separate title bar: its buttons sit at the top of a sidebar that lets your desktop show
  through, blurred, and you move the window by dragging an empty part of the toolbar. **Flat look** keeps the sidebar
  solid.
- The viewer opens out of the picture you clicked, a new screen fades in, and a message rises into place and fades
  away. Nothing moves while your system asks for reduced motion.
- Pictures keep a faint edge, so a pale print no longer melts into the page; the sidebar's counts are quiet and keep
  their width as they tick, and each download row shows one main button.
- A security update to the sandbox plugins run in.

## 0.12.0

- **Import** brings tags, ratings, notes and web addresses along: from XMP files beside pictures, Hydrus's `.txt`
  files, gallery-dl's `.json` files, and whole Eagle libraries, whose folders become galleries.
- Exporting a gallery to a folder can **Write tags, ratings, notes and sources as XMP files** that digiKam, darktable
  and Lightroom read.
- Mezzotint is in your file manager's Open with for pictures: a picture opens on its own, dark, with the rest of its
  folder one key away and **Import this folder** one click away. Nothing is added to the library until you import.
- A browser extension for Firefox and Chrome sends the page, a link or every gallery on the page to the arrivals
  panel (**Connect browsers** in Settings › Desktop). It's not in the stores yet; the guide says how to load it.
- When a download finds no pictures, **Report this site…** opens a GitHub issue filled in with what went wrong, every
  address replaced; nothing is sent until you submit it there.

## 0.11.0

- **Go through one by one** shows pictures one at a time to star, rate, tag or set for the Trash; nothing changes
  until **Apply**, and one undo takes it all back.
- **New pictures** in the sidebar lists what arrived in the last 30 days that you haven't opened yet, ready to go
  through.
- On Duplicates, keeping one picture brings the other's tags, rating and star with it, and each side says what is
  better about it.
- **Compare** two to six pictures you picked side by side, zoomed together, then move the others to the Trash.
- A watched folder downloads at most 20 new galleries a check; **Fetch the rest** gets the others, and Watching sums
  up what it found.

## 0.10.0

- **Home** shows what to look at next: galleries to continue, new since you last looked, recently added, starred,
  and **Surprise me**. A new library starts there, with a short sidebar that adds rows as you use them.
- **Go back** and **Go forward** (Alt+Left and Alt+Right, or the mouse's side buttons) step through the screens you
  visited.
- Drop folders or pictures on the window to bring them in, and paste a copied picture or a list of addresses.
- A download that failed says why in plain words (needs a sign-in, a bot check, asked to slow down, the site may have
  changed, gone) with one button for what to do; **Set up sign-in…** walks you through **Import cookies.txt…**.
- **Try the recovery key…** checks, a week after encrypting or any time from Settings › Security, that your saved
  recovery key or passphrase still opens the library.
- Settings › Viewer has **Opens at** (**Fit** or **Actual size**), **Zoom when you move on** (keep a hand zoom on the
  next picture) and **After a star or rating** (**Show the next picture**).

## 0.9.0

- **Make collages…** in a gallery's menu lays its pictures out as new pictures (a grid, a wall of rows, a scatter, a
  ring or one repeated) in a new gallery beside it; **Make again** and **Edit recipe…** make more.
- **Overview** in the sidebar shows where your library came from: each site's share, its watched galleries and how
  downloading from it has gone, then the largest galleries and growth by month.
- A warmer look: the selected row glows softly in the accent, and dialogs have rounder corners. **Flat look** under
  Settings › Appearance turns it off.
- Search by look, face blur and upscaling run faster on computers with several cores.

## 0.8.0

- The first time a library opens, a welcome shows the defaults, each one changeable there, and the first visit to
  Downloads, Find, the viewer, Duplicates or the Trash shows a short tip.
- Grids can play animated pictures (**Play animations in grids**), and **Rotate covers** shows more of each gallery
  by moving its cover to its next picture now and then.
- The **Locked** screen has **Lost the key?**, and **Remember on this computer** saves the key in the keychain as the
  library opens.
- Every screen under another has a **Back** arrow, and the sidebar keeps the row you came from highlighted.
- **Sites** has its own screen, and **Rules** and **Plugins** have rows in the sidebar under Automate.

## 0.7.0

- Star a whole gallery from its card or its menu; **Starred** lists the starred galleries first.
- Blur faces while you browse: turn it on for a gallery from its menu, and add or remove a blurred area by hand in
  the viewer. Faces are found on your computer only.
- The Find screen: read several favourites folders and decide gallery by gallery what to download.
- Right-click any row that shows a web address for **Open in browser** and **Copy address**.
- **Forget all expired** clears old cookies at once, and each Settings page has **Reset to defaults**.
- Every downloaded gallery gets a title, never a made-up folder name.

## 0.6.0

- Help opens this guide on the website; after an update, Mezzotint says once which version it is now.
- A start screen tells a moved library from an unplugged drive, finds it again with **Find it…** and lists your
  **Recent libraries**.
- **Go to gallery** opens a picture's gallery from Starred, a search, the viewer or Duplicates.
- Duplicates remember **Keep both**, show the bigger picture on the left, and **Keep all the bigger ones…** settles
  many pairs at once.
- The quick-hide cover shows the time and nothing else.

## 0.5.0

- **History** lists every address you worked with and how it went, kept sealed in an encrypted library.
- The log shows what each download did: **Show log** on a download's row, and **Copy for a bug report** with every
  address replaced.
- Settings › Downloads holds the download engine's settings: pace, saving, **Ask first**, retries and
  **Found galleries**.
- On a Mac, Mezzotint now runs on Apple silicon only.

## 0.4.0

- A library made by an earlier version doesn't open in this one.
- Failed downloads gather in one place, with **Retry all** and a count on the sidebar's Downloads row.
- **Smallest picture** keeps small pictures out of a download.
- Find reads several favourites folders at once, their galleries in one list with one Download.
- Settings › Sign-ins lists each site's cookies, with **Import cookies.txt…** and **Forget**.
- The rebuild file also lists your unfinished downloads, and a rebuild adds them again.

## 0.3.0

- The rebuild file: a small sealed list of your galleries' addresses, written daily, from which **Rebuild from a
  file…** makes a library again.
- **Repair** downloads what a gallery is missing from the pages it came from.
- **Pages a minute** and **Pictures a minute** cap how often Mezzotint asks each site.
- **Upscale…** adds a sharper copy of a picture, two or four times as big, and Ken Burns moves toward what stands
  out in each picture.
- A search can be saved as a smart folder, and the viewer's bars fade while the mouse rests; a click
  on the picture hides or shows them.
- Duplicates show the pairs in a strip, with the choices on the toolbar.

## 0.2.0

- The app has its new name, Mezzotint.

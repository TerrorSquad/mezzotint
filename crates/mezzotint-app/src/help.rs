//! Help as data: the topics the Help screen shows (Markdown bodies), their search, and What's new. Pure, so the
//! tests check every link, label and date without a window. Bold (`**…**`) is kept for labels on screen: a test
//! renders the topic's screen and looks for each one, so a body can't name a control that isn't there.

use crate::app::Screen;
use std::fmt::Write as _;

/// The screens a topic's Show me can open; each maps to an `app::Screen` reachable with `go`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Galleries,
    Starred,
    Downloads,
    Settings,
    Trash,
    History,
    Log,
    Duplicates,
    Rules,
    /// The Plugins screen (only in a build with the plugin host).
    #[cfg(feature = "plugins")]
    Plugins,
    /// A gallery's screen: the one on screen, else the first listed (`MezzotintApp::go` reads the empty name so).
    Gallery,
}

impl Place {
    #[must_use]
    pub fn screen(self) -> Screen {
        match self {
            Place::Galleries => Screen::Galleries,
            Place::Starred => Screen::Starred,
            Place::Downloads => Screen::Downloads,
            Place::Settings => Screen::Settings,
            Place::Trash => Screen::Trash,
            Place::History => Screen::History,
            Place::Log => Screen::Log,
            Place::Duplicates => Screen::Duplicates,
            Place::Rules => Screen::Rules,
            #[cfg(feature = "plugins")]
            Place::Plugins => Screen::Plugins,
            Place::Gallery => Screen::Gallery(String::new()),
        }
    }
}

#[derive(Debug)]
pub struct Topic {
    /// "archive": `help:archive` links and `help_link("archive")` name it.
    pub id: &'static str,
    pub title: &'static str,
    pub keywords: &'static [&'static str],
    /// Markdown: paragraphs, **screen labels**, lists, `keys`, [links](help:id).
    pub body: &'static str,
    /// Where its controls are.
    pub place: Option<Place>,
    /// An anchor id drawn on `place`, which Show me rings.
    pub show_me: Option<&'static str>,
    /// A guided tour of its subject (`tours::TOURS`): **Take the tour** beside Show me starts it.
    pub tour: Option<&'static str>,
}

pub static TOPICS: &[Topic] = &[
    Topic {
        id: "getting-started",
        title: "Getting started",
        keywords: &["first", "start", "begin", "welcome", "library", "folder", "new", "menu"],
        body: "\
Mezzotint keeps your galleries in a library: a folder on your computer. On the first start it offers two \
choices: **Start a new library** makes the folder it suggests and opens it, and **Open a library…** picks a library \
you already have. To use another library \
later, choose Switch library… in the More menu on Galleries, the File menu or the command palette: the library \
open now closes (as a lock closes it) and the folder you pick opens. Cancel keeps the one you have.

On a Mac every command is also in the menu bar, with its keys beside it, and Help in the menu bar searches them. \
On Linux the same commands, menu by menu, are under the ☰ Menu button first at the foot of the sidebar (at the \
left end of the toolbar while the sidebar is folded away), or {key:app.menu}.

The sidebar on the left takes you around:

- **Galleries**: every gallery in the library.
- **Starred**: every picture you starred.
- **Downloads**: paste gallery addresses and watch them download.
- **Trash**: what you moved to the Trash, to get it back within 30 days.
- **Settings**: how Mezzotint looks and works, a page at a time, and the search field at its top finds a setting by its name.

Paste gallery addresses on **Downloads**: what you download arrives in **Galleries**. A new library isn't \
encrypted: while **Galleries** is empty it offers to encrypt it, the easiest time to do it (see \
[encryption](help:encryption)). See [downloading](help:downloading). To look at pictures, see [the viewer](help:viewer).

The quick-hide key (`` ` `` unless you chose `F9` in **Settings**) covers the window at once, and the same key \
brings it back. See [quick-hide](help:quick-hide).

Press {key:app.help}, or the ? at the bottom of the sidebar, for Help at any time, and {key:app.keys} for the keys. The first time a \
library opens, a one-line welcome says where to begin: **Take the tour** shows you round, one control at a time \
(see [tours](help:tours)) and **Skip** puts it away. Press \
{key:app.palette}, or **Find anything** at the foot of the sidebar, to find [an action, a gallery or a \
setting](help:palette) by typing. \
Blur, quick-hide, Safe mode and revealing hidden galleries are together under Privacy at the foot.",
        place: None,
        show_me: None,
        tour: Some("first-look"),
    },
    Topic {
        id: "tours",
        title: "Tours",
        keywords: &["tour", "guide", "walk through", "show me round", "first look", "learn", "introduction"],
        body: "\
A tour shows you round one part of Mezzotint, a control at a time: it goes where the control is, rings it, and a \
card beside it says what it does. Four tours are at the top of Help's list:

- First look: the sidebar, downloading, importing, Hide now, Help and finding anything.
- Downloading: pasting addresses, the box's options, sites, recent downloads, watching and pausing.
- Privacy: Hide now, the panic key, blurring, Safe mode and hidden galleries, encryption and locking.
- Organising: picking many at once, tags, ratings, collections, smart folders and Undo.

Start one from its row in Help, from **Take the tour** beside a page's Show me, from the welcome, or with Take a \
tour… in the command palette. Next on its card goes on (so do the right arrow and Enter), Back goes back (so \
does the left arrow), and Skip tour or Esc ends it. However a tour ends, you are back where you began, and \
nothing under it can be clicked while it shows.

The cover, the panic key and a lock end a tour at once. Tours need a library open, and nothing about them is \
saved.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "galleries",
        title: "Finding a gallery",
        keywords: &["search", "sort", "newest", "largest", "name", "select", "play all", "grid"],
        body: "\
**Galleries** in the sidebar shows every gallery in the library as a card. Click a card to open the gallery.

- Type in **Search galleries** to show only the galleries whose title, tags, sources or note hold those words, or \
search with fields such as `site:example.org` or `w>2000` (see [searching with fields](help:search-syntax)). \
{key:galleries.search} puts the cursor there. **Filter** beside it opens [the filter bar](help:filter), and \
**Save** keeps the search in the sidebar as a [smart folder](help:smart-folders).
- The sort beside it orders the cards: **Newest**, **Largest**, **Most pictures** or **Name**.
- **More** (the … button) holds **Play all**, which plays a slideshow of every gallery (see \
[slideshows](help:slideshow)) and **Show pictures**.
- **Select** lets you pick galleries by clicking their cards, then play them, set them aside or open the page \
they came from. {key:galleries.leave_select} stops selecting. See [picking many at once](help:selecting).
- Picked galleries can be renamed, merged or kept in a [collection](help:collections); see \
[rename, merge and split](help:rename-merge-split). Rate them and give them a colour label: see \
[ratings and colour labels](help:ratings-and-labels). A [smart folder](help:smart-folders) keeps the ones that \
match rules.

While the library has no galleries, **Go to Downloads** takes you where you paste their addresses, and \
**Import pictures…** brings in a folder of pictures you already have (see [importing](help:import)). **Add \
sample pictures** fetches 92 public-domain artworks from The Metropolitan Museum of Art in 7 galleries (about 30 \
MB, from Mezzotint's GitHub releases, checked before it is opened) to try Mezzotint on; they are ordinary galleries, \
and Undo takes them out again.",
        place: Some(Place::Galleries),
        show_me: Some("galleries-search"),
        tour: None,
    },
    Topic {
        id: "search-syntax",
        title: "Searching with fields",
        keywords: &["search", "filter", "site", "width", "height", "size", "shape", "portrait", "type", "added", "query"],
        body: "\
Every search box understands more than words: **Search galleries**, the search in a gallery and on **Starred**. \
Write conditions one after another and only what matches all of them shows. A minus sign in front of one turns it \
around: `-starred` is everything not starred. Put words in quotes to keep them together.

For example `site:example.org -starred w>2000 shape:portrait` shows pictures from example.org, not starred, more \
than 2000 pixels wide and taller than wide.

- On **Galleries**, a picture condition means the gallery has such a picture, and `size` is the gallery's size.
- In a gallery, on **Starred** and in a search across the library, a gallery condition (words, `site`, `count`) \
asks about the picture's gallery.
- While a search has a mistake, the line under the box says what and where, and the grid keeps what it showed.
- **Show pictures**, in the **More** menu (the … button) on **Galleries**, shows every picture in the library \
that the search matches.
- Sizes are as stored: in an encrypted library a picture takes a little more room than its plain size.
- Words match titles, tags, sources and notes in any case: `sunset` finds the tag `Sunset`. `tag:beach` finds \
exactly that tag (on a gallery or a picture), and `note:summer` the notes that hold the word.
- [The filter bar](help:filter) writes these same conditions with a few clicks.
- `rating>=4`, `label:red`, `unseen` and `has:note` ask about [ratings and colour \
labels](help:ratings-and-labels), [what you've seen](help:unseen) and notes; a [smart folder](help:smart-folders) \
keeps such a search in the sidebar.

{key:pictures.search} puts the cursor in the search of a gallery, and {key:galleries.search} on **Galleries**. \
Every field, as the search reads it:",
        place: Some(Place::Galleries),
        show_me: Some("galleries-search"),
        tour: None,
    },
    Topic {
        id: "filter",
        title: "The filter bar",
        keywords: &["filter", "chips", "shape", "type", "size", "width", "added", "site", "starred", "clear"],
        body: "\
**Filter**, beside the search on **Galleries**, in a gallery, on **Starred** and in a search across the library, \
opens a bar of choices under the search: Shape, Type, Size, Width, Added and Site, then **Starred only** and \
**Clear**. Picking one writes it into the search box, as if you had typed it, so the box always says what shows: \
Shape then Portrait writes `shape:portrait`, and Any takes it out again.

- What you type shows on the bar too: type `shape:square` and Shape reads Square. A condition the bar can't show \
(such as `w<300`) reads Custom, and stays as typed until you pick something else.
- **Clear** takes out every condition and keeps your words.
- The bar stays open while the search holds a condition. While the search has a mistake, the bar waits until it \
reads again, so nothing you typed is lost.
- Site lists the library's sites, the one with the most galleries first.",
        place: Some(Place::Galleries),
        show_me: Some("filter-toggle"),
        tour: None,
    },
    Topic {
        id: "viewer",
        title: "Looking at pictures",
        keywords: &[
            "view", "zoom", "pan", "full screen", "details", "filmstrip", "next", "previous", "exif", "camera",
            "prompt", "histogram", "location",
        ],
        body: "\
Click a picture in a gallery to open it in the viewer. The viewer is always dark, whatever the theme.

- {key:viewer.prev} and {key:viewer.next} show the previous and next picture; {key:viewer.first} and \
{key:viewer.last} go to the first and last. Pointing at a side of the picture shows an arrow for the same \
step.
- In a gallery's viewer, {key:viewer.prev_gallery} and {key:viewer.next_gallery} go to the previous or next gallery.
- Scroll to zoom, and drag to move around a zoomed picture. {key:viewer.cycle_fit} switches between fitting the window, filling it \
and showing the picture at its own size.
- {key:viewer.details} shows the picture's details, {key:viewer.fullscreen} turns full screen on or off and \
{key:viewer.hide_controls} hides the controls.
- {key:viewer.set_aside} sets the picture aside (see [the Trash](help:trash)). Right-click the picture for a menu \
with the star, the details, setting aside and [the source page](help:source-page).
- {key:viewer.escape} closes a panel, zooms out, or closes the viewer.

The details also show what the picture carries: its **Aspect ratio**, the date it was **Taken**, the **Camera** \
and lens, the **Exposure**, and for a generated picture, its **Generation** data (the prompt, the \
seed and the model, as text you can select and copy). The **Histogram** counts the picture's colours and says when \
shadows or highlights are clipped. Where a picture was taken is never shown by itself: click **Show location** to \
see it as plain text; it hides again at the next picture. Mezzotint reads all this from the picture only while the \
details show, and never saves it, searches it or sends it anywhere. Mezzotint takes camera data out of downloads \
and imports, so most of those show none.

The sidebar folds away while the viewer shows, so the picture has the window; {key:viewer.sidebar} brings it back, \
and it stays for the next picture you open until you fold it again.

Press {key:app.keys} in the viewer for every key. See [all the keys](help:keys).",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "slideshow",
        title: "Slideshows",
        keywords: &["play", "slideshow", "speed", "transition", "loop", "shuffle", "order", "pause"],
        body: "\
A slideshow is the viewer playing on by itself. Press {key:viewer.play_pause} in the viewer to play or pause, or \
the slideshow button at the top of the viewer (it shows the speed) and Play there, or **Play all** in \
the **More** menu on **Galleries** to play every gallery. Playing goes full screen.

- {key:viewer.faster} make it faster and {key:viewer.slower} slower, {key:viewer.next_transition} changes the \
transition, {key:viewer.toggle_loop} turns looping on or off.
- {key:viewer.toggle_shuffle} shuffles, or puts the pictures back in gallery order.

The starting speed, transition, loop and order are under **Slideshow**, on the **Viewer & Slideshow** page of \
**Settings**. Leaving the viewer for \
another screen (Help with {key:app.help} too) ends the slideshow.

The transition is a crossfade, Ken Burns or none. Ken Burns crossfades between pictures and also moves each picture \
slowly, zooming in or out a little toward what stands out in it (a face, bright colour or fine detail), over the \
whole time it is shown. It applies to a \
picture at its fitted size that you haven't zoomed yourself, and not in a spread or a strip. Pausing \
holds the picture where it is, and playing again carries on from there. When the system asks for less motion, a \
Ken Burns show crossfades and doesn't move.

A slideshow in a spread or a strip goes back to showing one picture at a time.",
        place: Some(Place::Settings),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "animated-pictures",
        title: "Animated pictures",
        keywords: &["gif", "webp", "apng", "animated", "animation", "frame", "pause", "play", "loop"],
        body: "\
A GIF, an animated WebP or an animated PNG plays in the viewer, over and over, while it is the picture on screen. \
Pictures next to it, grids and the filmstrip show its first frame.

- {key:viewer.anim_toggle} pauses or plays it.
- {key:viewer.anim_prev} and {key:viewer.anim_next} step one frame back or on (a step pauses it first). The top bar \
shows which frame you are on while it is paused.

Quick-hide pauses an animation, and coming back doesn't play it again. A slideshow plays the animation while it is \
shown. When the system asks for less motion, animations start paused. \
A very large animation is shown as a still picture.

See [Looking at pictures](help:viewer) and [all the keys](help:keys).",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "rotate-and-flip",
        title: "Turning and mirroring",
        keywords: &["rotate", "turn", "flip", "mirror", "sideways", "upside down", "orientation"],
        body: "\
{key:viewer.rotate_cw} turns the picture on screen a quarter turn clockwise, {key:viewer.rotate_ccw} anticlockwise, \
and {key:viewer.flip} mirrors it. The same are in the picture's right-click menu.

This changes only what you see: the file is never changed and nothing is saved. The picture stays turned while the \
viewer is open, including when you come back to it, and the next picture opens upright. Turning doesn't apply to \
videos, a spread or a strip.

See [Looking at pictures](help:viewer).",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "gestures",
        title: "Swipes, pinches and the wheel",
        keywords: &["swipe", "pinch", "trackpad", "wheel", "scroll", "double-click", "mouse", "gesture", "touchpad"],
        body: "\
In the viewer a swipe sideways on a trackpad shows the next or previous picture, once per swipe: lift your fingers \
and pause a moment before the next one (on Linux a swipe needs that pause). A pinch zooms about the pinch's centre, \
and the mouse's side buttons step back and on. A picture you have zoomed or dragged yourself isn't swiped away; \
fill and actual size don't swipe either.

A click on the picture hides the top bar and the filmstrip, and another click brings them back; moving the pointer \
doesn't, while a click has them hidden. A double-click still does what it does, and a drag still pans.

**Viewer**, on the **Viewer & Slideshow** page of **Settings**, chooses what the **Filmstrip and bars** do (**Fade when \
idle**, the first choice, which hides the top bar and the filmstrip after a moment and brings them back with the pointer, \
or **Stay**; with reduced motion they go at once), what happens **At the last picture** (**Stop**, or \
**Go back to the first**, which the next and previous keys and a spread follow; Home, End and the strip never go round, \
and a playing show follows **Loop**), what the **Mouse wheel** does (zoom, or next and previous with Ctrl zooming), what \
a **Double-click** does (actual size, or full screen) and whether **Swipe to change pictures** is on. Where the \
computer sends no pinch or precise scroll, they do nothing.",
        place: Some(Place::Settings),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "strip-and-spread",
        title: "A strip or a spread",
        keywords: &["strip", "spread", "two page", "book", "manga", "comic", "vertical", "scroll", "view", "right to left"],
        body: "\
{key:viewer.next_mode} goes through three ways to read a gallery in the viewer: one picture at a time (**Single**), \
two pages side by side (**Spread**) and all the pictures one under another (**Strip**). The **View** button in the \
top bar names them too.

- A spread is a book: {key:viewer.prev} and {key:viewer.next} turn to the previous and next pair. **Right to left** \
reads it the other way round, for manga, and **Cover alone** shows the first picture on its own.
- A strip is a long page. Scroll it, or press {key:viewer.strip_down} and {key:viewer.strip_up} to move by a screen; \
{key:viewer.first} and {key:viewer.last} go to its ends, and the filmstrip jumps to a picture.

Both draw each picture fitted, and show still pictures: no zooming, no turning and no animation. Picture actions \
such as the star act on the page under the pointer. Both follow the viewer's order. Which way you read a gallery \
is remembered with where you were (see [Where I was](help:where-i-was)).

See [Looking at pictures](help:viewer).",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "where-i-was",
        title: "Where I was",
        keywords: &["continue", "resume", "remember", "place", "bookmark", "left off", "last picture"],
        body: "\
Mezzotint remembers the picture a gallery's viewer last showed, and whether you were reading it as a spread or a \
strip. Open that gallery again and its grid scrolls to the picture with the keyboard on it: {key:pictures.open} opens \
it.

**Continue where I was**, in a gallery's right-click menu and in the palette, opens its viewer right there, in the \
way you were reading it.

It is viewing history, kept like [what you've seen](help:unseen): in the library's own folder (encrypted with a \
key), never in a backup, dropped when quick-hide covers the window and let go when the library locks. A mix, \
Starred, a search or a look's results don't leave a place. **Clear what I've seen** in **Settings** forgets places \
too.",
        place: Some(Place::Galleries),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "surprise-me",
        title: "Surprise me",
        keywords: &["random", "surprise", "shuffle", "pick", "lucky", "discover"],
        body: "\
**Surprise me**, in the **More** menu on **Galleries** and in the palette, opens a gallery picked for you, more likely \
one you haven't looked at yet. The last twenty it picked come up again only once every other gallery has had a turn.

It has no key. Nothing is picked from an empty library.",
        place: Some(Place::Galleries),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "starring",
        title: "Starring pictures",
        keywords: &["star", "favourite", "favorite", "like", "starred"],
        body: "\
Star the pictures you like best: press {key:viewer.star} in the viewer, or click the star on a picture in a gallery. Press it \
again to take the star off.

**Starred** in the sidebar shows every starred picture from every gallery. In a gallery, **Starred only** on \
[the filter bar](help:filter) shows only that gallery's starred pictures: it writes `starred` into the gallery's \
search, and typing `-starred` there shows the others. While nothing is starred, **Open Galleries** takes you to your galleries.",
        place: Some(Place::Starred),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "downloading",
        title: "Downloading a gallery",
        keywords: &["download", "paste", "address", "url", "link", "add", "save", "fetch"],
        body: "\
Go to **Downloads** in the sidebar, paste a gallery address in the box and press **Download**. \
{key:downloads.paste} puts the cursor in the box, as **Paste addresses** does while nothing is downloading. Pasting \
several addresses at once, or text with addresses in it, lists them to pick from first: see [pasting many \
addresses](help:paste-many).

Each download gets a row under **Recent** showing its progress, with buttons to stop, resume, retry or remove it. \
A finished row is named after its gallery, and **Open** shows that gallery. The pills beside **Recent** list \
**All**, **Active** (downloading, waiting or stopped), **Failed** or **Done** downloads, and **Clear finished** \
takes the done and failed ones off the list: their galleries and pictures stay. Downloads carry on \
after Mezzotint restarts. Mezzotint downloads every picture at full size, never a thumbnail in its place: a picture \
whose full size isn't there yet waits and is tried again at night (see [pace](help:pace)).

When some pictures don't arrive, the row says why in plain words: \"3 not found on the site\" (the site no longer \
has them), \"refused by the site\", \"kept out by the site's robots.txt\" (the site asks programs like Mezzotint to \
stay away), \"timed out\", \"too large to save\" and the like. When they failed for different reasons, the row names \
the most common one. **Details** on the row lists each picture that didn't arrive with its reason and address \
(Esc closes it), and **Retry** tries them again. A download that failed as a whole says why first, and the site's \
status code after it, such as \"Not found on the site (HTTP 404)\". Pictures smaller than the smallest picture you \
chose in Settings are counted as \"too small\" and listed in **Details** with their size.

When something needs you, a strip above the downloads says what, one line for each kind of problem, in counts \
only: sites that asked for a check (**Open Sign-ins** adds your sign-in for them), downloads that found no \
pictures (**Show** lists only those; Esc or **Show all** lists every download again), failed downloads and \
pictures, a full disk or a missing library folder, and big downloads waiting for your yes. The **Downloads** row \
in the sidebar counts them in a small badge, never while the window is covered or locked. **Retry all**, in the \
toolbar and on the strip, tries every failed download and picture again at the usual pace; downloads waiting on \
their site's check are left until you get past it.

To hold everything at once, see [pausing everything](help:pause-everything). To send a page from your browser instead of pasting, see [Send to Mezzotint](help:send-to-mezzotint). To cap how \
fast downloads go, or choose the hours they run, see [speed and hours](help:speed-and-hours). Download only what \
you have the right to save.",
        place: Some(Place::Downloads),
        show_me: Some("downloads-box"),
        tour: Some("download"),
    },
    Topic {
        id: "send-to-mezzotint",
        title: "Sending a page from your browser",
        keywords: &["bookmark", "bookmarklet", "browser", "send", "link"],
        body: "\
On **Downloads**, press **Send to Mezzotint**, then **Copy bookmarklet**. Make a bookmark in your browser and \
paste what you copied as its address.

On a gallery, the bookmark sends that gallery to Mezzotint. On a page of galleries, it sends every gallery link \
that looks like **Gallery links look like**. On a favourites folder, it sends the folder.

Your browser asks before opening Mezzotint, and Mezzotint asks too: what arrives shows on **Downloads** with a \
tick beside each address, and nothing downloads until you press **Download**.",
        place: Some(Place::Downloads),
        show_me: Some("send-to-mezzotint"),
        tour: None,
    },
    Topic {
        id: "find-galleries",
        title: "Downloading a favourites folder",
        keywords: &["favourites", "favorites", "folder", "organizer", "list", "find", "many"],
        body: "\
Paste the address of a favourites folder, an organizer or a page listing galleries in the box on **Downloads**, \
and press **Find its galleries**. It shows beside **Download** once the box holds an address that can be read as a \
list of galleries; for a favourites folder or an organizer, **Download** itself says **Find its galleries**.

Mezzotint reads the folder page by page and lists each gallery it finds beside the downloads, ticked unless you \
have it already. Untick what you don't want, then press **Download**: only the ticked galleries download. \
Nothing downloads while it reads. If the page lists no galleries at all, the panel says \"No galleries found\" \
and shows what a folder's and an organizer's addresses look like: check the address you pasted against them.

A folder read before stays listed under **Read before**, to read again or forget: Forget is behind the ⋯ button \
beside Read again. A gallery whose title has one of your skip words starts unticked and says which word. If \
the site shows a check, reading stops, and you can carry on later. Pages with no pictures at the end of a folder are \
its end, not a check: some sites offer more pages than there are.

To read several folders at once, put their addresses in the box, one per line, and press the button, which then \
says how many folders it finds galleries in; several pasted together arrive above the box, with a button to find \
the galleries of them all. Each folder gets its own row with how its read goes, and its galleries are listed under \
its address in one list, a gallery two folders share only once. Tick across all of them and press **Download** \
once. Folders on different sites are read at the same time; folders on one site take turns, at that site's usual \
pace. Up to 20 folders are read at a time; the rest wait for the next press.",
        place: Some(Place::Downloads),
        show_me: Some("downloads-box"),
        tour: None,
    },
    Topic {
        id: "watching",
        title: "Watching for new pictures",
        keywords: &["watch", "subscribe", "subscription", "new", "check", "schedule", "updates"],
        body: "\
Press **Watch** (the bell) on a finished download's row to have Mezzotint check that gallery for new pictures, or **Watch this \
folder** while finding a folder's galleries to download the galleries added to it from then on. What is in the \
folder when you start watching isn't downloaded.

Everything watched is listed under **Watching** on **Downloads**: when it was last checked, what that found and \
when the next check is. Each row sets how often (at least every 6 hours), whether to check only at night, and has \
buttons to check now, pause or stop watching.

Checks go at the same polite [pace](help:pace) as downloads. A check that fails waits longer each time, and five \
in a row pause it, with the reason shown. Nothing is checked while the library is locked or Mezzotint is closed.",
        place: Some(Place::Downloads),
        show_me: Some("watching"),
        tour: None,
    },
    Topic {
        id: "sites",
        title: "Sites and site definitions",
        keywords: &["site", "definition", "family", "toml", "test", "support", "software"],
        body: "\
Mezzotint knows the gallery software many sites run (WordPress, Lychee and Piwigo galleries, and pages \
listing galleries). Each of those is a site definition, and you can add your own.

On **Downloads**, open **Sites** to see every definition with an on/off switch. Type an address in **Try an \
address** and press **Test** to see which definition reads it and what it finds; a test downloads and saves \
nothing. **Use for a site…** makes a family read a site it didn't recognise.

Your own definitions are small text files in Mezzotint's `sites` folder. **New definition** writes one in the \
definition editor, **Edit a copy** starts from a built-in one, and **Import a definition…** adds a file someone shared, after \
showing what it reads ([importing a definition](help:import-definition)). Above them, the sites you download from \
show how their downloads went ([site health](help:site-health)). **Open folder** opens the folder, and **Reload** reads the files again after you change them. A file with a problem is shown at the top of Sites with \
what is wrong. Definition files stay plain text even in an encrypted library, because you write them by hand: \
they name sites, not pictures, and never hold a password or cookie (one that tries is refused). **How to write one**, beside \
the folder's line, opens [writing a site definition](help:site-editor).

A [plugin](help:plugins) can read a site too. Its sites show in the list tagged with the plugin's name, with the \
same switch and **Use for a site…**, and say \"Read by plugin\" and its name; that line shows under the site you \
download from as well, so a site that stops working points at the plugin. Your own definition for a site comes \
before a plugin's, and a plugin's before the built-in ones.",
        place: Some(Place::Downloads),
        show_me: Some("sites"),
        tour: None,
    },
    Topic {
        id: "site-editor",
        title: "Writing a site definition",
        keywords: &["definition", "editor", "write", "fix", "import", "share", "toml", "test", "save"],
        body: "\
On **Downloads**, open **Sites** and press **New definition**, or **Edit a copy** beside a built-in one. The \
definition editor shows a definition's text beside an address and what it finds there. Paste an address the \
definition reads and press **Test** ({key:editor.test}): Mezzotint reads at most three pages of it, never a picture, \
and shows the gallery's title, how many pictures the first page holds, the first full-size address (its folder \
only), how many have no full size for guests, and how it pages.

As you type, the text is checked again after a short pause and re-read over the pages the last Test fetched, so you \
see each change at once without asking the site for anything. A problem shows with its line: click it to put the \
cursor there. A definition can't carry anything secret (headers, passwords, keys or tokens): those are refused.

Nothing is written until **Save** ({key:editor.save}): it saves the text in your `sites` folder as a plain file, \
and asks before replacing a file of the same name. Leaving ({key:editor.close}) with unsaved text asks first.

To add a file someone shared, see [importing a definition](help:import-definition).",
        place: Some(Place::Downloads),
        show_me: Some("site-editor"),
        tour: None,
    },
    Topic {
        id: "site-health",
        title: "Sites you download from",
        keywords: &["health", "broken", "failed", "working", "robots", "bot check", "why", "site"],
        body: "\
Under **Sites** on Downloads, the list of sites you download from shows, for each site, when a download from it last \
worked and how many of the last ten downloads, subscription checks and Find reads failed. When three or more of \
them failed, it says the likely cause in plain words: the site's robots.txt asks downloaders to stay away, it shows \
a bot check or a login page, the galleries are gone, only small copies were found, the site refuses or slows down \
downloads, it is too slow to answer, or the site changed.

When a definition could fix it, the row links to [writing a site definition](help:site-editor). The list keeps \
the last twenty results for each of up to 300 sites, never an address, a picture or a cookie, and it is sealed with \
the library's key like the rest of the library. Each row also turns on [saving the tags a site \
lists](help:source-tags).",
        place: Some(Place::Downloads),
        show_me: Some("site-health"),
        tour: None,
    },
    Topic {
        id: "pace",
        title: "Why downloads wait",
        keywords: &["slow", "pace", "speed", "wait", "polite", "retry", "night", "robots", "429", "tonight"],
        body: "\
Mezzotint asks each site politely, so the site doesn't slow down or block you:

- It asks for one page at a time per site, and a few pictures at once at most, with a pause between requests \
(about a second for pages, varied a little).
- It follows the site's robots.txt, and its crawl delay when it gives one.
- When a site answers \"too many requests\" or \"busy\", it waits as long as the site asks (Retry-After) before \
asking that site again, and tries at most twice more.
- After a check or a refused picture, it can slow down for that site by itself: turn that on in the \
[download settings](help:speed-and-hours).

A picture whose full size isn't there yet, or a download that didn't finish, is tried again at night, between \
01:00 and 06:00, once an hour, up to ten times, unless you changed that in the \
[download settings](help:speed-and-hours). Its row says it tries again tonight.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "sign-ins",
        title: "Sign-ins and cookies",
        keywords: &[
            "sign in", "signed in", "login", "log in", "cookies", "cookies.txt", "account", "members", "guests",
            "firefox", "chrome", "chromium",
        ],
        body: "\
Some sites show their full galleries, or their pictures' full size, only to people signed in. Mezzotint never \
signs in by itself: it can use the sign-in you already have in your browser, from that site's cookies.

To add one, sign in to the site in your browser, then export its cookies as a cookies.txt file:

- In Firefox, open Add-ons and themes, search for an extension that exports cookies.txt and add it. Open the site, \
signed in, and export its cookies with the extension.
- In Chrome or Chromium, open the Chrome Web Store, search for an extension that exports cookies.txt and add it. \
Open the site, signed in, and export its cookies with the extension. Edge and Brave take the same extensions.

Export only the sites you want Mezzotint to use. Then, in **Settings** under **Sign-ins**, press \
**Import cookies.txt…** and pick the file. Mezzotint says how many sites and cookies came in, and how many lines it \
couldn't use. Each site's row shows how many cookies it holds and when the soonest expires; when a sign-in has \
expired, sign in again in your browser and import a new file.

What Mezzotint keeps: only the cookies, in its own cookies.json file in the library, sealed with the library's key \
when the library is encrypted. Each cookie goes only to its own site, with Mezzotint's requests there. A cookie is \
never shown, written to a log or given to a plugin. The file you pick is read once and never changed, copied or \
kept, so you can remove it after.

To stop using a sign-in, press **Forget** on its site's row, then **Forget** again. Mezzotint forgets that site's \
cookies; your browser keeps its own.

Signed in, a site sees Mezzotint's downloads as your account's. Use your own judgement and keep to the site's \
rules: some limit what an account may download. Mezzotint still asks each site at its usual [pace](help:pace).",
        place: Some(Place::Settings),
        show_me: Some("sign-ins"),
        tour: None,
    },
    Topic {
        id: "archive",
        title: "Fetching pictures you deleted before",
        keywords: &["deleted", "again", "archive", "removed", "skip", "redownload"],
        body: "\
Mezzotint remembers every picture it ever saved, so a picture you deleted isn't downloaded again when you \
download its gallery a second time.

To get them back, open **Options** under the box on **Downloads** and tick **Fetch pictures I deleted before** \
before you press **Download**. The tick counts for that one download and unticks itself after.",
        place: Some(Place::Downloads),
        show_me: Some("archive"),
        tour: None,
    },
    Topic {
        id: "quick-hide",
        title: "Hiding the window at once",
        keywords: &["hide", "panic", "boss", "cover", "privacy", "backtick", "f9"],
        body: "\
Press the backtick key (`` ` ``) and a cover hides everything in the window at once, with nothing of the library \
on it but the time and a quiet line naming the key that lifts it. Press it again to come back to exactly where you \
were. A slideshow pauses meanwhile.

The switched-off screen button at the foot of the sidebar (**Hide now**), and **Quick-hide** in the **Privacy** \
menu beside it, do the same. To use `F9` instead of the backtick, \
change **Quick-hide key** under **Privacy** in **Settings**. In a text field the backtick types; `F9` hides from \
anywhere.

The cover also hides [hidden galleries](help:hidden-galleries) you revealed. To do more at once (stop downloads, \
lock, minimise), use the [panic key](help:panic-key).

The window's title is always Mezzotint, whatever you look at. To keep the window out of screen shares on a \
Mac, see [screen sharing](help:screen-sharing).",
        place: Some(Place::Settings),
        show_me: Some("quick-hide-key"),
        tour: Some("privacy"),
    },
    Topic {
        id: "blur",
        title: "Blurring thumbnails",
        keywords: &["blur", "thumbnail", "privacy", "hide", "eye"],
        body: "\
Turn on **Blur thumbnails** under **Privacy** in **Settings** to blur every thumbnail until you point at it. The \
same switch is in the sidebar's **Privacy** menu, at its foot, on any screen.

The viewer always shows the picture itself.",
        place: Some(Place::Settings),
        show_me: Some("blur"),
        tour: None,
    },
    Topic {
        id: "auto-lock",
        title: "Locking by itself",
        keywords: &["lock", "auto-lock", "idle", "sleep", "away", "timeout"],
        body: "\
An encrypted library can lock itself: on the **Security** page of **Settings**, choose **Lock after** some idle minutes, \
or turn on **Lock when the computer sleeps**. Both are off at first, and show only for an encrypted library (see \
[encryption](help:encryption)).

A lock closes the library completely and forgets the key, and downloads stop until it opens again, even ones \
going on with the window closed (see [running in the background](help:run-in-background)). To open it, \
type the passphrase (or the recovery key) and press Enter; on a Mac, Touch ID or your login password can open it when the key is in the keychain. A key from the \
environment or a `.env` file isn't used again after a lock. A slideshow playing holds the lock off. A lock also \
takes a picture you copied off the clipboard (see [copying a picture](help:copy-picture)). The card it shows \
says why it locked: by your hand, while you were away, at sleep, with the screen or by the panic key.

To lock at once, choose Lock now in the Mezzotint menu (on Linux, under the ☰ Menu) or the command palette. A \
plain library can't be locked, so there it is greyed out, and **Security** says locking needs an encrypted library.

Turn on **Lock when the screen locks** to lock the library when you lock the computer's screen. Mezzotint hears \
it only from a desktop that says so: GNOME, KDE, or `loginctl lock-session`. A screen locker started by an idle \
program (swaylock or hyprlock, say) says nothing, so nothing happens then. It isn't offered on a Mac. A plain \
library has no key to forget, so the cover goes up instead, as with [quick-hide](help:quick-hide): the row says so.",
        place: Some(Place::Settings),
        // drawn only where the desktop tells (Linux)
        show_me: if crate::screen_watch::AVAILABLE { Some("lock-screen") } else { None },
        tour: None,
    },
    Topic {
        id: "hidden-galleries",
        title: "Hiding galleries",
        keywords: &["hide", "hidden", "reveal", "unhide", "private", "secret", "out of sight"],
        body: "\
Hide a gallery to keep it off every screen: right-click it on **Galleries** (or the picked galleries) and choose \
**Hide**. A hidden gallery shows nowhere: not in a grid or a search, a collection, a smart folder, the palette, a \
slideshow, **Starred**, Duplicates, Statistics or the **Trash**. A download into it still works; its row on \
**Downloads** reads Hidden gallery, with no title.

Press {key:library.reveal_hidden} to reveal the hidden galleries for now. When the library has a passphrase, it \
asks for it first. The sidebar then says **Hidden galleries shown**, and **Hide again** beside it hides them. A \
lock, quick-hide's cover and the [panic key](help:panic-key) hide them again too, and so does closing the window, \
even when Mezzotint runs on in the tray. \
While they show, **Unhide** in a gallery's right-click menu shows it for good. A picture you \
[copied](help:copy-picture) while they showed leaves the clipboard when they are hidden again (by **Hide again**, \
quick-hide's cover, safe mode or a lock), unless you copied something else since.

[Safe mode](help:safe-mode) never shows a hidden gallery, even revealed.",
        place: Some(Place::Galleries),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "safe-mode",
        title: "Safe mode",
        keywords: &["safe", "work", "guest", "share", "show", "family", "sfw"],
        body: "\
Turn on **Safe mode** in the sidebar's **Privacy** menu, at its foot, and only the galleries marked safe show, on \
every screen, until you turn it off. While it is on, a Safe mode chip beside **Privacy** says so. The library \
remembers it, so it is still on the next time it opens.

To mark galleries safe, turn safe mode off, pick them on **Galleries** and choose **Mark as safe** from their \
right-click menu; on galleries already marked it reads **Unmark as safe**, which takes the mark off. A [hidden gallery](help:hidden-galleries) never shows in \
safe mode, marked safe or not.",
        place: Some(Place::Galleries),
        show_me: Some("safe-mode"),
        tour: None,
    },
    Topic {
        id: "panic-key",
        title: "The panic key",
        keywords: &["panic", "boss", "emergency", "hide", "lock", "minimise", "minimize", "away"],
        body: "\
Press {key:app.panic} and, all at once, Mezzotint covers the window, stops a plugin that is running, hides \
revealed galleries again, takes a picture it copied off the clipboard, stops every download, locks an encrypted library and minimises the window. \
Nothing of the library shows in between. It works from every screen and dialog, in a text field too, while \
Mezzotint's window has the keyboard.

It turns on [Pause everything](help:pause-everything) too, so watched sites' checks, night retries and Find \
reads wait as well. Stopped downloads stay stopped, even after you unlock: resume them on Downloads, and turn \
Pause everything off. A plain library has no key to forget, so the panic key can't lock it: the cover stays until \
you press the [quick-hide](help:quick-hide) key. To lock an encrypted library and nothing else, choose Lock now \
from the Mezzotint menu or the command palette. See [locking by itself](help:auto-lock).",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "copy-picture",
        title: "Copying a picture",
        keywords: &["copy", "clipboard", "paste", "share", "picture"],
        body: "\
**Copy picture**, in the viewer's right-click menu or with {key:viewer.copy} there, puts the picture on the \
clipboard to paste into another program. In a gallery, pick one picture and press {key:selection.copy}, or choose \
**Copy picture** from its right-click menu. It is copied as a PNG, upright, and never written to a file on the way.

From an encrypted library the picture leaves the clipboard after a minute, when the library locks, at the \
[panic key](help:panic-key) and when Mezzotint quits or its window closes, unless you copied something else since: Mezzotint only \
takes back what it put there. From a plain library it stays until you copy something else; only the panic key \
takes it. In either, one copied while [hidden galleries](help:hidden-galleries) showed leaves when they are hidden \
again. A picture over 64 megapixels is too large to copy.

A clipboard manager, or a Mac's Universal Clipboard, may keep its own copy of what you copy: Mezzotint can't take \
that back.

On a Linux desktop running Wayland, other programs can't paste the picture yet.",
        place: Some(Place::Gallery),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "screen-sharing",
        title: "Screen sharing",
        keywords: &["screen", "share", "sharing", "record", "recording", "screenshot", "meeting"],
        body: "\
On a Mac, turn on **Hide from screen sharing** under **Privacy** in **Settings**, and the window shows black in \
screen shares, recordings and screenshots, while you see it as usual. It is off at first. The same switch is in \
the sidebar's Privacy menu, at its foot.

It does its best, but some sharing and recording programs on newer versions of macOS may still show the window. \
When it matters, cover the window ([quick-hide](help:quick-hide)) as well.

Linux has no way for a program to ask this, so the switch isn't there: close or cover the window \
([quick-hide](help:quick-hide)) before you share your screen.",
        place: Some(Place::Settings),
        show_me: if crate::sharing::AVAILABLE { Some("hide-sharing") } else { None },
        tour: None,
    },
    Topic {
        id: "encryption",
        title: "Encryption explained",
        keywords: &["encrypt", "key", "password", "passphrase", "secure", "private", "sealed", "lost", "recover", "ssd"],
        body: "\
An encrypted library is sealed with a key: a long random string made when you encrypt it. You open the library \
with a passphrase you choose, and the key itself is the recovery key, for the day you forget the passphrase. \
Without one or the other, the library's files can't be read.

What the key protects:

- every picture and thumbnail;
- the files beside them: stars, the order, notes, tags, covers and the rest;
- the index Mezzotint keeps of the library;
- gallery folder names, which become random ids;
- Mezzotint's own files: settings, downloads, cookies and site sign-ins, watched sites and the record of pictures \
saved before.
- what Search by look notes of each picture (its colours and its look), kept in the index, and the pairs you \
marked not the same.

Each sealed file is AES-256-GCM and starts `MZTSEAL1`; a changed or cut file won't open, and a wrong key opens \
nothing. A passphrase wraps the key under Argon2id (m 64 MiB, t 3, p 4). A [backup](help:backup) carries that \
passphrase file, so whoever holds the backup can try passphrases against it, each guess slowed by Argon2id: a new \
passphrase is at least 12 characters.

What it doesn't hide:

- that a library is there, roughly how big it is, how many files it holds and when they changed;
- the site definition files you write yourself, which stay plain text;
- the library's id, a random number that tells the keychain which key is this library's;
- anything you copy out of Mezzotint (an [export](help:export)), or that another program saves;
- copies your computer makes outside the library, such as swap and the system's own caches;
- a [hidden gallery](help:hidden-galleries) from someone who has the key: hiding keeps it off the screen, not out of \
reach.

Nor does it help while the library is open and another program running as you reads it, or watches what you type.

Where Mezzotint looks for the key, in this order: the `MEZZOTINT_KEY` setting, then a `.env` file (the one \
`MEZZOTINT_ENV_FILE` names when it is set, else the one beside the library folder), then the system keychain. When it finds none, **Key needed** \
asks for the passphrase, or the recovery key with Use the recovery key under the field, and can save the key in \
the keychain; **Where Mezzotint looked** under the field lists those places, and **Open another folder…** opens a \
different library instead. The keychain keeps each library's key under the library's id \
(`mezzotint/library-id.json`): a copied or moved library finds its key there again by itself, but if that file is \
lost, type the passphrase or recovery key once and save it again. A library encrypted before Mezzotint asked for a \
[passphrase](help:passphrase), with none set since, asks for its recovery key.

You can [change the key](help:change-key) at any time, and [encrypt a library](help:encrypt-library) that \
isn't yet. Either way every file is sealed again, gallery by gallery, and Mezzotint can stop and carry on later.

Encrypting removes the readable files from the library folder, but a disk may keep old copies where nobody can \
see them, SSDs especially, and so do backups made before. When that matters, start a new encrypted library and \
download into it instead.

If you lose both the passphrase and the recovery key, nobody can open the library: not you, not Mezzotint, not \
anyone else. There is no reset and no back door. A forgotten passphrase can't be recovered either, but the \
recovery key still opens the library: keep it in a password manager or on paper.

**Lost the key?** on Key needed says where the recovery key might still be: the keychain on another computer, a `.env` file in a \
backup, a password manager, or wherever you copied it when you encrypted the library. If it is gone for good, \
**Delete this library…** there removes the library without opening it, once you type `delete everything`: every \
gallery, the Trash and everything Mezzotint made for it but your own site definitions, as [Start over](help:start-over) \
does with its galleries. Anything it doesn't recognise stays. It isn't offered after a lock, when only the passphrase or recovery key you \
type opens the library again.

[Auto-lock](help:auto-lock) adds a lock when you step away: it closes the library and forgets the key, and only \
the passphrase or recovery key typed again (or Touch ID on a Mac) opens it.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "appearance",
        title: "How Mezzotint looks",
        keywords: &["theme", "dark", "light", "accent", "colour", "color", "text size", "zoom", "font", "density", "layout"],
        body: "\
On the **Appearance** page of **Settings**:

- **Theme**: Mezzotint's own colours, one of the three that come with it, or a theme file you imported; see [themes](help:themes).
- **Light or dark**: light, dark, or following your computer.
- **Accent**: the colour of buttons and highlights, one of ten or any colour of your own; see \
[the accent colour](help:accent-colour).
- **Text size**: bigger or smaller text. Beside it, the window's zoom, which makes everything bigger or smaller: {key:app.zoom_in} zooms in, {key:app.zoom_out} zooms out and {key:app.zoom_reset} goes back to 100%, from anywhere (also in the View menu and the palette). **Reset zoom** does the same as the last.
- **Font**: the typeface.

On the **Browsing** page, **Density** makes the toolbars, lists and grids tighter or roomier on every screen, \
**Thumbnail size** makes the grids' thumbnails bigger or smaller, and **Layout** sets how pictures sit in a grid; see [grid layouts](help:grid-layouts).

The viewer stays dark whatever the theme.",
        place: Some(Place::Settings),
        show_me: Some("appearance"),
        tour: None,
    },
    Topic {
        id: "themes",
        title: "Themes",
        keywords: &["theme", "import", "export", "colours", "colors", "json", "share", "dark", "light", "zed", "catppuccin", "gruvbox", "one dark"],
        body: "\
A theme is a small file of colours and fonts. **Import…** under **Theme** in **Settings** reads one (the files \
gpui-kit and Mezzotint's own **Export…** make, and Zed theme files) and shows a preview first: its name, which modes \
it has, and how many of its settings this version doesn't use. **Use** keeps it; **Cancel** drops it.

- A Zed theme file brings its window colours: one light theme and one dark one at most, so a family with more is \
refused. Its code colours, players and terminal colours are left out and counted in the preview, and a see-through \
colour is laid over the theme's background.
- A text field's edge that is too faint to see is drawn darker or lighter until it stands out, whatever the theme.

- A file that is too big, isn't a theme, has a colour it can't read or leaves out a colour is refused, with the first \
problem named. Nothing changes.
- A theme with one mode (light or dark only) replaces that mode; using it switches **Light or dark** to show it.
- Catppuccin (Latte and Mocha), Gruvbox (light and dark) and One Dark Pro (dark only) come with Mezzotint, after \
Mezzotint's own in the **Theme** list. They can't be removed, and an import can't take their names. Where a \
palette's text or field edge was too faint to read, it is a little stronger here. Their licences are under \
**Third-party licences** in **Settings**, About.
- Mezzotint keeps up to 20 imported themes. Pick one from the **Theme** list; **Remove** forgets the one chosen.
- **Export…** writes the look you have now (the theme, with your accent, font and text size) to a file you name, \
anywhere outside the library. It is a plain file. The viewer's dark stage is not part of a theme, and neither are \
the titles' typeface or radii.
- Themes are only colours, fonts and names: a file can't run anything or reach the network. They are kept in the \
library's own files, sealed with the key in an encrypted library, and go into backups.

Your accent and text size go over whichever theme is chosen.",
        place: Some(Place::Settings),
        show_me: Some("theme-import"),
        tour: None,
    },
    Topic {
        id: "accent-colour",
        title: "The accent colour",
        keywords: &["accent", "colour", "color", "custom", "picker", "hex", "contrast"],
        body: "\
**Accent** has ten colours to pick from. The last circle, with the palette on it, opens a picker for any \
colour: type a code such as #3a7bd5 or drag. Picking one of the ten again puts the custom one away.

Text on the accent is white or dark, whichever reads better. If your colour is hard to see against the window, \
Mezzotint says so under it but keeps your choice. In dark mode a colour that would vanish against the viewer's dark \
stage is lightened there.",
        place: Some(Place::Settings),
        show_me: Some("accent-custom"),
        tour: None,
    },
    Topic {
        id: "library-folder",
        title: "Where your files are",
        keywords: &["folder", "files", "disk", "data", "location", "move", "backup", "writes"],
        body: "\
The library is the folder you chose on the first start. Inside it, `images` holds one folder per gallery with its \
pictures (named by their content) and small files for stars, order and the gallery's details; `thumbs` holds the \
thumbnails; `mezzotint` holds Mezzotint's own files (the index, settings, downloads in progress, watched sites and \
your site definitions).

Mezzotint never deletes a picture you have: deleting sets it aside, and only what has waited in the Trash for 30 \
days, or what you empty from [the Trash](help:trash) yourself, is removed for good. It writes only new pictures and galleries, \
thumbnails, stars, the gallery details downloads add, and its own files. To use another folder, \
start Mezzotint with `MEZZOTINT_DATA_DIR` set to it. Back up the whole folder to keep everything.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "installing",
        title: "Installing Mezzotint",
        keywords: &[
            "install", "uninstall", "appimage", "homebrew", "cask", "menu", "desktop", "entry", "link",
            "handler", "app", "checksum", "sha256",
        ],
        body: "\
On Linux, run `mezzotint --install-desktop` once to put Mezzotint in your menu and let `mezzotint://` links from \
the browser bookmark reach it; `mezzotint --uninstall-desktop` takes away only what it wrote. The menu entry is \
named `io.github.TerrorSquad.Mezzotint.desktop`: if you installed it before, run `--install-desktop` again and it \
replaces the old `mezzotint.desktop` entry.

From an AppImage, `--install-desktop` points the entry at the AppImage itself. Nothing is installed on its first \
run. If you move the AppImage, run `--install-desktop` again.

On macOS, `brew install --cask terrorsquad/tap/mezzotint` puts Mezzotint.app in your Applications folder and \
`mezzotint` and `mezzotint-cli` on your path. From a zip or a source build, `mezzotint --install-app` writes the app \
there instead. Mezzotint isn't signed by Apple, so macOS blocks it the first time: open it once, then choose Open \
Anyway in the Privacy and Security part of the system settings, or run `xattr -dr com.apple.quarantine /Applications/Mezzotint.app` in a terminal.

Every file of a release has a `.sha256` beside it: `sha256sum -c` on the file checks your download.

Mezzotint never installs a newer version by itself: update it the way you installed it (`brew upgrade` or the new \
AppImage). See [About Mezzotint](help:about).",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "about",
        title: "About Mezzotint and updates",
        keywords: &[
            "about", "version", "build", "licence", "license", "gpl", "third-party", "bug", "report", "update",
            "updates", "release", "notes", "details",
        ],
        body: "\
**About**, the last page of **Settings**, says which Mezzotint this is: its version, the build it came from, the \
system it was built for, how it was installed and the library folder open now. Mezzotint is free software under \
the GPL, version 3 or later: **View licence** shows the licence, and **Third-party licences** lists every crate it \
is built with and each one's licence.

**Copy details** puts the version, build, system and packaging on the clipboard, ready to paste into a bug report. \
It never copies a folder or anything about your library.

**Check for updates** (off at first) asks GitHub once a day for the latest release, and **Check now** asks at \
once. Nothing else is sent, and nothing is downloaded: when \
a newer version is out, About says so and a small banner on **Galleries** offers **Release notes**, which opens its \
page in your browser, and **Dismiss**, which hides the banner for that version. A check never runs while the \
window is covered or the library locked, and a failed one only says so on About.",
        place: Some(Place::Settings),
        show_me: Some("about-section"),
        tour: None,
    },
    Topic {
        id: "start-over",
        title: "Starting over",
        keywords: &[
            "start", "over", "reset", "fresh", "forget", "remove", "uninstall", "clean", "wipe", "erase", "afresh",
        ],
        body: "\
**Start over…**, at the end of **Settings** › **About** (or from the palette), makes Mezzotint forget this library \
and itself, then opens as on a first start, with this folder suggested. Before anything goes, it lists what it \
removes, with sizes, and what stays.

What goes: Mezzotint's own folder in the library (`mezzotint/`: the index, your settings, waiting downloads, smart \
folders, rules, plugins and what you've seen), the thumbnails it made, the keychain entries it saved \
for this library when the key is forgotten, and its own files for this computer (the desktop settings, start at \
login and the library it remembers).

What stays: your galleries and every picture in them, the Trash, collections, your `.env`, your backups, and Mezzotint itself with its menu entry \
(`mezzotint --uninstall-desktop` or your package manager removes those). Your own site definitions stay unless you \
tick **Also remove my site definitions**.

**Delete every picture in this library** takes the galleries too, and the button becomes **Delete everything**. \
Only folders shaped as Mezzotint's galleries go; anything else in the library's folder is listed and left alone.

There is no undo: type `start over` (or `delete everything`) to confirm, and use **Back up…** first if you might \
want any of it back. A link inside what it would remove stops it before anything goes.

In an encrypted library the dialog asks for the passphrase or the recovery key first. With the galleries kept, \
they stay sealed under the key, so the key's places stay too and the library opens as before. **Forget the key \
too** removes them; it needs the recovery key itself typed, since afterwards only it opens those galleries.

Start over isn't offered while the library is locked or being converted, and waits while a plugin runs. A library \
whose key is lost can be removed from Key needed instead (see [encryption](help:encryption)). Hiding the \
window, the panic key or a lock closes the dialog with nothing removed.",
        place: Some(Place::Settings),
        show_me: Some("start-over-section"),
        tour: None,
    },
    Topic {
        id: "selecting",
        title: "Picking many at once",
        keywords: &["select", "pick", "many", "bulk", "all", "several", "menu", "right-click", "drag"],
        body: "\
Press **Select** on **Galleries**, or in a gallery, then click the cards or pictures you want. Without it, \
`Ctrl`-click (`Cmd`-click on a Mac) picks one, `Shift`-click picks everything between it and the last one picked, \
and dragging a box over the grid's empty space picks what the box touches. {key:galleries.select_all} picks \
everything shown.

While you pick, the top of the screen says how many are picked, and a bar what you can do with them: **Play** \
galleries (or **Star** pictures), **Tag…** them or **Move to Trash**. **More** (the … button) beside them holds the \
rest, such as opening the page one came from. Right-click the grid for the same as a menu, grouped by what each \
does. {key:selection.set_aside} moves the picked ones to the Trash, and {key:galleries.leave_select} stops picking. A search or a new sort keeps only the picks still \
shown.",
        place: Some(Place::Galleries),
        show_me: Some("select"),
        tour: Some("organise"),
    },
    Topic {
        id: "undo",
        title: "Taking something back",
        keywords: &["undo", "redo", "back", "mistake", "oops", "revert"],
        body: "\
Starring, unstarring, setting aside and restoring can all be taken back: press {key:edit.undo}, or, after setting \
something aside, Undo on the note that floats at the foot of the window and says what was done. {key:edit.redo} makes it again.

Undo lasts until Mezzotint closes, the library locks or another library opens. After that, what you moved to the Trash is \
still in the **Trash** for 30 days.",
        place: Some(Place::Galleries),
        show_me: Some("nav-trash"),
        tour: None,
    },
    Topic {
        id: "trash",
        title: "The Trash",
        keywords: &[
            "trash", "deleted", "set aside", "restore", "bin", "recover", "30 days", "purge", "empty", "delete now",
            "tick", "select", "several",
        ],
        body: "\
Move to Trash (in the bar while picking, or a right-click menu) moves a gallery or a picture to the Trash, where \
it waits 30 days. **Trash** in the sidebar \
({key:app.go_trash}) lists everything in it, with how long each has left.

Press **Restore** on a row to bring it back where it was, or **Restore all** for everything. To act on several, \
tick the box at the start of their rows (`Shift`-click ticks a run, {key:trash.select_all} ticks everything): the \
bar then counts them, and its **Restore** and **Delete now…** act on the ticked ones; **Done** or \
{key:trash.clear_picks} unticks them. A restore can be undone too, one step however many came back. Pictures Mezzotint moved to the Trash itself while downloading (a better copy arrived) are listed here as well.

What has waited 30 days is removed for good the next time the library opens: apart from the old copies \
replaced when the library is encrypted or its key changes, the only thing Mezzotint deletes by itself.

To delete something for good without waiting, press **Delete now…** on its row, or **Empty the Trash…** for \
everything listed. Mezzotint asks first, naming how many galleries and pictures go; once you confirm, they leave \
the disk at once, and that can't be undone. [Repair](help:repair) never fetches a picture deleted here again.",
        place: Some(Place::Trash),
        show_me: Some("trash-restore-all"),
        tour: None,
    },
    Topic {
        id: "history",
        title: "History of addresses",
        keywords: &[
            "history", "addresses", "again", "before", "past", "earlier", "clear", "forget", "downloaded", "found",
            "watched", "log",
        ],
        body: "\
**History**, on the Downloads toolbar (or in the command palette), lists every address you worked with, newest \
first: galleries you downloaded, favourites folders, organizers and listings you found galleries on, and pages you \
watched. Each row says what it was, when, and how it went: how many pictures it downloaded or galleries it found, why \
it failed, or that it was stopped or removed. An address stays listed after its gallery is gone or its download \
removed, until you clear it; working on it again moves it to the top.

Type in the search to find a site or an address, and pick a kind or an outcome to see only those. **Download again** \
on a row puts its address through the Downloads box, as if you pasted it and pressed Download; a favourites folder, \
organizer or listing has **Find again** instead. **Open** shows the gallery an address became, while it is in the \
library.

A row whose gallery is hidden reads Hidden gallery, with no address, until you reveal hidden galleries; in Safe mode \
only rows of galleries marked safe show their address.

**Clear history…** asks first. **Clear all** removes every address; to clear one site, type its name in the search \
first and the dialog offers that site alone. The addresses leave the disk at once (sealed with the library's key \
when it is encrypted); galleries and downloads stay, and this can't be undone.",
        place: Some(Place::History),
        show_me: Some("history-clear"),
        tour: None,
    },
    Topic {
        id: "log",
        title: "The log of downloads",
        keywords: &[
            "log", "steps", "debug", "bug", "report", "problem", "why", "failed", "slow", "waited", "answered",
            "status", "redirect", "robots", "captcha", "check", "copy",
        ],
        body: "\
**Log**, on the Downloads toolbar (or in the command palette), lists what each download and Find read did, a step \
at a time, newest first: the pages and pictures it asked for and how the site answered, how long it waited for its \
turn, a site that asked it to slow down and how long it then waited, a redirect, the bytes a picture came with, a \
picture too small to keep, one already in the library or in the download archive, robots.txt keeping a page out, \
the download hours or a pause holding it, and the check that stopped a read.

**Show log** on a download's row shows that download's steps alone: its last 500, kept with the download even after \
you quit. Otherwise the Log shows this session's steps across every download, until Mezzotint locks, closes or \
quits; they are never written anywhere else.

Pick a site to see only its steps, and **Problems only** to see only what went wrong. **Copy for a bug report** \
copies the steps shown as text with every address replaced: each site becomes site-1, site-2 and so on, each part of \
an address p1, p2 and so on (the same part, the same name), and the rest of an address is left out. No cookie, no \
request header and nothing a site plugin returned is ever in the log; a download a site plugin reads says only that.

A step of a hidden gallery's download reads Hidden gallery, with no address, until you reveal hidden galleries.",
        place: Some(Place::Log),
        show_me: Some("log-copy"),
        tour: None,
    },
    Topic {
        id: "palette",
        title: "Finding anything by typing",
        keywords: &["palette", "command", "find", "search", "type", "anything", "jump", "go to"],
        body: "\
Press {key:app.palette} anywhere to find an action, a help topic, a setting or a gallery: type a few \
letters of its name and press Enter. The arrow keys move between the rows, and each action shows its key. With \
nothing typed, actions that quit, hide, lock or move to the Trash come last, so Enter alone never runs one.

Before the library opens it lists only actions and help. It keeps no record of what you open. {key:app.back} or {key:app.palette} \
closes it.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "source-page",
        title: "Opening the page a picture came from",
        keywords: &["source", "page", "web", "browser", "original", "site", "link"],
        body: "\
Mezzotint remembers the web page each gallery and picture was downloaded from. Right-click a picture in the \
viewer and choose **Open the source page**, or pick one gallery or picture and press it in the bar: the page opens in your browser.

Only web pages open, one at a time, and only when you ask: never by themselves, and never under the cover.",
        place: Some(Place::Galleries),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "passphrase",
        title: "Unlocking with a passphrase",
        keywords: &["passphrase", "password", "remember", "unlock", "key", "forgot"],
        body: "\
A passphrase is something you can remember that opens an encrypted library. [Encrypting a \
library](help:encrypt-library) asks for one. A library encrypted before that can have one too: in **Settings** \
under **Security**, press **Set a passphrase…**, type it twice (at least 12 characters; four or more words make a \
good one) and save. Then type it where **Key needed** asks, or after a lock.

The passphrase doesn't replace the key: the key, called the recovery key, still opens the library. If you forget \
the passphrase, press **Use the recovery key** under the field, type the recovery key, then set a new passphrase. \
**Change passphrase…** sets a new one at once. **Show the recovery key…**, on the Recovery key row, asks for the \
passphrase and then shows the key, with Copy: a copied key leaves the clipboard after a minute, or at a lock.

A library that isn't encrypted has no key for a passphrase to open yet. Its Passphrase row on Security says so: \
Encrypt this library… below it asks for the passphrase.

**Remove** takes the passphrase away: the recovery key is then the only way in. While the passphrase is the only \
way into the library on this computer (no key in the keychain, a `.env` file or the environment), Remove is \
refused: save the key in the keychain first.",
        place: Some(Place::Settings),
        show_me: Some("passphrase-set"),
        tour: None,
    },
    Topic {
        id: "change-key",
        title: "Changing the key",
        keywords: &["rotate", "change", "new key", "key", "leaked", "replace"],
        body: "\
If someone may have seen your recovery key, give the library a new one: in **Settings** under **Security**, press \
**Rotate the key…**. Type the passphrase again, or a new one (a library without one can set one here), and choose \
where else Mezzotint keeps the key: the system keychain, or the `.env` file the old key came from. Continue, and \
the new recovery key is shown once: copy it somewhere safe and press **I saved it** to start.

The new key is saved in those places before any file changes. Every file is then sealed again with it, gallery \
by gallery, while a screen shows how far it has got; nothing else can be done meanwhile. You can stop and carry \
on later, even after a crash: the old key keeps working until the very end, and then only the new one does. \
If a place won't take the new key at the end, the library stays closed and Carry on, on the screen that shows \
how far it got, tries again.

What Search by look noted of each picture is made again afterwards, as are thumbnails.

A key set in the shell (`MEZZOTINT_KEY`) can't be changed by Mezzotint, so pick the keychain or a passphrase too. \
After a change, make your next [backup](help:backup) into a new, empty folder: the old backup needs the old key, \
or the passphrase it was made with.",
        place: Some(Place::Settings),
        show_me: Some("security"),
        tour: None,
    },
    Topic {
        id: "encrypt-library",
        title: "Encrypting a library",
        keywords: &["encrypt", "seal", "protect", "plain", "key", "convert"],
        body: "\
A library that isn't encrypted can be, in place: in **Settings** under **Security**, press **Encrypt this \
library…**. Type a passphrase twice (at least 12 characters; four or more words make a good one) and choose \
whether the system keychain keeps the key too, so the library opens on this computer without typing. Continue, \
and Mezzotint shows the new key once, as the recovery key: the only way back in if you forget the passphrase. Copy \
it into a password manager, or write it on paper, and press **I saved it** to start. **Skip** warns first: if you \
forget the passphrase, the pictures can never be opened again.

Every file is sealed, gallery by gallery, and folder names become random ids. You can stop and carry on later; \
until it ends the library doesn't open. Thumbnails and the index are made again afterwards (with Search by \
look on, it looks at every picture again). Anything in the \
thumbnails folder that isn't Mezzotint's thumbnails stops it before it starts, with a list to move out. When it \
ends, no readable file of the library is left in its folder, but see [what encryption protects](help:encryption) about \
copies a disk may keep.",
        place: Some(Place::Settings),
        show_me: Some("security"),
        tour: None,
    },
    Topic {
        id: "verify",
        title: "Checking the library for damage",
        keywords: &["verify", "check", "damage", "corrupt", "broken", "disk", "integrity"],
        body: "\
Disks fail quietly now and then. **Verify the library**, in **Settings** under **Security**, opens every file \
and checks each picture is what its name says. It only reads; **Stop** ends it early.

It ends with \"Everything checked: no damage.\" or a list of what it found: each with its gallery and what is \
wrong (it doesn't open, it doesn't match its name, or the disk wouldn't read it). **Move to Trash** moves a damaged \
picture to the [Trash](help:trash), which you can undo; **Open gallery** shows where it is. A [backup](help:backup) \
can bring a good copy back.

The list stays while the library is open: when it found damage, a banner on **Galleries** says how many files \
need attention, and its Review button brings you back to the list.",
        place: Some(Place::Settings),
        show_me: Some("verify-run"),
        tour: None,
    },
    Topic {
        id: "backup",
        title: "Backing up and restoring",
        keywords: &["backup", "back up", "restore", "copy", "drive", "disk", "safe"],
        body: "\
In **Settings** under **Backup**, press **Choose…** beside **Backup folder** and pick a folder on another \
drive, then **Back up now**. Mezzotint copies the library's files there exactly as they are (an encrypted \
library stays encrypted), reads each copy back to check it, and next time copies only what changed. Nothing is \
ever deleted from the backup, so a gallery removed since is still in it. There is no schedule: back up whenever \
you like.

**Check the backup** reads every file in the backup and compares it with what was copied: a damaged one is \
copied again on the next backup.

**Restore from a backup…** asks for a backup folder and lists its galleries: tick the ones to bring back and \
press **Restore**. Each comes back as a new gallery beside what the library holds; nothing is replaced, and \
Undo sets them aside again.

A backup is for one library and its recovery key. It carries the [passphrase](help:passphrase) too, so it opens with \
either, and a restore brings the passphrase back to a library that has none (never over one it has). After you [change the key](help:change-key), back up into a new, empty folder.

A [rebuild file](help:rebuild) is a far smaller copy: no pictures, only where each gallery came from, so a \
library can be downloaded again from it.",
        place: Some(Place::Settings),
        show_me: Some("backup-run"),
        tour: None,
    },
    Topic {
        id: "rebuild",
        title: "Rebuilding a library from a rebuild file",
        keywords: &["rebuild", "sync", "cloud", "dropbox", "onedrive", "syncthing", "addresses", "download again", "lost"],
        body: "\
A rebuild file is a small, sealed list of every gallery's title and the addresses its pictures came from, with \
its tags, note and hidden or safe marks, your collections, your subscriptions and the downloads that hadn't \
saved a picture yet. It holds no pictures, so it \
stays a few megabytes even for a big library. Keep it in a folder your sync program uploads (Dropbox, OneDrive, \
Google Drive or Syncthing), and a lost library can be downloaded again from it, as long as the sites still have \
the pictures.

In **Settings** under **Backup**, press **Choose…** beside **Rebuild file folder** and pick the folder, then set \
the **Rebuild passphrase**. From then on Mezzotint writes a rebuild file a minute after the library opens and once \
a day after that, only when something changed, and keeps the newest 5. **Write now** writes one at once. Nothing \
is sent anywhere: the file is only written into that folder.

The rebuild passphrase isn't the recovery key or the library's [passphrase](help:passphrase): it seals the \
rebuild files alone, so another computer can read them without your recovery key. Mezzotint keeps a key made from \
it, never the passphrase itself. Lose it and the rebuild files can't be read, but the library is unaffected: set \
a new one and the next file opens with it.

To rebuild, choose Open rebuild file… in the File menu or the command palette ({key:app.palette}), or Rebuild \
from a file… on the first start, which makes the new library first. Pick the file, type its rebuild passphrase \
and press Open: Mezzotint says how many galleries, sites, pictures and unfinished downloads it holds, and which \
galleries have no address and can't be fetched. Download makes each gallery and fetches its pictures again, as \
Repair does, at each site's usual pace, and adds the unfinished downloads to **Downloads** again. Undo sets the \
galleries aside. Stars, ratings, colour labels, picture order and covers aren't \
in a rebuild file.",
        place: Some(Place::Settings),
        show_me: Some("rebuild-write"),
        tour: None,
    },
    Topic {
        id: "import",
        title: "Importing a folder of pictures",
        keywords: &["import", "folder", "add", "copy", "move", "pictures", "files"],
        body: "\
Choose **Import** in the sidebar, under Get (or **Import a folder** in the **More** menu, the … button, on \
**Galleries**), then **Choose folder…**. \
The folder becomes a gallery, and so does each \
folder directly inside it that holds pictures (not folders deeper down). Untick any you don't want, choose \
**Copy** or **Move**, and press **Import**.

Copy leaves your folder as it was. Move removes each original only after its copy in the library has been \
written and read back as itself; anything that didn't come in stays where it was. A picture already in the \
library is skipped.

Camera and place details (EXIF) are removed from every picture. A picture whose details can't be removed, such \
as an AVIF, is left out and the message says so. Videos come in as they are, with any place or camera details \
they hold, and a JPEG's IPTC captions stay. Undo sets the new galleries aside; it doesn't put moved files \
back.

When a [plugin](help:plugins) that imports is installed, that menu has **Import from…** in its place, which offers \
this as \"A folder…\" beside the plugin's importers: pick its row, then the folder or file to import from. A plugin sees only what you picked, and never moves or \
removes it.",
        place: Some(Place::Galleries),
        show_me: Some("galleries-more"),
        tour: None,
    },
    Topic {
        id: "export",
        title: "Exporting a gallery",
        keywords: &["export", "zip", "cbz", "comic", "share", "copy out", "folder"],
        body: "\
To copy a gallery out of the library, press **Select** on **Galleries**, pick one or more and choose \
**Export…** from the bar's **More** menu, or right-click a gallery, or choose **Export gallery…** from **More** in a gallery's toolbar. Choose a folder, a ZIP or a CBZ (a \
ZIP that comic readers open as a book) and where to put it. The pictures are numbered in the gallery's order; \
hidden ones are left out, and nothing already there is overwritten.

An export is a plain copy that anyone who can open the folder can see. In an encrypted library Mezzotint says \
so every time, and **Export anyway** goes ahead.

**Export to…**, in the **More** menu on **Galleries**, exports the picked galleries (or all of them) the same way \
(\"A folder…\"), or with a [plugin](help:plugins) that exports: the same window asks for the folder, refuses one \
inside the library and shows the same warning. A plugin writes only into the folder you choose.",
        place: Some(Place::Galleries),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "keys",
        title: "Keyboard shortcuts",
        keywords: &["keys", "keyboard", "shortcut", "hotkey", "cheat sheet", "rebind", "change key", "clash"],
        body: "\
Press {key:app.keys} anywhere (except in a text field) for the keys, {key:app.help} for Help, and \
{key:app.back} to close the keys or leave Help.

To use other keys, press **Change keys…** on the **Keyboard** page of **Settings**. Every action has a row with its keys. **Change** \
then press the key you want: it replaces the action's keys. Escape, or a click anywhere else, cancels. Quick-hide's key, \
the [panic key](help:panic-key) and {key:library.reveal_hidden} still work while a row waits.

- If another action already has that key, the row says so, and **Use here instead** takes it from the other one.
- Keys that edit text in a field (the arrows, Backspace, copy and paste…) can't be given to an action that works everywhere, and quick-hide's keys, the panic key and \
Reveal hidden galleries' key can't be given to any. The panic key and Reveal hidden galleries keep their keys.
- **Reset** puts one action's keys back; **Reset all keys** puts them all back.

Help and the keys sheet always show the keys you have now.",
        place: Some(Place::Settings),
        show_me: Some("keys-section"),
        tour: None,
    },
    Topic {
        id: "keyboard-access",
        title: "Keyboard and screen readers",
        keywords: &["tab", "focus", "screen reader", "voiceover", "orca", "accessibility", "keyboard only"],
        body: "\
Tab moves to the next control, and Tab with Shift held moves back; the control that has the keyboard is ringed. Enter or Space \
presses it, and {key:app.back} closes a menu or a dialog. Every control on the sidebar, the toolbars, Settings and \
the dialogs is a Tab stop, the palette ({key:app.palette}) finds any action by name, and \
[the keys](help:keys) reach the rest.

A screen reader (VoiceOver on macOS, Orca on Linux) hears each control by what it does: a gallery by its title, a \
picture by its place (\"Picture 3 of 40\"), each choice of a setting by its own word, a picker by what it picks.

Not yet by keyboard alone: moving from tile to tile in a grid (open a gallery or a picture with a click, or reach \
it through a search) and a tile's star (star the picture from the viewer instead).",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "toolbars",
        title: "Choosing toolbar buttons",
        keywords: &["toolbar", "buttons", "more menu", "customise", "customize", "order"],
        body: "\
**Toolbars**, on the **Customise** page of **Settings**, lists the bars you can change: Galleries and the viewer. \
Each shows the buttons on the bar and, below, how many wait in the **More** menu: press that line to list them. Drag a button by its handle to put it \
in another place on the bar. The ⋯ beside it does the same from the keyboard: Move up, Move down, or Move to \
More. **Move to toolbar** brings a button from **More** back. **Reset** brings back the bar as it came.

The bar holds only as many buttons as fit a small window, so a button you add may need another to go to **More** \
first. Nothing is lost by hiding a button: its action is still in **More**, in the palette and under its key. \
In the viewer, the slideshow's speed and the View menu stay beside Play.

A gallery's own bar has no room for choices: its actions, Export gallery… among them, are in its **More** menu.",
        place: Some(Place::Settings),
        show_me: Some("toolbars-section"),
        tour: None,
    },
    Topic {
        id: "sidebar",
        title: "Shaping the sidebar",
        keywords: &["sidebar", "hide", "reorder", "collapse", "width", "downloads count", "fold", "toggle", "full width"],
        body: "\
**Sidebar**, on the **Customise** page of **Settings**, lists the rows of the sidebar except Galleries, Privacy, Help and Settings, which always show. \
**Move up** and **Move down** reorder them and the switch beside each hides it. **Reset** puts the sidebar back.

The rows sit under small labels: Library (Galleries, Starred), Get (Downloads, Import) and Tidy (Duplicates, Trash). If \
your order mixes them, the labels step aside.

A hidden screen is still in the palette, and under its key if it has one. If you hide Downloads, a small Downloads button with a \
count still shows at the foot of the sidebar while something downloads.

Drag the sidebar's right edge to make it wider or narrower, and double-click the edge to reset it. Collections \
and Smart folders fold up when you click their headings, and stay folded.

To give the screen the whole window, fold the sidebar away with the button at its top right, \
{key:app.toggle_sidebar}, or Fold the sidebar in the View menu. It stays folded, on every screen and the next time \
you open Mezzotint, until the same button, now at the left end of the toolbar, or the same key brings it back. On \
Linux the Menu button moves to the toolbar beside it. Show me and the tours open it while they point into it, and \
fold it away again after. The viewer folds the sidebar away by itself either way; there {key:viewer.sidebar} brings \
it back while you look.",
        place: Some(Place::Settings),
        show_me: Some("sidebar-section"),
        tour: None,
    },
    Topic {
        id: "start-screen",
        title: "The screen Mezzotint opens on",
        keywords: &["start", "open", "first screen", "last screen", "startup", "home"],
        body: "\
**Start screen**, on the **Customise** page of **Settings**, picks what Mezzotint shows once your library opens: Galleries, Starred, Downloads, \
a collection, a smart folder, or the last screen you used. Press **Choose** on a row. A collection or smart folder \
that is gone falls back to Galleries.

A locked library opens on this screen again when you unlock it, not on the one you were looking at.",
        place: Some(Place::Settings),
        show_me: Some("start-screen"),
        tour: None,
    },
    Topic {
        id: "grid-layouts",
        title: "Grid layouts and a gallery's own view",
        keywords: &["layout", "grid", "square", "justified", "rows", "shape", "aspect", "size", "view"],
        body: "\
The **View** button beside a gallery's sort picks how pictures sit:

- Squares: every picture cropped to a square, the default.
- Own shape: the whole picture, in a square cell.
- Justified rows: rows of one height, each picture at its own shape, trimmed a little at the edges so a row fills \
the width.

**Size** sets Small, Medium or Large. In a gallery, the size, layout and sort you choose are kept for that gallery \
only; **Use the defaults** forgets them. Elsewhere (Starred, a collection, search results) **Size** and \
**Layout** change the defaults, which are also on the Browsing page of Settings.

Drag to reorder and the selection box work in every layout.",
        place: Some(Place::Gallery),
        show_me: Some("picture-view"),
        tour: None,
    },
    Topic {
        id: "whats-new",
        title: "What's new",
        keywords: &["new", "changes", "update", "release", "changelog"],
        body: "What changed in Mezzotint lately, newest first.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "search-by-look",
        title: "Searching by look",
        keywords: &["look", "colour", "color", "similar", "like this", "words", "model", "drop", "picture"],
        body: "\
Turn on **Search by look** in Settings and Mezzotint looks at each picture, on this computer only, to find them by \
their colours and by pictures like them. It looks at two pictures at a time in the background, pauses while a \
slideshow plays, and you can pause it in Settings.

- The colour button beside a search box picks a colour; see [searching by colour](help:search-by-colour).
- Drop a picture file on the search box to find pictures like it. The file is only read, never kept or copied.
- More like this finds pictures that look like one you have; see [similar pictures](help:similar-pictures).
- Searching in plain words (\"red car at night\") needs a model, downloaded once from Settings when you ask. Then \
the By look button (a magnifier over a frame) beside the Galleries search sends the typed words there when you \
press Enter. The first words search loads the model and says Searching… meanwhile, with Stop.

With the model, the tag editor and the viewer's details also show **Suggested** tags for a picture: see \
[tags](help:tags). The words are worked out once a session, in the background, and kept only in memory.

The results are rankings by likeness, best first, and they can be wrong: a picture can rank high without showing \
what you asked for.

What it notes of each picture stays in the library's index, sealed with the key in an encrypted library. The model \
files are not sealed (they are public), so their presence in the library's mezzotint/models folder shows that \
Search by look was turned on. Turning it off keeps both, so turning it on again goes on where it left off; to \
remove the model, remove that models folder.",
        place: Some(Place::Settings),
        show_me: Some("looks-on"),
        tour: None,
    },
    Topic {
        id: "blur-faces",
        title: "Blurring faces",
        keywords: &["face", "faces", "blur", "hide", "people", "privacy", "anonymous", "copy"],
        body: "\
Blur faces, in a picture's menu in the viewer or a gallery, adds a copy of the picture with every face it finds \
blurred past recognition. The original stays as it was; the copy sits right after it when the gallery has its own \
order. Undo takes the copy away again. When no face is found, nothing is added.

It needs the face model, downloaded once (under 1 MB) from **Face model** in Settings under **Blur faces**, beside \
Search by look; it needn't be turned on. Faces are found on this computer only, and nothing about them is kept: only \
the new picture is written. The model is YuNet from OpenCV, under the MIT licence.

A face turned away, very small or half hidden may be missed: look the copy over before you share it.",
        place: Some(Place::Settings),
        show_me: Some("blur-faces"),
        tour: None,
    },
    Topic {
        id: "upscale",
        title: "Upscaling a picture",
        keywords: &["upscale", "enlarge", "bigger", "larger", "resolution", "sharpen", "small", "size", "copy"],
        body: "\
Upscale…, in a picture's menu in the viewer or a gallery, adds a copy of the picture twice or four times as big, \
its detail filled in by a model rather than only stretched. Pick the size in the dialog: it says how big the copy \
will be and about how long it takes, and offers only sizes Mezzotint can open. While it runs a bar shows how far it \
got, with Stop, over the viewer too; a stopped upscale adds nothing. It waits while a slideshow plays, and \
starting one stops an upscale under way. The original stays as it was; the copy sits right after it when the \
gallery has its own order, and Undo takes it away again.

It needs the upscale model, downloaded once (about 5 MB) from **Upscale model** in Settings under **Upscale**, \
beside Search by look; it needn't be turned on. Pictures are upscaled on this computer only. The model is \
Real-ESRGAN General x4v3 as Qualcomm AI Hub publishes it, under the BSD 3-Clause licence.

The model guesses at detail the picture never had: good for a small picture, but the copy isn't a truer record \
than the original.",
        place: Some(Place::Settings),
        show_me: Some("upscale"),
        tour: None,
    },
    Topic {
        id: "search-by-colour",
        title: "Searching by colour",
        keywords: &["colour", "color", "same", "similar", "swatch", "red", "blue", "dominant"],
        body: "\
With Search by look on in Settings, a colour button sits beside **Search galleries**. Click it to pick a colour, \
then choose Find this colour in More (the … button) for pictures mostly that colour or one close to it. In a \
gallery, Find this colour (two overlapping circles) sits beside the colour button.

A colour counts when it covers about a fifth of the picture or more. Pictures of the colour itself come first, \
the most of it first, then those of a colour close to it. Pictures not \
looked at yet are left out until Mezzotint has seen them; the results say how many are still to go.",
        place: Some(Place::Galleries),
        show_me: Some("search-colour"),
        tour: None,
    },
    Topic {
        id: "similar-pictures",
        title: "Similar pictures",
        keywords: &["similar", "like this", "more like this", "near", "copies", "look alike", "duplicates"],
        body: "\
More like this, in a picture's right-click menu or with {key:viewer.like_this} in the viewer, shows the pictures \
that look most like it, the closest first. It uses what Search by look has seen when it can, and otherwise each \
picture's fingerprint, so it works with the switch off too.

To find copies of the same picture, open **Duplicates** in the sidebar: see [duplicates](help:duplicates).",
        place: Some(Place::Galleries),
        show_me: Some("nav-duplicates"),
        tour: None,
    },
    Topic {
        id: "duplicates",
        title: "Duplicates",
        keywords: &["duplicate", "copies", "same picture", "near copy", "keep", "dedupe", "twin"],
        body: "\
**Duplicates** in the sidebar finds near copies: the same picture resized, saved again or kept in two galleries. \
Press **Find duplicates** (its search icon finds again once pairs are listed); **Stop** ends it early. The pairs \
are listed in the strip on the left, each with two small thumbnails and how alike they are; the one picked shows \
large beside it. Click a row, or press \
{key:duplicates.prev} and {key:duplicates.next}, to go from pair to pair. Under each picture are its gallery, size in \
pixels, file size and type, and the bigger one is marked.

The choices are on the toolbar; pointing at one shows its key:

- **Keep left** ({key:duplicates.keep_left}) or **Keep right** ({key:duplicates.keep_right}) sets the other \
aside from the gallery named under it: it waits in [the Trash](help:trash) for 30 days, and {key:edit.undo} brings \
it back. A copy kept in other galleries too stays there.
- **Keep both** ({key:duplicates.keep_both}) keeps the two.
- **Not the same** ({key:duplicates.not_same}) says they are different pictures, so the pair isn't found again. \
Undo on the note takes that back.

A pair you decided keeps its row with a tick and what you chose, and the next undecided pair shows. Undo takes the \
tick away again. Once every pair is decided the screen says so; pick a row to see one again.

**Compare** ({key:duplicates.compare}) opens the pair at full size on a dark stage. **Side by side** shows the \
two next to each other; **Overlay** ({key:compare.mode} switches) lays the right one over the left, scaled to the \
left's size, and says when their sizes differ. In Overlay, **Split** shows the left picture left of a line you drag \
and the right one beyond it; **Fade** shows the right one over the left at the amount its slider sets \
({key:compare.fade_less} and {key:compare.fade_more} step it). Hold {key:compare.blink} to see the other picture \
whole. The wheel zooms and a drag pans both pictures together. The choices on the toolbar work there too; **Back** \
({key:compare.back}) returns to the pair. With thumbnail blur on, each side is blurred until the pointer is over it, \
and the strip shows only blurs.

Only the closest pairs are listed at once; choose, then find again for more. It works without Search by look.",
        place: Some(Place::Duplicates),
        show_me: Some("duplicates-find"),
        tour: None,
    },
    Topic {
        id: "formats",
        title: "What Mezzotint opens",
        keywords: &["format", "formats", "jpeg", "jpeg xl", "jxl", "png", "gif", "webp", "tiff", "bmp", "heic", "avif"],
        body: "\
Mezzotint shows, thumbnails, imports and downloads JPEG, PNG, GIF, WebP, TIFF, BMP and JPEG XL pictures. Animated GIF, \
WebP and PNG play; see [animated pictures](help:animated-pictures). An animated JPEG XL shows its first frame only, \
as a still.

HEIC and AVIF are not supported: reading them needs code outside Mezzotint's own Rust (libheif, dav1d), so they are \
left out for now. Search for a kind with `type:`, for example `type:jxl`.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "tags",
        title: "Tags, notes and covers",
        keywords: &["tag", "tags", "label", "note", "notes", "cover", "organise", "organize", "bulk", "comment"],
        body: "\
In a gallery, **Edit tags…** under its title adds tags or takes them off. Typing suggests the tags you already use: \
Enter takes the one marked, a comma adds what you typed, and Backspace in the empty field takes the last tag off. \
Enter in the empty field is Done, and so is Esc: the tags shown as chips are kept, and only text you were still \
typing is let go. {key:edit.undo} takes the change back.

To tag many at once, pick galleries or pictures and press **Tag…** in the bar, or {key:selection.tag}. A tag only \
some of them have says on how many; taking it off takes it off all of them. In the viewer, {key:viewer.tag} tags \
the picture shown.

With [Search by look](help:search-by-look) on and its model downloaded, the editor for pictures shows a \
**Suggested** row: tags from what is in the picture (or what the picked pictures share), your own tags first. Nothing \
is added until you click one: in the editor a click adds it like a typed tag, written on Done; in the viewer's \
details a click tags the picture at once, and {key:edit.undo} takes it back. The × beside one hides it for that \
picture until Mezzotint closes or locks. A picture not looked at yet says so.

Click a tag on a card, a gallery or in the viewer's details to find everything with it (`tag:beach`). \
{key:edit.undo} takes it back, and with a key tags are encrypted like the rest of the library. See also \
[notes and covers](help:notes-and-covers).",
        place: Some(Place::Gallery),
        show_me: Some("gallery-tags"),
        tour: None,
    },
    Topic {
        id: "notes-and-covers",
        title: "Notes and covers",
        keywords: &["note", "notes", "comment", "cover", "card", "thumbnail", "first picture"],
        body: "\
**Edit note**, under a gallery's title, writes a few lines about it ({key:gallery.edit_note}); leaving the field saves \
it, and its first two lines show there. `note:summer` finds the galleries whose note holds the word.

Right-click a picture and choose **Use as cover** to show it on its gallery's card, or use the same in the \
viewer's menu. {key:edit.undo} takes either back, and with a key notes are encrypted like the rest of the \
library.",
        place: Some(Place::Gallery),
        show_me: Some("gallery-tags"),
        tour: None,
    },
    Topic {
        id: "picture-order",
        title: "Arranging pictures by hand",
        keywords: &["order", "arrange", "drag", "move", "reorder", "sort", "first", "position"],
        body: "\
In a gallery sorted by **Gallery order**, drag a picture to where you want it: a line shows where it will land. \
Pick several first and dragging one of them moves them all, in the order they were. The new order is the \
gallery's own: the viewer and slideshows follow it.

With a search, a drag moves the picture among the ones shown: it lands right before the one you drop it on, and \
every picture the search leaves out (or a hidden one) keeps its place.

Under another sort a drag does nothing; choose **Gallery order** in the sort to arrange by hand. \
{key:edit.undo} puts the order back.",
        place: Some(Place::Gallery),
        show_me: Some("sort-pictures"),
        tour: None,
    },
    Topic {
        id: "collections",
        title: "Collections",
        keywords: &["collection", "collections", "album", "group", "folder", "keep", "together", "sidebar"],
        body: "\
A collection keeps galleries together without moving them: a gallery can be in several. They are listed in the \
sidebar under **Collections**; the + beside it makes a new one. Click one to see its galleries, with the same \
search and sort as **Galleries**.

- Pick galleries and choose **Add to collection…** from the bar's **More** menu or their right-click menu, then a collection or \
**New collection** (or the arrow keys and Enter).
- On a collection, **Remove from collection** takes the picked galleries out of it (not out of the library).
- Right-click a collection in the sidebar to rename or delete it. Deleting a collection leaves its galleries.

{key:edit.undo} takes any of it back. Collections belong to the library: with a key they are encrypted with it.",
        place: Some(Place::Galleries),
        show_me: Some("collection-new"),
        tour: None,
    },
    Topic {
        id: "rename-merge-split",
        title: "Rename, merge and split",
        keywords: &["rename", "title", "merge", "combine", "join", "split", "move", "new gallery", "part"],
        body: "\
Pick a gallery on **Galleries** and choose **Rename…** from its right-click menu or the bar's **More** menu ({key:galleries.rename}) \
to change its title. Its folder keeps its name.

**Merge into…** moves every picture of the picked galleries into another one you choose from a list (type to \
narrow it, arrow keys and Enter to choose): stars, hidden pictures, tags, notes and the addresses they came from go \
along, the pictures come after the gallery's own in their own order, the gallery joins their collections, and the \
emptied galleries go to the Trash. A very long joined note is cut; the whole one stays with the emptied gallery.

In a gallery, pick pictures and choose **Move to new gallery…** to give them a gallery of their own, named as you \
like; the copies they leave behind wait in the Trash. The new gallery joins no collection.

While a download is still writing to a gallery, these wait: they are greyed out in the menu, which says why. \
{key:edit.undo} takes each back \
whole.",
        place: Some(Place::Galleries),
        show_me: Some("select"),
        tour: None,
    },
    Topic {
        id: "ratings-and-labels",
        title: "Ratings and colour labels",
        keywords: &["rating", "rate", "stars", "number keys", "label", "colour", "color", "mark", "best"],
        body: "\
Rate galleries and pictures 1 to 5 stars with the number keys. In a grid the keys act on what is picked, so pick \
first (see [picking many at once](help:selecting)): {key:selection.rate_4} rates the picked ones 4 stars and \
{key:selection.rate_0} takes the rating off. In the viewer the same keys rate the picture shown \
({key:viewer.rate_5}), and so does a click on its stars.

The stars show on a card under its title and on a picture's tile. A picture keeps its rating wherever it is: after \
a merge the same picture has the same stars.

**Set colour label…**, in a gallery's right-click menu or {key:selection.colour_label}, gives the picked galleries one \
of seven colours, or takes it off. The dot shows beside the stars.

Search for them with `rating>=4`, `rating:0` (not rated) or `label:red`, see \
[searching with fields](help:search-syntax), or keep a [smart folder](help:smart-folders) of them. \
{key:edit.undo} takes any of it back, and with a key ratings and labels are encrypted with the library.",
        place: Some(Place::Galleries),
        show_me: Some("tile-rating-0"),
        tour: None,
    },
    Topic {
        id: "tag-groups",
        title: "Tag groups",
        keywords: &["tag", "tags", "group", "colour", "color", "category"],
        body: "\
**Tag groups**, on the **Browsing** page of **Settings**, give tags a colour. **Add group** makes one: click its name to rename it, pick one \
of the seven colours, and its tag button chooses the tags that belong to it. A tag is in one group at most.

Grouped tags show in their group's colour on cards, in a gallery and in the viewer, and come first. Removing a \
group leaves its tags on your galleries. {key:edit.undo} takes any change back.",
        place: Some(Place::Settings),
        show_me: Some("tag-groups"),
        tour: None,
    },
    Topic {
        id: "smart-folders",
        title: "Smart folders",
        keywords: &[
            "smart", "folder", "rules", "automatic", "match", "any", "all", "sidebar", "save", "saved", "search", "keep",
            "bookmark",
        ],
        body: "\
A smart folder fills itself: it shows the galleries its rules match now, so a gallery you rate or label later \
joins it by itself. They are listed in the sidebar under **Smart folders**; the + beside it makes a new one.

**Save**, beside the search on **Galleries**, on **Starred** and in a search across the library, makes one from \
the search: give it a name (it starts as the search itself) and press Enter. One click on it opens it where you \
saved it: a search across the library or on **Starred** opens there, with its search in the box.

- Each rule is a field (a tag, a site, the size, the rating, the colour label, the date added, a note, unseen), \
how to compare and a value. **Add a rule** adds another.
- **Match all** shows the galleries every rule fits, **Match any** those any rule fits.
- **Edit as text** shows the rules as a search (see [searching with fields](help:search-syntax)), to write what \
the rows can't.
- Right-click a smart folder in the sidebar to rename it, edit its rules or delete it; its galleries stay. Or tab \
to it and press {key:smart.rename} to rename it or {key:smart.delete} to delete it.
- You can keep 100 smart folders. One whose search no longer reads opens saying what is wrong.

{key:edit.undo} takes any of it back. With a key smart folders are encrypted with the library, and they show only \
while it is open.",
        place: Some(Place::Galleries),
        show_me: Some("smart-new"),
        tour: None,
    },
    Topic {
        id: "unseen",
        title: "What you've seen",
        keywords: &["unseen", "seen", "new", "opened", "history", "clear", "forget", "not looked"],
        body: "\
Mezzotint remembers which galleries you have opened and which pictures the viewer has shown, so `unseen` finds \
what you haven't looked at yet: on **Galleries** a gallery never opened, in a gallery a picture never shown. \
`-unseen` finds what you have.

It is kept in the library's own folder (encrypted with a key) and never in a backup. What you saw in the last half \
minute is dropped when the library locks or quick-hide covers the window.

In **Settings**, **Clear what I've seen** forgets all of it, after asking, and the places the viewer was left at \
too (see [Where I was](help:where-i-was)); that can't be undone.",
        place: Some(Place::Settings),
        show_me: Some("clear-seen"),
        tour: None,
    },
    Topic {
        id: "statistics",
        title: "Statistics",
        keywords: &["statistics", "stats", "numbers", "size", "disk", "space", "largest", "growth", "sites", "types"],
        body: "\
The **Statistics** page of **Settings** (also Statistics in the palette, {key:app.palette}) shows the library's \
numbers: its galleries and pictures, the room they take on disk, how many pictures are rated and \
how many galleries you haven't opened yet.

Below them: the **Largest galleries** (click one to open it), the **Sites** they came from (click one to see its galleries, \
searched with `site:`), the library's \
**Growth** month by month and its **File types**. Growth counts each picture in the month it was saved here.",
        place: Some(Place::Settings),
        show_me: Some("stats"),
        tour: None,
    },
    Topic {
        id: "rules",
        title: "Rules",
        keywords: &["rule", "rules", "automation", "automatic", "arrive", "arrival", "auto-tag", "when", "trigger"],
        body: "\
**Rules**, in the **More** menu (the … button) on **Galleries** or in the palette ({key:app.palette}), do the \
same thing to every gallery that arrives: add tags, rate it, give it a colour label, add it to a collection, mark \
it as safe, hide it, or run a plugin's action on it. No rule deletes, sets aside or moves anything to the Trash.

**New rule…** opens the editor. **When** says which arrivals it reacts to: a gallery a download or an import \
brings in, a download finishing, a watched folder finding new galleries, or a gallery a plugin made. **Match** is a \
search, written as in the search box ([Search syntax](help:search-syntax)), with all or any of its parts; empty matches every \
gallery. **Preview** counts the galleries it matches now. **Then** is what it does.

Each arrival's rules act as one step: the toast names them and **Undo** ({key:edit.undo}) takes it all back. A \
rule acts on a gallery once a session and never on a hidden one. **Run now** runs a rule over every gallery it \
matches now, as one step too. Turn a rule off with its switch, or **Delete** it (that undoes too).

Rules wait while the window is covered ([Quick hide](help:quick-hide)) or a key change runs, and act once it is \
back; locking the library forgets what was waiting. Rules run only in the window, never from the command line.",
        place: Some(Place::Rules),
        show_me: Some("rules"),
        tour: None,
    },
    #[cfg(feature = "plugins")]
    Topic {
        id: "plugins",
        title: "Plugins",
        keywords: &[
            "plugin", "plugins", "extension", "add-on", "install", "wasm", "permission", "grant", "revoke", "format",
            "decoder", "raw", "psd", "site", "host",
        ],
        body: "\
A plugin adds to Mezzotint: actions on pictures, a way to import galleries or export them, a site it reads for your \
downloads, or a picture format Mezzotint doesn't read. Open \
**Plugins** from the **More** menu (the … button) on **Galleries**, or from the palette ({key:app.palette}).

**Install from file…** picks a plugin file (`.wasm`). Before anything is installed, Mezzotint shows what the plugin \
is and what it asks to do, with nothing ticked: tick only what you want it to have. A plugin file isn't signed, so \
Mezzotint can't tell who made one or whether it was changed: install only plugins you trust.

A plugin runs sealed off from your computer: no files, no network of its own, nothing kept between runs. What it may do is up \
to you, one permission at a time:

- Reading galleries: titles, tags, ratings, notes and picture sizes; never a hidden gallery, a folder name or a path.
- Reading pictures: the pictures it is given or finds.
- Changing the library: tags, ratings, titles, notes, new pictures and imported galleries; never deleting anything. \
Everything one run did undoes in one step ({key:edit.undo}).
- Menus: its actions in the right-click menus and the palette.
- Exporting: files into a folder you pick.
- Reading pages: pages from the sites you tick under **Reach these sites:**, at Mezzotint's own polite pace and \
never with your cookies or logins. Each site is its own tick, and you may grant fewer than it asks for.
- Reading sites: the galleries of the sites it names, for your downloads. Mezzotint fetches every page and picture \
itself, at full size only.
- Reading picture formats: pictures Mezzotint can't read itself, such as camera RAW or Photoshop files, from the \
bytes of each one it shows. The viewer's details say which plugin read a picture, and Import takes those files \
only while the plugin is on.

Click a plugin to see what it asks for: **Grant** gives it one permission and **Revoke** takes it back. Its switch \
turns it off without removing it. **Remove** takes the plugin and its grants away, after asking; your galleries \
stay as they are. A plugin marked Damaged, reinstall changed on disk since it was installed, and never runs. An \
opened plugin also lists each site it may read pages from, with its own Grant or Revoke, the sites it reads for \
downloads (they show in [Sites](help:sites) on Downloads too) and the picture formats it reads. When two plugins \
read the same format, the one installed first reads it and the other says \"also claimed by\".

A plugin's actions appear at the end of the right-click menus on pictures (in a gallery and in the viewer) or \
galleries, and in the palette as its name and the action's; they need its Menus permission. One run over the \
picked pictures undoes in one step. **Import from…** (in place of Import a folder once a plugin imports) and \
**Export to…**, in the **More** menu on **Galleries** and in the palette, list the plugins that import (with Changing the library) and export (with Exporting, Reading \
galleries and Reading pictures).

While a plugin runs, a bar says so with a Stop button, which ends it and keeps nothing it did. A plugin stops by itself, \
keeping nothing, when the library locks, at [quick-hide](help:quick-hide) and the [panic key](help:panic-key), and \
when hidden galleries are hidden again or Safe mode goes on; none starts while the window is covered. A \
[rule](help:rules) can run a plugin's action on each arriving gallery it matches, while that plugin is on.",
        place: Some(Place::Plugins),
        show_me: Some("plugins-install"),
        tour: None,
    },
    #[cfg(not(feature = "plugins"))]
    Topic {
        id: "plugins",
        title: "Plugins",
        keywords: &["plugin", "plugins", "extension", "add-on", "install", "wasm"],
        body: "This build of Mezzotint has no plugins: it was made without the plugin host.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "import-definition",
        title: "Importing a site definition",
        keywords: &["import", "share", "shared", "definition", "toml", "file", "add"],
        body: "\
On **Downloads**, open **Sites** and press **Import a definition…**, then pick a `.toml` file someone shared. Before anything is \
added, Mezzotint shows its id and name, the sites and addresses it reads, what it would replace and any problems. \
Nothing is read from the web.

**Add** saves it in your `sites` folder as a plain file (not while it has problems; replacing a file of yours asks \
first). **Open in editor** lets you look at it or change it first, in the [definition \
editor](help:site-editor). A definition can't carry anything secret: one with headers, passwords, keys or tokens is \
refused, as in a file you write yourself.",
        place: Some(Place::Downloads),
        show_me: Some("sites-import"),
        tour: None,
    },
    Topic {
        id: "source-tags",
        title: "Keeping the tags a site lists",
        keywords: &["tags", "source", "artist", "site", "keep", "save", "labels"],
        body: "\
Some sites list a gallery's tags, and its artist, on the gallery's page. To keep them, open **Sites** on \
**Downloads** and turn on **Save the source's tags** beside the site under **Sites you download from**.

From then on, each download from that site that finishes adds the tags its definition reads to the gallery's \
tags. Tags you have stay first and none is taken off; nothing extra is asked of the site. It is off for every site \
until you turn it on, and only a definition that says where the site lists its tags reads them (see [writing a site \
definition](help:site-editor)).",
        place: Some(Place::Downloads),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "repair",
        title: "Repairing a gallery",
        keywords: &["repair", "missing", "lost", "fix", "failed", "redownload", "gallery", "complete"],
        body: "\
Pick a gallery on **Galleries** and choose **Repair** from its right-click menu (or the [command \
palette](help:palette)). Mezzotint downloads what the gallery is missing from the pages it came from: pictures that \
failed or waited for their full size, and pictures lost on disk (removed by hand, a failed drive). When it starts \
it says how many lost pictures it fetches again. A picture you moved to the Trash stays away, and so does one the Trash let \
go of after 30 days. If you stop a Repair, resuming it (or the night's retry) still fetches its lost pictures.

Repair goes at the site's polite [pace](help:pace), like any download, and its row on Downloads says Repair. It \
isn't offered while a download is writing to the gallery, while the gallery is in the Trash, or for a gallery made \
without a web address.",
        place: Some(Place::Galleries),
        show_me: None,
        tour: None,
    },
    Topic {
        id: "speed-and-hours",
        title: "Download settings",
        keywords: &[
            "speed", "limit", "bandwidth", "slow", "hours", "schedule", "night", "time", "kb", "requests", "rate",
            "minute", "pages", "pictures", "smallest", "small", "size", "resolution", "low", "pixels", "width",
            "height", "long", "side", "galleries", "at once", "pace", "webp", "exif", "camera", "location", "gps",
            "similar", "copies", "video", "disk", "free", "space", "ask", "big", "retry", "retries", "tries", "words",
            "titles", "skip", "only",
        ],
        body: "\
In **Settings**, under **Downloads**, **Speed limit** caps how fast Mezzotint downloads, in KB/s, for every \
download and watched check together; leave it empty for no limit.

**Pages a minute** and **Pictures a minute** cap how many requests Mezzotint makes to each site a minute, pages and \
pictures counted apart (pictures often come from a site's own picture server). Leave them empty for no limit. They \
cover every read, Find its galleries and a Test in the definition editor too, and apply at once to downloads \
already running.

**Download only between** keeps downloads and watched checks to the hours you choose, by your computer's clock. \
Outside them, no download starts its next request (one under way finishes), and each waiting row on Downloads says \
\"Waiting for download hours\". Retries at night wait for the hours too: when the two never meet, Settings says so. \
Find its galleries and a Test in the definition editor still run when you ask.

None of these ever makes Mezzotint faster than a site's [pace](help:pace): each only slows it down.

Under **Smallest picture**, **Long side**, **Width** and **Height** keep small pictures out of every download, \
watched check and retry: pick a common size, or Custom to type any number of pixels. Every size you set must \
hold. Mezzotint stops reading a picture as soon as its first bytes tell its size, so a small one costs only those \
bytes, and nothing of it is saved. On Downloads, the row counts them (\"3 too small\") and its Details lists each \
with its size. Videos are never held back by it.

Under **Pace**, **Galleries at once** sets how many galleries download together, and **From one site at once** how \
many of them may come from one site. Galleries from one site take turns on its one pace, so more at once never asks \
a site faster. **Slow down when a site refuses** makes Mezzotint wait longer between a site's pages, and ask for its \
pictures one at a time, after the site shows a check or refuses a picture; it eases back after many clean pictures.

Under **Saving**, **Convert to WebP** stores each downloaded picture as WebP, smaller on disk (an animated GIF stays \
animated, and JPEG XL is kept as it came). **Remove camera and location data** takes out the EXIF details a camera \
or phone writes into a picture: the camera, the place it was taken (GPS) and the time. **Skip similar pictures** \
leaves out a picture that looks like one already in the library, unless the new one is bigger: then it is kept and \
the smaller one goes to the Trash. **Close copies** catches only near-identical ones, **Similar** the most. \
**Largest video** is the biggest video a download saves; a bigger one isn't saved. **Keep free on the disk** \
stops a download before the disk has less free space than this.

Under **Ask first**, a download with **More pictures than** or **Bigger than** the size you pick waits on \
Downloads for your yes; **Never** asks for none.

Under **Retries**, **Try failed downloads again** tries an unfinished download, or a picture whose full size isn't \
there yet, again by itself: **At night** only between the hours you pick, **Any time**, or **Off**. **Every** is \
the time between two tries, and **At most** how many tries before it stays failed.

Under **Found galleries**, **Skip titles with** and **Only titles with** take words separated by commas. Find its \
galleries and a watched folder leave a gallery unticked when its title has a skip word, or, when you set only \
words, none of them; a watched folder then doesn't download it.",
        place: Some(Place::Settings),
        show_me: Some("speed-limit"),
        tour: None,
    },
    Topic {
        id: "paste-many",
        title: "Pasting many addresses at once",
        keywords: &["paste", "many", "list", "text", "file", "addresses", "links", "bulk", "several"],
        body: "\
Paste several gallery addresses, or any text with addresses in it (an email, a web page's text), into the box on \
**Downloads**. Instead of going in the box, the addresses are listed above it to pick from, once each. Addresses a \
site definition or the page reader recognises as galleries come ticked; the rest wait unticked. Untick what you \
don't want and press **Download**: nothing downloads until then. One address alone stays in the box, as typed.

**Open a list of addresses…**, under **Options** below the box or in the File menu, does the same with a text file, up to 1 MB. At most 1000 addresses are listed at \
once.",
        place: Some(Place::Downloads),
        show_me: Some("open-address-list"),
        tour: None,
    },
    Topic {
        id: "pause-everything",
        title: "Pausing everything",
        keywords: &["pause", "resume", "stop", "hold", "everything", "downloads", "freeze", "metered", "tray"],
        body: "\
**Pause downloads**, the switch at the foot of the sidebar, holds every download, every Find read and every \
watched check at once, and remembers it: a paused library stays paused after a restart or an unlock. The switch \
shows while something downloads, a Find read runs or a site is watched; while paused, the foot says \
**Downloads paused** with **Resume**. The same switch is in the Downloads menu and the tray's menu and, as an \
action, in the command palette ([finding anything](help:palette)).

Downloads under way finish the picture they are on and start no other request, and waiting ones keep their place; \
their rows say \"Paused (everything)\". Reading a gallery with Find stops, keeping what it read, and won't start \
until you resume. A watched check that falls due while paused isn't a failure and doesn't back off: it runs at the \
first minute after you resume. Resuming starts nothing that wasn't already due.

On **Downloads** a banner, \"Everything is paused\", has a Resume button. A site's Test and the definition \
editor's Test still run when you ask: you are watching those.",
        place: Some(Place::Downloads),
        show_me: Some("pause-everything"),
        tour: None,
    },
    Topic {
        id: "tray",
        title: "The tray and menu-bar icon",
        keywords: &["tray", "menu bar", "menu-bar", "icon", "panel", "status", "indicator", "appindicator", "gnome"],
        body: "\
Where your desktop shows a tray (KDE, Xfce, Cinnamon, GNOME with the AppIndicator extension) or a menu bar (a \
Mac), Mezzotint puts an icon there. Its menu has Open Mezzotint, a line saying how many downloads run and wait, \
Pause everything, Quick-hide, Lock for an encrypted library, and Quit.

The icon and its menu show counts only: never a gallery's name, an address or a site. Under quick-hide's cover, and \
while the library is locked or none is open, the counts go and only the few safe rows stay. Nothing pops up or makes \
a sound.

Stock GNOME has no tray; there the icon doesn't show, and closing the window quits Mezzotint, as it always did. \
**Plain tray icon**, in **Settings** under **Desktop**, swaps the icon for a plain dot in a ring. To keep Mezzotint \
running when you close the window, see [running in the background](help:run-in-background).",
        place: Some(Place::Settings),
        show_me: Some("desktop-section"),
        tour: None,
    },
    Topic {
        id: "run-in-background",
        title: "Running in the background",
        keywords: &["background", "tray", "close", "window", "login", "startup", "autostart", "boot", "keep running"],
        body: "\
Under **Desktop** in **Settings**, **Keep running in the tray when the window closes** (on at first, and shown only \
where a tray is: see [the tray](help:tray)) lets downloads and watched checks go on after you close the window. \
Open from the tray, or start Mezzotint again, brings the window back where you left it (a picture you were \
viewing, or the definition editor, comes back as Galleries). Revealed [hidden galleries](help:hidden-galleries) \
are hidden again when the window closes.

A closed window lets go of everything it drew. The library, the downloads and the auto-lock timer stay: an idle \
encrypted library still locks (see [locking by itself](help:auto-lock)), and a lock stops the downloads. Nothing \
new starts without you: addresses that arrive wait for a click in the window.

**Start at login** (Linux and macOS, off at first) starts Mezzotint with no window, in the tray, when you log in. \
It writes one small file in your own folders and turns off by removing it. A library that needs a typed key \
waits for you to open the window.",
        place: Some(Place::Settings),
        show_me: Some("desktop-section"),
        tour: None,
    },
    Topic {
        id: "command-line",
        title: "The command line",
        keywords: &["command", "line", "cli", "terminal", "script", "json", "mezzotint-cli", "automate", "shell"],
        body: "\
Mezzotint's `mezzotint-cli` program lists, searches, tags, exports and downloads from a terminal or a script, with \
JSON out. It uses the same search syntax as the search box ([search syntax](help:search-syntax)) and the same \
library as the window. While the window has the library open, the commands that only read (and `export`) work \
beside it; one that changes the library (`tag`, a download run there) refuses.

`mezzotint-cli download` beside a running Mezzotint hands its addresses to the window, where they wait for a click \
on **Downloads** like any address that arrives. An encrypted library's key is read from standard input with \
`--key-stdin`, never from an argument. The commands and their output are in `docs/cli.md`, in the project's \
files.",
        place: None,
        show_me: None,
        tour: None,
    },
    Topic {
        id: "dock-progress",
        title: "Download progress on the Dock",
        keywords: &["dock", "taskbar", "badge", "progress", "percent", "launcher", "plank", "kde", "icon"],
        body: "\
While downloads run, Mezzotint's icon in the Dock (a Mac) or the launcher or taskbar shows the overall progress: \
a percentage of the pictures done over the pictures known, across running and waiting downloads. It shows nothing \
when nothing downloads, while everything is paused, while the library is locked and under quick-hide's cover. It \
carries no names.

On a Mac it is a badge, such as 42%. On Linux it shows where the launcher reads the Unity launcher protocol: KDE \
Plasma, GNOME with Dash to Dock, Plank. Stock GNOME ignores it, and then nothing shows.",
        place: None,
        show_me: None,
        tour: None,
    },
];

/// The `search-syntax` topic's table, one row per field of the search's own table (`query::FIELDS`), so the two
/// can't drift.
#[must_use]
pub fn syntax_table() -> String {
    let mut out = String::from("| Field | Write it | Example | Shows |\n| --- | --- | --- | --- |\n");
    for f in mezzotint_core::query::FIELDS {
        let name = if f.name.is_empty() { "words" } else { f.name };
        let _ = writeln!(out, "| {name} | `{}` | `{}` | {} |", f.forms, f.example, f.meaning);
    }
    out
}

#[must_use]
pub fn topic(id: &str) -> Option<&'static Topic> {
    TOPICS.iter().find(|t| t.id == id)
}

/// Lower case without accents, for matching typed words.
// ponytail: Latin-1 and Latin Extended-A only, no ligatures (ß, æ); a Unicode decomposition if help is translated
#[must_use]
pub fn fold(s: &str) -> String {
    const FOLD: &[(&str, char)] = &[
        ("àáâãäåāăą", 'a'),
        ("çćĉċč", 'c'),
        ("ďđ", 'd'),
        ("èéêëēĕėęě", 'e'),
        ("ĝğġģ", 'g'),
        ("ĥħ", 'h'),
        ("ìíîïĩīĭįı", 'i'),
        ("ĵ", 'j'),
        ("ķ", 'k'),
        ("ĺļľŀł", 'l'),
        ("ñńņňŉ", 'n'),
        ("òóôõöøōŏő", 'o'),
        ("ŕŗř", 'r'),
        ("śŝşš", 's'),
        ("ţťŧ", 't'),
        ("ùúûüũūŭůűų", 'u'),
        ("ŵ", 'w'),
        ("ýÿŷ", 'y'),
        ("źżž", 'z'),
    ];
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| FOLD.iter().find(|(from, _)| from.contains(c)).map_or(c, |&(_, to)| to))
        .collect()
}

/// Topics holding every word of `query` (any case, any accent), title hits first, then keywords, then the body;
/// ties stay in table order. An empty query lists every topic.
#[must_use]
pub fn search(query: &str) -> Vec<&'static Topic> {
    let words: Vec<String> = fold(query).split_whitespace().map(String::from).collect();
    let mut hits: Vec<(usize, &'static Topic)> = TOPICS
        .iter()
        .filter_map(|t| {
            let fields = [fold(t.title), fold(&t.keywords.join(" ")), fold(t.body)];
            // each word's best field (0 title, 1 keywords, 2 body); every word must be somewhere
            let ranks: Option<Vec<usize>> = words
                .iter()
                .map(|w| fields.iter().position(|f| f.contains(w.as_str())))
                .collect();
            ranks.map(|r| (r.into_iter().max().unwrap_or(0), t))
        })
        .collect();
    hits.sort_by_key(|&(rank, _)| rank);
    hits.into_iter().map(|(_, t)| t).collect()
}

/// The `**…**` spans: the labels a topic names on screen. Unbalanced markers give none, so a typo can't hide one.
#[must_use]
pub fn labels(body: &str) -> Vec<&str> {
    let parts: Vec<&str> = body.split("**").collect();
    if parts.len().is_multiple_of(2) {
        return Vec::new();
    }
    parts.into_iter().skip(1).step_by(2).collect()
}

/// Every Markdown link target, `[text](target)`.
fn targets(body: &str) -> Vec<&str> {
    body.split("](")
        .skip(1)
        .filter_map(|rest| rest.split_once(')').map(|(target, _)| target))
        .collect()
}

/// The topics a body links to (`help:` targets).
#[must_use]
pub fn links(body: &str) -> Vec<&str> {
    targets(body)
        .into_iter()
        .filter_map(|t| t.strip_prefix("help:"))
        .collect()
}

/// One date's changes.
#[derive(Debug)]
pub struct WhatsNew {
    /// "2026-12-03"
    pub date: &'static str,
    pub lines: &'static [&'static str],
}

/// Newest first, one entry per date, in plain words. Keyed by date, not version: the version is picked at release.
pub static WHATS_NEW: &[WhatsNew] = &[
    WhatsNew {
        date: "2026-12-10",
        lines: &[
            "History, on the Downloads toolbar, lists every address you downloaded, found galleries on or \
watched, newest first, with how it went, even after its gallery is gone. Search it, pick a kind or an outcome, \
download or find an address again, or clear it all or one site's.",
            "Log, beside History, shows what each download and Find read did, a step at a time: what was asked \
for, how the site answered and what it waited for. Show log on a download shows its steps alone, and Copy for a bug \
report copies them with every address replaced.",
            "Settings › Downloads has more to set: how many galleries download at once and from one site, slowing \
down when a site refuses, saving as WebP, removing camera and location data, skipping similar pictures, the largest \
video, the room kept free on the disk, when to ask before a big download, the automatic retries, and the title words \
Find ticks galleries by.",
        ],
    },
    WhatsNew {
        date: "2026-12-09",
        lines: &[
            "Find galleries reads several favourites folders or organizers at once: a row for each, their galleries \
in one list to tick, and one Download, a gallery two folders share downloading once.",
            "Downloads says what needs you in a strip at the top, in counts: sites that asked for a check, downloads \
that found no pictures, failed pictures, a full disk. The sidebar's Downloads row counts them in a small badge.",
            "Retry all, on Downloads and in the command palette, tries every failed download and picture again; \
downloads waiting on their site's check are left.",
            "Finding a folder's galleries no longer stops at a check when the site offers more pages than the \
folder has: empty pages at the end are the folder's end.",
            "A new folder or organizer address always shows its own galleries, never those of another one read \
before that differs only by a name or a setting in its address.",
            "A library made by an earlier version of Mezzotint doesn't open in this one: export what you want to keep \
with the earlier version first, then add it to a new library.",
            "Settings › Downloads has Smallest picture: a long side, width or height in pixels, a common size or \
any number. Smaller pictures aren't downloaded, and Mezzotint stops reading one as soon as it knows its size.",
            "Download settings and site sign-ins now come only from Mezzotint's own settings: files other programs \
left in the library folder are no longer read.",
            "Settings › Sign-ins lists the sites Mezzotint uses your sign-in for, each with how many cookies it holds \
and when they expire. Import cookies.txt… brings a sign-in in from your browser, and Forget takes one out.",
            "Upscale…, in a picture's menu, adds a copy twice or four times as big, its detail filled in by a model; the \
original stays. It needs a small upscale model, downloaded from Settings › Search by look.",
            "Blur faces, in a picture's menu, adds a copy with every face blurred past recognition; the original stays. \
It needs a small face model, downloaded from Settings › Search by look.",
            "Ken Burns moves toward what stands out in each picture, a face, bright colour or fine detail, instead of one \
of its corners.",
            "Settings › Backup can write a rebuild file each day: a small sealed list of where every gallery came \
from, kept in a folder your sync program uploads. Open rebuild file… in the File menu downloads a library again \
from one, and so does Rebuild from a file… on the first start.",
            "Duplicates lists every pair in a strip on the left: click one, or use the up and down arrows, to go from \
pair to pair. The choices moved to the toolbar, each picture's details sit under it clear of the notes, and a pair you \
decided keeps its row with a tick until you undo it.",
            "Saved searches are smart folders now: Save beside a search makes a smart folder in the sidebar, \
opening where you saved it.",
            "Statistics moved to Settings, as its own page: open it there or from the palette. Galleries' More \
menu no longer lists it.",
            "Plugins no longer shows a Directory tab: the plugin directory isn't open yet, and the tab only said so. \
It comes back when the directory opens.",
            "Surprise mix is gone: Surprise me opens a gallery picked for you, and Play plays it.",
            "Same colour and Similar colour are one action, Find this colour: pictures mostly the colour you picked or \
one close to it, with the colour itself first.",
            "Settings, Downloads has Pages a minute and Pictures a minute: how many requests Mezzotint makes to \
each site a minute, pages and pictures apart. Both are off until you set them.",
            "Start over shows the words to type in bold, and the field's hint now reads delete everything when \
the galleries are ticked too.",
            "Move to Trash works on a selection that includes a gallery still downloading: the rest go, that one \
stays, and the message says so.",
            "In the viewer, a click on the picture hides the top bar and the filmstrip, and another click brings them \
back. They also fade by themselves now when you stop moving the pointer: Settings, Viewer, Filmstrip and bars has Stay \
if you liked them always there.",
            "Rename…, Merge into… and Move to new gallery… are greyed out while a download is writing to the \
gallery, and the menu says why, instead of doing nothing.",
            "Galleries' More menu lists Import once: Import a folder, or Import from… when a plugin that imports \
is installed.",
            "Settings, Security no longer shows Lock after and Lock when the computer sleeps for a library that \
isn't encrypted, where they did nothing.",
            "The slideshow's orders are gallery order and Shuffle: Largest file first and Highest resolution first \
are gone, and O with them (S still shuffles). A show saved in one of them plays in gallery order.",
            "The slideshow's fastest speed is 250 ms a picture: the faster ones flashed by too quickly to see. A \
show saved faster plays at 250 ms.",
            "Settings, Appearance no longer has Titles and numbers: titles and counts use the Font you chose.",
            "Filmstrip and bars has two choices, Fade when idle and Stay: See-through is gone, and a viewer set to it \
fades.",
            "In Find its galleries, a click anywhere on a gallery's row ticks or unticks it, not only on the box.",
            "Mezzotint is open source, under the GPL. Settings › About can check GitHub for a newer version once a \
day: turn on Check for updates (it starts off).",
            "An empty library offers Add sample pictures: 92 public-domain artworks to try Mezzotint on.",
            "Mezzotint comes as an AppImage for Linux and a Homebrew cask for macOS, and Settings › About knows a \
cask install: update it with brew upgrade.",
            "The Trash can be emptied without waiting 30 days: Delete now… on a row, or Empty the Trash… for \
everything, deletes for good after asking.",
            "Tick several rows in the Trash to restore them together, or delete them for good with Delete now….",
            "Key needed has a way out: Open another folder… opens a different library, and Lost the key? says where \
the key might still be and, if it is gone for good, deletes the library so you can start afresh.",
            "Encrypting a library asks for a passphrase; the long key becomes a recovery key you can save or skip.",
            "Setting aside many pictures at once, such as everything on Starred, is much faster, and so is Undo.",
            "The welcome has one main button, Take the tour. Import pictures… is on the empty Galleries screen \
under it, and in the sidebar.",
            "The Export dialog lists many galleries in a scrolling list, so Close stays on screen, and Esc closes it \
over Help too.",
            "Grids on a high-resolution screen keep smaller thumbnails where the larger ones wouldn't show, so they \
use less memory.",
            "Catppuccin, Gruvbox and One Dark Pro come with Mezzotint: pick one from Settings, Appearance, Theme.",
            "Fold the sidebar away, with the button at its top, the View menu or the palette, and the screen takes \
the whole window. It stays folded until the button at the left of the toolbar brings it back.",
            "The viewer's filmstrip and top bar can fade when you stop moving the pointer, or stay see-through: \
Settings, Viewer, Filmstrip and bars.",
            "Point at the side of a picture in the viewer and an arrow shows to go to the next or previous one. \
It isn't drawn where there is nowhere to go.",
            "Next and previous can carry on round from the last picture to the first: Settings, Viewer, At the last \
picture. It stops there unless you choose it. With the bars hidden, the note saying so shows over the picture.",
            "A new library says it isn't encrypted, and an empty Galleries offers Encrypt this library… while there is \
little to convert. Encrypting a brand-new library works, and the key's confirmation takes the whole key as well \
as its last 6 characters. On Settings, Security, the Passphrase row's button is Encrypt with a passphrase….",
            "Settings' Theme and Text size choices show where the keyboard is, and a screen reader names the \
command palette's search field.",
            "Help's Encryption page says more plainly what encryption doesn't hide, and how files are sealed.",
            "A first start asks plainly whether to start a new library or open one you have, and Start a new library \
makes the folder it suggests. Key needed leads with its field, the welcome is one sentence, and notes such as Undo \
float at the foot of the window instead of pushing the screen down.",
            "Lock now, in the Mezzotint menu and the palette, locks an encrypted library at once. Security has a \
Passphrase row on a plain library too, and says plainly that locking needs an encrypted library.",
            "A search that doesn't read names the term that is wrong. Import says what Copy and Move do before you \
pick, Find puts a skip word's reason under the gallery's title, and Customise folds each More menu's list away.",
            "Text fields have clearer edges, ringed in a stronger shade of your accent when they have the keyboard, \
toolbar titles stay readable when zoomed, keys in text are drawn as keys \
(the backtick is named), and Import is in the sidebar under Get.",
            "A download with failed pictures now says why, and Details lists them.",
            "Start over, at the end of Settings › About, makes Mezzotint forget this library and itself, then opens \
as on a first start. Your pictures stay unless you ask for them to go too.",
            "On Linux the Menu button at the foot of the sidebar, or its key, holds every command a Mac has in its \
menu bar.",
            "Tours: the welcome, Help and the palette can walk you through the first look, downloading, privacy and \
organising, one control at a time.",
            "Settings › Appearance imports Zed theme files too.",
            "The Privacy menu at the foot of the sidebar is drawn over the screen beside it, no longer under it.",
            "Key needed's button reads Open, a collection or smart folder opens whole whatever Galleries was \
searching for, Duplicates' compare view shows both pictures at once, a tour dims the window around its card, and \
Start over keeps to this library's own folders in a shared thumbnails folder.",
            "Settings has an About page: the version, licences and a Copy details button for bug reports.",
            "The menu entry has a new name: run mezzotint --install-desktop again and it replaces the old one. From \
an AppImage the entry points at the AppImage.",
            "A search field missing its value now shows an example in plain words: Width needs a number, for example w>=2000.",
            "Esc in the tag editor keeps the tags it shows as chips. The palette with nothing typed no longer \
starts on Quit. Quick-hide's cover names the key that lifts it, the Locked card says why it locked, and Enter in its \
key field unlocks. Hide from a gallery's right-click menu no longer leaves the grid selecting.",
            "Some labels read more plainly. A command that asks something first ends in …: Tag…, Export…, \
Rename…, New rule…, New smart folder…, Edit rules…, Move to new gallery… and Import a definition…. Note under a \
gallery's title is now Edit note, Edit tags is Edit tags…, and Colour label… is Set colour label….",
            "Rules, Plugins, Import from… and Export to… in the More menu on Galleries open again: they were greyed \
out, and Esc closes their chooser. Switch library… is in that menu too, so it is two clicks away on every system, \
not only in a Mac's menu bar.",
            "Fixes: Undo right after Not the same takes back that mark, not the change before it. Esc closes the \
Export dialog, and cancelling it keeps the galleries you picked, as Tag… does. After Clear what I've seen asks, \
Esc goes back to leaving what it left before. New collection opens the Collections section when it is folded, so you see the name you type. While a dialog, a chooser or the \
palette is open, keys such as Go to Starred or Help wait for it to close instead of changing the screen behind it.",
            "More fixes: merging the gallery you are looking at into another goes back to Galleries. A star on a \
picture both merged galleries hold is kept. Undo brings a gallery back from the Trash even after its restore was \
undone and redone. Setting the same tags or title again no longer adds an Undo step that does nothing.",
            "Easier to read: an off switch in the Light theme has a darker track, and the letters a search \
matched in a list stand out more in both themes.",
            "For the keyboard and screen readers: the search under the sidebar is a Tab stop, every choice of a \
setting and every picker is named, gallery cards and picture tiles are named buttons, and Import from and Export \
to's rows are reached with Tab.",
            "When the disk fills, a drive fails or a folder is read-only, the message says so in plain words, not \
in the system's own codes, and a picture that won't open says it is damaged. An import that fails part-way no \
longer leaves loose pictures in a gallery without its list.",
            "Plugins can read sites for your downloads and picture formats Mezzotint doesn't read. A plugin's sites \
show under Sites on Downloads with an on/off switch, and the viewer's details say which plugin read a picture.",
            "A plugin that reads pages asks for each site on its own: tick the ones it may reach when you install it, \
and revoke any later from the Plugins screen.",
            "Rules (Galleries › More, or the palette) tag, rate, label, file or hide galleries as they arrive, \
or run a plugin's action on them. Each arrival's rules undo in one step, and Run now applies a rule to the galleries \
already here.",
            "Plugins has a Directory tab for the Mezzotint plugin directory. It isn't open yet; once it is, the list \
is fetched only when you ask, and every plugin is checked against it before it installs.",
            "Zoom the whole window in and out from the keyboard, the View menu or the palette, from 50% to 200%; \
Settings › Appearance shows the zoom and resets it.",
            "Compare near-copies side by side, or one over the other with a split you drag or a fade.",
            "The details panel shows the camera, exposure and date a picture carries, the prompt and seed of an \
AI-made picture, a histogram and the aspect ratio. Location shows only when you ask.",
            "With Search by look on, the tag editor and the details panel suggest tags from what's in the picture, \
your own tags first. Nothing is added until you click one.",
            "JPEG XL pictures open, thumbnail, import and download.",
            "Plugins: install one from a file on the new Plugins screen (Galleries › More, or the palette). It shows \
what the plugin asks to do with nothing ticked, and warns that plugins aren't signed; grant or revoke each \
permission, turn a plugin off, or remove it.",
            "A plugin's actions appear in the right-click menus and the palette once you grant it Menus, and Import \
from… and Export to… (Galleries › More, the File menu or the palette) list its importers and exporters beside A \
folder…. Each run undoes in one step.",
            "A running plugin shows a bar with Stop, and stops by itself, keeping nothing, at a lock, quick-hide and the \
panic key.",
            "On a Mac, Mezzotint has a menu bar: every command in File, Edit, View, Go, Picture, Downloads and Help, with \
its keys, and the switches show a checkmark when on.",
            "Switch library… (File menu or the command palette) opens another library folder without quitting.",
            "Thumbnails are made several times faster.",
            "Settings is in pages, listed on its left, and Search settings finds a setting by its name. It opens on \
the page you left.",
            "Choosing toolbar buttons: drag a button by its handle, or use the ⋯ beside it.",
            "The sidebar's privacy controls are together under one Privacy button at its foot: blur, quick-hide, \
screen sharing on a Mac, Safe mode and revealing hidden galleries, each with its keys.",
            "While Safe mode is on, a Safe mode chip at the foot of the sidebar says so.",
            "Pause everything is now Pause downloads, and shows in the sidebar only while something downloads, a \
Find read runs or a site is watched; while paused it says Downloads paused, with Resume.",
            "The sidebar's rows are grouped under Library, Get and Tidy.",
            "Empty Collections and Smart folders say what they are for; click the line to make the first one.",
            "Search commands, at the foot of the sidebar, opens the command palette and shows its key.",
            "Moving things to the Trash, tagging, rating, labelling, renaming, merging and hiding say what they did \
(counts, never names) with an Undo button.",
            "Already have pictures? Import pictures… on an empty Galleries screen brings them in.",
            "The welcome shows the quick-hide key as a key, not a stray mark in the sentence.",
            "The viewer has the whole window: the sidebar folds away while it shows ({key:viewer.sidebar} brings it \
back), and Play, the speed and loop sit together in one slideshow button.",
            "A search value a field can't take says what it takes, with an example, such as w>=2000.",
            "The Locked screen asks Forgot your passphrase? and answers it; the empty Trash and Duplicates screens say \
what fills them.",
            "A site on Statistics shows its galleries, and what Verify the library found shows on Galleries until you \
review it.",
            "A finished download is named after its gallery, not its folder, and Open on its row shows the gallery.",
            "Downloads lists them under Recent, with pills for All, Active, Failed and Done, and Clear finished takes \
finished ones off the list (their galleries stay).",
            "Watch on a download's row is a bell now, so it isn't mistaken for the eye that hides the window.",
            "Find its galleries shows only for an address that can be read as a list, and the box's rarer choices are \
under Options.",
            "In the Find panel, Forget moves behind the ⋯ button, and a gallery skipped for a word in its title says it \
was your skip word.",
            "While picking, the top of the screen says how many are picked, and the bar names its three most used \
actions (Play or Star, Tag, Move to Trash); the rest are under More.",
            "Right-click menus are grouped, and show Hide or Unhide, Mark as safe or Unmark as safe, whichever applies.",
            "Set aside is now called Move to Trash, as the Trash it moves things to.",
            "Pause everything, the switch at the foot of the sidebar, holds every download, Find read and watched \
check until you resume, and remembers it.",
            "Closing the window can keep Mezzotint running in the tray, so downloads go on; Settings › Desktop turns it \
off, and Start at login starts Mezzotint with no window.",
            "A tray and menu-bar icon shows what is downloading (counts only) with Open, Pause everything, Quick-hide, \
Lock and Quit.",
            "The Dock or launcher icon shows the overall download progress as a percentage.",
            "mezzotint-cli lists, searches, tags, exports and downloads from a terminal or a script, with JSON out.",
            "The panic key turns Pause everything on too, and closing the window hides revealed galleries again.",
            "Import a theme, or export the look you have, from Settings. Pick any accent colour, not only the ten, and \
a second typeface for titles and numbers.",
            "Change any key: Change keys… in Settings lists every action. A key already in use is shown, and each key \
or all of them can be reset.",
            "Choose the buttons on the Galleries bar and the viewer's, shape the sidebar (order, hide, fold, width), \
and pick the screen Mezzotint opens on.",
            "Pictures can sit in squares, in their own shape or in justified rows. The View button beside the sort \
picks one, and each gallery remembers its own size, layout and sort.",
            "Export gallery… moved into a gallery's More menu, to leave the bar room for View. With Downloads hidden \
from the sidebar, a small Downloads button with a count shows at its foot while something downloads.",
            "Hide a gallery from every screen with Hide in its right-click menu; {key:library.reveal_hidden} reveals \
the hidden galleries until you hide them again.",
            "Safe mode, at the foot of the sidebar, shows only the galleries you marked safe.",
            "The panic key, {key:app.panic}, covers the window, stops downloads, locks an encrypted library and \
minimises the window, all at once.",
            "Lock when the screen locks, in Settings, locks the library with the computer's screen on Linux desktops \
that say so.",
            "Copy picture ({key:viewer.copy} in the viewer) puts a picture on the clipboard; from an encrypted library \
it leaves again after a minute.",
            "On a Mac, Hide from screen sharing, in Settings, keeps the window out of most screen shares and recordings.",
            "GIFs, animated WebP and animated PNG play in the viewer: {key:viewer.anim_toggle} pauses them and \
{key:viewer.anim_prev} and {key:viewer.anim_next} step a frame.",
            "Turn a picture with {key:viewer.rotate_cw} or {key:viewer.rotate_ccw} and mirror it with \
{key:viewer.flip}, only on screen: the file is never changed.",
            "{key:viewer.next_mode} reads a gallery as a two-page spread or a long vertical strip, with Right to left \
and Cover alone for books.",
            "Swipe, pinch and the mouse's side buttons work in the viewer, and Settings picks what the wheel and a \
double-click do.",
            "Ken Burns, a new slideshow transition, moves each picture slowly while it is shown.",
            "Open a gallery again and it scrolls to the picture you left; Continue where I was opens the viewer there, \
and Surprise me and Surprise mix pick galleries for you.",
        ],
    },
    WhatsNew {
        date: "2026-12-08",
        lines: &[
            "Write and test a site definition in Mezzotint: New definition under Sites opens the editor, and Test \
reads a pasted address to show what the definition finds. Import… adds one someone shared, after showing what it \
reads.",
            "Sites you download from shows which sites work, and in plain words why the others don't.",
            "Repair, in a gallery's menu, downloads what the gallery is missing: pictures that failed or were lost \
on disk, never ones in the Trash.",
            "Keep the tags a site lists: turn on Save the source's tags for that site.",
            "Settings › Downloads caps the download speed and keeps downloads to the hours you choose.",
            "Paste a block of text into the Downloads box, or open a list of addresses, to pick its galleries \
from a list.",
        ],
    },
    WhatsNew {
        date: "2026-12-07",
        lines: &[
            "Rate galleries and pictures 1 to 5 stars with the number keys, and give a gallery a colour label with \
{key:selection.colour_label}.",
            "Tag groups, in Settings, give tags a colour.",
            "Smart folders in the sidebar fill themselves from rules: a rating, a label, a tag, what you haven't \
opened yet.",
            "Search for rating>=4, label:red, unseen or has:note. Clear what I've seen, in Settings, forgets what you \
opened.",
            "Statistics, in the More menu on Galleries, shows the library's numbers and how it grew.",
        ],
    },
    WhatsNew {
        date: "2026-12-06",
        lines: &[
            "Drag pictures into your own order in a gallery sorted by Gallery order.",
            "Collections in the sidebar keep galleries together: pick some and choose Add to collection….",
            "Rename a gallery ({key:galleries.rename}), merge galleries into one, or move picked pictures to a new \
gallery. Each undoes with {key:edit.undo}.",
        ],
    },
    WhatsNew {
        date: "2026-12-05",
        lines: &[
            "Tag a gallery with Edit tags under its title, or many galleries or pictures at once: pick them and \
press Tag, or {key:selection.tag}. Typing suggests the tags you already use.",
            "Click a tag to find everything that has it.",
            "Write a note about a gallery ({key:gallery.edit_note}), and show any picture on its card with Use as \
cover.",
        ],
    },
    WhatsNew {
        date: "2026-12-04",
        lines: &[
            "Unlock an encrypted library with a passphrase you can remember, set in Settings.",
            "Change the library's key, or encrypt a library that isn't yet: Mezzotint can stop and carry on later.",
            "Verify the library checks every file for damage.",
            "Back up to another drive and bring galleries back from it, in Settings.",
            "Import a folder of pictures as galleries, and export a gallery as a folder, a ZIP or a CBZ.",
        ],
    },
    WhatsNew {
        date: "2026-12-03",
        lines: &[
            "Search by look, in Settings: find pictures by a colour, by plain words or by a picture dropped on the \
search box. It all runs on this computer.",
            "More like this, in a picture's menu or with {key:viewer.like_this} in the viewer, shows pictures that look \
like it.",
            "Duplicates, in the sidebar, shows near copies side by side to keep the better one; the other waits in the \
Trash.",
        ],
    },
    WhatsNew {
        date: "2026-12-02",
        lines: &[
            "Search boxes understand fields: `site:example.org -starred w>2000 shape:portrait`. Help lists every \
field.",
            "Words match tags in any case: `sunset` finds a gallery tagged Sunset.",
            "Show pictures, in the More menu (the … button) on Galleries, shows every picture a search matches across \
the library. Play all moved there too.",
            "The filter bar (the funnel beside the search) writes shape, type, size, width, date and site with a few \
clicks. Starred only moved there.",
            "Save a search to keep it in the sidebar, one click from running again; rename or delete it there, from \
its right-click menu or the keyboard.",
        ],
    },
    WhatsNew {
        date: "2026-12-01",
        lines: &[
            "Pick many galleries or pictures at once, then play, star, move to the Trash or open them from a bar or a \
right-click menu.",
            "{key:edit.undo} takes back what you starred, moved to the Trash or restored; {key:edit.redo} makes it again.",
            "The Trash ({key:app.go_trash}) lists what you moved there, to restore within 30 days.",
            "Press {key:app.palette} to find any action, help topic, setting or gallery by typing.",
            "Open the web page a gallery or picture came from.",
        ],
    },
    WhatsNew {
        date: "2026-11-30",
        lines: &[
            "Help: press {key:app.help}, or the ? in the sidebar, for how to use Mezzotint and where everything is. Search it \
by any word.",
            "Show me, on a Help page, goes to the screen and points at the control it talks about.",
            "Press {key:app.keys} for every key. Buttons show their key when you point at them.",
            "{key:app.go_galleries}, {key:app.go_starred} and {key:app.go_downloads} go to Galleries, Starred and \
Downloads; {key:app.settings} opens Settings.",
            "A short welcome the first time a library opens, and a note like this one after an update.",
        ],
    },
    WhatsNew {
        date: "2026-11-29",
        lines: &[
            "Mezzotint reads many more sites: WordPress, Lychee and Piwigo galleries.",
            "Sites, on the Downloads screen, lists them, and you can add your own and test them.",
            "Watch a gallery or a favourites folder, and Mezzotint checks it for new pictures.",
            "An encrypted library can lock itself when you step away.",
        ],
    },
];

/// The entry to show once after an update: the newest, when it is newer than `seen`. Nothing on the first run
/// (`seen` is `None`: the welcome shows instead), nothing for a malformed `seen`, and nothing after a downgrade.
#[must_use]
pub fn unseen(seen: Option<&str>) -> Option<&'static WhatsNew> {
    let seen: jiff::civil::Date = seen?.parse().ok()?;
    let newest = WHATS_NEW.first()?;
    (newest.date.parse::<jiff::civil::Date>().ok()? > seen).then_some(newest)
}

#[cfg(test)]
mod tests {
    use super::{TOPICS, WHATS_NEW, labels, links, search, targets, topic, unseen};
    use proptest::prelude::{ProptestConfig, any, proptest};

    fn ids(found: &[&super::Topic]) -> Vec<&'static str> {
        found.iter().map(|t| t.id).collect()
    }

    #[test]
    fn topic_ids_unique() {
        for (i, t) in TOPICS.iter().enumerate() {
            assert!(TOPICS[..i].iter().all(|o| o.id != t.id), "{} twice", t.id);
            assert_eq!(topic(t.id).map(|f| f.id), Some(t.id));
        }
        assert!(topic("nope").is_none());
    }

    #[test]
    fn topic_ids_shape() {
        let shape = regex::Regex::new("^[a-z-]+$").unwrap();
        for t in TOPICS {
            assert!(shape.is_match(t.id), "{}", t.id);
        }
        // the ids the plan fixed are all there
        for id in [
            "getting-started",
            "galleries",
            "viewer",
            "slideshow",
            "starring",
            "downloading",
            "send-to-mezzotint",
            "find-galleries",
            "watching",
            "sites",
            "pace",
            "archive",
            "quick-hide",
            "blur",
            "auto-lock",
            "encryption",
            "appearance",
            "library-folder",
            "keys",
            "whats-new",
            "selecting",
            "undo",
            "trash",
            "palette",
            "source-page",
            "pause-everything",
            "tray",
            "run-in-background",
            "command-line",
            "dock-progress",
        ] {
            assert!(topic(id).is_some(), "{id}");
        }
    }

    #[test]
    fn help_links_resolve() {
        for t in TOPICS {
            for id in links(t.body) {
                assert!(topic(id).is_some(), "{} links to {id}", t.id);
            }
        }
    }

    #[test]
    fn no_outside_links() {
        for t in TOPICS {
            assert!(!t.body.contains("http") && !t.body.contains("www."), "{}", t.id);
            for target in targets(t.body) {
                assert!(target.starts_with("help:"), "{} links to {target}", t.id);
            }
        }
    }

    #[test]
    fn search_table() {
        let lock = ids(&search("lock"));
        let at = |id| lock.iter().position(|i| *i == id).unwrap();
        assert!(at("auto-lock") < at("encryption"), "{lock:?}");
        assert_eq!(search("DELETED before").first().map(|t| t.id), Some("archive"));
        assert_eq!(search("délétéd").first().map(|t| t.id), Some("archive"), "accents fold");
        assert!(ids(&search("lock")).contains(&"encryption"));
        assert!(
            !ids(&search("lock sites")).contains(&"auto-lock"),
            "both words must match"
        );
        assert_eq!(
            ids(&search("  ")),
            ids(&TOPICS.iter().collect::<Vec<_>>()),
            "empty: all, in order"
        );
        assert!(search("zzqxv").is_empty());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn search_never_panics(q in any::<String>()) {
            let _ = search(&q);
        }
    }

    #[test]
    fn labels_and_links_parse() {
        let body = "Press **Download**, see [pace](help:pace) and **Sites**.";
        assert_eq!(labels(body), ["Download", "Sites"]);
        assert_eq!(links(body), ["pace"]);
        assert!(labels("a **b** c **d").is_empty(), "unbalanced");
        assert_eq!(links("[x](https://example.org)"), [] as [&str; 0]);
        for t in TOPICS {
            assert!(
                !labels(t.body).is_empty() || !t.body.contains("**"),
                "{} is balanced",
                t.id
            );
        }
    }

    #[test]
    fn unseen_table() {
        let newest = WHATS_NEW[0].date;
        assert!(unseen(None).is_none(), "first run");
        assert!(unseen(Some(newest)).is_none(), "seen it");
        assert_eq!(unseen(Some("2000-01-01")).map(|w| w.date), Some(newest));
        assert_eq!(unseen(Some(WHATS_NEW[1].date)).map(|w| w.date), Some(newest));
        assert!(unseen(Some("2999-01-01")).is_none(), "a downgrade");
        for bad in ["", "yesterday", "2026-13-01", "2026-1-1x"] {
            assert!(unseen(Some(bad)).is_none(), "{bad}");
        }
    }

    #[test]
    fn whats_new_dates_ordered() {
        let shape = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap();
        for (i, w) in WHATS_NEW.iter().enumerate() {
            assert!(
                shape.is_match(w.date) && w.date.parse::<jiff::civil::Date>().is_ok(),
                "{}",
                w.date
            );
            assert_ne!(w.lines, [] as [&str; 0]);
            if i > 0 {
                assert!(WHATS_NEW[i - 1].date > w.date, "newest first, one per date");
            }
        }
    }

    /// Every text of help that names keys: topic bodies, What's new and the tours' steps.
    fn all_text() -> Vec<(String, &'static str)> {
        TOPICS
            .iter()
            .map(|t| (t.id.to_string(), t.body))
            .chain(
                WHATS_NEW
                    .iter()
                    .flat_map(|w| w.lines.iter().map(|l| (w.date.to_string(), *l))),
            )
            .chain(crate::tours::TOURS.iter().flat_map(|t| {
                t.steps
                    .iter()
                    .map(move |s| (format!("tour {}: {}", t.id, s.title), s.body))
            }))
            .collect()
    }

    #[test]
    fn keys_named_from_registry() {
        let placeholder = regex::Regex::new(r"\{key:([a-z0-9_.]+)\}").unwrap();
        // a key written out: a modifier chord, an F key, a named key or one character in inline code, or a bare
        // F key or chord in plain text (What's new). Quick-hide's two choices are Settings labels, not bindings.
        let literal =
            regex::Regex::new(r"(Ctrl|Cmd|Shift|Alt)[+-]|\bF([0-8]|1[0-9])\b|`(Esc|Space|Home|End|Enter|Tab|.)`")
                .unwrap();
        for (name, text) in all_text() {
            for c in placeholder.captures_iter(text) {
                let id = &c[1];
                let def = crate::actions::find(id).unwrap_or_else(|| panic!("{name}: no action {id}"));
                assert!(!def.keys.is_empty(), "{name}: {id} has no key to name");
            }
            let rest = placeholder.replace_all(text, "").replace("`` ` ``", "");
            assert!(!rest.contains("{key:"), "{name}: a malformed placeholder");
            assert!(
                literal.find(&rest).is_none(),
                "{name} writes a key out: {:?}",
                literal.find(&rest)
            );
        }
    }

    #[test]
    fn encryption_text() {
        // kept with the other snapshots: tests read `src/` as files only
        insta::with_settings!({ snapshot_path => "../tests/snapshots" }, {
            insta::assert_snapshot!(topic("encryption").unwrap().body);
        });
    }
}

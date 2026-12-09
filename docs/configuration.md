# Settings and configuration

## Settings


Open **Settings** with the gear at the bottom of the sidebar. Changes apply at once and are saved with the library
(in `<data>/stillroom/prefs.json`, sealed in an encrypted library); there is no OK button.

- **Appearance:** Theme (System, Light, Dark, Catppuccin, Gruvbox, One Dark Pro or one you import; System follows
  the desktop's light or dark mode as it changes), Accent (presets or any colour), Text size, Density, Thumbnail
  size and Font. The viewer and slideshows stay dark whatever the theme, so pictures are judged on a neutral
  surround.
- **Browsing** and **Viewer & Slideshow:** grids, tag groups, the viewer's bars and arrows, slideshow speed, order,
  transition and loop.
- **Privacy:** Blur thumbnails (also the drop icon at the bottom of the sidebar), the Quick-hide key, Lock after,
  Lock when the computer sleeps, Lock when the screen locks (Linux, on desktops that announce it), Hide from screen
  sharing (macOS) and Clear what I've seen.
- **Downloads:** Speed limit (whole KB/s, empty for none) and Download only between (whole hours).
- **Security:** a passphrase (encrypted library), Rotate the key or Encrypt this library, and Verify the library.
- **Backup:** a backup folder on another drive, Back up now, Check the backup and Restore from a backup. Download
  settings (`settings.json`, `profiles.json`) and site sign-ins (`sessions/`) aren't in a backup.
- **Search by look:** the offline model (downloaded only when you ask) for searching by colour, words or likeness.
- **Desktop:** keep running in the tray, start at login. **Keyboard:** change any key. **Customise:** toolbar
  buttons, the sidebar and the start screen.
- **About:** the version and build, the licences, **Copy details** for a bug report.

## Environment variables


| Variable                         | What it does                                                                                                        |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `STILLROOM_DATA_DIR`             | The library folder (`DATA_DIR` is read too). Otherwise, the last one you opened.                                    |
| `STILLROOM_IMAGES_DIR`           | Where the galleries live, if not `<data>/images` (`IMAGES_DIR` is read too).                                        |
| `STILLROOM_THUMBS_DIR`           | Where thumbnails live, if not `<data>/thumbs` (`THUMBS_DIR` is read too).                                           |
| `STILLROOM_KEY`                  | The library key (32 bytes, base64). Also read from `STILLROOM_ENV_FILE`, a `.env` file or the system keychain.      |
| `STILLROOM_COOKIES`              | The `cookies.txt` to send with downloads, if not the one in the folder Stillroom starts from.                       |
| `STILLROOM_USER_AGENT`           | The browser identity sent with the cookies from `cookies.txt` (a saved session keeps its own otherwise).            |
| `STILLROOM_ALLOW_PRIVATE_NETWORK`| `1` lets downloads reach private-network addresses (a gallery on your LAN).                                         |

## The key and the keychain

**Encrypt this library…** (Settings › Security) asks for a passphrase twice, then shows the library's key once as
the **recovery key**: save it somewhere safe, since it opens the library if the passphrase is forgotten. The
passphrase wraps the key (Argon2id and AES-256-GCM, in `<data>/stillroom/passphrase.json`).

On start Stillroom also looks for the key in `STILLROOM_KEY`, then `STILLROOM_ENV_FILE` or a `.env` file, then the
system keychain (Secret Service on Linux, such as GNOME Keyring or KWallet; Keychain on macOS). Without one it shows
**Key needed**, which asks for the passphrase (or, with **Use the recovery key**, the key); **Save in keychain**
means you're asked no more. Each library has its own keychain entry, `stillroom://library-key/<id>`.

**Rotate the key…** gives the library a new key: it is saved where you choose (the keychain, the `.env` it came
from, a passphrase) before any file changes, then every file is sealed again gallery by gallery; it can stop and
carry on, and the old key works until the end. A key in the shell can't be rewritten, so pick the keychain or a
passphrase too. After a rotation, back up into a new, empty folder. **Encrypt this library…** does the same for a
plain library.

Stillroom keeps its own files (index, preferences) in `<data>/stillroom/`. It never recreates a missing custom
folder, such as one on an unplugged drive, on your system disk.

# Encryption

An encrypted library is sealed with a key: a long random string made when you encrypt it. You open it with a
passphrase you choose; the key itself is the recovery key, for the day you forget the passphrase. Without one or
the other, the library's files can't be read. The long form is the
[threat model](https://github.com/TerrorSquad/mezzotint/blob/main/docs/security/threat-model.md).

## What it protects

Every picture and thumbnail, the files beside them (stars, order, notes, tags, covers), the index, gallery folder
names (they become random ids), and Mezzotint's own files: settings, downloads, cookies, watched sites, the record of
pictures saved and what Search by look noted. Each sealed file starts `MZTSEAL1` and is AES-256-GCM; a changed file won't open and a wrong
key opens nothing. The passphrase wraps the key under Argon2id (m 64 MiB, t 3, p 4): whoever copies the
library or a backup can try passphrases against it, each guess slowed, so a new passphrase is at least 12
characters.

## What it doesn't hide

That a library is there, roughly how big and how many files it holds; the site definitions you write (plain
text); the library's id; anything you export or another program saves; copies your computer makes outside the library (swap, caches); a hidden gallery
from someone with the key. Nor does it help while the library is open and another program running as you reads it.

## Encrypting a library

On the Security page of Settings press **Encrypt this library…**. Type a passphrase twice (at least 12 characters;
four or more words make a good one) and choose whether the keychain keeps the key too. Mezzotint then shows the
recovery key once: copy it into a password manager or onto paper and press **I saved it**. Every file is sealed,
gallery by gallery; you can stop and carry on later. A disk may keep old readable copies (SSDs especially), and so
do older backups: when that matters, start a new encrypted library and download into it.

## The passphrase

**Set a passphrase…**, **Change passphrase…** and **Remove…** are on the Security page. A forgotten passphrase
can't be recovered, but the recovery key still opens the library: press **Use the recovery key** under the field, type the recovery key, then set a new passphrase. **Show the recovery key…** asks
for the passphrase first; a copied key leaves the clipboard after a minute.

## Check the recovery key

A week after you encrypt the library or change its key, Galleries asks you to make sure the recovery key is saved.
Press **Try the recovery key…** and type the recovery key, or the passphrase: Mezzotint says whether it opens this
library, and nothing changes either way. Once a try passes, it doesn't ask again until the next new key. **Dismiss**
asks again in 30 days. The same **Try the recovery key…** is on the Security page of Settings at any time. A library
encrypted before this check existed is asked once.

## Changing the key

If someone may have seen your recovery key, press **Rotate the key…**. The new key is saved in its places before any
file changes, then every file is sealed again; you can stop and carry on, even after a crash. Back up into a new,
empty folder afterwards.

## Where the key comes from

In order: the `MEZZOTINT_KEY` setting, a `.env` file (the one `MEZZOTINT_ENV_FILE` names, else the one beside the
library folder), then the system keychain. With none, **Key needed** asks for the passphrase (or the recovery key);
tick **Remember on this computer** to save the key in the keychain as it opens. **Where Mezzotint looked** lists the
places.

If you lose both the passphrase and the recovery key, nobody can open the library: there is no reset and no back
door. **Lost the key?** on Key needed says where the key might still be; if it is gone for good, **Delete this
library…** removes the library without opening it. The **Locked** screen has **Lost the key?** too, but never the
delete: a library locked a moment ago isn't lost. Quit and start Mezzotint again; when nothing opens it, Key needed
offers the delete.

## Locking

On the Security page, **Lock after** some idle minutes, or **Lock when the computer sleeps**, or (Linux, GNOME and
KDE) **Lock when the screen locks**. **Lock now** in the menu or the palette locks at once. A lock closes the
library, forgets the key and stops downloads. Only the passphrase or recovery key typed again (or Touch ID on a Mac)
opens it; a key from the environment or a `.env` isn't used again after a lock. A plain library can't lock: the
cover goes up instead.

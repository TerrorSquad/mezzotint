# Backups and the rebuild file

## Backups

On the Backup page of Settings press **Choose…** beside **Backup folder**, pick a folder on another drive, then
**Back up now**. Mezzotint copies the library's files exactly as they are (an encrypted library stays encrypted),
reads each copy back, and next time copies only what changed. Nothing is ever deleted from a backup. There is no
schedule.

**Check the backup** reads every file and compares it; a damaged one is copied again next time. **Restore from a
backup…** lists a backup's galleries: tick the ones to bring back and press **Restore**. Each comes back as a new
gallery beside what you have; nothing is replaced.

A backup carries the passphrase file too, so it opens with the passphrase or the recovery key.

## Verify the library

**Verify the library** (the Security page) opens every file and checks each picture is what its name says. It only
reads. What it finds is listed by gallery and place ("picture 3"), with what is wrong ("isn't encrypted", "doesn't
open"), **Move to Trash** and **Open gallery**; a banner on Galleries counts them.

## The rebuild file

A rebuild file is a small sealed list of every gallery's title and the addresses its pictures came from, with tags,
notes, marks, collections, subscriptions and unfinished downloads. It holds no pictures, so it stays a few megabytes.
Keep it in a folder your sync program uploads, and a lost library can be downloaded again from it.

Press **Choose…** beside **Rebuild file folder** and set the **Rebuild passphrase**. Mezzotint writes one a minute
after the library opens and daily after that when something changed, keeping the newest 5; **Write now** writes one
at once. **Turn off** forgets the folder and the passphrase; the files already written stay. The rebuild passphrase
seals only these files, so another computer can read them without your recovery key.

To rebuild, choose **Open rebuild file…** (the File menu or the palette), or **Rebuild from a file…** on the first
start. It says what the file holds; Download makes each gallery and fetches its pictures again, at each site's pace.
Stars, ratings, labels, order and covers aren't in it.

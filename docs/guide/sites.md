# Sites and site definitions

Mezzotint knows the gallery software many sites run (WordPress, Lychee, Piwigo and Omeka S galleries, the IIIF
manifests museums and libraries publish, and pages listing
galleries). Each of those is a site definition, and you can add your own. The full format is in
[docs/sites.md](https://github.com/TerrorSquad/mezzotint/blob/main/docs/sites.md).

**Sites**, in the sidebar under Get (or **Sites** on the Downloads toolbar), lists every definition with a switch. Type
an address in **Try an address** and press **Test** to see which definition reads it and what it finds; a test saves
nothing. **Use for a site…** makes a definition read a site it didn't recognise. **Open folder** opens your definitions'
folder and **Reload** reads it again.

## Your own definitions

Your definitions are small plain text files in the library's `mezzotint/sites` folder, plain even in an encrypted
library: they name sites, never a password or cookie (one that tries is refused).

- **New definition** opens the definition editor; **Edit a copy** starts from a built-in one.
- In the editor, paste an address and press **Test** (Ctrl+Enter): Mezzotint reads at most three pages, never a
  picture, and shows the title, the picture count, the first full-size address and how it pages. As you type, the
  text is checked again over the pages the last Test fetched, without asking the site for anything.
- Nothing is written until **Save** (Ctrl+S), which asks before replacing a file.
- **Import a definition…** adds a `.toml` someone shared, after showing what it reads and any problems; **Add**
  saves it, **Open in editor** lets you change it first.
- **Delete** on one of your own removes its file, after asking. Sites it was used for go back to the definition that
  knows them.

Your own definition for a site comes before a [plugin](plugins.md)'s, and a plugin's before the built-in ones.

## Sites you download from

On Sites, each site you download from shows when a download last worked and how many of the last ten failed;
with three or more, the likely cause in plain words (robots.txt, a bot check, a login page, the site changed). The
list keeps no address, picture or cookie, and **Clear** empties it. Each row can turn on **Save the source's tags**, which adds the tags a
site lists for a gallery to its own tags, when its definition says where they are.

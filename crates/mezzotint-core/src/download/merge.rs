//! How a fresh read of a gallery's pages joins the job: which picture read is which picture the job has
//! (`claim`), the pictures read put into the job (`mergeBatch`), where a walk of numbered pages can start
//! (`resumeAt`), and a new job for a gallery already in the library seeded from its `gallery.json`
//! (`seedFromGallery`). The reference's server/utils/jobs/queue.ts, pure.

use super::job::{ItemStatus, Job, JobItem};
use super::meta::GalleryMeta;
use super::walk::{GalleryItem, Resume};
use crate::ports::port_util::jsparse::js_number;
use crate::ports::scraper::{page_address, picture_identity};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Pictures that need nothing more (`SETTLED`).
pub(crate) fn settled(s: ItemStatus) -> bool {
    matches!(
        s,
        ItemStatus::Saved | ItemStatus::Duplicate | ItemStatus::Filtered | ItemStatus::Removed | ItemStatus::Similar
    )
}

fn without_hash(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

fn text<'a>(m: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn number(m: &Map<String, Value>, k: &str) -> Option<u64> {
    let f = m.get(k)?.as_f64()?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (f >= 0.0 && f.fract() == 0.0 && f < 9e15).then_some(f as u64)
}

fn side(m: &Map<String, Value>, k: &str) -> Option<u32> {
    number(m, k).and_then(|n| u32::try_from(n).ok())
}

/// `identities`: which pictures an item's addresses say it is, the address it came from first.
pub(crate) fn identities<'a>(src: Option<&'a str>, variants: &'a [String], thumb: Option<&'a str>) -> Vec<String> {
    src.into_iter()
        .chain(variants.iter().map(String::as_str))
        .chain(thumb)
        .filter(|u| !u.is_empty())
        .filter_map(picture_identity)
        .filter(|k| !k.is_empty())
        .collect()
}

/// `claim` over items already turned into their identities: batch index → item index. An identity two pictures read
/// share tells nothing; the first item to claim a picture keeps it.
fn claim_by(keys: &[Vec<String>], batch: &[(usize, &GalleryItem)]) -> HashMap<usize, usize> {
    let mut by: HashMap<String, Option<usize>> = HashMap::new();
    for (b, it) in batch {
        let mine: HashSet<String> = identities(None, &it.variants, it.thumb.as_deref())
            .into_iter()
            .collect();
        for k in mine {
            by.entry(k).and_modify(|v| *v = None).or_insert(Some(*b));
        }
    }
    let mut claimed = HashMap::new();
    for (i, ks) in keys.iter().enumerate() {
        if let Some(b) = ks.iter().find_map(|k| by.get(k).copied().flatten()) {
            claimed.entry(b).or_insert(i);
        }
    }
    claimed
}

/// `claim`: which of the job's pictures each picture just read is, by its addresses (`picture_identity`), never by
/// its number. A downloaded picture is first the address it came from (its own `src`, else its file's in
/// `gallery.json`), then the addresses read for it. Batch index → item index.
#[must_use]
pub fn claim(items: &[JobItem], batch: &[GalleryItem], files: &[Map<String, Value>]) -> HashMap<usize, usize> {
    let mut src_of: HashMap<&str, Option<&str>> = HashMap::new();
    for f in files {
        if let Some(file) = f.get("file").and_then(Value::as_str) {
            src_of.insert(file, text(f, "src"));
        }
    }
    let keys: Vec<Vec<String>> = items
        .iter()
        .map(|i| {
            let src = i
                .src
                .as_deref()
                .or_else(|| i.file.as_deref().and_then(|f| src_of.get(f).copied().flatten()));
            identities(src, &i.item.variants, i.item.thumb.as_deref())
        })
        .collect();
    let batch: Vec<(usize, &GalleryItem)> = batch.iter().enumerate().collect();
    claim_by(&keys, &batch)
}

/// `mergeBatch`: the pictures just read, into the job at their numbers. One the job has takes its new number and
/// addresses (its file, status and the rest kept; waiting ones get another try); one only the gallery has
/// (`gallery.json`: a cleared download record) comes back as already there; the others are new. The job's pictures
/// not read this time keep their place unless a picture read now has that number. Returns the `gallery.json` entries
/// of saved pictures whose number changed, to write with `renumber`.
///
/// `stopped_early`: a subscription's fresh walk stopped before the end of the gallery. The pictures after the last
/// one it knew weren't read, so they move by as much as that one moved (pictures added at the top push them all
/// down): every picture keeps a number of its own, in the site's order, as a full read would have numbered them.
#[allow(clippy::too_many_lines)] // `mergeBatch` in the reference's order, plus the stopped-early move
pub fn merge_batch(
    job: &mut Job,
    batch: Vec<GalleryItem>,
    files: &[Map<String, Value>],
    stopped_early: bool,
) -> Vec<Map<String, Value>> {
    let claimed = claim(&job.items, &batch, files);
    let held: HashSet<&str> = job.items.iter().filter_map(|i| i.file.as_deref()).collect();
    let base = batch.first().map(|it| without_hash(&it.via).to_string());
    let free: Vec<&Map<String, Value>> = files
        .iter()
        .filter(|f| {
            f.get("file").and_then(Value::as_str).is_none_or(|n| !held.contains(n))
                && f.get("via").and_then(Value::as_str).map(without_hash) == base.as_deref()
        })
        .collect();
    // the gallery's own record of pictures saved from this address, by the address each came from; one saved before
    // addresses were kept, by its link (all there is to go by)
    let unclaimed: Vec<(usize, &GalleryItem)> = batch
        .iter()
        .enumerate()
        .filter(|(b, _)| !claimed.contains_key(b))
        .collect();
    let with_src: Vec<&Map<String, Value>> = free.iter().copied().filter(|f| text(f, "src").is_some()).collect();
    let keys: Vec<Vec<String>> = with_src.iter().map(|f| identities(text(f, "src"), &[], None)).collect();
    let recognised = claim_by(&keys, &unclaimed);
    let by_via: HashMap<&str, &Map<String, Value>> = free
        .iter()
        .copied()
        .filter(|f| text(f, "src").is_none())
        .filter_map(|f| Some((f.get("via")?.as_str()?, f)))
        .collect();
    let recorded: HashMap<&str, &Map<String, Value>> = files
        .iter()
        .filter_map(|f| Some((f.get("file")?.as_str()?, f)))
        .collect();

    let mut old: Vec<Option<JobItem>> = std::mem::take(&mut job.items).into_iter().map(Some).collect();
    let mut out: BTreeMap<u32, JobItem> = BTreeMap::new();
    let mut fixed = Vec::new();
    // the known picture read with the highest number before: (that number, its number now)
    let mut last_known: Option<(u64, u64)> = None;
    let mut read_files: HashSet<String> = HashSet::new();
    // the first picture links the known pictures read were numbered under before (pictures added at the top change it)
    let mut old_bases: HashSet<String> = HashSet::new();
    for (b, it) in batch.into_iter().enumerate() {
        let kept = claimed.get(&b).and_then(|&i| old[i].take());
        let was_kept = kept.is_some();
        let now = u64::from(it.offset);
        let item = if let Some(mut item) = kept {
            let was = u64::from(item.item.offset);
            old_bases.insert(without_hash(&item.item.via).to_string());
            if last_known.is_none_or(|(w, _)| was > w) {
                last_known = Some((was, now));
            }
            if item.item.variants != it.variants {
                item.tried_full = None; // a bigger one may be listed now
            }
            item.item = it;
            if item.status == ItemStatus::Waiting {
                item.reset(); // another try at the full size
            }
            item
        } else {
            let had = recognised
                .get(&b)
                .map(|&k| with_src[k])
                .or_else(|| by_via.get(it.via.as_str()).copied());
            match had {
                Some(f) => JobItem {
                    status: ItemStatus::Duplicate,
                    file: f.get("file").and_then(Value::as_str).map(String::from),
                    width: side(f, "width"),
                    height: side(f, "height"),
                    bytes: number(f, "bytes"),
                    src: text(f, "src").map(String::from),
                    ..JobItem::new(it)
                },
                None => JobItem::new(it),
            }
        };
        let was = item.file.as_deref().and_then(|f| recorded.get(f));
        if let Some(o) = was.and_then(|w| number(w, "offset"))
            && !was_kept
            && last_known.is_none_or(|(w, _)| o > w)
        {
            last_known = Some((o, now));
        }
        if let Some(v) = was.and_then(|w| w.get("via")).and_then(Value::as_str) {
            old_bases.insert(without_hash(v).to_string());
        }
        if let Some(f) = &item.file {
            read_files.insert(f.clone());
        }
        if let Some(was) = was
            && (was_kept || recognised.contains_key(&b))
            && (number(was, "offset") != Some(u64::from(item.item.offset))
                || was.get("via").and_then(Value::as_str) != Some(item.item.via.as_str()))
        {
            let mut entry = (*was).clone();
            entry.insert("offset".into(), item.item.offset.into());
            entry.insert("via".into(), item.item.via.clone().into());
            if let Some(page) = &item.item.page {
                entry.insert("page".into(), page.clone().into());
            }
            fixed.push(entry);
        }
        out.insert(item.item.offset, item);
    }
    let moved = |o: u64| match last_known {
        Some((was, now)) if stopped_early && o > was => Some(o - was + now),
        _ => None,
    };
    if stopped_early {
        fixed.extend(moved_entries(files, &read_files, &old_bases, base.as_deref(), &moved));
    }
    // not read this time: kept where they are, unless a picture read now has that number
    for mut i in old.into_iter().flatten() {
        if let Some(to) = moved(u64::from(i.item.offset)).and_then(|to| u32::try_from(to).ok()) {
            i.item.offset = to;
            i.item.via = format!("{}#{to}", base.as_deref().unwrap_or(without_hash(&i.item.via)));
            // the page it was on isn't where it is now: a later run mustn't start from it (`resume_at`)
            i.item.page = None;
        }
        out.entry(i.item.offset).or_insert(i);
    }
    job.items = out.into_values().collect();
    fixed
}

/// In gallery.json, the pictures of this address a stopped-early walk didn't read (the job's, and any only the gallery
/// has), at their numbers `moved` gives, under the first picture link `base` the walk numbered by now.
fn moved_entries(
    files: &[Map<String, Value>],
    read_files: &HashSet<String>,
    old_bases: &HashSet<String>,
    base: Option<&str>,
    moved: &dyn Fn(u64) -> Option<u64>,
) -> Vec<Map<String, Value>> {
    let mut out = Vec::new();
    for f in files {
        let name = f.get("file").and_then(Value::as_str);
        let via = f.get("via").and_then(Value::as_str);
        if let (Some(name), Some(via), Some(to)) = (name, via, number(f, "offset").and_then(moved))
            && !read_files.contains(name)
            && old_bases.contains(without_hash(via))
        {
            let mut entry = f.clone();
            entry.insert("offset".into(), to.into());
            entry.insert(
                "via".into(),
                format!("{}#{to}", base.unwrap_or(without_hash(via))).into(),
            );
            // null, not left out: `update_meta` keeps an old page when none is given
            entry.insert("page".into(), Value::Null);
            out.push(entry);
        }
    }
    out
}

/// `resumeAt`: with page numbers (`pageParam`), where a walk of the gallery's pages can start: the first page with a
/// picture not saved yet, else the last page read (the gallery may have more). `None`: from the first page (a picture
/// still to fetch with no page noted, or a page read with other page settings).
#[must_use]
pub fn resume_at(job: &Job) -> Option<Resume> {
    let param = job.page_param.as_deref().filter(|p| !p.is_empty())?;
    let known = &job.items;
    if known.is_empty() || known.iter().any(|i| i.item.page.is_none() && !settled(i.status)) {
        return None;
    }
    let paged: Vec<&JobItem> = known.iter().filter(|i| i.item.page.is_some()).collect();
    let at = paged.iter().find(|i| !settled(i.status)).or(paged.last())?;
    let at_page = at.item.page.as_deref()?;
    let n = url::Url::parse(at_page)
        .ok()?
        .query_pairs()
        .find(|(k, _)| k == param)
        .map_or(0.0, |(_, v)| js_number(&v));
    if n.fract() != 0.0 || n <= 0.0 || n > f64::from(u32::MAX) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let page = n as u32;
    // a page read with other page settings, or one that redirected: where its pictures are now isn't known
    let now = page_address(&job.url, job.page_query.as_deref(), Some(param), page).ok()?;
    if at_page != now {
        return None;
    }
    let offset = paged
        .iter()
        .filter(|i| i.item.page.as_deref() == Some(at_page))
        .map(|i| i.item.offset)
        .min()?;
    Some(Resume {
        page,
        offset,
        base: without_hash(&known[0].item.via).to_string(),
    })
}

/// `seedFromGallery`: a new download of an address already downloaded into a gallery whose download record is gone:
/// the pictures the gallery has from it are known again by slide, with their gallery page, so they count as already
/// there and its pages are read from where they were left. Up to the first slide it lacks, so offsets stay without
/// gaps. Only a gallery whose sources are all this address (files don't say which source they came from).
pub fn seed_from_gallery(job: &mut Job, meta: &GalleryMeta) {
    if meta
        .sources
        .iter()
        .any(|s| s.get("url").and_then(Value::as_str) != Some(job.url.as_str()))
    {
        return;
    }
    let mut at: HashMap<u64, &Map<String, Value>> = HashMap::new();
    for f in meta.files.iter().filter(|f| text(f, "via").is_some()) {
        if let Some(o) = number(f, "offset") {
            at.insert(o, f);
        }
    }
    let mut k = 0u32;
    while let Some(f) = at.get(&u64::from(k)) {
        job.items.push(JobItem {
            status: ItemStatus::Duplicate,
            file: f.get("file").and_then(Value::as_str).map(String::from),
            width: side(f, "width"),
            height: side(f, "height"),
            bytes: number(f, "bytes"),
            src: text(f, "src").map(String::from),
            ..JobItem::new(GalleryItem {
                offset: k,
                via: text(f, "via").unwrap_or_default().to_string(),
                thumb: None,
                variants: Vec::new(),
                measure: false,
                page: text(f, "page").map(String::from),
                on_page: None,
                shown_on: None,
            })
        });
        k += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{claim, merge_batch, resume_at, seed_from_gallery};
    use crate::download::job::{ItemStatus, Job, JobItem};
    use crate::download::meta::GalleryMeta;
    use crate::download::walk::{GalleryItem, Resume};
    use serde_json::{Map, Value, json};

    const SITE: &str = "https://a.com";

    fn job(url: &str, page_param: Option<&str>) -> Job {
        let mut v = json!({
            "id": "j", "url": url, "selector": "#gallery", "slideshowSelector": "#slideshow",
            "name": "g", "status": "queued", "error": null, "stated": null, "items": [],
            "createdAt": "t", "updatedAt": "t"
        });
        if let Some(p) = page_param {
            v["pageQuery"] = json!("view=2");
            v["pageParam"] = json!(p);
        }
        serde_json::from_value(v).unwrap()
    }

    /// Picture `i` as the paged site lists it: its slide and thumbnail, found on gallery page `page`.
    fn read(i: u32, page: Option<u32>) -> GalleryItem {
        GalleryItem {
            offset: i,
            via: format!("{SITE}/s/7/0#{i}"),
            thumb: Some(format!("{SITE}/images/thumbs/7/{i}.jpeg?secure=t{i}")),
            variants: vec![format!("{SITE}/images/full/7/{i}.jpeg?secure=f{i}")],
            measure: false,
            page: page.map(|p| format!("{SITE}/pictures/7?gid=1&view=2&page={p}")),
            on_page: None,
            shown_on: None,
        }
    }

    fn saved(it: GalleryItem, file: &str) -> JobItem {
        let src = it.variants[0].clone();
        JobItem {
            status: ItemStatus::Saved,
            file: Some(file.into()),
            src: Some(src),
            ..JobItem::new(it)
        }
    }

    fn file(f: &str, offset: u32, via: &str, src: Option<&str>, page: Option<&str>) -> Map<String, Value> {
        let mut m = json!({ "file": f, "offset": offset, "via": via, "width": 800, "height": 600, "bytes": 1000 })
            .as_object()
            .unwrap()
            .clone();
        if let Some(s) = src {
            m.insert("src".into(), s.into());
        }
        if let Some(p) = page {
            m.insert("page".into(), p.into());
        }
        m
    }

    fn name(i: u32) -> String {
        format!("{i:012x}.jpg")
    }

    #[test]
    fn a_thumbnail_that_says_3_of_7_is_picture_3_even_when_a_page_before_it_drops_a_picture() {
        // the job knows pictures 0..4 by their old numbers; the new read numbers them by the site's own count, and
        // a page before them dropped one: each is still recognised by its address, never by its number
        let items: Vec<JobItem> = (0..4).map(|i| saved(read(i, None), &name(i))).collect();
        let mut batch: Vec<GalleryItem> = (0..4).map(|i| read(i, None)).collect();
        for it in &mut batch {
            it.offset += 1;
        }
        batch.reverse();
        let c = claim(&items, &batch, &[]);
        for (b, it) in batch.iter().enumerate() {
            assert_eq!(items[c[&b]].item.offset + 1, it.offset);
        }
    }

    #[test]
    fn pictures_converted_to_webp_are_not_downloaded_again_when_the_gallery_is_checked_again() {
        // converted since: the job's item has no src of its own, the gallery's record has it by its new file name
        let mut it = saved(read(0, None), "aaaaaaaaaaaa.webp");
        it.src = None;
        it.item.variants.clear();
        it.item.thumb = None;
        let files = [file(
            "aaaaaaaaaaaa.webp",
            0,
            &read(0, None).via,
            Some(&read(0, None).variants[0]),
            None,
        )];
        let c = claim(&[it], &[read(0, None)], &files);
        assert_eq!(c.get(&0), Some(&0));
    }

    #[test]
    fn an_address_two_pictures_share_tells_nothing() {
        let mut a = read(0, None);
        let mut b = read(1, None);
        a.thumb = Some(format!("{SITE}/images/thumbs/7/same.jpeg"));
        b.thumb.clone_from(&a.thumb);
        let mut it = JobItem::new(a.clone());
        it.item.variants.clear();
        assert_eq!(claim(&[it], &[a, b], &[]), std::collections::HashMap::new());
    }

    #[test]
    fn a_gallery_numbered_wrong_is_renumbered_by_a_read_with_view_2_nothing_downloaded_again() {
        let mut j = job(&format!("{SITE}/pictures/7?gid=1"), None);
        // saved under old numbers (2 a page, picture #1 dropped): 0, 2, 3 → 0, 1, 2
        j.items = vec![
            saved(
                GalleryItem {
                    offset: 0,
                    ..read(0, None)
                },
                &name(0),
            ),
            saved(
                GalleryItem {
                    offset: 1,
                    ..read(2, None)
                },
                &name(2),
            ),
            saved(
                GalleryItem {
                    offset: 2,
                    ..read(3, None)
                },
                &name(3),
            ),
        ];
        let files: Vec<_> = j
            .items
            .iter()
            .map(|i| {
                file(
                    i.file.as_deref().unwrap(),
                    i.item.offset,
                    &i.item.via,
                    i.src.as_deref(),
                    None,
                )
            })
            .collect();
        let fixed = merge_batch(&mut j, (0..4).map(|i| read(i, Some(i / 3))).collect(), &files, false);
        let st: Vec<(u32, ItemStatus)> = j.items.iter().map(|i| (i.item.offset, i.status)).collect();
        assert_eq!(
            st,
            [
                (0, ItemStatus::Saved),
                (1, ItemStatus::Pending),
                (2, ItemStatus::Saved),
                (3, ItemStatus::Saved)
            ],
            "only picture #1 is new"
        );
        let renumbered: Vec<(String, u64)> = fixed
            .iter()
            .map(|f| (f["file"].as_str().unwrap().into(), f["offset"].as_u64().unwrap()))
            .collect();
        assert_eq!(renumbered, [(name(2), 2), (name(3), 3)]);
        assert!(
            fixed.iter().all(|f| f.get("page").is_some()),
            "with the page they're on now"
        );
        assert_eq!(fixed[0]["via"], json!(read(2, None).via));
    }

    #[test]
    fn a_download_record_cleared_from_the_list_a_re_check_knows_the_gallerys_pictures() {
        // the record is gone; gallery.json still has the pictures, by the address each came from
        let mut j = job(&format!("{SITE}/pictures/7?gid=1"), None);
        let files: Vec<_> = (0..3)
            .map(|i| file(&name(i), i, &read(i, None).via, Some(&read(i, None).variants[0]), None))
            .collect();
        let fixed = merge_batch(&mut j, (0..3).map(|i| read(i, None)).collect(), &files, false);
        assert_eq!(fixed, Vec::<Map<String, Value>>::new(), "same numbers: nothing to fix");
        assert!(j.items.iter().all(|i| i.status == ItemStatus::Duplicate));
        assert_eq!(j.items[1].file.as_deref(), Some(name(1).as_str()));
        assert_eq!((j.items[1].width, j.items[1].bytes), (Some(800), Some(1000)));
        // saved before addresses were kept: known by its link
        let mut j = job(&format!("{SITE}/pictures/7?gid=1"), None);
        let files = [file(&name(0), 0, &read(0, None).via, None, None)];
        merge_batch(&mut j, vec![read(0, None)], &files, false);
        assert_eq!(j.items[0].status, ItemStatus::Duplicate);
        // another address's pictures are not taken for this one's
        let mut j = job(&format!("{SITE}/pictures/7?gid=1"), None);
        let files = [file(&name(0), 0, "https://b.com/s/1#0", None, None)];
        merge_batch(&mut j, vec![read(0, None)], &files, false);
        assert_eq!(j.items[0].status, ItemStatus::Pending);
    }

    #[test]
    fn a_picture_waiting_for_its_full_size_gets_another_try_and_pictures_not_read_stay() {
        let mut j = job(&format!("{SITE}/g"), None);
        let mut w = JobItem::new(read(0, None));
        w.status = ItemStatus::Waiting;
        w.attempts = 2;
        w.tried_full = Some(true);
        w.item.variants = vec![format!("{SITE}/mini/0.jpeg")];
        j.items = vec![w, saved(read(5, None), &name(5))];
        // the read lists only picture 0, now with a full-size address
        let mut fresh = read(0, None);
        fresh.thumb.clone_from(&j.items[0].item.thumb);
        merge_batch(&mut j, vec![fresh], &[], false);
        assert_eq!(j.items.len(), 2);
        assert_eq!(
            (j.items[0].status, j.items[0].attempts, j.items[0].tried_full),
            (ItemStatus::Pending, 0, None)
        );
        assert_eq!((j.items[1].item.offset, j.items[1].status), (5, ItemStatus::Saved));
    }

    #[test]
    fn with_page_numbers_reading_the_pages_again_starts_at_the_first_page_with_a_picture_to_fetch() {
        let mut j = job(&format!("{SITE}/pictures/7?gid=1"), Some("page"));
        j.items = (0..7).map(|i| saved(read(i, Some(i / 3)), &name(i))).collect();
        j.items[4].status = ItemStatus::Failed; // on page=1
        assert_eq!(
            resume_at(&j),
            Some(Resume {
                page: 1,
                offset: 3,
                base: format!("{SITE}/s/7/0")
            })
        );
        // everything saved: the last page read (the gallery may have more)
        j.items[4].status = ItemStatus::Saved;
        assert_eq!(resume_at(&j).map(|r| (r.page, r.offset)), Some((2, 6)));
        // a picture to fetch on the first page: from the first page
        j.items[1].status = ItemStatus::Pending;
        assert_eq!(resume_at(&j), None);
    }

    #[test]
    fn saved_pictures_whose_page_was_never_noted_dont_send_a_re_check_back_to_page_0() {
        let mut j = job(&format!("{SITE}/pictures/7?gid=1"), Some("page"));
        j.items = (0..7).map(|i| saved(read(i, Some(i / 3)), &name(i))).collect();
        for i in &mut j.items[..3] {
            i.item.page = None;
        }
        assert_eq!(resume_at(&j).map(|r| r.page), Some(2));
        // one still to fetch with no page noted: from the first page
        j.items[0].status = ItemStatus::Pending;
        assert_eq!(resume_at(&j), None);
    }

    /// A stopped-early fresh walk moves the pictures it didn't read, and they lose the gallery page they were on (in
    /// the job and in gallery.json): an ordinary run afterwards (`resume_at`) never starts from a page they no longer
    /// are on, which would number pictures twice.
    #[test]
    fn pictures_moved_by_a_stopped_early_walk_forget_their_page() {
        let page = |p: u32| format!("{SITE}/pictures/7?gid=1&view=2&page={p}");
        let mut j = job(&format!("{SITE}/pictures/7?gid=1"), Some("page"));
        j.items = (0..9).map(|i| saved(read(i, Some(i / 3)), &name(i))).collect();
        let files: Vec<_> = j
            .items
            .iter()
            .map(|i| {
                let src = i.src.as_deref();
                file(
                    i.file.as_deref().unwrap(),
                    i.item.offset,
                    &i.item.via,
                    src,
                    i.item.page.as_deref(),
                )
            })
            .collect();
        // two added at the top; the walk reads pages 0 and 1 (pictures 0-3 known) and stops
        let mut batch: Vec<GalleryItem> = [100, 101].into_iter().map(|i| read(i, None)).collect();
        batch.extend((0..4).map(|i| read(i, None)));
        for (at, it) in batch.iter_mut().enumerate() {
            let at = u32::try_from(at).unwrap();
            it.offset = at;
            it.via = format!("{SITE}/s/7/0#{at}");
            it.page = Some(page(at / 3));
        }
        let fixed = merge_batch(&mut j, batch, &files, true);
        let moved: Vec<&JobItem> = j.items.iter().filter(|i| i.item.offset >= 6).collect();
        assert_eq!(moved.len(), 5);
        assert!(moved.iter().all(|i| i.item.page.is_none()), "{moved:?}");
        let moved_files: Vec<_> = fixed.iter().filter(|f| f["offset"].as_u64().unwrap() >= 6).collect();
        assert_eq!(moved_files.len(), 5);
        assert!(
            moved_files.iter().all(|f| f.get("page") == Some(&Value::Null)),
            "{moved_files:?}"
        );
        let mut offsets: Vec<u32> = j.items.iter().map(|i| i.item.offset).collect();
        offsets.dedup();
        assert_eq!(offsets, (0..11).collect::<Vec<u32>>());
        // once the two new ones are saved, the next ordinary run starts from a page whose pictures are where the job
        // says (with the old pages kept it would start at page 2 and number pictures 6-8 twice)
        for i in &mut j.items[..2] {
            i.status = ItemStatus::Saved;
        }
        assert_eq!(resume_at(&j).map(|r| (r.page, r.offset)), Some((1, 3)));
    }

    #[test]
    fn a_re_read_that_starts_at_page_0_says_why() {
        // without page numbers, or read with other page settings: from the first page
        let mut j = job(&format!("{SITE}/pictures/7?gid=1"), None);
        j.items = (0..7).map(|i| saved(read(i, Some(i / 3)), &name(i))).collect();
        assert_eq!(resume_at(&j), None, "no pageParam");
        j.page_param = Some("page".into());
        j.page_query = Some("view=3".into());
        assert_eq!(resume_at(&j), None, "the page was read as view=2");
        j.page_query = Some("view=2".into());
        assert!(resume_at(&j).is_some());
    }

    #[test]
    fn a_pasted_address_whose_download_record_is_gone_goes_into_its_gallery() {
        let url = format!("{SITE}/pictures/7?gid=1");
        let p = |k: u32| format!("{SITE}/pictures/7?gid=1&view=2&page={k}");
        let mut meta = GalleryMeta {
            title: None,
            sources: vec![json!({ "url": url }).as_object().unwrap().clone()],
            files: vec![
                file(
                    &name(0),
                    0,
                    &read(0, None).via,
                    Some("https://a.com/x0.jpeg"),
                    Some(&p(0)),
                ),
                file(&name(1), 1, &read(1, None).via, None, Some(&p(0))),
                // a gap at 2: picture 3 is not seeded, so offsets stay without gaps
                file(&name(3), 3, &read(3, None).via, None, Some(&p(1))),
            ],
        };
        let mut j = job(&url, Some("page"));
        seed_from_gallery(&mut j, &meta);
        let seeded: Vec<(u32, ItemStatus, Option<&str>)> = j
            .items
            .iter()
            .map(|i| (i.item.offset, i.status, i.file.as_deref()))
            .collect();
        assert_eq!(
            seeded,
            [
                (0, ItemStatus::Duplicate, Some(name(0).as_str())),
                (1, ItemStatus::Duplicate, Some(name(1).as_str()))
            ]
        );
        assert_eq!(j.items[0].src.as_deref(), Some("https://a.com/x0.jpeg"));
        assert_eq!(j.items[0].item.page.as_deref(), Some(p(0).as_str()));
        // a gallery with another source too: not seeded
        meta.sources
            .push(json!({ "url": "https://b.com/g" }).as_object().unwrap().clone());
        let mut j = job(&url, None);
        seed_from_gallery(&mut j, &meta);
        assert_eq!(j.items, []);
    }
}

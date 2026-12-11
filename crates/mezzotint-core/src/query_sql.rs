//! A `Query` as an SQL `WHERE` over the index, values always bound. The text is built only from the fixed fragments
//! below, chosen by each term's kind; nothing from the query is ever written into it.
//!
//! What a field means on each grid:
//! - Words, `site:`, `note:` and `count` are gallery facts: on a picture grid they ask about the picture's gallery.
//! - On the Galleries grid, `size` is the gallery's size; every other picture field means "has a (shown) picture
//!   that…", each clause on its own, and `-` negates the whole of it (`-starred`: no starred picture).
//! - `tag:` is the picture's own tags or its gallery's; on Galleries, the gallery's or a shown picture's in it.
//! - A picture with no known size matches no size or shape clause; negated, it matches.
//! - `added` compares the file's time with local midnight of the date in `now`'s time zone; `added:7d` is "since
//!   `now` minus 7 × 24 hours".
//! - `rating` is the gallery's own rating on Galleries, the picture's own (by file name) on a picture grid; unrated is
//!   0. `label:`, `has:note` and `starred:yes` are gallery facts. `unseen` is the gallery on Galleries, the picture on a picture grid.
//!   They read the index's cache of Mezzotint's own files: the label and seen tables, and each picture row's rating
//!   and seen mark.

use crate::index::FIELD_SEP;
use crate::query::{Clause, Cmp, Query, Shape, Term, colour_word};
use rusqlite::types::Value;

/// Which pictures a picture grid lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureScope {
    /// One gallery, by folder name.
    Gallery(String),
    Starred,
    Library,
}

/// `WHERE` text and its parameters. Galleries are `g`, pictures `p`.
#[derive(Debug)]
pub(crate) struct Sql {
    pub text: String,
    pub params: Vec<Value>,
    /// Between clauses: `AND`, or `OR` for a smart folder's Match any.
    join: &'static str,
}

const AND: &str = " AND ";
const OR: &str = " OR ";
const NOT: &str = "NOT ";
const OPEN: &str = "(";
const CLOSE: &str = ")";
const TRUE: &str = "1";
const FALSE: &str = "0";
const WORD: &str = "instr(g.search, ?) > 0";
const SITE: &str = "EXISTS (SELECT 1 FROM gallery_sites s WHERE s.gallery = g.name AND s.site = ?)";
const NOTE: &str = "instr(g.note_folded, ?) > 0";
// not correlated: each list is read once per search, then every row is a lookup in it (a probe of the table per
// picture is over budget on 50k pictures)
const G_TAG: &str = "g.name IN (SELECT gallery FROM gallery_tags WHERE tag = ?)";
const P_TAG: &str = "(p.gallery, p.file) IN (SELECT gallery, file FROM picture_tags WHERE tag = ?)";
/// On Galleries, a picture field: "has a shown picture that…", closed by `CLOSE`.
const HAS: &str = "EXISTS (SELECT 1 FROM pictures p WHERE p.gallery = g.name AND NOT p.hidden AND ";
/// An unknown size compares as false (NULL would make `NOT` false too).
const KNOWN: &str = "coalesce(";
const KNOWN_END: &str = ", 0)";
const G_COUNT: &str = "g.count";
const G_BYTES: &str = "g.bytes";
const P_BYTES: &str = "p.bytes";
const P_WIDTH: &str = "p.width";
const P_HEIGHT: &str = "p.height";
const LT: &str = " < ?";
const LE: &str = " <= ?";
const EQ: &str = " = ?";
const GE: &str = " >= ?";
const GT: &str = " > ?";
const STARRED: &str = "p.starred";
/// Picture names are 12 hex characters, a dot, then the extension.
const TYPE: &str = "substr(p.file, 14) = ?";
const TYPE_VIDEO: &str = "substr(p.file, 14) IN ('mp4', 'webm', 'mov', 'm4v')";
const TYPE_JPG: &str = "substr(p.file, 14) IN ('jpg', 'jpeg')";
const SINCE: &str = "p.mtime >= ?";
const BEFORE: &str = "p.mtime < ?";
const IN_GALLERY: &str = "p.gallery = ?";
const SHOWN: &str = "NOT p.hidden";
const HAS_NOTE: &str = "g.note_folded <> ''";
const LABEL: &str = "g.name IN (SELECT gallery FROM gallery_labels WHERE colour = ?)";
const G_STARRED: &str = "g.name IN (SELECT gallery FROM gallery_labels WHERE star = ?)";
const G_UNSEEN: &str = "g.name NOT IN (SELECT name FROM seen WHERE kind = 0)";
/// A picture's own rating (0: unrated) and seen mark, kept on its row (`index::PICTURE_LABELS`).
const P_RATING: &str = "p.rating";
const P_UNSEEN: &str = "NOT p.seen";
// a gallery's rating as a list read once per search, closed by `CLOSE` after the comparison; unrated (no row, or a row
// with a colour only) is 0: when 0 matches, the galleries whose rating doesn't are left out instead
const G_RATED: &str = "g.name IN (SELECT gallery FROM gallery_labels WHERE rating";
const G_UNRATED: &str = "g.name NOT IN (SELECT gallery FROM gallery_labels WHERE NOT rating";
// `query::shape_of` in SQL: panorama at 2:1 either way, square within 10 %; `shape_sql_is_shape_of` holds them equal.
const PANORAMA: &str =
    "coalesce(p.width > 0 AND p.height > 0 AND (p.width >= 2 * p.height OR p.height >= 2 * p.width), 0)";
const SQUARE: &str = "coalesce(p.width > 0 AND p.height > 0 AND p.width < 2 * p.height AND p.height < 2 * p.width
  AND 10 * p.width <= 11 * p.height AND 10 * p.width >= 9 * p.height, 0)";
const LANDSCAPE: &str = "coalesce(p.width > 0 AND p.height > 0 AND p.width < 2 * p.height AND p.height < 2 * p.width
  AND 10 * p.width > 11 * p.height, 0)";
const PORTRAIT: &str = "coalesce(p.width > 0 AND p.height > 0 AND p.width < 2 * p.height AND p.height < 2 * p.width
  AND 10 * p.width < 9 * p.height, 0)";

/// Every piece SQL text is made of.
#[cfg(any(test, feature = "test-hooks"))]
const FRAGMENTS: &[&str] = &[
    AND, OR, NOT, OPEN, CLOSE, TRUE, FALSE, WORD, SITE, NOTE, G_TAG, P_TAG, HAS, KNOWN, KNOWN_END, G_COUNT, G_BYTES,
    P_BYTES, P_WIDTH, P_HEIGHT, LT, LE, EQ, GE, GT, STARRED, TYPE, TYPE_VIDEO, TYPE_JPG, SINCE, BEFORE, IN_GALLERY,
    SHOWN, PANORAMA, SQUARE, LANDSCAPE, PORTRAIT, HAS_NOTE, LABEL, G_STARRED, G_UNSEEN, P_UNSEEN, G_RATED, G_UNRATED,
    P_RATING,
];

const DAY_NS: i128 = 86_400 * 1_000_000_000;

impl Sql {
    fn new() -> Sql {
        Sql {
            text: String::new(),
            params: Vec::new(),
            join: AND,
        }
    }

    fn push(&mut self, fragment: &'static str) {
        self.text.push_str(fragment);
    }

    /// The join (`AND`, or `OR`) before every condition but the first.
    fn and(&mut self) {
        if !self.text.is_empty() {
            self.push(self.join);
        }
    }

    fn bind(&mut self, v: impl Into<Value>) {
        self.params.push(v.into());
    }

    /// `column <op> ?`, the value bound.
    fn compare(&mut self, column: &'static str, cmp: Cmp, n: i64) {
        self.push(column);
        self.push(match cmp {
            Cmp::Lt => LT,
            Cmp::Le => LE,
            Cmp::Eq => EQ,
            Cmp::Ge => GE,
            Cmp::Gt => GT,
        });
        self.bind(n);
    }

    /// A gallery's rating compared, unrated being 0: `G_RATED` lists the galleries rated so, `G_UNRATED` those rated
    /// otherwise.
    fn gallery_rating(&mut self, cmp: Cmp, n: u8) {
        let zero = match cmp {
            Cmp::Lt => n > 0,
            Cmp::Le => true,
            Cmp::Eq | Cmp::Ge => n == 0,
            Cmp::Gt => false,
        };
        self.push(if zero { G_UNRATED } else { G_RATED });
        self.compare("", cmp, i64::from(n));
        self.push(CLOSE);
    }

    /// One clause: `[NOT ](…)`, its term written by `term`.
    fn clause(&mut self, c: &Clause, term: impl FnOnce(&mut Sql, &Term)) {
        self.and();
        if c.not {
            self.push(NOT);
        }
        self.push(OPEN);
        term(self, &c.term);
        self.push(CLOSE);
    }

    /// A gallery fact (`g`): words, sites, counts.
    fn gallery_term(&mut self, t: &Term) {
        match t {
            // an empty word is in every text
            Term::Word(w) if w.is_empty() => self.push(TRUE),
            // only the join between two fields holds it
            Term::Word(w) if w.contains(FIELD_SEP) => self.push(FALSE),
            Term::Word(w) => {
                self.push(WORD);
                self.bind(w.clone());
            }
            Term::Site(s) => {
                self.push(SITE);
                self.bind(s.clone());
            }
            Term::Count(c, n) => self.compare(G_COUNT, *c, i64::from(*n)),
            Term::Note(n) => {
                self.push(NOTE);
                self.bind(n.clone());
            }
            Term::Label(c) => {
                self.push(LABEL);
                self.bind(colour_word(*c).to_string());
            }
            Term::HasNote => self.push(HAS_NOTE),
            Term::GalleryStarred => {
                self.push(G_STARRED);
                self.bind(true);
            }
            _ => unreachable!("not a gallery fact"),
        }
    }

    /// A picture fact (`p`).
    fn picture_term(&mut self, t: &Term, now: &jiff::ZonedDateTime) {
        let known = |s: &mut Sql, column, c, n: u32| {
            s.push(KNOWN);
            s.compare(column, c, i64::from(n));
            s.push(KNOWN_END);
        };
        match t {
            Term::Width(c, n) => known(self, P_WIDTH, *c, *n),
            Term::Height(c, n) => known(self, P_HEIGHT, *c, *n),
            Term::Size(c, n) => self.compare(P_BYTES, *c, i64::try_from(*n).unwrap_or(i64::MAX)),
            Term::Type(t) if t == "video" => self.push(TYPE_VIDEO),
            Term::Type(t) if t == "jpg" => self.push(TYPE_JPG),
            Term::Type(t) => {
                self.push(TYPE);
                self.bind(t.clone());
            }
            Term::Added(c, d) => {
                let tz = now.time_zone();
                let (start, end) = (midnight(*d, tz), d.tomorrow().map_or(i64::MAX, |n| midnight(n, tz)));
                let (frag, at) = match c {
                    Cmp::Lt => (BEFORE, start),
                    Cmp::Le => (BEFORE, end),
                    Cmp::Ge => (SINCE, start),
                    Cmp::Gt => (SINCE, end),
                    Cmp::Eq => {
                        self.push(SINCE);
                        self.bind(start);
                        self.push(AND);
                        (BEFORE, end)
                    }
                };
                self.push(frag);
                self.bind(at);
            }
            Term::AddedWithin(days) => {
                self.push(SINCE);
                self.bind(clamp(now.timestamp().as_nanosecond() - i128::from(*days) * DAY_NS));
            }
            Term::Starred => self.push(STARRED),
            Term::Shape(s) => self.push(match s {
                Shape::Panorama => PANORAMA,
                Shape::Square => SQUARE,
                Shape::Landscape => LANDSCAPE,
                Shape::Portrait => PORTRAIT,
            }),
            Term::Tag(tag) => {
                self.push(G_TAG);
                self.bind(tag.clone());
                self.push(OR);
                self.push(P_TAG);
                self.bind(tag.clone());
            }
            Term::Rating(c, n) => self.compare(P_RATING, *c, i64::from(*n)),
            Term::Unseen => self.push(P_UNSEEN),
            t => self.gallery_term(t),
        }
    }
}

fn clamp(ns: i128) -> i64 {
    i64::try_from(ns).unwrap_or(if ns < 0 { i64::MIN } else { i64::MAX })
}

/// Local midnight starting `d` in `tz`, in nanoseconds (a date out of range: the end it is past).
fn midnight(d: jiff::civil::Date, tz: &jiff::tz::TimeZone) -> i64 {
    d.to_zoned_datetime(tz.clone())
        .map_or(if d.year() > 0 { i64::MAX } else { i64::MIN }, |z| {
            clamp(z.timestamp().as_nanosecond())
        })
}

/// Whether `t` asks about the gallery on every grid.
fn gallery_fact(t: &Term) -> bool {
    matches!(
        t,
        Term::Word(_)
            | Term::Site(_)
            | Term::Count(..)
            | Term::Note(_)
            | Term::Label(_)
            | Term::HasNote
            | Term::GalleryStarred
    )
}

/// The galleries `q` matches (`galleries g`).
pub(crate) fn galleries_sql(q: &Query, now: &jiff::ZonedDateTime) -> Sql {
    galleries_sql_with(q, now, AND)
}

/// The galleries matching any clause of `q` (a smart folder's Match any): none when it has no clause.
pub(crate) fn galleries_sql_any(q: &Query, now: &jiff::ZonedDateTime) -> Sql {
    galleries_sql_with(q, now, OR)
}

fn galleries_sql_with(q: &Query, now: &jiff::ZonedDateTime, join: &'static str) -> Sql {
    let mut sql = Sql::new();
    sql.join = join;
    for c in &q.clauses {
        sql.clause(c, |s, t| match t {
            t if gallery_fact(t) => s.gallery_term(t),
            Term::Rating(cmp, n) => s.gallery_rating(*cmp, *n),
            Term::Unseen => s.push(G_UNSEEN),
            Term::Size(cmp, n) => s.compare(G_BYTES, *cmp, i64::try_from(*n).unwrap_or(i64::MAX)),
            Term::Tag(tag) => {
                s.push(G_TAG);
                s.bind(tag.clone());
                s.push(OR);
                s.push(HAS);
                s.push(P_TAG);
                s.bind(tag.clone());
                s.push(CLOSE);
            }
            t => {
                s.push(HAS);
                s.picture_term(t, now);
                s.push(CLOSE);
            }
        });
    }
    if sql.text.is_empty() {
        sql.push(if join == OR { FALSE } else { TRUE });
    }
    sql
}

/// The pictures `q` matches in `scope` (`pictures p` joined with `galleries g`). Gallery and Library leave hidden
/// pictures out; Starred keeps them, since a hidden newest copy still hides an older one (`OpenLibrary::starred`).
pub(crate) fn pictures_sql(q: &Query, scope: &PictureScope, now: &jiff::ZonedDateTime) -> Sql {
    let mut sql = Sql::new();
    match scope {
        PictureScope::Gallery(name) => {
            sql.push(IN_GALLERY);
            sql.bind(name.clone());
            sql.push(AND);
            sql.push(SHOWN);
        }
        PictureScope::Starred => sql.push(STARRED),
        PictureScope::Library => sql.push(SHOWN),
    }
    for c in &q.clauses {
        sql.clause(c, |s, t| s.picture_term(t, now));
    }
    sql
}

/// Whether `text` is made of fragments only (longest first at each place): the query's and the one filter's.
#[cfg(any(test, feature = "test-hooks"))]
fn only_fragments(mut text: &str) -> bool {
    let mut frags = FRAGMENTS.to_vec();
    frags.extend(crate::index::SIGHTS);
    frags.sort_by_key(|f| std::cmp::Reverse(f.len()));
    while !text.is_empty() {
        match frags.iter().find(|f| text.starts_with(**f)) {
            Some(f) => text = &text[f.len()..],
            None => return false,
        }
    }
    true
}

/// The fuzzer's check (`fuzz/`, `query_sql`): every `WHERE` `q` compiles to, on every grid and under every `Shown`,
/// is made of fixed fragments only, with one `?` per bound value. Only with `test-hooks`.
///
/// # Errors
/// The first text that isn't.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub fn fixed_fragments_only(q: &Query, now: &jiff::ZonedDateTime) -> Result<(), String> {
    let gallery = PictureScope::Gallery("'); DROP TABLE pictures; --".into());
    let all = [
        galleries_sql(q, now),
        galleries_sql_any(q, now),
        pictures_sql(q, &PictureScope::Library, now),
        pictures_sql(q, &PictureScope::Starred, now),
        pictures_sql(q, &gallery, now),
    ];
    for sql in &all {
        let shown = [(false, false), (true, false), (false, true), (true, true)]
            .map(|(reveal, safe_only)| crate::index::sight_and(crate::shown::Shown { reveal, safe_only }, &sql.text));
        for text in std::iter::once(&sql.text).chain(&shown) {
            if !only_fragments(text) || text.matches('?').count() != sql.params.len() {
                return Err(text.clone());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::gallery::VIDEO;
    use crate::labels::Colour;
    use crate::query::{parse, shape_of};
    use proptest::prelude::*;

    fn now() -> jiff::ZonedDateTime {
        jiff::Timestamp::from_second(1_800_000_000)
            .unwrap()
            .to_zoned_datetime(jiff::tz::TimeZone::fixed(jiff::tz::offset(1)))
    }

    /// The query's text, and the `WHERE` the index runs (the one filter before it) under every `Shown`.
    fn check(sql: &Sql, values: &[String]) -> Result<(), TestCaseError> {
        let shown = [(false, false), (true, false), (false, true), (true, true)]
            .map(|(reveal, safe_only)| crate::index::sight_and(crate::shown::Shown { reveal, safe_only }, &sql.text));
        for text in std::iter::once(&sql.text).chain(&shown) {
            prop_assert!(super::only_fragments(text), "{}", text);
            prop_assert_eq!(text.matches('?').count(), sql.params.len());
            for v in values {
                prop_assert!(!text.contains(v.as_str()), "{} in {}", v, text);
            }
        }
        Ok(())
    }

    fn hostile() -> impl Strategy<Value = String> {
        (
            prop_oneof![
                Just("'); DROP TABLE pictures; --"),
                Just("\" OR 1=1 --"),
                Just("x' UNION SELECT name FROM sqlite_master --"),
                Just("%_\\"),
                Just("?"),
                Just(") OR (1"),
            ],
            "[a-z]{4}",
        )
            .prop_map(|(a, b)| format!("{a}{b}"))
    }

    fn cmp_any() -> impl Strategy<Value = Cmp> {
        prop_oneof![
            Just(Cmp::Lt),
            Just(Cmp::Le),
            Just(Cmp::Eq),
            Just(Cmp::Ge),
            Just(Cmp::Gt)
        ]
    }

    fn term() -> impl Strategy<Value = Term> {
        let cmp = prop_oneof![
            Just(Cmp::Lt),
            Just(Cmp::Le),
            Just(Cmp::Eq),
            Just(Cmp::Ge),
            Just(Cmp::Gt)
        ];
        let date = (0i16..=9999, 1i8..=12, 1i8..=31)
            .prop_filter_map("a real date", |(y, m, d)| jiff::civil::Date::new(y, m, d).ok());
        prop_oneof![
            hostile().prop_map(Term::Word),
            hostile().prop_map(Term::Site),
            hostile().prop_map(Term::Type),
            hostile().prop_map(Term::Tag),
            hostile().prop_map(Term::Note),
            Just(Term::Word(String::new())),
            Just(Term::Type("video".into())),
            Just(Term::Type("jpg".into())),
            (cmp.clone(), any::<u32>()).prop_map(|(c, n)| Term::Width(c, n)),
            (cmp.clone(), any::<u32>()).prop_map(|(c, n)| Term::Height(c, n)),
            (cmp.clone(), any::<u64>()).prop_map(|(c, n)| Term::Size(c, n)),
            (cmp.clone(), any::<u32>()).prop_map(|(c, n)| Term::Count(c, n)),
            (cmp, date).prop_map(|(c, d)| Term::Added(c, d)),
            any::<u32>().prop_map(Term::AddedWithin),
            Just(Term::Starred),
            (cmp_any(), 0u8..=5).prop_map(|(c, n)| Term::Rating(c, n)),
            prop_oneof![Just(Colour::Red), Just(Colour::Grey), Just(Colour::Purple)].prop_map(Term::Label),
            Just(Term::Unseen),
            Just(Term::HasNote),
            Just(Term::GalleryStarred),
            prop_oneof![
                Just(Shape::Portrait),
                Just(Shape::Landscape),
                Just(Shape::Square),
                Just(Shape::Panorama)
            ]
            .prop_map(Term::Shape),
        ]
    }

    proptest! {
        #[test]
        fn sql_has_no_user_text(clauses in prop::collection::vec((any::<bool>(), term()), 0..10), gallery in hostile()) {
            let q = Query { clauses: clauses.into_iter().map(|(not, term)| Clause { not, term }).collect() };
            let mut values: Vec<String> = q.clauses.iter().filter_map(|c| match &c.term {
                Term::Word(v) | Term::Site(v) | Term::Type(v) | Term::Tag(v) | Term::Note(v) if v.len() > 4 => {
                    Some(v.clone())
                }
                _ => None,
            }).collect();
            check(&galleries_sql(&q, &now()), &values)?;
            check(&galleries_sql_any(&q, &now()), &values)?;
            for scope in [PictureScope::Library, PictureScope::Starred] {
                check(&pictures_sql(&q, &scope, &now()), &values)?;
            }
            values.push(gallery.clone());
            check(&pictures_sql(&q, &PictureScope::Gallery(gallery), &now()), &values)?;
        }
    }

    #[test]
    fn empty_and_empty_word() {
        let sql = galleries_sql(&Query::default(), &now());
        assert_eq!((sql.text.as_str(), sql.params.len()), ("1", 0));
        let sql = galleries_sql(&parse("\"\"").unwrap(), &now());
        assert_eq!(
            (sql.text.as_str(), sql.params.len()),
            ("(1)", 0),
            "an empty word is no condition"
        );
        let sql = galleries_sql(&parse("-\"\"").unwrap(), &now());
        assert_eq!(sql.text, "NOT (1)", "-\"\" matches nothing");
        let sql = galleries_sql_any(&Query::default(), &now());
        assert_eq!(sql.text, "0", "Match any with no clause holds nothing");
        let sql = galleries_sql_any(&parse("a b").unwrap(), &now());
        assert_eq!(sql.text, "(instr(g.search, ?) > 0) OR (instr(g.search, ?) > 0)");
    }

    #[test]
    fn type_video_is_is_video() {
        let listed = VIDEO.map(|e| format!("'{e}'")).join(", ");
        assert_eq!(TYPE_VIDEO, format!("substr(p.file, 14) IN ({listed})"));
    }

    #[test]
    fn shape_sql_is_shape_of() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE p (width INTEGER, height INTEGER)")
            .unwrap();
        let mut sizes: Vec<(Option<u32>, Option<u32>)> = vec![(None, None), (Some(10), None), (None, Some(10))];
        for w in [
            0,
            1,
            9,
            10,
            11,
            50,
            89,
            90,
            91,
            99,
            100,
            101,
            109,
            110,
            111,
            199,
            200,
            201,
            4000,
            u32::MAX,
        ] {
            for h in [0, 1, 10, 50, 99, 100, 101, 200, u32::MAX] {
                sizes.push((Some(w), Some(h)));
            }
        }
        for (w, h) in &sizes {
            db.execute("INSERT INTO p VALUES (?, ?)", rusqlite::params![w, h])
                .unwrap();
        }
        for (shape, frag) in [
            (Shape::Panorama, PANORAMA),
            (Shape::Square, SQUARE),
            (Shape::Landscape, LANDSCAPE),
            (Shape::Portrait, PORTRAIT),
        ] {
            let got: Vec<(Option<u32>, Option<u32>)> = db
                .prepare(&format!("SELECT width, height FROM p WHERE {frag} ORDER BY rowid"))
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let want: Vec<_> = sizes
                .iter()
                .copied()
                .filter(|(w, h)| w.zip(*h).and_then(|(w, h)| shape_of(w, h)) == Some(shape))
                .collect();
            assert_eq!(got, want, "{shape:?}");
        }
    }

    #[test]
    fn added_bounds() {
        let tz = now().time_zone().clone();
        let d = jiff::civil::date(2026, 11, 30);
        let start = midnight(d, &tz);
        assert_eq!(
            start,
            1_795_993_200 * 1_000_000_000,
            "23:00 UTC the day before, at +01:00"
        );
        let sql = pictures_sql(&parse("added<=2026-11-30").unwrap(), &PictureScope::Library, &now());
        assert_eq!(sql.params[0], Value::Integer(start + 86_400 * 1_000_000_000));
        let sql = pictures_sql(&parse("added:9999999d").unwrap(), &PictureScope::Library, &now());
        assert!(matches!(sql.params[0], Value::Integer(_)));
        let far = jiff::civil::date(9999, 12, 31);
        assert_eq!(midnight(far, &tz), i64::MAX);
    }
}

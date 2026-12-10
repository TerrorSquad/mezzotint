//! What JS does with a string where reading HTTP headers leans on it: `\s` and `trim()`, `Number(s)` and V8's
//! `Date.parse(s)`. Retry-After can be any text a server sends, and V8 reads odd text as a date
//! ("key_name-1" is 1 January 2001), so the date parser follows V8's (src/date/dateparser-inl.h).

/// JS whitespace (`\s`, `trim()`): Unicode White_Space without U+0085, plus the BOM.
pub fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// JS's `Number(v)` for a value that crossed the bridge as JSON (NaN, Infinity and -0 arrive as `{"$num": ...}`).
pub fn to_number(v: &serde_json::Value) -> f64 {
    use serde_json::Value;
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::Object(o) if o.len() == 1 && o.contains_key("$num") => match o["$num"].as_str() {
            Some("Infinity") => f64::INFINITY,
            Some("-Infinity") => f64::NEG_INFINITY,
            Some("-0") => -0.0,
            _ => f64::NAN,
        },
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::String(s) => js_number(s),
        // an array reads as its joined text: [] is "", [x] is x
        Value::Array(a) if a.is_empty() => 0.0,
        Value::Array(a) if a.len() == 1 => match &a[0] {
            Value::Null => 0.0,
            Value::Bool(_) | Value::Object(_) => f64::NAN,
            x => to_number(x),
        },
        _ => f64::NAN,
    }
}

/// `Number(s)` for a string.
pub fn js_number(s: &str) -> f64 {
    let s = js_trim(s);
    if s.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = s.strip_prefix(prefix) {
            if digits.is_empty() {
                return f64::NAN;
            }
            // ponytail: f64 accumulation rounds past 2^53, where JS rounds once; no real header is that long
            return digits
                .chars()
                .try_fold(0.0, |n, c| {
                    c.to_digit(radix).map(|d| n * f64::from(radix) + f64::from(d))
                })
                .unwrap_or(f64::NAN);
        }
    }
    let unsigned = s.strip_prefix(['+', '-']).unwrap_or(s);
    if unsigned == "Infinity" {
        return if s.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    // Rust's parser also takes "inf" and "nan"; JS's decimal literal starts with a digit or a dot
    if !unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return f64::NAN;
    }
    s.parse().unwrap_or(f64::NAN)
}

// --- Date.parse ---------------------------------------------------------------------------------

const NONE: i64 = i64::MIN;

#[derive(Clone, Copy, PartialEq)]
enum Word {
    Month(i64),
    AmPm(i64),
    Zone(i64),
    TimeSeparator,
    Unknown,
}

#[derive(Clone, Copy, PartialEq)]
enum Token {
    Number { value: i64, length: usize },
    Symbol(char),
    Word { word: Word, length: usize },
    Space,
    Unknown,
    End,
    Invalid,
}

impl Token {
    fn is_number(self) -> bool {
        matches!(self, Token::Number { .. })
    }
    fn number(self) -> i64 {
        match self {
            Token::Number { value, .. } => value,
            _ => 0,
        }
    }
    fn is_fixed_number(self, n: usize) -> bool {
        matches!(self, Token::Number { length, .. } if length == n)
    }
    fn sign(self) -> Option<i64> {
        match self {
            Token::Symbol('+') => Some(1),
            Token::Symbol('-') => Some(-1),
            _ => None,
        }
    }
    fn is_z(self) -> bool {
        matches!(
            self,
            Token::Word {
                word: Word::Zone(0),
                length: 1
            }
        )
    }
}

const WORDS: [(&str, Word); 24] = [
    ("jan", Word::Month(1)),
    ("feb", Word::Month(2)),
    ("mar", Word::Month(3)),
    ("apr", Word::Month(4)),
    ("may", Word::Month(5)),
    ("jun", Word::Month(6)),
    ("jul", Word::Month(7)),
    ("aug", Word::Month(8)),
    ("sep", Word::Month(9)),
    ("oct", Word::Month(10)),
    ("nov", Word::Month(11)),
    ("dec", Word::Month(12)),
    ("am", Word::AmPm(0)),
    ("pm", Word::AmPm(12)),
    ("ut", Word::Zone(0)),
    ("utc", Word::Zone(0)),
    ("z", Word::Zone(0)),
    ("gmt", Word::Zone(0)),
    ("cdt", Word::Zone(-5)),
    ("cst", Word::Zone(-6)),
    ("edt", Word::Zone(-4)),
    ("est", Word::Zone(-5)),
    ("mdt", Word::Zone(-6)),
    ("mst", Word::Zone(-7)),
];
const MORE_WORDS: [(&str, Word); 3] = [
    ("pdt", Word::Zone(-7)),
    ("pst", Word::Zone(-8)),
    ("t", Word::TimeSeparator),
];

/// V8's KeywordTable::Lookup: the first three characters, lowered by `| 0x20`; only a month may be
/// longer than its keyword.
fn lookup(prefix: &[u32; 3], length: usize) -> Word {
    for (name, word) in WORDS.iter().chain(MORE_WORDS.iter()) {
        let mut key = [0u32; 3];
        for (k, c) in key.iter_mut().zip(name.chars()) {
            *k = c as u32;
        }
        if key == *prefix && (length <= 3 || matches!(word, Word::Month(_))) {
            return *word;
        }
    }
    Word::Unknown
}

struct Scanner {
    chars: Vec<char>,
    pos: usize,
    next: Token,
}

impl Scanner {
    fn new(s: &str) -> Self {
        let mut scanner = Scanner {
            chars: s.chars().collect(),
            pos: 0,
            next: Token::End,
        };
        scanner.next = scanner.scan();
        scanner
    }
    fn ch(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }
    fn scan(&mut self) -> Token {
        let start = self.pos;
        let Some(c) = self.ch() else {
            return Token::End;
        };
        if c.is_ascii_digit() {
            // leading zeros count towards the length, not the value; digits past nine are dropped
            while self.ch() == Some('0') {
                self.pos += 1;
            }
            let (mut value, mut digits) = (0i64, 0);
            while let Some(d) = self.ch().and_then(|c| c.to_digit(10)) {
                if digits < 9 {
                    value = value * 10 + i64::from(d);
                }
                digits += 1;
                self.pos += 1;
            }
            return Token::Number {
                value,
                length: self.pos - start,
            };
        }
        if matches!(c, ':' | '-' | '+' | '.' | ')') {
            self.pos += 1;
            return Token::Symbol(c);
        }
        if c >= 'A' && !is_js_space(c) {
            let mut prefix = [0u32; 3];
            while let Some(c) = self.ch().filter(|&c| c >= 'A' && !is_js_space(c)) {
                if self.pos - start < 3 {
                    prefix[self.pos - start] = c as u32 | 0x20;
                }
                self.pos += 1;
            }
            let length = self.pos - start;
            return Token::Word {
                word: lookup(&prefix, length),
                length,
            };
        }
        if is_js_space(c) {
            while self.ch().is_some_and(is_js_space) {
                self.pos += 1;
            }
            return Token::Space;
        }
        if c == '(' {
            let mut balance = 0;
            loop {
                match self.ch() {
                    Some(')') => balance -= 1,
                    Some('(') => balance += 1,
                    _ => {}
                }
                self.pos += 1;
                if balance <= 0 || self.ch().is_none() {
                    break;
                }
            }
            return Token::Unknown;
        }
        self.pos += 1;
        Token::Unknown
    }
    fn peek(&self) -> Token {
        self.next
    }
    fn take(&mut self) -> Token {
        let token = self.next;
        self.next = self.scan();
        token
    }
    fn skip(&mut self, c: char) -> bool {
        if self.next == Token::Symbol(c) {
            self.take();
            true
        } else {
            false
        }
    }
}

fn between(x: i64, lo: i64, hi: i64) -> bool {
    (lo..=hi).contains(&x)
}

#[derive(Default)]
struct Day {
    comp: Vec<i64>,
    named_month: Option<i64>,
    iso: bool,
}

impl Day {
    fn add(&mut self, n: i64) -> bool {
        if self.comp.len() == 3 {
            return false;
        }
        self.comp.push(n);
        true
    }
    /// Year, 0-based month and day.
    fn write(&mut self) -> Option<(i64, i64, i64)> {
        if self.comp.is_empty() {
            return None;
        }
        // Day and month default to 1. V8's checks for fewer parts come after this fill, so they never hold.
        self.comp.resize(3, 1);
        let c = &self.comp;
        let (mut year, month, day) = match self.named_month {
            None if self.iso || !between(c[0], 1, 31) => (c[0], c[1], c[2]),
            None => (c[2], c[0], c[1]),
            Some(month) if !between(c[0], 1, 31) => (c[0], month, c[1]),
            Some(month) => (c[1], month, c[0]),
        };
        if !self.iso {
            if between(year, 0, 49) {
                year += 2000;
            } else if between(year, 50, 99) {
                year += 1900;
            }
        }
        // V8 keeps the year in a small integer
        if !between(year, -(1 << 30), (1 << 30) - 1) || !between(month, 1, 12) || !between(day, 1, 31) {
            return None;
        }
        Some((year, month - 1, day))
    }
}

struct Time {
    comp: Vec<i64>,
    hour_offset: Option<i64>,
}

impl Time {
    fn is_empty(&self) -> bool {
        self.comp.is_empty()
    }
    fn expecting(&self, n: i64) -> bool {
        match self.comp.len() {
            1 | 2 => between(n, 0, 59),
            3 => between(n, 0, 999),
            _ => false,
        }
    }
    fn add(&mut self, n: i64) -> bool {
        if self.comp.len() == 4 {
            return false;
        }
        self.comp.push(n);
        true
    }
    fn add_final(&mut self, n: i64) -> bool {
        if !self.add(n) {
            return false;
        }
        self.comp.resize(4, 0);
        true
    }
    /// Milliseconds into the day.
    fn write(&mut self) -> Option<i64> {
        self.comp.resize(4, 0);
        let (mut hour, minute, second, ms) = (self.comp[0], self.comp[1], self.comp[2], self.comp[3]);
        if let Some(offset) = self.hour_offset {
            if !between(hour, 0, 12) {
                return None;
            }
            hour = hour % 12 + offset;
        }
        let valid = between(hour, 0, 23) && between(minute, 0, 59) && between(second, 0, 59) && between(ms, 0, 999);
        // a 24th hour is allowed when the rest is 0
        if !valid && (hour != 24 || minute != 0 || second != 0 || ms != 0) {
            return None;
        }
        Some(((hour * 60 + minute) * 60 + second) * 1000 + ms)
    }
}

struct Zone {
    sign: i64,
    hour: i64,
    minute: i64,
}

impl Zone {
    fn set(&mut self, hours: i64) {
        self.sign = if hours < 0 { -1 } else { 1 };
        self.hour = hours * self.sign;
        self.minute = 0;
    }
    fn expecting(&self, n: i64) -> bool {
        self.hour != NONE && self.minute == NONE && between(n, 0, 59)
    }
    fn is_utc(&self) -> bool {
        self.hour == 0 && self.minute == 0
    }
    fn is_empty(&self) -> bool {
        self.hour == NONE
    }
    /// The offset from UTC in seconds; None means local time.
    fn write(&self) -> Result<Option<i64>, ()> {
        if self.sign == NONE {
            return Ok(None);
        }
        let hour = if self.hour == NONE { 0 } else { self.hour };
        let minute = if self.minute == NONE { 0 } else { self.minute };
        let total = hour * 3600 + minute * 60;
        if !between(total, 0, (1 << 30) - 1) {
            return Err(());
        }
        Ok(Some(total * self.sign))
    }
}

fn milliseconds(token: Token) -> i64 {
    let Token::Number { value, length } = token else {
        return 0;
    };
    match length {
        1 => value * 100,
        2 => value * 10,
        3 => value,
        _ => value / 10i64.pow(length.min(9) as u32 - 3),
    }
}

/// V8's ParseES5DateTime: an ISO date, else the token the legacy parser goes on from.
fn es5(s: &mut Scanner, day: &mut Day, time: &mut Time, tz: &mut Zone) -> Token {
    if let Some(sign) = s.peek().sign() {
        let sign_token = s.take();
        if !s.peek().is_fixed_number(6) {
            return sign_token;
        }
        let year = s.take().number();
        if sign < 0 && year == 0 {
            return sign_token;
        }
        day.add(sign * year);
    } else if s.peek().is_fixed_number(4) {
        day.add(s.take().number());
    } else {
        return s.take();
    }
    if s.skip('-') {
        if !s.peek().is_fixed_number(2) || !between(s.peek().number(), 1, 12) {
            return s.take();
        }
        day.add(s.take().number());
        if s.skip('-') {
            if !s.peek().is_fixed_number(2) || !between(s.peek().number(), 1, 31) {
                return s.take();
            }
            day.add(s.take().number());
        }
    }
    if !matches!(
        s.peek(),
        Token::Word {
            word: Word::TimeSeparator,
            ..
        }
    ) {
        if s.peek() != Token::End {
            return s.take();
        }
    } else {
        s.take();
        if !s.peek().is_fixed_number(2) || !between(s.peek().number(), 0, 24) {
            return Token::Invalid;
        }
        let hour_is_24 = s.peek().number() == 24;
        time.add(s.take().number());
        if !s.skip(':') {
            return Token::Invalid;
        }
        if !s.peek().is_fixed_number(2) || !between(s.peek().number(), 0, 59) || (hour_is_24 && s.peek().number() > 0) {
            return Token::Invalid;
        }
        time.add(s.take().number());
        if s.skip(':') {
            if !s.peek().is_fixed_number(2)
                || !between(s.peek().number(), 0, 59)
                || (hour_is_24 && s.peek().number() > 0)
            {
                return Token::Invalid;
            }
            time.add(s.take().number());
            if s.skip('.') {
                if !s.peek().is_number() || (hour_is_24 && s.peek().number() > 0) {
                    return Token::Invalid;
                }
                time.add(milliseconds(s.take()));
            }
        }
        if s.peek().is_z() {
            s.take();
            tz.set(0);
        } else if let Some(sign) = s.peek().sign() {
            s.take();
            tz.sign = sign;
            if s.peek().is_fixed_number(4) {
                let hourmin = s.take().number();
                let (hour, minute) = (hourmin / 100, hourmin % 100);
                if !between(hour, 0, 23) || !between(minute, 0, 59) {
                    return Token::Invalid;
                }
                tz.hour = hour;
                tz.minute = minute;
            } else {
                if !s.peek().is_fixed_number(2) || !between(s.peek().number(), 0, 23) {
                    return Token::Invalid;
                }
                tz.hour = s.take().number();
                if !s.skip(':') {
                    return Token::Invalid;
                }
                if !s.peek().is_fixed_number(2) || !between(s.peek().number(), 0, 59) {
                    return Token::Invalid;
                }
                tz.minute = s.take().number();
            }
        }
        if s.peek() != Token::End {
            return Token::Invalid;
        }
    }
    // date-only forms are UTC
    if tz.is_empty() && time.is_empty() {
        tz.set(0);
    }
    day.iso = true;
    Token::End
}

/// `Date.parse(s)`, NaN where V8 can't read it.
// ponytail: a date without a zone is read as UTC, Retry-After dates carry GMT
pub fn date_parse(text: &str) -> f64 {
    parse(text).unwrap_or(f64::NAN)
}

fn parse(text: &str) -> Option<f64> {
    let mut s = Scanner::new(text);
    let mut day = Day::default();
    let mut time = Time {
        comp: vec![],
        hour_offset: None,
    };
    let mut tz = Zone {
        sign: NONE,
        hour: NONE,
        minute: NONE,
    };
    let mut token = es5(&mut s, &mut day, &mut time, &mut tz);
    if token == Token::Invalid {
        return None;
    }
    let mut has_number = !day.comp.is_empty();
    while token != Token::End {
        match token {
            Token::Number { value: n, .. } => {
                has_number = true;
                if s.skip(':') {
                    if s.skip(':') {
                        if !time.is_empty() {
                            return None;
                        }
                        time.add(n);
                        time.add(0);
                    } else {
                        if !time.add(n) {
                            return None;
                        }
                        if s.peek() == Token::Symbol('.') {
                            s.take();
                        }
                    }
                } else if s.skip('.') && time.expecting(n) {
                    time.add(n);
                    if !s.peek().is_number() {
                        return None;
                    }
                    let ms = milliseconds(s.take());
                    if ms < 0 {
                        return None;
                    }
                    time.add_final(ms);
                } else if tz.expecting(n) {
                    tz.minute = n;
                } else if time.expecting(n) {
                    time.add_final(n);
                    // the time ends at the end, a space, "Z" or a sign
                    let peek = s.peek();
                    if peek != Token::End && peek != Token::Space && !peek.is_z() && peek.sign().is_none() {
                        return None;
                    }
                } else {
                    if !day.add(n) {
                        return None;
                    }
                    s.skip('-');
                }
            }
            Token::Word { word, .. } => match word {
                Word::AmPm(offset) if !time.is_empty() => time.hour_offset = Some(offset),
                Word::Month(month) => {
                    day.named_month = Some(month);
                    s.skip('-');
                }
                Word::Zone(hours) if has_number => tz.set(hours),
                _ => {
                    // words are ignored before the first number, and must be apart from it
                    if has_number || s.peek().is_number() {
                        return None;
                    }
                }
            },
            Token::Symbol(c @ ('+' | '-')) if tz.is_utc() || !time.is_empty() => {
                // a UTC offset, only after UTC or a time
                tz.sign = if c == '-' { -1 } else { 1 };
                let (mut n, mut length) = (0, 0);
                if let Token::Number { value, length: l } = s.peek() {
                    s.take();
                    n = value;
                    length = l;
                }
                has_number = true;
                if s.peek() == Token::Symbol(':') {
                    tz.hour = n;
                    tz.minute = NONE;
                } else if length == 1 || length == 2 {
                    tz.hour = n;
                    tz.minute = 0;
                } else if length == 3 || length == 4 {
                    tz.hour = n / 100;
                    tz.minute = n % 100;
                } else {
                    return None;
                }
            }
            Token::Symbol('+' | '-' | ')') if has_number => return None,
            _ => {}
        }
        token = s.take();
    }
    let (year, month, date) = day.write()?;
    let ms = time.write()?;
    let offset = tz.write().ok()?;
    let t = make_day(year, month, date) * 86_400_000.0 + ms as f64 - offset.unwrap_or(0) as f64 * 1000.0;
    // TimeClip
    (t.abs() <= 8.64e15).then_some(t)
}

/// Days since 1970-01-01 (ECMAScript MakeDay, proleptic Gregorian).
fn make_day(year: i64, month: i64, date: i64) -> f64 {
    let y = year + month.div_euclid(12);
    let m = month.rem_euclid(12);
    // days from civil (Howard Hinnant), with March as the first month of the year
    let (y, m) = if m < 2 { (y - 1, m + 10) } else { (y, m - 2) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468 + date - 1) as f64
}

#[cfg(test)]
mod tests {
    use super::{date_parse, js_number};

    #[test]
    fn numbers_as_js_reads_them() {
        assert_eq!(js_number(" 30 "), 30.0);
        assert_eq!(js_number(""), 0.0);
        assert_eq!(js_number("0x10"), 16.0);
        assert_eq!(js_number("1e1"), 10.0);
        assert_eq!(js_number("-Infinity"), f64::NEG_INFINITY);
        assert!(js_number("inf").is_nan());
        assert!(js_number("1e").is_nan());
        assert!(js_number("-0x10").is_nan());
    }

    #[test]
    fn dates_as_v8_reads_them() {
        assert_eq!(date_parse("Wed, 21 Oct 2015 07:28:00 GMT"), 1_445_412_480_000.0);
        assert_eq!(date_parse("Wednesday, 21-Oct-15 07:28:00 GMT"), 1_445_412_480_000.0);
        assert_eq!(date_parse("Wed Oct 21 07:28:00 2015"), 1_445_412_480_000.0);
        assert_eq!(date_parse("2015-10-21T07:28:00Z"), 1_445_412_480_000.0);
        assert_eq!(date_parse("2015-10-21T09:28:00+02:00"), 1_445_412_480_000.0);
        assert_eq!(date_parse("key_name-1"), 978_307_200_000.0);
        assert!(date_parse("soon").is_nan());
        assert!(date_parse("").is_nan());
    }

    // A date with no zone is read as UTC (not local time), as the tests pin.
    #[test]
    fn zone_less_dates_are_utc() {
        assert_eq!(date_parse("Oct 21 2015 07:28:00"), 1_445_412_480_000.0);
        assert_eq!(date_parse("2015-10-21T07:28:00"), 1_445_412_480_000.0);
        assert_eq!(date_parse("Wed Oct 21 07:28:00 2015"), 1_445_412_480_000.0);
    }
}

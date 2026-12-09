//! What arrives from outside: `stillroom://send?urls=…` links (from the "Send to Stillroom" bookmarklet, through the
//! OS) and bare addresses on the command line. Any web page can open such a link, so everything here is hostile
//! input: only `http` / `https` addresses are kept, the rest is counted and never shown, and the size is capped.
//! Nothing here acts on what arrives; the arrivals panel waits for a click.

use std::collections::HashSet;
use url::Url;

/// The URL scheme Stillroom opens (`stillroom://send?urls=…`) and its app id.
pub const SCHEME: &str = "stillroom";

/// At most this many addresses per arrival; the rest are counted as ignored.
pub const MAX_ADDRESSES: usize = 1000;
/// At most this much text per arrival (1 MiB); a link over it is ignored whole.
pub const MAX_TEXT: usize = 1 << 20;
/// A longer address is dropped and counted: no gallery address is this long, and a huge one would only fill the
/// panel.
pub const MAX_ADDRESS: usize = 8 << 10;

/// What one arrival brought: the addresses to show, and how many things were dropped.
#[derive(Debug, Default, PartialEq)]
pub struct Arrival {
    pub addresses: Vec<String>,
    pub ignored: usize,
}

impl Arrival {
    /// Keeps `url` unless it was seen already; over the cap it is counted instead.
    fn keep(&mut self, url: String, seen: &mut HashSet<String>) {
        if seen.contains(&url) {
            return;
        }
        if self.addresses.len() >= MAX_ADDRESSES {
            self.ignored += 1;
            return;
        }
        seen.insert(url.clone());
        self.addresses.push(url);
    }

    /// Adds another arrival to this one: its addresses once each, still no more than `MAX_ADDRESSES` in all, and its
    /// ignored counted. Arrivals waiting (behind the cover, for a locked library) are held this way, so a flood of
    /// them can't grow without bound.
    pub fn merge(&mut self, other: Arrival) {
        let mut seen: HashSet<String> = self.addresses.iter().cloned().collect();
        self.ignored += other.ignored;
        for u in other.addresses {
            self.keep(u, &mut seen);
        }
    }

    /// Nothing to show: no addresses and nothing dropped (an arrival that only brings the window forward).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.addresses.is_empty() && self.ignored == 0
    }
}

/// The address, written out by the URL parser (so nothing odd is shown as typed), when it is `http` or `https`,
/// at most `MAX_ADDRESS` long, and carries no user name or password: `https://bank.com@evil.org/` reads as one
/// site and goes to another.
fn web_address(text: &str) -> Option<String> {
    Url::parse(text)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none())
        .map(String::from)
        .filter(|u| u.len() <= MAX_ADDRESS)
}

/// `stillroom`, in any case, as URL schemes are.
fn ours(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case(SCHEME)
}

/// The command line's arguments: `stillroom:` links and bare web addresses, deduplicated in first-seen order.
/// Anything else (an option, a `-psn_…` that old macOS launches add, another scheme) is counted as ignored.
#[must_use]
pub fn parse_args(args: &[String]) -> Arrival {
    let mut out = Arrival::default();
    let mut seen = HashSet::new();
    let mut text = 0usize;
    for arg in args {
        if text.saturating_add(arg.len()) > MAX_TEXT {
            out.ignored += 1;
            continue;
        }
        text += arg.len();
        if arg.split_once(':').is_some_and(|(scheme, _)| ours(scheme)) {
            let sent = parse_send(arg);
            out.ignored += sent.ignored;
            for u in sent.addresses {
                out.keep(u, &mut seen);
            }
        } else if let Some(u) = web_address(arg) {
            out.keep(u, &mut seen);
        } else {
            out.ignored += 1;
        }
    }
    out
}

/// A `stillroom://send?urls=<encodeURIComponent(addresses joined by spaces)>` link. Follows the reference's
/// `urlsFromHash`: the value is percent-decoded (so a `+` stays a `+`), split on whitespace, and only `http(s)`
/// addresses kept. A link that is too long, for another host or with no `urls` gives nothing and `ignored: 1`.
#[must_use]
pub fn parse_send(link: &str) -> Arrival {
    let refused = Arrival {
        addresses: Vec::new(),
        ignored: 1,
    };
    if link.len() > MAX_TEXT {
        return refused;
    }
    let Ok(u) = Url::parse(link) else { return refused };
    if !ours(u.scheme()) || u.host_str() != Some("send") || !matches!(u.path(), "" | "/") {
        return refused;
    }
    let Some(value) = u
        .query()
        .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("urls=")))
        .filter(|v| !v.is_empty())
    else {
        return refused;
    };
    // decodeURIComponent throws on what isn't UTF-8; here that is the whole link refused
    let Ok(text) = percent_encoding::percent_decode_str(value).decode_utf8() else {
        return refused;
    };
    let mut out = Arrival::default();
    let mut seen = HashSet::new();
    for token in text.split_whitespace() {
        match web_address(token) {
            Some(a) => out.keep(a, &mut seen),
            None => out.ignored += 1,
        }
    }
    out
}

/// Every http(s) address in free text (separated by whitespace, quotes, brackets or commas, trailing punctuation
/// trimmed), with `parse_args`'s rules and caps; the rest isn't counted as ignored (it's just text). An address the
/// rules drop (too long, a user name in it) and one over the cap are counted. Text over `MAX_TEXT` is ignored whole.
#[must_use]
pub fn parse_text(text: &str) -> Arrival {
    if text.len() > MAX_TEXT {
        return Arrival {
            addresses: Vec::new(),
            ignored: 1,
        };
    }
    let mut out = Arrival::default();
    let mut seen = HashSet::new();
    let apart = |c: char| c.is_whitespace() || "\"'`<>()[]{},|".contains(c);
    for token in text.split(apart) {
        // "see:https://…" or "(https://…": from where the address starts, whatever case its scheme is in
        let lower = token.to_ascii_lowercase();
        let Some(at) = ["https://", "http://"].iter().filter_map(|s| lower.find(s)).min() else {
            continue;
        };
        let candidate = token[at..].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        match web_address(candidate) {
            Some(a) => out.keep(a, &mut seen),
            None => out.ignored += 1,
        }
    }
    out
}

/// **Open a list of addresses…**: a text file read as `parse_text` reads a paste. At most `MAX_TEXT`: a bigger file
/// is refused whole, never half read. Its name never reaches the error.
pub fn read_list(path: &std::path::Path) -> Result<Arrival, String> {
    use std::io::Read as _;
    // a pipe or device would block the open itself: looked at first, opened without waiting, and looked at again
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err("That isn't a file".into());
    }
    let mut open = std::fs::OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut open, rustix::fs::OFlags::NONBLOCK.bits().cast_signed());
    let file = open.open(path).map_err(|_| "That file didn't open".to_string())?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err("That isn't a file".into());
    }
    let mut buf = Vec::new();
    file.take(MAX_TEXT as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| "That file didn't read".to_string())?;
    if buf.len() > MAX_TEXT {
        return Err(format!("That file is bigger than {} MB", MAX_TEXT >> 20));
    }
    Ok(parse_text(&String::from_utf8_lossy(&buf)))
}

/// A paste into the Downloads box that goes to the arrivals panel instead: more than one address, or addresses in
/// other text. One address alone (with or without spaces round it) stays in the box, as typed.
#[must_use]
pub fn paste_for_panel(pasted: &str) -> Option<Arrival> {
    let a = parse_text(pasted);
    let alone = a.addresses.len() == 1 && a.ignored == 0 && pasted.split_whitespace().count() == 1;
    (!a.is_empty() && !alone).then_some(a)
}

/// A favourites folder or organizer, which opens Find rather than downloading.
#[must_use]
pub fn is_list_page(url: &str) -> bool {
    crate::ports::list_pages::list_page_of(url).is_some()
}

#[cfg(test)]
mod tests {
    use super::{Arrival, MAX_ADDRESS, MAX_ADDRESSES, MAX_TEXT, parse_args, parse_send, parse_text, read_list};

    /// A named pipe picked as a list is refused, never waited on (opening one blocks until a writer comes).
    #[cfg(unix)]
    #[test]
    fn read_list_refuses_a_pipe() {
        let d = tempfile::tempdir().unwrap();
        let fifo = d.path().join("list.txt");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(read_list(&fifo)));
        let got = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("read_list never waits on a pipe");
        assert_eq!(got.map(|a| a.addresses), Err("That isn't a file".to_string()));
    }

    fn arrival(addresses: &[&str], ignored: usize) -> Arrival {
        Arrival {
            addresses: addresses.iter().map(|s| (*s).to_string()).collect(),
            ignored,
        }
    }

    /// `encodeURIComponent`, for building links as the bookmarklet does.
    fn enc(s: &str) -> String {
        percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
    }

    #[test]
    fn parse_send_table() {
        let one = format!("stillroom://send?urls={}", enc("https://a.com/g/1"));
        assert_eq!(parse_send(&one), arrival(&["https://a.com/g/1"], 0));
        let several = format!(
            "stillroom://send?urls={}",
            enc("https://a.com/g/1 https://a.com/g/2?x=1 https://a.com/g/1")
        );
        assert_eq!(
            parse_send(&several),
            arrival(&["https://a.com/g/1", "https://a.com/g/2?x=1"], 0),
            "deduplicated in order"
        );
        assert_eq!(
            parse_send("stillroom://send/?urls=http%3A%2F%2Fb.org%2Fx"),
            arrival(&["http://b.org/x"], 0)
        );
        assert_eq!(
            parse_send("STILLROOM://send?urls=https%3A%2F%2Fb.org%2Fx"),
            arrival(&["https://b.org/x"], 0)
        );
        // %20 splits; a raw + is percent-decoding's +, not a space (decodeURIComponent)
        assert_eq!(
            parse_send("stillroom://send?urls=https%3A%2F%2Fa.com%2F1%20https%3A%2F%2Fa.com%2F2"),
            arrival(&["https://a.com/1", "https://a.com/2"], 0)
        );
        assert_eq!(
            parse_send("stillroom://send?urls=https%3A%2F%2Fa.com%2F%3Fq%3Da+b"),
            arrival(&["https://a.com/?q=a+b"], 0)
        );
        // the wrong host, no urls, no value
        assert_eq!(
            parse_send("stillroom://other?urls=https%3A%2F%2Fa.com"),
            arrival(&[], 1)
        );
        assert_eq!(
            parse_send("stillroom://send/more?urls=https%3A%2F%2Fa.com"),
            arrival(&[], 1)
        );
        assert_eq!(parse_send("stillroom://send?u=https%3A%2F%2Fa.com"), arrival(&[], 1));
        assert_eq!(parse_send("stillroom://send"), arrival(&[], 1));
        assert_eq!(parse_send("stillroom://send?urls="), arrival(&[], 1));
        assert_eq!(parse_send("stillroom://send?urls"), arrival(&[], 1));
        assert_eq!(parse_send("https://send?urls=https%3A%2F%2Fa.com"), arrival(&[], 1));
        // another scheme is not ours; ours in any case is, from the command line too
        assert_eq!(parse_send("other://send?urls=https%3A%2F%2Fa.com"), arrival(&[], 1));
        assert_eq!(
            parse_args(&[format!("STILLROOM://send?urls={}", enc("https://a.com/g/2"))]),
            arrival(&["https://a.com/g/2"], 0)
        );
        // the scheme's case doesn't matter, but `send` is an opaque host (case kept), and only `send` is accepted
        assert_eq!(parse_send("stillroom://SEND?urls=https%3A%2F%2Fa.com"), arrival(&[], 1));
        // a user name or password before the host reads as one site and goes to another
        let userinfo = format!(
            "stillroom://send?urls={}",
            enc("https://bank.com@evil.org/g https://u:p@a.com/g https://a.com/ok")
        );
        assert_eq!(parse_send(&userinfo), arrival(&["https://a.com/ok"], 2));
        // other schemes inside the list are dropped and counted
        let mixed = format!(
            "stillroom://send?urls={}",
            enc("javascript:alert(1) https://a.com/g file:///etc/passwd ftp://x.org/y")
        );
        assert_eq!(parse_send(&mixed), arrival(&["https://a.com/g"], 3));
        // not UTF-8 once decoded
        assert_eq!(parse_send("stillroom://send?urls=%FF%FE"), arrival(&[], 1));
    }

    #[test]
    fn parse_args_table() {
        let args: Vec<String> = [
            &format!("stillroom://send?urls={}", enc("https://a.com/1 https://a.com/2")),
            "-psn_0_123",
            "https://a.com/2",
            "HTTPS://B.com/3",
            "ftp://c.org/4",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();
        assert_eq!(
            parse_args(&args),
            arrival(&["https://a.com/1", "https://a.com/2", "https://b.com/3"], 2)
        );
        assert_eq!(parse_args(&[]), Arrival::default());
    }

    #[test]
    fn caps_and_ignored() {
        let many: Vec<String> = (0..1500).map(|i| format!("https://a.com/g/{i}")).collect();
        let sent = parse_send(&format!("stillroom://send?urls={}", enc(&many.join(" "))));
        assert_eq!(sent.addresses.len(), MAX_ADDRESSES);
        assert_eq!(sent.addresses[999], "https://a.com/g/999", "the first ones are kept");
        assert_eq!(sent.ignored, 500);
        assert_eq!(parse_args(&many).ignored, 500);
        let huge = format!(
            "stillroom://send?urls=https%3A%2F%2Fa.com%2F{}",
            "x".repeat(2 * MAX_TEXT)
        );
        assert_eq!(parse_send(&huge), arrival(&[], 1), "ignored whole");
        assert_eq!(
            parse_args(&[huge, "https://a.com/1".into()]),
            arrival(&["https://a.com/1"], 1)
        );
        // one address over 8 KiB is dropped and counted; the rest of the link stands
        let long = format!("https://a.com/{}", "y".repeat(MAX_ADDRESS));
        let sent = parse_send(&format!(
            "stillroom://send?urls={}",
            enc(&format!("{long} https://a.com/2"))
        ));
        assert_eq!(sent, arrival(&["https://a.com/2"], 1));
        assert_eq!(parse_args(&[long]), arrival(&[], 1));
        // waiting arrivals merge into one, held to the cap
        let mut inbox = Arrival::default();
        for i in 0..1500 {
            inbox.merge(arrival(&[&format!("https://a.com/g/{i}")], 0));
        }
        inbox.merge(arrival(&["https://a.com/g/0"], 2));
        assert_eq!((inbox.addresses.len(), inbox.ignored), (MAX_ADDRESSES, 502));
    }

    #[test]
    fn parse_text_table() {
        let prose = "Look at https://a.com/g/1 and also <https://a.com/g/2>, then (https://a.com/g/3).\n\
                     \"https://a.com/g/4\" or HTTPS://B.com/g/5... see:https://a.com/g/6!";
        assert_eq!(
            parse_text(prose),
            arrival(
                &[
                    "https://a.com/g/1",
                    "https://a.com/g/2",
                    "https://a.com/g/3",
                    "https://a.com/g/4",
                    "https://b.com/g/5",
                    "https://a.com/g/6"
                ],
                0
            )
        );
        // a javascript: one and plain words aren't addresses: nothing counted; a user name in one is
        assert_eq!(
            parse_text("javascript:alert(1) hello ftp://x.org/a https://u:p@a.com/g https://a.com/ok"),
            arrival(&["https://a.com/ok"], 1)
        );
        assert_eq!(parse_text("no addresses here, just words."), Arrival::default());
        assert_eq!(
            parse_text("https://a.com/1\nhttps://a.com/1\n"),
            arrival(&["https://a.com/1"], 0),
            "once each"
        );
        // a query and a fragment stay whole
        assert_eq!(
            parse_text("https://a.com/g?id=1&p=2#top."),
            arrival(&["https://a.com/g?id=1&p=2#top"], 0)
        );
        let many: Vec<String> = (0..=MAX_ADDRESSES).map(|i| format!("https://a.com/g/{i}")).collect();
        let got = parse_text(&many.join(", "));
        assert_eq!((got.addresses.len(), got.ignored), (MAX_ADDRESSES, 1), "1001 capped");
        assert_eq!(parse_text(&"x".repeat(MAX_TEXT + 1)), arrival(&[], 1));
    }
}

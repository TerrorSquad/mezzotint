//! A flaky network on demand (M32, decision 5): requests whose path starts with a prefix get a `Fault` instead of
//! (or on top of) the site's answer, for a set number of requests or for good. `Site::fault` sets one.

use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

/// What a matching request gets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The connection closes before any answer.
    Drop,
    /// The answer waits this long before its first byte, then comes whole.
    StallFor(Duration),
    /// The answer comes `bytes` at a time with `every` between pieces (head and body alike).
    Trickle { bytes: usize, every: Duration },
    /// The head and the first `n` bytes of the body, then the connection is reset (a body cut off mid-way, its
    /// `Content-Length` promising more).
    ResetAfter(usize),
    /// This status (500 or 503, say) with an optional `Retry-After`, in place of the answer.
    Status { code: u16, retry_after: Option<String> },
    /// Bytes that aren't HTTP at all, then the connection closes.
    Garbage,
}

#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub(crate) prefix: String,
    pub(crate) fault: Fault,
    /// Requests it still takes (`None`: every one).
    pub(crate) left: Option<usize>,
}

/// The first rule that takes `path` now, counted down.
pub(crate) fn take(rules: &mut [Rule], path: &str) -> Option<Fault> {
    let rule = rules
        .iter_mut()
        .find(|r| path.starts_with(&r.prefix) && r.left != Some(0))?;
    if let Some(left) = &mut rule.left {
        *left -= 1;
    }
    Some(rule.fault.clone())
}

/// What `Fault::Garbage` sends.
pub(crate) const GARBAGE: &[u8] = b"\x00\xffNOT HTTP AT ALL\r\n\x1b[31m\r\n\r\n\xc3\x28";

/// `Fault::Status`'s answer.
pub(crate) fn status(fault: &Fault) -> Option<crate::Reply> {
    let Fault::Status { code, retry_after } = fault else {
        return None;
    };
    let mut r = crate::reply(*code, "the fake site's fault");
    if let Some(after) = retry_after {
        r.headers.push(("Retry-After", after.clone()));
    }
    Some(r)
}

/// The faults that come before any answer: `true` when the request is over (dropped, or answered with garbage).
pub(crate) async fn before(sock: &mut TcpStream, fault: Option<&Fault>) -> bool {
    match fault {
        Some(Fault::Drop) => true,
        Some(Fault::Garbage) => {
            let _ = sock.write_all(GARBAGE).await;
            let _ = sock.shutdown().await;
            true
        }
        Some(Fault::StallFor(d)) => {
            tokio::time::sleep(*d).await;
            false
        }
        _ => false,
    }
}

/// The answer's `head` and `body` sent as `fault` says: cut off by a reset, or a few bytes at a time.
pub(crate) async fn send(mut sock: TcpStream, mut head: Vec<u8>, body: &[u8], fault: &Fault) {
    match fault {
        Fault::ResetAfter(n) => {
            head.extend_from_slice(&body[..(*n).min(body.len())]);
            let _ = sock.write_all(&head).await;
            let _ = sock.flush().await;
            // SO_LINGER 0: the close is a reset, not an orderly end (it doesn't block: nothing is left to send)
            #[allow(deprecated)]
            let _ = sock.set_linger(Some(Duration::ZERO));
        }
        Fault::Trickle { bytes, every } => {
            head.extend_from_slice(body);
            for piece in head.chunks((*bytes).max(1)) {
                if sock.write_all(piece).await.is_err() || sock.flush().await.is_err() {
                    break;
                }
                tokio::time::sleep(*every).await;
            }
            let _ = sock.shutdown().await;
        }
        _ => {}
    }
}

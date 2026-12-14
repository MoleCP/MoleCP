//! RESP2 / RESP3 codec of the own `Redis` client (ADR 0054 addendum 2026-12-14, ADR 0064): `redis-cli` has no
//! official Windows build, so the app speaks the protocol itself over the module's tunnel. Pure – the socket lives in
//! `molecp-data` (`redis_client`). Only words that passed `redis::allowed` are encoded by the caller; this module never
//! decides what may be sent.
//!
//! Server answers are untrusted input: lengths are checked against the caller's byte cap before anything is
//! allocated, counts never pre-allocate more than a small buffer, nesting is limited.

/// Deepest nesting of arrays / maps accepted (`XINFO STREAM FULL` nests about 5 levels).
pub const MAX_DEPTH: usize = 32;

/// One protocol value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resp {
    /// `+OK` – a status line.
    Simple(Vec<u8>),
    /// `-ERR …` / `!<len>` – the server's error text.
    Error(String),
    /// `:42`
    Int(i64),
    /// `$<len>` – bytes; `$-1` (RESP2) is [`Resp::Null`].
    Bulk(Vec<u8>),
    /// `*<n>`, `~<n>` (set), `><n>` (push).
    Array(Vec<Resp>),
    /// `%<n>` – RESP3 map (`HGETALL`, `CONFIG GET`, `XINFO`).
    Map(Vec<(Resp, Resp)>),
    /// `_`, `$-1`, `*-1`.
    Null,
    /// `#t` / `#f`.
    Bool(bool),
    /// `,1.5` / `(123…` – kept as the server's text.
    Number(String),
    /// `=<len>` – the text after the 3-letter format and `:` (`INFO` in RESP3).
    Verbatim(Vec<u8>),
}

/// A command as RESP array of bulk strings (what every server reads, RESP2 or 3).
pub fn encode(words: &[Vec<u8>]) -> Vec<u8> {
    let mut out = format!("*{}\r\n", words.len()).into_bytes();
    for word in words {
        out.extend_from_slice(format!("${}\r\n", word.len()).as_bytes());
        out.extend_from_slice(word);
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// Why an answer could not be read – the connection is unusable afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// Not RESP (a TLS server, another service on the port, a broken answer).
    Invalid(String),
    /// A value larger than the byte cap.
    TooLarge,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(why) => write!(f, "the server's answer is not Redis protocol ({why})"),
            Self::TooLarge => f.write_str("the answer is too large"),
        }
    }
}

/// Reads one value from the start of `buf`: `Ok(Some((value, used bytes)))`, `Ok(None)` while the value is not
/// complete yet (read more), `Err` for anything that is not RESP or a length above `max_bytes`.
pub fn decode(buf: &[u8], max_bytes: usize) -> Result<Option<(Resp, usize)>, DecodeError> {
    let mut at = 0;
    match value(buf, &mut at, max_bytes, 0)? {
        Some(v) => Ok(Some((v, at))),
        None => Ok(None),
    }
}

fn invalid(why: impl Into<String>) -> DecodeError {
    DecodeError::Invalid(why.into())
}

/// The line from `at` up to CRLF (without it); `None` = incomplete.
fn line<'a>(buf: &'a [u8], at: &mut usize) -> Result<Option<&'a [u8]>, DecodeError> {
    let rest = &buf[*at..];
    let Some(end) = rest.windows(2).position(|w| w == b"\r\n") else {
        // a header line is short – a long run without CRLF is not RESP (an HTTP or TLS answer)
        return if rest.len() > 64 * 1024 {
            Err(invalid("line too long"))
        } else {
            Ok(None)
        };
    };
    *at += end + 2;
    Ok(Some(&rest[..end]))
}

fn number(text: &[u8]) -> Result<i64, DecodeError> {
    std::str::from_utf8(text)
        .ok()
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| invalid("bad number"))
}

/// A length / count: -1 = null, otherwise ≥ 0.
fn length(text: &[u8]) -> Result<Option<usize>, DecodeError> {
    match number(text)? {
        -1 => Ok(None),
        n => usize::try_from(n).map(Some).map_err(|_| invalid("bad length")),
    }
}

/// `len` bytes plus CRLF at `at`; `None` = incomplete.
fn blob(buf: &[u8], at: &mut usize, len: usize, max_bytes: usize) -> Result<Option<Vec<u8>>, DecodeError> {
    if len > max_bytes {
        return Err(DecodeError::TooLarge);
    }
    let end = at.checked_add(len).ok_or(DecodeError::TooLarge)?;
    if buf.len() < end + 2 {
        return Ok(None);
    }
    if &buf[end..end + 2] != b"\r\n" {
        return Err(invalid("missing line end"));
    }
    let data = buf[*at..end].to_vec();
    *at = end + 2;
    Ok(Some(data))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `n` values (arrays, sets, pushes); `None` = incomplete.
fn values(
    buf: &[u8],
    at: &mut usize,
    n: usize,
    max_bytes: usize,
    depth: usize,
) -> Result<Option<Vec<Resp>>, DecodeError> {
    // every element takes at least 3 bytes – a count beyond the cap is a lie, nothing is allocated for it
    if n > max_bytes / 3 {
        return Err(DecodeError::TooLarge);
    }
    let mut items = Vec::with_capacity(n.min(1024));
    for _ in 0..n {
        match value(buf, at, max_bytes, depth + 1)? {
            Some(v) => items.push(v),
            None => return Ok(None),
        }
    }
    Ok(Some(items))
}

fn value(buf: &[u8], at: &mut usize, max_bytes: usize, depth: usize) -> Result<Option<Resp>, DecodeError> {
    if depth > MAX_DEPTH {
        return Err(invalid("nested too deeply"));
    }
    let Some(&kind) = buf.get(*at) else {
        return Ok(None);
    };
    *at += 1;
    let Some(head) = line(buf, at)? else {
        return Ok(None);
    };
    let resp = match kind {
        b'+' => Resp::Simple(head.to_vec()),
        b'-' => Resp::Error(text(head)),
        b':' => Resp::Int(number(head)?),
        b'_' => Resp::Null,
        b'#' => match head {
            b"t" => Resp::Bool(true),
            b"f" => Resp::Bool(false),
            _ => return Err(invalid("bad boolean")),
        },
        b',' | b'(' => Resp::Number(text(head)),
        b'$' | b'!' | b'=' => {
            let Some(len) = length(head)? else {
                return Ok(Some(Resp::Null));
            };
            let Some(data) = blob(buf, at, len, max_bytes)? else {
                return Ok(None);
            };
            match kind {
                b'$' => Resp::Bulk(data),
                b'!' => Resp::Error(text(&data)),
                // `txt:` / `mkd:` – the format is dropped
                _ => Resp::Verbatim(data.get(4..).map(<[u8]>::to_vec).unwrap_or_default()),
            }
        }
        b'*' | b'~' | b'>' => {
            let Some(n) = length(head)? else {
                return Ok(Some(Resp::Null));
            };
            match values(buf, at, n, max_bytes, depth)? {
                Some(items) => Resp::Array(items),
                None => return Ok(None),
            }
        }
        b'%' | b'|' => {
            let n = length(head)?.ok_or_else(|| invalid("bad map size"))?;
            let pairs = n.checked_mul(2).ok_or(DecodeError::TooLarge)?;
            let Some(items) = values(buf, at, pairs, max_bytes, depth)? else {
                return Ok(None);
            };
            let mut items = items.into_iter();
            let mut map = Vec::with_capacity(n.min(1024));
            while let (Some(k), Some(v)) = (items.next(), items.next()) {
                map.push((k, v));
            }
            if kind == b'|' {
                // attributes describe the value that follows – only the value is kept
                return value(buf, at, max_bytes, depth);
            }
            Resp::Map(map)
        }
        other => return Err(invalid(format!("unknown type byte 0x{other:02x}"))),
    };
    Ok(Some(resp))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn one(input: &[u8]) -> Resp {
        let (v, used) = decode(input, 1 << 20).unwrap().unwrap();
        assert_eq!(used, input.len());
        v
    }

    #[test]
    fn encodes_bulk_arrays() {
        assert_eq!(
            encode(&[b"GET".to_vec(), b"a b\r\n".to_vec()]),
            b"*2\r\n$3\r\nGET\r\n$5\r\na b\r\n\r\n".to_vec()
        );
    }

    #[test]
    fn decodes_resp2_and_resp3() {
        assert_eq!(one(b"+PONG\r\n"), Resp::Simple(b"PONG".to_vec()));
        assert_eq!(one(b"-ERR nope\r\n"), Resp::Error("ERR nope".into()));
        assert_eq!(one(b":-3\r\n"), Resp::Int(-3));
        assert_eq!(one(b"$-1\r\n"), Resp::Null);
        assert_eq!(one(b"*-1\r\n"), Resp::Null);
        assert_eq!(one(b"$0\r\n\r\n"), Resp::Bulk(Vec::new()));
        assert_eq!(one(b"$4\r\na\r\nb\r\n"), Resp::Bulk(b"a\r\nb".to_vec()));
        assert_eq!(one(b"_\r\n"), Resp::Null);
        assert_eq!(one(b"#t\r\n"), Resp::Bool(true));
        assert_eq!(one(b",1.5\r\n"), Resp::Number("1.5".into()));
        assert_eq!(one(b"=8\r\ntxt:a\r\nb\r\n"), Resp::Verbatim(b"a\r\nb".to_vec()));
        assert_eq!(one(b"!3\r\nERR\r\n"), Resp::Error("ERR".into()));
        assert_eq!(
            one(b"*2\r\n$1\r\na\r\n:1\r\n"),
            Resp::Array(vec![Resp::Bulk(b"a".to_vec()), Resp::Int(1)])
        );
        assert_eq!(
            one(b"%1\r\n+k\r\n~1\r\n:2\r\n"),
            Resp::Map(vec![(Resp::Simple(b"k".to_vec()), Resp::Array(vec![Resp::Int(2)]))])
        );
        assert_eq!(one(b"|1\r\n+ttl\r\n:3\r\n:7\r\n"), Resp::Int(7));
    }

    #[test]
    fn waits_for_incomplete_values() {
        for input in [&b""[..], b"+PO", b"$5\r\nab", b"*2\r\n:1\r\n", b"%1\r\n+k\r\n"] {
            assert_eq!(decode(input, 1 << 20).unwrap(), None, "{input:?}");
        }
    }

    #[test]
    fn refuses_lies_and_foreign_protocols() {
        assert_eq!(decode(b"$100\r\n", 10), Err(DecodeError::TooLarge));
        assert_eq!(decode(b"*999999999999\r\n", 1 << 20), Err(DecodeError::TooLarge));
        assert!(matches!(decode(b"HTTP/1.1 400\r\n", 100), Err(DecodeError::Invalid(_))));
        assert!(matches!(decode(b"$3\r\nabcXX", 100), Err(DecodeError::Invalid(_))));
        assert!(matches!(decode(b":x\r\n", 100), Err(DecodeError::Invalid(_))));
        let deep = "*1\r\n".repeat(MAX_DEPTH + 2) + ":1\r\n";
        assert!(matches!(decode(deep.as_bytes(), 1 << 20), Err(DecodeError::Invalid(_))));
    }
}

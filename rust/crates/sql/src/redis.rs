//! `Redis` commands (ADR 0054): what the Data tab, the Query tab and AI assistants send to a `Redis` module.
//!
//! SECURITY-CRITICAL – one implementation for the Data tab, the Query tab and MCP (`15-coding.md`). `Redis` has no
//! read-only session: only the commands of [`READ_COMMANDS`] pass (with their read-only subcommands), one per
//! request. `KEYS` blocks the server, `EVAL`/`FCALL` (also the `_RO` variants) run scripts, blocking reads
//! (`BLPOP`, `XREAD`) never end – all refused. A read-only ACL user (`+@read -@dangerous`) is still recommended.
//!
//! Text is split like `redis-cli` does (words, "…" with `\x41`/`\n` escapes, '…'); what is sent is always
//! [`quote`]'s re-quoting of the checked words – the client reads exactly the words that were checked.

use crate::mongo::Doc as Value;

use std::fmt::Write as _;

use crate::read_only::Rejection;
use crate::tabular::TabularResult;

/// Commands that only read, with the subcommands allowed (empty = any arguments).
pub const READ_COMMANDS: &[(&str, &[&str])] = &[
    // keys
    ("EXISTS", &[]),
    ("TYPE", &[]),
    ("TTL", &[]),
    ("PTTL", &[]),
    ("EXPIRETIME", &[]),
    ("PEXPIRETIME", &[]),
    ("OBJECT", &["ENCODING", "FREQ", "IDLETIME", "REFCOUNT"]),
    ("MEMORY", &["USAGE"]),
    ("DBSIZE", &[]),
    ("SCAN", &[]),
    ("RANDOMKEY", &[]),
    ("DUMP", &[]),
    // strings
    ("GET", &[]),
    ("MGET", &[]),
    ("GETRANGE", &[]),
    ("SUBSTR", &[]),
    ("STRLEN", &[]),
    ("LCS", &[]),
    ("GETBIT", &[]),
    ("BITCOUNT", &[]),
    ("BITPOS", &[]),
    ("BITFIELD_RO", &[]),
    // hashes
    ("HGET", &[]),
    ("HMGET", &[]),
    ("HGETALL", &[]),
    ("HKEYS", &[]),
    ("HVALS", &[]),
    ("HLEN", &[]),
    ("HEXISTS", &[]),
    ("HSTRLEN", &[]),
    ("HSCAN", &[]),
    ("HRANDFIELD", &[]),
    ("HTTL", &[]),
    // lists
    ("LRANGE", &[]),
    ("LLEN", &[]),
    ("LINDEX", &[]),
    ("LPOS", &[]),
    // sets
    ("SMEMBERS", &[]),
    ("SCARD", &[]),
    ("SISMEMBER", &[]),
    ("SMISMEMBER", &[]),
    ("SSCAN", &[]),
    ("SRANDMEMBER", &[]),
    ("SINTER", &[]),
    ("SUNION", &[]),
    ("SDIFF", &[]),
    ("SINTERCARD", &[]),
    // sorted sets
    ("ZRANGE", &[]),
    ("ZRANGEBYSCORE", &[]),
    ("ZREVRANGE", &[]),
    ("ZREVRANGEBYSCORE", &[]),
    ("ZRANGEBYLEX", &[]),
    ("ZREVRANGEBYLEX", &[]),
    ("ZCARD", &[]),
    ("ZSCORE", &[]),
    ("ZMSCORE", &[]),
    ("ZRANK", &[]),
    ("ZREVRANK", &[]),
    ("ZCOUNT", &[]),
    ("ZLEXCOUNT", &[]),
    ("ZSCAN", &[]),
    ("ZRANDMEMBER", &[]),
    ("ZINTER", &[]),
    ("ZUNION", &[]),
    ("ZDIFF", &[]),
    ("ZINTERCARD", &[]),
    // streams
    ("XRANGE", &[]),
    ("XREVRANGE", &[]),
    ("XLEN", &[]),
    ("XINFO", &["STREAM", "GROUPS", "CONSUMERS"]),
    ("XPENDING", &[]),
    // geo
    ("GEOPOS", &[]),
    ("GEODIST", &[]),
    ("GEOHASH", &[]),
    ("GEOSEARCH", &[]),
    ("GEORADIUS_RO", &[]),
    ("GEORADIUSBYMEMBER_RO", &[]),
    // others
    ("SORT_RO", &[]),
    ("PFCOUNT", &[]),
    ("JSON.GET", &[]),
    ("JSON.MGET", &[]),
    ("JSON.TYPE", &[]),
    ("JSON.OBJKEYS", &[]),
    ("JSON.OBJLEN", &[]),
    ("JSON.ARRLEN", &[]),
    ("JSON.STRLEN", &[]),
    // server
    ("PING", &[]),
    ("TIME", &[]),
    ("INFO", &[]),
    ("LASTSAVE", &[]),
];

/// Why well-known commands are refused (a clearer message than "not allowed").
const REFUSED_WHY: &[(&str, &str)] = &[
    (
        "KEYS",
        "KEYS blocks the server on big databases – use SCAN 0 MATCH pattern COUNT 1000",
    ),
    ("EVAL", "scripts are not allowed (they may write)"),
    ("EVAL_RO", "scripts are not allowed"),
    ("EVALSHA", "scripts are not allowed (they may write)"),
    ("EVALSHA_RO", "scripts are not allowed"),
    ("FCALL", "functions are not allowed (they may write)"),
    ("FCALL_RO", "functions are not allowed"),
    ("XREAD", "XREAD may block – use XRANGE"),
    (
        "SELECT",
        "the database is chosen by the module (database login) – SELECT is not allowed",
    ),
    ("MONITOR", "MONITOR never ends"),
    ("SUBSCRIBE", "SUBSCRIBE never ends"),
    ("PSUBSCRIBE", "PSUBSCRIBE never ends"),
];

/// Commands that answer with text over several lines (`INFO`) – never part of a pipeline (one reply per line).
fn is_multiline(name: &str) -> bool {
    name == "INFO"
}

/// Splits a line like `redis-cli` (`sdssplitargs`): words separated by blanks, `"…"` with `\"`, `\\`, `\n`, `\r`,
/// `\t`, `\b`, `\a`, `\xHH`; `'…'` with `\'` only. A closing quote must be followed by a blank or the end.
pub fn split(line: &str) -> Result<Vec<Vec<u8>>, Rejection> {
    let bytes = line.as_bytes();
    let mut words = Vec::new();
    let mut i = 0;
    let n = bytes.len();
    loop {
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            return Ok(words);
        }
        let mut word = Vec::new();
        let mut in_double = false;
        let mut in_single = false;
        loop {
            if in_double {
                if i >= n {
                    return Err(Rejection::new("unterminated \"…\" string"));
                }
                if bytes[i] == b'\\' && i + 3 < n && bytes[i + 1] == b'x' {
                    let hex = std::str::from_utf8(&bytes[i + 2..i + 4]).unwrap_or("");
                    if let Ok(v) = u8::from_str_radix(hex, 16) {
                        word.push(v);
                        i += 4;
                        continue;
                    }
                }
                if bytes[i] == b'\\' && i + 1 < n {
                    word.push(match bytes[i + 1] {
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        b'b' => 8,
                        b'a' => 7,
                        other => other,
                    });
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    if i + 1 < n && !bytes[i + 1].is_ascii_whitespace() {
                        return Err(Rejection::new("a closing quote must be followed by a space"));
                    }
                    i += 1;
                    break;
                }
                word.push(bytes[i]);
                i += 1;
            } else if in_single {
                if i >= n {
                    return Err(Rejection::new("unterminated '…' string"));
                }
                if bytes[i] == b'\\' && i + 1 < n && bytes[i + 1] == b'\'' {
                    word.push(b'\'');
                    i += 2;
                    continue;
                }
                if bytes[i] == b'\'' {
                    if i + 1 < n && !bytes[i + 1].is_ascii_whitespace() {
                        return Err(Rejection::new("a closing quote must be followed by a space"));
                    }
                    i += 1;
                    break;
                }
                word.push(bytes[i]);
                i += 1;
            } else {
                if i >= n || bytes[i].is_ascii_whitespace() {
                    break;
                }
                match bytes[i] {
                    b'"' => in_double = true,
                    b'\'' => in_single = true,
                    other => word.push(other),
                }
                i += 1;
            }
        }
        words.push(word);
    }
}

/// A word for `redis-cli`'s input: plain when it is printable ASCII without quotes / backslashes / blanks, else
/// `"…"` with every other byte as `\xHH` – one reading only.
pub fn quote(word: &[u8]) -> String {
    let plain = !word.is_empty()
        && word
            .iter()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\'' | b'\\'));
    if plain {
        return String::from_utf8_lossy(word).into_owned();
    }
    let mut out = String::from("\"");
    for &b in word {
        if b.is_ascii_alphanumeric() || b" :_-.*/@#+=,;!?()[]{}<>|~^%&$".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "\\x{b:02x}");
        }
    }
    out.push('"');
    out
}

/// One checked command: the upper-case name and the words (name first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub words: Vec<Vec<u8>>,
}

impl Command {
    pub fn new(words: &[&[u8]]) -> Self {
        Self {
            words: words.iter().map(|w| w.to_vec()).collect(),
        }
    }

    pub fn name(&self) -> String {
        self.words
            .first()
            .map(|w| String::from_utf8_lossy(w).to_uppercase())
            .unwrap_or_default()
    }

    /// The line `redis-cli` reads.
    pub fn line(&self) -> String {
        self.words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" ")
    }

    pub fn is_multiline(&self) -> bool {
        is_multiline(&self.name())
    }
}

/// The read-only check of a `Redis` request (`read_only::check` for this engine): exactly one allowed command;
/// returns its canonical line.
pub fn check(text: &str) -> Result<String, Rejection> {
    parse(text).map(|c| c.line())
}

/// One command (blank lines and `#` comment lines ignored).
pub fn parse(text: &str) -> Result<Command, Rejection> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let [line] = lines.as_slice() else {
        return Err(Rejection::new(if lines.is_empty() {
            "nothing to run – write a command like HGETALL user:1"
        } else {
            "one command at a time – put the cursor on the line to run"
        }));
    };
    let line = line.strip_suffix(';').unwrap_or(line);
    let words = split(line)?;
    let command = Command { words };
    allowed(&command)?;
    Ok(command)
}

/// Is this command on the allowlist (with an allowed subcommand)?
pub fn allowed(command: &Command) -> Result<(), Rejection> {
    let name = command.name();
    if name.is_empty() {
        return Err(Rejection::new("nothing to run – write a command like HGETALL user:1"));
    }
    if let Some((_, why)) = REFUSED_WHY.iter().find(|(n, _)| *n == name) {
        return Err(Rejection::new(format!("{name} is not allowed: {why}")));
    }
    let Some((_, subcommands)) = READ_COMMANDS.iter().find(|(n, _)| *n == name) else {
        return Err(Rejection::new(format!(
            "{name} is not allowed – only read commands (GET, HGETALL, LRANGE, SMEMBERS, ZRANGE, XRANGE, SCAN, TYPE, \
             TTL, INFO, …)"
        )));
    };
    if !subcommands.is_empty() {
        let sub = command
            .words
            .get(1)
            .map(|w| String::from_utf8_lossy(w).to_uppercase())
            .unwrap_or_default();
        if !subcommands.contains(&sub.as_str()) {
            return Err(Rejection::new(format!(
                "{name} {sub} is not allowed – only {name} {}",
                subcommands.join(" / ")
            )));
        }
    }
    // ZRANGE … STORE does not exist, but GEOSEARCH has a STORE sibling with its own name – arguments never write.
    // SORT_RO / GEOSEARCH take no STORE argument; refuse it anyway so a server version that adds one cannot write.
    if command
        .words
        .iter()
        .skip(1)
        .any(|w| w.eq_ignore_ascii_case(b"STORE") || w.eq_ignore_ascii_case(b"STOREDIST"))
        && matches!(
            name.as_str(),
            "SORT_RO" | "GEOSEARCH" | "GEORADIUS_RO" | "GEORADIUSBYMEMBER_RO"
        )
    {
        return Err(Rejection::new(format!("{name} … STORE is not allowed")));
    }
    Ok(())
}

// MARK: Replies

/// One reply of `redis-cli --quoted-json`: JSON, an error, or raw text (`INFO`).
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Value(Value),
    Error(String),
    Text(String),
}

impl Reply {
    /// A reply line (pipelines: one per command).
    pub fn parse_line(line: &str) -> Self {
        if let Some(error) = line.strip_prefix("error:") {
            return match Value::parse_json(error) {
                Some(Value::String(s)) => Self::Error(s),
                _ => Self::Error(error.to_owned()),
            };
        }
        if let Some(error) = line.strip_prefix("(error) ") {
            return Self::Error(error.to_owned());
        }
        match Value::parse_json(line) {
            Some(v) => Self::Value(v),
            None => Self::Text(line.to_owned()),
        }
    }

    /// The whole output of a single command (`INFO` prints its text over several lines).
    pub fn parse_output(stdout: &str) -> Self {
        let trimmed = stdout.trim_end_matches(['\n', '\r']);
        if trimmed.lines().count() <= 1 {
            return Self::parse_line(trimmed);
        }
        Self::Text(trimmed.to_owned())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Value(Value::String(s)) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Value(Value::Number(n) | Value::String(n)) => n.parse().ok(),
            _ => None,
        }
    }
}

/// A server reply of the own client (`resp`) as the [`Reply`] the grids read – the same shapes `redis-cli --json`
/// printed: strings as text (`raw_keys`: in the `--quoted-json` form [`key_bytes`] reads back byte for byte), maps as
/// objects, `INFO`'s text as [`Reply::Text`].
pub fn reply_of(command: &Command, resp: crate::resp::Resp, raw_keys: bool) -> Reply {
    use crate::resp::Resp;
    match resp {
        Resp::Error(e) => Reply::Error(e),
        Resp::Verbatim(bytes) => Reply::Text(String::from_utf8_lossy(&bytes).replace("\r\n", "\n")),
        Resp::Bulk(bytes) if command.is_multiline() => {
            Reply::Text(String::from_utf8_lossy(&bytes).replace("\r\n", "\n"))
        }
        other => Reply::Value(doc_of(other, raw_keys)),
    }
}

fn doc_of(resp: crate::resp::Resp, raw_keys: bool) -> Value {
    use crate::resp::Resp;
    let text = |bytes: &[u8]| {
        if raw_keys {
            repr(bytes)
        } else {
            String::from_utf8_lossy(bytes).into_owned()
        }
    };
    match resp {
        Resp::Simple(b) | Resp::Bulk(b) | Resp::Verbatim(b) => Value::String(text(&b)),
        Resp::Error(e) => Value::String(e),
        Resp::Int(n) => Value::int(n),
        Resp::Null => Value::Null,
        Resp::Bool(b) => Value::Bool(b),
        // `inf` / `nan` are no JSON numbers
        Resp::Number(n) if n.parse::<f64>().is_ok_and(f64::is_finite) => Value::Number(n),
        Resp::Number(n) => Value::String(n),
        Resp::Array(items) => Value::Array(items.into_iter().map(|i| doc_of(i, raw_keys)).collect()),
        Resp::Map(pairs) => Value::Object(
            pairs
                .into_iter()
                .map(|(k, v)| {
                    let key = match doc_of(k, raw_keys) {
                        Value::String(s) | Value::Number(s) => s,
                        other => other.to_string(),
                    };
                    (key, doc_of(v, raw_keys))
                })
                .collect(),
        ),
    }
}

/// Bytes the way `redis-cli` shows them (`sdscatrepr` without the quotes) – [`key_bytes`] is the inverse.
pub fn repr(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            7 => out.push_str("\\a"),
            8 => out.push_str("\\b"),
            0x20..=0x7e => out.push(char::from(b)),
            _ => {
                let _ = write!(out, "\\x{b:02x}");
            }
        }
    }
    out
}

/// A grid cell: strings as they are (`redis-cli` shows other bytes as `\xHH`), numbers as text, nested arrays and maps
/// as compact JSON.
pub fn cell(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(s) | Value::Number(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        other => Some(other.to_string()),
    }
}

/// The reply of one command as a grid (Query tab, MCP): maps as field/value rows, flat arrays as one value per row,
/// arrays of arrays (ZRANGE WITHSCORES, XRANGE) as columns, `SCAN` with its next cursor, `INFO` as
/// section/field/value. `Err` = the server's error.
pub fn reply_table(command: &Command, reply: &Reply) -> Result<TabularResult, String> {
    let name = command.name();
    let one = |column: &str, value: Option<String>| TabularResult::new(vec![column.to_owned()], vec![vec![value]]);
    match reply {
        Reply::Error(e) => Err(e.clone()),
        Reply::Text(text) => Ok(info_table(text)),
        Reply::Value(Value::Object(map)) => {
            let (key, value) = if name == "HGETALL" || name.starts_with('H') {
                ("field", "value")
            } else {
                ("name", "value")
            };
            let rows = map.iter().map(|(k, v)| vec![Some(k.clone()), cell(v)]).collect();
            Ok(TabularResult::new(vec![key.into(), value.into()], rows))
        }
        Reply::Value(Value::Array(items)) if name.ends_with("SCAN") && items.len() == 2 => {
            let cursor = cell(&items[0]);
            let members = items[1].as_array().map(<[_]>::to_vec).unwrap_or_default();
            let (columns, rows): (Vec<String>, Vec<Vec<Option<String>>>) = match name.as_str() {
                "HSCAN" => (
                    vec!["field".into(), "value".into()],
                    members
                        .chunks(2)
                        .map(|p| p.iter().map(cell).collect::<Vec<_>>())
                        .collect(),
                ),
                "ZSCAN" => (
                    vec!["member".into(), "score".into()],
                    members
                        .chunks(2)
                        .map(|p| p.iter().map(cell).collect::<Vec<_>>())
                        .collect(),
                ),
                "SSCAN" => (vec!["member".into()], members.iter().map(|m| vec![cell(m)]).collect()),
                _ => (vec!["key".into()], members.iter().map(|m| vec![cell(m)]).collect()),
            };
            let mut columns = columns;
            columns.push("next cursor".into());
            let width = columns.len();
            let mut rows: Vec<Vec<Option<String>>> = rows
                .into_iter()
                .map(|mut r| {
                    r.resize(width - 1, None);
                    r.push(None);
                    r
                })
                .collect();
            if rows.is_empty() {
                rows.push(vec![None; width]);
            }
            if let Some(first) = rows.first_mut() {
                first[width - 1] = cursor;
            }
            Ok(TabularResult::new(columns, rows))
        }
        Reply::Value(Value::Array(items)) if !items.is_empty() && items.iter().all(|i| i.as_array().is_some()) => {
            let width = items
                .iter()
                .filter_map(Value::as_array)
                .map(<[_]>::len)
                .max()
                .unwrap_or(1);
            let columns: Vec<String> = match name.as_str() {
                n if n.starts_with('Z') && width == 2 => vec!["member".into(), "score".into()],
                "XRANGE" | "XREVRANGE" if width == 2 => vec!["id".into(), "fields".into()],
                _ => (1..=width).map(|i| i.to_string()).collect(),
            };
            let stream = matches!(name.as_str(), "XRANGE" | "XREVRANGE");
            let rows = items
                .iter()
                .filter_map(Value::as_array)
                .map(|inner| {
                    (0..width)
                        .map(|i| match inner.get(i) {
                            // stream entry fields: [f1, v1, f2, v2] → {"f1": v1, …}
                            Some(Value::Array(pairs)) if stream && i == 1 => Some(pairs_object(pairs).to_string()),
                            Some(v) => cell(v),
                            None => None,
                        })
                        .collect()
                })
                .collect();
            Ok(TabularResult::new(columns, rows))
        }
        Reply::Value(Value::Array(items)) => {
            let column = match name.as_str() {
                "MGET" | "HMGET" | "HVALS" | "LRANGE" | "SMEMBERS" | "SINTER" | "SUNION" | "SDIFF" => "value",
                "HKEYS" => "field",
                n if n.starts_with('Z') => "member",
                _ => "value",
            };
            Ok(TabularResult::new(
                vec!["#".into(), column.into()],
                items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| vec![Some((i + 1).to_string()), cell(v)])
                    .collect(),
            ))
        }
        Reply::Value(value) => Ok(one(&name.to_lowercase(), cell(value))),
    }
}

/// `["f1", "v1", "f2", "v2"]` → `{"f1": "v1", "f2": "v2"}`.
fn pairs_object(pairs: &[Value]) -> Value {
    Value::Object(
        pairs
            .chunks(2)
            .filter_map(|pair| match pair {
                [k, v] => Some((cell(k).unwrap_or_default(), v.clone())),
                _ => None,
            })
            .collect(),
    )
}

/// `INFO` text: `# Section` headers and `field:value` lines.
pub fn info_table(text: &str) -> TabularResult {
    let mut section = String::new();
    let mut rows = Vec::new();
    for line in text.lines().map(|l| l.trim_end_matches('\r')) {
        if let Some(name) = line.strip_prefix("# ") {
            name.clone_into(&mut section);
        } else if let Some((field, value)) = line.split_once(':') {
            rows.push(vec![
                Some(section.clone()),
                Some(field.to_owned()),
                Some(value.to_owned()),
            ]);
        } else if !line.is_empty() {
            rows.push(vec![Some(section.clone()), None, Some(line.to_owned())]);
        }
    }
    TabularResult::new(vec!["section".into(), "field".into(), "value".into()], rows)
}

// MARK: Key browser (Data tab, catalog)

/// Keys one browse reads at most (several `SCAN` rounds).
pub const BROWSE_MAX_KEYS: usize = 10_000;
/// `SCAN` rounds of one browse / count at most.
pub const SCAN_MAX_ROUNDS: usize = 200;
/// `COUNT` hint of each `SCAN` round.
pub const SCAN_COUNT: usize = 1000;
/// Elements of a hash / list / set / sorted set / stream shown in the value column.
pub const PREVIEW_ITEMS: usize = 50;
/// Bytes of a string value shown in the value column.
pub const PREVIEW_BYTES: usize = 4096;

/// `SCAN <cursor> MATCH <pattern> COUNT <n>`.
pub fn scan(cursor: &str, pattern: &str) -> Command {
    Command::new(&[
        b"SCAN",
        cursor.as_bytes(),
        b"MATCH",
        pattern.as_bytes(),
        b"COUNT",
        SCAN_COUNT.to_string().as_bytes(),
    ])
}

/// A `SCAN` reply: the next cursor ("0" = done) and the keys.
pub fn scan_reply(reply: &Reply) -> Option<(String, Vec<String>)> {
    let Reply::Value(Value::Array(items)) = reply else {
        return None;
    };
    let cursor = cell(items.first()?)?;
    let keys = items.get(1)?.as_array()?.iter().filter_map(cell).collect();
    Some((cursor, keys))
}

/// A key as `redis-cli --quoted-json` shows it (its `sdscatrepr` form without the quotes: `\\`, `\"`, `\n`, `\r`,
/// `\t`, `\a`, `\b`, other bytes – also UTF-8 – as `\xHH`) back to its bytes. `--json` would replace invalid UTF-8,
/// and such a key could not be read again.
pub fn key_bytes(shown: &str) -> Vec<u8> {
    let bytes = shown.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'\\' || i + 1 >= bytes.len() {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let escaped = match bytes[i + 1] {
            b'x' => bytes
                .get(i + 2..i + 4)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .map(|v| (v, 4)),
            b'n' => Some((b'\n', 2)),
            b'r' => Some((b'\r', 2)),
            b't' => Some((b'\t', 2)),
            b'a' => Some((7, 2)),
            b'b' => Some((8, 2)),
            b'\\' => Some((b'\\', 2)),
            b'"' => Some((b'"', 2)),
            _ => None,
        };
        if let Some((byte, len)) = escaped {
            out.push(byte);
            i += len;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// Glob pattern of the keys starting with `prefix` (`*`, `?`, `[`, `]`, `\` escaped).
pub fn prefix_pattern(prefix: &str) -> String {
    let mut out = String::new();
    for c in prefix.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('*');
    out
}

/// The "table" of a key in the catalog / Data tab sidebar: the part up to the first `:` as a pattern (`user:*`);
/// keys without `:` belong to `*` (every key).
pub fn key_group(key: &str) -> String {
    match key.split_once(':') {
        Some((head, _)) => prefix_pattern(&format!("{head}:")),
        None => "*".to_owned(),
    }
}

/// The commands that read type, TTL and memory of each key (one pipeline).
pub fn describe_commands(keys: &[Vec<u8>]) -> Vec<Command> {
    keys.iter()
        .flat_map(|k| {
            [
                Command::new(&[b"TYPE", k]),
                Command::new(&[b"PTTL", k]),
                Command::new(&[b"MEMORY", b"USAGE", k]),
            ]
        })
        .collect()
}

/// The command that previews a key's value, by its type (`None` = nothing to show).
pub fn preview_command(key: &[u8], kind: &str) -> Option<Command> {
    let n = PREVIEW_ITEMS.to_string();
    let last = (PREVIEW_ITEMS - 1).to_string();
    let end = (PREVIEW_BYTES - 1).to_string();
    Some(match kind {
        "string" => Command::new(&[b"GETRANGE", key, b"0", end.as_bytes()]),
        "hash" => Command::new(&[b"HSCAN", key, b"0", b"COUNT", n.as_bytes()]),
        "list" => Command::new(&[b"LRANGE", key, b"0", last.as_bytes()]),
        "set" => Command::new(&[b"SSCAN", key, b"0", b"COUNT", n.as_bytes()]),
        "zset" => Command::new(&[b"ZRANGE", key, b"0", last.as_bytes(), b"WITHSCORES"]),
        "stream" => Command::new(&[b"XRANGE", key, b"-", b"+", b"COUNT", n.as_bytes()]),
        "ReJSON-RL" => Command::new(&[b"JSON.GET", key]),
        _ => return None,
    })
}

/// The number of elements of a key, by its type (`None` = a string or unknown type).
pub fn size_command(key: &[u8], kind: &str) -> Option<Command> {
    let name: &[u8] = match kind {
        "string" => b"STRLEN",
        "hash" => b"HLEN",
        "list" => b"LLEN",
        "set" => b"SCARD",
        "zset" => b"ZCARD",
        "stream" => b"XLEN",
        _ => return None,
    };
    Some(Command::new(&[name, key]))
}

/// A previewed value as the grid shows it: a string as it is, collections as JSON (hash/stream as objects).
pub fn preview_text(kind: &str, reply: &Reply) -> Option<String> {
    let Reply::Value(value) = reply else {
        return match reply {
            Reply::Error(e) => Some(format!("(error) {e}")),
            Reply::Text(t) => Some(t.clone()),
            Reply::Value(_) => None,
        };
    };
    match (kind, value) {
        ("hash", Value::Array(items)) if items.len() == 2 => {
            let flat = items[1].as_array().map(<[_]>::to_vec).unwrap_or_default();
            Some(pairs_object(&flat).to_string())
        }
        ("set", Value::Array(items)) if items.len() == 2 => Some(items[1].to_string()),
        ("stream", Value::Array(entries)) => {
            let rows: Vec<Value> = entries
                .iter()
                .filter_map(Value::as_array)
                .map(|e| {
                    let id = e.first().cloned().unwrap_or(Value::Null);
                    let fields = e.get(1).and_then(Value::as_array).map_or(Value::Null, pairs_object);
                    Value::object([("id", id), ("fields", fields)])
                })
                .collect();
            Some(Value::Array(rows).to_string())
        }
        _ => cell(value),
    }
}

/// Columns of the key browser.
pub const BROWSE_COLUMNS: [&str; 6] = ["key", "type", "ttl", "size", "memory", "value"];

/// TTL text: `-1` → none (NULL), milliseconds → seconds.
pub fn ttl_text(reply: &Reply) -> Option<String> {
    let ms = reply.as_i64()?;
    if ms < 0 {
        return None;
    }
    Some(if ms % 1000 == 0 {
        format!("{} s", ms / 1000)
    } else {
        format!("{}.{} s", ms / 1000, (ms % 1000) / 100)
    })
}

/// The error `redis-cli` printed on stderr / stdout (login, connection).
pub fn error_text(stderr: &str, stdout: &str) -> String {
    let pick = |text: &str| {
        text.lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("Warning:"))
            .map(str::to_owned)
    };
    pick(stderr).or_else(|| pick(stdout)).unwrap_or_default()
}

/// Login refused (`WRONGPASS`, `NOAUTH`, `NOPERM`).
pub fn is_access_denied(error: &str) -> bool {
    ["WRONGPASS", "NOAUTH", "NOPERM", "invalid password", "AUTH failed"]
        .iter()
        .any(|m| error.contains(m))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        split(line)
            .unwrap()
            .into_iter()
            .map(|w| String::from_utf8(w).unwrap())
            .collect()
    }

    #[test]
    fn split_like_redis_cli() {
        assert_eq!(words("  HGET user:1  name "), ["HGET", "user:1", "name"]);
        assert_eq!(words(r#"GET "a b\"c\x41\n""#), ["GET", "a b\"cA\n"]);
        assert_eq!(words(r"GET 'it\'s'"), ["GET", "it's"]);
        assert_eq!(words("GET \"\""), ["GET", ""]);
        assert!(split("GET \"open").is_err());
        assert!(split("GET \"a\"b").is_err());
        assert!(split("GET 'a'b").is_err());
    }

    #[test]
    fn quote_round_trips() {
        for word in [
            b"plain".to_vec(),
            b"a b".to_vec(),
            b"quo\"te".to_vec(),
            b"back\\slash".to_vec(),
            b"line\nbreak".to_vec(),
            b"\xff\x00bin".to_vec(),
            Vec::new(),
            "Straße".as_bytes().to_vec(),
            b"it's".to_vec(),
        ] {
            let line = format!("GET {}", quote(&word));
            let back = split(&line).unwrap();
            assert_eq!(back[1], word, "{line}");
        }
    }

    #[test]
    fn allowlist() {
        for ok in [
            "GET k",
            "hgetall user:1",
            "SCAN 0 MATCH user:* COUNT 100",
            "ZRANGE z 0 -1 WITHSCORES",
            "OBJECT ENCODING k",
            "MEMORY USAGE k",
            "XINFO STREAM s",
            "INFO server",
            "JSON.GET doc $.a",
            "GET k;",
            "# comment\nGET k\n",
        ] {
            assert!(parse(ok).is_ok(), "{ok}");
        }
        for (bad, why) in [
            ("SET k v", "SET is not allowed"),
            ("DEL k", "DEL is not allowed"),
            ("FLUSHALL", "FLUSHALL is not allowed"),
            ("KEYS *", "KEYS blocks"),
            ("EVAL \"return 1\" 0", "scripts"),
            ("EVAL_RO \"return 1\" 0", "scripts"),
            ("FCALL_RO f 0", "functions"),
            ("CONFIG GET *", "CONFIG is not allowed"),
            ("OBJECT HELP", "OBJECT HELP is not allowed"),
            ("MEMORY PURGE", "MEMORY PURGE is not allowed"),
            ("XINFO HELP", "not allowed"),
            ("SELECT 1", "SELECT is not allowed"),
            ("BLPOP l 0", "BLPOP is not allowed"),
            ("XREAD STREAMS s 0", "XREAD may block"),
            ("SORT k STORE x", "SORT is not allowed"),
            ("SORT_RO k STORE x", "STORE is not allowed"),
            (
                "GEOSEARCH g FROMLONLAT 0 0 BYRADIUS 1 km STORE x",
                "STORE is not allowed",
            ),
            ("GET a\nDEL a", "one command"),
            ("", "nothing to run"),
            ("\"SE\"T k v", "a closing quote"),
            ("\"\\x53ET\" k v", "SET is not allowed"),
        ] {
            let message = parse(bad).err().unwrap_or_else(|| panic!("accepted: {bad}")).message;
            assert!(message.contains(why), "{bad}: {message}");
        }
        assert_eq!(check("get  'a b'").unwrap(), "get \"a b\"");
    }

    #[test]
    fn reply_tables() {
        let cmd = |t: &str| parse(t).unwrap();
        let t = reply_table(
            &cmd("HGETALL u"),
            &Reply::parse_output("{\"name\":\"Max\",\"city\":\"Köln\"}\n"),
        )
        .unwrap();
        assert_eq!(t.columns, ["field", "value"]);
        assert_eq!(t.rows[1], [Some("city".into()), Some("Köln".into())]);
        let t = reply_table(
            &cmd("ZRANGE z 0 -1 WITHSCORES"),
            &Reply::parse_output("[[\"a\",1.5],[\"b\",2]]"),
        )
        .unwrap();
        assert_eq!(t.columns, ["member", "score"]);
        assert_eq!(t.rows[0], [Some("a".into()), Some("1.5".into())]);
        let t = reply_table(&cmd("XRANGE s - +"), &Reply::parse_output("[[\"1-0\",[\"f\",\"v\"]]]")).unwrap();
        assert_eq!(t.rows[0], [Some("1-0".into()), Some("{\"f\":\"v\"}".into())]);
        let t = reply_table(&cmd("SCAN 0"), &Reply::parse_output("[\"17\",[\"a\",\"b\"]]")).unwrap();
        assert_eq!(t.columns, ["key", "next cursor"]);
        assert_eq!(
            t.rows,
            [[Some("a".into()), Some("17".into())], [Some("b".into()), None]]
        );
        let t = reply_table(&cmd("GET k"), &Reply::parse_output("null")).unwrap();
        assert_eq!(
            (t.columns.clone(), t.rows.clone()),
            (vec!["get".to_owned()], vec![vec![None]])
        );
        let t = reply_table(&cmd("LRANGE l 0 -1"), &Reply::parse_output("[\"x\",\"y\"]")).unwrap();
        assert_eq!(t.rows[1], [Some("2".into()), Some("y".into())]);
        let t = reply_table(
            &cmd("INFO server"),
            &Reply::parse_output("# Server\r\nredis_version:7.4\r\nos:Linux\n"),
        )
        .unwrap();
        assert_eq!(
            t.rows[0],
            [Some("Server".into()), Some("redis_version".into()), Some("7.4".into())]
        );
        assert_eq!(
            reply_table(&cmd("GET k"), &Reply::parse_output("error:\"WRONGTYPE Operation\"")).unwrap_err(),
            "WRONGTYPE Operation"
        );
    }

    #[test]
    fn browse_helpers() {
        assert_eq!(key_group("user:1:name"), "user:*");
        assert_eq!(key_group("greeting"), "*");
        assert_eq!(key_group("a*b:1"), "a\\*b:*");
        assert_eq!(key_bytes("a\\xffb"), b"a\xffb");
        assert_eq!(key_bytes("plain\\x"), b"plain\\x");
        assert_eq!(key_bytes(r#"b\\s\x01q\"t"#), b"b\\s\x01q\"t");
        assert_eq!(String::from_utf8(key_bytes("Stra\\xc3\\x9fe")).unwrap(), "Straße");
        assert_eq!(
            scan_reply(&Reply::parse_output("[\"0\",[\"k1\",\"k2\"]]")),
            Some(("0".into(), vec!["k1".into(), "k2".into()]))
        );
        for kind in ["string", "hash", "list", "set", "zset", "stream", "ReJSON-RL"] {
            let c = preview_command(b"k", kind).unwrap();
            allowed(&c).unwrap();
        }
        for c in describe_commands(&[b"k".to_vec()]) {
            allowed(&c).unwrap();
        }
        allowed(&scan("0", "user:*")).unwrap();
        assert_eq!(
            preview_text("hash", &Reply::parse_output("[\"0\",[\"a\",\"1\",\"b\",\"2\"]]")).as_deref(),
            Some("{\"a\":\"1\",\"b\":\"2\"}")
        );
        assert_eq!(ttl_text(&Reply::parse_output("-1")), None);
        assert_eq!(ttl_text(&Reply::parse_output("90000")).as_deref(), Some("90 s"));
        assert!(is_access_denied(
            "AUTH failed: WRONGPASS invalid username-password pair"
        ));
    }

    #[test]
    fn own_client_replies_read_like_redis_cli_json() {
        use crate::resp::Resp;
        let hgetall = Command::new(&[b"HGETALL", b"user:1"]);
        let map = Resp::Map(vec![(
            Resp::Bulk(b"name".to_vec()),
            Resp::Bulk(b"M\xc3\xbcller".to_vec()),
        )]);
        assert_eq!(
            reply_of(&hgetall, map, false),
            Reply::Value(Value::Object(vec![("name".into(), Value::String("Müller".into()))]))
        );
        let info = Command::new(&[b"INFO"]);
        assert_eq!(
            reply_of(
                &info,
                Resp::Verbatim(b"# Server\r\nredis_version:7\r\n".to_vec()),
                false
            ),
            Reply::Text("# Server\nredis_version:7\n".into())
        );
        assert_eq!(
            reply_of(&info, Resp::Bulk(b"# Server\r\n".to_vec()), false),
            Reply::Text("# Server\n".into())
        );
        let scan = Command::new(&[b"SCAN", b"0"]);
        let keys = Resp::Array(vec![
            Resp::Bulk(b"0".to_vec()),
            Resp::Array(vec![Resp::Bulk(b"a\xffb".to_vec())]),
        ]);
        let reply = reply_of(&scan, keys, true);
        let (cursor, found) = scan_reply(&reply).unwrap();
        assert_eq!((cursor.as_str(), key_bytes(&found[0])), ("0", b"a\xffb".to_vec()));
        assert_eq!(
            reply_of(&scan, Resp::Error("NOAUTH x".into()), false),
            Reply::Error("NOAUTH x".into())
        );
        assert_eq!(
            reply_of(&scan, Resp::Number("inf".into()), false),
            Reply::Value(Value::String("inf".into()))
        );
    }
}

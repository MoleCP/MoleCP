//! Data rules of `Redis` modules (ADR 0083 addendum): keys and hash fields AI assistants never read. SECURITY-CRITICAL,
//! the counterpart of `data_rules` for commands. Every command of the read allowlist (`redis::READ_COMMANDS`) says here
//! which words are keys and whether it shows hash fields; a command that is missing here is refused.
//!
//! `SCAN` and `HKEYS` run and lose the excluded names from their answer – key names often hold the secret themselves
//! (`session:<token>`). Everything else is accepted or refused as a whole.

use molecp_core::data_rule::KeyRule;

use crate::data_rules::{AiStatement, Reason, Refusal, Refused};
use crate::redis::{self, Command};
use crate::tabular::TabularResult;

/// Where a command names keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keys {
    /// No key and no key name in the answer.
    None,
    /// The word at this position.
    At(usize),
    /// Every word from the first on, but the last `n`.
    All(usize),
    /// Two keys.
    Two,
    /// `ZUNION <n> key …`
    Counted,
    /// The answer holds key names (`SCAN`).
    Listed,
    /// Names a key nobody asked for (`RANDOMKEY`).
    Unknown,
}

/// What a command shows of a hash (or of another value with named fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fields {
    /// Nothing: other value types, sizes, times.
    None,
    /// The fields it names after the key.
    Named,
    /// All names, no values.
    Names,
    /// Values without asking for a field.
    Values,
}

fn shape(name: &str) -> Option<(Keys, Fields)> {
    Some(match name {
        "DBSIZE" | "PING" | "TIME" | "INFO" | "LASTSAVE" => (Keys::None, Fields::None),
        "SCAN" => (Keys::Listed, Fields::None),
        "RANDOMKEY" => (Keys::Unknown, Fields::None),
        "EXISTS" | "MGET" | "SINTER" | "SUNION" | "SDIFF" | "PFCOUNT" => (Keys::All(0), Fields::None),
        "JSON.MGET" => (Keys::All(1), Fields::Values),
        "LCS" => (Keys::Two, Fields::None),
        "SINTERCARD" | "ZINTER" | "ZUNION" | "ZDIFF" | "ZINTERCARD" => (Keys::Counted, Fields::None),
        "OBJECT" | "MEMORY" => (Keys::At(2), Fields::None),
        "XINFO" => (Keys::At(2), Fields::Values),
        "HGET" | "HMGET" | "HEXISTS" | "HSTRLEN" | "HTTL" => (Keys::At(1), Fields::Named),
        "HKEYS" => (Keys::At(1), Fields::Names),
        "HGETALL" | "HVALS" | "HSCAN" | "HRANDFIELD" | "DUMP" | "XRANGE" | "XREVRANGE" | "SORT_RO" | "JSON.GET"
        | "JSON.TYPE" | "JSON.OBJKEYS" | "JSON.OBJLEN" | "JSON.ARRLEN" | "JSON.STRLEN" => (Keys::At(1), Fields::Values),
        "TYPE"
        | "TTL"
        | "PTTL"
        | "EXPIRETIME"
        | "PEXPIRETIME"
        | "GET"
        | "GETRANGE"
        | "SUBSTR"
        | "STRLEN"
        | "GETBIT"
        | "BITCOUNT"
        | "BITPOS"
        | "BITFIELD_RO"
        | "HLEN"
        | "LRANGE"
        | "LLEN"
        | "LINDEX"
        | "LPOS"
        | "SMEMBERS"
        | "SCARD"
        | "SISMEMBER"
        | "SMISMEMBER"
        | "SSCAN"
        | "SRANDMEMBER"
        | "ZRANGE"
        | "ZRANGEBYSCORE"
        | "ZREVRANGE"
        | "ZREVRANGEBYSCORE"
        | "ZRANGEBYLEX"
        | "ZREVRANGEBYLEX"
        | "ZCARD"
        | "ZSCORE"
        | "ZMSCORE"
        | "ZRANK"
        | "ZREVRANK"
        | "ZCOUNT"
        | "ZLEXCOUNT"
        | "ZSCAN"
        | "ZRANDMEMBER"
        | "XLEN"
        | "XPENDING"
        | "GEOPOS"
        | "GEODIST"
        | "GEOHASH"
        | "GEOSEARCH"
        | "GEORADIUS_RO"
        | "GEORADIUSBYMEMBER_RO" => (Keys::At(1), Fields::None),
        _ => return None,
    })
}

fn text(word: &[u8]) -> String {
    String::from_utf8_lossy(word).into_owned()
}

/// The key rules of one module.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeyGuard {
    rules: Vec<KeyRule>,
}

impl KeyGuard {
    pub fn new(rules: Vec<KeyRule>) -> Self {
        Self { rules }
    }

    fn key_rule(&self, key: &str) -> Option<&KeyRule> {
        self.rules.iter().find(|r| r.field().is_none() && r.matches_key(key))
    }

    fn field_rules<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a KeyRule> {
        self.rules
            .iter()
            .filter(move |r| r.field().is_some() && r.matches_key(key))
    }

    /// May the key's name and value be shown (the key browser)?
    pub fn key_open(&self, key: &[u8]) -> bool {
        self.key_rule(&text(key)).is_none()
    }

    /// Are some fields of this key excluded? Then the key browser shows no preview of its value.
    pub fn has_hidden_fields(&self, key: &[u8]) -> bool {
        self.field_rules(&text(key)).next().is_some()
    }

    /// Why a key group of the catalog (`session:*`) is closed.
    pub fn group_closed(&self, group: &str) -> Option<Reason> {
        self.rules
            .iter()
            .find(|r| r.field().is_none() && r.covers_group(group))
            .map(|r| Reason::Rule(r.text().to_owned()))
    }

    /// Is this hash field of the group excluded?
    pub fn field_hidden(&self, group: &str, field: &str) -> bool {
        let field = field.to_lowercase();
        self.rules
            .iter()
            .any(|r| r.field() == Some(field.as_str()) && r.covers_group(group))
    }

    /// The way of an assistant's command to the server: read allowlist → rules.
    pub fn statement(&self, text: &str) -> Result<AiStatement, Refused> {
        let command = redis::parse(text).map_err(|r| Refused::ReadOnly(r.message))?;
        self.check(&command).map_err(Refused::Rules)?;
        Ok(AiStatement::checked(command.line()))
    }

    fn check(&self, command: &Command) -> Result<(), Refusal> {
        let name = command.name();
        let unclear = |text: String| Refusal {
            reason: Reason::Unchecked(text.clone()),
            text,
        };
        let refused = |what: &str, rule: &KeyRule| Refusal {
            text: format!("{what} is not available."),
            reason: Reason::Rule(rule.text().to_owned()),
        };
        let words = &command.words;
        let (keys, fields) = shape(&name).ok_or_else(|| unclear(format!("{name} is not available here.")))?;
        let list: &[Vec<u8>] = match keys {
            Keys::None | Keys::Listed => &[],
            Keys::Unknown => return Err(unclear(format!("{name} is not available here – use SCAN."))),
            Keys::At(i) => words.get(i..=i).unwrap_or_default(),
            Keys::Two => words.get(1..3).unwrap_or_default(),
            Keys::All(rest) => words.get(1..words.len().saturating_sub(rest)).unwrap_or_default(),
            Keys::Counted => {
                let count = words.get(1).and_then(|w| text(w).parse::<usize>().ok());
                count
                    .and_then(|n| words.get(2..n.checked_add(2)?))
                    .ok_or_else(|| unclear(format!("{name} needs the number of keys first.")))?
            }
        };
        for key in list {
            let key = text(key);
            if let Some(rule) = self.key_rule(&key) {
                return Err(refused(&key, rule));
            }
            match fields {
                Fields::None | Fields::Names => {}
                Fields::Values => {
                    if let Some(rule) = self.field_rules(&key).next() {
                        return Err(Refusal {
                            text: format!("{name} is not available for {key} – read the fields with HKEYS and HMGET."),
                            reason: Reason::Rule(rule.text().to_owned()),
                        });
                    }
                }
                Fields::Named => {
                    for word in words.iter().skip(2) {
                        let field = text(word);
                        let lower = field.to_lowercase();
                        if let Some(rule) = self.field_rules(&key).find(|r| r.field() == Some(lower.as_str())) {
                            return Err(refused(&field, rule));
                        }
                    }
                }
            }
        }
        // `SORT_RO list BY … GET session:*` reads other keys by pattern
        if name == "SORT_RO" {
            for pair in words[1..].windows(2) {
                let (option, value) = (text(&pair[0]).to_uppercase(), text(&pair[1]).to_lowercase());
                if option == "BY" && value != "nosort" || option == "GET" && value != "#" {
                    return Err(unclear("SORT_RO with BY or GET is not available here.".into()));
                }
            }
        }
        Ok(())
    }

    /// Takes excluded keys (`SCAN`) and field names (`HKEYS`) out of an answer; returns how many – for the user
    /// only: told to the assistant, `SCAN … MATCH session:a*` would find key names letter by letter.
    pub fn strip(&self, command: &Command, table: &mut TabularResult) -> usize {
        let before = table.rows.len();
        match command.name().as_str() {
            "SCAN" => {
                // the first row carries the next cursor: only its key goes
                let mut removed = 0;
                let mut first = true;
                table.rows.retain_mut(|row| {
                    let keep_row = std::mem::take(&mut first);
                    let hidden = matches!(row.first(), Some(Some(key)) if self.key_rule(key).is_some());
                    removed += usize::from(hidden);
                    if hidden && keep_row {
                        row[0] = None;
                    }
                    !hidden || keep_row
                });
                return removed;
            }
            "HKEYS" => {
                let key = command.words.get(1).map(|k| text(k)).unwrap_or_default();
                let hidden: Vec<&str> = self.field_rules(&key).filter_map(KeyRule::field).collect();
                table.rows.retain(|row| {
                    !row.iter()
                        .flatten()
                        .any(|cell| hidden.contains(&cell.to_lowercase().as_str()))
                });
            }
            _ => {}
        }
        before - table.rows.len()
    }
}

/// `ACL SETUSER` for a user that may read only the key groups the rules leave open (`Redis` 7: `%R~`). `Redis` has no
/// rights per hash field.
pub fn acl(groups: &[String], rules: &[KeyRule]) -> String {
    let guard = KeyGuard::new(rules.to_vec());
    // a group is only given whole: a rule for a part of it (`user:*:token`) keeps it out
    let touched = |group: &str| {
        let head = group.trim_end_matches('*').to_lowercase();
        rules.iter().any(|r| {
            let pattern = r.text().split("->").next().unwrap_or_default().to_lowercase();
            let fixed = pattern.split(['*', '?']).next().unwrap_or_default().to_owned();
            fixed.starts_with(&head) || head.starts_with(&fixed)
        })
    };
    let (open, partly): (Vec<&String>, Vec<&String>) = groups
        .iter()
        .filter(|g| guard.group_closed(g).is_none() && *g != "*")
        .partition(|g| !touched(g));
    let mut out = vec![
        "# A user for AI assistants that reads only these keys (Redis 7) – replace <password>, then use the login in MoleCP."
            .to_owned(),
        format!(
            "ACL SETUSER ai_reader on ><password> resetkeys {} -@all +@read +@connection -@dangerous +info",
            open.iter()
                .map(|g| redis::quote(format!("%R~{g}").as_bytes()))
                .collect::<Vec<_>>()
                .join(" ")
        ),
    ];
    if !partly.is_empty() {
        out.push(format!(
            "# Left out because a rule excludes a part of them: {}",
            partly.iter().map(|g| g.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    out.join("\n") + "\n"
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn guard() -> KeyGuard {
        KeyGuard::new(
            ["session:*", "user:*:token", "user:*->password", "doc:*->email"]
                .iter()
                .map(|r| KeyRule::parse(r).unwrap())
                .collect(),
        )
    }

    /// A read command added to the allowlist must say here which of its words are keys.
    #[test]
    fn every_read_command_has_a_shape() {
        for (name, _) in redis::READ_COMMANDS {
            assert!(shape(name).is_some(), "{name}");
        }
    }

    #[test]
    fn commands() {
        let g = guard();
        for bad in [
            "GET session:1",
            "get SESSION:1",
            "GET \"\\x73ession:1\"",
            "TYPE session:1",
            "TTL user:7:token",
            "MGET a b session:1",
            "EXISTS session:1",
            "LCS a session:1",
            "ZUNION 2 a session:1",
            "ZUNION 1 a session:1 WEIGHTS",
            "ZUNION x session:1",
            "SINTERCARD 99999999999999999999 session:1",
            "ZINTER 5 a session:1",
            "OBJECT ENCODING session:1",
            "MEMORY USAGE session:1",
            "XINFO STREAM session:1",
            "JSON.MGET a session:1 $",
            "RANDOMKEY",
            "HGET user:1 password",
            "HMGET user:1 name PASSWORD",
            "HGETALL user:1",
            "HVALS user:1",
            "HSCAN user:1 0",
            "HRANDFIELD user:1 5 WITHVALUES",
            "HTTL user:1 FIELDS 1 password",
            "DUMP user:1",
            "JSON.GET doc:1 $.name",
            "SORT_RO list BY nosort GET session:*",
            "SORT_RO list BY user:*->password",
            "SORT_RO list LIMIT 0 5 get user:*->password",
        ] {
            // `ZUNION 1 a session:1 WEIGHTS` names one key; the rest is a syntax error on the server
            let fine = bad == "ZUNION 1 a session:1 WEIGHTS";
            assert_eq!(g.statement(bad).is_ok(), fine, "{bad}");
        }
        for ok in [
            "GET order:1",
            "GET user:1:name",
            "HGET user:1 name",
            "HKEYS user:1",
            "HLEN user:1",
            "HGETALL order:1",
            "SCAN 0 MATCH session:* COUNT 100",
            "SORT_RO list BY nosort GET #",
            "SORT_RO list LIMIT 0 10 DESC",
            "ZRANGE board 0 9 WITHSCORES",
            "DBSIZE",
            "INFO keyspace",
        ] {
            assert!(g.statement(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn answers_lose_excluded_names() {
        let g = guard();
        let table = |rows: &[&[Option<&str>]]| {
            TabularResult::new(
                vec!["key".into(), "next cursor".into()],
                rows.iter()
                    .map(|r| r.iter().map(|v| v.map(str::to_owned)).collect())
                    .collect(),
            )
        };
        let mut scan = table(&[
            &[Some("session:abc"), Some("17")],
            &[Some("order:1"), None],
            &[Some("Session:x"), None],
        ]);
        assert_eq!(g.strip(&redis::parse("SCAN 0").unwrap(), &mut scan), 2);
        assert_eq!(scan.rows, table(&[&[None, Some("17")], &[Some("order:1"), None]]).rows);
        let mut fields = table(&[&[Some("1"), Some("name")], &[Some("2"), Some("Password")]]);
        assert_eq!(g.strip(&redis::parse("HKEYS user:1").unwrap(), &mut fields), 1);
        assert!(g.group_closed("session:*").is_some() && g.group_closed("user:*").is_none());
        assert!(g.field_hidden("user:*", "Password") && !g.field_hidden("order:*", "password"));
        let text = acl(
            &["order:*", "session:*", "user:*", "*"].map(str::to_owned),
            &guard().rules,
        );
        assert!(
            text.contains("%R~order:*") && !text.contains("%R~session") && !text.contains("%R~user"),
            "{text}"
        );
    }
}

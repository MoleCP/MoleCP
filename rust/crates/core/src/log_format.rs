//! Formats of log modules (ADR 0062): how a log line is written – never which product wrote it. Shared files come
//! from chat, so every value is checked when a connections file is read (`Connection::problem`); parsing log lines
//! and building the server-side programs is `molecp_logs`, which uses these parsers – the one place that decides
//! what a `pattern`, a field name or a time layout may contain.
//!
//! - `pattern`: literal text with `{field}`, `{field:quoted}` and `{field:%layout}` placeholders, matched left to
//!   right by the literals – no regular expressions (a pattern from a file must never cost backtracking time on a
//!   server or here). `{{` / `}}` are literal braces.
//! - time layouts: a strftime subset (`%Y %m %d %e %b %H %M %S %f %z %s %F %T %%`), fixed widths except `%f`
//!   (optional fraction), `%z` (optional zone) and `%s` (Unix time).

/// How the lines of a log are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LogFormat {
    /// One JSON object per line (JSON Lines) – keys are fields, nested keys joined with `.`.
    #[default]
    Json,
    /// `key=value key2="quoted value"`.
    Logfmt,
    /// Delimited values, columns from `columns:` or the file's first line.
    Csv,
    /// Literals with `{field}` placeholders.
    Pattern,
    /// Plain lines: a time at the line start, the rest is `line`.
    Text,
    /// A table or view of a database module of the same connection.
    Table,
}

impl LogFormat {
    pub const ALL: [Self; 6] = [
        Self::Json,
        Self::Logfmt,
        Self::Csv,
        Self::Pattern,
        Self::Text,
        Self::Table,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Logfmt => "logfmt",
            Self::Csv => "csv",
            Self::Pattern => "pattern",
            Self::Text => "text",
            Self::Table => "table",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|f| f.as_str().eq_ignore_ascii_case(value.trim()))
    }

    /// Read from files on the server (all but `table`).
    pub fn is_file(self) -> bool {
        self != Self::Table
    }
}

/// Delimiter of a `csv` log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CsvDelimiter {
    #[default]
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl CsvDelimiter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Comma => "comma",
            Self::Semicolon => "semicolon",
            Self::Tab => "tab",
            Self::Pipe => "pipe",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "comma" | "," => Some(Self::Comma),
            "semicolon" | ";" => Some(Self::Semicolon),
            "tab" | "\\t" => Some(Self::Tab),
            "pipe" | "|" => Some(Self::Pipe),
            _ => None,
        }
    }

    pub fn char(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Semicolon => ';',
            Self::Tab => '\t',
            Self::Pipe => '|',
        }
    }
}

/// Longest field name (JSON keys of real logs stay far below).
pub const MAX_FIELD_NAME: usize = 128;
/// Longest `pattern`.
pub const MAX_PATTERN: usize = 1000;
/// Most placeholders of a pattern / columns of a csv log.
pub const MAX_FIELDS: usize = 64;

/// A field name: letters, digits, `_ @ - .` (dots join nested keys); not empty, no leading `-` / `.`, no `..`, no
/// trailing `.`. The same rule for `time-field`, csv `columns`, pattern placeholders, conditions and group-by fields –
/// a name reaches the server only as a jq path array, never as program text.
pub fn is_field_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FIELD_NAME
        && !name.starts_with(['-', '.'])
        && !name.ends_with('.')
        && !name.contains("..")
        && name.chars().all(|c| c.is_alphanumeric() || "_@-.".contains(c))
}

/// One element of a time layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimeToken {
    /// `%Y` – four digits.
    Year,
    /// `%m` – two digits.
    Month,
    /// `%b` – `Jan` … `Dec`.
    MonthName,
    /// `%d` – two digits.
    Day,
    /// `%e` – day with a leading space (` 5`) or two digits.
    DaySpace,
    /// `%H` / `%M` / `%S` – two digits each.
    Hour,
    Minute,
    Second,
    /// `%f` – optional fraction: `.` or `,` and 1–9 digits (nothing is fine).
    Fraction,
    /// `%z` – optional zone: `Z`, `+hh`, `+hhmm`, `+hh:mm` (nothing = UTC).
    Zone,
    /// `%s` – Unix time in seconds, milliseconds or microseconds (by size), optional fraction.
    Epoch,
    /// Any other character, matched exactly.
    Lit(char),
}

/// A parsed time layout.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TimeLayout {
    text: String,
    tokens: Vec<TimeToken>,
}

impl TimeLayout {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut tokens = Vec::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                tokens.push(TimeToken::Lit(c));
                continue;
            }
            let next = chars
                .next()
                .ok_or_else(|| format!("time layout “{text}” ends with “%”"))?;
            match next {
                'Y' => tokens.push(TimeToken::Year),
                'm' => tokens.push(TimeToken::Month),
                'b' => tokens.push(TimeToken::MonthName),
                'd' => tokens.push(TimeToken::Day),
                'e' => tokens.push(TimeToken::DaySpace),
                'H' => tokens.push(TimeToken::Hour),
                'M' => tokens.push(TimeToken::Minute),
                'S' => tokens.push(TimeToken::Second),
                'f' => tokens.push(TimeToken::Fraction),
                'z' => tokens.push(TimeToken::Zone),
                's' => tokens.push(TimeToken::Epoch),
                'F' => tokens.extend([
                    TimeToken::Year,
                    TimeToken::Lit('-'),
                    TimeToken::Month,
                    TimeToken::Lit('-'),
                    TimeToken::Day,
                ]),
                'T' => tokens.extend([
                    TimeToken::Hour,
                    TimeToken::Lit(':'),
                    TimeToken::Minute,
                    TimeToken::Lit(':'),
                    TimeToken::Second,
                ]),
                '%' => tokens.push(TimeToken::Lit('%')),
                other => {
                    return Err(format!(
                        "time layout “{text}”: %{other} is not supported (%Y %m %d %e %b %H %M %S %f %z %s %F %T)"
                    ));
                }
            }
        }
        let has = |t: TimeToken| tokens.contains(&t);
        if has(TimeToken::Epoch) {
            if tokens.len() != 1 {
                return Err(format!("time layout “{text}”: %s stands alone"));
            }
        } else if !(has(TimeToken::Year)
            && (has(TimeToken::Month) || has(TimeToken::MonthName))
            && (has(TimeToken::Day) || has(TimeToken::DaySpace))
            && has(TimeToken::Hour)
            && has(TimeToken::Minute))
        {
            return Err(format!(
                "time layout “{text}” needs a year, month, day, hour and minute (or %s)"
            ));
        }
        if tokens.len() > 64 {
            return Err(format!("time layout “{text}” is too long"));
        }
        Ok(Self {
            text: text.to_owned(),
            tokens,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn tokens(&self) -> &[TimeToken] {
        &self.tokens
    }
}

/// What a placeholder reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FieldKind {
    /// Up to the next literal (or the line end).
    Plain,
    /// A `"…"` value with `\"` / `\\` escapes; the quotes are not part of the value. `-` without quotes is accepted
    /// as an empty value (servers write it for "none").
    Quoted,
    /// A time in this layout (also the time of the line unless `time-field` names another one).
    Time(TimeLayout),
}

/// One piece of a pattern.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Piece {
    Lit(String),
    Field { name: String, kind: FieldKind },
}

/// A parsed `pattern`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LogPattern {
    pieces: Vec<Piece>,
}

impl LogPattern {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Err("the pattern is empty".into());
        }
        if text.len() > MAX_PATTERN {
            return Err(format!("the pattern is longer than {MAX_PATTERN} characters"));
        }
        if crate::text::has_control_characters(text) {
            return Err("the pattern contains control characters".into());
        }
        let mut pieces: Vec<Piece> = Vec::new();
        let mut literal = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                    literal.push('{');
                }
                '}' if chars.peek() == Some(&'}') => {
                    chars.next();
                    literal.push('}');
                }
                '}' => return Err("the pattern has a “}” without “{” (write “}}” for the character)".into()),
                '{' => {
                    let mut inner = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some('{') | None => {
                                return Err("the pattern has a “{” without “}” (write “{{” for the character)".into());
                            }
                            Some(ch) => inner.push(ch),
                        }
                    }
                    let (name, modifier) = match inner.split_once(':') {
                        Some((n, m)) => (n.trim(), Some(m)),
                        None => (inner.trim(), None),
                    };
                    if !is_field_name(name) {
                        return Err(format!(
                            "pattern field “{name}” may only contain letters, digits, “_”, “@”, “-” and “.”"
                        ));
                    }
                    let kind = match modifier {
                        None => FieldKind::Plain,
                        Some(m) if m.trim() == "quoted" => FieldKind::Quoted,
                        Some(m) if m.contains('%') => FieldKind::Time(TimeLayout::parse(m)?),
                        Some(m) => {
                            return Err(format!(
                                "pattern field “{name}”: unknown “{m}” (quoted or a time layout with %)"
                            ));
                        }
                    };
                    if !literal.is_empty() {
                        pieces.push(Piece::Lit(std::mem::take(&mut literal)));
                    } else if matches!(pieces.last(), Some(Piece::Field { .. })) {
                        return Err(format!(
                            "pattern field “{name}” follows another field directly – put text between them"
                        ));
                    }
                    if pieces
                        .iter()
                        .any(|p| matches!(p, Piece::Field { name: n, .. } if n == name))
                    {
                        return Err(format!("pattern field “{name}” is used twice"));
                    }
                    pieces.push(Piece::Field {
                        name: name.to_owned(),
                        kind,
                    });
                }
                other => literal.push(other),
            }
        }
        if !literal.is_empty() {
            pieces.push(Piece::Lit(literal));
        }
        let fields = pieces.iter().filter(|p| matches!(p, Piece::Field { .. })).count();
        if fields == 0 {
            return Err("the pattern has no {field}".into());
        }
        if fields > MAX_FIELDS {
            return Err(format!("the pattern has more than {MAX_FIELDS} fields"));
        }
        Ok(Self { pieces })
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Field names in order.
    pub fn fields(&self) -> impl Iterator<Item = &str> {
        self.pieces.iter().filter_map(|p| match p {
            Piece::Field { name, .. } => Some(name.as_str()),
            Piece::Lit(_) => None,
        })
    }

    /// The first field with a time layout.
    pub fn time_field(&self) -> Option<(&str, &TimeLayout)> {
        self.pieces.iter().find_map(|p| match p {
            Piece::Field {
                name,
                kind: FieldKind::Time(layout),
            } => Some((name.as_str(), layout)),
            _ => None,
        })
    }
}

/// A `table` value: `name` or `schema.name`, each part `[A-Za-z0-9_$]` (≤ 64) – quoted with `molecp_sql::quote`
/// when the statement is built anyway; the rule keeps a file from naming anything that needs quoting.
pub fn is_table_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    (1..=2).contains(&parts.len())
        && parts.iter().all(|p| {
            !p.is_empty() && p.len() <= 64 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        })
}

/// A log module's path: absolute, no `..` component, not the root, not a folder. The file name may hold the
/// wildcards `*` (any characters) and `?` (one character) – several logs read as one, e.g.
/// `/var/log/nginx/*.access.log` (ADR 0062 addendum 2026-12-15). Folders never hold one (the server lists one folder
/// with `find -maxdepth 1 -name`), `[` is refused (no character classes), and a name of wildcards only (`*`) would
/// take every file of the folder, binary ones like `wtmp` included.
pub fn path_problem(path: &str) -> Option<&'static str> {
    if !path.starts_with('/') || path == "/" {
        return Some("needs an absolute file path (/…)");
    }
    if path.split('/').any(|c| c == "..") {
        return Some("must not contain “..”");
    }
    if path.ends_with('/') {
        return Some("names a folder – give the file");
    }
    if path.contains('[') {
        return Some("must not contain “[” – use * or ? in the file name");
    }
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if folder.contains(['*', '?']) {
        return Some("may use * and ? only in the file name, not in folders");
    }
    if name.chars().all(|c| c == '*' || c == '?') {
        return Some("needs a file name besides * and ? (e.g. *.access.log)");
    }
    None
}

/// The path's file name holds `*` or `?`: the module reads every file it matches.
pub fn is_pattern(path: &str) -> bool {
    path.rsplit('/').next().is_some_and(|name| name.contains(['*', '?']))
}

/// `find -name`'s matching for the wildcards a path may hold: `*` any characters (also none, also a leading `.`),
/// `?` exactly one character, everything else literal. The SFTP-only mode and the check of the server's listing
/// use it – the server's `find` decides the same way.
pub fn name_matches(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || (p[pi] != '*' && p[pi] == n[ni])) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        let p = LogPattern::parse(
            r#"{remote_addr} - {remote_user} [{time:%d/%b/%Y:%H:%M:%S %z}] "{method} {path} {protocol}" {status} {bytes} {referer:quoted} {user_agent:quoted}"#,
        )
        .unwrap();
        assert_eq!(p.fields().count(), 10);
        assert_eq!(p.time_field().unwrap().0, "time");
        assert!(LogPattern::parse("{a}{b}").unwrap_err().contains("directly"));
        assert!(LogPattern::parse("{a} {a}").unwrap_err().contains("twice"));
        assert!(LogPattern::parse("{a").is_err());
        assert!(LogPattern::parse("a}").is_err());
        assert!(LogPattern::parse("text only").unwrap_err().contains("no {field}"));
        assert!(LogPattern::parse("{$(id)}").is_err());
        assert!(LogPattern::parse("{a:shell}").is_err());
        assert!(LogPattern::parse("{a}\n{b}").is_err());
        assert_eq!(
            LogPattern::parse("{{x}} {a}").unwrap().pieces()[0],
            Piece::Lit("{x} ".into())
        );
    }

    #[test]
    fn layouts_and_names() {
        assert!(TimeLayout::parse("%F %T").is_ok());
        assert!(TimeLayout::parse("%s").is_ok());
        assert!(TimeLayout::parse("%s %H").is_err());
        assert!(TimeLayout::parse("%H:%M").is_err());
        assert!(TimeLayout::parse("%Y-%m-%d %H:%M:%Q").is_err());
        assert!(is_field_name("@timestamp"));
        assert!(is_field_name("login.user"));
        assert!(!is_field_name("a..b"));
        assert!(!is_field_name(".a"));
        assert!(!is_field_name("a b"));
        assert!(!is_field_name("$ENV"));
        assert!(is_table_name("mysql.slow_log"));
        assert!(!is_table_name("a.b.c"));
        assert!(!is_table_name("x;drop"));
        assert!(path_problem("/var/log/x.log").is_none());
        assert!(path_problem("var/log").is_some());
        assert!(path_problem("/var/../etc/shadow").is_some());
        assert!(path_problem("/var/log/*.log").is_none());
        assert!(path_problem("/var/log/nginx/site-?.access.log").is_none());
        assert!(path_problem("/var/log/*/access.log").is_some());
        assert!(path_problem("/var/log/*").is_some());
        assert!(path_problem("/var/log/[ab].log").is_some());
        assert!(is_pattern("/var/log/*.log") && !is_pattern("/var/log/a.log"));
        assert!(name_matches("*.access.log", "api.example.com.access.log"));
        assert!(name_matches("*.access.log*", "api.access.log.2.gz"));
        assert!(name_matches("a?c.log", "abc.log") && !name_matches("a?c.log", "ac.log"));
        assert!(name_matches("access.log", "access.log") && !name_matches("access.log", "access.log.1"));
        assert!(name_matches("*a*b", "xaxxb") && !name_matches("*a*b", "xaxxbc"));
        assert!(name_matches("*", ".hidden") && name_matches("**", ""));
    }
}

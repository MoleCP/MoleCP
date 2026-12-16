//! `SQLite` through the `sqlite3` shell (ADR 0052), pure parts: the script fed on stdin and the parser of its output.
//! The file is always opened read-only (`-readonly`) in safe mode (`-safe`: no `.shell`, `.output`, `ATTACH`, …); the
//! statement passed `read_only::check` before (single statement, no `PRAGMA`, no line starting with `.`).

use crate::tabular::TabularResult;

/// Field separator (U+001F), record separator (U+001E) and NULL marker (U+001A) of the output – control characters
/// that do not occur in ordinary text (like psql's structured mode, `tabular::parse_postgres`).
pub const FIELD: char = '\u{1f}';
pub const RECORD: char = '\u{1e}';
pub const NULL: char = '\u{1a}';

/// Arguments of `sqlite3` before the database file: read-only, safe mode, no `~/.sqliterc`, batch mode (no prompts).
pub const ARGUMENTS: &[&str] = &["-readonly", "-safe", "-batch", "-bail", "-init", "/dev/null"];

/// Oldest `sqlite3` read on a server: 3.37 brought `-safe`, without it the shell would run `.shell` & co.
pub const MIN_SERVER_VERSION: (u32, u32) = (3, 37);

/// The probe of `process: auto` (ADR 0052 addendum 2026-12-15), run with `sh -c` on the server: the version of its
/// `sqlite3`, and a last line that only a shell prints – an SFTP-only account accepts the command and answers
/// nothing (like the log probe, `molecp_ssh::log_cmd`). A fixed text, no value of the user reaches it.
pub const PROBE: &str = "if command -v sqlite3 >/dev/null 2>&1; then \
echo \"sqlite3=$(sqlite3 -version 2>&1 | head -n 1)\"; fi; echo shell=yes";

/// What the probe found on the server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerProbe {
    /// First line of `sqlite3 -version` (`3.45.1 2024-01-30 …`), at most 80 characters; `None` = not installed.
    pub version: Option<String>,
    /// A shell ran the probe.
    pub shell: bool,
}

impl ServerProbe {
    pub fn parse(output: &str) -> Self {
        let mut probe = Self::default();
        for line in output.lines() {
            match line.trim_end().split_once('=') {
                Some(("sqlite3", v)) => probe.version = Some(v.trim().chars().take(80).collect()),
                Some(("shell", "yes")) => probe.shell = true,
                _ => {}
            }
        }
        probe
    }

    /// The version number as major.minor – `None` when the line is no version (an error text).
    pub fn version_number(&self) -> Option<(u32, u32)> {
        let word = self.version.as_deref()?.split_whitespace().next()?;
        let mut parts = word.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        Some((major, minor))
    }

    /// The server can read the file itself (`sqlite3 -readonly -safe`).
    pub fn usable(&self) -> bool {
        self.shell && self.version_number().is_some_and(|v| v >= MIN_SERVER_VERSION)
    }

    /// Why the copy is read instead – shown by "Test" and in errors.
    pub fn reason(&self) -> String {
        match (&self.version, self.version_number()) {
            _ if !self.shell => "the login runs no commands on the server".to_owned(),
            (None, _) => "no sqlite3 on the server".to_owned(),
            (Some(_), Some((major, minor))) if (major, minor) < MIN_SERVER_VERSION => {
                format!("the server's sqlite3 {major}.{minor} is older than 3.37")
            }
            (Some(v), Some(_)) => format!("sqlite3 {} on the server", v.split_whitespace().next().unwrap_or(v)),
            (Some(_), None) => "the server's sqlite3 did not report a version".to_owned(),
        }
    }
}

/// The script on stdin: the output format as dot commands of our own (sqlite3 resolves the octal escapes), then the
/// statement – a SELECT / WITH limited to `max_rows` by an outer query (the caller sees `max_rows` rows and reports
/// the limit); EXPLAIN as it is.
pub fn script(statement: &str, max_rows: i64) -> String {
    let mut out = HARDENING_COMMANDS
        .iter()
        .chain(OUTPUT_COMMANDS)
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    out.push('\n');
    out += &limited(statement, max_rows);
    out += ";\n";
    out
}

/// Run before anything reads the database: the file may come from a server someone else controls (`process: auto`
/// reads a copy here when the server says it has no sqlite3 – audit 2026-12-16). `trusted_schema=OFF` keeps views
/// and triggers of the file from calling any function that is not marked harmless (`SQLite`'s advice for untrusted
/// files; since 3.31, older versions ignore the pragma) and prints nothing. `-safe` stays the line against the shell's
/// own commands and functions (`.shell`, `writefile()`), `-readonly` against writes – `.dbconfig defensive on` would
/// add little on top and prints its state into the result.
pub const HARDENING_COMMANDS: &[&str] = &["PRAGMA trusted_schema=OFF;"];

/// The output format as dot commands (also passed one by one with `-cmd` when stdin carries the database copy).
/// `ascii`, not `list`: since sqlite3 3.50 the list mode escapes control characters by default (`--escape symbol`) –
/// the NULL marker came back as the two characters `^Z` and a NULL became that text (seen 2026-12-02 with macOS'
/// `/usr/bin/sqlite3` 3.51; `.mode list --escape off` is refused by older versions). `ascii` prints values raw in
/// every version and uses the same separators.
pub const OUTPUT_COMMANDS: &[&str] = &[
    ".headers on",
    ".mode ascii",
    ".separator \"\\037\" \"\\036\"",
    ".nullvalue \"\\032\"",
];

/// A SELECT / WITH wrapped in an outer query with `LIMIT max_rows`; anything else (EXPLAIN) as it is.
pub fn limited(statement: &str, max_rows: i64) -> String {
    let lower = statement.trim_start().to_lowercase();
    if lower.starts_with("select") || lower.starts_with("with") {
        format!("SELECT * FROM ({statement}) LIMIT {max_rows}")
    } else {
        statement.to_owned()
    }
}

/// Arguments for a database copy fed on stdin (`-deserialize /dev/stdin`): sqlite3 reads the whole copy into its own
/// memory – it never opens a path of it (a memory file's `/proc` link cannot be opened by path). The statement is the
/// last argument (like `psql -c`).
///
/// `-cmd` carries the dot commands only; the hardening statements are SQL arguments of their own after the file, run
/// one by one right before the statement (`-bail` stops at the first error). As a `-cmd` the PRAGMA made macOS'
/// sqlite3 print nothing and still exit 0 – every query of a copy came back empty there (macOS CI, 2026-12-16;
/// Linux' sqlite3 3.43 – 3.51 read it fine).
pub fn stdin_copy_arguments(statement: &str, max_rows: i64) -> Vec<String> {
    let mut args: Vec<String> = ARGUMENTS.iter().map(|a| (*a).to_owned()).collect();
    args.push("-deserialize".into());
    for command in OUTPUT_COMMANDS {
        args.push("-cmd".into());
        args.push((*command).to_owned());
    }
    args.push("/dev/stdin".into());
    args.extend(HARDENING_COMMANDS.iter().map(|c| (*c).to_owned()));
    args.push(limited(statement, max_rows));
    args
}

/// Output of [`script`]: header record, then rows; a trailing record separator / newline is dropped.
pub fn parse(text: &str) -> TabularResult {
    let mut records: Vec<&str> = text.split(RECORD).collect();
    while records.last().is_some_and(|r| r.trim_matches('\n').is_empty()) {
        records.pop();
    }
    let Some(header) = records.first() else {
        return TabularResult::default();
    };
    let columns = header.split(FIELD).map(str::to_owned).collect();
    let rows = records[1..]
        .iter()
        .map(|record| {
            record
                .split(FIELD)
                .map(|v| {
                    if v.len() == 1 && v.starts_with(NULL) {
                        None
                    } else {
                        Some(v.to_owned())
                    }
                })
                .collect()
        })
        .collect();
    TabularResult::new(columns, rows)
}

/// The same rows in the `mysql --batch` text format (tab separated, `\t` `\n` `\\` escaped, NULL as `NULL`) – what the
/// MCP answers and the catalog parser read.
pub fn batch_text(result: &TabularResult) -> String {
    if result.columns.is_empty() {
        return String::new();
    }
    let escape = |v: &str| v.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n");
    let mut out = result.columns.iter().map(|c| escape(c)).collect::<Vec<_>>().join("\t");
    out.push('\n');
    for row in &result.rows {
        let line: Vec<String> = row
            .iter()
            .map(|v| v.as_deref().map_or_else(|| "NULL".to_owned(), escape))
            .collect();
        out += &line.join("\t");
        out.push('\n');
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn script_limits_selects_only() {
        assert!(script("SELECT 1", 5).contains("SELECT * FROM (SELECT 1) LIMIT 5;\n"));
        assert!(script("EXPLAIN SELECT 1", 5).ends_with("\nEXPLAIN SELECT 1;\n"));
        assert!(script("SELECT 1", 5).starts_with("PRAGMA trusted_schema=OFF;\n.headers on\n"));
    }

    #[test]
    fn stdin_copy_runs_sql_only_after_the_file() {
        let args = stdin_copy_arguments("SELECT 1", 5);
        let file = args.iter().position(|a| a == "/dev/stdin").unwrap();
        // every `-cmd` is a dot command – SQL there came back empty on macOS
        for (i, arg) in args.iter().enumerate() {
            if arg == "-cmd" {
                assert!(args[i + 1].starts_with('.'), "{args:?}");
            }
        }
        assert_eq!(
            args[file + 1..],
            ["PRAGMA trusted_schema=OFF;", "SELECT * FROM (SELECT 1) LIMIT 5"]
        );
    }

    #[test]
    fn parse_keeps_line_breaks_tabs_and_null() {
        let text = format!("a{FIELD}b{RECORD}x\ny{FIELD}{NULL}{RECORD}t\tab{FIELD}{RECORD}\n");
        let result = parse(&text);
        assert_eq!(result.columns, ["a", "b"]);
        assert_eq!(
            result.rows,
            [
                vec![Some("x\ny".to_owned()), None],
                vec![Some("t\tab".to_owned()), Some(String::new())]
            ]
        );
        assert_eq!(batch_text(&result), "a\tb\nx\\ny\tNULL\nt\\tab\t\n");
        assert!(parse("").columns.is_empty());
    }
}

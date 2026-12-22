//! Remote commands for SCP file sources (ADR 0037): servers without the SFTP subsystem are listed with a fixed shell
//! command and read with `scp -O` (legacy protocol). Both hand a path to the **remote shell** – the one place where
//! quoting decides whether a file name can run commands. `quote` is the only way a path reaches such a command:
//! single quotes, `'` as `'\''` and `\` as `'\\'` (the same in POSIX shells, fish and csh), control characters and NUL
//! refused (no newline can end the command).
//! Listing output comes from the server and is parsed as untrusted (names checked with `SFTPPath::is_safe_name`).

use crate::sftp::path;

/// A path (or any value) as one shell word for the server's **login shell** – ssh hands the command line to the
/// user's `$SHELL -c`, which need not be a POSIX shell. Single quotes, `'` as `'\''` and every backslash *outside* the
/// quotes as `'\\'`: no backslash ever stands inside a quoted part. POSIX shells read a backslash in single quotes
/// literally, but fish treats `\'` and `\\` there as escapes – with plain POSIX quoting a value like `\';id;#` ended
/// the quote early and ran `id` on a server whose login shell is fish (security re-check 2026-12-22, reproduced with
/// fish 3.7; ADR 0073 addendum). Outside quotes `\\` and `\'` mean the same in sh, bash, zsh, `BusyBox` ash, fish and
/// csh/tcsh. Control characters and NUL are refused (no newline can end the command).
pub fn quote(path: &str) -> Result<String, String> {
    if path.is_empty() {
        return Err("Empty path".into());
    }
    if path.contains('\0') || molecp_core::text::has_control_characters(path) {
        return Err("The path contains control characters".into());
    }
    let mut out = String::with_capacity(path.len() + 2);
    out.push('\'');
    for c in path.chars() {
        match c {
            '\'' => out.push_str(r"'\''"),
            '\\' => out.push_str(r"'\\'"),
            c => out.push(c),
        }
    }
    out.push('\'');
    Ok(out)
}

/// The remote command that lists one folder: GNU `find` with a tab separated format (exact sizes and times), else
/// `find -exec stat -c` (`BusyBox`: no `-printf`, but `stat` prints names byte for byte and the time), else `ls -lan`
/// (BSD – times unknown). `BusyBox` `ls` prints non-ASCII names as `?` in the C locale ("Ümlaut" → "??mlaut", seen on
/// the testenv SCP host 2026-11-27), so it is only the last resort.
pub fn list_command(path: &str) -> Result<String, String> {
    let q = quote(path)?;
    Ok(format!(
        // `stat -c` gets real tabs: GNU stat interprets escapes only with --printf
        "LC_ALL=C find {q} -mindepth 1 -maxdepth 1 -printf '%y\\t%s\\t%T@\\t%f\\n' 2>/dev/null \
         || LC_ALL=C find {q} -mindepth 1 -maxdepth 1 -exec stat -c '%A\t%s\t%Y\t%n' {{}} + 2>/dev/null \
         || LC_ALL=C ls -lan {q}"
    ))
}

/// The remote path argument of `scp -O host:<path>` (scp hands it to the remote shell).
pub fn scp_source(alias: &str, path: &str) -> Result<String, String> {
    Ok(format!("{alias}:{}", quote(path)?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListedKind {
    File,
    Dir,
    Link,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub kind: ListedKind,
    pub size: Option<u64>,
    /// Unix seconds (only from `find`).
    pub modified: Option<i64>,
}

fn kind_of(c: char) -> ListedKind {
    match c {
        'f' | '-' => ListedKind::File,
        'd' => ListedKind::Dir,
        'l' => ListedKind::Link,
        _ => ListedKind::Other,
    }
}

/// `f\t123\t1732700000.1234567890\tname`.
fn find_line(line: &str) -> Option<Listed> {
    let mut parts = line.splitn(4, '\t');
    let kind = parts.next()?;
    let size = parts.next()?.parse::<u64>().ok()?;
    let time = parts.next()?;
    let name = parts.next()?;
    if kind.chars().count() != 1 {
        return None;
    }
    let secs = time.split('.').next()?.parse::<i64>().ok()?;
    Some(Listed {
        name: name.to_owned(),
        kind: kind_of(kind.chars().next()?),
        size: Some(size),
        modified: Some(secs),
    })
}

/// `-rw-r--r--\t53\t1732700000\t/folder/name` (`stat -c`): the name is the part after the last `/`.
fn stat_line(line: &str) -> Option<Listed> {
    let mut parts = line.splitn(4, '\t');
    let mode = parts.next()?;
    let size = parts.next()?.parse::<u64>().ok()?;
    let secs = parts.next()?.parse::<i64>().ok()?;
    let full = parts.next()?;
    if mode.len() != 10 {
        return None;
    }
    Some(Listed {
        name: full.rsplit('/').next()?.to_owned(),
        kind: kind_of(mode.chars().next()?),
        size: Some(size),
        modified: Some(secs),
    })
}

/// `drwxr-xr-x  2 1000 1000 4096 Nov 20 10:00 name` (8 fields before the name; links lose ` -> target`).
fn ls_line(line: &str) -> Option<Listed> {
    let mode = line.split_whitespace().next()?;
    if mode.len() < 10 || !"-dlcbps".contains(mode.chars().next()?) {
        return None;
    }
    let mut rest = line;
    let mut size = None;
    for index in 0..8 {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace)?;
        if index == 4 {
            size = rest[..end].parse::<u64>().ok();
        }
        rest = &rest[end..];
    }
    let mut name = rest.trim_start().to_owned();
    let kind = kind_of(mode.chars().next()?);
    if kind == ListedKind::Link
        && let Some((n, _)) = name.split_once(" -> ")
    {
        name = n.to_owned();
    }
    Some(Listed {
        name,
        kind,
        size,
        modified: None,
    })
}

/// Entries of a listing (`find` or `ls` output); unsafe or unparsable names are counted in `skipped`.
pub fn parse_listing(output: &str) -> (Vec<Listed>, usize) {
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut skipped = 0;
    for line in output.lines() {
        if line.is_empty() || line.starts_with("total ") {
            continue;
        }
        match find_line(line).or_else(|| stat_line(line)).or_else(|| ls_line(line)) {
            Some(entry) if entry.name == "." || entry.name == ".." => {}
            // a fallback ran after a command that failed halfway (unreadable entry): the first line of a name wins
            Some(entry) if seen.contains(&entry.name) => {}
            Some(entry) if path::is_safe_name(&entry.name) => {
                seen.insert(entry.name.clone());
                entries.push(entry);
            }
            _ => skipped += 1,
        }
    }
    (entries, skipped)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(quote("/a b/c").unwrap(), "'/a b/c'");
        assert_eq!(quote("x'; rm -rf ~; '").unwrap(), r"'x'\''; rm -rf ~; '\'''");
        assert!(quote("a\nb").is_err() && quote("").is_err());
        // backslashes stand outside the quotes: fish reads `\'` / `\\` inside single quotes as escapes
        assert_eq!(quote(r"C:\logs\a").unwrap(), r"'C:'\\'logs'\\'a'");
        assert_eq!(quote(r"\';id;#").unwrap(), r"''\\''\'';id;#'");
        for value in [r"a\", r"\'", r"a\\'b", r"x\';touch m;#", "plain"] {
            assert!(!backslash_inside_quotes(&quote(value).unwrap()), "{value}");
        }
        assert!(list_command("/srv/$(id)").unwrap().contains("'/srv/$(id)'"));
        assert_eq!(scp_source("h-sftp", "/r/a.csv").unwrap(), "h-sftp:'/r/a.csv'");
    }

    /// A backslash between an opening and a closing `'` (outside quotes `\` escapes the next character).
    fn backslash_inside_quotes(word: &str) -> bool {
        let mut quoted = false;
        let mut chars = word.chars();
        while let Some(c) = chars.next() {
            match (quoted, c) {
                (true, '\\') => return true,
                (_, '\'') => quoted = !quoted,
                (false, '\\') => {
                    chars.next();
                }
                _ => {}
            }
        }
        false
    }

    #[test]
    fn listings() {
        let find = "f\t4102\t1732700000.5\treport 1.csv\nd\t4096\t1732600000.0\tarchive\nf\t1\t1\t../evil\n";
        let (entries, skipped) = parse_listing(find);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "report 1.csv");
        assert_eq!(entries[0].modified, Some(1_732_700_000));
        assert_eq!(skipped, 1);
        let ls = "total 12\ndrwxr-xr-x  2 1000 1000 4096 Nov 20 10:00 .\n-rw-r--r--  1 1000 1000 88120 Nov 20 10:00 monthly report.xlsx\nlrwxrwxrwx  1 0 0 9 Jan  1  2025 current -> monthly\n";
        let (entries, _) = parse_listing(ls);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "monthly report.xlsx");
        assert_eq!(entries[0].size, Some(88_120));
        assert_eq!(
            (entries[1].name.as_str(), entries[1].kind),
            ("current", ListedKind::Link)
        );
        // BusyBox: `find -exec stat -c` – names byte for byte, the folder prefix dropped
        let stat = "drwxr-sr-x\t40\t1795807144\t/home/dev/files/Ümlaut & Spaces\n-rw-r--r--\t53\t1795807144\t/home/dev/files/.hidden\n";
        let (entries, skipped) = parse_listing(stat);
        assert_eq!(skipped, 0);
        assert_eq!(
            (entries[0].name.as_str(), entries[0].kind, entries[0].modified),
            ("Ümlaut & Spaces", ListedKind::Dir, Some(1_795_807_144))
        );
        assert_eq!((entries[1].name.as_str(), entries[1].size), (".hidden", Some(53)));
        assert!(list_command("/x").unwrap().contains("-exec stat -c"));
        let twice = "f\t1\t1\ta.txt\n-rw-r--r--\t1\t1\t/x/a.txt\n";
        assert_eq!(parse_listing(twice).0.len(), 1);
    }
}

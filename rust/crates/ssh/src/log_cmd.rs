//! Remote commands of log modules (ADR 0062). Every operation is one **fixed** script run as
//! `sh -c '<script>' molecp-log <arg> …`: the script text never changes with a request, every value (paths, numbers,
//! grep words, the jq argument, the reader script) is a positional parameter, each one a single-quoted word from
//! [`quote`] – the only quoting that reaches the remote shell. Scripts are one line (any login shell runs them),
//! read files only through `<"$f"` redirections (no option parsing of names), use no `eval`, no `sudo`, no `awk` /
//! `sed` / `perl`, and find the module's files with `find -maxdepth 1 -name` – the file name's `*` / `?` are that
//! `-name` pattern on purpose (ADR 0062 addendum 2026-12-15), never `[` or `\`; every other script takes concrete
//! files only. The jq program
//! travels on stdin, not in argv. Output from the server is untrusted and parsed here.

use molecp_core::text::has_control_characters;

use crate::remote_cmd::quote;

/// The marker between the head and the tail of a sample.
pub const SAMPLE_SPLIT: &str = "--molecp-tail--";
/// stderr prefix of the scripts' own messages.
pub const NOTE: &str = "molecp-log:";

/// One remote command: the command line for `ssh <alias> -- <command>` and what to write to its stdin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub command: String,
    pub stdin: Vec<u8>,
}

fn script(body: &str, args: &[&str]) -> Result<Script, String> {
    let mut command = format!("sh -c {} molecp-log", quote(body)?);
    for a in args {
        command.push(' ');
        command.push_str(&if a.is_empty() { "''".to_owned() } else { quote(a)? });
    }
    Ok(Script {
        command,
        stdin: Vec::new(),
    })
}

/// A module's path as the listing accepts it: absolute, no `..`, no control characters or backslash; `*` / `?` only
/// in the file name.
pub fn pattern_ok(path: &str) -> Result<(), String> {
    if let Some(p) = molecp_core::log_format::path_problem(path) {
        return Err(format!("The log path {p}"));
    }
    if has_control_characters(path) || path.contains('\\') {
        return Err("The log path contains control characters or “\\”".into());
    }
    Ok(())
}

/// One concrete file as the reading scripts accept it: like [`pattern_ok`], and no wildcard at all.
pub fn path_ok(path: &str) -> Result<(), String> {
    pattern_ok(path)?;
    if path.contains(['*', '?']) {
        return Err("The log path names no single file (* or ?)".into());
    }
    Ok(())
}

/// The time limit function `to` (GNU / `BusyBox` `timeout`; without it the local side's limit ends the run).
/// Also `$ni`: `nice -n 10` where the server has it (`BusyBox` builds without the applet exist – seen 2026-12-12 with
/// Debian's busybox) – expanded unquoted on purpose, a fixed text.
const TO: &str = "if command -v timeout >/dev/null 2>&1; then to() { timeout \"$t\" \"$@\"; }; else to() { \"$@\"; }; fi; \
if command -v nice >/dev/null 2>&1; then ni='nice -n 10'; else ni=; fi";

/// The reader: every file in order, `.gz` decompressed – a parameter of the run scripts (`sh -c "$r"`).
const READER: &str =
    "for f in \"$@\"; do case \"$f\" in *.gz) gzip -cd <\"$f\";; *) cat <\"$f\";; esac || exit 1; done";

// ---------------------------------------------------------------------------------------------------------------- probe

const PROBE: &str = "if command -v jq >/dev/null 2>&1; then echo \"jq=$(jq --version 2>&1 | head -n 1)\"; fi; \
for x in gzip timeout; do if command -v \"$x\" >/dev/null 2>&1; then echo \"$x=yes\"; fi; done; \
echo \"os=$(uname -s 2>/dev/null)\"; echo shell=yes";

/// What the server offers (decides the mode: jq ≥ 1.6 full, else reduced).
pub fn probe() -> Result<Script, String> {
    script(PROBE, &[])
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Probe {
    /// `jq --version` output.
    pub jq: Option<String>,
    pub gzip: bool,
    pub timeout: bool,
    pub os: String,
    /// The script's last line arrived: a shell ran it. An SFTP-only account (`ForceCommand internal-sftp`) accepts
    /// the command and answers nothing a shell would print (seen 2026-12-12 in the e2e test) – minimal mode then.
    pub shell: bool,
}

pub fn parse_probe(output: &str) -> Probe {
    let mut p = Probe::default();
    for line in output.lines() {
        match line.split_once('=') {
            Some(("jq", v)) => p.jq = Some(v.trim().chars().take(40).collect()),
            Some(("gzip", "yes")) => p.gzip = true,
            Some(("timeout", "yes")) => p.timeout = true,
            Some(("os", v)) => p.os = v.trim().chars().take(40).collect(),
            Some(("shell", "yes")) => p.shell = true,
            _ => {}
        }
    }
    p
}

// ---------------------------------------------------------------------------------------------------------------- files

/// Size, modification time and path of each file `find` selects: GNU find's `-printf`, else `stat -c` (`BusyBox`),
/// else BSD `stat -f` (macOS / FreeBSD servers – seen 2026-12-13 on the macOS CI: neither of the first two exists).
/// The variant is chosen **once** by a probe on `/`, never by the exit status of the listing itself: GNU find ends
/// with 1 after printing everything when one folder below cannot be read (or `head` closed the pipe), and the
/// fallback then listed every file a second time ("Detect Logs…" showed each log twice, 2026-12-15).
const FILE_INFO: &str = "if LC_ALL=C find / -maxdepth 0 -printf '' >/dev/null 2>&1; then \
i() { LC_ALL=C find \"$@\" -printf '%s %T@ %p\\n' 2>/dev/null; }; \
elif LC_ALL=C stat -c %s / >/dev/null 2>&1; then i() { LC_ALL=C find \"$@\" -exec stat -c '%s %Y %n' {} + 2>/dev/null; }; \
else i() { LC_ALL=C find \"$@\" -exec stat -f '%z %m %N' {} + 2>/dev/null; }; fi; ";

const LIST: &str = "d=$1; b=$2; if [ \"$3\" = yes ]; then n=\"$b*\"; else n=$b; fi; \
i \"$d\" -maxdepth 1 -type f -name \"$n\"; \
if [ ! -r \"$d/$b\" ] && [ -e \"$d/$b\" ]; then echo \"unreadable $d/$b\"; fi";

/// The log file – every file the name's wildcards match – and (with `rotated`) their rotated siblings `<name>*` in
/// the same folder.
pub fn list_files(path: &str, rotated: bool) -> Result<Script, String> {
    pattern_ok(path)?;
    let (dir, base) = path.rsplit_once('/').ok_or("The log path needs a folder")?;
    let dir = if dir.is_empty() { "/" } else { dir };
    script(
        &format!("{FILE_INFO}{LIST}"),
        &[dir, base, if rotated { "yes" } else { "no" }],
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFile {
    pub path: String,
    pub size: u64,
    /// Unix seconds.
    pub modified: i64,
}

impl LogFile {
    /// Case-sensitive like the reader's `case "$f" in *.gz)`.
    #[allow(clippy::case_sensitive_file_extension_comparisons)]
    pub fn compressed(&self) -> bool {
        self.path.ends_with(".gz")
    }
}

/// Files of a listing that lie in the log's folder and match its name followed by anything (`<name>*`, the output is
/// the server's); newest last. Also reports whether the log itself exists but cannot be read.
pub fn parse_files(output: &str, path: &str) -> (Vec<LogFile>, bool) {
    let (folder, base) = path.rsplit_once('/').unwrap_or(("", path));
    let siblings = format!("{base}*");
    let mut files: Vec<LogFile> = Vec::new();
    let mut unreadable = false;
    for line in output.lines() {
        if line.strip_prefix("unreadable ") == Some(path) {
            unreadable = true;
            continue;
        }
        let mut parts = line.splitn(3, ' ');
        let (Some(size), Some(time), Some(name)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(size), Some(Ok(modified))) = (size.parse::<u64>(), time.split('.').next().map(str::parse::<i64>))
        else {
            continue;
        };
        let in_folder = name
            .rsplit_once('/')
            .is_some_and(|(f, n)| f == folder && molecp_core::log_format::name_matches(&siblings, n));
        if in_folder && path_ok(name).is_ok() && !files.iter().any(|f| f.path == name) {
            files.push(LogFile {
                path: name.to_owned(),
                size,
                modified,
            });
        }
    }
    sort_newest_last(&mut files);
    (files, unreadable)
}

/// Oldest first. Files with the same time (whole seconds – a rotation right after a write): the log itself after its
/// rotated copies, `access.log.2.gz` before `access.log`.
pub fn sort_newest_last(files: &mut [LogFile]) {
    files.sort_by(|a, b| a.modified.cmp(&b.modified).then_with(|| b.path.cmp(&a.path)));
}

/// The files a run reads: oldest first, a file last written before `from` (Unix s) holds only older lines and is
/// skipped; the newest file is always read. `max_files` keeps the newest ones.
pub fn choose_files(files: &[LogFile], from: Option<i64>, max_files: usize) -> Vec<LogFile> {
    let newest = files.len().saturating_sub(1);
    let chosen: Vec<LogFile> = files
        .iter()
        .enumerate()
        .filter(|(i, f)| *i == newest || from.is_none_or(|from| f.modified >= from))
        .map(|(_, f)| f.clone())
        .collect();
    let skip = chosen.len().saturating_sub(max_files.max(1));
    chosen.into_iter().skip(skip).collect()
}

// ---------------------------------------------------------------------------------------------------------------- sample

const SAMPLE: &str = "f=$1; case \"$f\" in *.gz) gzip -cd <\"$f\" | head -n \"$2\";; \
*) head -n \"$2\" <\"$f\"; echo \"$4\"; tail -n \"$3\" <\"$f\";; esac | head -c \"$5\"";

/// The first `head` and last `tail` lines of a file (one `.gz`: only the head), at most `max_bytes`.
pub fn sample(path: &str, head: u32, tail: u32, max_bytes: u64) -> Result<Script, String> {
    path_ok(path)?;
    script(
        SAMPLE,
        &[
            path,
            &head.to_string(),
            &tail.to_string(),
            SAMPLE_SPLIT,
            &max_bytes.to_string(),
        ],
    )
}

/// (head lines, tail lines) of a sample (a cut last line is dropped).
pub fn split_sample(output: &str, cut: bool) -> (Vec<String>, Vec<String>) {
    let mut lines: Vec<String> = output.lines().map(str::to_owned).collect();
    if cut && !output.ends_with('\n') {
        lines.pop();
    }
    match lines.iter().position(|l| l == SAMPLE_SPLIT) {
        Some(i) => {
            let tail = lines.split_off(i + 1);
            lines.pop();
            (lines, tail)
        }
        None => (lines, Vec::new()),
    }
}

// ---------------------------------------------------------------------------------------------------------------- runs

/// Limits of one run on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunLimits {
    pub seconds: u32,
    /// Output cap (`head -c`).
    pub max_bytes: u64,
}

const JQ_RUN: &str = "r=$1; t=$2; m=$3; p=$4; shift 4; prog=$(cat); TO; \
{ to $ni sh -c \"$r\" molecp-reader \"$@\" || echo \"NOTE reader ended ($?)\" >&2; } \
| HOME=/nonexistent $ni jq -n -R -c --argjson p \"$p\" \"$prog\" | head -c \"$m\"";

/// The full mode: the files through the fixed jq `program` (on stdin) with its `$p` argument (`params`, one line of
/// JSON). The reader is stopped at the time limit; jq then prints what it counted so far.
pub fn jq_run(files: &[String], params: &str, program: &str, limits: RunLimits) -> Result<Script, String> {
    for f in files {
        path_ok(f)?;
    }
    let body = JQ_RUN.replace("TO", TO).replace("NOTE", NOTE);
    let (t, m) = (limits.seconds.to_string(), limits.max_bytes.to_string());
    let mut args = vec![READER, &t, &m, params];
    args.extend(files.iter().map(String::as_str));
    let mut s = script(&body, &args)?;
    s.stdin = program.as_bytes().to_vec();
    Ok(s)
}

/// One `grep -F` step of the reduced mode: the line must contain one of `words`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrepStep {
    pub words: Vec<String>,
    pub ignore_case: bool,
}

/// Steps the grep script has room for.
pub const GREP_STEPS: usize = 4;

const GREP_RUN: &str = "r=$1; t=$2; m=$3; z=$4; c1=$5; w1=$6; c2=$7; w2=$8; c3=$9; shift 9; w3=$1; c4=$2; w4=$3; \
shift 3; TO; g() { if [ -z \"$2\" ]; then cat; else set -- \"$1\" \"$(printf %s \"$2\" | tr / '\\n')\"; \
if [ \"$1\" = i ]; then LC_ALL=C grep -F -i -e \"$2\"; else LC_ALL=C grep -F -e \"$2\"; fi; fi; }; \
z() { if [ \"$z\" = yes ]; then gzip -1c; else cat; fi; }; \
{ to $ni sh -c \"$r\" molecp-reader \"$@\" || echo \"NOTE reader ended ($?)\" >&2; } \
| g \"$c1\" \"$w1\" | g \"$c2\" \"$w2\" | g \"$c3\" \"$w3\" | g \"$c4\" \"$w4\" | z | head -c \"$m\"";

/// The reduced mode (no jq): the files through up to four `grep -F` steps (words of plain characters only, never
/// `/` – the script's word separator), compressed with `gzip -1` when the server has it. The exact check runs
/// locally on what arrives.
pub fn grep_run(files: &[String], steps: &[GrepStep], gzip: bool, limits: RunLimits) -> Result<Script, String> {
    if steps.len() > GREP_STEPS {
        return Err(format!("At most {GREP_STEPS} grep steps"));
    }
    for f in files {
        path_ok(f)?;
    }
    let plain = |w: &String| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || " _.:-@,;=+".contains(c));
    if steps.iter().any(|s| s.words.is_empty() || !s.words.iter().all(plain)) {
        return Err("A grep word holds characters outside the plain set".into());
    }
    let body = GREP_RUN.replace("TO", TO).replace("NOTE", NOTE);
    let (t, m) = (limits.seconds.to_string(), limits.max_bytes.to_string());
    let mut owned: Vec<String> = Vec::new();
    for i in 0..GREP_STEPS {
        match steps.get(i) {
            Some(s) => {
                owned.push(if s.ignore_case { "i" } else { "c" }.to_owned());
                owned.push(s.words.join("/"));
            }
            None => owned.extend([String::new(), String::new()]),
        }
    }
    let mut args = vec![READER, &t, &m, if gzip { "yes" } else { "no" }];
    args.extend(owned.iter().map(String::as_str));
    args.extend(files.iter().map(String::as_str));
    script(&body, &args)
}

const TAIL: &str = "tail -n \"$2\" <\"$1\" | head -c \"$3\"";

/// The newest `lines` of one (uncompressed) file.
pub fn tail(path: &str, lines: u32, max_bytes: u64) -> Result<Script, String> {
    path_ok(path)?;
    script(TAIL, &[path, &lines.to_string(), &max_bytes.to_string()])
}

// ---------------------------------------------------------------------------------------------------------------- follow

const FOLLOW: &str = "f=$1; s=$2; m=$3; set -- $(LC_ALL=C ls -iLn \"$f\" 2>/dev/null); \
if [ $# -lt 6 ]; then echo none; elif [ ! -r \"$f\" ]; then echo unreadable; \
else echo \"pos $1 $6\"; if [ \"$m\" -gt 0 ]; then tail -c +\"$s\" <\"$f\" | head -c \"$m\"; fi; fi";

/// The live view (ADR 0062 addendum): one line `pos <inode> <size>` of the current file (`ls -iLn`, POSIX), then at
/// most `max_bytes` from byte `start` (0-based). `max_bytes` 0 = only the position.
pub fn follow(path: &str, start: u64, max_bytes: u64) -> Result<Script, String> {
    path_ok(path)?;
    script(
        FOLLOW,
        &[path, &start.saturating_add(1).to_string(), &max_bytes.to_string()],
    )
}

/// What [`follow`] printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed<'a> {
    /// Inode, size, then the bytes read.
    At {
        file: String,
        size: u64,
        data: &'a [u8],
    },
    Missing,
    Unreadable,
}

pub fn parse_follow(output: &[u8]) -> Result<Followed<'_>, String> {
    let (head, data) = match output.iter().position(|b| *b == b'\n') {
        Some(i) => (&output[..i], &output[i + 1..]),
        None => (output, &output[output.len()..]),
    };
    let head = String::from_utf8_lossy(head);
    let words: Vec<&str> = head.split_whitespace().collect();
    match words.as_slice() {
        ["none"] => Ok(Followed::Missing),
        ["unreadable"] => Ok(Followed::Unreadable),
        ["pos", inode, size] if inode.chars().all(|c| c.is_ascii_digit()) => Ok(Followed::At {
            file: (*inode).to_owned(),
            size: size.parse().map_err(|_| "The server answered an unknown file size")?,
            data,
        }),
        _ => Err("The server's answer is not a file position".into()),
    }
}

// ---------------------------------------------------------------------------------------------------------------- detect

const DETECT: &str = "i /var/log -maxdepth 2 -type f \\( -name '*log' -o -name '*.json' -o -name '*.csv' \
-o -name syslog -o -name messages \\) | head -n 500; \
for f in \"$@\"; do if [ -f \"$f\" ] && [ -r \"$f\" ]; then echo \"readable $f\"; fi; done";

/// "Detect Logs…" (on request only, ADR 0055): log-like files in `/var/log` (depth 2) and which well-known places
/// (preset paths) the login can read.
pub fn detect(known: &[&str]) -> Result<Script, String> {
    for p in known {
        path_ok(p)?;
    }
    script(&format!("{FILE_INFO}{DETECT}"), known)
}

/// Found files (size, time unknown for the known places) and readable known places, untrusted paths checked.
pub fn parse_detect(output: &str) -> (Vec<LogFile>, Vec<String>) {
    let mut found = Vec::new();
    let mut readable = Vec::new();
    for line in output.lines() {
        if let Some(p) = line.strip_prefix("readable ") {
            if path_ok(p).is_ok() && !readable.iter().any(|r| r == p) {
                readable.push(p.to_owned());
            }
            continue;
        }
        let mut parts = line.splitn(3, ' ');
        if let (Some(Ok(size)), Some(Some(Ok(modified))), Some(name)) = (
            parts.next().map(str::parse::<u64>),
            parts.next().map(|t| t.split('.').next().map(str::parse::<i64>)),
            parts.next(),
        ) && path_ok(name).is_ok()
            && !found.iter().any(|f: &LogFile| f.path == name)
        {
            found.push(LogFile {
                path: name.to_owned(),
                size,
                modified,
            });
        }
    }
    (found, readable)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::io::Write as _;
    #[cfg(unix)]
    use std::process::{Command, Stdio};

    #[cfg(unix)]
    /// Runs a command line like the remote login shell would.
    fn run(s: &Script) -> (String, String) {
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(&s.command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&s.stdin).unwrap();
        let out = child.wait_with_output().unwrap();
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    #[cfg(unix)]
    fn folder(test: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("molecp-logcmd-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)] // runs the server scripts with the local /bin/sh (log servers are Unix)
    #[test]
    fn hostile_names_and_values() {
        let dir = folder("hostile");
        let name = "it's $(touch pwned) `id` a b.log";
        let path = format!("{}/{name}", dir.display());
        std::fs::write(&path, "one GET 404\ntwo POST 200\nthree GET 500\n").unwrap();
        std::fs::write(format!("{path}.1"), "zero GET 404\n").unwrap();
        let (out, _) = run(&list_files(&path, true).unwrap());
        let (files, unreadable) = parse_files(&out, &path);
        assert!(!unreadable);
        assert_eq!(files.len(), 2, "{out}");
        let names: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
        let (out, err) = run(&grep_run(
            &names,
            &[GrepStep {
                words: vec!["GET".into(), "zzz".into()],
                ignore_case: false,
            }],
            false,
            RunLimits {
                seconds: 10,
                max_bytes: 1000,
            },
        )
        .unwrap());
        assert_eq!(out.lines().count(), 3, "{out} {err}");
        let (out, _) = run(&tail(&path, 1, 100).unwrap());
        assert_eq!(out, "three GET 500\n");
        let (out, _) = run(&sample(&path, 1, 1, 1000).unwrap());
        assert_eq!(
            split_sample(&out, false),
            (vec!["one GET 404".to_owned()], vec!["three GET 500".to_owned()])
        );
        assert!(!dir.join("pwned").exists() && !std::path::Path::new("pwned").exists());
        assert!(
            grep_run(
                &names,
                &[GrepStep {
                    words: vec!["a/b".into()],
                    ignore_case: false
                }],
                false,
                RunLimits {
                    seconds: 1,
                    max_bytes: 1
                }
            )
            .is_err()
        );
        assert!(list_files("/var/log/*/x.log", true).is_err());
        assert!(tail("/var/log/*.log", 1, 1).is_err());
        assert!(list_files("/var/log/../etc/shadow", false).is_err());
        assert!(tail("relative.log", 1, 1).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)] // runs the server scripts with the local /bin/sh (log servers are Unix)
    #[test]
    fn wildcard_names_and_unreadable_folders() {
        let dir = folder("wildcard");
        for name in ["a.access.log", "a.access.log.1", "b.access.log", "error.log"] {
            std::fs::write(dir.join(name), "x\n").unwrap();
        }
        std::fs::create_dir(dir.join("c.access.log.d")).unwrap();
        let pattern = format!("{}/*.access.log", dir.display());
        let names = |rotated: bool| {
            let (out, _) = run(&list_files(&pattern, rotated).unwrap());
            let mut names: Vec<String> = parse_files(&out, &pattern)
                .0
                .into_iter()
                .map(|f| f.path.rsplit('/').next().unwrap().to_owned())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(false), ["a.access.log", "b.access.log"]);
        assert_eq!(names(true), ["a.access.log", "a.access.log.1", "b.access.log"]);
        // a folder find cannot read made it end with 1 after the listing – each file was listed twice (2026-12-15)
        let locked = dir.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::write(locked.join("x.log"), "x\n").unwrap();
        Command::new("chmod").arg("000").arg(&locked).status().unwrap();
        let (out, _) = run(&script(&format!("{FILE_INFO}i \"$1\" -type f"), &[&dir.to_string_lossy()]).unwrap());
        let mut lines: Vec<&str> = out.lines().map(|l| l.splitn(3, ' ').nth(2).unwrap_or(l)).collect();
        let all = lines.len();
        lines.sort_unstable();
        lines.dedup();
        assert_eq!(all, lines.len(), "{out}");
        assert!(lines.len() >= 4, "{out}");
        Command::new("chmod").arg("700").arg(&locked).status().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)] // runs the server scripts with the local /bin/sh (log servers are Unix)
    #[test]
    fn jq_run_reads_rotated_and_compressed() {
        if Command::new("jq").arg("--version").output().is_err() || Command::new("gzip").arg("-V").output().is_err() {
            return;
        }
        let dir = folder("jq");
        let path = format!("{}/app.log", dir.display());
        std::fs::write(&path, "c\n").unwrap();
        std::fs::write(format!("{path}.1"), "b\n").unwrap();
        std::fs::write(format!("{path}.2"), "a\n").unwrap();
        Command::new("gzip").arg(format!("{path}.2")).status().unwrap();
        let files = vec![format!("{path}.2.gz"), format!("{path}.1"), path.clone()];
        let program = "[inputs] | join(\",\") | {lines: ., p: $p}";
        let s = jq_run(
            &files,
            r#"{"v":"'; $(touch pwned)"}"#,
            program,
            RunLimits {
                seconds: 10,
                max_bytes: 10_000,
            },
        )
        .unwrap();
        let (out, err) = run(&s);
        assert_eq!(
            out.trim(),
            r#"{"lines":"a,b,c","p":{"v":"'; $(touch pwned)"}}"#,
            "{err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn follows() {
        let s = follow("/var/log/a b.log", 99, 4096).unwrap();
        assert!(s.command.contains("'/var/log/a b.log' '100' '4096'"), "{}", s.command);
        assert!(follow("relative.log", 0, 1).is_err());
        assert_eq!(
            parse_follow(b"pos 12 5000\nline 1\nline").unwrap(),
            Followed::At {
                file: "12".into(),
                size: 5000,
                data: b"line 1\nline"
            }
        );
        assert_eq!(parse_follow(b"none\n").unwrap(), Followed::Missing);
        assert_eq!(parse_follow(b"unreadable\n").unwrap(), Followed::Unreadable);
        assert!(parse_follow(b"pos x 1\n").is_err());
        assert!(parse_follow(b"").is_err());
    }

    #[test]
    fn parses() {
        let p = parse_probe("jq=jq-1.7.1\ngzip=yes\ntimeout=yes\nos=Linux\nshell=yes\n");
        assert_eq!(p.jq.as_deref(), Some("jq-1.7.1"));
        assert!(p.gzip && p.timeout && p.os == "Linux" && p.shell);
        // an SFTP-only login prints nothing a shell would: no shell
        assert!(!parse_probe("").shell);
        assert!(!parse_probe("\0\0\0\x05\x02").shell);
        let out = "10 1700000100.5 /var/log/a.log\n5 1700000000.1 /var/log/a.log.1\n5 1700000000.1 /var/log/a.log.1\n\
                   7 1700000000 /var/log/other/a.log.2\n1 2 /var/log/b.log\n";
        let (files, _) = parse_files(out, "/var/log/a.log");
        assert_eq!(
            files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["/var/log/a.log.1", "/var/log/a.log"]
        );
        assert_eq!(choose_files(&files, Some(1_700_000_050), 10).len(), 1);
        assert_eq!(choose_files(&files, None, 1)[0].path, "/var/log/a.log");
        let (found, readable) =
            parse_detect("12 1700000000.0 /var/log/nginx/access.log\nreadable /var/log/syslog\nx\n");
        assert_eq!((found.len(), readable), (1, vec!["/var/log/syslog".to_owned()]));
        let (found, readable) = parse_detect(
            "12 1700000000.0 /var/log/a.log\n12 1700000000.0 /var/log/a.log\nreadable /var/log/b\nreadable /var/log/b\n",
        );
        assert_eq!((found.len(), readable.len()), (1, 1));
    }
}

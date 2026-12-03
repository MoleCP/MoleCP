//! Reader of the user's OpenSSH client config (`~/.ssh/config` and every file it includes) – pure: the files come
//! through [`ConfigFiles`], so the same rules run headless in the self-test. Used for the SSH export's conflict check
//! and the "Import from ~/.ssh/config" function; it is read only on the user's request (ADR 0055).
//!
//! `Include` is followed like ssh does (`ssh_config(5)`): anywhere in a file – also inside a `Host` / `Match` block,
//! where the included lines continue that block until the included file starts its own –, several arguments per line,
//! glob patterns (sorted matches), `~/` expanded, relative paths below `~/.ssh`, missing files ignored, at most
//! [`MAX_INCLUDE_DEPTH`] levels. Before this reader the export check read `~/.ssh/config` plus every
//! `~/.ssh/conf.d/*.conf` – also files no `Include` named – and never followed other includes (2026-12-03).
//!
//! The text is untrusted input in the sense that nothing of it is executed or rendered back: the reader only
//! collects keywords and arguments; what may be taken over is decided by the caller.

/// ssh's own limit for nested `Include`s (`READCONF_MAX_DEPTH`).
pub const MAX_INCLUDE_DEPTH: usize = 16;

/// What the reader needs from the file system – real files in `molecp-engine`, a map in tests.
pub trait ConfigFiles {
    /// Text of the file at an absolute path (links followed); `None` = missing or unreadable.
    fn read(&self, path: &str) -> Option<String>;
    /// Absolute paths matching a glob pattern (`*`, `?`) – only regular files; order does not matter.
    fn glob(&self, pattern: &str) -> Vec<String>;
}

/// One option line: keyword in lower case (ssh's keywords are case-insensitive) and its arguments, quotes removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigOption {
    pub keyword: String,
    pub args: Vec<String>,
}

/// A `Host` block with the options that follow it (also from files included inside it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostBlock {
    /// Patterns as written, negations (`!x`) included.
    pub patterns: Vec<String>,
    /// File (absolute path) and 1-based line of the `Host` line.
    pub file: String,
    pub line: usize,
    pub options: Vec<ConfigOption>,
}

impl HostBlock {
    /// Patterns that name one host: no wildcard, no negation – the candidates for an import.
    pub fn concrete_aliases(&self) -> Vec<&str> {
        self.patterns
            .iter()
            .map(String::as_str)
            .filter(|p| !p.starts_with('!') && !p.contains(['*', '?']))
            .collect()
    }

    /// First value of a keyword (ssh: the first value obtained wins).
    pub fn first(&self, keyword: &str) -> Option<&[String]> {
        self.options
            .iter()
            .find(|o| o.keyword == keyword)
            .map(|o| o.args.as_slice())
    }
}

/// Why a line or an `Include` was not followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigProblem {
    /// `Include` nested deeper than [`MAX_INCLUDE_DEPTH`] (also what a file including itself ends in).
    TooDeep { file: String, line: usize },
    /// `Include` without an argument, or an unterminated quote.
    BadLine { file: String, line: usize },
}

/// Everything read from the config and its includes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshConfig {
    /// Options before the first `Host` / `Match` of the main file (and of files included there).
    pub global: Vec<ConfigOption>,
    pub hosts: Vec<HostBlock>,
    /// `Match` blocks are conditional on things only ssh knows at connect time – counted, never taken over.
    pub match_blocks: usize,
    /// Every file read, in reading order (absolute paths; the main file first when it exists).
    pub files: Vec<String>,
    pub problems: Vec<ConfigProblem>,
}

/// Where a line's options go while reading.
#[derive(Debug, Clone, Copy)]
enum Block {
    Global,
    Host(usize),
    Match,
}

/// Reads `main` (absolute path, usually `<ssh_dir>/config`) and its includes. `home` expands `~/`, `ssh_dir` is the
/// base of relative `Include` paths (ssh: `~/.ssh` for the user's config).
pub fn read(main: &str, home: &str, ssh_dir: &str, files: &dyn ConfigFiles) -> SshConfig {
    let mut reader = Reader {
        home,
        ssh_dir,
        files,
        out: SshConfig::default(),
    };
    reader.file(main, Block::Global, 0);
    reader.out
}

#[derive(Debug)]
struct Reader<'a> {
    home: &'a str,
    ssh_dir: &'a str,
    files: &'a dyn ConfigFiles,
    out: SshConfig,
}

impl std::fmt::Debug for dyn ConfigFiles + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConfigFiles")
    }
}

impl Reader<'_> {
    fn file(&mut self, path: &str, mut block: Block, depth: usize) {
        let Some(text) = self.files.read(path) else {
            return;
        };
        self.out.files.push(path.to_owned());
        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            let Some(parsed) = tokenize(raw) else {
                continue;
            };
            let Ok((keyword, args)) = parsed else {
                self.out.problems.push(ConfigProblem::BadLine {
                    file: path.to_owned(),
                    line,
                });
                continue;
            };
            match keyword.as_str() {
                "host" => {
                    self.out.hosts.push(HostBlock {
                        patterns: args,
                        file: path.to_owned(),
                        line,
                        options: Vec::new(),
                    });
                    block = Block::Host(self.out.hosts.len() - 1);
                }
                "match" => {
                    self.out.match_blocks += 1;
                    block = Block::Match;
                }
                "include" => {
                    if args.is_empty() {
                        self.out.problems.push(ConfigProblem::BadLine {
                            file: path.to_owned(),
                            line,
                        });
                    } else if depth + 1 > MAX_INCLUDE_DEPTH {
                        self.out.problems.push(ConfigProblem::TooDeep {
                            file: path.to_owned(),
                            line,
                        });
                    } else {
                        for arg in &args {
                            for included in self.expand(arg) {
                                self.file(&included, block, depth + 1);
                            }
                        }
                    }
                }
                _ => {
                    let option = ConfigOption { keyword, args };
                    match block {
                        Block::Global => self.out.global.push(option),
                        Block::Host(i) => {
                            if let Some(host) = self.out.hosts.get_mut(i) {
                                host.options.push(option);
                            }
                        }
                        Block::Match => {}
                    }
                }
            }
        }
    }

    /// Files an `Include` argument names: `~/` expanded, relative to `ssh_dir`, globs sorted like ssh's `glob(3)`.
    fn expand(&self, arg: &str) -> Vec<String> {
        let path = if let Some(rest) = arg.strip_prefix("~/") {
            format!("{}/{rest}", self.home.trim_end_matches('/'))
        } else if arg.starts_with('/') {
            arg.to_owned()
        } else {
            format!("{}/{arg}", self.ssh_dir.trim_end_matches('/'))
        };
        if path.contains(['*', '?']) {
            let mut found = self.files.glob(&path);
            found.sort();
            found
        } else {
            vec![path]
        }
    }
}

/// Splits a config line into keyword (lower case) and arguments: `#` comments and empty lines → `None`; keyword and
/// first argument may be separated by `=` (`Host=a`); arguments in double quotes may contain spaces. An unterminated
/// quote → `Some(Err(()))`.
#[allow(clippy::result_unit_err)]
pub fn tokenize(line: &str) -> Option<Result<(String, Vec<String>), ()>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(line.len());
    let keyword = line[..end].to_lowercase();
    let mut rest = line[end..].trim_start();
    if let Some(after) = rest.strip_prefix('=') {
        rest = after.trim_start();
    }
    let mut args = Vec::new();
    let mut chars = rest.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut arg = String::new();
        if c == '"' {
            chars.next();
            let mut closed = false;
            for c in chars.by_ref() {
                if c == '"' {
                    closed = true;
                    break;
                }
                arg.push(c);
            }
            if !closed {
                return Some(Err(()));
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                arg.push(c);
                chars.next();
            }
        }
        args.push(arg);
    }
    Some(Ok((keyword, args)))
}

/// In-memory files for the self-test and unit tests: path → text; `glob` matches `*` / `?` per path segment.
#[derive(Debug, Default)]
pub struct MemoryFiles(pub Vec<(String, String)>);

impl ConfigFiles for MemoryFiles {
    fn read(&self, path: &str) -> Option<String> {
        self.0.iter().find(|(p, _)| p == path).map(|(_, t)| t.clone())
    }

    fn glob(&self, pattern: &str) -> Vec<String> {
        self.0
            .iter()
            .filter(|(p, _)| path_glob_match(pattern, p))
            .map(|(p, _)| p.clone())
            .collect()
    }
}

/// `*` and `?` within one path segment (they never match `/`), like `glob(3)` for file names.
pub fn path_glob_match(pattern: &str, path: &str) -> bool {
    fn inner(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len())
                .take_while(|&i| i == 0 || t[i - 1] != '/')
                .any(|i| inner(rest, &t[i..])),
            Some(('?', rest)) => t.first().is_some_and(|&c| c != '/') && inner(rest, &t[1..]),
            Some((c, rest)) => t.first() == Some(c) && inner(rest, &t[1..]),
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = path.chars().collect();
    inner(&p, &t)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> MemoryFiles {
        MemoryFiles(list.iter().map(|(p, t)| ((*p).to_owned(), (*t).to_owned())).collect())
    }

    #[test]
    fn tokenize_lines() {
        assert_eq!(tokenize("  # comment"), None);
        assert_eq!(tokenize(""), None);
        assert_eq!(
            tokenize("Host=a b"),
            Some(Ok(("host".into(), vec!["a".into(), "b".into()])))
        );
        assert_eq!(
            tokenize("IdentityFile \"~/my keys/id\""),
            Some(Ok(("identityfile".into(), vec!["~/my keys/id".into()])))
        );
        assert_eq!(tokenize("Host \"open"), Some(Err(())));
    }

    #[test]
    fn follows_includes() {
        let fs = files(&[
            (
                "/h/.ssh/config",
                "User me\nInclude conf.d/*.conf ~/extra/ssh\nHost a\n  HostName a.example.com\n",
            ),
            ("/h/.ssh/conf.d/2.conf", "Host b\n  Port 2222\n"),
            ("/h/.ssh/conf.d/1.conf", "Host c\n"),
            ("/h/.ssh/conf.d/sub/x.conf", "Host never\n"),
            ("/h/extra/ssh", "Host d e*\n  ProxyJump a\nMatch host x\n  User y\n"),
        ]);
        let cfg = read("/h/.ssh/config", "/h", "/h/.ssh", &fs);
        let names: Vec<&str> = cfg.hosts.iter().map(|h| h.patterns[0].as_str()).collect();
        assert_eq!(names, ["c", "b", "d", "a"]);
        assert_eq!(
            cfg.global,
            vec![ConfigOption {
                keyword: "user".into(),
                args: vec!["me".into()]
            }]
        );
        assert_eq!(cfg.match_blocks, 1);
        assert_eq!(cfg.hosts[2].concrete_aliases(), ["d"]);
        assert_eq!(cfg.hosts[2].first("proxyjump"), Some(&["a".to_owned()][..]));
        assert_eq!(cfg.files.len(), 4);
    }

    #[test]
    fn include_inside_host_and_depth() {
        let fs = files(&[
            (
                "/h/.ssh/config",
                "Host a\n  Include a.opts\n  User u\nInclude /h/.ssh/config\n",
            ),
            ("/h/.ssh/a.opts", "Port 2200\n"),
        ]);
        let cfg = read("/h/.ssh/config", "/h", "/h/.ssh", &fs);
        let a = &cfg.hosts[0];
        assert_eq!(a.first("port"), Some(&["2200".to_owned()][..]));
        assert_eq!(a.first("user"), Some(&["u".to_owned()][..]));
        assert!(matches!(cfg.problems.first(), Some(ConfigProblem::TooDeep { .. })));
    }

    #[test]
    fn glob_stays_in_one_segment() {
        assert!(path_glob_match("/a/*.conf", "/a/x.conf"));
        assert!(!path_glob_match("/a/*.conf", "/a/b/x.conf"));
        assert!(path_glob_match("/a/?/x", "/a/b/x"));
    }
}

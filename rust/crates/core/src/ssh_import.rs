//! "Import from ~/.ssh/config" (ADR 0055): turns the `Host` blocks [`crate::ssh_config`] read into connections. Pure –
//! the user ticks hosts and chooses Team / Personal, team tags and a group per host; the result is a list of
//! connections that goes through the normal import review and `Connection::problem` like a file from a colleague.
//!
//! Only plain login settings are taken over: `HostName`, `Port`, `User`, the first `IdentityFile`, `ProxyJump` to one
//! alias (→ `via`), `ForwardAgent`, `LocalForward` (→ forward modules) and the options of the `ssh:` block (ADR 0056:
//! `AddressFamily`, `Compression`, `ConnectTimeout`, `ServerAliveInterval`, algorithm lists that only add with `+`).
//! A file must never contribute commands
//! (ADR 0033): `ProxyCommand`, `LocalCommand`, `RemoteCommand`, `KnownHostsCommand`, … are listed as "not taken
//! over", like every other keyword. Values come only from blocks that name the alias itself – `Host *` / wildcard
//! defaults and `Match` blocks stay in the user's config (the app's own config does not read it).

use crate::connections::{Connection, FileAi, FileProtocol, ForwardModule, Module, ModuleKind, Scope};
use crate::models::{AddressFamily, SSH_KEEPALIVE_RANGE, SSH_TIMEOUT_RANGE, SshOptions, is_algorithm_name};
use crate::ssh_config::SshConfig;

/// One host alias of the config the user can import.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Candidate {
    pub alias: String,
    /// `HostName`, else the alias itself (what ssh connects to).
    pub host: String,
    pub port: Option<i64>,
    pub user: Option<String>,
    pub key: Option<String>,
    /// `ProxyJump` naming one alias.
    pub via: Option<String>,
    pub forward_agent: Option<bool>,
    /// `LocalForward`: local port → target `host:port`.
    pub forwards: Vec<(i64, String)>,
    /// Options of the `ssh:` block (ADR 0056).
    pub ssh: SshOptions,
    /// Keywords of the alias' blocks that are not taken over (lower case, sorted, each once).
    pub not_taken: Vec<String>,
    /// Values that could not be taken over and why ("ProxyJump with several hops").
    pub notes: Vec<String>,
    /// Where the alias' first block is (absolute path, 1-based line).
    pub file: String,
    pub line: usize,
    /// A code hosting login (`git@github.com`), not a server – not ticked by default.
    pub looks_like_git: bool,
}

/// The user's choice for one candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub alias: String,
    pub scope: Scope,
    pub teams: Vec<String>,
    pub group: String,
}

const GIT_HOSTS: [&str; 5] = [
    "github.com",
    "gitlab.com",
    "bitbucket.org",
    "ssh.dev.azure.com",
    "codeberg.org",
];

/// Candidates in config order: every concrete alias (no wildcard, no negation), each once (the first block that names
/// it decides its place); settings merged over all blocks naming it, first value wins like ssh.
pub fn candidates(config: &SshConfig) -> Vec<Candidate> {
    let mut list: Vec<Candidate> = Vec::new();
    for block in &config.hosts {
        for alias in block.concrete_aliases() {
            if list.iter().any(|c| c.alias == alias) {
                continue;
            }
            let mut c = Candidate {
                alias: alias.to_owned(),
                file: block.file.clone(),
                line: block.line,
                ..Candidate::default()
            };
            let mut not_taken: Vec<String> = Vec::new();
            let mut seen: Vec<&str> = Vec::new();
            let blocks = config.hosts.iter().filter(|b| b.concrete_aliases().contains(&alias));
            for option in blocks.flat_map(|b| b.options.iter()) {
                let first = !seen.contains(&option.keyword.as_str());
                seen.push(option.keyword.as_str());
                let value = option.args.first().map(String::as_str).unwrap_or_default();
                match option.keyword.as_str() {
                    "hostname" if first => take_plain(&mut c.notes, "HostName", value, |v| c.host = v),
                    "port" if first => match value.parse::<i64>() {
                        Ok(port) if (1..=65_535).contains(&port) => c.port = Some(port),
                        _ => c.notes.push(format!("Port “{value}” is not a port number")),
                    },
                    "user" if first => take_plain(&mut c.notes, "User", value, |v| c.user = Some(v)),
                    "identityfile" if first => take_plain(&mut c.notes, "IdentityFile", value, |v| c.key = Some(v)),
                    "identityfile" => c.notes.push("Only the first IdentityFile is taken over".into()),
                    "proxyjump" if first => match jump_alias(value) {
                        Jump::Direct => {}
                        Jump::Via(alias) => c.via = Some(alias.to_owned()),
                        Jump::Unsupported => c.notes.push(format!(
                            "ProxyJump “{value}” is not taken over – only the name of one host (add it as a jump host)"
                        )),
                    },
                    "forwardagent" if first => match value.to_lowercase().as_str() {
                        "yes" | "true" => c.forward_agent = Some(true),
                        "no" | "false" => c.forward_agent = Some(false),
                        _ => c.notes.push("ForwardAgent with a socket path is not taken over".into()),
                    },
                    "localforward" => match local_forward(&option.args) {
                        Some(forward) => c.forwards.push(forward),
                        None => c
                            .notes
                            .push(format!("LocalForward “{}” is not taken over", option.args.join(" "))),
                    },
                    "addressfamily" if first => match AddressFamily::parse(value) {
                        Some(family) => c.ssh.address_family = Some(family),
                        None => c.notes.push(format!("AddressFamily “{value}” is not taken over")),
                    },
                    "compression" if first => match value.to_lowercase().as_str() {
                        "yes" | "true" => c.ssh.compression = Some(true),
                        "no" | "false" => c.ssh.compression = Some(false),
                        _ => c.notes.push(format!("Compression “{value}” is not taken over")),
                    },
                    "connecttimeout" if first => match value.parse::<u32>() {
                        Ok(t) if SSH_TIMEOUT_RANGE.contains(&t) => c.ssh.connect_timeout = Some(t),
                        _ => c
                            .notes
                            .push(format!("ConnectTimeout “{value}” is not taken over (1–300 seconds)")),
                    },
                    "serveraliveinterval" if first => match value.parse::<u32>() {
                        Ok(k) if SSH_KEEPALIVE_RANGE.contains(&k) => c.ssh.keepalive = Some(k),
                        Ok(0) => {}
                        _ => c.notes.push(format!(
                            "ServerAliveInterval “{value}” is not taken over (5–300 seconds)"
                        )),
                    },
                    keyword @ ("hostkeyalgorithms"
                    | "pubkeyacceptedalgorithms"
                    | "pubkeyacceptedkeytypes"
                    | "kexalgorithms"
                    | "ciphers")
                        if first =>
                    {
                        let list = match keyword {
                            "hostkeyalgorithms" => &mut c.ssh.host_key_algorithms,
                            "kexalgorithms" => &mut c.ssh.kex_algorithms,
                            "ciphers" => &mut c.ssh.ciphers,
                            _ => &mut c.ssh.pubkey_algorithms,
                        };
                        match added_algorithms(value) {
                            Some(names) => *list = names,
                            None => c.notes.push(format!(
                                "{} “{value}” is not taken over – only additions (“+name,…”) are",
                                option_name(keyword)
                            )),
                        }
                    }
                    // written by the app itself with a key (`IdentitiesOnly`) – nothing is lost
                    "identitiesonly" if value.eq_ignore_ascii_case("yes") => {}
                    "hostname"
                    | "port"
                    | "user"
                    | "proxyjump"
                    | "forwardagent"
                    | "addressfamily"
                    | "compression"
                    | "connecttimeout"
                    | "serveraliveinterval"
                    | "hostkeyalgorithms"
                    | "pubkeyacceptedalgorithms"
                    | "pubkeyacceptedkeytypes"
                    | "kexalgorithms"
                    | "ciphers" => {}
                    other => {
                        if !not_taken.iter().any(|k| k == other) {
                            not_taken.push(other.to_owned());
                        }
                    }
                }
            }
            if c.host.is_empty() {
                c.host.clone_from(&c.alias);
            }
            not_taken.sort();
            c.not_taken = not_taken;
            c.looks_like_git = c.user.as_deref() == Some("git")
                || GIT_HOSTS
                    .iter()
                    .any(|g| c.host.eq_ignore_ascii_case(g) || c.host.to_lowercase().ends_with(&format!(".{g}")));
            list.push(c);
        }
    }
    list
}

/// `+a,b` → `a`, `b`; a list that replaces or removes ssh's defaults is not taken over (ADR 0056).
fn added_algorithms(value: &str) -> Option<Vec<String>> {
    let names: Vec<String> = value.strip_prefix('+')?.split(',').map(str::to_owned).collect();
    names.iter().all(|n| is_algorithm_name(n)).then_some(names)
}

/// The keyword as ssh's manual writes it.
fn option_name(keyword: &str) -> &'static str {
    match keyword {
        "hostkeyalgorithms" => "HostKeyAlgorithms",
        "kexalgorithms" => "KexAlgorithms",
        "ciphers" => "Ciphers",
        "pubkeyacceptedkeytypes" => "PubkeyAcceptedKeyTypes",
        _ => "PubkeyAcceptedAlgorithms",
    }
}

/// A value with ssh's `%` tokens or `${VAR}` depends on ssh's expansion at connect time – not taken over.
fn take_plain(notes: &mut Vec<String>, keyword: &str, value: &str, set: impl FnOnce(String)) {
    if value.contains('%') || value.contains("${") {
        notes.push(format!("{keyword} “{value}” uses ssh tokens – not taken over"));
    } else if !value.is_empty() {
        set(value.to_owned());
    }
}

/// What a `ProxyJump` value means for the import.
enum Jump<'a> {
    /// `none`
    Direct,
    /// One plain alias.
    Via(&'a str),
    /// Several hops, `user@host:port`, URIs, tokens.
    Unsupported,
}

fn jump_alias(value: &str) -> Jump<'_> {
    if value.eq_ignore_ascii_case("none") {
        Jump::Direct
    } else if !value.is_empty() && !value.contains([',', '@', ':', '/', '%']) {
        Jump::Via(value)
    } else {
        Jump::Unsupported
    }
}

/// `LocalForward [bind:]port host:port` → (port, `host:port`). Unix sockets and bind addresses other than loopback are
/// left out (the app's forwards listen on loopback only).
fn local_forward(args: &[String]) -> Option<(i64, String)> {
    let [listen, target] = args else {
        return None;
    };
    let port_text = match listen.rsplit_once(':') {
        Some(("localhost" | "127.0.0.1" | "[127.0.0.1]", port)) => port,
        Some(_) => return None,
        None => listen.as_str(),
    };
    let port = port_text.parse::<i64>().ok().filter(|p| (1..=65_535).contains(p))?;
    let (host, target_port) = target.rsplit_once(':')?;
    if host.is_empty() || target.starts_with('/') || target_port.parse::<u16>().is_err() {
        return None;
    }
    Some((port, target.clone()))
}

/// Connections for the chosen aliases, in candidate order. A chosen host's `via` that names another candidate brings
/// that one along (with the same choice) and flags it as a jump host; a `via` to a connection the user already has
/// stays a name – the import review checks that it is a jump host.
pub fn connections(candidates: &[Candidate], choices: &[Choice]) -> Vec<Connection> {
    let mut chosen: Vec<Choice> = choices.to_vec();
    let mut index = 0;
    while let Some(choice) = chosen.get(index).cloned() {
        index += 1;
        let via = candidates
            .iter()
            .find(|c| c.alias == choice.alias)
            .and_then(|c| c.via.clone());
        if let Some(via) = via
            && candidates.iter().any(|c| c.alias == via)
            && !chosen.iter().any(|c| c.alias == via)
        {
            chosen.push(Choice { alias: via, ..choice });
        }
    }
    let jump_hosts: Vec<&str> = candidates
        .iter()
        .filter(|c| chosen.iter().any(|x| x.alias == c.alias))
        .filter_map(|c| c.via.as_deref())
        .collect();
    candidates
        .iter()
        .filter_map(|c| chosen.iter().find(|x| x.alias == c.alias).map(|choice| (c, choice)))
        .map(|(c, choice)| {
            let mut modules = vec![
                Module {
                    scope: None,
                    teams: Vec::new(),
                    unassigned: false,
                    kind: ModuleKind::Terminal,
                },
                Module {
                    scope: None,
                    teams: Vec::new(),
                    unassigned: false,
                    kind: ModuleKind::Files {
                        name: None,
                        path: None,
                        protocol: FileProtocol::default(),
                        ai: FileAi::default(),
                    },
                },
            ];
            modules.extend(c.forwards.iter().map(|(port, target)| Module {
                scope: None,
                teams: Vec::new(),
                unassigned: false,
                kind: ModuleKind::Forward(ForwardModule {
                    name: format!("forward-{port}"),
                    local_port: Some(*port),
                    target: target.clone(),
                    open: None,
                }),
            }));
            let jump_host = jump_hosts.contains(&c.alias.as_str());
            Connection {
                names: vec![c.alias.clone()],
                group: if jump_host && choice.group.is_empty() {
                    "Jump hosts".into()
                } else {
                    choice.group.clone()
                },
                teams: if choice.scope == Scope::Team {
                    choice.teams.clone()
                } else {
                    Vec::new()
                },
                scope: choice.scope,
                host: c.host.clone(),
                port: c.port,
                via: c.via.clone(),
                user: c.user.clone(),
                key: c.key.clone(),
                jump_host,
                forward_agent: c.forward_agent,
                ssh: c.ssh.clone(),
                modules,
                ..Connection::default()
            }
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ssh_config::{MemoryFiles, read};

    fn config(text: &str) -> SshConfig {
        read(
            "/h/.ssh/config",
            "/h",
            "/h/.ssh",
            &MemoryFiles(vec![("/h/.ssh/config".into(), text.into())]),
        )
    }

    #[test]
    fn maps_plain_settings_and_refuses_commands() {
        let cfg = config(
            "Host *\n  User everyone\nHost web web2\n  HostName web.example.com\n  Port 2222\n  User deploy\n  \
             IdentityFile ~/.ssh/id_ed25519\n  ProxyCommand nc %h %p\n  LocalForward 48300 127.0.0.1:3000\n\
             Host web\n  Port 22\n  LocalCommand touch /tmp/x\nHost git\n  HostName github.com\n  User git\n",
        );
        let list = candidates(&cfg);
        let names: Vec<&str> = list.iter().map(|c| c.alias.as_str()).collect();
        assert_eq!(names, ["web", "web2", "git"]);
        let web = &list[0];
        assert_eq!(web.host, "web.example.com");
        assert_eq!(web.port, Some(2222));
        assert_eq!(web.user.as_deref(), Some("deploy"));
        assert_eq!(web.key.as_deref(), Some("~/.ssh/id_ed25519"));
        assert_eq!(web.forwards, [(48300, "127.0.0.1:3000".to_owned())]);
        assert_eq!(web.not_taken, ["localcommand", "proxycommand"]);
        assert_eq!(list[1].not_taken, ["proxycommand"]);
        assert!(list[2].looks_like_git && !web.looks_like_git);
    }

    #[test]
    fn jump_hosts_come_along() {
        let cfg = config("Host jump\n  HostName j.example.com\nHost db\n  ProxyJump jump\nHost far\n  ProxyJump a,b\n");
        let list = candidates(&cfg);
        assert_eq!(list[2].via, None);
        assert_eq!(list[2].notes.len(), 1);
        let choice = Choice {
            alias: "db".into(),
            scope: Scope::Personal,
            teams: vec!["ops".into()],
            group: String::new(),
        };
        let made = connections(&list, &[choice]);
        let names: Vec<&str> = made.iter().map(Connection::name).collect();
        assert_eq!(names, ["jump", "db"]);
        assert!(made[0].jump_host && made[0].group == "Jump hosts" && made[0].teams.is_empty());
        assert_eq!(made[1].via.as_deref(), Some("jump"));
        assert!(made.iter().all(|c| c.problem().is_none()));
    }

    #[test]
    fn ssh_options() {
        let cfg = config(
            "Host red\n  HostName box.local\n  AddressFamily inet\n  IdentityFile ~/.ssh/id_ed25519_sk\n  \
             IdentitiesOnly yes\n  IdentityAgent none\n  Compression yes\n  ServerAliveInterval 30\n  \
             HostKeyAlgorithms +ssh-rsa\n  Ciphers aes128-cbc\n  KexAlgorithms -diffie-hellman-group1-sha1\n",
        );
        let red = &candidates(&cfg)[0];
        assert_eq!(red.ssh.address_family, Some(AddressFamily::Inet));
        assert_eq!(red.ssh.compression, Some(true));
        assert_eq!(red.ssh.keepalive, Some(30));
        assert_eq!(red.ssh.host_key_algorithms, ["ssh-rsa"]);
        assert!(red.ssh.ciphers.is_empty() && red.ssh.kex_algorithms.is_empty());
        assert_eq!(red.notes.len(), 2);
        assert_eq!(red.not_taken, ["identityagent"]);
    }

    #[test]
    fn forwards_and_tokens() {
        assert_eq!(local_forward(&["0.0.0.0:80".into(), "h:80".into()]), None);
        assert_eq!(
            local_forward(&["localhost:8080".into(), "h:80".into()]),
            Some((8080, "h:80".into()))
        );
        assert_eq!(local_forward(&["8080".into(), "/run/x.sock".into()]), None);
        let cfg = config("Host a\n  HostName %h.example.com\n");
        let a = &candidates(&cfg)[0];
        assert_eq!(a.host, "a");
        assert_eq!(a.notes.len(), 1);
    }
}

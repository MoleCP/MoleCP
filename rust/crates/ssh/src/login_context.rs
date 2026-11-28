//! Which login an askpass request (PIN, touch, password) belongs to – the jump host or the server itself
//! ssh's own prompts don't say ("Confirm user presence for key ED25519-SK …"), so the
//! asking ssh's command line decides: the `ProxyJump` child runs `ssh … -W <target>:<port> <jump alias>`, the others
//! name the host alias.
//!
//! Reading the argv of a pid (`KERN_PROCARGS2` on macOS, `/proc/<pid>/cmdline` on
//! Linux) is OS code and lives in the platform crate; [`LoginContext::describe`] takes the arguments.

use crate::text::split_nonempty;
use molecp_core::models::ServerEntry;
use std::collections::HashMap;

#[derive(Debug, Clone)]
struct Alias {
    label: String,
    /// Jump host in front of it
    proxy: Option<String>,
}

/// Snapshot of the servers for describing logins; rebuild it when connections.yaml changes (`LoginContext.update`).
#[derive(Debug, Clone, Default)]
pub struct LoginContext {
    aliases: HashMap<String, Alias>,
    /// `HostName` → server id (the jump child only knows the target's `HostName`)
    host_ids: HashMap<String, String>,
}

impl LoginContext {
    pub fn new(servers: &[ServerEntry]) -> Self {
        let mut aliases = HashMap::new();
        let mut host_ids: HashMap<String, String> = HashMap::new();
        for server in servers {
            for name in &server.names {
                let label = if server.is_jump_proxy() {
                    format!("Jump host {name}")
                } else {
                    server.id.clone()
                };
                aliases.insert(
                    name.clone(),
                    Alias {
                        label,
                        proxy: server.proxy.clone(),
                    },
                );
            }
            if !server.is_jump_proxy() {
                host_ids
                    .entry(server.host.to_lowercase())
                    .or_insert_with(|| server.id.clone());
            }
            // one alias per module tunnel (ADR 0033): "<server>+<module>"
            for key in server.tunnel_keys() {
                let module = key.rsplit_once('+').map_or("", |(_, m)| m).to_owned();
                aliases.insert(
                    key,
                    Alias {
                        label: format!("{} ({module})", server.id),
                        proxy: server.proxy.clone(),
                    },
                );
            }
            if server.sftp.is_some() {
                let label = format!("{} (SFTP)", server.id);
                aliases.insert(
                    server.sftp_alias(),
                    Alias {
                        label: label.clone(),
                        proxy: server.sftp_proxy(),
                    },
                );
                host_ids.entry(server.sftp_host_name().to_lowercase()).or_insert(label);
            }
        }
        Self { aliases, host_ids }
    }

    /// "1/2 Jump host `FinanceJump` – then finance-db1", "2/2 finance-db1 (via …)" or the server.
    /// `args`: the asking ssh's argv (argv\[0\] included).
    pub fn describe(&self, args: &[String]) -> Option<String> {
        if let Some(w) = args.iter().position(|a| a == "-W")
            && let (Some(target), Some(jump)) = (args.get(w + 1), args.last())
        {
            let target = target_host(target);
            let id = self.host_ids.get(&target.to_lowercase()).map_or(target, String::as_str);
            return Some(format!("1/2 Jump host {jump} – then {id}"));
        }
        let entry = args.iter().skip(1).find_map(|a| self.aliases.get(a))?;
        Some(match &entry.proxy {
            Some(proxy) => format!("2/2 {} (via jump host {proxy})", entry.label),
            None => entry.label.clone(),
        })
    }
}

/// "\[host\]:port" / "host:port" → "host"
fn target_host(value: &str) -> &str {
    if let Some(rest) = value.strip_prefix('[')
        && let Some(close) = rest.find(']')
    {
        return &rest[..close];
    }
    split_nonempty(value, ':').next().unwrap_or(value)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use molecp_core::connections::servers_of;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn describes_hops() {
        let yaml = "- name: CJP CJP2\n  group: Jump hosts\n  host: jump.example\n  jump-host: yes\n\
                    - name: app-c1 c1\n  group: c\n  host: C1.example\n  via: CJP\n  modules:\n    - type: terminal\n\
                    \x20   - type: mount\n      path: /x\n      mount: m\n      endpoint:\n        host: sftp.example\n";
        let servers = servers_of(yaml).expect("yaml");
        let ctx = LoginContext::new(&servers);
        assert_eq!(
            ctx.describe(&args(&["ssh", "-v", "-W", "[c1.example]:22", "CJP"]))
                .as_deref(),
            Some("1/2 Jump host CJP – then app-c1")
        );
        assert_eq!(
            ctx.describe(&args(&["ssh", "-W", "other:22", "CJP"])).as_deref(),
            Some("1/2 Jump host CJP – then other")
        );
        assert_eq!(
            ctx.describe(&args(&["ssh", "-N", "c1"])).as_deref(),
            Some("2/2 app-c1 (via jump host CJP)")
        );
        assert_eq!(ctx.describe(&args(&["ssh", "CJP2"])).as_deref(), Some("Jump host CJP2"));
        assert_eq!(
            ctx.describe(&args(&["ssh", "app-c1-sftp"])).as_deref(),
            Some("app-c1 (SFTP)")
        );
        assert_eq!(ctx.describe(&args(&["app-c1"])), None, "argv[0] is skipped");
        assert_eq!(ctx.describe(&args(&["ssh", "-W"])), None);
        assert_eq!(target_host("[h]:22"), "h");
        assert_eq!(target_host(":22"), "22");
        assert_eq!(target_host(""), "");
    }
}

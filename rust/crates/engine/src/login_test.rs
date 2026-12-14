//! "Test Login" in Connections: logs in with the values of a draft
//! (also unsaved) – `ssh -T <id> exit` to the server and, with an SFTP endpoint, `sftp -b` into the remote path.
//! Shows the result and the host key seen (to pin it). Never uses a master (`ControlPath=none`).

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use molecp_core::config::{self, GlobalOptions, SelectedServer};
use molecp_core::models::ServerEntry;
use molecp_ssh::host_keys;
use molecp_ssh::ssh_output;
use serde::Serialize;

use crate::engine::Engine;
use crate::process::{self, spawn_thread};
use crate::uploads::{authenticated, last_sftp_error, run_failure, sftp_quoted};

const TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginStep {
    pub ok: bool,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginTestResult {
    /// progress text while running
    pub running: Option<String>,
    pub steps: Vec<LoginStep>,
    /// host key seen for the server
    pub host_key: Option<String>,
    /// host key of the own SFTP host
    pub sftp_host_key: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct LoginTests {
    results: HashMap<String, LoginTestResult>,
}

/// Host key fingerprint of the target from `ssh -v` output. Behind a jump host the jump host's key comes first
/// (unless an existing jump master is reused – then the jump host does not log in again).
pub fn target_host_key(output: &str, jump_host: Option<&str>) -> Option<String> {
    let mut keys: Vec<String> = ssh_output::lines(output)
        .into_iter()
        .filter(|l| l.contains("Server host key:"))
        .filter_map(host_keys::first_fingerprint)
        .collect();
    if let Some(jump) = jump_host
        && (output.contains(&format!("Connecting to {jump} ")) || output.contains(&format!("Connecting to {jump} [")))
        && !keys.is_empty()
    {
        keys.remove(0);
    }
    keys.into_iter().next()
}

impl Engine {
    pub fn login_test_result(&self, key: &str) -> LoginTestResult {
        self.lock().tests.results.get(key).cloned().unwrap_or_default()
    }

    /// Starts a login test. `key`: the draft's id; `server`: the draft as entry; `all`: every draft (jump hosts may
    /// be unsaved, too); `options`: global options (user, identity, SFTP user overrides).
    pub fn test_login(&self, key: &str, server: ServerEntry, all: Vec<ServerEntry>, mut options: GlobalOptions) {
        let key = key.to_owned();
        let entries: Vec<ServerEntry> = all
            .into_iter()
            .map(|s| if s.id == server.id { server.clone() } else { s })
            .collect();
        let jumps: Vec<ServerEntry> = entries.iter().filter(|s| s.is_jump_proxy()).cloned().collect();
        let set = |result: LoginTestResult| {
            self.update(|st, fx| {
                st.tests.results.insert(key.clone(), result);
                fx.status(&format!("login-test:{key}"));
            });
        };
        if self.lock().tests.results.get(&key).is_some_and(|r| r.running.is_some()) {
            return;
        }
        // unsaved drafts are not validated yet – never run ssh/sftp with a value that would inject config or batch lines
        if let Some(problem) = std::iter::once(&server)
            .chain(jumps.iter())
            .find_map(ServerEntry::unsafe_value_problem)
        {
            set(LoginTestResult {
                steps: vec![LoginStep {
                    ok: false,
                    text: problem,
                }],
                ..LoginTestResult::default()
            });
            return;
        }
        options.app_internal = true;
        options.aws_command = crate::config::aws_command();
        let conf = self.cfg.paths.file("test-login.conf");
        let jump_refs: Vec<SelectedServer<'_>> = jumps
            .iter()
            .map(|j| SelectedServer {
                server: j,
                forward_ports: Vec::new(),
            })
            .collect();
        let selected = if server.is_jump_proxy() {
            Vec::new()
        } else {
            vec![SelectedServer {
                server: &server,
                forward_ports: Vec::new(),
            }]
        };
        let now = molecp_platform::time::local_timestamp(molecp_platform::time::unix_now());
        let text = config::render(
            &jump_refs,
            &selected,
            &options,
            &molecp_platform::paths::tilde(&conf),
            &now,
        );
        if let Err(e) = molecp_platform::fs::write_private(&conf, text.as_bytes()) {
            let text = format!("Could not write {}: {e}", conf.display());
            set(LoginTestResult {
                steps: vec![LoginStep { ok: false, text }],
                ..LoginTestResult::default()
            });
            return;
        }
        set(LoginTestResult {
            running: Some("Logging in…".into()),
            ..LoginTestResult::default()
        });
        let Some(me) = self.arc() else { return };
        spawn_thread("molecp-login-test", move || {
            // host keys pinned in the (unsaved) drafts count for the test, too
            me.hooks.set_testing_servers(Some(&entries));
            let result = me.run_login_test(&key, &server, &jumps, &options, &conf);
            me.hooks.set_testing_servers(None);
            me.update(|st, fx| {
                st.tests.results.insert(key.clone(), result);
                fx.status(&format!("login-test:{key}"));
            });
        });
    }

    fn run_login_test(
        &self,
        key: &str,
        server: &ServerEntry,
        jumps: &[ServerEntry],
        options: &GlobalOptions,
        conf: &Path,
    ) -> LoginTestResult {
        let jump_host = |alias: Option<String>| {
            alias.and_then(|a| jumps.iter().find(|j| j.names.contains(&a)).map(|j| j.host.clone()))
        };
        let progress = |text: String| {
            self.update(|st, fx| {
                if let Some(r) = st.tests.results.get_mut(key) {
                    r.running = Some(text);
                }
                fx.status(&format!("login-test:{key}"));
            });
        };
        let env = self.hooks.child_env();
        let common: Vec<String> = [
            "-v",
            "-F",
            &molecp_platform::paths::ssh_config_arg(conf),
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let mut result = LoginTestResult::default();
        if server.is_jump_proxy() || server.can_forward() || server.sftp.is_none() {
            progress(format!("Logging in to {}…", server.host));
            let mut args = common.clone();
            args.extend(["-o", "ClearAllForwardings=yes", "-T", &server.id, "exit"].map(str::to_owned));
            let outcome = process::run_logged(
                &self.tools().ssh,
                &args,
                &env,
                &self.cfg.paths.log_file("test-login.log"),
                Some(TIMEOUT),
            );
            self.hooks.note_output(&outcome.output, outcome.pid);
            let user = server.user.clone().unwrap_or_else(|| options.user.clone());
            result.steps.push(if authenticated(&server.host, &outcome.output) {
                LoginStep {
                    ok: true,
                    text: format!("Login to {} as {user} works", server.host),
                }
            } else {
                let failure = run_failure(&outcome, self.hooks.login_was_cancelled(outcome.pid));
                LoginStep {
                    ok: false,
                    text: format!("Login to {} failed: {failure}", server.host),
                }
            });
            // the same `exit` tells whether the terminal module can work (nologin, ForceCommand internal-sftp)
            if server.terminal && authenticated(&server.host, &outcome.output) {
                let status = (outcome.pid != 0).then_some(outcome.code);
                if let ssh_output::ShellCheck::Refused { message } = ssh_output::shell_check(status, &outcome.output) {
                    let quoted = message.map(|m| format!(" (\u{201c}{m}\u{201d})")).unwrap_or_default();
                    result.steps.push(LoginStep {
                        ok: false,
                        text: format!(
                            "No terminal: {}{quoted} – {}",
                            ssh_output::SHELL_REFUSED,
                            ssh_output::SHELL_REFUSED_HINT
                        ),
                    });
                }
            }
            result.host_key = target_host_key(&outcome.output, jump_host(server.proxy.clone()).as_deref());
        }
        if let Some(sftp) = &server.sftp {
            let host = server.sftp_host_name();
            let user = molecp_core::config::sftp_login(server, options).user;
            progress(format!("SFTP login to {host}…"));
            let batch = self.cfg.paths.file("test-login.batch");
            let _ =
                molecp_platform::fs::write_private(&batch, format!("cd {}\npwd\n", sftp_quoted(&sftp.path)).as_bytes());
            let mut args = common;
            args.extend([
                "-S".to_owned(),
                self.tools().ssh.to_string_lossy().into_owned(),
                "-o".to_owned(),
                "BatchMode=no".to_owned(),
                "-b".to_owned(),
                batch.to_string_lossy().into_owned(),
                server.sftp_alias(),
            ]);
            let outcome = process::run_logged(
                &self.tools().sftp,
                &args,
                &env,
                &self.cfg.paths.log_file("test-login-sftp.log"),
                Some(TIMEOUT),
            );
            let _ = std::fs::remove_file(&batch);
            self.hooks.note_output(&outcome.output, outcome.pid);
            result.steps.push(if outcome.code == 0 {
                LoginStep {
                    ok: true,
                    text: format!("SFTP login as {user} works – {} exists", sftp.path),
                }
            } else if authenticated(&host, &outcome.output) {
                let error = last_sftp_error(&outcome.output).unwrap_or_default();
                LoginStep {
                    ok: false,
                    text: format!("SFTP login works, but {} cannot be opened: {error}", sftp.path),
                }
            } else {
                let failure = run_failure(&outcome, self.hooks.login_was_cancelled(outcome.pid));
                LoginStep {
                    ok: false,
                    text: format!("SFTP login to {host} failed: {failure}"),
                }
            });
            let key = target_host_key(&outcome.output, jump_host(server.sftp_proxy()).as_deref());
            if sftp.host.is_none() {
                result.host_key = result.host_key.or(key);
            } else {
                result.sftp_host_key = key;
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_key_skips_jump_host() {
        let log = "debug1: Connecting to jump.example [1.2.3.4] port 22.\n\
                   debug1: Server host key: ssh-ed25519 SHA256:jumpjumpjumpjumpjumpjumpjumpjumpjumpjumpjum\n\
                   debug1: Server host key: ssh-ed25519 SHA256:targettargettargettargettargettargettargett\n";
        let key = target_host_key(log, Some("jump.example"));
        assert!(key.is_some_and(|k| k.contains("target")));
        let key = target_host_key(log, None);
        assert!(key.is_some_and(|k| k.contains("jump")));
        let reused = "debug1: Server host key: ssh-ed25519 SHA256:targettargettargettargettargettargettargett\n";
        assert!(target_host_key(reused, Some("jump.example")).is_some_and(|k| k.contains("target")));
    }
}

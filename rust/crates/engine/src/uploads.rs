//! Upload files/folders to an SFTP endpoint's remote path with `sftp -b` (no mount needed).
//! One sftp run per server at a time; further drops wait in a queue. Also ssh/sftp run helpers shared with the
//! login test.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use molecp_core::text::has_control_characters;
use molecp_ssh::ssh_output;
use serde::Serialize;

use crate::engine::{Engine, Fx, State};
use crate::process::{self, Outcome, spawn_thread};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UploadStatus {
    Uploading { text: String },
    Done { text: String },
    Failed { message: String },
}

#[derive(Debug, Default)]
pub(crate) struct Uploads {
    statuses: HashMap<String, UploadStatus>,
    queue: HashMap<String, VecDeque<Vec<PathBuf>>>,
}

impl Uploads {
    pub fn status(&self, id: &str) -> Option<UploadStatus> {
        self.statuses.get(id).cloned()
    }

    fn set(&mut self, fx: &mut Fx, id: &str, status: UploadStatus) {
        self.statuses.insert(id.to_owned(), status);
        fx.status(id);
    }
}

/// sftp batch argument: double quotes, `\` and `"` escaped.
pub fn sftp_quoted(path: &str) -> String {
    format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `sftp -b` arguments. `sftp -b` sets `BatchMode yes` (no askpass) – `-o BatchMode=no` before `-b` wins (ssh keeps
/// the first value); `-S` = the same ssh binary (Homebrew, security keys).
pub fn sftp_batch_args(ssh: &Path, config: &Path, extra: &[&str], batch: &Path, alias: &str) -> Vec<String> {
    let mut args = vec!["-v".to_owned()];
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    args.extend([
        "-S".to_owned(),
        ssh.to_string_lossy().into_owned(),
        "-F".to_owned(),
        molecp_platform::paths::ssh_config_arg(config),
        "-o".to_owned(),
        "BatchMode=no".to_owned(),
        "-b".to_owned(),
        batch.to_string_lossy().into_owned(),
        alias.to_owned(),
    ]);
    args
}

/// `Authenticated to <host> ` in `-v` output.
pub fn authenticated(host: &str, output: &str) -> bool {
    output.contains(&format!("Authenticated to {host} "))
}

/// Root-cause message of a failed run.
pub fn run_failure(outcome: &Outcome, cancelled: bool) -> String {
    let first = ssh_output::lines(&outcome.output)
        .into_iter()
        .find(|l| !ssh_output::is_noise(l))
        .map_or_else(|| format!("exited with code {}", outcome.code), str::to_owned);
    ssh_output::failure(&first, &outcome.output, cancelled).message
}

/// Last error line of an sftp run that logged in (not the `sftp>` echo).
pub fn last_sftp_error(output: &str) -> Option<String> {
    ssh_output::lines(output)
        .into_iter()
        .rfind(|l| !ssh_output::is_noise(l) && !l.starts_with("sftp>"))
        .map(str::to_owned)
}

impl Engine {
    /// Uploads files/folders to the server's mount path (drop on the SFTP row, Upload…).
    pub fn upload(&self, id: &str, paths: Vec<PathBuf>) {
        self.update(|st, fx| {
            if self.blocker(st).is_some() || paths.is_empty() || st.server(id).and_then(|s| s.sftp).is_none() {
                return;
            }
            if matches!(st.uploads.status(id), Some(UploadStatus::Uploading { .. })) {
                st.uploads.queue.entry(id.to_owned()).or_default().push_back(paths);
                return;
            }
            self.upload_start(st, fx, id, &paths);
        });
    }

    fn upload_start(&self, st: &mut State, fx: &mut Fx, id: &str, paths: &[PathBuf]) {
        let Some(server) = st.server(id) else { return };
        let Some(sftp) = server.sftp.clone() else { return };
        let alias = server.sftp_alias();
        if self.key_missing(st, &alias) {
            st.uploads.set(
                fx,
                id,
                UploadStatus::Failed {
                    message: "Plug in your security key and try again".into(),
                },
            );
            return self.upload_next(st, fx, id);
        }
        let name = match paths {
            [one] => one
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            many => format!("{} items", many.len()),
        };
        // a line break in a file name would start a new sftp batch command ("!…" runs a local shell command)
        if let Some(bad) = paths.iter().find(|p| has_control_characters(&p.to_string_lossy())) {
            let file = bad
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let message = format!("“{file}” contains a line break or control character – rename it first");
            st.uploads.set(fx, id, UploadStatus::Failed { message });
            return self.upload_next(st, fx, id);
        }
        let batch = self.cfg.paths.file(&format!("upload-{id}.batch"));
        let remote_path = st
            .view()
            .mount_remote_path(&server)
            .unwrap_or_else(|| sftp.path.clone());
        let mut text = format!("cd {}\n", sftp_quoted(&remote_path));
        for p in paths {
            let _ = writeln!(text, "put -r {}", sftp_quoted(&p.to_string_lossy()));
        }
        let written = self
            .write_config(st)
            .and_then(|()| molecp_platform::fs::write_private(&batch, text.as_bytes()).map_err(|e| e.to_string()));
        if let Err(e) = written {
            st.uploads.set(
                fx,
                id,
                UploadStatus::Failed {
                    message: format!("Could not write the upload files: {e}"),
                },
            );
            return self.upload_next(st, fx, id);
        }
        st.uploads.set(
            fx,
            id,
            UploadStatus::Uploading {
                text: format!("Uploading {name}…"),
            },
        );
        let args = sftp_batch_args(&self.tools().ssh, &self.cfg.paths.config_file(), &[], &batch, &alias);
        let (log, host, remote, id) = (
            self.cfg.paths.upload_log(id),
            server.sftp_host_name(),
            remote_path,
            id.to_owned(),
        );
        fx.later(move |e| {
            let me = std::sync::Arc::clone(e);
            spawn_thread("molecp-upload", move || {
                let outcome = process::run_logged(&me.tools().sftp, &args, &me.hooks.child_env(), &log, None);
                let _ = std::fs::remove_file(&batch);
                me.hooks.note_output(&outcome.output, outcome.pid);
                let status = if outcome.code == 0 {
                    UploadStatus::Done {
                        text: format!("Uploaded {name} to {remote}"),
                    }
                } else if authenticated(&host, &outcome.output) {
                    let error = last_sftp_error(&outcome.output)
                        .unwrap_or_else(|| format!("sftp exited with code {}", outcome.code));
                    UploadStatus::Failed {
                        message: format!("Upload of {name} failed: {error}"),
                    }
                } else {
                    UploadStatus::Failed {
                        message: run_failure(&outcome, me.hooks.login_was_cancelled(outcome.pid)),
                    }
                };
                me.update(|st, fx| {
                    st.uploads.set(fx, &id, status);
                    fx.log(&id, "upload");
                    me.upload_next(st, fx, &id);
                });
            });
        });
    }

    fn upload_next(&self, st: &mut State, fx: &mut Fx, id: &str) {
        let next = st.uploads.queue.get_mut(id).and_then(VecDeque::pop_front);
        if let Some(paths) = next {
            self.upload_start(st, fx, id, &paths);
        }
    }

    pub(crate) fn upload_log(&self, id: &str) -> Option<String> {
        let text = process::read_text(&self.cfg.paths.upload_log(id));
        (!text.is_empty()).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_quoting_and_args() {
        assert_eq!(sftp_quoted(r#"/a "b"\c"#), r#""/a \"b\"\\c""#);
        assert_eq!(
            sftp_batch_args(
                Path::new("/b/ssh"),
                Path::new("/d/c.conf"),
                &[],
                Path::new("/d/u.batch"),
                "s1-sftp"
            ),
            [
                "-v",
                "-S",
                "/b/ssh",
                "-F",
                "/d/c.conf",
                "-o",
                "BatchMode=no",
                "-b",
                "/d/u.batch",
                "s1-sftp"
            ]
        );
        assert!(authenticated(
            "h.example",
            "Authenticated to h.example ([1.2.3.4]:22) using \"publickey\"."
        ));
        assert!(!authenticated("h", "Authenticated to h.example (x)"));
        assert_eq!(
            last_sftp_error("sftp> cd \"/x\"\nCan't change directory: \"/x\"\nsftp> pwd").as_deref(),
            Some("Can't change directory: \"/x\"")
        );
    }
}

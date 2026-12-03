//! "Import from ~/.ssh/config" (ADR 0055): the config and its includes are read on the user's click
//! (`ssh_config_read`), the user ticks hosts and chooses Team / Personal, tags and a group; `ssh_config_blocks` turns
//! the choice into connection blocks for the normal import review (`ImportDialog`), which validates them like a file.

use std::path::Path;

use molecp_core::connections::{self, Scope};
use molecp_core::ssh_config::{self, ConfigProblem};
use molecp_core::ssh_import::{self, Candidate, Choice};
use molecp_engine::ssh_state::UserConfigFiles;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use super::{CmdResult, blocking, tilde};

/// A host the user may import, as the dialog shows it (and sends back with the choice).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateView {
    pub alias: String,
    pub host: String,
    pub port: Option<i64>,
    pub user: Option<String>,
    pub key: Option<String>,
    pub via: Option<String>,
    pub forward_agent: Option<bool>,
    pub forwards: Vec<(i64, String)>,
    pub not_taken: Vec<String>,
    pub notes: Vec<String>,
    /// `~/…` file and line of the first block.
    pub file: String,
    pub line: usize,
    pub looks_like_git: bool,
    /// The user already has a connection with this name (the review would replace it).
    pub exists: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigRead {
    pub candidates: Vec<CandidateView>,
    /// Every file read (`~/…`), the config first.
    pub files: Vec<String>,
    pub match_blocks: usize,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceView {
    pub alias: String,
    /// "team" | "personal"
    pub scope: String,
    pub teams: Vec<String>,
    pub group: String,
}

/// Reads `~/.ssh/config` and every file it includes – only on the user's click "Read ~/.ssh/config" (ADR 0055).
#[tauri::command]
pub async fn ssh_config_read(app: AppHandle) -> CmdResult<SshConfigRead> {
    blocking(app, |core, _| {
        let home = molecp_platform::paths::home();
        let ssh_dir = molecp_platform::paths::ssh_dir();
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let config = ssh_config::read(
            &text(&ssh_dir.join("config")),
            &text(&home),
            &text(&ssh_dir),
            &UserConfigFiles,
        );
        let names: Vec<String> = core
            .catalog()
            .file
            .connections
            .iter()
            .flat_map(|c| c.names.clone())
            .collect();
        let short = |f: &str| tilde(Path::new(f));
        Ok(SshConfigRead {
            candidates: ssh_import::candidates(&config)
                .into_iter()
                .map(|c| CandidateView {
                    exists: names.contains(&c.alias),
                    file: short(&c.file),
                    alias: c.alias,
                    host: c.host,
                    port: c.port,
                    user: c.user,
                    key: c.key,
                    via: c.via,
                    forward_agent: c.forward_agent,
                    forwards: c.forwards,
                    not_taken: c.not_taken,
                    notes: c.notes,
                    line: c.line,
                    looks_like_git: c.looks_like_git,
                })
                .collect(),
            files: config.files.iter().map(|f| short(f)).collect(),
            match_blocks: config.match_blocks,
            problems: config
                .problems
                .iter()
                .map(|p| match p {
                    ConfigProblem::TooDeep { file, line } => {
                        format!("{}:{line}: Include nested too deep – not followed", short(file))
                    }
                    ConfigProblem::BadLine { file, line } => format!("{}:{line}: line not understood", short(file)),
                })
                .collect(),
        })
    })
    .await
}

/// The chosen hosts as connection blocks (`connections::render_block`) for the import review. The candidates come
/// back from the dialog – untrusted like a file: the review runs `Connection::problem` on every block.
#[tauri::command]
pub async fn ssh_config_blocks(candidates: Vec<CandidateView>, choices: Vec<ChoiceView>) -> CmdResult<Vec<String>> {
    let candidates: Vec<Candidate> = candidates
        .into_iter()
        .map(|c| Candidate {
            alias: c.alias,
            host: c.host,
            port: c.port,
            user: c.user,
            key: c.key,
            via: c.via,
            forward_agent: c.forward_agent,
            forwards: c.forwards,
            not_taken: c.not_taken,
            notes: c.notes,
            file: c.file,
            line: c.line,
            looks_like_git: c.looks_like_git,
        })
        .collect();
    let choices = choices
        .into_iter()
        .map(|c| {
            Ok(Choice {
                scope: Scope::parse(&c.scope).ok_or_else(|| format!("{}: unknown scope “{}”", c.alias, c.scope))?,
                alias: c.alias,
                teams: c.teams,
                group: c.group,
            })
        })
        .collect::<CmdResult<Vec<Choice>>>()?;
    Ok(ssh_import::connections(&candidates, &choices)
        .iter()
        .map(connections::render_block)
        .collect())
}

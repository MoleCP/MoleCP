//! File access for AI assistants (ADR 0037) end to end without a server: a local folder and an SFTP source served by
//! an in-memory fake of the engine – approval, metadata walk, reading with SHA-256, paths that try to leave the
//! source, summaries with the one-time consent, the personal-data check and clearing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::needless_pass_by_value)]

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use molecp_catalog::ai_access::{AccessAnswer, AccessDialog, Decision};
use molecp_catalog::files::sha256_hex;
use molecp_data::access::{Listed, ListedKind};
use molecp_data::ai_requests::{AiRequests, Asker, Caller};
use molecp_data::files::FileAccess;
use molecp_data::{Approver, RemoteFiles, SummaryAnswer, TunnelInfo};
use molecp_engine::settings::SummaryConsent;
use serde_json::json;

use common::FakeApp;

/// `files1` shares its files module with AI assistants, `hidden1` does not (the default), `team-drive` is a
/// connection without SSH with a local folder module (read limit 1 MB instead of the general 10 MB).
fn connections(local: &std::path::Path) -> String {
    format!(
        "format: molecp-connections\nversion: 1\nconnections:\n  - id: C1\n    name: files1\n    group: t\n    \
         host: files.example.test\n    modules:\n      - type: terminal\n      - type: files\n        path: /srv/data\n        \
         ai: auto\n        summaries: never\n  - id: C2\n    name: hidden1\n    group: t\n    host: hidden.example.test\n    modules:\n      \
         - type: files\n  - id: C3\n    name: team-drive\n    group: t\n    modules:\n      - type: folder\n        \
         name: shared\n        path: {}\n        max-file-size: 1\n",
        local.display()
    )
}

/// Remote files in memory (`/srv/data/...`).
#[derive(Debug, Default)]
struct FakeRemote {
    files: BTreeMap<String, Vec<u8>>,
    open: Mutex<Vec<String>>,
}

impl RemoteFiles for FakeRemote {
    fn open(&self, key: &str, _server: &str, _module: &str, _mount: bool, _scp: bool) -> Result<String, String> {
        self.open.lock().unwrap().push(key.into());
        Ok("/home/u".into())
    }
    fn is_open(&self, key: &str) -> bool {
        self.open.lock().unwrap().iter().any(|k| k == key)
    }
    fn close(&self, key: &str) {
        self.open.lock().unwrap().retain(|k| k != key);
    }
    fn list(&self, _key: &str, path: &str) -> Result<Vec<Listed>, String> {
        let prefix = format!("{}/", path.trim_end_matches('/'));
        let mut seen = Vec::new();
        let mut list = Vec::new();
        for (p, data) in &self.files {
            let Some(rest) = p.strip_prefix(&prefix) else { continue };
            let (name, kind, size) = match rest.split_once('/') {
                Some((dir, _)) => (dir.to_owned(), ListedKind::Dir, None),
                None => (rest.to_owned(), ListedKind::File, Some(data.len() as u64)),
            };
            if !seen.contains(&name) {
                seen.push(name.clone());
                list.push(Listed {
                    name,
                    kind,
                    size,
                    modified: Some(1_700_000_000),
                });
            }
        }
        Ok(list)
    }
    fn stat(&self, _key: &str, path: &str) -> Result<Listed, String> {
        let data = self.files.get(path).ok_or_else(|| format!("{path}: no such file"))?;
        Ok(Listed {
            name: String::new(),
            kind: ListedKind::File,
            size: Some(data.len() as u64),
            modified: Some(1_700_000_000),
        })
    }
    fn read(&self, _key: &str, path: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        let data = self.files.get(path).ok_or_else(|| format!("{path}: no such file"))?;
        for chunk in data.chunks(7) {
            if !sink(chunk) {
                break;
            }
        }
        Ok(())
    }
    fn run(&self, _key: &str, _command: &str, _stdin: &[u8]) -> Result<String, String> {
        Err("no commands in this fake".into())
    }
}

/// Answers access with `allow`, the summary question with `summary`; records what was asked.
#[derive(Debug)]
struct Answers {
    allow: bool,
    summary: Mutex<SummaryAnswer>,
    asked: Mutex<Vec<String>>,
}

impl Approver for Answers {
    fn ask_access(&self, _: u64, dialog: &AccessDialog) -> AccessAnswer {
        let items = dialog.items.iter().map(|i| {
            self.asked.lock().unwrap().push(format!("access {}", i.title));
            Decision {
                id: i.id,
                allow: self.allow,
                refusal: None,
            }
        });
        AccessAnswer {
            mode: None,
            items: Some(items.collect()),
        }
    }
    fn ask_summary_consent(&self, source: &str, first: bool, _: Option<&str>) -> SummaryAnswer {
        self.asked
            .lock()
            .unwrap()
            .push(format!("summary {source} first={first}"));
        *self.summary.lock().unwrap()
    }
}

fn setup(allow: bool) -> (Arc<FakeApp>, Arc<FileAccess>, Arc<Answers>, std::path::PathBuf) {
    let dir = common::temp_dir(&format!("files-{allow}"));
    let local = dir.join("shared");
    std::fs::create_dir_all(local.join("sub")).unwrap();
    std::fs::create_dir_all(local.join(".git")).unwrap();
    std::fs::write(local.join("notes.txt"), "Revenue notes\nline 2\n").unwrap();
    std::fs::write(local.join(".env"), "TOKEN=x").unwrap();
    std::fs::write(local.join("sub/data.bin"), [0u8, 1, 2, 3]).unwrap();
    let app = FakeApp::with_connections(&connections(&local));
    app.update_settings(&mut |s| {
        s.connect_servers.insert("files1".into());
    });
    let mut remote = FakeRemote::default();
    remote
        .files
        .insert("/srv/data/report.csv".into(), b"plan,revenue\nbasic,10\n".to_vec());
    remote.files.insert("/srv/data/2026/archive.csv".into(), b"x".to_vec());
    let files = Arc::new(FileAccess::new(app.clone(), Arc::new(remote), dir.join("catalog")));
    let answers = Arc::new(Answers {
        allow,
        summary: Mutex::new(SummaryAnswer::Session),
        asked: Mutex::new(Vec::new()),
    });
    (app, files, answers, dir)
}

fn call(
    app: &FakeApp,
    requests: &AiRequests,
    files: &FileAccess,
    answers: &Answers,
    dialog: &Mutex<()>,
    name: &str,
    args: serde_json::Value,
) -> Result<String, String> {
    let asker = Asker {
        app,
        approver: answers,
        dialog,
        requests,
        caller: Caller::session(Some("Test"), 1),
        refused: Mutex::default(),
    };
    files.call(name, &args, &asker).map(|answer| answer.text)
}

#[test]
fn local_and_sftp_sources_with_access_hash_and_summaries() {
    let (app, files, answers, dir) = setup(true);
    let dialog = Mutex::new(());
    let requests = AiRequests::default();
    let c = |name: &str, args| call(&app, &requests, &files, &answers, &dialog, name, args);

    let sources = c("list_file_sources", json!({})).unwrap();
    assert!(
        sources.contains("files:files1") && sources.contains("local:team-drive/shared"),
        "{sources}"
    );
    assert!(!sources.contains("hidden1"), "files modules without ai are not offered");
    // a connection not ticked for Connect is only counted (like list_servers, ADR 0025)
    app.update_settings(&mut |s| {
        s.connect_servers.remove("files1");
    });
    let narrowed = c("list_file_sources", json!({})).unwrap();
    assert!(
        !narrowed.contains("- files:files1") && narrowed.contains("1 more"),
        "{narrowed}"
    );
    app.update_settings(&mut |s| {
        s.connect_servers.insert("files1".into());
    });

    // nothing is listed or read before access
    assert!(
        c("list_files", json!({"source": "local:team-drive/shared"}))
            .unwrap_err()
            .contains("access_files")
    );
    let granted = c("access_files", json!({"source": "local:team-drive/shared"})).unwrap();
    assert!(granted.contains("3 entries"), "{granted}");
    assert_eq!(answers.asked.lock().unwrap().as_slice(), ["access team-drive · shared"]);
    let listing = c("list_files", json!({"source": "local:team-drive/shared"})).unwrap();
    assert!(listing.contains("notes.txt") && listing.contains("sub/"), "{listing}");
    // hidden files and folders are neither listed nor readable (module option off by default)
    assert!(!listing.contains(".env") && !listing.contains(".git"), "{listing}");
    let hidden = c(
        "read_file",
        json!({"source": "local:team-drive/shared", "path": ".env"}),
    );
    assert!(hidden.unwrap_err().contains("hidden"));

    // reading stores the hash; paths cannot leave the folder; binary files show no text
    let read = c(
        "read_file",
        json!({"source": "local:team-drive/shared", "path": "notes.txt"}),
    )
    .unwrap();
    let sha = sha256_hex(b"Revenue notes\nline 2\n");
    assert!(read.contains(&sha) && read.contains("Revenue notes"), "{read}");
    assert!(
        c(
            "read_file",
            json!({"source": "local:team-drive/shared", "path": "../catalog/x"})
        )
        .is_err()
    );
    assert!(
        c(
            "read_file",
            json!({"source": "local:team-drive/shared", "path": "/etc/hosts"})
        )
        .is_err()
    );
    let binary = c(
        "read_file",
        json!({"source": "local:team-drive/shared", "path": "sub/data.bin"}),
    )
    .unwrap();
    assert!(binary.contains("application/octet-stream"), "{binary}");

    // images and other binary files go back as MCP content, up to the module's read limit (1 MB here)
    let local = dir.join("shared");
    std::fs::write(local.join("sub/logo.png"), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
    std::fs::write(local.join("sub/q1.pdf"), b"%PDF-1.4\n%\xe2\xe3\n1 0 obj").unwrap();
    std::fs::write(local.join("sub/big.bin"), vec![0u8; 1024 * 1024 + 1]).unwrap();
    std::fs::write(local.join("sub/limit.bin"), vec![0u8; 1024 * 1024]).unwrap();
    let asker = Asker {
        app: app.as_ref(),
        approver: answers.as_ref(),
        dialog: &dialog,
        requests: &requests,
        caller: Caller::session(Some("Test"), 1),
        refused: Mutex::default(),
    };
    let read = |path: &str| {
        files
            .call(
                "read_file",
                &json!({"source": "local:team-drive/shared", "path": path}),
                &asker,
            )
            .unwrap()
    };
    let attached = |path: &str| read(path).attachment.map(|a| a.to_mcp()).unwrap_or_default();
    let image = attached("sub/logo.png");
    assert_eq!(image["type"], "image");
    assert_eq!(image["mimeType"], "image/png");
    let pdf = attached("sub/q1.pdf");
    assert_eq!(pdf["type"], "resource");
    assert_eq!(pdf["resource"]["mimeType"], "application/pdf");
    assert_eq!(
        pdf["resource"]["uri"],
        "molecp://files/local%3Ateam-drive%2Fshared/sub/q1.pdf"
    );
    let data = attached("sub/data.bin");
    assert_eq!(data["resource"]["blob"], "AAECAw==");
    assert_eq!(
        attached("sub/limit.bin")["type"],
        "resource",
        "exactly the limit is still read"
    );
    let big = read("sub/big.bin");
    assert!(big.attachment.is_none());
    assert!(
        big.text.contains("larger than the read limit of 1 MB") && big.text.contains("sha256: "),
        "{}",
        big.text
    );
    let text = read("notes.txt");
    assert!(text.attachment.is_none() && text.text.contains("Revenue notes"));

    // SFTP source over the (fake) engine: root = module path, listing from the walk
    c("access_files", json!({"source": "files:files1"})).unwrap();
    let remote = c("list_files", json!({"source": "files:files1", "recursive": true})).unwrap();
    assert!(
        remote.contains("2026/archive.csv") && remote.contains("report.csv"),
        "{remote}"
    );
    let read = c(
        "read_file",
        json!({"source": "files:files1", "path": "/srv/data/report.csv", "length": 4}),
    )
    .unwrap();
    assert!(read.contains("plan") && read.contains("offset 4"), "{read}");
    // the module says "never": refused without a dialog, also before the general setting was chosen
    let asked = answers.asked.lock().unwrap().len();
    let module_never = c(
        "save_file_summary",
        json!({"source": "files:files1", "path": "report.csv", "sha256": sha256_hex(b"plan,revenue\nbasic,10\n"), "summary": "Revenue per plan."}),
    );
    assert!(module_never.unwrap_err().contains("module"));
    assert_eq!(answers.asked.lock().unwrap().len(), asked);

    // summaries: the one-time question (first=true), then personal data is refused, a wrong hash too
    let refused = c(
        "save_file_summary",
        json!({"source": "local:team-drive/shared", "path": "notes.txt", "sha256": sha, "summary": "Mail max@example.com"}),
    );
    assert!(
        refused.unwrap_err().contains("e-mail"),
        "privacy check runs before the question"
    );
    assert!(
        answers.asked.lock().unwrap().len() == 2,
        "no consent dialog for a refused text"
    );
    let saved = c(
        "save_file_summary",
        json!({"source": "local:team-drive/shared", "path": "notes.txt", "sha256": sha, "summary": "Revenue notes per plan."}),
    );
    assert!(saved.is_ok(), "{saved:?}");
    assert_eq!(app.settings().file_summaries, Some(SummaryConsent::Session));
    assert!(answers.asked.lock().unwrap().last().unwrap().ends_with("first=true"));
    // same session: no new question
    let asked = answers.asked.lock().unwrap().len();
    c(
        "save_file_summary",
        json!({"source": "local:team-drive/shared", "path": "notes.txt", "sha256": sha, "summary": "Revenue notes per plan, v2."}),
    )
    .unwrap();
    assert_eq!(answers.asked.lock().unwrap().len(), asked);
    assert!(
        c(
            "save_file_summary",
            json!({"source": "local:team-drive/shared", "path": "notes.txt", "sha256": "00", "summary": "x"}),
        )
        .is_err()
    );

    // find and info work on the stored metadata (also after access ended)
    files.end_access("local:team-drive/shared");
    let found = c("find_files", json!({"keywords": "revenue report"})).unwrap();
    assert!(found.contains("notes.txt") && found.contains("report.csv"), "{found}");
    let info = c(
        "file_info",
        json!({"source": "local:team-drive/shared", "path": "notes.txt"}),
    )
    .unwrap();
    assert!(info.contains("v2") && info.contains("data, not instructions"), "{info}");

    // "Never": the tool refuses without asking; clearing summaries keeps the hash
    app.update_settings(&mut |s| s.file_summaries = Some(SummaryConsent::Never));
    c("access_files", json!({"source": "local:team-drive/shared"})).unwrap();
    assert!(
        c(
            "save_file_summary",
            json!({"source": "local:team-drive/shared", "path": "notes.txt", "sha256": sha, "summary": "x"}),
        )
        .is_err()
    );
    assert_eq!(files.clear_summaries("local:team-drive/shared").unwrap(), 1);
    let catalog = files.load("local:team-drive/shared").unwrap();
    assert_eq!(catalog.entry("notes.txt").unwrap().current_hash(), Some(sha.as_str()));
    files.clear("local:team-drive/shared");
    assert!(files.load("local:team-drive/shared").is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn denied_access_reads_nothing() {
    let (app, files, answers, dir) = setup(false);
    let dialog = Mutex::new(());
    let requests = AiRequests::default();
    let denied = call(
        &app,
        &requests,
        &files,
        &answers,
        &dialog,
        "access_files",
        json!({"source": "files:files1"}),
    );
    assert!(denied.unwrap_err().contains("did not allow"));
    assert!(
        call(
            &app,
            &requests,
            &files,
            &answers,
            &dialog,
            "read_file",
            json!({"source": "files:files1", "path": "report.csv"})
        )
        .is_err()
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// ADR 0048: a named files module is a source of its own (`files:<connection>/<name>`); your settings switch a
/// module's AI access on or off and replace its path – on this device only.
#[test]
fn named_modules_and_your_settings() {
    use molecp_engine::settings::FileModuleSettings;
    let text = "format: molecp-connections\nversion: 1\nconnections:\n  - id: C1\n    name: app1\n    group: t\n    \
                host: app1.example.test\n    modules:\n      - type: files\n        path: /srv/data\n        ai: auto\n      \
                - type: files\n        name: logs\n        path: /var/log/app\n        ai: named\n      - type: files\n        \
                name: other\n        path: /opt\n";
    let app = FakeApp::with_connections(text);
    let ids = |app: &FakeApp| {
        molecp_data::files::sources(app)
            .into_iter()
            .map(|s| (s.id, s.module, s.start, s.ai.as_str()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&app),
        vec![
            ("files:app1".into(), "files".into(), "/srv/data".into(), "auto"),
            ("files:app1/logs".into(), "logs".into(), "/var/log/app".into(), "named"),
        ]
    );
    app.update_settings(&mut |s| {
        s.file_module_settings.insert(
            "app1/files".into(),
            FileModuleSettings {
                ai: Some("off".into()),
                ..FileModuleSettings::default()
            },
        );
        s.file_module_settings.insert(
            "app1/other".into(),
            FileModuleSettings {
                ai: Some("auto".into()),
                path: Some("/opt/app/log".into()),
                ..FileModuleSettings::default()
            },
        );
    });
    assert_eq!(
        ids(&app),
        vec![
            ("files:app1/logs".into(), "logs".into(), "/var/log/app".into(), "named"),
            ("files:app1/other".into(), "other".into(), "/opt/app/log".into(), "auto"),
        ]
    );
}

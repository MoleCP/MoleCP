//! `SQLite` modules end to end (ADR 0052) without a server: the "server" is a shell on this computer that runs the
//! command MoleCP builds (the `auto` probe, quoting, `sqlite3 -readonly -safe`, the script on stdin) in a home folder of its own; the
//! local copy is fetched from there, cached encrypted and read from a memory copy. Skipped without `sqlite3`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use molecp_core::models::DatabaseEngine;
use molecp_data::access::{Listed, ListedKind, RemoteFiles};
use molecp_data::catalog_store::CatalogStore;
use molecp_data::db;
use molecp_data::updater::CatalogUpdater;

use common::{FakeApp, FakeSecrets};

/// A "server" whose shell is `sh` on this computer, its home a temp folder.
struct LocalShell {
    home: PathBuf,
    commands: Mutex<Vec<String>>,
    reads: Mutex<usize>,
}

impl RemoteFiles for LocalShell {
    fn open(&self, _key: &str, _server: &str, _module: &str, _mount: bool, _scp: bool) -> Result<String, String> {
        Ok(self.home.to_string_lossy().into_owned())
    }
    fn is_open(&self, _key: &str) -> bool {
        true
    }
    fn close(&self, _key: &str) {}
    fn list(&self, _key: &str, _path: &str) -> Result<Vec<Listed>, String> {
        Ok(Vec::new())
    }
    fn stat(&self, _key: &str, path: &str) -> Result<Listed, String> {
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        let modified = meta
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        Ok(Listed {
            name: path.to_owned(),
            kind: ListedKind::File,
            size: Some(meta.len()),
            modified: Some(i64::try_from(modified).unwrap()),
        })
    }
    fn read(&self, _key: &str, path: &str, sink: &mut dyn FnMut(&[u8]) -> bool) -> Result<(), String> {
        *self.reads.lock().unwrap() += 1;
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        sink(&data);
        Ok(())
    }
    fn run(&self, _key: &str, command: &str, stdin: &[u8]) -> Result<String, String> {
        self.commands.lock().unwrap().push(command.to_owned());
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(command)
            .current_dir(&self.home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        child.stdin.take().unwrap().write_all(stdin).unwrap();
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }
}

const SERVERS: &str = "\
- name: litesrv
  group: files
  host: lite.example
  modules:
    - type: database
      name: app
      engine: sqlite
      target: ~/data/it's shop.db
    - type: database
      name: app-copy
      engine: sqlite
      target: ~/data/it's shop.db
      process: local
      cache-hours: 1
";

#[test]
fn sqlite_on_the_server_and_as_a_local_copy() {
    let Some(client) = db::detect_client(DatabaseEngine::Sqlite) else {
        eprintln!("skipped: no sqlite3");
        return;
    };
    let dir = common::temp_dir("sqlite-e2e");
    let home = dir.join("home");
    std::fs::create_dir_all(home.join("data")).unwrap();
    let file = home.join("data/it's shop.db");
    let status = Command::new(&client)
        .arg(&file)
        .arg(
            "CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, city TEXT); \
             CREATE INDEX customers_city ON customers (city); \
             INSERT INTO customers VALUES (1, 'Max Mustermann', 'München'), (2, 'Erika', NULL);",
        )
        .status()
        .unwrap();
    assert!(status.success());
    let shell = Arc::new(LocalShell {
        home: home.clone(),
        commands: Mutex::new(Vec::new()),
        reads: Mutex::new(0),
    });
    let app = FakeApp::new(SERVERS);
    *app.files.lock().unwrap() = Some(shell.clone());
    let secrets = FakeSecrets::default();
    let server = app.catalog.server("litesrv").unwrap().clone();
    let sources = server.database_sources();
    assert_eq!(sources.len(), 2);
    assert!(sources.iter().all(|s| s.sqlite.is_some()));
    assert_eq!(
        db::source_state(app.as_ref(), &sources[0]),
        molecp_data::TunnelStatus::Connected
    );

    // on the server: the quoted path (apostrophe and space) reaches sqlite3, read-only
    let on_server = db::database_connection(app.as_ref(), &secrets, &server, &sources[0], false).unwrap();
    let rows = on_server
        .run_table("SELECT id, name, city FROM customers ORDER BY id", None, 10)
        .unwrap();
    assert_eq!(
        rows.rows,
        [
            vec![Some("1".into()), Some("Max Mustermann".into()), Some("München".into())],
            vec![Some("2".into()), Some("Erika".into()), None]
        ]
    );
    // no `process` = auto (ADR 0052 addendum 2026-12-15): the probe first, then sqlite3 on the server
    let commands = shell.commands.lock().unwrap().clone();
    assert!(commands[0].starts_with("sh -c 'if command -v sqlite3"), "{commands:?}");
    let command = commands[1].clone();
    assert!(command.starts_with("sqlite3 -readonly -safe"), "{command}");
    assert!(molecp_data::sqlite::auto_choice(&sources[0].id).is_some_and(|c| c.on_server));
    let write = on_server.run("DELETE FROM customers", None, 10, None);
    assert!(write.failed && write.text.contains("readonly"), "{}", write.text);

    // catalog and the MCP text format
    let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
    let schema = updater.run_update("litesrv", &on_server).unwrap();
    assert_eq!(schema.engine.as_deref(), Some("SQLite"));
    let customers = schema
        .tables
        .iter()
        .find(|t| t.qualified_name() == "main.customers")
        .unwrap();
    assert_eq!(
        customers.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["id", "name", "city"]
    );
    let text = on_server.run("SELECT name FROM customers ORDER BY id", None, 1, None);
    assert!(
        !text.failed && text.text.starts_with("name\nMax Mustermann\n"),
        "{}",
        text.text
    );

    // a local copy: fetched once, then from the encrypted cache while the file is unchanged
    let copy = db::database_connection(app.as_ref(), &secrets, &server, &sources[1], false).unwrap();
    for _ in 0..2 {
        let rows = copy.run_table("SELECT count(*) FROM customers", None, 10).unwrap();
        assert_eq!(rows.rows, [vec![Some("2".into())]]);
    }
    assert_eq!(*shell.reads.lock().unwrap(), 1, "the second query used the cache");
    // the remote state is size + modification time in seconds (what SFTP / `find` report) – change it a second later
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let changed = Command::new(&client)
        .arg(&file)
        .arg("INSERT INTO customers VALUES (3, 'Neu', 'Berlin')")
        .status()
        .unwrap();
    assert!(changed.success());
    let rows = copy.run_table("SELECT count(*) FROM customers", None, 10).unwrap();
    assert_eq!(rows.rows, [vec![Some("3".into())]], "a changed file is fetched again");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A `SQLite` file on this computer (connection without host): read in place, read-only, and its catalog follows the
/// file – collected when missing, again after the file changed.
#[test]
fn sqlite_file_on_this_computer() {
    let Some(client) = db::detect_client(DatabaseEngine::Sqlite) else {
        eprintln!("skipped: no sqlite3");
        return;
    };
    let dir = common::temp_dir("sqlite-local");
    let file = dir.join("notes.db");
    assert!(
        Command::new(&client)
            .arg(&file)
            .arg("CREATE TABLE notes (id INTEGER, text TEXT)")
            .status()
            .unwrap()
            .success()
    );
    let text = format!(
        "format: molecp-connections\nversion: 1\nconnections:\n- name: mine\n  group: local\n  modules:\n\
         \x20   - type: database\n      name: notes\n      engine: sqlite\n      target: {}\n",
        file.display()
    );
    let app = FakeApp::with_connections(&text);
    let secrets = FakeSecrets::default();
    assert!(app.catalog.servers.is_empty(), "no ssh entry for a local file");
    let server = app.catalog.local_databases[0].clone();
    let source = server.database_sources().remove(0);
    let connection = db::database_connection(app.as_ref(), &secrets, &server, &source, false).unwrap();
    let rows = connection.run_table("SELECT count(*) FROM notes", None, 10).unwrap();
    assert_eq!(rows.rows, [vec![Some("0".into())]]);
    let write = connection.run("DELETE FROM notes", None, 10, None);
    assert!(write.failed && write.text.contains("readonly"), "{}", write.text);

    let updater = CatalogUpdater::new(CatalogStore::new(dir.join("catalog")));
    let wait = |updater: &Arc<CatalogUpdater>, tables: usize| {
        for _ in 0..100 {
            if updater.store.load("mine").is_some_and(|c| c.tables.len() == tables) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    };
    updater.update_local_files(app.as_ref(), &secrets);
    assert!(wait(&updater, 1), "catalog collected when missing");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert!(
        Command::new(&client)
            .arg(&file)
            .arg("CREATE TABLE tags (name TEXT)")
            .status()
            .unwrap()
            .success()
    );
    updater.update_local_files(app.as_ref(), &secrets);
    assert!(wait(&updater, 2), "a changed file gets a fresh catalog");
    std::fs::remove_dir_all(dir).unwrap();
}

//! Catalog files (ADR 0016): `<data dir>/catalog/<server>.json`, files 0600 in a 0700
//! folder, JSON from `molecp_catalog::catalog::encode/decode`. Only metadata, never rows.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use molecp_catalog::catalog::{self, ServerSchema, Timestamp};

/// The catalog folder (default: the platform data dir + `catalog`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogStore {
    pub dir: PathBuf,
}

impl Default for CatalogStore {
    fn default() -> Self {
        Self {
            dir: molecp_platform::paths::data_dir().join("catalog"),
        }
    }
}

fn modified(path: &Path) -> Option<Timestamp> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    Some(Timestamp(i64::try_from(secs).ok()?))
}

pub fn now() -> Timestamp {
    Timestamp(molecp_platform::time::unix_now())
}

impl CatalogStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path(&self, server: &str) -> PathBuf {
        self.dir.join(catalog::file_name(server))
    }

    /// `None` = no catalog yet or unreadable (the MCP answer then says "none").
    pub fn load(&self, server: &str) -> Option<ServerSchema> {
        let text = std::fs::read_to_string(self.path(server)).ok()?;
        catalog::decode(&text)
    }

    pub fn save(&self, schema: &ServerSchema) -> std::io::Result<()> {
        molecp_platform::fs::create_private_dir(&self.dir)?;
        let text = catalog::encode(schema).map_err(std::io::Error::other)?;
        molecp_platform::fs::write_private(&self.path(&schema.server), text.as_bytes())
    }

    pub fn delete(&self, server: &str) {
        let _ = std::fs::remove_file(self.path(server));
    }

    /// Modification time of the file (the age check uses the file).
    pub fn modified(&self, server: &str) -> Option<Timestamp> {
        modified(&self.path(server))
    }

    pub fn is_fresh(&self, server: &str) -> bool {
        catalog::is_fresh(self.modified(server), now())
    }

    /// All collected catalogs (reads every file – call off the UI thread).
    pub fn load_all(&self) -> Vec<ServerSchema> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            // file catalogs of ADR 0037 live in the same folder
            .filter(|name| !name.starts_with(molecp_catalog::files::FILE_PREFIX))
            .collect();
        names.sort();
        names
            .iter()
            .filter_map(|name| catalog::server_from_file_name(name))
            // table lists of remote MCP servers are Data tab state, not part of the data catalog (ADR 0036)
            .filter(|server| !crate::mcp_data::is_mcp(server))
            .filter_map(|server| self.load(server))
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn save_load_delete_private() {
        let dir = std::env::temp_dir().join(format!("molecp-cat-{}", std::process::id()));
        let store = CatalogStore::new(dir.join("catalog"));
        let schema = ServerSchema {
            server: "prod/x".into(),
            updated: Timestamp(1_700_000_000),
            access: true,
            error: None,
            tables: Vec::new(),
            engine: None,
        };
        store.save(&schema).unwrap();
        assert_eq!(store.load("prod/x"), Some(schema));
        assert!(store.is_fresh("prod/x"));
        assert_eq!(store.load_all().len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&store.path("prod/x")), 0o600);
            assert_eq!(mode(&store.dir), 0o700);
        }
        store.delete("prod/x");
        assert!(store.load("prod/x").is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

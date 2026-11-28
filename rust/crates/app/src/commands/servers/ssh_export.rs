//! Servers → SSH Export: writing `~/.ssh/conf.d/generated-servers.conf` and the `Include` in `~/.ssh/config`.
//! Every path is derived from `home`, so tests never touch the real `~/.ssh`. `~/.ssh/config` may be a symlink into
//! a synced folder: it is written through (the link stays), and the backup holds its CONTENT (never a copy of the
//! link) – 50-user-files-and-release.md.

use std::path::{Path, PathBuf};

use molecp_engine::ssh_state::include_covers;
use molecp_platform::fs::{create_private_dir, resolve, write_private};

pub use molecp_core::reset::{INCLUDE_COMMENT, INCLUDE_LINE};
pub const BACKUP_NAME: &str = "config.bak-molecp";

/// The files of the export below a home folder.
#[derive(Debug, Clone)]
pub struct ExportPaths {
    pub home: PathBuf,
    pub ssh_dir: PathBuf,
    pub conf_d: PathBuf,
    pub output: PathBuf,
    pub config: PathBuf,
}

impl ExportPaths {
    pub fn below(home: &Path) -> Self {
        let ssh_dir = home.join(".ssh");
        let conf_d = ssh_dir.join("conf.d");
        Self {
            home: home.to_owned(),
            output: conf_d.join("generated-servers.conf"),
            config: ssh_dir.join("config"),
            conf_d,
            ssh_dir,
        }
    }
}

/// What `save` did besides writing the generated file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveResult {
    pub include_added: bool,
    /// Backup of the previous `~/.ssh/config` content (only when the Include was added to an existing file).
    pub backup: Option<PathBuf>,
}

/// Writes the generated config (0600, through symlinks) and makes sure `~/.ssh/config` includes it. New folders get
/// 0700. An unreadable existing config is an error – it is never overwritten on a guess.
pub fn save(content: &str, paths: &ExportPaths) -> std::io::Result<SaveResult> {
    for dir in [&paths.ssh_dir, &paths.conf_d] {
        if !dir.exists() {
            create_private_dir(dir)?;
        }
    }
    write_private(&paths.output, content.as_bytes())?;

    let config_target = resolve(&paths.config);
    let exists = config_target.exists();
    let existing = if exists {
        std::fs::read_to_string(&config_target)?
    } else {
        String::new()
    };
    if include_covers(&paths.output, &existing, &paths.home, &paths.ssh_dir) {
        return Ok(SaveResult {
            include_added: false,
            backup: None,
        });
    }
    let mut backup = None;
    if exists {
        // copy the content, not the link (an old backup that is a link is replaced by a file)
        let file = paths.ssh_dir.join(BACKUP_NAME);
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        write_private(&file, existing.as_bytes())?;
        backup = Some(file);
    }
    // Include must precede the first Host/Match block, otherwise it only applies inside that block.
    // the reset removes exactly this block again (`molecp_core::reset::remove_added_include`, ADR 0039)
    let text = format!("{INCLUDE_COMMENT}\n{INCLUDE_LINE}\n\n{existing}");
    write_private(&paths.config, text.as_bytes())?;
    Ok(SaveResult {
        include_added: true,
        backup,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// `~/.ssh/config` includes the generated file (what the app reads via `Engine::ssh_state`).
    fn include_present(paths: &ExportPaths) -> bool {
        let text = std::fs::read_to_string(resolve(&paths.config)).unwrap_or_default();
        include_covers(&paths.output, &text, &paths.home, &paths.ssh_dir)
    }

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("molecp-export-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn fresh_home_creates_private_folders_and_config() {
        let home = temp_home("fresh");
        let paths = ExportPaths::below(&home);
        let result = save("Host a\n", &paths).unwrap();
        assert_eq!(
            result,
            SaveResult {
                include_added: true,
                backup: None
            }
        );
        assert_eq!(std::fs::read_to_string(&paths.output).unwrap(), "Host a\n");
        let config = std::fs::read_to_string(&paths.config).unwrap();
        assert_eq!(config, "# Added by MoleCP\nInclude ~/.ssh/conf.d/*.conf\n\n");
        assert!(include_present(&paths));
        #[cfg(unix)]
        {
            assert_eq!(mode(&paths.ssh_dir), 0o700);
            assert_eq!(mode(&paths.conf_d), 0o700);
            assert_eq!(mode(&paths.output), 0o600);
            assert_eq!(mode(&paths.config), 0o600);
        }
        // second save: Include present → config untouched, no backup
        assert_eq!(
            save("Host b\n", &paths).unwrap(),
            SaveResult {
                include_added: false,
                backup: None
            }
        );
        assert_eq!(std::fs::read_to_string(&paths.config).unwrap(), config);
        assert!(!paths.ssh_dir.join(BACKUP_NAME).exists());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_config_stays_a_link_and_backup_holds_content() {
        let home = temp_home("link");
        let paths = ExportPaths::below(&home);
        std::fs::create_dir_all(&paths.ssh_dir).unwrap();
        let synced = home.join("Sync/ssh-config");
        std::fs::create_dir_all(synced.parent().unwrap()).unwrap();
        let original = "Host *\n  ServerAliveInterval 30\nInclude ~/.ssh/conf.d/*.conf\n";
        std::fs::write(&synced, original).unwrap();
        std::os::unix::fs::symlink(&synced, &paths.config).unwrap();
        // the generated file itself is a link, too
        let synced_output = home.join("Sync/generated.conf");
        std::fs::write(&synced_output, "old").unwrap();
        std::fs::create_dir_all(&paths.conf_d).unwrap();
        std::os::unix::fs::symlink(&synced_output, &paths.output).unwrap();

        let result = save("Host s1\n", &paths).unwrap();
        assert!(result.include_added, "an Include after Host does not count");
        assert!(
            std::fs::symlink_metadata(&paths.config)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            std::fs::symlink_metadata(&paths.output)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&synced_output).unwrap(), "Host s1\n");
        let backup = result.backup.unwrap();
        assert!(!std::fs::symlink_metadata(&backup).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);
        let written = std::fs::read_to_string(&synced).unwrap();
        assert!(written.starts_with("# Added by MoleCP\nInclude ~/.ssh/conf.d/*.conf\n\nHost *\n"));
        assert!(written.ends_with(original));
        let include = written.find(INCLUDE_LINE).unwrap();
        assert!(include < written.find("Host *").unwrap());
        assert!(include_present(&paths));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn existing_global_include_is_kept() {
        let home = temp_home("present");
        let paths = ExportPaths::below(&home);
        std::fs::create_dir_all(&paths.ssh_dir).unwrap();
        std::fs::write(&paths.config, "include \"conf.d/*.conf\"\nHost x\n").unwrap();
        assert!(!save("Host a\n", &paths).unwrap().include_added);
        assert_eq!(
            std::fs::read_to_string(&paths.config).unwrap(),
            "include \"conf.d/*.conf\"\nHost x\n"
        );
        std::fs::remove_dir_all(home).unwrap();
    }
}

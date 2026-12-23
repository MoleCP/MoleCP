//! Where external programs are installed, per OS – the candidate lists `Tools::detect` and Requirements try in order.
//! Windows (ADR 0064): Win32-OpenSSH from `winget install Microsoft.OpenSSH.Preview` (`%ProgramFiles%\OpenSSH`) before
//! the one Windows ships (`%SystemRoot%\System32\OpenSSH`, 8.1 on Windows 10 – no FIDO keys, no `(user@host)` prompt
//! prefix); curl ships with Windows 10 1803+.

use std::path::PathBuf;

/// `name` as a file name on this OS (`ssh` → `ssh.exe` on Windows).
pub fn executable_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

#[cfg(windows)]
fn env_dir(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .filter(|v| !v.is_empty())
        .map_or_else(|| PathBuf::from(fallback), PathBuf::from)
}

/// OpenSSH client. macOS: Homebrew first – Apple's `/usr/bin/ssh` silently ignores `*_sk` keys (ADR 0002).
pub fn ssh_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        vec![
            env_dir("ProgramFiles", r"C:\Program Files").join(r"OpenSSH\ssh.exe"),
            env_dir("SystemRoot", r"C:\Windows").join(r"System32\OpenSSH\ssh.exe"),
        ]
    }
    #[cfg(not(windows))]
    {
        ["/opt/homebrew/bin/ssh", "/usr/local/bin/ssh", "/usr/bin/ssh"]
            .map(PathBuf::from)
            .to_vec()
    }
}

/// `curl` – remote MCP, Monitor, API modules, update check (macOS and Windows ship it, Linux: distribution package).
pub fn curl_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        vec![env_dir("SystemRoot", r"C:\Windows").join(r"System32\curl.exe")]
    }
    #[cfg(not(windows))]
    {
        [
            "/usr/bin/curl",
            "/opt/homebrew/opt/curl/bin/curl",
            "/usr/local/bin/curl",
            "/bin/curl",
        ]
        .map(PathBuf::from)
        .to_vec()
    }
}

/// AWS CLI v2 (official pkg / installer, Homebrew, distribution package; Windows: the MSI's folder).
pub fn aws_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        vec![env_dir("ProgramFiles", r"C:\Program Files").join(r"Amazon\AWSCLIV2\aws.exe")]
    }
    #[cfg(not(windows))]
    {
        [
            "/opt/homebrew/bin/aws",
            "/usr/local/bin/aws",
            "/usr/bin/aws",
            "/home/linuxbrew/.linuxbrew/bin/aws",
        ]
        .map(PathBuf::from)
        .to_vec()
    }
}

/// Session Manager plugin – the AWS CLI looks it up in `PATH` (pkg / deb: `/usr/local/…`, Homebrew cask; Windows:
/// the installer's folder, which it also adds to `PATH`).
pub fn ssm_plugin_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        vec![
            env_dir("ProgramFiles", r"C:\Program Files")
                .join(r"Amazon\SessionManagerPlugin\bin\session-manager-plugin.exe"),
        ]
    }
    #[cfg(not(windows))]
    {
        [
            "/opt/homebrew/bin/session-manager-plugin",
            "/usr/local/bin/session-manager-plugin",
            "/usr/local/sessionmanagerplugin/bin/session-manager-plugin",
            "/usr/bin/session-manager-plugin",
            "/home/linuxbrew/.linuxbrew/bin/session-manager-plugin",
        ]
        .map(PathBuf::from)
        .to_vec()
    }
}

/// sshfs: macFUSE / FUSE-T (Homebrew, the macFUSE package), the distribution's package; Windows: SSHFS-Win (a
/// Cygwin build of sshfs on `WinFsp`, ADR 0064 addendum 2026-12-14).
pub fn sshfs_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        vec![
            env_dir("ProgramFiles", r"C:\Program Files").join(r"SSHFS-Win\bin\sshfs.exe"),
            env_dir("ProgramFiles(x86)", r"C:\Program Files (x86)").join(r"SSHFS-Win\bin\sshfs.exe"),
        ]
    }
    #[cfg(not(windows))]
    {
        ["/usr/local/bin/sshfs", "/opt/homebrew/bin/sshfs", "/usr/bin/sshfs"]
            .map(PathBuf::from)
            .to_vec()
    }
}

/// `WinFsp`'s DLL – SSHFS-Win's sshfs cannot mount without it (Windows only; empty elsewhere).
pub fn winfsp_candidates() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        vec![
            env_dir("ProgramFiles(x86)", r"C:\Program Files (x86)").join(r"WinFsp\bin\winfsp-x64.dll"),
            env_dir("ProgramFiles", r"C:\Program Files").join(r"WinFsp\bin\winfsp-x64.dll"),
        ]
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Windows (ADR 0064): where installers put a command-line client the app's `PATH` usually lacks – below
/// `%ProgramFiles%` and `%LOCALAPPDATA%\Programs` every folder starting with a vendor name, its `bin` and the `bin` of
/// each version folder in it (MySQL `MySQL\MySQL Server 8.4\bin`, PostgreSQL `PostgreSQL\17\bin`, MariaDB
/// `MariaDB 11.4\bin`, the mongosh MSI `Programs\mongosh`), newest name first; then winget's `Links` folder and
/// `PATH`. Empty on other systems – their lists are fixed paths.
pub fn windows_client_candidates(vendors: &[&str], names: &[&str]) -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let files: Vec<String> = names.iter().map(|n| executable_name(n)).collect();
        let mut roots = vec![env_dir("ProgramFiles", r"C:\Program Files")];
        if let Some(local) = crate::paths::local_app_data() {
            roots.push(local.join("Programs"));
        }
        let mut found = Vec::new();
        let children = |dir: &std::path::Path| -> Vec<PathBuf> {
            let mut list: Vec<PathBuf> = std::fs::read_dir(dir)
                .map(|entries| entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
                .unwrap_or_default();
            list.sort();
            list.reverse();
            list
        };
        for root in &roots {
            for folder in children(root) {
                let name = folder
                    .file_name()
                    .map(|n| n.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if !vendors.iter().any(|v| name.starts_with(&v.to_ascii_lowercase())) {
                    continue;
                }
                let mut dirs = vec![folder.clone(), folder.join("bin")];
                dirs.extend(children(&folder).into_iter().map(|version| version.join("bin")));
                for dir in dirs {
                    found.extend(files.iter().map(|f| dir.join(f)));
                }
            }
        }
        if let Some(local) = crate::paths::local_app_data() {
            let links = local.join(r"Microsoft\WinGet\Links");
            found.extend(files.iter().map(|f| links.join(f)));
        }
        for dir in std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
            .unwrap_or_default()
        {
            found.extend(files.iter().map(|f| dir.join(f)));
        }
        found
    }
    #[cfg(not(windows))]
    {
        let _ = (vendors, names);
        Vec::new()
    }
}

/// `mysql`, `mariadb` and `psql` write stdout in the C runtime's text mode here: every `\n` arrives as `\r\n`
/// (`molecp_sql::client::undo_text_mode`).
pub const TEXT_MODE_OUTPUT: bool = cfg!(windows);

/// The first candidate that exists and can be started.
pub fn first_executable(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| crate::fs::is_executable(p)).cloned()
}

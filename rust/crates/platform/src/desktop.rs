//! Desktop integration of the Linux AppImage: the window icon on Wayland and the start menu entry.
//!
//! Wayland compositors ignore the icon a window sets; they look for the desktop entry named after the window's app id
//! (`molecp`, GTK's program name) and show its `Icon=`. The .deb installs one (`MoleCP.desktop` with
//! `StartupWMClass=molecp`), an AppImage does not – KDE showed its generic "W" Wayland icon in the title bar
//! (2026-11-27). Running as an AppImage the app writes `$XDG_DATA_HOME/applications/molecp.desktop` and the logo into
//! the user's hicolor icon theme. The entry is shown in the start menu (user, 2026-11-29: searching "MoleCP" in the
//! KDE launcher found nothing while it carried `NoDisplay=true`); an entry of an earlier build is rewritten at the next
//! start because its text differs. A `molecp.desktop` the app did not write (no [`MARKER`] line – the user's own or an
//! AppImage integrator's) is never replaced.

use std::path::{Path, PathBuf};

/// Desktop entry name = the app id of the windows.
pub const DESKTOP_FILE: &str = "molecp.desktop";
/// Icon name in the theme (`Icon=` of the entry and of the .deb's entry).
pub const ICON_NAME: &str = "molecp";
/// Marks the entry as written by MoleCP (only such an entry is updated).
pub const MARKER: &str = "X-MoleCP-AppImage=true";

/// `$XDG_DATA_HOME` (default `~/.local/share`).
fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(|| crate::paths::home().join(".local/share"), PathBuf::from)
}

pub fn entry_path() -> PathBuf {
    data_home().join("applications").join(DESKTOP_FILE)
}

/// The icon file for a `size`×`size` PNG.
pub fn icon_path(size: u32) -> PathBuf {
    data_home()
        .join("icons/hicolor")
        .join(format!("{size}x{size}"))
        .join("apps")
        .join(format!("{ICON_NAME}.png"))
}

/// The desktop entry for the AppImage at `appimage` (pure). `None` when the path contains control characters (a line
/// break would add keys to the entry).
pub fn render_entry(appimage: &Path) -> Option<String> {
    let path = appimage.to_string_lossy();
    if path.chars().any(char::is_control) {
        return None;
    }
    let exec = crate::autostart::desktop_exec_arg(&path);
    Some(format!(
        "[Desktop Entry]\nType=Application\nName=MoleCP\nComment=SSH tunnels, SFTP and databases for your servers\n\
         Exec={exec}\nIcon={ICON_NAME}\nStartupWMClass=molecp\nTerminal=false\nCategories=Network;\n{MARKER}\n"
    ))
}

/// What [`integrate_appimage_at`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration {
    /// Entry and icon were written (new or changed – e.g. the AppImage moved)
    Written,
    /// Both were up to date
    Unchanged,
    /// A `molecp.desktop` the app did not write exists – left alone
    ForeignEntry,
    /// The AppImage path cannot go into an entry
    InvalidPath,
}

/// Writes the entry and the icon when missing or different (paths injectable for tests).
pub fn integrate_appimage_at(
    entry: &Path,
    icon: &Path,
    appimage: &Path,
    icon_png: &[u8],
) -> std::io::Result<Integration> {
    let Some(text) = render_entry(appimage) else {
        return Ok(Integration::InvalidPath);
    };
    let current = match std::fs::read_to_string(entry) {
        Ok(current) => Some(current),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if let Some(current) = &current
        && !current.lines().any(|l| l == MARKER)
    {
        return Ok(Integration::ForeignEntry);
    }
    let mut written = false;
    if std::fs::read(icon).ok().as_deref() != Some(icon_png) {
        crate::fs::write_private(icon, icon_png)?;
        written = true;
    }
    if current.as_deref() != Some(text.as_str()) {
        crate::fs::write_private(entry, text.as_bytes())?;
        written = true;
    }
    Ok(if written {
        Integration::Written
    } else {
        Integration::Unchanged
    })
}

/// Linux AppImage only (`$APPIMAGE` set): the entry + `size`×`size` icon for the window icon on Wayland. Elsewhere
/// (macOS, the .deb with its own entry) nothing happens.
pub fn integrate_appimage(icon_png: &[u8], size: u32) -> std::io::Result<Option<Integration>> {
    if !cfg!(target_os = "linux") {
        return Ok(None);
    }
    let Some(appimage) = std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    integrate_appimage_at(&entry_path(), &icon_path(size), Path::new(&appimage), icon_png).map(Some)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn entry_text() {
        let text = render_entry(Path::new("/home/max/Apps/MoleCP 1.AppImage")).unwrap();
        assert!(text.contains("\nExec=\"/home/max/Apps/MoleCP 1.AppImage\"\n"));
        assert!(text.contains("\nIcon=molecp\n") && text.contains("\nCategories=Network;\n"));
        assert!(
            !text.contains("NoDisplay"),
            "the entry is the AppImage's start menu entry"
        );
        assert!(text.lines().any(|l| l == MARKER));
        assert_eq!(
            render_entry(Path::new("/tmp/a\nExec=evil")),
            None,
            "a line break would add keys"
        );
    }

    #[test]
    fn writes_updates_and_respects_foreign_entries() {
        let dir = std::env::temp_dir().join(format!("molecp-desktop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (entry, icon) = (dir.join("applications/molecp.desktop"), dir.join("icons/molecp.png"));
        let png = [0x89, b'P', b'N', b'G'];
        let first = Path::new("/opt/a.AppImage");
        assert_eq!(
            integrate_appimage_at(&entry, &icon, first, &png).unwrap(),
            Integration::Written
        );
        assert_eq!(
            integrate_appimage_at(&entry, &icon, first, &png).unwrap(),
            Integration::Unchanged
        );
        let moved = Path::new("/opt/b.AppImage");
        assert_eq!(
            integrate_appimage_at(&entry, &icon, moved, &png).unwrap(),
            Integration::Written
        );
        assert!(std::fs::read_to_string(&entry).unwrap().contains("/opt/b.AppImage"));

        std::fs::write(&entry, "[Desktop Entry]\nName=Mine\n").unwrap();
        assert_eq!(
            integrate_appimage_at(&entry, &icon, first, &png).unwrap(),
            Integration::ForeignEntry
        );
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), "[Desktop Entry]\nName=Mine\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

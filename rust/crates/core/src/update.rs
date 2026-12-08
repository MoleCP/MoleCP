//! Update check (ADR 0057), pure part: which published GitHub release is newer than this build and which of its
//! files fits this computer. The app only suggests – it opens the download in the browser and never installs.
//!
//! The release list comes from the network (untrusted): only regular releases with a plain `v<major>.<minor>.<patch>`
//! tag count (drafts, pre-releases and suffixed tags like `v0.13.0-beta.2` are never offered – user, 2026-12-08), and a
//! link is used only when it is exactly the URL GitHub serves for this repository, tag and file name.

use std::cmp::Ordering;

/// The repository the releases come from (ADR 0038).
pub const REPOSITORY: &str = "MoleCP/MoleCP";
/// The GitHub API request of the check: the newest releases (newest first). Pre-releases are in it too – they are
/// filtered here; `releases/latest` alone would hide a newer regular release behind nothing, but it also returns
/// 404 while only pre-releases exist, which reads like an error.
pub const RELEASES_API_URL: &str = "https://api.github.com/repos/MoleCP/MoleCP/releases?per_page=20";
/// Product name in the file names of the release (`tauri.conf.json` `productName`).
const PRODUCT: &str = "MoleCP";

/// A semver version without pre-release or build suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// `0.13.0` – exactly three decimal numbers, nothing else (no `-beta`, no `+build`, no leading `v`).
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let mut number = || -> Option<u32> {
            let part = parts.next()?;
            if part.is_empty() || part.len() > 9 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let version = Self {
            major: number()?,
            minor: number()?,
            patch: number()?,
        };
        parts.next().is_none().then_some(version)
    }

    /// A release tag `v0.13.0`. A tag with a suffix (`v0.13.0-beta.2`) is a further build / pre-release → `None`.
    pub fn from_tag(tag: &str) -> Option<Self> {
        Self::parse(tag.strip_prefix('v')?)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// CPU architecture of a Linux package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
}

impl Arch {
    /// `std::env::consts::ARCH` → the architectures a release is built for.
    pub fn from_rust(arch: &str) -> Option<Self> {
        match arch {
            "x86_64" => Some(Self::X86_64),
            "aarch64" => Some(Self::Aarch64),
            _ => None,
        }
    }
}

/// How this copy of the app was installed – decides which file of a release fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Package {
    /// The universal disk image (Apple silicon and Intel).
    MacDmg,
    /// Linux AppImage (`$APPIMAGE` set).
    AppImage(Arch),
    /// Linux `.deb` (installed as a package).
    Deb(Arch),
}

impl Package {
    /// Which package this is: `os` / `arch` as in `std::env::consts`, `appimage` = `$APPIMAGE` is set. `None` for a
    /// system no release is built for (Windows, other architectures) – the check then only links the release page.
    pub fn detect(os: &str, arch: &str, appimage: bool) -> Option<Self> {
        match os {
            "macos" => Some(Self::MacDmg),
            "linux" => {
                let arch = Arch::from_rust(arch)?;
                Some(if appimage {
                    Self::AppImage(arch)
                } else {
                    Self::Deb(arch)
                })
            }
            _ => None,
        }
    }

    /// The file name in a release (`release.yml`, Tauri's bundle names): the deb names the architecture `amd64` /
    /// `arm64`, the AppImage `amd64` / `aarch64`.
    pub fn file_name(self, version: Version) -> String {
        match self {
            Self::MacDmg => format!("{PRODUCT}_{version}_macos_universal.dmg"),
            Self::AppImage(Arch::X86_64) => format!("{PRODUCT}_{version}_amd64.AppImage"),
            Self::AppImage(Arch::Aarch64) => format!("{PRODUCT}_{version}_aarch64.AppImage"),
            Self::Deb(Arch::X86_64) => format!("{PRODUCT}_{version}_amd64.deb"),
            Self::Deb(Arch::Aarch64) => format!("{PRODUCT}_{version}_arm64.deb"),
        }
    }

    /// What the download button says ("Download for macOS").
    pub fn label(self) -> &'static str {
        match self {
            Self::MacDmg => "macOS",
            Self::AppImage(Arch::X86_64) => "Linux (AppImage, x86_64)",
            Self::AppImage(Arch::Aarch64) => "Linux (AppImage, arm64)",
            Self::Deb(Arch::X86_64) => "Linux (.deb, x86_64)",
            Self::Deb(Arch::Aarch64) => "Linux (.deb, arm64)",
        }
    }

    /// One line on how to install the downloaded file over this copy.
    pub fn install_hint(self) -> &'static str {
        match self {
            Self::MacDmg => {
                "Quit MoleCP, open the disk image and drag MoleCP onto Applications (replace). The app is not \
                 notarized: allow it once in System Settings → Privacy & Security → Open Anyway."
            }
            Self::AppImage(_) => {
                "Quit MoleCP, replace your MoleCP.AppImage with the downloaded file (chmod +x) and start it again."
            }
            Self::Deb(_) => "Quit MoleCP and install the file with: sudo apt install ./<downloaded file>.deb",
        }
    }
}

/// One release as the GitHub API lists it (only the fields the check reads).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub draft: bool,
    pub prerelease: bool,
    /// File name → `browser_download_url`.
    pub assets: Vec<(String, String)>,
}

/// A newer release to suggest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    /// The release page (notes, every file) – always a link of this repository.
    pub release_url: String,
    /// The file for this computer and its direct link, when the release has it.
    pub download: Option<Download>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub file_name: String,
    pub url: String,
}

/// The release page link GitHub serves for a tag of this repository.
pub fn release_page(tag: &str) -> String {
    format!("https://github.com/{REPOSITORY}/releases/tag/{tag}")
}

/// The direct download link GitHub serves for a file of a release of this repository.
pub fn download_url(tag: &str, file_name: &str) -> String {
    format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{file_name}")
}

/// The newest regular release that is newer than `current`, with the file for `package`. `None` = up to date.
///
/// Links are rebuilt from the tag and compared with what the API sent: an answer that points anywhere else (another
/// repository, another host, a renamed file) gives no download link. The release page is always built from the tag,
/// never taken from the answer.
pub fn newest(releases: &[Release], current: Version, package: Option<Package>) -> Option<Offer> {
    let (version, release) = releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| Version::from_tag(&r.tag).map(|v| (v, r)))
        .filter(|(v, _)| v.cmp(&current) == Ordering::Greater)
        .max_by_key(|(v, _)| *v)?;
    let download = package.and_then(|package| {
        let file_name = package.file_name(version);
        let expected = download_url(&release.tag, &file_name);
        release
            .assets
            .iter()
            .any(|(name, url)| *name == file_name && *url == expected)
            .then_some(Download {
                file_name,
                url: expected,
            })
    });
    Some(Offer {
        version,
        release_url: release_page(&release.tag),
        download,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(
            Version::parse("0.13.0").map(|v| v.to_string()).as_deref(),
            Some("0.13.0")
        );
        assert!(Version::parse("0.13").is_none() && Version::parse("0.13.0.1").is_none());
        assert!(Version::parse("0.13.0-beta.2").is_none() && Version::parse("v0.13.0").is_none());
        assert!(Version::parse("0.+1.0").is_none() && Version::parse("").is_none());
        assert!(Version::from_tag("v1.2.3").is_some() && Version::from_tag("1.2.3").is_none());
        assert!(Version::parse("0.10.0") > Version::parse("0.9.9"));
    }
}

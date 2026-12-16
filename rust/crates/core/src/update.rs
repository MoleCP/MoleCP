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
/// Release notes read per release (bytes) – longer text is cut and points to the release page. The notes hold every
/// build section since the previous version (`release.yml`): 0.16.0's five builds were 16.8 KB.
const NOTES_MAX_BYTES: usize = 64 * 1024;
/// Releases whose notes are shown (newest first) – someone far behind gets the release page for the rest.
const NOTES_MAX_RELEASES: usize = 5;
/// Blocks per release – a list of a thousand one-line items is no changelog.
const NOTES_MAX_BLOCKS: usize = 200;
/// The heading `release.yml` puts after the changelog section: the install table and steps the app already knows.
const NOTES_END: &str = "## Install";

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

/// Where the disk image tells users to put the app.
const DEFAULT_BUNDLE: &str = "/Applications/MoleCP.app";

/// The `.app` folder around a macOS executable (`…/MoleCP.app/Contents/MacOS/molecp` → `…/MoleCP.app`); `None` when
/// the executable is not inside a bundle (a dev build).
pub fn app_bundle(exe: &str) -> Option<&str> {
    let dir = exe.rsplit_once('/')?.0;
    let bundle = dir.strip_suffix("/Contents/MacOS")?;
    std::path::Path::new(bundle)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        .then_some(bundle)
}

/// A path as one word for a POSIX shell the user pastes into: plain when it has only safe characters, else in single
/// quotes (`'` written as `'\''`). The command is only copied, never run by the app.
fn shell_word(path: &str) -> String {
    if !path.is_empty() && path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+@".contains(c)) {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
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
    /// Windows: the per-user NSIS installer (ADR 0064).
    WindowsSetup(Arch),
}

impl Package {
    /// Which package this is: `os` / `arch` as in `std::env::consts`, `appimage` = `$APPIMAGE` is set. `None` for a
    /// system no release is built for (other architectures) – the check then only links the release page.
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
            "windows" => Arch::from_rust(arch).map(Self::WindowsSetup),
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
            // Tauri's NSIS name: `x64` / `arm64`
            Self::WindowsSetup(Arch::X86_64) => format!("{PRODUCT}_{version}_x64-setup.exe"),
            Self::WindowsSetup(Arch::Aarch64) => format!("{PRODUCT}_{version}_arm64-setup.exe"),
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
            Self::WindowsSetup(Arch::X86_64) => "Windows (x64)",
            Self::WindowsSetup(Arch::Aarch64) => "Windows (arm64)",
        }
    }

    /// macOS: the Terminal command that takes the new copy out of quarantine (the app is not notarized, so
    /// Gatekeeper refuses its first start – user, 2026-12-11). `bundle` = where this copy runs from (the new one
    /// replaces it there); `None` = the usual place. Linux packages are never quarantined.
    pub fn quarantine_command(self, bundle: Option<&str>) -> Option<String> {
        match self {
            Self::MacDmg => Some(format!(
                "xattr -dr com.apple.quarantine {}",
                shell_word(bundle.unwrap_or(DEFAULT_BUNDLE))
            )),
            Self::AppImage(_) | Self::Deb(_) | Self::WindowsSetup(_) => None,
        }
    }

    /// One line on how to install the downloaded file over this copy.
    pub fn install_hint(self) -> &'static str {
        match self {
            Self::MacDmg => {
                "Quit MoleCP, open the disk image and drag MoleCP onto Applications (replace). The app is not \
                 notarized: run the command below once in Terminal, or allow it in System Settings → Privacy & \
                 Security → Open Anyway."
            }
            Self::AppImage(_) => {
                "Quit MoleCP, replace your MoleCP.AppImage with the downloaded file (chmod +x) and start it again."
            }
            Self::Deb(_) => "Quit MoleCP and install the file with: sudo apt install ./<downloaded file>.deb",
            Self::WindowsSetup(_) => {
                "Quit MoleCP and run the downloaded installer. It is not signed: in the SmartScreen warning choose \
                 More info → Run anyway."
            }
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
    /// `published_at` as the API sends it (`2026-12-18T09:12:00Z`) – only its date is shown.
    pub published: Option<String>,
    /// The release notes (`body`, Markdown) – untrusted text, see [`note_blocks`].
    pub notes: String,
}

/// A newer release to suggest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: Version,
    /// The release page (notes, every file) – always a link of this repository.
    pub release_url: String,
    /// The file for this computer and its direct link, when the release has it.
    pub download: Option<Download>,
    /// The notes of every regular release newer than this build, newest first (at most five).
    pub notes: Vec<ReleaseNotes>,
}

/// What the What's new window shows of one release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version: Version,
    /// `2026-12-18` – the date part of `published_at` when it has that shape.
    pub published: Option<String>,
    pub blocks: Vec<NoteBlock>,
}

/// One block of release notes. Only these shapes exist – the web view renders them as text, never as HTML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteBlock {
    Heading(Vec<Span>),
    /// A list item; `depth` 0 = top level (indent of two spaces per level, at most 3).
    Item {
        depth: u8,
        spans: Vec<Span>,
    },
    Paragraph(Vec<Span>),
}

/// Inline text of a block: plain, **bold** or `code`. A link `[text](url)` keeps only its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Span {
    Text(String),
    Bold(String),
    Code(String),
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
    let mut newer: Vec<(Version, &Release)> = releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| Version::from_tag(&r.tag).map(|v| (v, r)))
        .filter(|(v, _)| v.cmp(&current) == Ordering::Greater)
        .collect();
    newer.sort_by(|a, b| b.0.cmp(&a.0));
    newer.dedup_by_key(|(v, _)| *v);
    let notes = newer
        .iter()
        .take(NOTES_MAX_RELEASES)
        .map(|(version, r)| ReleaseNotes {
            version: *version,
            published: r.published.as_deref().and_then(published_date),
            blocks: note_blocks(&r.notes),
        })
        .collect();
    let (version, release) = *newer.first()?;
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
        notes,
    })
}

/// `2026-12-18T09:12:00Z` → `2026-12-18`; anything else → `None`.
fn published_date(text: &str) -> Option<String> {
    let date = text.get(..10)?;
    let shape = date.bytes().enumerate().all(|(i, b)| {
        if i == 4 || i == 7 {
            b == b'-'
        } else {
            b.is_ascii_digit()
        }
    });
    shape.then(|| date.to_owned())
}

/// Release notes (Markdown from the release page – untrusted) as plain blocks for the What's new window.
///
/// Only the changelog part counts: everything from the `## Install` heading `release.yml` appends is dropped (the app
/// knows the file and the install hint already). The text is capped ([`NOTES_MAX_BYTES`]; the rest is on the release
/// page), control characters are dropped, and only headings, list items and paragraphs with **bold** / `code` spans
/// come out – HTML, images, tables and link targets stay text or are dropped, nothing becomes markup.
pub fn note_blocks(text: &str) -> Vec<NoteBlock> {
    let mut cut = text.len() > NOTES_MAX_BYTES;
    let mut end = text.len().min(NOTES_MAX_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let clean: String = text[..end]
        .chars()
        .filter_map(|ch| match ch {
            '\n' => Some('\n'),
            '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let mut blocks: Vec<NoteBlock> = Vec::new();
    // the block being collected: kind + its joined text
    let mut open: Option<(Option<u8>, bool, String)> = None; // (item depth, heading, text)
    let flush = |open: &mut Option<(Option<u8>, bool, String)>, blocks: &mut Vec<NoteBlock>| {
        if let Some((depth, heading, text)) = open.take() {
            let spans = spans(text.trim());
            if spans.is_empty() {
                return;
            }
            blocks.push(match (depth, heading) {
                (_, true) => NoteBlock::Heading(spans),
                (Some(depth), false) => NoteBlock::Item { depth, spans },
                (None, false) => NoteBlock::Paragraph(spans),
            });
        }
    };
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed == NOTES_END {
            cut = false; // the cap fell after the changelog part – nothing of it is missing
            break;
        }
        if blocks.len() >= NOTES_MAX_BLOCKS {
            open = None;
            cut = true;
            break;
        }
        let indent = line.len() - line.trim_start().len();
        if trimmed.is_empty() {
            flush(&mut open, &mut blocks);
        } else if let Some(rest) = heading_text(trimmed) {
            flush(&mut open, &mut blocks);
            open = Some((None, true, rest.to_owned()));
            flush(&mut open, &mut blocks);
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            flush(&mut open, &mut blocks);
            let depth = u8::try_from((indent / 2).min(3)).unwrap_or(3);
            open = Some((Some(depth), false, rest.to_owned()));
        } else if let Some((_, _, text)) = open.as_mut() {
            // a continuation line of an item or paragraph
            text.push(' ');
            text.push_str(trimmed);
        } else {
            open = Some((None, false, trimmed.to_owned()));
        }
    }
    flush(&mut open, &mut blocks);
    if cut {
        blocks.push(NoteBlock::Paragraph(vec![Span::Text(
            "… more on the release page".to_owned(),
        )]));
    }
    blocks
}

/// `### Build 2026-12-18` → `Build 2026-12-18` (one to six `#` and a space).
fn heading_text(line: &str) -> Option<&str> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    line[hashes..].strip_prefix(' ').map(str::trim)
}

/// Inline spans: `**bold**`, `` `code` `` and `[text](target)` → text. An unclosed marker stays literal text.
fn spans(text: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    let push_plain = |plain: &mut String, out: &mut Vec<Span>| {
        if !plain.is_empty() {
            out.push(Span::Text(std::mem::take(plain)));
        }
    };
    while let Some(ch) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**")
            && let Some(close) = after.find("**")
            && close > 0
        {
            push_plain(&mut plain, &mut out);
            out.push(Span::Bold(link_text(&after[..close])));
            rest = &after[close + 2..];
        } else if let Some(after) = rest.strip_prefix('`')
            && let Some(close) = after.find('`')
            && close > 0
        {
            push_plain(&mut plain, &mut out);
            out.push(Span::Code(after[..close].to_owned()));
            rest = &after[close + 1..];
        } else if let Some((label, after)) = link(rest) {
            plain.push_str(label);
            rest = after;
        } else {
            plain.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    push_plain(&mut plain, &mut out);
    out
}

/// `[text](target) …` → (`text`, rest after the closing parenthesis). The target is dropped – no link is clickable.
fn link(text: &str) -> Option<(&str, &str)> {
    let after = text.strip_prefix('[')?;
    let close = after.find("](")?;
    let label = &after[..close];
    if label.contains('[') || label.contains(']') {
        return None;
    }
    let target = &after[close + 2..];
    // the target may hold parentheses itself (`javascript:alert(1)`) – the link ends at the matching one
    let mut depth = 0usize;
    let end = target.char_indices().find_map(|(i, ch)| match ch {
        '(' => {
            depth += 1;
            None
        }
        ')' if depth == 0 => Some(i),
        ')' => {
            depth -= 1;
            None
        }
        _ => None,
    })?;
    if target[..end].contains(char::is_whitespace) {
        return None;
    }
    Some((label, &target[end + 1..]))
}

/// Links inside bold text keep only their text as well.
fn link_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        if let Some((label, after)) = link(rest) {
            out.push_str(label);
            rest = after;
        } else {
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarantine_command() {
        assert_eq!(
            app_bundle("/Users/max/Applications/MoleCP.app/Contents/MacOS/molecp"),
            Some("/Users/max/Applications/MoleCP.app")
        );
        assert_eq!(app_bundle("/home/max/target/debug/molecp"), None);
        assert_eq!(
            Package::MacDmg.quarantine_command(None).as_deref(),
            Some("xattr -dr com.apple.quarantine /Applications/MoleCP.app")
        );
        assert_eq!(
            Package::MacDmg
                .quarantine_command(Some("/Volumes/My Disk/Max's MoleCP.app"))
                .as_deref(),
            Some("xattr -dr com.apple.quarantine '/Volumes/My Disk/Max'\\''s MoleCP.app'")
        );
        assert_eq!(Package::Deb(Arch::X86_64).quarantine_command(None), None);
    }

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

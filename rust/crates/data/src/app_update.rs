//! Update check (ADR 0057): asks GitHub for the published releases over the system `curl` (the transport of the
//! remote MCP gateway, ADR 0034 – no HTTP crate) at launch and once a day, and keeps what Settings → General and the
//! panel show. It only suggests: the download opens in the browser, nothing is downloaded or installed here.
//! Which release counts and which file fits is pure logic in `molecp_core::update`.
//!
//! Not to be confused with `updater` (the data catalog updater).

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use molecp_core::update::{self, NoteBlock, Offer, Package, Release, ReleaseNotes, Span, Version};
use serde::Serialize;

use crate::remote::{self, Request};

/// First check this long after launch – the app starts quietly, logins and tunnels go first.
const FIRST_CHECK_SECONDS: i64 = 30;
/// Then once a day (wall clock: a Mac asleep overnight checks after waking up).
const INTERVAL_SECONDS: i64 = 24 * 60 * 60;
/// A failed check (offline, GitHub's rate limit) is tried again after an hour, not every minute.
const RETRY_SECONDS: i64 = 60 * 60;
/// How often the worker looks at the clock and the setting.
const TICK: Duration = Duration::from_secs(60);

/// What the UI shows (event `app-update`, command `update_state`). Links stay in Rust – the UI asks to open "the
/// download" or "the release page" (`open_update`), it never hands a URL back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    /// This build has no update check (`MOLECP_UPDATE_CHECK=off`, ADR 0057 addendum) – nothing is ever asked or shown.
    pub off_in_build: bool,
    /// The version of this build (`0.13.0`).
    pub current: String,
    pub checking: bool,
    /// Local time of the last successful check.
    pub checked_at: Option<String>,
    /// Why the last check failed (shown until the next one succeeds).
    pub error: Option<String>,
    pub available: Option<Available>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Available {
    pub version: String,
    /// The file for this computer – `None`: the release has none (only the release page is offered).
    pub file_name: Option<String>,
    /// "macOS", "Linux (AppImage, `x86_64`)" …
    pub platform: Option<String>,
    pub install_hint: Option<String>,
    /// macOS: the Terminal command that takes the new copy out of quarantine (copied, never run by the app).
    pub quarantine_command: Option<String>,
    /// Release notes of every newer release, newest first – the What's new window renders them as text.
    pub notes: Vec<NotesView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotesView {
    pub version: String,
    pub published: Option<String>,
    pub blocks: Vec<BlockView>,
}

/// `NoteBlock` for the web view: `kind` heading / item / paragraph, `depth` for items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockView {
    pub kind: &'static str,
    pub depth: u8,
    pub spans: Vec<SpanView>,
}

/// `Span` for the web view: `kind` text / bold / code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SpanView {
    pub kind: &'static str,
    pub text: String,
}

impl NotesView {
    fn of(notes: &ReleaseNotes) -> Self {
        let spans = |spans: &[Span]| {
            spans
                .iter()
                .map(|s| match s {
                    Span::Text(t) => SpanView {
                        kind: "text",
                        text: t.clone(),
                    },
                    Span::Bold(t) => SpanView {
                        kind: "bold",
                        text: t.clone(),
                    },
                    Span::Code(t) => SpanView {
                        kind: "code",
                        text: t.clone(),
                    },
                })
                .collect()
        };
        Self {
            version: notes.version.to_string(),
            published: notes.published.clone(),
            blocks: notes
                .blocks
                .iter()
                .map(|b| match b {
                    NoteBlock::Heading(s) => BlockView {
                        kind: "heading",
                        depth: 0,
                        spans: spans(s),
                    },
                    NoteBlock::Item { depth, spans: s } => BlockView {
                        kind: "item",
                        depth: *depth,
                        spans: spans(s),
                    },
                    NoteBlock::Paragraph(s) => BlockView {
                        kind: "paragraph",
                        depth: 0,
                        spans: spans(s),
                    },
                })
                .collect(),
        }
    }
}

/// Which link `open_update` opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Download,
    ReleasePage,
}

type ChangeHook = Box<dyn Fn(&UpdateView) + Send + Sync>;
type FoundHook = Box<dyn Fn(&Available) + Send + Sync>;

#[derive(Default)]
struct Inner {
    view: UpdateView,
    offer: Option<Offer>,
    /// Unix time of the next automatic check (`None` = due now).
    next_check: Option<i64>,
    /// "Check Now" or the setting was switched on.
    requested: bool,
    /// The first successful automatic check of this app run is done – only that one may announce an update.
    announced: bool,
}

pub struct AppUpdate {
    /// `false`: built without the update check – no worker, no request, whatever the settings say.
    in_build: bool,
    current: Version,
    package: Option<Package>,
    /// The `.app` folder this copy runs from (macOS) – the new copy replaces it there.
    bundle: Option<String>,
    inner: Mutex<Inner>,
    wake: Condvar,
    on_change: Mutex<Option<ChangeHook>>,
    on_found: Mutex<Option<FoundHook>>,
}

impl std::fmt::Debug for AppUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppUpdate")
            .field("current", &self.current)
            .field("package", &self.package)
            .finish_non_exhaustive()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl AppUpdate {
    /// `version` = this build's package version (`CARGO_PKG_VERSION`). The package (disk image, AppImage, .deb) is
    /// detected from the running system. `in_build` = `false` for a build without the update check.
    pub fn new(version: &str, in_build: bool) -> Self {
        let appimage = std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty());
        let package = Package::detect(std::env::consts::OS, std::env::consts::ARCH, appimage);
        Self::with(
            Version::parse(version).unwrap_or(Version {
                major: 0,
                minor: 0,
                patch: 0,
            }),
            package,
            in_build,
        )
    }

    fn with(current: Version, package: Option<Package>, in_build: bool) -> Self {
        let exe = std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned());
        Self {
            in_build,
            current,
            package,
            bundle: exe.as_deref().and_then(update::app_bundle).map(str::to_owned),
            inner: Mutex::new(Inner {
                view: UpdateView {
                    off_in_build: !in_build,
                    current: current.to_string(),
                    ..UpdateView::default()
                },
                next_check: Some(molecp_platform::time::unix_now() + FIRST_CHECK_SECONDS),
                ..Inner::default()
            }),
            wake: Condvar::new(),
            on_change: Mutex::new(None),
            on_found: Mutex::new(None),
        }
    }

    /// Called with the new state after every change (the app relays it as an event).
    pub fn set_on_change(&self, hook: ChangeHook) {
        *locked(&self.on_change) = Some(hook);
    }

    /// Called once per app run: after the first successful **automatic** check, when it found a newer version
    /// (the What's new window at app start – plan 2026-12-update-notice). A version found later in the run, or by
    /// "Check Now", is never announced; the next app start does it.
    pub fn set_on_found(&self, hook: FoundHook) {
        *locked(&self.on_found) = Some(hook);
    }

    pub fn view(&self) -> UpdateView {
        locked(&self.inner).view.clone()
    }

    /// The link to open – always a URL of this repository's releases (`molecp_core::update`).
    pub fn link(&self, link: Link) -> Option<String> {
        let inner = locked(&self.inner);
        let offer = inner.offer.as_ref()?;
        match link {
            Link::Download => offer.download.as_ref().map(|d| d.url.clone()),
            Link::ReleasePage => Some(offer.release_url.clone()),
        }
    }

    /// "Check Now" / the setting was switched on: the worker checks at its next wake-up (right away).
    pub fn request(&self) {
        if !self.in_build {
            return;
        }
        locked(&self.inner).requested = true;
        self.wake.notify_all();
    }

    /// The setting was switched off: forget the result, show nothing.
    pub fn clear(&self) {
        let view = {
            let mut inner = locked(&self.inner);
            inner.offer = None;
            inner.view = UpdateView {
                off_in_build: !self.in_build,
                current: self.current.to_string(),
                ..UpdateView::default()
            };
            inner.view.clone()
        };
        self.changed(&view);
    }

    fn changed(&self, view: &UpdateView) {
        if let Some(hook) = locked(&self.on_change).as_ref() {
            hook(view);
        }
    }

    /// Starts the worker thread: checks after the launch delay and then daily while `enabled()` (Settings → General →
    /// "Check for new versions", default on), and on every [`request`](Self::request). Ends with the last `Arc`.
    /// A build without the update check starts no worker at all.
    pub fn start(self: &Arc<Self>, enabled: impl Fn() -> bool + Send + 'static) {
        if !self.in_build {
            return;
        }
        let weak: Weak<Self> = Arc::downgrade(self);
        std::thread::spawn(move || {
            loop {
                let Some(this) = weak.upgrade() else { return };
                let (requested, due) = {
                    let inner = locked(&this.inner);
                    let (mut inner, _) = this
                        .wake
                        .wait_timeout_while(inner, TICK, |i| !i.requested)
                        .unwrap_or_else(PoisonError::into_inner);
                    let now = molecp_platform::time::unix_now();
                    let due = inner.next_check.is_none_or(|next| now >= next);
                    (std::mem::take(&mut inner.requested), due)
                };
                // "Check Now" runs also while the automatic check is off – the user asked for it
                if requested || (due && enabled()) {
                    // a request wins: "Check Now" never opens the window, even when the automatic check is due
                    this.run_check(!requested);
                }
            }
        });
    }

    /// One check: fetch, pick, store, tell the UI. `automatic` = the launch / daily check, not "Check Now".
    fn run_check(&self, automatic: bool) {
        let view = {
            let mut inner = locked(&self.inner);
            inner.view.checking = true;
            inner.view.clone()
        };
        self.changed(&view);
        let result = fetch().map(|releases| update::newest(&releases, self.current, self.package));
        let now = molecp_platform::time::unix_now();
        let mut announce = None;
        let view = {
            let mut inner = locked(&self.inner);
            inner.view.checking = false;
            if automatic && result.is_ok() && !std::mem::replace(&mut inner.announced, true) {
                announce = result.as_ref().ok().and_then(|o| o.as_ref().map(|o| self.available(o)));
            }
            match result {
                Ok(offer) => {
                    inner.view.checked_at = Some(molecp_platform::time::local_timestamp(now));
                    inner.view.error = None;
                    inner.view.available = offer.as_ref().map(|o| self.available(o));
                    inner.offer = offer;
                    inner.next_check = Some(now + INTERVAL_SECONDS);
                }
                Err(e) => {
                    // a known offer stays – an offline moment does not hide an update found before
                    inner.view.error = Some(e);
                    inner.next_check = Some(now + RETRY_SECONDS);
                }
            }
            inner.view.clone()
        };
        self.changed(&view);
        if let Some(available) = announce
            && let Some(hook) = locked(&self.on_found).as_ref()
        {
            hook(&available);
        }
    }

    fn available(&self, offer: &Offer) -> Available {
        let package = self.package.filter(|_| offer.download.is_some());
        Available {
            version: offer.version.to_string(),
            file_name: offer.download.as_ref().map(|d| d.file_name.clone()),
            platform: package.map(|p| p.label().to_owned()),
            install_hint: package.map(|p| p.install_hint().to_owned()),
            quarantine_command: package.and_then(|p| p.quarantine_command(self.bundle.as_deref())),
            notes: offer.notes.iter().map(NotesView::of).collect(),
        }
    }
}

/// The release list from the GitHub API (no login: 60 requests per hour and address – one a day is far below).
fn fetch() -> Result<Vec<Release>, String> {
    let curl = molecp_engine::config::Tools::curl()
        .ok_or_else(|| "curl is not installed (MoleCP → Requirements)".to_owned())?;
    let request = Request {
        method: "GET",
        url: update::RELEASES_API_URL.to_owned(),
        headers: vec![
            ("Accept".into(), "application/vnd.github+json".into()),
            ("X-GitHub-Api-Version".into(), "2022-11-28".into()),
            // GitHub refuses requests without a user agent; no version or system in it
            ("User-Agent".into(), "MoleCP".into()),
        ],
        ..Request::default()
    };
    let response = remote::send(&curl, &request).map_err(|e| format!("GitHub could not be reached: {e}"))?;
    if !response.is_success() {
        return Err(match response.status {
            403 | 429 => "GitHub refused the request for now (rate limit) – trying again later".to_owned(),
            status => format!("GitHub answered with status {status}"),
        });
    }
    parse_releases(&response.body)
}

/// The fields the check reads from the API answer; anything unexpected is an error, never a guess.
pub fn parse_releases(body: &str) -> Result<Vec<Release>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "GitHub sent an answer that is no release list".to_owned())?;
    let list = value
        .as_array()
        .ok_or_else(|| "GitHub sent an answer that is no release list".to_owned())?;
    Ok(list
        .iter()
        .filter_map(|r| {
            let text = |key: &str| r.get(key).and_then(serde_json::Value::as_str).map(str::to_owned);
            let flag = |key: &str| r.get(key).and_then(serde_json::Value::as_bool);
            Some(Release {
                tag: text("tag_name")?,
                // a missing flag counts as set: such an entry is never offered
                draft: flag("draft").unwrap_or(true),
                prerelease: flag("prerelease").unwrap_or(true),
                published: text("published_at"),
                notes: text("body").unwrap_or_default(),
                assets: r
                    .get("assets")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|a| {
                        let name = a.get("name")?.as_str()?;
                        let url = a.get("browser_download_url")?.as_str()?;
                        Some((name.to_owned(), url.to_owned()))
                    })
                    .collect(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_api_answer() {
        let body = r#"[
          {"tag_name":"v0.14.0","draft":false,"prerelease":false,"assets":[
            {"name":"MoleCP_0.14.0_macos_universal.dmg",
             "browser_download_url":"https://github.com/MoleCP/MoleCP/releases/download/v0.14.0/MoleCP_0.14.0_macos_universal.dmg"}]},
          {"tag_name":"v0.15.0-beta.1","draft":false,"prerelease":true,"assets":[]},
          {"tag_name":"v0.16.0","assets":[]},
          {"name":"no tag"}
        ]"#;
        let releases = parse_releases(body).unwrap_or_default();
        assert_eq!(releases.len(), 3);
        assert!(releases[2].draft && releases[2].prerelease);
        let offer = update::newest(
            &releases,
            Version {
                major: 0,
                minor: 13,
                patch: 0,
            },
            Some(Package::MacDmg),
        );
        assert_eq!(offer.map(|o| o.version.to_string()).as_deref(), Some("0.14.0"));
        assert!(parse_releases(r#"{"message":"Not Found"}"#).is_err());
        assert!(parse_releases("<html>").is_err());
    }

    #[test]
    fn view_without_a_file_names_no_platform() {
        let check = AppUpdate::with(
            Version {
                major: 0,
                minor: 13,
                patch: 0,
            },
            Some(Package::MacDmg),
            true,
        );
        let offer = Offer {
            version: Version {
                major: 0,
                minor: 14,
                patch: 0,
            },
            release_url: update::release_page("v0.14.0"),
            download: None,
            notes: Vec::new(),
        };
        let available = check.available(&offer);
        assert!(available.file_name.is_none() && available.platform.is_none() && available.install_hint.is_none());
    }

    #[test]
    fn a_build_without_the_check_never_asks() {
        let check = Arc::new(AppUpdate::new("0.13.0", false));
        assert!(check.view().off_in_build && !AppUpdate::new("0.13.0", true).view().off_in_build);
        check.start(|| true);
        check.request();
        // no worker holds the check, and "Check Now" leaves nothing to do
        assert_eq!(Arc::weak_count(&check), 0);
        assert!(!locked(&check.inner).requested);
        check.clear();
        let view = check.view();
        assert!(view.off_in_build && !view.checking && view.available.is_none());
        assert!(check.link(Link::Download).is_none() && check.link(Link::ReleasePage).is_none());
    }
}

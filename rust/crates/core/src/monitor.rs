//! Monitor (ADR 0058): scheduled checks of status and HTML pages – pure parts. The file `monitors.yaml` (model,
//! reader, writer, checks as untrusted input), the rules that turn a response into a level, the visible text of an
//! HTML page, certificate dates from curl's `%{certs}`, and export / import review. The runner (curl, scheduler,
//! notifications, secrets) lives in `molecp_data::monitor`.
//!
//! Shared files come from chats: a file never contributes a command, a header with a secret or a non-http(s) URL,
//! and imported checks start paused (`merge`) – a file must not make the app call hosts on a schedule by itself.

use std::fmt::Write as _;

use crate::text::{has_control_characters, trim_blank};
use crate::yaml::{self, Value};

pub const FORMAT: &str = "molecp-monitors";
/// The newest version this build reads – 2 adds the module logins (ADR 0070), 3 the folders (ADR 0058 addendum
/// 2026-12-19).
pub const VERSION: i64 = 3;
/// Interval limits in seconds: at least 30 s (servers, firewalls), at most a day.
pub const MIN_INTERVAL: u32 = 30;
pub const MAX_INTERVAL: u32 = 86_400;
pub const MAX_TIMEOUT: u32 = 120;
/// `{port}` in a URL: the local port of the module the check depends on.
pub const PORT_PLACEHOLDER: &str = "{port}";

// MARK: model

/// Result level of a check (the order is the severity – the highest matching rule wins).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Level {
    #[default]
    Ok,
    Notice,
    Warning,
    Failure,
    Blocker,
}

impl Level {
    pub const ALL: [Level; 5] = [Level::Ok, Level::Notice, Level::Warning, Level::Failure, Level::Blocker];

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Notice => "notice",
            Level::Warning => "warning",
            Level::Failure => "failure",
            Level::Blocker => "blocker",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Level::Ok => "OK",
            Level::Notice => "Notice",
            Level::Warning => "Warning",
            Level::Failure => "Failure",
            Level::Blocker => "Blocker",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|l| l.as_str() == trim_blank(text).to_lowercase())
    }
}

/// What AI assistants may see of a check (AI Assistants → Access → Monitor must be on as well).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum McpAccess {
    #[default]
    Off,
    /// Level, matching rule, response time, certificate.
    Status,
    /// Status plus the visible text of the last check.
    Content,
}

impl McpAccess {
    pub fn as_str(self) -> &'static str {
        match self {
            McpAccess::Off => "off",
            McpAccess::Status => "status",
            McpAccess::Content => "content",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match trim_blank(text).to_lowercase().as_str() {
            "off" | "no" | "false" => Some(McpAccess::Off),
            "status" => Some(McpAccess::Status),
            "content" => Some(McpAccess::Content),
            _ => None,
        }
    }
}

/// "Always show" (ADR 0058 addendum 2026-12-19): which checks stay visible under the line of a collapsed folder – in
/// the Monitor tab and the menu bar panel. A folder sets it for its checks, a check may set its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowFrom {
    /// Collapsed means collapsed.
    Never,
    /// From this level up (`notice` … `blocker`).
    From(Level),
    /// Also when OK – only a check's own choice, a folder that shows everything is not collapsed.
    Always,
}

impl ShowFrom {
    pub fn as_str(self) -> &'static str {
        match self {
            ShowFrom::Never => "never",
            ShowFrom::From(l) => l.as_str(),
            ShowFrom::Always => "always",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match trim_blank(text).to_lowercase().as_str() {
            "never" => Some(ShowFrom::Never),
            "always" => Some(ShowFrom::Always),
            other => Level::parse(other).filter(|l| *l != Level::Ok).map(ShowFrom::From),
        }
    }

    /// The lowest level shown (`None` = never).
    pub fn level(self) -> Option<Level> {
        match self {
            ShowFrom::Never => None,
            ShowFrom::From(l) => Some(l),
            ShowFrom::Always => Some(Level::Ok),
        }
    }

    /// The check's level is shown under a collapsed folder.
    pub fn shows(self, level: Level) -> bool {
        self.level().is_some_and(|from| level >= from)
    }
}

impl Default for ShowFrom {
    fn default() -> Self {
        ShowFrom::From(Level::Warning)
    }
}

/// How a folder shows in the menu bar panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelMode {
    /// Every check listed.
    Expanded,
    /// A collapsed drop-down: the folder line plus its "always show" checks; a click opens it.
    #[default]
    Dropdown,
    /// Only the folder line with its counts.
    Line,
    Hidden,
}

impl PanelMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PanelMode::Expanded => "expanded",
            PanelMode::Dropdown => "dropdown",
            PanelMode::Line => "line",
            PanelMode::Hidden => "hidden",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match trim_blank(text).to_lowercase().as_str() {
            "expanded" => Some(PanelMode::Expanded),
            "dropdown" => Some(PanelMode::Dropdown),
            "line" => Some(PanelMode::Line),
            "hidden" => Some(PanelMode::Hidden),
            _ => None,
        }
    }
}

/// Notifications of the checks in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FolderNotify {
    /// As each check sets it.
    #[default]
    Checks,
    /// None for any check of the folder.
    Off,
    /// One notification per folder: a newer one replaces the previous (same tag), naming the check.
    Bundled,
}

impl FolderNotify {
    pub fn as_str(self) -> &'static str {
        match self {
            FolderNotify::Checks => "checks",
            FolderNotify::Off => "off",
            FolderNotify::Bundled => "bundled",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match trim_blank(text).to_lowercase().as_str() {
            "checks" => Some(FolderNotify::Checks),
            "off" | "no" => Some(FolderNotify::Off),
            "bundled" => Some(FolderNotify::Bundled),
            _ => None,
        }
    }
}

/// A folder of checks (ADR 0058 addendum 2026-12-19): one level, no subfolders. A check names its folder by id.
#[allow(clippy::struct_excessive_bools)] // independent display switches of the folder line
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: String,
    pub name: String,
    /// Never `Always` (see [`ShowFrom::Always`]).
    pub show_from: ShowFrom,
    pub panel: PanelMode,
    /// The folder line shows the counts per level.
    pub counts: bool,
    /// The folder line shows the combined history (worst result per run).
    pub history: bool,
    /// The folder icon takes the worst level's color.
    pub color: bool,
    pub notify: FolderNotify,
}

impl Folder {
    pub fn new(id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            show_from: ShowFrom::default(),
            panel: PanelMode::Dropdown,
            counts: true,
            history: true,
            color: true,
            notify: FolderNotify::Checks,
        }
    }

    pub fn problem(&self) -> Option<String> {
        let name = trim_blank(&self.name);
        if name.is_empty() {
            return Some("A folder needs a name".into());
        }
        if name.chars().count() > 60 || has_control_characters(name) {
            return Some(format!(
                "Folder {name}: the name is too long or contains control characters"
            ));
        }
        if self.id.is_empty() || has_control_characters(&self.id) || self.id.len() > 64 || self.id.contains(' ') {
            return Some(format!("Folder {name}: invalid id"));
        }
        if self.show_from == ShowFrom::Always {
            return Some(format!(
                "Folder {name}: “always show” of a folder is never, notice, warning, failure or blocker"
            ));
        }
        None
    }
}

/// Login of a check (ADR 0070): the login of API / MCP modules – one reader, check and writer – without the kinds
/// that need someone in a browser (`oauth-code`, `oauth-device`, `oidc`, MCP `oauth`): a check runs in the background.
/// Secret values (key, token, password, client secret, certificate passphrase) never live here – only in the secret
/// store (account [`secret_account`]); the client certificate / CA choice is a device setting (`monitorChecks`).
pub use crate::connections::{HttpAuth, HttpLogin};

/// The login needs a saved value (key, token, password, client secret).
pub fn needs_secret(login: &HttpLogin) -> bool {
    !matches!(login.auth, HttpAuth::None | HttpAuth::Negotiate)
}

/// A login a check may use: every module kind without a browser login.
pub fn login_offered(auth: HttpAuth) -> bool {
    !auth.needs_browser()
}

/// The spelling of builds before ADR 0070 (none, bearer, basic with user, oauth client credentials) – a file that
/// uses only these stays `version: 1`, so an export still opens in older builds.
fn old_spelling(a: &HttpLogin) -> bool {
    let plain = a.key_in.is_none()
        && a.key_name.is_none()
        && a.authorization_url.is_none()
        && a.device_url.is_none()
        && a.discovery_url.is_none()
        && a.region.is_none()
        && a.service.is_none()
        && !a.client_cert;
    let nothing_else = a.user.is_none() && a.token_url.is_none() && a.client_id.is_none() && a.scopes.is_empty();
    plain
        && match a.auth {
            HttpAuth::None | HttpAuth::Bearer => nothing_else,
            HttpAuth::Basic => {
                a.user.is_some() && a.token_url.is_none() && a.client_id.is_none() && a.scopes.is_empty()
            }
            HttpAuth::OauthClient => a.user.is_none() && a.token_url.is_some() && a.client_id.is_some(),
            _ => false,
        }
}

/// The version a file is written with: 3 with folders or an own "always show", else 1 while every check uses the
/// old login spelling, else 2 – an export without the newer parts still opens in older builds.
pub fn file_version(file: &MonitorFile) -> i64 {
    if !file.folders.is_empty() || file.checks.iter().any(|c| c.folder.is_some() || c.show_from.is_some()) {
        VERSION
    } else if file.checks.iter().all(|c| old_spelling(&c.auth)) {
        1
    } else {
        2
    }
}

/// Secret store account of a check's token / password / client secret.
pub fn secret_account(check_id: &str) -> String {
    format!("monitor {check_id}")
}

/// The connection module a check needs: its tunnel must be connected, its local port fills `{port}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// Stable connection id (connections.yaml `id`) – survives renames.
    pub connection: String,
    /// Module name (the forward's label, e.g. `grafana`, `mysql`).
    pub module: String,
    /// `<connection>+<module>` at save time – shown while the dependency is broken, used to rebind on import.
    pub label: String,
}

/// An HTTP status condition: one code (`404`) or a range (`5xx`, `400-499`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusRange {
    pub from: u16,
    pub to: u16,
}

impl StatusRange {
    pub fn parse(text: &str) -> Option<Self> {
        let t = trim_blank(text).to_lowercase();
        let code = |s: &str| s.parse::<u16>().ok().filter(|c| (100..=599).contains(c));
        if let Some(first) = t.strip_suffix("xx")
            && first.len() == 1
        {
            let d = code(&format!("{first}00"))?;
            return Some(Self { from: d, to: d + 99 });
        }
        if let Some((a, b)) = t.split_once('-') {
            let (from, to) = (code(trim_blank(a))?, code(trim_blank(b))?);
            return (from <= to).then_some(Self { from, to });
        }
        code(&t).map(|c| Self { from: c, to: c })
    }

    pub fn contains(self, status: u16) -> bool {
        (self.from..=self.to).contains(&status)
    }

    pub fn text(self) -> String {
        if self.from == self.to {
            self.from.to_string()
        } else if self.from.is_multiple_of(100) && self.to == self.from + 99 {
            format!("{}xx", self.from / 100)
        } else {
            format!("{}-{}", self.from, self.to)
        }
    }
}

/// When a rule matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    /// No HTTP answer: DNS, refused, timeout, TLS error.
    Unreachable,
    /// One of the words occurs in the visible text (case-insensitive).
    TextContains(Vec<String>),
    /// One of the words does not occur.
    TextMissing(Vec<String>),
    Status(Vec<StatusRange>),
    SlowerThan(u32),
    /// The final URL (after redirects) is another page – a login or maintenance page answering 200.
    Redirected,
    /// The TLS certificate expires in fewer than N days.
    CertExpires(u32),
    /// The visible text differs from the previous check.
    Changed,
}

impl Condition {
    pub fn key(&self) -> &'static str {
        match self {
            Condition::Unreachable => "unreachable",
            Condition::TextContains(_) => "text-contains",
            Condition::TextMissing(_) => "text-missing",
            Condition::Status(_) => "status",
            Condition::SlowerThan(_) => "slower-than",
            Condition::Redirected => "redirected",
            Condition::CertExpires(_) => "cert-expires",
            Condition::Changed => "changed",
        }
    }

    /// The condition's value as one text (`degraded, maintenance`, `5xx, 404`, `2000`) – empty for those without.
    pub fn value_text(&self) -> String {
        match self {
            Condition::TextContains(words) | Condition::TextMissing(words) => words.join(", "),
            Condition::Status(ranges) => ranges.iter().map(|r| r.text()).collect::<Vec<_>>().join(", "),
            Condition::SlowerThan(ms) => ms.to_string(),
            Condition::CertExpires(days) => days.to_string(),
            Condition::Unreachable | Condition::Redirected | Condition::Changed => String::new(),
        }
    }

    /// Builds a condition from the editor's key and value text (words / codes separated by commas).
    pub fn from_parts(key: &str, value: &str) -> Result<Self, String> {
        let words = || -> Result<Vec<String>, String> {
            let list: Vec<String> = value
                .split(',')
                .map(|w| trim_blank(w).to_owned())
                .filter(|w| !w.is_empty())
                .collect();
            if list.is_empty() {
                Err("Enter at least one word".into())
            } else {
                Ok(list)
            }
        };
        let number = |min: u32, max: u32, what: &str| -> Result<u32, String> {
            trim_blank(value)
                .parse::<u32>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| format!("{what}: a number from {min} to {max}"))
        };
        Ok(match key {
            "unreachable" => Condition::Unreachable,
            "text-contains" => Condition::TextContains(words()?),
            "text-missing" => Condition::TextMissing(words()?),
            "status" => {
                let ranges: Option<Vec<StatusRange>> = value
                    .split(',')
                    .map(trim_blank)
                    .filter(|w| !w.is_empty())
                    .map(StatusRange::parse)
                    .collect();
                match ranges {
                    Some(r) if !r.is_empty() => Condition::Status(r),
                    _ => return Err("HTTP status: codes like 404, 5xx or 400-499".into()),
                }
            }
            "slower-than" => Condition::SlowerThan(number(1, 120_000, "Slower than (ms)")?),
            "redirected" => Condition::Redirected,
            "cert-expires" => Condition::CertExpires(number(1, 365, "Certificate expires in (days)")?),
            "changed" => Condition::Changed,
            other => return Err(format!("Unknown condition “{other}”")),
        })
    }

    /// "Text contains “degraded”", "HTTP status 5xx" – the general description.
    pub fn describe(&self) -> String {
        let quoted = |w: &[String]| w.iter().map(|x| format!("“{x}”")).collect::<Vec<_>>().join(" or ");
        match self {
            Condition::Unreachable => "Unreachable".into(),
            Condition::TextContains(w) => format!("Text contains {}", quoted(w)),
            Condition::TextMissing(w) => format!("Text misses {}", quoted(w)),
            Condition::Status(_) => format!("HTTP status {}", self.value_text()),
            Condition::SlowerThan(ms) => format!("Slower than {ms} ms"),
            Condition::Redirected => "Redirected to another page".into(),
            Condition::CertExpires(d) => format!("Certificate expires in less than {d} days"),
            Condition::Changed => "Page changed".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// Never `Ok` – a rule raises a level.
    pub level: Level,
    pub condition: Condition,
}

/// Notifications of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notify {
    pub enabled: bool,
    /// Lowest level that notifies.
    pub from: Level,
    /// Checks in a row before a new level counts (1–10; OK counts at once).
    pub after: u32,
    /// Notify when it is OK again.
    pub recovery: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Self {
            enabled: true,
            from: Level::Failure,
            after: 2,
            recovery: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// Stable id (UUID) – the secret account and the state key.
    pub id: String,
    pub name: String,
    pub url: String,
    pub dependency: Option<Dependency>,
    /// Seconds between checks.
    pub interval: u32,
    /// Seconds for one request.
    pub timeout: u32,
    /// `false` = paused by the user (also every imported check).
    pub active: bool,
    pub auth: HttpLogin,
    pub rules: Vec<Rule>,
    pub notify: Notify,
    pub mcp: McpAccess,
    /// The folder's id – `None` = no folder.
    pub folder: Option<String>,
    /// Its own "always show" – `None` = the folder's.
    pub show_from: Option<ShowFrom>,
}

impl Check {
    /// A new check: unreachable → blocker (the default the editor starts with).
    pub fn new(id: &str, name: &str, url: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            url: url.to_owned(),
            dependency: None,
            interval: 60,
            timeout: 10,
            active: true,
            auth: HttpLogin::default(),
            rules: vec![Rule {
                level: Level::Blocker,
                condition: Condition::Unreachable,
            }],
            notify: Notify::default(),
            mcp: McpAccess::Off,
            folder: None,
            show_from: None,
        }
    }

    /// Why the check cannot be saved or loaded (untrusted input – rejected, never repaired).
    pub fn problem(&self) -> Option<String> {
        let name = trim_blank(&self.name);
        let title = if name.is_empty() { "A check" } else { name };
        let bad = |v: &str| has_control_characters(v);
        if name.is_empty() {
            return Some("A check needs a name".into());
        }
        if name.chars().count() > 100 || bad(name) {
            return Some(format!("{title}: the name is too long or contains control characters"));
        }
        if self.id.is_empty() || bad(&self.id) || self.id.len() > 64 || self.id.contains(' ') {
            return Some(format!("{title}: invalid id"));
        }
        if let Some(p) = url_problem(&self.url) {
            return Some(format!("{title}: {p}"));
        }
        if self.url.contains(PORT_PLACEHOLDER) && self.dependency.is_none() {
            return Some(format!(
                "{title}: {PORT_PLACEHOLDER} needs a module the check depends on"
            ));
        }
        if let Some(d) = &self.dependency
            && [&d.connection, &d.module, &d.label]
                .iter()
                .any(|v| v.is_empty() || bad(v) || v.contains(' '))
        {
            return Some(format!("{title}: invalid dependency"));
        }
        if !(MIN_INTERVAL..=MAX_INTERVAL).contains(&self.interval) {
            return Some(format!(
                "{title}: the interval must be {MIN_INTERVAL} s to {} h",
                MAX_INTERVAL / 3600
            ));
        }
        if self.timeout == 0 || self.timeout > MAX_TIMEOUT || self.timeout >= self.interval {
            return Some(format!(
                "{title}: the timeout must be 1–{MAX_TIMEOUT} s and shorter than the interval"
            ));
        }
        let a = &self.auth;
        if a.auth.needs_browser() {
            return Some(format!(
                "{title}: login {} needs someone in a browser – a check runs in the background (use oauth-client)",
                a.auth.as_str()
            ));
        }
        if let Some((field, _)) = a.values().into_iter().find(|(_, v)| v.is_some_and(bad)) {
            return Some(format!("{title}: the login's {field} contains control characters"));
        }
        if a.user.as_deref().is_some_and(|u| u.contains(':')) {
            return Some(format!("{title}: the user name contains “:”"));
        }
        if let Some(p) = crate::connections::login_problem(a) {
            return Some(format!("{title}: {p}"));
        }
        for rule in &self.rules {
            if rule.level == Level::Ok {
                return Some(format!(
                    "{title}: a rule must raise notice, warning, failure or blocker"
                ));
            }
            let values: Vec<&String> = match &rule.condition {
                Condition::TextContains(w) | Condition::TextMissing(w) => w.iter().collect(),
                _ => Vec::new(),
            };
            if values.iter().any(|v| v.is_empty() || bad(v) || v.chars().count() > 200)
                || matches!(&rule.condition, Condition::TextContains(w) | Condition::TextMissing(w) if w.is_empty())
            {
                return Some(format!("{title}: a rule has an empty or invalid word"));
            }
            if let Condition::Status(r) = &rule.condition
                && r.is_empty()
            {
                return Some(format!("{title}: a status rule needs a code"));
            }
        }
        if !(1..=10).contains(&self.notify.after) {
            return Some(format!("{title}: “after” must be 1–10 checks"));
        }
        if self
            .folder
            .as_deref()
            .is_some_and(|f| f.is_empty() || bad(f) || f.contains(' '))
        {
            return Some(format!("{title}: invalid folder"));
        }
        None
    }

    /// Hosts this check calls (the review shows them before an import).
    pub fn hosts(&self) -> Vec<String> {
        let mut out = vec![host_of(&self.url)];
        // the client secret goes to the token URL
        if let Some(token_url) = &self.auth.token_url {
            out.push(host_of(token_url));
        }
        out.retain(|h| !h.is_empty());
        out.dedup();
        out
    }

    /// The definition without the device choices (paused, MCP, folder) – what an import compares.
    fn definition(&self) -> Self {
        Self {
            active: true,
            mcp: McpAccess::Off,
            folder: None,
            ..self.clone()
        }
    }

    /// The "always show" that applies: its own, else its folder's, else never (no folder is never collapsed).
    pub fn shown_from(&self, folder: Option<&Folder>) -> ShowFrom {
        self.show_from
            .or(folder.map(|f| f.show_from))
            .unwrap_or(ShowFrom::Never)
    }
}

/// http(s) only, no blanks or control characters, a host.
pub fn url_problem(url: &str) -> Option<String> {
    let u = url.trim();
    if u != url || u.is_empty() {
        return Some("the URL is empty or has blanks around it".into());
    }
    if has_control_characters(u) || u.contains(' ') {
        return Some("the URL contains blanks or control characters".into());
    }
    let rest = u
        .strip_prefix("https://")
        .or_else(|| u.strip_prefix("http://"))
        .filter(|r| !r.is_empty());
    let Some(rest) = rest else {
        return Some("only http:// and https:// URLs are checked".into());
    };
    if host_of(u).is_empty() || rest.starts_with('/') || host_part(rest).contains('@') {
        return Some("the URL has no host (or a user name in it)".into());
    }
    None
}

fn host_part(rest: &str) -> &str {
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

/// The host of an http(s) URL (without port, user, brackets kept for IPv6) – lower case.
pub fn host_of(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or_default();
    let authority = host_part(rest);
    let authority = authority.rsplit('@').next().unwrap_or_default();
    let host = if authority.starts_with('[') {
        authority.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default().to_owned()
    };
    host.to_lowercase()
}

/// The URL a run calls: `{port}` replaced by the module's local port.
pub fn resolved_url(url: &str, port: Option<u16>) -> String {
    match port {
        Some(p) => url.replace(PORT_PLACEHOLDER, &p.to_string()),
        None => url.to_owned(),
    }
}

/// The checks of `monitors.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MonitorFile {
    /// In their display order.
    pub folders: Vec<Folder>,
    pub checks: Vec<Check>,
}

impl MonitorFile {
    pub fn problem(&self) -> Option<String> {
        for (i, f) in self.folders.iter().enumerate() {
            if let Some(p) = f.problem() {
                return Some(p);
            }
            if self.folders[..i].iter().any(|o| o.id == f.id) {
                return Some(format!("Folder {}: the id is used twice", f.name));
            }
            if self.folders[..i]
                .iter()
                .any(|o| o.name.to_lowercase() == f.name.to_lowercase())
            {
                return Some(format!("The folder name “{}” is used twice", f.name));
            }
        }
        for (i, c) in self.checks.iter().enumerate() {
            if let Some(folder) = &c.folder
                && self.folder(folder).is_none()
            {
                return Some(format!("{}: the folder “{folder}” does not exist", c.name));
            }
            if let Some(p) = c.problem() {
                return Some(p);
            }
            if self.checks[..i].iter().any(|o| o.id == c.id) {
                return Some(format!("{}: the id is used twice", c.name));
            }
            if self.checks[..i]
                .iter()
                .any(|o| o.name.to_lowercase() == c.name.to_lowercase())
            {
                return Some(format!("The name “{}” is used twice", c.name));
            }
        }
        None
    }

    pub fn find(&self, id: &str) -> Option<&Check> {
        self.checks.iter().find(|c| c.id == id)
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    /// The folder of a check (`None` = no folder).
    pub fn folder_of(&self, check: &Check) -> Option<&Folder> {
        check.folder.as_deref().and_then(|id| self.folder(id))
    }
}

// MARK: reader

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_string).map(|s| trim_blank(&s).to_owned())
}

fn words(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::List(items)) => items.iter().filter_map(Value::as_string).collect(),
        Some(Value::Scalar(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}

/// Reads `monitors.yaml` (or an export). `new_id` gives hand-written checks without an id one.
pub fn parse(source: &str, new_id: &mut dyn FnMut() -> String) -> Result<MonitorFile, String> {
    let root = yaml::parse(source).map_err(|e| e.to_string())?;
    if text(&root, "format").as_deref() != Some(FORMAT) {
        return Err(format!(
            "Not a MoleCP monitor file (the first line must be “format: {FORMAT}”)"
        ));
    }
    let version = root.get("version").and_then(Value::as_int).unwrap_or(0);
    if version < 1 {
        return Err("Monitor file: version is missing".into());
    }
    if version > VERSION {
        return Err(format!(
            "Monitor file version {version} is newer than this app understands ({VERSION}) – update MoleCP"
        ));
    }
    let mut folders = Vec::new();
    match root.get("folders") {
        None | Some(Value::Null) => {}
        Some(Value::List(items)) => {
            for item in items {
                folders.push(parse_folder(item, new_id)?);
            }
        }
        Some(_) => return Err("Monitor file: “folders” must be a list".into()),
    }
    let mut checks = Vec::new();
    match root.get("checks") {
        None | Some(Value::Null) => {}
        Some(Value::List(items)) => {
            for item in items {
                checks.push(parse_check(item, new_id)?);
            }
        }
        Some(_) => return Err("Monitor file: “checks” must be a list".into()),
    }
    let file = MonitorFile { folders, checks };
    match file.problem() {
        Some(p) => Err(p),
        None => Ok(file),
    }
}

fn number(v: &Value, key: &str, default: u32) -> Result<u32, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(x) => x
            .as_int()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| format!("“{key}” must be a number")),
    }
}

fn flag(v: &Value, key: &str, default: bool) -> Result<bool, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(x) => x.as_bool().ok_or_else(|| format!("“{key}” must be yes or no")),
    }
}

/// A login kind of a check: `oauth` (version 1) = OAuth client credentials; browser kinds are refused.
fn login_kind(kind: &str) -> Result<HttpAuth, String> {
    if kind == "oauth" {
        return Ok(HttpAuth::OauthClient);
    }
    match HttpAuth::parse(kind) {
        Some(a) if login_offered(a) => Ok(a),
        Some(a) => Err(format!(
            "login {} needs someone in a browser – a check runs in the background (use oauth-client)",
            a.as_str()
        )),
        None => Err(format!("unknown login “{kind}”")),
    }
}

fn parse_folder(item: &Value, new_id: &mut dyn FnMut() -> String) -> Result<Folder, String> {
    const KEYS: [&str; 8] = [
        "id",
        "name",
        "show-from",
        "panel",
        "counts",
        "history",
        "color",
        "notify",
    ];
    if !item.is_map() {
        return Err("Monitor file: every folder must be a map".into());
    }
    let name = text(item, "name").unwrap_or_default();
    let at = |e: String| format!("Folder {name}: {e}");
    if let Value::Map(m) = item
        && let Some(k) = m.keys().find(|k| !KEYS.contains(&k.as_str()))
    {
        return Err(at(format!("unknown key “{k}”")));
    }
    let mut folder = Folder::new(
        &text(item, "id").filter(|i| !i.is_empty()).unwrap_or_else(&mut *new_id),
        &name,
    );
    if let Some(v) = text(item, "show-from") {
        folder.show_from = ShowFrom::parse(&v).ok_or_else(|| at(format!("unknown “show-from” “{v}”")))?;
    }
    if let Some(v) = text(item, "panel") {
        folder.panel = PanelMode::parse(&v).ok_or_else(|| at(format!("unknown panel “{v}”")))?;
    }
    if let Some(v) = text(item, "notify") {
        folder.notify = FolderNotify::parse(&v).ok_or_else(|| at(format!("unknown notify “{v}”")))?;
    }
    folder.counts = flag(item, "counts", true).map_err(at)?;
    folder.history = flag(item, "history", true).map_err(at)?;
    folder.color = flag(item, "color", true).map_err(at)?;
    Ok(folder)
}

fn parse_check(item: &Value, new_id: &mut dyn FnMut() -> String) -> Result<Check, String> {
    const KEYS: [&str; 13] = [
        "id",
        "name",
        "url",
        "requires",
        "interval",
        "timeout",
        "active",
        "auth",
        "rules",
        "notify",
        "mcp",
        "folder",
        "show-from",
    ];
    const AUTH_KEYS: [&str; 11] = [
        "kind",
        "user",
        "token-url",
        "client-id",
        "scope",
        "scopes",
        "key-in",
        "key-name",
        "region",
        "service",
        "mtls",
    ];
    if !item.is_map() {
        return Err("Monitor file: every check must be a map".into());
    }
    let name = text(item, "name").unwrap_or_default();
    let at = |e: String| if name.is_empty() { e } else { format!("{name}: {e}") };
    if let Value::Map(m) = item
        && let Some(k) = m.keys().find(|k| !KEYS.contains(&k.as_str()))
    {
        return Err(at(format!(
            "unknown key “{k}” (secrets and headers are never part of a check)"
        )));
    }
    let id = text(item, "id").filter(|i| !i.is_empty()).unwrap_or_else(&mut *new_id);
    let dependency = match item.get("requires") {
        None | Some(Value::Null) => None,
        Some(r) => Some(Dependency {
            connection: text(r, "connection").unwrap_or_default(),
            module: text(r, "module").unwrap_or_default(),
            label: text(r, "label").unwrap_or_default(),
        }),
    };
    let auth = match item.get("auth") {
        None | Some(Value::Null) => HttpLogin::default(),
        Some(Value::Scalar(s)) => HttpLogin {
            auth: login_kind(trim_blank(s)).map_err(at)?,
            ..HttpLogin::default()
        },
        Some(a @ Value::Map(m)) => {
            if let Some(k) = m.keys().find(|k| !AUTH_KEYS.contains(&k.as_str())) {
                return Err(at(format!(
                    "unknown login key “{k}” – secrets are never part of a check"
                )));
            }
            // the kind is read here (`oauth` of version 1 = client credentials), the other keys like a module's
            let mut login = crate::connections::http_login_keyed(a, "", false).map_err(at)?;
            login.auth = login_kind(text(a, "kind").as_deref().unwrap_or("none")).map_err(at)?;
            if login.scopes.is_empty()
                && let Some(scope) = text(a, "scope")
            {
                login.scopes = scope.split_whitespace().map(str::to_owned).collect();
            }
            login
        }
        Some(_) => return Err(at("“auth” must be a login kind or a map with “kind”".into())),
    };
    let mut rules = Vec::new();
    if let Some(list) = item.get("rules").and_then(Value::as_list) {
        for r in list {
            let level = text(r, "level")
                .and_then(|l| Level::parse(&l))
                .ok_or_else(|| at("a rule needs a level: notice, warning, failure or blocker".into()))?;
            let key = text(r, "when").unwrap_or_default();
            let value = match r.get("value") {
                Some(Value::List(_)) => words(r.get("value")).join(","),
                Some(Value::Scalar(s)) => s.clone(),
                _ => String::new(),
            };
            let condition = if matches!(key.as_str(), "text-contains" | "text-missing") {
                // words may contain commas: a list is kept as it is
                let list = words(r.get("value"));
                if key == "text-contains" {
                    Condition::TextContains(list)
                } else {
                    Condition::TextMissing(list)
                }
            } else {
                Condition::from_parts(&key, &value).map_err(at)?
            };
            rules.push(Rule { level, condition });
        }
    }
    let notify = match item.get("notify") {
        None | Some(Value::Null) => Notify::default(),
        Some(n) => Notify {
            enabled: flag(n, "enabled", true).map_err(at)?,
            from: match text(n, "from") {
                None => Level::Failure,
                Some(l) => Level::parse(&l)
                    .filter(|l| *l != Level::Ok)
                    .ok_or_else(|| at(format!("unknown level “{l}”")))?,
            },
            after: number(n, "after", 2).map_err(at)?,
            recovery: flag(n, "recovery", true).map_err(at)?,
        },
    };
    let mcp = match text(item, "mcp") {
        None => McpAccess::Off,
        Some(m) => McpAccess::parse(&m).ok_or_else(|| at(format!("unknown MCP access “{m}”")))?,
    };
    let show_from = match text(item, "show-from") {
        None => None,
        Some(v) => Some(ShowFrom::parse(&v).ok_or_else(|| at(format!("unknown “show-from” “{v}”")))?),
    };
    Ok(Check {
        id,
        url: text(item, "url").unwrap_or_default(),
        dependency,
        interval: number(item, "interval", 60).map_err(at)?,
        timeout: number(item, "timeout", 10).map_err(at)?,
        active: flag(item, "active", true).map_err(at)?,
        auth,
        rules,
        notify,
        mcp,
        folder: text(item, "folder").filter(|f| !f.is_empty()),
        show_from,
        name,
    })
}

// MARK: writer

/// Quotes like `yaml::quote`, but keeps double quotes (`"status":"ok"` is a common keyword) by using single quotes.
fn q(value: &str) -> String {
    if value.contains('"') && !value.contains('\'') {
        format!("'{value}'")
    } else {
        yaml::quote(value)
    }
}

/// `monitors.yaml` as the app writes it (also an export).
pub fn render(file: &MonitorFile) -> String {
    let mut out = format!("format: {FORMAT}\nversion: {}\n", file_version(file));
    if !file.folders.is_empty() {
        out.push_str("folders:\n");
        for f in &file.folders {
            render_folder(&mut out, f);
        }
    }
    if file.checks.is_empty() {
        out.push_str("checks:\n");
        return out;
    }
    out.push_str("checks:\n");
    for c in &file.checks {
        render_check(&mut out, c);
    }
    out
}

fn render_folder(out: &mut String, f: &Folder) {
    let _ = writeln!(out, "  - id: {}", q(&f.id));
    let _ = writeln!(out, "    name: {}", q(&f.name));
    let _ = writeln!(out, "    show-from: {}", f.show_from.as_str());
    let _ = writeln!(out, "    panel: {}", f.panel.as_str());
    for (key, on) in [("counts", f.counts), ("history", f.history), ("color", f.color)] {
        if !on {
            let _ = writeln!(out, "    {key}: no");
        }
    }
    if f.notify != FolderNotify::Checks {
        let _ = writeln!(out, "    notify: {}", f.notify.as_str());
    }
}

/// A check's login: the version 1 spelling where it fits (see [`old_spelling`]), else the module keys under `kind`.
fn render_auth(out: &mut String, a: &HttpLogin) {
    if old_spelling(a) {
        match a.auth {
            HttpAuth::Bearer => out.push_str("    auth: bearer\n"),
            HttpAuth::Basic => {
                let _ = writeln!(
                    out,
                    "    auth:\n      kind: basic\n      user: {}",
                    q(a.user.as_deref().unwrap_or_default())
                );
            }
            HttpAuth::OauthClient => {
                let _ = writeln!(
                    out,
                    "    auth:\n      kind: oauth\n      token-url: {}\n      client-id: {}",
                    q(a.token_url.as_deref().unwrap_or_default()),
                    q(a.client_id.as_deref().unwrap_or_default())
                );
                if !a.scopes.is_empty() {
                    let _ = writeln!(out, "      scope: {}", q(&a.scopes.join(" ")));
                }
            }
            _ => {}
        }
        return;
    }
    let _ = writeln!(out, "    auth:\n      kind: {}", a.auth.as_str());
    crate::connections::render_login_keys(out, a, "      ");
}

fn render_check(out: &mut String, c: &Check) {
    let yes = |b: bool| if b { "yes" } else { "no" };
    let _ = writeln!(out, "  - id: {}", q(&c.id));
    let _ = writeln!(out, "    name: {}", q(&c.name));
    let _ = writeln!(out, "    url: {}", q(&c.url));
    if let Some(f) = &c.folder {
        let _ = writeln!(out, "    folder: {}", q(f));
    }
    if let Some(s) = c.show_from {
        let _ = writeln!(out, "    show-from: {}", s.as_str());
    }
    if let Some(d) = &c.dependency {
        let _ = writeln!(
            out,
            "    requires:\n      connection: {}\n      module: {}\n      label: {}",
            q(&d.connection),
            q(&d.module),
            q(&d.label)
        );
    }
    let _ = writeln!(out, "    interval: {}\n    timeout: {}", c.interval, c.timeout);
    if !c.active {
        out.push_str("    active: no\n");
    }
    render_auth(out, &c.auth);
    if !c.rules.is_empty() {
        out.push_str("    rules:\n");
        for r in &c.rules {
            let _ = writeln!(
                out,
                "      - level: {}\n        when: {}",
                r.level.as_str(),
                r.condition.key()
            );
            match &r.condition {
                Condition::TextContains(w) | Condition::TextMissing(w) => {
                    out.push_str("        value:\n");
                    for word in w {
                        let _ = writeln!(out, "          - {}", q(word));
                    }
                }
                Condition::Status(_) | Condition::SlowerThan(_) | Condition::CertExpires(_) => {
                    let _ = writeln!(out, "        value: {}", q(&r.condition.value_text()));
                }
                Condition::Unreachable | Condition::Redirected | Condition::Changed => {}
            }
        }
    }
    let n = &c.notify;
    let _ = writeln!(
        out,
        "    notify:\n      enabled: {}\n      from: {}\n      after: {}\n      recovery: {}",
        yes(n.enabled),
        n.from.as_str(),
        n.after,
        yes(n.recovery)
    );
    if c.mcp != McpAccess::Off {
        let _ = writeln!(out, "    mcp: {}", c.mcp.as_str());
    }
}

// MARK: evaluation

/// What one request returned (the runner fills it from curl).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Response {
    /// No HTTP answer: curl's error text.
    pub error: Option<String>,
    pub status: Option<u16>,
    /// URL after redirects.
    pub final_url: Option<String>,
    pub ms: u32,
    /// Visible text of the page ([`visible_text`]).
    pub text: String,
    /// Days until the earliest certificate of the chain expires (https only).
    pub cert_days: Option<i64>,
}

/// A check's result: level and what matched.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    pub level: Level,
    /// "Text contains “degraded”" – the rules that matched, highest level first.
    pub matched: Vec<String>,
    /// One per `matched`: the same hit without what changes from run to run (the response time of "slower than", the
    /// days of a certificate, the numbers in curl's error text) – the same `keys` are the same message
    /// ([`MessageLog`]).
    pub keys: Vec<String>,
}

/// Applies the rules. `previous_hash`: [`text_hash`] of the previous check's text (for "page changed").
/// An unreachable page without an "unreachable" rule is a failure – never OK.
pub fn evaluate(check: &Check, response: &Response, previous_hash: Option<&str>) -> Outcome {
    let mut hits: Vec<(Level, String, String)> = Vec::new();
    let text = flat_text(&response.text).to_lowercase();
    for rule in &check.rules {
        let hit = match &rule.condition {
            Condition::Unreachable => response.error.as_ref().map(|e| unreachable_hit(e)),
            _ if response.error.is_some() => None,
            Condition::TextContains(words) => words
                .iter()
                .find(|w| text.contains(&w.to_lowercase()))
                .map(|w| same(format!("Text contains “{w}”"))),
            Condition::TextMissing(words) => words
                .iter()
                .find(|w| !text.contains(&w.to_lowercase()))
                .map(|w| same(format!("Text misses “{w}”"))),
            Condition::Status(ranges) => response
                .status
                .filter(|s| ranges.iter().any(|r| r.contains(*s)))
                .map(|s| same(format!("HTTP status {s}"))),
            Condition::SlowerThan(ms) => (response.ms > *ms).then(|| {
                (
                    format!("Slower than {ms} ms ({} ms)", response.ms),
                    format!("Slower than {ms} ms"),
                )
            }),
            Condition::Redirected => response
                .final_url
                .as_deref()
                .filter(|f| !same_page(f, &check.url))
                .map(|f| same(format!("Redirected to {f}"))),
            Condition::CertExpires(days) => response.cert_days.filter(|d| *d < i64::from(*days)).map(|d| {
                (
                    format!("Certificate expires in {d} days"),
                    format!("Certificate expires in less than {days} days"),
                )
            }),
            Condition::Changed => previous_hash
                .filter(|h| *h != page_hash(&response.text))
                .map(|_| same("Page changed".to_owned())),
        };
        if let Some((text, key)) = hit {
            hits.push((rule.level, text, key));
        }
    }
    if let Some(e) = &response.error
        && !check.rules.iter().any(|r| r.condition == Condition::Unreachable)
    {
        let (text, key) = unreachable_hit(e);
        hits.push((Level::Failure, text, key));
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0));
    Outcome {
        level: hits.first().map_or(Level::Ok, |h| h.0),
        keys: hits.iter().map(|h| h.2.clone()).collect(),
        matched: hits.into_iter().map(|h| h.1).collect(),
    }
}

/// A hit whose text is its own message key.
fn same(text: String) -> (String, String) {
    (text.clone(), text)
}

/// "Unreachable – <curl's error>"; the key without the numbers in it – curl names the milliseconds it waited
/// ("Failed to connect … after 3 ms"), which would make every timeout a message of its own.
fn unreachable_hit(error: &str) -> (String, String) {
    let mut key = String::from("Unreachable – ");
    let mut digits = false;
    for ch in error.chars() {
        if ch.is_ascii_digit() {
            if !digits {
                key.push('#');
            }
            digits = true;
        } else {
            key.push(ch);
            digits = false;
        }
    }
    (format!("Unreachable – {error}"), key)
}

// MARK: messages

/// Messages kept per check (ADR 0058 addendum 2026-12-18) – the least recently seen goes first, OK ones before the
/// others.
pub const MAX_MESSAGES: usize = 10;
/// Runs of the same message in a row kept per message (first / last time and the count stay exact).
pub const MAX_STRETCHES: usize = 20;
/// Page texts of all checks together, in bytes: above it the least recently seen messages lose their text (the line
/// stays). Memory only – messages are never written to disk.
pub const PAGE_BUDGET: usize = 16 * 1024 * 1024;

/// One distinct result of a check: the same level and the same hits ([`Outcome::keys`]) count up instead of being
/// kept again (user, 2026-12-18: "click through a server's messages, but don't keep the same message twice").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Stable within the check's log – the UI asks for a message's page text by it.
    pub seq: u64,
    pub level: Level,
    keys: Vec<String>,
    /// The hits of its last time (with the values of that run).
    pub matched: Vec<String>,
    pub count: u32,
    /// Unix times of its first and last time.
    pub first: i64,
    pub last: i64,
    /// Runs of this message in a row (`from`, `to`), oldest first.
    pub stretches: Vec<(i64, i64)>,
    /// HTTP status of its last time (`None`: no answer).
    pub status: Option<u16>,
    /// Fastest and slowest answer in ms.
    pub ms: Option<(u32, u32)>,
    /// Visible text of its last time (`None`: no answer, or dropped by the page budget – see `page_dropped`).
    pub page: Option<String>,
    pub page_dropped: bool,
}

/// The messages of one check, in memory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageLog {
    messages: Vec<Message>,
    next_seq: u64,
    /// The message of the last result: a repeat extends its last stretch, its page is never dropped.
    current: Option<u64>,
}

impl MessageLog {
    /// Records one result. `page`: the visible text (`None` without an answer). Returns the message's `seq`.
    pub fn record(
        &mut self,
        at: i64,
        outcome: &Outcome,
        status: Option<u16>,
        ms: Option<u32>,
        page: Option<String>,
    ) -> u64 {
        let in_a_row = self.current;
        let found = self
            .messages
            .iter_mut()
            .find(|m| m.level == outcome.level && m.keys == outcome.keys);
        let seq = if let Some(m) = found {
            m.count = m.count.saturating_add(1);
            m.last = at;
            m.matched.clone_from(&outcome.matched);
            m.status = status;
            m.ms = match (m.ms, ms) {
                (Some((lo, hi)), Some(v)) => Some((lo.min(v), hi.max(v))),
                (old, None) => old,
                (None, Some(v)) => Some((v, v)),
            };
            m.page = page;
            m.page_dropped = false;
            if let Some(last) = m.stretches.last_mut()
                && in_a_row == Some(m.seq)
            {
                last.1 = at;
            } else {
                m.stretches.push((at, at));
                if m.stretches.len() > MAX_STRETCHES {
                    m.stretches.remove(0);
                }
            }
            m.seq
        } else {
            let seq = self.next_seq;
            self.next_seq += 1;
            self.messages.push(Message {
                seq,
                level: outcome.level,
                keys: outcome.keys.clone(),
                matched: outcome.matched.clone(),
                count: 1,
                first: at,
                last: at,
                stretches: vec![(at, at)],
                status,
                ms: ms.map(|v| (v, v)),
                page,
                page_dropped: false,
            });
            seq
        };
        self.current = Some(seq);
        while self.messages.len() > MAX_MESSAGES {
            let oldest = self
                .messages
                .iter()
                .enumerate()
                .filter(|(_, m)| m.seq != seq)
                .min_by_key(|(_, m)| (m.level != Level::Ok, m.last, m.seq))
                .map(|(i, _)| i);
            match oldest {
                Some(i) => {
                    self.messages.remove(i);
                }
                None => break,
            }
        }
        seq
    }

    /// Newest (last seen) first.
    pub fn messages(&self) -> Vec<&Message> {
        let mut out: Vec<&Message> = self.messages.iter().collect();
        out.sort_by(|a, b| b.last.cmp(&a.last).then(b.seq.cmp(&a.seq)));
        out
    }

    pub fn get(&self, seq: u64) -> Option<&Message> {
        self.messages.iter().find(|m| m.seq == seq)
    }

    /// The message of the last result.
    pub fn current(&self) -> Option<&Message> {
        self.current.and_then(|seq| self.get(seq))
    }

    /// Bytes of the page texts kept.
    pub fn page_bytes(&self) -> usize {
        self.messages
            .iter()
            .filter_map(|m| m.page.as_ref())
            .map(String::len)
            .sum()
    }
}

/// Keeps the page texts of all checks within `budget` bytes: the least recently seen messages lose their text first.
/// The page of every check's last result stays (Show Messages opens on it, `monitor_page` hands it to AI assistants)
/// – so a budget smaller than those pages together is exceeded by them alone.
pub fn trim_pages<'a>(logs: impl IntoIterator<Item = &'a mut MessageLog>, budget: usize) {
    let mut logs: Vec<&mut MessageLog> = logs.into_iter().collect();
    let mut total: usize = logs.iter().map(|l| l.page_bytes()).sum();
    if total <= budget {
        return;
    }
    let mut candidates: Vec<(i64, usize, u64)> = Vec::new();
    for (i, log) in logs.iter().enumerate() {
        for m in &log.messages {
            if m.page.is_some() && Some(m.seq) != log.current {
                candidates.push((m.last, i, m.seq));
            }
        }
    }
    candidates.sort_unstable();
    for (_, i, seq) in candidates {
        if total <= budget {
            break;
        }
        if let Some(m) = logs[i].messages.iter_mut().find(|m| m.seq == seq)
            && let Some(page) = m.page.take()
        {
            total -= page.len();
            m.page_dropped = true;
        }
    }
}

/// The same page: equal after dropping the fragment and one trailing slash (`{port}` URLs compare by path).
fn same_page(final_url: &str, configured: &str) -> bool {
    let norm = |u: &str| {
        let u = u.split('#').next().unwrap_or_default();
        let (scheme_host, path) = match u.find("://").map(|i| i + 3) {
            Some(i) => match u[i..].find('/') {
                Some(j) => (&u[..i + j], &u[i + j..]),
                None => (u, "/"),
            },
            None => (u, "/"),
        };
        let path = if path.len() > 1 {
            path.trim_end_matches('/')
        } else {
            path
        };
        (scheme_host.to_lowercase(), path.to_owned())
    };
    let (a_host, a_path) = norm(final_url);
    let (b_host, b_path) = norm(configured);
    a_path == b_path && (a_host == b_host || configured.contains(PORT_PLACEHOLDER))
}

/// [`text_hash`] of a page's [`flat_text`] – what "page changed" compares with the previous check.
pub fn page_hash(text: &str) -> String {
    text_hash(&flat_text(text))
}

/// FNV-1a of the text – "page changed" compares it with the previous check.
pub fn text_hash(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The text a reader sees: without `<script>`, `<style>`, comments and tags, entities decoded. Line breaks follow the
/// page's structure – a block element (`<p>`, `<div>`, `<br>`, `<li>`, `<tr>`, headings, …) starts a new line, the
/// source's own line breaks inside a paragraph do not; spaces collapse within a line, empty lines are dropped (user,
/// 2026-12-09: the page text was one endless line). Plain text and JSON (no markup) keep their lines and indentation,
/// only trailing spaces and runs of empty lines go. Rules and "page changed" read [`flat_text`] – one line, as before.
pub fn visible_text(body: &str) -> String {
    let lower = body.to_lowercase();
    let markup = ["<html", "<!doctype", "<body", "<div", "<p>", "<p ", "</"]
        .iter()
        .any(|m| lower.contains(m));
    if markup {
        let decoded = decode_entities(&strip_markup(body, &lower));
        decoded
            .split('\n')
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        let mut out: Vec<&str> = Vec::new();
        for line in body.lines().map(str::trim_end) {
            if !(line.is_empty() && out.last().is_none_or(|l| l.is_empty())) {
                out.push(line);
            }
        }
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
        out.join("\n")
    }
}

/// [`visible_text`] as one line (whitespace collapsed) – what the text rules and "page changed" compare, so a line
/// break never decides whether a phrase matches.
pub fn flat_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Elements that start a new line in [`visible_text`]; every other tag separates words only.
const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "thead",
    "tfoot",
    "title",
    "tr",
    "ul",
];

/// `true` for `<p …>`, `</div>`, `<br/>` and the other [`BLOCK_TAGS`]; `rest` starts at the `<`.
fn is_block_tag(rest: &str) -> bool {
    let name: String = rest[1..]
        .trim_start_matches('/')
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    BLOCK_TAGS.contains(&name.as_str())
}

fn strip_markup(body: &str, lower: &str) -> String {
    let mut out = String::with_capacity(body.len() / 2);
    let mut i = 0;
    let bytes = body.as_bytes();
    while i < body.len() {
        if bytes[i] == b'<' {
            let rest = &lower[i..];
            let skip_to =
                |end: &str, from: usize| rest[from..].find(end).map_or(body.len(), |p| i + from + p + end.len());
            i = if rest.starts_with("<!--") {
                skip_to("-->", 4)
            } else if rest.starts_with("<script") {
                skip_to("</script>", 7)
            } else if rest.starts_with("<style") {
                skip_to("</style>", 6)
            } else if rest.starts_with("<noscript") {
                skip_to("</noscript>", 9)
            } else {
                // a tag: block elements start a line, the others separate words
                out.push(if is_block_tag(rest) { '\n' } else { ' ' });
                skip_to(">", 1)
            };
        } else {
            // the source's own line breaks are layout of the HTML file, not of the page
            let next = body[i..].find('<').map_or(body.len(), |p| i + p);
            out.extend(
                body[i..next]
                    .chars()
                    .map(|c| if c == '\n' || c == '\r' { ' ' } else { c }),
            );
            i = next;
        }
    }
    out
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let end = rest.find(';').filter(|e| *e <= 10);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                "nbsp" => Some(' '),
                _ if name.starts_with("#x") || name.starts_with("#X") => {
                    u32::from_str_radix(&name[2..], 16).ok().and_then(char::from_u32)
                }
                _ if name.starts_with('#') => name[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            c.map(|c| (c, e))
        });
        if let Some((c, e)) = decoded {
            out.push(c);
            rest = &rest[e + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The page renders with JavaScript: a big answer with (almost) no visible text.
pub fn looks_script_rendered(body_len: usize, text: &str) -> bool {
    body_len > 1000 && text.chars().count() < 40
}

// MARK: certificates

/// The certificate the check reports: the earliest expiry of the chain curl showed (`%{certs}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertInfo {
    /// Unix time.
    pub expires: i64,
    pub subject: String,
    pub issuer: String,
}

/// Reads curl's `%{certs}` output (OpenSSL: `Subject:…`, `Issuer:…`, `Expire date:Feb 22 23:53:08 2027 GMT` per
/// certificate). `None` when it has no dates (http, a TLS backend without certificate info).
pub fn parse_certs(text: &str) -> Option<CertInfo> {
    let mut best: Option<CertInfo> = None;
    let (mut subject, mut issuer) = (String::new(), String::new());
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(v) = line.strip_prefix("Subject:") {
            trim_blank(v).clone_into(&mut subject);
            issuer.clear();
        } else if let Some(v) = line.strip_prefix("Issuer:") {
            trim_blank(v).clone_into(&mut issuer);
        } else if let Some(v) = line.strip_prefix("Expire date:")
            && let Some(expires) = parse_cert_date(v)
            && best.as_ref().is_none_or(|b| expires < b.expires)
        {
            best = Some(CertInfo {
                expires,
                subject: subject.clone(),
                issuer: issuer.clone(),
            });
        }
    }
    best
}

/// `Feb 22 23:53:08 2027 GMT` (also `2027-02-22 23:53:08 GMT`) → unix time.
pub fn parse_cert_date(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let parts: Vec<&str> = text.split_whitespace().collect();
    let (year, month, day, time) = if let Some(first) = parts.first()
        && first.len() == 10
        && first.as_bytes().get(4) == Some(&b'-')
    {
        let ymd: Vec<&str> = first.split('-').collect();
        (
            ymd.first()?.parse::<i64>().ok()?,
            ymd.get(1)?.parse::<i64>().ok()?,
            ymd.get(2)?.parse::<i64>().ok()?,
            *parts.get(1)?,
        )
    } else {
        let month = MONTHS
            .iter()
            .position(|m| parts.first().is_some_and(|p| p.to_lowercase().starts_with(m)))?;
        (
            parts.get(3)?.parse::<i64>().ok()?,
            i64::try_from(month).ok()? + 1,
            parts.get(1)?.parse::<i64>().ok()?,
            *parts.get(2)?,
        )
    };
    let hms: Vec<i64> = time.split(':').map(|p| p.parse::<i64>().ok()).collect::<Option<_>>()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hms.len() != 3 {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hms[0] * 3600 + hms[1] * 60 + hms[2])
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DD` of a unix time (UTC) – certificate dates in the UI and for MCP.
pub fn date_text(unix: i64) -> String {
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

// MARK: curl write-out

/// The marker that starts the write-out on stderr – everything before it is curl's own error text.
pub const WRITE_OUT_MARKER: &str = "\nMOLECP-MONITOR-END\n";
/// curl's `--write-out` (on stderr): status, final URL, time, then the certificate chain.
pub const WRITE_OUT: &str = "%{stderr}\nMOLECP-MONITOR-END\n%{http_code}\n%{url_effective}\n%{time_total}\n%{certs}";

/// curl's stderr split into its error text and the write-out values.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WriteOut {
    pub error: String,
    pub status: Option<u16>,
    pub final_url: Option<String>,
    pub ms: u32,
    pub cert: Option<CertInfo>,
}

pub fn parse_write_out(stderr: &str) -> WriteOut {
    // Windows' curl writes stderr in text mode: every `\n` of the write-out arrives as `\r\n` (seen 2026-12-13 on
    // the Windows CI runner – the marker was never found, every check read "No HTTP answer")
    let stderr = stderr.replace("\r\n", "\n");
    let stderr = stderr.as_str();
    let (error, values) = match stderr.rfind(WRITE_OUT_MARKER) {
        Some(p) => (&stderr[..p], &stderr[p + WRITE_OUT_MARKER.len()..]),
        None => (stderr, ""),
    };
    let mut lines = values.splitn(4, '\n');
    let status = lines
        .next()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|s| *s > 0);
    let final_url = lines.next().map(str::trim).filter(|u| !u.is_empty()).map(str::to_owned);
    let seconds: f64 = lines.next().and_then(|s| s.trim().parse().ok()).unwrap_or(0.0);
    let cert = lines.next().and_then(parse_certs);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = (seconds * 1000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32;
    WriteOut {
        error: trim_blank(error).trim_start_matches("curl: ").to_owned(),
        status,
        final_url,
        ms,
        cert,
    }
}

// MARK: export / import

/// An export of the chosen checks: device choices (MCP access) are not part of it; secrets never are (the model has
/// none).
pub fn export(file: &MonitorFile, ids: &[String]) -> String {
    let checks = file
        .checks
        .iter()
        .filter(|c| ids.contains(&c.id))
        .map(|c| Check {
            mcp: McpAccess::Off,
            active: true,
            ..c.clone()
        })
        .collect::<Vec<_>>();
    // the folders of the chosen checks travel with them, in their order
    let folders = file
        .folders
        .iter()
        .filter(|f| checks.iter().any(|c| c.folder.as_deref() == Some(f.id.as_str())))
        .cloned()
        .collect();
    render(&MonitorFile { folders, checks })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    New,
    Changed,
    Same,
}

impl Change {
    pub fn as_str(self) -> &'static str {
        match self {
            Change::New => "new",
            Change::Changed => "changed",
            Change::Same => "same",
        }
    }
}

/// One check of an import, as the review shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewItem {
    pub id: String,
    pub name: String,
    pub change: Change,
    /// Hosts the check will call once it is switched on.
    pub hosts: Vec<String>,
    /// The login needs a value after the import ("Login missing" until entered).
    pub needs_login: bool,
    /// The folder a new check goes into (the file's folder name); a changed check stays where it is here.
    pub folder: Option<String>,
}

/// Compares an imported file with the current checks (by id, then by name).
pub fn review(current: &MonitorFile, incoming: &MonitorFile) -> Vec<ReviewItem> {
    incoming
        .checks
        .iter()
        .map(|c| {
            let existing = current.find(&c.id).or_else(|| {
                current
                    .checks
                    .iter()
                    .find(|o| o.name.to_lowercase() == c.name.to_lowercase())
            });
            let change = match existing {
                None => Change::New,
                Some(e)
                    if e.definition()
                        == Check {
                            id: e.id.clone(),
                            ..c.definition()
                        } =>
                {
                    Change::Same
                }
                Some(_) => Change::Changed,
            };
            ReviewItem {
                id: c.id.clone(),
                name: c.name.clone(),
                change,
                hosts: c.hosts(),
                needs_login: needs_secret(&c.auth) || c.auth.client_cert,
                folder: incoming.folder_of(c).map(|f| f.name.clone()),
            }
        })
        .collect()
}

/// Takes the chosen checks of an import. New checks start **paused** with MCP off; a changed check keeps its MCP
/// choice and its folder here and is paused when it would call another host. A new check goes into the local folder
/// with the file folder's id or name – the folder is added when there is none. `rebind` resolves a dependency whose connection id is unknown
/// here (by its label) – `None` leaves it broken.
pub fn merge(
    current: &MonitorFile,
    incoming: &MonitorFile,
    chosen: &[String],
    rebind: &dyn Fn(&Dependency) -> Option<Dependency>,
) -> MonitorFile {
    let mut out = current.clone();
    for c in incoming.checks.iter().filter(|c| chosen.contains(&c.id)) {
        let mut take = c.clone();
        if let Some(d) = &take.dependency
            && let Some(bound) = rebind(d)
        {
            take.dependency = Some(bound);
        }
        let index = out.checks.iter().position(|o| o.id == c.id).or_else(|| {
            out.checks
                .iter()
                .position(|o| o.name.to_lowercase() == c.name.to_lowercase())
        });
        if let Some(i) = index {
            let old = &out.checks[i];
            take.id.clone_from(&old.id);
            take.mcp = old.mcp;
            take.active = old.active && old.hosts() == take.hosts();
            take.folder.clone_from(&old.folder);
            out.checks[i] = take;
        } else {
            take.active = false;
            take.mcp = McpAccess::Off;
            take.folder = incoming.folder_of(c).map(|f| {
                let here = out.folder(&f.id).or_else(|| {
                    out.folders
                        .iter()
                        .find(|o| o.name.to_lowercase() == f.name.to_lowercase())
                });
                if let Some(h) = here {
                    h.id.clone()
                } else {
                    out.folders.push(f.clone());
                    f.id.clone()
                }
            });
            out.checks.push(take);
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("GEN-{n}")
        }
    }

    const SAMPLE: &str = r#"format: molecp-monitors
version: 1
checks:
  - id: A1
    name: Billing status
    url: "http://127.0.0.1:{port}/status"
    requires:
      connection: 91B2
      module: grafana
      label: shop-prod+grafana
    interval: 60
    timeout: 10
    auth:
      kind: basic
      user: monitor
    rules:
      - level: blocker
        when: unreachable
      - level: failure
        when: text-contains
        value:
          - degraded
          - '"status":"down"'
      - level: warning
        when: status
        value: 5xx, 404
      - level: notice
        when: cert-expires
        value: 14
    notify:
      enabled: yes
      from: failure
      after: 2
      recovery: yes
    mcp: content
"#;

    #[test]
    fn round_trip() {
        let file = parse(SAMPLE, &mut ids()).unwrap();
        let text = render(&file);
        assert_eq!(parse(&text, &mut ids()).unwrap(), file);
        assert_eq!(render(&parse(&text, &mut ids()).unwrap()), text);
        let c = &file.checks[0];
        assert_eq!(
            c.rules[1].condition,
            Condition::TextContains(vec!["degraded".into(), "\"status\":\"down\"".into()])
        );
        assert_eq!(c.auth.auth, HttpAuth::Basic);
        assert_eq!(c.auth.user.as_deref(), Some("monitor"));
        assert_eq!(c.mcp, McpAccess::Content);
        assert_eq!(
            render(&MonitorFile::default()),
            "format: molecp-monitors\nversion: 1\nchecks:\n"
        );
        assert!(
            parse("format: molecp-monitors\nversion: 1\nchecks:\n", &mut ids())
                .unwrap()
                .checks
                .is_empty()
        );
    }

    #[test]
    fn untrusted_files() {
        let bad = |extra: &str| parse(&SAMPLE.replace("    mcp: content\n", extra), &mut ids()).is_err();
        assert!(bad("    headers: x\n"));
        assert!(bad("    url2: x\n"));
        assert!(
            parse(
                &SAMPLE.replace("      user: monitor\n", "      user: monitor\n      password: x\n"),
                &mut ids()
            )
            .is_err()
        );
        assert!(parse(&SAMPLE.replace("http://127.0.0.1", "file://127.0.0.1"), &mut ids()).is_err());
        assert!(parse(&SAMPLE.replace("interval: 60", "interval: 5"), &mut ids()).is_err());
        assert!(parse(&SAMPLE.replace("version: 1", "version: 4"), &mut ids()).is_err());
        // a background check has nobody to log in in a browser (ADR 0070)
        assert!(parse(&SAMPLE.replace("kind: basic", "kind: oauth-code"), &mut ids()).is_err());
        assert!(parse(&SAMPLE.replace("kind: basic", "kind: oauth-device"), &mut ids()).is_err());
        let no_dep = SAMPLE.replace(
            "    requires:\n      connection: 91B2\n      module: grafana\n      label: shop-prod+grafana\n",
            "",
        );
        assert!(parse(&no_dep, &mut ids()).is_err(), "{{port}} without a dependency");
    }

    /// ADR 0070: the module logins; version 1 files read and write unchanged, a new kind makes the file version 2.
    #[test]
    fn module_logins_and_versions() {
        let old = SAMPLE.replace(
            "    auth:\n      kind: basic\n      user: monitor\n",
            "    auth:\n      kind: oauth\n      token-url: https://auth.example.com/token\n      client-id: shop\n      scope: read status\n",
        );
        let file = parse(&old, &mut ids()).unwrap();
        let a = &file.checks[0].auth;
        assert_eq!((a.auth, a.scopes.len()), (HttpAuth::OauthClient, 2));
        let text = render(&file);
        assert!(
            text.starts_with("format: molecp-monitors\nversion: 1\n") && text.contains("      scope: read status\n")
        );
        assert_eq!(parse(&text, &mut ids()).unwrap(), file);
        let new = SAMPLE.replace("version: 1", "version: 2").replace(
            "    auth:\n      kind: basic\n      user: monitor\n",
            "    auth:\n      kind: api-key\n      key-in: query\n      key-name: apikey\n      mtls: yes\n",
        );
        let file = parse(&new, &mut ids()).unwrap();
        let a = &file.checks[0].auth;
        assert_eq!(
            (a.auth, a.key_name.as_deref(), a.client_cert),
            (HttpAuth::ApiKey, Some("apikey"), true)
        );
        let text = render(&file);
        assert!(text.contains("version: 2\n") && text.contains("      kind: api-key\n      key-in: query\n"));
        assert_eq!(parse(&text, &mut ids()).unwrap(), file);
        assert!(review(&MonitorFile::default(), &file).iter().all(|r| r.needs_login));
        // an api-key without its name is refused like a module's
        assert!(parse(&new.replace("      key-name: apikey\n", ""), &mut ids()).is_err());
    }

    fn response(text: &str) -> Response {
        Response {
            status: Some(200),
            final_url: Some("http://127.0.0.1:48300/status".into()),
            ms: 100,
            text: text.into(),
            ..Response::default()
        }
    }

    #[test]
    fn rules_pick_the_highest_level() {
        let file = parse(SAMPLE, &mut ids()).unwrap();
        let c = &file.checks[0];
        assert_eq!(evaluate(c, &response("All fine"), None).level, Level::Ok);
        let o = evaluate(c, &response("Billing: DEGRADED"), None);
        assert_eq!(
            (o.level, o.matched[0].as_str()),
            (Level::Failure, "Text contains “degraded”")
        );
        let mut r = response("x");
        r.status = Some(503);
        r.cert_days = Some(3);
        let o = evaluate(c, &r, None);
        assert_eq!((o.level, o.matched.len()), (Level::Warning, 2));
        let down = Response {
            error: Some("Connection refused".into()),
            ..Response::default()
        };
        assert_eq!(evaluate(c, &down, None).level, Level::Blocker);
        let mut plain = c.clone();
        plain.rules.clear();
        assert_eq!(
            evaluate(&plain, &down, None).level,
            Level::Failure,
            "unreachable is never OK"
        );
        plain.rules.push(Rule {
            level: Level::Warning,
            condition: Condition::Redirected,
        });
        let mut moved = response("x");
        moved.final_url = Some("http://127.0.0.1:48300/login".into());
        assert_eq!(evaluate(&plain, &moved, None).level, Level::Warning);
        assert_eq!(evaluate(&plain, &response("x"), None).level, Level::Ok);
        plain.rules = vec![Rule {
            level: Level::Notice,
            condition: Condition::Changed,
        }];
        let h = text_hash("old");
        assert_eq!(evaluate(&plain, &response("new"), Some(&h)).level, Level::Notice);
        assert_eq!(evaluate(&plain, &response("old"), Some(&h)).level, Level::Ok);
    }

    #[test]
    fn html_text() {
        let html = "<!DOCTYPE html><html><head><style>p{}</style><script>var error=1</script></head>\
            <body><!-- error --><p>Billing&nbsp;is <b>degraded</b> &amp; slow</p><div>&#8364;5</div></body></html>";
        assert_eq!(visible_text(html), "Billing is degraded & slow\n€5");
        assert_eq!(visible_text("{\"status\": \"ok\"}"), "{\"status\": \"ok\"}");
        // the page's structure gives the lines, the source's line breaks inside a paragraph do not
        let page = "<html><body><h1>Status</h1>\n<p>All systems\n   operational</p><ul><li>API: up</li>\
            <li>Billing: <b>degraded</b></li></ul>Line<br>break<br/><table><tr><td>a</td><td>b</td></tr></table></body></html>";
        assert_eq!(
            visible_text(page),
            "Status\nAll systems operational\nAPI: up\nBilling: degraded\nLine\nbreak\na b"
        );
        // plain text keeps its lines and indentation; runs of empty lines become one
        assert_eq!(visible_text("{\n  \"a\": 1  \n\n\n\n}\n\n"), "{\n  \"a\": 1\n\n}");
        // rules read the flat text: a phrase across a line break still matches
        assert_eq!(flat_text("Billing:\ndegraded  now"), "Billing: degraded now");
        assert_eq!(page_hash("a\nb"), page_hash("a b"));
        assert!(looks_script_rendered(5000, "Loading"));
    }

    #[test]
    fn certificates_and_write_out() {
        assert_eq!(
            date_text(parse_cert_date("Feb 22 23:53:08 2027 GMT").unwrap()),
            "2027-02-22"
        );
        assert_eq!(
            parse_cert_date("2026-12-17 00:00:00 GMT").map(date_text).as_deref(),
            Some("2026-12-17")
        );
        let stderr = "curl: (60) nothing\nMOLECP-MONITOR-END\n200\nhttps://a.example.com/\n0.142\n\
            Subject:CN = a.example.com\nIssuer:CN = CA 3\nExpire date:Feb 22 23:53:08 2027 GMT\n\
            Subject:CN = CA 3\nIssuer:CN = Root\nExpire date:May 27 19:49:44 2035 GMT\n";
        let w = parse_write_out(stderr);
        assert_eq!((w.status, w.ms, w.error.as_str()), (Some(200), 142, "(60) nothing"));
        let cert = w.cert.unwrap();
        assert_eq!(
            (cert.subject.as_str(), cert.issuer.as_str()),
            ("CN = a.example.com", "CN = CA 3")
        );
        let failed = parse_write_out("curl: (7) Failed to connect\nMOLECP-MONITOR-END\n000\nhttp://x/\n0.001\n");
        assert_eq!((failed.status, failed.cert), (None, None));
        let windows = parse_write_out("\r\nMOLECP-MONITOR-END\r\n200\r\nhttp://127.0.0.1:8080/status\r\n0.042380\r\n");
        assert_eq!(
            (
                windows.status,
                windows.final_url.as_deref(),
                windows.ms,
                windows.error.as_str()
            ),
            (Some(200), Some("http://127.0.0.1:8080/status"), 42, "")
        );
    }

    #[test]
    fn status_ranges() {
        assert_eq!(StatusRange::parse("5xx"), Some(StatusRange { from: 500, to: 599 }));
        assert_eq!(
            StatusRange::parse("400-499").map(StatusRange::text).as_deref(),
            Some("4xx")
        );
        assert_eq!(StatusRange::parse("404").map(StatusRange::text).as_deref(), Some("404"));
        assert!(StatusRange::parse("9xx").is_none() && StatusRange::parse("abc").is_none());
    }

    #[test]
    fn import_starts_paused() {
        let mine = parse(SAMPLE, &mut ids()).unwrap();
        let mut theirs = mine.clone();
        theirs.checks[0].interval = 120;
        let mut extra = Check::new("B2", "Docs", "https://docs.example.com/");
        extra.mcp = McpAccess::Content;
        theirs.checks.push(extra);
        let r = review(&mine, &theirs);
        assert_eq!((r[0].change, r[1].change), (Change::Changed, Change::New));
        assert!(r[0].needs_login && r[1].hosts == ["docs.example.com"]);
        let merged = merge(&mine, &theirs, &["A1".into(), "B2".into()], &|_| None);
        assert_eq!(merged.checks[0].interval, 120);
        assert!(
            merged.checks[0].active && merged.checks[0].mcp == McpAccess::Content,
            "same host: kept"
        );
        assert!(
            !merged.checks[1].active && merged.checks[1].mcp == McpAccess::Off,
            "new: paused, no MCP"
        );
        let exported = export(&merged, &["A1".into()]);
        assert!(!exported.contains("mcp:") && !exported.contains("Docs"));
        assert_eq!(review(&mine, &mine)[0].change, Change::Same);
    }

    fn hit(level: Level, text: &str) -> Outcome {
        Outcome {
            level,
            matched: vec![text.into()],
            keys: vec![text.into()],
        }
    }

    #[test]
    fn message_keys_ignore_measured_values() {
        let file = parse(SAMPLE, &mut ids()).unwrap();
        let mut c = file.checks[0].clone();
        c.rules = vec![
            Rule {
                level: Level::Warning,
                condition: Condition::SlowerThan(2000),
            },
            Rule {
                level: Level::Notice,
                condition: Condition::CertExpires(14),
            },
        ];
        let mut slow = response("x");
        slow.ms = 3480;
        slow.cert_days = Some(9);
        let o = evaluate(&c, &slow, None);
        assert_eq!(
            o.matched,
            ["Slower than 2000 ms (3480 ms)", "Certificate expires in 9 days"]
        );
        assert_eq!(
            o.keys,
            ["Slower than 2000 ms", "Certificate expires in less than 14 days"]
        );
        let down = |e: &str| Response {
            error: Some(e.into()),
            ..Response::default()
        };
        let a = evaluate(&c, &down("Failed to connect to a port 443 after 3 ms"), None);
        let b = evaluate(&c, &down("Failed to connect to a port 443 after 1250 ms"), None);
        assert_eq!(a.keys, b.keys);
        assert_eq!(a.keys, ["Unreachable – Failed to connect to a port # after # ms"]);
        assert_ne!(a.matched, b.matched);
    }

    #[test]
    fn same_messages_count_up() {
        let mut log = MessageLog::default();
        let ok = hit(Level::Ok, "x");
        let ok = Outcome {
            matched: Vec::new(),
            keys: Vec::new(),
            ..ok
        };
        let down = hit(Level::Failure, "Text contains “maintenance”");
        let a = log.record(10, &ok, Some(200), Some(120), Some("fine".into()));
        log.record(20, &ok, Some(200), Some(310), Some("fine".into()));
        let b = log.record(30, &down, Some(503), Some(200), Some("maintenance".into()));
        log.record(40, &down, Some(503), Some(240), Some("maintenance 2".into()));
        assert_eq!(log.record(50, &ok, Some(200), Some(100), Some("fine again".into())), a);
        let list = log.messages();
        assert_eq!(list.len(), 2, "one entry per distinct message");
        assert_eq!((list[0].seq, list[0].count, list[0].ms), (a, 3, Some((100, 310))));
        assert_eq!(
            list[0].stretches,
            [(10, 20), (50, 50)],
            "a repeat in a row extends its stretch"
        );
        assert_eq!((list[0].first, list[0].last), (10, 50));
        let m = log.get(b).unwrap();
        assert_eq!(
            (m.count, m.stretches.as_slice(), m.page.as_deref()),
            (2, &[(30, 40)][..], Some("maintenance 2"))
        );
        assert_eq!(log.current().map(|m| m.seq), Some(a));
    }

    #[test]
    fn messages_stay_within_their_limits() {
        let mut log = MessageLog::default();
        let ok = Outcome::default();
        log.record(0, &ok, Some(200), Some(1), Some("ok".into()));
        for i in 0..12 {
            log.record(
                i64::from(i) + 1,
                &hit(Level::Warning, &format!("Text contains “w{i}”")),
                None,
                None,
                None,
            );
        }
        let list = log.messages();
        assert_eq!(list.len(), MAX_MESSAGES);
        assert!(list.iter().all(|m| m.level == Level::Warning), "OK goes first");
        assert_eq!(list.last().map(|m| m.last), Some(3), "then the least recently seen");
        let mut stretched = MessageLog::default();
        for i in 0..50 {
            let level = if i % 2 == 0 { Level::Ok } else { Level::Failure };
            stretched.record(
                i,
                &Outcome {
                    level,
                    ..Outcome::default()
                },
                None,
                None,
                None,
            );
        }
        assert!(
            stretched
                .messages()
                .iter()
                .all(|m| m.stretches.len() == MAX_STRETCHES && m.count == 25)
        );

        let mut first = MessageLog::default();
        let mut second = MessageLog::default();
        let page = |n: usize| Some("x".repeat(n));
        first.record(1, &hit(Level::Failure, "old"), None, None, page(400));
        first.record(5, &ok, None, None, page(400));
        second.record(2, &hit(Level::Warning, "older"), None, None, page(400));
        second.record(3, &ok, None, None, page(400));
        trim_pages([&mut first, &mut second], 900);
        let kept = |l: &MessageLog| l.messages().iter().map(|m| m.page.is_some()).collect::<Vec<_>>();
        assert_eq!((kept(&first), kept(&second)), (vec![true, false], vec![true, false]));
        assert!(first.messages()[1].page_dropped);
        trim_pages([&mut first, &mut second], 0);
        assert_eq!(
            first.page_bytes() + second.page_bytes(),
            800,
            "the last result's page always stays"
        );
    }
}

//! Remaining PIN retries of the security key: `fido2-token -L` and
//! `-I <device>`, both read-only (no PIN, no touch). Opening the device while ssh uses it can disturb a login, so a
//! check only runs while no login is in progress (blocker text otherwise).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use molecp_engine::mounts::MountStatus;
use molecp_engine::sessions::SessionStatus;
use molecp_engine::tunnels::TunnelStatus;
use molecp_engine::uploads::UploadStatus;
use serde::Serialize;

use crate::core::AppCore;

pub const MAX_RETRIES: u32 = 8;
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub name: String,
    pub retries: Option<u32>,
}

/// Last result (kept for the app run).
#[derive(Debug, Clone, Default)]
pub struct PinState {
    pub checking: bool,
    pub devices: Option<Vec<Device>>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinRetries {
    pub checking: bool,
    pub devices: Option<Vec<Device>>,
    pub max: u32,
    pub error: Option<String>,
    pub blocker: Option<String>,
}

impl PinState {
    pub fn view(&self, blocker: Option<String>) -> PinRetries {
        PinRetries {
            checking: self.checking,
            devices: self.devices.clone(),
            max: MAX_RETRIES,
            error: self.error.clone(),
            blocker,
        }
    }
}

pub fn tool() -> Option<PathBuf> {
    [
        "/opt/homebrew/bin/fido2-token",
        "/usr/local/bin/fido2-token",
        "/usr/bin/fido2-token",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
}

fn install_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "comes with Homebrew openssh: brew install openssh"
    } else {
        "install the fido2-tools package"
    }
}

/// A login (or anything else that may use the key) is running: touch notice, tunnel/terminal/mount/upload in
/// progress, or a login test of Settings → Connections.
pub fn login_in_progress(core: &AppCore, tests_running: bool) -> bool {
    if tests_running || core.auth.current_touch().is_some() {
        return true;
    }
    let snapshot = core.engine.snapshot();
    snapshot.servers.iter().any(|s| {
        matches!(s.tunnel, TunnelStatus::Connecting { .. } | TunnelStatus::Queued)
            || matches!(
                s.mount,
                Some(MountStatus::Mounting { .. } | MountStatus::Unmounting { .. })
            )
            || matches!(s.upload, Some(UploadStatus::Uploading { .. }))
    }) || snapshot
        .sessions
        .iter()
        .any(|s| matches!(s.status, SessionStatus::Connecting { .. }))
}

/// Why a check is not possible right now (None = possible).
pub fn blocker(core: &AppCore, tests_running: bool) -> Option<String> {
    if tool().is_none() {
        return Some(format!("fido2-token not found ({})", install_hint()));
    }
    if !core.engine.security_key_present() {
        return Some("no security key plugged in".to_owned());
    }
    if login_in_progress(core, tests_running) {
        return Some("a login is in progress – check again when it is done".to_owned());
    }
    None
}

/// `fido2-token -L` line → (device, name). macOS: `ioreg://4294977673: vendor=0x1050, product=0x0407 (Yubico …)`,
/// Linux: `/dev/hidraw5: vendor=…`. Anything else (or a device with odd characters) is skipped.
pub fn parse_device(line: &str) -> Option<(String, String)> {
    let (device, rest) = line.split_once(": ")?;
    let plausible = (device.starts_with("ioreg://") || device.starts_with("/dev/"))
        && !device.chars().any(|c| c.is_whitespace() || c.is_control());
    if !plausible {
        return None;
    }
    let name = rest
        .find('(')
        .map(|i| rest[i + 1..].trim_end().trim_end_matches(')').to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| device.to_owned());
    Some((device.to_owned(), name))
}

/// `pin retries: 8` in `fido2-token -I` output.
pub fn parse_retries(info: &str) -> Option<u32> {
    let index = info.find("pin retries: ")?;
    let digits: String = info[index + "pin retries: ".len()..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Runs a short tool with an argument array and a timeout; stdout or None.
fn run(tool: &Path, args: &[&str]) -> Option<String> {
    let mut child = molecp_platform::command::command(tool)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    reader.join().ok()
}

/// The check itself (blocking, call off the main thread after `blocker` said yes).
pub fn check(tool: &Path) -> PinState {
    let Some(list) = run(tool, &["-L"]) else {
        return PinState {
            error: Some("fido2-token did not answer".to_owned()),
            ..PinState::default()
        };
    };
    let devices: Vec<Device> = list
        .lines()
        .filter_map(parse_device)
        .map(|(device, name)| Device {
            name,
            retries: run(tool, &["-I", &device]).as_deref().and_then(parse_retries),
        })
        .collect();
    PinState {
        checking: false,
        error: devices.is_empty().then(|| "no FIDO device found".to_owned()),
        devices: Some(devices),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_fido2_token_output() {
        assert_eq!(
            parse_device("ioreg://4294977673: vendor=0x1050, product=0x0407 (Yubico YubiKey OTP+FIDO+CCID)"),
            Some(("ioreg://4294977673".into(), "Yubico YubiKey OTP+FIDO+CCID".into()))
        );
        assert_eq!(
            parse_device("/dev/hidraw5: vendor=0x1050, product=0x0407 (Yubico YubiKey)")
                .unwrap()
                .0,
            "/dev/hidraw5"
        );
        assert_eq!(
            parse_device("ioreg://1: vendor=0x1, product=0x2").unwrap().1,
            "ioreg://1"
        );
        assert_eq!(parse_device("-x: vendor"), None);
        assert_eq!(parse_device("ioreg://1 -x: vendor"), None);
        assert_eq!(parse_retries("proto: 0x02\npin retries: 5\nuv retries: 3\n"), Some(5));
        assert_eq!(parse_retries("nothing"), None);
    }
}

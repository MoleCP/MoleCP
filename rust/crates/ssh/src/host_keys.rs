//! Host keys pinned in connections.yaml (`hostkey:`) and `known_hosts` entries that bypass them (ADR 0018, ADR 0023).
//!
//! No `ssh-keygen -F` / `-R` runs on the files: the lookup and removal work on the file's
//! TEXT (including hashed names – HMAC-SHA1 like ssh), so reading and writing the files (through symlinks, keeping a
//! `.old` backup like `ssh-keygen -R`) is the engine's job.

use crate::sha1::hmac_sha1;
use crate::ssh_output::lines;
use crate::text::{decode_base64, encode_base64, split_nonempty};
use molecp_core::models::ServerEntry;
use molecp_core::text::trim_blank;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};

/// SHA256 fingerprint ("SHA256:…", as `ssh-keygen -lf` prints it) of a pinned value: a fingerprint or a public key
/// line ("ssh-ed25519 AAAA… \[comment\]", also with a leading host name as printed by `ssh-keyscan`).
///
/// The key type is the FIRST space-separated token starting with `ssh-`, `ecdsa-` or `sk-` – a
/// leading host name that itself starts with `ssh-` (e.g. `ssh-gw.example ssh-ed25519 AAAA…`) therefore yields `None`.
pub fn fingerprint(value: &str) -> Option<String> {
    let text = trim_blank(value);
    if let Some(rest) = text.strip_prefix("SHA256:") {
        let fp = rest.trim_matches('=');
        return if fp.is_empty() || fp.contains(' ') {
            None
        } else {
            Some(format!("SHA256:{fp}"))
        };
    }
    let parts: Vec<&str> = split_nonempty(text, ' ').collect();
    let index = parts
        .iter()
        .position(|p| p.starts_with("ssh-") || p.starts_with("ecdsa-") || p.starts_with("sk-"))?;
    let blob = decode_base64(parts.get(index + 1)?)?;
    let hash = encode_base64(&Sha256::digest(&blob));
    Some(format!("SHA256:{}", hash.trim_matches('=')))
}

/// ssh: "The authenticity of host '\[name\]:port (\[ip\]:port)' can't be established." → "name".
pub fn host_in_prompt(prompt: &str) -> Option<String> {
    let start = prompt.find("host '")? + "host '".len();
    let rest = &prompt[start..];
    let mut host = &rest[..rest.find('\'')?];
    if let Some(paren) = host.find(" (") {
        host = &host[..paren];
    }
    if let Some(inner) = host.strip_prefix('[')
        && let Some(close) = inner.find(']')
    {
        host = &inner[..close]; // "[name]:port"
    }
    if host.is_empty() { None } else { Some(host.to_owned()) }
}

/// First "SHA256:…" in a text (host key prompt, or `debug1: Server host key: ssh-ed25519 SHA256:…`).
/// (Takes letters, digits, `+` and `/` – ssh prints base64 only.)
pub fn first_fingerprint(text: &str) -> Option<String> {
    let start = text.find("SHA256:")? + "SHA256:".len();
    let fp: String = text[start..]
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '+' || *c == '/')
        .collect();
    if fp.is_empty() {
        None
    } else {
        Some(format!("SHA256:{fp}"))
    }
}

/// Result of checking ssh's "unknown host key" prompt against the pins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// The key pinned in connections.yaml – answer "yes" without a dialog.
    Match,
    /// Another key – refuse ("no") with a critical warning (possible man-in-the-middle).
    Mismatch { expected: Vec<String> },
    /// No pin for this host – the usual Accept/Reject dialog.
    Unpinned,
}

/// Lowercased hostname → fingerprints of all servers and own SFTP hosts (hosts without valid pins are left out).
pub fn pin_map(servers: &[ServerEntry]) -> HashMap<String, BTreeSet<String>> {
    let mut map: HashMap<String, BTreeSet<String>> = HashMap::new();
    for server in servers {
        map.entry(server.host.to_lowercase())
            .or_default()
            .extend(server.host_keys.iter().filter_map(|k| fingerprint(k)));
        if server.sftp.is_some() {
            map.entry(server.sftp_host_name().to_lowercase())
                .or_default()
                .extend(server.sftp_host_keys().iter().filter_map(|k| fingerprint(k)));
        }
    }
    map.retain(|_, fps| !fps.is_empty());
    map
}

/// Host keys pinned in connections.yaml (`hostkey:`), checked when ssh asks whether to trust an unknown host key:
/// a matching key is accepted without a dialog, a different one is refused with a warning (possible
/// man-in-the-middle). Hosts without a pinned key get the usual Accept/Reject dialog.
#[derive(Debug, Clone, Default)]
pub struct HostKeyPins {
    pins: HashMap<String, BTreeSet<String>>,
    /// Pins of the drafts during "Test login" (not saved yet)
    test_pins: HashMap<String, BTreeSet<String>>,
}

impl HostKeyPins {
    pub fn new(servers: &[ServerEntry]) -> Self {
        Self {
            pins: pin_map(servers),
            test_pins: HashMap::new(),
        }
    }

    pub fn update(&mut self, servers: &[ServerEntry]) {
        self.pins = pin_map(servers);
    }

    /// Extra pins while a test login runs; None ends it.
    pub fn set_testing(&mut self, servers: Option<&[ServerEntry]>) {
        self.test_pins = servers.map(pin_map).unwrap_or_default();
    }

    /// ssh: "The authenticity of host '\[name\]:port (\[ip\]:port)' can't be established.
    ///       ED25519 key fingerprint is SHA256:…"
    pub fn check(&self, prompt: &str) -> Check {
        let (Some(host), Some(fingerprint)) = (host_in_prompt(prompt), first_fingerprint(prompt)) else {
            return Check::Unpinned;
        };
        let key = host.to_lowercase();
        let expected: BTreeSet<String> = match (self.pins.get(&key), self.test_pins.get(&key)) {
            (None, None) => return Check::Unpinned,
            (pins, test) => pins.into_iter().chain(test).flatten().cloned().collect(),
        };
        if expected.contains(&fingerprint) {
            Check::Match
        } else {
            Check::Mismatch {
                expected: expected.into_iter().collect(),
            }
        }
    }
}

// MARK: known_hosts

/// A `known_hosts` entry of a pinned host that matches none of its pins: ssh trusts a key that is already in
/// `~/.ssh/known_hosts` without asking – the pin check in the askpass prompt never runs then. Such an entry (accepted
/// before the pin existed, or stale after a key change) therefore bypasses the pin: shown as a warning with
/// "Remove from `known_hosts`".
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Conflict {
    pub server_id: String,
    pub sftp: bool,
    /// Name as in `known_hosts`: "host" (port 22) or "\[host\]:port"
    pub name: String,
    /// Fingerprints of the `known_hosts` keys for that name
    pub known: Vec<String>,
}

/// The files ssh reads by default below `~/.ssh` (the app's own config sets no `UserKnownHostsFile`).
pub const KNOWN_HOSTS_FILES: [&str; 2] = ["known_hosts", "known_hosts2"];

/// Lookup name: "host" for port 22 / no port, "\[host\]:port" otherwise (lowercased).
pub fn known_hosts_name(host: &str, port: Option<i64>) -> String {
    match port {
        Some(port) if port != 22 => format!("[{}]:{port}", host.to_lowercase()),
        _ => host.to_lowercase(),
    }
}

/// Fingerprints in `ssh-keygen -F` output (also hashed names); comments and marker lines (@cert-authority,
/// @revoked) don't count.
pub fn fingerprints_in_lookup(text: &str) -> Vec<String> {
    lines(text)
        .into_iter()
        .filter(|l| !l.starts_with('#') && !l.starts_with('@'))
        .filter_map(fingerprint)
        .collect()
}

/// `known_hosts` has keys for a pinned host, but none of them is pinned.
pub fn is_conflict(known: &[String], pinned: &BTreeSet<String>) -> bool {
    !known.is_empty() && !pinned.is_empty() && !known.iter().any(|k| pinned.contains(k))
}

/// One parsed `known_hosts` line (`hostkeys_foreach` in OpenSSH): None for blank lines and comments.
struct Entry<'a> {
    marker: bool,
    hosts: &'a str,
    /// Everything after the host field (key type, key, comment)
    rest: &'a str,
}

fn parse_line(line: &str) -> Option<Entry<'_>> {
    let mut text = line.trim_start_matches([' ', '\t']);
    if text.is_empty() || text.starts_with('#') {
        return None;
    }
    let marker = text.starts_with('@');
    if marker {
        let (word, rest) = text.split_once([' ', '\t'])?;
        if word != "@cert-authority" && word != "@revoked" {
            return None; // ssh: invalid marker – the line is skipped
        }
        text = rest.trim_start_matches([' ', '\t']);
    }
    let (hosts, rest) = text.split_once([' ', '\t']).unwrap_or((text, ""));
    Some(Entry {
        marker,
        hosts,
        rest: rest.trim_start_matches([' ', '\t']),
    })
}

/// `match_pattern` of OpenSSH: `*` any sequence, `?` one character.
fn match_pattern(text: &[char], pattern: &[char]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some(('*', rest)) => (0..=text.len()).any(|i| match_pattern(&text[i..], rest)),
        Some((p, rest)) => text
            .split_first()
            .is_some_and(|(t, text_rest)| (*p == '?' || p == t) && match_pattern(text_rest, rest)),
    }
}

/// `match_hostname`: comma-separated patterns, case-insensitive; a matching `!pattern` wins (= no match).
fn match_host_patterns(host: &str, patterns: &str) -> bool {
    let host: Vec<char> = host.to_lowercase().chars().collect();
    let mut positive = false;
    for pattern in patterns.split(',') {
        let (negated, pattern) = pattern.strip_prefix('!').map_or((false, pattern), |p| (true, p));
        let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
        if match_pattern(&host, &pattern) {
            if negated {
                return false;
            }
            positive = true;
        }
    }
    positive
}

/// "|1|salt|hash" with salt and hash in base64; hash = HMAC-SHA1(salt, name) – OpenSSH's `HashKnownHosts`.
pub fn hashed_host_name(name: &str, salt: &[u8; 20]) -> String {
    format!(
        "|1|{}|{}",
        encode_base64(salt),
        encode_base64(&hmac_sha1(salt, name.as_bytes()))
    )
}

/// `match_maybe_hashed`: a hashed field is compared by recomputing the HMAC with its salt.
fn host_field_matches(name: &str, hosts: &str) -> bool {
    if let Some(hashed) = hosts.strip_prefix("|1|") {
        let Some((salt, hash)) = hashed.split_once('|') else {
            return false;
        };
        let (Some(salt), Some(hash)) = (decode_base64(salt), decode_base64(hash)) else {
            return false;
        };
        return hash == hmac_sha1(&salt, name.as_bytes());
    }
    if hosts.starts_with('|') {
        return false; // unknown hash format: ssh skips the line
    }
    match_host_patterns(name, hosts)
}

/// The lines of a `known_hosts` text that `ssh-keygen -F <name>` prints (marker lines included, without its
/// "# Host … found" comments).
pub fn lookup<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    text.lines()
        .filter(|line| parse_line(line).is_some_and(|e| host_field_matches(name, e.hosts)))
        .collect()
}

/// Fingerprints of the keys `known_hosts` has for `name` (marker lines ignored) – `fingerprints(inLookup:)` of the
/// `ssh-keygen -F` output.
pub fn known_fingerprints(text: &str, name: &str) -> Vec<String> {
    fingerprints_in_lookup(&lookup(text, name).join("\n"))
}

/// `ssh-keygen -R <name>` on a text: the new file content without the name's entries (@cert-authority / @revoked
/// lines are kept, like ssh-keygen), None if there was nothing to remove (then the file must not be touched).
pub fn remove(text: &str, name: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut removed = false;
    for line in text.lines() {
        if parse_line(line).is_some_and(|e| !e.marker && host_field_matches(name, e.hosts)) {
            removed = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    removed.then_some(out)
}

/// `ssh-keygen -H` on a text: every plain name gets its own hashed line; comments, marker lines, wildcard/negated
/// patterns and already hashed names stay as they are. `salt` gives 20 random bytes per name.
pub fn hash_known_hosts(text: &str, mut salt: impl FnMut() -> [u8; 20]) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for line in text.lines() {
        match parse_line(line) {
            Some(e) if !e.marker && !e.hosts.starts_with('|') && !e.hosts.contains(['*', '?', '!']) => {
                for name in e.hosts.split(',') {
                    out.push_str(&hashed_host_name(name, &salt()));
                    out.push(' ');
                    out.push_str(e.rest);
                    out.push('\n');
                }
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// The ssh endpoints of a server with their pins: the server itself and – when it has an own host – the mount
/// endpoint (`sftp` = true).
fn endpoints(server: &ServerEntry) -> Vec<(bool, String, Option<i64>, Vec<String>)> {
    let mut list = vec![(false, server.host.clone(), server.port, server.host_keys.clone())];
    if server.sftp.as_ref().is_some_and(|s| s.host.is_some()) {
        list.push((
            true,
            server.sftp_host_name(),
            server.sftp_port(),
            server.sftp_host_keys(),
        ));
    }
    list
}

/// Which connection pinned the key of a host ssh asked about (`host` as [`host_in_prompt`] returns it – the name
/// without port, the key of the pins): the server id and whether the pin is the mount endpoint's. Leads from a refused
/// host key straight to the field that holds the pin. Only endpoints with a pin count; the first in file order wins.
pub fn pin_owner(servers: &[ServerEntry], host: &str) -> Option<(String, bool)> {
    servers.iter().find_map(|server| {
        endpoints(server).into_iter().find_map(|(sftp, name, _, keys)| {
            (keys.iter().any(|k| fingerprint(k).is_some()) && name.eq_ignore_ascii_case(host))
                .then(|| (server.id.clone(), sftp))
        })
    })
}

/// Pinned hosts whose `known_hosts` keys match none of their pins. `known(name)` returns the fingerprints of all
/// `known_hosts` files for a lookup name (e.g. [`known_fingerprints`] over each file's text); it is called once per
/// name and never for hosts without pins (no pins → no file lookup at all).
pub fn conflicts(servers: &[ServerEntry], mut known: impl FnMut(&str) -> Vec<String>) -> Vec<Conflict> {
    let mut result = Vec::new();
    let mut checked: HashMap<String, Vec<String>> = HashMap::new();
    for server in servers {
        for (sftp, host, port, keys) in endpoints(server) {
            let pinned: BTreeSet<String> = keys.iter().filter_map(|k| fingerprint(k)).collect();
            if pinned.is_empty() {
                continue;
            }
            let name = known_hosts_name(&host, port);
            let fps = checked.entry(name.clone()).or_insert_with(|| known(&name)).clone();
            if is_conflict(&fps, &pinned) {
                let known: Vec<String> = fps.into_iter().collect::<BTreeSet<_>>().into_iter().collect();
                result.push(Conflict {
                    server_id: server.id.clone(),
                    sftp,
                    name,
                    known,
                });
            }
        }
    }
    result
}

/// [`conflicts`] over the texts of the `known_hosts` files.
pub fn conflicts_in_texts(servers: &[ServerEntry], files: &[&str]) -> Vec<Conflict> {
    conflicts(servers, |name| {
        files.iter().flat_map(|text| known_fingerprints(text, name)).collect()
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const KEY: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIOZ1k0I3wNARgwB78SWkXbRPdkSquncHxQUAXZ4ojpih";

    #[test]
    fn hashed_names_like_ssh_keygen() {
        // produced by `/usr/bin/ssh-keygen -H` (OpenSSH, macOS) from "a.example,b.example ssh-ed25519 …"
        let line = format!("|1|NZp2+Fl3c5yU9MZ5u9Gl8ilW5/8=|dEFmYPrR61ZibROm5Ttzmhh/YyE= ssh-ed25519 {KEY}");
        assert_eq!(lookup(&line, "a.example").len(), 1);
        assert!(lookup(&line, "b.example").is_empty());
        let salt: [u8; 20] = decode_base64("NZp2+Fl3c5yU9MZ5u9Gl8ilW5/8=")
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!(
            hashed_host_name("a.example", &salt),
            "|1|NZp2+Fl3c5yU9MZ5u9Gl8ilW5/8=|dEFmYPrR61ZibROm5Ttzmhh/YyE="
        );
    }

    #[test]
    fn hash_keeps_markers_and_wildcards() {
        let text = format!(
            "a.example,b.example ssh-ed25519 {KEY}\n# c\n*.wild ssh-ed25519 {KEY}\n@cert-authority ca.example ssh-ed25519 {KEY}\n"
        );
        let hashed = hash_known_hosts(&text, || [7; 20]);
        let lines: Vec<&str> = hashed.lines().collect();
        assert_eq!(lines.len(), 5);
        assert!(lines[0].starts_with("|1|") && lines[1].starts_with("|1|") && lines[0].ends_with(KEY));
        assert_eq!(
            &lines[2..],
            &[
                "# c",
                &format!("*.wild ssh-ed25519 {KEY}"),
                &format!("@cert-authority ca.example ssh-ed25519 {KEY}")
            ]
        );
        // ssh-keygen -F prints the CA line, fingerprints(inLookup:) ignores it
        assert_eq!(lookup(&hashed, "ca.example").len(), 1);
        assert!(known_fingerprints(&hashed, "ca.example").is_empty());
        assert_eq!(known_fingerprints(&hashed, "x.wild").len(), 1);
        assert_eq!(
            known_fingerprints(&hashed, "B.example").len(),
            0,
            "hashed names are compared as given"
        );
        // -R keeps the CA line
        assert_eq!(remove(&hashed, "ca.example"), None);
        assert_eq!(remove(&hashed, "a.example").map(|t| t.lines().count()), Some(4));
    }

    #[test]
    fn patterns() {
        assert!(match_host_patterns("Host.Example", "other,*.example"));
        assert!(!match_host_patterns("host.example", "*.example,!host.example"));
        assert!(match_host_patterns("[h]:2222", "[h]:2222"));
        assert!(match_host_patterns("ab", "a?"));
        assert!(!match_host_patterns("abc", "a?"));
    }

    #[test]
    fn prompt_parsing_and_pins() {
        let fp = fingerprint(&format!("ssh-ed25519 {KEY}")).unwrap();
        assert_eq!(
            fingerprint(&format!("ssh-gw.example ssh-ed25519 {KEY}")),
            None,
            "leading host name starting with ssh- is no key"
        );
        assert_eq!(fingerprint("SHA256:"), None);
        assert_eq!(fingerprint("SHA256:a b"), None);
        assert_eq!(host_in_prompt("host '' x"), None);
        assert_eq!(
            host_in_prompt("host 'h.example (1.2.3.4)' can't").as_deref(),
            Some("h.example")
        );
        assert_eq!(first_fingerprint("SHA256:ab+/c=.").as_deref(), Some("SHA256:ab+/c"));

        let yaml =
            format!("- name: a\n  host: H.example\n  hostkey: ssh-ed25519 {KEY}\n- name: b\n  host: free.example\n");
        let servers = molecp_core::connections::servers_of(&yaml).unwrap();
        let mut pins = HostKeyPins::new(&servers);
        let prompt = |host: &str, fp: &str| {
            format!(
                "The authenticity of host '{host} (1.2.3.4)' can't be established.\nED25519 key fingerprint is {fp}.\n"
            )
        };
        assert_eq!(pins.check(&prompt("h.example", &fp)), Check::Match);
        assert_eq!(
            pins.check(&prompt("h.example", "SHA256:x")),
            Check::Mismatch {
                expected: vec![fp.clone()]
            }
        );
        assert_eq!(pins.check(&prompt("free.example", "SHA256:x")), Check::Unpinned);
        let test =
            molecp_core::connections::servers_of("- name: t\n  host: free.example\n  hostkey: SHA256:x\n").unwrap();
        pins.set_testing(Some(&test));
        assert_eq!(pins.check(&prompt("free.example", "SHA256:x")), Check::Match);
        pins.set_testing(None);
        assert_eq!(pins.check(&prompt("free.example", "SHA256:x")), Check::Unpinned);
    }
}

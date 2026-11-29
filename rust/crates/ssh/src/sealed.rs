//! The encrypted secrets file (ADR 0043), pure: file format, the master key and its text form, the password
//! manager commands that may hold the key. No I/O – the caller passes the random nonce, reads and writes files and
//! runs commands (`molecp-auth` `sealed_store`).
//!
//! - The saved values (JSON `{account: value}`, ADR 0007) live in `secrets.bin`, sealed with XChaCha20-Poly1305
//!   under a random 256-bit master key. Decrypted values exist only in memory – never on disk.
//! - The master key lives in the OS secret store (account [`KEY_ACCOUNT`]) or in the user's password manager
//!   ([`KeyCommand`]). Its text form ([`MasterKey::to_text`]) has a checksum, so a typo is caught before the key is
//!   used for a recovery.
//! - The header carries a key id (8 bytes of a hash of the key): a different key is reported as "wrong key", a
//!   failing tag with the right key id as "damaged" – the app never overwrites the file in either case.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};
use std::fmt;

/// Name of the file in the app's data folder.
pub const FILE_NAME: &str = "secrets.bin";
/// Account of the master key in the OS secret store (same service as the former item, ADR 0007).
pub const KEY_ACCOUNT: &str = "master-key";
/// Label of a new macOS Keychain item holding the key.
pub const KEY_ITEM_LABEL: &str = "MoleCP – master key of the secrets file";

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 24;
const MAGIC: &[u8; 6] = b"MOLECP";
const VERSION: u8 = 1;
const KEY_ID_LEN: usize = 8;
const HEADER_LEN: usize = MAGIC.len() + 1 + KEY_ID_LEN + NONCE_LEN;
/// Text form: prefix, then 56 Base32 characters (32 key bytes + 3 checksum bytes) in groups of four.
const TEXT_PREFIX: &str = "MCPK1";
const CHECKSUM_LEN: usize = 3;
const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// The 256-bit master key: never printed (`***`), zeroed on drop (best effort).
#[derive(Clone)]
pub struct MasterKey([u8; KEY_LEN]);

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey(***)")
    }
}

impl Drop for MasterKey {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

impl PartialEq for MasterKey {
    /// Constant time – the comparison runs on a key from a password manager command.
    fn eq(&self, other: &Self) -> bool {
        self.0.iter().zip(other.0.iter()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
    }
}

impl Eq for MasterKey {}

/// Why a key text was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyTextError {
    /// Not 56 characters after removing the prefix, dashes and spaces.
    Length,
    /// A character outside A–Z, 2–7.
    Character,
    /// The checksum does not match – a typo.
    Checksum,
}

impl fmt::Display for KeyTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Length => "The master key is incomplete – it has 14 groups of four characters after “MCPK1”.",
            Self::Character => "The master key contains a character that is not part of it (only A–Z and 2–7).",
            Self::Checksum => "The master key has a typo – its checksum does not match.",
        })
    }
}

impl MasterKey {
    /// A key from random bytes (`molecp_platform::ids::random_bytes(KEY_LEN)`); None for the wrong length.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        <[u8; KEY_LEN]>::try_from(bytes).ok().map(Self)
    }

    fn digest(&self, purpose: &[u8]) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(purpose);
        hash.update(self.0);
        hash.finalize().into()
    }

    /// Identifies the key in the file header (no secret: 8 bytes of a hash of 256 random bits).
    pub fn key_id(&self) -> [u8; KEY_ID_LEN] {
        let digest = self.digest(b"molecp key id v1");
        let mut id = [0u8; KEY_ID_LEN];
        id.copy_from_slice(&digest[..KEY_ID_LEN]);
        id
    }

    /// `MCPK1-XXXX-…` (14 groups) – what the user copies into a password manager.
    pub fn to_text(&self) -> String {
        let mut bytes = self.0.to_vec();
        bytes.extend_from_slice(&self.digest(b"molecp key check v1")[..CHECKSUM_LEN]);
        let encoded = base32(&bytes);
        bytes.fill(0);
        let mut text = String::from(TEXT_PREFIX);
        for (i, c) in encoded.chars().enumerate() {
            if i % 4 == 0 {
                text.push('-');
            }
            text.push(c);
        }
        text
    }

    /// Reads a key text: case, spaces, line breaks and dashes do not matter, the prefix is optional.
    pub fn parse(text: &str) -> Result<Self, KeyTextError> {
        let mut plain: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if let Some(rest) = plain.strip_prefix(TEXT_PREFIX) {
            plain = rest.to_owned();
        }
        let expected = (KEY_LEN + CHECKSUM_LEN) * 8 / 5;
        if plain.len() != expected {
            return Err(KeyTextError::Length);
        }
        let bytes = unbase32(&plain).ok_or(KeyTextError::Character)?;
        let key = Self::from_bytes(&bytes[..KEY_LEN]).ok_or(KeyTextError::Length)?;
        if key.digest(b"molecp key check v1")[..CHECKSUM_LEN] != bytes[KEY_LEN..] {
            return Err(KeyTextError::Checksum);
        }
        Ok(key)
    }
}

/// RFC 4648 Base32 without padding (input length a multiple of 5).
fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(5) {
        let mut buffer = [0u8; 5];
        buffer[..chunk.len()].copy_from_slice(chunk);
        let value = buffer.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b));
        for i in (0..8).rev() {
            let index = usize::try_from((value >> (i * 5)) & 31).unwrap_or(0);
            out.push(char::from(BASE32[index]));
        }
    }
    out
}

fn unbase32(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(8) {
        let mut value = 0u64;
        for c in chunk {
            let digit = BASE32.iter().position(|b| b == c)?;
            value = (value << 5) | u64::try_from(digit).ok()?;
        }
        for i in (0..5).rev() {
            out.push(u8::try_from((value >> (i * 8)) & 0xff).ok()?);
        }
    }
    Some(out)
}

/// Why a file could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// Not a MoleCP secrets file (too short, other magic).
    NotSealed,
    /// Written by a newer app version.
    Version(u8),
    /// Sealed with another master key.
    WrongKey,
    /// Right key, but the content does not authenticate (changed or truncated).
    Damaged,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSealed => f.write_str("the secrets file is not a MoleCP secrets file"),
            Self::Version(v) => write!(f, "the secrets file has version {v} – update MoleCP"),
            Self::WrongKey => f.write_str("the master key does not belong to the secrets file"),
            Self::Damaged => f.write_str("the secrets file is damaged"),
        }
    }
}

fn header(key: &MasterKey, nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(&key.key_id());
    out.extend_from_slice(nonce);
    out
}

/// Encrypts `plain` (header = associated data). `nonce`: fresh random bytes for every write. None only if the
/// cipher refuses (cannot happen for our sizes).
pub fn seal(key: &MasterKey, nonce: &[u8; NONCE_LEN], plain: &[u8]) -> Option<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new_from_slice(&key.0).ok()?;
    let mut out = header(key, nonce);
    let sealed = cipher
        .encrypt(XNonce::from_slice(nonce), Payload { msg: plain, aad: &out })
        .ok()?;
    out.extend_from_slice(&sealed);
    Some(out)
}

/// Decrypts a file written by [`seal`].
pub fn open(key: &MasterKey, data: &[u8]) -> Result<Vec<u8>, OpenError> {
    if data.len() < HEADER_LEN || !data.starts_with(MAGIC) {
        return Err(OpenError::NotSealed);
    }
    let version = data[MAGIC.len()];
    if version != VERSION {
        return Err(OpenError::Version(version));
    }
    let id_start = MAGIC.len() + 1;
    if data[id_start..id_start + KEY_ID_LEN] != key.key_id() {
        return Err(OpenError::WrongKey);
    }
    let nonce = &data[id_start + KEY_ID_LEN..HEADER_LEN];
    let cipher = XChaCha20Poly1305::new_from_slice(&key.0).map_err(|_| OpenError::Damaged)?;
    cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: &data[HEADER_LEN..],
                aad: &data[..HEADER_LEN],
            },
        )
        .map_err(|_| OpenError::Damaged)
}

// MARK: password manager commands

/// Where the master key comes from (Settings → Keychain). Only the user's own settings file names a command –
/// never a shared connections file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCommand {
    /// 1Password CLI: `op read --no-newline op://<vault>/<item>/<field>`
    OnePassword,
    /// Proton Pass CLI: `pass-cli item view pass://<vault>/<item>/<field>`
    ProtonPass,
    /// Bitwarden through rbw (keeps its own unlocked agent; the official `bw` needs a `BW_SESSION` per shell):
    /// `rbw get <item>`
    Bitwarden,
    /// Program + arguments the user typed (one per line).
    Custom,
}

impl KeyCommand {
    /// What the reference field expects (UI hint and error messages).
    pub fn reference_hint(self) -> &'static str {
        match self {
            Self::OnePassword => "op://Private/MoleCP/password",
            Self::ProtonPass => "pass://Personal/MoleCP/password",
            Self::Bitwarden => "MoleCP",
            Self::Custom => "/path/to/program",
        }
    }
}

/// The argument list (program first) for `kind`. `reference`: the secret reference / item name; `custom`: program
/// and arguments of [`KeyCommand::Custom`]. Refuses control characters and values that would be read as options.
pub fn key_command(kind: KeyCommand, reference: &str, custom: &[String]) -> Result<Vec<String>, String> {
    let reference = reference.trim();
    let one_line = |value: &str| !value.chars().any(char::is_control);
    let check = |prefix: &str| -> Result<String, String> {
        if reference.is_empty() {
            return Err(format!(
                "Enter the reference of the key, e.g. {}.",
                kind.reference_hint()
            ));
        }
        if !one_line(reference) || reference.starts_with('-') || !reference.starts_with(prefix) {
            return Err(format!("The reference must look like {}.", kind.reference_hint()));
        }
        Ok(reference.to_owned())
    };
    match kind {
        KeyCommand::OnePassword => Ok(vec!["op".into(), "read".into(), "--no-newline".into(), check("op://")?]),
        KeyCommand::ProtonPass => Ok(vec!["pass-cli".into(), "item".into(), "view".into(), check("pass://")?]),
        KeyCommand::Bitwarden => Ok(vec!["rbw".into(), "get".into(), check("")?]),
        KeyCommand::Custom => {
            let args: Vec<String> = custom
                .iter()
                .map(|a| a.trim().to_owned())
                .filter(|a| !a.is_empty())
                .collect();
            match args.first() {
                None => Err("Enter the program that prints the master key.".to_owned()),
                Some(program) if program.starts_with('-') => Err("The first line must be the program.".to_owned()),
                Some(_) if args.iter().any(|a| !one_line(a)) => {
                    Err("Arguments must not contain control characters.".to_owned())
                }
                Some(_) => Ok(args),
            }
        }
    }
}

/// The key in a command's output: the first line that parses (password managers may print a label line first).
pub fn key_in_output(stdout: &str) -> Result<MasterKey, KeyTextError> {
    let mut first_error = KeyTextError::Length;
    for (i, line) in stdout.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        // "password: MCPK1-…" (field listings) → the part after the label
        let value = line.rsplit_once(": ").map_or(line, |(_, v)| v);
        match MasterKey::parse(value) {
            Ok(key) => return Ok(key),
            Err(e) if i == 0 => first_error = e,
            Err(_) => {}
        }
    }
    Err(first_error)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn key(b: u8) -> MasterKey {
        MasterKey::from_bytes(&[b; KEY_LEN]).unwrap()
    }

    #[test]
    fn round_trip_and_errors() {
        let k = key(7);
        let nonce = [3u8; NONCE_LEN];
        let sealed = seal(&k, &nonce, br#"{"a":"1"}"#).unwrap();
        assert_eq!(open(&k, &sealed).unwrap(), br#"{"a":"1"}"#);
        assert_eq!(open(&key(8), &sealed), Err(OpenError::WrongKey));
        let mut damaged = sealed.clone();
        *damaged.last_mut().unwrap() ^= 1;
        assert_eq!(open(&k, &damaged), Err(OpenError::Damaged));
        let mut header = sealed.clone();
        header[HEADER_LEN - 1] ^= 1; // nonce is associated data
        assert_eq!(open(&k, &header), Err(OpenError::Damaged));
        assert_eq!(open(&k, b"{\"a\":\"1\"}"), Err(OpenError::NotSealed));
        let mut newer = sealed;
        newer[MAGIC.len()] = 2;
        assert_eq!(open(&k, &newer), Err(OpenError::Version(2)));
        assert_eq!(format!("{k:?}"), "MasterKey(***)");
    }

    #[test]
    fn key_text() {
        let k = MasterKey::from_bytes(&(0u8..32).collect::<Vec<_>>()).unwrap();
        let text = k.to_text();
        assert!(text.starts_with("MCPK1-"));
        assert_eq!(text.split('-').count(), 15);
        assert_eq!(MasterKey::parse(&text).unwrap(), k);
        let loose = text.to_lowercase().replace('-', " ");
        assert_eq!(MasterKey::parse(&format!("  {loose}\n")).unwrap(), k);
        assert_eq!(MasterKey::parse(&text[6..]).unwrap(), k, "prefix optional");
        let with_first = |c: &str| format!("{}{c}{}", &text[..6], &text[7..]);
        let typo = with_first(if &text[6..7] == "A" { "B" } else { "A" });
        assert_eq!(MasterKey::parse(&typo), Err(KeyTextError::Checksum));
        assert_eq!(MasterKey::parse(&text[..20]), Err(KeyTextError::Length));
        assert_eq!(MasterKey::parse(&with_first("1")), Err(KeyTextError::Character));
    }

    #[test]
    fn commands() {
        assert_eq!(
            key_command(KeyCommand::OnePassword, " op://Private/MoleCP/password ", &[]).unwrap(),
            ["op", "read", "--no-newline", "op://Private/MoleCP/password"]
        );
        assert!(key_command(KeyCommand::OnePassword, "--account x", &[]).is_err());
        assert!(key_command(KeyCommand::OnePassword, "op://a\nb", &[]).is_err());
        assert!(key_command(KeyCommand::ProtonPass, "op://x", &[]).is_err());
        assert_eq!(
            key_command(KeyCommand::Bitwarden, "MoleCP", &[]).unwrap(),
            ["rbw", "get", "MoleCP"]
        );
        assert!(key_command(KeyCommand::Bitwarden, "-x", &[]).is_err());
        let custom = ["/usr/bin/secret-tool".to_owned(), String::new(), "lookup".to_owned()];
        assert_eq!(
            key_command(KeyCommand::Custom, "", &custom).unwrap(),
            ["/usr/bin/secret-tool", "lookup"]
        );
        assert!(key_command(KeyCommand::Custom, "", &["-c".to_owned()]).is_err());
        let k = key(9);
        assert_eq!(key_in_output(&format!("{}\n", k.to_text())).unwrap(), k);
        assert_eq!(
            key_in_output(&format!("Title: MoleCP\npassword: {}", k.to_text())).unwrap(),
            k
        );
        assert!(key_in_output("nothing").is_err());
    }
}

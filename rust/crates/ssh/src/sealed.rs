//! The encrypted secrets file (ADR 0043), pure: file format, the master key and its text form. No I/O – the caller
//! passes the random nonce and reads and writes files (`molecp-auth` `sealed_store`).
//!
//! - The saved values (JSON `{account: value}`, ADR 0007) live in `secrets.bin`, sealed with XChaCha20-Poly1305
//!   under a random 256-bit master key. Decrypted values exist only in memory – never on disk.
//! - The master key lives in the OS secret store (account [`KEY_ACCOUNT`]); a copy in the user's password manager is
//!   the backup (ADR 0043 addendum 2026-11-30). Its text form ([`MasterKey::to_text`]) has a checksum, so a typo is
//!   caught before the key is used for a recovery.
//! - The header carries a key id (8 bytes of a hash of the key): a different key is reported as "wrong key", a
//!   failing tag with the right key id as "damaged" – the app never overwrites the file in either case.
//! - Optional unlock password (ADR 0059): version 2 adds a key slot to the header – the master key sealed under a key
//!   derived from the password (Argon2id). The password does not replace the master key, it opens it. A file without
//!   a slot is written as version 1, so builds without the feature keep reading it. The whole header (slot included)
//!   is associated data of the values' seal.

use argon2::{Algorithm, Argon2, Params, Version};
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
/// Version 2: version 1 plus key slots (ADR 0059).
const VERSION_SLOTS: u8 = 2;
pub const KEY_ID_LEN: usize = 8;
const HEADER_LEN: usize = MAGIC.len() + 1 + KEY_ID_LEN + NONCE_LEN;
/// Poly1305 tag length.
const TAG_LEN: usize = 16;
/// What an emptied file in a password mode seals (`{}`): the file must stay – it holds the slot.
const EMPTY_VALUES: &[u8] = b"{}";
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

// MARK: unlock password (ADR 0059)

/// Salt of the password derivation.
pub const SALT_LEN: usize = 16;
/// The master key sealed under the derived key: key + tag.
const WRAPPED_LEN: usize = KEY_LEN + TAG_LEN;
const SLOT_KIND_PASSWORD: u8 = 1;
const KDF_ARGON2ID: u8 = 1;
/// kind, kdf, memory (u32), iterations (u32), lanes (u8), salt, nonce, wrapped key.
const SLOT_LEN: usize = 1 + 1 + 4 + 4 + 1 + SALT_LEN + NONCE_LEN + WRAPPED_LEN;
/// Shortest unlock password (characters). No composition rules – password managers generate long ones.
pub const MIN_PASSWORD_CHARS: usize = 12;
const MAX_PASSWORD_BYTES: usize = 1024;

/// Argon2id cost of one key slot – stored in the slot, so it can be raised later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    /// KiB of memory.
    pub memory_kib: u32,
    pub iterations: u32,
    pub lanes: u8,
}

impl KdfParams {
    /// ≈0.3–0.8 s on current hardware (release build).
    pub const DEFAULT: Self = Self {
        memory_kib: 64 * 1024,
        iterations: 3,
        lanes: 1,
    };
    /// The cheapest parameters a slot may carry (tests and self-tests use them).
    pub const MINIMUM: Self = Self {
        memory_kib: 8 * 1024,
        iterations: 1,
        lanes: 1,
    };

    /// A changed file must not make the app allocate gigabytes or run for minutes – nor carry a trivially cheap slot.
    pub fn within_bounds(self) -> bool {
        (Self::MINIMUM.memory_kib..=1024 * 1024).contains(&self.memory_kib)
            && (1..=10).contains(&self.iterations)
            && (1..=4).contains(&self.lanes)
    }
}

/// Why an unlock password is refused when it is set (the dialog shows it).
pub fn password_problem(password: &str) -> Option<&'static str> {
    if password.trim().is_empty() {
        return Some("Enter a password.");
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Some("The password is too long (at most 1024 bytes).");
    }
    if password.chars().any(char::is_control) {
        return Some("The password contains a control character.");
    }
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Some("Use at least 12 characters – let your password manager generate a long one.");
    }
    None
}

/// Why a key slot did not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotError {
    /// The password does not open the slot (or the slot was changed – indistinguishable, and never a reason to
    /// delete anything).
    WrongPassword,
    /// The slot opened, but the key does not belong to the file.
    Damaged,
}

/// The master key sealed under a key derived from the unlock password.
#[derive(Clone, PartialEq, Eq)]
pub struct PasswordSlot {
    params: KdfParams,
    salt: [u8; SALT_LEN],
    nonce: [u8; NONCE_LEN],
    wrapped: [u8; WRAPPED_LEN],
}

impl fmt::Debug for PasswordSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PasswordSlot")
            .field("params", &self.params)
            .finish_non_exhaustive()
    }
}

/// Argon2id(password, salt) → 32 bytes; None for parameters outside the bounds.
fn derive(password: &[u8], salt: &[u8; SALT_LEN], params: KdfParams) -> Option<[u8; KEY_LEN]> {
    if !params.within_bounds() || password.len() > MAX_PASSWORD_BYTES {
        return None;
    }
    let argon = Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(
            params.memory_kib,
            params.iterations,
            u32::from(params.lanes),
            Some(KEY_LEN),
        )
        .ok()?,
    );
    let mut out = [0u8; KEY_LEN];
    argon.hash_password_into(password, salt, &mut out).ok()?;
    Some(out)
}

impl PasswordSlot {
    pub fn params(&self) -> KdfParams {
        self.params
    }

    /// Associated data of the wrapped key: a label, the file's key id and everything else of the slot.
    fn aad(key_id: [u8; KEY_ID_LEN], params: KdfParams, salt: &[u8; SALT_LEN]) -> Vec<u8> {
        let mut aad = b"molecp password slot v1".to_vec();
        aad.extend_from_slice(&key_id);
        aad.extend_from_slice(&[SLOT_KIND_PASSWORD, KDF_ARGON2ID]);
        aad.extend_from_slice(&params.memory_kib.to_le_bytes());
        aad.extend_from_slice(&params.iterations.to_le_bytes());
        aad.push(params.lanes);
        aad.extend_from_slice(salt);
        aad
    }

    /// Seals `key` under the password. `salt` and `nonce`: fresh random bytes. Slow on purpose (Argon2id) – never
    /// on the UI thread. None for parameters outside the bounds.
    pub fn wrap(
        key: &MasterKey,
        password: &[u8],
        params: KdfParams,
        salt: [u8; SALT_LEN],
        nonce: [u8; NONCE_LEN],
    ) -> Option<Self> {
        let mut derived = derive(password, &salt, params)?;
        let cipher = XChaCha20Poly1305::new_from_slice(&derived).ok();
        derived.fill(0);
        let aad = Self::aad(key.key_id(), params, &salt);
        let sealed = cipher?
            .encrypt(&XNonce::from(nonce), Payload { msg: &key.0, aad: &aad })
            .ok()?;
        Some(Self {
            params,
            salt,
            nonce,
            wrapped: sealed.try_into().ok()?,
        })
    }

    /// Opens the slot of a file whose header carries `key_id`.
    pub fn unwrap(&self, password: &[u8], key_id: &[u8; KEY_ID_LEN]) -> Result<MasterKey, SlotError> {
        let mut derived = derive(password, &self.salt, self.params).ok_or(SlotError::Damaged)?;
        let cipher = XChaCha20Poly1305::new_from_slice(&derived).map_err(|_| SlotError::Damaged);
        derived.fill(0);
        let aad = Self::aad(*key_id, self.params, &self.salt);
        let mut plain = cipher?
            .decrypt(
                &XNonce::from(self.nonce),
                Payload {
                    msg: &self.wrapped,
                    aad: &aad,
                },
            )
            .map_err(|_| SlotError::WrongPassword)?;
        let key = MasterKey::from_bytes(&plain);
        plain.fill(0);
        let key = key.ok_or(SlotError::Damaged)?;
        if &key.key_id() != key_id {
            return Err(SlotError::Damaged);
        }
        Ok(key)
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(SLOT_LEN);
        out.extend_from_slice(&[SLOT_KIND_PASSWORD, KDF_ARGON2ID]);
        out.extend_from_slice(&self.params.memory_kib.to_le_bytes());
        out.extend_from_slice(&self.params.iterations.to_le_bytes());
        out.push(self.params.lanes);
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&self.nonce);
        out.extend_from_slice(&self.wrapped);
        out
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != SLOT_LEN || bytes[0] != SLOT_KIND_PASSWORD || bytes[1] != KDF_ARGON2ID {
            return None;
        }
        let u32_at = |i: usize| {
            bytes
                .get(i..i + 4)
                .and_then(|b| b.try_into().ok())
                .map(u32::from_le_bytes)
        };
        let params = KdfParams {
            memory_kib: u32_at(2)?,
            iterations: u32_at(6)?,
            lanes: bytes[10],
        };
        if !params.within_bounds() {
            return None;
        }
        let salt_end = 11 + SALT_LEN;
        let nonce_end = salt_end + NONCE_LEN;
        Some(Self {
            params,
            salt: bytes[11..salt_end].try_into().ok()?,
            nonce: bytes[salt_end..nonce_end].try_into().ok()?,
            wrapped: bytes[nonce_end..].try_into().ok()?,
        })
    }
}

// MARK: file

/// What the header says without the key: which key sealed the file and its key slot.
#[derive(Debug, Clone)]
pub struct Header {
    pub key_id: [u8; KEY_ID_LEN],
    pub slot: Option<PasswordSlot>,
    /// Header length (the values' nonce is its last part).
    len: usize,
}

/// Reads the header (no key needed – nothing in it is secret).
pub fn read_header(data: &[u8]) -> Result<Header, OpenError> {
    if data.len() < HEADER_LEN || !data.starts_with(MAGIC) {
        return Err(OpenError::NotSealed);
    }
    let version = data[MAGIC.len()];
    let id_start = MAGIC.len() + 1;
    let key_id: [u8; KEY_ID_LEN] = data[id_start..id_start + KEY_ID_LEN]
        .try_into()
        .map_err(|_| OpenError::NotSealed)?;
    match version {
        VERSION => Ok(Header {
            key_id,
            slot: None,
            len: HEADER_LEN,
        }),
        VERSION_SLOTS => {
            // exactly one password slot: a file without one is written as version 1
            let count_at = id_start + KEY_ID_LEN;
            let slot_start = count_at + 1;
            let len = slot_start + SLOT_LEN + NONCE_LEN;
            if data.len() < len + TAG_LEN || data[count_at] != 1 {
                return Err(OpenError::Damaged);
            }
            let slot = PasswordSlot::from_bytes(&data[slot_start..slot_start + SLOT_LEN]).ok_or(OpenError::Damaged)?;
            Ok(Header {
                key_id,
                slot: Some(slot),
                len,
            })
        }
        other => Err(OpenError::Version(other)),
    }
}

fn header(key: &MasterKey, slot: Option<&PasswordSlot>, nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_LEN + 1 + SLOT_LEN);
    out.extend_from_slice(MAGIC);
    out.push(if slot.is_some() { VERSION_SLOTS } else { VERSION });
    out.extend_from_slice(&key.key_id());
    if let Some(slot) = slot {
        out.push(1);
        out.extend_from_slice(&slot.to_bytes());
    }
    out.extend_from_slice(nonce);
    out
}

/// Encrypts `plain` (header = associated data) as version 1. `nonce`: fresh random bytes for every write. None only
/// if the cipher refuses (cannot happen for our sizes).
pub fn seal(key: &MasterKey, nonce: &[u8; NONCE_LEN], plain: &[u8]) -> Option<Vec<u8>> {
    seal_with(key, None, nonce, plain)
}

/// [`seal`] with an optional password slot (version 2 when present).
pub fn seal_with(
    key: &MasterKey,
    slot: Option<&PasswordSlot>,
    nonce: &[u8; NONCE_LEN],
    plain: &[u8],
) -> Option<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new_from_slice(&key.0).ok()?;
    let mut out = header(key, slot, nonce);
    let sealed = cipher
        .encrypt(&XNonce::from(*nonce), Payload { msg: plain, aad: &out })
        .ok()?;
    out.extend_from_slice(&sealed);
    Some(out)
}

/// Decrypts a file written by [`seal`] / [`seal_with`].
pub fn open(key: &MasterKey, data: &[u8]) -> Result<Vec<u8>, OpenError> {
    let header = read_header(data)?;
    if header.key_id != key.key_id() {
        return Err(OpenError::WrongKey);
    }
    let nonce = XNonce::try_from(&data[header.len - NONCE_LEN..header.len]).map_err(|_| OpenError::Damaged)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key.0).map_err(|_| OpenError::Damaged)?;
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &data[header.len..],
                aad: &data[..header.len],
            },
        )
        .map_err(|_| OpenError::Damaged)
}

/// The values every emptied file in a password mode holds.
pub fn empty_values() -> &'static [u8] {
    EMPTY_VALUES
}

/// The file holds no values (`{}`) – told by its length, so "anything saved?" never needs the key or a prompt.
pub fn holds_no_values(data: &[u8]) -> bool {
    read_header(data).is_ok_and(|h| data.len() - h.len == EMPTY_VALUES.len() + TAG_LEN)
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
        newer[MAGIC.len()] = 3;
        assert_eq!(open(&k, &newer), Err(OpenError::Version(3)));
        assert_eq!(format!("{k:?}"), "MasterKey(***)");
    }

    /// Fixed vector written by chacha20poly1305 0.10 (before the 0.11 upgrade, 2026-12-01): existing
    /// `secrets.bin` files must still open, and the format must not change with a crate upgrade.
    #[test]
    fn known_vector_from_former_crate_version() {
        let sealed = "4d4f4c45435001cf3dd4be19baa2da090909090909090909090909090909090909090909090909\
                      c55083a846881b4089b3918c7f2bbf8c9b0a1f64f5cfdb9d53";
        let bytes: Vec<u8> = (0..sealed.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&sealed[i..i + 2], 16).unwrap())
            .collect();
        let k = key(7);
        assert_eq!(open(&k, &bytes).unwrap(), b"{\"a\":\"b\"}");
        assert_eq!(seal(&k, &[9; NONCE_LEN], b"{\"a\":\"b\"}").unwrap(), bytes);
        assert_eq!(
            k.to_text(),
            "MCPK1-A4DQ-OBYH-A4DQ-OBYH-A4DQ-OBYH-A4DQ-OBYH-A4DQ-OBYH-A4DQ-OBYH-A4D3-XPJA"
        );
    }

    #[test]
    fn password_slot_round_trip() {
        let k = key(7);
        let slot = PasswordSlot::wrap(
            &k,
            b"a long unlock password",
            KdfParams::MINIMUM,
            [1; SALT_LEN],
            [2; NONCE_LEN],
        )
        .unwrap();
        let file = seal_with(&k, Some(&slot), &[3; NONCE_LEN], br#"{"a":"1"}"#).unwrap();
        assert_eq!(open(&k, &file).unwrap(), br#"{"a":"1"}"#);
        assert_eq!(open(&key(8), &file), Err(OpenError::WrongKey));
        let header = read_header(&file).unwrap();
        assert_eq!(header.key_id, k.key_id());
        let from_file = header.slot.unwrap();
        assert_eq!(from_file.params(), KdfParams::MINIMUM);
        assert_eq!(from_file.unwrap(b"a long unlock password", &header.key_id).unwrap(), k);
        assert_eq!(
            from_file.unwrap(b"another password", &header.key_id),
            Err(SlotError::WrongPassword)
        );
        assert!(!holds_no_values(&file));
        assert!(holds_no_values(
            &seal_with(&k, Some(&slot), &[3; NONCE_LEN], empty_values()).unwrap()
        ));
        // a slot that opens to another key is damaged, not a wrong password
        let other = PasswordSlot::wrap(
            &key(8),
            b"a long unlock password",
            KdfParams::MINIMUM,
            [1; SALT_LEN],
            [2; NONCE_LEN],
        )
        .unwrap();
        let mixed = seal_with(&k, Some(&other), &[3; NONCE_LEN], b"{}").unwrap();
        let mixed_slot = read_header(&mixed).unwrap().slot.unwrap();
        assert_eq!(
            mixed_slot.unwrap(b"a long unlock password", &k.key_id()),
            Err(SlotError::WrongPassword),
            "bound to the key id by the associated data"
        );
        // count other than one, truncated file
        let mut two = file.clone();
        two[MAGIC.len() + 1 + KEY_ID_LEN] = 2;
        assert_eq!(read_header(&two).err(), Some(OpenError::Damaged));
        assert_eq!(read_header(&file[..60]).err(), Some(OpenError::Damaged));
        let mut newer = file;
        newer[MAGIC.len()] = 3;
        assert_eq!(read_header(&newer).err(), Some(OpenError::Version(3)));
        assert!(format!("{slot:?}").starts_with("PasswordSlot { params"));
        assert!(
            !KdfParams {
                memory_kib: 4 * 1024,
                ..KdfParams::MINIMUM
            }
            .within_bounds()
        );
        assert!(KdfParams::DEFAULT.within_bounds());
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
}

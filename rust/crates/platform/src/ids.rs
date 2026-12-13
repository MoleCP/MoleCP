//! New ids for connections, database logins and query tabs: upper-case UUID text (`XXXXXXXX-XXXX-…`).
//! Not security relevant (no secret depends on it).

use std::collections::hash_map::RandomState;
use std::fmt::Write as _;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// This user as text for per-user file and pipe names: the uid on Unix, the SID on Windows (ADR 0064). Not a secret
/// and not a security check on its own – ownership checks use the OS (`peer`, `fs`).
pub fn user_key() -> String {
    #[cfg(unix)]
    {
        crate::ffi::uid().to_string()
    }
    #[cfg(windows)]
    {
        crate::ffi::windows::user_sid().unwrap_or_else(|| "unknown".into())
    }
}

/// A random (version 4 layout) UUID in upper case. `RandomState` is seeded from the OS's randomness per process;
/// time and a counter keep ids of one process distinct.
pub fn new_uuid() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let half = |salt: u64| {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(now);
        hasher.write_u64(count);
        hasher.write_u64(salt);
        hasher.finish()
    };
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&half(1).to_be_bytes());
    bytes[8..].copy_from_slice(&half(2).to_be_bytes());
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    let hex = bytes.iter().fold(String::with_capacity(32), |mut out, b| {
        let _ = write!(out, "{b:02X}");
        out
    });
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// Cryptographically random bytes from the OS (`/dev/urandom`; Windows `BCryptGenRandom` – ADR 0064) – for OAuth
/// PKCE verifiers and `state` (ADR 0034), the master key and seals. Fails visibly instead of falling back to weaker
/// randomness.
pub fn random_bytes(count: usize) -> std::io::Result<Vec<u8>> {
    let mut buffer = vec![0u8; count];
    #[cfg(unix)]
    {
        use std::io::Read as _;
        std::fs::File::open("/dev/urandom")?.read_exact(&mut buffer)?;
    }
    #[cfg(windows)]
    crate::ffi::windows::random_fill(&mut buffer)?;
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_shape() {
        let a = new_uuid();
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
        assert!(
            a.chars()
                .all(|c| c == '-' || c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
        );
        assert_ne!(a, new_uuid());
    }
}

//! Library sharing over the local network: a Linux Tome serves its library
//! over HTTP, and Tome on a phone (or another computer) adds it as a
//! network storage.
//!
//! A network storage is a storage whose path is the share URL
//! `http://host:port/k/<access key>`. Its files are
//! `<share URL>/file/<server file id>.<ext>`, so the database, the player
//! and the offline cache handle them like local paths; only opening and
//! existence checks go through this module.
//!
//! - `protocol`: the JSON the server sends.
//! - `client`: library sync, covers and downloads.
//! - `source`: seekable HTTP stream for the decoder.
//! - `discovery`: finding servers with a UDP broadcast.
//! - `progress`: listening progress exchanged in both directions.
//! - `server` (desktop): the HTTP server and the discovery responder.

pub mod client;
pub mod discovery;
#[cfg(all(test, not(target_os = "android")))]
mod e2e;
pub mod progress;
pub mod protocol;
#[cfg(not(target_os = "android"))]
pub mod server;
pub mod source;

use std::path::Path;

#[cfg(not(target_os = "android"))]
use rand_key::random_key;

/// HTTP port of the share server.
pub const PORT: u16 = 7878;
/// UDP port the server answers discovery broadcasts on.
pub const DISCOVERY_PORT: u16 = 7879;

const SCHEME: &str = "http://";
/// Path segment that carries the access key.
const KEY_SEGMENT: &str = "k";

/// Whether `path` names a file or storage on a network share.
pub fn is_remote(path: &Path) -> bool {
    path.to_str().is_some_and(|text| text.starts_with(SCHEME))
}

/// The share URL a network file belongs to.
pub fn share_root(path: &Path) -> Option<&str> {
    let text = path.to_str().filter(|t| t.starts_with(SCHEME))?;
    text.split("/file/").next()
}

/// Local files must exist; network files count as present; a server that
/// is offline shows up as a playback error instead.
pub fn exists(path: &Path) -> bool {
    is_remote(path) || path.exists()
}

/// The storage path of a share: `http://host:port/k/key`.
pub fn share_url(address: &str, key: &str) -> String {
    let address = address
        .trim()
        .trim_start_matches(SCHEME)
        .trim_end_matches('/');
    let address = if address.contains(':') {
        address.to_string()
    } else {
        format!("{address}:{PORT}")
    };
    format!("{SCHEME}{address}/{KEY_SEGMENT}/{}", normalize_key(key))
}

/// The share URL for display: the access key is not shown.
pub fn display_name(path: &Path) -> Option<String> {
    let text = path.to_str()?.strip_prefix(SCHEME)?;
    let host = text.split('/').next()?;
    Some(host.to_string())
}

/// Access keys are typed on phones: case and dashes do not matter.
pub fn normalize_key(key: &str) -> String {
    key.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// A new access key, e.g. `K7QX-M2PA` (servers only).
#[cfg(not(target_os = "android"))]
pub fn new_key() -> String {
    random_key()
}

#[cfg(not(target_os = "android"))]
mod rand_key {
    //! Access keys without a random-number crate: the standard library's
    //! randomly seeded hasher, mixed with the time and a counter.

    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    /// No 0/O or 1/I, which are easy to mix up when typing.
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    const LENGTH: usize = 8;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn random_u64() -> u64 {
        let mut hasher = RandomState::new().build_hasher();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        hasher.write_u128(nanos);
        hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        hasher.finish()
    }

    pub fn random_key() -> String {
        let mut bits = random_u64();
        let chars: String = (0..LENGTH)
            .map(|_| {
                let c = ALPHABET[(bits % ALPHABET.len() as u64) as usize];
                bits /= ALPHABET.len() as u64;
                c as char
            })
            .collect();
        format!("{}-{}", &chars[..LENGTH / 2], &chars[LENGTH / 2..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn share_urls_carry_host_port_and_normalized_key() {
        assert_eq!(
            share_url("192.168.1.5", "k7qx-m2pa"),
            "http://192.168.1.5:7878/k/K7QXM2PA"
        );
        assert_eq!(
            share_url("http://nas:9000/", "AB CD"),
            "http://nas:9000/k/ABCD"
        );
    }

    #[test]
    fn remote_paths_are_recognised_and_always_exist() {
        let remote = PathBuf::from("http://10.0.2.2:7878/k/AB/file/3.mp3");
        assert!(is_remote(&remote));
        assert!(exists(&remote));
        assert!(!is_remote(Path::new("/home/me/Audiobooks")));
        assert_eq!(display_name(&remote).as_deref(), Some("10.0.2.2:7878"));
        assert_eq!(share_root(&remote), Some("http://10.0.2.2:7878/k/AB"));
        assert_eq!(share_root(Path::new("/a/file/b.mp3")), None);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn keys_are_eight_unambiguous_characters() {
        let key = new_key();
        assert_eq!(key.len(), 9);
        assert_eq!(normalize_key(&key).len(), 8);
        assert!(!key.contains(['0', 'O', '1', 'I']));
        assert_ne!(new_key(), new_key());
    }
}

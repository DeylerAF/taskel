//! Encryption of the provider keys (milestone M6-S, decisions in `docs/milestones/M6-assistant.md`).
//!
//! The master key is 32 bytes. `TASKEL_SECRET_KEY` holds it in base64. When that is unset, the server keeps it in the file
//! `secret.key` of the data folder: created once with mode 0600 and never overwritten. A provider key is sealed with
//! XChaCha20-Poly1305 (the RustCrypto `chacha20poly1305` crate) under a random nonce of its own, and the table, the row
//! and the field are bound as associated data, so a sealed value opens only in the place it was sealed for.
//!
//! [`SecretKey`] (the master key) and [`ApiKey`] (a provider key in memory) print as `<redacted>` and wipe their bytes when
//! they drop. Nothing here logs a key, and the callers never put one in an answer, an error or an activity row.

use std::{
    fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use serde::{Deserialize, Deserializer};
use uuid::Uuid;
use zeroize::Zeroize;

/// Bytes of the master key.
pub const MASTER_KEY_BYTES: usize = 32;

/// Bytes of the nonce of XChaCha20-Poly1305.
pub const NONCE_BYTES: usize = 24;

/// Name of the key file in the data folder.
pub const KEY_FILE_NAME: &str = "secret.key";

/// The master key of the sealed values. Its bytes are wiped when it drops, and `Debug` shows none of them.
#[derive(Clone)]
pub struct SecretKey([u8; MASTER_KEY_BYTES]);

impl SecretKey {
    /// A key from its base64 text (`TASKEL_SECRET_KEY`). The text must decode to exactly 32 bytes. The reason of a refusal never
    /// shows the text itself.
    pub fn from_base64(text: &str) -> Result<Self, String> {
        let mut bytes = STANDARD
            .decode(text.trim())
            .map_err(|_| "it is not base64".to_owned())?;
        let key = match <[u8; MASTER_KEY_BYTES]>::try_from(bytes.as_slice()) {
            Ok(array) => Ok(Self(array)),
            Err(_) => Err(format!(
                "it decodes to {} bytes, and 32 are needed",
                bytes.len()
            )),
        };
        bytes.zeroize();
        key
    }

    /// A new random key.
    pub fn random() -> Self {
        let mut bytes = [0_u8; MASTER_KEY_BYTES];
        rand::fill(&mut bytes);
        Self(bytes)
    }
}

impl Drop for SecretKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretKey(<redacted>)")
    }
}

/// A provider key in memory: typed by an administrator, or opened from the database for one call. Wiped when it drops.
pub struct ApiKey(String);

impl ApiKey {
    /// Wraps the key text. The caller has checked its shape (`validation::api_key`).
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// The key text, for the one request that sends it to the provider. It is never logged or stored.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last four characters: the hint that the API shows in place of the key.
    pub fn hint(&self) -> String {
        hint_of(&self.0)
    }
}

impl Drop for ApiKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

impl<'de> Deserialize<'de> for ApiKey {
    /// A request body reads its key straight into this type, so no field of a body holds the key as a plain string (milestone
    /// M5-0S, item 5). The text is moved, not copied, into the wiping type.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer).map(Self::new)
    }
}

/// The last four characters of `text`, or all of it when it is shorter.
pub fn hint_of(text: &str) -> String {
    let mut last: Vec<char> = text.chars().rev().take(4).collect();
    last.reverse();
    last.into_iter().collect()
}

/// The associated data of a sealed field: the table, the row and the field. A value opens only under the place it was sealed
/// for, so a copied ciphertext cannot be read as another row's key.
pub fn field_aad(table: &str, row: Uuid, field: &str) -> Vec<u8> {
    format!("{table}/{row}/{field}").into_bytes()
}

/// A value could not be sealed. XChaCha20-Poly1305 refuses only a message longer than its limit, which no key reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the value cannot be sealed")]
pub struct SealError;

/// A sealed value does not open: the key or the place is wrong, the value is damaged, the nonce has the wrong length, or the
/// plaintext is not text. The caller reports the connection as unreadable and never says which of these it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the sealed value cannot be opened")]
pub struct OpenError;

/// A sealed value: the nonce it was sealed under and its ciphertext, tag included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub nonce: [u8; NONCE_BYTES],
    pub ciphertext: Vec<u8>,
}

/// Seals and opens values under the master key. The cipher wipes its key when it drops.
pub struct Cipher {
    aead: XChaCha20Poly1305,
}

impl fmt::Debug for Cipher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cipher(<redacted>)")
    }
}

impl Cipher {
    /// The cipher of `key`.
    pub fn new(key: &SecretKey) -> Self {
        let aead = XChaCha20Poly1305::new_from_slice(&key.0)
            .expect("the master key is 32 bytes, the length XChaCha20-Poly1305 takes");
        Self { aead }
    }

    /// Seals `plaintext` under a new random nonce, bound to `aad` (see [`field_aad`]). Sealing the same text twice gives two
    /// different values.
    pub fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Sealed, SealError> {
        let mut nonce = [0_u8; NONCE_BYTES];
        rand::fill(&mut nonce);
        let ciphertext = self
            .aead
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| SealError)?;
        Ok(Sealed { nonce, ciphertext })
    }

    /// Opens a sealed key, which must have been sealed with the same `aad`. The text it holds comes back as an [`ApiKey`].
    pub fn open(&self, aad: &[u8], nonce: &[u8], ciphertext: &[u8]) -> Result<ApiKey, OpenError> {
        let nonce: [u8; NONCE_BYTES] = nonce.try_into().map_err(|_| OpenError)?;
        let plaintext = self
            .aead
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| OpenError)?;
        match String::from_utf8(plaintext) {
            Ok(text) => Ok(ApiKey::new(text)),
            Err(err) => {
                let mut bytes = err.into_bytes();
                bytes.zeroize();
                Err(OpenError)
            }
        }
    }
}

/// Why the key file could not be used. A file that exists but does not hold a master key is never replaced: the sealed keys
/// of the database were sealed under it.
#[derive(Debug, thiserror::Error)]
pub enum KeyFileError {
    #[error("cannot use the key file {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(
        "the key file {} does not hold a 32-byte master key; it is never replaced. Move it away only if the provider keys \
         may be re-entered"
    , .0.display())]
    Malformed(PathBuf),
}

/// Reads the master key of the file at `path`, or creates the file with a new key when it does not exist. The second value is
/// true when this call created the file. The file is created with mode 0600 (on Unix) and is never overwritten.
pub fn load_or_create_key_file(path: &Path) -> Result<(SecretKey, bool), KeyFileError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|source| KeyFileError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }
    match create_new_key_file(path) {
        Ok(key) => Ok((key, true)),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            read_key_file(path).map(|key| (key, false))
        }
        Err(source) => Err(KeyFileError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Creates the key file exclusively with a new random key. A write that fails removes the partial file again.
fn create_new_key_file(path: &Path) -> io::Result<SecretKey> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    let key = SecretKey::random();
    let written = file.write_all(&key.0).and_then(|()| file.sync_all());
    if let Err(err) = written {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(err);
    }
    Ok(key)
}

/// Reads an existing key file. Anything but exactly 32 bytes is [`KeyFileError::Malformed`].
fn read_key_file(path: &Path) -> Result<SecretKey, KeyFileError> {
    let mut raw = fs::read(path).map_err(|source| KeyFileError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path)
            && metadata.permissions().mode() & 0o077 != 0
        {
            tracing::warn!(path = %path.display(), "the key file is readable by other users; its mode should be 0600");
        }
    }
    let key = <[u8; MASTER_KEY_BYTES]>::try_from(raw.as_slice())
        .map(SecretKey)
        .map_err(|_| KeyFileError::Malformed(path.to_path_buf()));
    raw.zeroize();
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch folder under `target/`, unique per call. Tests never write to `/tmp`.
    fn scratch_dir(label: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/unit-secrets")
            .join(format!("{label}-{}", Uuid::now_v7()));
        fs::create_dir_all(&dir).expect("the scratch folder");
        dir
    }

    fn cipher() -> Cipher {
        Cipher::new(&SecretKey([7; MASTER_KEY_BYTES]))
    }

    #[test]
    fn a_sealed_key_opens_only_in_the_place_it_was_sealed_for() {
        let cipher = cipher();
        let row = Uuid::now_v7();
        let aad = field_aad("model_connections", row, "api_key");
        let sealed = cipher.seal(&aad, b"sk-test-value-1234").expect("sealed");

        let opened = cipher
            .open(&aad, &sealed.nonce, &sealed.ciphertext)
            .expect("opens in its own place");
        assert_eq!(opened.as_str(), "sk-test-value-1234");

        let other_row = field_aad("model_connections", Uuid::now_v7(), "api_key");
        assert!(
            cipher
                .open(&other_row, &sealed.nonce, &sealed.ciphertext)
                .is_err()
        );
        let other_field = field_aad("model_connections", row, "label");
        assert!(
            cipher
                .open(&other_field, &sealed.nonce, &sealed.ciphertext)
                .is_err()
        );
    }

    #[test]
    fn a_damaged_value_or_another_key_does_not_open() {
        let cipher = cipher();
        let aad = field_aad("model_connections", Uuid::now_v7(), "api_key");
        let sealed = cipher.seal(&aad, b"sk-test-value-1234").expect("sealed");

        let mut damaged = sealed.ciphertext.clone();
        damaged[0] ^= 1;
        assert!(cipher.open(&aad, &sealed.nonce, &damaged).is_err());

        let other = Cipher::new(&SecretKey([9; MASTER_KEY_BYTES]));
        assert!(other.open(&aad, &sealed.nonce, &sealed.ciphertext).is_err());
        assert!(
            cipher
                .open(&aad, &sealed.nonce[..23], &sealed.ciphertext)
                .is_err()
        );
    }

    #[test]
    fn the_same_key_sealed_twice_gives_different_ciphertexts() {
        let cipher = cipher();
        let aad = field_aad("model_connections", Uuid::now_v7(), "api_key");

        let first = cipher.seal(&aad, b"sk-same-value").expect("sealed");
        let second = cipher.seal(&aad, b"sk-same-value").expect("sealed");

        assert_ne!(first.nonce, second.nonce, "a fresh nonce for each value");
        assert_ne!(first.ciphertext, second.ciphertext);
    }

    #[test]
    fn the_debug_output_of_key_material_shows_none_of_it() {
        let master = SecretKey([0x41; MASTER_KEY_BYTES]);
        let key = ApiKey::new("sk-visible-secret-value".to_owned());

        let shown = format!("{master:?} {key:?}");

        assert!(shown.contains("<redacted>"), "{shown}");
        assert!(!shown.contains("AAAA"), "{shown}");
        assert!(!shown.contains("sk-visible-secret-value"), "{shown}");
    }

    #[test]
    fn the_hint_is_the_last_four_characters() {
        assert_eq!(hint_of("sk-ant-api03-wxyz"), "wxyz");
        assert_eq!(hint_of("abc"), "abc");
        assert_eq!(ApiKey::new("0123456789".to_owned()).hint(), "6789");
    }

    #[test]
    fn a_master_key_must_be_thirty_two_bytes_of_base64() {
        let valid = STANDARD.encode([5_u8; MASTER_KEY_BYTES]);
        assert!(SecretKey::from_base64(&valid).is_ok());
        assert!(
            SecretKey::from_base64(&format!("  {valid}  ")).is_ok(),
            "trimmed"
        );

        let short = STANDARD.encode([5_u8; 31]);
        let short_reason = SecretKey::from_base64(&short).expect_err("31 bytes");
        assert!(short_reason.contains("31 bytes"), "{short_reason}");
        assert_eq!(
            SecretKey::from_base64("not base64 !!").expect_err("not base64"),
            "it is not base64"
        );
    }

    #[test]
    fn the_key_file_is_created_once_and_never_replaced() {
        let dir = scratch_dir("key-file");
        let path = dir.join(KEY_FILE_NAME);

        let (first, created) = load_or_create_key_file(&path).expect("created");
        assert!(created);
        let bytes = fs::read(&path).expect("the file exists");
        assert_eq!(bytes.len(), MASTER_KEY_BYTES);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("metadata").permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "mode 0600");
        }

        let (second, created_again) = load_or_create_key_file(&path).expect("read");
        assert!(!created_again, "the existing file is read, not created");
        let probe = Cipher::new(&second).seal(b"aad", b"value").expect("sealed");
        assert!(
            Cipher::new(&first)
                .open(b"aad", &probe.nonce, &probe.ciphertext)
                .is_ok(),
            "the same master key"
        );
        assert_eq!(
            fs::read(&path).expect("still there"),
            bytes,
            "never overwritten"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_file_of_the_wrong_size_stops_the_start_and_is_kept() {
        let dir = scratch_dir("key-file-bad");
        let path = dir.join(KEY_FILE_NAME);
        fs::write(&path, [1_u8; 12]).expect("written");

        let err = load_or_create_key_file(&path).expect_err("a malformed file is refused");

        assert!(matches!(err, KeyFileError::Malformed(_)), "{err}");
        assert_eq!(fs::read(&path).expect("kept").len(), 12, "never replaced");
        let _ = fs::remove_dir_all(&dir);
    }
}

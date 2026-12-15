//! Encrypted vault primitives: passphrase-wrapped data keys and
//! per-file blob encryption.
//!
//! Model (ported from the previous Hippocodex build's `encryption.rs`):
//! each vault workspace owns a random 256-bit data key. The key is
//! wrapped with an Argon2id-derived wrapping key (XChaCha20-Poly1305)
//! and stored in `vault.json` beside the ciphertext — the passphrase
//! and the data key themselves are never stored. From the data key,
//! HKDF derives independent subkeys: the SQLCipher database key
//! (bound to the workspace id) and the blob encryption key.
//!
//! Blob files (documents and note attachments) are encrypted whole
//! with XChaCha20-Poly1305 under the blob key, with the workspace id
//! and a per-file context (content-hash digest for library blobs,
//! filename for attachments) bound as AAD — a ciphertext copied into
//! another vault, or renamed to a different hash, will not decrypt.
//! Encrypted blobs carry an `HCBL` header so readers can tell them
//! apart from plaintext during conversion (and vice versa).
//!
//! This module is also the canonical home of the shared passphrase /
//! blob-encryption primitives used by the Hippobundle adapter
//! (`crate::bundle_crypto`) for encrypted bundles (`wrap_data_key`,
//! `encrypt_blob_framed`, `opaque_blob_id`): one implementation, two
//! wire-format adapters
//! (vault `vault.json` hex envelope + workspace-bound blob AAD here;
//! bundle camelCase envelope + legacy context AAD there).

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

const ENVELOPE_VERSION: u32 = 1;
const KDF_PROFILE: u32 = 1;
const SALT_BYTES: usize = 16;
pub const KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 24;
const ARGON2_MEMORY_KIB: u32 = 64 * 1024;
const ARGON2_ITERATIONS: u32 = 3;
const ARGON2_LANES: u32 = 1;
const MIN_PASSPHRASE_CHARS: usize = 12;
const MAX_PASSPHRASE_BYTES: usize = 1024;
const ENVELOPE_AAD: &[u8] = b"hippocodex-vault-key:v1";
pub const BLOB_FORMAT_VERSION: u8 = 1;
pub const BLOB_MAGIC: &[u8; 4] = b"HCBL";
const BLOB_HEADER_BYTES: usize = BLOB_MAGIC.len() + 1 + NONCE_BYTES;
pub const BLOB_ENCRYPTION_KEY_INFO: &[u8] = b"hippocodex-blob-encryption-key:v1";
const BLOB_ID_KEY_INFO: &[u8] = b"hippocodex-blob-id-key:v1";
const DATABASE_KEY_INFO: &[u8] = b"hippocodex-sqlcipher-key:v1";
pub const BLOB_AAD: &[u8] = b"hippocodex-blob:v1\0";
const BLOB_ID_AAD: &[u8] = b"hippocodex-blob-id:v1\0";
type HmacSha256 = Hmac<Sha256>;

/// Public metadata required to unlock a random per-vault data key.
/// Safe to store beside ciphertext (= `vault.json`); it contains
/// neither the passphrase nor the plaintext data key.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VaultKeyEnvelope {
    pub format_version: u32,
    pub kdf_profile: u32,
    /// Hex-encoded Argon2 salt (16 bytes).
    pub salt_hex: String,
    /// Hex-encoded XChaCha nonce (24 bytes).
    pub nonce_hex: String,
    /// Hex-encoded wrapped data key (32-byte key + 16-byte AEAD tag).
    pub wrapped_key_hex: String,
}

impl VaultKeyEnvelope {
    /// Create an envelope and a fresh random 256-bit vault data key.
    pub fn create(passphrase: &str) -> Result<(Self, Zeroizing<[u8; KEY_BYTES]>), String> {
        validate_new_passphrase(passphrase)?;
        let mut data_key = Zeroizing::new([0_u8; KEY_BYTES]);
        fill_random(&mut *data_key)?;
        let envelope = Self::wrap(passphrase, &data_key)?;
        Ok((envelope, data_key))
    }

    /// Recover the vault data key. Wrong passphrases and damaged
    /// envelopes intentionally produce the same error.
    pub fn unlock(&self, passphrase: &str) -> Result<Zeroizing<[u8; KEY_BYTES]>, String> {
        self.validate()?;
        let salt: [u8; SALT_BYTES] = decode_hex_array(&self.salt_hex)?;
        let nonce: [u8; NONCE_BYTES] = decode_hex_array(&self.nonce_hex)?;
        let wrapped = decode_hex_vec(&self.wrapped_key_hex)?;
        unwrap_data_key(passphrase, &salt, &nonce, &wrapped)
    }

    /// Re-wrap the same vault key under a new passphrase.
    pub fn change_passphrase(&self, old: &str, new: &str) -> Result<Self, String> {
        validate_new_passphrase(new)?;
        let data_key = self.unlock(old)?;
        Self::wrap(new, &data_key)
    }

    fn wrap(passphrase: &str, data_key: &[u8; KEY_BYTES]) -> Result<Self, String> {
        let wrapped = wrap_data_key(passphrase, data_key)?;
        Ok(Self {
            format_version: ENVELOPE_VERSION,
            kdf_profile: KDF_PROFILE,
            salt_hex: hex::encode(wrapped.salt),
            nonce_hex: hex::encode(wrapped.nonce),
            wrapped_key_hex: hex::encode(wrapped.wrapped),
        })
    }

    fn validate(&self) -> Result<(), String> {
        if self.format_version != ENVELOPE_VERSION || self.kdf_profile != KDF_PROFILE {
            return Err("The vault key envelope uses an unsupported format.".into());
        }
        Ok(())
    }
}

/// Fresh random 256-bit data key (never persisted except wrapped).
pub fn new_data_key() -> Result<Zeroizing<[u8; KEY_BYTES]>, String> {
    let mut data_key = Zeroizing::new([0_u8; KEY_BYTES]);
    fill_random(&mut *data_key)?;
    Ok(data_key)
}

/// A data key wrapped under a passphrase: Argon2id-derived wrapping key,
/// XChaCha20-Poly1305 with [`ENVELOPE_AAD`]. Wire-format agnostic — the
/// vault envelope hex-encodes these fields; the Hippobundle envelope
/// carries them as byte arrays.
pub struct WrappedDataKey {
    pub salt: [u8; SALT_BYTES],
    pub nonce: [u8; NONCE_BYTES],
    pub wrapped: Vec<u8>,
}

/// Wrap `data_key` under `passphrase` (must satisfy the new-passphrase
/// policy: ≥12 chars, ≤1024 bytes).
pub fn wrap_data_key(
    passphrase: &str,
    data_key: &[u8; KEY_BYTES],
) -> Result<WrappedDataKey, String> {
    validate_new_passphrase(passphrase)?;
    let salt = random_array::<SALT_BYTES>()?;
    let nonce = random_array::<NONCE_BYTES>()?;
    let wrapping_key = derive_wrapping_key(passphrase, &salt)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&wrapping_key[..])
        .map_err(|_| "Could not initialize vault key protection.".to_string())?;
    let wrapped = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: data_key,
                aad: ENVELOPE_AAD,
            },
        )
        .map_err(|_| "Could not protect the vault data key.".to_string())?;
    Ok(WrappedDataKey {
        salt,
        nonce,
        wrapped,
    })
}

/// Recover a data key wrapped by [`wrap_data_key`]. Wrong passphrases
/// and damaged wrappings intentionally produce the same error.
pub fn unwrap_data_key(
    passphrase: &str,
    salt: &[u8; SALT_BYTES],
    nonce: &[u8; NONCE_BYTES],
    wrapped: &[u8],
) -> Result<Zeroizing<[u8; KEY_BYTES]>, String> {
    validate_unlock_passphrase(passphrase)?;
    let wrapping_key = derive_wrapping_key(passphrase, salt)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&wrapping_key[..])
        .map_err(|_| "Could not initialize vault key protection.".to_string())?;
    let plaintext = cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: wrapped,
                aad: ENVELOPE_AAD,
            },
        )
        .map_err(|_| "The passphrase is incorrect or the key envelope is damaged.".to_string())?;
    let plaintext = Zeroizing::new(plaintext);
    let key_bytes: &[u8; KEY_BYTES] = plaintext
        .as_slice()
        .try_into()
        .map_err(|_| "The passphrase is incorrect or the key envelope is damaged.".to_string())?;
    let mut data_key = Zeroizing::new([0_u8; KEY_BYTES]);
    data_key.copy_from_slice(key_bytes);
    Ok(data_key)
}

/// Encrypt with the shared HCBL framing: HKDF subkey (`hkdf_salt` is the
/// HKDF salt string, `info` the purpose label) + caller-built AAD.
/// Vault blobs and Hippobundle blobs differ only in salt/AAD layout.
pub fn encrypt_blob_framed(
    data_key: &[u8; KEY_BYTES],
    hkdf_salt: &str,
    info: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let encryption_key = derive_subkey(data_key, hkdf_salt, info)?;
    let nonce = random_array::<NONCE_BYTES>()?;
    let cipher = XChaCha20Poly1305::new_from_slice(&encryption_key[..])
        .map_err(|_| "Could not initialize stored-copy encryption.".to_string())?;
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| "Could not encrypt the stored copy.".to_string())?;
    let mut encoded = Vec::with_capacity(BLOB_HEADER_BYTES + ciphertext.len());
    encoded.extend_from_slice(BLOB_MAGIC);
    encoded.push(BLOB_FORMAT_VERSION);
    encoded.extend_from_slice(&nonce);
    encoded.extend_from_slice(&ciphertext);
    Ok(encoded)
}

/// Decrypt a blob produced by [`encrypt_blob_framed`] with the same
/// salt/info/AAD. Any mismatch is one error.
pub fn decrypt_blob_framed(
    data_key: &[u8; KEY_BYTES],
    hkdf_salt: &str,
    info: &[u8],
    aad: &[u8],
    encoded: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    if !is_encrypted_blob(encoded) || encoded.len() < BLOB_HEADER_BYTES + 16 {
        return Err("The stored copy uses an unsupported encrypted format.".into());
    }
    let nonce_start = BLOB_MAGIC.len() + 1;
    let nonce_end = nonce_start + NONCE_BYTES;
    let encryption_key = derive_subkey(data_key, hkdf_salt, info)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&encryption_key[..])
        .map_err(|_| "Could not initialize stored-copy encryption.".to_string())?;
    cipher
        .decrypt(
            XNonce::from_slice(&encoded[nonce_start..nonce_end]),
            Payload {
                msg: &encoded[nonce_end..],
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| "The encrypted stored copy is damaged or belongs to another vault.".into())
}

/// Keyed, non-secret archive name for an encrypted bundle blob: HMAC of
/// the content digest under an HKDF-derived id key. Stable per (key,
/// context, hash), reveals nothing about the plaintext hash.
pub fn opaque_blob_id(
    data_key: &[u8; KEY_BYTES],
    context: &str,
    content_hash: &str,
) -> Result<String, String> {
    let context = validate_context(context)?;
    let digest = decode_content_hash(content_hash)?;
    let id_key = derive_subkey(data_key, context, BLOB_ID_KEY_INFO)?;
    let mut mac = <HmacSha256 as Mac>::new_from_slice(&id_key[..])
        .map_err(|_| "Could not derive a protected blob identifier.".to_string())?;
    mac.update(BLOB_ID_AAD);
    mac.update(&digest);
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// SQLCipher key for a vault database, derived from the data key and
/// bound to the workspace id (a database copied to another workspace
/// id cannot be opened with this workspace's key).
pub fn derive_database_key(
    data_key: &[u8; KEY_BYTES],
    workspace_id: &str,
) -> Result<Zeroizing<[u8; KEY_BYTES]>, String> {
    let workspace_id = validate_workspace_id(workspace_id)?;
    derive_subkey(data_key, workspace_id, DATABASE_KEY_INFO)
}

/// True when `bytes` carry the HCBL encrypted-blob header.
pub fn is_encrypted_blob(bytes: &[u8]) -> bool {
    bytes.len() >= BLOB_HEADER_BYTES
        && &bytes[..BLOB_MAGIC.len()] == BLOB_MAGIC
        && bytes[BLOB_MAGIC.len()] == BLOB_FORMAT_VERSION
}

/// Encrypt one stored file. `context` is bound into the AEAD as AAD
/// (the content-hash digest for library blobs, the filename for
/// attachments), so ciphertext cannot be transplanted between files.
pub fn encrypt_blob(
    data_key: &[u8; KEY_BYTES],
    workspace_id: &str,
    context: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let workspace_id = validate_workspace_id(workspace_id)?;
    let aad = blob_aad(workspace_id, context);
    encrypt_blob_framed(
        data_key,
        workspace_id,
        BLOB_ENCRYPTION_KEY_INFO,
        &aad,
        plaintext,
    )
}

/// Decrypt a blob produced by [`encrypt_blob`]. Any mismatch (wrong
/// key, wrong workspace, wrong context, tampering) is one error.
pub fn decrypt_blob(
    data_key: &[u8; KEY_BYTES],
    workspace_id: &str,
    context: &[u8],
    encoded: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let workspace_id = validate_workspace_id(workspace_id)?;
    let aad = blob_aad(workspace_id, context);
    decrypt_blob_framed(
        data_key,
        workspace_id,
        BLOB_ENCRYPTION_KEY_INFO,
        &aad,
        encoded,
    )
}

/// Raw digest bytes of a content hash — the blob AAD context used by
/// [`encrypt_document_blob`]. Exposed so bulk converters can encrypt
/// with [`encrypt_blob`] directly.
pub fn content_digest(content_hash: &str) -> Result<[u8; 32], String> {
    decode_content_hash(content_hash)
}

/// Encrypt a library blob, binding the content hash (as raw digest
/// bytes) so the ciphertext cannot be renamed to another document.
pub fn encrypt_document_blob(
    data_key: &[u8; KEY_BYTES],
    workspace_id: &str,
    content_hash: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let digest = decode_content_hash(content_hash)?;
    encrypt_blob(data_key, workspace_id, &digest, plaintext)
}

/// Decrypt a library blob produced by [`encrypt_document_blob`].
pub fn decrypt_document_blob(
    data_key: &[u8; KEY_BYTES],
    workspace_id: &str,
    content_hash: &str,
    encoded: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let digest = decode_content_hash(content_hash)?;
    decrypt_blob(data_key, workspace_id, &digest, encoded)
}

fn derive_subkey(
    data_key: &[u8; KEY_BYTES],
    workspace_id: &str,
    info: &[u8],
) -> Result<Zeroizing<[u8; KEY_BYTES]>, String> {
    let hkdf = Hkdf::<Sha256>::new(Some(workspace_id.as_bytes()), data_key);
    let mut key = Zeroizing::new([0_u8; KEY_BYTES]);
    hkdf.expand(info, &mut *key)
        .map_err(|_| "Could not derive stored-copy encryption keys.".to_string())?;
    Ok(key)
}

fn validate_identifier<'a>(value: &'a str, error: &str) -> Result<&'a str, String> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(error.to_string());
    }
    Ok(value)
}

pub fn validate_workspace_id(workspace_id: &str) -> Result<&str, String> {
    validate_identifier(
        workspace_id,
        "The workspace ID is invalid for stored-copy encryption.",
    )
}

/// Bundle encryption contexts double as HKDF salts and AAD components;
/// keep them identifier-like (same rule as workspace IDs).
pub fn validate_context(context: &str) -> Result<&str, String> {
    validate_identifier(context, "The encryption context is invalid.")
}

fn decode_content_hash(content_hash: &str) -> Result<[u8; 32], String> {
    let decoded = hex::decode(content_hash)
        .map_err(|_| "The stored copy has an invalid content hash.".to_string())?;
    decoded
        .try_into()
        .map_err(|_| "The stored copy has an invalid content hash.".to_string())
}

fn blob_aad(workspace_id: &str, context: &[u8]) -> Vec<u8> {
    let mut aad =
        Vec::with_capacity(BLOB_AAD.len() + 1 + 2 + workspace_id.len() + 4 + context.len());
    aad.extend_from_slice(BLOB_AAD);
    aad.push(BLOB_FORMAT_VERSION);
    aad.extend_from_slice(&(workspace_id.len() as u16).to_be_bytes());
    aad.extend_from_slice(workspace_id.as_bytes());
    aad.extend_from_slice(&(context.len() as u32).to_be_bytes());
    aad.extend_from_slice(context);
    aad
}

fn derive_wrapping_key(
    passphrase: &str,
    salt: &[u8; SALT_BYTES],
) -> Result<Zeroizing<[u8; KEY_BYTES]>, String> {
    let params = Params::new(
        ARGON2_MEMORY_KIB,
        ARGON2_ITERATIONS,
        ARGON2_LANES,
        Some(KEY_BYTES),
    )
    .map_err(|_| "Could not configure vault key protection.".to_string())?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut wrapping_key = Zeroizing::new([0_u8; KEY_BYTES]);
    argon2
        .hash_password_into(passphrase.as_bytes(), salt, &mut *wrapping_key)
        .map_err(|_| "Could not derive the vault wrapping key.".to_string())?;
    Ok(wrapping_key)
}

pub fn validate_new_passphrase(passphrase: &str) -> Result<(), String> {
    validate_unlock_passphrase(passphrase)?;
    if passphrase.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(format!(
            "Use a passphrase with at least {MIN_PASSPHRASE_CHARS} characters."
        ));
    }
    Ok(())
}

pub fn validate_unlock_passphrase(passphrase: &str) -> Result<(), String> {
    if passphrase.is_empty() {
        return Err("The passphrase cannot be empty.".into());
    }
    if passphrase.len() > MAX_PASSPHRASE_BYTES {
        return Err("The passphrase is too long.".into());
    }
    Ok(())
}

fn random_array<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0_u8; N];
    fill_random(&mut bytes)?;
    Ok(bytes)
}

fn fill_random(bytes: &mut [u8]) -> Result<(), String> {
    getrandom::getrandom(bytes)
        .map_err(|error| format!("Could not obtain secure random bytes: {error}"))
}

fn decode_hex_array<const N: usize>(hex_str: &str) -> Result<[u8; N], String> {
    let decoded = decode_hex_vec(hex_str)?;
    decoded
        .try_into()
        .map_err(|_| "The vault key envelope is damaged.".to_string())
}

fn decode_hex_vec(hex_str: &str) -> Result<Vec<u8>, String> {
    hex::decode(hex_str).map_err(|_| "The vault key envelope is damaged.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_PASSPHRASE: &str = "correct horse battery staple";

    #[test]
    fn wraps_random_key_and_round_trips() {
        let (envelope, key) = VaultKeyEnvelope::create(TEST_PASSPHRASE).unwrap();
        let encoded = serde_json::to_vec(&envelope).unwrap();
        let decoded: VaultKeyEnvelope = serde_json::from_slice(&encoded).unwrap();
        let unlocked = decoded.unlock(TEST_PASSPHRASE).unwrap();
        assert_eq!(&*unlocked, &*key);
        assert!(decoded.unlock("wrong passphrase").is_err());
        assert!(VaultKeyEnvelope::create("short").is_err());
    }

    #[test]
    fn change_passphrase_rewraps_same_key() {
        let (envelope, key) = VaultKeyEnvelope::create(TEST_PASSPHRASE).unwrap();
        let changed = envelope
            .change_passphrase(TEST_PASSPHRASE, "a brand new passphrase")
            .unwrap();
        assert_eq!(&*changed.unlock("a brand new passphrase").unwrap(), &*key);
        assert!(changed.unlock(TEST_PASSPHRASE).is_err());
    }

    #[test]
    fn blob_round_trip_binds_workspace_and_context() {
        let (_, key) = VaultKeyEnvelope::create(TEST_PASSPHRASE).unwrap();
        let hash = "a".repeat(64);
        let encoded = encrypt_document_blob(&key, "workspace-a", &hash, b"stored bytes").unwrap();
        assert!(is_encrypted_blob(&encoded));
        assert_eq!(
            &*decrypt_document_blob(&key, "workspace-a", &hash, &encoded).unwrap(),
            b"stored bytes"
        );
        // Wrong workspace, wrong hash context, and tampering all fail.
        assert!(decrypt_document_blob(&key, "workspace-b", &hash, &encoded).is_err());
        assert!(decrypt_document_blob(&key, "workspace-a", &"b".repeat(64), &encoded).is_err());
        let mut tampered = encoded.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(decrypt_document_blob(&key, "workspace-a", &hash, &tampered).is_err());
    }

    #[test]
    fn opaque_blob_id_is_stable_and_context_separated() {
        let (_, key) = VaultKeyEnvelope::create(TEST_PASSPHRASE).unwrap();
        let hash = "a".repeat(64);
        let id1 = opaque_blob_id(&key, "hippobundle", &hash).unwrap();
        let id2 = opaque_blob_id(&key, "hippobundle", &hash).unwrap();
        let id3 = opaque_blob_id(&key, "other-context", &hash).unwrap();
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
        assert_ne!(id1, hash);
    }
}

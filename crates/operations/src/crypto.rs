//! Hippobundle passphrase cryptography: wire-format adapter over the
//! canonical primitives in `hippo_storage::vault` (Argon2id wrapping,
//! HKDF subkeys, HCBL XChaCha20-Poly1305 framing, opaque blob ids).
//!
//! Two bundle-specific formats are preserved byte-for-byte so existing
//! encrypted Hippobundles keep importing:
//! - the envelope is camelCase JSON with byte-array fields
//!   (`salt`/`nonce`/`wrappedKey`), unlike the vault's hex `vault.json`;
//! - blob AAD is the legacy layout
//!   `BLOB_AAD || version || u16be(context.len) || context || digest`
//!   (no context-length suffix), unlike the vault layout.
//!
//! Everything else delegates to `hippo_storage::vault`.

use hippo_storage::vault;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

pub use hippo_storage::vault::{KEY_BYTES, opaque_blob_id, validate_context};

/// Public metadata required to unlock a random bundle data key. Safe to
/// store beside ciphertext; contains neither passphrase nor plaintext key.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VaultKeyEnvelope {
    format_version: u32,
    kdf_profile: u32,
    salt: [u8; 16],
    nonce: [u8; 24],
    wrapped_key: Vec<u8>,
}

const ENVELOPE_VERSION: u32 = 1;
const KDF_PROFILE: u32 = 1;

impl VaultKeyEnvelope {
    /// Create an envelope and a fresh random 256-bit data key.
    pub fn create(passphrase: &str) -> Result<(Self, Zeroizing<[u8; KEY_BYTES]>), String> {
        let data_key = vault::new_data_key()?;
        let envelope = Self::wrap(passphrase, &data_key)?;
        Ok((envelope, data_key))
    }

    /// Recover the data key. Wrong passphrases and modified envelopes
    /// intentionally produce the same error.
    pub fn unlock(&self, passphrase: &str) -> Result<Zeroizing<[u8; KEY_BYTES]>, String> {
        self.validate()?;
        vault::unwrap_data_key(passphrase, &self.salt, &self.nonce, &self.wrapped_key)
    }

    pub fn validate_format(&self) -> Result<(), String> {
        self.validate()
    }

    fn validate(&self) -> Result<(), String> {
        if self.format_version != ENVELOPE_VERSION
            || self.kdf_profile != KDF_PROFILE
            || self.wrapped_key.len() != KEY_BYTES + 16
        {
            return Err("The vault key envelope uses an unsupported format.".into());
        }
        Ok(())
    }

    fn wrap(passphrase: &str, data_key: &[u8; KEY_BYTES]) -> Result<Self, String> {
        let wrapped = vault::wrap_data_key(passphrase, data_key)?;
        Ok(Self {
            format_version: ENVELOPE_VERSION,
            kdf_profile: KDF_PROFILE,
            salt: wrapped.salt,
            nonce: wrapped.nonce,
            wrapped_key: wrapped.wrapped,
        })
    }
}

pub fn encrypt_blob(
    data_key: &[u8; KEY_BYTES],
    context: &str,
    content_hash: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let context = validate_context(context)?;
    let digest = vault::content_digest(content_hash)?;
    let aad = legacy_blob_aad(context, &digest);
    vault::encrypt_blob_framed(
        data_key,
        context,
        vault::BLOB_ENCRYPTION_KEY_INFO,
        &aad,
        plaintext,
    )
}

pub fn decrypt_blob(
    data_key: &[u8; KEY_BYTES],
    context: &str,
    content_hash: &str,
    encoded: &[u8],
) -> Result<Zeroizing<Vec<u8>>, String> {
    let context = validate_context(context)?;
    let digest = vault::content_digest(content_hash)?;
    let aad = legacy_blob_aad(context, &digest);
    vault::decrypt_blob_framed(
        data_key,
        context,
        vault::BLOB_ENCRYPTION_KEY_INFO,
        &aad,
        encoded,
    )
}

/// Legacy Hippobundle blob AAD layout (see module docs). Do not
/// "align" with the vault layout — existing bundles depend on it.
fn legacy_blob_aad(context: &str, digest: &[u8; 32]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(vault::BLOB_AAD.len() + 1 + 2 + context.len() + digest.len());
    aad.extend_from_slice(vault::BLOB_AAD);
    aad.push(vault::BLOB_FORMAT_VERSION);
    aad.extend_from_slice(&(context.len() as u16).to_be_bytes());
    aad.extend_from_slice(context.as_bytes());
    aad.extend_from_slice(digest);
    aad
}

#[cfg(test)]
mod tests {
    use super::*;
    use hippo_storage::vault::{self, BLOB_MAGIC};

    const TEST_PASSPHRASE: &str = "correct horse battery staple";

    #[test]
    fn wraps_random_key_and_round_trips_serialized_envelope() {
        let (envelope, key) = VaultKeyEnvelope::create(TEST_PASSPHRASE).expect("create envelope");
        let encoded = serde_json::to_vec(&envelope).expect("serialize envelope");
        let decoded: VaultKeyEnvelope =
            serde_json::from_slice(&encoded).expect("deserialize envelope");
        let unlocked = decoded.unlock(TEST_PASSPHRASE).expect("unlock envelope");
        assert_eq!(&*unlocked, &*key);
    }

    #[test]
    fn rejects_wrong_passphrases_and_short_new_passphrases() {
        let (envelope, _) = VaultKeyEnvelope::create(TEST_PASSPHRASE).expect("create envelope");
        assert!(envelope.unlock("wrong passphrase").is_err());
        assert!(VaultKeyEnvelope::create("short").is_err());
    }

    #[test]
    fn blob_round_trip_binds_context_and_hash() {
        let (envelope, key) = VaultKeyEnvelope::create(TEST_PASSPHRASE).expect("create envelope");
        let _ = envelope;
        let hash = "a".repeat(64);
        let encoded = encrypt_blob(&key, "hippobundle", &hash, b"payload").expect("encrypt");
        assert!(encoded.starts_with(BLOB_MAGIC));
        let decoded = decrypt_blob(&key, "hippobundle", &hash, &encoded).expect("decrypt");
        assert_eq!(&*decoded, b"payload");
        // Wrong content hash (different AAD) must fail authentication.
        assert!(decrypt_blob(&key, "hippobundle", &"b".repeat(64), &encoded).is_err());
        // Opaque ids are stable and context-separated.
        let id1 = opaque_blob_id(&key, "hippobundle", &hash).expect("opaque id");
        let id2 = opaque_blob_id(&key, "hippobundle", &hash).expect("opaque id");
        let id3 = opaque_blob_id(&key, "other-context", &hash).expect("opaque id");
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
        assert_ne!(id1, hash);
    }

    #[test]
    fn bundle_ciphertext_decrypts_via_storage_framed_primitives() {
        // Byte-compatibility guard: ciphertext from the bundle adapter
        // must open with the storage primitives + legacy AAD built
        // independently here, so a future refactor cannot silently
        // change the bundle format.
        let (_, key) = VaultKeyEnvelope::create(TEST_PASSPHRASE).expect("create envelope");
        let hash = "a".repeat(64);
        let encoded = encrypt_blob(&key, "hippobundle", &hash, b"payload").expect("encrypt");
        let digest = vault::content_digest(&hash).expect("digest");
        let mut aad = Vec::new();
        aad.extend_from_slice(vault::BLOB_AAD);
        aad.push(vault::BLOB_FORMAT_VERSION);
        aad.extend_from_slice(&("hippobundle".len() as u16).to_be_bytes());
        aad.extend_from_slice(b"hippobundle");
        aad.extend_from_slice(&digest);
        let decoded = vault::decrypt_blob_framed(
            &key,
            "hippobundle",
            vault::BLOB_ENCRYPTION_KEY_INFO,
            &aad,
            &encoded,
        )
        .expect("storage-side decrypt");
        assert_eq!(&*decoded, b"payload");
    }
}

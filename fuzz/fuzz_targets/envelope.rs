//! Fuzz both key-envelope JSON formats (Hippobundle camelCase byte
//! arrays; vault hex fields). Deserialization and format validation
//! must reject garbage cheaply; `unlock` additionally runs Argon2id
//! only for envelopes that pass version/length validation, so a
//! fixed wrong passphrase is safe to attempt here.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(envelope) =
        serde_json::from_slice::<hippo_storage::bundle_crypto::VaultKeyEnvelope>(data)
    {
        let _ = envelope.validate_format();
        let _ = envelope.unlock("fuzz passphrase value");
    }
    if let Ok(envelope) =
        serde_json::from_slice::<hippo_storage::vault::VaultKeyEnvelope>(data)
    {
        let _ = envelope.unlock("fuzz passphrase value");
    }
});

//! Operations: portable library bundles (Hippobundle) and the passphrase
//! cryptography that protects them.
//!
//! The container mirrors the reference build's mature format: one ZIP per
//! backup with `envelope.json` + encrypted `manifest.enc` + keyed encrypted
//! blobs when a passphrase is given, or a plaintext `manifest.json` plus
//! hash-named blobs when it is not. The inner manifest schema is this
//! build's v1 (documents with children); importing *old-app* bundles
//! additionally needs a manifest translation layer (not yet implemented).

pub mod bundle;
pub mod crypto;

pub use bundle::{
    BlobHooks, BlobReadFn, BlobWriteFn, ExportReport, ImportReport, export_bundle,
    export_bundle_with_hooks, import_bundle, import_bundle_with_hooks,
};

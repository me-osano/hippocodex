//! Fuzz the guarded ZIP boundary: central-directory validation,
//! compression-ratio/size caps, and bounded inflation of allow-listed
//! parts (`hippo_document::zipguard::extract_parts`).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Allow every part: the caps in extract_parts are the only thing
    // standing between hostile archives and unbounded allocation.
    let _ = hippo_document::zipguard::extract_parts(data, "fuzz package", &|_| true, &[]);
});

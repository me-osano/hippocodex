//! Fuzz the library-search query parser/translator and the
//! provenance chunker over arbitrary text.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    if let Ok(expr) = hippo_storage::search_query::parse_query(&text) {
        let _ = hippo_storage::search_query::translate(&expr);
        let _ = hippo_storage::search_query::simple_terms(&expr);
    }
    let _ = hippo_storage::search_query::tokens_of(&text);
    let _ = hippo_storage::chunks::chunk_page("fuzz", 0, &text);
});

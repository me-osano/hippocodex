//! Fuzz the bounded text formats: CSV/TSV table parsing and HTML
//! text-block extraction (never markup injection).
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let table = hippo_document::parse_csv_auto(&text);
    let _ = hippo_document::table_to_text(&table);
    let _ = hippo_document::parse_html_blocks(&text);
    let _ = hippo_document::formats::detect_csv_delimiter(&text);
});

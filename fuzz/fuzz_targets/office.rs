//! Fuzz the Office/EPUB text parsers behind the ZIP guard. The first
//! byte selects the parser so one target covers all four packages.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let (selector, body) = match data.split_first() {
        Some((&b, rest)) => (b % 4, rest),
        None => return,
    };
    match selector {
        0 => {
            let _ = hippo_document::parse_docx(body);
        }
        1 => {
            let _ = hippo_document::parse_xlsx(body);
        }
        2 => {
            let _ = hippo_document::parse_pptx_model(body);
        }
        _ => {
            let _ = hippo_document::parse_epub(body);
        }
    }
});

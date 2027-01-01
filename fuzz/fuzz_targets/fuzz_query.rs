#![no_main]
use libfuzzer_sys::fuzz_target;
use shoebox_search::query::{parse, ParseContext, Vocabulary};
fuzz_target!(|data: &[u8]| {
    let _ = parse(&String::from_utf8_lossy(data), &Vocabulary::new(), &ParseContext { now: shoebox_core::Timestamp(0), zone: shoebox_search::Zone::UTC, southern: false });
});

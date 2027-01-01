#![no_main]
use libfuzzer_sys::fuzz_target;
use shoebox_core::codec::Record;
use shoebox_core::model::PhotoRecord;
fuzz_target!(|data: &[u8]| { let _ = PhotoRecord::decode(data); });

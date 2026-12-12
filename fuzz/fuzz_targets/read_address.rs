// read_address / write_address (jj1... Bech32m). Invariants: anything accepted re-encodes to the trimmed, lower-cased input;
// every 88-char address round-trips.
#![no_main]
use jj_core::services::{read_address, write_address};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        if let Some(a) = read_address(s) {
            assert_eq!(write_address(&a).as_deref(), Some(s.trim().to_lowercase().as_str()), "accepted {:?}", s);
        }
        let _ = write_address(s);
    }
    if data.len() >= 32 {
        let raw = format!("302a300506032b6570032100{}", hex::encode(&data[..32]));
        let j = write_address(&raw).expect("a valid 88-char address encodes");
        assert_eq!(read_address(&j).as_deref(), Some(raw.as_str()));
        assert_eq!(read_address(&j.to_uppercase()).as_deref(), Some(raw.as_str()));
    }
});

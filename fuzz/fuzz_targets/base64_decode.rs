// base64_decode (file and site uploads). Invariants: decode(encode(b)) == b; output length bound for any text.
#![no_main]
use jj_core::services::{base64_decode, base64_encode};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    let out = base64_decode(&s);
    assert!(out.len() <= s.len() * 3 / 4 + 1);
    assert_eq!(base64_decode(&base64_encode(data)), data);
});

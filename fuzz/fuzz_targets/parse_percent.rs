// parse_percent (URL path decoding on the site gateway). Invariants: no '%' -> unchanged; never longer than the input;
// full percent-encoding round-trips.
#![no_main]
use jj_core::services::parse_percent;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let out = parse_percent(s);
        if !s.contains('%') { assert_eq!(out.as_deref(), Some(s)); }
        if let Some(o) = &out { assert!(o.len() <= s.len()); }
        let enc: String = s.bytes().map(|b| format!("%{:02X}", b)).collect();
        assert_eq!(parse_percent(&enc).as_deref(), Some(s));
    }
});

// open_keystore (wallet keystore file: scrypt + AES-256-GCM). Raw JSON input. The scrypt cost is read from the file itself
// (memory = 128 * r * N bytes), so N, r and p are capped here to keep libFuzzer inside its memory limit; the cap is a harness limit,
// not a claim that larger values are invalid. Invariant: no panic.
#![no_main]
use jj_core::wallet::open_keystore;
use libfuzzer_sys::fuzz_target;
#[path = "../common.rs"]
mod common;

fuzz_target!(|data: &[u8]| {
    let v = match common::json_of(data) { Some(v) => v, None => return };
    let k = &v["kdf"];
    if k["N"].as_u64().map(|n| n > 1024).unwrap_or(false) || k["r"].as_u64().map(|r| r > 16).unwrap_or(false) || k["p"].as_u64().map(|p| p > 4).unwrap_or(false) { return; }
    let _ = open_keystore(&v, "fuzz password");
});

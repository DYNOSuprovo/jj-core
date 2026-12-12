// open_envelope (mail / message envelopes: X25519 + HKDF + AES-256-GCM). Input byte 0: 0 = raw JSON, otherwise a structure-aware edit
// of a valid envelope. Invariant: an envelope opens to the original text or not at all.
#![no_main]
use jj_core::wallet::{derive_mailbox, open_envelope, seal_envelope};
use libfuzzer_sys::fuzz_target;
use serde_json::Value;
use std::sync::OnceLock;
#[path = "../common.rs"]
mod common;

const TEXT: &str = "{\"ic\":\"fuzz\",\"imza\":\"00\"}";
fn good() -> &'static Value {
    static G: OnceLock<Value> = OnceLock::new();
    G.get_or_init(|| { let (_, public) = derive_mailbox(&[4u8; 64], 0); seal_envelope(TEXT, &public).expect("seal") })
}

fuzz_target!(|data: &[u8]| {
    let (secret, _) = derive_mailbox(&[4u8; 64], 0);
    let m = match data.first() { None => return, Some(0) => common::json_of(&data[1..]).unwrap_or(Value::Null), Some(_) => common::edit(good(), &data[1..]) };
    let got = open_envelope(&m, &secret);
    assert!(got.is_none() || got.as_deref() == Some(TEXT), "a changed envelope opened to other text: {:?}", got);
});

// bind_decode (name bridge records). Input byte 0: 0 = raw JSON, otherwise a structure-aware edit of a valid .eth or .sol record.
// Invariants: accepted -> a bridge name, adres decodes to the returned address; the template's signature never yields the template's
// signer for another name / address / time.
#![no_main]
use jj_core::bridge::{bind_decode, bind_text, eth_address, eth_sign, is_bridge_name, sol_address, sol_sign};
use jj_core::services::{read_address, write_address};
use jj_core::wallet::account_from_seed;
use libfuzzer_sys::fuzz_target;
use serde_json::{json, Value};
use std::sync::OnceLock;
#[path = "../common.rs"]
mod common;

const T: i64 = 1_800_000_000_000;
/// (record, name, signer) for an .eth and a .sol record, and the jj1 address both bind
fn templates() -> &'static (Vec<(Value, &'static str, String)>, String) {
    static G: OnceLock<(Vec<(Value, &'static str, String)>, String)> = OnceLock::new();
    G.get_or_init(|| {
        let jj1 = write_address(&account_from_seed([3; 32]).address).unwrap();
        let (es, ss) = ("11".repeat(32), "22".repeat(32));
        let eth = json!({ "isim": "alice.eth", "adres": jj1, "zaman": T, "imza": eth_sign(&es, &bind_text("alice.eth", &jj1, T)).unwrap() });
        let sol_signer = sol_address(&ss).unwrap();
        let sol = json!({ "isim": "bob.sol", "adres": jj1, "zaman": T, "imza": sol_sign(&ss, &bind_text("bob.sol", &jj1, T)).unwrap(), "imzalayan": sol_signer });
        (vec![(eth, "alice.eth", eth_address(&es).unwrap()), (sol, "bob.sol", sol_signer)], jj1)
    })
}

fuzz_target!(|data: &[u8]| {
    let (list, jj1) = templates();
    let (rec, name, signer) = match data.first() { None => return, Some(b) => &list[(*b as usize) % list.len()] };
    let m = if data.get(1) == Some(&0) { common::json_of(&data[2..]).unwrap_or(Value::Null) } else { common::edit(rec, &data[1..]) };
    if let Ok(b) = bind_decode(&m) {
        let adres = m["adres"].as_str().expect("accepted record has a text adres");
        assert!(is_bridge_name(&b.name_) && b.time_ > 0);
        assert_eq!(read_address(adres).as_deref(), Some(b.address.as_str()));
        let same_text = b.name_ == *name && adres == jj1.as_str() && b.time_ == T;
        if !same_text { assert_ne!(&b.signer, signer, "a signature moved to {} / {} / {}", b.name_, adres, b.time_); }
    }
});

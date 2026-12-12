// verify_site (signed site manifests). Input byte 0: 0 = raw JSON, 1 = arbitrary govde text under a valid signature,
// otherwise a structure-aware edit of a valid manifest. Invariants: an accepted manifest carries a valid signature over its govde;
// with the template's signature only the template's govde is accepted; index.html present; limits respected.
#![no_main]
use jj_core::chain::sig_valid;
use jj_core::services::{content_type_ok, verify_site, FILE_LIMIT, SITE_LIMIT};
use jj_core::wallet::{account_from_seed, site_manifest};
use libfuzzer_sys::fuzz_target;
use serde_json::Value;
use std::sync::OnceLock;
#[path = "../common.rs"]
mod common;

fn good() -> &'static Value {
    static G: OnceLock<Value> = OnceLock::new();
    G.get_or_init(|| site_manifest(&account_from_seed([7; 32]), &[("index.html".to_string(), b"<h1>fuzz</h1>".to_vec()), ("a/b.css".to_string(), b"h1{}".to_vec())], 1))
}

fuzz_target!(|data: &[u8]| {
    let good = good();
    let m = match data.first() {
        None => return,
        Some(0) => common::json_of(&data[1..]).unwrap_or(Value::Null),
        Some(1) => { let mut g = good.clone(); g["govde"] = Value::String(String::from_utf8_lossy(&data[1..]).into_owned()); g }
        Some(_) => common::edit(good, &data[1..]),
    };
    if let Ok(site) = verify_site(&m) {
        let body = m["govde"].as_str().expect("accepted manifest has a text govde");
        assert!(sig_valid(&site.owner, m["imza"].as_str().unwrap_or(""), body.as_bytes()));
        if m["imza"] == good["imza"] { assert_eq!(m["govde"], good["govde"]); }
        assert!(site.files.iter().any(|f| f.path_ == "index.html"));
        assert!(site.files.iter().all(|f| f.height >= 1 && f.height <= FILE_LIMIT && content_type_ok(&f.kind)));
        assert!(site.files.iter().map(|f| f.height).sum::<usize>() <= SITE_LIMIT);
    }
});

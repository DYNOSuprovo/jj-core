//! TEST tool for comparing the Rust wallet core with the original JavaScript wallet (not the wallet itself).
//! Input is one JSON record on standard input (test words and test passwords; no secrets on the command line), output is JSON.
//!   { "is": "derive", "kelimeler", "hesap" }                -> { tohum, adres, kutu, mailEtiketi, mesajEtiketi }
//!   { "is": "keystore-write", "kelimeler", "parola" }       -> keystore record
//!   { "is": "keystore-open", "kasa", "parola" }             -> { kelimeler } or { hata }
//!   { "is": "mail-write", "kelimeler", "kutu", "konu", "metin", "zaman" } -> envelope
//!   { "is": "mail-open", "kelimeler", "zarf" }              -> { kimden, konu, metin, zaman, imzaTamam } or { hata }
//!   { "is": "tx", "kelimeler", "al", "miktar", "ucret", "sira" } -> transaction
//!   { "is": "mailbox-manifest", "kelimeler", "surum" }      -> manifest
use jj_core::wallet::*;
use serde_json::{json, Value};
use std::io::Read;

fn main() {
    let mut g = String::new();
    std::io::stdin().read_to_string(&mut g).expect("cannot read input");
    let v: Value = serde_json::from_str(&g).expect("input is not JSON");
    let s = |name: &str| v[name].as_str().unwrap_or("");
    let no = v["hesap"].as_u64().unwrap_or(0) as u32;
    let t = seed(s("kelimeler"), "");
    let output = match s("is") {
        "derive" => { let (h, (_, mailbox)) = (account(&t, no), derive_mailbox(&t, no)); json!({ "tohum": hex::encode(t), "adres": h.address, "kutu": mailbox, "mailEtiketi": mail_tag(&mailbox), "mesajEtiketi": message_tag(&mailbox, 20000), "kelimeGecerli": to_bytes_(s("kelimeler")).is_ok() }) }
        "keystore-write" => write_keystore(s("kelimeler"), s("parola"), 5).unwrap_or_else(|n| json!({ "hata": n })),
        "keystore-open" => match open_keystore(&v["kasa"], s("parola")) { Ok(k) => json!({ "kelimeler": k }), Err(n) => json!({ "hata": n }) },
        "mail-write" => write_mail(&account(&t, no), s("kutu"), s("konu"), s("metin"), v["zaman"].as_i64().unwrap_or(0)).unwrap_or_else(|| json!({ "hata": "mailbox" })),
        "mail-open" => match open_mail(&v["zarf"], &derive_mailbox(&t, no).0) { Some(m) => json!({ "kimden": m.sender, "konu": m.subject, "metin": m.text, "zaman": m.time_, "imzaTamam": m.sig_ok }), None => json!({ "hata": "open-failed" }) },
        "tx" => transfer_tx_(&account(&t, no), s("al"), v["miktar"].as_i64().unwrap_or(0), v["ucret"].as_i64().unwrap_or(0), v["sira"].as_i64().unwrap_or(0), v["ag"].as_str().filter(|a| !a.is_empty())),
        "mailbox-manifest" => mailbox_manifest(&account(&t, no), &derive_mailbox(&t, no).1, v["surum"].as_i64().unwrap_or(1)),
        _ => json!({ "hata": "unknown job" }),
    };
    println!("{}", output);
}

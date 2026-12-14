// Keystore scrypt cost bound (#37).
// Run: cargo test --release --test keystore_rules
//
// open_keystore takes scrypt N, r and p from the keystore file. Without a bound a hostile or broken file can ask for
// any cost (memory = 128 * r * N bytes, work grows with N * r * p). The wallet writes N 32768, r 8, p 1 (write_keystore,
// and the original JavaScript wallet, tests/e2e/lib/keystore.mjs), so open_keystore accepts that cost or lower and refuses more
// before any key derivation starts.
use jj_core::wallet::{self, open_keystore, write_keystore, KEYSTORE_SCRYPT_N, KEYSTORE_SCRYPT_P, KEYSTORE_SCRYPT_R};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// keystore in the wallet's format with the given scrypt cost (only used for small costs that open fast)
fn keystore_with(words: &str, password: &str, log_n: u8, r: u32, p: u32) -> Value {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    let (salt, iv) = ([9u8; 16], [3u8; 12]);
    let mut key = [0u8; 32];
    scrypt::scrypt(password.as_bytes(), &salt, &scrypt::Params::new(log_n, r, p, 32).unwrap(), &mut key).unwrap();
    let c = Aes256Gcm::new_from_slice(&key).unwrap().encrypt(Nonce::from_slice(&iv), words.as_bytes()).unwrap();
    let (data, tag) = c.split_at(c.len() - 16);
    json!({ "surum": 1, "ag": "JJ", "kdf": { "ad": "scrypt", "N": 1u64 << log_n, "r": r, "p": p, "tuz": hex::encode(salt) },
        "sifre": { "ad": "aes-256-gcm", "iv": hex::encode(iv), "veri": hex::encode(data), "etiket": hex::encode(tag) }, "adresler": [] })
}
fn with_cost(k: &Value, n: Value, r: Value, p: Value) -> Value {
    let mut o = k.clone();
    o["kdf"]["N"] = n;
    o["kdf"]["r"] = r;
    o["kdf"]["p"] = p;
    o
}

#[test]
fn the_bound_is_what_write_keystore_writes() {
    let words = wallet::from_mnemonic(&[1u8; 32]).unwrap();
    let k = write_keystore(&words, "pw", 1).expect("write");
    assert_eq!((k["kdf"]["N"].as_u64(), k["kdf"]["r"].as_u64(), k["kdf"]["p"].as_u64()), (Some(KEYSTORE_SCRYPT_N), Some(KEYSTORE_SCRYPT_R), Some(KEYSTORE_SCRYPT_P)));
    assert_eq!((KEYSTORE_SCRYPT_N, KEYSTORE_SCRYPT_R, KEYSTORE_SCRYPT_P), (32768, 8, 1));
    // a keystore the wallet wrote still opens (at the bound itself)
    assert_eq!(open_keystore(&k, "pw").as_deref(), Ok(words.as_str()));
    assert_eq!(open_keystore(&k, "wrong"), Err("wrong password"));
}

#[test]
fn lower_costs_still_open() {
    for (log_n, r, p) in [(4u8, 8u32, 1u32), (4, 1, 1), (10, 8, 1), (15, 1, 1)] {
        let k = keystore_with("lower cost words", "pw", log_n, r, p);
        assert_eq!(open_keystore(&k, "pw").as_deref(), Ok("lower cost words"), "N 2^{log_n}, r {r}, p {p}");
    }
}

#[test]
fn a_cost_above_the_wallets_is_refused_at_once_with_a_clear_error() {
    let k = keystore_with("words", "pw", 4, 8, 1);
    let over = [
        (json!(65536), json!(8), json!(1)),
        (json!(1u64 << 40), json!(8), json!(1)),
        (json!(32768), json!(9), json!(1)),
        (json!(32768), json!(8), json!(2)),
        (json!(16), json!(1u64 << 20), json!(1)),
        (json!(16), json!(8), json!(1u64 << 30)),
        // values that would wrap when cast to u32 (r = 2^32 + 8 used to become 8)
        (json!(16), json!((1u64 << 32) + 8), json!(1)),
        (json!(16), json!(8), json!((1u64 << 32) + 1)),
        (json!(u64::MAX), json!(u64::MAX), json!(u64::MAX)),
    ];
    for (n, r, p) in over {
        let t = Instant::now();
        let e = open_keystore(&with_cost(&k, n.clone(), r.clone(), p.clone()), "pw");
        assert!(t.elapsed() < Duration::from_secs(2), "N {n} r {r} p {p}: took {:?} (the cost was not refused before scrypt)", t.elapsed());
        let e = e.expect_err("an over-cost keystore opened");
        assert!(e.contains("scrypt cost") && e.contains("N 32768, r 8, p 1"), "N {n} r {r} p {p}: unclear error {e:?}");
    }
    // not numbers, negative or missing: broken, as before
    for (n, r, p) in [(json!(-1), json!(8), json!(1)), (json!("32768"), json!(8), json!(1)), (Value::Null, json!(8), json!(1)), (json!(16), json!(8.5), json!(1))] {
        assert_eq!(open_keystore(&with_cost(&k, n, r, p), "pw"), Err("keystore is broken"));
    }
}

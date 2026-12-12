// Name-bridge signatures and the `bag` (reward address bind) transaction (TEST-PLAN.md section 3d "Bridge", FEATURES.md F015, F016,
// F232-F243, F363). Fast, no network, public API only. Expected values are computed here independently from the specs
// (EIP-191, EIP-137, BIP-173/BIP-350, RFC 8032 / Solana signMessage, draft-msporny-base58), not taken from other test suites.
// The live-ish flows (mock RPCs, owner change, re-read, persistence) are covered by tests/e2e/bridge-*.mjs and are not repeated here.
// Run: cargo test --release --test bridge_rules            known defects: cargo test --release --test bridge_rules -- --ignored
use ed25519_dalek::{Signer, SigningKey};
use jj_core::bridge::{
    b58_decode, b58_encode, bind_decode, bind_text, ens_namehash, eth_address, eth_message_hash, eth_signer, is_base_name, is_bridge_name,
    is_eth_name, is_kaia_name, is_sol_name, is_ud_name, keccak, sol_address, sol_name_account, sol_sig_valid, sol_sign,
};
use jj_core::chain::{apply_tx, sha, work_ok, Config, State, BIND_BITS};
use jj_core::services::{read_address, write_address};
use jj_core::wallet::{account_from_seed, Account};
use secp256k1::ecdsa::Signature as EcdsaSignature;
use secp256k1::{Message, PublicKey, Secp256k1, SecretKey};
use serde_json::{json, Map, Value};
use sha3::{Digest, Keccak256};
use std::sync::OnceLock;

// ---------------------------------------------------------------- helpers (each integration test file is its own crate)
const SPKI: &str = "302a300506032b6570032100";
/// a realistic binding time (milliseconds, December 2025)
const T: i64 = 1_765_500_000_000;

fn k256(v: &[u8]) -> [u8; 32] { Keccak256::digest(v).into() }
/// 88-char on-chain JJ address from a 32-byte ed25519 public key
fn jj_raw(pk: &[u8; 32]) -> String { format!("{}{}", SPKI, hex::encode(pk)) }
/// deterministic 32-byte test value number `n` (sha256 of a label), so no randomness is needed
fn bytes32(n: u32) -> [u8; 32] { hex::decode(sha(&format!("bridge_rules test value {}", n))).unwrap().try_into().unwrap() }
fn jj1_of(n: u32) -> String { write_address(&jj_raw(&SigningKey::from_bytes(&bytes32(n)).verifying_key().to_bytes())).expect("valid address encodes") }

/// EIP-191 version 0x45 ("personal_sign") hash, written here from the EIP text: keccak256("\x19Ethereum Signed Message:\n" + len(message in bytes) + message)
fn eip191_hash(message: &str) -> [u8; 32] {
    let mut v = b"\x19Ethereum Signed Message:\n".to_vec();
    v.extend_from_slice(message.len().to_string().as_bytes());
    v.extend_from_slice(message.as_bytes());
    k256(&v)
}
/// Ethereum address of a secp256k1 key, from the Yellow Paper definition: last 20 bytes of keccak256(uncompressed public key without the 0x04 byte)
fn eth_addr_of(sk: &SecretKey) -> String {
    let pk = PublicKey::from_secret_key(&Secp256k1::new(), sk);
    format!("0x{}", hex::encode(&k256(&pk.serialize_uncompressed()[1..])[12..]))
}
fn eth_key(n: u32) -> SecretKey { SecretKey::from_slice(&bytes32(1000 + n)).expect("valid secp256k1 key") }
/// signs like a wallet's personal_sign, with the secp256k1 crate directly (not JJ's helper): (r || s, recovery id 0/1)
fn eth_sign_raw(sk: &SecretKey, message: &str) -> ([u8; 64], u8) {
    let (rid, rs) = Secp256k1::new().sign_ecdsa_recoverable(&Message::from_slice(&eip191_hash(message)).unwrap(), sk).serialize_compact();
    (rs, rid.to_i32() as u8)
}
fn sig_hex(rs: &[u8; 64], v: u8) -> String { format!("0x{}{:02x}", hex::encode(rs), v) }

// ---------------------------------------------------------------- 1. EIP-191 personal_sign recovery
#[test]
fn eip191_hash_matches_spec_including_byte_length() {
    for m in ["", "a", "Some data", "JJ baglama\nisim: alice.eth\nadres: jj1x\nzaman: 1", "çağ ğüşıö — multi-byte"] {
        assert_eq!(eth_message_hash(m), eip191_hash(m), "EIP-191 hash of {:?}", m);
    }
    // the length is the BYTE length, not the character count: "ğ" is 2 bytes in UTF-8
    assert_ne!(eth_message_hash("ğ"), k256(b"\x19Ethereum Signed Message:\n1\xc4\x9f"));
    assert_eq!(eth_message_hash("ğ"), k256(b"\x19Ethereum Signed Message:\n2\xc4\x9f"));
    // keccak is Keccak-256 (Ethereum), not NIST SHA3-256
    for m in [&b""[..], b"abc", b"JJ baglama"] { assert_eq!(keccak(m), k256(m)); }
}

#[test]
fn eth_address_from_key_matches_yellow_paper_definition() {
    for n in 0..5 {
        let sk = eth_key(n);
        assert_eq!(eth_address(&hex::encode(sk.secret_bytes())).as_deref(), Some(eth_addr_of(&sk).as_str()));
    }
}

#[test]
fn eip191_signature_recovers_signer_in_both_v_forms() {
    let text = bind_text("alice.eth", &jj1_of(1), T);
    for n in 0..8 {
        let sk = eth_key(n);
        let want = eth_addr_of(&sk);
        let (rs, rid) = eth_sign_raw(&sk, &text);
        assert!(rid <= 1, "libsecp256k1 only produces recovery id 0 or 1 for a normal signature");
        assert_eq!(eth_signer(&text, &sig_hex(&rs, 27 + rid)).as_deref(), Some(want.as_str()), "v = 27/28 form");
        assert_eq!(eth_signer(&text, &sig_hex(&rs, rid)).as_deref(), Some(want.as_str()), "v = 0/1 form");
        // without the 0x prefix and in upper case hex: same signer
        let bare = sig_hex(&rs, 27 + rid)[2..].to_uppercase();
        assert_eq!(eth_signer(&text, &bare).as_deref(), Some(want.as_str()), "no 0x, upper case");
        // the wrong recovery id gives some other key, never the signer
        assert_ne!(eth_signer(&text, &sig_hex(&rs, 27 + (rid ^ 1))).as_deref(), Some(want.as_str()), "flipped v");
    }
}

#[test]
fn eip191_wrong_message_or_wrong_address_rejected() {
    let (a, b) = (eth_key(1), eth_key(2));
    let text = bind_text("alice.eth", &jj1_of(1), T);
    let (rs, rid) = eth_sign_raw(&a, &text);
    let sig = sig_hex(&rs, 27 + rid);
    let other_text = bind_text("alice.eth", &jj1_of(1), T + 1);
    assert_ne!(eth_signer(&other_text, &sig).as_deref(), Some(eth_addr_of(&a).as_str()), "changed message must not recover the signer");
    assert_ne!(eth_signer(&text, &sig).as_deref(), Some(eth_addr_of(&b).as_str()), "a signature by A is not a signature by B");
    // B's own signature over the same text recovers B, not A
    let (rs_b, rid_b) = eth_sign_raw(&b, &text);
    assert_eq!(eth_signer(&text, &sig_hex(&rs_b, 27 + rid_b)).as_deref(), Some(eth_addr_of(&b).as_str()));
}

#[test]
fn eip191_malformed_signatures_rejected() {
    let sk = eth_key(3);
    let text = "JJ baglama";
    let (rs, rid) = eth_sign_raw(&sk, text);
    for v in [2u8, 3, 26, 29, 30, 35, 36, 37, 38, 255] {
        assert_eq!(eth_signer(text, &sig_hex(&rs, v)), None, "v = {} must be rejected", v);
    }
    let good = sig_hex(&rs, 27 + rid);
    assert_eq!(eth_signer(text, &good[..good.len() - 2]), None, "64 bytes (no v)");
    assert_eq!(eth_signer(text, &format!("{}00", good)), None, "66 bytes");
    assert_eq!(eth_signer(text, ""), None, "empty");
    assert_eq!(eth_signer(text, "0xzz"), None, "not hex");
    assert_eq!(eth_signer(text, &format!("0X{}", &good[2..])), None, "0X prefix is not stripped");
    assert_eq!(eth_signer(text, &sig_hex(&[0u8; 64], 27)), None, "r = s = 0");
    // s >= n (group order of secp256k1, from SEC 2): out of range
    let n = hex::decode("fffffffffffffffffffffffffffffffebaaedce6af48a03bbfd25e8cd0364141").unwrap();
    let mut over = rs;
    over[32..].copy_from_slice(&n);
    assert_eq!(eth_signer(text, &sig_hex(&over, 27)), None, "s = n");
    over[32..].copy_from_slice(&[0xff; 32]);
    assert_eq!(eth_signer(text, &sig_hex(&over, 27)), None, "s = 2^256 - 1");
}

/// The high-S twin of a signature: s' = n - s and the recovery id flipped. Both describe the same key.
fn high_s_twin(rs: &[u8; 64], rid: u8) -> ([u8; 64], u8) {
    let s = SecretKey::from_slice(&rs[32..]).expect("s is a valid nonzero scalar").negate();
    let mut out = *rs;
    out[32..].copy_from_slice(&s.secret_bytes());
    // sanity: normalising the twin gives back the original low-S signature, so it really is the malleated copy
    let mut back = EcdsaSignature::from_compact(&out).unwrap();
    back.normalize_s();
    assert_eq!(back.serialize_compact(), *rs);
    (out, rid ^ 1)
}

/// Documents what JJ does today with a high-S signature: if it is accepted, it at least recovers the SAME signer
/// (so it cannot be used to impersonate somebody else). Whether it should be accepted at all is the ignored test below.
#[test]
fn eip191_high_s_never_recovers_a_different_signer() {
    for n in 0..4 {
        let sk = eth_key(n);
        let text = bind_text("bob.eth", &jj1_of(2), T);
        let (rs, rid) = eth_sign_raw(&sk, &text);
        let (hs, hrid) = high_s_twin(&rs, rid);
        if let Some(who) = eth_signer(&text, &sig_hex(&hs, 27 + hrid)) { assert_eq!(who, eth_addr_of(&sk)); }
    }
}

#[test]
#[ignore = "known defect: eth_signer accepts high-S (malleable) secp256k1 signatures; EIP-2 / Ethereum ecrecover users reject s > n/2"]
fn eip191_high_s_rejected() {
    let sk = eth_key(5);
    let text = bind_text("carol.eth", &jj1_of(3), T);
    let (rs, rid) = eth_sign_raw(&sk, &text);
    let (hs, hrid) = high_s_twin(&rs, rid);
    assert_eq!(eth_signer(&text, &sig_hex(&hs, 27 + hrid)), None, "high-S twin, v = 27/28 form");
    assert_eq!(eth_signer(&text, &sig_hex(&hs, hrid)), None, "high-S twin, v = 0/1 form");
    // and through the record decoder
    let rec = json!({ "isim": "carol.eth", "adres": jj1_of(3), "zaman": T, "imza": sig_hex(&hs, 27 + hrid) });
    assert_eq!(bind_decode(&rec).err(), Some("sig"));
}

// ---------------------------------------------------------------- 2. Solana: ed25519 over the binding text, base58
/// Solana signMessage: plain ed25519 (RFC 8032) over the message bytes; address = base58 of the 32-byte public key
fn sol_key(n: u32) -> SigningKey { SigningKey::from_bytes(&bytes32(2000 + n)) }
fn sol_addr(k: &SigningKey) -> String { b58_encode(&k.verifying_key().to_bytes()) }
fn sol_sig(k: &SigningKey, message: &str) -> String { hex::encode(k.sign(message.as_bytes()).to_bytes()) }

#[test]
fn base58_spec_examples_and_round_trip() {
    // examples written in the base58 specification draft (draft-msporny-base58, IETF)
    assert_eq!(b58_encode(b"Hello World!"), "2NEpo7TZRRrLZSi2U");
    assert_eq!(b58_encode(&[0x00, 0x00, 0x28, 0x7f, 0xb4, 0xcd]), "11233QC4");
    assert_eq!(b58_decode("11233QC4").as_deref(), Some(&[0x00, 0x00, 0x28, 0x7f, 0xb4, 0xcd][..]));
    // leading zero bytes become leading '1's, one each
    assert_eq!(b58_encode(&[0u8; 32]), "1".repeat(32));
    assert_eq!(b58_decode(&"1".repeat(32)), Some(vec![0u8; 32]));
    // round trip on many 32-byte values, including ones with leading zero bytes and all-0xff
    let mut samples: Vec<Vec<u8>> = (0..200).map(|i| bytes32(3000 + i).to_vec()).collect();
    for z in 1..5 { let mut v = bytes32(z).to_vec(); for b in v.iter_mut().take(z as usize) { *b = 0; } samples.push(v); }
    samples.push(vec![0xff; 32]);
    samples.push(vec![]);
    for v in samples {
        let s = b58_encode(&v);
        assert!(s.bytes().all(|c| c.is_ascii_alphanumeric() && !b"0OIl".contains(&c)), "alphabet: {}", s);
        if !v.is_empty() { assert_eq!(b58_decode(&s), Some(v.clone()), "round trip of {}", hex::encode(&v)); }
    }
    // characters outside the alphabet and empty input
    for bad in ["", "0", "O", "I", "l", "abc0", "+", " 1", "2NEpo7TZRRrLZSi2U!"] { assert_eq!(b58_decode(bad), None, "{:?}", bad); }
}

#[test]
fn sol_address_and_signature_match_rfc8032_ed25519() {
    for n in 0..5 {
        let k = sol_key(n);
        let seed = hex::encode(bytes32(2000 + n));
        assert_eq!(sol_address(&seed).as_deref(), Some(sol_addr(&k).as_str()));
        let text = bind_text("alice.sol", &jj1_of(n), T);
        // JJ's helper signs exactly like ed25519 over the text bytes (ed25519 is deterministic)
        assert_eq!(sol_sign(&seed, &text).as_deref(), Some(sol_sig(&k, &text).as_str()));
        assert!(sol_sig_valid(&sol_addr(&k), &text, &sol_sig(&k, &text)));
        assert!(sol_sig_valid(&sol_addr(&k), &text, &format!("0x{}", sol_sig(&k, &text))), "0x prefix accepted");
    }
}

#[test]
fn sol_wrong_signer_message_or_signature_rejected() {
    let (a, b) = (sol_key(1), sol_key(2));
    let text = bind_text("alice.sol", &jj1_of(1), T);
    let sig = sol_sig(&a, &text);
    assert!(!sol_sig_valid(&sol_addr(&b), &text, &sig), "signature by A checked against B");
    assert!(!sol_sig_valid(&sol_addr(&a), &bind_text("alice.sol", &jj1_of(1), T + 1), &sig), "other text");
    let mut bytes = hex::decode(&sig).unwrap();
    bytes[10] ^= 1;
    assert!(!sol_sig_valid(&sol_addr(&a), &text, &hex::encode(&bytes)), "flipped bit");
    assert!(!sol_sig_valid(&sol_addr(&a), &text, &sig[..126]), "63 bytes");
    assert!(!sol_sig_valid(&sol_addr(&a), &text, ""), "empty");
    assert!(!sol_sig_valid("not-base58-0OIl", &text, &sig), "address not base58");
    assert!(!sol_sig_valid(&b58_encode(&[7u8; 31]), &text, &sig), "address of 31 bytes");
    // s + L (the same signature with a non-reduced scalar) must not be a second valid signature
    const L: [u8; 32] = [0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10];
    let raw = hex::decode(&sig).unwrap();
    let (mut out, mut carry) = (raw.clone(), 0u16);
    for i in 0..32 { let t = raw[32 + i] as u16 + L[i] as u16 + carry; out[32 + i] = t as u8; carry = t >> 8; }
    assert!(!sol_sig_valid(&sol_addr(&a), &text, &hex::encode(&out)), "s + L");
}

#[test]
#[ignore = "known defect: sol_sig_valid uses ed25519 verify, not verify_strict; the identity (small-order) key with R = identity, s = 0 'signs' every text"]
fn sol_small_order_key_rejected() {
    let mut identity = [0u8; 32];
    identity[0] = 1;
    let mut forged = [0u8; 64];
    forged[0] = 1;
    let text = bind_text("burned.sol", &jj1_of(9), T);
    assert!(!sol_sig_valid(&b58_encode(&identity), &text, &hex::encode(forged)));
    let rec = json!({ "isim": "burned.sol", "adres": jj1_of(9), "zaman": T, "imza": hex::encode(forged), "imzalayan": b58_encode(&identity) });
    assert_eq!(bind_decode(&rec).err(), Some("sig"));
}

#[test]
fn sns_name_account_is_off_curve_and_name_specific() {
    // a program derived address must decode to 32 bytes and must NOT be a valid ed25519 point
    let mut seen = std::collections::BTreeSet::new();
    for name in ["alice.sol", "bob.sol", "a.sol", "x-y.sol"] {
        let acc = sol_name_account(name).expect("account");
        let raw: [u8; 32] = b58_decode(&acc).expect("base58").try_into().expect("32 bytes");
        assert!(ed25519_dalek::VerifyingKey::from_bytes(&raw).is_err(), "{} account {} is on the curve", name, acc);
        assert!(seen.insert(acc), "two names share an account");
    }
    assert_eq!(sol_name_account("alice.eth"), None, "not a .sol name");
}

// ---------------------------------------------------------------- 3. binding record: no reuse for another name, address or time
fn eth_record(sk: &SecretKey, name: &str, jj1: &str, time_: i64) -> Value {
    let (rs, rid) = eth_sign_raw(sk, &bind_text(name, jj1, time_));
    json!({ "isim": name, "adres": jj1, "zaman": time_, "imza": sig_hex(&rs, 27 + rid) })
}
fn sol_record(k: &SigningKey, name: &str, jj1: &str, time_: i64) -> Value {
    json!({ "isim": name, "adres": jj1, "zaman": time_, "imza": sol_sig(k, &bind_text(name, jj1, time_)), "imzalayan": sol_addr(k) })
}
fn with(rec: &Value, field: &str, v: Value) -> Value { let mut r = rec.clone(); r[field] = v; r }

#[test]
fn bind_text_is_the_fixed_protocol_text() {
    assert_eq!(bind_text("alice.eth", "jj1abc", 42), "JJ baglama\nisim: alice.eth\nadres: jj1abc\nzaman: 42");
}

#[test]
fn bind_record_decodes_signer_and_address() {
    for name in ["alice.eth", "alice.base.eth", "alice.kaia", "alice.crypto", "alice.polygon"] {
        let sk = eth_key(7);
        let jj1 = jj1_of(7);
        let b = bind_decode(&eth_record(&sk, name, &jj1, T)).expect("valid record");
        assert_eq!((b.name_.as_str(), b.address.clone(), b.time_, b.signer.clone()), (name, read_address(&jj1).unwrap(), T, eth_addr_of(&sk)));
    }
    let k = sol_key(7);
    let b = bind_decode(&sol_record(&k, "alice.sol", &jj1_of(7), T)).expect("valid .sol record");
    assert_eq!((b.signer, b.address, b.time_), (sol_addr(&k), read_address(&jj1_of(7)).unwrap(), T));
}

/// Ethereum names: the record decoder cannot say "bad signature" (any 65 bytes recover SOME key); the protection is that a moved
/// record recovers a different signer, who is then not the name's owner (`is_owner`, checked by the node). So the check here is:
/// decoding a moved record never yields the original signer.
#[test]
fn eth_bind_record_cannot_be_moved_to_other_name_address_or_time() {
    let sk = eth_key(8);
    let owner = eth_addr_of(&sk);
    let rec = eth_record(&sk, "alice.eth", &jj1_of(8), T);
    assert_eq!(bind_decode(&rec).unwrap().signer, owner);
    let moved = [
        with(&rec, "isim", json!("alice2.eth")),             // another name of the same owner
        with(&rec, "isim", json!("alice.base.eth")),          // same label, other network
        with(&rec, "isim", json!("alice.kaia")),
        with(&rec, "adres", json!(jj1_of(80))),               // another JJ address
        with(&rec, "zaman", json!(T + 1)),                    // later time (would replace the owner's newer record)
        with(&rec, "zaman", json!(T - 1)),
    ];
    for m in moved {
        match bind_decode(&m) { Ok(b) => assert_ne!(b.signer, owner, "moved record still recovers the owner: {}", m), Err(_) => {} }
    }
}

#[test]
fn sol_bind_record_cannot_be_moved_to_other_name_address_time_or_signer() {
    let k = sol_key(8);
    let rec = sol_record(&k, "alice.sol", &jj1_of(8), T);
    assert!(bind_decode(&rec).is_ok());
    let moved = [
        with(&rec, "isim", json!("alice2.sol")),
        with(&rec, "adres", json!(jj1_of(81))),
        with(&rec, "zaman", json!(T + 1)),
        with(&rec, "imzalayan", json!(sol_addr(&sol_key(9)))),
    ];
    for m in moved { assert_eq!(bind_decode(&m).err(), Some("sig"), "{}", m); }
    let mut no_signer = rec.clone();
    no_signer.as_object_mut().unwrap().remove("imzalayan");
    assert_eq!(bind_decode(&no_signer).err(), Some("sig"), "a .sol record needs imzalayan");
    // an Ethereum signature on a .sol name is not accepted (no recovery path for .sol)
    let eth_on_sol = eth_record(&eth_key(8), "alice.sol", &jj1_of(8), T);
    assert_eq!(bind_decode(&eth_on_sol).err(), Some("sig"));
}

#[test]
fn bind_record_field_rules() {
    let sk = eth_key(10);
    let jj1 = jj1_of(10);
    let rec = eth_record(&sk, "alice.eth", &jj1, T);
    // name must be a bridge name (JJ's own .jj names and unknown forms are not bridged)
    for bad in [json!("alice.jj"), json!("Alice.eth"), json!("eth"), json!("alice..eth"), json!("alice.eth."), json!("alice.klay"), json!(1), Value::Null] {
        assert_eq!(bind_decode(&with(&rec, "isim", bad.clone())).err(), Some("name"), "isim {}", bad);
    }
    // address must be a valid jj1 address (the 88-hex on-chain form is not accepted in a record)
    let mut one_off = jj1.clone().into_bytes();
    let last = one_off.len() - 1;
    one_off[last] = if one_off[last] == b'q' { b'p' } else { b'q' };
    for bad in [json!(String::from_utf8(one_off).unwrap()), json!(read_address(&jj1).unwrap()), json!(""), json!(5)] {
        assert_eq!(bind_decode(&with(&rec, "adres", bad.clone())).err(), Some("address"), "adres {}", bad);
    }
    // time: positive whole number below 9e15
    for bad in [json!(0), json!(-1), json!(1.5), json!("1765500000000"), json!(9e15), Value::Null] {
        assert_eq!(bind_decode(&with(&rec, "zaman", bad.clone())).err(), Some("time"), "zaman {}", bad);
    }
    // missing signature
    let mut no_sig = rec.clone();
    no_sig.as_object_mut().unwrap().remove("imza");
    assert_eq!(bind_decode(&no_sig).err(), Some("sig"));
}

/// What the record decoder enforces about time: only "positive whole number below 9e15". There is no maximum age:
/// a record signed long ago decodes exactly like a fresh one. (The node adds two rules outside the public API, node.rs:687-688:
/// a record more than 10 minutes in the future is refused, and a record not newer than the stored one for that name is refused.)
/// This test pins the current behaviour; the consequence is reported as a gap, see TEST-SOURCES / report.
#[test]
fn bind_record_has_no_age_limit_at_decode_time() {
    let sk = eth_key(11);
    let jj1 = jj1_of(11);
    for old in [1i64, 86_400_000, T - 5 * 365 * 86_400_000] {
        let b = bind_decode(&eth_record(&sk, "old.eth", &jj1, old)).expect("old record still decodes");
        assert_eq!((b.time_, b.signer), (old, eth_addr_of(&sk)));
    }
    // far future also decodes here; only the node's "now + 10 min" check stops it
    assert!(bind_decode(&eth_record(&sk, "old.eth", &jj1, 8_999_999_999_999_999)).is_ok());
    // a float form of the same whole number produces the same signed text, so the record survives re-serialisation
    let rec = eth_record(&sk, "old.eth", &jj1, T);
    assert_eq!(bind_decode(&with(&rec, "zaman", json!(T as f64))).unwrap().signer, eth_addr_of(&sk));
}

// ---------------------------------------------------------------- 4. ENS namehash (EIP-137)
/// EIP-137 namehash, written from the EIP text: namehash('') = 32 zero bytes; namehash(label + '.' + rest) = keccak256(namehash(rest) + keccak256(label))
fn namehash_spec(name: &str) -> [u8; 32] {
    if name.is_empty() { return [0u8; 32]; }
    let (label, rest) = match name.split_once('.') { Some((l, r)) => (l, r), None => (name, "") };
    let mut v = namehash_spec(rest).to_vec();
    v.extend_from_slice(&k256(label.as_bytes()));
    k256(&v)
}

#[test]
fn ens_namehash_matches_eip137() {
    assert_eq!(ens_namehash(""), [0u8; 32]);
    // the two values printed in the EIP-137 text itself
    assert_eq!(hex::encode(namehash_spec("eth")), "93cdeb708b7545dc668eb9280176169d1c33cfd8ed6f04690a0bcc88a93fc4ae");
    assert_eq!(hex::encode(namehash_spec("foo.eth")), "de9b09fd7c5f901e23a3f19fecc54828e9c848539801e86591bd9801b019f84f");
    for name in ["eth", "foo.eth", "alice.eth", "a.b.c.eth", "sub-1.x2.eth", "example.base.eth", "example.klay", "example.crypto", "a.b.c.crypto", "example.wallet", "0.eth"] {
        assert_eq!(ens_namehash(name), namehash_spec(name), "namehash({})", name);
    }
    // the hierarchy really nests: namehash(a.b) = keccak(namehash(b) + keccak(a))
    let mut v = ens_namehash("eth").to_vec();
    v.extend_from_slice(&k256(b"alice"));
    assert_eq!(ens_namehash("alice.eth"), k256(&v));
    // the same label under different parents gives different nodes (no cross-registry collision for .eth / .base.eth / .klay)
    assert_ne!(ens_namehash("alice.eth"), ens_namehash("alice.base.eth"));
    assert_ne!(ens_namehash("alice.kaia"), ens_namehash("alice.klay"));
}

/// JJ's namehash skips empty labels, so "foo..eth" and "foo.eth." hash like "foo.eth" (EIP-137 does not define empty labels).
/// This is harmless only because every bridge name rule rejects empty labels before hashing; pin both facts.
#[test]
fn ens_namehash_empty_labels_never_reach_the_hash() {
    assert_eq!(ens_namehash("foo..eth"), ens_namehash("foo.eth"));
    assert_eq!(ens_namehash("foo.eth."), ens_namehash("foo.eth"));
    for n in ["foo..eth", "foo.eth.", ".foo.eth", "foo..base.eth", "foo..kaia", "foo..crypto", ".sol", "a..sol"] {
        assert!(!is_bridge_name(n), "{} must be rejected before hashing", n);
    }
}

#[test]
fn bridge_name_classification() {
    // each name goes to exactly one reader
    let one = |n: &str| [is_eth_name(n), is_base_name(n), is_kaia_name(n), is_sol_name(n), is_ud_name(n)].iter().filter(|x| **x).count();
    for n in ["alice.eth", "a.b.eth", "alice.base.eth", "alice.kaia", "alice.sol", "alice.crypto", "alice.polygon", "a.b.wallet"] {
        assert_eq!(one(n), 1, "{} must belong to exactly one network", n);
    }
    for n in ["alice.jj", "alice.nim", "alice.near", "alice.klay", "alice.base", "alice.btc", "alice.ton", "alice.lens", "ALICE.eth", "al ice.eth", "alice_1.eth", "alice", "", "a.b.sol"] {
        assert_eq!(one(n), 0, "{:?} must not be a bridge name", n);
    }
    assert!(!is_bridge_name(&format!("{}.eth", "a".repeat(97))), "over 100 characters");
    assert!(!is_bridge_name(&format!("{}.eth", "a".repeat(64))), "label over 63 characters");
    assert!(is_bridge_name(&format!("{}.eth", "a".repeat(63))));
}

// ---------------------------------------------------------------- 5. `bag` transaction (reward address bind) via chain::apply_tx
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
/// strict rules (feeHeight reached): field whitelist and work stamp
fn strict() -> (State, Config) {
    let mut d = State::empty();
    d.height = 1;
    (d, Config { fee_height: Some(1), ..Default::default() })
}
fn loose() -> (State, Config) { (State::empty(), Config::default()) }
fn bag_fields(a: &Account, odul: Value, seq: i64) -> Vec<(&'static str, Value)> {
    vec![("tur", json!("bag")), ("gon", json!(a.address)), ("odul", odul), ("sira", json!(seq))]
}
/// leading zero bits of a hex hash
fn zero_bits(h: &str) -> i64 { (0..=256).take_while(|&b| work_ok(h, b)).last().unwrap_or(0) }

struct Stamps { good: i64, weak: i64, weak_bits: i64 }
/// Finds a valid stamp (>= BIND_BITS zero bits over the signed body) and the best "almost" stamp below it, the same way
/// a node builds it (damga is the last field of the body).
fn find_stamps(fields: &[(&str, Value)]) -> Stamps {
    let mut m: Map<String, Value> = fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    m.insert("damga".into(), json!(0));
    let s = Value::Object(m).to_string();
    let pre = &s[..s.len() - 2];
    let (mut weak, mut weak_bits) = (0i64, -1i64);
    for n in 0i64.. {
        let bits = zero_bits(&sha(&format!("{}{}}}", pre, n)));
        if bits >= BIND_BITS as i64 { return Stamps { good: n, weak, weak_bits }; }
        if bits > weak_bits { weak = n; weak_bits = bits; }
    }
    unreachable!()
}
fn stamped(a: &Account, odul: &str, seq: i64, damga: i64) -> Value {
    let mut f = bag_fields(a, json!(odul), seq);
    f.push(("damga", json!(damga)));
    a.signed(f)
}
/// the stamp search for (acct 1 -> acct 2's address, seq 0) runs once and is shared by the tests
fn stamps_1_to_2() -> &'static Stamps {
    static S: OnceLock<Stamps> = OnceLock::new();
    S.get_or_init(|| find_stamps(&bag_fields(&acct(1), json!(acct(2).address), 0)))
}

#[test]
fn bag_reward_must_be_an_address() {
    let a = acct(1);
    let jj1 = write_address(&acct(2).address).unwrap();
    let bad = [json!(jj1), json!(acct(2).address.to_uppercase()), json!(&acct(2).address[..87]), json!(format!("{}0", acct(2).address)), json!(""), json!(5), Value::Null];
    for odul in bad {
        let (mut d, c) = loose();
        let t = a.signed(bag_fields(&a, odul.clone(), 0));
        assert_eq!(apply_tx(&mut d, &t, &c), Some("reward"), "odul {}", odul);
        assert!(d.reward_address.is_empty());
        assert_eq!(d.seq.get(&a.address), None, "a rejected bag must not use the sequence number");
    }
    // missing odul
    let (mut d, c) = loose();
    let t = a.signed(vec![("tur", json!("bag")), ("gon", json!(a.address)), ("sira", json!(0))]);
    assert_eq!(apply_tx(&mut d, &t, &c), Some("reward"));
    // also under the strict rules ("reward" is checked before the stamp)
    let (mut d, c) = strict();
    let t = a.signed(bag_fields(&a, json!(jj1), 0));
    assert_eq!(apply_tx(&mut d, &t, &c), Some("reward"));
}

#[test]
fn bag_before_fee_height_needs_no_stamp() {
    let (a, r) = (acct(1), acct(2));
    let (mut d, c) = loose();
    assert_eq!(apply_tx(&mut d, &a.signed(bag_fields(&a, json!(r.address), 0)), &c), None);
    assert_eq!(d.reward_address.get(&a.address), Some(&r.address));
    assert_eq!(d.seq.get(&a.address), Some(&1));
}

#[test]
fn bag_strict_missing_or_bad_stamp_rejected() {
    let (a, r) = (acct(1), acct(2));
    let st = stamps_1_to_2();
    // missing stamp
    let (mut d, c) = strict();
    assert_eq!(apply_tx(&mut d, &a.signed(bag_fields(&a, json!(r.address), 0)), &c), Some("stamp"), "no damga");
    // stamp that is not a non-negative whole number
    for damga in [json!(-1), json!(-(st.good + 1)), json!(1.5), json!(st.good.to_string()), Value::Null, json!(true)] {
        let mut f = bag_fields(&a, json!(r.address), 0);
        f.push(("damga", damga.clone()));
        let (mut d, c) = strict();
        assert_eq!(apply_tx(&mut d, &a.signed(f), &c), Some("stamp"), "damga {}", damga);
    }
    // too weak: the best stamp found below BIND_BITS
    assert!(st.weak_bits >= 10 && st.weak_bits < BIND_BITS as i64, "weak stamp has {} bits", st.weak_bits);
    let (mut d, c) = strict();
    assert_eq!(apply_tx(&mut d, &stamped(&a, &r.address, 0, st.weak), &c), Some("stamp"), "{} zero bits < {}", st.weak_bits, BIND_BITS);
    assert!(d.reward_address.is_empty());
    assert_eq!(d.seq.get(&a.address), None);
}

#[test]
fn bag_strict_valid_stamp_accepted_and_bound_to_its_body() {
    let (a, r) = (acct(1), acct(2));
    let st = stamps_1_to_2();
    let (mut d, c) = strict();
    assert_eq!(apply_tx(&mut d, &stamped(&a, &r.address, 0, st.good), &c), None);
    assert_eq!(d.reward_address.get(&a.address), Some(&r.address));
    assert_eq!(d.seq.get(&a.address), Some(&1));
    // the same tx again: replay is stopped by the sequence number
    assert_eq!(apply_tx(&mut d, &stamped(&a, &r.address, 0, st.good), &c), Some("seq"));
    // the stamp covers the body: moved to another reward address, sender or sequence number it is (almost surely) not enough work
    let (mut d, c) = strict();
    assert_eq!(apply_tx(&mut d, &stamped(&a, &acct(3).address, 0, st.good), &c), Some("stamp"), "other odul");
    let b = acct(4);
    let (mut d, c) = strict();
    assert_eq!(apply_tx(&mut d, &stamped(&b, &r.address, 0, st.good), &c), Some("stamp"), "other sender");
    let (mut d, c) = strict();
    d.seq.insert(a.address.clone(), 1);
    assert_eq!(apply_tx(&mut d, &stamped(&a, &r.address, 1, st.good), &c), Some("stamp"), "other sequence number");
    // a bag tx signed by somebody else is rejected before anything else
    let mut forged = stamped(&a, &r.address, 0, st.good);
    forged["gon"] = json!(b.address);
    let (mut d, c) = strict();
    assert_eq!(apply_tx(&mut d, &forged, &c), Some("sig"));
    // extra fields are refused under the strict rules (fee, recipient ...)
    let mut f = bag_fields(&a, json!(r.address), 0);
    f.push(("ucret", json!(0)));
    f.push(("damga", json!(st.good)));
    let (mut d, c) = strict();
    assert_eq!(apply_tx(&mut d, &a.signed(f), &c), Some("format"));
}

/// One live reward address per node identity: a later bag replaces the earlier one (map keyed by the sender);
/// several identities may point to the same reward address. Checked under the loose rules (no stamp search needed);
/// the strict rules only add the stamp, they do not change this.
#[test]
fn bag_one_live_reward_address_per_identity() {
    let (a, b) = (acct(1), acct(5));
    let (r1, r2) = (acct(2).address, acct(3).address);
    let (mut d, c) = loose();
    assert_eq!(apply_tx(&mut d, &a.signed(bag_fields(&a, json!(r1), 0)), &c), None);
    assert_eq!(apply_tx(&mut d, &a.signed(bag_fields(&a, json!(r2), 1)), &c), None);
    assert_eq!(d.reward_address.get(&a.address), Some(&r2), "the later bind replaces the earlier one");
    assert_eq!(d.reward_address.len(), 1);
    assert_eq!(apply_tx(&mut d, &b.signed(bag_fields(&b, json!(r2), 0)), &c), None);
    assert_eq!(d.reward_address.len(), 2, "two identities, same reward address: allowed");
    // binding to itself is allowed (undoes a redirect)
    assert_eq!(apply_tx(&mut d, &a.signed(bag_fields(&a, json!(a.address), 2)), &c), None);
    assert_eq!(d.reward_address.get(&a.address), Some(&a.address));
    // bag is fee free: balances and supply are untouched
    assert!(d.balance.values().all(|v| *v == 0) && d.supply == 0);
}

// ---------------------------------------------------------------- 6. jj1 addresses (services::read_address / write_address, Bech32m)
const CHARSET: &[u8] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const BECH32M: u32 = 0x2bc830a3;
const BECH32: u32 = 1;
/// BIP-173 checksum polynomial, written from the BIP text
fn polymod(values: &[u8]) -> u32 {
    let gen = [0x3b6a57b2u32, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3];
    let mut chk = 1u32;
    for &v in values {
        let top = chk >> 25;
        chk = ((chk & 0x1ffffff) << 5) ^ v as u32;
        for (i, g) in gen.iter().enumerate() { if (top >> i) & 1 == 1 { chk ^= g; } }
    }
    chk
}
fn hrp_expand(hrp: &str) -> Vec<u8> { hrp.bytes().map(|c| c >> 5).chain([0]).chain(hrp.bytes().map(|c| c & 31)).collect() }
fn encode(hrp: &str, data: &[u8], constant: u32) -> String {
    let mut v = hrp_expand(hrp);
    v.extend_from_slice(data);
    v.extend_from_slice(&[0; 6]);
    let pm = polymod(&v) ^ constant;
    let mut s = format!("{}1", hrp);
    for &d in data { s.push(CHARSET[d as usize] as char); }
    for i in 0..6 { s.push(CHARSET[((pm >> (5 * (5 - i))) & 31) as usize] as char); }
    s
}
fn to5(bytes: &[u8]) -> Vec<u8> {
    let (mut acc, mut bits, mut out) = (0u32, 0u32, Vec::new());
    for &b in bytes {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 { bits -= 5; out.push(((acc >> bits) & 31) as u8); }
    }
    if bits > 0 { out.push(((acc << (5 - bits)) & 31) as u8); }
    out
}
/// version 0 + public key, as 5-bit groups
fn payload(pk: &[u8]) -> Vec<u8> { let mut d = vec![0u8]; d.extend(to5(pk)); d }

#[test]
fn jj1_encoding_matches_bech32m_spec_and_round_trips() {
    for n in 0..50 {
        let pk = bytes32(4000 + n);
        let raw = jj_raw(&pk);
        let jj1 = write_address(&raw).expect("encodes");
        assert_eq!(jj1, encode("jj", &payload(&pk), BECH32M), "JJ's encoder equals a BIP-350 encoder written from the spec");
        assert_eq!(read_address(&jj1).as_deref(), Some(raw.as_str()));
        assert_eq!(read_address(&jj1.to_uppercase()).as_deref(), Some(raw.as_str()), "all upper case is the same address (BIP-173)");
    }
    // write_address only takes the 88-char on-chain form
    let (raw1, upper1) = (jj_raw(&bytes32(1)), jj_raw(&bytes32(1)).to_uppercase());
    for bad in ["", "jj1abc", &raw1[..87], upper1.as_str()] { assert_eq!(write_address(bad), None, "{:?}", bad); }
}

#[test]
fn jj1_every_single_character_error_detected() {
    let jj1 = jj1_of(42);
    let s = jj1.as_bytes();
    let mut tried = 0;
    for i in 0..s.len() {
        let pool: &[u8] = if i < 3 { b"abcdefghijklmnopqrstuvwxyz0123456789" } else { CHARSET };
        for &c in pool {
            if c == s[i] { continue; }
            let mut m = s.to_vec();
            m[i] = c;
            let m = String::from_utf8(m).unwrap();
            assert_eq!(read_address(&m), None, "substitution at {} -> {:?}", i, m);
            tried += 1;
        }
    }
    assert!(tried > 1500);
    // deletion, insertion and swap of neighbours
    for i in 3..s.len() {
        let mut del = s.to_vec();
        del.remove(i);
        assert_eq!(read_address(std::str::from_utf8(&del).unwrap()), None, "deletion at {}", i);
        for &c in b"qp" {
            let mut ins = s.to_vec();
            ins.insert(i, c);
            assert_eq!(read_address(std::str::from_utf8(&ins).unwrap()), None, "insertion of {} at {}", c as char, i);
        }
        if i + 1 < s.len() && s[i] != s[i + 1] {
            let mut sw = s.to_vec();
            sw.swap(i, i + 1);
            assert_eq!(read_address(std::str::from_utf8(&sw).unwrap()), None, "swap at {}", i);
        }
    }
}

#[test]
fn jj1_wrong_prefix_checksum_kind_version_or_length_rejected() {
    let pk = bytes32(4242);
    let good = encode("jj", &payload(&pk), BECH32M);
    assert!(read_address(&good).is_some());
    // valid Bech32m checksum, other human-readable prefix
    for hrp in ["bc", "tb", "jx", "j", "jjj", "tjj", "nq"] {
        assert_eq!(read_address(&encode(hrp, &payload(&pk), BECH32M)), None, "prefix {}", hrp);
    }
    // the old Bech32 (BIP-173) checksum constant is not accepted
    assert_eq!(read_address(&encode("jj", &payload(&pk), BECH32)), None, "bech32 instead of bech32m");
    // version other than 0
    let mut v1 = payload(&pk);
    v1[0] = 1;
    assert_eq!(read_address(&encode("jj", &v1, BECH32M)), None, "version 1");
    // 31 and 33 byte keys with a valid checksum
    assert_eq!(read_address(&encode("jj", &payload(&pk[..31]), BECH32M)), None, "31 bytes");
    let mut long = pk.to_vec();
    long.push(7);
    assert_eq!(read_address(&encode("jj", &payload(&long), BECH32M)), None, "33 bytes");
    // non-zero padding bits in the last group (256 bits = 51 groups + 1 bit, so the last group has 4 padding bits)
    let mut pad = payload(&pk);
    let last = pad.len() - 1;
    pad[last] |= 1;
    assert_eq!(read_address(&encode("jj", &pad, BECH32M)), None, "non-zero padding");
    // mixed case, over 90 characters, no separator, empty
    let at = good.char_indices().skip(3).find(|(_, c)| c.is_ascii_lowercase()).map(|(i, _)| i).unwrap();
    let mixed: String = good.chars().enumerate().map(|(i, c)| if i == at { c.to_ascii_uppercase() } else { c }).collect();
    assert_ne!(mixed, good);
    assert_eq!(read_address(&mixed), None, "mixed case");
    assert_eq!(read_address(&format!("{}{}", good, "q".repeat(40))), None, "over 90 characters");
    assert_eq!(read_address(&good.replacen("jj1", "jj", 1)), None, "no separator");
    assert_eq!(read_address(""), None);
}

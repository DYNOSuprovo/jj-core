// Envelope (mail and message) security tests: Signal-style sealed envelope and mailbox manifest.
// Run: cargo test --release --test envelope_security
//
// Ideas only, no code copied: signalapp/libsignal `rust/protocol/tests` (AGPL-3.0) test kinds such as
// tampering / bad MAC, wrong recipient, fresh ephemeral keys, identity keys, and its double-ratchet tests,
// which guard against exactly what JJ does not have (forward secrecy on the recipient side).
// See core-notlar/TEST-PLAN.md section 0 (#5, #6, #7) and section 2 (Signal, Mail).
//
// What is tested (all through the public API of jj_core):
//   wallet::seal_envelope / open_envelope   X25519 (ephemeral) + HKDF-SHA256 "jj-zarf" + AES-256-GCM: { gecici, iv, etiket, icerik }
//   wallet::write_mail / open_mail          sender-signed inner record { ic: "{kimden, konu, metin, zaman}", imza } sealed in an envelope
//   wallet::derive_mailbox / mail_tag / message_tag
//   services::verify_mailbox_manifest       signed { govde, imza } mailbox announcement
//   services::read_address                  jj1... (Bech32m) one-character errors
// Low-order X25519 keys are covered in crypto_vectors.rs (envelope_refuses_low_order_keys) and are not repeated here.
//
// Tests whose name starts with `known_limit_` PASS today on purpose: they document a property of today's design that is a
// known weakness (TEST-PLAN section 0). They are not hidden; when the design changes, the test must be changed with it.
// Tests marked #[ignore = "known defect: ..."] FAIL today; they hold the assertion that should be true after a fix.
use jj_core::chain::sha;
use jj_core::services::{is_address, read_address, verify_mailbox_manifest, verify_site, write_address};
use jj_core::wallet::{self, Account};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::collections::HashSet;
use x25519_dalek::{PublicKey, StaticSecret};

/// RFC 8410 X25519 SubjectPublicKeyInfo prefix (same as `SPKI_X` in src/wallet.rs).
const SPKI_X: &str = "302a300506032b656e032100";
/// Same alphabet as services.rs (Bech32).
const BECH32: &str = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";

// ------------------------------------------------------------------ helpers
struct Person { seed: [u8; 64], account: Account, secret: StaticSecret, mailbox: String }

/// deterministic test person: 24 words from fixed entropy (test keys only)
fn person(n: u8) -> Person {
    let words = wallet::from_mnemonic(&[n; 32]).expect("words");
    let seed = wallet::seed(&words, "");
    let account = wallet::account(&seed, 0);
    let (secret, mailbox) = wallet::derive_mailbox(&seed, 0);
    Person { seed, account, secret, mailbox }
}
fn field<'a>(z: &'a Value, name: &str) -> &'a str { z[name].as_str().expect("envelope field") }
fn with(z: &Value, name: &str, value: Value) -> Value {
    let mut o = z.clone();
    o[name] = value;
    o
}
fn without(z: &Value, name: &str) -> Value {
    let mut o = z.clone();
    o.as_object_mut().unwrap().remove(name);
    o
}
/// flips bit `mask` of byte `i` of a hex field
fn flip(hex_text: &str, i: usize, mask: u8) -> String {
    let mut b = hex::decode(hex_text).expect("hex");
    b[i] ^= mask;
    hex::encode(b)
}
fn random_secret(i: u32) -> StaticSecret {
    let mut b = [0u8; 32];
    b[..4].copy_from_slice(&i.to_le_bytes());
    b[31] = 0x40;
    StaticSecret::from(b)
}
/// seals an arbitrary inner record the way write_mail does: { ic: inner, imza: sig }
fn seal_inner(inner: &str, sig: Option<&str>, mailbox: &str) -> Value {
    let outer = match sig { Some(s) => json!({ "ic": inner, "imza": s }), None => json!({ "ic": inner }) };
    wallet::seal_envelope(&outer.to_string(), mailbox).expect("seal")
}
fn inner_of(sender: &str, subject: &str, text: &str, time_: i64) -> String {
    json!({ "kimden": sender, "konu": subject, "metin": text, "zaman": time_ }).to_string()
}
/// the X25519 form of an Ed25519 key (as libsodium crypto_sign_ed25519_sk_to_curve25519 does: SHA-512 of the seed, first half; clamping is done by x25519)
fn ed_to_x(ed_seed: &[u8; 32]) -> StaticSecret {
    let h = Sha512::digest(ed_seed);
    let mut x = [0u8; 32];
    x.copy_from_slice(&h[..32]);
    StaticSecret::from(x)
}

// ------------------------------------------------------------------ 0. baseline (so every "does not open" below means something)
#[test]
fn baseline_envelope_and_mail_open_for_the_recipient() {
    let (a, b) = (person(1), person(2));
    let z = wallet::seal_envelope("baseline text", &b.mailbox).expect("seal");
    assert_eq!(wallet::open_envelope(&z, &b.secret).as_deref(), Some("baseline text"));
    let m = wallet::write_mail(&a.account, &b.mailbox, "subject", "body", 1_794_000_000_000).expect("write");
    let r = wallet::open_mail(&m, &b.secret).expect("open");
    assert!(r.sig_ok && r.sender == a.account.address && r.subject == "subject" && r.text == "body" && r.time_ == 1_794_000_000_000);
    // the public mailbox key is exactly the X25519 public key of the secret
    assert_eq!(b.mailbox, format!("{}{}", SPKI_X, hex::encode(PublicKey::from(&b.secret).as_bytes())));
}

// ------------------------------------------------------------------ 1. wrong key
#[test]
fn wrong_mailbox_key_cannot_open() {
    let (a, b, c) = (person(1), person(2), person(3));
    let z = wallet::seal_envelope("for b only", &b.mailbox).unwrap();
    assert_eq!(wallet::open_envelope(&z, &a.secret), None, "the sender's mailbox key opened it");
    assert_eq!(wallet::open_envelope(&z, &c.secret), None, "a third mailbox key opened it");
    // b's other accounts (same 24 words, other index) do not open it either
    for no in 1..6 { assert_eq!(wallet::open_envelope(&z, &wallet::derive_mailbox(&b.seed, no).0), None, "account {no} of the same words opened it"); }
    for i in 0..64 { assert_eq!(wallet::open_envelope(&z, &random_secret(i)), None, "random key {i} opened it"); }
    let m = wallet::write_mail(&a.account, &b.mailbox, "s", "t", 1).unwrap();
    assert!(wallet::open_mail(&m, &c.secret).is_none());
    assert!(wallet::open_mail(&m, &a.secret).is_none());
}

// ------------------------------------------------------------------ 2. tampering with each envelope field
#[test]
fn tampered_ephemeral_key_is_rejected() {
    let b = person(2);
    let z = wallet::seal_envelope("tamper gecici", &b.mailbox).unwrap();
    let g = field(&z, "gecici").to_string();
    assert_eq!(hex::decode(&g).unwrap().len(), 44);
    for i in 0..44 {
        for mask in [0x01u8, 0x10] {
            let t = with(&z, "gecici", json!(flip(&g, i, mask)));
            assert_eq!(wallet::open_envelope(&t, &b.secret), None, "gecici byte {i} mask {mask:#x} changed and it still opened");
        }
    }
    let other = wallet::seal_envelope("x", &b.mailbox).unwrap();
    for bad in [json!(field(&other, "gecici")), json!(b.mailbox), json!(person(1).mailbox), json!(""), json!("zz"), json!(g[24..].to_string()), json!(g[..86].to_string()), json!(format!("{}00", g)), json!(5), Value::Null] {
        assert_eq!(wallet::open_envelope(&with(&z, "gecici", bad.clone()), &b.secret), None, "gecici = {bad} opened");
    }
    assert_eq!(wallet::open_envelope(&without(&z, "gecici"), &b.secret), None);
    // an Ed25519 SPKI prefix in front of the same key bytes is not an X25519 key
    assert_eq!(wallet::open_envelope(&with(&z, "gecici", json!(format!("302a300506032b6570032100{}", &g[24..]))), &b.secret), None);
}

#[test]
fn tampered_iv_is_rejected() {
    let b = person(2);
    let z = wallet::seal_envelope("tamper iv", &b.mailbox).unwrap();
    let iv = field(&z, "iv").to_string();
    assert_eq!(iv.len(), 24);
    for i in 0..12 { for mask in [0x01u8, 0x80] { assert_eq!(wallet::open_envelope(&with(&z, "iv", json!(flip(&iv, i, mask))), &b.secret), None, "iv byte {i} changed and it still opened"); } }
    for bad in [json!(""), json!(&iv[..22]), json!(format!("{}00", iv)), json!(format!("{}0", iv)), json!("zz".repeat(12)), json!(12), Value::Null] {
        assert_eq!(wallet::open_envelope(&with(&z, "iv", bad.clone()), &b.secret), None, "iv = {bad} opened");
    }
    assert_eq!(wallet::open_envelope(&without(&z, "iv"), &b.secret), None);
}

#[test]
fn tampered_tag_is_rejected() {
    let b = person(2);
    let z = wallet::seal_envelope("tamper etiket", &b.mailbox).unwrap();
    let tag = field(&z, "etiket").to_string();
    assert_eq!(tag.len(), 32);
    for i in 0..16 { for mask in [0x01u8, 0x80] { assert_eq!(wallet::open_envelope(&with(&z, "etiket", json!(flip(&tag, i, mask))), &b.secret), None, "etiket byte {i} changed and it still opened"); } }
    for bad in [json!(""), json!(&tag[..30]), json!(format!("{}00", tag)), json!("00".repeat(16)), json!(16), Value::Null] {
        assert_eq!(wallet::open_envelope(&with(&z, "etiket", bad.clone()), &b.secret), None, "etiket = {bad} opened");
    }
    assert_eq!(wallet::open_envelope(&without(&z, "etiket"), &b.secret), None);
}

#[test]
fn tampered_ciphertext_is_rejected() {
    let b = person(2);
    let text = "tamper icerik: every single byte of this ciphertext is checked";
    let z = wallet::seal_envelope_with(text, &b.mailbox, &wallet::Padding::mail()).unwrap();
    let c = field(&z, "icerik").to_string();
    assert_eq!(c.len(), 2 * 256, "padded to the 256-byte bucket");
    for i in 0..c.len() / 2 { for mask in [0x01u8, 0x80] { assert_eq!(wallet::open_envelope(&with(&z, "icerik", json!(flip(&c, i, mask))), &b.secret), None, "icerik byte {i} changed and it still opened"); } }
    for bad in [json!(""), json!(&c[..c.len() - 2]), json!(format!("{}00", c)), json!(format!("00{}", c)), json!(format!("{}0", c)), json!(1), Value::Null] {
        assert_eq!(wallet::open_envelope(&with(&z, "icerik", bad.clone()), &b.secret), None, "icerik = {bad} opened");
    }
    assert_eq!(wallet::open_envelope(&without(&z, "icerik"), &b.secret), None);
    // a tampered mail envelope does not open as mail either
    let m = wallet::write_mail(&person(1).account, &b.mailbox, "s", "t", 1).unwrap();
    assert!(wallet::open_mail(&with(&m, "icerik", json!(flip(field(&m, "icerik"), 0, 1))), &b.secret).is_none());
}

#[test]
fn fields_from_two_envelopes_cannot_be_mixed() {
    let b = person(2);
    let (z1, z2) = (wallet::seal_envelope("first", &b.mailbox).unwrap(), wallet::seal_envelope("other", &b.mailbox).unwrap());
    for name in ["gecici", "iv", "etiket", "icerik"] {
        assert_eq!(wallet::open_envelope(&with(&z1, name, z2[name].clone()), &b.secret), None, "{name} taken from another envelope and it still opened");
    }
}

/// open_envelope used to join icerik and etiket and let AES-GCM split off the last 16 bytes, so the boundary between the two
/// fields was not checked: moving one byte from the tag into the ciphertext gave a DIFFERENT envelope that opened to the
/// same text (malleable encoding; it defeated byte-based duplicate detection). Was a known defect (#12): etiket must be 16 bytes.
#[test]
fn tag_must_be_exactly_16_bytes() {
    let b = person(2);
    let z = wallet::seal_envelope("boundary", &b.mailbox).unwrap();
    let (c, t) = (field(&z, "icerik").to_string(), field(&z, "etiket").to_string());
    let shifted = with(&with(&z, "icerik", json!(format!("{}{}", c, &t[..2]))), "etiket", json!(t[2..].to_string()));
    assert_eq!(wallet::open_envelope(&shifted, &b.secret), None, "a 15-byte etiket was accepted (boundary shifted into icerik)");
    let shifted_back = with(&with(&z, "icerik", json!(c[..c.len() - 2].to_string())), "etiket", json!(format!("{}{}", &c[c.len() - 2..], t)));
    assert_eq!(wallet::open_envelope(&shifted_back, &b.secret), None, "a 17-byte etiket was accepted (boundary shifted into etiket)");
}

/// hex::decode accepts upper-case hex, so the same envelope had many spellings that all opened. The node identified a mail by
/// the raw text of its `iv` while the work stamp covers only tag and content, so a re-cased `iv` let the SAME mail be stored
/// again without new work (see tests/e2e/mail-privacy-test.mjs, replay checks). Was a known defect (#12): only lower-case hex
/// opens, and the node refuses an envelope that is not in that form.
#[test]
fn envelope_fields_must_be_canonical_lower_case_hex() {
    let b = person(2);
    // a field made only of digits has no upper-case form; seal until every field has a letter (an unpadded short body is
    // 18 hex characters, all digits about once in 5,000)
    let z = (0..64).map(|_| wallet::seal_envelope("canonical", &b.mailbox).unwrap())
        .find(|z| ["iv", "etiket", "icerik"].iter().all(|n| field(z, n).to_uppercase() != field(z, n))).unwrap();
    for name in ["iv", "etiket", "icerik"] {
        let upper = with(&z, name, json!(field(&z, name).to_uppercase()));
        assert_eq!(wallet::open_envelope(&upper, &b.secret), None, "upper-case {name} still opened");
    }
    let g = field(&z, "gecici");
    let upper_key = with(&z, "gecici", json!(format!("{}{}", &g[..24], g[24..].to_uppercase())));
    assert_eq!(wallet::open_envelope(&upper_key, &b.secret), None, "upper-case gecici key still opened");
}

// ------------------------------------------------------------------ 3. tampering inside: sender, subject, text, time, signature
#[test]
fn tampered_inner_fields_show_signature_invalid() {
    let (a, b, c) = (person(1), person(2), person(3));
    let inner = inner_of(&a.account.address, "subject", "text", 1_794_000_000_000);
    let sig = a.account.sign_(inner.as_bytes());
    // control: the genuine inner record re-sealed by anyone still verifies (the signature, not the envelope, proves the sender)
    let ok = wallet::open_mail(&seal_inner(&inner, Some(&sig), &b.mailbox), &b.secret).unwrap();
    assert!(ok.sig_ok && ok.sender == a.account.address);
    let cases: Vec<(&str, String)> = vec![
        ("kimden -> c", inner_of(&c.account.address, "subject", "text", 1_794_000_000_000)),
        ("konu", inner_of(&a.account.address, "subject!", "text", 1_794_000_000_000)),
        ("metin", inner_of(&a.account.address, "subject", "text.", 1_794_000_000_000)),
        ("zaman", inner_of(&a.account.address, "subject", "text", 1_794_000_000_001)),
        ("re-formatted JSON", inner.replace(",", ", ")),
        ("extra field", json!({ "kimden": a.account.address, "konu": "subject", "metin": "text", "zaman": 1_794_000_000_000i64, "x": 1 }).to_string()),
    ];
    for (name, t) in &cases {
        let r = wallet::open_mail(&seal_inner(t, Some(&sig), &b.mailbox), &b.secret).expect("opens (the envelope itself is fine)");
        assert!(!r.sig_ok, "{name} changed but the signature still holds");
    }
    // kimden changed: the mail shows the claimed sender, but marked invalid
    let r = wallet::open_mail(&seal_inner(&cases[0].1, Some(&sig), &b.mailbox), &b.secret).unwrap();
    assert_eq!(r.sender, c.account.address);
    assert!(!r.sig_ok);
    // the signature itself
    let sigs: Vec<(&str, Option<String>)> = vec![
        ("flipped first byte", Some(flip(&sig, 0, 1))),
        ("flipped last byte", Some(flip(&sig, 63, 0x80))),
        ("upper-case", Some(sig.to_uppercase())),
        ("another account's signature over the same text", Some(c.account.sign_(inner.as_bytes()))),
        ("the sender's signature over other text", Some(a.account.sign_(b"other"))),
        ("truncated", Some(sig[..126].to_string())),
        ("empty", Some(String::new())),
        ("missing", None),
    ];
    for (name, s) in &sigs {
        let r = wallet::open_mail(&seal_inner(&inner, s.as_deref(), &b.mailbox), &b.secret).expect("opens");
        assert!(!r.sig_ok, "signature {name} accepted");
        assert_eq!(r.sender, a.account.address);
    }
    // a sender that is not an 88-hex address (jj1 form, garbage) is never shown as signed
    for sender in [write_address(&a.account.address).unwrap(), "someone".to_string(), a.account.address.to_uppercase()] {
        let t = inner_of(&sender, "s", "t", 1);
        let r = wallet::open_mail(&seal_inner(&t, Some(&a.account.sign_(t.as_bytes())), &b.mailbox), &b.secret).unwrap();
        assert!(!r.sig_ok, "sender {sender} shown as signed");
    }
    // a forger who signs with his own key is shown as himself, never as a
    let forged = inner_of(&c.account.address, "from a, honestly", "t", 1);
    let r = wallet::open_mail(&seal_inner(&forged, Some(&c.account.sign_(forged.as_bytes())), &b.mailbox), &b.secret).unwrap();
    assert!(r.sig_ok && r.sender == c.account.address);
    // broken inner records do not open as mail at all
    for outer in [json!({ "ic": "not json", "imza": sig }), json!({ "imza": sig }), json!({ "ic": 5 }), json!("text")] {
        let z = wallet::seal_envelope(&outer.to_string(), &b.mailbox).unwrap();
        assert!(wallet::open_mail(&z, &b.secret).is_none(), "{outer} opened as mail");
    }
}

// ------------------------------------------------------------------ 4. recipient mix-up and re-addressing
#[test]
fn envelope_for_a_is_not_openable_by_b_and_cannot_be_readdressed() {
    let (a, b, c) = (person(1), person(2), person(3));
    let to_a = wallet::write_mail(&c.account, &a.mailbox, "for a", "secret for a", 1).unwrap();
    let to_b = wallet::write_mail(&c.account, &b.mailbox, "for b", "secret for b", 1).unwrap();
    assert!(wallet::open_mail(&to_a, &a.secret).is_some() && wallet::open_mail(&to_b, &b.secret).is_some());
    assert!(wallet::open_mail(&to_a, &b.secret).is_none() && wallet::open_mail(&to_b, &a.secret).is_none());
    // without a's key nobody can turn a's envelope into one for b: any mix of the two envelopes opens for neither
    for name in ["gecici", "iv", "etiket", "icerik"] {
        let mixed = with(&to_a, name, to_b[name].clone());
        assert!(wallet::open_mail(&mixed, &a.secret).is_none() && wallet::open_mail(&mixed, &b.secret).is_none(), "mixed {name} opened");
        let mixed = with(&to_b, name, to_a[name].clone());
        assert!(wallet::open_mail(&mixed, &a.secret).is_none() && wallet::open_mail(&mixed, &b.secret).is_none(), "mixed {name} opened");
    }
    // the shared secret depends on both keys: b's DH with a's ephemeral key is not a's DH
    let g = hex::decode(&field(&to_a, "gecici")[24..]).unwrap();
    let eph = PublicKey::from(<[u8; 32]>::try_from(g.as_slice()).unwrap());
    assert_ne!(a.secret.diffie_hellman(&eph).as_bytes(), b.secret.diffie_hellman(&eph).as_bytes());
}

/// Sign-then-encrypt without naming the recipient inside the signed part ("surreptitious forwarding", D. Davis 2001):
/// b receives a signed mail from a, opens it and re-seals the same { ic, imza } to c. c used to see a valid signature from a,
/// as if a had written to c. Was a known defect (#13): write_mail now puts the recipient mailbox (`kime`) into the signed inner
/// record and open_mail compares it with the opener's own mailbox. The older form without `kime` still opens (see section 12).
#[test]
fn signed_mail_forwarded_to_a_third_party_is_not_shown_as_addressed_to_them() {
    let (a, b, c) = (person(1), person(2), person(3));
    let to_b = wallet::write_mail(&a.account, &b.mailbox, "for b only", "b, the meeting is at 10", 1_794_000_000_000).unwrap();
    let opened = wallet::open_envelope(&to_b, &b.secret).unwrap();      // b opens it ...
    let forwarded = wallet::seal_envelope(&opened, &c.mailbox).unwrap();         // ... and re-seals the same signed record to c
    let r = wallet::open_mail(&forwarded, &c.secret).expect("c opens it");
    assert!(!r.sig_ok, "c sees a valid signature from a on a mail a addressed to b");
    assert!(!r.to_me, "c is shown as the recipient of a mail a addressed to b");
    assert_eq!(r.sender, a.account.address);
    // control: b, the real recipient, sees it signed and addressed to b
    let r = wallet::open_mail(&to_b, &b.secret).unwrap();
    assert!(r.sig_ok && r.to_me);
    // the recipient is inside the signature: changing kime breaks it
    let p: Value = serde_json::from_str(&opened).unwrap();
    let inner = p["ic"].as_str().unwrap().replace(&b.mailbox, &c.mailbox);
    assert_ne!(inner, p["ic"].as_str().unwrap());
    let r = wallet::open_mail(&seal_inner(&inner, p["imza"].as_str(), &c.mailbox), &c.secret).unwrap();
    assert!(!r.sig_ok && !r.to_me, "re-addressed kime still verifies");
}

// ------------------------------------------------------------------ 5. fresh ephemeral key and IV on every envelope
#[test]
fn every_envelope_uses_a_fresh_ephemeral_key_and_iv() {
    let b = person(2);
    let (mut keys, mut ivs, mut tags, mut contents) = (HashSet::new(), HashSet::new(), HashSet::new(), HashSet::new());
    const N: usize = 2000;
    for _ in 0..N {
        let z = wallet::seal_envelope("the same plaintext every time", &b.mailbox).unwrap();
        let (g, iv) = (field(&z, "gecici"), field(&z, "iv"));
        assert!(g.len() == 88 && g.starts_with(SPKI_X) && iv.len() == 24, "envelope format: {z}");
        assert_ne!(g, b.mailbox, "the ephemeral key equals the recipient's mailbox key");
        keys.insert(g.to_string());
        ivs.insert(iv.to_string());
        tags.insert(field(&z, "etiket").to_string());
        contents.insert(field(&z, "icerik").to_string());
    }
    assert_eq!(keys.len(), N, "an ephemeral key repeated");
    assert_eq!(ivs.len(), N, "an iv repeated");
    assert_eq!(tags.len(), N, "a GCM tag repeated");
    assert_eq!(contents.len(), N, "a ciphertext repeated for the same plaintext");
}

#[test]
fn same_plaintext_sealed_twice_gives_different_output() {
    let (a, b) = (person(1), person(2));
    let (z1, z2) = (wallet::seal_envelope("same", &b.mailbox).unwrap(), wallet::seal_envelope("same", &b.mailbox).unwrap());
    for name in ["gecici", "iv", "etiket", "icerik"] { assert_ne!(z1[name], z2[name], "{name} is the same for the same plaintext"); }
    assert_eq!(wallet::open_envelope(&z1, &b.secret), wallet::open_envelope(&z2, &b.secret));
    // mail with the same subject, text and time as well
    let (m1, m2) = (wallet::write_mail(&a.account, &b.mailbox, "s", "t", 7).unwrap(), wallet::write_mail(&a.account, &b.mailbox, "s", "t", 7).unwrap());
    for name in ["gecici", "iv", "etiket", "icerik"] { assert_ne!(m1[name], m2[name], "mail {name} is the same"); }
}

// ------------------------------------------------------------------ 6. the sender's long-term keys do not open what it sent
#[test]
fn senders_long_term_keys_cannot_open_what_they_sent() {
    let (a, b) = (person(1), person(2));
    let m = wallet::write_mail(&a.account, &b.mailbox, "sent by a", "only b reads this", 1).unwrap();
    // a's own mailbox keys (all accounts of a's 24 words)
    for no in 0..6 { assert!(wallet::open_mail(&m, &wallet::derive_mailbox(&a.seed, no).0).is_none(), "a's mailbox {no} opened it"); }
    // a's account (signing) key, used raw as an X25519 scalar and converted the libsodium way
    let ed = wallet::derive_(&a.seed, &wallet::path_(0)).unwrap();
    assert!(wallet::open_mail(&m, &StaticSecret::from(ed)).is_none(), "a's signing key opened it");
    assert!(wallet::open_mail(&m, &ed_to_x(&ed)).is_none(), "a's signing key (as X25519) opened it");
    // only b's mailbox key does
    assert!(wallet::open_mail(&m, &b.secret).unwrap().sig_ok);
}

// ------------------------------------------------------------------ 7. KNOWN LIMIT (TEST-PLAN 0 #5): no forward secrecy on the recipient side
/// KNOWN LIMIT, documented on purpose (TEST-PLAN section 0, #5). This test PASSES today and that is the weakness:
/// the mailbox key is fixed and derived from the 24 words (derive_mailbox), there is no rotation and no ratchet,
/// so whoever learns the mailbox key (stolen words or device) opens EVERY old envelope ever sent to that mailbox.
/// The sender side is fine (fresh ephemeral key per envelope, see above). When periodic mailbox keys or a ratchet
/// are added, this test must be turned around (old envelopes must stay closed) and renamed.
/// Epoch keys (tests/epoch_mailbox.rs, DESIGN-GAPS 3b step 1) narrow this for a leak of a DEVICE's epoch keys only; the old
/// key below and every epoch key still come from the 24 words, so a leaked seed opens everything, as stated here.
#[test]
fn known_limit_no_recipient_forward_secrecy_leaked_mailbox_key_opens_all_old_envelopes() {
    let b = person(2);
    let senders = [person(1), person(3), person(4)];
    let day = 86_400_000i64;
    let start = 1_767_225_600_000i64;          // 2026-01-01
    // a year of mail and messages to b's mailbox
    let mut sent = Vec::new();
    for i in 0..36i64 {
        let s = &senders[(i % 3) as usize];
        let text = format!("old secret number {i}");
        sent.push((text.clone(), wallet::write_mail(&s.account, &b.mailbox, "old", &text, start + i * 10 * day).unwrap()));
    }
    // the mailbox key never changes: the same words always give the same key, whenever it is derived
    let (leaked, public_again) = wallet::derive_mailbox(&b.seed, 0);
    assert_eq!(public_again, b.mailbox);
    assert_eq!(leaked.to_bytes(), b.secret.to_bytes());
    // the leak: only the 32 bytes of the mailbox key are needed
    let thief = StaticSecret::from(leaked.to_bytes());
    let opened = sent.iter().filter(|(text, z)| wallet::open_mail(z, &thief).map(|m| &m.text == text && m.sig_ok).unwrap_or(false)).count();
    assert_eq!(opened, sent.len(), "known limit changed: a leaked mailbox key no longer opens every old envelope; update this test");
}

// ------------------------------------------------------------------ 8. KNOWN LIMIT (TEST-PLAN 0 #6): mail tag is constant per mailbox
/// KNOWN LIMIT, documented on purpose (TEST-PLAN section 0, #6). PASSES today.
/// The mail tag is sha("jj-mail|" + mailbox)[..24]: one value per mailbox, forever, so anyone watching a node sees how much
/// mail a mailbox gets and when. The message tag rotates every day (sha("jj-mesaj|" + mailbox + "|" + day)).
/// Both are computed from the PUBLIC mailbox key, and mailbox manifests are public (/mailboxes), so an observer can map
/// every tag back to its owner's address (mail always, messages for any day it computes).
/// Epoch mailboxes (caps "epoch1") file mail under a daily tag (mail_tag_day, tests/epoch_mailbox.rs) instead; this constant
/// tag stays for the old key and for older senders, and the daily tag is still computable from the public manifest.
#[test]
fn known_limit_mail_tag_is_constant_per_mailbox_while_message_tag_changes_daily() {
    let (a, b, c) = (person(1), person(2), person(3));
    let is_tag = |t: &str| t.len() == 24 && t.bytes().all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x));
    // mail tag: constant, no time input at all
    let t = wallet::mail_tag(&b.mailbox);
    assert!(is_tag(&t));
    assert_eq!(t, sha(&format!("jj-mail|{}", b.mailbox))[..24]);
    for _ in 0..3 { assert_eq!(wallet::mail_tag(&b.mailbox), t, "known limit changed: the mail tag is no longer constant; update this test"); }
    assert_ne!(wallet::mail_tag(&a.mailbox), t);
    // message tag: a new value every day (two years of days, all different), never equal to the mail tag
    let day0 = 20_400i64;
    let mut days = HashSet::new();
    for d in day0..day0 + 730 {
        let m = wallet::message_tag(&b.mailbox, d);
        assert!(is_tag(&m));
        assert_eq!(m, sha(&format!("jj-mesaj|{}|{}", b.mailbox, d))[..24]);
        assert_ne!(m, t);
        assert_ne!(m, wallet::message_tag(&a.mailbox, d));
        days.insert(m);
    }
    assert_eq!(days.len(), 730, "a message tag repeated across days");
    // linkability: from the public manifests alone an observer maps tags to owners
    let manifests: Vec<Value> = [&a, &b, &c].iter().map(|p| wallet::mailbox_manifest(&p.account, &p.mailbox, 1)).collect();
    let mut owner_of_tag = std::collections::HashMap::new();
    for m in &manifests {
        let (owner, _) = verify_mailbox_manifest(m).unwrap();
        let body: Value = serde_json::from_str(m["govde"].as_str().unwrap()).unwrap();
        let mailbox = body["kutu"].as_str().unwrap().to_string();
        owner_of_tag.insert(wallet::mail_tag(&mailbox), owner.clone());
        owner_of_tag.insert(wallet::message_tag(&mailbox, day0), owner);
    }
    assert_eq!(owner_of_tag.get(&t), Some(&b.account.address), "known limit changed: the mail tag no longer reveals the owner; update this test");
    assert_eq!(owner_of_tag.get(&wallet::message_tag(&b.mailbox, day0)), Some(&b.account.address));
}

// ------------------------------------------------------------------ 9. padding (TEST-PLAN 0 #7, DESIGN-GAPS 3c)
// Format 1: plaintext = 0xFF, 0x01, text length (u32 big-endian), text, zero bytes up to the bucket (256 B, 1 KB, 4 KB, 16 KB,
// 64 KB, then multiples of 64 KB; never over the kind's envelope limit). The ciphertext body is as long as the padded plaintext.
const HEADER: usize = 6;
/// the largest text that fits in a padded plaintext of `size` bytes
fn fits(size: usize) -> usize { size - HEADER }
/// every bucket boundary of a padding setting, up to its limit: the buckets, the 64 KB steps, and the limit itself
fn boundaries(p: &wallet::Padding) -> Vec<usize> {
    let mut v: Vec<usize> = p.buckets.iter().copied().chain((2..=p.max / p.step + 1).map(|k| k * p.step)).filter(|&b| b < p.max).collect();
    v.push(p.max);
    v
}

#[test]
fn padded_envelope_round_trips_at_every_bucket_boundary() {
    let b = person(2);
    for padding in [wallet::Padding::mail(), wallet::Padding::message()] {
        let edges = boundaries(&padding);
        for (k, &edge) in edges.iter().enumerate() {
            for n in [fits(edge) - 1, fits(edge), fits(edge) + 1] {
                let text: String = (0..n).map(|i| (b'a' + (i % 26) as u8) as char).collect();
                let z = wallet::seal_envelope_with(&text, &b.mailbox, &padding).unwrap();
                assert_eq!(wallet::open_envelope(&z, &b.secret).as_deref(), Some(text.as_str()), "{n} bytes (edge {edge}) does not round trip");
                let body = field(&z, "icerik").len() / 2;
                let expect = if n <= fits(edge) { edge } else { edges.get(k + 1).copied().unwrap_or(n + HEADER) };
                assert_eq!(body, expect, "{n} bytes: body {body}, expected the bucket {expect} (max {})", padding.max);
                assert_eq!((field(&z, "etiket").len(), field(&z, "iv").len(), field(&z, "gecici").len()), (32, 24, 88));
            }
        }
    }
    // the empty text and multi-byte UTF-8 also round trip
    for t in ["", "é", "ğüşiöç 中文 🙂"] { assert_eq!(wallet::open_envelope(&wallet::seal_envelope(t, &b.mailbox).unwrap(), &b.secret).as_deref(), Some(t)); }
}

#[test]
fn ciphertext_length_is_the_same_within_a_bucket() {
    let (a, b) = (person(1), person(2));
    let mail = wallet::Padding::mail();
    let mut low = 0usize;
    for edge in boundaries(&mail).into_iter().take(7) {
        let lens: HashSet<usize> = [low, low + 1, (low + fits(edge)) / 2, fits(edge)].iter().map(|&n| field(&wallet::seal_envelope_with(&"x".repeat(n), &b.mailbox, &mail).unwrap(), "icerik").len()).collect();
        assert_eq!(lens.into_iter().collect::<Vec<_>>(), vec![2 * edge], "texts of {low}..={} bytes do not all give a {edge}-byte body", fits(edge));
        low = fits(edge) + 1;
    }
    // mail: a few more letters in the text give the same ciphertext length (was base + 2k before padding)
    let base = field(&wallet::write_mail_with(&a.account, &b.mailbox, "same subject", "short", 1, &mail).unwrap(), "icerik").len();
    for k in [1usize, 2, 15, 16, 17, 100] {
        let longer = wallet::write_mail_with(&a.account, &b.mailbox, "same subject", &format!("short{}", "y".repeat(k)), 1, &mail).unwrap();
        assert_eq!(field(&longer, "icerik").len(), base, "mail length leaks for k = {k}");
    }
    // messages: between 4 KB and the message limit every envelope is as long as the limit
    let m = wallet::Padding::message();
    for n in [4091usize, 6000, fits(m.max)] { assert_eq!(field(&wallet::seal_envelope_with(&"x".repeat(n), &b.mailbox, &m).unwrap(), "icerik").len(), 2 * m.max); }
    // a bucket override is honoured, and the opener does not depend on it
    let custom = wallet::Padding { buckets: vec![100], step: 500, max: 10_000 };
    let z = wallet::seal_envelope_with("short", &b.mailbox, &custom).unwrap();
    assert_eq!(field(&z, "icerik").len(), 200);
    assert_eq!(wallet::open_envelope(&z, &b.secret).as_deref(), Some("short"));
    assert_eq!(field(&wallet::seal_envelope_with(&"x".repeat(200), &b.mailbox, &custom).unwrap(), "icerik").len(), 1000);
}

#[test]
fn malformed_padding_is_refused() {
    let b = person(2);
    let good = wallet::pad_text("hello", &wallet::Padding::mail()).unwrap();
    assert_eq!(good.len(), 256);
    assert_eq!(wallet::open_envelope(&wallet::seal_bytes(&good, &b.mailbox).unwrap(), &b.secret).as_deref(), Some("hello"));
    let changed = |f: &dyn Fn(&mut Vec<u8>)| { let mut p = good.clone(); f(&mut p); p };
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("unknown format 0", changed(&|p| p[1] = 0)),
        ("unknown format 2", changed(&|p| p[1] = 2)),
        ("length one past the end", changed(&|p| p[2..6].copy_from_slice(&(251u32).to_be_bytes()))),
        ("length far past the end", changed(&|p| p[2..6].copy_from_slice(&u32::MAX.to_be_bytes()))),
        ("non-zero padding byte", changed(&|p| p[200] = 1)),
        ("non-zero last byte", changed(&|p| *p.last_mut().unwrap() = 0x80)),
        ("length shorter than the text (text bytes left in the padding)", changed(&|p| p[2..6].copy_from_slice(&(3u32).to_be_bytes()))),
        ("text not UTF-8", changed(&|p| p[6] = 0xC3)),
        ("header cut short", vec![0xFF, 0x01, 0, 0, 0]),
        ("mark only", vec![0xFF]),
        ("older form, not UTF-8", vec![b'a', 0xFF, b'b']),
    ];
    for (what, p) in cases {
        let z = wallet::seal_bytes(&p, &b.mailbox).unwrap();
        assert_eq!(wallet::open_envelope(&z, &b.secret), None, "malformed padding opened: {what}");
        assert!(wallet::open_mail(&z, &b.secret).is_none(), "malformed padding opened as mail: {what}");
    }
    // length zero with all-zero padding is the empty text, and an empty plaintext is the older form of the empty text
    assert_eq!(wallet::open_envelope(&wallet::seal_bytes(&changed(&|p| { p[2..6].copy_from_slice(&0u32.to_be_bytes()); p[6..11].fill(0); }), &b.mailbox).unwrap(), &b.secret).as_deref(), Some(""));
    assert_eq!(wallet::open_envelope(&wallet::seal_bytes(&[], &b.mailbox).unwrap(), &b.secret).as_deref(), Some(""));
}

// ------------------------------------------------------------------ 10. mailbox manifest (identity of the mailbox; MITM protection)
fn manifest_signed_by(signer: &Account, body: &Value) -> Value {
    let b = body.to_string();
    json!({ "govde": b, "imza": signer.sign_(b.as_bytes()) })
}
fn body(owner: &str, mailbox: &str, version: Value) -> Value { json!({ "tur": "kutu", "sahip": owner, "kutu": mailbox, "surum": version }) }

#[test]
fn mailbox_manifest_valid_versions() {
    let a = person(1);
    for v in [1i64, 2, 1_000_000, 1_794_000_000_000, 9_007_199_254_740_991] {
        assert_eq!(verify_mailbox_manifest(&wallet::mailbox_manifest(&a.account, &a.mailbox, v)), Ok((a.account.address.clone(), v)), "version {v}");
    }
}

#[test]
fn mailbox_manifest_bad_version_is_broken() {
    let a = person(1);
    for v in [json!(0), json!(-1), json!(1.5), json!("1"), json!(9_007_199_254_740_992u64), json!(1e300), Value::Null, json!([1]), json!(true)] {
        let m = manifest_signed_by(&a.account, &body(&a.account.address, &a.mailbox, v.clone()));
        assert_eq!(verify_mailbox_manifest(&m), Err("broken"), "version {v} accepted");
    }
    let mut no_version = body(&a.account.address, &a.mailbox, json!(1));
    no_version.as_object_mut().unwrap().remove("surum");
    assert_eq!(verify_mailbox_manifest(&manifest_signed_by(&a.account, &no_version)), Err("broken"));
}

#[test]
fn mailbox_manifest_signed_by_someone_else_is_rejected() {
    let (a, c) = (person(1), person(3));
    // c announces "a's mailbox is c's key" and signs it with c's key: rejected, a's mailbox cannot be replaced
    let fake = manifest_signed_by(&c.account, &body(&a.account.address, &c.mailbox, json!(99)));
    assert_eq!(verify_mailbox_manifest(&fake), Err("not-owner"));
    // c's own manifest is valid, but it is c's (the owner returned is always the signer)
    assert_eq!(verify_mailbox_manifest(&wallet::mailbox_manifest(&c.account, &c.mailbox, 99)).map(|x| x.0), Ok(c.account.address.clone()));
    // a's genuine manifest edited after signing: mailbox key swapped, version raised, owner changed
    let genuine = wallet::mailbox_manifest(&a.account, &a.mailbox, 5);
    let g: Value = serde_json::from_str(genuine["govde"].as_str().unwrap()).unwrap();
    for (name, edited) in [("kutu", with(&g, "kutu", json!(c.mailbox))), ("surum", with(&g, "surum", json!(6))), ("sahip", with(&g, "sahip", json!(c.account.address)))] {
        let m = with(&genuine, "govde", json!(edited.to_string()));
        assert_eq!(verify_mailbox_manifest(&m), Err("not-owner"), "{name} edited after signing was accepted");
    }
    // the signature covers the exact text: re-formatted govde fails
    let spaced = with(&genuine, "govde", json!(genuine["govde"].as_str().unwrap().replace(",", ", ")));
    assert_eq!(verify_mailbox_manifest(&spaced), Err("not-owner"));
    // broken or missing signatures
    let sig = genuine["imza"].as_str().unwrap().to_string();
    for s in [json!(flip(&sig, 0, 1)), json!(sig.to_uppercase()), json!(""), json!(&sig[..126]), json!(5), Value::Null] {
        assert_eq!(verify_mailbox_manifest(&with(&genuine, "imza", s.clone())), Err("not-owner"), "signature {s} accepted");
    }
    assert_eq!(verify_mailbox_manifest(&without(&genuine, "imza")), Err("not-owner"));
}

#[test]
fn mailbox_manifest_malformed_is_broken() {
    let a = person(1);
    let addr = a.account.address.clone();
    let cases: Vec<(&str, Value)> = vec![
        ("tur site", json!({ "tur": "site", "sahip": addr, "kutu": a.mailbox, "surum": 1 })),
        ("tur missing", json!({ "sahip": addr, "kutu": a.mailbox, "surum": 1 })),
        ("sahip jj1 form", body(&write_address(&addr).unwrap(), &a.mailbox, json!(1))),
        ("sahip upper-case", body(&addr.to_uppercase(), &a.mailbox, json!(1))),
        ("sahip short", body(&addr[..86], &a.mailbox, json!(1))),
        ("kutu 79 hex", body(&addr, &"a".repeat(79), json!(1))),
        ("kutu 101 hex", body(&addr, &"a".repeat(101), json!(1))),
        ("kutu upper-case", body(&addr, &a.mailbox.to_uppercase(), json!(1))),
        ("kutu not hex", body(&addr, &"g".repeat(88), json!(1))),
        ("kutu empty", body(&addr, "", json!(1))),
    ];
    for (name, b) in &cases {
        assert_eq!(verify_mailbox_manifest(&manifest_signed_by(&a.account, b)), Err("broken"), "{name} accepted");
    }
    for m in [json!({}), json!({ "govde": "not json", "imza": "00" }), json!({ "govde": body(&addr, &a.mailbox, json!(1)), "imza": "00" }), json!({ "govde": 5 }), json!("x")] {
        assert_eq!(verify_mailbox_manifest(&m), Err("broken"), "{m} accepted");
    }
}

#[test]
fn site_and_mailbox_manifests_cannot_stand_in_for_each_other() {
    let a = person(1);
    let site = wallet::site_manifest(&a.account, &[("index.html".to_string(), b"<p>hi</p>".to_vec())], 1);
    assert!(verify_site(&site).is_ok(), "control: the site manifest is valid as a site");
    assert_eq!(verify_mailbox_manifest(&site), Err("broken"), "a signed site manifest was accepted as a mailbox manifest");
    let mailbox = wallet::mailbox_manifest(&a.account, &a.mailbox, 1);
    assert!(verify_site(&mailbox).is_err(), "a signed mailbox manifest was accepted as a site");
}

// ------------------------------------------------------------------ 11. jj1 addresses: one wrong character is caught (F363)
#[test]
fn read_address_catches_every_single_character_error() {
    for n in [1u8, 2, 3, 200] {
        let inner = person(n).account.address;
        let text = write_address(&inner).unwrap();
        assert!(text.starts_with("jj1") && is_address(&inner));
        assert_eq!(read_address(&text), Some(inner.clone()), "round trip");
        assert_eq!(read_address(&text.to_uppercase()), Some(inner.clone()), "all upper-case is valid Bech32m");
        assert_eq!(read_address(&format!("  {}\n", text)), Some(inner.clone()), "surrounding white space is trimmed");
        let chars: Vec<char> = text.chars().collect();
        // every substitution at every position (prefix and separator included)
        for i in 0..chars.len() {
            for c in BECH32.chars().chain(['j', '1', 'b', 'o', 'i']) {
                if c == chars[i] { continue; }
                let mut t = chars.clone();
                t[i] = c;
                let t: String = t.into_iter().collect();
                assert_eq!(read_address(&t), None, "one character changed at {i} ({} -> {c}) and it still reads: {t}", chars[i]);
            }
        }
        // adjacent swaps, one character deleted, one character inserted, one character in the other case
        for i in 3..chars.len() {
            if i + 1 < chars.len() && chars[i] != chars[i + 1] {
                let mut t = chars.clone();
                t.swap(i, i + 1);
                assert_eq!(read_address(&t.into_iter().collect::<String>()), None, "swap at {i} still reads");
            }
            let mut d = chars.clone();
            d.remove(i);
            assert_eq!(read_address(&d.into_iter().collect::<String>()), None, "deleting {i} still reads");
            let mut ins = chars.clone();
            ins.insert(i, 'q');
            assert_eq!(read_address(&ins.into_iter().collect::<String>()), None, "inserting at {i} still reads");
            let mut mixed = chars.clone();
            if mixed[i].is_ascii_alphabetic() {
                mixed[i] = mixed[i].to_ascii_uppercase();
                assert_eq!(read_address(&mixed.into_iter().collect::<String>()), None, "mixed case at {i} still reads");
            }
        }
    }
    for bad in ["", "jj1", "jj1qqqqqq", "bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq"] { assert_eq!(read_address(bad), None, "{bad:?} read as an address"); }
}

// ------------------------------------------------------------------ 12. backward compatibility: envelopes and mail written before #4, #12, #13
// The envelope and the mail as the wallet wrote them before the canonical-form, low-order and recipient rules, built here
// independently of src/wallet.rs, step by step as the old seal_envelope and write_mail did (the original JavaScript wallet,
// tests/e2e/lib/mailbox.mjs seal / writeMail, writes the same bytes): X25519 with a fresh ephemeral key, HKDF-SHA256 "jj-zarf",
// AES-256-GCM, every field lower-case hex from a byte encoder, a 16-byte tag; the signed inner record without `kime`.
fn old_seal(text: &str, mailbox: &str, ephemeral: [u8; 32], iv: [u8; 12]) -> Value {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    use hkdf::Hkdf;
    use sha2::Sha256;
    let to = PublicKey::from(<[u8; 32]>::try_from(hex::decode(mailbox.strip_prefix(SPKI_X).unwrap()).unwrap().as_slice()).unwrap());
    let e = StaticSecret::from(ephemeral);
    let mut key = [0u8; 32];
    Hkdf::<Sha256>::new(None, e.diffie_hellman(&to).as_bytes()).expand(b"jj-zarf", &mut key).unwrap();
    let c = Aes256Gcm::new_from_slice(&key).unwrap().encrypt(Nonce::from_slice(&iv), text.as_bytes()).unwrap();
    let (content, tag) = c.split_at(c.len() - 16);
    json!({ "gecici": format!("{}{}", SPKI_X, hex::encode(PublicKey::from(&e).as_bytes())), "iv": hex::encode(iv), "etiket": hex::encode(tag), "icerik": hex::encode(content) })
}
fn old_mail(sender: &Account, mailbox: &str, subject: &str, text: &str, time_: i64, ephemeral: [u8; 32], iv: [u8; 12]) -> Value {
    let inner = json!({ "kimden": sender.address, "konu": subject, "metin": text, "zaman": time_ }).to_string();
    old_seal(&json!({ "ic": inner, "imza": sender.sign_(inner.as_bytes()) }).to_string(), mailbox, ephemeral, iv)
}

#[test]
fn old_format_envelopes_and_mail_still_open() {
    let (a, b, c) = (person(1), person(2), person(3));
    let mut opened = 0;
    for i in 0..64u8 {
        let (eph, iv) = ([i.wrapping_mul(37).wrapping_add(1); 32], [i; 12]);
        // a message envelope (plain text inside), as stored in zarflar.jsonl by an older node
        let z = old_seal(&format!("old message {i}"), &b.mailbox, eph, iv);
        assert_eq!(wallet::open_envelope(&z, &b.secret), Some(format!("old message {i}")), "old envelope {i} no longer opens: {z}");
        // a mail written by an older wallet (no kime in the signed record), as stored in hizmet.jsonl
        let m = old_mail(&a.account, &b.mailbox, "old subject", &format!("old body {i}"), 1_790_000_000_000 + i as i64, eph, iv);
        let r = wallet::open_mail(&m, &b.secret).expect("old mail no longer opens");
        assert!(r.sig_ok, "old mail {i}: the sender signature is no longer accepted");
        assert!(!r.to_me, "old mail {i}: shown as addressed to the reader although the recipient is not signed");
        assert_eq!((r.sender.as_str(), r.subject.as_str(), r.text.as_str(), r.time_), (a.account.address.as_str(), "old subject", format!("old body {i}").as_str(), 1_790_000_000_000 + i as i64));
        // still only for b
        assert!(wallet::open_mail(&m, &c.secret).is_none());
        opened += 1;
    }
    assert_eq!(opened, 64);
    // a fixed old envelope (fixed ephemeral key and iv): same bytes every run
    let fixed = old_seal("fixed old envelope", &b.mailbox, [0x42; 32], [0x24; 12]);
    assert_eq!(fixed, old_seal("fixed old envelope", &b.mailbox, [0x42; 32], [0x24; 12]));
    assert_eq!(wallet::open_envelope(&fixed, &b.secret).as_deref(), Some("fixed old envelope"));
    // the old form forwarded by its recipient still shows the sender's signature, but never as addressed to the third party
    let old = old_mail(&a.account, &b.mailbox, "s", "t", 1, [9; 32], [9; 12]);
    let forwarded = wallet::seal_envelope_with(&wallet::open_envelope(&old, &b.secret).unwrap(), &c.mailbox, &wallet::Padding::mail()).unwrap();
    let r = wallet::open_mail(&forwarded, &c.secret).unwrap();
    assert!(r.sig_ok && !r.to_me);
    // the forwarded copy is written in the padded form, the old one is not: the same reader opens both
    assert_eq!(field(&forwarded, "icerik").len() % 512, 0);
    assert_eq!(field(&old, "icerik").len() / 2, wallet::open_envelope(&old, &b.secret).unwrap().len());
}

/// What the wallet writes now keeps the same outer envelope (four lower-case hex fields of the old sizes, so every node takes
/// it), and the inner record keeps kimden, konu, metin, zaman with their old meaning; `kime` is one more signed field.
/// The plaintext is padded (format 1): a wallet older than the padding cannot open it (it expects UTF-8 text).
#[test]
fn new_mail_keeps_the_old_envelope_format() {
    let (a, b) = (person(1), person(2));
    let m = wallet::write_mail(&a.account, &b.mailbox, "subject", "body", 7).unwrap();
    let keys: Vec<&String> = m.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["gecici", "iv", "etiket", "icerik"]);
    for name in ["gecici", "iv", "etiket", "icerik"] { assert_eq!(field(&m, name), field(&m, name).to_lowercase()); }
    let p: Value = serde_json::from_str(&wallet::open_envelope(&m, &b.secret).unwrap()).unwrap();
    let inner: Value = serde_json::from_str(p["ic"].as_str().unwrap()).unwrap();
    assert_eq!((inner["kimden"].as_str(), inner["kime"].as_str(), inner["konu"].as_str(), inner["metin"].as_str(), inner["zaman"].as_i64()),
        (Some(a.account.address.as_str()), Some(b.mailbox.as_str()), Some("subject"), Some("body"), Some(7)));
    // an older reader checks the signature over the raw inner text, as before
    assert!(jj_core::chain::sig_valid(&a.account.address, p["imza"].as_str().unwrap(), p["ic"].as_str().unwrap().as_bytes()));
    let r = wallet::open_mail(&m, &b.secret).unwrap();
    assert!(r.sig_ok && r.to_me);
    // a mailbox key written in upper case is still the same recipient
    let up = format!("{}{}", SPKI_X, b.mailbox[24..].to_uppercase());
    let r = wallet::open_mail(&wallet::write_mail(&a.account, &up, "s", "t", 1).unwrap(), &b.secret).unwrap();
    assert!(r.sig_ok && r.to_me);
}

// Padding ships OFF by default (older wallets cannot open format 1); the default seal is the older, unpadded form.
#[test]
fn padding_is_off_by_default_until_clients_are_migrated() {
    let b = person(2);
    assert!(!wallet::PADDING_DEFAULT_ON);
    let text = "short";
    let z = wallet::seal_envelope(text, &b.mailbox).unwrap();
    assert_eq!(field(&z, "icerik").len() / 2, text.len(), "unpadded: the body is the text itself");
    assert_eq!(wallet::open_envelope(&z, &b.secret).as_deref(), Some(text));
    let p = wallet::seal_envelope_with(text, &b.mailbox, &wallet::Padding::mail()).unwrap();
    assert_eq!(field(&p, "icerik").len(), 2 * 256);
    assert_eq!(wallet::open_envelope(&p, &b.secret).as_deref(), Some(text));
}

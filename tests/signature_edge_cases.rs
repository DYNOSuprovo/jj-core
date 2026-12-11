// Edge cases of signature verification. Run: cargo test --release --offline --test signature_edge_cases -- --nocapture
// Checked: valid signature, wrong message, signature tweaked with S + L (a tx must not get a second valid signature),
// small-order (weak) public key, non-canonical key encoding.
use ed25519_dalek::{Signer, SigningKey};
use jj_core::chain::sig_valid;

const SPKI: &str = "302a300506032b6570032100";
// Order L of the Ed25519 group, little-endian
const L: [u8; 32] = [0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10];

fn address(a: &[u8; 32]) -> String { format!("{}{}", SPKI, hex::encode(a)) }
fn add_mod(a: &[u8], b: &[u8; 32]) -> [u8; 32] {
    let (mut o, mut in_hand) = ([0u8; 32], 0u16);
    for i in 0..32 { let t = a[i] as u16 + b[i] as u16 + in_hand; o[i] = t as u8; in_hand = t >> 8; }
    o
}

#[test]
fn signature_edge_cases() {
    let key = SigningKey::from_bytes(&[7u8; 32]);
    let open_ = key.verifying_key().to_bytes();
    let message = b"jj signature edge case test";
    let sig = key.sign(message).to_bytes();
    let name = address(&open_);

    let valid = sig_valid(&name, &hex::encode(sig), message);
    let wrong_message = sig_valid(&name, &hex::encode(sig), b"baska mesaj");
    let mut tweaked = sig;
    tweaked[32..].copy_from_slice(&add_mod(&sig[32..], &L));
    let s_plus_l = sig_valid(&name, &hex::encode(tweaked), message);
    // Small-order key: the identity point (y = 1). With R = identity, S = 0, is there a "valid signature" for every message?
    let mut unit = [0u8; 32]; unit[0] = 1;
    let mut weak_sig = [0u8; 64]; weak_sig[0] = 1;
    let weak = sig_valid(&address(&unit), &hex::encode(weak_sig), message);
    // The same identity point, non-canonically encoded (y = p + 1)
    let mut non_canonical = [0xffu8; 32]; non_canonical[0] = 0xee; non_canonical[31] = 0x7f;
    let non_canonical_holds = sig_valid(&address(&non_canonical), &hex::encode(weak_sig), message);

    println!("valid signature accepted: {valid}");
    println!("wrong message accepted: {wrong_message}");
    println!("signature tweaked with S + L accepted: {s_plus_l}");
    println!("weak (small-order) key accepted for any message: {weak}");
    println!("non-canonical key encoding accepted: {non_canonical_holds}");
    assert!(valid && !wrong_message && !s_plus_l, "basic signature rules are broken");
    assert!(!weak && !non_canonical_holds, "weak or non-canonical key is accepted");
    // All encodings of small-order points (the original JavaScript prototype computes the same list at startup)
    let small = ["0100000000000000000000000000000000000000000000000000000000000000", "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
        "0000000000000000000000000000000000000000000000000000000000000080", "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
        "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f", "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85",
        "0000000000000000000000000000000000000000000000000000000000000000", "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa",
        "0100000000000000000000000000000000000000000000000000000000000080", "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"];
    let mut accept_a = 0;
    for k in small { for s0 in [0u8, 1] { let mut sig_bytes = [0u8; 64]; sig_bytes[..32].copy_from_slice(&hex::decode(k).unwrap()); sig_bytes[32] = s0; if sig_valid(&format!("{}{}", SPKI, k), &hex::encode(sig_bytes), message) { accept_a += 1; } } }
    // Real key, but the signature's R is small-order: none may pass
    let mut accept_r = 0;
    for k in small { let mut sig_bytes = sig; sig_bytes[..32].copy_from_slice(&hex::decode(k).unwrap()); if sig_valid(&name, &hex::encode(sig_bytes), message) { accept_r += 1; } }
    println!("forged signatures accepted with the 10 small-order key encodings: {accept_a} · signatures with small-order R accepted: {accept_r}");
    assert!(accept_a == 0 && accept_r == 0);
}

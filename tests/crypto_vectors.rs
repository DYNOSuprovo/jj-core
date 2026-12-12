// Known-answer and edge-case tests for the cryptography JJ relies on.
// Run: cargo test --release --offline --test crypto_vectors -- --nocapture
//
// Sources and licenses
//   tests/vectors/wycheproof_*.json   C2SP/wycheproof (testvectors_v1), Apache-2.0. Loaded at runtime, unchanged.
//   tests/vectors/bip39_trezor_vectors.json   trezor/python-mnemonic vectors.json, MIT (see LICENSE-python-mnemonic).
//   Hard-coded vectors are copied only from published specifications, each cited where it is used:
//     RFC 8032 section 7.1 (Ed25519), RFC 5869 Appendix A (HKDF-SHA256), RFC 7914 section 12 (scrypt),
//     SLIP-0010 (satoshilabs/slips, slip-0010.md, "Test vector 1/2 for ed25519").
//   The SPKI prefixes are the DER encodings from RFC 8410 (id-Ed25519 1.3.101.112, id-X25519 1.3.101.110).
//
// What goes through JJ's own code and what goes through the crates JJ wraps:
//   Ed25519 verify  -> jj_core::chain::sig_valid (address format, canonical key, verify_strict)
//   Ed25519 sign    -> jj_core::wallet::account_from_seed / Account::sign_
//   X25519          -> x25519_dalek::StaticSecret::diffie_hellman (what wallet::seal_envelope / open_envelope call)
//   AES-256-GCM     -> aes_gcm::Aes256Gcm (what the keystore and the envelope call)
//   BIP39           -> wallet::from_mnemonic (entropy -> words), wallet::to_bytes_ (words -> entropy + checksum), wallet::seed
//   SLIP-0010       -> wallet::derive_ (private key), wallet::account_from_seed (public key / address)
//   HKDF, scrypt    -> hkdf / scrypt crates with the same parameters types JJ uses
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hkdf::Hkdf;
use jj_core::chain::sig_valid;
use jj_core::wallet;
use serde_json::{json, Value};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

/// Same value as `SPKI` in src/chain.rs and `SPKI_ED` in src/wallet.rs (RFC 8410 Ed25519 SubjectPublicKeyInfo prefix).
const SPKI_ED: &str = "302a300506032b6570032100";
/// Same value as `SPKI_X` in src/wallet.rs (RFC 8410 X25519 SubjectPublicKeyInfo prefix).
const SPKI_X: &str = "302a300506032b656e032100";

fn load(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("vectors").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("cannot parse {}: {e}", path.display()))
}
fn s(v: &Value) -> &str { v.as_str().expect("string field") }
fn hx(v: &Value) -> Vec<u8> { hex::decode(s(v)).expect("hex field") }
fn arr32(b: &[u8]) -> [u8; 32] { b.try_into().expect("32 bytes") }
fn ed_address(key_hex: &str) -> String { format!("{}{}", SPKI_ED, key_hex) }

// ------------------------------------------------------------------ 1. Ed25519 (Wycheproof) through chain::sig_valid

/// Wycheproof "valid" cases that JJ rejects on purpose. Expected empty: every valid case uses a canonical,
/// prime-order key, a canonical S < L and a non-small-order R, so verify_strict + canonical_key accept them all.
const ED_VALID_REJECTED_BY_DESIGN: &[(u64, &str)] = &[];

/// Wycheproof "acceptable" cases and the choice JJ makes for each (true = accepted).
///   152..=159 SmallOrderPublicKey: the key is a torsion point. Rejected: verify_strict refuses small-order A
///             (otherwise the identity key would have a "signature" for every message; see tests/signature_edge_cases.rs).
///   160..=180 MixedOrderPublicKey: prime-order point plus a torsion component. JJ has no subgroup check on A; these
///             signatures satisfy the cofactorless equation [S]B = R + [k]A, so verify_strict accepts them.
///             A stricter policy (reject keys outside the prime-order subgroup) would reject them. Not a forgery:
///             producing such a signature needs the private scalar of the prime-order part.
fn ed_acceptable_choice(id: u64) -> Option<bool> {
    match id {
        152..=159 => Some(false),
        160..=180 => Some(true),
        _ => None,
    }
}

#[test]
fn ed25519_wycheproof_sig_valid() {
    let v = load("wycheproof_ed25519_test.json");
    let (mut n, mut valid_ok, mut invalid_ok, mut acc_yes, mut acc_no) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut fail: Vec<String> = Vec::new();
    let mut invalid_accepted: Vec<u64> = Vec::new();
    for g in v["testGroups"].as_array().unwrap() {
        let pk = s(&g["publicKey"]["pk"]);
        // the address format JJ uses is exactly the DER SubjectPublicKeyInfo Wycheproof publishes
        assert_eq!(s(&g["publicKeyDer"]), ed_address(pk), "SPKI prefix differs from Wycheproof publicKeyDer");
        let address = ed_address(pk);
        for t in g["tests"].as_array().unwrap() {
            n += 1;
            let id = t["tcId"].as_u64().unwrap();
            let ok = sig_valid(&address, s(&t["sig"]), &hx(&t["msg"]));
            match s(&t["result"]) {
                "valid" => {
                    let by_design = ED_VALID_REJECTED_BY_DESIGN.iter().any(|(i, _)| *i == id);
                    if ok == by_design { fail.push(format!("tcId {id} valid: sig_valid={ok}, by-design reject={by_design}")); }
                    if ok { valid_ok += 1; }
                }
                "invalid" => if ok { invalid_accepted.push(id); } else { invalid_ok += 1; },
                "acceptable" => {
                    match ed_acceptable_choice(id) {
                        Some(want) if want == ok => {}
                        want => fail.push(format!("tcId {id} acceptable ({:?}): sig_valid={ok}, table says {want:?}", t["flags"])),
                    }
                    if ok { acc_yes += 1; } else { acc_no += 1; }
                }
                r => fail.push(format!("tcId {id}: unknown result {r}")),
            }
        }
    }
    println!("ed25519 wycheproof: {n} cases; valid accepted {valid_ok}; invalid rejected {invalid_ok}; acceptable accepted {acc_yes} / rejected {acc_no}");
    assert_eq!(n, v["numberOfTests"].as_u64().unwrap());
    assert!(invalid_accepted.is_empty(), "DEFECT: sig_valid accepts Wycheproof invalid cases {invalid_accepted:?}");
    assert!(fail.is_empty(), "{}", fail.join("\n"));
    assert_eq!((acc_yes, acc_no), (21, 8), "acceptable split changed");
}

// ------------------------------------------------------------------ 2. X25519 (Wycheproof) as the envelope uses it

fn x25519_cases() -> Vec<Value> {
    let v = load("wycheproof_x25519_test.json");
    let mut o = Vec::new();
    for g in v["testGroups"].as_array().unwrap() {
        assert_eq!(s(&g["curve"]), "curve25519");
        o.extend(g["tests"].as_array().unwrap().iter().cloned());
    }
    assert_eq!(o.len() as u64, v["numberOfTests"].as_u64().unwrap());
    o
}
/// Public keys whose shared secret is all zero (low-order points, also in non-canonical encodings).
fn low_order_publics() -> Vec<[u8; 32]> {
    let mut o: Vec<[u8; 32]> = x25519_cases().iter().filter(|t| hx(&t["shared"]).iter().all(|b| *b == 0)).map(|t| arr32(&hx(&t["public"]))).collect();
    o.sort(); o.dedup();
    o
}

#[test]
fn x25519_wycheproof_diffie_hellman() {
    let (mut valid, mut acceptable, mut zero) = (0, 0, 0);
    let mut fail = Vec::new();
    for t in x25519_cases() {
        let id = t["tcId"].as_u64().unwrap();
        let secret = StaticSecret::from(arr32(&hx(&t["private"])));
        let shared = secret.diffie_hellman(&PublicKey::from(arr32(&hx(&t["public"]))));
        let want = hx(&t["shared"]);
        // x25519-dalek computes RFC 7748 for every input (twist and non-canonical u included), so every
        // valid and acceptable case must give the published shared secret.
        if shared.as_bytes()[..] != want[..] { fail.push(format!("tcId {id} {:?}: shared secret differs", t["flags"])); }
        let all_zero = want.iter().all(|b| *b == 0);
        if shared.was_contributory() == all_zero { fail.push(format!("tcId {id}: was_contributory disagrees with an all-zero secret")); }
        if all_zero { zero += 1; }
        match s(&t["result"]) { "valid" => valid += 1, "acceptable" => acceptable += 1, r => fail.push(format!("tcId {id}: result {r}")) }
    }
    println!("x25519 wycheproof: valid {valid}, acceptable {acceptable}, all-zero shared secret {zero}");
    assert!(fail.is_empty(), "{}", fail.join("\n"));
    assert!(zero > 0);
}

#[test]
fn envelope_round_trip() {
    let (secret, public) = wallet::derive_mailbox(&[7u8; 64], 0);
    assert!(public.starts_with(SPKI_X) && public.len() == 88);
    let z = wallet::seal_envelope("vector test", &public).expect("seal");
    assert_eq!(wallet::open_envelope(&z, &secret).as_deref(), Some("vector test"));
    let (other, _) = wallet::derive_mailbox(&[7u8; 64], 1);
    assert_eq!(wallet::open_envelope(&z, &other), None, "another mailbox must not open it");
}

/// The envelope key is HKDF-SHA256(salt none, ikm = X25519 shared secret, info "jj-zarf") (src/wallet.rs envelope_key).
fn zero_secret_envelope_key() -> [u8; 32] {
    let mut o = [0u8; 32];
    Hkdf::<Sha256>::new(None, &[0u8; 32]).expand(b"jj-zarf", &mut o).unwrap();
    o
}

/// RFC 7748 section 6.1: a party MAY check for the all-zero shared secret and abort.
/// seal_envelope / open_envelope do not: an envelope sealed to a low-order mailbox key is encrypted under
/// HKDF(0^32), which anyone can compute, and open_envelope accepts a low-order ephemeral key.
#[test]
#[ignore = "finding: seal_envelope/open_envelope do not refuse an all-zero X25519 shared secret (RFC 7748 6.1)"]
fn envelope_refuses_low_order_keys() {
    let low = low_order_publics();
    assert!(!low.is_empty());
    let (secret, _) = wallet::derive_mailbox(&[7u8; 64], 0);
    let key = zero_secret_envelope_key();
    let (mut sealed, mut opened) = (Vec::new(), Vec::new());
    for p in &low {
        let mailbox = format!("{}{}", SPKI_X, hex::encode(p));
        if wallet::seal_envelope("secret", &mailbox).is_some() { sealed.push(hex::encode(p)); }
        let iv = [0u8; 12];
        let c = Aes256Gcm::new_from_slice(&key).unwrap().encrypt(Nonce::from_slice(&iv), b"forged".as_ref()).unwrap();
        let (content, tag) = c.split_at(c.len() - 16);
        let z = json!({ "gecici": mailbox, "iv": hex::encode(iv), "etiket": hex::encode(tag), "icerik": hex::encode(content) });
        if wallet::open_envelope(&z, &secret).is_some() { opened.push(hex::encode(p)); }
    }
    println!("low-order keys: {}; sealed to: {}; opened with low-order ephemeral: {}", low.len(), sealed.len(), opened.len());
    assert!(sealed.is_empty(), "seal_envelope encrypts to low-order mailbox keys (key = HKDF(0^32)): {sealed:?}");
    assert!(opened.is_empty(), "open_envelope accepts low-order ephemeral keys: {opened:?}");
}

// ------------------------------------------------------------------ 3. AES-256-GCM (Wycheproof), 96-bit IV, 128-bit tag

#[test]
fn aes256_gcm_wycheproof() {
    let v = load("wycheproof_aes_gcm_test.json");
    let (mut valid, mut invalid, mut groups) = (0, 0, 0);
    let mut fail = Vec::new();
    for g in v["testGroups"].as_array().unwrap() {
        // only the parameters JJ's keystore and envelope use
        if (g["keySize"].as_u64(), g["ivSize"].as_u64(), g["tagSize"].as_u64()) != (Some(256), Some(96), Some(128)) { continue; }
        groups += 1;
        for t in g["tests"].as_array().unwrap() {
            let id = t["tcId"].as_u64().unwrap();
            let (key, iv, aad, msg) = (hx(&t["key"]), hx(&t["iv"]), hx(&t["aad"]), hx(&t["msg"]));
            let mut ct = hx(&t["ct"]);
            ct.extend(hx(&t["tag"]));
            let cipher = Aes256Gcm::new_from_slice(&key).unwrap();
            let nonce = Nonce::from_slice(&iv);
            let opened = cipher.decrypt(nonce, Payload { msg: &ct, aad: &aad });
            match s(&t["result"]) {
                "valid" => {
                    valid += 1;
                    if opened.as_deref().ok() != Some(&msg[..]) { fail.push(format!("tcId {id}: valid case does not decrypt to msg")); }
                    if cipher.encrypt(nonce, Payload { msg: &msg, aad: &aad }).ok().as_deref() != Some(&ct[..]) { fail.push(format!("tcId {id}: encrypt differs")); }
                }
                "invalid" => { invalid += 1; if opened.is_ok() { fail.push(format!("tcId {id} {:?}: invalid case decrypts", t["flags"])); } }
                r => fail.push(format!("tcId {id}: result {r}")),
            }
        }
    }
    println!("aes-256-gcm wycheproof (96-bit iv, 128-bit tag): {groups} group(s), valid {valid}, invalid {invalid}");
    assert!(groups == 1 && valid > 0 && invalid > 0);
    assert!(fail.is_empty(), "{}", fail.join("\n"));
}

// ------------------------------------------------------------------ 4. BIP39 (trezor vectors, English) through the wallet
// Each vector: [entropy, mnemonic, seed with passphrase "TREZOR", BIP32 xprv].
// Not checked: the xprv (BIP32 secp256k1 master key; JJ derives keys with SLIP-0010 ed25519 instead) and the
// non-English lists (JJ ships only the English word list).

#[test]
fn bip39_trezor_english() {
    let v = load("bip39_trezor_vectors.json");
    let list = wallet::word_list();
    let mut n = 0;
    for e in v["english"].as_array().unwrap() {
        let (entropy, words, seed) = (hx(&e[0]), s(&e[1]), hx(&e[2]));
        assert_eq!(wallet::from_mnemonic(&entropy).as_deref(), Some(words), "entropy -> words");
        assert_eq!(wallet::to_bytes_(words).as_deref(), Ok(&entropy[..]), "words -> entropy");
        assert_eq!(&wallet::seed(words, "TREZOR")[..], &seed[..], "seed for {words}");
        // flip the lowest bit of the last word: that bit is always checksum, so the words must be refused
        let mut w: Vec<&str> = words.split(' ').collect();
        let i = list.iter().position(|x| x == w.last().unwrap()).unwrap();
        *w.last_mut().unwrap() = list[i ^ 1];
        assert!(wallet::to_bytes_(&w.join(" ")).is_err(), "bad checksum accepted: {}", w.join(" "));
        n += 1;
    }
    println!("bip39 english vectors: {n}");
    assert_eq!(n, 24);
}

// ------------------------------------------------------------------ 5. SLIP-0010 ed25519 through wallet::derive_
// Source: SLIP-0010 (github.com/satoshilabs/slips, slip-0010.md), "Test vector 1 for ed25519" and
// "Test vector 2 for ed25519". Columns: path, private key, public key (the spec prints it with a leading 00).
// The chain codes are not checked: derive_ returns only the private key.

const SLIP10_SEED_1: &str = "000102030405060708090a0b0c0d0e0f";
const SLIP10_VECTOR_1: &[(&str, &str, &str)] = &[
    ("m", "2b4be7f19ee27bbf30c667b642d5f4aa69fd169872f8fc3059c08ebae2eb19e7", "a4b2856bfec510abab89753fac1ac0e1112364e7d250545963f135f2a33188ed"),
    ("m/0'", "68e0fe46dfb67e368c75379acec591dad19df3cde26e63b93a8e704f1dade7a3", "8c8a13df77a28f3445213a0f432fde644acaa215fc72dcdf300d5efaa85d350c"),
    ("m/0'/1'", "b1d0bad404bf35da785a64ca1ac54b2617211d2777696fbffaf208f746ae84f2", "1932a5270f335bed617d5b935c80aedb1a35bd9fc1e31acafd5372c30f5c1187"),
    ("m/0'/1'/2'", "92a5b23c0b8a99e37d07df3fb9966917f5d06e02ddbd909c7e184371463e9fc9", "ae98736566d30ed0e9d2f4486a64bc95740d89c7db33f52121f8ea8f76ff0fc1"),
    ("m/0'/1'/2'/2'", "30d1dc7e5fc04c31219ab25a27ae00b50f6fd66622f6e9c913253d6511d1e662", "8abae2d66361c879b900d204ad2cc4984fa2aa344dd7ddc46007329ac76c429c"),
    ("m/0'/1'/2'/2'/1000000000'", "8f94d394a8e8fd6b1bc2f3f49f5c47e385281d5c17e65324b0f62483e37e8793", "3c24da049451555d51a7014a37337aa4e12d41e485abccfa46b47dfb2af54b7a"),
];
const SLIP10_SEED_2: &str = "fffcf9f6f3f0edeae7e4e1dedbd8d5d2cfccc9c6c3c0bdbab7b4b1aeaba8a5a29f9c999693908d8a8784817e7b7875726f6c696663605d5a5754514e4b484542";
const SLIP10_VECTOR_2: &[(&str, &str, &str)] = &[
    ("m", "171cb88b1b3c1db25add599712e36245d75bc65a1a5c9e18d76f9f2b1eab4012", "8fe9693f8fa62a4305a140b9764c5ee01e455963744fe18204b4fb948249308a"),
    ("m/0'", "1559eb2bbec5790b0c65d8693e4d0875b1747f4970ae8b650486ed7470845635", "86fab68dcb57aa196c77c5f264f215a112c22a912c10d123b0d03c3c28ef1037"),
    ("m/0'/2147483647'", "ea4f5bfe8694d8bb74b7b59404632fd5968b774ed545e810de9c32a4fb4192f4", "5ba3b9ac6e90e83effcd25ac4e58a1365a9e35a3d3ae5eb07b9e4d90bcf7506d"),
    ("m/0'/2147483647'/1'", "3757c7577170179c7868353ada796c839135b3d30554bbb74a4b1e4a5a58505c", "2e66aa57069c86cc18249aecf5cb5a9cebbfd6fadeab056254763874a9352b45"),
    ("m/0'/2147483647'/1'/2147483646'", "5837736c89570de861ebc173b1086da4f505d4adb387c6a1b1342d5e4ac9ec72", "e33c0f7d81d843c572275f287498e8d408654fdf0d1e065b84e2e6f157aab09b"),
    ("m/0'/2147483647'/1'/2147483646'/2'", "551d333177df541ad876a60ea71f00447931c0a9da16f227c11ea080d7391b8d", "47150c75db263559a70d5778bf36abbab30fb061ad69f69ece61a72b0cfa4fc0"),
];

#[test]
fn slip10_ed25519_vectors() {
    for (seed_hex, table) in [(SLIP10_SEED_1, SLIP10_VECTOR_1), (SLIP10_SEED_2, SLIP10_VECTOR_2)] {
        let seed = hex::decode(seed_hex).unwrap();
        for (path, private, public) in table {
            let k = wallet::derive_(&seed, path).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert_eq!(hex::encode(k), *private, "private key at {path}");
            assert_eq!(wallet::account_from_seed(k).address, ed_address(public), "public key at {path}");
        }
        // ed25519 SLIP-0010 has no non-hardened derivation: JJ must refuse it
        assert!(wallet::derive_(&seed, "m/0").is_err() && wallet::derive_(&seed, "m/0'/1").is_err());
    }
    // JJ's account path and account() use the same derive_
    assert_eq!(wallet::path_(3), "m/44'/19018'/3'/0'/0'");
    let seed = hex::decode(SLIP10_SEED_2).unwrap();
    assert_eq!(wallet::account(&seed, 3).address, wallet::account_from_seed(wallet::derive_(&seed, &wallet::path_(3)).unwrap()).address);
}

// ------------------------------------------------------------------ 6. HKDF-SHA256 and scrypt (the crates JJ uses)

#[test]
fn hkdf_sha256_rfc5869() {
    // RFC 5869 Appendix A, test cases 1-3 (SHA-256): ikm, salt, info, prk, okm
    let cases: [(&str, &str, &str, &str, &str); 3] = [
        ("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b", "000102030405060708090a0b0c", "f0f1f2f3f4f5f6f7f8f9",
         "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5",
         "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"),
        ("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f",
         "606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeaf",
         "b0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff",
         "06a6b88c5853361a06104c9ceb35b45cef760014904671014a193f40c15fc244",
         "b11e398dc80327a1c8e7f78c596a49344f012eda2d4efad8a050cc4c19afa97c59045a99cac7827271cb41c65e590e09da3275600c2f09b8367793a9aca3db71cc30c58179ec3e87c14c01d5c1f3434f1d87"),
        ("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b", "", "",
         "19ef24a32c717b167f33a91d6f648bdf96596776afdb6377ac434c1c293ccb04",
         "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8"),
    ];
    for (ikm, salt, info, prk, okm) in cases {
        let (ikm, salt, info) = (hex::decode(ikm).unwrap(), hex::decode(salt).unwrap(), hex::decode(info).unwrap());
        let (p, h) = Hkdf::<Sha256>::extract(Some(&salt), &ikm);
        assert_eq!(hex::encode(p), prk);
        let mut o = vec![0u8; okm.len() / 2];
        h.expand(&info, &mut o).unwrap();
        assert_eq!(hex::encode(&o), okm);
    }
    // case 3 again with "salt not provided" (None), the form envelope_key uses: same result
    let mut o = [0u8; 42];
    Hkdf::<Sha256>::new(None, &[0x0b; 22]).expand(&[], &mut o).unwrap();
    assert_eq!(hex::encode(o), "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8");
}

#[test]
fn scrypt_rfc7914() {
    // RFC 7914 section 12. The fourth vector (N = 1048576, 1 GiB of memory) is skipped as too heavy.
    let cases: [(&str, &str, u8, u32, u32, &str); 3] = [
        ("", "", 4, 1, 1, "77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442fcd0069ded0948f8326a753a0fc81f17e8d3e0fb2e0d3628cf35e20c38d18906"),
        ("password", "NaCl", 10, 8, 16, "fdbabe1c9d3472007856e7190d01e9fe7c6ad7cbc8237830e77376634b3731622eaf30d92e22a3886ff109279d9830dac727afb94a83ee6d8360cbdfa2cc0640"),
        ("pleaseletmein", "SodiumChloride", 14, 8, 1, "7023bdcb3afd7348461c06cd81fd38ebfda8fbba904f8e3ea9b543f6545da1f2d5432955613f0fcf62d49705242a9af9e61e85dc0d651e40dfcf017b45575887"),
    ];
    for (password, salt, log_n, r, p, want) in cases {
        let params = scrypt::Params::new(log_n, r, p, 64).unwrap();
        let mut o = [0u8; 64];
        scrypt::scrypt(password.as_bytes(), salt.as_bytes(), &params, &mut o).unwrap();
        assert_eq!(hex::encode(o), want, "scrypt N=2^{log_n} r={r} p={p}");
    }
}

// ------------------------------------------------------------------ 7. Ed25519 RFC 8032 through JJ's signing and verification

#[test]
fn ed25519_rfc8032_sign_and_verify() {
    // RFC 8032 section 7.1, TEST 1, TEST 2, TEST 3: secret key, public key, message, signature
    let cases: [(&str, &str, &str, &str); 3] = [
        ("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60", "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a", "",
         "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"),
        ("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb", "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c", "72",
         "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"),
        ("c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7", "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025", "af82",
         "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a"),
    ];
    for (secret, public, message, sig) in cases {
        let message = hex::decode(message).unwrap();
        let a = wallet::account_from_seed(arr32(&hex::decode(secret).unwrap()));
        assert_eq!(a.address, ed_address(public));
        assert_eq!(a.sign_(&message), sig);
        assert!(sig_valid(&a.address, sig, &message));
        let mut other = message.clone();
        other.push(0);
        assert!(!sig_valid(&a.address, sig, &other), "signature must not cover another message");
        // JJ accepts only lowercase hex
        assert!(!sig_valid(&a.address, &sig.to_uppercase(), &message));
    }
}

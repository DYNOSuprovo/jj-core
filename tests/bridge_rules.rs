// Name bridge rules that need no network (issues #15, #16, #17, #25, #26): majority of several endpoints, how RPC replies are classified
// (malformed = unknown, never "no such name"), expiry, binding freshness (tombstone, age), the verified / unverified / suspended state,
// high-S EIP-191 signatures and strict ed25519. Reading real or mock networks is covered by tests/e2e/bridge-*.mjs.
// Run: cargo test --release --test bridge_rules
use jj_core::bridge::*;
use jj_core::services::base64_encode;
use serde_json::json;

const UNR: Result<u32, &str> = Err("unreadable");

// ---------------------------------------------------------------- several endpoints: majority
#[test]
fn majority_of_all_configured_endpoints() {
    assert_eq!(majority(&[Ok(1u32)]), Ok(1), "a single endpoint decides alone");
    assert_eq!(majority(&[UNR]), UNR);
    assert_eq!(majority(&[Ok(1u32), Ok(1)]), Ok(1));
    assert_eq!(majority(&[Ok(1u32), Ok(2)]), UNR, "two endpoints that disagree: unknown");
    assert_eq!(majority(&[Ok(1u32), UNR]), UNR, "two endpoints, one down: no majority");
    assert_eq!(majority(&[Ok(1u32), Ok(2), Ok(1)]), Ok(1), "two of three agree");
    assert_eq!(majority(&[Ok(1u32), UNR, UNR]), UNR, "one answer of three is not a majority");
    assert_eq!(majority(&[Ok(1u32), Ok(2), Ok(3)]), UNR);
    assert_eq!(majority(&[Ok(1u32), Ok(1), Ok(2), Ok(2)]), UNR, "a tie is not a majority");
    assert_eq!(majority(&[Ok(None::<String>), Ok(None), Ok(Some("x".to_string()))]), Ok(None), "\"nothing\" is an answer like any other");
    assert_eq!(majority::<u32>(&[]), UNR);
}

#[test]
fn endpoint_option_parsing_and_single_endpoint_warning() {
    assert_eq!(endpoints("https://a.example, http://127.0.0.1:7990 ,https://a.example,ftp://x,,junk"), vec!["https://a.example".to_string(), "http://127.0.0.1:7990".to_string()]);
    assert!(endpoints("").is_empty());
    let c = BridgeConfig { eth_rpc: endpoints("https://a,https://b,https://c"), sol_rpc: endpoints("https://s"), ..Default::default() };
    assert!(c.open_());
    let w = c.warnings();
    assert_eq!(w.len(), 1, "{:?}", w);
    assert!(w[0].contains("--sol-rpc") && w[0].contains("single endpoint"));
    assert!(!BridgeConfig::default().open_() && BridgeConfig::default().warnings().is_empty());
}

#[test]
fn network_off_and_unknown_names_need_no_read() {
    let c = BridgeConfig::default();
    let signer = "0x0000000000000000000000000000000000000001";
    for name in ["test.eth", "x.base.eth", "x.kaia", "x.sol", "x.polygon"] { assert_eq!(check_owner(&c, name, signer), Err("bridge-off"), "{}", name); }
    assert_eq!(check_owner(&c, "alice.jj", signer), Err("name"));
}

// ---------------------------------------------------------------- RPC replies: malformed or unexpected = unknown
#[test]
fn eth_call_replies_are_classified() {
    let word = "0x000000000000000000000000c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0c0";
    assert_eq!(parse_eth_call(&json!({ "jsonrpc": "2.0", "id": 1, "result": word })), Ok(Some(word[2..].to_string())));
    assert_eq!(parse_eth_call(&json!({ "result": "0xABCD" })), Ok(Some("abcd".into())), "lowercased");
    assert_eq!(parse_eth_call(&json!({ "error": { "code": 3, "message": "execution reverted: ERC721: invalid token ID" } })), Ok(None), "a revert is a definite answer");
    assert_eq!(parse_eth_call(&json!({ "error": { "code": -32000, "message": "evm: execution reverted" } })), Ok(None), "Kaia's revert wording");
    assert_eq!(parse_eth_call(&json!({ "error": { "code": -32000, "message": "internal error" } })), Err("unreadable"));
    assert_eq!(parse_eth_call(&json!({ "jsonrpc": "2.0", "id": 1 })), Err("unreadable"), "no result");
    assert_eq!(parse_eth_call(&json!({ "result": null })), Err("unreadable"));
    assert_eq!(parse_eth_call(&json!({ "result": 5 })), Err("unreadable"));
    assert_eq!(parse_eth_call(&json!({ "result": "1234" })), Err("unreadable"), "no 0x");
    assert_eq!(parse_eth_call(&json!({ "result": "0x12g4" })), Err("unreadable"), "not hex");
    assert_eq!(parse_eth_call(&json!({ "result": "0x123" })), Err("unreadable"), "odd length");
}

#[test]
fn address_and_number_words() {
    assert_eq!(word_address(&format!("{}{}", "0".repeat(24), "ab".repeat(20))), Ok(Some(format!("0x{}", "ab".repeat(20)))));
    assert_eq!(word_address(&"0".repeat(64)), Ok(None), "zero address = nothing");
    assert_eq!(word_address("1234"), Err("unreadable"), "too short (\"short\" mock reply) is unknown, not \"no such name\"");
    assert_eq!(word_address(""), Err("unreadable"), "empty result (\"0x\") is unknown");
    assert_eq!(word_address(&"0".repeat(128)), Err("unreadable"), "too long");
    assert_eq!(word_address(&format!("{}{}", "1".repeat(24), "ab".repeat(20))), Err("unreadable"), "upper bytes set");
    assert_eq!(word_u64(&format!("{}{:016x}", "0".repeat(48), 0x94fbfbfdu64)), Ok(0x94fbfbfd));
    assert_eq!(word_u64(&format!("1{}", "0".repeat(63))), Ok(u64::MAX), "beyond u64: far future");
    assert_eq!(word_u64("1234"), Err("unreadable"));
}

#[test]
fn expiry_and_registrar_label() {
    assert_eq!(registrar_label("vitalik.eth", "eth"), Some("vitalik"));
    assert_eq!(registrar_label("pay.vitalik.eth", "eth"), Some("vitalik"), "a subname's expiry is its registered parent's");
    assert_eq!(registrar_label("jesse.base.eth", "base.eth"), Some("jesse"));
    assert_eq!(registrar_label("a.jesse.base.eth", "base.eth"), Some("jesse"));
    assert_eq!(registrar_label("example.klay", "klay"), Some("example"));
    assert_eq!(kaia_chain_name("example.kaia"), "example.klay");
    assert_eq!(registrar_label("eth", "eth"), None);
    assert_eq!(registrar_label("xeth", "eth"), None);
    let now = 1_800_000_000u64;
    assert!(is_expired(0, now), "never registered at the registrar");
    assert!(is_expired(now, now) && is_expired(now - 1, now));
    assert!(!is_expired(now + 1, now) && !is_expired(u64::MAX, now));
}

#[test]
fn solana_account_replies_are_classified() {
    let root = b58_decode(SOL_ROOT).unwrap();
    let owner = sol_address("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60").unwrap();
    let record = |data: Vec<u8>, program: &str| json!({ "jsonrpc": "2.0", "id": 1, "result": { "context": { "slot": 1 }, "value": { "data": [base64_encode(&data), "base64"], "executable": false, "lamports": 1, "owner": program, "rentEpoch": 0 } } });
    let good = [root.clone(), b58_decode(&owner).unwrap(), vec![0u8; 32]].concat();
    assert_eq!(sol_record_owner(&record(good.clone(), SOL_NAME_PROGRAM)), Ok(Some(owner.clone())));
    assert_eq!(sol_record_owner(&json!({ "result": { "context": { "slot": 1 }, "value": null } })), Ok(None), "no account: no such name");
    assert_eq!(sol_record_owner(&record(vec![0, 0, 0], SOL_NAME_PROGRAM)), Err("unreadable"), "short data (\"short\" mock reply) is unknown");
    assert_eq!(sol_record_owner(&record(good.clone(), "11111111111111111111111111111111")), Err("unreadable"), "account of another program");
    assert_eq!(sol_record_owner(&record([vec![7u8; 32], good[32..].to_vec()].concat(), SOL_NAME_PROGRAM)), Err("unreadable"), "parent is not the .sol root");
    assert_eq!(sol_record_owner(&json!({ "jsonrpc": "2.0", "id": 1 })), Err("unreadable"));
    assert_eq!(sol_record_owner(&json!({ "error": { "code": -32601, "message": "method not found" } })), Err("unreadable"));
    assert_eq!(sol_record_owner(&json!({ "result": { "context": { "slot": 1 } } })), Err("unreadable"), "no value field");
}

// ---------------------------------------------------------------- binding freshness: tombstone, age, future
#[test]
fn binding_freshness() {
    let now = 1_800_000_000_000i64;
    let clock = Some((now, BIND_MAX_AGE_MS));
    assert_eq!(bind_fresh(now, None, None, clock), Ok(()));
    assert_eq!(bind_fresh(now + BIND_FUTURE_MS + 1, None, None, clock), Err("time"));
    assert_eq!(bind_fresh(now + BIND_FUTURE_MS, None, None, clock), Ok(()));
    assert_eq!(bind_fresh(now - 5, Some(now - 5), None, clock), Err("old-version"), "same time as the binding held");
    assert_eq!(bind_fresh(now - 10, Some(now - 5), None, clock), Err("old-version"));
    assert_eq!(bind_fresh(now - 1, Some(now - 5), None, clock), Ok(()), "newer replaces");
    // replay after an unbind: the older (superseded) record and even the last one are refused; a record signed after the removal is taken
    let (older, latest, removed) = (now - 3_000_000, now - 2_000_000, now - 1_000_000);
    assert_eq!(bind_fresh(older, None, Some(removed), clock), Err("tombstone"));
    assert_eq!(bind_fresh(latest, None, Some(removed), clock), Err("tombstone"));
    assert_eq!(bind_fresh(removed, None, Some(removed), clock), Err("tombstone"));
    assert_eq!(bind_fresh(removed + 1, None, Some(removed), clock), Ok(()));
    // maximum age of a new record
    assert_eq!(bind_fresh(now - BIND_MAX_AGE_MS - 1, None, None, clock), Err("too-old"));
    assert_eq!(bind_fresh(now - BIND_MAX_AGE_MS, None, None, clock), Ok(()));
    assert_eq!(bind_fresh(now - BIND_MAX_AGE_MS - 1, None, None, Some((now, 0))), Ok(()), "max age 0: off");
    // the node's own file: no clock checks, but order and tombstones still apply
    assert_eq!(bind_fresh(1, None, None, None), Ok(()));
    assert_eq!(bind_fresh(1, None, Some(2), None), Err("tombstone"));
    assert_eq!(bind_fresh(3, Some(4), None, None), Err("old-version"));
}

#[test]
fn binding_state_after_failed_checks() {
    assert_eq!(BIND_FAIL_LIMIT, 6);
    assert_eq!(bind_state(0, 6), BindState::Verified);
    for n in 1..6 { assert_eq!(bind_state(n, 6), BindState::Unverified, "{} failures", n); }
    assert_eq!(bind_state(6, 6), BindState::Suspended);
    assert_eq!(bind_state(40, 6), BindState::Suspended);
    assert_eq!(bind_state(1, 0), BindState::Suspended, "a limit of 0 behaves as 1");
    assert_eq!((BindState::Verified.code(), BindState::Unverified.code(), BindState::Suspended.code()), ("dogrulandi", "dogrulanamiyor", "askida"));
}

// ---------------------------------------------------------------- signatures (#15, #16)
/// secp256k1 group order n, big-endian
const N: [u8; 32] = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe,
                     0xba, 0xae, 0xdc, 0xe6, 0xaf, 0x48, 0xa0, 0x3b, 0xbf, 0xd2, 0x5e, 0x8c, 0xd0, 0x36, 0x41, 0x41];
fn n_minus(s: &[u8]) -> Vec<u8> {
    let mut o = vec![0u8; 32];
    let mut borrow = 0i16;
    for i in (0..32).rev() {
        let mut d = N[i] as i16 - s[i] as i16 - borrow;
        borrow = if d < 0 { d += 256; 1 } else { 0 };
        o[i] = d as u8;
    }
    o
}

#[test]
fn high_s_eip191_signature_is_refused() {
    let secret = "4c0883a69102937d6231471b5dbb6204fe5129617082792ae468d01a3f362318";
    let address = eth_address(secret).unwrap();
    let text = bind_text("test.eth", "jj1example", 1_800_000_000_000);
    let sig = hex::decode(eth_sign(secret, &text).unwrap().trim_start_matches("0x")).unwrap();
    assert_eq!(eth_signer(&text, &hex::encode(&sig)).as_deref(), Some(address.as_str()), "the wallet's (low-S) signature is accepted");
    // the malleable twin: s' = n - s with the recovery bit flipped recovers the same key; it must be refused
    let mut twin = sig[..32].to_vec();
    twin.extend(n_minus(&sig[32..64]));
    twin.push(if sig[64] == 27 { 28 } else { 27 });
    assert_eq!(eth_signer(&text, &hex::encode(&twin)), None, "high-S signature refused");
    // known example (web3.js docs) still recovers
    let known = "0xb91467e570a6466aa9e9876cbcd013baba02900b8979d43fe208a4a4f339f5fd6007e74cd82e037b800186422fc2da167c747ef045e5d18a5f5d4300f8e1a0291c";
    assert_eq!(eth_signer("Some data", known).as_deref(), Some("0x2c7536e3605d9c16a7a3d7b1898e529396a65c23"));
}

#[test]
fn solana_signature_is_verified_strictly() {
    let secret = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    let (address, sig) = (sol_address(secret).unwrap(), sol_sign(secret, "JJ baglama").unwrap());
    assert!(sol_sig_valid(&address, "JJ baglama", &sig));
    assert!(!sol_sig_valid(&address, "JJ baglamb", &sig));
    // weak key: the identity point (small order). With R = identity and s = 0 the plain (cofactorless) check passes for ANY message;
    // verify_strict refuses weak keys, so this forged "signature" must not pass.
    let mut identity = [0u8; 32];
    identity[0] = 1;
    let weak = b58_encode(&identity);
    let forged = hex::encode([identity.to_vec(), vec![0u8; 32]].concat());
    assert!(!sol_sig_valid(&weak, "JJ baglama\nisim: x.sol", &forged), "small-order key and R refused");
    // a non-canonical s (s + l) is refused too
    let mut b = hex::decode(&sig).unwrap();
    const L: [u8; 32] = [0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
                         0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10];       // group order l, little-endian
    let mut carry = 0u16;
    for i in 0..32 { let v = b[32 + i] as u16 + L[i] as u16 + carry; b[32 + i] = v as u8; carry = v >> 8; }
    if carry == 0 { assert!(!sol_sig_valid(&address, "JJ baglama", &hex::encode(&b)), "s + l refused"); }
}

// Where a node's rules come from (src/rules.rs): a local file, --rules-hash, the options of a new chain; never unchecked from a
// peer, except legacy-shaped rules. The node uses exactly these calls at start (load) and in its network check (peer_mismatch).
// Run: cargo test --release --test rules_source
use jj_core::rules::{canonical, hash, is_legacy, load, peer_mismatch, Given, Start};
use serde_json::{json, Value};

fn named() -> Value { json!({ "timedHeight": 1, "blockTime": 1000, "p2pEncryption": "require", "network": "test-1" }) }
fn legacy() -> Value { json!({ "timedHeight": 1, "blockTime": 60000 }) }
fn peers() -> Vec<String> { vec!["http://a:1".into(), "http://b:1".into()] }
/// load with every peer serving `served`; also how often a peer was asked
fn run(g: Given, served: Option<Value>) -> (Result<Start, String>, usize) {
    let mut asked = 0;
    let r = load(&g, |_| { asked += 1; served.clone() }, || ());
    (r, asked)
}

#[test]
fn hash_is_sha256_of_the_compact_json_in_file_order() {
    let k: Value = serde_json::from_str("{\n  \"blockTime\" : 1000,\n  \"network\": \"t\u{e9}st\" }").unwrap();
    assert_eq!(canonical(&k), "{\"blockTime\":1000,\"network\":\"t\u{e9}st\"}", "no spaces, file order, UTF-8 as it is");
    // the published SHA-256 of "{}" and of the canonical text above, computed outside this code base
    assert_eq!(hash(&json!({})), "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a");
    assert_ne!(hash(&serde_json::from_str("{\"a\":1,\"b\":2}").unwrap()), hash(&serde_json::from_str("{\"b\":2,\"a\":1}").unwrap()), "key order is part of the file");
    // what a peer serves and what is written to disk hash the same
    assert_eq!(hash(&serde_json::from_str(&canonical(&named())).unwrap()), hash(&named()));
}

#[test]
fn joining_without_rules_or_hash_is_refused_and_names_both_options() {
    let p = peers();
    let (r, asked) = run(Given { network: Some("test-1"), peers: &p, rounds: 6, ..Given::default() }, Some(named()));
    let e = r.unwrap_err();
    assert!(e.starts_with("RULES MISSING") && e.contains("rules.json") && e.contains("--rules-hash"), "{e}");
    assert_eq!(asked, 0, "with --network no peer is even asked");
    // legacy-shaped rules from a peer do not help a node that names its network
    assert!(run(Given { network: Some("test-1"), peers: &p, rounds: 1, ..Given::default() }, Some(legacy())).0.is_err());
    // without --network: the peer's rules are those of a new network, so they are not taken either
    for served in [named(), json!({ "timedHeight": 1, "p2pEncryption": "prefer" }), json!({ "network": "" }), json!([1])] {
        let e = run(Given { peers: &p, rounds: 6, ..Given::default() }, Some(served)).0.unwrap_err();
        assert!(e.starts_with("RULES MISSING") && e.contains("rules.json") && e.contains("--rules-hash"), "{e}");
    }
}

#[test]
fn the_hash_takes_exactly_that_file() {
    let (p, h) = (peers(), hash(&named()));
    let g = |h| Given { hash: Some(h), network: Some("test-1"), peers: &p, rounds: 3, ..Given::default() };
    assert_eq!(run(g(&h), Some(named())).0, Ok(Start::Verified(named())));
    // a wrong hash, and altered rules under the right hash
    let zeros = "0".repeat(64);
    assert!(run(g(&zeros), Some(named())).0.unwrap_err().starts_with("RULES HASH MISMATCH"));
    let mut weaker = named(); weaker["p2pEncryption"] = json!("off");
    let (r, asked) = run(g(&h), Some(weaker.clone()));
    assert!(r.unwrap_err().contains(&hash(&weaker)), "the message says what the peer served");
    assert_eq!(asked, 6, "every peer, every round");
    // one lying peer does not stop the honest one
    let r = load(&g(&h), |e| Some(if e == "http://a:1" { weaker.clone() } else { named() }), || ());
    assert_eq!(r, Ok(Start::Verified(named())));
    assert!(run(g(&h), None).0.unwrap_err().starts_with("RULES NOT FOUND"));
    for bad in ["", "abc", &h.to_uppercase()] { assert!(run(g(bad), Some(named())).0.unwrap_err().starts_with("RULES HASH INVALID"), "{bad}"); }
    // legacy-shaped rules can be checked the same way, and the hash wins over --block-time
    let l = hash(&legacy());
    assert_eq!(run(Given { hash: Some(&l), create: true, peers: &p, rounds: 1, ..Given::default() }, Some(legacy())).0, Ok(Start::Verified(legacy())));
}

#[test]
fn a_local_file_or_a_new_chain_asks_nobody() {
    let (p, text, h) = (peers(), canonical(&named()), hash(&named()));
    let (r, asked) = run(Given { file: Some(&text), create: true, peers: &p, rounds: 6, ..Given::default() }, Some(legacy()));
    assert_eq!((r, asked), (Ok(Start::File(named())), 0));
    assert!(run(Given { file: Some(&text), hash: Some(&h), ..Given::default() }, None).0.is_ok());
    let wrong = "1".repeat(64);
    assert!(run(Given { file: Some(&text), hash: Some(&wrong), peers: &p, rounds: 1, ..Given::default() }, Some(named())).0.unwrap_err().starts_with("RULES HASH MISMATCH"));
    // a broken file is never replaced by what a peer says
    for broken in ["", "{", "[]", "1"] { let (r, asked) = run(Given { file: Some(broken), hash: Some(&h), peers: &p, rounds: 1, ..Given::default() }, Some(named())); assert!(r.unwrap_err().starts_with("RULES FILE BROKEN")); assert_eq!(asked, 0); }
    assert_eq!(run(Given { create: true, network: Some("test-1"), peers: &p, rounds: 6, ..Given::default() }, Some(legacy())), (Ok(Start::Create), 0));
}

#[test]
fn the_legacy_network_is_joined_as_before() {
    let p = peers();
    assert!(is_legacy(&legacy()) && is_legacy(&json!({})) && !is_legacy(&named()));
    assert_eq!(run(Given { peers: &p, rounds: 6, ..Given::default() }, Some(legacy())).0, Ok(Start::Legacy(legacy())));
    assert_eq!(run(Given { peers: &p, rounds: 6, ..Given::default() }, None), (Ok(Start::Bare), 12));
    assert_eq!(run(Given { rounds: 6, ..Given::default() }, None), (Ok(Start::Bare), 0));
}

#[test]
fn a_peer_serving_altered_rules_is_dropped() {
    let ours = named();
    assert_eq!(peer_mismatch(&ours, &named()), None);
    for (key, value) in [("blockTime", json!(2000)), ("p2pEncryption", json!("off")), ("extra", json!(1))] {
        let mut k = named(); k[key] = value;
        let why = peer_mismatch(&ours, &k).unwrap();
        assert!(why.starts_with("other rules") && why.contains(&hash(&k)), "{why}");
        assert!(peer_mismatch(&k, &ours).is_some());
    }
    let mut missing = named(); missing.as_object_mut().unwrap().shift_remove("p2pEncryption");
    assert!(peer_mismatch(&ours, &missing).is_some());
    let mut other = named(); other["network"] = json!("test-2");
    assert!(peer_mismatch(&ours, &other).unwrap().starts_with("other network"));
    // legacy with legacy: as before, only the network name counts; legacy with a new unnamed network: dropped
    assert_eq!(peer_mismatch(&legacy(), &json!({})), None);
    let mut new_unnamed = legacy(); new_unnamed["p2pEncryption"] = json!("require");
    assert!(peer_mismatch(&legacy(), &new_unnamed).is_some() && peer_mismatch(&new_unnamed, &legacy()).is_some());
}

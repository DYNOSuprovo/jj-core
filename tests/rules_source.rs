// Where a node's rules come from (src/rules.rs): a local file, --rules-hash, the options of a new chain; never unchecked from a
// peer, except legacy-shaped rules. The node uses exactly these calls at start (load) and in its network check and discovery (compare, may_admit).
// Run: cargo test --release --test rules_source
use jj_core::rules::{canonical, compare, hash, is_legacy, load, may_admit, Given, Notes, Start, Verdict};
use serde_json::{json, Value};

fn named() -> Value { json!({ "timedHeight": 1, "blockTime": 1000, "p2pEncryption": "require", "network": "test-1", "strictBlockHeight": 1, "feeHeight": 1 }) }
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
fn a_chain_without_its_rules_file_is_refused() {
    let p = peers();
    let g = || Given { has_chain: true, peers: &p, rounds: 2, ..Given::default() };
    // whatever a peer serves, or with no peer at all; nobody is asked
    for served in [Some(named()), Some(legacy()), None] {
        let (r, asked) = run(g(), served);
        let e = r.unwrap_err();
        assert!(e.starts_with("RULES MISSING") && e.contains("has a chain") && e.contains("rules.json") && e.contains("--rules-hash") && asked == 0, "{e}");
    }
    // with the file, or with the hash, it starts as before
    let text = canonical(&named());
    assert_eq!(run(Given { file: Some(&text), ..g() }, None).0, Ok(Start::File(named())));
    assert_eq!(run(Given { hash: Some(&hash(&named())), ..g() }, Some(named())).0, Ok(Start::Verified(named())));
    assert_eq!(run(Given { has_chain: false, rounds: 1, ..Given::default() }, None).0, Ok(Start::Bare), "an empty data directory: the legacy default, as before");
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

const TIP: i64 = 100;
fn drops(ours: &Value, theirs: &Value, tip: i64) -> bool {
    let d = matches!(compare(ours, theirs, tip), Verdict::Drop(_));
    assert_eq!(d, matches!(compare(theirs, ours, tip), Verdict::Drop(_)), "both sides judge alike");
    assert_eq!(d, !may_admit(ours, theirs, tip), "discovery and the running check judge alike");
    d
}
fn with(key: &str, v: Value) -> Value { let mut k = named(); k[key] = v; k }

#[test]
fn a_peer_serving_altered_rules_is_dropped() {
    let ours = named();
    assert_eq!(compare(&ours, &named(), TIP), Verdict::Same);
    // keys without a height are in force always, malformed ones too
    for (key, value) in [("blockTime", json!(2000)), ("p2pEncryption", json!("off")), ("extra", json!(1)), ("probers", json!(["x"])), ("feeHeight", json!("200")), ("params", json!([{ "values": {} }])), ("params", json!(7))] {
        let k = with(key, value);
        assert!(drops(&ours, &k, TIP), "{k}");
        let Verdict::Drop(why) = compare(&ours, &k, TIP) else { unreachable!() };
        assert!(why.starts_with("other rules") && why.contains(&hash(&k)), "{why}");
    }
    let mut missing = named(); missing.as_object_mut().unwrap().shift_remove("p2pEncryption");
    assert!(drops(&ours, &missing, TIP) && drops(&ours, &json!([]), TIP));
    assert!(matches!(compare(&ours, &with("network", json!("test-2")), TIP), Verdict::Drop(w) if w.starts_with("other network")));
    // legacy with legacy: a node without rules yet stays, and discovery wants equal rules; legacy with a new unnamed network: dropped
    assert_eq!(compare(&legacy(), &json!({}), TIP), Verdict::Same);
    assert!(!may_admit(&legacy(), &json!({}), TIP) && may_admit(&legacy(), &legacy(), TIP));
    let mut new_unnamed = legacy(); new_unnamed["p2pEncryption"] = json!("require");
    assert!(drops(&legacy(), &new_unnamed, TIP));
}

/// A network without a name has the same safety at a planned change: a warning before the height, the end of the connection from it on
#[test]
fn legacy_rules_with_a_height_are_compared_too() {
    let with = |key: &str, v: Value| { let mut k = legacy(); k[key] = v; k };
    for new in [with("blockLimitHeight", json!(200)), with("finalityV2Height", json!(200)), with("proberSchedule", json!([{ "height": 200, "probers": ["b"] }])), with("params", json!([{ "height": 200, "values": { "blockMaxTxs": 900 } }]))] {
        assert!(!drops(&legacy(), &new, 199), "{new}");
        assert_eq!(compare(&legacy(), &new, 199), Verdict::Future { theirs: Some(200), ours: None }, "{new}");
        assert_eq!(compare(&new, &legacy(), 199), Verdict::Future { theirs: None, ours: Some(200) }, "{new}");
        assert!(drops(&legacy(), &new, 200), "{new}");
    }
    // keys without a height may differ between two such nodes, as before; discovery still wants them equal
    for other in [with("seeds", json!(["http://a:1"])), with("finalityMin", json!(2)), with("probers", json!(["x"]))] {
        assert_eq!(compare(&legacy(), &other, TIP), Verdict::Same, "{other}");
        assert!(!may_admit(&legacy(), &other, TIP), "{other}");
    }
}

/// A peer that announces `{}` stays connected also after a height has passed. That gives its blocks nothing: they are judged by our rules.
#[test]
fn what_a_peer_announces_does_not_make_its_blocks_valid() {
    use jj_core::chain::{find_work, Chain, Config};
    let ours = json!({ "strictBlockHeight": 3 });
    assert_eq!(compare(&ours, &json!({}), 10), Verdict::Same);
    let (mut z, mut theirs) = (Chain::new_(Config::from_rules(&ours, 1)), Chain::new_(Config::from_rules(&json!({}), 1)));
    for height in 1..=4 {
        // a field that the hash does not cover: the strict form forbids it from height 3 on, and their rules never do
        let mut b = theirs.decode_(&"0".repeat(88), 50, 0);
        find_work(&mut b, None, 1, 0, u64::MAX).unwrap();
        let mut loose = b.clone();
        loose["note"] = json!("x");
        assert_eq!(theirs.add_block(&loose, i64::MAX), Ok(()), "their own node takes it at {height}");
        if height < 3 { assert_eq!(z.add_block(&loose, i64::MAX), Ok(()), "{height}"); }
        else {
            assert_eq!(z.add_block(&loose, i64::MAX), Err("format"), "{height}");
            assert_eq!(z.add_block(&b, i64::MAX), Ok(()), "the same block in the strict form, {height}");
        }
    }
}

/// (rules with a change from height 200, the same rules without it)
fn future_changes() -> Vec<(Value, Value)> {
    let entry = |h: i64, n: i64| json!({ "height": h, "values": { "blockMaxTxs": n } });
    let probers = |h: i64, p: &str| json!({ "height": h, "probers": [p] });
    vec![
        (with("transferHeight", json!(200)), named()),
        (with("aRuleOfALaterReleaseHeight", json!(200)), named()),
        (with("params", json!([entry(10, 500), entry(200, 900)])), with("params", json!([entry(10, 500)]))),
        (with("params", json!([entry(200, 900)])), named()),
        (with("proberSchedule", json!([probers(200, "b"), probers(5, "a")])), with("proberSchedule", json!([probers(5, "a")]))),
    ]
}

#[test]
fn a_future_only_difference_keeps_the_peer_and_shows_a_warning() {
    for (new, old) in future_changes() {
        for tip in [0, TIP, 199] {
            if tip == 0 && old != named() { continue; }          // at height 0 the older entries are still ahead too; equal on both sides
            assert!(!drops(&old, &new, tip), "{new} at {tip}");
            assert_eq!(compare(&old, &new, tip), Verdict::Future { theirs: Some(200), ours: None }, "{new} at {tip}");
            assert_eq!(compare(&new, &old, tip), Verdict::Future { theirs: None, ours: Some(200) }, "the reverse, {new} at {tip}");
        }
    }
    // the same key planned for two different heights: both sides have something the other lacks
    assert_eq!(compare(&with("transferHeight", json!(300)), &with("transferHeight", json!(200)), TIP), Verdict::Future { theirs: Some(200), ours: Some(300) });
    // the lowest future height counts; unset (0, null) and empty schedules are no difference
    let mut two = with("transferHeight", json!(400)); two["timeHeight"] = json!(250);
    assert_eq!(compare(&named(), &two, TIP), Verdict::Future { theirs: Some(250), ours: None });
    for k in [with("transferHeight", json!(0)), with("transferHeight", Value::Null), with("params", json!([]))] { assert_eq!(compare(&named(), &k, TIP), Verdict::Same, "{k}"); }
    // the lines in the log and /status: logged once per peer, shown as long as it lasts
    let mut n = Notes::default();
    let v = compare(&named(), &with("transferHeight", json!(200)), TIP);
    let line = "http://a:1: peer announces rules from height 200 that this node does not have".to_string();
    assert_eq!(n.set("http://a:1", &v), [line.clone()]);
    assert!(n.set("http://a:1", &v).is_empty(), "not logged again");
    assert_eq!(n.lines(), [line.clone()]);
    let back = compare(&with("transferHeight", json!(200)), &named(), TIP);
    assert_eq!(n.set("http://b:1", &back), ["http://b:1: this node has rules from height 200 that the peer does not announce"]);
    assert_eq!(n.lines().len(), 2);
    n.keep(&["http://b:1".to_string()]);          // a left the peer list
    assert_eq!(n.lines().len(), 1);
    n.set("http://b:1", &Verdict::Same);          // b has the same rules now
    assert!(n.lines().is_empty());
}

#[test]
fn the_same_difference_drops_the_peer_once_the_tip_reaches_it() {
    for (new, old) in future_changes() {
        assert!(!drops(&old, &new, 199), "{new}");
        for tip in [200, 201, 10_000] { assert!(drops(&old, &new, tip), "{new} at {tip}"); }
    }
    // two different planned heights part at the lower one
    let (a, b) = (with("transferHeight", json!(300)), with("transferHeight", json!(200)));
    assert!(!drops(&a, &b, 199) && drops(&a, &b, 200));
    // the warning goes with the peer
    let mut n = Notes::default();
    n.set("p", &compare(&a, &b, 199));
    assert!(n.set("p", &compare(&a, &b, 200)).is_empty() && n.lines().is_empty());
}

#[test]
fn a_past_height_difference_drops_at_once() {
    assert!(drops(&named(), &with("feeHeight", json!(50)), TIP));
    assert!(drops(&with("feeHeight", json!(40)), &with("feeHeight", json!(50)), TIP), "both in force now, but since different heights");
    assert!(drops(&named(), &with("feeHeight", json!(TIP)), TIP), "at the tip counts as in force");
    assert!(drops(&named(), &with("params", json!([{ "height": 50, "values": { "blockMaxTxs": 500 } }])), TIP));
    assert!(drops(&named(), &with("proberSchedule", json!([{ "height": 50, "probers": ["a"] }])), TIP));
    // a past difference is not hidden by a future one
    let mut k = with("feeHeight", json!(50)); k["timeHeight"] = json!(200);
    assert!(drops(&named(), &k, TIP));
}

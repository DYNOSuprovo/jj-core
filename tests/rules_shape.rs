// Malformed values in a rules file are refused at start, with the key and what it needs (docs/SPECIFICATION.md 9.1), and the rules key `difficulty`.
// Run: cargo test --release --test rules_shape
use jj_core::chain::{find_work, Chain, Config};
use serde_json::{json, Value};

fn refused(r: &Value) -> Option<String> { Config::from_rules(r, 16).check_params().err() }
fn address(c: char) -> String { format!("302a300506032b6570032100{}", c.to_string().repeat(64)) }
/// every key with a value that is right, and no H (it has demands of its own)
fn whole() -> Value {
    json!({ "network": "n", "networkSigHeight": 1, "difficulty": 12, "timedHeight": 1, "timeHeight": 1, "futureLimit": 1000, "blockTime": 60000, "window": 20, "initialWork": 4096, "randomxHeight": 9, "randomxVersion": 2, "randomxEpoch": 2048, "randomxLag": 64, "randomxInitialWork": 10,
        "feeHeight": 1, "minFee": 100000, "transferHeight": 1, "nameCommitHeight": 1, "scoreHeight": 1, "probers": [address('a')], "proberSchedule": [{ "height": 5, "probers": [] }, { "height": 9, "probers": [address('b')] }], "proberSetHeight": 1, "proberRecordHeight": 1,
        "blockLimitHeight": 1, "strictBlockHeight": 1, "stateDepth": 300, "finalityMin": 3, "seeds": ["http://127.0.0.1:1"], "params": [], "p2pEncryption": "require" })
}
#[test]
fn a_malformed_value_names_its_key_and_what_it_needs() {
    assert_eq!(refused(&whole()), None);
    assert_eq!(refused(&json!({})), None);
    let with = |k: &str, v: Value| { let mut r = whole(); r[k] = v; r };
    let heights: Vec<String> = whole().as_object().unwrap().keys().filter(|k| k.ends_with("Height")).cloned().chain(["finalityV2Height".into(), "bondHeight".into()]).collect();
    assert_eq!(heights.len(), 14);
    for k in &heights {
        for v in [json!("5000"), json!(5000.0), json!(-1), json!(true), json!([1])] { let e = refused(&with(k, v.clone())).unwrap_or_else(|| panic!("{} {}", k, v)); assert!(e.contains(&format!("{} must be an integer from 0", k)) && e.contains(&v.to_string()), "{}", e); }
    }
    for (k, good, bad) in [("difficulty", vec![0, 52], vec![-1, 53]), ("initialWork", vec![1], vec![0]), ("randomxInitialWork", vec![1], vec![0]), ("blockTime", vec![1], vec![0]), ("window", vec![1], vec![0]), ("randomxVersion", vec![1, 2], vec![0, 3]), ("minFee", vec![0], vec![-1]),
        ("futureLimit", vec![0], vec![-1]), ("randomxEpoch", vec![0], vec![-1]), ("randomxLag", vec![0], vec![-1]), ("stateDepth", vec![0], vec![-1]), ("finalityMin", vec![0], vec![-1])] {
        for v in good { assert_eq!(refused(&with(k, json!(v))), None, "{} {}", k, v); }
        for v in bad.into_iter().map(|x| json!(x)).chain([json!("1"), json!(1.0), json!(1.5), json!(9_007_199_254_740_992i64)]) { let e = refused(&with(k, v.clone())).unwrap_or_else(|| panic!("{} {}", k, v)); assert!(e.contains(k) && e.contains("must be an integer from"), "{}", e); }
    }
    for (k, v, want) in [("network", json!(5), "a text"), ("probers", json!("x"), "a list of addresses"), ("probers", json!([address('a'), 5]), "a list of addresses"), ("probers", json!([address('A')]), "a list of addresses"), ("probers", json!(["a".repeat(88)]), "a list of addresses"), ("seeds", json!("http://x:1"), "a list"),
        ("proberSchedule", json!({}), "a list"), ("proberSchedule", json!([{ "probers": [] }]), "entry 0"), ("proberSchedule", json!([{ "height": "5", "probers": [] }]), "entry 0"), ("proberSchedule", json!([{ "height": 5, "probers": [] }, { "height": 6, "prober": [] }]), "entry 1"),
        ("proberSchedule", json!([{ "height": 5, "probers": [], "x": 1 }]), "entry 0"), ("proberSchedule", json!([{ "height": 5, "probers": [] }, { "height": 5, "probers": [] }]), "two entries at height 5")] {
        let e = refused(&with(k, v.clone())).unwrap_or_else(|| panic!("{} {}", k, v));
        assert!(e.contains(k) && e.contains(want), "{}", e);
    }
    // the start checkpoint
    let v2 = |s: Value| { let mut r = whole(); r["finalityV2Height"] = json!(10); r["finalityV2Start"] = s; refused(&r) };
    assert_eq!(v2(json!({ "height": 5, "hash": "a".repeat(64) })), None);
    for s in [json!("x"), json!({ "height": "5", "hash": "a".repeat(64) }), json!({ "height": 5.0, "hash": "a".repeat(64) }), json!({ "height": 5, "hash": "A".repeat(64) }), json!({ "height": 5 }), json!({ "height": 5, "hash": "a".repeat(64), "x": 1 })] { assert!(v2(s.clone()).map_or(false, |e| e.contains("finalityV2Start must be")), "{}", s); }
    // null is absent, and a key that this program does not know is allowed
    for k in whole().as_object().unwrap().keys().filter(|k| !["scoreHeight", "proberSetHeight", "timedHeight", "strictBlockHeight", "feeHeight"].contains(&k.as_str())) { assert_eq!(refused(&with(k, Value::Null)), None, "{}", k); }
    assert_eq!(refused(&with("somethingNew", json!({ "x": "y" }))), None);
    let long = refused(&with("network", json!(["x".repeat(5000)]))).unwrap();
    assert!(long.len() < 200, "a long value is cut");
}
/// the old forms belong to the unnamed first chain: a network with a name has times, the strict block form and the fee rule from block 1 on
#[test]
fn a_network_with_a_name_needs_the_three_rules_from_its_first_block() {
    let with = |k: &str, v: Value| { let mut r = json!({ "network": "n", "timedHeight": 1, "strictBlockHeight": 1, "feeHeight": 1 }); r[k] = v; r };
    assert_eq!(refused(&with("x", Value::Null)), None);
    for k in ["timedHeight", "strictBlockHeight", "feeHeight"] {
        for (v, is) in [(Value::Null, "not set"), (json!(0), "not set"), (json!(2), "2"), (json!(1_000_000), "1000000")] {
            assert_eq!(refused(&with(k, v)), Some(format!("a network with a name needs {k} 1 (it is {is})")));
            let mut unnamed = with(k, json!(2));
            for none in [Value::Null, json!("")] { unnamed["network"] = none; assert_eq!(refused(&unnamed), None, "{k}: the unnamed chain is as it was"); }
        }
    }
}
#[test]
fn the_start_difficulty_comes_from_the_rules_if_they_have_it() {
    assert_eq!([Config::start_difficulty(&json!({}), None), Config::start_difficulty(&json!({}), Some(8)), Config::start_difficulty(&json!({ "difficulty": 12 }), None), Config::start_difficulty(&json!({ "difficulty": 12 }), Some(12)), Config::start_difficulty(&json!({ "difficulty": 0 }), None)].map(|x| x.unwrap()), [16, 8, 12, 12, 0]);
    assert!(Config::start_difficulty(&json!({ "difficulty": 12 }), Some(16)).unwrap_err().contains("the rules say difficulty 12, the command line 16"));
    assert_ne!(jj_core::rules::hash(&json!({ "difficulty": 12 })), jj_core::rules::hash(&json!({ "difficulty": 13 })));
    // it is the floor for blocks without time, and the first work if no initialWork is set; the first work of RandomX is a value of its own
    let chain = |r: Value| Chain::new_(Config::from_rules(&r, 16));
    let mut z = chain(json!({ "difficulty": 3 }));
    let mut low = z.candidate("m", 1, 0).0;
    low["zorluk"] = json!(2);
    find_work(&mut low, None, 2, 0, u64::MAX);
    assert_eq!(z.add_block(&low, i64::MAX), Err("bad-pow"));
    let b = z.decode_("m", 1, 0);
    assert_eq!((b["zorluk"].as_i64(), z.add_block(&b, i64::MAX), z.work_at(&z.tip)), (Some(3), Ok(()), 8.0));
    let first = |r: Value| { let z = chain(r); z.next_work(&z.root) };
    assert_eq!(first(json!({ "difficulty": 3, "timedHeight": 1 })), 8.0);
    assert_eq!(first(json!({ "difficulty": 3, "timedHeight": 1, "initialWork": 100 })), 100.0);
    assert_eq!(first(json!({ "difficulty": 3, "timedHeight": 1, "initialWork": 100, "randomxHeight": 1 })), 1000.0);
    assert_eq!(first(json!({ "difficulty": 3, "timedHeight": 1, "randomxHeight": 1, "randomxInitialWork": 7 })), 7.0);
}

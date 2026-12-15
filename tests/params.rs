// Tunable consensus parameters (`params` schedule in the rules file): defaults equal the former constants, a value applies
// from its height on, earlier blocks keep their own height's value, and absurd values are refused when the rules load.
// Run: cargo test --release --test params
use jj_core::chain::{Config, PARAMS, BLOCK_BYTES, BLOCK_TXS};
use serde_json::{json, Value};

fn config(rules: Value) -> Config { Config::from_rules(&rules, 1) }

#[test]
fn defaults_are_the_former_constants() {
    let c = config(json!({}));
    assert_eq!(c.param("blockMaxTxs", 1), BLOCK_TXS as i64);
    assert_eq!(c.param("blockMaxBytes", 1), BLOCK_BYTES as i64);
    assert!(c.check_params().is_ok());
    for (name, default_, min, max) in PARAMS { assert!(min <= default_ && default_ <= max, "{} default outside its own bounds", name); }
}

#[test]
fn a_value_applies_from_its_height_and_the_last_entry_wins() {
    let c = config(json!({ "params": [
        { "height": 200, "values": { "blockMaxTxs": 2000 } },
        { "height": 100, "values": { "blockMaxTxs": 500, "blockMaxBytes": 500000 } },
    ] }));
    assert!(c.check_params().is_ok());
    assert_eq!(c.param("blockMaxTxs", 99), 1000, "before the first entry: default");
    assert_eq!(c.param("blockMaxTxs", 100), 500);
    assert_eq!(c.param("blockMaxTxs", 199), 500);
    assert_eq!(c.param("blockMaxTxs", 200), 2000);
    assert_eq!(c.param("blockMaxBytes", 250), 500000, "an entry that does not set a name keeps the earlier value");
}

#[test]
fn absurd_values_are_refused() {
    for bad in [
        json!({ "params": [{ "height": 1, "values": { "blockMaxTxs": 0 } }] }),
        json!({ "params": [{ "height": 1, "values": { "blockMaxTxs": -5 } }] }),
        json!({ "params": [{ "height": 1, "values": { "blockMaxBytes": 1 } }] }),
        json!({ "params": [{ "height": 1, "values": { "blockMaxTxs": 1.5 } }] }),
        json!({ "params": [{ "height": 1, "values": { "blockMaxTxs": "1000" } }] }),
        json!({ "params": [{ "height": 1, "values": { "noSuchParam": 1 } }] }),
    ] { assert!(config(bad.clone()).check_params().is_err(), "{} must be refused", bad); }
}

// ---------------------------------------------------------------- the block limit reads the parameter at the block's height
use jj_core::chain::{find_work, payouts_sorted, tx_fee, Chain, MIN_FEE};
use jj_core::wallet::{account_from_seed, transfer_tx_};
use serde_json::Map;

fn block_on(z: &Chain, miner: &str, txs: Vec<Value>) -> Value {
    let parent = z.tip.clone();
    let height = z.height_at(&parent) + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[&parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": txs, "odeme": Value::Object(payouts), "nonce": 0 });
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}

#[test]
fn block_limit_follows_the_schedule() {
    let (a, b, m) = (account_from_seed([1; 32]), account_from_seed([2; 32]), account_from_seed([3; 32]));
    let mut z = Chain::new_(config(json!({ "feeHeight": 1, "blockLimitHeight": 1, "params": [{ "height": 3, "values": { "blockMaxTxs": 5 } }] })));
    let first = block_on(&z, &a.address, vec![]);
    z.add_block(&first, i64::MAX).unwrap();                                                   // height 1: a's reward
    let txs: Vec<Value> = (0..12).map(|s| transfer_tx_(&a, &b.address, 1, MIN_FEE, s, None)).collect();
    let six_at_2 = block_on(&z, &m.address, txs[..6].to_vec());
    assert_eq!(z.add_block(&six_at_2, i64::MAX), Ok(()), "height 2: default limit (1000)");
    let six_at_3 = block_on(&z, &m.address, txs[6..12].to_vec());
    assert_eq!(z.add_block(&six_at_3, i64::MAX), Err("too-large"), "height 3: the scheduled limit of 5 applies");
    let five_at_3 = block_on(&z, &m.address, txs[6..11].to_vec());
    assert_eq!(z.add_block(&five_at_3, i64::MAX), Ok(()));
}

#[test]
fn malformed_entries_and_duplicate_heights_are_refused() {
    for bad in [
        json!({ "params": { "height": 1, "values": { "blockMaxTxs": 5 } } }),
        json!({ "params": [{ "values": { "blockMaxTxs": 5 } }] }),
        json!({ "params": [{ "height": 1 }] }),
        json!({ "params": [{ "height": "1", "values": { "blockMaxTxs": 5 } }] }),
        json!({ "params": [{ "height": -1, "values": { "blockMaxTxs": 5 } }] }),
        json!({ "params": [{ "height": 1, "values": [] }] }),
        json!({ "params": [{ "height": 1, "values": {} }] }),
        json!({ "params": [{ "height": 1, "value": { "blockMaxTxs": 5 } }] }),
        json!({ "params": [{ "height": 1, "values": { "blockMaxTxs": 5 }, "note": "x" }] }),
        json!({ "params": [7] }),
        json!({ "params": [{ "height": 1, "values": { "blockMaxTxs": 5 } }, { "height": 1, "values": { "blockMaxBytes": 20000 } }] }),
    ] { assert!(config(bad.clone()).check_params().is_err(), "{} must be refused", bad); }
    // a well-formed schedule with distinct heights still loads, in any file order
    let ok = config(json!({ "params": [{ "height": 9, "values": { "blockMaxTxs": 7 } }, { "height": 0, "values": { "blockMaxTxs": 5 } }] }));
    assert!(ok.check_params().is_ok());
    assert_eq!((ok.param("blockMaxTxs", 8), ok.param("blockMaxTxs", 9)), (5, 7));
    assert!(config(json!({ "params": null })).check_params().is_ok());
}

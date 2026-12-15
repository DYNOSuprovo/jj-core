// add_block on a small chain (3 blocks, difficulty 0 so that a block with a recomputed hash always has enough work and the
// tx and payout rules are reached). Input byte 0: bit 0 = recompute the hash after the edit, bit 1 = raw JSON / edit of a template;
// byte 1 picks the template (the 3 chain blocks and a valid next block). Invariants for any accepted block: height = parent + 1,
// the stored block is the one given, its state keeps supply == sum of balances with no negative balance.
#![no_main]
use jj_core::chain::{block_hash, find_work, payouts_sorted, tx_fee, Chain, Config, UNIT};
use jj_core::wallet::{account_from_seed, transfer_tx_};
use libfuzzer_sys::fuzz_target;
use serde_json::{json, Map, Value};
use std::sync::OnceLock;
#[path = "../common.rs"]
mod common;

const NOW: i64 = 1_800_000_000_000;
fn config() -> Config { Config { difficulty: 0, ..Default::default() } }
fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let height = z.height_at(parent) + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": txs, "odeme": Value::Object(payouts), "nonce": 0 });
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}
/// three chain blocks (the second carries a transfer) and a valid fourth block (with a transfer back)
fn templates() -> &'static Vec<Value> {
    static G: OnceLock<Vec<Value>> = OnceLock::new();
    G.get_or_init(|| {
        let (miner, other) = (account_from_seed([9; 32]), account_from_seed([10; 32]));
        let mut z = Chain::new_(config());
        let mut out = Vec::new();
        for h in 0..3 {
            let txs = if h == 1 { vec![transfer_tx_(&miner, &other.address, UNIT, 0, 0, None)] } else { vec![] };
            let tip = z.tip.clone();
            let b = block_on(&z, &tip, &miner.address, txs);
            z.add_block(&b, NOW).expect("template block");
            out.push(b);
        }
        let tip = z.tip.clone();
        out.push(block_on(&z, &tip, &other.address, vec![transfer_tx_(&other, &miner.address, UNIT / 2, 0, 0, None)]));
        out
    })
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 2 { return; }
    let t = templates();
    let mut z = Chain::new_(config());
    for b in &t[..3] { z.add_block(b, NOW).expect("template block"); }
    let mut b = if data[0] & 2 != 0 { common::json_of(&data[2..]).unwrap_or(Value::Null) } else { common::edit(&t[data[1] as usize % t.len()], &data[2..]) };
    if data[0] & 1 != 0 && b.is_object() { let h = block_hash(&b); b["hash"] = json!(h); }
    if z.add_block(&b, NOW).is_ok() {
        let h = b["hash"].as_str().expect("accepted block has a text hash").to_string();
        let prev = z.blocks[&h].prev.text();
        assert_eq!(z.height_at(&h), z.height_at(&prev) + 1);
        assert_eq!(z.block(&h).as_deref(), Some(&b));
        if let Some(d) = z.states.get(&h) { assert!(common::sum_ok(d)); }
        assert!(common::sum_ok(z.state()));
    }
});

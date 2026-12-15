// apply_tx (transaction rules). Input byte 0: bit 0 = fee rule off/on, bit 1 = raw JSON / edit of a valid signed tx; byte 1 picks the template.
// Invariants: a tx applies only if it equals a valid template (any change to the signed body breaks the signature); after it applies,
// supply == sum of balances + the fee held for the block's miner, no negative balance, and the same tx cannot apply again ("seq").
#![no_main]
use jj_core::chain::{apply_tx, Config, Name, State, MIN_FEE, UNIT};
use jj_core::wallet::{account_from_seed, name_tx, transfer_tx, transfer_tx_};
use libfuzzer_sys::fuzz_target;
use serde_json::{json, Value};
use std::cell::OnceCell;
#[path = "../common.rs"]
mod common;

struct Setup { base: State, configs: [Config; 2], txs: Vec<Value> }
// State holds an Rc (finality), so the setup is per thread and leaked once instead of a static
fn setup() -> &'static Setup {
    thread_local!(static G: OnceCell<&'static Setup> = const { OnceCell::new() });
    G.with(|g| *g.get_or_init(|| Box::leak(Box::new({
        let a: Vec<_> = (1..=4u8).map(|i| account_from_seed([i; 32])).collect();
        let mut base = State::empty();
        base.height = 10;
        for x in &a { base.balance.insert(x.address.clone(), 1000 * UNIT); }
        base.supply = 4000 * UNIT;
        base.names.insert("beta".into(), Name { owner: a[1].address.clone(), expiry: 1_000_000, reg: -1, prev_end: -1 });
        let plain = Config { difficulty: 1, probers: vec![a[3].address.clone()], transfer_height: Some(1), ..Default::default() };
        let strict = Config { fee_height: Some(1), ..plain.clone() };
        let txs = vec![
            transfer_tx_(&a[0], &a[1].address, 5 * UNIT, MIN_FEE, 0, None),
            name_tx(&a[0], "alpha", 0, None),
            transfer_tx(&a[1], "beta", &a[2].address, MIN_FEE, 0, None),
            a[3].signed(vec![("tur", json!("deneme")), ("gon", json!(a[3].address)), ("dugum", json!(a[1].address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(0))]),
        ];
        Setup { base, configs: [plain, strict], txs }
    }))))
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 2 { return; }
    let s = setup();
    let cfg = &s.configs[(data[0] & 1) as usize];
    let t = &s.txs[data[1] as usize % s.txs.len()];
    let m = if data[0] & 2 != 0 { common::json_of(&data[2..]).unwrap_or(Value::Null) } else { common::edit(t, &data[2..]) };
    let mut d = s.base.clone();
    if apply_tx(&mut d, &m, cfg).is_none() {
        assert_eq!(&m, t, "a changed tx was applied");
        assert!(common::sum_ok_with_fee(&d, &m));
        assert_eq!(apply_tx(&mut d, &m, cfg), Some("seq"));
    }
});

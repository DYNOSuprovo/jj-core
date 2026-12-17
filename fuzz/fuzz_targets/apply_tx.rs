// apply_tx (transaction rules). Input byte 0: bit 0 = fee rule off/on, bit 1 = raw JSON / edit of a valid signed tx, bit 2 = compact prober
// records in force, bit 3 (with bit 2) = the edited record is signed again, so that the checks behind the signature are reached; byte 1 picks the template.
// Invariants: a tx applies only if it equals a valid template (any change to the signed body breaks the signature); after it applies,
// supply == sum of balances + the fee held for the block's miner, no negative balance, and the same tx cannot apply again ("seq").
// A record signed again may differ from the template; if it applies, it has the one exact form, the list has no node twice, and scores stay in 0..1.
#![no_main]
use jj_core::chain::{apply_tx, Config, Name, State, MIN_FEE, UNIT};
use jj_core::probes;
use jj_core::wallet::{account_from_seed, name_tx, transfer_tx, transfer_tx_, Account};
use libfuzzer_sys::fuzz_target;
use serde_json::{json, Value};
use std::cell::OnceCell;
#[path = "../common.rs"]
mod common;

struct Setup { base: State, configs: [Config; 3], txs: Vec<Value>, prober: Account }
// The setup is per thread and leaked once instead of a static
fn setup() -> &'static Setup {
    thread_local!(static G: OnceCell<&'static Setup> = const { OnceCell::new() });
    G.with(|g| *g.get_or_init(|| Box::leak(Box::new({
        let a: Vec<_> = (1..=4u8).map(|i| account_from_seed([i; 32])).collect();
        let mut base = State::empty();
        base.height = 10;
        for x in &a { base.balance.insert(x.address.clone(), 1000 * UNIT); }
        base.supply = 4001 * UNIT;
        // a lock that the secret 07 07 ... opens
        base.swaps.lock("ab".repeat(32), jj_core::swap::Lock { from: a[0].address.clone(), to: a[2].address.clone(), amount: UNIT, hash: "4bb06f8e4e3a7715d201d573d0aa423762e55dabd61a2c02278fa56cc6d294e0".into(), height: 1000, time: 0, returns: None });
        base.names.insert("beta", Name { owner: a[1].address.clone(), expiry: 1_000_000, reg: -1, prev_end: -1 });
        let plain = Config { difficulty: 1, probers: vec![a[3].address.clone()], transfer_height: Some(1), ..Default::default() };
        let strict = Config { fee_height: Some(1), swap_height: Some(1), ..plain.clone() };
        let compact = Config { score_height: Some(1), prober_set_height: Some(1), prober_record_height: Some(1), ..strict.clone() };
        // the prober has two nodes in its list
        let list = a[..2].iter().map(|x| probes::Seen { node: x.address.as_str().into(), height: 9, record: 1 }).collect();
        base.probe_lists.insert(a[3].address.clone(), probes::ProbeList { first: 9, last: 9, records: 1, only: false, nodes: std::sync::Arc::new(list) });
        let record = a[3].signed(vec![("tur", json!(probes::KIND)), ("gon", json!(a[3].address)), ("liste", json!(base.probe_lists[&a[3].address].digest())), ("sonuc", json!("8061")), ("yeni", json!(format!("{}80", a[2].address))), ("sira", json!(0))]);
        let txs = vec![
            transfer_tx_(&a[0], &a[1].address, 5 * UNIT, MIN_FEE, 0, None),
            name_tx(&a[0], "alpha", 0, None),
            transfer_tx(&a[1], "beta", &a[2].address, MIN_FEE, 0, None),
            a[3].signed(vec![("tur", json!("deneme")), ("gon", json!(a[3].address)), ("dugum", json!(a[1].address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(0))]),
            record,
            a[1].signed(vec![("tur", json!("takas-kilit")), ("gon", json!(a[1].address)), ("al", json!(a[2].address)), ("miktar", json!(3 * UNIT)), ("ozet", json!("cd".repeat(32))), ("son", json!(500)), ("vakit", json!(1000)), ("ucret", json!(MIN_FEE)), ("sira", json!(0))]),
            a[2].signed(vec![("tur", json!("takas-al")), ("gon", json!(a[2].address)), ("kilit", json!("ab".repeat(32))), ("acar", json!("07".repeat(32))), ("ucret", json!(MIN_FEE)), ("sira", json!(0))]),
        ];
        Setup { base, configs: [plain, strict, compact], txs, prober: account_from_seed([4; 32]) }
    }))))
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 2 { return; }
    let s = setup();
    let compact = data[0] & 4 != 0;
    let cfg = &s.configs[if compact { 2 } else { (data[0] & 1) as usize }];
    let t = &s.txs[data[1] as usize % s.txs.len()];
    let m = if data[0] & 2 != 0 { common::json_of(&data[2..]).unwrap_or(Value::Null) } else { common::edit(t, &data[2..]) };
    let mut d = s.base.clone();
    if compact && data[0] & 8 != 0 {
        let Some(mut body) = m.as_object().cloned() else { return };
        body.shift_remove("imza");
        let m = s.prober.signed(body.iter().map(|(k, v)| (k.as_str(), v.clone())).collect());
        if apply_tx(&mut d, &m, cfg).is_none() && probes::is_record(&m) {
            let r = probes::parse(m.as_object().unwrap(), false, probes::size_limit(5000)).expect("applied, so it has the form");
            let again = format!("{}|{}", hex::encode(&r.numbered), r.new.iter().map(|(n, b)| format!("{}{:02x}", n, b)).collect::<String>());
            assert_eq!(again, format!("{}|{}", m["sonuc"].as_str().unwrap(), m["yeni"].as_str().unwrap()), "two spellings of one record");
            let names: std::collections::HashSet<_> = d.probe_lists[&s.prober.address].nodes.iter().map(|x| x.node.clone()).collect();
            assert_eq!(names.len(), 2 + r.new.len());
            assert!(d.prober_score.values().flat_map(|w| w.values()).flat_map(|c| c.values()).all(|p| (0.0..=1.0).contains(p)));
            assert_eq!(apply_tx(&mut d, &m, cfg), Some("seq"));
        }
        return;
    }
    if apply_tx(&mut d, &m, cfg).is_none() {
        assert_eq!(&m, t, "a changed tx was applied");
        assert!(common::sum_ok_with_fee(&d, &m));
        assert_eq!(apply_tx(&mut d, &m, cfg), Some("seq"));
    }
});

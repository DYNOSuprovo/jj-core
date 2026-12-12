// Prober rules from `proberSetHeight` and `proberSchedule` (CONSENSUS-FIXES section 2): probe results update a node's
// score once per block with the median over the probers that reported it, and the prober list can change at a height.
// Without the keys the behaviour is unchanged (each probe tx updates the score on its own).
// Run: cargo test --release --test prober_rules
use jj_core::chain::{find_work, payouts_sorted, probers_at, tx_fee, Chain, Config};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};

const DIFF: i64 = 1;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn chain(rules: Value) -> Chain { Chain::new_(Config::from_rules(&rules, DIFF)) }
fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let height = z.height_[parent] + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = Map::new();
    b.insert("yukseklik".into(), json!(height));
    b.insert("onceki".into(), json!(parent));
    b.insert("kazan".into(), json!(miner));
    b.insert("zorluk".into(), json!(z.config.difficulty));
    b.insert("txler".into(), Value::Array(txs));
    b.insert("odeme".into(), Value::Object(payouts));
    b.insert("nonce".into(), json!(0));
    let mut b = Value::Object(b);
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}
fn mine(z: &mut Chain, miner: &str, txs: Vec<Value>) -> Result<(), &'static str> {
    let tip = z.tip.clone();
    let b = block_on(z, &tip, miner, txs);
    z.add_block(&b, i64::MAX)
}
/// a probe tx (`tur: "deneme"`) from `prober` about `node` for work kind `work`
fn probe(prober: &Account, node: &str, work: &str, success: bool, seq: i64) -> Value {
    prober.signed(vec![("tur", json!("deneme")), ("gon", json!(prober.address)), ("dugum", json!(node)), ("is", json!(work)), ("basari", json!(success)), ("sira", json!(seq))])
}
fn score(z: &Chain, work: &str, node: &str) -> Option<f64> { z.state().score.get(work).and_then(|m| m.get(node)).copied() }
fn close(a: f64, b: f64) -> bool { (a - b).abs() < 1e-12 }

const FIRST: f64 = 0.7;      // first score without scoreHeight

#[test]
fn without_prober_set_height_each_probe_updates_the_score_on_its_own() {
    let (p1, n, m) = (acct(1), acct(9), acct(8));
    let mut z = chain(json!({ "probers": [p1.address] }));
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "mesaj", true, 0), probe(&p1, &n.address, "mesaj", false, 1)]).unwrap();
    // two updates: (0.7*0.9 + 0.1) * 0.9 + 0
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), (FIRST * 0.9 + 0.1) * 0.9));
}

#[test]
fn median_of_three_probers_one_update_per_block() {
    let (p1, p2, p3, n, m) = (acct(1), acct(2), acct(3), acct(9), acct(8));
    let mut z = chain(json!({ "probers": [p1.address, p2.address, p3.address], "proberSetHeight": 1 }));
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "mesaj", true, 0), probe(&p2, &n.address, "mesaj", true, 0), probe(&p3, &n.address, "mesaj", false, 0)]).unwrap();
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), FIRST * 0.9 + 0.1), "median of (1,1,0) is 1: one update");
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "mesaj", false, 1), probe(&p2, &n.address, "mesaj", false, 1), probe(&p3, &n.address, "mesaj", true, 1)]).unwrap();
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), (FIRST * 0.9 + 0.1) * 0.9), "median of (0,0,1) is 0");
    assert!(z.state().pending_probes.is_empty(), "pending results are cleared at the end of the block");
}

#[test]
fn even_number_of_results_takes_the_lower_middle() {
    let (p1, p2, n, m) = (acct(1), acct(2), acct(9), acct(8));
    let mut z = chain(json!({ "probers": [p1.address, p2.address], "proberSetHeight": 1 }));
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "site", true, 0), probe(&p2, &n.address, "site", false, 0)]).unwrap();
    assert!(close(score(&z, "site", &n.address).unwrap(), FIRST * 0.9), "a 1/0 tie counts as 0: a tie never raises a score");
}

#[test]
fn one_prober_counts_once_per_node_and_block() {
    let (p1, p2, p3, n, m) = (acct(1), acct(2), acct(3), acct(9), acct(8));
    let mut z = chain(json!({ "probers": [p1.address, p2.address, p3.address], "proberSetHeight": 1 }));
    // p1 reports success three times; p2 and p3 report failure once: the median is over three probers, (1,0,0) -> 0
    let txs = vec![probe(&p1, &n.address, "mail", true, 0), probe(&p1, &n.address, "mail", true, 1), probe(&p1, &n.address, "mail", true, 2),
                   probe(&p2, &n.address, "mail", false, 0), probe(&p3, &n.address, "mail", false, 0)];
    mine(&mut z, &m.address, txs).unwrap();
    assert!(close(score(&z, "mail", &n.address).unwrap(), FIRST * 0.9), "repeated reports from one prober do not outvote the others");
}

#[test]
fn result_does_not_depend_on_tx_order() {
    let (p1, p2, p3, n, m) = (acct(1), acct(2), acct(3), acct(9), acct(8));
    let rules = json!({ "probers": [p1.address, p2.address, p3.address], "proberSetHeight": 1 });
    let txs = vec![probe(&p1, &n.address, "mesaj", true, 0), probe(&p2, &n.address, "mesaj", false, 0), probe(&p3, &n.address, "mesaj", true, 0)];
    let mut a = chain(rules.clone());
    mine(&mut a, &m.address, txs.clone()).unwrap();
    let mut b = chain(rules);
    mine(&mut b, &m.address, txs.into_iter().rev().collect()).unwrap();
    assert_eq!(score(&a, "mesaj", &n.address), score(&b, "mesaj", &n.address));
}

#[test]
fn median_starts_exactly_at_prober_set_height() {
    let (p1, p2, n, m) = (acct(1), acct(2), acct(9), acct(8));
    let mut z = chain(json!({ "probers": [p1.address, p2.address], "proberSetHeight": 2 }));
    // height 1: old rule, two updates (success then failure)
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "mesaj", true, 0), probe(&p2, &n.address, "mesaj", false, 0)]).unwrap();
    let after1 = (FIRST * 0.9 + 0.1) * 0.9;
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), after1));
    // height 2: median rule, (1,0) -> 0, one update
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "mesaj", true, 1), probe(&p2, &n.address, "mesaj", false, 1)]).unwrap();
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), after1 * 0.9));
}

#[test]
fn prober_schedule_changes_who_may_probe_at_a_height() {
    let (old, new_, n, m) = (acct(1), acct(2), acct(9), acct(8));
    let mut z = chain(json!({ "probers": [old.address], "proberSchedule": [{ "height": 3, "probers": [new_.address] }] }));
    assert_eq!(probers_at(&z.config, 2), &[old.address.clone()][..]);
    assert_eq!(probers_at(&z.config, 3), &[new_.address.clone()][..]);
    mine(&mut z, &m.address, vec![probe(&old, &n.address, "mesaj", true, 0)]).unwrap();                       // height 1: old key
    assert_eq!(mine(&mut z, &m.address, vec![probe(&new_, &n.address, "mesaj", true, 0)]), Err("tx-auth"), "height 2: the new key is not a prober yet");
    mine(&mut z, &m.address, vec![]).unwrap();                                                                  // height 2
    assert_eq!(mine(&mut z, &m.address, vec![probe(&old, &n.address, "mesaj", true, 1)]), Err("tx-auth"), "height 3: the old key is no longer a prober");
    mine(&mut z, &m.address, vec![probe(&new_, &n.address, "mesaj", true, 0)]).unwrap();                       // height 3: new key
}

#[test]
fn schedule_entries_are_sorted_and_the_last_one_at_or_below_wins() {
    let (a, b, c) = (acct(1), acct(2), acct(3));
    let z = chain(json!({ "probers": [a.address], "proberSchedule": [{ "height": 20, "probers": [c.address] }, { "height": 10, "probers": [b.address] }] }));
    assert_eq!(probers_at(&z.config, 9), &[a.address.clone()][..]);
    assert_eq!(probers_at(&z.config, 10), &[b.address.clone()][..]);
    assert_eq!(probers_at(&z.config, 19), &[b.address.clone()][..]);
    assert_eq!(probers_at(&z.config, 25), &[c.address.clone()][..]);
}

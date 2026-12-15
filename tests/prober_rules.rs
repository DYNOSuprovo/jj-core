// Prober rules from `proberSetHeight` and `proberSchedule` (CONSENSUS-FIXES section 2). From `proberSetHeight` on every prober has
// its own score column per (work kind, node); each probe tx updates only its prober's column with the old formula (0.9 old,
// 0.1 new). The effective score is the lower median over the columns of the probers allowed at the height; a prober that has
// not reported a node counts with the start value. The prober list can change at a height; a prober that joins starts from the
// effective score of the previous height.
// Without the keys the behaviour is unchanged (each probe tx updates the single score).
// Run: cargo test --release --test prober_rules
use jj_core::chain::{all_scores, compute_payouts, find_work, payouts_sorted, probers_at, reward, scores, tx_fee, Chain, Config, THRESHOLD};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const DIFF: i64 = 1;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
/// every chain here uses rules that pass the load-time check
fn chain(rules: Value) -> Chain { let c = Config::from_rules(&rules, DIFF); c.check_params().expect("rules"); Chain::new_(c) }
fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let height = z.height_at(parent) + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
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
/// a prober with its own sequence counter
struct P { a: Account, seq: i64 }
impl P {
    fn new(n: u8) -> P { P { a: acct(n), seq: 0 } }
    fn addr(&self) -> String { self.a.address.clone() }
    fn rep(&mut self, node: &str, work: &str, success: bool) -> Value { self.seq += 1; probe(&self.a, node, work, success, self.seq - 1) }
}
/// effective score at the tip (the one reader)
fn score(z: &Chain, work: &str, node: &str) -> Option<f64> { scores(z.state(), &z.config, work).get(node).copied() }
/// raw column of one prober at the tip
fn column(z: &Chain, work: &str, node: &str, prober: &str) -> Option<f64> {
    z.state().prober_score.get(work).and_then(|m| m.get(node)).and_then(|c| c.get(prober)).copied()
}
fn close(a: f64, b: f64) -> bool { (a - b).abs() < 1e-12 }
/// the payout list of the next block (what the reward split gives each address)
fn next_payouts(z: &Chain, miner: &str) -> BTreeMap<String, i64> { compute_payouts(z.state(), &z.config, z.height_at(&z.tip) + 1, miner, 0) }

const OLD_FIRST: f64 = 0.7;   // start value without scoreHeight
const FIRST: f64 = 0.5;       // start value from scoreHeight on (the running chain is past its scoreHeight)

fn rules3(p: &[&P]) -> Value {
    json!({ "probers": p.iter().map(|x| x.addr()).collect::<Vec<_>>(), "proberSetHeight": 1, "scoreHeight": 1 })
}

#[test]
fn without_prober_set_height_each_probe_updates_the_score_on_its_own() {
    let (p1, n, m) = (acct(1), acct(9), acct(8));
    let mut z = chain(json!({ "probers": [p1.address] }));
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "mesaj", true, 0), probe(&p1, &n.address, "mesaj", false, 1)]).unwrap();
    // two updates: (0.7*0.9 + 0.1) * 0.9 + 0
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), (OLD_FIRST * 0.9 + 0.1) * 0.9));
    assert!(z.state().prober_score.is_empty(), "no columns before proberSetHeight");
}

#[test]
fn each_prober_updates_only_its_own_column() {
    let (mut p1, mut p2, mut p3, n, m) = (P::new(1), P::new(2), P::new(3), acct(9), acct(8));
    let mut z = chain(rules3(&[&p1, &p2, &p3]));
    // p1 reports twice in the block: both reports update p1's column, one after the other (as the old rule did per tx)
    let txs = vec![p1.rep(&n.address, "mesaj", true), p1.rep(&n.address, "mesaj", true), p2.rep(&n.address, "mesaj", true), p3.rep(&n.address, "mesaj", false)];
    mine(&mut z, &m.address, txs).unwrap();
    let c1 = (FIRST * 0.9 + 0.1) * 0.9 + 0.1;
    assert_eq!(column(&z, "mesaj", &n.address, &p1.addr()), Some(c1));
    assert_eq!(column(&z, "mesaj", &n.address, &p2.addr()), Some(FIRST * 0.9 + 0.1));
    assert_eq!(column(&z, "mesaj", &n.address, &p3.addr()), Some(FIRST * 0.9));
    assert_eq!(score(&z, "mesaj", &n.address), Some(FIRST * 0.9 + 0.1), "median of (0.45, 0.55, 0.595) is 0.55");
    assert!(z.state().score.values().all(|m| m.is_empty()), "the single score map is not used from proberSetHeight on");
}

#[test]
fn even_count_takes_the_lower_middle_and_silent_probers_count_at_the_start_value() {
    let (mut p1, p2, n, m) = (P::new(1), P::new(2), acct(9), acct(8));
    let mut z = chain(rules3(&[&p1, &p2]));
    mine(&mut z, &m.address, vec![p1.rep(&n.address, "site", true)]).unwrap();
    // p1: 0.55, p2 has not reported: 0.5 -> lower middle 0.5
    assert_eq!(score(&z, "site", &n.address), Some(FIRST));
    assert_eq!(column(&z, "site", &n.address, &p2.addr()), None);
    let other = acct(10).address;
    assert_eq!(score(&z, "site", &other), None, "a node no allowed prober has reported has no score at all");
}

#[test]
fn result_does_not_depend_on_tx_order() {
    let (p1, p2, p3, n, m) = (acct(1), acct(2), acct(3), acct(9), acct(8));
    let rules = json!({ "probers": [p1.address, p2.address, p3.address], "proberSetHeight": 1, "scoreHeight": 1 });
    let txs = vec![probe(&p1, &n.address, "mesaj", true, 0), probe(&p2, &n.address, "mesaj", false, 0), probe(&p3, &n.address, "mesaj", true, 0)];
    let mut a = chain(rules.clone());
    mine(&mut a, &m.address, txs.clone()).unwrap();
    let mut b = chain(rules);
    mine(&mut b, &m.address, txs.into_iter().rev().collect()).unwrap();
    assert_eq!(format!("{:?}", a.state()), format!("{:?}", b.state()));
}

// ---------------------------------------------------------------- 3 probers, 1 malicious: it cannot decide membership
#[test]
fn one_malicious_of_three_cannot_make_a_non_member_a_member() {
    let (p1, p2, mut bad, n, m) = (P::new(1), P::new(2), P::new(3), acct(9), acct(8));
    let mut z = chain(rules3(&[&p1, &p2, &bad]));
    // the malicious prober reports success alone, block after block; the honest ones stay silent
    for _ in 0..40 {
        mine(&mut z, &m.address, vec![bad.rep(&n.address, "mesaj", true)]).unwrap();
        assert!(score(&z, "mesaj", &n.address).unwrap() < THRESHOLD);
        assert!(!next_payouts(&z, &m.address).contains_key(&n.address), "not paid as a member");
    }
    assert!(column(&z, "mesaj", &n.address, &bad.addr()).unwrap() > 0.98, "its own column is near 1");
    assert_eq!(score(&z, "mesaj", &n.address), Some(FIRST), "median of (0.5, 0.5, ~1) is the start value");
}

#[test]
fn one_malicious_of_three_cannot_drop_an_honest_member() {
    let (mut p1, mut p2, mut bad, n, m) = (P::new(1), P::new(2), P::new(3), acct(9), acct(8));
    let mut z = chain(rules3(&[&p1, &p2, &bad]));
    for _ in 0..10 {
        mine(&mut z, &m.address, vec![p1.rep(&n.address, "mesaj", true), p2.rep(&n.address, "mesaj", true), bad.rep(&n.address, "mesaj", false)]).unwrap();
    }
    let honest = 1.0 - 0.5 * 0.9f64.powi(10);
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), honest));
    // whatever it reports, alone, for many blocks: failure ...
    for _ in 0..40 {
        mine(&mut z, &m.address, vec![bad.rep(&n.address, "mesaj", false)]).unwrap();
        assert!(score(&z, "mesaj", &n.address).unwrap() >= THRESHOLD);
        assert!(next_payouts(&z, &m.address).contains_key(&n.address));
    }
    assert!(column(&z, "mesaj", &n.address, &bad.addr()).unwrap() < 0.01);
    // ... or success: the median stays the honest value
    mine(&mut z, &m.address, vec![bad.rep(&n.address, "mesaj", true)]).unwrap();
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), honest));
}

// ---------------------------------------------------------------- 3 probers, 2 malicious: they can (the boundary is a majority)
#[test]
fn two_malicious_of_three_decide_membership() {
    let (mut p1, mut b1, mut b2, n, h, m) = (P::new(1), P::new(2), P::new(3), acct(9), acct(10), acct(8));
    let mut z = chain(rules3(&[&p1, &b1, &b2]));
    // lift: n is never reported by the honest prober; two malicious reports per block make it a member
    for _ in 0..5 { mine(&mut z, &m.address, vec![b1.rep(&n.address, "mesaj", true), b2.rep(&n.address, "mesaj", true)]).unwrap(); }
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), 1.0 - 0.5 * 0.9f64.powi(5)));
    assert!(score(&z, "mesaj", &n.address).unwrap() >= THRESHOLD);
    assert!(next_payouts(&z, &m.address).contains_key(&n.address));
    // drop: h is reported up by the honest prober, the two malicious ones report failure
    for _ in 0..5 { mine(&mut z, &m.address, vec![p1.rep(&h.address, "mesaj", true), b1.rep(&h.address, "mesaj", false), b2.rep(&h.address, "mesaj", false)]).unwrap(); }
    assert!(column(&z, "mesaj", &h.address, &p1.addr()).unwrap() >= THRESHOLD);
    assert!(score(&z, "mesaj", &h.address).unwrap() < THRESHOLD);
    assert!(!next_payouts(&z, &m.address).contains_key(&h.address));
}

// ---------------------------------------------------------------- schedule changes
#[test]
fn schedule_change_moves_the_effective_score_on_leave_and_keeps_it_on_join() {
    let (mut a, mut b, mut c, d, n, m) = (P::new(1), P::new(2), P::new(3), P::new(4), acct(9), acct(8));
    let rules = json!({ "probers": [a.addr(), b.addr(), c.addr()], "proberSetHeight": 1, "scoreHeight": 1,
                        "proberSchedule": [{ "height": 6, "probers": [a.addr(), b.addr()] }, { "height": 10, "probers": [a.addr(), b.addr(), d.addr()] }] });
    let mut z = chain(rules);
    for _ in 1..=4 { mine(&mut z, &m.address, vec![a.rep(&n.address, "mesaj", true), b.rep(&n.address, "mesaj", false), c.rep(&n.address, "mesaj", true)]).unwrap(); }
    let (up, down) = (1.0 - 0.5 * 0.9f64.powi(4), 0.5 * 0.9f64.powi(4));
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 5
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), up), "height 5: (down, up, up) -> up, a member");
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 6: c leaves
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), down), "height 6: (down, up) -> lower middle, no longer a member");
    assert_eq!(column(&z, "mesaj", &n.address, &c.addr()), None, "the leaving prober's column is pruned");
    for _ in 7..=9 { mine(&mut z, &m.address, vec![]).unwrap(); }
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), down));
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 10: d joins
    assert!(close(column(&z, "mesaj", &n.address, &d.addr()).unwrap(), down), "the joining prober starts from the effective score");
    assert!(close(score(&z, "mesaj", &n.address).unwrap(), down), "height 10: (down, down, up) -> unchanged by the join");
}

#[test]
fn pruning_removes_columns_of_probers_that_left_and_a_returning_prober_gets_a_fresh_column() {
    let (mut a, mut b, n, m) = (P::new(1), P::new(2), acct(9), acct(8));
    let rules = json!({ "probers": [a.addr(), b.addr()], "proberSetHeight": 1, "scoreHeight": 1,
                        "proberSchedule": [{ "height": 3, "probers": [a.addr()] }, { "height": 4, "probers": [a.addr(), b.addr()] }] });
    let mut z = chain(rules);
    for _ in 1..=2 { mine(&mut z, &m.address, vec![a.rep(&n.address, "mesaj", true), b.rep(&n.address, "mesaj", true)]).unwrap(); }
    let two = (FIRST * 0.9 + 0.1) * 0.9 + 0.1;
    assert_eq!(score(&z, "mesaj", &n.address), Some(two));
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 3: b out
    assert_eq!(column(&z, "mesaj", &n.address, &b.addr()), None);
    assert_eq!(score(&z, "mesaj", &n.address), Some(two));
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 4: b back
    assert_eq!(column(&z, "mesaj", &n.address, &b.addr()), Some(two), "b's fresh column is the effective score");
    assert_eq!(score(&z, "mesaj", &n.address), Some(two));
    // a node left with no columns at all is pruned as a whole
    let lone = acct(11).address;
    mine(&mut z, &m.address, vec![b.rep(&lone, "site", true)]).unwrap();                                            // height 5
    assert!(z.state().prober_score["site"].contains_key(&lone));
    let rules = json!({ "probers": [a.addr(), b.addr()], "proberSetHeight": 1, "scoreHeight": 1, "proberSchedule": [{ "height": 2, "probers": [a.addr()] }] });
    let (mut z, mut b2) = (chain(rules), P::new(2));
    mine(&mut z, &m.address, vec![b2.rep(&lone, "site", true)]).unwrap();                                           // height 1
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 2: b out
    assert!(!z.state().prober_score["site"].contains_key(&lone));
    assert_eq!(score(&z, "site", &lone), None);
}

// ---------------------------------------------------------------- one prober: bit for bit the old rule
#[test]
fn one_prober_gives_the_same_chain_with_and_without_prober_set_height() {
    let (p, m) = (acct(1), acct(8));
    let nodes: Vec<String> = (20..26).map(|i| acct(i).address).collect();
    let base = json!({ "probers": [p.address], "scoreHeight": 4 });
    let mut old = chain(base.clone());
    let mut later = { let mut r = base.clone(); r["proberSetHeight"] = json!(7); chain(r) };      // switch in the middle
    let mut early = { let mut r = base.clone(); r["proberSetHeight"] = json!(4); chain(r) };      // switch at scoreHeight
    let mut seq = 0;
    for h in 1..=24i64 {
        let mut txs = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            let k = (h as usize * 7 + i * 3) % 5;
            for r in 0..(k % 3) {                                                                   // 0, 1 or 2 reports per node and block
                let work = ["mesaj", "site", "mail", "isim"][(i + r) % 4];
                txs.push(probe(&p, node, work, (h as usize + i + r) % 4 != 0, seq));
                seq += 1;
            }
        }
        // every chain must accept the block built on the old one: same payout list, so the same block hash
        let b = block_on(&old, &old.tip.clone(), &m.address, txs);
        old.add_block(&b, i64::MAX).unwrap();
        later.add_block(&b, i64::MAX).unwrap();
        early.add_block(&b, i64::MAX).unwrap();
        let want = all_scores(old.state(), &old.config);
        for z in [&later, &early] {
            let got = all_scores(z.state(), &z.config);
            assert_eq!(got.len(), want.len());
            for (work, m) in &want {
                assert_eq!(got[work].keys().collect::<Vec<_>>(), m.keys().collect::<Vec<_>>(), "height {h}: same nodes");
                for (node, v) in m { assert_eq!(got[work][node].to_bits(), v.to_bits(), "height {h}: {work} {node}"); }
            }
            assert_eq!(z.state().balance, old.state().balance);
            assert_eq!(z.tip, old.tip);
        }
    }
    assert!(all_scores(old.state(), &old.config).values().any(|m| m.values().any(|&v| v >= THRESHOLD)), "the run has members");
}

#[test]
fn switch_keeps_the_score_and_seeds_every_allowed_prober() {
    let (p1, p2, n, m) = (acct(1), acct(2), acct(9), acct(8));
    let mut z = chain(json!({ "probers": [p1.address, p2.address], "proberSetHeight": 3, "scoreHeight": 1 }));
    // heights 1-2: old rule, one shared score
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "mesaj", true, 0), probe(&p2, &n.address, "mesaj", false, 0)]).unwrap();
    mine(&mut z, &m.address, vec![]).unwrap();
    let v = (FIRST * 0.9 + 0.1) * 0.9;
    assert_eq!(score(&z, "mesaj", &n.address), Some(v));
    // height 3: the shared score becomes both columns, the effective score does not move
    mine(&mut z, &m.address, vec![]).unwrap();
    assert_eq!(column(&z, "mesaj", &n.address, &p1.address), Some(v));
    assert_eq!(column(&z, "mesaj", &n.address, &p2.address), Some(v));
    assert_eq!(score(&z, "mesaj", &n.address), Some(v));
    // height 4: p1 alone moves only its column; the lower middle of two is the unchanged p2 column
    mine(&mut z, &m.address, vec![probe(&p1, &n.address, "mesaj", true, 1)]).unwrap();
    assert_eq!(column(&z, "mesaj", &n.address, &p1.address), Some(v * 0.9 + 0.1));
    assert_eq!(score(&z, "mesaj", &n.address), Some(v));
}

// ---------------------------------------------------------------- the reward split reads the effective score
#[test]
fn reward_split_uses_the_effective_score() {
    let (mut p1, mut p2, p3, n1, n2, m) = (P::new(1), P::new(2), P::new(3), acct(9), acct(10), acct(8));
    let mut z = chain(rules3(&[&p1, &p2, &p3]));
    // p3 stays silent (counts 0.5). n1: p1 and p2 report success 12 times. n2: p1 12 times, p2 only 6 times.
    for i in 0..12 {
        let mut txs = vec![p1.rep(&n1.address, "mesaj", true), p2.rep(&n1.address, "mesaj", true), p1.rep(&n2.address, "mesaj", true)];
        if i < 6 { txs.push(p2.rep(&n2.address, "mesaj", true)); }
        mine(&mut z, &m.address, txs).unwrap();
    }
    let (e1, e2) = (score(&z, "mesaj", &n1.address).unwrap(), score(&z, "mesaj", &n2.address).unwrap());
    assert!(e1 >= THRESHOLD && e2 >= THRESHOLD && e1 != e2);
    assert_eq!(Some(e1), column(&z, "mesaj", &n1.address, &p1.addr()));
    assert_eq!(Some(e2), column(&z, "mesaj", &n2.address, &p2.addr()), "n2: the median is p2's column");
    assert!(column(&z, "mesaj", &n2.address, &p1.addr()).unwrap() > e2, "not the highest column");
    let height = z.height_at(&z.tip) + 1;
    let pool = (reward(height) * 2000.0 / 10000.0).floor();
    let sum = e1 + e2;
    let pay = next_payouts(&z, &m.address);
    assert_eq!(pay[&n1.address], (pool * e1 / sum).floor() as i64);
    assert_eq!(pay[&n2.address], (pool * e2 / sum).floor() as i64);
}

// ---------------------------------------------------------------- reorg across blocks that change columns
#[test]
fn reorg_gives_the_same_state_as_a_chain_that_only_saw_the_winning_fork() {
    let (p1, p2, p3, n, m) = (acct(1), acct(2), acct(3), acct(9), acct(8));
    let rules = json!({ "probers": [p1.address, p2.address, p3.address], "proberSetHeight": 1, "scoreHeight": 1,
                        "proberSchedule": [{ "height": 3, "probers": [p1.address, p2.address] }] });
    let mut z = chain(rules.clone());
    let a1 = block_on(&z, &z.root.clone(), &m.address, vec![probe(&p1, &n.address, "mesaj", true, 0), probe(&p3, &n.address, "mesaj", true, 0)]);
    z.add_block(&a1, i64::MAX).unwrap();
    let h1 = a1["hash"].as_str().unwrap().to_string();
    // fork A: one block; fork B: two blocks (crosses the schedule change at 3, prunes p3) -> B wins
    let a2 = block_on(&z, &h1, &m.address, vec![probe(&p2, &n.address, "mesaj", false, 0)]);
    z.add_block(&a2, i64::MAX).unwrap();
    let b2 = block_on(&z, &h1, &m.address, vec![probe(&p2, &n.address, "mesaj", true, 0), probe(&p1, &n.address, "site", true, 1)]);
    z.add_block(&b2, i64::MAX).unwrap();
    let b3 = block_on(&z, b2["hash"].as_str().unwrap(), &m.address, vec![probe(&p1, &n.address, "mesaj", false, 2)]);
    z.add_block(&b3, i64::MAX).unwrap();
    assert_eq!(z.tip, b3["hash"].as_str().unwrap());
    // back to A: two more blocks on a2
    let a3 = block_on(&z, a2["hash"].as_str().unwrap(), &m.address, vec![probe(&p1, &n.address, "mesaj", true, 1)]);
    z.add_block(&a3, i64::MAX).unwrap();
    let a4 = block_on(&z, a3["hash"].as_str().unwrap(), &m.address, vec![probe(&p2, &n.address, "mesaj", true, 1)]);
    z.add_block(&a4, i64::MAX).unwrap();
    assert_eq!(z.tip, a4["hash"].as_str().unwrap());
    let mut only_a = chain(rules.clone());
    for b in [&a1, &a2, &a3, &a4] { only_a.add_block(b, i64::MAX).unwrap(); }
    assert_eq!(format!("{:?}", z.state()), format!("{:?}", only_a.state()));
    let mut only_b = chain(rules);
    for b in [&a1, &b2, &b3] { only_b.add_block(b, i64::MAX).unwrap(); }
    assert_eq!(format!("{:?}", z.states[b3["hash"].as_str().unwrap()]), format!("{:?}", only_b.state()));
    assert!(only_b.state().prober_score["mesaj"][&n.address].get(&p3.address).is_none(), "p3 pruned on fork B");
    assert!(only_a.state().prober_score["mesaj"][&n.address].get(&p3.address).is_none(), "p3 pruned on fork A too");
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

// ---------------------------------------------------------------- joins and leaves through proberSchedule
/// several nodes with different scores from prober `a` alone (heights 1-5), so some are members and some are not
fn seed_nodes(z: &mut Chain, a: &mut P, m: &Account) -> Vec<String> {
    let nodes: Vec<String> = (30..36).map(|i| acct(i).address).collect();
    for h in 0..5 {
        let txs = nodes.iter().enumerate().filter(|(i, _)| *i <= h + 1).map(|(i, node)| a.rep(node, "mesaj", i % 3 != 0)).collect();
        mine(z, &m.address, txs).unwrap();
    }
    nodes
}
fn members(z: &Chain, hash: &str) -> Vec<String> {
    scores(&z.states[hash], &z.config, "mesaj").into_iter().filter(|(_, p)| *p >= THRESHOLD).map(|(a, _)| a).collect()
}
/// the block at the tip changes nothing in the effective scores or the member set compared with its parent
fn assert_unchanged_at_tip(z: &Chain, what: &str) {
    let tip = z.tip.clone();
    let parent = z.blocks[&tip].prev.text();
    assert_eq!(all_scores(&z.states[&tip], &z.config), all_scores(&z.states[&parent], &z.config), "{what}: effective scores");
    assert_eq!(members(z, &tip), members(z, &parent), "{what}: member set");
}

#[test]
fn joins_keep_every_effective_score_one_to_two_to_three() {
    let (mut a, mut b, mut c, m) = (P::new(1), P::new(2), P::new(3), acct(8));
    let rules = json!({ "probers": [a.addr()], "proberSetHeight": 1, "scoreHeight": 1,
                        "proberSchedule": [{ "height": 6, "probers": [a.addr(), b.addr()] }, { "height": 9, "probers": [a.addr(), b.addr(), c.addr()] }] });
    let mut z = chain(rules);
    let nodes = seed_nodes(&mut z, &mut a, &m);
    let before = scores(z.state(), &z.config, "mesaj");
    assert!(before.values().any(|&p| p >= THRESHOLD) && before.values().any(|&p| p < THRESHOLD), "members and non-members");
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 6: 1 -> 2
    assert_unchanged_at_tip(&z, "1 -> 2");
    for n in &nodes { assert_eq!(column(&z, "mesaj", n, &b.addr()), before.get(n).copied(), "b starts from the effective score"); }
    // b's own reports move only b's column
    let (n0, n1) = (nodes[0].clone(), nodes[1].clone());
    let a_before = column(&z, "mesaj", &n1, &a.addr());
    mine(&mut z, &m.address, vec![b.rep(&n1, "mesaj", false), b.rep(&n0, "mesaj", true)]).unwrap();               // height 7
    assert_eq!(column(&z, "mesaj", &n1, &a.addr()), a_before);
    assert_eq!(column(&z, "mesaj", &n1, &b.addr()), Some(before[&n1] * 0.9));
    mine(&mut z, &m.address, vec![a.rep(&n1, "mesaj", true), b.rep(&n1, "mesaj", false)]).unwrap();               // height 8: columns differ
    assert_ne!(column(&z, "mesaj", &n1, &a.addr()), column(&z, "mesaj", &n1, &b.addr()));
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 9: 2 -> 3
    assert_unchanged_at_tip(&z, "2 -> 3");
    let parent = z.blocks[&z.tip].prev.text();
    for (n, p) in scores(&z.states[&parent], &z.config, "mesaj") { assert_eq!(column(&z, "mesaj", &n, &c.addr()), Some(p)); }
    mine(&mut z, &m.address, vec![c.rep(&n1, "mesaj", true)]).unwrap();                                            // height 10
    assert_eq!(column(&z, "mesaj", &n1, &a.addr()), z.states[&z.blocks[&z.tip].prev.text()].prober_score["mesaj"][&n1].get(&a.addr()).copied());
}

#[test]
fn join_and_switch_seeds_do_not_depend_on_the_order_of_joiners() {
    let (mut a, b, c, m) = (P::new(1), P::new(2), P::new(3), acct(8));
    // b and c join in the same block; the rules list them in both orders
    let mk = |order: Vec<String>| { let mut l = vec![a.addr()]; l.extend(order); json!({ "probers": [a.addr()], "proberSetHeight": 1, "scoreHeight": 1, "proberSchedule": [{ "height": 6, "probers": l }] }) };
    let (mut x, mut y) = (chain(mk(vec![b.addr(), c.addr()])), chain(mk(vec![c.addr(), b.addr()])));
    let mut a2 = P::new(1);
    seed_nodes(&mut x, &mut a, &m);
    seed_nodes(&mut y, &mut a2, &m);
    mine(&mut x, &m.address, vec![]).unwrap();
    mine(&mut y, &m.address, vec![]).unwrap();
    assert_unchanged_at_tip(&x, "1 -> 3");
    assert_eq!(format!("{:?}", x.state()), format!("{:?}", y.state()));
}

#[test]
fn leave_three_to_two_gives_the_lower_of_the_remaining_columns() {
    let (mut a, mut b, mut c, m) = (P::new(1), P::new(2), P::new(3), acct(8));
    let (agree_up, agree_down, split) = (acct(40).address, acct(41).address, acct(42).address);
    let rules = json!({ "probers": [a.addr(), b.addr(), c.addr()], "proberSetHeight": 1, "scoreHeight": 1,
                        "proberSchedule": [{ "height": 8, "probers": [a.addr(), b.addr()] }] });
    let mut z = chain(rules);
    for _ in 1..=7 {
        mine(&mut z, &m.address, vec![
            a.rep(&agree_up, "mesaj", true), b.rep(&agree_up, "mesaj", true), c.rep(&agree_up, "mesaj", false),
            a.rep(&agree_down, "mesaj", false), b.rep(&agree_down, "mesaj", false), c.rep(&agree_down, "mesaj", true),
            a.rep(&split, "mesaj", true), b.rep(&split, "mesaj", false), c.rep(&split, "mesaj", true),
        ]).unwrap();
    }
    let (up, down) = (1.0 - 0.5 * 0.9f64.powi(7), 0.5 * 0.9f64.powi(7));
    assert!(close(score(&z, "mesaj", &agree_up).unwrap(), up));
    assert!(close(score(&z, "mesaj", &agree_down).unwrap(), down));
    assert!(close(score(&z, "mesaj", &split).unwrap(), up), "split (up, down, up) -> up");
    mine(&mut z, &m.address, vec![]).unwrap();                                                                      // height 8: c leaves
    // the rule: the lower of a's and b's columns
    assert!(close(score(&z, "mesaj", &agree_up).unwrap(), up), "a and b agree up: still a member");
    assert!(close(score(&z, "mesaj", &agree_down).unwrap(), down), "a and b agree down: still not a member");
    assert!(close(score(&z, "mesaj", &split).unwrap(), down), "a and b disagree: the lower one, membership is lost");
    let tip = z.tip.clone();
    let parent = z.blocks[&tip].prev.text();
    let (now, before) = (members(&z, &tip), members(&z, &parent));
    assert!(now.contains(&agree_up) && before.contains(&agree_up));
    assert!(!now.contains(&agree_down) && !before.contains(&agree_down));
}

#[test]
fn rules_check_refuses_prober_set_height_below_score_height() {
    let ok = |r: Value| Config::from_rules(&r, DIFF).check_params().is_ok();
    assert!(ok(json!({ "proberSetHeight": 10, "scoreHeight": 10 })));
    assert!(ok(json!({ "proberSetHeight": 10, "scoreHeight": 5 })));
    assert!(ok(json!({ "scoreHeight": 5 })));
    assert!(ok(json!({})));
    assert!(!ok(json!({ "proberSetHeight": 10, "scoreHeight": 11 })), "start value 0.7 between the two heights");
    assert!(!ok(json!({ "proberSetHeight": 10 })), "no scoreHeight: the start value is always 0.7");
}

/// The rounds in docs/PROBERS.md, "Interval", with three probers that report once per round, and the default interval they are given for
#[test]
fn a_node_needs_three_good_rounds_to_count_and_five_failed_ones_to_stop_counting() {
    let mut p: Vec<P> = (1..=3).map(P::new).collect();
    let mut z = chain(json!({ "probers": p.iter().map(|p| p.addr()).collect::<Vec<_>>(), "scoreHeight": 1, "proberSetHeight": 1 }));
    let (node, miner) = (acct(9).address, acct(8).address);
    let mut rounds_until = |z: &mut Chain, good: bool| { let mut n = 0; while score(z, "mesaj", &node).map_or(false, |s| s >= THRESHOLD) != good { let txs = p.iter_mut().map(|p| p.rep(&node, "mesaj", good)).collect(); mine(z, &miner, txs).unwrap(); n += 1; } n };
    assert_eq!(rounds_until(&mut z, true), 3, "a new node");
    let mut full: Vec<P> = (4..=6).map(P::new).collect();
    let mut z2 = chain(json!({ "probers": full.iter().map(|p| p.addr()).collect::<Vec<_>>(), "scoreHeight": 1, "proberSetHeight": 1 }));
    let mut round = |good: bool, n: usize| { for _ in 0..n { let txs = full.iter_mut().map(|p| p.rep(&node, "mesaj", good)).collect(); mine(&mut z2, &miner, txs).unwrap(); } score(&z2, "mesaj", &node).unwrap() >= THRESHOLD };
    assert!(round(true, 100) && round(false, 4) && !round(false, 1), "a node with a full score");
    assert!(!round(false, 100) && !round(true, 8) && round(true, 1), "a node that was away for long");
    assert_eq!(jj_core::prober::DEFAULT_INTERVAL, 900.0);
    for doc in ["docs/PROBERS.md", "README.md"] { let t = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(doc)).unwrap(); assert!(t.contains("75 minutes") && t.contains("25 minutes") && t.contains("300"), "{doc}"); }
}

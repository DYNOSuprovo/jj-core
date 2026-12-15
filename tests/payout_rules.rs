// Block reward split, node probes and queue order (FEATURES.md "PR 3": F257, F017/F018/F019, F080/F082, F084).
// Ideas from monero-project/monero unit_tests (emission / reward checks) and bitcoin/bitcoin mempool eviction tests; no code copied.
// Payout amounts below were computed independently with the same f64 operations in the same order (pools are floor(reward * share / 10000),
// a member gets floor(pool * score / sum of qualifying scores), the miner gets the rest plus the fees).
// Run: cargo test --release --test payout_rules            known defects: cargo test --release --test payout_rules -- --ignored
use jj_core::chain::{apply_tx, compute_payouts, fee_order, find_work, payouts_sorted, reward, sha, tx_fee, work_ok, Chain, Config, State, BIND_BITS, HALVING, MIN_FEE, SHARE, SYSTEM_DIR, THRESHOLD, UNIT};
use jj_core::wallet::{account_from_seed, transfer_tx_, Account};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------- helpers (each integration test file is its own crate)
const DIFF: i64 = 1;
const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn config(rules: Value) -> Config { Config::from_rules(&rules, DIFF) }
fn chain(rules: Value) -> Chain { Chain::new_(config(rules)) }
fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let height = z.height_at(parent) + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": txs, "odeme": Value::Object(payouts), "nonce": 0 });
    seal(z, &mut b);
    b
}
fn seal(z: &Chain, b: &mut Value) {
    b.as_object_mut().unwrap().remove("hash");
    find_work(b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
}
fn mine(z: &mut Chain, miner: &Account, txs: Vec<Value>) -> Value {
    let tip = z.tip.clone();
    let b = block_on(z, &tip, &miner.address, txs);
    z.add_block(&b, i64::MAX).expect("block must be accepted");
    b
}
fn state_with(height: i64, funded: &[(&Account, i64)]) -> State {
    let mut d = State::empty();
    d.height = height;
    for (a, m) in funded { d.balance.insert(a.address.clone(), *m); d.supply += m; }
    d
}
/// a state whose score table holds exactly these (work kind, node, score) entries
fn scored(entries: &[(&str, &Account, f64)]) -> State {
    let mut d = State::empty();
    for (kind, a, p) in entries { d.score.get_mut(*kind).unwrap().insert(a.address.clone(), *p); }
    d
}
fn probe_fields(p: &Account, node: Value, kind: Value, ok: Value, seq: i64) -> Vec<(&'static str, Value)> {
    vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", node), ("is", kind), ("basari", ok), ("sira", json!(seq))]
}
fn probe(p: &Account, node: &Account, kind: &str, ok: bool, seq: i64) -> Value { p.signed(probe_fields(p, json!(node.address), json!(kind), json!(ok), seq)) }
fn sig(t: &Value) -> String { t["imza"].as_str().unwrap().to_string() }
fn map(entries: &[(&Account, i64)], miner: (&Account, i64)) -> BTreeMap<String, i64> {
    let mut m: BTreeMap<String, i64> = entries.iter().map(|(a, v)| (a.address.clone(), *v)).collect();
    *m.entry(miner.0.address.clone()).or_insert(0) += miner.1;
    m
}

// ---------------------------------------------------------------- F257: the share table itself
#[test]
fn share_table_gives_half_to_nodes() {
    let names: Vec<&str> = SHARE.iter().map(|s| s.0).collect();
    assert_eq!(names, vec!["mesaj", "site", "mail", "isim"], "payout order follows this table");
    assert_eq!(SHARE.iter().map(|s| s.1).sum::<f64>(), 5000.0, "nodes get 50%, the miner at least the other 50%");
    assert_eq!(THRESHOLD, 0.6);
    // with nobody qualifying, the miner takes reward + fees
    let m = acct(9);
    assert_eq!(payouts_sorted(&State::empty(), &Config::default(), 1, &m.address, 7), vec![(m.address.clone(), 5 * UNIT + 7)]);
}

// ---------------------------------------------------------------- F257: the 0.6 threshold (inclusive)
#[test]
fn threshold_is_inclusive() {
    let (x, y, w, m) = (acct(1), acct(2), acct(3), acct(9));
    let d = scored(&[("mesaj", &x, 0.6), ("mesaj", &y, 0.59), ("site", &w, 0.6)]);
    assert_eq!(compute_payouts(&d, &Config::default(), 1, &m.address, 0), map(&[(&x, 100_000_000), (&w, 75_000_000)], (&m, 325_000_000)));
    // one ulp-ish below the threshold: not paid, the pool stays with the miner
    let d = scored(&[("mail", &y, THRESHOLD - 1e-12)]);
    assert_eq!(compute_payouts(&d, &Config::default(), 1, &m.address, 0), map(&[], (&m, 500_000_000)));
    // a score above 1 is impossible through probes (p * 0.9 + 0.1 <= 1), but the formula only depends on the ratio
    let d = scored(&[("isim", &x, 1.0)]);
    assert_eq!(compute_payouts(&d, &Config::default(), 1, &m.address, 0), map(&[(&x, 25_000_000)], (&m, 475_000_000)));
}

// ---------------------------------------------------------------- F257: proportional shares, floor rounding, miner gets the rest, order
#[test]
fn proportional_shares_with_floor_rounding() {
    let (a, b, c, d_, e, m) = (acct(1), acct(2), acct(3), acct(4), acct(5), acct(9));
    let d = scored(&[("site", &a, 0.75), ("site", &b, 0.625), ("site", &c, 1.0), ("isim", &a, 0.875), ("isim", &d_, 0.875), ("isim", &e, 0.875)]);
    let fees = 123;
    let list = payouts_sorted(&d, &Config::default(), 1, &m.address, fees);
    // site pool 75,000,000 split 0.75 : 0.625 : 1.0 -> 23,684,210 + 19,736,842 + 31,578,947 (1 unit left over)
    // isim pool 25,000,000 split three ways -> 8,333,333 each (1 unit left over); a gets both of its shares in one entry
    let got: BTreeMap<String, i64> = list.iter().cloned().collect();
    assert_eq!(got, map(&[(&a, 23_684_210 + 8_333_333), (&b, 19_736_842), (&c, 31_578_947), (&d_, 8_333_333), (&e, 8_333_333)], (&m, 400_000_125)));
    assert_eq!(list.iter().map(|x| x.1).sum::<i64>(), 500_000_000 + fees, "sum = reward + fees");
    // written order: work kinds in table order, addresses in byte order within a kind, an address only at its first place, miner last
    let mut first: Vec<String> = [&a, &b, &c].iter().map(|x| x.address.clone()).collect();
    first.sort();
    let mut second: Vec<String> = [&d_, &e].iter().map(|x| x.address.clone()).collect();
    second.sort();
    let want: Vec<String> = first.into_iter().chain(second).chain([m.address.clone()]).collect();
    assert_eq!(list.iter().map(|x| x.0.clone()).collect::<Vec<_>>(), want);
    assert_eq!(compute_payouts(&d, &Config::default(), 1, &m.address, fees), got);
}

// ---------------------------------------------------------------- F257: reward addresses (bag), merging, miner as a member
#[test]
fn reward_address_redirects_and_merges() {
    let (a, b, r, m) = (acct(1), acct(2), acct(3), acct(9));
    let all = |p: f64| scored(&[("mesaj", &a, p), ("site", &a, p), ("mail", &a, p), ("isim", &a, p)]);
    // a node in all four kinds takes all four pools: exactly half
    let d = all(0.73);
    assert_eq!(payouts_sorted(&d, &Config::default(), 1, &m.address, 0), vec![(a.address.clone(), 250_000_000), (m.address.clone(), 250_000_000)]);
    // its reward address receives instead
    let mut d = all(0.73);
    d.reward_address.insert(a.address.clone(), r.address.clone());
    assert_eq!(payouts_sorted(&d, &Config::default(), 1, &m.address, 0), vec![(r.address.clone(), 250_000_000), (m.address.clone(), 250_000_000)]);
    // the miner IS that reward address: one entry
    assert_eq!(payouts_sorted(&d, &Config::default(), 1, &r.address, 9), vec![(r.address.clone(), 500_000_009)]);
    // an empty reward address means "pay the node itself"
    let mut d = all(0.73);
    d.reward_address.insert(a.address.clone(), String::new());
    assert_eq!(payouts_sorted(&d, &Config::default(), 1, &m.address, 0)[0], (a.address.clone(), 250_000_000));
    // two nodes sending to one reward address: one entry with both shares
    let mut d = scored(&[("mesaj", &a, 1.0), ("mesaj", &b, 1.0)]);
    d.reward_address.insert(a.address.clone(), r.address.clone());
    d.reward_address.insert(b.address.clone(), r.address.clone());
    assert_eq!(payouts_sorted(&d, &Config::default(), 1, &m.address, 0), vec![(r.address.clone(), 100_000_000), (m.address.clone(), 400_000_000)]);
    // the miner is itself a member: its share and the rest are one entry, at the member's place
    let d = scored(&[("mesaj", &m, 1.0), ("site", &a, 1.0)]);
    assert_eq!(payouts_sorted(&d, &Config::default(), 1, &m.address, 5), vec![(m.address.clone(), 425_000_005), (a.address.clone(), 75_000_000)]);
}

// ---------------------------------------------------------------- F257: halving and tail emission scale the pools
#[test]
fn pools_follow_halving_and_tail_emission() {
    let (a, b, c, d_, e, m) = (acct(1), acct(2), acct(3), acct(4), acct(5), acct(9));
    let d = scored(&[("mesaj", &a, 1.0), ("isim", &b, 0.6)]);
    assert_eq!(compute_payouts(&d, &Config::default(), HALVING, &m.address, 0), map(&[(&a, 50_000_000), (&b, 12_500_000)], (&m, 187_500_000)));
    assert_eq!(compute_payouts(&d, &Config::default(), HALVING - 1, &m.address, 0), map(&[(&a, 100_000_000), (&b, 25_000_000)], (&m, 375_000_000)));
    let d = scored(&[("mesaj", &a, 1.0), ("site", &b, 0.7), ("site", &c, 0.9), ("mail", &d_, 0.6), ("isim", &e, 1.0)]);
    assert_eq!(compute_payouts(&d, &Config::default(), 4 * HALVING, &m.address, 5),
        map(&[(&a, 10_000_000), (&b, 3_281_250), (&c, 4_218_750), (&d_, 5_000_000), (&e, 2_500_000)], (&m, 25_000_005)));
}

// ---------------------------------------------------------------- F257: on many random score tables: sum, bounds, payee set
#[test]
fn payout_sum_and_bounds_on_random_tables() {
    let pool: Vec<Account> = (1..=12).map(acct).collect();
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move |n: u64| { seed ^= seed >> 12; seed ^= seed << 25; seed ^= seed >> 27; seed.wrapping_mul(0x2545_F491_4F6C_DD1D) % n };
    let heights = [1, 2, HALVING - 1, HALVING, 2 * HALVING, 3 * HALVING, 4 * HALVING, 9 * HALVING];
    for round in 0..500 {
        let mut d = State::empty();
        for (kind, _) in SHARE {
            for _ in 0..next(6) {
                let a = &pool[next(pool.len() as u64) as usize];
                d.score.get_mut(kind).unwrap().insert(a.address.clone(), 0.3 + next(7001) as f64 / 10_000.0);
            }
        }
        for a in &pool { if next(4) == 0 { d.reward_address.insert(a.address.clone(), pool[next(pool.len() as u64) as usize].address.clone()); } }
        let miner = &pool[next(pool.len() as u64) as usize].address;
        let height = heights[next(heights.len() as u64) as usize];
        let fees = next(1_000_000_000) as i64;
        let list = payouts_sorted(&d, &Config::default(), height, miner, fees);
        let total = reward(height) as i64;
        let ctx = format!("round {round}, height {height}, fees {fees}");
        assert_eq!(list.iter().map(|x| x.1).sum::<i64>(), total + fees, "{ctx}: sum = reward + fees");
        assert!(list.iter().all(|x| x.1 > 0), "{ctx}: no zero or negative payout");
        let names: BTreeSet<&String> = list.iter().map(|x| &x.0).collect();
        assert_eq!(names.len(), list.len(), "{ctx}: every address at most once");
        let mine = list.iter().find(|x| &x.0 == miner).expect("the miner is always paid").1;
        assert!(mine >= total / 2 + fees, "{ctx}: the miner keeps at least half plus fees");
        // payees are exactly: the miner and the (redirected) qualifying nodes
        let mut want: BTreeSet<String> = BTreeSet::new();
        for (kind, _) in SHARE {
            for (a, p) in &d.score[kind] { if *p >= THRESHOLD { want.insert(d.reward_address.get(a).filter(|s| !s.is_empty()).map_or(a.to_string(), |s| s.clone())); } }
        }
        want.insert(miner.clone());
        assert_eq!(names.into_iter().cloned().collect::<BTreeSet<_>>(), want, "{ctx}: payee set");
        assert_eq!(compute_payouts(&d, &Config::default(), height, miner, fees), list.iter().cloned().collect::<BTreeMap<_, _>>());
    }
}

// ---------------------------------------------------------------- F257 in blocks: payouts use the PARENT's scores
#[test]
fn block_payouts_use_parent_scores() {
    let (a, p, node, m) = (acct(1), acct(2), acct(3), acct(9));
    let mut z = chain(json!({ "probers": [p.address] }));
    mine(&mut z, &a, vec![]);
    // block 2 carries the first probe (score 0.7 * 0.9 + 0.1 = 0.73); its own payouts must not include the node yet
    let tip = z.tip.clone();
    let b2 = block_on(&z, &tip, &m.address, vec![probe(&p, &node, "mesaj", true, 0)]);
    assert_eq!(b2["odeme"], json!({ m.address.clone(): 500_000_000 }));
    let mut early = b2.clone();
    early["odeme"] = json!({ node.address.clone(): 100_000_000, m.address.clone(): 400_000_000 });
    seal(&z, &mut early);
    assert_eq!(z.add_block(&early, i64::MAX), Err("payouts"));
    z.add_block(&b2, i64::MAX).unwrap();
    assert!((z.state().score["mesaj"][&node.address] - 0.73).abs() < 1e-12);
    // block 3: the node earns the whole message pool; leaving it out is invalid
    let tip = z.tip.clone();
    let b3 = block_on(&z, &tip, &m.address, vec![probe(&p, &node, "mesaj", false, 1)]);
    assert_eq!(b3["odeme"][&node.address], json!(100_000_000));
    let mut late = b3.clone();
    late["odeme"] = json!({ m.address.clone(): 500_000_000 });
    seal(&z, &mut late);
    assert_eq!(z.add_block(&late, i64::MAX), Err("payouts"));
    z.add_block(&b3, i64::MAX).unwrap();
    assert_eq!(z.state().balance[&node.address], 100_000_000);
    // failed probes: 0.73 -> 0.657 (still paid) -> 0.5913 (below 0.6: dropped)
    let b4 = mine(&mut z, &m, vec![probe(&p, &node, "mesaj", false, 2)]);
    assert_eq!(b4["odeme"][&node.address], json!(100_000_000), "0.657 still qualifies");
    assert!((z.state().score["mesaj"][&node.address] - 0.5913).abs() < 1e-12);
    let b5 = mine(&mut z, &m, vec![]);
    assert_eq!(b5["odeme"], json!({ m.address.clone(): 500_000_000 }), "0.5913 does not");
    assert_eq!(z.state().balance[&node.address], 200_000_000);
    // the prober itself was never paid and never needed a balance
    assert!(z.state().balance.get(&p.address).is_none());
}

// ---------------------------------------------------------------- F019: only listed probers may send probes
#[test]
fn probe_from_non_prober_unauthorized() {
    let (p, q, node) = (acct(1), acct(2), acct(3));
    for rules in [json!({ "probers": [p.address] }), json!({ "probers": [p.address], "feeHeight": 1 })] {
        let cfg = config(rules.clone());
        let mut d = state_with(1, &[(&q, 10 * UNIT)]);
        let before = (d.balance.clone(), d.seq.clone(), d.score.clone());
        assert_eq!(apply_tx(&mut d, &probe(&q, &node, "site", true, 0), &cfg), Some("unauthorized"), "{rules}");
        // the authority check comes before the work-kind check
        assert_eq!(apply_tx(&mut d, &q.signed(probe_fields(&q, json!(node.address), json!("video"), json!(true), 0)), &cfg), Some("unauthorized"));
        assert_eq!((d.balance.clone(), d.seq.clone(), d.score.clone()), before, "a rejected probe changes nothing");
        // a probe claiming to come from the prober but signed by someone else
        let mut forged = probe(&q, &node, "site", true, 0);
        forged["gon"] = json!(p.address);
        assert_eq!(apply_tx(&mut d, &forged, &cfg), Some("sig"));
        // the prober itself: accepted, no balance or fee needed, sequence advances, supply unchanged
        let mut e = state_with(1, &[]);
        assert_eq!(apply_tx(&mut e, &probe(&p, &node, "site", true, 0), &cfg), None);
        assert_eq!((e.seq[&p.address], e.supply, e.balance.len()), (1, 0, 0));
    }
    // no probers configured: nobody may probe
    let cfg = config(json!({}));
    assert_eq!(apply_tx(&mut state_with(1, &[]), &probe(&p, &node, "site", true, 0), &cfg), Some("unauthorized"));
}

// ---------------------------------------------------------------- F018: unknown work kind -> "work"
#[test]
fn probe_unknown_work_kind() {
    let (p, node) = (acct(1), acct(3));
    for rules in [json!({ "probers": [p.address] }), json!({ "probers": [p.address], "feeHeight": 1 })] {
        let cfg = config(rules.clone());
        for kind in [json!("video"), json!("Mesaj"), json!("mesaj "), json!(""), json!(1), Value::Null] {
            let t = p.signed(probe_fields(&p, json!(node.address), kind.clone(), json!(true), 0));
            assert_eq!(apply_tx(&mut state_with(1, &[]), &t, &cfg), Some("work"), "is {kind} under {rules}");
        }
        let mut f = probe_fields(&p, json!(node.address), json!("site"), json!(true), 0);
        f.retain(|x| x.0 != "is");
        assert_eq!(apply_tx(&mut state_with(1, &[]), &p.signed(f), &cfg), Some("work"), "is missing");
        // the work check comes before the strict format check
        let t = p.signed(probe_fields(&p, json!("x"), json!("video"), json!(1), 0));
        assert_eq!(apply_tx(&mut state_with(1, &[]), &t, &cfg), Some("work"));
        for (kind, _) in SHARE { assert_eq!(apply_tx(&mut state_with(1, &[]), &probe(&p, &node, kind, true, 0), &cfg), None, "{kind}"); }
    }
}

// ---------------------------------------------------------------- F017: dugum / basari format on the strict rule; JS-like on the loose rule
#[test]
fn probe_format_strict_and_loose() {
    let (p, node) = (acct(1), acct(3));
    let strict = config(json!({ "probers": [p.address], "feeHeight": 1 }));
    let loose = config(json!({ "probers": [p.address] }));
    let run = |cfg: &Config, node_v: Value, ok_v: Value| -> (Option<&'static str>, State) {
        let mut d = state_with(1, &[]);
        let r = apply_tx(&mut d, &p.signed(probe_fields(&p, node_v, json!("mail"), ok_v, 0)), cfg);
        (r, d)
    };
    let upper = node.address.to_uppercase();
    for bad in [json!("x"), json!(upper), json!(&node.address[..87]), json!(5), Value::Null] {
        assert_eq!(run(&strict, bad.clone(), json!(true)).0, Some("format"), "dugum {bad}");
    }
    for bad in [json!(1), json!(0), json!("true"), Value::Null, json!([true])] {
        assert_eq!(run(&strict, json!(node.address), bad.clone()).0, Some("format"), "basari {bad}");
    }
    let mut f = probe_fields(&p, json!(node.address), json!("mail"), json!(true), 0);
    f.retain(|x| x.0 != "dugum");
    assert_eq!(apply_tx(&mut state_with(1, &[]), &p.signed(f.clone()), &strict), Some("format"), "dugum missing");
    let mut g = probe_fields(&p, json!(node.address), json!("mail"), json!(true), 0);
    g.retain(|x| x.0 != "basari");
    assert_eq!(apply_tx(&mut state_with(1, &[]), &p.signed(g.clone()), &strict), Some("format"), "basari missing");
    let mut h = probe_fields(&p, json!(node.address), json!("mail"), json!(true), 0);
    h.push(("not", json!("x")));
    assert_eq!(apply_tx(&mut state_with(1, &[]), &p.signed(h), &strict), Some("format"), "extra field");
    // strict and well formed: success and failure
    let (r, d) = run(&strict, json!(node.address), json!(true));
    assert_eq!(r, None);
    assert!((d.score["mail"][&node.address] - 0.73).abs() < 1e-12);
    let (r, d) = run(&strict, json!(node.address), json!(false));
    assert_eq!(r, None);
    assert!((d.score["mail"][&node.address] - 0.63).abs() < 1e-12);

    // loose rule (before feeHeight): any dugum is a key, basari counts by JavaScript truthiness
    let (r, d) = run(&loose, json!("x"), json!(true));
    assert_eq!(r, None);
    assert!(d.score["mail"].contains_key("x"));
    for (ok_v, want) in [(json!(1), 0.73), (json!("yes"), 0.73), (json!(0), 0.63), (json!(""), 0.63), (Value::Null, 0.63)] {
        let (r, d) = run(&loose, json!(node.address), ok_v.clone());
        assert_eq!(r, None, "basari {ok_v}");
        assert!((d.score["mail"][&node.address] - want).abs() < 1e-12, "basari {ok_v}");
    }
    let (r, d) = { let mut d = state_with(1, &[]); let r = apply_tx(&mut d, &p.signed(g), &loose); (r, d) };
    assert_eq!(r, None, "basari missing on the loose rule = failure");
    assert!((d.score["mail"][&node.address] - 0.63).abs() < 1e-12);
}

// ---------------------------------------------------------------- F082: the first SYSTEM_DIR system txs go first, then by fee
#[test]
fn fee_order_puts_first_twenty_system_txs_first() {
    let (a, b, c, d, e, p) = (acct(1), acct(2), acct(3), acct(4), acct(5), acct(7));
    assert_eq!(SYSTEM_DIR, 20);
    let pr = |s: i64| probe(&p, &a, "site", true, s);
    let mut pending = vec![transfer_tx_(&a, &b.address, 1, 300, 0, None), pr(0), transfer_tx_(&b, &a.address, 1, 500, 0, None)];
    for s in 1..25 { pending.push(pr(s)); }
    let got: Vec<String> = fee_order(&pending).into_iter().map(sig).collect();
    let mut want: Vec<String> = (0..20).map(|s| sig(&pr(s))).collect();
    want.push(sig(&pending[2]));
    want.push(sig(&pending[0]));
    want.extend((20..25).map(|s| sig(&pr(s))));
    assert_eq!(got, want, "20 probes, then fee 500, fee 300, then the remaining 5 probes (fee 0)");

    // a bind (bag) tx of an ordinary user is a system tx too and shares the 20 places; even a huge fee waits behind them
    let bind = e.signed(vec![("tur", json!("bag")), ("gon", json!(e.address)), ("odul", json!(e.address)), ("sira", json!(0)), ("damga", json!(0))]);
    let rich = transfer_tx_(&c, &d.address, 1, 1_000_000_000, 0, None);
    let mut pending = vec![bind.clone(), rich.clone()];
    for s in 0..21 { pending.push(pr(s)); }
    let got: Vec<String> = fee_order(&pending).into_iter().map(sig).collect();
    let mut want = vec![sig(&bind)];
    want.extend((0..19).map(|s| sig(&pr(s))));
    want.push(sig(&rich));
    want.extend((19..21).map(|s| sig(&pr(s))));
    assert_eq!(got, want);

    // each sender keeps its own order (a high fee behind its own low fee waits; no child-pays-for-parent); equal fees: first come first
    let c0 = transfer_tx_(&c, &d.address, 1, 1, 0, None);
    let c1 = transfer_tx_(&c, &d.address, 1, 1000, 1, None);
    let d0 = transfer_tx_(&d, &c.address, 1, 500, 0, None);
    let e0 = transfer_tx_(&e, &c.address, 1, 500, 0, None);
    let pending = vec![c0.clone(), c1.clone(), d0.clone(), e0.clone()];
    let got: Vec<String> = fee_order(&pending).into_iter().map(sig).collect();
    assert_eq!(got, vec![sig(&d0), sig(&e0), sig(&c0), sig(&c1)]);
    assert_eq!(fee_order(&[]).len(), 0);
}

// ---------------------------------------------------------------- F080: probes are never evicted; only a sender's last tx can be
#[test]
fn remove_cheapest_never_evicts_probes() {
    let (a, c, d, p, f, g) = (acct(1), acct(3), acct(4), acct(7), acct(5), acct(6));
    let mut z = chain(json!({}));
    let c0 = transfer_tx_(&c, &d.address, 1, 1, 0, None);
    let c1 = transfer_tx_(&c, &d.address, 1, 1000, 1, None);
    let d0 = transfer_tx_(&d, &c.address, 1, 500, 0, None);
    let (p0, p1) = (probe(&p, &a, "site", true, 0), probe(&p, &a, "mail", false, 1));
    z.pending = vec![c0.clone(), p0.clone(), c1.clone(), d0.clone(), p1.clone()];
    assert_eq!(z.cheapest_fee(), Some(500), "c's fee-1 tx is not removable while c has a later tx");
    assert_eq!(z.remove_cheapest().map(|t| sig(&t)), Some(sig(&d0)));
    assert_eq!(z.remove_cheapest().map(|t| sig(&t)), Some(sig(&c1)));
    assert_eq!(z.cheapest_fee(), Some(1));
    assert_eq!(z.remove_cheapest().map(|t| sig(&t)), Some(sig(&c0)));
    assert_eq!(z.cheapest_fee(), None);
    assert!(z.remove_cheapest().is_none(), "only probes left: nothing can be evicted");
    assert_eq!(z.pending.iter().map(sig).collect::<Vec<_>>(), vec![sig(&p0), sig(&p1)]);
    // equal fees: the latest arrival leaves first
    let (f0, g0) = (transfer_tx_(&f, &a.address, 1, 7, 0, None), transfer_tx_(&g, &a.address, 1, 7, 0, None));
    z.pending = vec![f0.clone(), g0.clone()];
    assert_eq!(z.remove_cheapest().map(|t| sig(&t)), Some(sig(&g0)));
    assert_eq!(z.pending.len(), 1);
}

// ---------------------------------------------------------------- KNOWN DEFECT (new, queue policy): fee-free bind txs fill the queue for good
// `bag` (reward address binding) is a "system tx": fee-free, never evicted by remove_cheapest, and cheapest_fee() ignores it. Unlike a
// probe it can be sent by ANY account, with zero balance, for the price of a 20-bit stamp (~1 million SHA-256 hashes, well under a
// second on one CPU core). node.rs (/tx) refuses every new tx with "queue-full" when the queue (5000) is full and cheapest_fee() is None.
// So ~50 throwaway accounts x 100 bind txs (the per-sender cap) make the queue full of unevictable txs; honest miners clear at most 200
// per block, the spammer refills them at ~200 stamps per minute (~3.5 MH/s of SHA-256), and no paying tx can enter the queue meanwhile.
// Consensus is not affected (blocks stay valid); availability of tx relay is. Fix ideas: only probers' txs are exempt from eviction, or
// a small cap on queued fee-free txs, or require a fee / balance for `bag`.
// This test asserts the DESIRED behaviour (a full queue of other accounts' unpaid bind txs leaves room for a paying tx).
fn bind_tx(a: &Account, seq: i64) -> Value {
    let prefix = format!("{{\"tur\":\"bag\",\"gon\":\"{}\",\"odul\":\"{}\",\"sira\":{},\"damga\":", a.address, a.address, seq);
    let stamp = (0u64..).find(|n| work_ok(&sha(&format!("{prefix}{n}}}")), BIND_BITS as i64)).unwrap();
    a.signed(vec![("tur", json!("bag")), ("gon", json!(a.address)), ("odul", json!(a.address)), ("sira", json!(seq)), ("damga", json!(stamp))])
}
#[test]
#[ignore = "known defect: fee-free bind (bag) txs from any account are never evicted, so they can lock a full queue"]
fn unpaid_bind_txs_from_anyone_should_be_evictable() {
    let mut z = chain(json!({ "feeHeight": 1 }));
    let spammer = acct(30);
    assert_eq!(z.add_tx(&bind_tx(&spammer, 0)), None, "an account with zero balance queues a fee-free bind tx");
    // the rest of a full queue, same shape (eviction looks only at tur, gon and the fee; it does not re-validate)
    for i in 0..4999 { z.pending.push(json!({ "tur": "bag", "gon": format!("spam-account-{}", i / 100), "odul": "x", "sira": i % 100, "damga": 0, "imza": format!("s{i}") })); }
    assert_eq!(z.pending.len(), 5000);
    let paying = transfer_tx_(&acct(31), &spammer.address, 1, 10 * MIN_FEE, 0, None);
    let refused = z.cheapest_fee().map(|u| tx_fee(&paying) <= u).unwrap_or(true);
    assert!(!refused && z.remove_cheapest().is_some(),
        "a queue full of other accounts' unpaid bind txs refuses a tx paying {} (node.rs answers queue-full: cheapest_fee() = {:?})", tx_fee(&paying), z.cheapest_fee());
}

// ---------------------------------------------------------------- F084: next_time = max(clock, parent time + 1)
#[test]
fn next_time_rule() {
    let m = acct(9);
    let mut z = chain(json!({ "timedHeight": 1, "initialWork": 4 }));
    assert_eq!(z.next_time("0", T0), T0, "no parent block: the clock");
    assert_eq!(z.next_time("0", -5), 0, "no parent block: never below 0");
    assert_eq!(z.next_time("no-such-block", 5), 5);
    let (mut b, work) = z.candidate(&m.address, 200, T0);
    assert_eq!((b["zaman"].clone(), work), (json!(T0), Some(4)));
    find_work(&mut b, work, DIFF, 0, u64::MAX).unwrap();
    assert_eq!(z.add_block(&b, T0), Ok(()));
    let tip = z.tip.clone();
    assert_eq!(z.next_time(&tip, T0 - 1000), T0 + 1, "clock behind the parent");
    assert_eq!(z.next_time(&tip, T0), T0 + 1, "clock equal to the parent");
    assert_eq!(z.next_time(&tip, T0 + 1), T0 + 1);
    assert_eq!(z.next_time(&tip, T0 + MIN), T0 + MIN, "clock ahead: the clock");
    // a candidate built with a clock behind the parent still meets the time-behind rule
    let (mut b, work) = z.candidate(&m.address, 200, T0 - 1000);
    assert_eq!(b["zaman"], json!(T0 + 1));
    find_work(&mut b, work, DIFF, 0, u64::MAX).unwrap();
    assert_eq!(z.add_block(&b, T0), Ok(()));
    // an untimed parent gives no lower bound
    let mut u = chain(json!({ "timedHeight": 2, "initialWork": 4 }));
    mine(&mut u, &m, vec![]);
    let t = u.tip.clone();
    assert_eq!(u.next_time(&t, 7), 7);
}

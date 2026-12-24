// Block validity, difficulty, reorgs and state pruning, Monero-style (TEST-PLAN.md section 2 "Monero", FEATURES.md "PR 3":
// F023, F026, F030b, F031, F032, F043, F046/F071, F056, F063, F275). Ideas from monero-project/monero tests/core_tests
// (block validation, alt chains, timestamps) and bitcoin/bitcoin pow tests (difficulty clamps, timewarp); no code copied.
// All chains are in memory with SHA-256 proof of work at difficulty 1 or a tiny `is` value; no RandomX hash is computed.
// The difficulty formula is checked on synthetic blocks (Block structs inserted directly: next_work reads only height, time and work).
// Run: cargo test --release --test block_rules            known defects: cargo test --release --test block_rules -- --ignored
use jj_core::headers::Id;
use jj_core::chain::{block_hash, payouts_sorted, tx_fee, work_enough, work_enough_bytes, work_ok, Block, Chain, Config, State, FUTURE_LIMIT, FUTURE_TIGHT, MIN_FEE, UNIT};
use jj_core::wallet::{account_from_seed, transfer_tx_, Account};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------- helpers (each integration test file is its own crate)
const DIFF: i64 = 1;
const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn chain(rules: Value) -> Chain { Chain::new_(Config::from_rules(&rules, DIFF)) }
fn hash(b: &Value) -> String { b["hash"].as_str().unwrap().to_string() }

/// (Re)computes the proof of work with block_hash itself, so blocks with missing or odd fields still carry a matching hash.
/// Timed blocks (an integer `is` >= 0): hash * is < 2^256; otherwise `diff` leading zero bits.
fn seal(b: &mut Value, diff: i64) {
    let work = {
        let o = b.as_object_mut().unwrap();
        o.remove("hash");
        o.get("is").and_then(|v| v.as_i64()).filter(|&i| i >= 0)
    };
    for n in 0u64.. {
        b["nonce"] = json!(n);
        let h = block_hash(b);
        let ok = match work { Some(i) => work_enough(&h, i), None => work_ok(&h, diff) };
        if ok { b["hash"] = json!(h); return; }
    }
}
/// Block on `parent` holding exactly `txs` with the correct payout list. `time`: Some(t) writes the timed fields (zaman = t, is = next_work).
/// A parent whose state was pruned is treated as having no scores (only the miner is paid), so a block can still be built on it.
fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>, time: Option<i64>) -> Value {
    let height = z.height_at(parent) + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let empty = State::empty();
    let d = z.states.get(parent).map(|r| &**r).unwrap_or(&empty);
    let payouts: Map<String, Value> = payouts_sorted(d, &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": txs, "odeme": Value::Object(payouts), "nonce": 0 });
    if let Some(t) = time {
        b["zaman"] = json!(t);
        b["is"] = json!(z.next_work(parent) as i64);
    }
    seal(&mut b, z.config.difficulty);
    b
}
/// a copy of `b` changed by `f`, then sealed again (so only the change is wrong)
fn edited(b: &Value, diff: i64, f: impl FnOnce(&mut Map<String, Value>)) -> Value {
    let mut c = b.clone();
    f(c.as_object_mut().unwrap());
    seal(&mut c, diff);
    c
}
fn add(z: &mut Chain, b: &Value) -> Result<(), &'static str> { z.add_block(b, i64::MAX) }
fn add_on(z: &mut Chain, parent: &str, miner: &Account, txs: Vec<Value>, time: Option<i64>) -> String {
    let b = block_on(z, parent, &miner.address, txs, time);
    z.add_block(&b, i64::MAX).expect("block must be accepted");
    hash(&b)
}
fn mine(z: &mut Chain, miner: &Account, txs: Vec<Value>, time: Option<i64>) -> String { let tip = z.tip.clone(); add_on(z, &tip, miner, txs, time) }
fn bal(z: &Chain, a: &Account) -> i64 { *z.state().balance.get(&a.address).unwrap_or(&0) }

/// Appends a synthetic block (no proof of work, no state): enough for next_work, which reads only height, time and work.
fn synth(z: &mut Chain, parent: &str, time: Option<i64>, work: Option<i64>) -> String {
    let height = z.height_at(parent) + 1;
    let h = jj_core::chain::sha(&format!("synthetic-{}-{}", height, z.blocks.len()));
    z.blocks.insert(&h, Block::new(height, Id::of(parent).unwrap(), time, work, 0.0));
    h
}
/// synthetic timed chain from the root: one block per (time, work)
fn synth_chain(z: &mut Chain, blocks: &[(i64, i64)]) -> String {
    let mut p = z.root.clone();
    for &(t, w) in blocks { p = synth(z, &p, Some(t), Some(w)); }
    p
}
/// next_work after a synthetic chain built on a fresh chain with these rules
fn work_after(rules: Value, blocks: &[(i64, i64)]) -> f64 {
    let mut z = chain(rules);
    let tip = synth_chain(&mut z, blocks);
    z.next_work(&tip)
}
/// `n` blocks of work `w`, `gap` ms apart, starting at T0
fn even(n: usize, gap: i64, w: i64) -> Vec<(i64, i64)> { (0..n as i64).map(|i| (T0 + i * gap, w)).collect() }

// ---------------------------------------------------------------- F023: wrong yukseklik -> "height"
#[test]
fn wrong_height_rejected() {
    let m = acct(9);
    let mut z = chain(json!({}));
    mine(&mut z, &m, vec![], None);
    mine(&mut z, &m, vec![], None);
    let tip = z.tip.clone();
    let good = block_on(&z, &tip, &m.address, vec![], None);
    // parent is at height 2: only 3 is right
    for y in [json!(4), json!(2), json!(1), json!(0), json!(-3), json!(3.5), json!("3"), Value::Null, json!(true), json!(i64::MAX), json!(9_007_199_254_740_993u64)] {
        let bad = edited(&good, DIFF, |o| { o.insert("yukseklik".into(), y.clone()); });
        assert_eq!(add(&mut z, &bad), Err("height"), "yukseklik {y}");
    }
    let missing = edited(&good, DIFF, |o| { o.remove("yukseklik"); });
    assert_eq!(add(&mut z, &missing), Err("height"));
    assert_eq!(z.height_at(&z.tip), 2, "nothing was added");
    assert_eq!(add(&mut z, &good), Ok(()));
    assert_eq!(z.height_at(&z.tip), 3);

    // timed chain: the height check comes before the time and work checks
    let mut t = chain(json!({ "timedHeight": 1, "initialWork": 4 }));
    mine(&mut t, &m, vec![], Some(T0));
    let tip = t.tip.clone();
    let good = block_on(&t, &tip, &m.address, vec![], Some(T0 + MIN));
    let skip = edited(&good, DIFF, |o| { o.insert("yukseklik".into(), json!(3)); });
    assert_eq!(t.add_block(&skip, T0 + MIN), Err("height"));
    assert_eq!(t.add_block(&good, T0 + MIN), Ok(()));
}

// ---------------------------------------------------------------- F026: untimed block without the claimed zero bits -> "bad-pow"
#[test]
fn untimed_bad_pow_rejected() {
    let m = acct(9);
    let mut z = chain(json!({}));
    let good = block_on(&z, "0", &m.address, vec![], None);
    // a hash that starts with a 1 bit (no zero bits at all) under zorluk 1
    let mut weak = good.clone();
    for n in 0u64.. { weak["nonce"] = json!(n); let h = block_hash(&weak); if !work_ok(&h, 1) { weak["hash"] = json!(h); break; } }
    assert_eq!(add(&mut z, &weak), Err("bad-pow"));
    // zorluk 2 claimed with a hash that has exactly one zero bit
    let mut two = good.clone();
    two["zorluk"] = json!(2);
    for n in 0u64.. { two["nonce"] = json!(n); let h = block_hash(&two); if work_ok(&h, 1) && !work_ok(&h, 2) { two["hash"] = json!(h); break; } }
    assert_eq!(add(&mut z, &two), Err("bad-pow"));
    // claimed difficulty below the chain's, or not a number (the hash itself is fine: sealed with 0 bits required)
    for zr in [json!(0), json!(-1), json!(0.5), json!("1"), Value::Null, json!(true), json!([1])] {
        let bad = edited(&good, 0, |o| { o.insert("zorluk".into(), zr.clone()); });
        assert_eq!(add(&mut z, &bad), Err("bad-pow"), "zorluk {zr}");
    }
    let missing = edited(&good, 0, |o| { o.remove("zorluk"); });
    assert_eq!(add(&mut z, &missing), Err("bad-pow"));
    assert_eq!(z.blocks.len(), 0);
    assert_eq!(add(&mut z, &good), Ok(()));

    // a chain of difficulty 3: zorluk 2 is below the chain's difficulty even with a hash good for 2 bits
    let mut z3 = Chain::new_(Config::from_rules(&json!({}), 3));
    let g3 = block_on(&z3, "0", &m.address, vec![], None);
    assert_eq!(g3["zorluk"], json!(3));
    let low = edited(&g3, 2, |o| { o.insert("zorluk".into(), json!(2)); });
    assert_eq!(z3.add_block(&low, i64::MAX), Err("bad-pow"));
    assert_eq!(z3.add_block(&g3, i64::MAX), Ok(()));
    assert!(work_ok(&z3.tip, 3));
}

// ---------------------------------------------------------------- F031: timed block with the wrong `is` -> "bad-pow"
#[test]
fn timed_wrong_work_rejected() {
    let m = acct(9);
    let mut z = chain(json!({ "timedHeight": 1, "initialWork": 4 }));
    mine(&mut z, &m, vec![], Some(T0));
    let tip = z.tip.clone();
    assert_eq!(z.next_work(&tip), 4.0);
    let now = T0 + MIN;
    let good = block_on(&z, &tip, &m.address, vec![], Some(now));
    assert_eq!(good["is"], json!(4));
    // a different `is`, each with a proof of work that really reaches the claimed value: higher or lower, both rejected
    for i in [json!(5), json!(3), json!(1000), json!(0), json!(-4)] {
        let bad = edited(&good, DIFF, |o| { o.insert("is".into(), i.clone()); });
        assert_eq!(z.add_block(&bad, now), Err("bad-pow"), "is {i}");
    }
    // the right `is` but a hash that does not reach it
    let mut weak = good.clone();
    for n in 0u64.. { weak["nonce"] = json!(n); let h = block_hash(&weak); if !work_enough(&h, 4) { weak["hash"] = json!(h); break; } }
    assert_eq!(z.add_block(&weak, now), Err("bad-pow"));
    // `is` or `zaman` not an integer, or missing: the block does not have the timed form
    for (k, v) in [("is", json!("4")), ("is", json!(4.5)), ("is", Value::Null), ("zaman", json!("x")), ("zaman", json!(1.5)), ("zaman", Value::Null)] {
        let bad = edited(&good, DIFF, |o| { o.insert(k.into(), v.clone()); });
        assert_eq!(z.add_block(&bad, now), Err("rules"), "{k} = {v}");
    }
    for k in ["is", "zaman"] {
        let bad = edited(&good, DIFF, |o| { o.remove(k); });
        assert_eq!(z.add_block(&bad, now), Err("rules"), "{k} missing");
    }
    assert_eq!(z.add_block(&good, now), Ok(()));
}

// ---------------------------------------------------------------- F032: the same block twice -> "exists"
#[test]
fn same_block_twice_is_exists() {
    let (a, m) = (acct(1), acct(9));
    let mut z = chain(json!({}));
    let b1 = block_on(&z, "0", &a.address, vec![], None);
    assert_eq!(add(&mut z, &b1), Ok(()));
    let snapshot = (z.tip.clone(), z.blocks.len(), z.state().supply);
    assert_eq!(add(&mut z, &b1), Err("exists"));
    // a different body carrying a known block's hash is also "exists" (the identity is looked up before the hash is recomputed);
    // the stored block is not replaced
    let mut fake = b1.clone();
    fake["kazan"] = json!(m.address);
    assert_eq!(add(&mut z, &fake), Err("exists"));
    assert_eq!(z.block(&snapshot.0).unwrap()["kazan"], json!(a.address));
    assert_eq!((z.tip.clone(), z.blocks.len(), z.state().supply), snapshot);

    // timed chain, block with a tx: applied once
    let mut t = chain(json!({ "timedHeight": 1, "initialWork": 4 }));
    mine(&mut t, &a, vec![], Some(T0));
    let tip = t.tip.clone();
    let b2 = block_on(&t, &tip, &m.address, vec![transfer_tx_(&a, &m.address, UNIT, 0, 0, None)], Some(T0 + MIN));
    assert_eq!(t.add_block(&b2, T0 + MIN), Ok(()));
    assert_eq!(t.add_block(&b2, T0 + MIN), Err("exists"));
    assert_eq!((bal(&t, &a), bal(&t, &m)), (4 * UNIT, 6 * UNIT));
}

// ---------------------------------------------------------------- F030b: a timed block must be later than its parent
#[test]
fn time_behind_parent_rejected_at_boundary() {
    let m = acct(9);
    let mut z = chain(json!({ "timedHeight": 1, "initialWork": 4 }));
    mine(&mut z, &m, vec![], Some(T0));
    let tip = z.tip.clone();
    for (t, want) in [(T0 - MIN, Err("time-behind")), (T0 - 1, Err("time-behind")), (T0, Err("time-behind")), (T0 + 1, Ok(()))] {
        let b = block_on(&z, &tip, &m.address, vec![], Some(t));
        assert_eq!(z.add_block(&b, T0 + MIN), want, "zaman {t}, parent {T0}");
    }
    // the rule compares with the parent only (Monero and Bitcoin use the median of the last 60 / 11 blocks): a sibling one ms after the
    // same parent is fine too, and a child only has to beat T0 + 1
    let b = block_on(&z, &tip, &acct(8).address, vec![], Some(T0 + 1));
    assert_eq!(z.add_block(&b, T0 + MIN), Ok(()));
    let child = block_on(&z, &hash(&b), &m.address, vec![], Some(T0 + 2));
    assert_eq!(z.add_block(&child, T0 + MIN), Ok(()));

    // the first timed block after an untimed parent has no lower bound at all (documented behaviour): zaman 1 is accepted
    let mut y = chain(json!({ "timedHeight": 2, "initialWork": 4 }));
    mine(&mut y, &m, vec![], None);
    let p = y.tip.clone();
    let first = block_on(&y, &p, &m.address, vec![], Some(1));
    assert_eq!(y.add_block(&first, T0), Ok(()));
    let next = block_on(&y, &hash(&first), &m.address, vec![], Some(1));
    assert_eq!(y.add_block(&next, T0), Err("time-behind"));
}

// ---------------------------------------------------------------- F063: futureLimit custom value (from timeHeight on)
#[test]
fn custom_future_limit() {
    let m = acct(9);
    for limit in [60_000i64, 0] {
        let mut z = chain(json!({ "timedHeight": 1, "timeHeight": 1, "futureLimit": limit, "initialWork": 4 }));
        assert_eq!(z.config.future_limit, Some(limit));
        let over = block_on(&z, "0", &m.address, vec![], Some(T0 + limit + 1));
        assert_eq!(z.add_block(&over, T0), Err("time-ahead"), "futureLimit {limit}: one ms over");
        let edge = block_on(&z, "0", &m.address, vec![], Some(T0 + limit));
        assert_eq!(z.add_block(&edge, T0), Ok(()), "futureLimit {limit}: exactly at the limit");
    }
    // before timeHeight the custom value does not apply: the old 2 h limit does
    let mut z = chain(json!({ "timedHeight": 1, "timeHeight": 5, "futureLimit": 60_000, "initialWork": 4 }));
    let far = block_on(&z, "0", &m.address, vec![], Some(T0 + FUTURE_LIMIT));
    assert_eq!(z.add_block(&far, T0), Ok(()));
    // without futureLimit the tight limit is FUTURE_TIGHT (3 min); the boundary itself is in rule_heights.rs
    assert_eq!(chain(json!({ "timeHeight": 1 })).config.future_limit, None);
    assert_eq!(FUTURE_TIGHT, 180_000);
}

// ---------------------------------------------------------------- F043: difficulty formula on known time series
#[test]
fn next_work_formula_clamps_minimum_and_rounding() {
    let r = || json!({ "timedHeight": 1, "initialWork": 7 });
    // fewer than 4 timed blocks: the first value (initialWork); from 4 blocks on, the formula
    for k in 0..4 { assert_eq!(work_after(r(), &even(k, MIN, 100)[..]), 7.0, "{k} blocks"); }
    assert_eq!(work_after(r(), &even(4, MIN, 100)), 100.0, "4 blocks on target");
    // with 4 blocks: n = 3 intervals, total = work of the newest 3 (the oldest block's work is not counted), duration clamped to [n*T/4, n*T*4]
    assert_eq!(work_after(r(), &[(T0, 1_000_000_000), (T0 + MIN, 100), (T0 + 2 * MIN, 100), (T0 + 3 * MIN, 100)]), 100.0, "oldest work excluded");
    // too fast: clamped at x4
    assert_eq!(work_after(r(), &even(4, 1, 100)), 400.0);
    assert_eq!(work_after(r(), &even(4, 15_000, 100)), 400.0, "exactly at the fast clamp (45 s for 3 intervals)");
    assert_eq!(work_after(r(), &[(T0, 100), (T0 + 20_000, 100), (T0 + 35_000, 100), (T0 + 50_000, 100)]), 360.0, "inside the clamp");
    // too slow: clamped at /4
    assert_eq!(work_after(r(), &even(4, 240_000, 100)), 25.0, "exactly at the slow clamp (12 min for 3 intervals)");
    assert_eq!(work_after(r(), &[(T0, 100), (T0 + 1, 100), (T0 + 2, 100), (T0 + 1_000_000_000, 100)]), 25.0, "a stall of 11 days");
    // minimum 16
    assert_eq!(work_after(r(), &even(4, MIN, 20)), 20.0);
    assert_eq!(work_after(r(), &even(4, 240_000, 20)), 16.0, "60*60000/720000 = 5, raised to 16");
    assert_eq!(work_after(r(), &even(4, MIN, 1)), 16.0, "even on target, never below 16");
}

#[test]
fn next_work_rounding_exact_values() {
    let r = || json!({ "timedHeight": 1, "initialWork": 7 });
    // rounding is floor(x + 0.5). 3 intervals of 40 s = 120 s: next = total * 60000 / 120000 = total / 2
    let at = |w: [i64; 3]| work_after(r(), &[(T0, 1), (T0 + 40_000, w[0]), (T0 + 80_000, w[1]), (T0 + 120_000, w[2])]);
    assert_eq!(at([100, 100, 101]), 151.0, "150.5 rounds up");
    assert_eq!(at([100, 100, 99]), 150.0, "149.5 rounds up");
    assert_eq!(at([100, 100, 100]), 150.0);
    // 3 intervals of 60 s: next = total / 3
    let on = |w: [i64; 3]| work_after(r(), &[(T0, 1), (T0 + MIN, w[0]), (T0 + 2 * MIN, w[1]), (T0 + 3 * MIN, w[2])]);
    assert_eq!(on([100, 100, 101]), 100.0, "100.33");
    assert_eq!(on([100, 101, 101]), 101.0, "100.67");
}

#[test]
fn next_work_default_initial_value_is_two_to_the_difficulty() {
    assert_eq!(work_after(json!({ "timedHeight": 1 }), &[]), 2.0, "difficulty 1");
    let z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1 }), 5));
    assert_eq!(z.next_work("0"), 32.0, "difficulty 5");
}

// ---------------------------------------------------------------- F056: window size and block time
#[test]
fn next_work_window_and_block_time() {
    // 25 blocks of work 100: 60 s apart, the last 5 intervals 30 s
    let mut blocks = even(20, MIN, 100);
    for i in 1..=5 { blocks.push((T0 + 19 * MIN + i * 30_000, 100)); }
    // window 5: only the 5 fast intervals count: 500 * 60000 / 150000 = 200
    assert_eq!(work_after(json!({ "timedHeight": 1, "window": 5 }), &blocks), 200.0);
    // default window 20: 5 fast + 15 on target = 1050 s: 2000 * 60000 / 1050000 = 114.29 -> 114
    assert_eq!(work_after(json!({ "timedHeight": 1 }), &blocks), 114.0);
    // a window longer than the chain uses what is there (10 blocks, n = 9)
    assert_eq!(work_after(json!({ "timedHeight": 1 }), &even(10, MIN, 100)), 100.0);
    // blockTime 30 s: blocks 60 s apart are twice too slow: 300 * 30000 / 180000 = 50
    assert_eq!(work_after(json!({ "timedHeight": 1, "blockTime": 30_000 }), &even(4, MIN, 100)), 50.0);
}

// ---------------------------------------------------------------- untimed blocks stop the window (first timed blocks use initialWork)
#[test]
fn next_work_window_stops_at_untimed_blocks() {
    let mut z = chain(json!({ "timedHeight": 4, "initialWork": 7 }));
    let mut p = z.root.clone();
    for _ in 1..=3 { p = synth(&mut z, &p, None, None); }
    for i in 0..3 { p = synth(&mut z, &p, Some(T0 + i * MIN), Some(100)); }
    assert_eq!(z.next_work(&p), 7.0, "three timed blocks after the untimed ones: still the first value");
    p = synth(&mut z, &p, Some(T0 + 3 * MIN), Some(100));
    assert_eq!(z.next_work(&p), 100.0, "the fourth timed block starts the formula");
}

// ---------------------------------------------------------------- F275: SHA-256 blocks do not count toward RandomX difficulty
#[test]
fn next_work_excludes_sha_blocks_after_randomx_height() {
    let rules = json!({ "timedHeight": 1, "randomxHeight": 10, "initialWork": 7, "randomxInitialWork": 1000 });
    let build = |rules: Value| {
        let mut z = chain(rules);
        let mut hs = vec![z.root.clone()];
        // heights 1..9: SHA-256 blocks with an enormous work value; heights 10..14: RandomX blocks of work 2000, all 60 s apart
        for h in 1..=14i64 {
            let w = if h < 10 { 1_000_000_000 } else { 2000 };
            let p = hs.last().unwrap().clone();
            hs.push(synth(&mut z, &p, Some(T0 + h * MIN), Some(w)));
        }
        (z, hs)
    };
    let (z, hs) = build(rules);
    assert_eq!(z.next_work(&hs[9]), 1000.0, "H = 10: randomxInitialWork");
    assert_eq!(z.next_work(&hs[12]), 1000.0, "H + 3: only 3 RandomX blocks in the window");
    assert_eq!(z.next_work(&hs[13]), 2000.0, "H + 4: 4 RandomX blocks, the formula on RandomX work only");
    assert_eq!(z.next_work(&hs[14]), 2000.0, "H + 5");
    // control: without the RandomX rule the same chain's window contains the SHA-256 work
    let (plain, hs) = build(json!({ "timedHeight": 1, "initialWork": 7 }));
    assert!(plain.next_work(&hs[13]) > 1e8);
}

// ---------------------------------------------------------------- timewarp: how far can timestamps lower the work?
// Model: one miner with a fixed hash rate (RATE hashes per ms) mines alone; a block of work w takes w / RATE ms of real time; the
// equilibrium work is RATE * 60000. Every timestamp obeys add_block's rules: later than the parent and at most FUTURE_TIGHT (3 min)
// ahead of the real clock. Strategies: honest (timestamp = clock), max-forward (always clock + 3 min), and lag/jump cycles
// (k blocks at parent + 1 ms, then m blocks at clock + 3 min), k in 0..=30, m in 1..=30, step 3. 2000 blocks each.
// Documented bound (measured with the same model): max-forward lowers the work once by about 15% (window 20 x 60 s = 1200 s seen as
// 1380 s) and it returns to the equilibrium; lag/jump cycles push single blocks down to about 35% of the equilibrium but cost more
// time than they save. No strategy raises the long-run block rate by more than ~0.2%. Unlike Bitcoin's timewarp (non-overlapping
// windows, timestamps only bounded by the median), a sliding window plus "later than the parent" plus "at most 3 min ahead" bounds the
// apparent elapsed time by the real elapsed time + 3 min, so the work cannot be driven down without bound.
const RATE: f64 = 10.0;
/// (lowest work / equilibrium, blocks per target time relative to honest, last work / equilibrium)
fn timewarp_run(strategy: &dyn Fn(usize, i64, i64) -> i64, blocks: usize) -> (f64, f64, f64) {
    let mut z = chain(json!({ "timedHeight": 1 }));
    let w_star = RATE * 60_000.0;
    let mut tip = z.root.clone();
    for i in 0..=20 { tip = synth(&mut z, &tip, Some(i * MIN), Some(w_star as i64)); }
    let mut now = (20 * MIN) as f64;
    let start = now;
    let mut lowest = f64::MAX;
    for k in 0..blocks {
        let w = z.next_work(&tip);
        lowest = lowest.min(w);
        now += w / RATE;
        let parent_time = z.blocks[&tip].time_().unwrap();
        let clock = now.floor() as i64;
        let t = strategy(k, parent_time, clock).min(clock + FUTURE_TIGHT).max(parent_time + 1);
        tip = synth(&mut z, &tip, Some(t), Some(w as i64));
    }
    let last = z.blocks[&tip].work().unwrap() as f64;
    (lowest / w_star, blocks as f64 * 60_000.0 / (now - start), last / w_star)
}
#[test]
fn timewarp_cannot_drive_work_down_without_bound() {
    let n = 2000;
    let (low, rate, last) = timewarp_run(&|_, _, clock| clock, n);
    eprintln!("honest: lowest {low:.4}, rate {rate:.4}, last {last:.4}");
    assert!(low >= 0.99 && (0.99..=1.01).contains(&rate), "honest miner stays at the equilibrium (lowest {low}, rate {rate})");

    let (low, rate, last) = timewarp_run(&|_, _, clock| clock + FUTURE_TIGHT, n);
    eprintln!("max-forward: lowest {low:.4}, rate {rate:.4}, last {last:.4}");
    assert!(low >= 0.80, "pushing every timestamp 3 min ahead lowers the work at most ~15% (lowest {low})");
    assert!(rate <= 1.01, "and gives no lasting speed-up (rate {rate})");
    assert!(last >= 0.95, "the work returns to the equilibrium (last {last})");

    let (mut worst_low, mut worst_rate) = ((f64::MAX, 0, 0), (0.0f64, 0, 0));
    for k in (0..=30).step_by(3) {
        for m in (1..=30).step_by(3) {
            let (low, rate, _) = timewarp_run(&move |i, parent, clock| if i % (k + m) < k { parent + 1 } else { clock + FUTURE_TIGHT }, n);
            if low < worst_low.0 { worst_low = (low, k, m); }
            if rate > worst_rate.0 { worst_rate = (rate, k, m); }
        }
    }
    eprintln!("lag/jump cycles: lowest work {:?}, highest rate {:?}", worst_low, worst_rate);
    assert!(worst_rate.0 <= 1.01, "no timestamp strategy mines faster than the target in the long run: {worst_rate:?}");
    assert!(worst_low.0 >= 0.25, "work never falls below a quarter of the equilibrium: {worst_low:?}");
}

// ---------------------------------------------------------------- KNOWN DEFECT of the unnamed old form only: fractional zorluk inflates chain work (untimed rule)
// Only on the first chain, which has no name: a named network needs timedHeight and strictBlockHeight 1 (`Config::check_params`), and with
// either of them the block is refused.
// Untimed blocks: add_block checks `zorluk >= difficulty` and `work_ok(hash, zorluk as i64)` (truncated), but credits the block with
// 2^zorluk work for fork choice. A block claiming zorluk 1.99 only needs 1 zero bit yet weighs 2^1.99 = 3.97 instead of 2. In general a
// miner claiming d + 0.99 gets ~2x the fork-choice weight for the same proof, so a minority with ~1/3 of the hash rate can outweigh an
// honest chain under the untimed rule. Only blocks below timedHeight are affected (from timedHeight on, untimed blocks are "rules"),
// and forks deeper than state_depth cannot be built, so on a chain well past timedHeight this is not reachable; on a fresh network
// (or any network without timedHeight) it is. Fix: require an integer zorluk (or credit 2^floor(zorluk)).
// This test asserts the DESIRED behaviour and fails under --ignored until fixed.
#[test]
#[ignore = "known defect of the unnamed old form: fractional zorluk is credited 2^zorluk work while the proof only shows floor(zorluk) zero bits"]
fn fractional_difficulty_should_not_inflate_chain_work() {
    let (honest, attacker) = (acct(1), acct(2));
    let mut z = chain(json!({}));
    let h1 = mine(&mut z, &honest, vec![], None);
    assert_eq!(z.work_at(&h1), 2.0);
    // a competing block at the same height with the same kind of proof (1 zero bit), claiming zorluk 1.99
    let mut b = block_on(&z, "0", &attacker.address, vec![], None);
    b["zorluk"] = json!(1.99);
    seal(&mut b, 1);
    let r = add(&mut z, &b);
    let credited = if r.is_ok() { Some(z.work_at(&hash(&b))) } else { None };
    assert!(r.is_err() || credited <= Some(2.0), "a 1-bit proof claiming zorluk 1.99 was accepted and credited {credited:?} work (expected rejection, or at most 2)");
    assert_eq!(z.tip, h1, "an equal-proof block at the same height displaced the first seen block (credited {credited:?})");
}

// ---------------------------------------------------------------- reorg: the heavier fork wins, even if shorter; double spend follows the winner
// Timed chain, window 4, initialWork 64. Prefix b1..b4 (60 s apart, work 64 each). From b4:
//   fork A: A5 (+60 s, work 64), A6 (+10,000 s, work 64), A7 (+60 s, work 16: the slow A6 lowers it /4)  -> 144 over the prefix
//   fork B: B5 (+1 ms, work 64), B6 (+1 ms, work 85: the fast B5 raises it)                               -> 149 over the prefix
// B is one block shorter but heavier and becomes the tip. A then grows A8 (work 16, total 160) and wins back.
fn timed_rules() -> Value { json!({ "timedHeight": 1, "initialWork": 64, "window": 4 }) }
fn timed_prefix(first_miner: &Account, miner: &Account) -> (Chain, String) {
    let mut z = chain(timed_rules());
    let mut p = z.root.clone();
    for k in 1..=4 { p = add_on(&mut z, &p, if k == 1 { first_miner } else { miner }, vec![], Some(T0 + k * MIN)); }
    (z, p)
}
#[test]
fn heavier_fork_wins_even_if_shorter_and_double_spend_follows_the_winner() {
    let (a, c, d, e, m) = (acct(1), acct(3), acct(4), acct(5), acct(9));
    let (mut z, p) = timed_prefix(&a, &m);
    assert!(z.path_(&p).iter().all(|h| z.blocks[h].work() == Some(64)));
    assert_eq!(z.work_at(&p), 256.0);
    let to_c = transfer_tx_(&a, &c.address, UNIT, MIN_FEE, 0, None);
    let to_d = transfer_tx_(&a, &d.address, UNIT, MIN_FEE, 0, None); // same sender, same sira: a double spend
    let side = transfer_tx_(&m, &e.address, UNIT, MIN_FEE, 0, None);

    let a5 = add_on(&mut z, &p, &m, vec![to_c.clone(), side.clone()], Some(T0 + 5 * MIN));
    let a6 = add_on(&mut z, &a5, &m, vec![], Some(T0 + 5 * MIN + 10_000_000));
    let a7 = add_on(&mut z, &a6, &m, vec![], Some(T0 + 6 * MIN + 10_000_000));
    assert_eq!([a5.clone(), a6.clone(), a7.clone()].map(|h| z.blocks[&h].work()), [Some(64), Some(64), Some(16)]);
    assert_eq!((z.tip.clone(), z.work_at(&a7)), (a7.clone(), 400.0));
    assert_eq!((bal(&z, &c), bal(&z, &e)), (UNIT, UNIT));

    let b5 = add_on(&mut z, &p, &m, vec![to_d.clone()], Some(T0 + 4 * MIN + 1));
    assert_eq!(z.tip, a7, "B5 alone is lighter");
    let b6 = add_on(&mut z, &b5, &m, vec![], Some(T0 + 4 * MIN + 2));
    assert_eq!([b5.clone(), b6.clone()].map(|h| z.blocks[&h].work()), [Some(64), Some(85)]);
    assert_eq!(z.work_at(&b6), 405.0);
    assert_eq!(z.tip, b6, "the heavier fork wins although it has fewer blocks");
    assert_eq!(z.height_at(&z.tip), 6);
    // balances follow the winner: A's payment to c is undone, the payment to d stands
    assert_eq!((bal(&z, &a), bal(&z, &c), bal(&z, &d), bal(&z, &e)), (4 * UNIT - MIN_FEE, 0, UNIT, 0));
    let sum: i64 = z.state().balance.values().sum();
    assert_eq!(z.state().supply, sum);
    // the abandoned fork's txs are back in the queue; the double spend cannot enter a block any more, the other tx can
    let in_queue = |z: &Chain, t: &Value| z.pending.iter().any(|x| x["imza"] == t["imza"]);
    assert!(in_queue(&z, &to_c) && in_queue(&z, &side) && !in_queue(&z, &to_d));
    let (cand, _) = z.candidate(&m.address, 200, 0);
    let picked: Vec<&Value> = cand["txler"].as_array().unwrap().iter().map(|t| &t["imza"]).collect();
    assert_eq!(picked, vec![&side["imza"]]);

    // fork A grows by one light block and wins back: everything follows again
    let a8 = add_on(&mut z, &a7, &m, vec![], Some(T0 + 7 * MIN + 10_000_000));
    assert_eq!(z.blocks[&a8].work(), Some(16));
    assert_eq!((z.tip.clone(), z.work_at(&a8)), (a8.clone(), 416.0));
    assert_eq!((bal(&z, &a), bal(&z, &c), bal(&z, &d), bal(&z, &e)), (4 * UNIT - MIN_FEE, UNIT, 0, UNIT));
    assert!(in_queue(&z, &to_d) && !in_queue(&z, &to_c) && !in_queue(&z, &side));
    assert_eq!(z.add_tx(&to_d), Some("seq"), "the double spend is dead on this fork too");
}

// ---------------------------------------------------------------- reorg: equal work keeps the first seen block (in either order)
#[test]
fn equal_work_keeps_first_seen() {
    let (x, y, m) = (acct(1), acct(2), acct(9));
    let (z, p) = timed_prefix(&m, &m);
    let bx = block_on(&z, &p, &x.address, vec![], Some(T0 + 5 * MIN));
    let by = block_on(&z, &p, &y.address, vec![], Some(T0 + 5 * MIN + 7));
    assert_eq!(bx["is"], by["is"], "same parent, same work");
    for (first, second) in [(&bx, &by), (&by, &bx)] {
        let (mut z, _) = timed_prefix(&m, &m);
        assert_eq!(z.add_block(first, i64::MAX), Ok(()));
        assert_eq!(z.add_block(second, i64::MAX), Ok(()));
        assert_eq!(z.tip, hash(first), "first seen stays the tip");
        assert_eq!(z.work_at(&hash(first)), z.work_at(&hash(second)));
        // one more block on the second one makes it heavier
        let next = block_on(&z, &hash(second), &m.address, vec![], Some(T0 + 6 * MIN));
        assert_eq!(z.add_block(&next, i64::MAX), Ok(()));
        assert_eq!(z.tip, hash(&next));
    }
}

// ---------------------------------------------------------------- F046/F071: reorgs deeper than state_depth are impossible
// Actual behaviour: after each block, states below (tip height - state_depth) are dropped (blocks are kept). A block whose parent has
// no state is "unknown-parent", so a fork from deeper than state_depth can never be built, however much work it would carry. Without
// finality this acts as an automatic checkpoint: two nodes that followed different forks for more than state_depth blocks (a long
// partition) never converge again without a restart / resync from scratch. That is a design choice (like Monero's / Bitcoin's
// checkpoints, but implicit and per node); reported, not marked as a defect.
#[test]
fn reorg_deeper_than_state_depth_is_impossible() {
    let (m, x) = (acct(9), acct(1));
    let mut z = chain(json!({ "stateDepth": 5 }));
    assert_eq!(z.config.state_depth, Some(5));
    let mut h = vec![z.root.clone()];
    for _ in 0..12 { h.push(mine(&mut z, &m, vec![], None)); }
    // states are kept for heights >= 12 - 5 = 7; the blocks themselves stay
    for y in 1..=12 {
        assert_eq!(z.states.contains_key(&h[y]), y >= 7, "state of height {y}");
        assert!(z.blocks.contains_key(&h[y]));
    }
    assert!(!z.states.contains_key(&z.root), "the root state is dropped too");
    // a fork from height 6: rejected, so it can never grow heavier
    let deep = block_on(&z, &h[6], &x.address, vec![], None);
    assert_eq!(add(&mut z, &deep), Err("unknown-parent"));
    let from_root = block_on(&z, "0", &x.address, vec![], None);
    assert_eq!(add(&mut z, &from_root), Err("unknown-parent"));
    // a fork from height 7 (exactly state_depth below the tip) can be built and wins once heavier: a reorg of depth 5
    let mut p = h[7].clone();
    for _ in 8..=13 { p = add_on(&mut z, &p, &x, vec![], None); }
    assert_eq!((z.tip.clone(), z.height_at(&z.tip)), (p.clone(), 13));
    assert_eq!(*z.state().balance.get(&x.address).unwrap(), 6 * 5 * UNIT);
    assert_eq!(*z.state().balance.get(&m.address).unwrap(), 7 * 5 * UNIT);
    // the old branch above the fork point is still stored, but its states below the new threshold (13 - 5 = 8) are gone
    assert!(!z.states.contains_key(&h[7]) && z.states.contains_key(&h[8]));

    // default state_depth 300
    let mut z = chain(json!({}));
    let mut h = vec![z.root.clone()];
    for _ in 0..305 { h.push(mine(&mut z, &m, vec![], None)); }
    assert!(!z.states.contains_key(&h[4]) && z.states.contains_key(&h[5]));
    let deep = block_on(&z, &h[4], &x.address, vec![], None);
    assert_eq!(add(&mut z, &deep), Err("unknown-parent"));
    let ok = block_on(&z, &h[5], &x.address, vec![], None);
    assert_eq!(add(&mut z, &ok), Ok(()));
    assert_eq!(z.tip, h[305]);
}

// ---------------------------------------------------------------- malformed blocks
#[test]
fn malformed_blocks_rejected() {
    let (a, p, node, m, other) = (acct(1), acct(2), acct(3), acct(9), acct(4));
    let mut z = chain(json!({ "probers": [p.address] }));
    mine(&mut z, &a, vec![], None);
    let probe = p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(node.address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(0))]);
    mine(&mut z, &a, vec![probe], None);
    let tip = z.tip.clone();
    let good = block_on(&z, &tip, &m.address, vec![], None);
    // the node now earns the message pool: two payees, the node first, the miner last
    let order: Vec<&String> = good["odeme"].as_object().unwrap().keys().collect();
    assert_eq!(order, vec![&node.address, &m.address]);
    assert_eq!(good["odeme"][&node.address], json!(100_000_000));

    // hash missing, wrong, upper case
    let mut no_hash = good.clone(); no_hash.as_object_mut().unwrap().remove("hash");
    assert_eq!(add(&mut z, &no_hash), Err("hash"));
    let mut flipped = good.clone();
    let mut hs = hash(&good); let last = if hs.ends_with('0') { "1" } else { "0" }; hs.pop(); hs.push_str(last);
    flipped["hash"] = json!(hs);
    assert_eq!(add(&mut z, &flipped), Err("hash"));
    let mut upper = good.clone(); upper["hash"] = json!(hash(&good).to_uppercase());
    assert_eq!(add(&mut z, &upper), Err("hash"));
    let mut num_hash = good.clone(); num_hash["hash"] = json!(5);
    assert_eq!(add(&mut z, &num_hash), Err("hash"));
    // parent missing, unknown, wrong type
    for o in [json!("ab"), json!(5), Value::Null, json!(hash(&good))] {
        let bad = edited(&good, DIFF, |b| { b.insert("onceki".into(), o.clone()); });
        assert_eq!(add(&mut z, &bad), Err("unknown-parent"), "onceki {o}");
    }
    let bad = edited(&good, DIFF, |b| { b.remove("onceki"); });
    assert_eq!(add(&mut z, &bad), Err("unknown-parent"));
    // payout list: missing, wrong type, empty, string or fractional amounts, an extra payee, a share moved to the miner,
    // the miner's share split, the node's share negative
    let total = 500_000_000i64;
    let bad_payouts = [
        None, Some(json!([])), Some(json!({})), Some(json!(total)),
        Some(json!({ node.address.clone(): "100000000", m.address.clone(): total - 100_000_000 })),
        Some(json!({ node.address.clone(): 100_000_000.5, m.address.clone(): total - 100_000_000 })),
        Some(json!({ node.address.clone(): 100_000_000, m.address.clone(): total - 100_000_000, other.address.clone(): 0 })),
        Some(json!({ m.address.clone(): total })),
        Some(json!({ node.address.clone(): 100_000_000, m.address.clone(): total - 100_000_001, other.address.clone(): 1 })),
        Some(json!({ node.address.clone(): -100_000_000, m.address.clone(): total + 100_000_000 })),
        Some(json!({ node.address.clone(): 100_000_000, m.address.clone(): total - 100_000_000 + 1 })),
    ];
    for d in bad_payouts {
        let bad = edited(&good, DIFF, |b| { match &d { Some(v) => { b.insert("odeme".into(), v.clone()); } None => { b.remove("odeme"); } } });
        assert_eq!(add(&mut z, &bad), Err("payouts"), "odeme {d:?}");
    }
    // a tx entry that is not an object
    for t in [json!(5), Value::Null, json!("tx"), json!([1])] {
        let bad = edited(&good, DIFF, |b| { b.insert("txler".into(), json!([t.clone()])); });
        assert_eq!(add(&mut z, &bad), Err("tx-sig"), "tx {t}");
    }
    assert_eq!(z.height_at(&z.tip), 2, "none of them was added");

    // payout ORDER is not a rule: the same payouts written in reverse order are valid (a different block id, same content)
    let reversed = edited(&good, DIFF, |b| {
        let o = b["odeme"].as_object().unwrap().clone();
        b.insert("odeme".into(), Value::Object(o.into_iter().rev().collect()));
    });
    assert_eq!(reversed["odeme"].as_object().unwrap().keys().next(), Some(&m.address));
    assert_ne!(hash(&reversed), hash(&good));
    assert_eq!(add(&mut z, &reversed), Ok(()));
    assert_eq!(add(&mut z, &good), Ok(()), "both encodings are valid siblings");
    assert_eq!(z.tip, hash(&reversed), "equal work: the first seen stays");
    assert_eq!(z.states[&hash(&reversed)].balance, z.states[&hash(&good)].balance);
}

// Documented (not consensus-breaking) acceptance of odd but harmless forms, so a change is noticed:
// - `txler` that is not an array counts as "no txs" (the hash preimage writes t: [] for it). NOTE: the JavaScript prototype would iterate
//   a string's characters / throw on an object; if any JS node still validates blocks this is a divergence (not verified here).
// - a block without `kazan` pays the miner's share to the literal account "undefined" (as JS would); nobody holds its key.
#[test]
fn odd_but_accepted_block_forms() {
    let m = acct(9);
    let mut z = chain(json!({}));
    let good = block_on(&z, "0", &m.address, vec![], None);
    let junk = edited(&good, DIFF, |b| { b.insert("txler".into(), json!({ "not": "an array" })); });
    assert_eq!(block_hash(&junk), block_hash(&good), "a non-array txler hashes like an empty list");
    assert_eq!(add(&mut z, &junk), Ok(()));

    let mut z = chain(json!({}));
    let no_miner = edited(&good, DIFF, |b| { b.remove("kazan"); b.insert("odeme".into(), json!({ "undefined": 500_000_000 })); });
    assert_eq!(add(&mut z, &no_miner), Ok(()));
    assert_eq!(z.state().balance["undefined"], 500_000_000);
}

// ---------------------------------------------------------------- KNOWN DEFECT of the unnamed old form only: fields outside the hash preimage (block malleability)
// Only on the first chain, which has no name: a named network needs strictBlockHeight 1 (`Config::check_params`), and the strict form
// refuses both blocks below ("format").
// The block hash covers y, o, k, n, z, the txs' signatures, d, s and i only. Any other top-level field, and the contents of a non-array
// `txler`, can be changed by anyone who relays the block without redoing its proof of work. add_block stores the block value as received
// and the node re-broadcasts it as received (node.rs block_arrived_inner), so one block id can stand for many different byte strings,
// and a relayer can attach up to the transport limit (256 KB per pushed block, 32 MB per sync response) of junk to every valid block.
// No state changes (balances and payouts are unaffected); impact: storage / bandwidth bloat and ambiguous block encodings.
// Fix: reject unknown top-level fields and a non-array `txler` (or store a canonical re-encoding).
#[test]
#[ignore = "known defect of the unnamed old form: fields outside the block hash preimage are accepted and stored under the original block id"]
fn fields_outside_the_hash_should_not_be_accepted() {
    let m = acct(9);
    let mut z = chain(json!({}));
    let good = block_on(&z, "0", &m.address, vec![], None);
    let mut padded = good.clone();
    padded["ek"] = json!("x".repeat(100_000));
    assert_eq!(block_hash(&padded), block_hash(&good), "the extra field is not covered by the block hash");
    let r = add(&mut z, &padded);
    let stored = r.is_ok() && z.block(&hash(&good)).unwrap().get("ek").is_some();
    assert!(!stored, "a relayer attached 100 KB to a valid block without redoing its proof of work and it was stored under the original id ({r:?})");

    let mut z = chain(json!({}));
    let mut junk = good.clone();
    junk["txler"] = json!({ "blob": "y".repeat(100_000) });
    let r = add(&mut z, &junk);
    assert!(r.is_err(), "a block whose txler is an object (not covered by the hash) was accepted ({r:?})");
}

// ---------------------------------------------------------------- hash * work < 2^256, exactly
#[test]
fn work_boundary_carries_through_all_limbs() {
    // 3 * 0x5555..55 = 2^256 - 1; one more makes 2^256 + 2, where only the carry from the lowest limb reaches 2^256
    let mut above = [0x55u8; 32];
    above[31] = 0x56;
    let mut half = [0u8; 32];
    half[0] = 0x80;
    let mut below_half = [0xffu8; 32];
    below_half[0] = 0x7f;
    for (hash, work, ok) in [([0x55; 32], 3, true), (above, 3, false), (below_half, 2, true), (half, 2, false), ([0xff; 32], 1, true), ([0xff; 32], 2, false), ([0; 32], i64::MAX, true), ([0; 32], -1, false)] {
        assert_eq!(work_enough_bytes(&hash, work), ok, "bytes {} * {}", hex::encode(hash), work);
        assert_eq!(work_enough(&hex::encode(hash), work), ok, "text {} * {}", hex::encode(hash), work);
    }
}

// ---------------------------------------------------------------- ancestry of a hash the chain does not know
#[test]
fn an_unknown_hash_is_an_ancestor_of_itself_only() {
    let mut z = chain(json!({}));
    let first = mine(&mut z, &acct(1), vec![], None);
    let tip = mine(&mut z, &acct(1), vec![], None);
    let (unknown, other) = ("a".repeat(64), "b".repeat(64));
    assert!(z.is_ancestor(&unknown, &unknown));
    assert!(!z.is_ancestor(&unknown, &tip) && !z.is_ancestor(&unknown, &other));
    assert!(z.is_ancestor(&first, &tip) && z.is_ancestor(&tip, &tip) && !z.is_ancestor(&tip, &first));
}

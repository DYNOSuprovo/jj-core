// Rule activation heights (TEST-PLAN.md section 3g): for every `*Height` key of rules.json, the old behaviour at H-1 and the new
// behaviour at exactly H. Tx rules are checked with apply_tx on a state whose height is set directly (add_block sets the state's
// height to the block's height before applying its txs, so this is the same code path); block rules use an in-memory chain.
// randomxHeight: the rule switch and the work schedule without hashing, and one nonce search with a few RandomX hashes (one 256 MB machine).
// RandomX mining across the boundary is covered by src/bin/rx-chain-test.rs and tests/e2e/mining-test.mjs.
// Run: cargo test --release --test rule_heights
use jj_core::chain::{apply_tx, block_hash, find_work, payouts_sorted, rx_blob, rx_enough, tx_fee, Chain, Config, Name, State, FUTURE_LIMIT, FUTURE_TIGHT, MIN_FEE, UNIT};
use jj_core::wallet::{account_from_seed, add_network, transfer_tx, transfer_tx_, Account};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------- helpers (each integration test file is its own crate)
const DIFF: i64 = 1;
const T0: i64 = 1_800_000_000_000;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn config(rules: Value) -> Config { Config::from_rules(&rules, DIFF) }
fn chain(rules: Value) -> Chain { Chain::new_(config(rules)) }
fn state_with(height: i64, funded: &[(&Account, i64)]) -> State {
    let mut d = State::empty();
    d.height = height;
    for (a, m) in funded { d.balance.insert(a.address.clone(), *m); d.supply += m; }
    d
}
/// Block on `parent`. `timed`: write the timed fields (zaman = `time`, is = next_work) or the old untimed form, regardless of the rules,
/// so a block of the wrong form can be built on purpose.
fn block_on(z: &Chain, parent: &str, miner: &str, timed: bool, time: i64) -> Value {
    let height = z.height_at(parent) + 1;
    let txs: Vec<Value> = vec![];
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
    let mut work = None;
    if timed {
        let i = z.next_work(parent) as i64;
        b.insert("zaman".into(), json!(time));
        b.insert("is".into(), json!(i));
        work = Some(i);
    }
    let mut b = Value::Object(b);
    find_work(&mut b, work, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}
fn add(z: &mut Chain, timed: bool, time: i64, now: i64) -> Result<(), &'static str> {
    let tip = z.tip.clone();
    let b = block_on(z, &tip, &acct(9).address, timed, time);
    z.add_block(&b, now)
}

// ---------------------------------------------------------------- feeHeight: fee floor and strict tx format
#[test]
fn fee_height_switches_fee_floor_and_strict_format() {
    let (a, b) = (acct(1), acct(2));
    let cfg = config(json!({ "feeHeight": 10 }));
    let zero_fee = transfer_tx_(&a, &b.address, UNIT, 0, 0, None);
    let extra = a.signed(vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(b.address)), ("miktar", json!(UNIT)), ("ucret", json!(MIN_FEE)), ("sira", json!(0)), ("not", json!("x"))]);
    for (h, fee_result, format_result) in [(9, None, None), (10, Some("fee"), Some("format"))] {
        assert_eq!(apply_tx(&mut state_with(h, &[(&a, 10 * UNIT)]), &zero_fee, &cfg), fee_result, "zero fee at height {h}");
        assert_eq!(apply_tx(&mut state_with(h, &[(&a, 10 * UNIT)]), &extra, &cfg), format_result, "extra field at height {h}");
    }
    assert_eq!(apply_tx(&mut state_with(10, &[(&a, 10 * UNIT)]), &transfer_tx_(&a, &b.address, UNIT, MIN_FEE, 0, None), &cfg), None);
}

// ---------------------------------------------------------------- transferHeight: name transfer (devir) exists only from H
#[test]
fn transfer_height_enables_name_transfer() {
    let (a, b) = (acct(1), acct(2));
    let cfg = config(json!({ "transferHeight": 10 }));
    let t = transfer_tx(&a, "alice", &b.address, MIN_FEE, 0, None);
    for (h, want) in [(9, Some("kind")), (10, None)] {
        let mut d = state_with(h, &[(&a, 10 * UNIT)]);
        d.names.insert("alice", Name { owner: a.address.clone(), expiry: 1000, reg: -1, prev_end: -1 });
        assert_eq!(apply_tx(&mut d, &t, &cfg), want, "devir at height {h}");
        assert_eq!(&d.names["alice"].owner, if want.is_none() { &b.address } else { &a.address });
    }
}

// ---------------------------------------------------------------- scoreHeight: starting score of a newly probed node (0.7 -> 0.5)
#[test]
fn score_height_changes_first_probe_score() {
    let (p, node) = (acct(1), acct(2));
    let cfg = config(json!({ "scoreHeight": 10, "probers": [p.address] }));
    let probe = p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(node.address)), ("is", json!("site")), ("basari", json!(true)), ("sira", json!(0))]);
    for (h, first) in [(9, 0.7f64), (10, 0.5f64)] {
        let mut d = state_with(h, &[]);
        assert_eq!(apply_tx(&mut d, &probe, &cfg), None);
        let score = jj_core::chain::scores(&d, &cfg, "site")[&node.address];
        assert!((score - (first * 0.9 + 0.1)).abs() < 1e-12, "height {h}: score {score}");
    }
    // consequence: before H one successful probe already crosses THRESHOLD (0.6): 0.73; from H it does not: 0.55
}

// ---------------------------------------------------------------- networkSigHeight: txs must carry the network name from H
#[test]
fn network_sig_height_requires_network_name() {
    let (a, b) = (acct(1), acct(2));
    let cfg = config(json!({ "network": "testnet-x", "networkSigHeight": 10 }));
    let bare = transfer_tx_(&a, &b.address, UNIT, MIN_FEE, 0, None);
    let named = transfer_tx_(&a, &b.address, UNIT, MIN_FEE, 0, Some("testnet-x"));
    let foreign = a.signed(add_network(vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(b.address)), ("miktar", json!(UNIT)), ("ucret", json!(MIN_FEE)), ("sira", json!(0))], Some("other")));
    for (h, bare_result) in [(9, None), (10, Some("network"))] {
        assert_eq!(apply_tx(&mut state_with(h, &[(&a, 10 * UNIT)]), &bare, &cfg), bare_result, "tx without network name at height {h}");
        assert_eq!(apply_tx(&mut state_with(h, &[(&a, 10 * UNIT)]), &named, &cfg), None, "named tx at height {h}");
        assert_eq!(apply_tx(&mut state_with(h, &[(&a, 10 * UNIT)]), &foreign, &cfg), Some("network"), "another network's tx at height {h}");
    }
}

// ---------------------------------------------------------------- timedHeight: block form switches from difficulty bits to time + work
#[test]
fn timed_height_switches_block_form() {
    let mut z = chain(json!({ "timedHeight": 3, "initialWork": 4 }));
    assert_eq!(add(&mut z, false, 0, T0), Ok(()));
    // height 2 = H-1: the timed form is not allowed yet, the old form is
    assert_eq!(add(&mut z, true, T0, T0), Err("rules"));
    assert_eq!(add(&mut z, false, 0, T0), Ok(()));
    // height 3 = H: the old form is rejected, the timed form accepted
    assert_eq!(add(&mut z, false, 0, T0), Err("rules"));
    assert_eq!(add(&mut z, true, T0, T0), Ok(()));
    assert_eq!(z.height_at(&z.tip), 3);
    assert_eq!(z.blocks[&z.tip].work(), Some(4), "first timed block uses initialWork");
}

// ---------------------------------------------------------------- timeHeight: future limit tightens from 2 h to 3 min
#[test]
fn time_height_tightens_future_limit() {
    let mut z = chain(json!({ "timedHeight": 1, "timeHeight": 6, "initialWork": 4 }));
    for n in 1..=4 { let t = T0 + n * 60_000; assert_eq!(add(&mut z, true, t, t), Ok(())); }
    // height 5 = H-1: up to now + FUTURE_LIMIT (2 h)
    let now5 = T0 + 5 * 60_000;
    assert_eq!(add(&mut z, true, now5 + FUTURE_LIMIT + 1, now5), Err("time-ahead"));
    assert_eq!(add(&mut z, true, now5 + FUTURE_LIMIT, now5), Ok(()));
    // height 6 = H: up to now + FUTURE_TIGHT (3 min) (futureLimit unset)
    let now6 = now5 + FUTURE_LIMIT;
    assert_eq!(add(&mut z, true, now6 + FUTURE_TIGHT + 1, now6), Err("time-ahead"));
    assert_eq!(add(&mut z, true, now6 + FUTURE_TIGHT, now6), Ok(()));
    assert_eq!(z.height_at(&z.tip), 6);
}

// ---------------------------------------------------------------- randomxHeight: rule switch and work schedule only (no RandomX hashing)
#[test]
fn randomx_height_switches_rule_and_initial_work() {
    let mut z = chain(json!({ "timedHeight": 1, "randomxHeight": 2, "initialWork": 4, "randomxInitialWork": 777 }));
    assert!(!z.rx_on(1) && z.rx_on(2));
    assert_eq!(z.next_work("0"), 4.0, "block 1 (H-1): SHA-256 work schedule");
    assert_eq!(add(&mut z, true, T0, T0), Ok(()), "block 1 mined with SHA-256");
    let tip = z.tip.clone();
    assert_eq!(z.next_work(&tip), 777.0, "block 2 (H): RandomX starts at randomxInitialWork");
    // RandomX needs the timed rule: without timedHeight the RandomX height has no effect
    let untimed = chain(json!({ "randomxHeight": 2 }));
    assert!(!untimed.rx_on(2));
}

// ---------------------------------------------------------------- RandomX nonce search: the first good nonce, the number of tries, the probe limit
#[test]
fn randomx_search_returns_the_first_good_nonce_and_its_try_count() {
    const WORK: i64 = 8;
    let z = chain(json!({ "timedHeight": 1, "randomxHeight": 1, "randomxInitialWork": WORK }));
    let b = block_on(&z, "0", &acct(1).address, true, T0);
    let key = z.rx_key("0", 1).expect("the fixed first key");
    let good = |n: u32, work: i64| rx_enough(&z.rx_value(&key, &rx_blob(&b, z.config.randomx_version == 2, n), z.config.randomx_version == 2), work);
    // a start nonce whose own hash is not enough, and the distance to the first one that is
    let start = (0u32..).find(|n| !good(*n, WORK)).unwrap();
    let distance = (0u64..).find(|i| good(start + *i as u32, WORK)).unwrap();
    assert!(distance >= 1);
    let mut short = b.clone();
    assert_eq!(z.rx_find(&mut short, WORK, start, distance), None, "one try too few");
    assert_eq!(short, b, "nothing is written without a result");
    let mut found = b.clone();
    assert_eq!(z.rx_find(&mut found, WORK, start, distance + 1), Some(distance + 1), "the number of tries");
    assert_eq!(found["nonce"], json!(start as u64 + distance));
    assert_eq!(found["hash"], json!(block_hash(&found)));
    let mut first = b.clone();
    assert_eq!(z.rx_find(&mut first, 1, start, 1), Some(1), "work 1: every hash is enough, one try");
    assert_eq!(first["nonce"], json!(start));
    z.rx_release();
}

// ---------------------------------------------------------------- a height of 0 means "never", as in the JavaScript prototype
#[test]
fn zero_height_means_unset() {
    let (a, b) = (acct(1), acct(2));
    let cfg = config(json!({ "feeHeight": 0, "transferHeight": 0, "timedHeight": 0, "networkSigHeight": 0, "scoreHeight": 0, "timeHeight": 0, "randomxHeight": 0 }));
    assert_eq!((cfg.fee_height, cfg.transfer_height, cfg.timed_height, cfg.network_sig_height, cfg.score_height, cfg.time_height, cfg.randomx_height), (None, None, None, None, None, None, None));
    assert_eq!(apply_tx(&mut state_with(1_000_000, &[(&a, 10 * UNIT)]), &transfer_tx_(&a, &b.address, UNIT, 0, 0, None), &cfg), None);
}

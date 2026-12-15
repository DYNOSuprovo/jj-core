// Transaction and block-level money rules, Bitcoin-style (TEST-PLAN.md section 2 "Bitcoin", table T).
// Chains are built in memory with a tiny SHA-256 difficulty (no RandomX), so the whole file runs in well under a second.
// Run: cargo test --release --test tx_rules            known defects: cargo test --release --test tx_rules -- --ignored
use jj_core::chain::{apply_tx, compute_payouts, find_work, payouts_sorted, reward, tx_fee, Chain, Config, State, HALVING, MIN_FEE, QUEUE, TX_SIZE, UNIT};
use jj_core::wallet::{account_from_seed, name_tx, transfer_tx, transfer_tx_, Account};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

// ---------------------------------------------------------------- helpers (each integration test file is its own crate)
const DIFF: i64 = 1;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn chain(rules: Value) -> Chain { Chain::new_(Config::from_rules(&rules, DIFF)) }
/// a tx signed by `a` with exactly these fields, in this order
fn signed(a: &Account, fields: Vec<(&str, Value)>) -> Value { a.signed(fields) }
fn para(a: &Account, to: &str, amount: Value, fee: Value, seq: i64) -> Value {
    signed(a, vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(to)), ("miktar", amount), ("ucret", fee), ("sira", json!(seq))])
}
/// Builds a block on `parent` holding exactly `txs` (in this order, valid or not) with the correct payout list, and finds its proof of work.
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
    seal(z, &mut b);
    b
}
/// (re)computes the proof of work after the block was edited
fn seal(z: &Chain, b: &mut Value) {
    b.as_object_mut().unwrap().remove("hash");
    find_work(b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
}
fn mine(z: &mut Chain, miner: &str, txs: Vec<Value>) -> String {
    let tip = z.tip.clone();
    let b = block_on(z, &tip, miner, txs);
    z.add_block(&b, i64::MAX).expect("block must be accepted");
    b["hash"].as_str().unwrap().to_string()
}
fn bal(z: &Chain, a: &Account) -> i64 { *z.state().balance.get(&a.address).unwrap_or(&0) }
fn state_with(height: i64, funded: &[(&Account, i64)]) -> State {
    let mut d = State::empty();
    d.height = height;
    for (a, m) in funded { d.balance.insert(a.address.clone(), *m); d.supply += m; }
    d
}
const SAFE: i64 = 9_007_199_254_740_991; // 2^53 - 1, Number.MAX_SAFE_INTEGER

// ---------------------------------------------------------------- 1. sequence numbers: replay and gaps
#[test]
fn seq_replay_and_gap_rejected() {
    let (a, b) = (acct(1), acct(2));
    let mut z = chain(json!({}));
    mine(&mut z, &a.address, vec![]);
    let t0 = transfer_tx_(&a, &b.address, UNIT, 0, 0, None);
    assert_eq!(z.add_tx(&t0), None);
    assert_eq!(z.add_tx(&t0), Some("seq"), "the same tx twice in the queue");
    mine(&mut z, &b.address, vec![t0.clone()]);
    assert_eq!(bal(&z, &a), 4 * UNIT);

    // replay of an already mined tx in a later block
    let tip = z.tip.clone();
    assert_eq!(z.add_block(&block_on(&z, &tip, &b.address, vec![t0.clone()]), i64::MAX), Err("tx-seq"));
    // gap: expected sira 1, sent 2
    let gap = transfer_tx_(&a, &b.address, UNIT, 0, 2, None);
    assert_eq!(z.add_tx(&gap), Some("seq"));
    assert_eq!(z.add_block(&block_on(&z, &tip, &b.address, vec![gap]), i64::MAX), Err("tx-seq"));
    // the same tx twice inside one block
    let t1 = transfer_tx_(&a, &b.address, UNIT, 0, 1, None);
    assert_eq!(z.add_block(&block_on(&z, &tip, &b.address, vec![t1.clone(), t1.clone()]), i64::MAX), Err("tx-seq"));
    // a non-integer or text sequence number does not match; the queue refuses a number that is no plain integer before that (number_forms.rs)
    for (s, why) in [(json!("1"), "seq"), (json!(1.5), "format"), (json!(-1), "seq"), (Value::Null, "seq")] {
        let odd = signed(&a, vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(b.address)), ("miktar", json!(UNIT)), ("ucret", json!(0)), ("sira", s.clone())]);
        assert_eq!(z.add_tx(&odd), Some(why), "sira {s}");
        assert_eq!(z.add_block(&block_on(&z, &tip, &b.address, vec![odd]), i64::MAX), Err("tx-seq"), "sira {s}");
    }
    // the next correct number is still accepted, and the balance moved exactly once per mined tx
    assert_eq!(z.add_tx(&t1), None);
    mine(&mut z, &b.address, vec![t1]);
    assert_eq!(bal(&z, &a), 3 * UNIT);
    assert_eq!(z.state().seq[&a.address], 2);
}

// ---------------------------------------------------------------- 2. amount format: zero, negative, fraction, beyond 2^53, wrong type
#[test]
fn malformed_amounts_and_fees_rejected() {
    let (a, b) = (acct(1), acct(2));
    for rules in [json!({}), json!({ "feeHeight": 1 })] {
        let config = Config::from_rules(&rules, DIFF);
        let bad_amounts = [json!(0), json!(-1), json!(-UNIT), json!(1.5), json!(0.1), json!(9_007_199_254_740_992u64), json!(9_007_199_254_740_993u64),
            json!(u64::MAX), json!(i64::MIN), json!(1e300), json!("100000000"), Value::Null, json!(true), json!([1]), json!({ "m": 1 })];
        for m in bad_amounts.iter() {
            let mut d = state_with(1, &[(&a, 100 * UNIT)]);
            let before = (d.balance.clone(), d.seq.clone());
            assert_eq!(apply_tx(&mut d, &para(&a, &b.address, m.clone(), json!(MIN_FEE), 0), &config), Some("amount"), "miktar {m} rules {rules}");
            assert_eq!((d.balance, d.seq), before, "a rejected tx must not change the state");
        }
        for u in [json!(-1), json!(0.5), json!(9_007_199_254_740_992u64), json!("100000"), Value::Null] {
            let mut d = state_with(1, &[(&a, 100 * UNIT)]);
            assert_eq!(apply_tx(&mut d, &para(&a, &b.address, json!(UNIT), u.clone(), 0), &config), Some("amount"), "ucret {u}");
        }
        // missing amount
        let mut d = state_with(1, &[(&a, 100 * UNIT)]);
        let no_amount = signed(&a, vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(b.address)), ("ucret", json!(MIN_FEE)), ("sira", json!(0))]);
        assert_eq!(apply_tx(&mut d, &no_amount, &config), Some("amount"));
        // the boundary is exactly 2^53 - 1: that value is a well-formed amount (it then fails on balance, not on format)
        assert_eq!(apply_tx(&mut d, &para(&a, &b.address, json!(SAFE), json!(MIN_FEE), 0), &config), Some("balance"));
        // an integer written as 100000000.0 is still the integer 100000000 (signature covers the written text)
        assert_eq!(apply_tx(&mut d, &para(&a, &b.address, json!(UNIT as f64), json!(MIN_FEE), 0), &config), None);
        assert_eq!(d.balance[&b.address], UNIT);
    }
}

// ---------------------------------------------------------------- 3. amount + fee overflow cannot mint
#[test]
fn amount_plus_fee_overflow_cannot_mint() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "feeHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    let supply = z.state().supply;
    // both at the largest accepted value: the sum (2^54 - 2) still fits in i64, so it cannot wrap to a small number
    assert!((SAFE as i128) * 2 < i64::MAX as i128);
    let huge = para(&a, &b.address, json!(SAFE), json!(SAFE), 0);
    assert_eq!(z.add_tx(&huge), Some("balance"));
    let tip = z.tip.clone();
    // a block carrying it is rejected (its fee would also be paid to the miner)
    assert_eq!(z.add_block(&block_on(&z, &tip, &m.address, vec![huge]), i64::MAX), Err("tx-balance"));
    // values just beyond the safe range are not numbers for the chain at all
    let wrap = para(&a, &b.address, json!(i64::MAX), json!(2), 0);
    assert_eq!(z.add_tx(&wrap), Some("format"));
    assert_eq!(z.add_block(&block_on(&z, &tip, &m.address, vec![wrap]), i64::MAX), Err("tx-amount"));
    let wrap2 = para(&a, &b.address, json!(5 * UNIT - MIN_FEE + 1), json!(MIN_FEE), 0);
    assert_eq!(z.add_tx(&wrap2), Some("balance"), "one unit above the balance");
    assert_eq!((z.state().supply, bal(&z, &a), bal(&z, &b)), (supply, 5 * UNIT, 0));
}

// ---------------------------------------------------------------- 4. fee floor around feeHeight
#[test]
fn fee_floor_before_and_after_fee_height() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "feeHeight": 3 }));
    mine(&mut z, &a.address, vec![]);
    // queue for height 2 (< feeHeight): a zero fee is fine
    let free = transfer_tx_(&a, &b.address, UNIT, 0, 0, None);
    assert_eq!(z.add_tx(&free), None);
    mine(&mut z, &m.address, vec![free]);
    // height 3 (= feeHeight): minFee - 1 rejected, minFee exactly accepted
    let low = transfer_tx_(&a, &b.address, UNIT, MIN_FEE - 1, 1, None);
    assert_eq!(z.add_tx(&low), Some("fee"));
    let tip = z.tip.clone();
    assert_eq!(z.add_block(&block_on(&z, &tip, &m.address, vec![low]), i64::MAX), Err("tx-fee"));
    let exact = transfer_tx_(&a, &b.address, UNIT, MIN_FEE, 1, None);
    assert_eq!(z.add_tx(&exact), None);
    let m_before = bal(&z, &m);
    mine(&mut z, &m.address, vec![exact]);
    assert_eq!(bal(&z, &m) - m_before, 5 * UNIT + MIN_FEE, "the fee goes to the block's miner");

    // a custom minFee in the rules replaces the default
    let mut z = chain(json!({ "feeHeight": 1, "minFee": 250_000 }));
    mine(&mut z, &a.address, vec![]);
    assert_eq!(z.add_tx(&transfer_tx_(&a, &b.address, UNIT, 249_999, 0, None)), Some("fee"));
    assert_eq!(z.add_tx(&transfer_tx_(&a, &b.address, UNIT, MIN_FEE, 0, None)), Some("fee"), "the default floor no longer applies");
    assert_eq!(z.add_tx(&transfer_tx_(&a, &b.address, UNIT, 250_000, 0, None)), None);
}

// ---------------------------------------------------------------- 5. balance never goes negative
#[test]
fn balance_cannot_go_negative() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "feeHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    let tip = z.tip.clone();
    // two txs that are each affordable but together overspend: the block is rejected
    let t0 = transfer_tx_(&a, &b.address, 3 * UNIT, MIN_FEE, 0, None);
    let t1 = transfer_tx_(&a, &b.address, 2 * UNIT, MIN_FEE, 1, None);
    assert_eq!(z.add_block(&block_on(&z, &tip, &m.address, vec![t0.clone(), t1.clone()]), i64::MAX), Err("tx-balance"));
    // the queue accepts the first and refuses the second
    assert_eq!(z.add_tx(&t0), None);
    assert_eq!(z.add_tx(&t1), Some("balance"));
    // spending everything down to exactly zero is fine
    let rest = transfer_tx_(&a, &b.address, 2 * UNIT - 2 * MIN_FEE, MIN_FEE, 1, None);
    assert_eq!(z.add_tx(&rest), None);
    mine(&mut z, &m.address, vec![t0, rest]);
    assert_eq!(bal(&z, &a), 0);
    let one = transfer_tx_(&a, &b.address, 1, MIN_FEE, 2, None);
    assert_eq!(z.add_tx(&one), Some("balance"));
    assert!(z.state().balance.values().all(|&x| x >= 0));
}

// ---------------------------------------------------------------- 6. supply invariant across transfers, name burns, name transfers and rewards
#[test]
fn supply_equals_balances_and_minted_minus_burned() {
    let (a, b, c) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "feeHeight": 1, "transferHeight": 1 }));
    let mut burned = 0i64;
    let check = |z: &Chain, burned: i64| {
        let d = z.state();
        let sum: i64 = d.balance.values().sum();
        let minted: i64 = (1..=d.height).map(|h| reward(h) as i64).sum();
        assert_eq!(d.supply, sum, "supply = sum of balances at height {}", d.height);
        assert_eq!(d.supply + burned, minted, "supply + burned = minted rewards at height {}", d.height);
        assert!(d.balance.values().all(|&x| x >= 0));
    };
    mine(&mut z, &a.address, vec![]);
    check(&z, burned);
    mine(&mut z, &b.address, vec![transfer_tx_(&a, &c.address, UNIT, MIN_FEE, 0, None)]);
    check(&z, burned);
    mine(&mut z, &c.address, vec![name_tx(&a, "alpha", 1, None), transfer_tx_(&b, &a.address, 2 * UNIT, 2 * MIN_FEE, 0, None)]);
    burned += UNIT; // 5 letters: 1 JJ
    check(&z, burned);
    mine(&mut z, &a.address, vec![transfer_tx(&a, "alpha", &c.address, MIN_FEE, 2, None), name_tx(&c, "abcd", 0, None)]);
    burned += 5 * UNIT; // 4 letters: 5 JJ
    check(&z, burned);
    mine(&mut z, &b.address, vec![]);
    check(&z, burned);
    assert_eq!(z.state().names["alpha"].owner, c.address);
    assert_eq!(z.state().names["abcd"].owner, c.address);
}

// ---------------------------------------------------------------- 7. block reward and halving
#[test]
fn block_reward_and_halving_formula() {
    let u = UNIT as f64;
    let cases: [(i64, f64); 11] = [(1, 5.0), (HALVING - 1, 5.0), (HALVING, 2.5), (2 * HALVING - 1, 2.5), (2 * HALVING, 1.25), (3 * HALVING - 1, 1.25), (3 * HALVING, 0.625),
        (4 * HALVING - 1, 0.625), (4 * HALVING, 0.5), (40 * HALVING, 0.5), (i64::MAX, 0.5)];
    for (h, jj) in cases { assert_eq!(reward(h), jj * u, "reward at height {h}"); }
    assert_eq!(QUEUE, 0.5 * u, "tail emission after the 4th halving");
    // the reward never increases with height and every value is a whole number of units
    let mut last = f64::INFINITY;
    for h in [1, HALVING - 1, HALVING, 2 * HALVING, 3 * HALVING, 4 * HALVING, 5 * HALVING] { let r = reward(h); assert!(r <= last && r.fract() == 0.0); last = r; }
    // NOTE (design, not a defect): there is no hard supply cap; after height 4*HALVING the chain mints 0.5 JJ per block forever.
    // Supply at the end of the 4th era (height 0 is never mined): (HALVING-1)*5 + HALVING*(2.5+1.25+0.625) JJ
    let era4 = (HALVING - 1) * 5 * UNIT + HALVING * (250_000_000 + 125_000_000 + 62_500_000);
    assert_eq!(era4, 19_709_995 * UNIT);

    // the payout list of a block at a halving boundary (computed, not mined): reward + fees, all to the miner when no member qualifies
    let miner = acct(9).address;
    let mut want = BTreeMap::new(); want.insert(miner.clone(), 250_000_000 + 7);
    assert_eq!(compute_payouts(&State::empty(), &Config::default(), HALVING, &miner, 7), want);

    // a real block must claim exactly the reward: one unit more, an extra payee or an empty list are rejected
    let (a, b) = (acct(1), acct(2));
    let mut z = chain(json!({}));
    let good = block_on(&z, "0", &a.address, vec![]);
    let mut over = good.clone(); over["odeme"][&a.address] = json!(5 * UNIT + 1); seal(&z, &mut over);
    assert_eq!(z.add_block(&over, i64::MAX), Err("payouts"));
    let mut extra = good.clone(); extra["odeme"][&b.address] = json!(0); seal(&z, &mut extra);
    assert_eq!(z.add_block(&extra, i64::MAX), Err("payouts"));
    let mut none = good.clone(); none["odeme"] = json!({}); seal(&z, &mut none);
    assert_eq!(z.add_block(&none, i64::MAX), Err("payouts"));
    assert_eq!(z.add_block(&good, i64::MAX), Ok(()));
    assert_eq!(bal(&z, &a), 5 * UNIT);
}

// ---------------------------------------------------------------- 8. strict tx format with the fee rule on
#[test]
fn strict_format_extra_field_order_and_size() {
    let (a, b) = (acct(1), acct(2));
    let strict = Config::from_rules(&json!({ "feeHeight": 1 }), DIFF);
    let loose = Config::from_rules(&json!({}), DIFF);
    let fresh = || state_with(1, &[(&a, 100 * UNIT)]);
    let base = || vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(b.address)), ("miktar", json!(UNIT)), ("ucret", json!(MIN_FEE)), ("sira", json!(0))];

    // extra field: format error with the fee rule on, accepted on the old (loose) rule
    let mut f = base(); f.push(("not", json!("x")));
    let extra = signed(&a, f);
    assert_eq!(apply_tx(&mut fresh(), &extra, &strict), Some("format"));
    assert_eq!(apply_tx(&mut fresh(), &extra, &loose), None);
    // unknown kind
    assert_eq!(apply_tx(&mut fresh(), &signed(&a, vec![("tur", json!("hediye")), ("gon", json!(a.address)), ("sira", json!(0))]), &strict), Some("kind"));

    // field order: a third party cannot reorder a signed tx (the signature covers the written order)
    let t = signed(&a, base());
    let o = t.as_object().unwrap();
    let mut reordered = Map::new();
    for k in ["sira", "ucret", "miktar", "al", "gon", "tur", "imza"] { reordered.insert(k.into(), o[k].clone()); }
    assert_eq!(apply_tx(&mut fresh(), &Value::Object(reordered), &strict), Some("sig"));
    // ...but the signer may choose any order: the field order is NOT a consensus rule (the JS reference does not check it either).
    // Harmless for replay (one sira = one tx) but gives the signer several encodings of one logical tx; see the report.
    let mut f = base(); f.reverse();
    assert_eq!(apply_tx(&mut fresh(), &signed(&a, f), &strict), None);

    // size: exactly TX_SIZE UTF-16 units passes the format check, one more is rejected (padding the recipient field)
    let sized = |k: usize| { let mut f = base(); f[2] = ("al", json!("x".repeat(k))); signed(&a, f) };
    let len = |t: &Value| t.to_string().encode_utf16().count();
    let k = TX_SIZE - len(&sized(0));
    assert_eq!(len(&sized(k)), TX_SIZE);
    assert_eq!(apply_tx(&mut fresh(), &sized(k), &strict), Some("recipient"), "700 units: passes format, fails on the bad recipient");
    assert_eq!(apply_tx(&mut fresh(), &sized(k + 1), &strict), Some("format"), "701 units");
    // an oversize name tx is a format error before the name check
    assert_eq!(apply_tx(&mut fresh(), &name_tx(&a, &"a".repeat(700), 0, None), &strict), Some("format"));
    // no signature at all
    let mut unsigned = t.clone(); unsigned.as_object_mut().unwrap().remove("imza");
    assert_eq!(apply_tx(&mut fresh(), &unsigned, &strict), Some("sig"));
}

// ---------------------------------------------------------------- 9. one invalid tx rejects the whole block
#[test]
fn block_with_one_invalid_tx_is_rejected_whole() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "feeHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    let (tip, height) = (z.tip.clone(), z.height_at(&z.tip));
    let good = transfer_tx_(&a, &b.address, UNIT, MIN_FEE, 0, None);
    let mut forged = transfer_tx_(&a, &b.address, UNIT, MIN_FEE, 1, None);
    forged["miktar"] = json!(4 * UNIT); // changed after signing
    for txs in [vec![good.clone(), forged.clone()], vec![forged.clone(), good.clone()]] {
        assert_eq!(z.add_block(&block_on(&z, &tip, &m.address, txs), i64::MAX), Err("tx-sig"));
        assert_eq!((z.tip.clone(), z.height_at(&z.tip)), (tip.clone(), height), "tip unchanged");
        assert_eq!((bal(&z, &a), bal(&z, &b)), (5 * UNIT, 0), "the valid tx of the rejected block left no trace");
        assert_eq!(z.blocks.len(), 1);
    }
    mine(&mut z, &m.address, vec![good]);
    assert_eq!(bal(&z, &b), UNIT);
}

// ---------------------------------------------------------------- honest miner cap (policy only, not consensus)
#[test]
fn honest_candidate_takes_at_most_limit_txs() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "feeHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    for s in 0..250 { assert_eq!(z.add_tx(&transfer_tx_(&a, &b.address, 1, MIN_FEE, s, None)), None); }
    let (cand, _) = z.candidate(&m.address, 200, 0);
    assert_eq!(cand["txler"].as_array().unwrap().len(), 200, "node.rs builds candidates with limit 200");
}

// ---------------------------------------------------------------- block limits (TEST-PLAN 0, #3; issue #3)
// Threat: a miner (or a peer relaying a mined block) makes every node verify an arbitrarily large block (Bitcoin block
// weight, Monero block weight). From `blockLimitHeight` on a block holds at most 1000 txs and 1 MB of encoded JSON.
// Without the rule the behaviour is unchanged (the running chain keeps verifying exactly as before).
fn funded_transfers(z: &mut Chain, n: usize) -> (Account, Vec<Value>) {
    let (a, b) = (acct(1), acct(2));
    mine(z, &a.address, vec![]);
    let txs: Vec<Value> = (0..n as i64).map(|s| transfer_tx_(&a, &b.address, 1, MIN_FEE, s, None)).collect();
    (a, txs)
}

#[test]
fn oversized_block_is_rejected_from_block_limit_height() {
    let m = acct(3);
    let mut z = chain(json!({ "feeHeight": 1, "blockLimitHeight": 1 }));
    let (_, txs) = funded_transfers(&mut z, 3000);
    let tip = z.tip.clone();
    let big = block_on(&z, &tip, &m.address, txs);
    assert_eq!(z.add_block(&big, i64::MAX), Err("too-large"), "a block with 3000 txs must be rejected once the block limit is active");
    assert_eq!(z.tip, tip, "the tip does not move");
}

#[test]
fn block_limit_boundaries_1000_txs() {
    let m = acct(3);
    let mut z = chain(json!({ "feeHeight": 1, "blockLimitHeight": 1 }));
    let (_, txs) = funded_transfers(&mut z, 1001);
    let tip = z.tip.clone();
    let over = block_on(&z, &tip, &m.address, txs.clone());
    assert_eq!(z.add_block(&over, i64::MAX), Err("too-large"), "1001 txs is one too many");
    let exact = block_on(&z, &tip, &m.address, txs[..1000].to_vec());
    assert!(exact.to_string().len() <= jj_core::chain::BLOCK_BYTES);
    assert_eq!(z.add_block(&exact, i64::MAX), Ok(()), "exactly 1000 txs is allowed");
}

#[test]
fn block_limit_boundaries_1_mb() {
    // before the fee rule a tx has no size limit: one tx with a large extra field makes the block itself too large
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "blockLimitHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    let big_tx = |pad: usize| {
        let mut t = transfer_tx_(&a, &b.address, 1, 0, 0, None);
        t.as_object_mut().unwrap().remove("imza");
        t["not"] = json!("x".repeat(pad));
        let sig = a.sign_(t.to_string().as_bytes());
        t["imza"] = json!(sig);
        t
    };
    let tip = z.tip.clone();
    let over = block_on(&z, &tip, &m.address, vec![big_tx(jj_core::chain::BLOCK_BYTES)]);
    assert!(over.to_string().len() > jj_core::chain::BLOCK_BYTES);
    assert_eq!(z.add_block(&over, i64::MAX), Err("too-large"), "a block over 1 MB is rejected");
    let under = block_on(&z, &tip, &m.address, vec![big_tx(jj_core::chain::BLOCK_BYTES / 2)]);
    assert_eq!(z.add_block(&under, i64::MAX), Ok(()), "a block under 1 MB with a large (pre-fee-rule) tx is still accepted");
}

#[test]
fn without_block_limit_height_large_blocks_are_accepted_as_before() {
    let m = acct(3);
    let mut z = chain(json!({ "feeHeight": 1 }));
    let (_, txs) = funded_transfers(&mut z, 3000);
    let tip = z.tip.clone();
    let big = block_on(&z, &tip, &m.address, txs);
    assert_eq!(z.add_block(&big, i64::MAX), Ok(()), "no rule, no limit: blocks of the running chain verify exactly as before");
}

#[test]
fn block_limit_starts_exactly_at_its_height() {
    let m = acct(3);
    let mut z = chain(json!({ "feeHeight": 1, "blockLimitHeight": 3 }));
    let (_, txs) = funded_transfers(&mut z, 2002);       // block 1 mined by funded_transfers
    let tip = z.tip.clone();
    let at2 = block_on(&z, &tip, &m.address, txs[..1001].to_vec());
    assert_eq!(z.add_block(&at2, i64::MAX), Ok(()), "height 2 is below blockLimitHeight 3: 1001 txs still allowed");
    let tip = z.tip.clone();
    let at3 = block_on(&z, &tip, &m.address, txs[1001..2002].to_vec());
    assert_eq!(z.add_block(&at3, i64::MAX), Err("too-large"), "from height 3 on the limit applies");
}

// Raising the fee of a waiting transaction (`Chain::admit_tx`, PROTOCOL.md "Raising the fee of a waiting transaction"). Node policy, not consensus.
// The cases follow the known troubles of Bitcoin's replace-by-fee: redirected payments, tiny raises, followers thrown out, pinning, cost.
// Run: cargo test --release --test replace_tx
use jj_core::chain::{find_work, payouts_sorted, replacement_fee, tx_fee, Chain, Config, MIN_FEE, TX_SIZE, UNIT};
use jj_core::wallet::{account_from_seed, name_tx, transfer_tx_, Account};
use serde_json::{json, Map, Value};

const PER_SENDER: usize = 100;
const BIG: usize = 5000;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn chain() -> Chain { Chain::new_(Config::from_rules(&json!({ "feeHeight": 1 }), 1)) }
fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let height = z.height_at(parent) + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": txs, "odeme": payouts, "nonce": 0 });
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}
fn mine(z: &mut Chain, miner: &str, txs: Vec<Value>) {
    let tip = z.tip.clone();
    let b = block_on(z, &tip, miner, txs);
    z.add_block(&b, i64::MAX).expect("block must be accepted");
}
fn pay_to(a: &Account, to: &Account, amount: i64, fee: i64, seq: i64) -> Value { transfer_tx_(a, &to.address, amount, fee, seq, None) }
fn pay(a: &Account, fee: i64, seq: i64) -> Value { pay_to(a, &acct(202), 1000, fee, seq) }
fn admit(z: &mut Chain, t: &Value) -> Option<&'static str> { z.admit_tx(t, BIG, PER_SENDER) }
fn balance(z: &Chain, a: &Account) -> i64 { z.state().balance.get(&a.address).copied().unwrap_or(0) }
/// The queue after a replacement is the same as one built from nothing: every tx still goes in, and the next answers are equal.
fn sound(z: &mut Chain) {
    let list = z.pending.clone();
    z.pending.clear();
    for t in &list { assert_eq!(z.add_tx(t), None, "a waiting tx became invalid: {}", t); }
    assert_eq!(z.pending, list);
}

#[test]
fn a_higher_fee_takes_the_place_of_the_waiting_tx() {
    let (a, b) = (acct(1), acct(2));
    let mut z = chain();
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &b.address, vec![]);
    let (old, after, other) = (pay(&a, MIN_FEE, 0), pay(&a, MIN_FEE, 1), pay(&b, 2 * MIN_FEE, 0));
    for t in [&old, &after, &other] { assert_eq!(admit(&mut z, t), None); }
    let mark = z.queue_mark();
    let new = pay(&a, 5 * MIN_FEE, 0);
    assert_eq!(admit(&mut z, &new), None);
    assert_eq!(z.pending, vec![new.clone(), after.clone(), other.clone()], "the same place in the queue");
    assert_ne!(z.queue_mark(), mark, "a miner has to build its block again");
    sound(&mut z);
    // the next block carries the new one first, once, and the old one can never follow
    let (miner, tip) = (acct(3), z.tip.clone());
    let (block, _) = z.candidate(&miner.address, 200, 0);
    assert_eq!(block["txler"], json!([new, other, after]));
    let before = balance(&z, &a);
    let b = block_on(&z, &tip, &miner.address, block["txler"].as_array().unwrap().clone());
    z.add_block(&b, i64::MAX).unwrap();
    assert_eq!(before - balance(&z, &a), 2 * 1000 + 6 * MIN_FEE, "paid once");
    assert_eq!(admit(&mut z, &old), Some("seq"));
    assert!(z.pending.is_empty());
}

#[test]
fn small_raises_are_refused_and_the_number_of_raises_is_bounded() {
    let a = acct(1);
    let mut z = chain();
    mine(&mut z, &a.address, vec![]);
    let first = pay(&a, 1_000_001, 0);
    assert_eq!(admit(&mut z, &first), None);
    for fee in [MIN_FEE, 1_000_000, 1_000_002, 1_000_001 + MIN_FEE, 1_250_001] { assert_eq!(admit(&mut z, &pay(&a, fee, 0)), Some("replace-fee"), "{}", fee); }
    assert_eq!(admit(&mut z, &first), Some("seq"), "the same tx again is answered as before: no peer passes it on twice");
    assert_eq!(replacement_fee(1_000_001, MIN_FEE), 1_250_002);
    assert_eq!(admit(&mut z, &pay(&a, 1_250_002, 0)), None);
    assert_eq!(admit(&mut z, &first), Some("replace-fee"), "a peer that still has the old one cannot bring it back");
    assert_eq!(z.pending.len(), 1);
    // from the least fee, always raising by the least
    let raises = |to: i64| { let (mut f, mut n) = (MIN_FEE, 0); while f < to { f = replacement_fee(f, MIN_FEE); n += 1; } n };
    assert!(raises(UNIT) <= 30, "{}", raises(UNIT));
    assert!(raises((1 << 53) - 1) <= 115, "{}", raises((1 << 53) - 1));
    assert_eq!((replacement_fee(1, 0), replacement_fee(i64::MAX - 1, 0)), (2, i64::MAX), "always more, and no overflow");
}

#[test]
fn only_the_fee_can_change() {
    let (a, b) = (acct(1), acct(2));
    let mut z = chain();
    mine(&mut z, &a.address, vec![]);
    let old = pay_to(&a, &b, UNIT, MIN_FEE, 0);
    assert_eq!(admit(&mut z, &old), None);
    let high = 50 * MIN_FEE;
    let bond = a.signed(vec![("tur", json!("uye-cik")), ("gon", json!(a.address)), ("ucret", json!(high)), ("sira", json!(0))]);
    let named = transfer_tx_(&a, &b.address, UNIT, high, 0, Some("jj-other"));
    for t in [pay_to(&a, &a, UNIT, high, 0), pay_to(&a, &b, UNIT - 1, high, 0), pay_to(&a, &b, UNIT + 1, high, 0), bond, named] {
        assert_eq!(admit(&mut z, &t), Some("replace-terms"), "{}", t);
    }
    // without a fee there is nothing to raise: the answers are those of an ordinary second tx
    assert_eq!(admit(&mut z, &name_tx(&a, "alpha", 0, None)), Some("seq"));
    assert_eq!(z.pending, vec![old]);
    let mut z = chain();
    mine(&mut z, &a.address, vec![]);
    let bag = a.signed(vec![("tur", json!("bag")), ("gon", json!(a.address)), ("odul", json!(b.address)), ("sira", json!(0))]);
    z.pending.push(bag.clone());
    assert_eq!(z.admit_tx(&pay(&a, high, 0), BIG, PER_SENDER).is_some(), z.pending.contains(&bag), "a free record is not replaced");
}

#[test]
fn nobody_else_can_replace_and_a_refused_one_changes_nothing() {
    let (a, b) = (acct(1), acct(2));
    let mut z = chain();
    mine(&mut z, &a.address, vec![]);
    let old = pay(&a, MIN_FEE, 0);
    assert_eq!(admit(&mut z, &old), None);
    let mark = z.queue_mark();
    let mut broken = pay(&a, 9 * MIN_FEE, 0);
    let sig = broken["imza"].as_str().unwrap().to_string();
    broken["imza"] = json!(format!("{}{}", if sig.starts_with("00") { "11" } else { "00" }, &sig[2..]));
    let mut raised = old.clone();
    raised["ucret"] = json!(9 * MIN_FEE);              // the old signature under a new fee
    let mut foreign = b.signed(old.as_object().unwrap().iter().filter(|(k, _)| *k != "imza").map(|(k, v)| (k.as_str(), v.clone())).collect());
    foreign["ucret"] = json!(9 * MIN_FEE);
    for t in [&broken, &raised, &foreign] { assert_eq!(admit(&mut z, t), Some("sig")); }
    let mut spelled = pay(&a, 9 * MIN_FEE, 0);
    spelled["ucret"] = serde_json::from_str("9e5").unwrap();
    assert_eq!(admit(&mut z, &spelled), Some("format"));
    assert_eq!((z.pending.clone(), z.queue_mark()), (vec![old], mark));
}

#[test]
fn no_waiting_tx_is_lost_and_none_can_block_a_raise() {
    let (a, b, c) = (acct(1), acct(2), acct(3));
    let mut z = chain();
    for _ in 0..5 { mine(&mut z, &a.address, vec![]); }
    let all = balance(&z, &a);
    // b has nothing on the chain and spends what a pays it; c spends what b pays it
    let (a0, b0, c0) = (pay_to(&a, &b, 10 * UNIT, MIN_FEE, 0), pay_to(&b, &c, 9 * UNIT, 30 * MIN_FEE, 0), pay_to(&c, &a, 8 * UNIT, 30 * MIN_FEE, 0));
    let rest = all - 10 * UNIT - MIN_FEE;
    let a1 = pay_to(&a, &c, rest - 10 * MIN_FEE, MIN_FEE, 1);
    for t in [&a0, &b0, &c0, &a1] { assert_eq!(admit(&mut z, t), None); }
    // the high fees of those who spend a's payment do not stand in the way of a raise by a
    let raised = pay_to(&a, &b, 10 * UNIT, 10 * MIN_FEE, 0);
    assert_eq!(admit(&mut z, &raised), None);
    assert_eq!(z.pending, vec![raised.clone(), b0.clone(), c0.clone(), a1.clone()]);
    sound(&mut z);
    // one more unit and a's second tx could not be paid: refused, and nothing has left
    assert_eq!(admit(&mut z, &pay_to(&a, &b, 10 * UNIT, 13 * MIN_FEE, 0)), Some("replace-balance"));
    // b's money is not on the chain yet, so b cannot raise before the block; money that waits counts for nothing
    assert_eq!(admit(&mut z, &pay_to(&b, &c, 9 * UNIT, 60 * MIN_FEE, 0)), Some("replace-balance"));
    assert_eq!(z.pending, vec![raised, b0, c0, a1]);
    sound(&mut z);
}

#[test]
fn the_exact_balance_is_enough() {
    let (a, b) = (acct(1), acct(2));
    let mut z = chain();
    mine(&mut z, &a.address, vec![]);
    let all = balance(&z, &a);
    assert_eq!(admit(&mut z, &pay_to(&a, &b, all - 4 * MIN_FEE, MIN_FEE, 0)), None);
    assert_eq!(admit(&mut z, &pay_to(&a, &b, all - 4 * MIN_FEE, 4 * MIN_FEE + 1, 0)), Some("replace-balance"));
    assert_eq!(admit(&mut z, &pay_to(&a, &b, all - 4 * MIN_FEE, 4 * MIN_FEE, 0)), None);
    // asked before the queue is built again: the raise has to be in its kept state
    assert_eq!(admit(&mut z, &pay(&a, MIN_FEE, 1)), Some("balance"), "the raise is already taken off");
    sound(&mut z);
}

#[test]
fn the_limits_of_the_queue_do_not_stop_a_raise() {
    let (a, b) = (acct(1), acct(2));
    let mut z = chain();
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &b.address, vec![]);
    for i in 0..3 { assert_eq!(z.admit_tx(&pay(&a, MIN_FEE, i), 4, 3), None); }
    let b0 = pay(&b, MIN_FEE, 0);
    assert_eq!(z.admit_tx(&b0, 4, 3), None);
    assert_eq!(z.admit_tx(&pay(&a, MIN_FEE, 3), 4, 3), Some("queue-per-sender"));
    assert_eq!(z.admit_tx(&pay(&a, 2 * MIN_FEE, 1), 4, 3), None, "full queue, sender at its limit, a tx in the middle");
    assert_eq!(z.pending.iter().map(tx_fee).collect::<Vec<_>>(), vec![MIN_FEE, 2 * MIN_FEE, MIN_FEE, MIN_FEE]);
    assert!(z.pending.contains(&b0), "nobody was pushed out");
    sound(&mut z);
}

#[test]
fn a_longer_fee_cannot_pass_the_size_limit() {
    let a = acct(1);
    let mut z = Chain::new_(Config::from_rules(&json!({ "feeHeight": 1, "network": "n".repeat(TX_SIZE) }), 1));
    mine(&mut z, &a.address, vec![]);
    let with = |fee: i64, name: &str| transfer_tx_(&a, &acct(2).address, 1000, fee, 0, Some(name));
    let long = |t: &Value| t.to_string().encode_utf16().count();
    let name = "n".repeat(TX_SIZE - long(&with(999_999, "")));
    let mut rules = Chain::new_(Config::from_rules(&json!({ "feeHeight": 1, "network": name }), 1));
    std::mem::swap(&mut z, &mut rules);
    mine(&mut z, &a.address, vec![]);
    assert_eq!(long(&with(999_999, &name)), TX_SIZE);
    assert_eq!(admit(&mut z, &with(999_999, &name)), None);
    assert_eq!(admit(&mut z, &with(2_000_000, &name)), Some("format"));
    assert_eq!(z.pending.len(), 1);
}

#[test]
fn a_mined_old_version_and_a_reorg_leave_exactly_one() {
    let (a, m) = (acct(1), acct(9));
    let mut z = chain();
    mine(&mut z, &a.address, vec![]);
    let fork = z.tip.clone();
    let (old, new) = (pay(&a, MIN_FEE, 0), pay(&a, 4 * MIN_FEE, 0));
    assert_eq!(admit(&mut z, &old), None);
    assert_eq!(admit(&mut z, &new), None);
    // a miner that never heard of the raise mines the old one
    mine(&mut z, &m.address, vec![old.clone()]);
    assert_eq!(admit(&mut z, &new), Some("seq"));
    assert!(z.pending.is_empty(), "the raised one left with the block");
    // a longer branch without it takes that block back
    let mut parent = fork;
    for _ in 0..2 {
        let b = block_on(&z, &parent, &acct(8).address, vec![]);
        z.add_block(&b, i64::MAX).unwrap();
        parent = b["hash"].as_str().unwrap().into();
    }
    assert_eq!(z.tip, parent);
    assert_eq!(admit(&mut z, &old), Some("seq"), "it waits again");
    assert_eq!(z.pending, vec![old]);
    assert_eq!(admit(&mut z, &new), None, "and can be raised again");
    assert_eq!(z.pending, vec![new]);
    sound(&mut z);
}

#[test]
fn two_queues_that_heard_in_another_order_agree() {
    let a = acct(1);
    let (mut x, mut y) = (chain(), chain());
    let tip = x.tip.clone();
    let b = block_on(&x, &tip, &a.address, vec![]);
    for z in [&mut x, &mut y] { z.add_block(&b, i64::MAX).unwrap(); }
    let v: Vec<Value> = [1, 2, 4].iter().map(|f| pay(&a, f * MIN_FEE, 0)).collect();
    for t in [&v[0], &v[1], &v[2]] { admit(&mut x, t); }
    for t in [&v[2], &v[0], &v[1]] { admit(&mut y, t); }
    assert_eq!((&x.pending, &y.pending), (&vec![v[2].clone()], &vec![v[2].clone()]));
}

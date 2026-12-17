// Locked swaps (rules key `swapHeight`; docs/SPECIFICATION.md, 5.6): the rules, the attacks that the rules answer, and a simple second model of the
// whole ledger for random histories with reorganizations. Run: cargo test --release --test swap_rules
use jj_core::chain::{apply_tx, find_work, payouts_sorted, sha, tx_fee, Chain, Config, MIN_FEE, UNIT};
use jj_core::wallet::{account_from_seed, transfer_tx_, Account};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MINUTE: i64 = 60_000;
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn rules(values: Value) -> Value {
    let mut v = json!({ "swapMinBlocks": 2, "swapMaxBlocks": 50, "swapMaxTime": 100 * MINUTE });
    for (k, x) in values.as_object().unwrap() { v[k] = x.clone(); }
    json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": 1, "params": [{ "height": 0, "values": v }] })
}
/// a chain with its own clock
struct Net { z: Chain, time: i64 }
impl Net {
    fn new(r: Value) -> Net { let c = Config::from_rules(&r, 1); c.check_params().expect("rules"); Net { z: Chain::new_(c), time: 1_000_000_000_000 } }
    /// with coins for these accounts
    fn funded(r: Value, who: &[&Account]) -> Net { let mut n = Net::new(r); for a in who { n.mine(a, vec![]); } n }
    fn make(&self, parent: &str, miner: &str, txs: Vec<Value>, time: i64) -> Value {
        let height = self.z.height_at(parent) + 1;
        let fees: i64 = txs.iter().map(tx_fee).sum();
        let payouts: Map<String, Value> = payouts_sorted(&self.z.states[parent], &self.z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
        let work = self.z.next_work(parent) as i64;
        let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": self.z.config.difficulty, "txler": txs, "odeme": payouts, "nonce": 0, "zaman": time, "is": work });
        find_work(&mut b, Some(work), self.z.config.difficulty, 0, u64::MAX).expect("work");
        b
    }
    fn give(&mut self, b: &Value) -> Result<(), &'static str> { let r = self.z.add_block(b, i64::MAX); if r.is_ok() { balanced(&self.z, b["hash"].as_str().unwrap()); } r }
    fn mine_at(&mut self, a: &Account, txs: Vec<Value>, time: i64) -> Result<(), &'static str> { let b = self.make(&self.z.tip.clone(), &a.address, txs, time); self.time = time; self.give(&b) }
    /// a block a minute after the last one
    fn mine(&mut self, a: &Account, txs: Vec<Value>) { let t = self.time + MINUTE; self.mine_at(a, txs, t).expect("block") }
    fn height(&self) -> i64 { self.z.height_at(&self.z.tip) }
    fn balance(&self, a: &Account) -> i64 { self.z.state().balance.get(&a.address).copied().unwrap_or(0) }
    fn seq(&self, a: &Account) -> i64 { self.z.state().seq.get(&a.address).copied().unwrap_or(0) }
    /// what the next block would say about this tx
    fn check(&self, t: &Value) -> Option<&'static str> { let mut d = (*self.z.states[&self.z.tip]).clone(); d.height += 1; apply_tx(&mut d, t, &self.z.config) }
}
/// supply = balances + open locks, in the state of this block
fn balanced(z: &Chain, hash: &str) {
    let d = &z.states[hash];
    assert_eq!(d.balance.values().sum::<i64>() + d.swaps.total(), d.supply);
    assert!(d.balance.values().all(|b| *b >= 0));
}
fn hash_of(secret: &[u8]) -> String { hex::encode(Sha256::digest(secret)) }
fn lock_tx(a: &Account, to: &str, amount: i64, hash: &str, end: i64, time: i64, seq: i64) -> Value {
    a.signed(vec![("tur", json!("takas-kilit")), ("gon", json!(a.address)), ("al", json!(to)), ("miktar", json!(amount)), ("ozet", json!(hash)), ("son", json!(end)), ("vakit", json!(time)), ("ucret", json!(MIN_FEE)), ("sira", json!(seq))])
}
fn take_tx(a: &Account, id: &str, secret: Option<&str>, fee: i64, seq: i64) -> Value {
    let mut f = vec![("tur", json!("takas-al")), ("gon", json!(a.address)), ("kilit", json!(id))];
    if let Some(s) = secret { f.push(("acar", json!(s))); }
    f.extend([("ucret", json!(fee)), ("sira", json!(seq))]);
    a.signed(f)
}
fn unsigned(t: &Value) -> Map<String, Value> { let mut t = t.as_object().unwrap().clone(); t.shift_remove("imza"); t }
fn id(t: &Value) -> String { sha(&Value::Object(unsigned(t)).to_string()) }
fn sign(a: &Account, t: &Map<String, Value>) -> Value { a.signed(t.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()) }
fn with(a: &Account, t: &Value, k: &str, v: Value) -> Value { let mut t = unsigned(t); t.insert(k.into(), v); sign(a, &t) }

#[test]
fn the_recipient_takes_the_coins_with_the_secret_and_needs_no_others() {
    let (a, b, m) = (acct(1), acct(2), acct(9));
    let mut n = Net::funded(rules(json!({})), &[&a]);
    let secret = [7u8; 32];
    let l = lock_tx(&a, &b.address, 2 * UNIT, &hash_of(&secret), n.height() + 5, n.time + 10 * MINUTE, 0);
    let before = n.balance(&a);
    n.mine(&m, vec![l.clone()]);
    assert_eq!(before - n.balance(&a), 2 * UNIT + MIN_FEE);
    assert_eq!(n.z.state().swaps.total(), 2 * UNIT);
    let got = n.balance(&m);
    n.mine(&m, vec![]);
    let reward = n.balance(&m) - got;
    n.mine(&m, vec![take_tx(&b, &id(&l), Some(&hex::encode(secret)), 3 * MIN_FEE, 0)]);
    assert_eq!(n.balance(&b), 2 * UNIT - 3 * MIN_FEE, "an address that never had coins");
    assert_eq!(n.balance(&m) - got, 2 * reward + 3 * MIN_FEE, "the fee goes to the miner");
    assert_eq!(n.z.state().swaps.iter().count(), 0);
    assert_eq!(n.check(&take_tx(&b, &id(&l), Some(&hex::encode(secret)), MIN_FEE, 1)), Some("no-swap"), "only once");
    for _ in 0..60 { n.mine(&m, vec![]); }
    assert_eq!(n.balance(&a), before - 2 * UNIT - MIN_FEE, "nothing returns to the sender");
}

#[test]
fn what_a_lock_must_look_like() {
    let (a, b) = (acct(1), acct(2));
    let n = Net::funded(rules(json!({ "swapMin": UNIT })), &[&a, &a]);
    let (h, t, have) = (n.height() + 1, n.time, n.balance(&a));
    let good = lock_tx(&a, &b.address, UNIT, &"ab".repeat(32), h + 2, t, 0);
    assert_eq!(n.check(&good), None);
    let cases = [
        ("al", json!(a.address), "recipient"), ("al", json!(null), "recipient"), ("al", json!(b.address.to_uppercase()), "recipient"),
        ("miktar", json!(UNIT - 1), "amount"), ("miktar", json!(0), "amount"), ("miktar", json!(-UNIT), "amount"), ("miktar", json!("100000000"), "amount"), ("miktar", json!(1i64 << 53), "amount"),
        ("ozet", json!("AB".repeat(32)), "format"), ("ozet", json!("ab".repeat(31)), "format"), ("ozet", json!("ab".repeat(33)), "format"), ("ozet", json!(5), "format"),
        ("ucret", json!(MIN_FEE - 1), "fee"), ("ucret", json!(null), "fee"),
        ("son", json!(h + 1), "swap-end"), ("son", json!(h + 51), "swap-end"), ("son", json!("5"), "swap-end"),
        ("vakit", json!(t + 100 * MINUTE + 1), "swap-end"), ("vakit", json!(-1), "swap-end"), ("vakit", json!(null), "swap-end"),
        ("miktar", json!(have - MIN_FEE + 1), "balance"), ("acar", json!("00"), "format"),
    ];
    for (k, v, why) in cases { assert_eq!(n.check(&with(&a, &good, k, v.clone())), Some(why), "{} {}", k, v); }
    for (k, v) in [("son", json!(h + 50)), ("vakit", json!(t + 100 * MINUTE)), ("vakit", json!(0)), ("miktar", json!(have - MIN_FEE))] { assert_eq!(n.check(&with(&a, &good, k, v.clone())), None, "{} {}", k, v); }
    for k in ["al", "miktar", "ozet", "son", "vakit", "ucret"] {
        let mut t = unsigned(&good);
        t.shift_remove(k);
        assert!(n.check(&sign(&a, &t)).is_some(), "without {}", k);
    }
}

#[test]
fn what_a_claim_must_look_like() {
    let (a, b, c) = (acct(1), acct(2), acct(3));
    let mut n = Net::funded(rules(json!({})), &[&a, &c]);
    let secret = [0xABu8; 32];
    let l = lock_tx(&a, &b.address, UNIT, &hash_of(&secret), n.height() + 9, 0, 0);
    n.mine(&c, vec![l.clone()]);
    let s = hex::encode(secret);
    let good = take_tx(&b, &id(&l), Some(&s), MIN_FEE, 0);
    assert_eq!(n.check(&good), None);
    let cases = [
        ("kilit", json!("00".repeat(32)), "no-swap"), ("kilit", json!(id(&l).to_uppercase()), "format"), ("kilit", json!(null), "format"),
        ("acar", json!("ac".repeat(32)), "swap-secret"), ("acar", json!("ab".repeat(31)), "swap-secret"), ("acar", json!("ab".repeat(33)), "swap-secret"), ("acar", json!(""), "swap-secret"), ("acar", json!(s.to_uppercase()), "format"),
        ("acar", json!(s[1..]), "format"), ("acar", json!(format!("{}0", s)), "format"), ("acar", json!("ab".repeat(129)), "format"), ("acar", json!(format!("0x{}", &s[2..])), "format"), ("acar", json!(7), "format"),
        ("acar", json!(null), "format"), ("acar", json!(hash_of(&secret)), "swap-secret"),
        ("ucret", json!(MIN_FEE - 1), "fee"), ("ucret", json!(UNIT + 1), "fee"), ("al", json!(c.address), "format"),
    ];
    for (k, v, why) in cases { assert_eq!(n.check(&with(&b, &good, k, v.clone())), Some(why), "{} {}", k, v); }
    assert_eq!(n.check(&take_tx(&b, &id(&l), Some(&s), UNIT, 0)), None, "the whole amount as a fee is the recipient's own choice");
    // nobody else: not a stranger who saw the secret, and not the sender, who could otherwise keep the recipient's claim out of the queues
    for x in [&a, &c] { for s in [Some(s.as_str()), None] { assert_eq!(n.check(&take_tx(x, &id(&l), s, MIN_FEE, n.seq(x))), Some("swap-recipient")); } }
}

/// The maker of the secret shows it on the other chain first, and the recipient needs it here afterwards. Nimiq's lock takes secrets of 32 and of 64
/// bytes, and the hash does not show which. With a limit of 32 bytes here the maker of a 64-byte secret would take the coins there, and after the end
/// also get back the ones here. So every length that another chain takes has to open a lock.
#[test]
fn a_secret_of_any_length_that_another_chain_takes_opens_the_lock() {
    let (a, b) = (acct(1), acct(2));
    let mut n = Net::funded(rules(json!({})), &[&a, &a, &a, &a]);
    for (i, len) in [64usize, 0, 1, 31, 32, 33, 127, 128].into_iter().enumerate() {
        let (secret, had) = (vec![5u8; len], n.balance(&b));
        let l = lock_tx(&a, &b.address, UNIT, &hash_of(&secret), n.height() + 10, 0, i as i64);
        n.mine(&a, vec![l.clone()]);
        if len > 0 { assert_eq!(n.check(&take_tx(&b, &id(&l), Some(""), MIN_FEE, i as i64)), Some("swap-secret"), "an empty secret opens only the hash of nothing"); }
        n.mine(&a, vec![take_tx(&b, &id(&l), Some(&hex::encode(&secret)), MIN_FEE, i as i64)]);
        assert_eq!(n.balance(&b) - had, UNIT - MIN_FEE, "{} bytes", len);
    }
    // one byte more than the longest: no claim can carry it. A chain that would take it must not be used (PROTOCOL.md, "Locked swaps")
    let l = lock_tx(&a, &b.address, UNIT, &hash_of(&[5u8; 129]), n.height() + 10, 0, 8);
    n.mine(&a, vec![l.clone()]);
    assert_eq!(n.check(&take_tx(&b, &id(&l), Some(&"05".repeat(129)), MIN_FEE, 8)), Some("format"));
    // the hash is over the bytes, not over their text
    let text = "ab".repeat(32);
    let l = lock_tx(&a, &b.address, UNIT, &sha(&text), n.height() + 10, 0, 9);
    n.mine(&a, vec![l.clone()]);
    assert_eq!(n.check(&take_tx(&b, &id(&l), Some(&text), MIN_FEE, 8)), Some("swap-secret"));
    assert_eq!(n.check(&take_tx(&b, &id(&l), Some(&hex::encode(&text)), MIN_FEE, 8)), None);
}
/// The longest claim there can be has to fit into a transaction, or the limit of the secret would be a lie on some network.
#[test]
fn the_longest_claim_fits_into_a_transaction() {
    let most = (1i64 << 53) - 1;
    let b = acct(2);
    let t = b.signed(vec![("tur", json!("takas-al")), ("gon", json!(b.address)), ("kilit", json!("ab".repeat(32))), ("acar", json!("ab".repeat(jj_core::swap::SECRET_MAX))), ("ucret", json!(most)), ("sira", json!(most)), ("ag", json!("n".repeat(32)))]);
    let units = t.to_string().encode_utf16().count();
    assert!(units <= jj_core::chain::TX_SIZE, "{}", units);
    println!("longest claim: {} of {}", units, jj_core::chain::TX_SIZE);
}

#[test]
fn it_ends_only_when_height_and_time_are_both_reached() {
    let (a, b, m) = (acct(1), acct(2), acct(9));
    // fast blocks: the height comes long before the time
    let mut n = Net::funded(rules(json!({})), &[&a]);
    let (h, t, before) = (n.height(), n.time, n.balance(&a));
    n.mine_at(&m, vec![lock_tx(&a, &b.address, UNIT, &"ab".repeat(32), h + 4, t + 60 * MINUTE, 0)], t + 1).unwrap();
    for i in 2..12 { n.mine_at(&m, vec![], t + i).unwrap(); }
    assert_eq!(n.z.state().swaps.total(), UNIT, "10 blocks in 10 ms end nothing");
    n.mine_at(&m, vec![], t + 60 * MINUTE - 1).unwrap();
    assert_eq!(n.z.state().swaps.total(), UNIT, "a millisecond early");
    n.mine_at(&m, vec![], t + 60 * MINUTE).unwrap();
    assert_eq!((n.z.state().swaps.total(), n.balance(&a)), (0, before - MIN_FEE));
    // a pause: the time passes without a block, and the recipient still has the blocks up to the end height
    let mut n = Net::funded(rules(json!({})), &[&a]);
    let (h, t, secret) = (n.height(), n.time, [1u8; 32]);
    let l = lock_tx(&a, &b.address, UNIT, &hash_of(&secret), h + 4, t + 10 * MINUTE, 0);
    n.mine_at(&m, vec![l.clone()], t + MINUTE).unwrap();
    n.mine_at(&m, vec![], t + 5000 * MINUTE).unwrap();
    n.mine_at(&m, vec![], t + 5001 * MINUTE).unwrap();
    assert_eq!(n.z.state().swaps.total(), UNIT);
    n.mine_at(&m, vec![take_tx(&b, &id(&l), Some(&hex::encode(secret)), MIN_FEE, 0)], t + 5002 * MINUTE).unwrap();
    assert_eq!(n.height(), h + 4, "in the very block that ends the lock");
    assert_eq!(n.balance(&b), UNIT - MIN_FEE);
}

#[test]
fn a_claim_in_the_last_block_counts_and_one_block_later_is_too_late() {
    let (a, b, m) = (acct(1), acct(2), acct(9));
    for late in [0, 1] {
        let mut n = Net::funded(rules(json!({})), &[&a]);
        let (secret, before) = ([3u8; 32], n.balance(&a));
        let end = n.height() + 4;
        let l = lock_tx(&a, &b.address, UNIT, &hash_of(&secret), end, 0, 0);
        n.mine(&m, vec![l.clone()]);
        while n.height() < end - 1 + late { n.mine(&m, vec![]); }
        let claim = take_tx(&b, &id(&l), Some(&hex::encode(secret)), MIN_FEE, 0);
        let t = n.time + MINUTE;
        let r = n.mine_at(&m, vec![claim], t);
        if late == 0 {
            assert_eq!((r, n.balance(&b), n.balance(&a)), (Ok(()), UNIT - MIN_FEE, before - UNIT - MIN_FEE), "not paid twice");
        } else {
            assert_eq!((r, n.balance(&b), n.balance(&a)), (Err("tx-no-swap"), 0, before - MIN_FEE));
        }
    }
}

#[test]
fn the_recipient_can_give_the_coins_back_at_once() {
    let (a, b, m) = (acct(1), acct(2), acct(9));
    let mut n = Net::funded(rules(json!({})), &[&a]);
    let before = n.balance(&a);
    let l = lock_tx(&a, &b.address, UNIT, &"ab".repeat(32), n.height() + 9, 0, 0);
    n.mine(&m, vec![l.clone()]);
    for fee in [MIN_FEE - 1, MIN_FEE + 1, UNIT] { assert_eq!(n.check(&take_tx(&b, &id(&l), None, fee, 0)), Some("fee"), "the recipient cannot burn the sender's coins"); }
    n.mine(&m, vec![take_tx(&b, &id(&l), None, MIN_FEE, 0)]);
    assert_eq!((n.balance(&a), n.balance(&b), n.z.state().swaps.total()), (before - 2 * MIN_FEE, 0, 0));
}

/// Every term is in the id: whoever checked a lock by its id checked what they were promised, on every branch.
#[test]
fn the_id_covers_every_term_and_the_sequence_number() {
    let (a, b) = (acct(1), acct(2));
    let l = lock_tx(&a, &b.address, UNIT, &"ab".repeat(32), 10, 20, 0);
    let mut ids = vec![id(&l)];
    for (k, v) in [("gon", json!(b.address)), ("al", json!(acct(3).address)), ("miktar", json!(UNIT + 1)), ("ozet", json!("cd".repeat(32))), ("son", json!(11)), ("vakit", json!(21)), ("ucret", json!(MIN_FEE + 1)), ("sira", json!(1)), ("ag", json!("jj-x"))] { ids.push(id(&with(&a, &l, k, v))); }
    let n = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), n);
}

#[test]
fn a_reorganization_across_a_lock_a_claim_and_a_return() {
    let (a, b, m, o) = (acct(1), acct(2), acct(9), acct(8));
    let mut n = Net::funded(rules(json!({})), &[&a]);
    let secret = [4u8; 32];
    let start = n.z.tip.clone();
    let (h, t) = (n.height(), n.time);
    let l = lock_tx(&a, &b.address, UNIT, &hash_of(&secret), h + 5, 0, 0);
    let claim = take_tx(&b, &id(&l), Some(&hex::encode(secret)), MIN_FEE, 0);
    n.mine(&m, vec![l.clone()]);
    let locked = n.z.tip.clone();
    n.mine(&m, vec![claim.clone()]);
    let claimed = n.z.states[&n.z.tip].clone();
    let mut later = t + 10 * MINUTE;
    let mut grow = |n: &mut Net, parent: &str, txs: Vec<Value>| {
        later += MINUTE;
        let x = n.make(parent, &o.address, txs, later);
        n.give(&x).unwrap();
        x["hash"].as_str().unwrap().to_string()
    };
    // a longer branch from the lock on, without the claim: the claim is undone and waits again; on this branch the lock is still open
    let mut p = locked.clone();
    while n.z.tip != p || p == locked { p = grow(&mut n, &p, vec![]); }
    assert_eq!((n.balance(&b), n.z.state().swaps.total()), (0, UNIT));
    assert_eq!(n.z.add_tx(&claim), Some("seq"), "it went back into the queue by itself");
    assert_eq!(n.z.pending, vec![claim.clone()]);
    // this branch goes on past the end of the lock: the coins return to the sender, and the claim is dead there
    while n.height() < h + 5 { p = grow(&mut n, &p, vec![]); }
    assert_eq!(n.z.state().swaps.total(), 0);
    assert_eq!(n.check(&claim), Some("no-swap"));
    // a branch from before the lock, where the sender spent the sequence number on another lock with the same hash: the claim does not fit it
    let other = grow(&mut n, &start, vec![with(&a, &l, "miktar", json!(UNIT + 5))]);
    let mut d = (*n.z.states[&other]).clone();
    d.height += 1;
    assert_eq!((d.swaps.total(), apply_tx(&mut d, &claim, &n.z.config)), (UNIT + 5, Some("no-swap")));
    // the states of the branches that were left are untouched
    assert_eq!(n.z.states[&locked].swaps.total(), UNIT);
    assert_eq!(claimed.balance[&b.address], UNIT - MIN_FEE);
}

#[test]
fn one_block_returns_a_limited_number_and_the_rest_follow_in_order() {
    let (a, b, m) = (acct(1), acct(2), acct(9));
    let mut n = Net::funded(rules(json!({ "swapMin": MIN_FEE, "swapReturnsPerBlock": 3 })), &[&a, &a]);
    let (h, t, before) = (n.height(), n.time, n.balance(&a));
    let secret = [6u8; 32];
    let locks: Vec<Value> = (0..8).map(|i| lock_tx(&a, &b.address, MIN_FEE + i, &hash_of(&secret), h + 3, t + (8 - i) * 10, i)).collect();
    let open = |n: &Net| n.z.state().swaps.iter().count();
    n.mine(&m, locks.clone());
    n.mine(&m, vec![]);
    assert_eq!(open(&n), 8);
    let mut counts = Vec::new();
    for _ in 0..4 { n.mine(&m, vec![]); counts.push(open(&n)); }
    assert_eq!(counts, vec![5, 2, 0, 0], "three in a block");
    assert_eq!(n.balance(&a), before - 8 * MIN_FEE);
    // a lock that waits behind the limit can still be taken
    let mut n = Net::funded(rules(json!({ "swapMin": MIN_FEE, "swapReturnsPerBlock": 3 })), &[&a, &a]);
    n.mine(&m, locks.clone());
    n.mine(&m, vec![]);
    n.mine(&m, vec![]);
    let waiting = locks.iter().filter(|l| n.z.state().swaps.get(&id(l)).is_some()).max_by_key(|l| l["miktar"].as_i64()).unwrap();
    let pays = waiting["miktar"].as_i64().unwrap();
    n.mine(&m, vec![take_tx(&b, &id(waiting), Some(&hex::encode(secret)), MIN_FEE, 0)]);
    assert_eq!(n.balance(&b), pays - MIN_FEE);
}

/// A lock that is over and waits behind the limit has only the ones in front of it to wait for. Nobody can get in front of it later, whatever end time
/// a new lock names: an end time that is over long ago, such as 0, must not count as "waited longest".
#[test]
fn nobody_can_get_in_front_of_a_return_that_waits() {
    let (a, b, x, m) = (acct(1), acct(2), acct(3), acct(9));
    let mut n = Net::funded(rules(json!({ "swapMin": MIN_FEE, "swapMinBlocks": 1, "swapReturnsPerBlock": 2 })), &[&a, &a, &x, &x, &x]);
    // ten locks whose end height is reached soon and whose end time comes for all at once
    let (h, t) = (n.height(), n.time);
    let end = t + 20 * MINUTE;
    let waiting: Vec<Value> = (0..10).map(|i| lock_tx(&a, &b.address, MIN_FEE, &"ab".repeat(32), h + 2, end, i)).collect();
    n.mine(&m, waiting.clone());
    while n.height() < h + 8 { n.mine(&m, vec![]); }
    let left = |n: &Net| waiting.iter().filter(|l| n.z.state().swaps.get(&id(l)).is_some()).count();
    assert_eq!(left(&n), 10);
    // from here on somebody makes as many new locks in every block as a block returns, with an end time that is over
    let mut counts = Vec::new();
    for k in 0..6 {
        let next = n.height() + 1;
        let new = |i: i64| lock_tx(&x, &b.address, MIN_FEE, &"cd".repeat(32), next + 1, 0, 2 * k + i);
        let time = if k == 0 { end - 1 } else { end + k };
        n.mine_at(&m, vec![new(0), new(1)], time).unwrap();
        counts.push(left(&n));
    }
    assert_eq!(counts, vec![10, 8, 6, 4, 2, 0], "two in every block, as if nobody else were there");
}
/// The time of a block is always later than its parent's (specification, 4.2). So a lock that becomes due later has a later return time than every lock
/// that was over before, however low the miner of its block sets the time. The lowest time there is, one millisecond after the parent, is used here.
#[test]
fn a_miner_with_the_lowest_times_gets_no_earlier_place() {
    let (a, b, x) = (acct(1), acct(2), acct(3));
    let mut n = Net::funded(rules(json!({ "swapMin": MIN_FEE, "swapMinBlocks": 1, "swapReturnsPerBlock": 1 })), &[&a, &x, &x]);
    let (h, t) = (n.height(), n.time);
    let waiting: Vec<Value> = (0..4).map(|i| lock_tx(&a, &b.address, MIN_FEE, &"ab".repeat(32), h + 2, t + 10, i)).collect();
    n.mine_at(&x, waiting.clone(), t + 1).unwrap();
    for i in 2..9 { n.mine_at(&x, vec![], t + i).unwrap(); }
    // x makes every block from here on, with its own locks in them
    let mut order = Vec::new();
    let (mut own, mut time) = (Vec::new(), t + 8);
    for k in 0..12 {
        time += 1;
        let l = lock_tx(&x, &b.address, MIN_FEE, &"cd".repeat(32), n.height() + 2, 0, k);
        own.push(id(&l));
        let before: Vec<String> = n.z.state().swaps.iter().map(|x| x.0.to_string()).collect();
        n.mine_at(&x, vec![l], time).unwrap();
        order.extend(before.into_iter().filter(|i| n.z.state().swaps.get(i).is_none()).map(|i| own.contains(&i)));
    }
    // one lock of x becomes due in the very block in which the others are over; it has the same return time, and the id decides. None after it gets in between
    let last = order.iter().rposition(|own| !own).unwrap();
    assert_eq!(order.iter().filter(|own| !**own).count(), 4, "{:?}", order);
    assert!(order[..last].iter().filter(|own| **own).count() <= 1 && order.len() > last + 2, "{:?}", order);
    let tip = n.z.tip.clone();
    for low in [time, time - 1] { let bad = n.make(&tip, &x.address, vec![], low); assert_eq!(n.give(&bad), Err("time-behind"), "not later than the parent"); }
}
/// More locks than one block returns, all over together: the rest follows block by block, in an order that every node computes, and none is lost
#[test]
fn a_backlog_of_more_than_a_thousand_drains() {
    let (a, b, m) = (acct(1), acct(2), acct(9));
    let mut n = Net::funded(rules(json!({ "swapMin": MIN_FEE })), &[&a, &a]);
    let (h, t, before) = (n.height(), n.time, n.balance(&a));
    for part in 0..3 { n.mine(&m, (0..900).map(|i| lock_tx(&a, &b.address, MIN_FEE, &"ab".repeat(32), h + 5, t + 30 * MINUTE, part * 900 + i)).collect()); }
    while n.height() < h + 8 { n.mine(&m, vec![]); }
    assert_eq!(n.z.state().swaps.iter().count(), 2700, "the end height is reached for all, the time is not");
    let ids: Vec<String> = n.z.state().swaps.iter().map(|x| x.0.to_string()).collect();
    let mut counts = Vec::new();
    n.time = t + 30 * MINUTE;
    for _ in 0..3 { n.mine(&m, vec![]); counts.push(n.z.state().swaps.iter().count()); }
    assert_eq!(counts, vec![1700, 700, 0]);
    assert_eq!(ids.len(), 2700);
    assert_eq!(n.balance(&a), before - 2700 * MIN_FEE, "every one came back, only the fees are gone");
}

#[test]
fn below_the_height_nothing_changes_and_the_rules_have_to_fit() {
    let (a, b) = (acct(1), acct(2));
    let mut r = rules(json!({}));
    r["swapHeight"] = json!(4);
    let mut n = Net::funded(r, &[&a]);
    let l = |n: &Net| lock_tx(&a, &b.address, UNIT, &"ab".repeat(32), n.height() + 5, 0, 0);
    assert_eq!((n.check(&l(&n)), n.check(&take_tx(&b, &"ab".repeat(32), None, MIN_FEE, 0))), (Some("kind"), Some("kind")));
    n.mine(&a, vec![]);
    n.mine(&a, vec![]);
    assert_eq!(n.check(&l(&n)), None, "block 4");
    let wrong = |k: &str, v: Value| { let mut r = rules(json!({})); r[k] = v; Config::from_rules(&r, 1).check_params().is_err() };
    for k in ["timedHeight", "feeHeight", "strictBlockHeight"] { assert!(wrong(k, json!(2)) && wrong(k, json!(0)), "{}", k); }
    assert!(wrong("params", json!([{ "height": 0, "values": { "swapMinBlocks": 5, "swapMaxBlocks": 4 } }])));
    assert!(wrong("params", json!([{ "height": 9, "values": { "swapMin": MIN_FEE - 1 } }])));
    assert!(!wrong("params", json!([{ "height": 0, "values": { "swapMin": MIN_FEE } }])));
    assert!(wrong("network", json!("n".repeat(33))) && !wrong("network", json!("n".repeat(32))));
}

/// The sender knows the secret. While the recipient's claim waits with a low fee, nobody can take its place, and the recipient can raise it without other coins.
#[test]
fn a_waiting_claim_can_be_raised_and_not_be_kept_out() {
    let (a, b, m) = (acct(1), acct(2), acct(9));
    let mut n = Net::funded(rules(json!({})), &[&a, &m]);
    let secret = [2u8; 32];
    let l = lock_tx(&a, &b.address, UNIT, &hash_of(&secret), n.height() + 9, 0, 0);
    let s = hex::encode(secret);
    let claim = |fee: i64| take_tx(&b, &id(&l), Some(&s), fee, 0);
    n.mine(&m, vec![l.clone()]);
    assert_eq!(n.z.admit_tx(&take_tx(&a, &id(&l), Some(&s), MIN_FEE, 1), 5000, 100), Some("swap-recipient"));
    assert_eq!(n.z.admit_tx(&claim(MIN_FEE), 5000, 100), None);
    assert_eq!(n.z.admit_tx(&claim(40 * MIN_FEE), 5000, 100), None);
    assert_eq!(n.z.pending, vec![claim(40 * MIN_FEE)]);
    assert_eq!(n.z.admit_tx(&claim(UNIT + 1), 5000, 100), Some("replace-balance"), "more than the lock holds");
    // the queue knows what is left for the recipient's next payment
    assert_eq!(n.z.add_tx(&transfer_tx_(&b, &a.address, UNIT - 41 * MIN_FEE + 1, MIN_FEE, 1, None)), Some("balance"));
    assert_eq!(n.z.add_tx(&transfer_tx_(&b, &a.address, UNIT - 41 * MIN_FEE, MIN_FEE, 1, None)), None);
    assert_eq!(n.z.admit_tx(&claim(80 * MIN_FEE), 5000, 100), Some("replace-balance"), "the payment behind it lives from the claim: it is not thrown out");
    let (block, _) = n.z.candidate(&m.address, 200, n.time + MINUTE);
    assert_eq!(block["txler"].as_array().unwrap().len(), 2);
    // giving back has one fee and cannot be raised
    let mut n = Net::funded(rules(json!({})), &[&a, &m]);
    n.mine(&m, vec![l.clone()]);
    assert_eq!(n.z.admit_tx(&take_tx(&b, &id(&l), None, MIN_FEE, 0), 5000, 100), None);
    assert_eq!(n.z.admit_tx(&take_tx(&b, &id(&l), None, 2 * MIN_FEE, 0), 5000, 100), Some("fee"));
}

// ---------------------------------------------------------------- random histories against a model that keeps everything in one list
struct Rand(u64);
impl Rand { fn next(&mut self, n: u64) -> u64 { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (self.0 >> 33) % n } }
#[derive(Clone, Debug, PartialEq)]
struct Open { id: String, from: String, to: String, amount: i64, end: i64, time: i64, returns: Option<i64> }
#[derive(Clone, Debug, Default, PartialEq)]
struct Model { balance: BTreeMap<String, i64>, open: Vec<Open> }
impl Model {
    fn add(&mut self, a: &str, x: i64) { *self.balance.entry(a.into()).or_default() += x; }
    /// returns how many locks went back by themselves
    fn block(&mut self, b: &Value, limit: usize) -> usize {
        let s = |t: &Value, k: &str| t[k].as_str().unwrap().to_string();
        let n = |t: &Value, k: &str| t[k].as_i64().unwrap();
        for t in b["txler"].as_array().unwrap() {
            match t["tur"].as_str().unwrap() {
                "para" => { self.add(&s(t, "gon"), -n(t, "miktar") - n(t, "ucret")); self.add(&s(t, "al"), n(t, "miktar")); }
                "takas-kilit" => {
                    self.add(&s(t, "gon"), -n(t, "miktar") - n(t, "ucret"));
                    self.open.push(Open { id: id(t), from: s(t, "gon"), to: s(t, "al"), amount: n(t, "miktar"), end: n(t, "son"), time: n(t, "vakit"), returns: None });
                }
                _ => {
                    let i = self.open.iter().position(|o| o.id == s(t, "kilit")).unwrap();
                    let o = self.open.remove(i);
                    self.add(if t.get("acar").is_some() { &o.to } else { &o.from }, o.amount - n(t, "ucret"));
                }
            }
        }
        for (a, m) in b["odeme"].as_object().unwrap() { self.add(a, m.as_i64().unwrap()); }
        let (h, z) = (n(b, "yukseklik"), n(b, "zaman"));
        self.open.sort_by_key(|o| (o.end, o.id.clone()));
        self.open.iter_mut().filter(|o| o.returns.is_none() && o.end <= h).take(limit).for_each(|o| o.returns = Some(if o.time > z { o.time } else { z }));
        self.open.sort_by_key(|o| (o.returns, o.id.clone()));
        let over: Vec<Open> = self.open.iter().filter(|o| o.returns.map_or(false, |t| t <= z)).take(limit).cloned().collect();
        for o in &over { self.open.retain(|x| x.id != o.id); self.add(&o.from, o.amount); }
        over.len()
    }
}
#[test]
fn random_histories_with_branches_agree_with_a_plain_model() {
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for seed in 0..12u64 {
        let mut r = Rand(seed * 7919 + 1);
        let limit = 1 + (seed as usize % 3);
        let mut n = Net::new(rules(json!({ "swapMin": MIN_FEE, "swapMinBlocks": 1, "swapMaxBlocks": 9, "swapReturnsPerBlock": limit })));
        let who: Vec<Account> = (1..6).map(acct).collect();
        let mut models: BTreeMap<String, Model> = BTreeMap::from([(n.z.root.clone(), Model::default())]);
        let mut secrets: BTreeMap<String, [u8; 32]> = BTreeMap::new();
        let mut last = n.z.tip.clone();
        for step in 0..260u64 {
            // on the last block, so that side branches grow, or on the tip; sometimes a few blocks below it
            let mut parent = if r.next(3) == 0 { n.z.tip.clone() } else { last.clone() };
            if r.next(8) == 0 { for _ in 0..1 + r.next(4) { if let Some(b) = n.z.block(&parent) { parent = b["onceki"].as_str().unwrap().into(); } } }
            let mut d = (*n.z.states[&parent]).clone();
            let parent_time = if d.time == 0 { n.time } else { d.time };
            d.height += 1;
            let mut txs = Vec::new();
            for _ in 0..r.next(7) {
                let (a, b) = (&who[r.next(5) as usize], &who[r.next(5) as usize]);
                let seq = d.seq.get(&a.address).copied().unwrap_or(0);
                let have = d.balance.get(&a.address).copied().unwrap_or(0);
                let mine: Vec<(String, String)> = d.swaps.iter().filter(|(_, l)| l.to == a.address).map(|(i, l)| (i.to_string(), l.hash.clone())).collect();
                let t = match r.next(8) {
                    0 => transfer_tx_(a, &b.address, 1 + r.next(1 + have as u64 / 3) as i64, MIN_FEE, seq, None),
                    1 | 2 | 3 if !mine.is_empty() => {
                        let (i, h) = &mine[r.next(mine.len() as u64) as usize];
                        let s = hex::encode(if r.next(9) == 0 { [0; 32] } else { secrets[h] });
                        take_tx(a, i, if r.next(4) == 0 { None } else { Some(&s) }, MIN_FEE, seq)
                    }
                    _ => {
                        let mut s = [0u8; 32];
                        s[..8].copy_from_slice(&step.to_le_bytes());
                        s[8] = r.next(200) as u8;
                        secrets.insert(hash_of(&s), s);
                        lock_tx(a, &b.address, MIN_FEE + r.next(1 + have as u64 / 2) as i64, &hash_of(&s), d.height + 1 + r.next(9) as i64, d.time + r.next(12) as i64 * MINUTE / 2, seq)
                    }
                };
                if apply_tx(&mut d, &t, &n.z.config).is_none() {
                    let what = match t["tur"].as_str().unwrap() { "para" => "payment", "takas-kilit" => "lock", _ if t.get("acar").is_some() => "claim", _ => "given back" };
                    *seen.entry(what).or_default() += 1;
                    txs.push(t);
                }
            }
            let time = parent_time + 1 + r.next(2 * MINUTE as u64) as i64;
            let b = n.make(&parent, &who[r.next(5) as usize].address, txs, time);
            let old_tip = n.z.tip.clone();
            n.give(&b).unwrap();
            let hash = b["hash"].as_str().unwrap().to_string();
            if n.z.tip == hash && parent != old_tip { *seen.entry("reorganization").or_default() += 1; }
            let mut m = models[&parent].clone();
            *seen.entry("returned").or_default() += m.block(&b, limit);
            let st = &n.z.states[&hash];
            let balances: BTreeMap<String, i64> = st.balance.iter().filter(|(_, x)| **x != 0).map(|(a, x)| (a.to_string(), *x)).collect();
            m.balance.retain(|_, x| *x != 0);
            assert_eq!(m.balance, balances, "seed {} step {}", seed, step);
            let mut open: Vec<Open> = st.swaps.iter().map(|(i, l)| Open { id: i.into(), from: l.from.clone(), to: l.to.clone(), amount: l.amount, end: l.height, time: l.time, returns: l.returns }).collect();
            open.sort_by_key(|o| (o.returns, o.id.clone()));
            assert_eq!(m.open, open, "seed {} step {}", seed, step);
            last = hash.clone();
            models.insert(hash, m);
        }
    }
    println!("{:?}", seen);
    for k in ["payment", "lock", "claim", "given back", "returned", "reorganization"] { assert!(seen.get(k).copied().unwrap_or(0) >= 20, "{}: {:?}", k, seen); }
}

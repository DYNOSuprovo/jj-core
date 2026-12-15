// Name commit-reveal with deposits and grace (rules `nameCommitHeight`; design: core-notlar CONSENSUS-FIXES.md section 3).
// A new name needs a commitment (`isim-niyet`: hash of name + salt + sender, plus a locked deposit) mined K..=N blocks before the reveal's
// block, and the name must have been free at the commitment's height. The first valid reveal on the chain wins. A reveal for a name someone
// else holds is valid; its deposit comes back only for an honestly lost race (registered after the commitment, deposit at least the minimum),
// otherwise it burns. A reveal for the sender's own name is a renewal paid from the deposit; an unrevealed commitment's deposit burns after
// N blocks. A name expiring at or after nameCommitHeight stays taken for G more blocks (grace), renewable only by its owner.
// K, N, the deposit ratio and the per-sender limit come from the parameter schedule (rules `params`, defaults in chain::PARAMS).
// Supply invariant: supply = sum of balances + sum of locked deposits (checked after every block added here).
// Rules that need a block context use an in-memory chain with a tiny SHA-256 difficulty; the rest uses apply_tx on a state whose height is set directly.
// Run: cargo test --release --test name_commit_rules
use jj_core::chain::{apply_tx, find_work, min_name_deposit, name_commit_hash, name_price, payouts_sorted, tx_fee, Chain, Commit, Config, Name, State, MIN_FEE, NAME_YEAR, UNIT};
use jj_core::wallet::{account_from_seed, name_commit_tx, name_register_action, name_reveal_tx, name_tx, transfer_tx, transfer_tx_, Account, NameAction};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------- helpers (same style as tests/name_rules.rs)
const DIFF: i64 = 1;
/// default parameters (checked against chain::PARAMS in `parameter_schedule`)
const K: i64 = 3;
const N: i64 = 1440;
const G: i64 = 10_080;
const S1: &str = "00112233445566778899aabbccddeeff";
const S2: &str = "ffeeddccbbaa99887766554433221100";
const S3: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
/// price of "alice" (and of any 5+ character name)
const P: i64 = UNIT;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn chain(rules: Value) -> Chain { Chain::new_(Config::from_rules(&rules, DIFF)) }
fn config(rules: Value) -> Config { Config::from_rules(&rules, DIFF) }
fn on() -> Config { config(json!({ "nameCommitHeight": 1, "transferHeight": 1 })) }
fn salt(i: usize) -> String { format!("{:032x}", i) }
fn commit(a: &Account, name: &str, salt: &str, deposit: i64, seq: i64) -> Value { name_commit_tx(a, name, salt, deposit, MIN_FEE, seq, None) }
fn reveal(a: &Account, name: &str, salt: &str, seq: i64) -> Value { name_reveal_tx(a, name, salt, seq, None) }
fn locked(d: &State) -> i64 { d.commits.values().map(|c| c.deposit).sum() }
fn invariant(d: &State) { assert_eq!(d.supply, d.balance.values().sum::<i64>() + locked(d), "supply = balances + locked deposits (height {})", d.height); }
fn key(a: &Account, name: &str, salt: &str) -> (String, String) { (a.address.clone(), name_commit_hash(name, salt, &a.address)) }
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
/// adds a block (it must be accepted) and checks the supply invariant on its state
fn add_on(z: &mut Chain, parent: &str, miner: &str, txs: Vec<Value>) -> String {
    let b = block_on(z, parent, miner, txs);
    z.add_block(&b, i64::MAX).expect("block must be accepted");
    let h = b["hash"].as_str().unwrap().to_string();
    invariant(&z.states[&h]);
    h
}
fn mine(z: &mut Chain, miner: &str, txs: Vec<Value>) -> String { let tip = z.tip.clone(); add_on(z, &tip, miner, txs) }
/// a block on the tip that must be rejected with `err`
fn reject(z: &mut Chain, miner: &str, txs: Vec<Value>, err: &str) {
    let tip = z.tip.clone();
    let b = block_on(z, &tip, miner, txs);
    assert_eq!(z.add_block(&b, i64::MAX), Err(err));
}
fn state_with(height: i64, funded: &[(&Account, i64)]) -> State {
    let mut d = State::empty();
    d.height = height;
    for (a, m) in funded { d.balance.insert(a.address.clone(), *m); d.supply += m; }
    d
}
fn owner<'a>(d: &'a State, name: &str) -> Option<&'a str> { d.names.get(name).filter(|k| k.expiry >= d.height).map(|k| k.owner.as_str()) }
fn height(z: &Chain) -> i64 { z.height_at(&z.tip) }
fn bal(d: &State, a: &Account) -> i64 { d.balance.get(&a.address).copied().unwrap_or(0) }
/// supply invariant on a state built with apply_tx: commitment fees left the balances but no block paid them to a miner
fn invariant_fees(d: &State, fees: i64) { assert_eq!(d.supply, d.balance.values().sum::<i64>() + locked(d) + fees, "supply = balances + locked deposits + unpaid fees"); }

// ---------------------------------------------------------------- 1. the commitment kind exists only from nameCommitHeight; fee to the miner, deposit locked
#[test]
fn commit_kind_gating_fee_and_deposit() {
    let a = acct(1);
    let c = config(json!({ "nameCommitHeight": 10 }));
    let strict = config(json!({ "nameCommitHeight": 10, "feeHeight": 1 }));
    let mut d = state_with(9, &[(&a, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &c), Some("kind"), "before the height: unknown kind");
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &strict), Some("kind"), "before the height, strict: unknown kind");
    d.height = 10;
    assert_eq!(apply_tx(&mut d, &name_commit_tx(&a, "alice", S1, P, MIN_FEE - 1, 0, None), &c), Some("fee"));
    let custom = config(json!({ "nameCommitHeight": 10, "minFee": 500 }));
    assert_eq!(apply_tx(&mut d.clone(), &name_commit_tx(&a, "alice", S1, P, 499, 0, None), &custom), Some("fee"), "minFee from the rules");
    assert_eq!(apply_tx(&mut d.clone(), &name_commit_tx(&a, "alice", S1, P, 500, 0, None), &custom), None);
    // malformed fields
    let hash = name_commit_hash("alice", S1, &a.address);
    let raw = |ozet: Value, deposit: Option<Value>, extra: Option<(&str, Value)>| {
        let mut f = vec![("tur", json!("isim-niyet")), ("gon", json!(a.address)), ("ozet", ozet)];
        if let Some(m) = deposit { f.push(("depozito", m)); }
        f.push(("sira", json!(0)));
        f.push(("ucret", json!(MIN_FEE)));
        if let Some(e) = extra { f.push(e); }
        a.signed(f)
    };
    for bad in [json!("ABC"), json!(hash.to_uppercase()), json!(&hash[1..]), json!(7), Value::Null] {
        assert_eq!(apply_tx(&mut d.clone(), &raw(bad.clone(), Some(json!(P)), None), &c), Some("format"), "ozet {bad}");
    }
    for bad in [Some(json!(-1)), Some(json!(1.5)), Some(json!("100")), Some(Value::Null), None] {
        assert_eq!(apply_tx(&mut d.clone(), &raw(json!(hash), bad.clone(), None), &c), Some("amount"), "depozito {bad:?}");
    }
    assert_eq!(apply_tx(&mut d.clone(), &raw(json!(hash), Some(json!(P)), Some(("isim", json!("alice")))), &strict), Some("format"), "the name never travels with the commitment");
    // fee and deposit both come from the balance
    assert_eq!(apply_tx(&mut state_with(10, &[(&a, MIN_FEE + P - 1)]), &commit(&a, "alice", S1, P, 0), &c), Some("balance"));
    let mut exact = state_with(10, &[(&a, MIN_FEE + P)]);
    assert_eq!(apply_tx(&mut exact, &commit(&a, "alice", S1, P, 0), &c), None);
    assert_eq!(bal(&exact, &a), 0);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 2 * UNIT, 0), &strict), None);
    assert_eq!(bal(&d, &a), 10 * UNIT - MIN_FEE - 2 * UNIT);
    assert_eq!(d.commits[&key(&a, "alice", S1)], Commit { height: 10, deposit: 2 * UNIT, used: false });
    assert_eq!(tx_fee(&commit(&a, "alice", S1, P, 0)), MIN_FEE, "the fee goes to the miner; the deposit does not");

    // in blocks: the fee goes to the miner, the deposit stays in the supply; before the height the block is invalid
    let (a, m) = (acct(1), acct(2));
    let mut z = chain(json!({ "nameCommitHeight": 3 }));
    mine(&mut z, &a.address, vec![]);
    reject(&mut z, &m.address, vec![commit(&a, "alice", S1, P, 0)], "tx-kind");
    mine(&mut z, &m.address, vec![]);
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, 2 * UNIT, 0)]);
    let d = z.state();
    assert_eq!((bal(d, &a), bal(d, &m), d.supply, locked(d)), (5 * UNIT - MIN_FEE - 2 * UNIT, 2 * 5 * UNIT + MIN_FEE, 3 * 5 * UNIT, 2 * UNIT));
    // the block builder picks it up too
    assert_eq!(z.add_tx(&commit(&a, "bobby", S2, 0, 1)), None);
    let (cand, _) = z.candidate(&m.address, 200, 0);
    assert_eq!(cand["txler"].as_array().unwrap().len(), 1);
    assert_eq!(cand["odeme"][&m.address], json!(5 * UNIT + MIN_FEE));
}

// ---------------------------------------------------------------- 2. the commitment must be K..=N blocks older than the reveal's block
#[test]
fn reveal_age_bounds() {
    let a = acct(1);
    let c = on();
    let mut d = state_with(100, &[(&a, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &c), None);
    for (age, want) in [(0, Some("name-commit")), (K - 1, Some("name-commit")), (K, None), (N, None), (N + 1, Some("name-commit"))] {
        let mut e = d.clone();
        e.height = 100 + age;
        assert_eq!(apply_tx(&mut e, &reveal(&a, "alice", S1, 1), &c), want, "age {age}");
        assert_eq!(bal(&e, &a), 10 * UNIT - MIN_FEE - P, "the deposit pays the whole price, or stays locked");
        if want.is_none() {
            assert_eq!(owner(&e, "alice"), Some(a.address.as_str()));
            assert_eq!(e.names["alice"].expiry, 100 + age + NAME_YEAR);
            assert_eq!(e.commits[&key(&a, "alice", S1)], Commit { height: 100, deposit: 0, used: true });
            assert_eq!(e.supply, d.supply - P);
        } else {
            assert!(e.names.is_empty() && !e.commits[&key(&a, "alice", S1)].used, "a rejected reveal changes nothing");
        }
    }

    // the same in blocks: K - 1 rejected, K accepted
    let (a, m) = (acct(1), acct(2));
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, P, 0)]);                // 2
    for _ in 0..K - 1 { reject(&mut z, &m.address, vec![reveal(&a, "alice", S1, 1)], "tx-name-commit"); mine(&mut z, &m.address, vec![]); }
    assert_eq!(height(&z) + 1, 2 + K);
    mine(&mut z, &m.address, vec![reveal(&a, "alice", S1, 1)]);
    assert_eq!(owner(z.state(), "alice"), Some(a.address.as_str()));
}

// ---------------------------------------------------------------- 3. N in blocks: usable in block commit + N; an unused deposit burns at the end of block commit + N + 1, not before
#[test]
fn unused_deposit_burned_after_n_blocks() {
    let (a, m) = (acct(1), acct(2));
    let deposit = 2 * UNIT;
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, deposit, 0)]);          // 2
    while height(&z) < 2 + N - 1 { mine(&mut z, &m.address, vec![]); }
    let parent = z.tip.clone();
    let used = add_on(&mut z, &parent, &m.address, vec![reveal(&a, "alice", S1, 1)]);   // block commit + N: last usable
    assert_eq!(owner(&z.states[&used], "alice"), Some(a.address.as_str()));
    assert_eq!(bal(&z.states[&used], &a), 5 * UNIT - MIN_FEE - P, "deposit 2, price 1: one comes back");
    let unused = add_on(&mut z, &parent, &a.address, vec![]);                           // sibling without the reveal
    let d = &z.states[&unused];
    assert_eq!((locked(d), d.supply), (deposit, (2 + N) * 5 * UNIT), "not burned at commit + N");
    assert_eq!(z.add_block(&block_on(&z, &unused, &m.address, vec![reveal(&a, "alice", S1, 1)]), i64::MAX), Err("tx-name-commit"), "too old");
    let after = add_on(&mut z, &unused, &m.address, vec![]);                           // commit + N + 1
    let d = &z.states[&after];
    assert!(d.commits.is_empty(), "pruned");
    assert_eq!(d.supply, (2 + N + 1) * 5 * UNIT - deposit, "burned at commit + N + 1");
    assert_eq!(bal(d, &a), 2 * 5 * UNIT - MIN_FEE - deposit);
}

// ---------------------------------------------------------------- 4. a commitment is used once
#[test]
fn commitment_used_once() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &c), None);
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    assert!(d.commits.values().all(|x| x.used && x.deposit == 0));
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "alice", &b.address, MIN_FEE, 2, None), &c), None, "no waiting period before a transfer");
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 3), &c), Some("name-commit"), "the used commitment cannot be revealed again");
    assert_eq!(owner(&d, "alice"), Some(b.address.as_str()));
}

// ---------------------------------------------------------------- 5. at most nameCommitsPerSender (20) open commitments per sender
#[test]
fn open_commitments_per_sender_limited() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 100 * UNIT), (&b, 100 * UNIT)]);
    assert_eq!(c.param("nameCommitsPerSender", 10), 20);
    for i in 0..20 { assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(i), if i == 0 { P } else { 0 }, i as i64), &c), None, "commitment {i}"); }
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(20), 0, 20), &c), Some("too-many-commits"), "the 21st");
    assert_eq!(bal(&d, &a), 100 * UNIT - 20 * MIN_FEE - P, "the 21st paid nothing");
    assert_eq!(apply_tx(&mut d, &commit(&b, "alice", &salt(20), 0, 0), &c), None, "other senders are not affected");
    // a used commitment is no longer open
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", &salt(0), 20), &c), None);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(20), 0, 21), &c), None);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(21), 0, 22), &c), Some("too-many-commits"));
    // expired commitments are no longer open: at 10 + N + 1 only the one made at 13 counts
    d.height = 10 + N + 1;
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(21), 0, 22), &c), None);
    // the limit is a scheduled parameter
    let two = config(json!({ "nameCommitHeight": 1, "params": [{ "height": 1, "values": { "nameCommitsPerSender": 2 } }] }));
    let mut e = state_with(10, &[(&a, 10 * UNIT)]);
    for i in 0..2 { assert_eq!(apply_tx(&mut e, &commit(&a, "alice", &salt(i), 0, i as i64), &two), None); }
    assert_eq!(apply_tx(&mut e, &commit(&a, "alice", &salt(2), 0, 2), &two), Some("too-many-commits"));
}

// ---------------------------------------------------------------- 6. the same hash twice
#[test]
fn duplicate_commitment_hash() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &c), None);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 1), &c), Some("commit-exists"));
    // someone else copying the hash from the queue: accepted (the hash covers the sender, so the copy can never be revealed) and it does not block the owner
    let copy = b.signed(vec![("tur", json!("isim-niyet")), ("gon", json!(b.address)), ("ozet", json!(name_commit_hash("alice", S1, &a.address))), ("depozito", json!(P)), ("sira", json!(0)), ("ucret", json!(MIN_FEE))]);
    assert_eq!(apply_tx(&mut d, &copy, &c), None);
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&b, "alice", S1, 1), &c), Some("name-commit"));
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    assert_eq!(owner(&d, "alice"), Some(a.address.as_str()));
}

// ---------------------------------------------------------------- 7. the reveal must match name, salt and sender
#[test]
fn reveal_must_match_name_salt_and_sender() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &c), None);
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S2, 1), &c), Some("name-commit"), "wrong salt");
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alicf", S1, 1), &c), Some("name-commit"), "wrong name");
    assert_eq!(apply_tx(&mut d, &reveal(&b, "alice", S1, 0), &c), Some("name-commit"), "wrong sender");
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 1, None), &c), Some("name-commit"), "no salt");
    for bad in [json!(S1.to_uppercase()), json!(&S1[1..]), json!(format!("{S1}0")), json!(12), Value::Null] {
        let t = a.signed(vec![("tur", json!("isim")), ("gon", json!(a.address)), ("isim", json!("alice")), ("sira", json!(1)), ("tuz", bad.clone())]);
        assert_eq!(apply_tx(&mut d, &t, &c), Some("format"), "tuz {bad}");
    }
    assert!(d.names.is_empty() && d.seq[&a.address] == 1);
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    // strict rule: tuz is an allowed field of isim now
    let strict = config(json!({ "nameCommitHeight": 1, "feeHeight": 1 }));
    let mut e = state_with(10, &[(&a, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut e, &commit(&a, "bobby", S1, P, 0), &strict), None);
    e.height = 13;
    assert_eq!(apply_tx(&mut e, &reveal(&a, "bobby", S1, 1), &strict), None);
}

// ---------------------------------------------------------------- 8. deposit: minimum for a free name, remainder from the balance, excess refunded
#[test]
fn deposit_low_remainder_and_excess() {
    let a = acct(1);
    let c = on();
    assert_eq!(P, name_price("alice"));
    let least = min_name_deposit(P, 1000);
    assert_eq!(least, P / 10);
    let committed = |deposit: i64, balance: i64| -> State {
        let mut d = state_with(10, &[(&a, balance)]);
        assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, deposit, 0), &c), None);
        d.height = 13;
        d
    };
    // below the minimum: invalid, the commitment stays unused with its deposit (it burns later unless revealed for a taken name)
    let mut d = committed(least - 1, 10 * UNIT);
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), Some("deposit-low"));
    assert_eq!(d.commits[&key(&a, "alice", S1)], Commit { height: 10, deposit: least - 1, used: false });
    assert!(d.names.is_empty() && d.seq[&a.address] == 1);
    // exactly the minimum: the rest of the price comes from the balance, the price is burned
    let mut d = committed(least, 10 * UNIT);
    let supply = d.supply;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    assert_eq!((bal(&d, &a), d.supply, locked(&d)), (10 * UNIT - MIN_FEE - P, supply - P, 0));
    // the remainder must be covered by the balance
    let mut d = committed(least, MIN_FEE + least + (P - least) - 1);
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), Some("balance"));
    assert!(!d.commits[&key(&a, "alice", S1)].used);
    *d.balance.get_mut(&a.address).unwrap() += 1;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    assert_eq!(bal(&d, &a), 0);
    // more than the price: the excess comes back
    let mut d = committed(3 * UNIT, 10 * UNIT);
    assert_eq!(bal(&d, &a), 7 * UNIT - MIN_FEE);
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    assert_eq!(bal(&d, &a), 9 * UNIT - MIN_FEE);
    // a 1-character name (500 JJ) needs 50 JJ
    let mut d = state_with(10, &[(&a, 1000 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "x", S1, 50 * UNIT - 1, 0), &c), None);
    assert_eq!(apply_tx(&mut d, &commit(&a, "x", S2, 50 * UNIT, 1), &c), None);
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "x", S1, 2), &c), Some("deposit-low"));
    assert_eq!(apply_tx(&mut d, &reveal(&a, "x", S2, 2), &c), None);
    // the ratio is a scheduled parameter (basis points): 0 = no minimum, 10000 = the whole price
    for (bps, deposit, want) in [(0, 0, None), (10_000, P - 1, Some("deposit-low")), (10_000, P, None)] {
        let cfg = config(json!({ "nameCommitHeight": 1, "params": [{ "height": 13, "values": { "nameDepositBps": bps } }] }));
        let mut d = state_with(10, &[(&a, 10 * UNIT)]);
        assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, deposit, 0), &cfg), None);
        d.height = 13;
        assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &cfg), want, "bps {bps}, deposit {deposit}");
    }
}

// ---------------------------------------------------------------- 9. lost race: a name registered after the commitment; the reveal is valid, the deposit comes back, only the fee is gone
#[test]
fn lost_race_refunds_deposit() {
    let (a, b, c, m) = (acct(1), acct(2), acct(3), acct(4));
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    for x in [&a, &b, &c] { mine(&mut z, &x.address, vec![]); }                  // 1..3: 5 JJ each
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, P, 0), commit(&b, "alice", S2, 3 * UNIT, 0)]);   // 4
    mine(&mut z, &m.address, vec![commit(&c, "alice", S3, 2 * UNIT, 0)]);        // 5
    mine(&mut z, &m.address, vec![]);                                              // 6
    // 7: both reveals in one block, b first: b wins, a's reveal is valid and refunds a's deposit
    mine(&mut z, &m.address, vec![reveal(&b, "alice", S2, 1), reveal(&a, "alice", S1, 1)]);
    let d = z.state();
    assert_eq!(owner(d, "alice"), Some(b.address.as_str()));
    assert_eq!(d.names["alice"].expiry, 7 + NAME_YEAR);
    assert_eq!(bal(d, &a), 5 * UNIT - MIN_FEE);
    assert_eq!(bal(d, &b), 5 * UNIT - MIN_FEE - P, "deposit 3, price 1: two come back");
    assert_eq!(locked(d), 2 * UNIT, "c's deposit is still locked");
    // a later reveal is just as valid (accepted into the queue too) and changes nothing but c's balance
    let late = reveal(&c, "alice", S3, 1);
    assert_eq!(z.add_tx(&late), None);
    mine(&mut z, &m.address, vec![late]);                                         // 8
    let d = z.state();
    assert_eq!((owner(d, "alice"), d.names["alice"].expiry), (Some(b.address.as_str()), 7 + NAME_YEAR));
    assert_eq!((bal(d, &c), locked(d)), (5 * UNIT - MIN_FEE, 0));
    assert_eq!(d.supply, 8 * 5 * UNIT - P, "8 block rewards, one price burned");
}

// ---------------------------------------------------------------- 10. renewal: plain without a commitment, or a tuz reveal paid from the deposit
#[test]
fn renewal_plain_or_from_deposit() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &c), None);
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    assert_eq!(bal(&d, &a), 10 * UNIT - MIN_FEE - P);
    // plain renewal (no tuz): no commitment, no waiting
    d.height = 20;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 2, None), &c), None);
    assert_eq!((d.names["alice"].expiry, bal(&d, &a)), (13 + 2 * NAME_YEAR, 10 * UNIT - MIN_FEE - 2 * P));
    // the owner's tuz reveal is a renewal paid from the deposit, excess refunded
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S2, 3 * UNIT, 3), &c), None);
    d.height = 23;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S2, 4), &c), None);
    assert_eq!((d.names["alice"].expiry, bal(&d, &a)), (13 + 3 * NAME_YEAR, 10 * UNIT - 2 * MIN_FEE - 3 * P));
    // no minimum deposit for a renewal: the price comes from the balance
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S3, 0, 5), &c), None);
    d.height = 26;
    let mut poor = d.clone();
    poor.balance.insert(a.address.clone(), P - 1);
    assert_eq!(apply_tx(&mut poor, &reveal(&a, "alice", S3, 6), &c), Some("balance"));
    assert!(!poor.commits[&key(&a, "alice", S3)].used);
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S3, 6), &c), None);
    assert_eq!((d.names["alice"].expiry, bal(&d, &a)), (13 + 4 * NAME_YEAR, 10 * UNIT - 3 * MIN_FEE - 4 * P));
    assert_eq!(apply_tx(&mut d, &name_tx(&b, "alice", 0, None), &c), Some("name-commit"), "someone else needs a commitment");

    // a name registered before the height renews without a commitment; it expires after the height, so it gets grace (renewable by its
    // owner, from the old expiry); after the grace even its former owner needs a commitment
    let c = config(json!({ "nameCommitHeight": 100 }));
    let mut d = state_with(50, &[(&a, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "carol", 0, None), &c), None);
    assert_eq!((d.names["carol"].reg, d.names["carol"].prev_end), (-1, -1), "a record from before the height");
    d.height = 150;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "carol", 1, None), &c), None);
    assert_eq!(d.names["carol"].expiry, 50 + 2 * NAME_YEAR);
    d.height = 50 + 2 * NAME_YEAR + 1;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "carol", 2, None), &c), None, "in grace: the owner renews");
    assert_eq!(d.names["carol"].expiry, 50 + 3 * NAME_YEAR, "from the old expiry");
    d.height = 50 + 3 * NAME_YEAR + G + 1;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "carol", 3, None), &c), Some("name-commit"));
}

// ---------------------------------------------------------------- 11. reorg: the commitment block is dropped, so the deposit is back and the reveal is invalid
#[test]
fn reorg_dropping_commit_block_invalidates_reveal() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    let fork_point = mine(&mut z, &b.address, vec![]);                            // 2
    let ta = commit(&a, "alice", S1, 3 * UNIT, 0);
    let x3 = add_on(&mut z, &fork_point, &m.address, vec![ta.clone()]);
    assert_eq!((bal(&z.states[&x3], &a), locked(&z.states[&x3])), (5 * UNIT - MIN_FEE - 3 * UNIT, 3 * UNIT));
    let x4 = add_on(&mut z, &x3, &m.address, vec![]);
    let x5 = add_on(&mut z, &x4, &m.address, vec![]);
    let tr = reveal(&a, "alice", S1, 1);
    let x6 = add_on(&mut z, &x5, &m.address, vec![tr.clone()]);
    assert_eq!((z.tip.clone(), owner(z.state(), "alice")), (x6, Some(a.address.as_str())));
    // heavier fork without the commitment; a's seq 0 is used by a transfer there, so the reveal's seq (1) fits
    let mut y = add_on(&mut z, &fork_point, &b.address, vec![transfer_tx_(&a, &b.address, 1, 0, 0, None)]);
    for _ in 0..4 { y = add_on(&mut z, &y, &b.address, vec![]); }
    assert_eq!(z.tip, y, "heavier fork wins");
    let d = z.state();
    assert_eq!(owner(d, "alice"), None);
    assert!(d.commits.is_empty());
    assert_eq!(bal(d, &a), 5 * UNIT - 1, "neither the fee nor the deposit was taken on this fork");
    // the reveal went back to the queue but can no longer enter a block
    assert!(z.pending.iter().any(|t| t["imza"] == tr["imza"]));
    let (cand, _) = z.candidate(&m.address, 200, 0);
    assert_eq!(cand["txler"].as_array().unwrap().len(), 0);
    reject(&mut z, &m.address, vec![tr.clone()], "tx-name-commit");
    assert_eq!(z.add_tx(&tr), Some("name-commit"));
}

// ---------------------------------------------------------------- 12. supply invariant over a mixed sequence (checked after every block)
#[test]
fn supply_invariant_mixed_sequence() {
    let (a, b, c, m) = (acct(1), acct(2), acct(3), acct(4));
    let mut z = chain(json!({ "nameCommitHeight": 3, "transferHeight": 1, "params": [{ "height": 1, "values": { "nameCommitMaxAge": 8 } }] }));
    mine(&mut z, &a.address, vec![]);                                              // 1
    mine(&mut z, &b.address, vec![name_tx(&a, "old-name", 0, None)]);             // 2: before the height, one step
    mine(&mut z, &c.address, vec![commit(&a, "alice", S1, 2 * UNIT, 1), commit(&b, "alice", S2, P, 0)]);   // 3
    mine(&mut z, &m.address, vec![transfer_tx_(&b, &c.address, UNIT, MIN_FEE, 1, None), commit(&c, "bob-1", S3, 0, 0), commit(&c, "never", S1, 4 * UNIT, 1)]);   // 4
    mine(&mut z, &m.address, vec![name_tx(&a, "old-name", 2, None)]);             // 5: plain renewal
    mine(&mut z, &m.address, vec![reveal(&a, "alice", S1, 3), reveal(&b, "alice", S2, 2)]);   // 6: a wins (excess back), b refunded
    reject(&mut z, &m.address, vec![reveal(&c, "bob-1", S3, 2)], "tx-deposit-low");
    mine(&mut z, &m.address, vec![transfer_tx(&a, "alice", &c.address, MIN_FEE, 4, None), commit(&a, "old-name", S2, UNIT / 2, 5)]);   // 7
    for _ in 0..3 { mine(&mut z, &m.address, vec![]); }                            // 8..10
    mine(&mut z, &m.address, vec![reveal(&a, "old-name", S2, 6)]);                // 11: renewal, half from the deposit, half from the balance
    assert_eq!(z.state().names["old-name"].expiry, 2 + 3 * NAME_YEAR);
    let before = z.state().supply;
    assert_eq!(locked(z.state()), 4 * UNIT, "c's two unused commitments (0 and 4 JJ)");
    mine(&mut z, &m.address, vec![]);                                              // 12: age 8, still kept
    assert_eq!(locked(z.state()), 4 * UNIT);
    mine(&mut z, &m.address, vec![]);                                              // 13: age 9 > 8, burned
    let d = z.state();
    assert_eq!((locked(d), d.supply), (0, before + 2 * 5 * UNIT - 4 * UNIT));
    assert_eq!(owner(d, "alice"), Some(c.address.as_str()));
}

// ---------------------------------------------------------------- 13. the parameter schedule
#[test]
fn parameter_schedule() {
    let c = config(json!({}));
    assert!(c.check_params().is_ok());
    assert_eq!((c.param("nameCommitMinAge", 5), c.param("nameCommitMaxAge", 5), c.param("nameDepositBps", 5), c.param("nameCommitsPerSender", 5), c.param("nameGraceBlocks", 5)), (K, N, 1000, 20, G));
    let c = config(json!({ "params": [
        { "height": 200, "values": { "nameDepositBps": 500 } },
        { "height": 100, "values": { "nameCommitMinAge": 5, "nameDepositBps": 2000 } },
    ] }));
    assert!(c.check_params().is_ok());
    assert!(config(json!({ "params": [{ "height": 100, "values": { "nameGraceBlocks": 20_000 } }] })).check_params().is_ok());
    assert_eq!((c.param("nameCommitMinAge", 99), c.param("nameCommitMinAge", 100), c.param("nameCommitMinAge", 500)), (3, 5, 5), "entries are sorted; a value carries forward");
    assert_eq!((c.param("nameDepositBps", 99), c.param("nameDepositBps", 150), c.param("nameDepositBps", 200)), (1000, 2000, 500));
    for (bad, why) in [
        (json!([{ "height": 1, "values": { "blockTime": 5 } }]), "unknown"),
        (json!([{ "height": 1, "values": { "nameCommitMinAge": 0 } }]), "range"),
        (json!([{ "height": 1, "values": { "nameDepositBps": 10_001 } }]), "range"),
        (json!([{ "height": 1, "values": { "nameCommitsPerSender": 2.5 } }]), "integer"),
        (json!([{ "height": 1, "values": { "nameCommitMinAge": 10, "nameCommitMaxAge": 10 } }]), "min below max"),
        (json!([{ "height": 1, "values": { "nameCommitMaxAge": 3 } }]), "min below max with the default min"),
        (json!([{ "values": { "nameCommitMinAge": 4 } }]), "height"),
        (json!([{ "height": 1, "values": 4 }]), "values"),
        (json!([{ "height": 1, "values": { "nameGraceBlocks": 1440 } }]), "grace not above N"),
        (json!([{ "height": 1, "values": { "nameCommitMaxAge": 20_000, "nameGraceBlocks": 20_000 } }]), "grace not above N"),
        // per height fine (10081 > 10080, 1000001 > 1000000), but from height 5000 a reveal window of 1,000,000 blocks could hold a whole
        // earlier ownership that ended with the old grace: refused by the schedule-wide rule max(N) < min(G)
        (json!([{ "height": 0, "values": { "nameCommitMaxAge": 10_080, "nameGraceBlocks": 10_081 } }, { "height": 5000, "values": { "nameCommitMaxAge": 1_000_000, "nameGraceBlocks": 1_000_001 } }]), "schedule-wide"),
    ] {
        assert!(config(json!({ "params": bad })).check_params().is_err(), "{why}: {bad}");
    }

    // every rule reads its value at the height of the block being applied
    let (a, m) = (acct(1), acct(2));
    let mut z = chain(json!({ "nameCommitHeight": 1, "params": [{ "height": 5, "values": { "nameCommitMinAge": 5 } }, { "height": 12, "values": { "nameCommitMaxAge": 6 } }] }));
    assert!(z.config.check_params().is_ok());
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, P, 0), commit(&a, "later", S2, 2 * UNIT, 1)]);   // 2
    mine(&mut z, &m.address, vec![]);
    mine(&mut z, &m.address, vec![]);                                              // 4
    reject(&mut z, &m.address, vec![reveal(&a, "alice", S1, 2)], "tx-name-commit");   // block 5: age 3, K is 5 there
    mine(&mut z, &m.address, vec![]);                                              // 5
    mine(&mut z, &m.address, vec![]);                                              // 6
    mine(&mut z, &m.address, vec![reveal(&a, "alice", S1, 2)]);                   // 7: age 5
    while height(&z) < 11 { mine(&mut z, &m.address, vec![]); }
    assert_eq!(locked(z.state()), 2 * UNIT, "age 9 is fine while N is 1440");
    mine(&mut z, &m.address, vec![]);                                              // 12: N becomes 6, age 10: burned
    assert_eq!(locked(z.state()), 0);
}

// ---------------------------------------------------------------- 15. grace: after its expiry a name stays taken for G blocks; only its owner can renew it
/// A owns "alice": committed at 10, registered at 13; expiry E = 13 + NAME_YEAR
fn alice_registered(a: &Account, others: &[&Account]) -> State {
    let mut funded: Vec<(&Account, i64)> = vec![(a, 10 * UNIT)];
    for o in others { funded.push((o, 10 * UNIT)); }
    let mut d = state_with(10, &funded);
    assert_eq!(apply_tx(&mut d, &commit(a, "alice", S1, P, 0), &on()), None);
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(a, "alice", S1, 1), &on()), None);
    assert_eq!((d.names["alice"].reg, d.names["alice"].prev_end), (13, -1));
    d
}
const E: i64 = 13 + NAME_YEAR;

#[test]
fn grace_period() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let d = alice_registered(&a, &[&b]);
    let k = d.names["alice"].clone();
    // resolves through the grace, free after it
    for (h, taken) in [(E, true), (E + 1, true), (E + G, true), (E + G + 1, false)] { assert_eq!(jj_core::chain::name_taken(&k, &c, h), taken, "height {h}"); }
    // only the owner renews, counted from the old expiry
    let mut e = d.clone();
    e.height = E + 5;
    assert_eq!(apply_tx(&mut e, &name_tx(&b, "alice", 0, None), &c), Some("name-commit"));
    assert_eq!(apply_tx(&mut e, &name_tx(&a, "alice", 2, None), &c), None);
    assert_eq!((e.names["alice"].expiry, e.names["alice"].reg), (E + NAME_YEAR, 13));
    invariant_fees(&e, MIN_FEE);
    // a transfer in grace is refused like on an expired name
    let mut e = d.clone();
    e.height = E + 1;
    assert_eq!(apply_tx(&mut e, &transfer_tx(&a, "alice", &b.address, MIN_FEE, 2, None), &c), Some("name-owner"));
    // someone else's reveal in grace takes the "taken" path: valid, nothing registered, deposit burned (A registered long before the commitment)
    assert_eq!(apply_tx(&mut e, &commit(&b, "alice", S2, P, 0), &c), None);
    e.height = E + 4;
    let supply = e.supply;
    assert_eq!(apply_tx(&mut e, &reveal(&b, "alice", S2, 1), &c), None);
    assert_eq!((owner_any(&e, "alice"), e.supply, bal(&e, &b)), (a.address.as_str(), supply - P, 10 * UNIT - MIN_FEE - P));
    invariant_fees(&e, 2 * MIN_FEE);
    // free from E + G + 1: a commitment made then registers, and the new record remembers where the old ownership ended
    let mut e = d.clone();
    e.height = E + G + 1;
    assert_eq!(apply_tx(&mut e, &commit(&b, "alice", S2, P, 0), &c), None);
    e.height = E + G + 4;
    assert_eq!(apply_tx(&mut e, &reveal(&b, "alice", S2, 1), &c), None);
    let r = &e.names["alice"];
    assert_eq!((r.owner.as_str(), r.reg, r.prev_end, r.expiry), (b.address.as_str(), E + G + 4, E + G, E + G + 4 + NAME_YEAR));
    invariant_fees(&e, 2 * MIN_FEE);
}
fn owner_any<'a>(d: &'a State, name: &str) -> &'a str { d.names[name].owner.as_str() }

// ---------------------------------------------------------------- 16. a commitment made while the name was taken never registers it
#[test]
fn commitment_while_taken_burns_after_grace() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = alice_registered(&a, &[&b]);
    d.height = E + G - 5;                                                          // still in grace
    assert_eq!(apply_tx(&mut d, &commit(&b, "alice", S2, 3 * UNIT, 0), &c), None);
    d.height = E + G + 1;                                                          // free now, but not at the commitment
    let supply = d.supply;
    assert_eq!(apply_tx(&mut d, &reveal(&b, "alice", S2, 1), &c), None, "valid");
    assert_eq!(owner_any(&d, "alice"), a.address.as_str(), "nothing registered");
    assert!(!jj_core::chain::name_taken(&d.names["alice"], &c, d.height));
    assert_eq!((d.supply, bal(&d, &b)), (supply - 3 * UNIT, 10 * UNIT - MIN_FEE - 3 * UNIT), "deposit burned");
    assert!(d.commits[&key(&b, "alice", S2)].used);
    invariant_fees(&d, 2 * MIN_FEE);
}

// ---------------------------------------------------------------- 16b. an ambush written while the name was owned burns even when the name changes hands
#[test]
fn commitment_while_taken_burns_when_someone_else_registers_later() {
    let (a, x, y) = (acct(1), acct(2), acct(3));
    let c = on();
    let mut d = alice_registered(&a, &[&x, &y]);
    d.height = E + G - 5;                                                          // alice is still in grace: X lies in wait
    assert_eq!(apply_tx(&mut d, &commit(&x, "alice", S2, P, 0), &c), None);
    d.height = E + G + 1;                                                          // grace over: Y commits fairly
    assert_eq!(apply_tx(&mut d, &commit(&y, "alice", S3, P, 0), &c), None);
    d.height = E + G + 4;
    assert_eq!(apply_tx(&mut d, &reveal(&y, "alice", S3, 1), &c), None);          // Y registers: reg > X's commitment height
    assert_eq!(owner_any(&d, "alice"), y.address.as_str());
    assert!(d.names["alice"].prev_end >= E + G - 5, "the previous ownership covered X's commitment");
    d.height = E + G + 5;
    let supply = d.supply;
    assert_eq!(apply_tx(&mut d, &reveal(&x, "alice", S2, 1), &c), None, "valid");
    assert_eq!((d.supply, bal(&d, &x)), (supply - P, 10 * UNIT - MIN_FEE - P), "an ambush is not a lost race: burned");
    assert_eq!(owner_any(&d, "alice"), y.address.as_str());
}

// ---------------------------------------------------------------- 17. refund only for an honestly lost race with a sufficient deposit
#[test]
fn refund_only_for_honest_lost_race() {
    let (a, b, x, y) = (acct(1), acct(2), acct(3), acct(4));
    let c = on();
    let least = min_name_deposit(P, 1000);
    let mut d = state_with(20, &[(&a, 10 * UNIT), (&b, 10 * UNIT), (&x, 10 * UNIT), (&y, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &c), None);       // 20
    assert_eq!(apply_tx(&mut d, &commit(&b, "alice", S2, P, 0), &c), None);       // 20: honest, sufficient
    assert_eq!(apply_tx(&mut d, &commit(&x, "alice", S3, least - 1, 0), &c), None);   // 20: honest, below the minimum
    d.height = 25;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);          // A registers at 25 > 20
    assert_eq!(apply_tx(&mut d, &commit(&y, "alice", S1, P, 0), &c), None);       // 25: same block as the registration
    d.height = 28;
    let supply = d.supply;
    assert_eq!(apply_tx(&mut d, &reveal(&b, "alice", S2, 1), &c), None);
    assert_eq!(bal(&d, &b), 10 * UNIT - MIN_FEE, "lost race: refunded");
    assert_eq!(apply_tx(&mut d, &reveal(&x, "alice", S3, 1), &c), None);
    assert_eq!(bal(&d, &x), 10 * UNIT - MIN_FEE - (least - 1), "deposit below the minimum: burned");
    assert_eq!(apply_tx(&mut d, &reveal(&y, "alice", S1, 1), &c), None);
    assert_eq!(bal(&d, &y), 10 * UNIT - MIN_FEE - P, "c == reg counts as not free: burned");
    assert_eq!(d.supply, supply - (least - 1) - P);
    assert_eq!(owner_any(&d, "alice"), a.address.as_str());
    invariant_fees(&d, 4 * MIN_FEE);
}

// ---------------------------------------------------------------- 17b. the last height of the previous ownership is not free, the next one is
#[test]
fn lost_race_starts_one_block_after_the_previous_ownership() {
    let (a, x, y, w) = (acct(1), acct(2), acct(3), acct(4));
    let c = on();
    let mut d = alice_registered(&a, &[&x, &y, &w]);
    d.height = E + G;                                                              // the last covered height
    assert_eq!(apply_tx(&mut d, &commit(&x, "alice", S1, P, 0), &c), None);
    d.height = E + G + 1;                                                          // the first free height
    assert_eq!(apply_tx(&mut d, &commit(&y, "alice", S2, P, 0), &c), None);
    assert_eq!(apply_tx(&mut d, &commit(&w, "alice", S3, P, 0), &c), None);
    d.height = E + G + 4;
    assert_eq!(apply_tx(&mut d, &reveal(&y, "alice", S2, 1), &c), None);
    assert_eq!((owner_any(&d, "alice"), d.names["alice"].prev_end), (y.address.as_str(), E + G));
    d.height = E + G + 5;
    let supply = d.supply;
    assert_eq!(apply_tx(&mut d, &reveal(&x, "alice", S1, 1), &c), None);
    assert_eq!((bal(&d, &x), d.supply), (10 * UNIT - MIN_FEE - P, supply - P), "c == prev_end: burned");
    assert_eq!(apply_tx(&mut d, &reveal(&w, "alice", S3, 1), &c), None);
    assert_eq!((bal(&d, &w), d.supply), (10 * UNIT - MIN_FEE, supply - P), "c == prev_end + 1: refunded");
    invariant_fees(&d, 4 * MIN_FEE);
}

#[test]
fn name_free_at_boundaries() {
    let c = on();
    let k = Name { owner: acct(1).address, expiry: 100 + NAME_YEAR, reg: 100, prev_end: 50 };
    let end = 100 + NAME_YEAR + G;
    for (at, free) in [(49, false), (50, false), (51, true), (99, true), (100, false), (101, false), (end - 1, false), (end, false), (end + 1, true)] {
        assert_eq!(jj_core::chain::name_free_at(Some(&k), &c, at, at + K), free, "commitment at {at}");
    }
    assert!(jj_core::chain::name_free_at(None, &c, 50, 50 + K), "never registered");
}

// ---------------------------------------------------------------- 18. an ambusher on an owned name: the owner renews, the ambusher's deposit burns
#[test]
fn ambush_on_owned_name_burns() {
    let (a, x) = (acct(1), acct(2));
    let c = on();
    let mut d = alice_registered(&a, &[&x]);
    d.height = E - 2;
    assert_eq!(apply_tx(&mut d, &commit(&x, "alice", S2, 5 * UNIT, 0), &c), None);
    d.height = E - 1;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 2, None), &c), None);      // the owner renews
    d.height = E + 1;
    let supply = d.supply;
    assert_eq!(apply_tx(&mut d, &reveal(&x, "alice", S2, 1), &c), None);
    assert_eq!((owner_any(&d, "alice"), d.supply), (a.address.as_str(), supply - 5 * UNIT));
    assert_eq!(bal(&d, &x), 10 * UNIT - MIN_FEE - 5 * UNIT);
    invariant_fees(&d, 2 * MIN_FEE);
}

// ---------------------------------------------------------------- 19. expiries before nameCommitHeight get no grace
#[test]
fn expiry_before_activation_has_no_grace() {
    let (a, b) = (acct(1), acct(2));
    let activation = 600_000;
    let c = config(json!({ "nameCommitHeight": activation }));
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 0, None), &c), None);      // old rules, expiry 10 + NAME_YEAR < activation
    let k = d.names["alice"].clone();
    assert!(!jj_core::chain::name_taken(&k, &c, 10 + NAME_YEAR + 1), "no grace: nothing comes back to life");
    d.height = activation + 1;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 1, None), &c), Some("name-commit"), "the former owner needs a commitment");
    assert_eq!(apply_tx(&mut d, &commit(&b, "alice", S1, P, 0), &c), None);
    d.height = activation + 4;
    assert_eq!(apply_tx(&mut d, &reveal(&b, "alice", S1, 1), &c), None);
    let r = &d.names["alice"];
    assert_eq!((r.owner.as_str(), r.reg, r.prev_end), (b.address.as_str(), activation + 4, 10 + NAME_YEAR), "prev_end: the old expiry, no grace");
    invariant_fees(&d, MIN_FEE);
}

// ---------------------------------------------------------------- 20. a reorg across a registration restores reg and prev_end
#[test]
fn reorg_restores_registration_record() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    let fork_point = mine(&mut z, &b.address, vec![]);                            // 2
    let mut x = add_on(&mut z, &fork_point, &m.address, vec![commit(&a, "alice", S1, P, 0)]);
    for _ in 0..2 { x = add_on(&mut z, &x, &m.address, vec![]); }
    x = add_on(&mut z, &x, &m.address, vec![reveal(&a, "alice", S1, 1)]);         // 6
    let mine_a = z.state().names["alice"].clone();
    assert_eq!((mine_a.owner.as_str(), mine_a.reg, mine_a.prev_end), (a.address.as_str(), 6, -1));
    let mut y = add_on(&mut z, &fork_point, &m.address, vec![commit(&b, "alice", S2, P, 0)]);
    for _ in 0..3 { y = add_on(&mut z, &y, &m.address, vec![]); }
    y = add_on(&mut z, &y, &m.address, vec![reveal(&b, "alice", S2, 1)]);         // 7
    assert_eq!(z.tip, y);
    let r = &z.state().names["alice"];
    assert_eq!((r.owner.as_str(), r.reg, r.prev_end), (b.address.as_str(), 7, -1));
    for _ in 0..2 { x = add_on(&mut z, &x, &m.address, vec![]); }                 // 8: back to A's fork
    assert_eq!(z.tip, x);
    assert_eq!(z.state().names["alice"], Name { expiry: 6 + NAME_YEAR, ..mine_a });
}

// ---------------------------------------------------------------- 21. the wallet decides from the node's answer: no commitment for a name someone else holds
#[test]
fn wallet_name_register_action() {
    let me = acct(1).address;
    let other = acct(2).address;
    assert_eq!(name_register_action(&json!({ "isim": "alice", "bos": true, "fiyat": P }), &me), NameAction::Register);
    assert_eq!(name_register_action(&json!({ "isim": "alice", "sahip": me, "bitis": 900 }), &me), NameAction::Renew, "ours, live or in grace");
    assert_eq!(name_register_action(&json!({ "isim": "alice", "sahip": other, "bitis": 900 }), &me), NameAction::Taken { owner: other.clone(), expiry: 900, free_from: 901 });
    assert_eq!(name_register_action(&json!({ "isim": "alice", "sahip": other, "bitis": 900, "ekSureSonu": 900 + G }), &me), NameAction::Taken { owner: other, expiry: 900, free_from: 901 + G });
}

// ---------------------------------------------------------------- 14. without nameCommitHeight nothing changes
#[test]
fn without_name_commit_height_nothing_changes() {
    let (a, b) = (acct(1), acct(2));
    for rules in [json!({}), json!({ "feeHeight": 1 })] {
        let c = config(rules.clone());
        assert_eq!(c.name_commit_height, None);
        let strict = rules.get("feeHeight").is_some();
        let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
        assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, P, 0), &c), Some("kind"), "{rules}");
        // a name with a salt: the old rules ignore unknown fields when not strict, reject them when strict
        assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 0), &c), if strict { Some("format") } else { None }, "{rules}");
        assert_eq!(apply_tx(&mut d, &name_tx(&b, "bobby", 0, None), &c), None, "one-step registration, {rules}");
        assert!(d.commits.is_empty());
    }
    // a key of 0 counts as unset, like every other height
    assert_eq!(config(json!({ "nameCommitHeight": 0 })).name_commit_height, None);

    // the same blocks verify identically on a chain whose rule is far in the future
    let m = acct(3);
    let mut old = chain(json!({ "transferHeight": 1 }));
    let mut new = chain(json!({ "transferHeight": 1, "nameCommitHeight": 1_000_000 }));
    let script: Vec<(&Account, Vec<Value>)> = vec![
        (&a, vec![]), (&b, vec![]),
        (&m, vec![name_tx(&a, "alice", 0, None), name_tx(&b, "bobby", 0, None)]),
        (&m, vec![transfer_tx(&a, "alice", &b.address, MIN_FEE, 1, None), transfer_tx_(&b, &a.address, UNIT, 0, 1, None)]),
        (&m, vec![name_tx(&b, "alice", 2, None)]),
    ];
    for (miner, txs) in script {
        let blk = block_on(&old, &old.tip.clone(), &miner.address, txs);
        assert_eq!(old.add_block(&blk, i64::MAX), Ok(()));
        assert_eq!(new.add_block(&blk, i64::MAX), Ok(()));
    }
    assert_eq!(old.tip, new.tip);
    let (x, y) = (old.state(), new.state());
    assert_eq!((&x.balance, &x.seq, &x.names, x.supply), (&y.balance, &y.seq, &y.names, y.supply));
    assert!(y.commits.is_empty());
    // a block rejected by the old rules is rejected the same way
    let both = block_on(&old, &old.tip.clone(), &m.address, vec![name_tx(&a, "carol", 2, None), name_tx(&b, "carol", 3, None)]);
    assert_eq!(old.add_block(&both, i64::MAX), Err("tx-name-taken"));
    assert_eq!(new.add_block(&both, i64::MAX), Err("tx-name-taken"));
    let commitment = block_on(&old, &old.tip.clone(), &m.address, vec![commit(&a, "dave1", S1, P, 2)]);
    assert_eq!(old.add_block(&commitment, i64::MAX), Err("tx-kind"));
    assert_eq!(new.add_block(&commitment, i64::MAX), Err("tx-kind"));
}

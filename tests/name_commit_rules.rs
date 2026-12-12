// Name commit-reveal (rules `nameCommitHeight`; design: core-notlar CONSENSUS-FIXES.md section 3).
// A new name needs a commitment (`isim-niyet`, hash of name + salt + sender) mined K..=N blocks before the reveal's block; a fresh
// registration stays provisional for W blocks, during which a reveal with an older commitment takes it (the previous owner is refunded).
// Rules that need a block context use an in-memory chain with a tiny SHA-256 difficulty; the rest uses apply_tx on a state whose height is set directly.
// Run: cargo test --release --test name_commit_rules
use jj_core::chain::{apply_tx, find_work, name_commit_hash, name_price, payouts_sorted, tx_fee, Chain, Config, State, MIN_FEE, NAME_COMMIT_LIMIT, NAME_COMMIT_MAX_AGE as N,
    NAME_COMMIT_MIN_AGE as K, NAME_CONTEST_WINDOW as W, NAME_YEAR, UNIT};
use jj_core::wallet::{account_from_seed, name_commit_tx, name_reveal_tx, name_tx, transfer_tx, transfer_tx_, Account};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------- helpers (same style as tests/name_rules.rs)
const DIFF: i64 = 1;
const S1: &str = "00112233445566778899aabbccddeeff";
const S2: &str = "ffeeddccbbaa99887766554433221100";
const S3: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
const S4: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn chain(rules: Value) -> Chain { Chain::new_(Config::from_rules(&rules, DIFF)) }
fn config(rules: Value) -> Config { Config::from_rules(&rules, DIFF) }
fn on() -> Config { config(json!({ "nameCommitHeight": 1, "transferHeight": 1 })) }
fn salt(i: usize) -> String { format!("{:032x}", i) }
fn commit(a: &Account, name: &str, salt: &str, seq: i64) -> Value { name_commit_tx(a, name, salt, MIN_FEE, seq, None) }
fn reveal(a: &Account, name: &str, salt: &str, seq: i64) -> Value { name_reveal_tx(a, name, salt, seq, None) }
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
fn add_on(z: &mut Chain, parent: &str, miner: &str, txs: Vec<Value>) -> String {
    let b = block_on(z, parent, miner, txs);
    z.add_block(&b, i64::MAX).expect("block must be accepted");
    b["hash"].as_str().unwrap().to_string()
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
fn height(z: &Chain) -> i64 { z.height_[&z.tip] }

// ---------------------------------------------------------------- 1. the commitment kind exists only from nameCommitHeight; it pays at least minFee to the miner
#[test]
fn commit_kind_gating_and_fee() {
    let a = acct(1);
    let c = config(json!({ "nameCommitHeight": 10 }));
    let strict = config(json!({ "nameCommitHeight": 10, "feeHeight": 1 }));
    let mut d = state_with(9, &[(&a, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &c), Some("kind"), "before the height: unknown kind");
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &strict), Some("kind"), "before the height, strict: unknown kind");
    d.height = 10;
    assert_eq!(apply_tx(&mut d, &name_commit_tx(&a, "alice", S1, MIN_FEE - 1, 0, None), &c), Some("fee"));
    let custom = config(json!({ "nameCommitHeight": 10, "minFee": 500 }));
    assert_eq!(apply_tx(&mut d.clone(), &name_commit_tx(&a, "alice", S1, 499, 0, None), &custom), Some("fee"), "minFee from the rules");
    assert_eq!(apply_tx(&mut d.clone(), &name_commit_tx(&a, "alice", S1, 500, 0, None), &custom), None);
    assert_eq!(apply_tx(&mut state_with(10, &[(&a, MIN_FEE - 1)]), &commit(&a, "alice", S1, 0), &c), Some("balance"));
    // malformed hash, extra field (strict)
    let raw = |ozet: Value, extra: Option<(&str, Value)>| {
        let mut f = vec![("tur", json!("isim-niyet")), ("gon", json!(a.address)), ("ozet", ozet), ("sira", json!(0)), ("ucret", json!(MIN_FEE))];
        if let Some(e) = extra { f.push(e); }
        a.signed(f)
    };
    for bad in [json!("ABC"), json!(name_commit_hash("alice", S1, &a.address).to_uppercase()), json!(&name_commit_hash("alice", S1, &a.address)[1..]), json!(7), Value::Null] {
        assert_eq!(apply_tx(&mut d.clone(), &raw(bad.clone(), None), &c), Some("format"), "ozet {bad}");
    }
    assert_eq!(apply_tx(&mut d.clone(), &raw(json!(name_commit_hash("alice", S1, &a.address)), Some(("isim", json!("alice")))), &strict), Some("format"), "the name never travels with the commitment");
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &strict), None);
    assert_eq!(d.balance[&a.address], 10 * UNIT - MIN_FEE);
    assert_eq!(d.commits.len(), 1);
    assert_eq!(tx_fee(&commit(&a, "alice", S1, 0)), MIN_FEE);

    // in a block: the fee goes to the miner; before the height the block is invalid
    let (a, m) = (acct(1), acct(2));
    let mut z = chain(json!({ "nameCommitHeight": 3 }));
    mine(&mut z, &a.address, vec![]);
    reject(&mut z, &m.address, vec![commit(&a, "alice", S1, 0)], "tx-kind");
    mine(&mut z, &m.address, vec![]);
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, 0)]);
    let d = z.state();
    assert_eq!((d.balance[&a.address], d.balance[&m.address], d.supply), (5 * UNIT - MIN_FEE, 2 * 5 * UNIT + MIN_FEE, 3 * 5 * UNIT));
    // the block builder picks it up too
    assert_eq!(z.add_tx(&commit(&a, "bobby", S2, 1)), None);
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
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &c), None);
    for (age, want) in [(0, Some("name-commit")), (K - 1, Some("name-commit")), (K, None), (N, None), (N + 1, Some("name-commit"))] {
        let mut e = d.clone();
        e.height = 100 + age;
        assert_eq!(apply_tx(&mut e, &reveal(&a, "alice", S1, 1), &c), want, "age {age}");
        if want.is_none() {
            assert_eq!(owner(&e, "alice"), Some(a.address.as_str()));
            assert_eq!(e.names["alice"].expiry, 100 + age + NAME_YEAR);
            assert_eq!(e.balance[&a.address], 10 * UNIT - MIN_FEE - name_price("alice"));
        } else {
            assert!(e.names.is_empty() && e.balance[&a.address] == 10 * UNIT - MIN_FEE, "a rejected reveal changes nothing");
        }
    }

    // the same in blocks: K - 1 rejected, K accepted
    let (a, m) = (acct(1), acct(2));
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, 0)]);                   // 2
    for _ in 0..K - 1 { reject(&mut z, &m.address, vec![reveal(&a, "alice", S1, 1)], "tx-name-commit"); mine(&mut z, &m.address, vec![]); }
    assert_eq!(height(&z) + 1, 2 + K);
    mine(&mut z, &m.address, vec![reveal(&a, "alice", S1, 1)]);
    assert_eq!(owner(z.state(), "alice"), Some(a.address.as_str()));
}

// ---------------------------------------------------------------- 3. N in blocks: a commitment is usable in block commit+N, pruned at its end
#[test]
fn commitments_pruned_after_n_blocks() {
    let (a, m) = (acct(1), acct(2));
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, 0)]);                   // 2
    while height(&z) < 2 + N - 1 { mine(&mut z, &m.address, vec![]); }
    assert_eq!(z.state().commits.len(), 1, "still kept at the end of block commit + N - 1");
    let parent = z.tip.clone();
    let used = add_on(&mut z, &parent, &m.address, vec![reveal(&a, "alice", S1, 1)]);   // block commit + N: last usable
    assert_eq!(owner(&z.states[&used], "alice"), Some(a.address.as_str()));
    let unused = add_on(&mut z, &parent, &a.address, vec![]);                           // sibling without the reveal
    assert!(z.states[&unused].commits.is_empty(), "pruned at the end of block commit + N");
    assert_eq!(z.add_block(&block_on(&z, &unused, &m.address, vec![reveal(&a, "alice", S1, 1)]), i64::MAX), Err("tx-name-commit"), "too old");
}

// ---------------------------------------------------------------- 4. a commitment is used once
#[test]
fn commitment_used_once() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &c), None);
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    assert!(d.commits.values().all(|x| x.used));
    d.height = 13 + W + 1;                                                          // final
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "alice", &b.address, MIN_FEE, 2, None), &c), None);
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 3), &c), Some("name-commit"), "the used commitment cannot register the name again");
    assert_eq!(owner(&d, "alice"), Some(b.address.as_str()));
}

// ---------------------------------------------------------------- 5. at most 20 open commitments per sender
#[test]
fn open_commitments_per_sender_limited() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 100 * UNIT), (&b, 100 * UNIT)]);
    assert_eq!(NAME_COMMIT_LIMIT, 20);
    for i in 0..20 { assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(i), i as i64), &c), None, "commitment {i}"); }
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(20), 20), &c), Some("too-many-commits"), "the 21st");
    assert_eq!(d.balance[&a.address], 100 * UNIT - 20 * MIN_FEE, "the 21st paid nothing");
    assert_eq!(apply_tx(&mut d, &commit(&b, "alice", &salt(20), 0), &c), None, "other senders are not affected");
    // a used commitment is no longer open
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", &salt(0), 20), &c), None);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(20), 21), &c), None);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(21), 22), &c), Some("too-many-commits"));
    // expired commitments are no longer open: at 10 + N + 1 only the one made at 13 counts
    d.height = 10 + N + 1;
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", &salt(21), 22), &c), None);
}

// ---------------------------------------------------------------- 6. the same hash twice
#[test]
fn duplicate_commitment_hash() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &c), None);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 1), &c), Some("commit-exists"));
    // someone else copying the hash from the queue: accepted (the hash covers the sender, so the copy can never be revealed) and it does not block the owner
    let copy = b.signed(vec![("tur", json!("isim-niyet")), ("gon", json!(b.address)), ("ozet", json!(name_commit_hash("alice", S1, &a.address))), ("sira", json!(0)), ("ucret", json!(MIN_FEE))]);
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
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &c), None);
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
    assert_eq!(apply_tx(&mut e, &commit(&a, "bobby", S1, 0), &strict), None);
    e.height = 13;
    assert_eq!(apply_tx(&mut e, &reveal(&a, "bobby", S1, 1), &strict), None);
}

// ---------------------------------------------------------------- 8. renewal: no commitment, no salt, not while provisional
#[test]
fn renewal_without_commitment() {
    let (a, b) = (acct(1), acct(2));
    let c = on();
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &c), None);
    d.height = 13;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 1), &c), None);
    d.height = 13 + W;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 2, None), &c), Some("name-provisional"), "no renewal inside the contest window");
    d.height = 13 + W + 1;
    assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S2, 2), &c), Some("format"), "a renewal has one form: without tuz");
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 2, None), &c), None);
    assert_eq!(d.names["alice"].expiry, 13 + 2 * NAME_YEAR);
    assert_eq!(d.balance[&a.address], 10 * UNIT - MIN_FEE - 2 * name_price("alice"));
    assert_eq!(apply_tx(&mut d, &name_tx(&b, "alice", 0, None), &c), Some("name-commit"), "someone else needs a commitment (and would get name-taken)");

    // a name registered before the height renews without a commitment; once expired, even its former owner needs one
    let c = config(json!({ "nameCommitHeight": 100 }));
    let mut d = state_with(50, &[(&a, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "carol", 0, None), &c), None);
    d.height = 150;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "carol", 1, None), &c), None);
    assert_eq!(d.names["carol"].expiry, 50 + 2 * NAME_YEAR);
    d.height = 50 + 2 * NAME_YEAR + 1;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "carol", 2, None), &c), Some("name-commit"));
}

// ---------------------------------------------------------------- 9. contest window: an older commitment takes a provisional name, with an exact refund
#[test]
fn contest_window_older_commitment_wins() {
    let (a, b, c, e, m) = (acct(1), acct(2), acct(3), acct(4), acct(5));
    let price = name_price("prized");
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    for x in [&a, &b, &c, &e] { mine(&mut z, &x.address, vec![]); }                // 1..4: 5 JJ each
    // block 5: e (index 0), a (index 1), b (index 2); block 6: c. Oldest to youngest: e, a, b, c
    mine(&mut z, &m.address, vec![commit(&e, "prized", S4, 0), commit(&a, "prized", S1, 0), commit(&b, "prized", S2, 0)]);
    mine(&mut z, &m.address, vec![commit(&c, "prized", S3, 0)]);
    mine(&mut z, &m.address, vec![]);
    mine(&mut z, &m.address, vec![reveal(&b, "prized", S2, 1)]);                  // 8: b provisional through block 8 + W
    assert_eq!(owner(z.state(), "prized"), Some(b.address.as_str()));
    assert_eq!(z.state().provisional["prized"].until, 8 + W);
    reject(&mut z, &m.address, vec![reveal(&c, "prized", S3, 1)], "tx-name-taken");                 // younger commitment loses
    mine(&mut z, &m.address, vec![reveal(&a, "prized", S1, 1)]);                  // 9: same block, smaller index: a wins
    let d = z.state();
    assert_eq!(owner(d, "prized"), Some(a.address.as_str()));
    assert_eq!(d.names["prized"].expiry, 9 + NAME_YEAR);
    assert_eq!(d.balance[&a.address], 5 * UNIT - MIN_FEE - price);
    assert_eq!(d.balance[&b.address], 5 * UNIT - MIN_FEE, "b gets its price back, not the commitment fee");
    assert_eq!(d.supply, d.balance.values().sum::<i64>());
    assert_eq!(d.supply, 9 * 5 * UNIT - price, "9 block rewards, exactly one price burned");
    assert_eq!(d.provisional["prized"].until, 9 + W, "the new owner's window starts at its reveal");
    reject(&mut z, &m.address, vec![reveal(&c, "prized", S3, 1)], "tx-name-taken");
    // b cannot come back with its used commitment
    reject(&mut z, &m.address, vec![reveal(&b, "prized", S2, 2)], "tx-name-commit");
    while height(&z) < 9 + W - 1 { mine(&mut z, &m.address, vec![]); }
    assert!(z.state().provisional.contains_key("prized"));
    mine(&mut z, &m.address, vec![]);                                              // block 9 + W: last contest block
    assert!(z.state().provisional.is_empty(), "dropped at the end of the window");
    // after the window the claim is final, even against the oldest commitment
    reject(&mut z, &m.address, vec![reveal(&e, "prized", S4, 1)], "tx-name-taken");
    assert_eq!(z.add_tx(&reveal(&e, "prized", S4, 1)), Some("name-taken"));
    assert_eq!(owner(z.state(), "prized"), Some(a.address.as_str()));

    // within the window (in the last contest block) the oldest commitment still wins
    let mut z2 = chain(json!({ "nameCommitHeight": 1 }));
    for x in [&a, &e] { mine(&mut z2, &x.address, vec![]); }
    mine(&mut z2, &m.address, vec![commit(&e, "prized", S4, 0), commit(&a, "prized", S1, 0)]);   // 3
    for _ in 0..K - 1 { mine(&mut z2, &m.address, vec![]); }
    mine(&mut z2, &m.address, vec![reveal(&a, "prized", S1, 1)]);                 // 6
    while height(&z2) < 6 + W - 1 { mine(&mut z2, &m.address, vec![]); }
    mine(&mut z2, &m.address, vec![reveal(&e, "prized", S4, 1)]);                 // 6 + W
    assert_eq!(owner(z2.state(), "prized"), Some(e.address.as_str()));
    assert_eq!(z2.state().balance[&a.address], 5 * UNIT - MIN_FEE);
}

// ---------------------------------------------------------------- 10. a provisional name cannot be transferred
#[test]
fn transfer_of_provisional_name_rejected() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "nameCommitHeight": 1, "transferHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &m.address, vec![commit(&a, "alice", S1, 0)]);                   // 2
    for _ in 0..K - 1 { mine(&mut z, &m.address, vec![]); }
    mine(&mut z, &m.address, vec![reveal(&a, "alice", S1, 1)]);                   // 5: provisional through 5 + W
    let give = transfer_tx(&a, "alice", &b.address, MIN_FEE, 2, None);
    assert_eq!(z.add_tx(&give), Some("name-provisional"));
    reject(&mut z, &m.address, vec![give.clone()], "tx-name-provisional");
    while height(&z) < 5 + W - 1 { mine(&mut z, &m.address, vec![]); }
    reject(&mut z, &m.address, vec![give.clone()], "tx-name-provisional");        // block 5 + W: still provisional
    mine(&mut z, &m.address, vec![]);
    assert_eq!(z.add_tx(&give), None);
    mine(&mut z, &m.address, vec![give]);
    assert_eq!(owner(z.state(), "alice"), Some(b.address.as_str()));
}

// ---------------------------------------------------------------- 11. reorg: a reveal whose commitment is on the abandoned fork is invalid
#[test]
fn reorg_dropping_commit_block_invalidates_reveal() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &a.address, vec![]);
    let fork_point = mine(&mut z, &b.address, vec![]);                            // 2
    let ta = commit(&a, "alice", S1, 0);
    let x3 = add_on(&mut z, &fork_point, &m.address, vec![ta.clone()]);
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
    assert!(d.commits.is_empty() && d.provisional.is_empty());
    assert_eq!(d.balance[&a.address], 5 * UNIT - 1, "neither the fee nor the price was paid on this fork");
    // the reveal went back to the queue but can no longer enter a block
    assert!(z.pending.iter().any(|t| t["imza"] == tr["imza"]));
    let (cand, _) = z.candidate(&m.address, 200, 0);
    assert_eq!(cand["txler"].as_array().unwrap().len(), 0);
    reject(&mut z, &m.address, vec![tr.clone()], "tx-name-commit");
    assert_eq!(z.add_tx(&tr), Some("name-commit"));
}

// ---------------------------------------------------------------- 12. without nameCommitHeight nothing changes
#[test]
fn without_name_commit_height_nothing_changes() {
    let (a, b) = (acct(1), acct(2));
    for rules in [json!({}), json!({ "feeHeight": 1 })] {
        let c = config(rules.clone());
        assert_eq!(c.name_commit_height, None);
        let strict = rules.get("feeHeight").is_some();
        let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
        assert_eq!(apply_tx(&mut d, &commit(&a, "alice", S1, 0), &c), Some("kind"), "{rules}");
        // a name with a salt: the old rules ignore unknown fields when not strict, reject them when strict
        assert_eq!(apply_tx(&mut d, &reveal(&a, "alice", S1, 0), &c), if strict { Some("format") } else { None }, "{rules}");
        assert_eq!(apply_tx(&mut d, &name_tx(&b, "bobby", 0, None), &c), None, "one-step registration, {rules}");
        assert!(d.commits.is_empty() && d.provisional.is_empty());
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
    assert!(y.commits.is_empty() && y.provisional.is_empty());
    // a block rejected by the old rules is rejected the same way
    let both = block_on(&old, &old.tip.clone(), &m.address, vec![name_tx(&a, "carol", 2, None), name_tx(&b, "carol", 3, None)]);
    assert_eq!(old.add_block(&both, i64::MAX), Err("tx-name-taken"));
    assert_eq!(new.add_block(&both, i64::MAX), Err("tx-name-taken"));
    let commitment = block_on(&old, &old.tip.clone(), &m.address, vec![commit(&a, "dave1", S1, 2)]);
    assert_eq!(old.add_block(&commitment, i64::MAX), Err("tx-kind"));
    assert_eq!(new.add_block(&commitment, i64::MAX), Err("tx-kind"));
}

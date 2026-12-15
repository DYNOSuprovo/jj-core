// Name rules, Namecoin-style (TEST-PLAN.md section 2 "Namecoin", section 0.1).
// Rules that need a block context use an in-memory chain with a tiny SHA-256 difficulty; expiry (one year = NAME_YEAR blocks) is
// tested through apply_tx on a state whose height is set directly, exactly as add_block sets it before applying a block's txs.
// Run: cargo test --release --test name_rules
use jj_core::chain::{apply_tx, find_work, name_price, payouts_sorted, tx_fee, Chain, Config, Name, State, MIN_FEE, NAME_YEAR, UNIT};
use jj_core::wallet::{account_from_seed, name_commit_tx, name_reveal_tx, name_tx, transfer_tx, Account};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------- helpers (each integration test file is its own crate)
const DIFF: i64 = 1;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn chain(rules: Value) -> Chain { Chain::new_(Config::from_rules(&rules, DIFF)) }
fn config(rules: Value) -> Config { Config::from_rules(&rules, DIFF) }
/// Builds a block on `parent` holding exactly `txs` with the correct payout list, and finds its proof of work.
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
fn add_on(z: &mut Chain, parent: &str, miner: &str, txs: Vec<Value>) -> String {
    let b = block_on(z, parent, miner, txs);
    z.add_block(&b, i64::MAX).expect("block must be accepted");
    b["hash"].as_str().unwrap().to_string()
}
fn mine(z: &mut Chain, miner: &str, txs: Vec<Value>) -> String { let tip = z.tip.clone(); add_on(z, &tip, miner, txs) }
fn state_with(height: i64, funded: &[(&Account, i64)]) -> State {
    let mut d = State::empty();
    d.height = height;
    for (a, m) in funded { d.balance.insert(a.address.clone(), *m); d.supply += m; }
    d
}
fn owner<'a>(d: &'a State, name: &str) -> Option<&'a str> { d.names.get(name).filter(|k| k.expiry >= d.height).map(|k| k.owner.as_str()) }

// ---------------------------------------------------------------- 1. a live name cannot be registered twice
#[test]
fn duplicate_registration_of_live_name_rejected() {
    let (a, b, m) = (acct(1), acct(2), acct(3));
    let mut z = chain(json!({}));
    mine(&mut z, &a.address, vec![]);
    mine(&mut z, &b.address, vec![]);
    mine(&mut z, &m.address, vec![name_tx(&a, "alice", 0, None)]);
    assert_eq!(owner(z.state(), "alice"), Some(a.address.as_str()));
    let second = name_tx(&b, "alice", 0, None);
    assert_eq!(z.add_tx(&second), Some("name-taken"));
    let tip = z.tip.clone();
    assert_eq!(z.add_block(&block_on(&z, &tip, &m.address, vec![second]), i64::MAX), Err("tx-name-taken"));
    // two registrations of one free name inside the same block: the second makes the block invalid
    let both = vec![name_tx(&a, "bobby", 1, None), name_tx(&b, "bobby", 0, None)];
    assert_eq!(z.add_block(&block_on(&z, &tip, &m.address, both), i64::MAX), Err("tx-name-taken"));
    assert_eq!(z.state().names.get("bobby"), None);
    assert_eq!(*z.state().balance.get(&b.address).unwrap(), 5 * UNIT, "the loser paid nothing");
}

// ---------------------------------------------------------------- 2. renewal by the owner extends from the old expiry
#[test]
fn owner_renewal_extends_from_old_expiry() {
    let a = acct(1);
    let cfg = config(json!({}));
    let mut d = state_with(10, &[(&a, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 0, None), &cfg), None);
    assert_eq!(d.names["alice"], Name { owner: a.address.clone(), expiry: 10 + NAME_YEAR, reg: -1, prev_end: -1 });
    d.height = 1000;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 1, None), &cfg), None);
    assert_eq!(d.names["alice"].expiry, 10 + 2 * NAME_YEAR, "renewal adds a year to the old expiry, not to the current height");
    // renewing on the very last live block still counts as a renewal
    d.height = 10 + 2 * NAME_YEAR;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 2, None), &cfg), None);
    assert_eq!(d.names["alice"].expiry, 10 + 3 * NAME_YEAR);
    // each renewal pays the full price and burns it
    assert_eq!((d.balance[&a.address], d.supply), (7 * UNIT, 7 * UNIT));
}

// ---------------------------------------------------------------- 3. after expiry the name is free for anyone
#[test]
fn expired_name_is_free_for_someone_else() {
    let (a, b) = (acct(1), acct(2));
    let cfg = config(json!({ "transferHeight": 1 }));
    let mut d = state_with(10, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 0, None), &cfg), None);
    let end = 10 + NAME_YEAR;
    d.height = end; // last live block (expiry is inclusive)
    assert_eq!(apply_tx(&mut d, &name_tx(&b, "alice", 0, None), &cfg), Some("name-taken"));
    d.height = end + 1;
    // the former owner can no longer transfer it
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "alice", &b.address, MIN_FEE, 1, None), &cfg), Some("name-owner"));
    assert_eq!(apply_tx(&mut d, &name_tx(&b, "alice", 0, None), &cfg), None);
    assert_eq!(d.names["alice"], Name { owner: b.address.clone(), expiry: end + 1 + NAME_YEAR, reg: -1, prev_end: -1 }, "a fresh registration counts from the current height");
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 1, None), &cfg), Some("name-taken"), "the former owner lost it");

    // the former owner re-registering their own expired name gets a fresh year, not old expiry + year
    let mut d = state_with(10, &[(&a, 10 * UNIT)]);
    apply_tx(&mut d, &name_tx(&a, "alice", 0, None), &cfg);
    d.height = end + 5;
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 1, None), &cfg), None);
    assert_eq!(d.names["alice"].expiry, end + 5 + NAME_YEAR);
}

// ---------------------------------------------------------------- 4. invalid names
#[test]
fn invalid_names_rejected_with_name_format() {
    let a = acct(1);
    let cfg = config(json!({}));
    let bad = ["", "Alice", "ALICE", "aLice", "al ice", " alice", "alice ", "-alice", "alice-", "-", "a_b", "a.b", "a/b", "a@b", "al\u{e7}e", "\u{430}lice",
        "alice\n", "a\u{0}b", "\u{1F600}", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" /* 33 */];
    for n in bad {
        let mut d = state_with(1, &[(&a, 1000 * UNIT)]);
        assert_eq!(apply_tx(&mut d, &name_tx(&a, n, 0, None), &cfg), Some("name-format"), "name {n:?}");
        assert!(d.names.is_empty() && d.seq.is_empty() && d.balance[&a.address] == 1000 * UNIT, "rejected name {n:?} changed the state");
    }
    // a name that is not a text, or no name field at all
    for v in [json!(12), Value::Null, json!(["alice"])] {
        let t = a.signed(vec![("tur", json!("isim")), ("gon", json!(a.address)), ("isim", v.clone()), ("sira", json!(0))]);
        assert_eq!(apply_tx(&mut state_with(1, &[(&a, 1000 * UNIT)]), &t, &cfg), Some("name-format"), "isim {v}");
    }
    let t = a.signed(vec![("tur", json!("isim")), ("gon", json!(a.address)), ("sira", json!(0))]);
    assert_eq!(apply_tx(&mut state_with(1, &[(&a, 1000 * UNIT)]), &t, &cfg), Some("name-format"));
    // edge cases that ARE valid: 1 and 32 characters, digits, inner and double hyphens
    for n in ["a", "0", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "a-b", "a--b", "9lives", "xn--e1afmkfd"] {
        let mut d = state_with(1, &[(&a, 1000 * UNIT)]);
        assert_eq!(apply_tx(&mut d, &name_tx(&a, n, 0, None), &cfg), None, "name {n:?} should be valid");
    }
}

// ---------------------------------------------------------------- 5. price by length, charged and burned
#[test]
fn name_price_by_length_charged_and_burned() {
    let a = acct(1);
    let cfg = config(json!({}));
    let table = [("a", 500), ("ab", 100), ("abc", 20), ("abcd", 5), ("abcde", 1), ("abcdef", 1), ("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 1)];
    for (n, jj) in table {
        let price = jj * UNIT;
        assert_eq!(name_price(n), price, "{n}");
        // one unit short: rejected, nothing changes
        let mut d = state_with(1, &[(&a, price - 1)]);
        assert_eq!(apply_tx(&mut d, &name_tx(&a, n, 0, None), &cfg), Some("balance"), "{n}");
        assert!(d.names.is_empty() && d.supply == price - 1);
        // exactly the price: the whole balance is burned (removed from supply, paid to nobody)
        let mut d = state_with(1, &[(&a, price)]);
        assert_eq!(apply_tx(&mut d, &name_tx(&a, n, 0, None), &cfg), None, "{n}");
        assert_eq!((d.balance[&a.address], d.supply), (0, 0), "{n}");
        assert_eq!(d.balance.values().sum::<i64>(), d.supply);
    }
}

// ---------------------------------------------------------------- 6. name transfer (devir): only by the owner, only from transferHeight
#[test]
fn name_transfer_only_by_owner_and_after_transfer_height() {
    let (a, b, c) = (acct(1), acct(2), acct(3));
    let cfg = config(json!({ "transferHeight": 100 }));
    let mut d = state_with(50, &[(&a, 10 * UNIT), (&b, 10 * UNIT)]);
    assert_eq!(apply_tx(&mut d, &name_tx(&a, "alice", 0, None), &cfg), None);
    let expiry = d.names["alice"].expiry;
    d.height = 99;
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "alice", &b.address, MIN_FEE, 1, None), &cfg), Some("kind"), "before transferHeight devir does not exist");
    d.height = 100;
    assert_eq!(apply_tx(&mut d, &transfer_tx(&b, "alice", &c.address, MIN_FEE, 0, None), &cfg), Some("name-owner"), "not the owner");
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "nobody", &c.address, MIN_FEE, 1, None), &cfg), Some("name-owner"), "unregistered name");
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "alice", &c.address, MIN_FEE - 1, 1, None), &cfg), Some("fee"), "devir always pays minFee");
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "alice", "not-an-address", MIN_FEE, 1, None), &cfg), Some("format"));
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "alice", &b.address, MIN_FEE, 1, None), &cfg), None);
    assert_eq!(d.names["alice"], Name { owner: b.address.clone(), expiry, reg: -1, prev_end: -1 }, "owner changes, expiry does not");
    assert_eq!(d.balance[&a.address], 9 * UNIT - MIN_FEE);
    assert_eq!(apply_tx(&mut d, &transfer_tx(&a, "alice", &c.address, MIN_FEE, 2, None), &cfg), Some("name-owner"), "the old owner cannot transfer it again");
    // the new owner can renew it
    assert_eq!(apply_tx(&mut d, &name_tx(&b, "alice", 0, None), &cfg), None);
    assert_eq!(d.names["alice"].expiry, expiry + NAME_YEAR);
}

// ---------------------------------------------------------------- 7. reorg: the losing fork's registration disappears
#[test]
fn reorg_moves_name_to_winning_fork_owner() {
    let (a, b) = (acct(1), acct(2));
    let mut z = chain(json!({}));
    mine(&mut z, &a.address, vec![]);
    let fork_point = mine(&mut z, &b.address, vec![]);
    let ta = name_tx(&a, "alpha", 0, None);
    let x3 = add_on(&mut z, &fork_point, &a.address, vec![ta.clone()]);
    assert_eq!((z.tip.clone(), owner(z.state(), "alpha")), (x3.clone(), Some(a.address.as_str())));
    // competing fork: same height first (equal work, the first seen block stays tip), then one block longer
    let y3 = add_on(&mut z, &fork_point, &b.address, vec![name_tx(&b, "alpha", 0, None)]);
    assert_eq!(z.tip, x3, "equal work: first seen stays");
    let y4 = add_on(&mut z, &y3, &b.address, vec![]);
    assert_eq!(z.tip, y4, "heavier fork wins");
    let d = z.state();
    assert_eq!(owner(d, "alpha"), Some(b.address.as_str()));
    assert_eq!(d.balance[&a.address], 5 * UNIT, "A's burn on the losing fork is undone");
    assert_eq!(d.balance[&b.address], 3 * 5 * UNIT - UNIT);
    assert_eq!(d.supply, d.balance.values().sum::<i64>());
    // A's tx went back to the queue but can no longer enter a block
    assert!(z.pending.iter().any(|t| t["imza"] == ta["imza"]));
    let (cand, _) = z.candidate(&a.address, 200, 0);
    assert_eq!(cand["txler"].as_array().unwrap().len(), 0);
    assert_eq!(z.add_tx(&name_tx(&a, "alpha", 0, None)), Some("name-taken"));
}

// ---------------------------------------------------------------- 8. name front-running (TEST-PLAN 0, #1)
// Threat: a name tx carries the name in clear ({tur: "isim", gon, isim, sira, imza}) and waits in the public queue (/pending).
// Whoever sees it can send their own registration of the same name; the block's miner chooses which txs enter and in what order
// (consensus does not enforce fee_order), so a miner simply includes its own tx and leaves the victim's out. The victim's tx then
// fails with name-taken. The attacker pays only the burn price, holds the name for a year and can sell it to the victim.
// Without the `nameCommitHeight` rule this still works (first test). With it (commit-reveal, as Namecoin's name_new + name_firstupdate),
// a registration needs a commitment (hash of name + salt + sender, with a deposit) mined K blocks earlier, so a name seen in the queue
// cannot be taken by someone without an older commitment. Accepted risk (CONSENSUS-FIXES.md section 3): a miner that already holds an older
// commitment for the same name can put its reveal first; holding such a commitment costs a burned deposit (>= price / 10) per N blocks.
#[test]
fn name_front_running_possible_without_name_commit_height() {
    let (victim, attacker) = (acct(1), acct(2));
    let mut z = chain(json!({}));
    mine(&mut z, &victim.address, vec![]);
    mine(&mut z, &attacker.address, vec![]);
    let wanted = name_tx(&victim, "myshop", 0, None);
    assert_eq!(z.add_tx(&wanted), None, "victim's registration is valid and public in the queue");
    // the attacker reads the name from the queue and registers it first in the block it mines
    let seen = z.pending.iter().find_map(|t| t["isim"].as_str()).unwrap().to_string();
    let stolen = name_tx(&attacker, &seen, 0, None);
    let tip = z.tip.clone();
    assert_eq!(z.add_block(&block_on(&z, &tip, &attacker.address, vec![stolen.clone(), wanted.clone()]), i64::MAX), Err("tx-name-taken"),
        "including both is invalid, so the miner just drops the victim's tx");
    mine(&mut z, &attacker.address, vec![stolen]);
    assert_eq!(z.add_tx(&wanted), Some("name-taken"));
    assert_eq!(owner(z.state(), "myshop"), Some(attacker.address.as_str()), "old rules: the front-runner keeps the name");
}

#[test]
fn name_front_running_should_not_be_possible() {
    let (victim, attacker, honest) = (acct(1), acct(2), acct(3));
    let (salt, attacker_salt) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
    let price = name_price("myshop");
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &victim.address, vec![]);                                                              // 1
    mine(&mut z, &attacker.address, vec![]);                                                            // 2
    let commitment = name_commit_tx(&victim, "myshop", salt, price, MIN_FEE, 0, None);
    assert!(!commitment.to_string().contains("myshop"), "the commitment does not show the name");
    mine(&mut z, &honest.address, vec![commitment]);                                                    // 3
    mine(&mut z, &honest.address, vec![]);                                                              // 4
    mine(&mut z, &honest.address, vec![]);                                                              // 5
    let wanted = name_reveal_tx(&victim, "myshop", salt, 1, None);
    assert_eq!(z.add_tx(&wanted), None, "victim's reveal (commitment 3 blocks deep) is valid and public in the queue");
    let seen = z.pending.iter().find_map(|t| t["isim"].as_str()).unwrap().to_string();
    // copying the name without a commitment fails
    assert_eq!(z.add_tx(&name_tx(&attacker, &seen, 0, None)), Some("name-commit"));
    // a fresh commitment is K blocks too young: the victim's reveal is in the next block
    let late = name_commit_tx(&attacker, &seen, attacker_salt, price, MIN_FEE, 0, None);
    mine(&mut z, &honest.address, vec![late, wanted]);                                                  // 6
    assert_eq!(owner(z.state(), "myshop"), Some(victim.address.as_str()));
    mine(&mut z, &honest.address, vec![]);                                                              // 7
    mine(&mut z, &honest.address, vec![]);                                                              // 8
    // the attacker's reveal is still valid but registers nothing; its commitment is not older than the victim's registration
    // (same block: c == reg counts as not an honestly lost race), so its deposit is burned
    mine(&mut z, &honest.address, vec![name_reveal_tx(&attacker, &seen, attacker_salt, 1, None)]);      // 9
    let d = z.state();
    assert_eq!(owner(d, "myshop"), Some(victim.address.as_str()));
    assert_eq!(d.balance[&attacker.address], 5 * UNIT - MIN_FEE - price);
    assert_eq!(d.balance[&victim.address], 5 * UNIT - MIN_FEE - price);
    assert_eq!(d.supply, d.balance.values().sum::<i64>() + d.commits.values().map(|c| c.deposit).sum::<i64>());
}

// Accepted risk: a miner holding an older (or equally old) commitment for the same name puts its own reveal first in the block it mines.
#[test]
fn name_front_running_by_miner_with_older_commitment_is_accepted_risk() {
    let (victim, attacker) = (acct(1), acct(2));
    let (salt, attacker_salt) = ("0123456789abcdef0123456789abcdef", "fedcba9876543210fedcba9876543210");
    let price = name_price("myshop");
    let mut z = chain(json!({ "nameCommitHeight": 1 }));
    mine(&mut z, &victim.address, vec![]);                                                              // 1
    mine(&mut z, &attacker.address, vec![]);                                                            // 2
    // 3: the attacker's ambush commitment (minimum deposit, a tenth of the price) is at least as old as the victim's
    mine(&mut z, &attacker.address, vec![name_commit_tx(&attacker, "myshop", attacker_salt, price / 10, MIN_FEE, 0, None), name_commit_tx(&victim, "myshop", salt, price, MIN_FEE, 0, None)]);
    mine(&mut z, &attacker.address, vec![]);                                                            // 4
    mine(&mut z, &attacker.address, vec![]);                                                            // 5
    let wanted = name_reveal_tx(&victim, "myshop", salt, 1, None);
    assert_eq!(z.add_tx(&wanted), None);
    mine(&mut z, &attacker.address, vec![name_reveal_tx(&attacker, "myshop", attacker_salt, 1, None), wanted]);   // 6
    let d = z.state();
    assert_eq!(owner(d, "myshop"), Some(attacker.address.as_str()), "the first valid reveal in the block wins");
    assert_eq!(d.balance[&victim.address], 5 * UNIT - MIN_FEE, "the victim's reveal is valid: deposit refunded, only the fee lost");
    assert_eq!(d.supply, d.balance.values().sum::<i64>() + d.commits.values().map(|c| c.deposit).sum::<i64>());
}

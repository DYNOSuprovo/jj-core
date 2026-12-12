// Block finality ("kilit") rules of Chain (TEST-PLAN.md section 3a, section 0 #2 and #4; FEATURES.md F264-F266, F069).
// A finality vote is an ed25519 signature by a member's identity over the text "kilit|" + block hash
// (same as tests/e2e/lib/protocol.mjs finalitySig). Chain::finality counts distinct valid member votes and locks the block
// when valid * 3 > members * 2.
//
// Members: Chain uses config.finality_members, which Config::from_rules reads from the rules key "finalityMembers".
// The node does NOT use that key: Node::finality_check (src/node.rs ~483-495) overwrites config.finality_members with
// Node::members(h) (addresses whose "mesaj" probe score in the state before h is >= THRESHOLD, and only if there are at least
// finality_min of them) before every call. So "finalityMembers" in rules.json has no effect on a running node (F069).
// Node::members is private and needs a running node, so this file can only show the Chain side; the node side is documented here.
// Also node-level and not reachable from Chain: add_sig dedups only per (hash, address); finality_sign signs once per height.
//
// Blocks use the old SHA-256 rule with difficulty 1 (no timed rule), so every block adds the same work (2^1) and
// "heavier" simply means "more blocks".
//
// Run: cargo test --release --test finality_rules -- --nocapture       known defects: ... -- --ignored
use jj_core::chain::{find_work, payouts_sorted, tx_fee, Chain, Config};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------- helpers (each integration test file is its own crate)
const DIFF: i64 = 1;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn miner() -> Account { acct(1) }
/// `n` finality members (seeds 100, 101, ...)
fn members(n: usize) -> Vec<Account> { (0..n).map(|i| acct(100 + i as u8)).collect() }
fn chain_with(m: &[Account]) -> Chain {
    let list: Vec<String> = m.iter().map(|a| a.address.clone()).collect();
    Chain::new_(Config::from_rules(&json!({ "finalityMembers": list }), DIFF))
}
/// a finality vote: { adres, imza } with imza = sign("kilit|" + hash)
fn vote(a: &Account, h: &str) -> Value { json!({ "adres": a.address, "imza": a.sign_(format!("kilit|{}", h).as_bytes()) }) }
fn votes(signers: &[&Account], h: &str) -> Value { Value::Array(signers.iter().map(|a| vote(a, h)).collect()) }
fn all_votes(m: &[Account], h: &str) -> Value { Value::Array(m.iter().map(|a| vote(a, h)).collect()) }

/// Builds a block on `parent` with the correct payout list and finds its proof of work.
fn block_on(z: &Chain, parent: &str, who: &str) -> Value {
    let height = z.height_[parent] + 1;
    let txs: Vec<Value> = vec![];
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, who, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = Map::new();
    b.insert("yukseklik".into(), json!(height));
    b.insert("onceki".into(), json!(parent));
    b.insert("kazan".into(), json!(who));
    b.insert("zorluk".into(), json!(z.config.difficulty));
    b.insert("txler".into(), Value::Array(txs));
    b.insert("odeme".into(), Value::Object(payouts));
    b.insert("nonce".into(), json!(0));
    let mut b = Value::Object(b);
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}
fn hash_of(b: &Value) -> String { b["hash"].as_str().unwrap().to_string() }
fn add_on(z: &mut Chain, parent: &str, who: &str) -> String {
    let b = block_on(z, parent, who);
    z.add_block(&b, i64::MAX).expect("block must be accepted");
    hash_of(&b)
}
fn add_on_root(z: &mut Chain, who: &str) -> String { let root = z.root.clone(); add_on(z, &root, who) }
/// `n` blocks on `parent`; returns their hashes in order
fn branch(z: &mut Chain, parent: &str, who: &str, n: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut p = parent.to_string();
    for _ in 0..n { p = add_on(z, &p, who); out.push(p.clone()); }
    out
}
fn short(h: &str) -> &str { &h[..10.min(h.len())] }

// ---------------------------------------------------------------- 1. the 2/3 threshold: valid * 3 > members * 2
/// one fresh chain with one block; `signers` of the `n` members vote for it
fn threshold_case(n: usize, signers: usize) -> bool {
    let m = members(n);
    let mut z = chain_with(&m);
    let h = add_on_root(&mut z, &miner().address);
    let s: Vec<&Account> = m.iter().take(signers).collect();
    let ok = z.finality(&h, &votes(&s, &h));
    assert_eq!(z.finality_votes.contains(&h), ok, "finality_votes follows the result");
    assert_eq!(z.finalized_height, if ok { 1 } else { 0 });
    ok
}

#[test]
fn two_thirds_threshold_is_strictly_more_than_two_thirds() {
    // (members, signers, expected) with expected = signers * 3 > members * 2
    let cases = [
        (1, 0, false), (1, 1, true),
        (2, 1, false), (2, 2, true),
        (3, 1, false), (3, 2, false), (3, 3, true),          // exactly 2/3 is not enough
        (4, 2, false), (4, 3, true),                          // 9 > 8
        (5, 3, false), (5, 4, true),                          // 9 <= 10, 12 > 10
        (6, 4, false), (6, 5, true),                          // exactly 2/3 (12 = 12) is not enough
        (7, 4, false), (7, 5, true),                          // 15 > 14
        (9, 6, false), (9, 7, true),
    ];
    for (n, s, expected) in cases {
        assert_eq!(s * 3 > n * 2, expected, "table itself: {} of {}", s, n);
        assert_eq!(threshold_case(n, s), expected, "{} of {} members", s, n);
    }
}

#[test]
fn no_members_means_no_finality() {
    // without members (rules key absent) nothing can be finalized, whatever is sent
    let mut z = Chain::new_(Config::from_rules(&json!({}), DIFF));
    assert!(z.config.finality_members.is_empty());
    let h = add_on_root(&mut z, &miner().address);
    let m = members(3);
    assert!(!z.finality(&h, &all_votes(&m, &h)), "votes by non-members, empty member list");
    assert!(!z.finality(&h, &json!([])));
    assert_eq!((z.finalized_height, z.finality_tip.clone()), (0, None));
    assert!(z.finality_votes.is_empty());
}

#[test]
fn finality_members_rule_key_is_read_by_chain_config() {
    // F069, Chain side: Config::from_rules reads "finalityMembers" in order and Chain::finality uses exactly that list.
    // Node side (not testable here): Node::finality_check overwrites the list with probe-score members before each call.
    let m = members(3);
    let z = chain_with(&m);
    assert_eq!(z.config.finality_members, m.iter().map(|a| a.address.clone()).collect::<Vec<_>>());
    // non-string entries are skipped, not an error
    let c = Config::from_rules(&json!({ "finalityMembers": [m[0].address, 7, null, m[1].address] }), DIFF);
    assert_eq!(c.finality_members, vec![m[0].address.clone(), m[1].address.clone()]);
}

// ---------------------------------------------------------------- 2. which votes count
#[test]
fn votes_by_non_members_are_ignored() {
    let m = members(3);
    let outsider = acct(200);
    let mut z = chain_with(&m);
    let h = add_on_root(&mut z, &miner().address);
    // 2 members + 1 valid signature by an outsider: still only 2 of 3
    assert!(!z.finality(&h, &votes(&[&m[0], &m[1], &outsider], &h)));
    // many outsiders do not help either
    let crowd: Vec<Account> = (0..10).map(|i| acct(150 + i)).collect();
    let mut l: Vec<&Account> = crowd.iter().collect();
    l.push(&m[0]);
    l.push(&m[1]);
    assert!(!z.finality(&h, &votes(&l, &h)));
    assert_eq!(z.finalized_height, 0);
    // control: the three members lock it
    assert!(z.finality(&h, &all_votes(&m, &h)));
    assert_eq!(z.finalized_height, 1);
}

#[test]
fn bad_signatures_are_ignored() {
    let m = members(3);
    let mut z = chain_with(&m);
    let root = z.root.clone();
    let h = add_on(&mut z, &root, &miner().address);
    let other = add_on(&mut z, &root, &acct(2).address);
    let good = |i: usize| vote(&m[i], &h);
    let sig_of = |a: &Account, text: &str| a.sign_(text.as_bytes());
    let valid_m2 = sig_of(&m[2], &format!("kilit|{}", h));
    let bad: Vec<(&str, Value)> = vec![
        ("signature for another block", vote(&m[2], &other)),
        ("signature over the bare hash (no kilit| prefix)", json!({ "adres": m[2].address, "imza": sig_of(&m[2], &h) })),
        ("signature over kilit| + uppercase hash", json!({ "adres": m[2].address, "imza": sig_of(&m[2], &format!("kilit|{}", h.to_uppercase())) })),
        ("member 0's signature under member 2's address", json!({ "adres": m[2].address, "imza": sig_of(&m[0], &format!("kilit|{}", h)) })),
        ("all-zero signature", json!({ "adres": m[2].address, "imza": "0".repeat(128) })),
        ("uppercase hex of a valid signature", json!({ "adres": m[2].address, "imza": valid_m2.to_uppercase() })),
        ("truncated signature", json!({ "adres": m[2].address, "imza": &valid_m2[..126] })),
        ("signature as a number", json!({ "adres": m[2].address, "imza": 5 })),
        ("missing imza", json!({ "adres": m[2].address })),
        ("missing adres", json!({ "imza": valid_m2 })),
        ("uppercase address", json!({ "adres": m[2].address.to_uppercase(), "imza": valid_m2 })),
    ];
    for (what, b) in bad {
        assert!(!z.finality(&h, &json!([good(0), good(1), b])), "counted: {}", what);
    }
    assert_eq!((z.finalized_height, z.finality_tip.clone()), (0, None));
    // malformed vote lists do not panic and do not lock
    for sigs in [json!(null), json!({}), json!("x"), json!([1, null, "x", []])] { assert!(!z.finality(&h, &sigs)); }
    // control
    assert!(z.finality(&h, &json!([good(0), good(1), good(2)])));
}

#[test]
fn duplicate_votes_from_one_member_count_once() {
    let m = members(3);
    let mut z = chain_with(&m);
    let h = add_on_root(&mut z, &miner().address);
    assert!(!z.finality(&h, &votes(&[&m[0], &m[0], &m[0], &m[1]], &h)), "3 copies of member 0 + member 1 = 2 of 3");
    let m4 = members(4);
    let mut z4 = chain_with(&m4);
    let h4 = add_on_root(&mut z4, &miner().address);
    assert!(!z4.finality(&h4, &votes(&[&m4[0], &m4[0], &m4[1], &m4[1]], &h4)), "2 distinct of 4");
    assert!(z4.finality(&h4, &votes(&[&m4[0], &m4[0], &m4[1], &m4[2]], &h4)), "3 distinct of 4");
}

#[test]
fn unknown_block_is_not_finalized() {
    let m = members(3);
    let mut z = chain_with(&m);
    add_on_root(&mut z, &miner().address);
    let unknown = "ab".repeat(32);
    assert!(!z.finality(&unknown, &all_votes(&m, &unknown)), "3 of 3 valid votes for a block the chain does not have");
    assert!(!z.finality("", &all_votes(&m, "")));
    assert!(z.finality_votes.is_empty());
    assert_eq!((z.finalized_height, z.finality_tip.clone()), (0, None));
}

// ---------------------------------------------------------------- 3. a finalized block is not reverted by a heavier fork (F264)
#[test]
fn heavier_fork_without_finalized_block_is_not_switched_to() {
    let m = members(3);
    let mut z = chain_with(&m);
    let root = z.root.clone();
    let a = branch(&mut z, &root, &miner().address, 3);           // A1 A2 A3
    let b2 = add_on(&mut z, &a[0], &acct(2).address);              // competing branch from A1, built before the lock (as on a live network)
    let b3_on_b2_early = block_on(&z, &b2, &acct(3).address);      // another child of B2, built while B2's state still exists
    let a2_on_a1_early = block_on(&z, &a[0], &acct(3).address);    // a sibling of A2, built while A1's state still exists
    assert_eq!(z.tip, a[2]);
    assert!(z.finality(&a[2], &all_votes(&m, &a[2])));
    assert_eq!((z.finalized_height, z.finality_tip.as_deref(), z.tip.as_str()), (3, Some(a[2].as_str()), a[2].as_str()));
    // the B branch grows well past A in work: its blocks are accepted (stored) but never become the tip
    let b = branch(&mut z, &b2, &acct(2).address, 5);              // B3..B7
    assert_eq!(z.height_[&b[4]], 7);
    assert!(z.work[&b[4]] > z.work[&a[2]]);
    assert_eq!(z.tip, a[2], "heavier fork that does not contain the finalized block must not become the tip");
    assert!(!z.is_finalized(&b[4]));
    assert!(z.blocks.contains_key(&b[4]), "observed: the fork's blocks are stored");
    // States below the finalized height are pruned in INSERTION order (prune_tree pops state_order from the front while
    // height < threshold): A1 and A2 (inserted first) are gone, but B2 (height 2, inserted after A3) survives behind A3.
    // So a block on A1 is refused for lack of parent state, while a block on B2 is still accepted (stored, not the tip).
    assert!(!z.states.contains_key(&a[0]) && !z.states.contains_key(&a[1]));
    assert!(z.states.contains_key(&b2), "observed: B2's state is kept (insertion-order pruning)");
    assert_eq!(z.add_block(&a2_on_a1_early, i64::MAX), Err("unknown-parent"));
    assert_eq!(z.add_block(&b3_on_b2_early, i64::MAX), Ok(()));
    assert_eq!(z.tip, a[2]);
    // the finalized branch still grows normally
    // (the switch compares with the current tip's work, so A4 becomes the tip although B7 has more work)
    let a4 = add_on(&mut z, &a[2], &miner().address);
    assert_eq!(z.tip, a4);
    let more = branch(&mut z, &a4, &miner().address, 4);           // A5..A8
    assert_eq!(z.tip, more[3]);
    assert!(z.is_finalized(&z.tip));
}

#[test]
fn finalized_height_only_grows() {
    let m = members(3);
    let mut z = chain_with(&m);
    let root = z.root.clone();
    let a = branch(&mut z, &root, &miner().address, 5);
    assert!(z.finality(&a[3], &all_votes(&m, &a[3])));
    assert_eq!((z.finalized_height, z.finality_tip.clone()), (4, Some(a[3].clone())));
    // a lock on an older block is accepted (returns true, recorded in finality_votes) but does not lower finality
    for older in [&a[0], &a[1], &a[3]] {
        assert!(z.finality(older, &all_votes(&m, older)));
        assert_eq!((z.finalized_height, z.finality_tip.clone()), (4, Some(a[3].clone())), "after lock on {}", short(older));
    }
    assert!(z.finality_votes.contains(&a[0]));
    assert_eq!(z.tip, a[4], "locks on ancestors of the tip do not move the tip");
    assert!(z.finality(&a[4], &all_votes(&m, &a[4])));
    assert_eq!(z.finalized_height, 5);
}

#[test]
fn lock_on_side_block_that_extends_finality_moves_tip_even_with_less_work() {
    // F264 second half: "if the finalized block is not the tip, the chain switches to it"
    let m = members(3);
    let mut z = chain_with(&m);
    let root = z.root.clone();
    let a = branch(&mut z, &root, &miner().address, 5);            // A1..A5
    let c3 = add_on(&mut z, &a[1], &acct(2).address);               // C3 on A2: less work than A5
    assert!(z.finality(&a[1], &all_votes(&m, &a[1])));
    assert_eq!(z.tip, a[4]);
    assert!(z.finality(&c3, &all_votes(&m, &c3)));
    assert_eq!((z.finalized_height, z.finality_tip.clone(), z.tip.clone()), (3, Some(c3.clone()), c3.clone()));
    assert!(!z.is_finalized(&a[4]));
    let a6 = add_on(&mut z, &a[4], &miner().address);
    assert_eq!(z.tip, c3, "A6 does not contain the finalized C3: stored, not switched to");
    assert!(z.blocks.contains_key(&a6));
    // C4 has more work than the tip (C3) and contains the finalized C3: it becomes the tip although A6 has more work
    let c4 = add_on(&mut z, &c3, &acct(2).address);
    assert_eq!(z.tip, c4);
    assert!(z.work[&a6] > z.work[&c4]);
}

// ---------------------------------------------------------------- 4. KNOWN DEFECTS: equivocation and conflicting locks
// (a) No double-vote detection (TEST-PLAN 0 #4). Chain keeps no record of who voted for what: a member's vote for A2 and its vote
// for the competing B2 at the same height are both counted, and there is no evidence field anywhere in Chain.
// With 4 members (threshold 3), two equivocating members (m1, m2) are enough for two conflicting locks at the same height.

/// A1; A2 and B2 both on A1 (A2 seen first, so A2 is the tip). Returns (chain, members, A1, A2, B2).
fn two_blocks_same_height(n: usize) -> (Chain, Vec<Account>, String, String, String) {
    let m = members(n);
    let mut z = chain_with(&m);
    let root = z.root.clone();
    let a1 = add_on(&mut z, &root, &miner().address);
    let a2 = add_on(&mut z, &a1, &miner().address);
    let b2 = add_on(&mut z, &a1, &acct(2).address);
    assert_eq!(z.tip, a2, "equal work: first seen stays tip");
    (z, m, a1, a2, b2)
}

#[test]
fn double_vote_same_height_is_counted_for_both_blocks_observed() {
    let (mut z, m, _a1, a2, b2) = two_blocks_same_height(4);
    let first = z.finality(&a2, &votes(&[&m[0], &m[1], &m[2]], &a2));
    let second = z.finality(&b2, &votes(&[&m[1], &m[2], &m[3]], &b2));
    println!("(a) 4 members; A2 voted by m0 m1 m2 -> {}; B2 (same height 2) voted by m1 m2 m3 -> {}", first, second);
    println!("(a) finality_votes has A2: {}, has B2: {}; finality_tip={:?} finalized_height={} tip={}",
        z.finality_votes.contains(&a2), z.finality_votes.contains(&b2), z.finality_tip.as_deref().map(short), z.finalized_height, short(&z.tip));
    // today's behaviour: both locks succeed; m1 and m2 signed two conflicting blocks and nothing records it
    assert!(first && second);
    assert!(z.finality_votes.contains(&a2) && z.finality_votes.contains(&b2));
    assert_eq!(z.finality_tip.as_deref(), Some(a2.as_str()));
    assert_eq!(z.finalized_height, 2);
    assert_eq!(z.tip, b2, "observed: the second (conflicting) lock moved the tip, see (b) below");
}

#[test]
#[ignore = "known defect: no double-vote (equivocation) detection; a conflicting lock at the same height is accepted (TEST-PLAN 0 #4)"]
fn double_vote_same_height_conflicting_lock_refused() {
    let (mut z, m, _a1, a2, b2) = two_blocks_same_height(4);
    assert!(z.finality(&a2, &votes(&[&m[0], &m[1], &m[2]], &a2)));
    // DESIRED: m1 and m2 already voted for A2 at height 2; their votes for B2 are equivocation and must not lock B2
    assert!(!z.finality(&b2, &votes(&[&m[1], &m[2], &m[3]], &b2)), "conflicting lock at the same height must be refused");
    assert!(!z.finality_votes.contains(&b2));
    assert_eq!(z.tip, a2);
}

// (b) Conflicting lock at the same or lower height. In Chain::finality, if the block does not raise finalized_height,
// finality_tip stays, but `if !self.is_ancestor(h, &self.tip) { self.switch_tip(h); }` still moves the tip onto that block,
// i.e. onto a branch that does NOT contain finality_tip.
// Reproduction: 3 members; A1..A4, B2..B4 forked from A1 (built before the lock); A4 locked 3/3; then B4 (height 4) gets 3/3
// (all members equivocate) and finality(B4) is called.

struct Repro { z: Chain, m: Vec<Account>, a: Vec<String>, b: Vec<String> }
fn conflicting_fork() -> Repro {
    let m = members(3);
    let mut z = chain_with(&m);
    let root = z.root.clone();
    let a = branch(&mut z, &root, &miner().address, 4);            // A1..A4
    let b = branch(&mut z, &a[0], &acct(2).address, 3);            // B2..B4 on A1
    assert_eq!(z.tip, a[3], "equal work: first seen (A4) stays tip");
    assert!(z.finality(&a[3], &all_votes(&m, &a[3])));
    assert_eq!((z.finalized_height, z.finality_tip.as_deref(), z.tip.as_str()), (4, Some(a[3].as_str()), a[3].as_str()));
    Repro { z, m, a, b }
}

#[test]
fn conflicting_lock_same_height_observed() {
    let Repro { mut z, m, a, b } = conflicting_fork();
    let (a4, b4) = (a[3].clone(), b[2].clone());
    let ok = z.finality(&b4, &all_votes(&m, &b4));
    println!("(b) A4={} finalized; finality(B4={}) with 3/3 equivocating votes returned {}", short(&a4), short(&b4), ok);
    println!("(b) after: tip={} (on B: {}) finality_tip={:?} finalized_height={} is_finalized(tip)={} finality_votes has B4: {}",
        short(&z.tip), z.tip == b4, z.finality_tip.as_deref().map(short), z.finalized_height, z.is_finalized(&z.tip), z.finality_votes.contains(&b4));
    assert!(ok);
    assert_eq!(z.finality_tip.as_deref(), Some(a4.as_str()), "finality_tip unchanged");
    assert_eq!(z.finalized_height, 4);
    assert_eq!(z.tip, b4, "observed defect: tip moved to the conflicting branch");
    assert!(!z.is_finalized(&z.tip), "observed defect: the tip does not contain the finalized block");
    // the honest miner now builds on B4 (candidate uses the tip)
    let (cand, _) = z.candidate(&miner().address, 200, 0);
    println!("(b) candidate block parent = {} (B4: {})", short(cand["onceki"].as_str().unwrap_or("")), cand["onceki"] == json!(b4));
    assert_eq!(cand["onceki"], json!(b4));
    // next block on B: accepted, but not switched to (it does not contain A4); the tip stays stuck on B4
    let b5 = block_on(&z, &b4, &acct(2).address);
    let rb5 = z.add_block(&b5, i64::MAX);
    println!("(b) add_block(B5 on B4) = {:?}; tip now {} (B4: {}, B5: {})", rb5, short(&z.tip), z.tip == b4, z.tip == hash_of(&b5));
    assert_eq!(rb5, Ok(()));
    assert_eq!(z.tip, b4, "observed: B5 stored but tip stays on B4");
    let (cand, _) = z.candidate(&miner().address, 200, 0);
    assert_eq!(cand["onceki"], json!(b4), "observed: miners keep producing height-5 siblings on B4 (no progress from this node's own mining)");
    // next block on A: accepted and, having more work than B4 and containing A4, it pulls the tip back
    let a5 = block_on(&z, &a4, &miner().address);
    let ra5 = z.add_block(&a5, i64::MAX);
    println!("(b) add_block(A5 on A4) = {:?}; tip now {} (A5: {}) is_finalized(tip)={}", ra5, short(&z.tip), z.tip == hash_of(&a5), z.is_finalized(&z.tip));
    assert_eq!(ra5, Ok(()));
    assert_eq!(z.tip, hash_of(&a5), "observed: the next block on the finalized branch restores the tip");
    assert!(z.is_finalized(&z.tip));
}

#[test]
#[ignore = "known defect: a lock on a block that conflicts with finality_tip moves the tip off the finalized branch (Chain::finality switch_tip)"]
fn conflicting_lock_same_height_does_not_move_tip() {
    let Repro { mut z, m, a, b } = conflicting_fork();
    let (a4, b4) = (a[3].clone(), b[2].clone());
    let ok = z.finality(&b4, &all_votes(&m, &b4));
    // DESIRED: the tip stays on the finalized branch and the conflicting lock is refused
    assert_eq!(z.tip, a4, "tip must stay on the finalized branch");
    assert!(z.is_finalized(&z.tip));
    assert!(!ok, "a lock that conflicts with finality_tip must be refused");
    assert!(!z.finality_votes.contains(&b4));
    assert_eq!(z.finality_tip.as_deref(), Some(a4.as_str()));
}

// (b2) Conflicting lock at a GREATER height. finality() does not check that h descends from finality_tip: a lock on B5
// (height 5, branch forked below the finalized A4) replaces finality_tip and finalized_height, so the finalized A4 is reverted.
// Note: this needs no double vote at the same height (A4 is height 4, B5 height 5); Node::finality_sign only prevents two
// votes at one height, so members whose tip is on B (e.g. they did not see A4's lock) would sign B5 under today's node rules.

fn conflicting_higher() -> (Repro, String) {
    let mut r = conflicting_fork();
    let b5 = add_on(&mut r.z, &r.b[2].clone(), &acct(2).address);  // B5 on B4: stored, not the tip
    assert_eq!(r.z.tip, r.a[3]);
    (r, b5)
}

#[test]
fn conflicting_lock_greater_height_observed() {
    let (Repro { mut z, m, a, .. }, b5) = conflicting_higher();
    let a4 = a[3].clone();
    let a5 = block_on(&z, &a4, &miner().address);                   // built now: A4's state may be pruned later
    let ok = z.finality(&b5, &all_votes(&m, &b5));
    println!("(b2) A4={} finalized at 4; finality(B5={}, height 5, fork below 4) returned {}", short(&a4), short(&b5), ok);
    println!("(b2) after: finality_tip={:?} (B5: {}) finalized_height={} tip={} (B5: {}) is_finalized(A4)={}",
        z.finality_tip.as_deref().map(short), z.finality_tip.as_deref() == Some(b5.as_str()), z.finalized_height, short(&z.tip), z.tip == b5, z.is_finalized(&a4));
    assert!(ok);
    assert_eq!(z.finality_tip.as_deref(), Some(b5.as_str()), "observed defect: finality_tip replaced by a conflicting block");
    assert_eq!(z.finalized_height, 5);
    assert_eq!(z.tip, b5);
    assert!(!z.is_finalized(&a4), "observed defect: the previously finalized A4 is no longer final");
    let ra5 = z.add_block(&a5, i64::MAX);
    println!("(b2) add_block(A5 on A4) = {:?}; tip={} (A5: {})", ra5, short(&z.tip), z.tip == hash_of(&a5));
    assert_eq!(ra5, Ok(()));
    assert_eq!(z.tip, b5, "observed: the old finalized branch can no longer become the tip");
}

#[test]
#[ignore = "known defect: a lock on a higher block that does not descend from finality_tip reverts the finalized block (Chain::finality has no ancestry check)"]
fn conflicting_lock_greater_height_refused() {
    let (Repro { mut z, m, a, .. }, b5) = conflicting_higher();
    let a4 = a[3].clone();
    let ok = z.finality(&b5, &all_votes(&m, &b5));
    // DESIRED: a finalized block is never reverted
    assert!(!ok, "a lock that does not descend from finality_tip must be refused");
    assert_eq!(z.finality_tip.as_deref(), Some(a4.as_str()));
    assert_eq!(z.finalized_height, 4);
    assert_eq!(z.tip, a4);
}

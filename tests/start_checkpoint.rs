// The start checkpoint of finality v2 (rules keys finalityV2Height H and finalityV2Start S): one block for every branch, so that an
// ordinary fork below or at H is settled by the ordinary fork choice and only votes decide after that.
//
// E = 8, L = 16, K = 3, stateDepth 7. Run: cargo test --release --test start_checkpoint
use jj_core::chain::{block_hash, find_work, payouts_sorted, rx_blob, tx_fee, work_ok, Chain, Config};
use jj_core::finality::{self as fin, Checkpoint, ConflictCase, Link, Vote};
use jj_core::rules::{compare, Verdict};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};

const E: i64 = 8;
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn group(n: u8) -> Vec<Account> { (100..100 + n).map(acct).collect() }
fn rules(h: Option<i64>, s: Option<(i64, &str)>) -> Value {
    let mut r = json!({ "probers": [acct(9).address], "stateDepth": 7, "params": [{ "height": 0, "values": { "finalityEpochBlocks": E, "finalityInactivityBlocks": 2 * E } }] });
    if let Some(h) = h { r["finalityV2Height"] = json!(h); r["strictBlockHeight"] = json!(h); }
    if let Some((h, x)) = s { r["finalityV2Start"] = json!({ "height": h, "hash": x }); }
    r
}
fn chain(h: Option<i64>, s: Option<(i64, &str)>) -> Chain {
    let c = Config::from_rules(&rules(h, s), 1);
    c.check_params().unwrap();
    Chain::new_(c)
}
fn probes(m: &[Account], first: i64) -> Vec<Value> {
    let p = acct(9);
    m.iter().zip(first..).map(|(a, i)| p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(a.address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(i))])).collect()
}
fn block(z: &Chain, parent: &str, txs: Vec<Value>, who: u8) -> Value {
    let (h, who) = (z.height_at(parent) + 1, acct(who).address);
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let pay: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, h, &who, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": h, "onceki": parent, "kazan": who, "zorluk": 1, "txler": txs, "odeme": pay, "nonce": 0 });
    find_work(&mut b, None, 1, 0, u64::MAX).unwrap();
    b
}
fn id(b: &Value) -> &str { b["hash"].as_str().unwrap() }
fn add(z: &mut Chain, b: &Value) -> Result<(), &'static str> { z.add_block(b, i64::MAX) }
/// `n` empty blocks on the tip
fn grow(z: &mut Chain, n: usize, who: u8) -> Vec<Value> { (0..n).map(|_| { let b = block(z, &z.tip, vec![], who); add(z, &b).unwrap(); b }).collect() }
/// `n` rounds: the voters vote for the chain's choice as `honest_vote` allows, then one block
fn rounds(z: &mut Chain, n: usize, voters: &[Account], log: &mut Vec<Vote>, who: u8) -> Vec<Value> {
    (0..n).map(|_| {
        if let Some(x) = z.vote_choice() {
            let (tip, j) = x.unwrap();
            let t = Checkpoint::new(z.height_at(&tip), &tip);
            for a in voters.iter().filter(|_| z.config.v2_on(t.height)).collect::<Vec<_>>() {
                let own: Vec<Link> = log.iter().filter(|v| v.voter == a.address).map(|v| v.link.clone()).collect();
                if let Some(link) = fin::honest_vote(&z.root, &own, &t, &j) {
                    let v = Vote { voter: a.address.clone(), sig: a.sign_(link.text().as_bytes()), link };
                    log.push(v.clone());
                    let _ = z.add_vote(v);
                }
            }
        }
        let b = z.decode_(&acct(who).address, 50, 0);
        add(z, &b).unwrap();
        b
    }).collect()
}
fn halt(z: &Chain) -> Option<ConflictCase> { match z.vote_choice() { Some(Err(c)) => Some(c.case), _ => None } }
fn branch(z: &Chain) -> &fin::BranchState { &z.finality_v2_tip().unwrap().branch }
/// the first final that came from votes
fn voted(z: &Chain) -> Option<(Checkpoint, fin::FinalMark)> { let b = branch(z); b.first_final_above(b.start.height) }
/// the blocks every case starts with, made without finality: block 1 makes the members candidates, then empty ones up to height `n`
fn common(m: &[Account], n: usize) -> Vec<Value> {
    let mut z = chain(None, None);
    let b = block(&z, &z.root, probes(m, 0), 1);
    add(&mut z, &b).unwrap();
    std::iter::once(b).chain(grow(&mut z, n - 1, 1)).collect()
}
fn load(h: i64, s: i64, blocks: &[Value]) -> Chain {
    let mut z = chain(Some(h), Some((s, id(&blocks[s as usize - 1]))));
    for b in blocks { add(&mut z, b).unwrap(); }
    z
}

#[test]
fn an_ordinary_fork_below_or_at_h_is_settled_by_work_and_then_by_votes() {
    let m = group(4);
    // S = 1, H = 5; the fork is at height f, so the branches have different blocks from f + 1 on (f = 1: every block between S and H)
    for f in 1..=4 {
        let c = common(&m, f);
        let (mut a, mut b) = (load(5, 1, &c), load(5, 1, &c));
        let la = grow(&mut a, 5 - f, 1);
        let lb = grow(&mut b, 6 - f, 2);
        for x in &lb { add(&mut a, x).unwrap(); }
        assert!(halt(&a).is_none() && a.tip == id(lb.last().unwrap()), "fork {f}: the heavier branch, no halt");
        let x = block(&a, id(la.last().unwrap()), vec![], 1);
        add(&mut a, &x).unwrap();
        let y = block(&a, id(&x), vec![], 1);
        add(&mut a, &y).unwrap();
        assert!(halt(&a).is_none() && a.tip == id(&y), "fork {f}: and back by work");
        let mut log = Vec::new();
        rounds(&mut a, 4, &m, &mut log, 1);
        let (v, mark) = voted(&a).expect("a final from votes");
        assert!(v.height >= 5 && !mark.recovery, "fork {f}: the first voted final is at or above H and normal");
        // from now on only chains with that block count, however heavy the other one is
        let tip = a.tip.clone();
        let mut p = id(lb.last().unwrap()).to_string();
        for _ in 0..12 { let x = block(&a, &p, vec![], 2); if add(&mut a, &x).is_err() { break; } p = id(&x).into(); }
        assert!(a.work_at(&p) > a.work_at(&tip) && a.tip == tip && halt(&a).is_none(), "fork {f}");
    }
}

#[test]
fn a_chain_with_another_block_at_s_is_refused_from_h_on_and_never_the_tip() {
    let m = group(4);
    let c = common(&m, 1);
    // two blocks at height 2; the rules name the first; H = 5
    let mut z = load(9, 1, &c);
    let (s, other) = (block(&z, id(&c[0]), vec![], 1), block(&z, id(&c[0]), vec![], 2));
    let pinned = || { let mut z = chain(Some(5), Some((2, id(&s)))); add(&mut z, &c[0]).unwrap(); z };
    for other_first in [false, true] {
        z = pinned();
        if !other_first { add(&mut z, &s).unwrap(); }
        add(&mut z, &other).unwrap();
        let mut p = id(&other).to_string();
        for _ in 3..5 { let x = block(&z, &p, vec![], 2); assert_eq!(add(&mut z, &x), Ok(()), "valid below H"); p = id(&x).into(); }
        let x = block(&z, &p, vec![], 2);
        assert_eq!(add(&mut z, &x), Err("v2-start"), "refused from H on");
        // the shorter chain with S is the tip, also when it arrives last
        if other_first { assert_eq!(z.tip, id(&c[0]), "not followed even while nothing else is known"); add(&mut z, &s).unwrap(); }
        assert_eq!(z.tip, id(&s));
        let mut log = Vec::new();
        rounds(&mut z, 8, &m, &mut log, 1);
        assert!(z.is_ancestor(id(&s), &z.tip.clone()) && halt(&z).is_none() && voted(&z).is_some());
    }
}

#[test]
fn branches_that_fork_between_s_and_h_have_the_same_sets_in_epochs_0_and_1() {
    // after the fork branch B probes four more nodes: their scores differ from A's, but epochs 0 and 1 use the state at S on both
    let m = group(8);
    let c = common(&m[..4], 2);
    let (mut a, mut b) = (load(6, 2, &c), load(6, 2, &c));
    grow(&mut a, 1, 1);
    let x = block(&b, &b.tip, probes(&m[4..], 4), 2);
    add(&mut b, &x).unwrap();
    let want: Vec<String> = { let mut l: Vec<String> = m[..4].iter().map(|a| a.address.clone()).collect(); l.sort(); l };
    let (mut la, mut lb) = (Vec::new(), Vec::new());
    for _ in 4..6 + 3 * E { rounds(&mut a, 1, &m, &mut la, 1); rounds(&mut b, 1, &m, &mut lb, 2); }
    let set = |z: &Chain, h: i64| -> Vec<String> {
        let r = fin::Rules::at(&z.config, h);
        use fin::BlockTree;
        let t = z.ancestor_at(&z.tip, h).unwrap().to_string();
        // the chain's own data at that height was pruned with the state; the sets of the last K + 2 epochs are still in the tip's
        z.finality_v2_tip().unwrap().epoch_set_for(z, &Checkpoint::new(h, &t), &r).0.into_iter().collect()
    };
    for h in [6, 6 + E - 1, 6 + E, 6 + 2 * E - 1] { assert_eq!((set(&a, h), set(&b, h)), (want.clone(), want.clone()), "height {h}"); }
    assert!(set(&b, 6 + 2 * E).len() > 4 && set(&a, 6 + 2 * E).len() == 4, "epoch 2 uses each branch's own block at H + E");
    // the same four voted on both sides: two normal finals, and the evidence names them
    assert!(!voted(&a).unwrap().1.recovery && !voted(&b).unwrap().1.recovery);
    let who = fin::evidence_per_voter(la.iter().chain(&lb));
    assert!(m[..4].iter().all(|a| who.iter().any(|e| e.voter() == a.address)), "{}", who.len());
}

#[test]
fn a_rollout_far_longer_than_the_state_depth_and_the_inactivity_window() {
    // S = 2, H = 60: 58 blocks, more than 8 times stateDepth and 3 times L. The set of the first epochs travels with the states.
    let m = group(4);
    let c = common(&m, 60 - 1);
    let mut z = load(60, 2, &c);
    assert!(!z.states.contains_key(id(&c[1])), "the state of S itself is gone");
    assert_eq!((branch(&z).start.height, z.finality_v2_tip().unwrap().sets.init.len(), branch(&z).highest_final().height), (2, 4, 2));
    let mut log = Vec::new();
    let more = rounds(&mut z, 5 * E as usize, &m, &mut log, 1);
    let (v, mark) = voted(&z).unwrap();
    assert!(v.height <= 61 && !mark.recovery && branch(&z).marks().iter().all(|(_, m)| !m.recovery), "first voted final {}", v.height);
    let r = fin::Rules::at(&z.config, z.height_at(&z.tip));
    assert_eq!(z.finality_v2_tip().unwrap().epoch_set_for(&z, &Checkpoint::new(z.height_at(&z.tip), &z.tip), &r).len(), 4, "nobody was dropped as inactive");
    // a restart replays the file and arrives at the same finality
    let all: Vec<Value> = c.iter().chain(&more).cloned().collect();
    let again = load(60, 2, &all);
    assert_eq!((again.tip.clone(), branch(&again).finals()), (z.tip.clone(), branch(&z).finals()));
}

#[test]
fn votes_target_blocks_from_h_on_only() {
    let m = group(4);
    let c = common(&m, 5);
    let z = load(5, 2, &c);
    let mut z2 = load(5, 2, &c[..4]);
    let v = |s: &Value, t: &Value| { let l = Link::new("0", Checkpoint::new(s["yukseklik"].as_i64().unwrap(), id(s)), Checkpoint::new(t["yukseklik"].as_i64().unwrap(), id(t))); Vote { voter: m[0].address.clone(), sig: m[0].sign_(l.text().as_bytes()), link: l } };
    assert_eq!(z2.add_vote(v(&c[1], &c[3])), Err("oy-target"), "block 4 is below H = 5");
    let mut z = z;
    assert_eq!(z.add_vote(v(&c[1], &c[4])), Ok(false), "S -> H");
}

#[test]
fn rules_with_the_start_are_a_future_difference_until_h() {
    let (with, without) = (rules(Some(100), Some((20, &"ab".repeat(32)))), rules(None, None));
    let named = |mut r: Value| { r["network"] = json!("n"); r };
    let (with, without) = (named(with), named(without));
    assert_eq!(compare(&without, &with, 50), Verdict::Future { theirs: Some(100), ours: None });
    assert!(matches!(compare(&without, &with, 100), Verdict::Drop(_)));
    let mut other = with.clone();
    other["finalityV2Start"]["hash"] = json!("cd".repeat(32));
    assert!(matches!(compare(&with, &other, 50), Verdict::Future { .. }) && matches!(compare(&with, &other, 100), Verdict::Drop(_)));
}

// ---------------------------------------------------------------- a new network: H = 1, S = the root

#[test]
fn a_new_network_with_early_forks_does_not_halt() {
    let m = group(4);
    let mut z = chain(Some(1), None);
    let root = z.root.clone();
    assert_eq!(branch(&z).start, Checkpoint::new(0, &root));
    // three miners find block 1 at once, two of them block 2
    let first: Vec<Value> = (1..4).map(|w| block(&z, &root, probes(&m, 0), w)).collect();
    for b in &first { add(&mut z, b).unwrap(); }
    for (b, w) in first[1..].iter().zip([2, 3]) { let x = block(&z, id(b), vec![], w); add(&mut z, &x).unwrap(); }
    assert!(halt(&z).is_none() && z.height_at(&z.tip) == 2);
    let x = block(&z, &z.tip, vec![], 1);
    add(&mut z, &x).unwrap();
    assert_eq!(z.tip, id(&x), "work decides");
}

/// `n` blocks of a new network in which everyone votes: the set size of each epoch and the first voted final
fn young(m: &[Account], n: usize, who: u8) -> (Chain, Vec<usize>, Vec<Vote>) {
    let mut z = chain(Some(1), None);
    let b = block(&z, &z.root, probes(m, 0), who);
    add(&mut z, &b).unwrap();
    let (mut log, mut sizes) = (Vec::new(), Vec::new());
    for _ in 1..n {
        rounds(&mut z, 1, m, &mut log, who);
        let h = z.height_at(&z.tip);
        let r = fin::Rules::at(&z.config, h);
        if (h - 1) % E == 0 || h == 2 { sizes.push(z.finality_v2_tip().unwrap().epoch_set_for(&z, &Checkpoint::new(h, &z.tip), &r).len()); }
    }
    (z, sizes, log)
}
#[test]
fn a_new_network_gets_its_first_members_one_per_epoch_and_its_first_final_through_recovery() {
    // The root has no members. Sets grow by delta = 1 per epoch from the first snapshot, H + E.
    let m = group(12);
    let (z, sizes, _) = young(&m, 8 * E as usize, 1);
    let (v, mark) = voted(&z).unwrap();
    println!("set sizes by epoch {:?}; first voted final {} decided at {}, RECOVERY {}", sizes, v.height, mark.decided_at, mark.recovery);
    assert_eq!(sizes[..7], [0, 0, 1, 2, 3, 4, 5]);
    assert!(mark.recovery && v.height >= 1 + 4 * E && v.height <= 1 + 4 * E + 2, "in epoch 4");
    assert!(branch(&z).marks().range(v.height + 1..).all(|(_, m)| !m.recovery), "normal afterwards");
    // who comes first is decided by each snapshot block (H + E, H + 2E, H + 3E), not by the address
    let path = z.path_(&z.tip);
    let mut set: Vec<String> = Vec::new();
    for k in 1..=3 {
        let snapshot = &path[(z.height_at(&z.tip) - (1 + k * E)) as usize];
        let waiting: Vec<String> = m.iter().map(|a| a.address.clone()).filter(|a| !set.contains(a)).collect();
        set.push(fin::change_order(snapshot, &waiting, &|_| 0)[0].clone());
    }
    set.sort();
    assert_eq!(z.finality_v2_tip().unwrap().sets.sets[&4].0.iter().cloned().collect::<Vec<_>>(), set);
}
#[test]
fn two_young_branches_that_both_reach_their_first_final_halt() {
    // forked at the root; three members vote on each side only: both first finals are RECOVERY
    let m = group(6);
    let ((a, _, la), (b, _, lb)) = (young(&m[..3], 6 * E as usize, 1), young(&m[3..], 6 * E as usize, 2));
    let mut z = chain(Some(1), None);
    let l = |z: &Chain| -> Vec<Value> { z.path_(&z.tip).iter().rev().map(|h| z.block(h).unwrap().into_owned()).collect() };
    for (x, y) in l(&a).iter().zip(&l(&b)) { add(&mut z, x).unwrap(); add(&mut z, y).unwrap(); }
    assert_eq!(halt(&z), Some(ConflictCase::Both));
    assert!(fin::evidence_per_voter(la.iter().chain(&lb)).is_empty());
}

#[test]
fn the_operator_is_warned_about_a_start_without_enough_members_and_about_h_1() {
    for (n, warned) in [(0, true), (2, true), (3, false), (4, false)] {
        let c = common(&group(n), 4);
        // S = 2, H = 60: warned long before H, as soon as S is loaded
        let mut z = chain(Some(60), Some((2, id(&c[1]))));
        add(&mut z, &c[0]).unwrap();
        assert_eq!(z.v2_start_warning(), None, "S is not loaded yet");
        for b in &c[1..] { add(&mut z, b).unwrap(); }
        let w = z.v2_start_warning();
        assert_eq!(w.is_some(), warned, "{n} members: {w:?}");
        if let Some(w) = w { assert!(w.contains(&format!("start block 2 has {n} members")) && w.contains("finalityMinMembers 3"), "{w}"); }
    }
    let w = chain(Some(1), None).v2_start_warning().expect("H = 1 runs, with a warning");
    for part in ["around block 33", "RECOVERY", "can stop the network", "start without finality v2", "finalityV2Start"] { assert!(w.contains(part), "{part}: {w}"); }
    assert_eq!(chain(None, None).v2_start_warning(), None);
}

#[test]
fn two_spellings_of_one_nonce_are_not_both_accepted_from_h_on() {
    // S = 2, H = 5 = strictBlockHeight. `n` and `n.0` are the same nonce: equal RandomX blobs, so one proof of work, but two block hashes.
    let c = common(&group(4), 5);
    for height in [4usize, 5, 6] {
        let mut z = chain(Some(5), Some((2, id(&c[1]))));
        for b in &c[..(height - 1).min(5)] { add(&mut z, b).unwrap(); }
        let mut b = block(&z, &z.tip, vec![], 3);
        // here (no RandomX) the hash is the proof of work, so take a nonce for which both hashes are good enough
        let (int, float) = (0u32..).find_map(|n| {
            let mut spell = |v: Value| { b["nonce"] = v; let h = block_hash(&b); b["hash"] = json!(h); b.clone() };
            let (x, y) = (spell(json!(n)), spell(json!(n as f64)));
            (work_ok(id(&x), 1) && work_ok(id(&y), 1)).then_some((x, y))
        }).unwrap();
        assert_ne!(id(&int), id(&float));
        let n = int["nonce"].as_u64().unwrap() as u32;
        assert_eq!(float["nonce"].as_f64(), Some(n as f64));
        for v2 in [false, true] { assert_eq!(rx_blob(&int, v2, n), rx_blob(&float, v2, n)); }
        let want = if height < 5 { Ok(()) } else { Err("format") };
        assert_eq!((add(&mut z, &float), add(&mut z, &int)), (want, Ok(())), "height {height}");
    }
}

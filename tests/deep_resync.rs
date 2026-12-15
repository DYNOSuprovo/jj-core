// Loading a fork deeper than stateDepth (src/resync.rs, Chain::attach, src/chain_file.rs) on real Chain blocks at difficulty 1: what one attempt
// verifies, what it leaves behind when it fails, what the existing rules do with the branch it brings, and the files over a crash.
//
// E = 8, L = 16, K = 3, stateDepth 7, finality from height 3 with start block 2. Run: cargo test --release --test deep_resync
use jj_core::chain::{block_hash, find_work, payouts_sorted, tx_fee, Chain, Config};
use jj_core::chain_file::{check, Halt, NewFile, Stored};
use jj_core::finality::{self as fin, Checkpoint, ConflictCase, Link, Vote};
use jj_core::resync::{attempt, final_age, Fail, Goal, Limits, Own, Pauses, Source, Verified, PAUSE_MAX_MS, PAUSE_MS};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn group(n: u8) -> Vec<Account> { (100..100 + n).map(acct).collect() }
fn chain(start: &str) -> Chain {
    let r = json!({ "probers": [acct(9).address], "stateDepth": 7, "strictBlockHeight": 3, "finalityV2Height": 3, "finalityV2Start": { "height": 2, "hash": start },
        "params": [{ "height": 0, "values": { "finalityEpochBlocks": 8, "finalityInactivityBlocks": 16 } }] });
    let c = Config::from_rules(&r, 1);
    c.check_params().unwrap();
    Chain::new_(c)
}
fn id(b: &Value) -> String { b["hash"].as_str().unwrap().to_string() }
fn block(z: &Chain, txs: Vec<Value>, who: u8) -> Value {
    let (h, who) = (z.height_at(&z.tip) + 1, acct(who).address);
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let pay: Map<String, Value> = payouts_sorted(z.state(), &z.config, h, &who, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": h, "onceki": z.tip, "kazan": who, "zorluk": 1, "txler": txs, "odeme": pay, "nonce": 0 });
    find_work(&mut b, None, 1, 0, u64::MAX).unwrap();
    b
}
fn add(z: &mut Chain, b: &Value) { z.add_block(b, i64::MAX).unwrap(); }
/// blocks 1 (the members become candidates) and 2 (the start block), then `n` rounds with everyone voting
fn common(m: &[Account], n: usize, log: &mut Vec<Vote>) -> Chain {
    let p = acct(9);
    let txs = m.iter().enumerate().map(|(i, a)| p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(a.address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(i))])).collect();
    let mut z = chain(&"0".repeat(64));
    let b1 = block(&z, txs, 1);
    add(&mut z, &b1);
    let b2 = block(&z, vec![], 1);
    z = chain(&id(&b2));
    add(&mut z, &b1);
    add(&mut z, &b2);
    rounds(&mut z, n, m, log, 1);
    z
}
fn rounds(z: &mut Chain, n: usize, voters: &[Account], log: &mut Vec<Vote>, who: u8) {
    for _ in 0..n {
        if let Some(x) = z.vote_choice() {
            let (tip, j) = x.unwrap();
            let t = Checkpoint::new(z.height_at(&tip), &tip);
            for a in voters.iter().filter(|_| t.height >= 3) {
                let own: Vec<Link> = log.iter().filter(|v| v.voter == a.address).map(|v| v.link.clone()).collect();
                if let Some(link) = fin::honest_vote(&z.root, &own, &t, &j) {
                    let v = Vote { voter: a.address.clone(), sig: a.sign_(link.text().as_bytes()), link };
                    log.push(v.clone());
                    let _ = z.add_vote(v);
                }
            }
        }
        let b = z.decode_(&acct(who).address, 50, 0);
        add(z, &b);
    }
}
/// the blocks of the tip's chain, lowest first
fn blocks(z: &Chain) -> Vec<Value> { z.path_(&z.tip).iter().rev().map(|h| z.block(h).unwrap().into_owned()).collect() }
/// a block that the chain holds without having looked at it, on its tip
fn put_unchecked(z: &mut Chain, b: &Value) {
    z.contents.put(&id(b), b);
    let head = jj_core::chain::Block::new(z.height_at(&z.tip) + 1, jj_core::headers::Id::of(&z.tip).unwrap(), None, None, 0.0);
    z.blocks.insert(&id(b), head);
}
fn copy(z: &Chain) -> Chain { let mut c = chain(&z.config.finality_v2_start.as_ref().unwrap().1); for b in blocks(z) { add(&mut c, &b); } c }
fn final_of(z: &Chain) -> Checkpoint { z.finality_v2_tip().unwrap().branch.highest_final() }
fn halt(z: &Chain) -> Option<ConflictCase> { match z.vote_choice() { Some(Err(c)) => Some(c.case), _ => None } }
/// everything that must not change when an attempt fails
fn print(z: &Chain) -> (String, usize, usize, usize, Checkpoint) { (z.tip.clone(), z.blocks.len(), z.states.len(), z.pending_votes.len(), final_of(z)) }

/// an honest peer, and what a test changes about it
struct Peer<'a> { z: &'a Chain, claim: Checkpoint, calls: usize, part: usize, change: Box<dyn Fn(Value) -> Value> }
fn peer(z: &Chain) -> Peer<'_> { Peer { z, claim: final_of(z), calls: 0, part: 4, change: Box::new(|b| b) } }
impl Source for Peer<'_> {
    fn tip(&mut self) -> Option<(String, Option<Checkpoint>)> { Some((self.z.tip.clone(), Some(self.claim.clone()))) }
    fn blocks(&mut self, hash: &str) -> Option<Vec<Value>> {
        self.calls += 1;
        let l: Vec<Value> = self.z.path_(hash).iter().take(self.part).map(|h| (self.change)(self.z.block(h).unwrap().into_owned())).collect();
        Some(l)
    }
}
/// our chain as an attempt reads it; `stop_at`: the flag is raised at that read. `from_root`: how often the chain was read from
/// block 1: once for the headers (the forks here are shallow enough), the second time for the replay.
struct Ours<'a> { z: &'a Chain, reads: usize, stop_at: usize, stop: &'a AtomicBool, from_root: usize }
impl Own for Ours<'_> {
    fn known(&mut self, hash: &str) -> Option<(i64, bool)> { self.tick(); self.z.height_of(hash).map(|h| (h, self.z.is_ignored(hash))) }
    fn chain(&mut self, upto: &str, from: i64) -> Option<Vec<Value>> {
        self.tick();
        if from == 1 { self.from_root += 1; }
        Some(self.z.path_(upto).iter().rev().skip(from as usize - 1).take(5).map(|h| self.z.block(h).unwrap().into_owned()).collect())
    }
    fn settled(&mut self) -> Option<Checkpoint> { self.z.settled() }
    fn settled_fork(&mut self, hash: &str) -> Option<Checkpoint> { self.z.settled_fork(hash) }
    fn final_age(&mut self, peer_tip: i64) -> Option<(i64, i64)> { self.z.own_final_age(peer_tip) }
}
impl Ours<'_> { fn tick(&mut self) { self.reads += 1; if self.reads == self.stop_at { self.stop.store(true, Ordering::SeqCst); } } }

struct Run { result: Result<Verified, Fail>, replayed: bool, reads: usize, kept: Vec<Value> }
fn run_with(ours: &Chain, src: &mut Peer, goal: Goal, limits: Limits, stop_at: usize) -> Run {
    let stop = AtomicBool::new(false);
    let mut own = Ours { z: ours, reads: 0, stop_at, stop: &stop, from_root: 0 };
    let mut kept = Vec::new();
    let result = attempt(&ours.config, src, &mut own, &goal, &limits, &|| i64::MAX, &stop, &mut |b| { kept.push(b.clone()); true });
    Run { result, replayed: own.from_root > 1, reads: own.reads, kept }
}
fn run(ours: &Chain, src: &mut Peer) -> Run { run_with(ours, src, Goal::Claim, Limits::default(), 0) }
fn lie_of(r: &Run) -> String { match &r.result { Err(Fail::Lie(w)) => w.clone(), Err(e) => panic!("not a lie: {e:?}"), Ok(_) => panic!("accepted") } }
fn old_of(r: &Run) -> String { match &r.result { Err(Fail::TooOld(w)) => w.clone(), Err(e) => panic!("not too old: {e:?}"), Ok(_) => panic!("accepted") } }
fn later_of(r: &Run) -> String { match &r.result { Err(Fail::Later(w)) => w.clone(), Err(e) => panic!("not a pause: {e:?}"), Ok(_) => panic!("accepted") } }

/// a partition of `n` blocks, longer than E: three of four members go on finalizing, the fourth is alone
fn lagging(n: usize) -> (Chain, Chain, Vec<Vote>) {
    let m = group(4);
    let mut log = Vec::new();
    let mut most = common(&m, 8, &mut log);
    let mut alone = copy(&most);
    rounds(&mut most, n, &m[..3], &mut log, 1);
    rounds(&mut alone, n, &m[3..], &mut log, 2);
    assert!(final_of(&most).height > final_of(&alone).height + 8);
    (most, alone, log)
}

#[test]
fn the_lagging_side_of_a_partition_longer_than_e_follows_after_a_resync() {
    let (mut most, mut alone, mut log) = lagging(14);
    let first = &blocks(&most)[blocks(&alone).iter().zip(blocks(&most)).take_while(|(x, y)| **x == *y).count()];
    assert_eq!(copy(&alone).add_block(first, i64::MAX), Err("unknown-parent"), "block by block it cannot be loaded");
    let before = print(&alone);
    let r = run(&alone, &mut peer(&most));
    assert_eq!(print(&alone), before, "nothing changes before the branch is handed over");
    assert_eq!(r.kept, blocks(&most), "the new chain file holds the whole new chain, lowest block first");
    let v = r.result.ok().unwrap();
    assert_eq!((v.tip.hash.clone(), v.claim), (most.tip.clone(), Some(final_of(&most))));
    alone.attach(v.branch).unwrap();
    assert!(alone.tip == most.tip && halt(&alone).is_none() && final_of(&alone) == final_of(&most));
    assert_eq!((alone.state().balance.clone(), alone.state().supply, alone.work_at(&alone.tip)), (most.state().balance.clone(), most.state().supply, most.work_at(&most.tip)));
    // and from here on it goes on like any node: blocks of the others, its own blocks, votes
    let m = group(4);
    for _ in 0..12 {
        rounds(&mut most, 1, &m, &mut log, 1);
        let b = most.block(&most.tip).unwrap().into_owned();
        add(&mut alone, &b);
    }
    assert!(alone.tip == most.tip && final_of(&alone).height > v.tip.height);
    rounds(&mut alone, 1, &[], &mut log, 2);
}

#[test]
fn two_sides_with_recovery_finals_end_in_a_verified_halt_on_both() {
    let m = group(6);
    let mut log = Vec::new();
    let mut a = common(&m, 10, &mut log);
    let mut b = copy(&a);
    let recovered = |z: &Chain| z.finality_v2_tip().unwrap().branch.recovery_after(11);
    while !recovered(&a) { rounds(&mut a, 1, &m[..3], &mut log, 1); }
    while !recovered(&b) { rounds(&mut b, 1, &m[3..], &mut log, 2); }
    // they meet a few blocks later, within W = 16 of both first finals
    rounds(&mut a, 5, &m[..3], &mut log, 1);
    rounds(&mut b, 5, &m[3..], &mut log, 2);
    for (ours, theirs) in [(&a, &b), (&b, &a)] {
        let mut z = copy(ours);
        let v = run(&z, &mut peer(theirs)).result.ok().unwrap();
        assert!(v.fork < final_of(&z).height && v.fork < final_of(theirs).height, "the fork lies below both highest finals");
        z.attach(v.branch).unwrap();
        assert!(halt(&z) == Some(ConflictCase::Both) && z.tip == ours.tip);
    }
    // later than W they stay split: refused before the peer's chain is read to its end, no halt, nothing held against the peer
    rounds(&mut a, 20, &m[..3], &mut log, 1);
    rounds(&mut b, 20, &m[3..], &mut log, 2);
    for (ours, theirs) in [(&a, &b), (&b, &a)] {
        let before = print(ours);
        let mut p = peer(theirs);
        let r = run(ours, &mut p);
        assert!(old_of(&r).contains("decided more than W ago") && !r.replayed, "{}", old_of(&r));
        assert!(p.calls * p.part < blocks(theirs).len() - 11, "stopped at the settled final, above the fork");
        assert!(print(ours) == before && halt(ours).is_none());
    }
    // the operator's checkpoint is the way around: the other chain is loaded and, with the checkpoint, followed
    let c = blocks(&b)[12]["hash"].as_str().unwrap().to_string();
    let mut z = copy(&a);
    z.checkpoint = Some(c.clone());
    assert!(halt(&z).is_none() && z.tip == a.tip, "the checkpoint is not loaded yet");
    let v = run_with(&z, &mut peer(&b), Goal::Checkpoint(c), Limits::operator(), 0).result.ok().unwrap();
    z.attach(v.branch).unwrap();
    assert!(z.tip == b.tip && halt(&z).is_none());
    // without the operator's word the same branch is refused when it is handed over, too
    let v = run_with(&a, &mut peer(&b), Goal::Checkpoint(blocks(&b)[12]["hash"].as_str().unwrap().into()), Limits::operator(), 0).result.ok().unwrap();
    assert_eq!(a.attach(v.branch), Err("settled"));
}

#[test]
fn a_private_recovery_branch_is_ignored_within_w_and_refused_after_it() {
    // five of six vote on both sides, on the second one only after a pause of more than E blocks
    let m = group(6);
    let mut log = Vec::new();
    let mut a = common(&m, 10, &mut log);
    let mut b = copy(&a);
    let mut lb = log.clone();
    rounds(&mut a, 15, &m[..5], &mut log, 1);
    rounds(&mut b, 11, &[], &mut lb, 2);
    rounds(&mut b, 6, &m[1..], &mut lb, 2);
    let tip = a.tip.clone();
    let mut later = copy(&a);
    let v = run(&a, &mut peer(&b)).result.ok().unwrap();
    a.attach(v.branch).unwrap();
    let found = a.take_ignored();
    assert!(a.tip == tip && halt(&a).is_none() && a.ignored.len() == 1 && found.len() == 1);
    assert!(a.conflict_evidence(&found[0]).len() >= 4, "the double votes are evidence although the branch is ignored");
    // asked again, with more blocks on it: the attempt ends at the first block it knows
    rounds(&mut b, 1, &m[1..], &mut lb, 2);
    let r = run(&a, &mut peer(&b));
    assert_eq!(lie_of(&r), "its chain is on an ignored branch");
    assert!(!r.replayed);
    rounds(&mut later, 10, &m[..5], &mut log, 1);
    old_of(&run(&later, &mut peer(&b)));
    assert!(halt(&later).is_none() && later.take_ignored().is_empty());
}

#[test]
fn our_own_final_older_than_w_needs_the_operator() {
    // the same partition as above, longer than W = 16: the other side has plain finals, but our last one is too old to judge by
    let (most, mut alone, _) = lagging(20);
    let before = print(&alone);
    let r = run(&alone, &mut peer(&most));
    assert!(old_of(&r).contains("our own highest final is") && !r.replayed);
    assert_eq!(print(&alone), before);
    let c = most.path_(&most.tip)[3].clone();
    alone.checkpoint = Some(c.clone());
    let v = run_with(&alone, &mut peer(&most), Goal::Checkpoint(c), Limits::operator(), 0).result.ok().unwrap();
    alone.attach(v.branch).unwrap();
    assert!(alone.tip == most.tip && halt(&alone).is_none());
    let (d, o) = (Limits::default(), Limits::operator());
    assert_eq!((o.blocks, o.bytes, o.time), (10 * d.blocks, 10 * d.bytes, 10 * d.time));
}

#[test]
fn a_claim_that_does_not_verify_is_a_lie_and_changes_nothing() {
    let (most, alone, _) = lagging(14);
    let before = print(&alone);
    let (tip, h) = (most.tip.clone(), most.height_at(&most.tip));
    for claim in [Checkpoint::new(h, &tip), Checkpoint::new(h + 900, &"ab".repeat(32)), Checkpoint::new(final_of(&most).height, &"cd".repeat(32))] {
        let mut p = peer(&most);
        p.claim = claim;
        let r = run(&alone, &mut p);
        assert!(lie_of(&r).contains("is not final on its chain"));
        assert!(print(&alone) == before && halt(&alone).is_none());
    }
}

#[test]
fn an_invalid_block_anywhere_is_a_lie() {
    let (most, alone, _) = lagging(13);
    let before = print(&alone);
    let bad_at = most.height_at(&most.tip) - 5;
    // each change is made to one block; with a new hash and proof of work, so that only the rule named is broken
    let sealed = |f: fn(&mut Value)| move |mut b: Value| { f(&mut b); b["nonce"] = json!(0); find_work(&mut b, None, 1, 0, u64::MAX).unwrap(); b };
    let cases: Vec<(&str, bool, Box<dyn Fn(Value) -> Value>)> = vec![
        ("a block without the hash it was asked for", false, Box::new(|mut b| { b["kazan"] = json!(acct(5).address); b })),
        ("a block without the hash it was asked for", false, Box::new(sealed(|b| b["kazan"] = json!(acct(5).address)))),
    ];
    for (why, replayed, f) in cases {
        let mut p = peer(&most);
        p.change = Box::new(move |b| if b["yukseklik"] == bad_at { f(b) } else { b });
        let r = run(&alone, &mut p);
        assert_eq!((lie_of(&r).as_str(), r.replayed), (why, replayed));
    }
    // a chain that is whole, but breaks a rule at one block: built on top of the peer's tip
    let top = |f: fn(&mut Value)| {
        let mut z = copy(&most);
        let mut b = block(&z, vec![], 1);
        f(&mut b);
        b["nonce"] = json!(0);
        find_work(&mut b, None, 1, 0, u64::MAX).unwrap();
        assert_eq!(b["hash"], block_hash(&b));
        put_unchecked(&mut z, &b);
        z.tip = id(&b);
        z
    };
    for (why, replayed, f) in [
        ("payouts", true, (|b| { let a = b["odeme"].as_object().unwrap().keys().next().unwrap().clone(); b["odeme"][a] = json!(1); }) as fn(&mut Value)),
        ("format", false, |b| b["zorluk"] = json!(1.0)),
        ("bad-pow", false, |b| b["zorluk"] = json!(0)),
        ("oylar-format", false, |b| b["oylar"] = json!([{ "tur": "oy" }])),
    ] {
        let z = top(f);
        let mut p = Peer { claim: final_of(&most), ..peer_of(&z) };
        p.part = 3;
        let r = run(&alone, &mut p);
        assert!(lie_of(&r).ends_with(why), "{}: {}", why, lie_of(&r));
        assert_eq!(r.replayed, replayed, "{why}: what a block shows by itself is checked before any state work");
        assert_eq!(print(&alone), before);
    }
}
fn peer_of(z: &Chain) -> Peer<'_> { Peer { z, claim: Checkpoint::new(0, ""), calls: 0, part: 4, change: Box::new(|b| b) } }

#[test]
fn interrupted_anywhere_the_own_chain_is_untouched() {
    let (most, alone, _) = lagging(14);
    let before = print(&alone);
    let whole = run(&alone, &mut peer(&most)).reads;
    assert!(whole > 15);
    for at in 1..=whole {
        let r = run_with(&alone, &mut peer(&most), Goal::Claim, Limits::default(), at);
        assert_eq!(later_of(&r), "stopped", "stopped at read {at} of {whole}");
        assert_eq!(print(&alone), before);
    }
    // a peer that goes silent, at every request
    struct Silent<'a>(Peer<'a>, usize);
    impl Source for Silent<'_> {
        fn tip(&mut self) -> Option<(String, Option<Checkpoint>)> { if self.1 == 0 { None } else { self.0.tip() } }
        fn blocks(&mut self, h: &str) -> Option<Vec<Value>> { if self.0.calls + 1 >= self.1 { None } else { self.0.blocks(h) } }
    }
    for n in 0..4 {
        let stop = AtomicBool::new(false);
        let mut own = Ours { z: &alone, reads: 0, stop_at: 0, stop: &stop, from_root: 0 };
        let r = attempt(&alone.config, &mut Silent(peer(&most), n), &mut own, &Goal::Claim, &Limits::default(), &|| i64::MAX, &stop, &mut |_| true);
        assert!(matches!(r, Err(Fail::Later(_))) && print(&alone) == before);
    }
    // the new chain file cannot be written
    let stop = AtomicBool::new(false);
    let mut own = Ours { z: &alone, reads: 0, stop_at: 0, stop: &stop, from_root: 0 };
    let mut left = 12;
    let r = attempt(&alone.config, &mut peer(&most), &mut own, &Goal::Claim, &Limits::default(), &|| i64::MAX, &stop, &mut |_| { left -= 1; left > 0 });
    assert!(matches!(r, Err(Fail::Later(_))) && print(&alone) == before);
}

#[test]
fn limits_end_an_attempt_without_blame_and_before_state_work() {
    let (most, alone, _) = lagging(14);
    for l in [Limits { blocks: 13, ..Limits::default() }, Limits { bytes: 3_000, ..Limits::default() }, Limits { time: Duration::ZERO, ..Limits::default() }] {
        let r = run_with(&alone, &mut peer(&most), Goal::Claim, l, 0);
        assert!(later_of(&r).contains("limit") && !r.replayed, "{l:?}");
    }
    assert!(run_with(&alone, &mut peer(&most), Goal::Claim, Limits { blocks: 14, ..Limits::default() }, 0).result.is_ok(), "exactly the limit");
}

#[test]
fn pauses_double_up_to_a_day_and_a_liar_is_not_asked_again() {
    let mut p = Pauses::default();
    assert!(p.may_ask("a", 0));
    let mut now = 0;
    for pause in [PAUSE_MS, 2 * PAUSE_MS, 4 * PAUSE_MS] {
        p.failed("a", now);
        assert!(!p.may_ask("a", now + pause - 1) && p.may_ask("a", now + pause) && p.may_ask("b", now));
        now += pause;
    }
    for _ in 0..40 { p.failed("a", now); }
    assert!(!p.may_ask("a", now + PAUSE_MAX_MS - 1) && p.may_ask("a", now + PAUSE_MAX_MS));
    p.worked("a");
    assert!(p.may_ask("a", now));
    p.lied("a");
    assert!(!p.may_ask("a", i64::MAX));
}

#[test]
fn the_age_of_our_own_final_counts_blocks_of_both_tips_and_the_clock() {
    let min = 60_000.0;
    assert_eq!(final_age(100, None, 130, 110, 0, min), 30, "our own tip");
    assert_eq!(final_age(100, None, 101, 900, 0, min), 800, "the peer's tip");
    // switched off for three weeks right after a final; a peer that shows a low tip does not hide it
    let day = 86_400_000i64;
    assert_eq!(final_age(100, Some(5 * day), 101, 102, 26 * day, min), 21 * 1440);
    assert_eq!(final_age(100, Some(5 * day), 130, 102, 4 * day, min), 30, "a clock that is behind");
}

#[test]
fn on_a_timed_chain_required_work_and_time_are_checked_before_any_state_work() {
    let r = json!({ "timedHeight": 1, "blockTime": 1000, "initialWork": 16, "stateDepth": 7 });
    let config = Config::from_rules(&r, 1);
    let grow = |z: &mut Chain, n: usize, who: u8, t0: i64| for _ in 0..n { let h = z.height_at(&z.tip); let b = z.decode_(&acct(who).address, 10, t0 + 1000 * h); add(z, &b); };
    let mut ours = Chain::new_(config.clone());
    grow(&mut ours, 5, 1, 100_000_000);
    let mut theirs = Chain::new_(config.clone());
    for b in blocks(&ours) { add(&mut theirs, &b); }
    grow(&mut ours, 10, 1, 100_000_000);
    grow(&mut theirs, 12, 2, 100_000_000);
    let goal = Goal::Checkpoint(blocks(&theirs)[8]["hash"].as_str().unwrap().into());
    let attempt_at = |z: &Chain, now: i64| {
        struct P<'a>(Peer<'a>);
        impl Source for P<'_> { fn tip(&mut self) -> Option<(String, Option<Checkpoint>)> { Some((self.0.z.tip.clone(), None)) } fn blocks(&mut self, h: &str) -> Option<Vec<Value>> { self.0.blocks(h) } }
        let stop = AtomicBool::new(false);
        let mut own = Ours { z: &ours, reads: 0, stop_at: 0, stop: &stop, from_root: 0 };
        let r = attempt(&config, &mut P(peer_of(z)), &mut own, &goal, &Limits::default(), &|| now, &stop, &mut |_| true);
        (r.map(|v| v.tip.height), own.from_root > 1)
    };
    assert_eq!(attempt_at(&theirs, i64::MAX), (Ok(17), true), "the peer's chain with the checkpoint");
    assert_eq!(attempt_at(&theirs, 0), (Err(Fail::Later("a block from the future".into())), false), "our clock may be wrong: no blame");
    let mut none = Chain::new_(config.clone());
    for b in &blocks(&theirs)[..7] { add(&mut none, b); }
    assert_eq!(attempt_at(&none, i64::MAX).0, Err(Fail::Later("its chain does not contain the checkpoint".into())));
    // one more block with a lower required work, or a time before its parent's
    for (field, value) in [("is", json!(1)), ("zaman", json!(1000))] {
        let mut z = Chain::new_(config.clone());
        for b in blocks(&theirs) { add(&mut z, &b); }
        let (mut b, work) = z.candidate(&acct(2).address, 10, 100_020_000);
        b[field] = value;
        find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        put_unchecked(&mut z, &b);
        z.tip = id(&b);
        let (r, replayed) = attempt_at(&z, i64::MAX);
        assert!(matches!(&r, Err(Fail::Lie(w)) if w.ends_with(if field == "is" { "bad-pow" } else { "time-behind" })) && !replayed, "{field}: {r:?}");
    }
}

// ---------------------------------------------------------------- files

struct Dir(PathBuf);
impl Dir { fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-deep-resync-{}-{}", name, std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); Dir(d) } }
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
/// what a node does with its chain file at start
fn load(path: &std::path::Path, start: &str) -> Chain {
    check(path).unwrap();
    let mut z = chain(start);
    for l in std::fs::read_to_string(path).unwrap().lines() { if let Ok(b) = serde_json::from_str::<Value>(l) { let _ = z.add_block(&b, i64::MAX); } }
    z
}
#[test]
fn a_crash_while_the_chain_file_is_replaced_leaves_the_old_or_the_new_chain() {
    let (most, alone, _) = lagging(14);
    let start = alone.config.finality_v2_start.clone().unwrap().1;
    let dir = Dir::new("file");
    let (path, next) = (dir.0.join("zincir.jsonl"), dir.0.join("zincir.jsonl.new"));
    let text = |z: &Chain| blocks(z).iter().map(|b| format!("{b}\n")).collect::<String>();
    let (old, new) = (text(&alone), text(&most));
    // a crash at any moment before the rename: some part of the new version is on disk
    for cut in (0..=new.len()).step_by(new.len() / 40) {
        std::fs::write(&path, &old).unwrap();
        std::fs::write(&next, &new[..cut]).unwrap();
        let z = load(&path, &start);
        assert!(z.tip == alone.tip && !next.exists() && std::fs::read_to_string(&path).unwrap() == old);
    }
    // given up before the commit
    let mut f = NewFile::create(&path).unwrap();
    for b in blocks(&most) { f.line(&b).unwrap(); }
    f.finish().unwrap();
    assert!(next.exists());
    drop(f);
    assert!(!next.exists() && load(&path, &start).tip == alone.tip);
    // committed
    let mut f = NewFile::create(&path).unwrap();
    for b in blocks(&most) { f.line(&b).unwrap(); }
    f.commit().unwrap();
    assert!(!next.exists() && std::fs::read_to_string(&path).unwrap() == new && load(&path, &start).tip == most.tip);
}
#[test]
fn a_stored_halt_survives_restarts_until_a_checkpoint_above_the_fork_decides() {
    let dir = Dir::new("halt");
    let path = dir.0.join("finality-halt.json");
    assert_eq!(Halt::load(&path), Ok(None));
    let h = Halt { reason: "conflicting finals".into(), fork: 10, time: 5, resolved: None };
    h.save(&path).unwrap();
    let on_chain = |x: &str| match x { "below" => Some(10), "above" => Some(11), _ => None };
    for _ in 0..3 {                                                          // every restart
        let s = Halt::load(&path).unwrap().unwrap();
        assert_eq!(s, h);
        assert_eq!(s.state(None, on_chain), Stored::Halted("conflicting finals".into()));
    }
    assert!(matches!(h.state(Some("below"), on_chain), Stored::Halted(w) if w.contains("does not decide")));
    assert!(matches!(h.state(Some("elsewhere"), on_chain), Stored::Halted(w) if w.contains("not on this node's chain yet")));
    assert_eq!(h.state(Some("above"), on_chain), Stored::Resolved("above".into()));
    // the decision is kept, also without the option at the next start
    Halt { resolved: Some("above".into()), ..h.clone() }.save(&path).unwrap();
    assert_eq!(Halt::load(&path).unwrap().unwrap().state(None, on_chain), Stored::Resolved("above".into()));
    // a file that cannot be read is no reason to go on
    for broken in ["", "{", "{}", r#"{"reason":"x","fork":"1","time":1}"#] { std::fs::write(&path, broken).unwrap(); assert!(Halt::load(&path).is_err(), "{broken}"); }
}

#[test]
fn a_fork_inside_an_old_public_stall_is_refused() {
    // The public chain had one stall of more than E blocks and has been finalizing normally for 12 epochs since. Three of twelve members build a
    // branch that forks inside that stall. Both first finals are RECOVERY and nobody is slashable, but ours was decided far more than W ago.
    let m = group(12);
    let mut log = Vec::new();
    let mut a = common(&m, 8, &mut log);
    rounds(&mut a, 3, &[], &mut log, 1);
    let mut b = copy(&a);
    rounds(&mut a, 10, &[], &mut log, 1);
    rounds(&mut a, 100, &m[3..], &mut log, 1);
    rounds(&mut b, 113, &m[..3], &mut log, 2);
    let before = print(&a);
    let r = run(&a, &mut peer(&b));
    assert!(old_of(&r).contains("it forks below our final block") && !r.replayed);
    assert!(print(&a) == before && halt(&a).is_none() && matches!(a.vote_choice(), Some(Ok(_))));
    assert!(fin::evidence_per_voter(&log).is_empty());
}

// Finality v2, version 4 ("kilit" package; CONSENSUS-FIXES.md section 4): deterministic counterexamples, run through the pure
// rules of jj_core::finality on hand-built block trees.
//
// Accountable safety, checked everywhere: if two conflicting checkpoints are final on two branches, enough members of some
// epoch set signed a slashable pair of votes for `kanit` to exclude them.
//
// - Sarmal's two counterexamples and the two found in version 3 (same target / other source, lagging branch), each run with
//   the rule that defeats it switched off (the failure is visible) and with version 4 (it is not).
// - The span rule (K1): a link needs 2/3 of every epoch set it spans. `cross_epoch_surround_*` and `span_rule_four_members_*`
//   break with it off and hold with it on; `permanent_loss_*` shows finality coming back after K epochs (recovery path).
// - The seeded random simulator (module `sim` below): forks, partitions, delays, Byzantine voters below 1/3 of every set,
//   a vote-withholding miner, membership churn at the delta limit with a backlog, forks around epoch boundaries, permanent
//   loss, long partitions with recovery on both sides, and a liveness smoke test. `sim_halt_rule_*` runs scenarios that must
//   produce conflicting finals and checks the halt rule on them. `sim_sweep_large` is #[ignore]: run manually
//   with `cargo test --release --test finality_sim -- --ignored --nocapture`.
//
// - Bonded membership (bondHeight): the same simulator with bonds per block (`Setup::bonds`), entries, exits, slashing, and the
//   invariant that after the grace nobody counts without a bond and every bond outlasts membership by W = 2E; and a deterministic
//   mass exit (`mass_exit_*`) that breaks with delta-limited leaves and holds with the rule.
//
// Run: cargo test --release --test finality_sim -- --nocapture
use jj_core::bond::{BondRules, BondView, Bonds};
use jj_core::chain::sha;
use jj_core::finality::*;
use jj_core::votelog::{floor_of, Guard, VoteLog, LOG_FILE};
use jj_core::wallet::{account_from_seed, Account};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

// ---------------------------------------------------------------- a hand-built world

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn group(from: u8, n: u8) -> Vec<Account> { (from..from + n).map(acct).collect() }
fn set_of(g: &[&Account]) -> MemberSet { MemberSet::of(g.iter().map(|a| a.address.clone())) }

/// A block tree with, per block, the wanted members of its state (candidates by score) and the `oy` records it carries.
/// Epoch sets are computed as the chain would: S(e) = next_epoch_set(S(e - 1), wanted_set(...) at the snapshot block).
struct World {
    tree: MapTree,
    names: BTreeMap<String, String>,
    /// candidates in the state after each block (version 3: M(X) itself)
    wanted: BTreeMap<String, MemberSet>,
    recs: BTreeMap<String, Vec<Vote>>,
    /// every vote ever signed (included anywhere or not): the evidence available to `kanit`
    pool: Vec<Vote>,
    start: String,
    /// records that break a rule are left out (as a miner would) instead of panicking
    lenient: bool,
    memo_state: RefCell<HashMap<(String, String), BranchState>>,
    memo_set: RefCell<HashMap<(String, String), MemberSet>>,
}
impl World {
    fn new(start: &str, members: &MemberSet) -> World {
        let mut w = World { tree: MapTree::new(), names: BTreeMap::new(), wanted: BTreeMap::new(), recs: BTreeMap::new(), pool: Vec::new(),
            start: sha(start), lenient: false, memo_state: RefCell::new(HashMap::new()), memo_set: RefCell::new(HashMap::new()) };
        w.tree.add(&sha(start), None, 0);
        w.names.insert(sha(start), start.into());
        w.wanted.insert(sha(start), members.clone());
        w
    }
    fn block(&mut self, name: &str, parent: &str, members: &MemberSet) {
        let height = self.tree.height(&sha(parent)).expect("parent") + 1;
        self.tree.add(&sha(name), Some(&sha(parent)), height);
        self.names.insert(sha(name), name.into());
        self.wanted.insert(sha(name), members.clone());
    }
    /// a chain of blocks with the given names under `parent`, each the child of the one before
    fn blocks(&mut self, parent: &str, names: &[&str], members: &MemberSet) {
        let mut p = parent.to_string();
        for n in names { self.block(n, &p, members); p = n.to_string(); }
    }
    fn cp(&self, name: &str) -> Checkpoint { self.tree.checkpoint(&sha(name)).expect(name) }
    fn link(&self, s: &str, t: &str) -> Link { Link::new("0", self.cp(s), self.cp(t)) }
    /// `who` sign (s -> t); the votes go to the pool and, as `oy` records, into block `carrier`
    fn vote(&mut self, carrier: &str, who: &[&Account], s: &str, t: &str) {
        let l = self.link(s, t);
        for a in who {
            let v = Vote { link: l.clone(), voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()) };
            self.pool.push(v.clone());
            self.recs.entry(sha(carrier)).or_default().push(v);
        }
        self.memo_state.borrow_mut().clear();
        self.memo_set.borrow_mut().clear();
    }
    /// `vote` into a block whose state nobody has asked for yet: the computed states stay valid (long chains)
    fn vote_fresh(&mut self, carrier: &str, who: &[&Account], l: &Link) {
        assert!(!self.memo_state.borrow().keys().any(|(_, h)| *h == sha(carrier)), "the state of {} is already computed", carrier);
        for a in who { self.recs.entry(sha(carrier)).or_default().push(Vote { link: l.clone(), voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()) }); }
    }
    fn name(&self, c: &Checkpoint) -> String { self.names.get(&c.hash).cloned().unwrap_or_else(|| c.hash[..8].into()) }
    fn key(r: &Rules) -> String { format!("{:?}", r) }
    /// the member set behind a checkpoint (see `finality::Sets`)
    fn set(&self, c: &Checkpoint, r: &Rules) -> MemberSet {
        if r.checks.finality_sets { return self.wanted[&c.hash].clone(); }
        if let Some(m) = self.memo_set.borrow().get(&(Self::key(r), c.hash.clone())) { return m.clone(); }
        let start_h = 0;
        let m = if c.height == start_h { self.wanted[&self.start].clone() } else {
            let e = c.height / r.epoch_blocks + 1;          // the epoch whose snapshot this is
            let prev_h = r.snapshot(e - 1, start_h);
            let prev = self.tree.checkpoint(&self.tree.ancestor_at(&c.hash, prev_h).unwrap()).unwrap();
            let st = self.state_at(&c.hash, r);
            let w = wanted_set(&self.wanted[&c.hash], st.excluded(), st.last_votes(), c.height, r);
            next_epoch_set(&self.set(&prev, r), &w, &c.hash, r)
        };
        self.memo_set.borrow_mut().insert((Self::key(r), c.hash.clone()), m.clone());
        m
    }
    fn state_at(&self, hash: &str, r: &Rules) -> BranchState {
        if let Some(s) = self.memo_state.borrow().get(&(Self::key(r), hash.to_string())) { return s.clone(); }
        let st = match self.tree.parent(hash) {
            None => BranchState::start("0", self.tree.checkpoint(hash).unwrap()),
            Some(p) => {
                let before = self.state_at(&p, r);
                let c = self.tree.checkpoint(hash).unwrap();
                let sets = |x: &Checkpoint| self.set(x, r);
                let recs = self.recs.get(hash).map(|v| v.as_slice()).unwrap_or(&[]);
                if self.lenient { before.extend_filtered(&self.tree, &c, recs, &[], &sets, r).unwrap().0 }
                else { before.extend(&self.tree, &c, recs, &[], &sets, r).unwrap_or_else(|e| panic!("block {} invalid: {}", self.name(&c), e)) }
            }
        };
        self.memo_state.borrow_mut().insert((Self::key(r), hash.to_string()), st.clone());
        st
    }
    fn state(&self, tip: &str, r: &Rules) -> BranchState { self.state_at(&sha(tip), r) }
}

/// What the tips show together.
#[derive(Debug)]
struct Outcome {
    /// pairs of conflicting final checkpoints (names)
    conflicts: Vec<(String, String)>,
    /// identities with a slashable pair in the pool
    slashable: BTreeSet<String>,
    /// largest share of slashable members over the sets the tips counted with, as (slashable, size, where)
    worst: (usize, usize, String),
}
impl Outcome {
    /// at least 1/3 of some set is slashable, or there is no conflict
    fn accountable(&self) -> bool { self.conflicts.is_empty() || self.worst.0 * 3 >= self.worst.1 }
}
/// the sets the rules may have counted with on the path to `tip`: v4 every epoch snapshot set, v3 M(X) of every final X
fn relevant_sets(w: &World, tip: &str, r: &Rules) -> Vec<(MemberSet, String)> {
    let st = w.state(tip, r);
    if r.checks.finality_sets { return st.finals().iter().map(|x| (w.set(x, r), w.name(x))).collect(); }
    let top = r.epoch(st.tip.height);
    (0..=top).map(|e| {
        let h = r.snapshot(e, 0);
        let c = w.tree.checkpoint(&w.tree.ancestor_at(&st.tip.hash, h).unwrap()).unwrap();
        (w.set(&c, r), format!("S({}) on {}", e, tip))
    }).collect()
}
fn outcome(w: &World, tips: &[&str], r: &Rules, slashable: fn(&Link, &Link) -> bool) -> Outcome {
    let finals: BTreeSet<Checkpoint> = tips.iter().flat_map(|t| w.state(t, r).finals()).collect();
    let mut conflicts = Vec::new();
    let l: Vec<&Checkpoint> = finals.iter().collect();
    for i in 0..l.len() { for j in i + 1..l.len() {
        if conflicting(&w.tree, l[i], l[j]) { conflicts.push((w.name(l[i]), w.name(l[j]))); }
    } }
    let mut bad = BTreeSet::new();
    for (i, a) in w.pool.iter().enumerate() { for b in &w.pool[i + 1..] {
        if a.voter == b.voter && slashable(&a.link, &b.link) { bad.insert(a.voter.clone()); }
    } }
    let worst = tips.iter().flat_map(|t| relevant_sets(w, t, r)).filter(|(m, _)| !m.is_empty()).map(|(m, name)| {
        (m.0.iter().filter(|a| bad.contains(*a)).count(), m.len(), name)
    }).max_by(|a, b| (a.0 * b.1).cmp(&(b.0 * a.1))).unwrap();
    Outcome { conflicts, slashable: bad, worst }
}
fn report(name: &str, o: &Outcome) {
    println!("{}: conflicts {:?}, slashable {}, worst {} of {} ({})", name, o.conflicts, o.slashable.len(), o.worst.0, o.worst.1, o.worst.2);
}
/// version 4 with a given E; delta = max(1, n/4)
fn v4(e: i64) -> Rules { Rules { first: 0, epoch_blocks: e, every: 1, inactivity_blocks: 2 * e.min(BIG), min_members: 3, change_bps: 2500, change_min: 1, span_epochs: 3, activity_per_block: 16, checks: Checks::ALL } }
/// the span rule off: only the endpoint epochs' sets (the design before K1)
fn endpoints(e: i64) -> Rules { with(e, Checks { span: false, ..Checks::ALL }) }
/// the stall rule off (no RECOVERY marks), and with it the span rule off too
fn no_stall(r: Rules) -> Rules { Rules { checks: Checks { stall_rule: false, ..r.checks }, ..r } }
/// the span rule off: only the target epoch's set
fn target_only(e: i64) -> Rules { with(e, Checks { span: false, source_epoch: false, ..Checks::ALL }) }
fn with(e: i64, checks: Checks) -> Rules { Rules { checks, ..v4(e) } }
fn finals_of(w: &World, tip: &str, r: &Rules) -> Vec<String> { w.state(tip, r).finals().iter().map(|c| w.name(c)).collect() }
fn has_conflict(o: &Outcome, a: &str, b: &str) -> bool { o.conflicts.iter().any(|(x, y)| (x == a && y == b) || (x == b && y == a)) }
const BIG: i64 = 1_000_000;

/// The claim, checked on the tips: for every conflicting final pair, either more than 1/3 of a common epoch set (snapshot at
/// or below the fork) signed slashable pairs, or one of the two branches had a RECOVERY finalization decided after the fork.
fn claim_holds(w: &World, tips: &[&str], r: &Rules) -> bool {
    let states: Vec<BranchState> = tips.iter().map(|t| w.state(t, r)).collect();
    let bad: BTreeSet<String> = find_evidence(&w.pool).iter().map(|e| e.voter().to_string()).collect();
    for (i, si) in states.iter().enumerate() { for sj in &states[i + 1..] {
        for a in si.finals() { for b in sj.finals() {
            if !conflicting(&w.tree, &a, &b) { continue; }
            let (mut lo, mut hi) = (0, a.height.min(b.height));
            while lo < hi { let mid = (lo + hi + 1) / 2; if w.tree.ancestor_at(&a.hash, mid) == w.tree.ancestor_at(&b.hash, mid) { lo = mid; } else { hi = mid - 1; } }
            let f = lo;
            if si.recovery_after(f) || sj.recovery_after(f) { continue; }
            let slashed = (0..=r.epoch(f) + 1).filter(|e| r.snapshot(*e, 0) <= f).any(|e| {
                let h = r.snapshot(e, 0);
                let m = w.set(&w.tree.checkpoint(&w.tree.ancestor_at(&a.hash, h).unwrap()).unwrap(), r);
                3 * m.0.iter().filter(|x| bad.contains(*x)).count() > m.len()
            });
            if !slashed { return false; }
        } }
    } }
    true
}

// ---------------------------------------------------------------- Sarmal's first counterexample (version 1)

/// "s is locked. More than 2/3 vote (s -> A4), A4 is locked. Members who have not seen A4's lock vote (s -> B5) on the heavier
/// branch B; B5 passes 2/3 too. No double vote (heights differ), no surround (equal sources)."
fn sarmal_1() -> (World, Vec<Account>) {
    let m = group(10, 6);
    let r: Vec<&Account> = m.iter().collect();
    let all = set_of(&r);
    let mut w = World::new("s", &all);
    w.blocks("s", &["a1", "a2", "a3", "a4"], &all);           // a<k> at height k
    w.blocks("s", &["b1", "b2", "b3", "b4", "b5"], &all);
    w.vote("a2", &r[..5], "s", "a1");                          // (s -> A) by m0..m4
    w.vote("b3", &r[1..], "s", "b2");                          // (s -> B, one height higher) by m1..m5
    (w, m)
}

#[test]
fn sarmal_1_breaks_version_1() {
    let (w, _) = sarmal_1();
    let v1 = with(BIG, Checks { two_stage: false, source_epoch: false, source_bound: false, ..Checks::ALL });
    let o = outcome(&w, &["a4", "b5"], &v1, is_slashable);
    report("sarmal 1, version 1", &o);
    assert_eq!(finals_of(&w, "a4", &v1), vec!["s", "a1"]);
    assert_eq!(finals_of(&w, "b5", &v1), vec!["s", "b2"]);
    assert!(!o.conflicts.is_empty() && o.slashable.is_empty() && !o.accountable(), "version 1: conflicting finals, nobody slashable");
}

#[test]
fn sarmal_1_is_only_justified_in_version_4() {
    let (mut w, m) = sarmal_1();
    let r: Vec<&Account> = m.iter().collect();
    let st_a = w.state("a4", &v4(BIG));
    let st_b = w.state("b5", &v4(BIG));
    assert!(st_a.is_justified(&w.cp("a1")) && st_b.is_justified(&w.cp("b2")), "both justified: conflicting justified is normal");
    assert_eq!(finals_of(&w, "a4", &v4(BIG)), vec!["s"]);
    assert_eq!(finals_of(&w, "b5", &v4(BIG)), vec!["s"]);
    // finalizing both needs (a1 -> a2) and (b2 -> b3): (a1 -> a2) and (s -> b2) are a double vote at height 2,
    // signed by the overlap m1..m4 (4 of 6): conflicting finals come only with slashable votes, and the evidence is found
    w.vote("a3", &r[..5], "a1", "a2");
    w.vote("b4", &r[1..], "b2", "b3");
    let o = outcome(&w, &["a4", "b5"], &v4(BIG), is_slashable);
    report("sarmal 1, version 4, both finalized", &o);
    assert!(!o.conflicts.is_empty() && o.accountable() && o.slashable.len() == 4);
    let ev = find_evidence(&w.pool);
    assert!(!ev.is_empty() && ev.iter().all(|e| check_evidence(e).is_ok()));
}

// ---------------------------------------------------------------- Sarmal's second counterexample (version 2)

/// "P final, s justified. On branch 1, (s -> c1) finalizes s; branch 2 (jumping from s to t2) sees s only as justified.
/// Branch 1 links count with M(s), branch 2 links with M(P): (c1 -> c1') and (s -> t2) are a double vote, but the two 2/3 are
/// of different sets." Here the state wants X at P and Y from s on (disjoint).
fn sarmal_2() -> (World, Vec<Account>, Vec<Account>) {
    let (x, y) = (group(30, 4), group(40, 4));
    let (xr, yr): (Vec<&Account>, Vec<&Account>) = (x.iter().collect(), y.iter().collect());
    let (mx, my) = (set_of(&xr), set_of(&yr));
    let mut w = World::new("P", &mx);
    w.block("s", "P", &my);
    w.blocks("s", &["c1", "c1'", "k4", "k5", "k6"], &my);
    w.blocks("s", &["x2", "t2", "t2'", "u5", "u6"], &mx);
    w.vote("c1", &xr, "P", "s");
    w.vote("x2", &xr, "P", "s");
    w.vote("c1'", &xr, "s", "c1");
    w.vote("k4", &yr, "c1", "c1'");
    w.vote("t2'", &xr, "s", "t2");
    w.vote("u5", &xr, "t2", "t2'");
    (w, x, y)
}

#[test]
fn sarmal_2_breaks_finality_based_single_sets() {
    let (w, _, _) = sarmal_2();
    let single = with(BIG, Checks { double_set: false, ..Checks::V3 });
    let o = outcome(&w, &["k6", "u6"], &single, is_slashable);
    report("sarmal 2, version 2 (single finality set)", &o);
    assert_eq!(finals_of(&w, "k6", &single), vec!["P", "s", "c1"]);
    assert_eq!(finals_of(&w, "u6", &single), vec!["P", "t2"]);
    assert!(has_conflict(&o, "c1", "t2") && o.slashable.is_empty() && !o.accountable());
}

#[test]
fn sarmal_2_holds_in_version_4() {
    // Epoch sets do not follow finality: within the epoch both branches count with S = X. Y's records are not even valid
    // (Y is not in the set), so a miner leaves them out; c1 is not final.
    let (mut w, x, _) = sarmal_2();
    w.lenient = true;
    let o = outcome(&w, &["k6", "u6"], &v4(BIG), is_slashable);
    report("sarmal 2, version 4", &o);
    assert_eq!(finals_of(&w, "k6", &v4(BIG)), vec!["P", "s"]);
    assert!(o.conflicts.is_empty());
    // to finalize c1 X must sign (c1 -> c1'), a double vote with (s -> t2) at height 3: all of S slashable
    let xr: Vec<&Account> = x.iter().collect();
    w.vote("k5", &xr, "c1", "c1'");
    let o = outcome(&w, &["k6", "u6"], &v4(BIG), is_slashable);
    report("sarmal 2, version 4, X signs both", &o);
    assert!(has_conflict(&o, "c1", "t2") && o.accountable() && o.worst.0 == 4 && o.worst.1 == 4);
}

// ---------------------------------------------------------------- the double vote must cover "same target, other source"

/// The literal version-3 spec line: double vote = same target height AND different targets.
fn narrow_slashable(a: &Link, b: &Link) -> bool {
    a.root == b.root && (a.target.height == b.target.height && a.target != b.target) || surrounds(a, b) || surrounds(b, a)
}

/// X signs (1 -> 2) on branch 1 and (0 -> 2) on branch 2: same target, other source. Shown under version 3 (where it was found):
/// with the narrow reading nothing is slashable. With the approved strict reading all of M(0) is.
#[test]
fn same_target_other_source_breaks_the_narrow_double_vote() {
    let (x, y) = (group(50, 3), group(60, 3));
    let (xr, yr): (Vec<&Account>, Vec<&Account>) = (x.iter().collect(), y.iter().collect());
    let (mx, my) = (set_of(&xr), set_of(&yr));
    let xy: Vec<&Account> = xr.iter().chain(yr.iter()).copied().collect();
    let mut w = World::new("0", &mx);
    w.blocks("0", &["1", "2", "3", "4", "5", "6"], &my);
    w.blocks("2", &["3'", "4'", "5'", "6'", "7'"], &mx);
    w.vote("2", &xr, "0", "1");
    w.vote("3", &xr, "1", "2");
    w.vote("4", &xy, "2", "3");
    w.vote("5", &yr, "3", "4");
    w.vote("3'", &xr, "0", "2");
    w.vote("5'", &xr, "2", "4'");
    w.vote("6'", &xr, "4'", "5'");
    let v3 = with(BIG, Checks::V3);
    assert_eq!(finals_of(&w, "6", &v3), vec!["0", "1", "2", "3"]);
    assert_eq!(finals_of(&w, "7'", &v3), vec!["0", "4'"]);
    let narrow = outcome(&w, &["6", "7'"], &v3, narrow_slashable);
    report("same target other source, narrow double vote", &narrow);
    assert!(!narrow.conflicts.is_empty() && narrow.slashable.is_empty() && !narrow.accountable());
    let strict = outcome(&w, &["6", "7'"], &v3, is_slashable);
    assert!(strict.accountable() && strict.worst.0 == 3 && strict.worst.1 == 3, "all of M(0) signed (1 -> 2) and (0 -> 2)");
    // version 4: the same records; Y is not in the epoch set, its records are left out; nothing conflicting is final
    w.lenient = true;
    assert!(outcome(&w, &["6", "7'"], &v4(BIG), is_slashable).accountable());
}

// ---------------------------------------------------------------- the lagging branch (version 3 hole) under version 4

/// The version-3 hole: branch 2's miner leaves X's finalizing votes (1 -> 2) and (3 -> 4) out, so branch 2 is two finals behind
/// and counted with X while branch 1 already counts with Y. Version 3: conflicting finals, nothing slashable.
fn lagging(x: &[&Account], y: &[&Account], mx: &MemberSet, my: &MemberSet) -> World {
    let mut w = World::new("0", mx);
    w.blocks("0", &["1", "2", "3", "4", "5", "6", "7", "8"], my);
    w.blocks("4", &["5'", "6'", "7'", "8'"], mx);
    w.vote("2", x, "0", "1");
    w.vote("4", x, "1", "3");
    w.vote("5", x, "1", "2");
    w.vote("5", x, "3", "4");
    w.vote("6", y, "4", "5");
    w.vote("7", y, "5", "6");
    w.vote("6'", x, "3", "5'");
    w.vote("7'", x, "5'", "6'");
    w
}

#[test]
fn lagging_branch_breaks_version_3_and_holds_in_version_4() {
    let (x, y) = (group(70, 3), group(80, 3));
    let (xr, yr): (Vec<&Account>, Vec<&Account>) = (x.iter().collect(), y.iter().collect());
    let mut w = lagging(&xr, &yr, &set_of(&xr), &set_of(&yr));
    let v3 = with(BIG, Checks::V3);
    assert_eq!(finals_of(&w, "8", &v3), vec!["0", "1", "3", "4", "5"]);
    assert_eq!(finals_of(&w, "8'", &v3), vec!["0", "5'"]);
    let o = outcome(&w, &["8", "8'"], &v3, is_slashable);
    report("lagging branch, version 3", &o);
    assert!(has_conflict(&o, "5", "5'") && o.slashable.is_empty() && !o.accountable(), "the version-3 hole is visible");
    // version 4, for every epoch length from 2 to 10 and one long epoch: the sets follow heights (and change by at most delta),
    // never finality; records of non-members are left out by the miner. Safety must hold.
    w.lenient = true;
    for e in [2, 3, 4, 5, 6, 8, 10, BIG] {
        let o = outcome(&w, &["8", "8'"], &v4(e), is_slashable);
        report(&format!("lagging branch, version 4, E = {}", e), &o);
        assert!(o.conflicts.is_empty(), "E = {}: no conflicting finals", e);
    }
}

#[test]
fn lagging_branch_within_the_change_bound_holds_in_version_4() {
    // 12 members; the state wants 3 of them replaced (1/4); m4, m5, m6 sign on both sides
    let m = group(90, 12);
    let abc = group(110, 3);
    let m0: Vec<&Account> = m.iter().collect();
    let m1: Vec<&Account> = m[..9].iter().chain(abc.iter()).collect();
    let xside: Vec<&Account> = m[3..].iter().collect();
    let yside: Vec<&Account> = abc.iter().chain(m[..6].iter()).collect();
    let mut w = lagging(&xside, &yside, &set_of(&m0), &set_of(&m1));
    let v3 = with(BIG, Checks::V3);
    let o = outcome(&w, &["8", "8'"], &v3, is_slashable);
    report("lagging branch, 1/4 change, version 3", &o);
    assert!(!o.conflicts.is_empty() && o.worst.0 == 3 && o.worst.1 == 12 && !o.accountable(), "version 3: only 1/4 slashable");
    w.lenient = true;
    for e in [2, 3, 4, 5, 6, 8, 10, BIG] {
        let o = outcome(&w, &["8", "8'"], &v4(e), is_slashable);
        report(&format!("lagging branch, 1/4 change, version 4, E = {}", e), &o);
        assert!(o.conflicts.is_empty() || o.accountable(), "E = {}", e);
    }
}

// ---------------------------------------------------------------- the span rule across an epoch boundary

/// E = 8, delta = 3 of 12. The state wants P at the start block, Q at block 8 and P again at block 16, so S(1) = P, S(2) = Q,
/// S(3) = P (3 leave and 3 join each time: exactly delta). Q = a1..a9 + c1..c3, P = a4..a9 + c1..c3 + d1..d3.
///
///   common     block 10:  (0 -> 9)   all of P          S(0) = S(1) = P: 9 justified
///   branch 1   block 23:  (9 -> 22)  a4..a9, c1..c3    S(1) = P, S(2) = Q: 22 justified
///              block 24:  (22 -> 23) a1..a9            S(2) = Q: 22 final
///   branch 2 (forks after 21, 5 blocks deep; every snapshot 0, 8, 16 is shared)
///              block 25': (9 -> 24') a4..a6, c1..c3, d1..d3   epochs 1, 2, 3: P, Q, P
///              block 26': (24' -> 25') the same             S(3) = P
///
/// (9 -> 24') skips epoch 2 entirely. With only the endpoint sets (P, P) or only the target set it counts, 22 and 24' are
/// both final and only a4, a5, a6 (3 of 12, fewer than 1/3) are slashable. The span rule needs 2/3 of Q too (only 6 of the
/// voters are in Q): refused, no conflict.
fn cross_epoch() -> World {
    let a = group(130, 9);
    let c = group(140, 3);
    let d = group(150, 3);
    let q: Vec<&Account> = a.iter().chain(c.iter()).collect();
    let p: Vec<&Account> = a[3..].iter().chain(c.iter()).chain(d.iter()).collect();
    let (mp, mq) = (set_of(&p), set_of(&q));
    let mut w = World::new("0", &mp);
    let main: Vec<String> = (1..=27).map(|i| i.to_string()).collect();
    for (i, n) in main.iter().enumerate() {
        let parent = if i == 0 { "0".to_string() } else { main[i - 1].clone() };
        let wanted = if (8..16).contains(&(i + 1)) { &mq } else { &mp };
        w.block(n, &parent, wanted);
    }
    let side: Vec<String> = (22..=27).map(|i| format!("{}'", i)).collect();
    let snames: Vec<&str> = side.iter().map(|s| s.as_str()).collect();
    w.blocks("21", &snames, &mp);
    w.vote("10", &p, "0", "9");
    let v1: Vec<&Account> = a[3..].iter().chain(c.iter()).collect();
    w.vote("23", &v1, "9", "22");
    let q1: Vec<&Account> = a.iter().collect();
    w.vote("24", &q1, "22", "23");
    let q2: Vec<&Account> = a[3..6].iter().chain(c.iter()).chain(d.iter()).collect();
    w.vote("25'", &q2, "9", "24'");
    w.vote("26'", &q2, "24'", "25'");
    w
}

#[test]
fn cross_epoch_surround_breaks_without_the_span_rule() {
    let w = cross_epoch();
    // with the stall rule off: 22 is 22 blocks above the previous final (E = 8), so the stall rule would mark it RECOVERY
    // and the claim would hold through that; the span rule is shown separately in `span_rule_needed_with_the_stall_rule`
    for (name, r) in [("endpoint sets", no_stall(endpoints(8))), ("target set only", no_stall(target_only(8)))] {
        assert!(finals_of(&w, "27", &r).contains(&"22".to_string()), "{}", name);
        assert!(finals_of(&w, "27'", &r).contains(&"24'".to_string()), "{}", name);
        let o = outcome(&w, &["27", "27'"], &r, is_slashable);
        report(&format!("cross-epoch surround, {}", name), &o);
        assert!(has_conflict(&o, "22", "24'") && o.slashable.len() == 3 && (o.worst.0, o.worst.1) == (3, 12));
        assert!(!o.accountable() && !claim_holds(&w, &["27", "27'"], &r), "{}: 3 rule-breakers of 12 suffice", name);
        let on = Rules { checks: Checks { stall_rule: true, ..r.checks }, ..r };
        assert!(claim_holds(&w, &["27", "27'"], &on) && w.state("27", &on).mark(22).unwrap().recovery, "{}: the stall rule marks 22 RECOVERY", name);
    }
}

#[test]
fn cross_epoch_surround_holds_with_the_span_rule() {
    let mut w = cross_epoch();
    w.lenient = true;
    let r = v4(8);
    assert!(finals_of(&w, "27", &r).contains(&"22".to_string()));
    assert!(!w.state("27'", &r).is_justified(&w.cp("24'")), "(9 -> 24') lacks 2/3 of S(2) = Q");
    let o = outcome(&w, &["27", "27'"], &r, is_slashable);
    report("cross-epoch surround, span rule", &o);
    assert!(o.conflicts.is_empty() && w.state("27'", &r).first_escape.is_none());
}

/// The coordinator's small example: 4 members, delta 1, E = 8. P = {a, b, c, d} (S(0), S(1), S(3)), Q = {a, b, c, e} (S(2)).
/// b breaks the rules; partition after block 21: Q side a, e, b; P side c, d, b. 9 is justified by all; (9 -> 17) by a, b, c is
/// carried only on the Q side (the P side never learns that 17 is justified, so c and d vote from 9 there, honestly).
///   Q side: (17 -> 22) a, e, b in S(2) = Q; (22 -> 23): 22 final.
///   P side: (9 -> 24') c, d, b: epochs 1, 2, 3 = P, Q, P; (24' -> 25'): 24' final if (9 -> 24') counted.
/// Only b is slashable ((9 -> 24') surrounds (17 -> 22) and (22 -> 23)): 1 of 4.
fn four_members() -> (World, Vec<Account>) {
    let m: Vec<Account> = group(170, 5);              // a b c d e
    let (a, b, c, d, e) = (&m[0], &m[1], &m[2], &m[3], &m[4]);
    let (mp, mq) = (set_of(&[a, b, c, d]), set_of(&[a, b, c, e]));
    let mut w = World::new("0", &mp);
    let main: Vec<String> = (1..=27).map(|i| i.to_string()).collect();
    for (i, n) in main.iter().enumerate() {
        let parent = if i == 0 { "0".to_string() } else { main[i - 1].clone() };
        w.block(n, &parent, if (8..16).contains(&(i + 1)) { &mq } else { &mp });
    }
    let side: Vec<String> = (22..=27).map(|i| format!("{}'", i)).collect();
    let snames: Vec<&str> = side.iter().map(|s| s.as_str()).collect();
    w.blocks("21", &snames, &mp);
    w.vote("10", &[a, b, c, d], "0", "9");
    w.vote("22", &[a, b, c], "9", "17");
    w.vote("23", &[a, e, b], "17", "22");
    w.vote("24", &[a, e, b], "22", "23");
    w.vote("25'", &[c, d, b], "9", "24'");
    w.vote("26'", &[c, d, b], "24'", "25'");
    (w, m)
}

#[test]
fn span_rule_four_members_breaks_when_off_and_holds_when_on() {
    let (mut w, m) = four_members();
    for (name, r) in [("endpoint sets", no_stall(endpoints(8))), ("target set only", no_stall(target_only(8)))] {
        let o = outcome(&w, &["27", "27'"], &r, is_slashable);
        report(&format!("four members, {}", name), &o);
        assert!(has_conflict(&o, "22", "24'"), "{}", name);
        assert_eq!(o.slashable, [m[1].address.clone()].into(), "{}: only b", name);
        assert!(!o.accountable() && !claim_holds(&w, &["27", "27'"], &r), "{}: one rule-breaker of four", name);
    }
    w.lenient = true;
    let o = outcome(&w, &["27", "27'"], &v4(8), is_slashable);
    report("four members, span rule", &o);
    assert!(o.conflicts.is_empty() && claim_holds(&w, &["27", "27'"], &v4(8)), "span rule: (9 -> 24') needs 3 of Q, has b and c only");
    // beyond K epochs the recovery path counts the P side's link with its target set: conflicting finals, but marked RECOVERY
    let (c, d, b) = (&m[2], &m[3], &m[1]);
    let far: Vec<String> = (28..=42).map(|i| format!("{}'", i)).collect();
    let fnames: Vec<&str> = far.iter().map(|s| s.as_str()).collect();
    let m27 = w.wanted[&sha("27'")].clone();
    w.blocks("27'", &fnames, &m27);
    w.vote("41'", &[c, d, b], "9", "40'");          // epochs 1..=5: more than K = 3
    w.vote("42'", &[c, d, b], "40'", "41'");
    let st = w.state("42'", &v4(8));
    assert!(st.is_final(&w.cp("40'")) && st.first_escape.is_some() && st.mark(40).unwrap().recovery, "the span escape finalizes, marked RECOVERY");
    assert_eq!(st.lock(40), Lock::Recovery);
    let o = outcome(&w, &["27", "42'"], &v4(8), is_slashable);
    assert!(has_conflict(&o, "22", "40'"), "no guarantee in RECOVERY: the conflict is there to be detected");
    assert!(claim_holds(&w, &["27", "42'"], &v4(8)), "the claim holds through the RECOVERY mark");
}

// ---------------------------------------------------------------- the span rule is still needed with the stall rule

/// All finalizations after the fork are within E of their previous final (no RECOVERY), yet without the span rule a link of
/// branch 2 skips the epoch of branch 1's final. It can, because the source lower bound uses the finals known when the link
/// is counted: branch 2 counts (13 -> 25') before it learns that 19 is final (the miner adds (19 -> 20) only afterwards).
/// E = 8, delta = 3 of 12; the state wants Q at blocks 8..15, P elsewhere: S(0) = S(1) = P, S(2) = Q, S(3) = P.
///   common     block 14: (0 -> 13) all of P; block 15: (13 -> 14) all of P (13 final, decided before the fork: RECOVERY there)
///              block 20: (13 -> 19) a4..a9, c1..c3 (epochs 1, 2: P, Q)
///   branch 1   block 22: (19 -> 20) a1..a9 (Q): 19 final, 6 above 13;  23: (19 -> 22);  24: (22 -> 23): 22 final
///   branch 2   block 26': (13 -> 25') a4..a6, c1..c3, d1..d3: epochs 1, 2, 3 = P, Q, P
///              block 27': (19 -> 20) the same votes: 19 final;  28': (25' -> 26'): 25' final, 6 above 19
/// Span rule off: 22 and 25' final, a4, a5, a6 slashable (3 of 12), no RECOVERY after the fork: the claim breaks.
/// Span rule on: (13 -> 25') needs 2/3 of Q, has 6 of 12: refused.
#[test]
fn span_rule_needed_with_the_stall_rule() {
    let a = group(220, 9);
    let c = group(230, 3);
    let d = group(233, 3);
    let q: Vec<&Account> = a.iter().chain(c.iter()).collect();
    let p: Vec<&Account> = a[3..].iter().chain(c.iter()).chain(d.iter()).collect();
    let (mp, mq) = (set_of(&p), set_of(&q));
    let mut w = World::new("0", &mp);
    let main: Vec<String> = (1..=30).map(|i| i.to_string()).collect();
    for (i, n) in main.iter().enumerate() {
        let parent = if i == 0 { "0".to_string() } else { main[i - 1].clone() };
        w.block(n, &parent, if (8..16).contains(&(i + 1)) { &mq } else { &mp });
    }
    let side: Vec<String> = (22..=30).map(|i| format!("{}'", i)).collect();
    let snames: Vec<&str> = side.iter().map(|s| s.as_str()).collect();
    w.blocks("21", &snames, &mp);
    w.vote("14", &p, "0", "13");
    w.vote("15", &p, "13", "14");
    let v1: Vec<&Account> = a[3..].iter().chain(c.iter()).collect();
    w.vote("20", &v1, "13", "19");
    let q1: Vec<&Account> = a.iter().collect();
    w.vote("22", &q1, "19", "20");
    w.vote("23", &q1, "19", "22");
    w.vote("24", &q1, "22", "23");
    let q2: Vec<&Account> = a[3..6].iter().chain(c.iter()).chain(d.iter()).collect();
    w.vote("26'", &q2, "13", "25'");
    w.vote("27'", &q1, "19", "20");
    w.vote("28'", &q2, "25'", "26'");
    for (name, r) in [("endpoint sets", endpoints(8)), ("target set only", target_only(8))] {
        let (s1, s2) = (w.state("30", &r), w.state("30'", &r));
        assert!(s1.is_final(&w.cp("22")) && s2.is_final(&w.cp("25'")), "{}", name);
        assert!(!s1.recovery_after(21) && !s2.recovery_after(21), "{}: no RECOVERY after the fork", name);
        assert!(!s1.mark(22).unwrap().recovery && !s2.mark(25).unwrap().recovery && !s2.mark(19).unwrap().recovery);
        let o = outcome(&w, &["30", "30'"], &r, is_slashable);
        report(&format!("span rule needed, {}", name), &o);
        assert!(has_conflict(&o, "22", "25'") && o.slashable.len() == 3);
        assert!(!claim_holds(&w, &["30", "30'"], &r), "{}: the claim breaks", name);
    }
    let r = v4(8);
    assert!(!w.state("30'", &r).is_justified(&w.cp("25'")), "span rule: (13 -> 25') lacks 2/3 of S(2) = Q");
    assert!(outcome(&w, &["30", "30'"], &r, is_slashable).conflicts.is_empty() && claim_holds(&w, &["30", "30'"], &r));
}

// ---------------------------------------------------------------- FINDING: a branch-specific epoch set inside K epochs

/// All version-4 rules on (span rule, K = 3), no recovery path, fork 2 epochs deep: the full-1/3 claim does not hold.
/// E = 8, delta = 3 of 12, L long (no inactivity). P = a4..a9 + c1..c3 + d1..d3, Q = a1..a9 + c1..c3.
/// The fork is after block 20 (epoch 2). Snapshots 0, 8, 16 are shared: S(0..=3) = P on both branches. Snapshot 24 lies after
/// the fork: branch 1's state wants Q there (e.g. its blocks carry prober results the other branch does not), so
/// S(4) = Q on branch 1 (3 leave, 3 join: exactly delta) and S(4) = P on branch 2.
///   common     block 18:  (0 -> 17)   all of P          epochs 0..2 = P
///   branch 1   block 34:  (17 -> 33)  a4..a9, c1..c3    epochs 2, 3, 4 = P, P, Q
///              block 35:  (33 -> 34)  a1..a9            S(4) = Q: 33 final
///   branch 2   block 37': (17 -> 36') a4..a6, c1..c3, d1..d3   epochs 2, 3, 4 = P, P, P
///              block 38': (36' -> 37') the same            S(4) = P: 36' final
/// 33 and 36' conflict; only a4, a5, a6 are slashable ((17 -> 36') surrounds (33 -> 34)): 3 of 12 = 1/4 of every set.
/// The span rule makes (17 -> 36') count S(4), but branch 2's S(4) is not branch 1's: the common set argument needs the
/// snapshot of the surrounded link's epoch to lie at or below the fork (here: finals within epoch(fork) + 1).
fn branch_specific_set() -> World {
    let a = group(180, 9);
    let c = group(190, 3);
    let d = group(193, 3);
    let q: Vec<&Account> = a.iter().chain(c.iter()).collect();
    let p: Vec<&Account> = a[3..].iter().chain(c.iter()).chain(d.iter()).collect();
    let (mp, mq) = (set_of(&p), set_of(&q));
    let mut w = World::new("0", &mp);
    let main: Vec<String> = (1..=40).map(|i| i.to_string()).collect();
    for (i, n) in main.iter().enumerate() {
        let parent = if i == 0 { "0".to_string() } else { main[i - 1].clone() };
        w.block(n, &parent, if i + 1 >= 21 { &mq } else { &mp });
    }
    let side: Vec<String> = (21..=40).map(|i| format!("{}'", i)).collect();
    let snames: Vec<&str> = side.iter().map(|s| s.as_str()).collect();
    w.blocks("20", &snames, &mp);
    w.vote("18", &p, "0", "17");
    let v1: Vec<&Account> = a[3..].iter().chain(c.iter()).collect();
    w.vote("34", &v1, "17", "33");
    let q1: Vec<&Account> = a.iter().collect();
    w.vote("35", &q1, "33", "34");
    let q2: Vec<&Account> = a[3..6].iter().chain(c.iter()).chain(d.iter()).collect();
    w.vote("37'", &q2, "17", "36'");
    w.vote("38'", &q2, "36'", "37'");
    w
}

#[test]
fn branch_specific_epoch_set_holds_with_the_stall_rule() {
    let w = branch_specific_set();
    let r = Rules { inactivity_blocks: 1000, ..v4(8) };
    let size_and = |tip: &str, e: i64| { let st = w.state(tip, &r); let h = r.snapshot(e, 0); w.set(&w.tree.checkpoint(&w.tree.ancestor_at(&st.tip.hash, h).unwrap()).unwrap(), &r) };
    assert_eq!(size_and("40", 3), size_and("40'", 3), "S(3) shared");
    assert_ne!(size_and("40", 4), size_and("40'", 4), "S(4) differs per branch");
    let (s1, s2) = (w.state("40", &r), w.state("40'", &r));
    assert!(s1.is_final(&w.cp("33")) && s2.is_final(&w.cp("36'")));
    // 33 and 36' are 33 and 36 blocks above the previous final (the start block): both finalizations are RECOVERY
    assert!(s1.mark(33).unwrap().recovery && s2.mark(36).unwrap().recovery);
    assert_eq!((s1.lock(33), s1.lock(10)), (Lock::Recovery, Lock::Recovery));
    let o = outcome(&w, &["40", "40'"], &r, is_slashable);
    report("branch-specific epoch set", &o);
    assert!(has_conflict(&o, "33", "36'") && (o.slashable.len(), o.worst.0, o.worst.1) == (3, 3, 12));
    assert!(claim_holds(&w, &["40", "40'"], &r), "the claim holds: RECOVERY after the fork");
    // with the stall rule off the same trace breaks the claim
    assert!(!claim_holds(&w, &["40", "40'"], &no_stall(r)), "stall rule off: conflicting finals, 3 of 12 slashable, no RECOVERY");
}

// ---------------------------------------------------------------- FINDING: the final-snapshot set rule and a lagging branch

/// The proposed set rule: S(e) is updated from the snapshot block (e-1)*E only if that block is final on this branch,
/// otherwise S(e) = S(e-1). Not implemented in the module; this test folds each branch with the sets that rule gives there
/// and checks the finality facts the rule depends on.
///
/// E = 8, delta = 3 of 12. P = a4..a9 + c1..c3 + d1..d3 (start), the state wants Q = a1..a9 + c1..c3 at block 8.
/// The fork is after block 11; block 8 is on both branches.
///   common     block 10:  (0 -> 9)   all of P                         9 justified
///   branch 1   block 12:  (9 -> 10)  all of P (S(1) = P)              9 final -> snapshot 8 final -> S(2) = Q on branch 1
///              block 18:  (9 -> 17)  a4..a9, c1..c3 (epochs 1, 2: P, Q)
///              block 19:  (17 -> 18) a1..a9 (S(2) = Q)               17 final
///   branch 2   leaves (9 -> 10) out: highest final 0, snapshot 8 not final -> S(2) = S(1) = P on branch 2
///              block 20': (9 -> 19') a4..a6, c1..c3, d1..d3 (epochs 1, 2: P, P)
///              block 21': (19' -> 20') the same                       19' final
/// 17 and 19' conflict. The only slashable members are a4, a5, a6 ((9 -> 19') surrounds (17 -> 18)): 3 of 12. The first
/// conflicting pair is counted with S(2) = Q on one branch and S(2) = P on the other. No RECOVERY: branch 2 is 21 < K*E = 24
/// blocks past its last final. With a longer lag (branch 2 leaving out the finalizing votes of several epochs) the two
/// branches' sets for one epoch can differ by many delta steps.
#[test]
fn final_snapshot_rule_lets_a_lagging_branch_keep_an_old_set() {
    let a = group(200, 9);
    let c = group(210, 3);
    let d = group(213, 3);
    let q: Vec<&Account> = a.iter().chain(c.iter()).collect();
    let p: Vec<&Account> = a[3..].iter().chain(c.iter()).chain(d.iter()).collect();
    let (mp, mq) = (set_of(&p), set_of(&q));
    let mut w = World::new("0", &mp);
    let main: Vec<String> = (1..=24).map(|i| i.to_string()).collect();
    for (i, n) in main.iter().enumerate() { let parent = if i == 0 { "0".to_string() } else { main[i - 1].clone() }; w.block(n, &parent, if i + 1 >= 8 { &mq } else { &mp }); }
    let side: Vec<String> = (12..=24).map(|i| format!("{}'", i)).collect();
    let snames: Vec<&str> = side.iter().map(|s| s.as_str()).collect();
    w.blocks("11", &snames, &mq);
    w.vote("10", &p, "0", "9");
    w.vote("12", &p, "9", "10");
    let v1: Vec<&Account> = a[3..].iter().chain(c.iter()).collect();
    w.vote("18", &v1, "9", "17");
    let q1: Vec<&Account> = a.iter().collect();
    w.vote("19", &q1, "17", "18");
    let q2: Vec<&Account> = a[3..6].iter().chain(c.iter()).chain(d.iter()).collect();
    w.vote("20'", &q2, "9", "19'");
    w.vote("21'", &q2, "19'", "20'");
    let r = Rules { inactivity_blocks: 1000, ..v4(8) };
    // the sets the final-snapshot rule gives on each branch, by snapshot height
    let (pa, qa, pb) = (mp.clone(), mq.clone(), mp.clone());
    let sets1 = move |c: &Checkpoint| if c.height >= 8 { qa.clone() } else { pa.clone() };
    let sets2 = move |_: &Checkpoint| pb.clone();
    let fold = |tip: &str, sets: &Sets, r: &Rules| -> Vec<BranchState> {
        let mut path = vec![sha(tip)];
        while let Some(x) = w.tree.parent(path.last().unwrap()) { path.push(x.to_string()); }
        path.reverse();
        let mut out = vec![BranchState::start("0", w.cp("0"))];
        for x in &path[1..] {
            let c = w.tree.checkpoint(x).unwrap();
            let next = out.last().unwrap().extend(&w.tree, &c, w.recs.get(x).map(|v| v.as_slice()).unwrap_or(&[]), &[], sets, r).unwrap();
            out.push(next);
        }
        out
    };
    let b1 = fold("24", &sets1, &r);
    let b2 = fold("24'", &sets2, &r);
    // the facts the rule's sets rest on
    assert!(b1[12].is_final(&w.cp("9")) && b1[17].highest_final().height >= 8, "branch 1: snapshot 8 final before (9 -> 17) counts");
    assert!(b2[20].highest_final().height == 0, "branch 2: snapshot 8 not final when (9 -> 19') counts");
    assert!(b1[19].is_final(&w.cp("17")) && b2[21].is_final(&w.cp("19'")));
    assert!(21 - b2[20].highest_final().height <= 3 * 8, "no RECOVERY on branch 2");
    assert!(conflicting(&w.tree, &w.cp("17"), &w.cp("19'")));
    let bad: BTreeSet<String> = find_evidence(&w.pool).iter().map(|e| e.voter().to_string()).collect();
    let expected: BTreeSet<String> = a[3..6].iter().map(|x| x.address.clone()).collect();
    assert_eq!(bad, expected, "only a4, a5, a6 are slashable: 3 of 12, fewer than 1/3 of P and of Q");
    // with the stall rule (on in `r`): 9 is 9 >= E blocks above the previous final, so its finalization (decided in block 12,
    // after the fork at 11) is RECOVERY: the claim holds through that mark
    assert!(b1[12].mark(9).unwrap().recovery && b1[24].recovery_after(11));
    // with it off nothing is marked: the claim breaks (3 of 12 slashable, sets differ between the branches)
    let off = no_stall(r);
    let (c1, c2) = (fold("24", &sets1, &off), fold("24'", &sets2, &off));
    assert!(c1[19].is_final(&w.cp("17")) && c2[21].is_final(&w.cp("19'")) && !c1[24].recovery_after(11) && !c2[24].recovery_after(11));
    // the rule actually adopted (height snapshots): snapshot 8 is below the fork, both branches count S(2) = Q, and
    // (9 -> 19') (P side: only 6 of Q) is refused: no conflict at all
    let mut w = w;
    w.lenient = true;
    assert!(outcome(&w, &["24", "24'"], &r, is_slashable).conflicts.is_empty());
    assert!(!w.state("24'", &r).is_justified(&w.cp("19'")));
}

// ---------------------------------------------------------------- permanent loss: back after K epochs

/// 6 members m0..m5 (delta 1), E = 8, L = 8, K = 3. All six justify block 1. Then m4 and m5 go offline for good; m0..m3 (4 of
/// 6, not more than 2/3) vote as honest members: source = highest justified on the branch, target = the new tip. Inactivity
/// removes m4 at snapshot 16 and m5 at snapshot 24 (delta 1 per epoch): S(3) has 5 members, S(4) 4.
/// Span rule: links from 1 (epoch 0) into epochs 1 and 2 need the full sets of epochs 0..2 and fail; into epoch 3 they span
/// 4 > K epochs, so only S(3) counts (4 of 5): finality resumes, through the recovery path, and the branch is marked.
/// With the endpoint sets instead, every link needs S(0) (all six) for ever: a permanent deadlock.
fn deadlock(r: &Rules, n: i64) -> (World, String) {
    let m = group(160, 6);
    let all: Vec<&Account> = m.iter().collect();
    let online: Vec<&Account> = m[..4].iter().collect();
    let mut w = World::new("0", &set_of(&all));
    w.block("1", "0", &set_of(&all));
    w.block("2", "1", &set_of(&all));
    w.vote("2", &all, "0", "1");
    for i in 3..=n {
        let (p, t) = ((i - 1).to_string(), i.to_string());
        w.block(&t, &p, &set_of(&all));
        let src = w.state(&p, r).highest_justified();
        if src.height < i - 1 { let s = w.name(&src); w.vote(&t, &online, &s, &p); }
    }
    (w, n.to_string())
}

#[test]
fn permanent_loss_finality_returns_after_k_epochs() {
    let base = Rules { first: 0, epoch_blocks: 8, inactivity_blocks: 8, ..v4(8) };
    let ends = Rules { checks: Checks { span: false, ..Checks::ALL }, ..base };
    for (name, rules, resumes) in [("span rule", base, true), ("endpoint sets", ends, false)] {
        let (w, tip) = deadlock(&rules, 60);
        let st = w.state(&tip, &rules);
        let size = |e: i64| { let h = rules.snapshot(e, 0); w.set(&w.tree.checkpoint(&w.tree.ancestor_at(&st.tip.hash, h).unwrap()).unwrap(), &rules).len() };
        // m4 and m5 stay candidates (their score does not drop here) but never vote again, so they stay out
        assert_eq!((size(0), size(1), size(2), size(3), size(4), size(5), size(7)), (6, 6, 6, 5, 4, 4, 4), "{}", name);
        println!("{}: highest final {}, highest justified {}, escape {:?}", name, st.highest_final().height, st.highest_justified().height, st.first_escape.as_ref().map(|(l, h)| (l.source.height, l.target.height, *h)));
        if resumes {
            assert!(st.highest_final().height >= 50, "{}: finality resumes", name);
            // the first final after the stall is RECOVERY (24 blocks above the start block, and on the span escape); the next
            // ones are not: the lock mark is "recovery" up to it and "kilit" above
            let first = st.finals().into_iter().find(|f| f.height > 0).unwrap();
            assert!(st.mark(first.height).unwrap().recovery && st.lock(first.height) == Lock::Recovery);
            assert!(st.finals().iter().filter(|f| f.height > first.height).all(|f| !st.mark(f.height).unwrap().recovery));
            assert_eq!(st.lock(first.height + 1), Lock::Final);
            assert!(first.height <= 4 * 8, "back within K epochs after the stall");
            let (l, at) = st.first_escape.clone().expect("the span escape was used");
            assert_eq!((l.source.height, rules.epoch(l.target.height)), (1, 3), "first link through the recovery path: 1 -> epoch 3");
            assert!(at <= 4 * 8 + 1, "back within K epochs after the stall");
            for i in 3..at { assert!(w.state(&i.to_string(), &rules).highest_final().height == 0, "stalled before {}", at); }
        } else {
            assert!(st.highest_final().height == 0 && st.highest_justified().height == 1, "{}: deadlock", name);
        }
    }
}

// ================================================================ seeded random simulator

mod sim {
    use super::*;
    use std::collections::HashSet;

    /// splitmix64: small, fast, deterministic
    pub struct Rng(u64);
    impl Rng {
        pub fn new(seed: u64) -> Rng { Rng(seed ^ 0x9e37_79b9_7f4a_7c15) }
        pub fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }
        pub fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
        pub fn range(&mut self, lo: i64, hi: i64) -> i64 { lo + (self.next() % ((hi - lo + 1).max(1) as u64)) as i64 }
        pub fn chance(&mut self, p: f64) -> bool { ((self.next() >> 11) as f64 / (1u64 << 53) as f64) < p }
    }

    #[derive(Clone, Debug)]
    pub struct Partition { pub start: i64, pub end: i64, pub side_a: Vec<bool> }

    /// Bonded membership in a run: everyone in `start` bonds in block 1 (bondHeight 1)
    #[derive(Clone, Debug)]
    pub struct BondSetup {
        pub rules: BondRules,
        /// nodes without a bond at first
        pub unbonded: Vec<usize>,
        /// (height, node, join): the `uye-ol` / `uye-cik` in the block at that height, on every branch
        pub ops: Vec<(i64, usize, bool)>,
        /// probability per block that an honest node, and that a Byzantine node, leaves or (without a bond) tries to bond
        pub churn: f64,
    }
    pub fn bonds(e: i64) -> BondSetup {
        BondSetup { rules: BondRules { height: 1, amount: 1000, unbond_blocks: 4 * e, slash_bps: 5000, reward_bps: 500, grace_epochs: 1, grace_max: 3 }, unbonded: vec![], ops: vec![], churn: 0.0 }
    }

    #[derive(Clone, Debug)]
    pub struct Setup {
        pub name: String,
        pub seed: u64,
        /// honest nodes wanted as members at the start, honest spare nodes (candidates that may join), Byzantine members
        pub honest: usize, pub spare: usize, pub byz: usize,
        pub rules: Rules,
        pub ticks: i64,
        /// probability of a block per tick, and the largest message delay (ticks)
        pub p_block: f64, pub max_delay: i64,
        pub partitions: Vec<Partition>,
        /// extra random partitions: how many, and the longest (ticks)
        pub random_partitions: usize, pub max_partition: i64,
        /// (node, tick): the node stops for good
        pub crash: Vec<(usize, i64)>,
        /// share of blocks mined by a miner that leaves out the votes of half of the honest members and, half of the time,
        /// every finalizing vote (target = source's child)
        pub withholder: f64,
        /// probability per block that the state's wanted set changes by one honest member
        pub churn: f64,
        /// at this tick, replace this many honest wanted members by spares at once (more than delta: a backlog)
        pub big_change: Option<(i64, usize)>,
        /// a Byzantine miner forks right before, at and after every epoch boundary
        pub boundary_forks: bool,
        /// probability that a Byzantine member acts on a new block (equivocation, random links, surround attempts, withholding)
        pub byz_activity: f64,
        /// bonded membership (None: the rules without bondHeight)
        pub bonds: Option<BondSetup>,
        /// every honest vote is followed by a vote of the same identity for ANOTHER network, same heights, other blocks; everyone
        /// here sees those votes too and miners offer them as votes and as evidence
        pub second_network: bool,
        /// one honest node loses its newest votes and starts again
        pub restore: Option<Restore>,
        /// a coordinated scenario in which the Byzantine members produce conflicting finals on purpose (they do not act otherwise)
        pub conflict: Option<Scenario>,
    }
    /// The conflict generators for the halt rule (`judge_conflict`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Scenario {
        /// a partition; more than 1/3 of the members vote on both sides, and both sides finalize normally
        DoubleVote,
        /// the same, and after the second side has finalized they stop voting there for E blocks and then go on: that side gets a RECOVERY
        /// final on top of its normal ones
        LaterRecovery,
        /// fewer than 1/3 vote only on a branch of their own, where inactivity removes everyone else
        SilentMinority,
        /// as SilentMinority, with the fork inside a public stall of more than E blocks, and shown long after W
        ForkInStall,
        /// the same, but the public stall lasts until the minority has its own final, so the branch is shown within W
        ForkInStallWithinW,
    }
    /// The floor a restored node votes above.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum After {
        /// none (votes at once)
        Nothing,
        /// the highest block it has after the sync
        SyncedTip,
        /// the rule: B + 2E (`votelog::floor_of`)
        Floor,
    }
    /// Node `node` keeps the log and the blocks it had at tick `backup`, is off from tick `down` to `up`, and then starts on the side
    /// of `peer` in a running partition, with that peer's blocks up to `lag` below its tip; the rest comes later. It finds its
    /// lost votes only in the blocks it has (the worst case: no peer returns any).
    #[derive(Clone, Debug)]
    pub struct Restore { pub node: usize, pub backup: i64, pub down: i64, pub up: i64, pub peer: usize, pub lag: i64, pub after: After }
    impl Setup {
        pub fn base(name: &str, seed: u64) -> Setup {
            Setup { name: name.into(), seed, honest: 6, spare: 0, byz: 1, rules: rules(10), ticks: 500, p_block: 0.3, max_delay: 3,
                partitions: vec![], random_partitions: 0, max_partition: 0, crash: vec![], withholder: 0.0, churn: 0.0,
                big_change: None, boundary_forks: false, byz_activity: 0.5, bonds: None, second_network: false, conflict: None, restore: None }
        }
    }
    /// version 4 with E, L = 2E, K = 3, delta = max(1, n/4), at least 3 members
    pub fn rules(e: i64) -> Rules { Rules { first: 0, epoch_blocks: e, every: 1, inactivity_blocks: 2 * e, min_members: 3, change_bps: 2500, change_min: 1, span_epochs: 3, activity_per_block: 16, checks: Checks::ALL } }

    struct Blk { hash: String, parent: Option<usize>, height: i64, wanted: MemberSet }
    #[derive(Clone, Copy, PartialEq)]
    enum Kind { Block(usize), Vote(usize) }
    #[derive(Default)]
    struct Node {
        known: Vec<bool>, leaves: BTreeSet<usize>, orphans: Vec<usize>,
        votes_by_height: BTreeMap<i64, Vec<usize>>, known_votes: HashSet<usize>,
        own: Vec<Link>, last_target: i64, floor: i64, tip: usize, halted: bool, halt_case: Option<ConflictCase>, ignored: usize, detected: bool, fresh: bool,
    }

    /// The result of one run.
    #[derive(Debug, Default)]
    pub struct Report {
        pub blocks: usize,
        pub top: i64,
        /// conflicting final pairs
        pub conflicts: usize,
        /// conflicting pairs explained by a RECOVERY finalization after the fork / by more than 1/3 of a common set slashable
        pub by_recovery: usize,
        pub by_slashing: usize,
        /// conflicting pairs that meet neither condition of the claim (design failure), with a trace
        pub violations: Vec<String>,
        /// non-RECOVERY finals whose justification chain down to their previous final contains a span-escape link
        pub escape_breaks: Vec<String>,
        /// every epoch set had fewer than 1/3 Byzantine members and at least the minimum size
        pub precondition: bool,
        pub precondition_note: Option<String>,
        /// some finalization was marked RECOVERY / some link went through the span escape
        pub recovery: bool,
        pub escape: bool,
        /// highest final checkpoint shown as "kilit" (not recovery) / any final
        pub final_kilit: i64,
        pub final_any: i64,
        /// some honest node saw two conflicting finals (and halted)
        pub detected: bool,
        /// (tick, highest final over honest nodes' tips), every 10 ticks
        pub finality_over_time: Vec<(i64, i64)>,
        /// (tick, top height)
        pub height_over_time: Vec<(i64, i64)>,
        /// no epoch set changed by more than delta joins or delta leaves
        pub delta_ok: bool,
        pub slashable: usize,
        /// activity records included in blocks
        pub activity_records: usize,
        /// broken bond invariants: counted without a bond, a bond returned within W of membership, an excluded identity in a set, a
        /// conflict whose slashable votes no longer reach a bond
        pub bond_breaks: Vec<String>,
        /// slashed bonds and returned bonds over all branches, refused attempts of a slashed identity to bond, and the epoch sets
        /// computed with the bond required
        pub slashed: usize, pub returned: usize, pub refused: usize, pub bonded_sets: usize,
        /// with `Setup::restore`
        pub restored: Restored,
    }
    /// What the restored node forgot (count, highest target), the highest block it had after the sync, its floor, its votes after
    /// the start, the source height of the first, and its slashable pairs
    #[derive(Clone, Debug, Default)]
    pub struct Restored { pub forgotten: usize, pub forgotten_top: i64, pub synced: i64, pub floor: i64, pub votes: usize, pub first_source: Option<i64>, pub pairs: usize }

    pub struct Sim {
        s: Setup, r: Rules, rng: Rng,
        accts: Vec<Account>, addrs: Vec<String>, byz: BTreeSet<String>,
        tree: MapTree, blocks: Vec<Blk>, by_hash: HashMap<String, usize>, states: Vec<BranchState>,
        set_memo: RefCell<HashMap<usize, MemberSet>>,
        precond: RefCell<(bool, Option<String>)>,
        delta_ok: RefCell<bool>,
        votes: Vec<Vote>, by_voter: HashMap<String, Vec<usize>>, evidence: Vec<(usize, usize)>,
        queue: BTreeMap<(i64, u64), (usize, Kind)>, seq: u64,
        nodes: Vec<Node>, parts: Vec<Partition>,
        withholder_node: Option<usize>,
        now: i64,
        report_ft: Vec<(i64, i64)>,
        report_ht: Vec<(i64, i64)>,
        big_done: bool,
        activity_records: usize,
        /// per block, with bonds: the bonds of its state and the epoch sets of its branch, as the chain keeps them
        bonds: Vec<Bonds>, esets: Vec<EpochSets>, bond_breaks: Vec<String>, slashed: usize, returned: usize, refused: usize,
        saved: Option<(Vec<bool>, Vec<Link>)>, restored: Restored,
        // conflict scenarios
        /// per block: 0 before the fork, 1 the public side (side_a of the partition), 2 the other side
        side_of: Vec<u8>,
        /// the votes of a Byzantine member per side (a double voter keeps two consistent logs)
        logs: BTreeMap<(usize, u8), Vec<Link>>,
        /// the other side's tip once the branch has started; its messages are held back while `hold`
        private: Option<usize>, hold: bool, held: Vec<(usize, Kind)>, late: bool, resumed: bool,
        /// what every honest node concluded, by the blocks that decided the two first finals; and how often a later look differed
        verdicts: RefCell<BTreeMap<(String, String), ConflictCase>>, pub flips: RefCell<usize>, pub looks: RefCell<usize>,
    }

    impl Sim {
        pub fn new(s: Setup) -> Sim {
            let mut rng = Rng::new(s.seed);
            let n_honest = s.honest + s.spare;
            let n = n_honest + s.byz;
            let accts: Vec<Account> = (0..n).map(|i| acct(200 + i as u8)).collect();
            let addrs: Vec<String> = accts.iter().map(|a| a.address.clone()).collect();
            let byz: BTreeSet<String> = addrs[n_honest..].iter().cloned().collect();
            let wanted = MemberSet::of(addrs[..s.honest].iter().chain(addrs[n_honest..].iter()).cloned());
            let mut parts = s.partitions.clone();
            for _ in 0..s.random_partitions {
                let len = rng.range(s.rules.epoch_blocks.min(s.max_partition), s.max_partition);
                let start = rng.range(20, (s.ticks - len - 60).max(21));
                let mut side_a: Vec<bool> = (0..n_honest).map(|_| rng.chance(0.5)).collect();
                if side_a.iter().all(|x| *x) { side_a[0] = false; }
                if side_a.iter().all(|x| !*x) { side_a[0] = true; }
                parts.push(Partition { start, end: start + len, side_a });
            }
            let withholder_node = if s.withholder > 0.0 { Some(n) } else { None };
            let total_nodes = n + withholder_node.map_or(0, |_| 1);
            let mut sim = Sim { r: s.rules, rng, accts, addrs, byz, tree: MapTree::new(), blocks: vec![], by_hash: HashMap::new(), states: vec![],
                set_memo: RefCell::new(HashMap::new()), precond: RefCell::new((true, None)), delta_ok: RefCell::new(true),
                votes: vec![], by_voter: HashMap::new(), evidence: vec![], queue: BTreeMap::new(), seq: 0,
                nodes: (0..total_nodes).map(|_| Node { floor: -1, ..Node::default() }).collect(), parts, withholder_node, now: 0, report_ft: vec![], report_ht: vec![], big_done: false, activity_records: 0, bonds: vec![Bonds::default()], esets: vec![], bond_breaks: vec![], saved: None, restored: Restored::default(), slashed: 0, returned: 0, refused: 0,
                side_of: vec![0], logs: BTreeMap::new(), private: None, hold: false, held: vec![], late: s.seed % 2 == 0, resumed: false, verdicts: RefCell::new(BTreeMap::new()), flips: RefCell::new(0), looks: RefCell::new(0), s };
            let h0 = sha(&format!("sim-start-{}", sim.s.seed));
            sim.tree.add(&h0, None, 0);
            sim.by_hash.insert(h0.clone(), 0);
            sim.esets.push(EpochSets::start(0, wanted.clone()));
            sim.blocks.push(Blk { hash: h0.clone(), parent: None, height: 0, wanted });
            sim.states.push(BranchState::start("0", Checkpoint::new(0, &h0)));
            for i in 0..total_nodes { sim.learn_block(i, 0); }
            sim
        }
        fn n_honest(&self) -> usize { self.s.honest + self.s.spare }
        fn is_byz(&self, i: usize) -> bool { i >= self.n_honest() && i < self.n_honest() + self.s.byz }
        fn is_honest(&self, i: usize) -> bool { i < self.n_honest() }
        fn alive(&self, i: usize) -> bool {
            !self.s.restore.as_ref().map_or(false, |r| r.node == i && r.down <= self.now && self.now < r.up) && !self.s.crash.iter().any(|(n, t)| *n == i && self.now >= *t)
        }
        fn cp(&self, b: usize) -> Checkpoint { Checkpoint::new(self.blocks[b].height, &self.blocks[b].hash) }

        // ---- epoch sets, as the chain computes them
        fn set_for(&self, b: usize) -> MemberSet {
            if let Some(m) = self.set_memo.borrow().get(&b) { return m.clone(); }
            let h = self.blocks[b].height;
            let m = if h == 0 { self.blocks[0].wanted.clone() } else if self.s.bonds.is_some() { self.esets[b].get(&self.cp(b), &self.r) } else {
                let e = self.r.epoch(h) + 1;
                let prev_h = self.r.snapshot(e - 1, 0);
                let prev = self.by_hash[&self.tree.ancestor_at(&self.blocks[b].hash, prev_h).unwrap()];
                let st = &self.states[b];
                let w = wanted_set(&self.blocks[b].wanted, st.excluded(), st.last_votes(), h, &self.r);
                let before = self.set_for(prev);
                let next = next_epoch_set(&before, &w, &self.blocks[b].hash, &self.r);
                let d = change_limit(before.len(), &self.r);
                let (joins, leaves) = (next.0.iter().filter(|a| !before.contains(a)).count(), before.0.iter().filter(|a| !next.contains(a)).count());
                if joins > d || leaves > d { *self.delta_ok.borrow_mut() = false; }
                next
            };
            let bad = m.0.iter().filter(|a| self.byz.contains(*a)).count();
            if bad * 3 >= m.len() || m.len() < self.r.min_members {
                let mut p = self.precond.borrow_mut();
                if p.0 { *p = (false, Some(format!("set of snapshot block {} (height {}): {} members, {} Byzantine", b, h, m.len(), bad))); }
            }
            self.set_memo.borrow_mut().insert(b, m.clone());
            m
        }
        /// is `a` a candidate in the state of block `b` (score, and a bond once the grace is over)
        fn is_candidate(&self, b: usize, a: &str) -> bool {
            self.blocks[b].wanted.contains(a) && (self.s.bonds.is_none() || self.esets[b].bonded_from.is_none() || self.bonds[b].is_locked(a))
        }
        /// the bonds after the `uye-ol` / `uye-cik` of a block at `height` on `parent`
        fn bond_txs(&mut self, parent: usize, height: i64) -> Bonds {
            let mut b = self.bonds[parent].clone();
            let set = match &self.s.bonds { Some(x) => x.clone(), None => return b };
            let n = self.n_honest() + self.s.byz;
            let mut ops: Vec<(usize, bool)> = set.ops.iter().filter(|o| o.0 == height).map(|o| (o.1, o.2)).collect();
            if height == set.rules.height { ops.extend((0..n).filter(|i| !set.unbonded.contains(i)).map(|i| (i, true))); }
            if set.churn > 0.0 {
                if self.rng.chance(set.churn) {
                    let i = self.rng.below(self.n_honest());
                    let honest_locked = (0..self.n_honest()).filter(|i| b.is_locked(&self.addrs[*i])).count();
                    if !b.holds(&self.addrs[i]) { ops.push((i, true)); } else if honest_locked > 2 * self.s.byz + 3 { ops.push((i, false)); }
                }
                if self.s.byz > 0 && self.rng.chance(set.churn) { let i = self.n_honest() + self.rng.below(self.s.byz); ops.push((i, !b.holds(&self.addrs[i]))); }
            }
            for (i, join) in ops {
                let a = self.addrs[i].clone();
                if !join { let _ = b.unbond(&a, height, &set.rules); }
                else if self.states[parent].excluded().contains(&a) { self.refused += 1; }              // `bond-excluded`
                else { let _ = b.bond(&a, set.rules.amount, height); }
            }
            b
        }
        /// after the records of block `idx` went in: the epoch sets, the slashing, the returns; then the invariants
        fn bond_end(&mut self, parent: usize, idx: usize, txs: Bonds, ev: &[Evidence]) {
            let set = match &self.s.bonds { Some(x) => x.clone(), None => { self.bonds.push(txs); let e = self.esets[parent].clone(); self.esets.push(e); return; } };
            let h = self.blocks[idx].height;
            let view = BondView { rules: set.rules, before: &self.bonds[parent], after: &txs };
            let sets = self.esets[parent].after_block_with(h, &self.blocks[idx].wanted, &self.states[idx], &self.r, Some(&view)).unwrap_or_else(|| self.esets[parent].clone());
            let mut b = txs;
            for e in ev { if b.slash(e.voter(), h, &set.rules).is_some() { self.slashed += 1; } }
            let back = b.release(h);
            self.bonds.push(b);
            self.esets.push(sets);
            let e = self.r.epoch_blocks;
            let strict = |k: i64| self.esets[idx].bonded_from.map_or(false, |s| self.r.epoch(k) > self.r.epoch(s));
            let mut breaks = Vec::new();
            if strict(h) { for a in &self.epoch_set_at(idx, h).0 {
                if !self.bonds[idx].holds(a) { breaks.push(format!("seed {}: {} counted at {} without a bond", self.s.seed, self.short(a), h)); }
            } }
            for (a, _) in &back { for k in (h - 2 * e + 1).max(0)..=h {
                if strict(k) && self.epoch_set_at(idx, k).contains(a) { breaks.push(format!("seed {}: the bond of {} is back at {}, a member at {}", self.s.seed, self.short(a), h, k)); }
            } }
            if h % e == 0 && self.esets[idx].bonded_from.is_some() {
                let s = self.set_for(idx);
                for a in &s.0 { if self.states[idx].excluded().contains(a) { breaks.push(format!("seed {}: excluded {} in the set of snapshot {}", self.s.seed, self.short(a), h)); } }
            }
            self.returned += back.len();
            self.bond_breaks.extend(breaks);
        }
        fn epoch_set_at(&self, tip: usize, height: i64) -> MemberSet {
            let h = self.r.snapshot(self.r.epoch(height), 0);
            self.set_for(self.by_hash[&self.tree.ancestor_at(&self.blocks[tip].hash, h).unwrap()])
        }

        // ---- network
        fn side(&self, i: usize, t: i64) -> Option<(usize, bool)> {
            if !self.is_honest(i) { return None; }
            self.parts.iter().enumerate().find(|(_, p)| p.start <= t && t < p.end).map(|(k, p)| (k, p.side_a[i]))
        }
        fn send(&mut self, from: usize, kind: Kind) {
            let hold = self.hold && self.is_byz(from);
            if hold { self.held.push((from, kind)); }
            for to in 0..self.nodes.len() {
                if to == from || (hold && !self.is_byz(to)) { continue; }
                let mut at = self.now + self.rng.range(1, self.s.max_delay);
                if let (Some((k, a)), Some((k2, b))) = (self.side(from, self.now), self.side(to, self.now)) {
                    if k == k2 && a != b { at = at.max(self.parts[k].end + self.rng.range(1, self.s.max_delay)); }
                }
                self.seq += 1;
                self.queue.insert((at, self.seq), (to, kind));
            }
        }
        fn learn_block(&mut self, i: usize, b: usize) {
            let mut todo = vec![b];
            while let Some(b) = todo.pop() {
                let n = &mut self.nodes[i];
                if n.known.len() <= b { n.known.resize(b + 1, false); }
                if n.known[b] { continue; }
                if let Some(p) = self.blocks[b].parent { if !n.known.get(p).copied().unwrap_or(false) { n.orphans.push(b); continue; } n.leaves.remove(&p); }
                n.known[b] = true;
                n.leaves.insert(b);
                n.fresh = true;
                let (ready, rest): (Vec<usize>, Vec<usize>) = n.orphans.drain(..).partition(|o| self.blocks[*o].parent == Some(b));
                n.orphans = rest;
                todo.extend(ready);
            }
        }
        fn learn_vote(&mut self, i: usize, v: usize) {
            let n = &mut self.nodes[i];
            if n.known_votes.insert(v) { n.votes_by_height.entry(self.votes[v].link.target.height).or_default().push(v); }
        }
        fn knows(&self, i: usize, b: usize) -> bool { self.nodes[i].known.get(b).copied().unwrap_or(false) }

        // ---- votes
        /// the checkpoint a vote on block `b` targets (`Rules::vote_height`); a block below H stands for itself
        fn target(&self, b: usize) -> usize {
            match self.r.vote_height(self.blocks[b].height) { Some(h) => self.by_hash[&self.tree.ancestor_at(&self.blocks[b].hash, h).unwrap()], None => b }
        }
        fn cast(&mut self, who: usize, mut link: Link, release: Option<i64>) {
            if self.r.every > 1 { if let Some(b) = self.by_hash.get(&link.target.hash).copied() {
                link.target = self.cp(self.target(b));                  // other heights are no votes at all
                if link.source.height >= link.target.height { return; }
            } }
            let a = &self.accts[who];
            let v = Vote { voter: a.address.clone(), sig: a.sign_(link.text().as_bytes()), link };
            let idx = self.votes.len();
            let mine: Vec<usize> = self.by_voter.get(&v.voter).cloned().unwrap_or_default();
            for o in mine { if is_slashable(&self.votes[o].link, &v.link) { self.evidence.push((o, idx)); } }
            self.by_voter.entry(v.voter.clone()).or_default().push(idx);
            self.votes.push(v);
            self.learn_vote(who, idx);
            match release {
                None => self.send(who, Kind::Vote(idx)),
                Some(t) if t >= 0 => { let saved = self.now; self.now = t; self.send(who, Kind::Vote(idx)); self.now = saved; }
                Some(_) => {}                                       // never released
            }
        }
        /// the honest fork choice (`finality::honest_fork_choice`); None: conflicting finals known (the node halts)
        fn choose(&mut self, i: usize) -> Option<(usize, Checkpoint)> {
            let leaves: Vec<usize> = self.nodes[i].leaves.iter().copied().collect();
            let input: Vec<(Checkpoint, &BranchState)> = leaves.iter().map(|l| (self.cp(*l), &self.states[*l])).collect();
            let work = |c: &Checkpoint| c.height as f64;
            let mut ignored = 0;
            let branch = &self.states[self.nodes[i].tip];
            let settled = branch.final_decided_by(branch.tip.height - 2 * self.r.epoch_blocks - 1);
            let ours = Ours { branch, settled: settled.as_ref() };
            if self.s.conflict.is_some() && self.is_honest(i) {
                let l = match resolve_conflicts(&self.tree, &input, Some(&ours)) { Ok(l) => l.into_iter().map(|x| x.1).collect(), Err(c) => vec![*c] };
                for c in &l { self.look(c); }
                ignored = l.iter().filter(|c| !c.case.halts()).count();
            }
            let choice = honest_fork_choice(&self.tree, &input, &work, Some(&ours));
            self.nodes[i].ignored = self.nodes[i].ignored.max(ignored);
            match choice {
                Ok(x) => { let (k, j) = x.expect("the own tip is eligible"); let tip = leaves[k]; self.nodes[i].tip = tip; Some((tip, j)) }
                Err(c) => {
                    if !self.nodes[i].halted { self.nodes[i].halt_case = Some(c.case); }
                    self.nodes[i].detected = true;
                    if self.is_honest(i) { self.nodes[i].halted = true; }
                    None
                }
            }
        }
        /// records a verdict; within W the same two deciding blocks must always give the same one
        fn look(&self, c: &Conflict) {
            *self.looks.borrow_mut() += 1;
            if c.case == ConflictCase::Settled { return; }
            let key = (c.ours.decided.hash.clone(), c.theirs.decided.hash.clone());
            if *self.verdicts.borrow_mut().entry(key).or_insert(c.case) != c.case { *self.flips.borrow_mut() += 1; }
        }

        // ---- conflict scenarios
        const PUBLIC_STALL: i64 = 40;                        // height at which the honest members stop voting (ForkInStall)
        fn muted(&self, h: i64) -> bool {
            match self.s.conflict {
                Some(Scenario::ForkInStall) => (Self::PUBLIC_STALL..Self::PUBLIC_STALL + self.r.epoch_blocks + 6).contains(&h),
                Some(Scenario::ForkInStallWithinW) => h >= Self::PUBLIC_STALL && !self.private.map_or(false, |b| self.states[b].highest_final().height > self.fork_of(b)),
                _ => false,
            }
        }
        /// both sides have a block `n` above the one that decided their first final above the fork
        fn both_sides_final(&self, n: i64) -> bool {
            let side = |side: u8| (0..self.blocks.len()).any(|b| self.side_of[b] == side && self.states[b].highest_final().height > self.fork_of(b)
                && self.states[b].first_final_above(self.fork_of(b)).map_or(false, |(_, m)| self.blocks[b].height >= m.decided_at + n));
            side(1) && side(2)
        }
        /// how many blocks ago the public chain's first final above `fork` was decided
        fn public_age(&self, fork: i64) -> i64 { let t = self.nodes[0].tip; self.states[t].first_final_above(fork).map_or(-1, |(_, m)| self.blocks[t].height - m.decided_at) }
        /// ends the first partition now: what it held back arrives
        fn end_partition(&mut self) {
            let (old, now) = (self.parts[0].end, self.now);
            if old <= now { return; }
            self.parts[0].end = now;
            let held: Vec<((i64, u64), (usize, Kind))> = self.queue.range((old, 0)..).map(|(k, v)| (*k, *v)).collect();
            for (k, v) in held { self.queue.remove(&k); let at = now + self.rng.range(1, self.s.max_delay); self.queue.insert((at, k.1), v); }
        }
        fn byz_ids(&self) -> std::ops::Range<usize> { self.n_honest()..self.n_honest() + self.s.byz }
        /// an honest-looking vote of member `i` for block `b`, consistent with its own log of that side (and with what it voted before the fork)
        fn side_vote(&mut self, i: usize, b: usize, side: u8) {
            if self.blocks[b].height < self.r.first { return; }
            let mut own = self.nodes[i].own.clone();
            own.extend(self.logs.get(&(i, side)).cloned().unwrap_or_default());
            if let Some(l) = honest_vote("0", &own, &self.cp(self.target(b)), &self.states[b].highest_justified()) {
                self.logs.entry((i, side)).or_default().push(l.clone());
                self.cast(i, l, None);
            }
        }
        /// the honest fork choice among the leaves of one side only
        fn top_of(&self, i: usize, side: u8) -> Option<usize> {
            let l: Vec<usize> = self.nodes[i].leaves.iter().copied().filter(|l| self.side_of[*l] == side).collect();
            if l.is_empty() { return None; }
            let input: Vec<(Checkpoint, &BranchState)> = l.iter().map(|x| (self.cp(*x), &self.states[*x])).collect();
            honest_fork_choice(&self.tree, &input, &|c| c.height as f64, None).ok().flatten().map(|(k, _)| l[k])
        }
        fn scenario_act(&mut self, i: usize, sc: Scenario) {
            match sc {
                Scenario::DoubleVote | Scenario::LaterRecovery => {
                    let sides = [self.top_of(i, 1), self.top_of(i, 2)];
                    if sides == [None, None] { self.honest_act(i); return; }
                    for (k, b) in sides.into_iter().enumerate() { if let Some(b) = b {
                        if k == 1 && sc == Scenario::LaterRecovery && !self.resumed && self.states[b].highest_final().height > self.fork_of(b) {
                            if self.blocks[b].height - self.states[b].highest_final().height <= self.r.epoch_blocks + 1 { continue; }
                            self.resumed = true;
                        }
                        self.side_vote(i, b, k as u8 + 1);
                    } }
                }
                // before their branch starts they behave honestly; after that they vote only there (`private_step`)
                Scenario::SilentMinority | Scenario::ForkInStall | Scenario::ForkInStallWithinW => if self.private.is_none() { self.honest_act(i) },
            }
        }
        /// the last block before the side of `b` began
        fn fork_of(&self, mut b: usize) -> i64 { while self.side_of[b] != 0 { b = self.blocks[b].parent.unwrap(); } self.blocks[b].height }
        /// one tick of the minority's own branch: start it, vote, mine, and publish (as it grows, or complete)
        fn private_step(&mut self, sc: Scenario) {
            let first = self.n_honest();
            let start = if sc != Scenario::SilentMinority { Self::PUBLIC_STALL + 4 } else { 30 + (self.s.seed % 11) as i64 };
            if self.private.is_none() {
                let tip = self.nodes[first].tip;
                if self.blocks[tip].height < start || self.byz_ids().any(|i| !self.knows(i, tip)) { return; }
                self.hold = true;
                self.private = Some(tip);
            }
            let tip = self.private.unwrap();
            if self.side_of[tip] == 2 { for i in self.byz_ids() { if self.knows(i, tip) { self.side_vote(i, tip, 2); } } }
            if self.rng.chance(self.s.p_block) {
                let b = self.mine(first, tip, false);
                self.side_of[b] = 2;
                self.private = Some(b);
            }
            let tip = self.private.unwrap();
            // held back until the public chain has a final above the fork (before that it is only one more fork at the tip that honest nodes
            // may follow), and in half of the runs until it has its own
            let own = self.states[tip].highest_final().height > self.fork_of(tip);
            if self.hold && (own || !(self.late || sc != Scenario::SilentMinority)) && self.states[self.nodes[0].tip].highest_final().height > self.fork_of(tip) + 2
                && (sc != Scenario::ForkInStall || self.public_age(self.fork_of(tip)) > 2 * self.r.epoch_blocks + 3) {
                self.hold = false;
                for (from, kind) in std::mem::take(&mut self.held) { self.send(from, kind); }
            }
        }
        /// After the run: the judgement (without W) for every later tip of either branch against the first and the last conflicting tip of the other, from
        /// both sides. Returns (looks, the cases seen from the public side, the cases seen from the other side).
        pub fn every_look(&self) -> (usize, Vec<ConflictCase>, Vec<ConflictCase>) {
            let top = |side: u8| (0..self.blocks.len()).filter(|b| if side == 2 { self.side_of[*b] == 2 } else { self.side_of[*b] != 2 }).max_by_key(|b| (self.states[*b].highest_final().height, self.blocks[*b].height)).unwrap();
            let (a, b) = (top(1), top(2));
            let f = self.fork_height(&self.cp(a), &self.cp(b));
            let chain = |mut x: usize| { let mut l = vec![]; while self.blocks[x].height > f { if self.states[x].first_final_above(f).is_some() { l.push(x); } x = self.blocks[x].parent.unwrap(); } l };
            let (la, lb) = (chain(a), chain(b));
            if la.is_empty() || lb.is_empty() { return (0, vec![], vec![]); }
            let (mut n, mut pa, mut pb) = (0, vec![], vec![]);
            let pairs = la.iter().flat_map(|x| [(*x, lb[0]), (*x, lb[lb.len() - 1])]).chain(lb.iter().flat_map(|y| [(la[0], *y), (la[la.len() - 1], *y)]));
            for (x, y) in pairs {
                n += 2;
                let p = judge_conflict(&self.tree, &self.states[x], &self.states[y]).expect("conflict").case;
                let q = judge_conflict(&self.tree, &self.states[y], &self.states[x]).expect("conflict").case;
                if !pa.contains(&p) { pa.push(p); }
                if !pb.contains(&q) { pb.push(q); }
            }
            (n, pa, pb)
        }
        /// the height of the last block before the other side began
        pub fn fork(&self) -> i64 { self.fork_of((0..self.blocks.len()).find(|b| self.side_of[*b] == 2).expect("the other side never began")) }
        pub fn honest_halts(&self) -> Vec<Option<ConflictCase>> { (0..self.n_honest()).map(|i| self.nodes[i].halt_case.filter(|_| self.nodes[i].halted)).collect() }
        pub fn honest_ignoring(&self) -> usize { (0..self.n_honest()).filter(|i| self.nodes[*i].ignored > 0).count() }
        /// the lowest of the honest nodes' highest finals, and the height of the highest public block
        pub fn honest_progress(&self) -> (i64, i64) {
            ((0..self.n_honest()).map(|i| self.states[self.nodes[i].tip].highest_final().height).min().unwrap(), (0..self.blocks.len()).filter(|b| self.side_of[*b] != 2).map(|b| self.blocks[b].height).max().unwrap())
        }
        /// does the other side have a RECOVERY final above its fork
        pub fn other_side_recovered(&self) -> bool { (0..self.blocks.len()).any(|b| self.side_of[b] == 2 && self.states[b].recovery_after(self.fork_of(b))) }
        /// per honest node: the members against whom it holds slashing evidence
        pub fn honest_evidence(&self) -> Vec<usize> {
            (0..self.n_honest()).map(|i| evidence_per_voter(self.nodes[i].known_votes.iter().map(|v| &self.votes[*v])).iter().filter(|e| check_evidence(e).is_ok()).count()).collect()
        }
        fn honest_act(&mut self, i: usize) {
            if self.nodes[i].halted { return; }
            let (tip, j) = match self.choose(i) { Some(x) => x, None => return };
            let tip = self.target(tip);
            let th = self.blocks[tip].height;
            if self.muted(th) || th < self.r.first { return; }          // votes target blocks from H on
            // members vote; so do candidates that are not members yet (their records count as activity only)
            if !self.epoch_set_at(tip, th).contains(&self.addrs[i]) && !self.is_candidate(tip, &self.addrs[i]) { return; }
            if j.height <= self.nodes[i].floor { return; }
            if let Some(link) = honest_vote("0", &self.nodes[i].own, &self.cp(tip), &j) {
                if self.s.restore.as_ref().map_or(false, |r| r.node == i && self.now >= r.up) {
                    self.restored.votes += 1;
                    self.restored.first_source.get_or_insert(link.source.height);
                }
                self.nodes[i].own.push(link.clone());
                self.nodes[i].last_target = th;
                let (s, t) = (link.source.clone(), link.target.clone());
                self.cast(i, link, None);
                if self.s.second_network {
                    let root = sha("JJ ag other");
                    self.cast(i, Link::new(&root, s.clone(), Checkpoint::new(t.height, &sha(&format!("other-{}", t.hash)))), None);
                    self.cast(i, Link::new(&root, s, t), None);             // even the very same blocks
                }
            }
        }
        fn byz_act(&mut self, i: usize) {
            if !self.rng.chance(self.s.byz_activity) { let _ = self.choose(i); return; }
            let leaves: Vec<usize> = self.nodes[i].leaves.iter().copied().collect();
            let top = leaves.iter().map(|l| self.blocks[*l].height).max().unwrap_or(0);
            match self.rng.below(5) {
                0 => {
                    // equivocate: a vote for every leaf near the top, each from that leaf's own highest justified
                    let near: Vec<usize> = leaves.iter().copied().filter(|l| self.blocks[*l].height + 2 >= top).take(3).collect();
                    for l in near {
                        let j = self.states[l].highest_justified();
                        if j.height < self.blocks[l].height { let c = self.cp(l); self.cast(i, Link::new("0", j, c), None); }
                    }
                }
                1 => {
                    // a random link between known blocks on one chain
                    let l = leaves[self.rng.below(leaves.len())];
                    let th = self.rng.range((self.blocks[l].height - 3 * self.r.epoch_blocks).max(1), self.blocks[l].height.max(1));
                    if th >= 1 && th <= self.blocks[l].height {
                        let t = self.by_hash[&self.tree.ancestor_at(&self.blocks[l].hash, th).unwrap()];
                        let sh = self.rng.range(0, th - 1);
                        let s = self.by_hash[&self.tree.ancestor_at(&self.blocks[t].hash, sh).unwrap()];
                        let (sc, tc) = (self.cp(s), self.cp(t));
                        self.cast(i, Link::new("0", sc, tc), None);
                    }
                }
                2 => {
                    // surround attempt: from an old justified checkpoint to the tip
                    if let Some((tip, _)) = self.choose(i) {
                        let js = self.states[tip].justified();
                        let s = js[self.rng.below(js.len().min(3))].clone();
                        if s.height < self.blocks[tip].height { let c = self.cp(tip); self.cast(i, Link::new("0", s, c), None); }
                    }
                }
                3 => {
                    // withhold: an honest-looking vote released much later, or never
                    if let Some((tip, j)) = self.choose(i) {
                        if j.height < self.blocks[tip].height {
                            let later = if self.rng.chance(0.5) { -1 } else { self.now + self.rng.range(5, 5 * self.r.epoch_blocks) };
                            let c = self.cp(tip);
                            self.cast(i, Link::new("0", j, c), Some(later));
                        }
                    }
                }
                _ => {
                    if let Some((tip, j)) = self.choose(i) {
                        if j.height < self.blocks[tip].height { let c = self.cp(tip); self.cast(i, Link::new("0", j, c), None); }
                    }
                }
            }
        }

        // ---- mining
        fn mine(&mut self, miner: usize, parent: usize, withhold: bool) -> usize {
            let ph = self.blocks[parent].height;
            let height = ph + 1;
            let pst = &self.states[parent];
            let lo = (ph - 3 * self.r.epoch_blocks).max(1);
            let half: BTreeSet<&String> = (0..self.n_honest()).filter(|k| k % 2 == 1).map(|k| &self.addrs[k]).collect();
            let skip_final = withhold && self.rng.chance(0.5);
            let mut cand: Vec<Vote> = Vec::new();
            for (_, list) in self.nodes[miner].votes_by_height.range(lo..=ph.max(lo)) {
                for v in list {
                    let v = &self.votes[*v];
                    let (s, t) = (&v.link.source, &v.link.target);
                    if pst.has_voted(&v.voter, t.height) { continue; }
                    if self.tree.ancestor_at(&self.blocks[parent].hash, t.height).as_ref() != Some(&t.hash) { continue; }
                    if s.height < 0 || self.tree.ancestor_at(&t.hash, s.height).as_ref() != Some(&s.hash) { continue; }
                    if withhold && (half.contains(&v.voter) || (skip_final && t.height == s.height + self.r.every)) { continue; }
                    cand.push(v.clone());
                }
            }
            let known = &self.nodes[miner].known_votes;
            // a hostile miner also offers pairs of votes across the two networks, and pairs of the other network
            let mut ev: Vec<Evidence> = Vec::new();
            if self.s.second_network {
                for a in self.by_voter.values() {
                    let l: Vec<&Vote> = a.iter().rev().take(6).map(|v| &self.votes[*v]).collect();
                    for (x, y) in l.iter().flat_map(|x| l.iter().map(move |y| (*x, *y))) {
                        if x.link.target.height == y.link.target.height && x.link != y.link { ev.push(Evidence { first: x.clone(), second: y.clone() }); }
                    }
                }
            }
            let own: Vec<Evidence> = self.evidence.iter().filter(|(a, b)| known.contains(a) && known.contains(b))
                .filter(|(a, _)| !pst.excluded().contains(&self.votes[*a].voter)).take(4)
                .map(|(a, b)| Evidence { first: self.votes[*a].clone(), second: self.votes[*b].clone() }).collect();
            ev.extend(own);
            // the state wants: the parent's, with churn
            let mut wanted = self.blocks[parent].wanted.clone();
            let honest_wanted: Vec<String> = (0..self.n_honest()).map(|k| self.addrs[k].clone()).filter(|a| wanted.contains(a)).collect();
            let honest_out: Vec<String> = (0..self.n_honest()).map(|k| self.addrs[k].clone()).filter(|a| !wanted.contains(a)).collect();
            if self.s.churn > 0.0 && self.rng.chance(self.s.churn) {
                if self.rng.chance(0.5) && honest_wanted.len() > 2 * self.s.byz + 3 { let a = honest_wanted[self.rng.below(honest_wanted.len())].clone(); wanted.0.remove(&a); }
                else if !honest_out.is_empty() { let a = honest_out[self.rng.below(honest_out.len())].clone(); wanted.0.insert(a); }
            }
            if let Some((t, count)) = self.s.big_change { if self.now >= t && !self.big_done {
                self.big_done = true;
                for (a, b) in honest_wanted.iter().take(count).zip(honest_out.iter()) { wanted.0.remove(a); wanted.0.insert(b.clone()); }
            } }
            // the prober stops scoring a node that has been down for an epoch's worth of ticks
            for (n, t) in &self.s.crash { if self.now >= *t + self.r.epoch_blocks { wanted.0.remove(&self.addrs[*n]); } }
            let idx = self.blocks.len();
            let hash = sha(&format!("sim-{}-{}", self.s.seed, idx));
            self.tree.add(&hash, Some(&self.blocks[parent].hash), height);
            self.by_hash.insert(hash.clone(), idx);
            let txs = self.bond_txs(parent, height);
            self.blocks.push(Blk { hash: hash.clone(), parent: Some(parent), height, wanted });
            let (st, act, ein) = {
                let sets = |c: &Checkpoint| self.set_for(self.by_hash[&c.hash]);
                let candidate = |a: &str| self.is_candidate(parent, a);
                let bonded = |a: &str| self.bonds[parent].holds(a);
                let (st, vin, ein) = self.states[parent].extend_bonded(&self.tree, &Checkpoint::new(height, &hash), &cand, &ev, &sets, &self.r, &candidate, &bonded, false).expect("child");
                // records that did not enter the tally are activity records
                let act = vin.iter().filter(|v| !st.tally().get(&v.link).map_or(false, |x| x.contains(&v.voter))).count();
                (st, act, ein)
            };
            self.activity_records += act;
            self.states.push(st);
            let own_side = self.side(miner, self.now).map_or(0, |(_, a)| if a { 1 } else { 2 });
            self.side_of.push(if self.side_of[parent] != 0 || self.s.conflict.is_none() { self.side_of[parent] } else { own_side });
            self.bond_end(parent, idx, txs, &ein);
            self.learn_block(miner, idx);
            self.send(miner, Kind::Block(idx));
            idx
        }

        /// `Restore`: the copy is taken, and the node starts again from it
        fn restore_step(&mut self) {
            let r = match &self.s.restore { Some(r) => r.clone(), None => return };
            let i = r.node;
            if self.now == r.backup { self.saved = Some((self.nodes[i].known.clone(), self.nodes[i].own.clone())); }
            if self.now != r.up { return; }
            let (known, own) = self.saved.take().unwrap();
            let lost: Vec<Link> = self.nodes[i].own[own.len()..].to_vec();
            self.nodes[i] = Node { own, floor: -1, ..Node::default() };
            for p in &mut self.parts { if p.start <= r.up && r.up < p.end { p.side_a[i] = p.side_a[r.peer]; } }
            for b in 0..known.len() { if known[b] { self.learn_block(i, b); } }
            let top = self.blocks[self.nodes[r.peer].tip].height - r.lag;
            let late = self.parts.iter().map(|p| p.end).max().unwrap_or(0).max(self.now) + 5;
            for b in 0..self.blocks.len() {
                let at = if !self.knows(r.peer, b) { late } else if self.blocks[b].height > top { self.now + self.rng.range(1, 10) } else { self.learn_block(i, b); continue };
                self.seq += 1;
                self.queue.insert((at, self.seq), (i, Kind::Block(b)));
            }
            for v in 0..self.votes.len() { if self.votes[v].voter != self.addrs[i] { self.seq += 1; self.queue.insert((late, self.seq), (i, Kind::Vote(v))); } }
            // its own votes in the blocks it has
            let mut back: Vec<Link> = Vec::new();
            for b in &self.nodes[i].leaves { for (l, who) in self.states[*b].tally() {
                if who.contains(&self.addrs[i]) && !self.nodes[i].own.contains(&l) && !back.contains(&l) { back.push(l); }
            } }
            self.nodes[i].own.extend(back);
            let own = &self.nodes[i].own;
            let own_top = own.iter().map(|l| l.target.height).max().unwrap_or(0);
            let forgotten: Vec<i64> = lost.iter().filter(|l| !own.contains(l)).map(|l| l.target.height).collect();
            let synced = (0..self.blocks.len()).filter(|b| self.knows(i, *b)).map(|b| self.blocks[b].height).max().unwrap_or(0);
            let floor = match r.after { After::Nothing => -1, After::SyncedTip => synced, After::Floor => floor_of(synced, 0, own_top, self.r.epoch_blocks) };
            self.nodes[i].floor = floor;
            self.restored = Restored { forgotten: forgotten.len(), forgotten_top: forgotten.into_iter().max().unwrap_or(0), synced, floor, ..Restored::default() };
        }

        fn step(&mut self) {
            self.restore_step();
            // deliver
            let due: Vec<((i64, u64), (usize, Kind))> = self.queue.range(..(self.now + 1, 0)).map(|(k, v)| (*k, *v)).collect();
            for (k, (to, kind)) in due {
                self.queue.remove(&k);
                if !self.alive(to) { continue; }
                match kind { Kind::Block(b) => self.learn_block(to, b), Kind::Vote(v) => self.learn_vote(to, v) }
            }
            // act on new blocks
            for i in 0..self.nodes.len() {
                if !self.nodes[i].fresh || !self.alive(i) { continue; }
                self.nodes[i].fresh = false;
                if self.is_honest(i) { self.honest_act(i); } else if let Some(sc) = self.s.conflict { self.scenario_act(i, sc); } else if self.is_byz(i) { self.byz_act(i); } else { let _ = self.choose(i); }
            }
            if let Some(sc @ (Scenario::SilentMinority | Scenario::ForkInStall | Scenario::ForkInStallWithinW)) = self.s.conflict { self.private_step(sc); }
            // the two sides meet as soon as the scenario is complete, so within W: a few blocks after both have a final, or after the hiding attempt
            let complete = match self.s.conflict { Some(Scenario::LaterRecovery) => self.resumed && self.other_side_recovered(), Some(Scenario::DoubleVote) => self.both_sides_final(3), _ => false };
            if complete { self.end_partition(); }
            // mine (in a conflict scenario only the honest nodes mine here)
            if self.rng.chance(self.s.p_block) {
                let alive: Vec<usize> = (0..self.n_honest() + self.s.byz).filter(|i| self.alive(*i) && !self.nodes[*i].halted && (self.s.conflict.is_none() || self.is_honest(*i))).collect();
                if let Some(w) = self.withholder_node.filter(|_| self.rng.chance(self.s.withholder)) {
                    let parent = self.choose(w).map(|x| x.0).unwrap_or(self.nodes[w].tip);
                    self.mine(w, parent, true);
                } else if !alive.is_empty() {
                    let m = alive[self.rng.below(alive.len())];
                    let parent = if self.is_byz(m) {
                        let leaves: Vec<usize> = self.nodes[m].leaves.iter().copied().collect();
                        let top = leaves.iter().map(|l| self.blocks[*l].height).max().unwrap();
                        let near: Vec<usize> = leaves.into_iter().filter(|l| self.blocks[*l].height + 2 >= top).collect();
                        let l = near[self.rng.below(near.len())];
                        if self.rng.chance(0.3) { self.blocks[l].parent.unwrap_or(l) } else { l }
                    } else { self.choose(m).map(|x| x.0).unwrap_or(self.nodes[m].tip) };
                    let b = self.mine(m, parent, false);
                    let h = self.blocks[b].height;
                    let e = self.r.epoch_blocks;
                    if self.s.boundary_forks && self.s.byz > 0 && [e - 1, 0, 1].contains(&(h % e)) && self.rng.chance(0.7) {
                        let byz = self.n_honest() + self.rng.below(self.s.byz);
                        if self.knows(byz, parent) { self.mine(byz, parent, false); }
                    }
                }
            }
            if self.now % 10 == 0 {
                let f = (0..self.n_honest()).filter(|i| self.alive(*i)).map(|i| self.states[self.nodes[i].tip].highest_final().height).max().unwrap_or(0);
                let top = self.blocks.iter().map(|b| b.height).max().unwrap();
                self.report_ft.push((self.now, f));
                self.report_ht.push((self.now, top));
            }
            self.now += 1;
        }
    }

    impl Sim {
        /// the highest common height of two checkpoints' chains
        fn fork_height(&self, a: &Checkpoint, b: &Checkpoint) -> i64 {
            let (mut lo, mut hi) = (0, a.height.min(b.height));
            while lo < hi {
                let mid = (lo + hi + 1) / 2;
                if self.tree.ancestor_at(&a.hash, mid) == self.tree.ancestor_at(&b.hash, mid) { lo = mid; } else { hi = mid - 1; }
            }
            lo
        }
        fn short(&self, a: &str) -> String {
            match self.addrs.iter().position(|x| x == a) { Some(i) => format!("{}{}", if self.is_byz(i) { "z" } else { "h" }, i), None => a[a.len() - 6..].into() }
        }
        /// the links counted toward a checkpoint's finality on the branch of block `b`, for a trace
        fn trace(&self, b: usize, from: i64, to: i64) -> String {
            let mut out = String::new();
            for (l, voters) in self.states[b].tally() {
                if l.target.height > from && l.target.height <= to + 1 {
                    let v: Vec<String> = voters.iter().map(|a| self.short(a)).collect();
                    out += &format!("    ({} {} -> {} {}) by {}\n", l.source.height, &l.source.hash[..6], l.target.height, &l.target.hash[..6], v.join(","));
                }
            }
            out
        }
        fn analyse(&self) -> Report {
            // every final checkpoint: the first block whose state has it final
            let mut first: BTreeMap<Checkpoint, usize> = BTreeMap::new();
            for (b, st) in self.states.iter().enumerate() { for f in st.finals() { first.entry(f).or_insert(b); } }
            let (pre, note) = self.precond.borrow().clone();
            let mut rep = Report { blocks: self.blocks.len(), precondition: pre, precondition_note: note, ..Report::default() };
            let slashers: BTreeSet<String> = self.evidence.iter().map(|(a, _)| self.votes[*a].voter.clone()).collect();
            let list: Vec<(&Checkpoint, &usize)> = first.iter().collect();
            for i in 0..list.len() { for j in i + 1..list.len() {
                let ((a, da), (b, db)) = (list[i], list[j]);
                if !conflicting(&self.tree, a, b) { continue; }
                rep.conflicts += 1;
                let f = self.fork_height(a, b);
                // (b) a RECOVERY finalization decided after the fork on either branch
                if self.states[*da].recovery_after(f) || self.states[*db].recovery_after(f) { rep.by_recovery += 1; continue; }
                // (a) more than 1/3 of a common epoch set (snapshot at or below the fork) slashable
                // with bonds: on both branches those votes still reach a bond, or have already
                if self.s.bonds.is_some() { for (d, x) in [(*da, b), (*db, a)] {
                    let pairs: BTreeSet<&String> = self.evidence.iter().filter(|(p, q)| [p, q].iter().any(|v| self.votes[**v].link.target.height > f)).map(|(p, _)| &self.votes[*p].voter).collect();
                    let m = self.epoch_set_at(d, f);
                    let reach = m.0.iter().filter(|y| pairs.contains(y) && (self.bonds[d].holds(y) || self.states[d].excluded().contains(*y))).count();
                    if self.esets[d].bonded_from.map_or(false, |s| self.r.epoch(f) > self.r.epoch(s)) && reach * 3 <= m.len() {
                        rep.bond_breaks.push(format!("seed {}: conflict with {} (fork {}): only {} of {} can be slashed", self.s.seed, x.height, f, reach, m.len()));
                    }
                } }
                let common = (0..=self.r.epoch(f) + 1).filter(|e| self.r.snapshot(*e, 0) <= f).any(|e| {
                    let m = self.set_for(self.by_hash[&self.tree.ancestor_at(&a.hash, self.r.snapshot(e, 0)).unwrap()]);
                    3 * m.0.iter().filter(|x| slashers.contains(*x)).count() > m.len()
                });
                if common { rep.by_slashing += 1; continue; }
                let (ha, hb) = (self.blocks[*da].height, self.blocks[*db].height);
                rep.violations.push(format!("seed {} ({}): conflicting finals {} {} and {} {}, fork at {}, final at blocks {} (h {}) and {} (h {}), marks {:?} / {:?}\n  branch A:\n{}  branch B:\n{}",
                    self.s.seed, self.s.name, a.height, &a.hash[..6], b.height, &b.hash[..6], f, da, ha, db, hb,
                    self.states[*da].mark(a.height), self.states[*db].mark(b.height), self.trace(*da, f, ha), self.trace(*db, f, hb)));
            } }
            // invariant: no non-RECOVERY final rests on a span-escape link (its chain down to its previous final)
            for (fcp, b) in &first {
                let st = &self.states[*b];
                let m = st.mark(fcp.height).unwrap();
                if m.recovery || fcp.height == 0 { continue; }
                let prev = st.finals().into_iter().filter(|x| x.height < fcp.height).map(|x| x.height).max().unwrap_or(0);
                let mut cur = fcp.height;
                while let Some((l, esc)) = st.justification(cur) {
                    if esc { rep.escape_breaks.push(format!("seed {}: final {} rests on escape link {} -> {}", self.s.seed, fcp.height, l.source.height, l.target.height)); break; }
                    if l.source.height <= prev { break; }
                    cur = l.source.height;
                }
            }
            rep.recovery = self.states.iter().any(|s| s.marks().values().any(|m| m.recovery));
            rep.escape = self.states.iter().any(|s| s.first_escape.is_some());
            // the highest block shown as "kilit": the highest final that is not RECOVERY (a final's lock is its own mark)
            rep.final_kilit = self.states.iter().map(|s| s.marks().iter().filter(|(_, m)| !m.recovery).map(|(h, _)| *h).max().unwrap_or(0)).max().unwrap_or(0);
            rep.final_any = first.keys().map(|f| f.height).max().unwrap_or(0);
            rep.top = self.blocks.iter().map(|b| b.height).max().unwrap();
            rep.detected = (0..self.n_honest()).any(|i| self.nodes[i].detected);
            rep.finality_over_time = self.report_ft.clone();
            rep.height_over_time = self.report_ht.clone();
            rep.delta_ok = *self.delta_ok.borrow();
            rep.slashable = slashers.len();
            rep.restored = self.restored.clone();
            if let Some(r) = &self.s.restore { rep.restored.pairs = self.evidence.iter().filter(|(a, _)| self.votes[*a].voter == self.addrs[r.node]).count(); }
            rep.activity_records = self.activity_records;
            rep.bond_breaks.extend(self.bond_breaks.iter().cloned());
            (rep.slashed, rep.returned, rep.refused) = (self.slashed, self.returned, self.refused);
            rep.bonded_sets = (0..self.esets.len()).filter(|b| self.blocks[*b].height % self.r.epoch_blocks == 0 && self.esets[*b].bonded_from.is_some()).count();
            rep
        }
        /// members of the epoch set at the top of the heaviest chain
        pub fn top_set(&self) -> MemberSet {
            let top = (0..self.blocks.len()).max_by_key(|b| self.blocks[*b].height).unwrap();
            self.epoch_set_at(top, self.blocks[top].height)
        }
        /// is node `i` in the set counted at `height` on the heaviest chain
        pub fn member_at(&self, i: usize, height: i64) -> bool {
            let top = (0..self.blocks.len()).max_by_key(|b| self.blocks[*b].height).unwrap();
            self.epoch_set_at(self.by_hash[&self.tree.ancestor_at(&self.blocks[top].hash, height).unwrap()], height).contains(&self.addrs[i])
        }
        /// every block with the events of its branch state, and every vote, as text (`sim_digest`)
        pub fn everything(&self) -> String { format!("{:?}{:?}", self.states.iter().map(|x| (&x.tip, x.highest_justified(), x.finals(), x.marks())).collect::<Vec<_>>(), self.votes) }
        pub fn addr(&self, i: usize) -> String { self.addrs[i].clone() }
    }

    pub fn run(s: Setup) -> Report { run_sim(s).1 }
    pub fn run_sim(s: Setup) -> (Sim, Report) {
        let mut sim = Sim::new(s);
        while sim.now < sim.s.ticks { sim.step(); }
        let r = sim.analyse();
        (sim, r)
    }
    /// a random setup from a seed: 5-8 honest members, Byzantine below 1/3, churn, delays, partitions shorter than K epochs,
    /// sometimes a withholding miner and boundary forks
    pub fn random_setup(seed: u64) -> Setup {
        let mut g = Rng::new(seed.wrapping_mul(7919));
        let honest = 5 + g.below(4);
        let byz = g.below((honest - 1) / 2 + 1);
        let e = [16, 20, 24][g.below(3)];
        let mut s = Setup::base("random", seed);
        s.honest = honest;
        s.spare = g.below(3);
        s.byz = byz;
        s.rules = rules(e);
        s.ticks = 450;
        s.p_block = [0.2, 0.3, 0.4][g.below(3)];
        s.max_delay = 1 + g.below(4) as i64;
        s.random_partitions = g.below(3);
        s.max_partition = e;                     // a partition stalls finality; up to E ticks (about 0.4 E blocks) keeps it short
        s.withholder = if g.chance(0.3) { 0.3 } else { 0.0 };
        s.churn = if g.chance(0.5) { 0.03 } else { 0.0 };
        s.boundary_forks = g.chance(0.4);
        s.byz_activity = 0.3 + 0.5 * (g.below(3) as f64) / 2.0;
        s
    }
    /// `random_setup` with bonds: everyone bonds at first, then honest and Byzantine nodes leave and bond again at random
    pub fn bonded_setup(seed: u64) -> Setup {
        let mut s = random_setup(seed);
        let mut g = Rng::new(seed.wrapping_mul(104_729));
        let e = s.rules.epoch_blocks;
        s.name = "bonded".into();
        s.ticks = 900;                                         // 4E blocks of unbonding have to fit
        let mut b = bonds(e);
        b.churn = [0.02, 0.05][g.below(2)];
        b.rules.grace_epochs = g.below(3) as i64;
        s.bonds = Some(b);
        s
    }
    pub fn summary(r: &Report) -> String {
        format!("blocks {}, top {}, final kilit {} (any {}), conflicts {} (recovery {}, slashing {}), violations {}, escape breaks {}, recovery {}, escape {}, precondition {}, detected {}, slashable {}, activity {}",
            r.blocks, r.top, r.final_kilit, r.final_any, r.conflicts, r.by_recovery, r.by_slashing, r.violations.len(), r.escape_breaks.len(), r.recovery, r.escape, r.precondition, r.detected, r.slashable, r.activity_records)
    }
}

// ---------------------------------------------------------------- simulator tests

fn check_safe(name: &str, r: &sim::Report) {
    println!("{}: {}", name, sim::summary(r));
    if let Some(n) = &r.precondition_note { println!("  precondition broken: {}", n); }
    for v in &r.violations { println!("DESIGN FAILURE\n{}", v); }
    for v in &r.escape_breaks { println!("INVARIANT BROKEN: {}", v); }
    if r.bonded_sets > 0 { println!("  bonds: {} sets with bonds required, {} slashed, {} returned, {} refused re-entries", r.bonded_sets, r.slashed, r.returned, r.refused); }
    for v in r.bond_breaks.iter().take(10) { println!("BOND INVARIANT BROKEN: {}", v); }
    assert!(r.bond_breaks.is_empty(), "{}: a bond invariant is broken", name);
    assert!(r.violations.is_empty(), "{}: conflicting finals that meet neither condition of the claim (see the trace above)", name);
    assert!(r.escape_breaks.is_empty(), "{}: a non-RECOVERY final rests on a span-escape link", name);
}

/// Fixed seeds of the random setup (Byzantine below 1/3, churn, delays, partitions shorter than K epochs, withholding miner,
/// boundary forks): no conflicting finals inside the guarantee, ever.
#[test]
fn sim_fixed_seeds_safety() {
    let mut with_pre = 0;
    for seed in 1..=12u64 {
        let r = sim::run(sim::random_setup(seed));
        check_safe(&format!("seed {}", seed), &r);
        if r.precondition { with_pre += 1; }
        if r.precondition && !r.recovery { assert_eq!(r.conflicts, 0, "seed {}: no conflicting finals at all", seed); }
        assert_eq!(r.conflicts, r.by_recovery + r.by_slashing);
    }
    assert!(with_pre >= 8, "most fixed seeds must meet the precondition ({} did)", with_pre);
}

/// Run manually: cargo test --release --test finality_sim -- --ignored --nocapture
#[test]
#[ignore]
fn sim_sweep_large() {
    let (mut pre, mut conflicts) = (0, 0);
    for seed in 1..=300u64 {
        let r = sim::run(sim::random_setup(seed));
        check_safe(&format!("seed {}", seed), &r);
        if r.precondition { pre += 1; }
        conflicts += r.conflicts;
    }
    println!("sweep: {} of 300 runs met the precondition, {} conflicting pairs in total (each explained by RECOVERY or by more than 1/3 slashable)", pre, conflicts);
}

// ---------------------------------------------------------------- the halt rule: runs that produce conflicting finals on purpose

/// One run of a conflict scenario. It fails if the run produced no conflict, if any later look within W gave another verdict, or
/// if the honest nodes did not do what the case demands. `first`: H, with the start checkpoint at 0; above 0 the fork must lie between them. Returns the number of conflicting final pairs and of looks.
fn conflict_run(sc: sim::Scenario, seed: u64, first: i64) -> (usize, usize) {
    use sim::Scenario::*;
    let mut s = sim::Setup::base(&format!("{:?}", sc), seed);
    s.conflict = Some(sc);
    s.p_block = 0.4;
    s.max_delay = 1 + (seed % 3) as i64;
    let double = matches!(sc, DoubleVote | LaterRecovery);
    if double {
        // 8 of 12 vote on both sides: 10 of 12 on each side of the partition, 9 needed
        // W = 2E has to leave room for what each scenario needs: a few blocks, or a pause of E blocks and a RECOVERY final (the partition ends then)
        s.rules = sim::rules(if sc == DoubleVote { 16 } else { 48 });
        (s.p_block, s.max_delay) = (0.2, 1 + (seed % 2) as i64);
        (s.honest, s.byz, s.ticks) = (4, 8, if sc == DoubleVote { 900 } else { 1500 });
        s.partitions = vec![sim::Partition { start: if first > 0 { 25 } else { 60 } + (seed % 17) as i64, end: 1400, side_a: vec![true, true, false, false] }];
    } else if sc == SilentMinority {
        // 3 of 17, and 12 of the 14 others needed: a margin of two, so that forks at the tip alone do not stall the public chain for E blocks
        // (a fork inside such a stall is the other scenario)
        (s.honest, s.byz, s.ticks, s.p_block, s.max_delay) = (14, 3, 1100, 0.25, 1 + (seed % 2) as i64);
        s.rules = sim::rules(12);
    } else { (s.honest, s.byz, s.ticks) = (10, 3, if sc == ForkInStall { 700 } else { 900 }); }               // 3 of 13
    s.rules.first = first;
    let (sim, r) = sim::run_sim(s);
    check_safe(&format!("{:?} seed {}", sc, seed), &r);
    assert!(first == 0 || sim.fork() < first, "{:?} seed {}: the fork lies between the start checkpoint and H", sc, seed);
    assert!(r.conflicts > 0, "{:?} seed {}: the run produced no conflicting finals", sc, seed);
    let (looks, public, other) = sim.every_look();
    let (want_public, want_other) = match sc {
        DoubleVote | LaterRecovery => (ConflictCase::Neither, ConflictCase::Neither),
        SilentMinority => (ConflictCase::OnlyTheirs, ConflictCase::OnlyOurs),
        ForkInStall | ForkInStallWithinW => (ConflictCase::Both, ConflictCase::Both),
    };
    assert!(looks > 0 && *sim.looks.borrow() > 0, "{:?} seed {}: the conflict was never looked at", sc, seed);
    assert_eq!((public, other), (vec![want_public], vec![want_other]), "{:?} seed {}: one judgement for every later tip", sc, seed);
    assert_eq!(*sim.flips.borrow(), 0, "{:?} seed {}: within W no node changed its verdict", sc, seed);
    let halts = sim.honest_halts();
    if matches!(sc, SilentMinority | ForkInStall) {
        // the minority needs longer than W for a final of its own, so its branch is always too old by then
        assert!(halts.iter().all(|h| h.is_none()) && sim.honest_ignoring() == halts.len(), "seed {}: every honest node ignores the branch, none halts: {:?}", seed, halts);
        let (lowest, top) = sim.honest_progress();
        assert!(top - lowest < 24 && lowest > 130, "seed {}: finality goes on (final {}, top {})", seed, lowest, top);
    } else { assert!(halts.iter().all(|h| *h == Some(want_public)), "{:?} seed {}: every honest node halts: {:?}", sc, seed, halts); }
    assert_eq!(sim.other_side_recovered(), sc != DoubleVote, "{:?} seed {}", sc, seed);
    let ev = sim.honest_evidence();
    if double { assert!(ev.iter().all(|n| n * 3 > 12), "{:?} seed {}: evidence against more than 1/3 on both sides: {:?}", sc, seed, ev); }
    else { assert!(ev.iter().all(|n| *n == 0), "{:?} seed {}: nobody signed a slashable pair: {:?}", sc, seed, ev); }
    let looks = looks + *sim.looks.borrow();
    (r.conflicts, looks)
}
fn conflict_sweep(seeds: std::ops::RangeInclusive<u64>) {
    for sc in [sim::Scenario::DoubleVote, sim::Scenario::SilentMinority, sim::Scenario::ForkInStall, sim::Scenario::ForkInStallWithinW, sim::Scenario::LaterRecovery] {
        let (mut conflicts, mut looks) = (0, 0);
        for seed in seeds.clone() { let (c, l) = conflict_run(sc, seed, 0); conflicts += c; looks += l; }
        println!("CONFLICTS {:?}: {} conflicting final pairs in {} runs, {} verdicts", sc, conflicts, seeds.clone().count(), looks);
    }
}
/// Forks between the start checkpoint S and H: both branches count epochs 0 and 1 with the set of S, so double voting on both sides is
/// still slashable, and a minority's branch still goes through RECOVERY.
fn start_gap_sweep(seeds: std::ops::RangeInclusive<u64>) {
    for (sc, first) in [(sim::Scenario::DoubleVote, 20), (sim::Scenario::LaterRecovery, 20), (sim::Scenario::SilentMinority, 60)] {
        let mut conflicts = 0;
        for seed in seeds.clone() { conflicts += conflict_run(sc, seed, first).0; }
        println!("CONFLICTS {:?}, fork between S and H = {}: {} conflicting final pairs in {} runs", sc, first, conflicts, seeds.clone().count());
    }
}
#[test]
fn sim_forks_between_the_start_and_h() { start_gap_sweep(1..=6); }
#[test]
#[ignore]
fn sim_forks_between_the_start_and_h_sweep_large() { start_gap_sweep(1..=60); }
#[test]
fn sim_halt_rule_fixed_seeds() { conflict_sweep(1..=6); }
/// Run manually, like `sim_sweep_large`
#[test]
#[ignore]
fn sim_halt_rule_sweep_large() { conflict_sweep(1..=100); }

/// The fixed seeds with bonds (see `sim::bonded_setup`): the same claim, and the bond invariants of `Sim::bond_end` at every block.
#[test]
fn sim_bonded_fixed_seeds() {
    let (mut sets, mut slashed, mut returned, mut refused) = (0, 0, 0, 0);
    for seed in 1..=12u64 {
        let r = sim::run(sim::bonded_setup(seed));
        check_safe(&format!("bonded seed {}", seed), &r);
        if r.precondition && !r.recovery { assert_eq!(r.conflicts, 0, "seed {}: no conflicting finals at all", seed); }
        assert_eq!(r.conflicts, r.by_recovery + r.by_slashing);
        sets += r.bonded_sets; slashed += r.slashed; returned += r.returned; refused += r.refused;
    }
    assert!(sets > 50 && slashed > 0 && returned > 0 && refused > 0, "entries, exits, slashing and refused re-entries all happened");
}

#[test]
#[ignore]
fn sim_bonded_sweep_large() {
    let (mut conflicts, mut slashed, mut returned) = (0, 0, 0);
    for seed in 1..=300u64 {
        let r = sim::run(sim::bonded_setup(seed));
        check_safe(&format!("bonded seed {}", seed), &r);
        conflicts += r.conflicts; slashed += r.slashed; returned += r.returned;
    }
    println!("bonded sweep: {} conflicting pairs (each explained), {} slashed, {} returned", conflicts, slashed, returned);
}

#[test]
fn sim_one_identity_on_two_networks() {
    // all honest nodes also vote on another network at the same heights: nobody is slashable or slashed here, and finality goes on
    let mut s = sim::Setup::base("two networks", 110);
    s.byz = 0;
    s.ticks = 400;
    s.second_network = true;
    s.bonds = Some(sim::bonds(10));
    let r = sim::run(s);
    check_safe("two networks", &r);
    assert_eq!((r.slashed, r.conflicts), (0, 0));
    assert!(r.final_kilit + 3 * 10 >= r.top && r.top > 80);
}

#[test]
fn sim_bonded_mass_exit() {
    // 6 honest, 1 Byzantine, E = 10. Everyone sends uye-cik in block 61, right after snapshot 60: members up to 79, bonds back at 101.
    // Finality stops and nothing conflicting is final; they bond again in block 120 and finality returns.
    let mut s = sim::Setup::base("mass exit", 107);
    s.ticks = 1100;
    let mut b = sim::bonds(10);
    for i in 0..7 { b.ops.push((61, i, false)); b.ops.push((120, i, true)); }
    s.bonds = Some(b);
    let (sim, r) = sim::run_sim(s);
    check_safe("mass exit", &r);
    assert!(r.returned >= 6 && r.conflicts == r.by_slashing + r.by_recovery);
    // the final height by the top height: stopped from 80 on, back at the end
    let final_when = |h: i64| { let t = r.height_over_time.iter().find(|(_, y)| *y >= h).unwrap().0; r.finality_over_time.iter().find(|(x, _)| *x >= t).unwrap().1 };
    println!("final at height 79: {}, 120: {}, end: {} of {}", final_when(79), final_when(120), r.final_any, r.top);
    assert!(final_when(120) <= 81, "liveness drops: no finality without bonded members");
    assert!(r.final_any + 3 * 10 >= r.top && r.recovery, "back after new bonds, through RECOVERY");
    assert!(sim.top_set().len() >= 6);
}

#[test]
fn sim_bonded_exit_right_after_a_snapshot() {
    // the latest membership a request allows: block 61 after snapshot 60, member up to 79, bond back at 101 >= 79 + 2E. And the
    // earliest: block 60 itself, out from 70 on. Finality goes on with the other five.
    let mut s = sim::Setup::base("exit after a snapshot", 108);
    s.honest = 7;
    s.ticks = 700;
    let mut b = sim::bonds(10);
    b.ops = vec![(61, 0, false), (60, 1, false)];
    s.bonds = Some(b);
    let (sim, r) = sim::run_sim(s);
    check_safe("exit after a snapshot", &r);
    let top = sim.top_set();
    assert!(!top.contains(&sim.addr(0)) && !top.contains(&sim.addr(1)) && r.returned >= 2);
    assert!(sim.member_at(0, 79) && !sim.member_at(0, 80) && sim.member_at(1, 69) && !sim.member_at(1, 70));
    assert!(r.final_any + 3 * 10 >= r.top && r.conflicts == 0);
}

#[test]
fn sim_bonded_slashed_member_never_returns() {
    // a very active Byzantine member, and a spare that bonds late: the Byzantine one is slashed, tries to bond again and never gets in
    let mut s = sim::Setup::base("slashed", 109);
    s.spare = 1;
    s.byz_activity = 0.9;
    s.ticks = 900;
    let mut b = sim::bonds(10);
    b.unbonded = vec![6];
    b.ops = (50..250).step_by(5).map(|h| (h, 7, true)).chain([(40, 6, true)]).collect();
    s.bonds = Some(b);
    s.churn = 0.1;                                              // gives the spare its score
    let (sim, r) = sim::run_sim(s);
    check_safe("slashed", &r);
    assert!(r.slashed > 0 && r.returned > 0 && r.refused > 5 && !sim.top_set().contains(&sim.addr(7)));
    assert!(r.final_any + 3 * 10 >= r.top);
}

// ---------------------------------------------------------------- a mass exit, deterministic

/// A chain as `Chain` keeps it (`ChainFinality` and `Bonds` per block). `rule` off: leaves of unbonded members are delta-limited.
#[derive(Clone)]
struct BondChain { f: ChainFinality, bonds: Bonds, rule: bool, score: MemberSet }
impl BondChain {
    fn bond_rules() -> BondRules { BondRules { height: 1, amount: 1000, unbond_blocks: 32, slash_bps: 5000, reward_bps: 500, grace_epochs: 0, grace_max: 0 } }
    /// the next block, in which every voter votes (parent's parent -> parent) and `leave` sends uye-cik; `evidence` as the miner has it
    fn step(&self, tree: &mut MapTree, name: &str, voters: &[Account], leave: &[&Account], evidence: &[Evidence], r: &Rules) -> Result<BondChain, &'static str> {
        let br = Self::bond_rules();
        let tip = self.f.branch.tip.clone();
        let block = Checkpoint::new(tip.height + 1, &sha(name));
        let votes: Vec<Vote> = tree.parent(&tip.hash).map(|p| Link::new("0", Checkpoint::new(tip.height - 1, &p), tip.clone())).into_iter()
            .flat_map(|l| voters.iter().map(move |a| Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l.clone() })).collect();
        if tree.height(&block.hash).is_none() { tree.add(&block.hash, Some(&tip.hash), block.height); }
        let mut after = self.bonds.clone();
        if block.height == 1 { for a in &self.score.0 { after.bond(a, br.amount, 1).unwrap(); } }
        for a in leave { after.unbond(&a.address, block.height, &br).unwrap(); }
        let holds = |a: &str| self.bonds.holds(a);
        let (votes, _) = self.f.select(tree, &votes, &[], r, &MemberSet::default(), &holds);
        let view = BondView { rules: br, before: &self.bonds, after: &after };
        let cands = if self.rule { self.score.clone() } else { MemberSet(self.score.0.intersection(&after.locked()).cloned().collect()) };
        let f = self.f.extend_with_bonds(tree, &block, &votes, evidence, r, &MemberSet::default(), &cands, self.rule.then_some(&view))?;
        for e in evidence { after.slash(e.voter(), block.height, &br); }
        after.release(block.height);
        Ok(BondChain { f, bonds: after, rule: self.rule, score: self.score.clone() })
    }
}

/// 12 bonded members, E = 8, delta = 3; all send uye-cik in block 25 (right after snapshot 24). Their bonds return in block 57. The same
/// keys then finalize two branches. With delta-limited leaves six of them still are the set in epoch 7, without a bond: conflicting
/// finals for free. With the rule the set is empty from epoch 5 on. While they still are members (fork at 34) they can do it,
/// but every one of them is slashable on both branches.
#[test]
fn mass_exit_conflicting_finals_always_cost_bonds() {
    let m = group(160, 12);
    let r = Rules { inactivity_blocks: BIG, ..v4(8) };
    let all = set_of(&m.iter().collect::<Vec<_>>());
    let run = |rule: bool, fork: i64| {
        let mut tree = MapTree::new();
        tree.add(&sha("0"), None, 0);
        let mut c = BondChain { f: ChainFinality::start("0", Checkpoint::new(0, &sha("0")), all.clone()), bonds: Bonds::default(), rule, score: all.clone() };
        let leave: Vec<&Account> = m.iter().collect();
        for h in 1..=fork { c = c.step(&mut tree, &h.to_string(), &m, if h == 25 { &leave } else { &[] }, &[], &r).unwrap(); }
        let (mut a, mut b) = (c.clone(), c);
        for i in 0..5 { a = a.step(&mut tree, &format!("a{}", i), &m, &[], &[], &r).unwrap(); b = b.step(&mut tree, &format!("b{}", i), &m, &[], &[], &r).unwrap(); }
        let (x, y) = (a.f.branch.highest_final(), b.f.branch.highest_final());
        let conflict = conflicting(&tree, &x, &y) && !a.f.branch.recovery_after(fork) && !b.f.branch.recovery_after(fork);
        (conflict, a, b, tree)
    };
    let (conflict, a, b, _) = run(false, 58);
    assert!(conflict && a.bonds.0.is_empty() && b.bonds.0.is_empty(), "without the rule: conflicting finals, nothing left to slash");
    let (conflict, a, _, _) = run(true, 58);
    assert!(!conflict && a.f.branch.highest_final().height < 41, "with the rule nobody is left to finalize");
    // as members (blocks up to 39) they can, at the price of their bonds: the evidence enters both branches
    let (conflict, a, b, mut tree) = run(true, 33);
    assert!(conflict);
    let on = |c: &BondChain, h: i64, t: &MapTree| Checkpoint::new(h, &t.ancestor_at(&c.f.branch.tip.hash, h).unwrap());
    let links = [&a, &b].map(|c| Link::new("0", on(c, 34, &tree), on(c, 35, &tree)));
    let sign = |x: &Account, l: &Link| Vote { voter: x.address.clone(), sig: x.sign_(l.text().as_bytes()), link: l.clone() };
    let ev: Vec<Evidence> = m.iter().map(|x| Evidence { first: sign(x, &links[0]), second: sign(x, &links[1]) }).collect();
    for (c, name) in [(&a, "a"), (&b, "b")] {
        let next = c.step(&mut tree, &format!("{}-evidence", name), &m, &[], &ev, &r).unwrap();
        assert!(next.bonds.0.len() == 12 && next.bonds.0.values().all(|x| x.amount == 500 && x.until == Some(57)), "all slashed on {}", name);
        // up to the block of the return, for someone who left the set long ago; one block later it is too late, by design
        let mut c = c.clone();
        while c.f.branch.tip.height < 55 { let n = format!("{}{}", name, c.f.branch.tip.height + 1); c = c.step(&mut tree, &n, &[], &[], &[], &r).unwrap(); }
        let late = |c: &BondChain, tree: &MapTree| c.f.check_evidence(tree, &ev[0], &r, &|a| c.bonds.holds(a));
        assert_eq!(late(&c, &tree), Ok(()));
        c = c.step(&mut tree, &format!("{}-56", name), &[], &[], &[], &r).unwrap();
        assert!(c.bonds.holds(&m[0].address) && late(&c, &tree).is_ok(), "block 57 can still carry it");
        c = c.step(&mut tree, &format!("{}-57", name), &[], &[], &[], &r).unwrap();
        assert!(c.bonds.0.is_empty(), "returned in block 57");
        // these sources lie in epoch 4, which is still kept in epoch 7: the record is accepted but there is nothing to slash
        let after = c.step(&mut tree, &format!("{}-58", name), &[], &[], &ev[..1], &r).expect("valid by the membership rule");
        assert!(after.bonds.0.is_empty() && after.f.branch.excluded().contains(&m[0].address), "block 58: it only excludes");
    }
}

/// The span rule off in the simulator, for information (the deterministic tests above show it breaking).
#[test]
#[ignore]
fn sim_sweep_span_rule_off() {
    let mut bad = 0;
    for seed in 1..=300u64 {
        let mut s = sim::random_setup(seed);
        s.rules.checks = Checks { span: false, ..Checks::ALL };
        let r = sim::run(s);
        if !r.violations.is_empty() { bad += 1; println!("seed {}: {}", seed, sim::summary(&r)); }
    }
    println!("span rule off: {} of 300 runs with conflicting finals that break the claim", bad);
}

#[test]
fn sim_liveness_smoke() {
    // 6 honest, 1 Byzantine; a partition of 30 ticks at 150; after it heals finality must catch up
    let mut s = sim::Setup::base("liveness", 101);
    s.ticks = 600;
    s.partitions = vec![sim::Partition { start: 150, end: 180, side_a: vec![true, true, true, false, false, false] }];
    let r = sim::run(s);
    check_safe("liveness", &r);
    let at = |t: i64| r.finality_over_time.iter().find(|(x, _)| *x >= t).map(|(_, f)| *f).unwrap();
    let top = |t: i64| r.height_over_time.iter().find(|(x, _)| *x >= t).map(|(_, f)| *f).unwrap();
    println!("final at heal {}, top at heal {}, final at end {}, top at end {}", at(180), top(180), at(590), top(590));
    assert!(at(590) > top(180), "finality passes the height of the heal");
    assert!(at(590) + 3 * 10 >= top(590), "and keeps within 3 epochs of the tip");
}

#[test]
fn sim_permanent_loss_recovers_after_k_epochs() {
    // 7 honest, no Byzantine; 3 of them (more than 1/3) stop for good at tick 150
    let mut s = sim::Setup::base("permanent loss", 102);
    s.honest = 7;
    s.byz = 0;
    s.ticks = 1100;
    s.crash = vec![(0, 150), (1, 150), (2, 150)];
    let r = sim::run(s);
    check_safe("permanent loss", &r);
    let at = |t: i64| r.finality_over_time.iter().find(|(x, _)| *x >= t).map(|(_, f)| *f).unwrap();
    println!("final at 150: {}, at 400: {}, at end: {}, top {}", at(150), at(400), at(1090), r.top);
    assert!(r.recovery, "back through a RECOVERY finalization");
    assert!(at(1090) > at(150) + 3 * 10, "finality is back");
    assert!(r.final_any + 3 * 10 >= r.top);
    assert!(r.final_kilit + 3 * 10 >= r.top, "and the next finalizations are not RECOVERY: kilit again");
}

#[test]
fn sim_long_partition_conflict_is_detected() {
    // 6 honest, no Byzantine; a partition longer than K epochs: each half drops the other through inactivity (delta per epoch), recovers
    // through the recovery path, and finalizes on its own. Merged within W of their first finals the nodes see the conflict and halt. Merged
    // later they do not judge it any more: both halves keep their own chain, with a warning (the price of the limit W).
    let run = |end: i64| {
        let mut s = sim::Setup::base("long partition", 103);
        s.byz = 0;
        s.ticks = end + 300;
        s.p_block = 0.4;
        s.partitions = vec![sim::Partition { start: 50, end, side_a: vec![true, true, true, false, false, false] }];
        let r = sim::run(s);
        check_safe(&format!("partition until {end}"), &r);
        assert_eq!(r.by_recovery, r.conflicts, "every conflicting pair has a RECOVERY finalization after its fork");
        (r.recovery && r.conflicts > 0, r.detected)
    };
    let ends: Vec<(i64, bool, bool)> = (200..=700).step_by(25).map(|e| { let (c, d) = run(e); (e, c, d) }).collect();
    println!("partition end, conflicting finals, halted: {ends:?}");
    assert!(ends.iter().any(|(_, c, d)| *c && *d), "merged soon after both halves finalized: an honest node sees the conflict");
    assert!(matches!(ends.last(), Some((700, true, false))), "merged long after: conflicting finals, and nobody halts");
}

#[test]
fn sim_withholding_miner() {
    let mut s = sim::Setup::base("withholding miner", 104);
    s.withholder = 0.5;
    s.rules = sim::rules(20);
    s.ticks = 600;
    let r = sim::run(s);
    check_safe("withholding miner", &r);
    assert!(r.precondition && r.conflicts == 0);
    assert!(r.final_any + 3 * 20 >= r.top && r.final_kilit + 5 * 20 >= r.top, "the honest miners include the left-out votes later");
}

#[test]
fn sim_epoch_boundary_forks() {
    let mut s = sim::Setup::base("boundary forks", 105);
    s.byz = 2;
    s.boundary_forks = true;
    s.byz_activity = 0.8;
    s.ticks = 600;
    let r = sim::run(s);
    check_safe("boundary forks", &r);
    assert!(r.precondition && r.conflicts == 0 && r.final_kilit > 0);
}

#[test]
fn sim_change_at_delta_with_backlog() {
    // 8 honest wanted + 4 spare + 1 Byzantine: delta = max(1, 9/4) = 2. At tick 100 the state replaces 4 members at once.
    let mut s = sim::Setup::base("delta backlog", 106);
    s.honest = 8;
    s.spare = 4;
    s.ticks = 700;
    s.big_change = Some((100, 4));
    let (sim, r) = sim::run_sim(s);
    check_safe("delta backlog", &r);
    assert!(r.delta_ok, "no epoch set changed by more than delta joins or delta leaves");
    let top = sim.top_set();
    for i in 8..12 { assert!(top.contains(&sim.addr(i)), "spare {} joined in the end (backlog done)", i); }
    assert!(r.precondition && r.conflicts == 0 && r.final_kilit > 0);
}

// ---------------------------------------------------------------- a node restored with an old vote log

/// Honest nodes; node 0 votes on the smaller side of a partition, loses those votes, and starts again on the other side, synced to
/// a lagging peer. The lost votes are known to nobody it asks.
fn restored_setup(seed: u64, after: sim::After) -> sim::Setup {
    let mut g = sim::Rng::new(seed.wrapping_mul(6007));
    let mut s = sim::Setup::base("restored", seed);
    let side = 3 + g.below(2);
    (s.honest, s.byz) = (8 + g.below(2), 0);
    s.rules = sim::rules(10);
    (s.ticks, s.p_block, s.max_delay) = (700, 0.4, 1 + g.below(4) as i64);
    let start = g.range(60, 90);
    s.partitions = vec![sim::Partition { start, end: start + g.range(40, 70), side_a: (0..s.honest).map(|i| i < side).collect() }];
    let down = start + g.range(15, 30);
    s.restore = Some(sim::Restore { node: 0, backup: g.range(20, start), down, up: down + g.range(1, 10), peer: s.honest - 1, lag: g.range(0, 6), after });
    s
}

/// With the floor B + 2E no seed has a slashable pair. That the runs really have forgotten votes that matter is asserted too: many
/// have forgotten targets above the synced tip, and the same seeds break without a rule and with the synced tip as the floor.
#[test]
fn sim_restored_node_never_signs_a_slashable_pair() {
    let (mut forgot, mut above, mut voted, mut nothing, mut tip_only) = (0, 0, 0, 0, 0);
    for seed in 1..=40 {
        let r = sim::run(restored_setup(seed, sim::After::Floor));
        check_safe("restored", &r);
        let x = &r.restored;
        forgot += (x.forgotten > 0) as usize;                 // in a few runs every old vote is in the blocks it has
        assert!(x.forgotten_top <= x.floor, "seed {}: outside the bound (the documented rest): {:?}", seed, x);
        assert_eq!(r.slashable, 0, "seed {}: {:?}", seed, x);
        above += (x.forgotten_top > x.synced) as usize;
        voted += (x.votes > 0) as usize;
        if let Some(s) = x.first_source { assert!(s > x.floor); }
        nothing += (sim::run(restored_setup(seed, sim::After::Nothing)).restored.pairs > 0) as usize;
        tip_only += (sim::run(restored_setup(seed, sim::After::SyncedTip)).restored.pairs > 0) as usize;
    }
    println!("40 seeds: votes forgotten in {}, forgotten target above the synced tip in {}, voting again in {}; slashable pairs: no rule {}, synced tip as floor {}, B + 2E 0", forgot, above, voted, nothing, tip_only);
    assert!(forgot >= 35 && above >= 8 && voted >= 35 && nothing >= 8 && tip_only >= 1);
}

/// The deterministic cases, through `VoteLog` itself. m0 signed up to height `forgotten_to` on fork A, or on B further than the
/// peers have it now; it is restored with the log of c2 and syncs to height 4 of B, where m1..m3 justify every block.
/// Returns (floor, first source voted from, slashable pairs). `tip_rule`: the synced tip as the floor instead of B + 2E.
fn restored_world(forgotten_to: i64, same_chain: bool, e: i64, tip_rule: bool) -> (i64, i64, usize) {
    let m = group(10, 4);
    let a: Vec<&Account> = m.iter().collect();
    let all = set_of(&a);
    let r = v4(e);
    let (synced, n) = (4, 4 + 4 * e + forgotten_to);
    let mut w = World::new("s", &all);
    w.lenient = true;
    w.blocks("s", &["c1", "c2"], &all);
    w.vote("c2", &a, "s", "c1");
    for (p, to) in [("a", forgotten_to), ("b", n)] {
        let names: Vec<String> = (3..=to).map(|h| format!("{}{}", p, h)).collect();
        w.blocks("c2", &names.iter().map(|x| x.as_str()).collect::<Vec<_>>(), &all);
    }
    let choose = |w: &World, tip: &str| {
        let st = w.state(tip, &r);
        let (_, j) = honest_fork_choice(&w.tree, &[(w.cp(tip), &st)], &|c| c.height as f64, Some(&jj_core::finality::Ours { branch: &st, settled: None })).unwrap().unwrap();
        (w.cp(tip), j)
    };
    let sign = |w: &World, own: &[Link], tip: &str| { let (t, j) = choose(w, tip); honest_vote("0", own, &t, &j) };
    for h in 3..n { let (t, j) = choose(&w, &format!("b{}", h)); w.vote_fresh(&format!("b{}", h + 1), &a[1..], &Link::new("0", j, t)); }
    let mut own = vec![w.link("s", "c1")];
    own.push(sign(&w, &own, "c2").unwrap());
    let backup = own.clone();
    for h in 3..=forgotten_to { let l = sign(&w, &own, &format!("{}{}", if same_chain { "b" } else { "a" }, h)).unwrap(); own.push(l); }
    let forgotten = &own[backup.len()..];
    assert!(forgotten.iter().any(|l| l.target.height > synced), "the case must have forgotten votes above the synced tip");

    let dir = std::env::temp_dir().join(format!("jj-restored-{}-{}-{}-{}", std::process::id(), forgotten_to, same_chain, tip_rule));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(LOG_FILE), backup.iter().map(|l| vote_log_line(l) + "\n").collect::<String>()).unwrap();
    let mut log = VoteLog::open(Some(&dir), &a[0].address, "0", tip_rule).0;
    log.synced(synced, 0, e, false, 1);
    let floor = match log.guard() { Guard::Floor(_, f) => *f, _ => synced };
    let (mut first, mut pairs) = (0, 0);
    for h in synced..=n {
        let tip = format!("b{}", h);
        let (_, j) = choose(&w, &tip);
        if !log.may_vote_from(j.height) || j.height <= floor { continue; }
        if let Some(l) = sign(&w, log.votes(), &tip) {
            if first == 0 { first = l.source.height; }
            pairs += forgotten.iter().filter(|o| is_slashable(o, &l)).count();
            assert!(log.append(&[l]));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(first > 0, "the node must vote again");
    (floor, first, pairs)
}
#[test]
fn restored_node_with_forgotten_votes_on_the_same_chain_and_on_a_higher_fork() {
    let e = 4;
    for same_chain in [true, false] { for to in [6, 8, 12] {                 // 12 = synced tip 4 + 2E: the bound itself
        assert_eq!(restored_world(to, same_chain, e, false), (12, 13, 0), "same chain {}, forgotten up to {}", same_chain, to);
    } }
    // with the synced tip as the floor the fork case is slashable
    let (floor, first, pairs) = restored_world(8, false, e, true);
    assert!((floor, first) == (4, 5) && pairs > 0);
    // the documented rest: a fork more than 2E above everything seen
    assert!(restored_world(16, false, e, false).2 > 0, "beyond 2E nothing local protects");
}

/// `n` members, `quiet` of them in quarantine from height `at` on (floor at + 2E); everybody else votes on every block. Returns the
/// first height the quarantined ones vote at again, whether a final above `at` is RECOVERY, and the highest final at the end.
fn quarantine_liveness(n: u8, quiet: usize, e: i64, at: i64, end: i64) -> (Option<i64>, bool, i64) {
    let m = group(100, n);
    let a: Vec<&Account> = m.iter().collect();
    let all = set_of(&a);
    let r = v4(e);
    let mut w = World::new("0", &all);
    w.lenient = true;
    let mut back = None;
    for i in 1..=end {
        let (p, t) = ((i - 1).to_string(), i.to_string());
        w.block(&t, &p, &all);
        if i == 1 { continue; }
        let src = w.state(&p, &r).highest_justified();
        if src.height >= i - 1 { continue; }
        let free = i - 1 <= at || src.height > at + 2 * e;
        if i - 1 > at && free && back.is_none() { back = Some(i - 1); }
        let l = Link::new("0", src, w.cp(&p));
        w.vote_fresh(&t, if free { &a[..] } else { &a[quiet..] }, &l);
    }
    let st = w.state(&end.to_string(), &r);
    let recovery = st.marks().range(at + 1..).any(|(_, m)| m.recovery);
    (back, recovery, st.highest_final().height)
}
/// What a quarantine does to a small network (L = 2E, at least 3 members). Finality goes on if the others are more than 2/3, and comes
/// back (RECOVERY) if at least 3 members are left once the quiet ones are out for inactivity. Otherwise it stops for good: no
/// RECOVERY, and the quarantine waits for a justification that can never come.
#[test]
fn quarantine_on_small_networks() {
    let e = 8;
    for (n, quiet, stops, recovery) in [(3, 1, true, false), (4, 1, false, false), (4, 2, true, false), (5, 1, false, false), (5, 2, false, true), (6, 2, false, true), (7, 2, false, false)] {
        for at in [33, 36, 40, 44, 47] {
            let (back, rec, fin) = quarantine_liveness(n, quiet, e, at, 200);
            println!("{} members, {} quarantined at {}: votes again after {:?} blocks ({:.1} E), RECOVERY {}, final {}", n, quiet, at, back.map(|b| b - at), back.map_or(0.0, |b| (b - at) as f64 / e as f64), rec, fin);
            assert_eq!((back.is_none(), rec), (stops, recovery), "{} members, {} quarantined at {}", n, quiet, at);
            if stops { assert!(fin <= at, "finality stopped"); } else { assert!(fin > 180, "finality goes on"); }
        }
    }
}

// ---------------------------------------------------------------- comparing two versions of the rules
/// Prints one hash over everything that happened in the runs of the existing setups: every block with its finality events, every vote and
/// the report. Two versions of the rules that print the same line behaved the same.
#[test]
#[ignore]
fn sim_digest() {
    use sim::Scenario::*;
    let mut all = String::new();
    for seed in 1..=60u64 {
        for s in [sim::random_setup(seed), sim::bonded_setup(seed)] { let (x, r) = sim::run_sim(s); all = sha(&format!("{}{}{:?}", all, x.everything(), r)); }
    }
    println!("DIGEST random and bonded, 60 seeds each: {}", all);
    for sc in [DoubleVote, SilentMinority, ForkInStall, ForkInStallWithinW, LaterRecovery] { for seed in 1..=6u64 {
        let mut s = sim::Setup::base("digest", seed);
        s.conflict = Some(sc);
        (s.honest, s.byz, s.ticks) = (10, 3, 600);
        let (x, r) = sim::run_sim(s);
        all = sha(&format!("{}{}{:?}", all, x.everything(), r));
    } }
    println!("DIGEST with the conflict scenarios: {}", all);
}

/// Information only: the random setups with votes at every C-th block. This is NOT a validation of C > 1 (no attack here is made for it).
/// Epochs, partitions and run lengths grow with C, so that an epoch has at least 8 checkpoints.
#[test]
#[ignore]
fn sim_checkpoint_votes() {
    for every in [1i64, 2, 5, 10, 20] {
        let (mut pre, mut conflicts, mut recovered, mut lag) = (0, 0, 0, Vec::new());
        for seed in 1..=100u64 {
            let mut s = sim::random_setup(seed);
            let e = s.rules.epoch_blocks.max(8 * every) / every * every;
            let grow = |x: i64| x * e / s.rules.epoch_blocks;
            (s.ticks, s.max_partition) = (grow(s.ticks), grow(s.max_partition));
            s.rules = Rules { every, ..sim::rules(e) };
            let r = sim::run(s);
            check_safe(&format!("C {} seed {}", every, seed), &r);
            if r.precondition { pre += 1; }
            conflicts += r.conflicts;
            if r.recovery { recovered += 1; }
            lag.extend(r.finality_over_time.iter().zip(&r.height_over_time).skip(r.height_over_time.len() / 4).map(|((_, f), (_, h))| h - f));
        }
        lag.sort();
        println!("CHECKPOINTS C {:2}: precondition {}, conflicting pairs {} (all explained), runs with RECOVERY {}, blocks not yet final: median {}, 90% {}, worst {}",
            every, pre, conflicts, recovered, lag[lag.len() / 2], lag[lag.len() * 9 / 10], lag[lag.len() - 1]);
    }
}

// The halt rule (finality::judge_conflict, resolve_conflicts) on real Chain blocks at difficulty 1: what a node does when it has itself
// verified two branches with conflicting finals. Each branch is judged by its LOWEST final above the fork:
//
//   our first final   the other's first final   the node
//   normal            RECOVERY                  ignores the other branch, with a warning, and goes on
//   normal            normal                    halts (more than 1/3 of a member set signed conflicting votes)
//   RECOVERY          RECOVERY                  halts
//   RECOVERY          normal                    halts, an operator decides
//
// E = 8, L = 16, K = 3, stateDepth 7, finalityV2Height 3. Run: cargo test --release --test halt_rule
use jj_core::chain::{find_work, payouts_sorted, tx_fee, Chain, Config};
use jj_core::finality::{self as fin, BranchState, Checkpoint, ConflictCase, Link, MapTree, Vote};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

/// `add_block`; the first block at the start checkpoint's height is made the one the rules name (a real network knows it beforehand)
fn put(z: &mut Chain, b: &Value) -> Result<(), &'static str> {
    if let Some(s) = z.config.finality_v2_start.as_mut().filter(|s| s.1.starts_with("00000000") && b["yukseklik"] == s.0) { s.1 = b["hash"].as_str().unwrap().into(); }
    z.add_block(b, i64::MAX)
}
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn chain() -> Chain {
    let r = json!({ "probers": [acct(9).address], "stateDepth": 7, "strictBlockHeight": 3, "finalityV2Height": 3, "finalityV2Start": { "height": 2, "hash": "0".repeat(64) }, "params": [{ "height": 0, "values": { "finalityEpochBlocks": 8, "finalityInactivityBlocks": 16 } }] });
    let c = Config::from_rules(&r, 1);
    c.check_params().unwrap();
    Chain::new_(c)
}
/// One side: its chain, every block with the branch state after it, and the votes cast there.
struct Branch { z: Chain, blocks: Vec<Value>, states: Vec<BranchState>, log: Vec<Vote>, miner: u8 }
impl Branch {
    /// the common part: block 1 makes the members candidates, then `n` rounds with everyone voting
    fn common(m: &[Account], n: usize) -> Branch {
        let mut z = chain();
        let p = acct(9);
        let txs: Vec<Value> = m.iter().enumerate().map(|(i, a)| p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(a.address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(i))])).collect();
        let (root, who) = (z.root.clone(), acct(1).address);
        let fees: i64 = txs.iter().map(tx_fee).sum();
        let pay: Map<String, Value> = payouts_sorted(&z.states[&root], &z.config, 1, &who, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
        let mut b = json!({ "yukseklik": 1, "onceki": root, "kazan": who, "zorluk": 1, "txler": txs, "odeme": pay, "nonce": 0 });
        find_work(&mut b, None, 1, 0, u64::MAX).unwrap();
        put(&mut z, &b).unwrap();
        let mut s = Branch { z, blocks: vec![b], states: vec![], log: vec![], miner: 1 };
        s.rounds(n, m);
        s
    }
    /// the same chain again, to go on differently (other miner, so other blocks)
    fn fork(&self) -> Branch {
        let mut z = chain();
        for b in &self.blocks { put(&mut z, b).unwrap(); }
        Branch { z, blocks: self.blocks.clone(), states: self.states.clone(), log: self.log.clone(), miner: 2 }
    }
    /// `n` rounds: the voters vote for the fork choice as `honest_vote` allows by this side's log, then one block is mined
    fn rounds(&mut self, n: usize, voters: &[Account]) {
        for _ in 0..n {
            if let Some(x) = self.z.vote_choice() {
                let (tip, j) = x.unwrap();
                let t = Checkpoint::new(self.z.height_[&tip], &tip);
                for a in voters {
                    let own: Vec<Link> = self.log.iter().filter(|v| v.voter == a.address).map(|v| v.link.clone()).collect();
                    if let Some(link) = fin::honest_vote(&self.z.root, &own, &t, &j) {
                        let v = Vote { voter: a.address.clone(), sig: a.sign_(link.text().as_bytes()), link };
                        self.log.push(v.clone());
                        let _ = self.z.add_vote(v);
                    }
                }
            }
            let b = self.z.decode_(&acct(self.miner).address, 50, 0);
            put(&mut self.z, &b).unwrap();
            self.blocks.push(b);
            if let Some(f) = self.z.finality_v2_tip() { self.states.push(f.branch.clone()); }
        }
    }
    fn top(&self) -> &BranchState { self.states.last().unwrap() }
}
fn group(n: u8) -> Vec<Account> { (100..100 + n).map(acct).collect() }
/// two branches with the fork height
struct Pair { a: Branch, b: Branch, f: usize }
impl Pair {
    fn tree(&self) -> MapTree {
        let mut t = MapTree::new();
        t.add(&self.a.z.root, None, 0);
        for x in self.a.blocks.iter().chain(&self.b.blocks[self.f..]) { t.add(x["hash"].as_str().unwrap(), x["onceki"].as_str(), x["yukseklik"].as_i64().unwrap()); }
        t
    }
    /// The case from a's side and from b's side, after checking that EVERY pair of later tips gives the same one, with the same first
    /// finals and deciding blocks.
    fn cases(&self) -> (ConflictCase, ConflictCase) {
        let (t, f) = (self.tree(), self.f as i64);
        let later = |x: &Branch| -> Vec<BranchState> { x.states.iter().filter(|s| s.first_final_above(f).is_some()).cloned().collect() };
        let mut seen = None;
        for x in later(&self.a) { for y in later(&self.b) {
            let (p, q) = (fin::judge_conflict(&t, &x, &y).unwrap(), fin::judge_conflict(&t, &y, &x).unwrap());
            assert!(p.fork == f && (&p.ours, &p.theirs) == (&q.theirs, &q.ours));
            let key = (p.case, q.case, p.ours.decided, p.theirs.decided, p.ours.first_final, p.theirs.first_final);
            assert_eq!(seen.get_or_insert(key.clone()), &key, "the verdict depends on when it is asked");
        } }
        let s = seen.expect("both branches have a final above the fork");
        (s.0, s.1)
    }
    /// a node on a's chain that receives b's blocks at the pace of its own chain: the node, and what it said to each block of b
    fn live(&self) -> (Chain, Vec<Result<(), &'static str>>) {
        let mut z = chain();
        for x in &self.a.blocks[..self.f] { put(&mut z, x).unwrap(); }
        let mut said = Vec::new();
        for (x, y) in self.a.blocks[self.f..].iter().zip(&self.b.blocks[self.f..]) {
            put(&mut z, x).unwrap();
            said.push(put(&mut z, y));
        }
        (z, said)
    }
    fn culprits(&self) -> usize { fin::evidence_per_voter(self.a.log.iter().chain(&self.b.log)).len() }
}
fn pair(m: &[Account]) -> Pair { let a = Branch::common(m, 10); Pair { b: a.fork(), f: a.blocks.len(), a } }
fn halt_case(z: &Chain) -> Option<ConflictCase> { match z.vote_choice() { Some(Err(c)) => Some(c.case), _ => None } }

/// 3 of 12 members vote only on a branch of their own, with no slashable pair. Inactivity makes them a supermajority there, through RECOVERY.
fn silent_minority() -> Pair {
    let m = group(12);
    let mut p = pair(&m);
    p.a.rounds(110, &m[3..]);
    p.b.rounds(110, &m[..3]);
    p
}
#[test]
fn only_the_other_branch_is_recovery_it_is_ignored_and_finality_goes_on() {
    let p = silent_minority();
    assert_eq!(p.cases(), (ConflictCase::OnlyTheirs, ConflictCase::OnlyOurs));
    assert_eq!(p.culprits(), 0);
    let (mut z, said) = p.live();
    let own_tip = p.a.blocks.last().unwrap()["hash"].as_str().unwrap();
    assert!(matches!(z.vote_choice(), Some(Ok((t, _))) if t == own_tip) && z.tip == own_tip, "our chain is kept, and voted for");
    assert_eq!(z.finality_v2_tip().unwrap().branch.highest_final(), p.a.top().highest_final());
    // ignored at the block that decided the first final; no later block on it is validated
    let t = p.tree();
    let d = fin::judge_conflict(&t, p.a.top(), p.b.top()).unwrap().theirs.decided;
    let k = (d.height - p.f as i64) as usize;
    assert!(said[..k].iter().all(|x| x.is_ok()) && said[k] == Err("ignored-branch"));
    assert!(said.len() > k + 5 && said[k + 1..].iter().all(|x| *x == Err("unknown-parent")), "the refused block was not stored");
    assert_eq!(z.ignored, [d.hash.clone()]);
    assert!(z.is_ignored(&d.hash) && !z.is_ignored(own_tip));
    // reported once, with both branches' work in the text
    let l = z.take_ignored();
    assert_eq!((l.len(), z.take_ignored().len()), (1, 0));
    let text = z.conflict_text(&l[0]);
    assert!(text.contains("only the other branch went through RECOVERY") && text.matches("total work").count() == 2, "{text}");
    assert!(z.conflict_evidence(&l[0]).is_empty());
    // the pools and the next block work as before
    let b = z.decode_(&acct(1).address, 50, 0);
    assert_eq!(put(&mut z, &b), Ok(()));
    assert_eq!(b["onceki"], own_tip);
}
#[test]
fn a_branch_that_decides_its_first_final_again_is_ignored_again() {
    // a sibling of the deciding block is another branch with its own first final: validated once, ignored, remembered as a second entry
    let m = group(12);
    let mut p = silent_minority();
    let d = fin::judge_conflict(&p.tree(), p.a.top(), p.b.top()).unwrap().theirs.decided.height as usize;
    let parent = p.b.blocks[d - 2]["hash"].as_str().unwrap().to_string();
    let mut z = chain();
    for x in &p.a.blocks[..p.f] { put(&mut z, x).unwrap(); }
    for (x, y) in p.a.blocks[p.f..d].iter().zip(&p.b.blocks[p.f..d]) { put(&mut z, x).unwrap(); put(&mut z, y).unwrap(); }
    let mut again = chain();
    for x in &p.b.blocks[..d - 1] { put(&mut again, x).unwrap(); }
    assert_eq!(again.tip, parent);
    p.b.z = again;
    p.b.miner = 3;
    p.b.log.retain(|v| v.link.target.height < d as i64 - 1);
    p.b.rounds(1, &m[..3]);
    let sibling = p.b.blocks.last().unwrap();
    assert_eq!(put(&mut z, sibling), Ok(()));
    assert!(z.ignored.len() == 2 && z.is_ignored(sibling["hash"].as_str().unwrap()) && halt_case(&z).is_none());
}
#[test]
fn neither_is_recovery_both_sides_halt_with_evidence_against_more_than_a_third() {
    let m = group(6);
    let mut p = pair(&m);
    p.a.rounds(6, &m[..5]);          // m1..m4 vote on both sides
    p.b.rounds(6, &m[1..]);
    assert_eq!(p.cases(), (ConflictCase::Neither, ConflictCase::Neither));
    let q = Pair { a: p.b.fork(), b: p.a.fork(), f: p.f };
    for p in [&p, &q] {
        let (mut z, said) = p.live();
        assert!(said.iter().all(|x| x.is_ok()) && z.ignored.is_empty());
        let c = match z.vote_choice() { Some(Err(c)) => c, _ => panic!("no halt") };
        assert_eq!(c.case, ConflictCase::Neither);
        let ev = z.conflict_evidence(&c);
        let who: BTreeSet<&str> = ev.iter().map(|e| e.voter()).collect();
        assert!(who.len() == ev.len() && who.len() * 3 > m.len() && m[1..5].iter().all(|a| who.contains(a.address.as_str())), "{}", who.len());
        for e in ev { assert!(fin::check_evidence(&e).is_ok() && z.add_evidence(e).is_ok()); }
    }
}
#[test]
fn a_recovery_final_added_later_does_not_change_the_verdict() {
    // as above; then the same members leave b without votes for more than E blocks and go on: b has a RECOVERY final above its normal ones
    let m = group(6);
    let mut p = pair(&m);
    p.a.rounds(30, &m[..5]);
    p.b.rounds(6, &m[1..]);
    p.b.rounds(12, &[]);
    p.b.rounds(6, &m[1..]);
    assert!(p.b.top().recovery_after(p.f as i64) && !p.a.top().recovery_after(p.f as i64));
    assert_eq!(p.cases(), (ConflictCase::Neither, ConflictCase::Neither));
    assert_eq!(halt_case(&p.live().0), Some(ConflictCase::Neither));
    assert!(p.culprits() * 3 > m.len());
}
#[test]
fn a_public_recovery_does_not_change_the_verdict_on_an_older_fork() {
    let m = group(12);
    let mut p = pair(&m);
    p.b.rounds(110, &m[..3]);
    p.a.rounds(40, &m[3..]);
    p.a.rounds(12, &[]);
    p.a.rounds(6, &m[3..]);
    assert!(p.a.top().recovery_after(p.f as i64));
    assert_eq!(p.cases(), (ConflictCase::OnlyTheirs, ConflictCase::OnlyOurs));
}
#[test]
fn both_are_recovery_both_sides_halt() {
    // a partition of 6 into 3 and 3, far longer than E
    let m = group(6);
    let mut p = pair(&m);
    p.a.rounds(110, &m[..3]);
    p.b.rounds(110, &m[3..]);
    assert_eq!(p.cases(), (ConflictCase::Both, ConflictCase::Both));
    assert_eq!(p.culprits(), 0);
    assert_eq!(halt_case(&p.live().0), Some(ConflictCase::Both));
}
#[test]
fn a_fork_inside_a_public_stall_halts() {
    // documented residual: the public chain's first final above the fork is RECOVERY too
    let m = group(12);
    let mut a = Branch::common(&m, 10);
    a.rounds(3, &[]);
    let mut p = Pair { b: a.fork(), f: a.blocks.len(), a };
    p.a.rounds(10, &[]);
    p.a.rounds(97, &m[3..]);
    p.b.rounds(107, &m[..3]);
    assert_eq!(p.cases(), (ConflictCase::Both, ConflictCase::Both));
    assert_eq!(p.culprits(), 0);
    assert_eq!(halt_case(&p.live().0), Some(ConflictCase::Both));
}
#[test]
fn only_ours_is_recovery_halts_until_the_operator_decides() {
    // a node on the minority branch that learns the public chain
    let p = silent_minority();
    // it keeps every state here (stateDepth far above E, which check_params refuses): a running node cannot load the public chain this late
    let node = |checkpoint: Option<String>| {
        let mut z = chain();
        z.config.state_depth = Some(100_000);
        z.checkpoint = checkpoint;
        for x in p.b.blocks.iter().chain(&p.a.blocks[p.f..]) { put(&mut z, x).unwrap(); }
        z
    };
    let z = node(None);
    assert_eq!(halt_case(&z), Some(ConflictCase::OnlyOurs));
    assert!(z.ignored.is_empty() && z.tip == p.b.blocks.last().unwrap()["hash"].as_str().unwrap());
    // --finality-checkpoint <a block of the public chain>: that chain is followed, nothing halts
    let z = node(p.a.blocks[p.f]["hash"].as_str().map(String::from));
    assert_eq!(z.tip, p.a.blocks.last().unwrap()["hash"].as_str().unwrap());
    assert!(halt_case(&z).is_none() && z.ignored.is_empty());
}

#[test]
fn two_leaves_in_conflict_while_our_tip_is_below_their_fork() {
    // the node's own tip has no final above the fork: the side its tip lies on counts as ours; on neither side, the one branch that went
    // through RECOVERY is ignored
    let p = silent_minority();
    let t = p.tree();
    let cp = |s: &BranchState| s.tip.clone();
    let leaves = [(cp(p.b.top()), p.b.top()), (cp(p.a.top()), p.a.top())];
    let at = |x: &Branch, h: usize| x.states.iter().find(|s| s.tip.height == h as i64).unwrap().clone();
    for (name, ours, want) in [("at the fork", Some(at(&p.a, p.f)), Ok(0)), ("no own branch", None, Ok(0)), ("on the public side", Some(at(&p.a, p.f + 1)), Ok(0)), ("on the other side", Some(at(&p.b, p.f + 1)), Err(ConflictCase::OnlyOurs))] {
        let got = fin::resolve_conflicts(&t, &leaves, ours.as_ref()).map(|l| { assert_eq!(l.len(), 1); l[0].0 }).map_err(|c| c.case);
        assert_eq!(got, want, "{name}");
        // the ignored leaf is never the choice, whatever its work
        let work = |c: &Checkpoint| if c.hash == leaves[0].0.hash { 1e9 } else { 1.0 };
        if want.is_ok() { assert_eq!(fin::honest_fork_choice(&t, &leaves, &work, ours.as_ref()).unwrap().unwrap().0, 1, "{name}"); }
        // only the ignored branch can be chosen: no choice at all
        if want.is_ok() { assert!(fin::honest_fork_choice_among(&t, &leaves, &work, &|i| i == 0, ours.as_ref()).unwrap().is_none()); }
    }
}

#[test]
fn evidence_per_voter_finds_the_same_voters_as_the_full_search() {
    // small random vote sets: unsigned, only the links matter
    let mut x = 7u64;
    let mut next = |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
    let mut hits = 0;
    for _ in 0..3000 {
        let l: Vec<Vote> = (0..6).map(|_| {
            let s = next(8) as i64;
            let t = s + 1 + next(6) as i64;
            let h = |h: i64, k: u64| Checkpoint::new(h, &format!("{:064x}", h as u64 * 2 + k));
            let root = if next(5) == 0 { "0".repeat(64) } else { "0".into() };
            Vote { link: Link::new(&root, h(s, 0), h(t, next(2))), voter: format!("v{}", next(3)), sig: String::new() }
        }).collect();
        let all: BTreeSet<String> = fin::find_evidence(&l).iter().map(|e| e.voter().to_string()).collect();
        let one = fin::evidence_per_voter(&l);
        assert!(one.iter().all(|e| fin::is_slashable(&e.first.link, &e.second.link)));
        assert_eq!(one.len(), all.len());
        assert_eq!(one.iter().map(|e| e.voter().to_string()).collect::<BTreeSet<_>>(), all, "{l:?}");
        hits += all.len();
    }
    assert!(hits > 500);
}

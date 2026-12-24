// Bonded finality membership (rules key bondHeight; PROTOCOL.md "Bonded membership") on real Chain blocks: the node's own path for votes,
// evidence and txs (add_vote, add_evidence, add_tx, candidate, add_block), proof of work at difficulty 1.
// E = 8, L = 16, K = 3, stateDepth 7, finalityV2Height 8 (start checkpoint: block 2), bondHeight 9, bondUnbondBlocks 32 (4E), grace 1 to 3 epochs, bond 1 JJ.
// So the first snapshot that can end the grace is block 24 (the first one at or after 9 + 8), and the hard end is block 40 (9 + 24 -> 40).
//
// After EVERY block `Net::block` checks: supply = balances + name deposits + bonds; supply = minted - burned; and, once the grace is
// over, every member of the set counted at the height has a bond, and no bond returns within W = 2E after its identity was last a member.
//
// Run: cargo test --release --test bond_rules
use jj_core::bond::Bond;
use jj_core::chain::{apply_tx, find_work, reward, Chain, Config, State, MIN_FEE, UNIT};
use jj_core::finality::{self as fin, Checkpoint, Evidence, Link, Lock, Vote};
use jj_core::wallet::{account_from_seed, bond_tx, transfer_tx_, unbond_tx, Account};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const E: i64 = 8;
const BOND: i64 = UNIT;
/// `add_block`; the first block at the start checkpoint's height is made the one the rules name (a real network knows it beforehand)
fn put(z: &mut Chain, b: &Value) -> Result<(), &'static str> {
    if let Some(s) = z.config.finality_v2_start.as_mut().filter(|s| s.1.starts_with("00000000") && b["yukseklik"] == s.0) { s.1 = b["hash"].as_str().unwrap().into(); }
    z.add_block(b, i64::MAX)
}
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn rules(extra: Value, params: Value) -> Value {
    let mut p = json!({ "finalityEpochBlocks": E, "finalityInactivityBlocks": 16, "bondAmount": BOND, "bondUnbondBlocks": 32, "bondGraceEpochs": 1, "bondGraceMax": 3 });
    for (k, v) in params.as_object().unwrap() { p[k] = v.clone(); }
    let mut r = json!({ "probers": [acct(9).address], "stateDepth": 7, "strictBlockHeight": 8, "finalityV2Height": 8, "finalityV2Start": { "height": 2, "hash": "0".repeat(64) }, "bondHeight": 9, "params": [{ "height": 0, "values": p }] });
    for (k, v) in extra.as_object().unwrap() { r[k] = v.clone(); }
    r
}
fn sha_of(s: &str) -> String { jj_core::chain::sha(s) }

struct Net {
    z: Chain,
    /// identities that run a node: they vote whenever the chain lets them
    voters: Vec<Account>,
    own: BTreeMap<String, Vec<Link>>,
    miner: Account,
    minted: i64,
    burned: i64,
    /// the last height at which an identity was in the set counted there
    last_member: BTreeMap<String, i64>,
}
impl Net {
    /// blocks 1 and 2: every voter gets a good probe (score 0.73) and 5 JJ is sent to each of them in block 3
    fn new(r: &Value, voters: std::ops::Range<u8>) -> Net {
        let c = Config::from_rules(r, 1);
        assert_eq!(c.check_params(), Ok(()));
        let mut n = Net { z: Chain::new_(c), voters: voters.map(acct).collect(), own: BTreeMap::new(), miner: acct(1), minted: 0, burned: 0, last_member: BTreeMap::new() };
        for i in 0..n.voters.len() { let a = n.voters[i].address.clone(); n.probe(&a, true); }
        for _ in 0..8 { n.block(); }                                     // 1..8: the miner collects rewards
        for i in 0..n.voters.len() { let a = n.voters[i].address.clone(); n.pay(&a, 2 * UNIT); }
        n.block();                                                        // 9 = bondHeight
        n
    }
    fn height(&self) -> i64 { self.z.height_at(&self.z.tip) }
    fn seq(&self, a: &str) -> i64 { self.z.state().seq.get(a).copied().unwrap_or(0) + self.z.pending.iter().filter(|t| t["gon"] == a).count() as i64 }
    fn balance(&self, a: &str) -> i64 { self.z.state().balance.get(a).copied().unwrap_or(0) }
    fn bond_of(&self, a: &str) -> Option<Bond> { self.z.state().bonds.get(a).cloned() }
    fn send(&mut self, t: &Value) { assert_eq!(self.z.add_tx(t), None, "{}", t); }
    fn probe(&mut self, node: &str, ok: bool) {
        let p = acct(9);
        let t = p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(node)), ("is", json!("mesaj")), ("basari", json!(ok)), ("sira", json!(self.seq(&p.address)))]);
        self.send(&t);
    }
    fn pay(&mut self, to: &str, amount: i64) { let t = transfer_tx_(&self.miner, to, amount, MIN_FEE, self.seq(&self.miner.address), None); self.send(&t); }
    fn bond(&mut self, a: &Account) { let t = bond_tx(a, MIN_FEE, self.seq(&a.address), None); self.send(&t); }
    fn unbond(&mut self, a: &Account) { let t = unbond_tx(a, MIN_FEE, self.seq(&a.address), None); self.send(&t); }
    /// what the chain says to a tx that must be refused (nothing is queued)
    fn refused(&mut self, t: &Value) -> &'static str { self.z.add_tx(t).expect("must be refused") }
    fn fin(&self) -> &fin::ChainFinality { self.z.finality_v2_tip().unwrap() }
    fn rules(&self) -> fin::Rules { fin::Rules::at(&self.z.config, self.height()) }
    fn tip(&self) -> Checkpoint { Checkpoint::new(self.height(), &self.z.tip) }
    /// the set counted at the tip's height
    fn set(&self) -> fin::MemberSet { self.fin().epoch_set_for(&self.z, &self.tip(), &self.rules()) }
    /// the next block: everyone votes for the tip, the miner includes the queue and the pools; then the invariants
    fn block(&mut self) {
        if self.z.finality_v2_tip().is_some() {
            let (tip, source) = self.z.vote_choice().unwrap().unwrap();
            let tip = Checkpoint::new(self.z.height_at(&tip), &tip);
            for i in 0..self.voters.len() {
                let a = &self.voters[i];
                if !self.z.v2_may_vote(&a.address) { continue; }
                let own = self.own.entry(a.address.clone()).or_default();
                if let Some(link) = fin::honest_vote(&self.z.root, own, &tip, &source) {
                    own.push(link.clone());
                    let v = Vote { voter: a.address.clone(), sig: a.sign_(link.text().as_bytes()), link };
                    if self.z.v2_may_vote(&v.voter) && self.z.config.v2_on(self.z.height_at(&self.z.tip) + 1) { let _ = self.z.add_vote(v); }
                }
            }
        }
        let before = self.z.state().bonds.clone();
        let (mut b, work) = self.z.candidate(&self.miner.address, 200, 0);
        find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        put(&mut self.z, &b).expect("the honest block is valid");
        assert_eq!(self.z.tip, b["hash"].as_str().unwrap());
        self.minted += reward(self.height()) as i64;
        self.check(&before);
    }
    fn check(&mut self, before: &jj_core::bond::Bonds) {
        let h = self.height();
        let d = self.z.state();
        let (cash, deposits, bonds): (i64, i64, i64) = (d.balance.values().sum(), d.commits.values().map(|c| c.deposit).sum(), d.bonds.total());
        assert_eq!(d.supply, cash + deposits + bonds, "height {}: supply = balances + name deposits + bonds", h);
        assert!(d.balance.values().all(|x| *x >= 0) && d.bonds.0.values().all(|b| b.amount >= 0));
        assert_eq!(d.supply, self.minted - self.burned, "height {}: supply = minted - burned", h);
        if self.z.finality_v2_tip().is_none() { return; }
        let set = self.set();
        let required = self.fin().sets.bonded_from.map_or(false, |s| self.rules().epoch(h) > self.rules().epoch(s));
        for a in &set.0 {
            if required { assert!(d.bonds.holds(a), "height {}: {} is counted without a bond", h, &a[80..]); }
            self.last_member.insert(a.clone(), h);
        }
        for a in before.0.keys().filter(|a| !d.bonds.holds(a)) {
            if required { if let Some(l) = self.last_member.get(a) { assert!(h - l >= 2 * E, "the bond of {} is back at {}, a member at {}", &a[80..], h, l); } }
        }
    }
    fn to(&mut self, height: i64) { while self.height() < height { self.block(); } }
    /// 4 members, all bonded in block 10, the grace over at snapshot 24
    fn bonded(params: Value) -> Net {
        let mut n = Net::new(&rules(json!({}), params), 100..104);
        for k in 100..104 { n.bond(&acct(k)); }
        n.to(26);
        assert_eq!(n.fin().sets.bonded_from, Some(24));
        n
    }
}
/// a double vote for blocks that exist nowhere
fn double_vote(a: &Account) -> Evidence {
    let v = |t: &str| { let l = Link::new("0", Checkpoint::new(5, &sha_of("far")), Checkpoint::new(7, &sha_of(t))); Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l } };
    Evidence { first: v("one"), second: v("two") }
}

#[test]
fn bond_unbond_and_the_return() {
    let mut n = Net::new(&rules(json!({}), json!({})), 100..104);
    let a = acct(100);
    n.block();
    let (b0, s0) = (n.balance(&a.address), n.z.state().supply);
    let t = bond_tx(&a, MIN_FEE, 0, None);
    assert_eq!(n.refused(&bond_tx(&a, MIN_FEE - 1, 0, None)), "fee");
    assert_eq!(n.refused(&unbond_tx(&a, MIN_FEE, 0, None)), "no-bond");
    assert_eq!(n.refused(&bond_tx(&acct(60), MIN_FEE, 0, None)), "balance");
    assert_eq!(n.refused(&a.signed(vec![("tur", json!("uye-ol")), ("gon", json!(a.address)), ("sira", json!(0)), ("ucret", json!(1.5))])), "format", "the queue takes plain integers only");
    n.send(&t);
    let share = |n: &Net, from: i64| n.balance(&a.address) - from;       // node shares also arrive: compare with an equal member
    let peer = acct(101).address;
    let p0 = n.balance(&peer);
    n.block();                                                            // 11
    let at = n.height();
    assert_eq!(share(&n, b0) - (n.balance(&peer) - p0), -(BOND + MIN_FEE), "exactly bondAmount and the fee");
    assert_eq!(n.z.state().supply, s0 + reward(at) as i64, "locking does not change the supply");
    assert_eq!(n.bond_of(&a.address), Some(Bond { amount: BOND, since: at, until: None }));
    assert_eq!(n.refused(&bond_tx(&a, MIN_FEE, 1, None)), "bond-exists");
    n.unbond(&a);
    n.block();                                                            // 12
    assert_eq!(n.bond_of(&a.address).unwrap().until, Some(at + 1 + 32));
    assert_eq!(n.refused(&unbond_tx(&a, MIN_FEE, 2, None)), "bond-unbonding");
    assert_eq!(n.refused(&bond_tx(&a, MIN_FEE, 2, None)), "bond-exists", "not while unbonding either");
    n.to(at + 32);
    let (b1, p1) = (n.balance(&a.address), n.balance(&peer));
    assert!(n.bond_of(&a.address).is_some());
    // the last block of the unbonding: an empty block is enough
    n.block();
    assert_eq!(n.bond_of(&a.address), None);
    let (da, dp) = (n.balance(&a.address) - b1, n.balance(&peer) - p1);
    assert!(da >= BOND && da - BOND <= dp, "the whole bond is back");
    // another branch from the parent has its own bonds: there the bond is still held before the return block
    let prev = n.z.blocks[&n.z.tip].prev.text();
    assert!(n.z.states[&prev].bonds.holds(&a.address) && !n.z.state().bonds.holds(&a.address));
    n.bond(&a);
    n.block();
    assert!(n.bond_of(&a.address).unwrap().until.is_none(), "an identity that left without an offence may bond again");
}

#[test]
fn a_bond_needs_exactly_the_amount_and_the_fee() {
    let c = Config::from_rules(&rules(json!({}), json!({})), 1);
    let a = acct(100);
    for (have, want) in [(BOND + MIN_FEE - 1, Some("balance")), (BOND + MIN_FEE, None), (BOND + MIN_FEE + 1, None)] {
        let mut d = State::empty();
        d.height = 10;
        d.balance.insert(a.address.clone(), have);
        d.supply = have;
        assert_eq!(apply_tx(&mut d, &bond_tx(&a, MIN_FEE, 0, None), &c), want, "balance {}", have);
        let left = if want.is_none() { have - BOND - MIN_FEE } else { have };
        assert_eq!((d.balance[&a.address], d.bonds.holds(&a.address)), (left, want.is_none()), "balance {}", have);
    }
}

#[test]
fn a_block_with_a_second_unbond_names_the_error() {
    let mut n = Net::new(&rules(json!({}), json!({})), 100..104);
    let a = acct(100);
    n.bond(&a);
    n.block();
    n.unbond(&a);
    n.block();
    let (mut b, work) = n.z.candidate(&n.miner.address, 10, 0);
    b["txler"] = json!([unbond_tx(&a, MIN_FEE, 2, None)]);
    find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
    assert_eq!(n.z.add_block(&b, i64::MAX), Err("tx-bond-unbonding"));
}

#[test]
fn strict_fields_and_fees_to_the_miner() {
    let mut n = Net::new(&rules(json!({ "feeHeight": 1 }), json!({})), 100..104);
    let a = acct(100);
    let extra = a.signed(vec![("tur", json!("uye-ol")), ("gon", json!(a.address)), ("miktar", json!(5)), ("sira", json!(0)), ("ucret", json!(MIN_FEE))]);
    assert_eq!(n.refused(&extra), "format", "the amount is the rule's, never the sender's");
    n.bond(&a);
    n.block();
    let b = &n.z.block(&n.z.tip).unwrap();
    assert_eq!(b["odeme"].as_object().unwrap().values().map(|v| v.as_i64().unwrap()).sum::<i64>(), reward(10) as i64 + MIN_FEE);
}

#[test]
fn a_slash_burns_rewards_and_excludes() {
    let mut n = Net::bonded(json!({}));
    let a = acct(100);
    assert!(n.set().contains(&a.address));
    let (s0, m0) = (n.z.state().supply, n.balance(&n.miner.address));
    n.z.add_evidence(double_vote(&a)).expect("a member");
    // a second pair against the same identity: only one is taken
    let l = |t: &str| Link::new("0", Checkpoint::new(1, &sha_of("x")), Checkpoint::new(9, &sha_of(t)));
    let v = |l: Link| Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l };
    let other = Evidence { first: v(l("p")), second: v(l("q")) };
    n.z.add_evidence(other.clone()).expect("both wait in the pool");
    let (cut, rew) = (BOND / 2, BOND / 2 / 20);                         // 50%, 5% of it
    n.burned += cut - rew;
    n.block();
    let at = n.height();
    let b = &n.z.block(&n.z.tip).unwrap();
    assert_eq!(b["oylar"].as_array().unwrap().iter().filter(|r| r["tur"] == "kanit").count(), 1);
    assert_eq!(n.z.state().supply, s0 + reward(at) as i64 - (cut - rew), "the rest of the cut is burned");
    let paid = b["odeme"][&n.miner.address].as_i64().unwrap();
    assert_eq!(n.balance(&n.miner.address) - m0, paid + rew, "the reward is on top of odeme");
    assert_eq!(n.bond_of(&a.address).unwrap(), Bond { amount: BOND - cut, since: 10, until: Some(at + 32) }, "the rest unbonds from the slash on");
    assert_eq!(n.z.add_evidence(other), Err("kanit-repeat"));
    assert_eq!(n.refused(&unbond_tx(&a, MIN_FEE, 1, None)), "bond-unbonding");
    n.to(40);
    assert!(!n.set().contains(&a.address), "out of the set of the next snapshot (32), counted from block 40 on");
    n.to(at + 32);
    assert_eq!(n.bond_of(&a.address), None, "the rest is back");
    assert_eq!(n.refused(&bond_tx(&a, MIN_FEE, 1, None)), "bond-excluded");
    n.to(at + 60);
    assert!(!n.set().contains(&a.address) && !n.z.v2_may_vote(&a.address));
    assert!(n.fin().branch.highest_final().height > at + 50, "the other three go on");
}

#[test]
fn evidence_while_unbonding_at_the_return_and_after_it() {
    // the member leaves right after snapshot 32: it stays a member up to 47, the bond returns in block 65
    for (when, slashed) in [(50, true), (65, true), (66, false)] {
        let mut n = Net::bonded(json!({}));
        let a = acct(100);
        n.to(32);
        n.unbond(&a);
        n.block();
        n.to(40);
        // the vote sources of this pair are on the chain, in epoch 5, the last epoch with the identity in its set
        let src = n.tip();
        let v = |t: &str| { let l = Link::new("0", src.clone(), Checkpoint::new(44, &sha_of(t))); Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l } };
        let known = Evidence { first: v("one"), second: v("two") };
        n.to(47);
        assert!(n.set().contains(&a.address), "right after a snapshot: still a member in the whole next epoch");
        n.block();
        assert!(!n.set().contains(&a.address));
        n.to(when - 1);
        assert_eq!(n.bond_of(&a.address), if when <= 65 { Some(Bond { amount: BOND, since: 10, until: Some(65) }) } else { None });
        let unknown = double_vote(&a);                                     // both sources on no branch we know
        if slashed {
            n.z.add_evidence(unknown).expect("no membership needed while there is a bond");
            n.burned += BOND / 2 - BOND / 40;
            let s = n.z.state().supply;
            n.block();
            assert_eq!(n.z.state().supply, s + reward(when) as i64 - (BOND / 2 - BOND / 40));
            if when < 65 { assert_eq!(n.bond_of(&a.address).unwrap(), Bond { amount: BOND / 2, since: 10, until: Some(65) }, "an unbonding bond keeps its end"); }
            n.to(65);
            assert_eq!(n.bond_of(&a.address), None);
        } else {
            // one block too late, by design: W = 2E blocks have passed since the last height of membership (47)
            assert_eq!(n.z.add_evidence(unknown), Err("kanit-member"));
            n.z.add_evidence(known).expect("the membership rule still takes it");
            n.block();
            assert!(n.fin().branch.excluded().contains(&a.address), "it only excludes: the supply check ran with nothing burned");
        }
        assert_eq!(n.refused(&bond_tx(&a, MIN_FEE, 2, None)), "bond-excluded");
    }
}

#[test]
fn entry_needs_the_bond_and_the_score() {
    let mut n = Net::bonded(json!({}));
    let (bond_only, score_only, both) = (acct(110), acct(111), acct(112));
    for a in [&bond_only, &score_only, &both] { let x = a.address.clone(); n.pay(&x, 2 * UNIT); }
    for a in [&score_only, &both] { let x = a.address.clone(); n.probe(&x, true); }
    n.block();
    n.bond(&bond_only);
    n.bond(&both);
    n.voters.extend([acct(110), acct(111), acct(112)]);
    n.block();
    assert!(n.z.v2_may_vote(&both.address) && !n.z.v2_may_vote(&bond_only.address) && !n.z.v2_may_vote(&score_only.address));
    n.to(64);
    let s = n.set();
    assert!(s.contains(&both.address) && !s.contains(&bond_only.address) && !s.contains(&score_only.address) && s.len() == 5);
    // a bonded member that loses its score leaves as before and keeps its bond
    for _ in 0..4 { n.probe(&both.address, false); }
    n.to(81);
    assert!(!n.set().contains(&both.address) && n.bond_of(&both.address).unwrap().until.is_none());
}

#[test]
fn after_a_mass_exit_nobody_counts_without_a_bond() {
    // 8 members, delta = 2. All send uye-cik right after snapshot 32. With delta-limited leaves the last ones would still be members when
    // the bonds return (block 65); here the set is empty from epoch 6 on. `Net::check` holds the invariant at every block.
    let mut n = Net::new(&rules(json!({}), json!({})), 100..108);
    for k in 100..108 { n.bond(&acct(k)); }
    n.to(32);
    assert!(n.set().len() == 8 && n.fin().branch.highest_final().height >= 30);
    for k in 100..108 { n.unbond(&acct(k)); }
    n.block();
    n.to(47);
    assert_eq!(n.set().len(), 8, "S(5) was fixed at snapshot 32");
    n.block();
    assert_eq!(n.set().len(), 0);
    let stopped = n.fin().branch.highest_final().height;
    n.to(80);
    assert!(n.fin().branch.highest_final().height <= stopped + 1 && n.z.state().bonds.0.is_empty(), "finality stops, the bonds are back");
    // they come back with new bonds: finality returns through a RECOVERY finalization
    for k in 100..104 { n.bond(&acct(k)); }
    n.to(150);
    let f = &n.fin().branch;
    assert!(f.recovery_after(80) && f.highest_final().height > 140 && f.lock(f.highest_final().height) == Lock::Final);
}

#[test]
fn bonded_newcomers_enter_in_the_order_of_their_bonds() {
    // 4 bonded members, delta 1; four more bond in four different blocks after the grace: one enters per epoch, the earliest bond first
    let mut n = Net::new(&rules(json!({}), json!({})), 100..108);
    for k in 100..104 { n.bond(&acct(k)); }
    n.to(33);
    for k in [106, 104, 107, 105] { n.bond(&acct(k)); n.block(); }
    let all: Vec<String> = (104..108).map(|k| acct(k).address).collect();
    let mut entered: Vec<String> = Vec::new();
    while n.height() < 90 {
        n.block();
        for a in &all { if n.set().contains(a) && !entered.contains(a) { entered.push(a.clone()); } }
    }
    assert_eq!(entered, [106, 104, 107, 105].map(|k| acct(k).address));
}

#[test]
fn the_grace_its_extension_and_its_hard_end() {
    // nobody bonds: scores decide until the hard end (snapshot 40), then the set is empty at once and finality stops
    let mut n = Net::new(&rules(json!({}), json!({})), 100..104);
    n.to(39);
    assert_eq!(n.fin().sets.bonded_from, None, "0 bonded candidates at 24 and 32: extended");
    n.to(47);
    assert_eq!((n.fin().sets.bonded_from, n.set().len()), (Some(40), 4), "S(5) is still the last set by scores");
    n.block();
    assert_eq!(n.set().len(), 0);
    n.to(70);
    assert!(n.fin().branch.highest_final().height < 48, "no finality on scores after the hard end");
    // two bonds are too few: still nothing; the third brings finality back, as RECOVERY
    n.bond(&acct(100));
    n.bond(&acct(101));
    n.to(100);
    assert!(n.set().len() == 2 && n.fin().branch.highest_final().height < 48);
    n.bond(&acct(102));
    n.to(150);
    assert!(n.fin().branch.recovery_after(100) && n.fin().branch.highest_final().height > 140);
    // two bond early, the third during the extension: the grace ends at the first snapshot that sees three
    let mut n = Net::new(&rules(json!({}), json!({})), 100..104);
    n.bond(&acct(100));
    n.bond(&acct(101));
    n.to(25);
    assert_eq!(n.fin().sets.bonded_from, None);
    n.bond(&acct(102));
    n.to(40);
    assert_eq!(n.fin().sets.bonded_from, Some(32));
    assert_eq!(n.set().0, fin::MemberSet::of((100..103).map(|k| acct(k).address)).0, "the one without a bond is out, the others stay");
    assert!(n.fin().branch.highest_final().height >= 38);
    // it never falls back: one leaves, two are left, the set stays with two
    n.unbond(&acct(100));
    n.to(64);
    assert_eq!((n.fin().sets.bonded_from, n.set().len()), (Some(32), 2));
    // before bondGraceEpochs are over it does not end, however many have bonded
    let mut n = Net::new(&rules(json!({}), json!({ "bondGraceEpochs": 2 })), 100..104);
    for k in 100..104 { n.bond(&acct(k)); }
    n.to(31);
    assert_eq!(n.fin().sets.bonded_from, None, "snapshot 24 is less than 2 epochs after 9");
    n.block();
    assert_eq!(n.fin().sets.bonded_from, Some(32));
}

#[test]
fn during_the_grace_evidence_against_an_unbonded_member_only_excludes() {
    let mut n = Net::new(&rules(json!({}), json!({})), 100..104);
    let a = acct(100);
    n.z.add_evidence(double_vote(&a)).expect("a member by score");
    n.block();
    assert_eq!(n.refused(&bond_tx(&a, MIN_FEE, 0, None)), "bond-excluded");
    // not a member, no bond: refused as before
    assert_eq!(n.z.add_evidence(double_vote(&acct(60))), Err("kanit-member"));
}

#[test]
fn a_changed_amount_or_time_leaves_existing_bonds_alone() {
    let mut r = rules(json!({}), json!({}));
    r["params"].as_array_mut().unwrap().push(json!({ "height": 12, "values": { "bondAmount": BOND + 7, "bondUnbondBlocks": 40, "bondSlashBps": 3333 } }));
    let mut n = Net::new(&r, 100..104);
    n.bond(&acct(100));
    n.block();
    n.unbond(&acct(100));
    n.block();                                                            // 11: under the old values
    n.bond(&acct(101));
    n.block();                                                            // 12: under the new ones
    assert_eq!(n.bond_of(&acct(100).address), Some(Bond { amount: BOND, since: 10, until: Some(43) }));
    assert_eq!(n.bond_of(&acct(101).address).unwrap().amount, BOND + 7);
    n.z.add_evidence(double_vote(&acct(101))).unwrap();
    let cut = ((BOND + 7) * 3333 + 9999) / 10000;
    n.burned += cut - cut / 20;
    n.block();
    assert_eq!(n.bond_of(&acct(101).address).unwrap().amount, BOND + 7 - cut, "the cut is rounded up, the reward down");
    n.to(60);
}

#[test]
fn a_full_vote_pool_does_not_crowd_out_evidence() {
    // from block 27 on the record budget is 16000 / 16 = 1000 bytes: two votes, or one kanit. Four votes wait with the evidence.
    for with_bonds in [true, false] {
        let mut r = rules(if with_bonds { json!({}) } else { json!({ "bondHeight": null }) }, json!({}));
        r["params"].as_array_mut().unwrap().push(json!({ "height": 27, "values": { "blockMaxBytes": 16_000 } }));
        let mut n = Net::new(&r, 100..104);
        if with_bonds { for k in 100..104 { n.bond(&acct(k)); } }
        n.to(26);
        let a = acct(100);
        n.z.add_evidence(double_vote(&a)).unwrap();
        if with_bonds { n.burned += BOND / 2 - BOND / 40; }
        n.block();
        assert!(!n.z.pending_votes.is_empty(), "more votes waited than the budget holds");
        let last = n.z.block(&n.z.tip).unwrap();
        let kinds: Vec<&str> = last["oylar"].as_array().unwrap().iter().map(|x| x["tur"].as_str().unwrap()).collect();
        if with_bonds {
            assert_eq!(kinds, ["kanit"], "evidence first");
            assert_eq!(n.bond_of(&a.address).unwrap().amount, BOND / 2);
        } else { assert_eq!(kinds, ["oy", "oy"], "without bondHeight the builder is unchanged"); }
    }
}

#[test]
fn one_identity_on_two_networks_is_slashable_on_neither() {
    // the same four identities, bonded and voting on networks "a" and "b" at the same heights
    let mut nets = ["a", "b"].map(|name| {
        let mut n = Net::new(&rules(json!({ "network": name, "timedHeight": 1, "blockTime": 1, "initialWork": 16, "strictBlockHeight": 1, "feeHeight": 1 }), json!({})), 100..104);
        for k in 100..104 { n.bond(&acct(k)); }
        n.to(40);
        n
    });
    let a = acct(100);
    // every vote of `a` on either network, signed again from its own list
    let cast: Vec<Vec<Vote>> = nets.iter().map(|n| n.own[&a.address].iter().map(|l| Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l.clone() }).collect()).collect();
    let mut pairs = 0;
    for x in &cast[0] { for y in &cast[1] {
        assert!(!fin::is_slashable(&x.link, &y.link));
        if x.link.target.height != y.link.target.height { continue; }
        pairs += 1;
        for (first, second) in [(x, y), (y, x)] {
            let e = Evidence { first: first.clone(), second: second.clone() };
            for n in nets.iter_mut() { assert_eq!(n.z.add_evidence(e.clone()), Err("kanit-root")); }
        }
    } }
    assert!(pairs > 20, "the networks have the same heights and other blocks");
    // a real double vote on "a" is nothing on "b", and no vote for "a" counts on "b": a block that carries one is invalid
    let root_a = nets[0].z.root.clone();
    let on_a = |t: &str| { let l = Link::new(&root_a, Checkpoint::new(5, &sha_of("far")), Checkpoint::new(7, &sha_of(t))); Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l } };
    let real = Evidence { first: on_a("one"), second: on_a("two") };
    let n = &mut nets[1];
    assert_eq!(n.z.add_evidence(real.clone()), Err("kanit-root"));
    // a vote for the very tip of "b", signed for "a"
    let l = Link::new(&root_a, n.fin().branch.highest_justified(), n.tip());
    let vote = Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l };
    assert_eq!(n.z.add_vote(vote.clone()), Err("oy-root"));
    for (record, error) in [(fin::vote_record(&vote), "oy-root"), (fin::evidence_record(&real), "kanit-root"), (fin::evidence_record(&Evidence { first: cast[0][5].clone(), second: cast[1][5].clone() }), "kanit-root")] {
        let (mut b, work) = n.z.candidate(&n.miner.address, 10, 0);
        b["oylar"] = json!([record]);
        find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        assert_eq!(put(&mut n.z, &b), Err(error));
    }
    nets[0].z.add_evidence(real).expect("on its own network it is evidence");
    for n in nets.iter_mut() {
        if n.z.config.network.as_deref() == Some("a") { n.burned += BOND / 2 - BOND / 40; }
        n.block();
    }
    assert_eq!((nets[0].bond_of(&a.address).unwrap().amount, nets[1].bond_of(&a.address).unwrap().amount), (BOND / 2, BOND));
}

#[test]
fn params_bounds() {
    let check = |extra: Value, params: Value| Config::from_rules(&rules(extra, params), 1).check_params();
    assert_eq!(check(json!({}), json!({})), Ok(()));
    assert!(check(json!({ "finalityV2Height": 10 }), json!({})).is_err(), "finalityV2Height <= bondHeight");
    assert!(check(json!({ "finalityV2Height": 9 }), json!({})).is_ok());
    assert!(check(json!({ "finalityV2Height": null }), json!({})).is_err(), "bondHeight needs finalityV2Height");
    assert!(check(json!({}), json!({ "bondUnbondBlocks": 31 })).is_err(), "at least 4E");
    assert!(check(json!({}), json!({ "bondGraceEpochs": 4 })).is_err(), "bondGraceEpochs <= bondGraceMax");
    for (k, lo, hi) in [("bondAmount", 1, 1_000_000 * UNIT), ("bondSlashBps", 1, 10_000), ("bondSlashRewardBps", 0, 5000)] {
        for (v, ok) in [(lo, true), (hi, true), (lo - 1, false), (hi + 1, false)] { assert_eq!(check(json!({}), json!({ k: v })).is_ok(), ok, "{} = {}", k, v); }
    }
    // a later entry may not shorten the unbonding below 4E either
    let mut r = rules(json!({}), json!({}));
    r["params"].as_array_mut().unwrap().push(json!({ "height": 500, "values": { "bondUnbondBlocks": 31 } }));
    assert!(Config::from_rules(&r, 1).check_params().is_err());
    r["bondHeight"] = json!(null);
    assert!(Config::from_rules(&r, 1).check_params().is_ok(), "without bondHeight the bond parameters are not looked at");
    // the defaults: 10 JJ, 4E = 2880, 50%, 5%, 2 and 8 epochs
    let d = Config::from_rules(&json!({ "strictBlockHeight": 3, "finalityV2Height": 3, "finalityV2Start": { "height": 2, "hash": "0".repeat(64) }, "bondHeight": 9 }), 1);
    assert_eq!(d.check_params(), Ok(()));
    let v: Vec<i64> = ["bondAmount", "bondUnbondBlocks", "bondSlashBps", "bondSlashRewardBps", "bondGraceEpochs", "bondGraceMax"].iter().map(|k| d.param(k, 9)).collect();
    assert_eq!(v, vec![10 * UNIT, 4 * d.param("finalityEpochBlocks", 9), 5000, 500, 2, 8]);
}

#[test]
fn without_the_key_nothing_changes() {
    // the same run without the key and with the key far above: the same blocks, states and sets, and the tx kinds do not exist
    let run = |bond_height: Value, fee: Value| {
        let mut n = Net::new(&rules(json!({ "bondHeight": bond_height, "feeHeight": fee }), json!({})), 100..105);
        let a = acct(100);
        for t in [bond_tx(&a, MIN_FEE, 0, None), unbond_tx(&a, MIN_FEE, 0, None)] { assert_eq!(n.refused(&t), "kind"); }
        n.z.add_evidence(double_vote(&a)).unwrap();
        n.to(60);
        assert_eq!(n.z.add_evidence(double_vote(&acct(60))), Err("kanit-member"));
        assert!(n.z.state().bonds.0.is_empty() && n.fin().sets.bonded_from.is_none());
        (n.z.tip.clone(), n.z.state().balance.clone(), n.z.state().supply, n.fin().sets.sets.clone(), n.fin().branch.finals())
    };
    for fee in [Value::Null, json!(1)] { assert_eq!(run(Value::Null, fee.clone()), run(json!(1000), fee)); }
    // a block that carries one is refused with the old error
    let mut n = Net::new(&rules(json!({ "bondHeight": null }), json!({})), 100..104);
    let (mut b, work) = n.z.candidate(&acct(1).address, 10, 0);
    b["txler"] = json!([bond_tx(&acct(100), MIN_FEE, 0, None)]);
    find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
    assert_eq!(put(&mut n.z, &b), Err("tx-kind"));
    n.block();
}

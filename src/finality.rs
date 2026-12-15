//! Block finality, version 4 (rules key `finalityV2Height`, CONSENSUS-FIXES.md section 4): Casper-FFG-style finality where
//! every block is a checkpoint and the member set changes per EPOCH of `finalityEpochBlocks` (E) blocks. `Chain::add_block`
//! calls `ChainFinality::extend` for every block from the start block on (records in the block field `oylar`), and the tip
//! rule calls `reorg_allowed`; without `finalityV2Height` none of it runs. The node's voting is part 4 (`honest_fork_choice`,
//! `honest_vote`, `Chain::vote_choice`).
//!
//! - A vote is the text `kilit2|<root>|<h_t>|<t>|<h_s>|<s>` signed (ed25519) by a member: source s at height h_s, target t at height
//!   h_t, on the network whose chain root is `root` (`Chain::root`: the hash of the network's name, "0" on the unnamed network).
//!   A vote for another root neither counts nor is evidence here, so one identity that votes honestly on two networks is slashable on
//!   neither. A block with such a record is invalid (`oy-root`, `kanit-root`). No live network ran finality v2 with the earlier text
//!   without the root, so that form is simply not a vote text: there is no compatibility path.
//! - Start: the start checkpoint S is one block for every branch: the network's root when H = finalityV2Height is 1, otherwise the block the
//!   rules name (`finalityV2Start`, below H). From H on a chain without it is invalid. S is justified and final without votes. Voting,
//!   epochs, inactivity and the RECOVERY distance count from H: a vote's target is at or above H, its source is S or at or above H.
//! - Epochs: epoch 0 is [H, H + E), epoch e is [H + e * E, H + (e + 1) * E) (`Rules::epoch`). The set of epoch e, S(e), is computed from the
//!   state of the snapshot block (`Rules::snapshot`): S for epochs 0 and 1, H + (e - 1) * E for e >= 2, on the same chain. (Block H
//!   would not do for epoch 1: branches that fork between S and H have different blocks there.) The set is: candidates (score), minus exclusions
//!   (`kanit`), minus members with no `oy` record in the L blocks ending at the snapshot (inactivity), and the change from S(e - 1)
//!   is limited to at most delta joins AND at most delta leaves per epoch, so up to 2 delta changes (`next_epoch_set`; the
//!   excess waits for later epochs; the order is `change_order`: bond height for bonded joiners, then a hash of snapshot block and address).
//!   From `bondHeight` on, once the grace is over, a candidate also needs a locked bond, and a member without one leaves at the
//!   next snapshot outside the delta limit (`EpochSets::after_block_with`, `next_bonded_set`).
//!   S(e) depends only on the chain up to the snapshot block: never on which later blocks carry votes, nor on what is final.
//! - A link (s -> t) counts when s is justified on the branch, t descends from s, h_t > h_s, h_s >= h(F(t)) (source lower bound,
//!   F(t) = last final checkpoint at or below t) and more than 2/3 of S(e) voted it for EVERY epoch e from epoch(h_s) to
//!   epoch(h_t) inclusive (span rule). If the link spans more than K epochs (`finalitySpanEpochs`), only S(epoch(h_t)) counts:
//!   the span escape after a permanent loss of members (`first_escape`; a finalization resting on it is RECOVERY).
//! - Justified: the start block, and t for every counted link. Final: s for every counted link (s -> c), c the direct child of s.
//! - RECOVERY: a finalization is marked RECOVERY if its checkpoint is E or more blocks above the previous final of its branch
//!   (finality had stalled for E blocks or more), or if its justification chain down to that previous final went through the
//!   span escape. `BranchState::mark`, `recovery_after` and `lock` expose it (wallet, /confirmed, the lock mark).
//! - Slashing (`kanit`): two different votes of one member with the same target height (double vote), or one surrounding the
//!   other (h_s1 < h_s2 < h_t2 < h_t1). Checked from the two signed texts alone.
//!
//! Claim (accountable safety): if two conflicting blocks are final, then either more than 1/3 of a common epoch set signed
//! slashable vote pairs, or at least one of the branches went through a RECOVERY-marked finalization after the fork.
//! Honest-majority form: if fewer than 1/3 of every epoch set break the voting rules, conflicting finals need a RECOVERY
//! finalization after the fork.
//! The halt rule (`judge_conflict`) applies this to a conflict a node has verified itself: a branch whose first final above the fork is
//! RECOVERY is ignored by a node whose own first final above the fork is not; every other conflict halts the node. It judges only within
//! W = 2E: a fork below a final of ours that was decided longer ago is refused (`Ours::settled`).
//!
//! Proof sketch (CONSENSUS-FIXES.md section 4). Distances from a final below H count from H. Let f be the fork height, A the lowest final above f on either branch, B the
//! lowest final above f on the other, h_A <= h_B, neither branch with a RECOVERY finalization decided after f.
//! It does NOT assume the branches agree on finals at or below f (votes for shared blocks can sit in post-fork blocks a miner
//! withholds). It uses only: A's own previous final P_A is <= f (A is the lowest above f) and h_A - P_A < E (not RECOVERY), so
//! h_A < max(f, H) + E and the snapshots of epoch(h_A) and epoch(h_A + 1) are at or below f: both branches have the same sets there.
//! (For f < H both epochs are 0 or 1, whose snapshot is S <= f. For f >= H the snapshot of epoch(h_A + 1) is S or at most h_A + 1 - E <= f.)
//! Every slashable pair of the FFG case analysis falls in those epochs: a double vote at h_A or h_A + 1, or a link of B's
//! canonical justification chain surrounding (A -> A'), which spans epoch(h_A + 1) and, not being an escape link (B is not
//! RECOVERY), counts its set. Two supermajorities of one set share more than 1/3 of it.
use crate::bond::BondView;
use crate::chain::{scores, sha, sig_valid, Config, State, THRESHOLD};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// first field of a vote text
pub const VOTE_TAG: &str = "kilit2";

/// A checkpoint: a block (every block is one), by height and hash.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Checkpoint { pub height: i64, pub hash: String }
impl Checkpoint {
    pub fn new(height: i64, hash: &str) -> Checkpoint { Checkpoint { height, hash: hash.to_string() } }
}

/// A link (source -> target) on the network with chain root `root`: the content of a vote.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Link { pub root: Arc<str>, pub source: Checkpoint, pub target: Checkpoint }

/// a block hash in a vote text: 64 lowercase hex characters
fn hash_ok(s: &str) -> bool { s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) }
/// the checkpoint at height 0 is the chain root, which is "0" on the unnamed network
fn source_ok(height: &str, s: &str) -> bool { hash_ok(s) || (height == "0" && s == "0") }
/// a chain root in a vote text: "0" (the unnamed network) or a hash
fn root_ok(s: &str) -> bool { s == "0" || hash_ok(s) }
/// a height in a vote text: canonical decimal (digits only, no sign, no leading zero), at most 15 digits
fn height_of(s: &str) -> Option<i64> {
    if s.is_empty() || s.len() > 15 || !s.bytes().all(|c| c.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) { return None; }
    s.parse().ok()
}

impl Link {
    pub fn new(root: &str, source: Checkpoint, target: Checkpoint) -> Link { Link { root: root.into(), source, target } }
    /// The signed text: `kilit2|root|h_t|t|h_s|s`.
    pub fn text(&self) -> String {
        format!("{}|{}|{}|{}|{}|{}", VOTE_TAG, self.root, self.target.height, self.target.hash, self.source.height, self.source.hash)
    }
    /// Reads a vote text. Only the canonical form is accepted (so `parse(x).text() == x`): six fields, the tag, a root, canonical
    /// heights, 64-hex hashes, and h_t > h_s (a vote whose target is not above its source can never count and is refused).
    pub fn parse(text: &str) -> Option<Link> {
        let f: Vec<&str> = text.split('|').collect();
        if f.len() != 6 || f[0] != VOTE_TAG || !root_ok(f[1]) || !hash_ok(f[3]) || !source_ok(f[4], f[5]) { return None; }
        let (ht, hs) = (height_of(f[2])?, height_of(f[4])?);
        if ht <= hs { return None; }
        Some(Link::new(f[1], Checkpoint::new(hs, f[5]), Checkpoint::new(ht, f[3])))
    }
}

/// A signed vote of one member.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Vote { pub link: Link, pub voter: String, pub sig: String }
impl Vote {
    /// from the fields of a record: voter address, vote text, signature (None if the text is not a canonical vote text)
    pub fn from_text(voter: &str, text: &str, sig: &str) -> Option<Vote> {
        Some(Vote { link: Link::parse(text)?, voter: voter.to_string(), sig: sig.to_string() })
    }
    pub fn text(&self) -> String { self.link.text() }
    /// the signature is the voter's ed25519 signature over the vote text (same key and signature format as transactions)
    pub fn sig_ok(&self) -> bool { sig_valid(&self.voter, &self.sig, self.text().as_bytes()) }
}

// ---------------------------------------------------------------- slashing

/// Double vote: same target height, and the two votes differ (also when only the source differs). An honest member never
/// signs two votes for one target height, so this never slashes an honest member.
pub fn is_double(a: &Link, b: &Link) -> bool { a.target.height == b.target.height && a != b }
/// `outer` surrounds `inner`: h_s(outer) < h_s(inner) < h_t(inner) < h_t(outer). (h_s < h_t holds for every parsed link.)
pub fn surrounds(outer: &Link, inner: &Link) -> bool {
    outer.source.height < inner.source.height && inner.target.height < outer.target.height
}
/// The two votes of one member form slashing evidence: votes for the same network only (heights of two networks are unrelated).
pub fn is_slashable(a: &Link, b: &Link) -> bool { a.root == b.root && (is_double(a, b) || surrounds(a, b) || surrounds(b, a)) }

/// `kanit`: two signed votes of one member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence { pub first: Vote, pub second: Vote }
impl Evidence {
    pub fn voter(&self) -> &str { &self.first.voter }
}
/// Branch-independent check of evidence: one voter, both signatures valid, and the two links slashable. Only the two signed
/// texts are looked at; whether the sources are justified or the blocks exist on any branch is NOT asked. That their root is this
/// chain's is checked by `BranchState::check_evidence_next_with`.
pub fn check_evidence(e: &Evidence) -> Result<(), &'static str> {
    if e.first.voter != e.second.voter { return Err("kanit-voter"); }
    if !e.first.sig_ok() || !e.second.sig_ok() { return Err("kanit-signature"); }
    if !is_slashable(&e.first.link, &e.second.link) { return Err("kanit-not-slashable"); }
    Ok(())
}
/// Every pair of different votes of one voter among `votes` that is slashable, as evidence (first, second in input order).
/// Signatures are not checked here (`check_evidence` does).
pub fn find_evidence<'a, I: IntoIterator<Item = &'a Vote>>(votes: I) -> Vec<Evidence> {
    let mut by_voter: BTreeMap<&str, Vec<&Vote>> = BTreeMap::new();
    for v in votes { by_voter.entry(v.voter.as_str()).or_default().push(v); }
    let mut out = Vec::new();
    for (_, l) in by_voter {
        for i in 0..l.len() { for j in i + 1..l.len() {
            if is_slashable(&l[i].link, &l[j].link) { out.push(Evidence { first: l[i].clone(), second: l[j].clone() }); }
        } }
    }
    out
}

// ---------------------------------------------------------------- member sets and epochs

/// A member set. Every member has weight 1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberSet(pub BTreeSet<String>);
impl MemberSet {
    pub fn of<I: IntoIterator<Item = S>, S: Into<String>>(members: I) -> MemberSet { MemberSet(members.into_iter().map(Into::into).collect()) }
    pub fn len(&self) -> usize { self.0.len() }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    pub fn contains(&self, a: &str) -> bool { self.0.contains(a) }
    /// more than 2/3 of the set is in `voters` (an empty set never has a supermajority)
    pub fn supermajority(&self, voters: &BTreeSet<String>) -> bool {
        let n = self.0.iter().filter(|a| voters.contains(*a)).count();
        !self.0.is_empty() && n * 3 > self.0.len() * 2
    }
}
/// Candidates in the state of a snapshot block: nodes whose effective `mesaj` score (`chain::scores`) is >= THRESHOLD (0.6).
/// Once the bond grace is over on the branch (`EpochSets::bonded_from`), also only those with a locked bond.
pub fn candidates(d: &State, config: &Config) -> MemberSet {
    let bonded = d.finality.as_ref().map_or(false, |f| f.sets.bonded_from.is_some());
    MemberSet(scores(d, config, "mesaj").into_iter().filter(|(a, p)| *p >= THRESHOLD && (!bonded || d.bonds.is_locked(a))).map(|(a, _)| a).collect())
}
/// delta: at most this many members may join AND at most this many may leave from a set of `prev_len` members to the next
/// epoch's set, so up to 2 delta changes per epoch
pub fn change_limit(prev_len: usize, rules: &Rules) -> usize {
    ((prev_len as i64 * rules.change_bps / 10_000).max(rules.change_min)).max(0) as usize
}
/// The wanted set at a snapshot: candidates minus excluded identities (`kanit` on the chain up to the snapshot) minus
/// candidates with no `oy` record in the L blocks ending at the snapshot (heights snapshot-L+1 ..= snapshot). The inactivity
/// part applies only once that window lies wholly after H, the first height with votes. Every candidate is judged, members and non-members
/// alike: a candidate that is not (yet) a member votes too, and its records are valid as activity (`extend_with`), so a
/// newcomer joins once it has voted and a member removed for inactivity stays out until it votes again.
pub fn wanted_set(candidates: &MemberSet, excluded: &BTreeSet<String>, last_vote: &BTreeMap<String, i64>, snapshot: i64, rules: &Rules) -> MemberSet {
    let l = rules.inactivity_blocks;
    let check_inactive = snapshot - l >= rules.first;
    MemberSet(candidates.0.iter().filter(|a| !excluded.contains(*a)
        && !(check_inactive && last_vote.get(*a).map_or(true, |&h| h <= snapshot - l))).cloned().collect())
}
/// The rank of an identity in the changes of one snapshot: sha256 of 152 ASCII bytes, the snapshot block's hash (64 lower-case hex
/// characters) followed by the address (88 lower-case hex characters), as lower-case hex. Lower ranks go first. Nobody knows a rank
/// before the snapshot block exists, so an address cannot be made to have a good one. What remains: whoever mines the snapshot block can
/// throw a block away and search for another one, at the cost of a full proof of work (and the reward) each time.
pub fn change_rank(snapshot: &str, address: &str) -> String { sha(&format!("{}{}", snapshot, address)) }
/// THE order in which the change limit lets identities in or out at a snapshot: by `since` (the bond height of joiners once bonds are
/// required, otherwise the same for all), then by `change_rank`. It depends only on the snapshot block and the state there, so all branches
/// that share the snapshot have the same order. Every snapshot sorts what is waiting anew.
pub fn change_order<'a, I: IntoIterator<Item = &'a String>>(snapshot: &str, who: I, since: &dyn Fn(&str) -> i64) -> Vec<&'a String> {
    let mut l: Vec<&String> = who.into_iter().collect();
    l.sort_by_cached_key(|a| (since(a), change_rank(snapshot, a)));
    l
}
/// S(e) from S(e - 1) and the wanted set at the snapshot of e (block hash `snapshot`): at most delta of S(e - 1) \ wanted leave and at most
/// delta of wanted \ S(e - 1) join, each in `change_order`; the rest waits (it is still wanted at later snapshots, or not).
pub fn next_epoch_set(prev: &MemberSet, wanted: &MemberSet, snapshot: &str, rules: &Rules) -> MemberSet {
    let delta = change_limit(prev.len(), rules);
    let mut s = prev.0.clone();
    for a in change_order(snapshot, prev.0.difference(&wanted.0), &|_| 0).into_iter().take(delta) { s.remove(a); }
    for a in change_order(snapshot, wanted.0.difference(&prev.0), &|_| 0).into_iter().take(delta) { s.insert(a.clone()); }
    MemberSet(s)
}
/// `next_epoch_set` once the bond grace is over: a member of S(e - 1) that is not in `locked` (it asked to leave, was slashed or
/// never bonded) leaves now, outside the delta limit. Otherwise it would keep counting after its bond is back, when a double vote
/// costs it nothing. delta (from the size of S(e - 1)) still limits the joins and the leaves of bonded members (score,
/// inactivity). The safety argument does not use delta. `wanted` holds only identities in `locked`.
/// `locked`: identity -> height of its bond. Joiners go in the order of their bonds (a later bond never overtakes an earlier one),
/// those of one height by `change_rank`; leavers by `change_rank` alone.
pub fn next_bonded_set(prev: &MemberSet, wanted: &MemberSet, locked: &BTreeMap<String, i64>, snapshot: &str, rules: &Rules) -> MemberSet {
    let delta = change_limit(prev.len(), rules);
    let bonded: BTreeSet<String> = prev.0.iter().filter(|a| locked.contains_key(*a)).cloned().collect();
    let mut s = bonded.clone();
    for a in change_order(snapshot, bonded.difference(&wanted.0), &|_| 0).into_iter().take(delta) { s.remove(a); }
    for a in change_order(snapshot, wanted.0.difference(&prev.0), &|a| locked.get(a).copied().unwrap_or(i64::MAX)).into_iter().take(delta) { s.insert(a.clone()); }
    MemberSet(s)
}

// ---------------------------------------------------------------- rules

/// Switches that turn single rules off. They exist ONLY so tests can show that each rule is needed (a test with a rule off must
/// fail where the rule on passes). Consensus always uses `Checks::ALL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checks {
    /// version 3 instead of epochs: sets from final checkpoints, M(F1(s)) (and M(F2(s)) with `double_set`), with the old
    /// inactivity rule applied at counting time. Off in consensus; kept to show the counterexamples that version 3 fails.
    pub finality_sets: bool,
    /// version 3 only: 2/3 of M(F2(s)) as well as of M(F1(s))
    pub double_set: bool,
    /// span rule: a link needs 2/3 of every epoch set from epoch(h_s) to epoch(h_t), or only the target's beyond K epochs
    /// (off: the two endpoint epochs, see `source_epoch`)
    pub span: bool,
    /// with `span` off: a link whose source lies in another epoch also needs 2/3 of S(epoch(h_s)) (off: target epoch only)
    pub source_epoch: bool,
    /// h_s >= h(F(t))
    pub source_bound: bool,
    /// a supermajority link justifies its target, finality needs a link to the direct child (off: version 1)
    pub two_stage: bool,
    /// a finalization E or more blocks above the previous final (or resting on the span escape) is marked RECOVERY
    pub stall_rule: bool,
}
impl Checks {
    pub const ALL: Checks = Checks { finality_sets: false, double_set: true, span: true, source_epoch: true, source_bound: true, two_stage: true, stall_rule: true };
    /// version 3 (finality-based double member sets)
    pub const V3: Checks = Checks { finality_sets: true, double_set: true, span: false, source_epoch: false, source_bound: true, two_stage: true, stall_rule: true };
}
/// The tunable values for one block, from the parameter schedule (`chain::PARAMS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// H, the first height that votes can target: epochs, inactivity and the RECOVERY distance count from here
    pub first: i64,
    /// E: `finalityEpochBlocks`
    pub epoch_blocks: i64,
    /// C: votes target only the heights H + k * C (checkpoints), and finality needs a link from one checkpoint to the next. 1: every block.
    /// E must be a multiple of C. `finalityCheckpointEvery`; `check_params` accepts only 1, because larger values are not validated.
    pub every: i64,
    /// L: `finalityInactivityBlocks`
    pub inactivity_blocks: i64,
    /// `finalityMinMembers`: a smaller set counts as empty
    pub min_members: usize,
    /// delta = max(change_min, floor(n * change_bps / 10000)): `finalityChangeBps`, `finalityChangeMin`
    pub change_bps: i64,
    pub change_min: i64,
    /// K: `finalitySpanEpochs`; a link spanning more epochs counts with its target epoch's set only (recovery path)
    pub span_epochs: i64,
    /// N: `finalityActivityPerBlock`, the most activity records (candidates' votes) a block may carry
    pub activity_per_block: usize,
    pub checks: Checks,
}
impl Rules {
    /// the rules for a block at `height`
    pub fn at(config: &Config, height: i64) -> Rules {
        Rules {
            first: config.finality_v2_height.unwrap_or(0),
            epoch_blocks: config.param("finalityEpochBlocks", height),
            every: config.param("finalityCheckpointEvery", height),
            inactivity_blocks: config.param("finalityInactivityBlocks", height),
            min_members: config.param("finalityMinMembers", height) as usize,
            change_bps: config.param("finalityChangeBps", height),
            change_min: config.param("finalityChangeMin", height),
            span_epochs: config.param("finalitySpanEpochs", height),
            activity_per_block: config.param("finalityActivityPerBlock", height) as usize,
            checks: Checks::ALL,
        }
    }
    /// the height a vote on a tip at `tip` targets: the highest checkpoint height at or below it; None below H
    pub fn vote_height(&self, tip: i64) -> Option<i64> { (tip >= self.first).then(|| tip - (tip - self.first) % self.every) }
    /// the epoch of a height: epoch 0 is [H, H + E), and everything below H counts as epoch 0 (only the start checkpoint is asked for)
    pub fn epoch(&self, height: i64) -> i64 { (height - self.first).max(0) / self.epoch_blocks }
    /// the snapshot height of an epoch: the start checkpoint for epochs 0 and 1, H + (e - 1) * E from epoch 2 on
    pub fn snapshot(&self, epoch: i64, start_height: i64) -> i64 { if epoch <= 1 { start_height } else { self.first + (epoch - 1) * self.epoch_blocks } }
}

// ---------------------------------------------------------------- block tree

/// The block tree as the rules see it: parent and height of a known block.
pub trait BlockTree {
    fn parent(&self, hash: &str) -> Option<&str>;
    fn height(&self, hash: &str) -> Option<i64>;
    /// `hash` as a reference owned by the tree (None if the block is unknown)
    fn key(&self, hash: &str) -> Option<&str>;
    /// the ancestor-or-self of `hash` at `height` (None if `height` is above it or the walk leaves the known tree)
    fn ancestor_at(&self, hash: &str, height: i64) -> Option<&str> {
        let mut h = self.height(hash)?;
        if height > h { return None; }
        let mut x = self.key(hash)?;
        while h > height { x = self.parent(x)?; h -= 1; }
        Some(x)
    }
    /// `a` is an ancestor of `b` or the same block
    fn is_ancestor_or_self(&self, a: &Checkpoint, b: &Checkpoint) -> bool {
        a.height <= b.height && self.ancestor_at(&b.hash, a.height) == Some(a.hash.as_str())
    }
}
/// neither is an ancestor of the other
pub fn conflicting<T: BlockTree + ?Sized>(tree: &T, a: &Checkpoint, b: &Checkpoint) -> bool {
    !tree.is_ancestor_or_self(a, b) && !tree.is_ancestor_or_self(b, a)
}
/// A block tree in memory (tests, simulator, and an adapter target for `Chain`), with jump pointers (2^k-th ancestors) so
/// `ancestor_at` takes O(log n).
#[derive(Clone, Debug, Default)]
pub struct MapTree { pub nodes: BTreeMap<String, (Option<String>, i64)>, jumps: BTreeMap<String, Vec<String>> }
impl MapTree {
    pub fn new() -> MapTree { MapTree::default() }
    /// adds a block; `parent` None for the first (start) block. The parent must already be in the tree.
    pub fn add(&mut self, hash: &str, parent: Option<&str>, height: i64) {
        self.nodes.insert(hash.to_string(), (parent.map(String::from), height));
        let mut j: Vec<String> = Vec::new();
        if let Some(p) = parent {
            j.push(p.to_string());
            loop {
                let k = j.len() - 1;
                match self.jumps.get(&j[k]).and_then(|v| v.get(k)) { Some(x) => { let x = x.clone(); j.push(x); } None => break }
            }
        }
        self.jumps.insert(hash.to_string(), j);
    }
    pub fn checkpoint(&self, hash: &str) -> Option<Checkpoint> { self.nodes.get(hash).map(|(_, h)| Checkpoint::new(*h, hash)) }
}
impl BlockTree for MapTree {
    fn parent(&self, hash: &str) -> Option<&str> { self.nodes.get(hash).and_then(|(p, _)| p.as_deref()) }
    fn height(&self, hash: &str) -> Option<i64> { self.nodes.get(hash).map(|(_, h)| *h) }
    fn key(&self, hash: &str) -> Option<&str> { self.nodes.get_key_value(hash).map(|(k, _)| k.as_str()) }
    fn ancestor_at(&self, hash: &str, height: i64) -> Option<&str> {
        let mut h = self.height(hash)?;
        if height > h { return None; }
        let mut x = self.key(hash)?;
        while h > height {
            let d = h - height;
            let j = self.jumps.get(x)?;
            let k = ((63 - (d as u64).leading_zeros()) as usize).min(j.len().checked_sub(1)?);
            x = self.key(&j[k])?;
            h -= 1i64 << k;
        }
        Some(x)
    }
}

// ---------------------------------------------------------------- a persistent map (cheap clones)

/// A persistent ordered map (a treap with path copying): `clone` is O(1) and shares every node; `insert` copies only the
/// O(log n) nodes on its path. The branch state keeps its growing parts here (pending votes, who voted at which height, the
/// counted links), so the copy kept in every block state costs a few pointers instead of a deep copy. The tree shape follows
/// a hash of the key (fixed SipHash keys); only lookups and order are observable, so the shape never affects a result.
pub struct PMap<K, V> { root: Option<Arc<TNode<K, V>>>, len: usize }
struct TNode<K, V> { key: K, val: V, prio: u64, left: Option<Arc<TNode<K, V>>>, right: Option<Arc<TNode<K, V>>> }
impl<K: Clone, V: Clone> Clone for TNode<K, V> {
    fn clone(&self) -> Self { TNode { key: self.key.clone(), val: self.val.clone(), prio: self.prio, left: self.left.clone(), right: self.right.clone() } }
}
impl<K, V> Clone for PMap<K, V> { fn clone(&self) -> Self { PMap { root: self.root.clone(), len: self.len } } }
impl<K, V> Default for PMap<K, V> { fn default() -> Self { PMap { root: None, len: 0 } } }
impl<K: std::fmt::Debug, V> std::fmt::Debug for PMap<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "PMap({} entries)", self.len) }
}
impl<K: Ord + Clone + std::hash::Hash, V: Clone> PMap<K, V> {
    pub fn new() -> Self { PMap::default() }
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
    fn prio(k: &K) -> u64 { use std::hash::Hasher; let mut h = std::collections::hash_map::DefaultHasher::new(); k.hash(&mut h); h.finish() }
    pub fn get(&self, k: &K) -> Option<&V> {
        let mut cur = self.root.as_deref();
        while let Some(n) = cur {
            match k.cmp(&n.key) { std::cmp::Ordering::Less => cur = n.left.as_deref(), std::cmp::Ordering::Greater => cur = n.right.as_deref(), std::cmp::Ordering::Equal => return Some(&n.val) }
        }
        None
    }
    pub fn contains(&self, k: &K) -> bool { self.get(k).is_some() }
    pub fn insert(&mut self, k: K, v: V) {
        let p = Self::prio(&k);
        let mut added = false;
        self.root = Some(Self::ins(&self.root, k, v, p, &mut added));
        if added { self.len += 1; }
    }
    fn ins(node: &Option<Arc<TNode<K, V>>>, key: K, val: V, p: u64, added: &mut bool) -> Arc<TNode<K, V>> {
        let n = match node { None => { *added = true; return Arc::new(TNode { key, val, prio: p, left: None, right: None }); } Some(n) => n };
        let mut m = (**n).clone();
        match key.cmp(&n.key) {
            std::cmp::Ordering::Equal => { m.val = val; Arc::new(m) }
            std::cmp::Ordering::Less => {
                let l = Self::ins(&n.left, key, val, p, added);
                if l.prio > m.prio { let mut top = (*l).clone(); m.left = top.right.take(); top.right = Some(Arc::new(m)); Arc::new(top) }
                else { m.left = Some(l); Arc::new(m) }
            }
            std::cmp::Ordering::Greater => {
                let r = Self::ins(&n.right, key, val, p, added);
                if r.prio > m.prio { let mut top = (*r).clone(); m.right = top.left.take(); top.left = Some(Arc::new(m)); Arc::new(top) }
                else { m.right = Some(r); Arc::new(m) }
            }
        }
    }
    /// every entry, in key order
    pub fn iter(&self) -> Vec<(&K, &V)> {
        fn walk<'a, K, V>(n: Option<&'a TNode<K, V>>, out: &mut Vec<(&'a K, &'a V)>) {
            if let Some(n) = n { walk(n.left.as_deref(), out); out.push((&n.key, &n.val)); walk(n.right.as_deref(), out); }
        }
        let mut out = Vec::with_capacity(self.len);
        walk(self.root.as_deref(), &mut out);
        out
    }
    /// the entries with lo <= key <= hi, in key order
    pub fn range(&self, lo: &K, hi: &K) -> Vec<(&K, &V)> {
        fn walk<'a, K: Ord, V>(n: Option<&'a TNode<K, V>>, lo: &K, hi: &K, out: &mut Vec<(&'a K, &'a V)>) {
            if let Some(n) = n {
                if &n.key > lo { walk(n.left.as_deref(), lo, hi, out); }
                if &n.key >= lo && &n.key <= hi { out.push((&n.key, &n.val)); }
                if &n.key < hi { walk(n.right.as_deref(), lo, hi, out); }
            }
        }
        let mut out = Vec::new();
        walk(self.root.as_deref(), lo, hi, &mut out);
        out
    }
    /// keeps the entries for which `f` holds (a rebuild: used only when the window moves)
    pub fn retain(&mut self, f: impl Fn(&K, &V) -> bool) {
        let kept: Vec<(K, V)> = self.iter().into_iter().filter(|(k, v)| f(k, v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        if kept.len() == self.len { return; }
        let mut m = PMap::new();
        for (k, v) in kept { m.insert(k, v); }
        *self = m;
    }
}

// ---------------------------------------------------------------- branch state

/// How a final checkpoint became final.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinalMark {
    /// RECOVERY: the checkpoint is E or more blocks above the previous final of the branch (finality had stalled), or a link
    /// of its justification chain down to that previous final was counted through the span escape (span > K, target set
    /// only). No safety guarantee rests on such a finalization.
    pub recovery: bool,
    /// height of the block that made it final
    pub decided_at: i64,
}
/// What the wallet, /confirmed and the lock mark show for a block of a branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    /// above the highest final checkpoint
    Open,
    /// final, and the first final checkpoint at or above it is not RECOVERY: "kilit"
    Final,
    /// final only through a RECOVERY finalization: shown as "recovery", never as the plain lock mark
    Recovery,
}

/// One event of a branch's finality history (append-only, shared between the states of a branch's blocks).
enum Event {
    Justified(Checkpoint, Link, bool),
    Final(Checkpoint, FinalMark),
}
struct History { event: Event, prev: Option<Arc<History>> }
/// Entry by entry: the derived release would call itself once per entry, and a long chain has more of them than a thread has stack.
impl Drop for History {
    fn drop(&mut self) {
        let mut next = self.prev.take();
        // `into_inner` gives the entry only to its last owner; what another state still holds is left alone
        while let Some(mut h) = next.and_then(Arc::into_inner) { next = h.prev.take(); }
    }
}
impl std::fmt::Debug for History {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("History") }
}

/// Justified and final checkpoints of ONE branch, as a function of its blocks from the start block (H - 1) up to `tip`.
/// Every justified and final checkpoint of a branch lies on the branch, so both are kept by height.
///
/// Window (version 4): the consensus maps keep only what can still matter, i.e. what lies at or above the branch's highest
/// final F: `oy` records with a target at or below F are refused (`oy-final`), links with a target at or below F are dropped
/// and never count, and justified / final entries below F leave the maps. A state therefore stays small (it is cloned per
/// block). Everything that happened stays readable through the append-only history (`justified`, `finals`, `mark`, `lock`, ...).
/// Version 3 (tests only) keeps everything in the maps.
#[derive(Clone, Debug)]
pub struct BranchState {
    /// the chain root: votes and evidence for any other root are refused
    pub root: Arc<str>,
    pub start: Checkpoint,
    pub tip: Checkpoint,
    justified: BTreeMap<i64, String>,
    finals: BTreeMap<i64, String>,
    /// how each final checkpoint became final
    marks: BTreeMap<i64, FinalMark>,
    /// the first counted link that justified each justified checkpoint, and whether it went through the span escape:
    /// the branch's canonical justification chain
    justified_by: BTreeMap<i64, (Link, bool)>,
    /// voters of every link with at least one member `oy` record on the branch (activity records never enter it)
    tally: PMap<Link, PMap<String, ()>>,
    /// links that passed (their effect is permanent)
    counted: PMap<Link, ()>,
    /// (voter, target height) of every `oy` record on the branch
    voted: PMap<(String, i64), ()>,
    /// the highest final the window was last pruned to
    pruned_to: i64,
    /// (voter, epoch of the carrying block) of every activity record on the branch
    activity: BTreeSet<(String, i64)>,
    /// voter -> height of the last block of the branch with an `oy` record of the voter (inactivity at the next snapshot)
    last_vote: BTreeMap<String, i64>,
    /// height of the last block at which a new checkpoint became final (the start block's height at first)
    last_finality_block: i64,
    /// identities with a `kanit` record on the branch (excluded at the next snapshot)
    evidence: BTreeSet<String>,
    /// everything justified and finalized on the branch, newest first
    history: Option<Arc<History>>,
    /// version 3 only (diagnostics): a link was counted while the old inactivity rule had removed someone
    pub inactivity_used: bool,
    /// the first link this branch counted through the span escape (span > K, target set only), and the block that counted it
    pub first_escape: Option<(Link, i64)>,
}

/// The member set behind a checkpoint. In version 4 (consensus) the checkpoint is a SNAPSHOT block and the value is S(e) of
/// the epoch whose snapshot it is (`EpochSets::get`). With `Checks::finality_sets` (version 3, tests only) the checkpoint is a
/// final block X and the value is M(X).
pub type Sets<'a> = dyn Fn(&Checkpoint) -> MemberSet + 'a;
/// Is an address a candidate (score above the threshold) in the state of the carrier's parent. A candidate's `oy` record is
/// valid even when it is in none of the link's sets: an activity record, counted only for the inactivity rule.
pub type Candidates<'a> = dyn Fn(&str) -> bool + 'a;

impl BranchState {
    /// The start checkpoint is justified and final (not RECOVERY) without votes.
    pub fn start(root: &str, start: Checkpoint) -> BranchState {
        let mut justified = BTreeMap::new();
        justified.insert(start.height, start.hash.clone());
        let mut marks = BTreeMap::new();
        let mark = FinalMark { recovery: false, decided_at: start.height };
        marks.insert(start.height, mark);
        let history = Some(Arc::new(History { event: Event::Final(start.clone(), mark), prev: None }));
        BranchState {
            root: root.into(), tip: start.clone(), justified: justified.clone(), finals: justified, marks, justified_by: BTreeMap::new(), tally: PMap::new(),
            counted: PMap::new(), voted: PMap::new(), pruned_to: start.height, activity: BTreeSet::new(), last_vote: BTreeMap::new(), last_finality_block: start.height,
            evidence: BTreeSet::new(), history, inactivity_used: false, first_escape: None, start,
        }
    }
    fn events(&self) -> impl Iterator<Item = &Event> {
        let mut cur = self.history.as_deref();
        std::iter::from_fn(move || { let h = cur?; cur = h.prev.as_deref(); Some(&h.event) })
    }
    fn at(&self, m: &BTreeMap<i64, String>, cp: &Checkpoint) -> bool { m.get(&cp.height) == Some(&cp.hash) }
    pub fn is_justified(&self, cp: &Checkpoint) -> bool {
        self.at(&self.justified, cp) || self.events().any(|e| matches!(e, Event::Justified(c, _, _) if c == cp)) || self.is_final(cp)
    }
    pub fn is_final(&self, cp: &Checkpoint) -> bool { self.at(&self.finals, cp) || self.events().any(|e| matches!(e, Event::Final(c, _) if c == cp)) }
    /// every justified checkpoint of the branch, by height
    pub fn justified(&self) -> Vec<Checkpoint> {
        let mut all: BTreeMap<i64, String> = self.justified.clone();
        for e in self.events() { match e { Event::Justified(c, _, _) | Event::Final(c, _) => { all.insert(c.height, c.hash.clone()); } } }
        all.into_iter().map(|(h, x)| Checkpoint::new(h, &x)).collect()
    }
    /// every final checkpoint of the branch, by height
    pub fn finals(&self) -> Vec<Checkpoint> {
        let mut all: BTreeMap<i64, String> = self.finals.clone();
        for e in self.events() { if let Event::Final(c, _) = e { all.insert(c.height, c.hash.clone()); } }
        all.into_iter().map(|(h, x)| Checkpoint::new(h, &x)).collect()
    }
    pub fn highest_justified(&self) -> Checkpoint { let (h, x) = self.justified.iter().next_back().unwrap(); Checkpoint::new(*h, x) }
    pub fn highest_final(&self) -> Checkpoint { let (h, x) = self.finals.iter().next_back().unwrap(); Checkpoint::new(*h, x) }
    /// how the final checkpoint at `height` became final (None if no final checkpoint there)
    pub fn mark(&self, height: i64) -> Option<FinalMark> {
        if let Some(m) = self.marks.get(&height) { return Some(*m); }
        self.events().find_map(|e| match e { Event::Final(c, m) if c.height == height => Some(*m), _ => None })
    }
    /// the marks of every final checkpoint of the branch
    pub fn marks(&self) -> BTreeMap<i64, FinalMark> {
        let mut all = self.marks.clone();
        for e in self.events() { if let Event::Final(c, m) = e { all.entry(c.height).or_insert(*m); } }
        all
    }
    /// The highest final checkpoint whose mark is not RECOVERY, without going through all marks: finals of a later block are higher, so the
    /// newest block that has one decides.
    pub fn highest_kilit(&self) -> Option<Checkpoint> {
        let mut found: Option<(Checkpoint, i64)> = None;
        for e in self.events() {
            let (c, m) = match e { Event::Final(c, m) if !m.recovery => (c, m), _ => continue };
            match &found { Some((_, d)) if m.decided_at < *d => break, Some((f, _)) if f.height >= c.height => {} _ => found = Some((c.clone(), m.decided_at)) }
        }
        found.map(|x| x.0)
    }
    /// a RECOVERY finalization decided in a block above `height` on this branch (for a fork after `height`)
    pub fn recovery_after(&self, height: i64) -> bool {
        self.events().any(|e| matches!(e, Event::Final(_, m) if m.recovery && m.decided_at > height))
    }
    /// the first counted link that justified the checkpoint at `height`, and whether it went through the span escape
    pub fn justification(&self, height: i64) -> Option<(Link, bool)> {
        if let Some(x) = self.justified_by.get(&height) { return Some(x.clone()); }
        self.events().find_map(|e| match e { Event::Justified(c, l, esc) if c.height == height => Some((l.clone(), *esc)), _ => None })
    }
    /// What to show for the block at `height` of this branch: Open above the highest final; otherwise Final or Recovery by the
    /// mark of the first final checkpoint at or above it. So a RECOVERY final R and the blocks it finalized (back to the final
    /// before it) stay "recovery"; the blocks above R become "kilit" once the next non-RECOVERY final covers them.
    pub fn lock(&self, height: i64) -> Lock {
        let first = match self.marks.keys().next() {
            Some(&low) if low <= height => self.marks.range(height..).next().map(|(_, m)| *m),
            _ => self.events().filter_map(|e| match e { Event::Final(c, m) if c.height >= height => Some((c.height, *m)), _ => None }).min_by_key(|x| x.0).map(|x| x.1),
        };
        match first {
            None => Lock::Open,
            Some(m) => if m.recovery { Lock::Recovery } else { Lock::Final },
        }
    }
    /// identities with a `kanit` record on this branch up to the tip
    pub fn excluded(&self) -> &BTreeSet<String> { &self.evidence }
    /// voter -> height of its last `oy` record on this branch up to the tip
    pub fn last_votes(&self) -> &BTreeMap<String, i64> { &self.last_vote }
    pub fn last_finality_block(&self) -> i64 { self.last_finality_block }
    /// F1 for a checkpoint at `height` on this branch: the last final checkpoint at or below that height
    pub fn f1(&self, height: i64) -> Checkpoint {
        let (h, x) = self.finals.range(..=height).next_back().unwrap_or_else(|| self.finals.iter().next().unwrap());
        Checkpoint::new(*h, x)
    }
    /// F2 for a checkpoint at `height`: the final checkpoint before F1, or the start block if F1 is the start block
    pub fn f2(&self, height: i64) -> Checkpoint {
        let f1 = self.f1(height);
        match self.finals.range(..f1.height).next_back() { Some((h, x)) => Checkpoint::new(*h, x), None => f1 }
    }
    /// the member votes of the links still pending or counted in the window, per link
    pub fn tally(&self) -> BTreeMap<Link, BTreeSet<String>> {
        self.tally.iter().into_iter().map(|(l, v)| (l.clone(), v.iter().into_iter().map(|(a, _)| a.clone()).collect())).collect()
    }

    /// the snapshot block of the epoch of `height`, on the chain of `on` (a block at or above the snapshot)
    fn snapshot<T: BlockTree + ?Sized>(&self, tree: &T, on: &str, height: i64, rules: &Rules) -> Option<Checkpoint> {
        let h = rules.snapshot(rules.epoch(height), self.start.height);
        tree.ancestor_at(on, h).map(|x| Checkpoint::new(h, x))
    }
    /// The sets a link is counted with, and whether it goes through the span escape.
    /// v4: S(e) for every e in epoch(h_s)..=epoch(h_t); beyond K epochs only S(epoch(h_t)) (escape).
    /// With `span` off: S(epoch(h_t)) and, with `source_epoch`, S(epoch(h_s)). v3: M(F1(s)) and M(F2(s)).
    fn link_sets<T: BlockTree + ?Sized>(&self, tree: &T, link: &Link, sets: &Sets, rules: &Rules) -> (Vec<MemberSet>, bool) {
        let (s, t) = (&link.source, &link.target);
        if rules.checks.finality_sets {
            let mut v = vec![sets(&self.f1(s.height))];
            if rules.checks.double_set { v.push(sets(&self.f2(s.height))); }
            return (v, false);
        }
        let (es, et) = (rules.epoch(s.height), rules.epoch(t.height));
        let set_of = |e: i64| {
            let h = rules.snapshot(e, self.start.height);
            tree.ancestor_at(&t.hash, h).map(|x| sets(&Checkpoint::new(h, x)))
        };
        let epochs: Vec<i64> = if rules.checks.span {
            if et - es + 1 > rules.span_epochs { return (set_of(et).into_iter().collect(), true); }
            (es..=et).collect()
        } else if rules.checks.source_epoch && es != et { vec![et, es] } else { vec![et] };
        (epochs.into_iter().filter_map(set_of).collect(), false)
    }

    /// Rules of one `oy` record in the block `carrier` (whose parent is `self.tip`). Any failure makes the block invalid.
    /// - the vote is for this chain's root (`oy-root`);
    /// - the target is at or above H and a strict ancestor of the carrier, and the heights in the text are the real heights;
    /// - version 4: the target is above the branch's highest final (`oy-final`: such a vote can no longer change anything);
    /// - the source is an ancestor of the target at or above the start block;
    /// - no earlier record on the branch (or in this block) of the same voter for the same target height;
    /// - the signature is valid;
    /// - the voter is in one of the sets the link is counted with (`link_sets`; with the span rule off, either endpoint epoch's
    ///   set), so non-members cannot fill blocks with free records.
    pub fn check_vote<T: BlockTree + ?Sized>(&self, tree: &T, carrier: &Checkpoint, v: &Vote, sets: &Sets, rules: &Rules) -> Result<(), &'static str> {
        self.check_vote_with(tree, carrier, v, sets, rules, &|_| false).map(|_| ())
    }
    /// `check_vote` where candidates may also record votes. Ok(true): an ACTIVITY record. The voter is in none of the link's
    /// sets but is a candidate (`candidate`: score above the threshold in the parent's state) and not excluded on this branch;
    /// at most one activity record per identity per epoch (of the carrier) enters a branch. An activity record never counts
    /// toward a link; it only shows the identity is active for the inactivity rule.
    pub fn check_vote_with<T: BlockTree + ?Sized>(&self, tree: &T, carrier: &Checkpoint, v: &Vote, sets: &Sets, rules: &Rules, candidate: &Candidates) -> Result<bool, &'static str> {
        let parent = tree.parent(&carrier.hash).ok_or("parent")?;
        self.check_vote_next(tree, &Checkpoint::new(carrier.height - 1, parent), v, sets, rules, candidate)
    }
    /// `check_vote_with` for a block not built yet: the carrier is the next block on `parent` (height parent + 1). This is
    /// how a node checks a vote for its pool and its next block.
    pub fn check_vote_next<T: BlockTree + ?Sized>(&self, tree: &T, parent: &Checkpoint, v: &Vote, sets: &Sets, rules: &Rules, candidate: &Candidates) -> Result<bool, &'static str> {
        // cheap checks first, the signature last (the order only decides which error a broken record reports)
        if v.link.root != self.root { return Err("oy-root"); }
        let (s, t) = (&v.link.source, &v.link.target);
        if t.height < rules.first || t.height > parent.height || tree.ancestor_at(&parent.hash, t.height) != Some(t.hash.as_str()) { return Err("oy-target"); }
        if rules.vote_height(t.height) != Some(t.height) { return Err("oy-checkpoint"); }
        if !rules.checks.finality_sets && t.height <= self.highest_final().height { return Err("oy-final"); }
        if s.height < self.start.height || tree.ancestor_at(&t.hash, s.height) != Some(s.hash.as_str()) { return Err("oy-source"); }
        if self.voted.contains(&(v.voter.clone(), t.height)) { return Err("oy-repeat"); }
        if !v.sig_ok() { return Err("oy-signature"); }
        let mut both = *rules;
        both.checks.source_epoch = true;
        if self.link_sets(tree, &v.link, sets, &both).0.iter().any(|m| m.contains(&v.voter)) { return Ok(false); }
        if !candidate(&v.voter) { return Err("oy-member"); }
        if self.evidence.contains(&v.voter) { return Err("oy-excluded"); }
        if self.activity.contains(&(v.voter.clone(), rules.epoch(parent.height + 1))) { return Err("oy-activity-repeat"); }
        Ok(true)
    }
    /// Rules of one `kanit` record in `carrier`: both votes are for this chain's root (`kanit-root`), the evidence itself
    /// (`check_evidence`, branch-independent), once per identity on
    /// the branch, and the voter is a member of the set of the carrier's epoch or of a vote source's epoch (sources on this branch).
    ///
    /// Why the membership condition: without it anyone could fill blocks with free `kanit` records made from keys that were
    /// never members (or were members long ago), at no cost. What it leaves out: late evidence of a double vote by someone who
    /// is no longer in the carrier's epoch set, and whose vote sources are not on this branch or lie in epochs no longer kept.
    /// That gap does not weaken the claim: the claim counts slashable pairs SIGNED by members of a common epoch set, whether or
    /// not a `kanit` record ever enters a block; and while the signer is still a member (it leaves by at most delta per epoch
    /// and only through later snapshots) the evidence, which is branch-independent, can be recorded on any branch. After it has
    /// left, excluding it no longer changes any set.
    /// With bonds (`bondHeight`) `kanit` is the only way to a bond, so the membership condition is not enough: evidence against an
    /// identity that has a bond, locked or unbonding, is accepted whether or not it is in a set and wherever the sources lie
    /// (`check_evidence_next_with`). That costs the identity part of its bond, once, so it is no way to fill blocks for free.
    /// Evidence that comes after the bond has been returned falls under the membership condition again and slashes nothing: too
    /// late by design, at least W = 2E after the last height of membership (`bond` module).
    pub fn check_evidence_record<T: BlockTree + ?Sized>(&self, tree: &T, carrier: &Checkpoint, e: &Evidence, sets: &Sets, rules: &Rules) -> Result<(), &'static str> {
        let parent = tree.parent(&carrier.hash).ok_or("parent")?;
        self.check_evidence_next(tree, &Checkpoint::new(carrier.height - 1, parent), e, sets, rules)
    }
    /// `check_evidence_record` for the next block on `parent`
    pub fn check_evidence_next<T: BlockTree + ?Sized>(&self, tree: &T, parent: &Checkpoint, e: &Evidence, sets: &Sets, rules: &Rules) -> Result<(), &'static str> {
        self.check_evidence_next_with(tree, parent, e, sets, rules, &|_| false)
    }
    /// `check_evidence_next` where `bonded` tells who has a bond (locked or unbonding) in the parent's state: evidence against
    /// those needs no membership.
    pub fn check_evidence_next_with<T: BlockTree + ?Sized>(&self, tree: &T, parent: &Checkpoint, e: &Evidence, sets: &Sets, rules: &Rules, bonded: &Candidates) -> Result<(), &'static str> {
        if e.first.link.root != self.root || e.second.link.root != self.root { return Err("kanit-root"); }
        check_evidence(e)?;
        let voter = e.voter();
        if self.evidence.contains(voter) { return Err("kanit-repeat"); }
        if bonded(voter) { return Ok(()); }
        let carrier_height = parent.height + 1;
        let mut heights = vec![carrier_height];
        for v in [&e.first, &e.second] {
            let s = &v.link.source;
            if s.height >= self.start.height && s.height <= parent.height && tree.ancestor_at(&parent.hash, s.height) == Some(s.hash.as_str()) { heights.push(s.height); }
        }
        let member = heights.iter().any(|&h| {
            if rules.checks.finality_sets { sets(&self.f1(h)).contains(voter) || sets(&self.f2(h)).contains(voter) }
            else { self.snapshot(tree, &parent.hash, h, rules).map_or(false, |c| sets(&c).contains(voter)) }
        });
        if member { Ok(()) } else { Err("kanit-member") }
    }

    /// Checks and records the `oy` and `kanit` records of the next block on `parent` (in order: every `oy`, then every `kanit`).
    /// strict: the first broken rule is the error (the block is invalid); otherwise broken records are left out (what a
    /// miner does). Returns the records that went in and the links that got member votes.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn apply_records<T: BlockTree + ?Sized>(&mut self, tree: &T, parent: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules, candidate: &Candidates, bonded: &Candidates, strict: bool) -> Result<(Vec<Vote>, Vec<Evidence>, BTreeSet<Link>), &'static str> {
        let h = parent.height + 1;
        let (mut vin, mut ein, mut touched) = (Vec::new(), Vec::new(), BTreeSet::new());
        let mut activity = 0usize;
        for v in votes {
            match self.check_vote_next(tree, parent, v, sets, rules, candidate) {
                Ok(true) if activity >= rules.activity_per_block => { if strict { return Err("oy-activity-limit"); } }
                Ok(is_activity) => {
                    if is_activity { activity += 1; } else { touched.insert(v.link.clone()); }
                    self.add_vote(v, h, is_activity, rules);
                    vin.push(v.clone());
                }
                Err(e) => { if strict { return Err(e); } }
            }
        }
        for e in evidence {
            match self.check_evidence_next_with(tree, parent, e, sets, rules, bonded) {
                Ok(()) => { self.evidence.insert(e.voter().to_string()); ein.push(e.clone()); }
                Err(x) => { if strict { return Err(x); } }
            }
        }
        Ok((vin, ein, touched))
    }
    /// The records a miner may put into the next block on `parent`, in the given order, leaving out every record that breaks a
    /// rule (including the per-block activity limit). The state itself does not change.
    #[allow(clippy::too_many_arguments)]
    pub fn select_records<T: BlockTree + ?Sized>(&self, tree: &T, parent: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules, candidate: &Candidates, bonded: &Candidates) -> (Vec<Vote>, Vec<Evidence>) {
        let mut st = self.clone();
        let (v, e, _) = st.apply_records(tree, parent, votes, evidence, sets, rules, candidate, bonded, false).unwrap_or_default();
        (v, e)
    }

    /// The state after block `block` (a child of `self.tip` in `tree`) with its `oy` and `kanit` records, in record order.
    /// Err if a record breaks a rule: the block is invalid. `rules` are the rules at the block's height.
    pub fn extend<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules) -> Result<BranchState, &'static str> {
        self.extend_with(tree, block, votes, evidence, sets, rules, &|_| false)
    }
    /// `extend` with the candidates of the parent's state (their activity records are valid; at most
    /// `finalityActivityPerBlock` of them per block)
    #[allow(clippy::too_many_arguments)]
    pub fn extend_with<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules, candidate: &Candidates) -> Result<BranchState, &'static str> {
        self.extend_inner(tree, block, votes, evidence, sets, rules, candidate, &|_| false, true).map(|x| x.0)
    }
    /// Like `extend`, but records that break a rule are left out instead of invalidating the block (what a miner does when
    /// choosing records to include). Returns the state and the records that were included.
    #[allow(clippy::type_complexity)]
    pub fn extend_filtered<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules) -> Result<(BranchState, Vec<Vote>, Vec<Evidence>), &'static str> {
        self.extend_filtered_with(tree, block, votes, evidence, sets, rules, &|_| false)
    }
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub fn extend_filtered_with<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules, candidate: &Candidates) -> Result<(BranchState, Vec<Vote>, Vec<Evidence>), &'static str> {
        self.extend_inner(tree, block, votes, evidence, sets, rules, candidate, &|_| false, false)
    }
    /// The full form: `candidate` as in `extend_with`, `bonded` as in `check_evidence_next_with`, `strict` as in `extend` (true)
    /// or `extend_filtered` (false).
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub fn extend_bonded<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules, candidate: &Candidates, bonded: &Candidates, strict: bool) -> Result<(BranchState, Vec<Vote>, Vec<Evidence>), &'static str> {
        self.extend_inner(tree, block, votes, evidence, sets, rules, candidate, bonded, strict)
    }
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn extend_inner<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules, candidate: &Candidates, bonded: &Candidates, strict: bool) -> Result<(BranchState, Vec<Vote>, Vec<Evidence>), &'static str> {
        if tree.parent(&block.hash) != Some(self.tip.hash.as_str()) || block.height != self.tip.height + 1 { return Err("parent"); }
        let mut st = self.clone();
        let parent = st.tip.clone();
        let (vin, ein, touched) = st.apply_records(tree, &parent, votes, evidence, sets, rules, candidate, bonded, strict)?;
        st.tip = block.clone();
        st.settle(tree, block.height, sets, rules, touched);
        st.prune(block.height, rules);
        Ok((st, vin, ein))
    }
    fn add_vote(&mut self, v: &Vote, h: i64, is_activity: bool, rules: &Rules) {
        self.voted.insert((v.voter.clone(), v.link.target.height), ());
        if is_activity { self.activity.insert((v.voter.clone(), rules.epoch(h))); }
        else {
            let mut voters = self.tally.get(&v.link).cloned().unwrap_or_default();
            voters.insert(v.voter.clone(), ());
            self.tally.insert(v.link.clone(), voters);
        }
        self.last_vote.insert(v.voter.clone(), h);
    }
    /// could (voter, target height) still enter this branch
    pub fn has_voted(&self, voter: &str, target_height: i64) -> bool { self.voted.contains(&(voter.to_string(), target_height)) }
    /// Version 4: drop from the window what lies below the highest final F (see the type's doc) and activity of past epochs.
    fn prune(&mut self, h: i64, rules: &Rules) {
        if rules.checks.finality_sets { return; }
        let f = self.highest_final().height;
        let e = rules.epoch(h);
        self.activity.retain(|(_, x)| *x >= e);
        if f == self.pruned_to { return; }                 // the window only moves when the highest final does
        self.pruned_to = f;
        self.justified = self.justified.split_off(&f);
        self.finals = self.finals.split_off(&f);
        self.marks = self.marks.split_off(&f);
        self.justified_by = self.justified_by.split_off(&f);
        self.tally.retain(|l, _| l.target.height > f);
        self.counted.retain(|l, _| l.target.height > f);
        self.voted.retain(|(_, t), _| *t > f);
    }

    /// version 3 only: is `voter` removed by the old inactivity rule at block height `h`
    fn inactive_v3(&self, voter: &str, h: i64, rules: &Rules) -> bool {
        rules.checks.finality_sets && h - self.last_finality_block >= rules.inactivity_blocks
            && self.last_vote.get(voter).map_or(true, |&b| b <= h - rules.inactivity_blocks)
    }
    /// does the set have a supermajority among `voters` (version 3: after the old inactivity rule)
    fn passes(&self, set: &MemberSet, voters: &PMap<String, ()>, h: i64, rules: &Rules) -> (bool, bool) {
        let effective: BTreeSet<&String> = set.0.iter().filter(|a| !self.inactive_v3(a, h, rules)).collect();
        let reduced = effective.len() < set.len();
        if effective.len() < rules.min_members.max(1) { return (false, reduced); }
        let n = effective.iter().filter(|a| voters.contains(**a)).count();
        (n * 3 > effective.len() * 2, reduced)
    }
    /// The mark of a checkpoint that becomes final now: RECOVERY if it is E or more blocks above the previous final of the
    /// branch (above H, if that final is the start checkpoint below H), or if its justification chain down to that previous final went through the span escape.
    fn mark_for(&self, f: &Checkpoint, h: i64, rules: &Rules) -> FinalMark {
        let prev = self.finals.range(..f.height).next_back().map(|(x, _)| *x).unwrap_or(self.start.height);
        let mut escape = false;
        let mut cur = f.height;
        while let Some((l, esc)) = self.justified_by.get(&cur) {
            if *esc { escape = true; break; }
            if l.source.height <= prev { break; }
            cur = l.source.height;
        }
        FinalMark { recovery: rules.checks.stall_rule && (f.height - prev.max(rules.first) >= rules.epoch_blocks || escape), decided_at: h }
    }
    fn push(&mut self, event: Event) { self.history = Some(Arc::new(History { event, prev: self.history.take() })); }
    /// Counts links until nothing changes. Each round evaluates the pending links against the same snapshot (finals, justified)
    /// and then applies all that passed (justifications first, then finalizations), so the result does not depend on the
    /// order of links. In version 4 whether a link passes depends only on its voters, on its source being justified and on
    /// heights (its epoch sets are fixed for the branch, and the source bound only ever refuses more), so a round looks only at
    /// links that got votes in this block or whose source was just justified. Version 3 (sets follow finality) looks at every link.
    fn settle<T: BlockTree + ?Sized>(&mut self, tree: &T, h: i64, sets: &Sets, rules: &Rules, touched: BTreeSet<Link>) {
        let mut todo: Vec<Link> = if rules.checks.finality_sets { self.tally.iter().into_iter().map(|(l, _)| l.clone()).collect() } else { touched.into_iter().collect() };
        loop {
            let mut passed: Vec<(Link, bool)> = Vec::new();
            for link in &todo {
                let voters = match self.tally.get(link) { Some(v) => v, None => continue };
                if self.counted.contains(link) || !self.at(&self.justified, &link.source) { continue; }
                let (s, t) = (&link.source, &link.target);
                let finalizes = rules.checks.two_stage && t.height == s.height + rules.every && !self.at(&self.finals, s);
                if self.at(&self.justified, t) && !finalizes && rules.checks.two_stage { continue; }      // nothing left to gain
                if rules.checks.source_bound && s.height < self.f1(t.height).height { continue; }
                let (list, escape) = self.link_sets(tree, link, sets, rules);
                let mut ok = !list.is_empty();
                let mut reduced = false;
                for m in &list { let (p, r) = self.passes(m, voters, h, rules); ok &= p; reduced |= r; }
                if ok {
                    if reduced { self.inactivity_used = true; }
                    passed.push((link.clone(), escape));
                }
            }
            if passed.is_empty() { return; }
            let mut new_sources: Vec<Checkpoint> = Vec::new();
            for (link, escape) in &passed {
                if *escape && self.first_escape.is_none() { self.first_escape = Some((link.clone(), h)); }
                let t = &link.target;
                if !self.at(&self.justified, t) {
                    new_sources.push(t.clone());
                    self.justified.insert(t.height, t.hash.clone());
                    self.justified_by.insert(t.height, (link.clone(), *escape));
                    self.push(Event::Justified(t.clone(), link.clone(), *escape));
                }
            }
            for (link, _) in &passed {
                let (s, t) = (&link.source, &link.target);
                let new_final = if rules.checks.two_stage { (t.height == s.height + rules.every).then(|| s.clone()) } else { Some(t.clone()) };
                if let Some(f) = new_final {
                    if !self.at(&self.finals, &f) {
                        let m = self.mark_for(&f, h, rules);
                        self.finals.insert(f.height, f.hash.clone());
                        self.marks.insert(f.height, m);
                        self.last_finality_block = h;
                        self.push(Event::Final(f, m));
                    }
                }
            }
            for (link, _) in passed { self.counted.insert(link, ()); }
            todo = if rules.checks.finality_sets { self.tally.iter().into_iter().map(|(l, _)| l.clone()).collect() } else {
                let mut v = Vec::new();
                for src in &new_sources {
                    let lo = Link::new(&self.root, src.clone(), Checkpoint::new(i64::MIN, ""));
                    let hi = Link::new(&self.root, src.clone(), Checkpoint::new(i64::MAX, "~"));
                    v.extend(self.tally.range(&lo, &hi).into_iter().map(|(l, _)| l.clone()));
                }
                v
            };
        }
    }
}

// ---------------------------------------------------------------- epoch sets along a chain

/// S(e) of the epochs a chain still needs, computed when each snapshot block is added (its state may be pruned later).
/// S(e) for an epoch whose snapshot is the start checkpoint (epochs 0 and 1) is `init` (its candidates); for a later snapshot
/// H + (e - 1) * E it is `next_epoch_set(S(e - 1), wanted_set(...) at that block)`. Epochs older than the current one minus K + 1
/// are dropped: no counted link can need them (a link spanning more than K epochs counts with its target epoch only).
/// E must not change after activation (`check_params`).
#[derive(Clone, Debug)]
pub struct EpochSets {
    pub start_height: i64, pub init: Arc<MemberSet>, pub sets: BTreeMap<i64, Arc<MemberSet>>,
    /// the snapshot at which the bond grace ended on this branch: the sets from that snapshot on hold only identities with a bond.
    /// Once set it stays (the rule does not fall back to scores when bonded candidates get few). None without `bondHeight`.
    pub bonded_from: Option<i64>,
}
impl EpochSets {
    pub fn start(start_height: i64, init: MemberSet) -> EpochSets { EpochSets { start_height, init: Arc::new(init), sets: BTreeMap::new(), bonded_from: None } }
    /// S(e) for the snapshot block `c` of epoch e (the `Sets` callback of a branch). Dropped epochs: the empty set.
    pub fn get(&self, c: &Checkpoint, rules: &Rules) -> MemberSet {
        if c.height <= self.start_height { return (*self.init).clone(); }
        self.sets.get(&(rules.epoch(c.height) + 1)).map(|m| (**m).clone()).unwrap_or_default()
    }
    fn set_of_epoch(&self, e: i64, rules: &Rules) -> MemberSet {
        if rules.snapshot(e, self.start_height) <= self.start_height { (*self.init).clone() } else { self.sets.get(&e).map(|m| (**m).clone()).unwrap_or_default() }
    }
    /// After the block at `height` (its candidates, its branch state): if it is a snapshot block, the sets with S(e) added.
    pub fn after_block(&self, height: i64, candidates: &MemberSet, st: &BranchState, rules: &Rules) -> Option<EpochSets> {
        self.after_block_with(height, candidates, st, rules, None)
    }
    /// `after_block` with the bonds of the block (None below `bondHeight`). Until the grace ends (`BondRules::grace_ends`, judged at
    /// each snapshot with the candidates that have a locked bond and no `kanit`) the set is computed from scores as before; from
    /// that snapshot on only those candidates are wanted, and members without a locked bond leave at once (`next_bonded_set`).
    pub fn after_block_with(&self, height: i64, candidates: &MemberSet, st: &BranchState, rules: &Rules, bonds: Option<&BondView>) -> Option<EpochSets> {
        if height <= rules.first || (height - rules.first) % rules.epoch_blocks != 0 { return None; }
        let e = rules.epoch(height) + 1;
        let prev = self.set_of_epoch(e - 1, rules);
        let want = |c: &MemberSet| wanted_set(c, st.excluded(), st.last_votes(), height, rules);
        let mut out = self.clone();
        let mut next = None;
        if let Some(b) = bonds {
            // a `kanit` in this very block starts unbonding too
            let locked: BTreeMap<String, i64> = b.after.0.iter().filter(|(a, x)| x.until.is_none() && !st.excluded().contains(*a)).map(|(a, x)| (a.clone(), x.since)).collect();
            let both = MemberSet(candidates.0.iter().filter(|a| locked.contains_key(*a)).cloned().collect());
            if out.bonded_from.is_none() && b.rules.grace_ends(height, rules.epoch_blocks, both.len(), rules.min_members) { out.bonded_from = Some(height); }
            if out.bonded_from.is_some() { next = Some(next_bonded_set(&prev, &want(&both), &locked, &st.tip.hash, rules)); }
        }
        let next = next.unwrap_or_else(|| next_epoch_set(&prev, &want(candidates), &st.tip.hash, rules));
        out.sets.insert(e, Arc::new(next));
        out.sets = out.sets.split_off(&(e - rules.span_epochs - 1));
        Some(out)
    }
}

/// The finality data of one block of a chain (kept inside `chain::State`, so it is cloned per block, follows reorgs and is
/// pruned with the state): the branch state and the epoch sets of the branch up to that block.
#[derive(Clone, Debug)]
pub struct ChainFinality { pub branch: BranchState, pub sets: EpochSets }
impl ChainFinality {
    /// The start checkpoint of the chain with root `root`, with its state's candidates: the set of epochs 0 and 1.
    pub fn start(root: &str, start: Checkpoint, candidates: MemberSet) -> ChainFinality {
        ChainFinality { sets: EpochSets::start(start.height, candidates), branch: BranchState::start(root, start) }
    }
    /// The finality data after `block` (a child of this data's tip): `extend_with` with this chain's epoch sets and the parent's
    /// candidates (`parent_candidates`, for activity records), then the epoch sets after the block (`block_candidates`: the
    /// candidates in the block's own state). Err: the block is invalid.
    #[allow(clippy::too_many_arguments)]
    pub fn extend<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], rules: &Rules, parent_candidates: &MemberSet, block_candidates: &MemberSet) -> Result<ChainFinality, &'static str> {
        self.extend_with_bonds(tree, block, votes, evidence, rules, parent_candidates, block_candidates, None)
    }
    /// `extend` with the bonds of the parent and of the block (None below `bondHeight`)
    #[allow(clippy::too_many_arguments)]
    pub fn extend_with_bonds<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], rules: &Rules, parent_candidates: &MemberSet, block_candidates: &MemberSet, bonds: Option<&BondView>) -> Result<ChainFinality, &'static str> {
        let sets = |c: &Checkpoint| self.sets.get(c, rules);
        let candidate = |a: &str| parent_candidates.contains(a);
        let bonded = |a: &str| bonds.map_or(false, |b| b.before.holds(a));
        let branch = self.branch.extend_bonded(tree, block, votes, evidence, &sets, rules, &candidate, &bonded, true)?.0;
        let sets = self.sets.after_block_with(block.height, block_candidates, &branch, rules, bonds).unwrap_or_else(|| self.sets.clone());
        Ok(ChainFinality { branch, sets })
    }
    /// `check_vote_next` on this data's tip (for a vote pool); Ok(true) for an activity record
    pub fn check_vote<T: BlockTree + ?Sized>(&self, tree: &T, v: &Vote, rules: &Rules, candidates: &MemberSet) -> Result<bool, &'static str> {
        let sets = |c: &Checkpoint| self.sets.get(c, rules);
        self.branch.check_vote_next(tree, &self.branch.tip, v, &sets, rules, &|a| candidates.contains(a))
    }
    /// `check_evidence_next_with` on this data's tip (for an evidence pool); `bonded`: who has a bond in the tip's state
    pub fn check_evidence<T: BlockTree + ?Sized>(&self, tree: &T, e: &Evidence, rules: &Rules, bonded: &Candidates) -> Result<(), &'static str> {
        let sets = |c: &Checkpoint| self.sets.get(c, rules);
        self.branch.check_evidence_next_with(tree, &self.branch.tip, e, &sets, rules, bonded)
    }
    /// S(epoch of `target`), the set a vote for `target` (a block on this data's chain) is counted with in its target epoch
    pub fn epoch_set_for<T: BlockTree + ?Sized>(&self, tree: &T, target: &Checkpoint, rules: &Rules) -> MemberSet {
        let h = rules.snapshot(rules.epoch(target.height), self.branch.start.height);
        match tree.ancestor_at(&target.hash, h) { Some(x) => self.sets.get(&Checkpoint::new(h, x), rules), None => MemberSet::default() }
    }
    /// `select_records` for the next block on this data's tip
    pub fn select<T: BlockTree + ?Sized>(&self, tree: &T, votes: &[Vote], evidence: &[Evidence], rules: &Rules, candidates: &MemberSet, bonded: &Candidates) -> (Vec<Vote>, Vec<Evidence>) {
        let sets = |c: &Checkpoint| self.sets.get(c, rules);
        self.branch.select_records(tree, &self.branch.tip, votes, evidence, &sets, rules, &|a| candidates.contains(a), bonded)
    }
}

// ---------------------------------------------------------------- records in blocks

/// Block field holding the finality records (`oy` and `kanit`); covered by the block hash (key `v` of the hash preimage).
pub const RECORDS_FIELD: &str = "oylar";
fn text_field<'a>(o: &'a serde_json::Map<String, Value>, k: &str) -> Option<&'a str> { o.get(k).and_then(|v| v.as_str()) }
/// The `oy` record of a vote: `{"tur":"oy","adres":<voter>,"oy":<vote text>,"imza":<signature>}` (exactly these fields).
pub fn vote_record(v: &Vote) -> Value {
    serde_json::json!({ "tur": "oy", "adres": v.voter, "oy": v.text(), "imza": v.sig })
}
/// The `kanit` record of evidence: `{"tur":"kanit","adres":<voter>,"oy1":..,"imza1":..,"oy2":..,"imza2":..}` (exactly these).
pub fn evidence_record(e: &Evidence) -> Value {
    serde_json::json!({ "tur": "kanit", "adres": e.first.voter, "oy1": e.first.text(), "imza1": e.first.sig, "oy2": e.second.text(), "imza2": e.second.sig })
}
/// Reads a block's records field: a non-empty array of `oy` and `kanit` records in the exact forms above. Records are
/// applied every `oy` first, then every `kanit`, each in array order. Err("oylar-format") for anything else.
#[allow(clippy::type_complexity)]
pub fn parse_records(v: &Value) -> Result<(Vec<Vote>, Vec<Evidence>), &'static str> {
    let list = v.as_array().filter(|l| !l.is_empty()).ok_or("oylar-format")?;
    let (mut votes, mut evidence) = (Vec::new(), Vec::new());
    for r in list {
        let o = r.as_object().ok_or("oylar-format")?;
        let keys = |want: &[&str]| o.len() == want.len() && want.iter().all(|k| o.get(*k).map_or(false, |x| x.is_string()));
        match text_field(o, "tur") {
            Some("oy") if keys(&["tur", "adres", "oy", "imza"]) => {
                votes.push(Vote::from_text(text_field(o, "adres").unwrap(), text_field(o, "oy").unwrap(), text_field(o, "imza").unwrap()).ok_or("oylar-format")?);
            }
            Some("kanit") if keys(&["tur", "adres", "oy1", "imza1", "oy2", "imza2"]) => {
                let a = text_field(o, "adres").unwrap();
                let first = Vote::from_text(a, text_field(o, "oy1").unwrap(), text_field(o, "imza1").unwrap()).ok_or("oylar-format")?;
                let second = Vote::from_text(a, text_field(o, "oy2").unwrap(), text_field(o, "imza2").unwrap()).ok_or("oylar-format")?;
                evidence.push(Evidence { first, second });
            }
            _ => return Err("oylar-format"),
        }
    }
    Ok((votes, evidence))
}

// ---------------------------------------------------------------- the node's vote log

/// One line of a node's vote log (data dir file `oy-kaydi.jsonl`): `{"oy":<vote text>}`. The node appends the line and fsyncs
/// the file BEFORE it sends the vote, so a vote it ever sent is in the log.
pub fn vote_log_line(l: &Link) -> String { serde_json::json!({ "oy": l.text() }).to_string() }
/// Why a vote log is refused, with the line number (from 1) of the first bad line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoteLogError {
    /// not a valid log line
    Broken(usize),
    /// a vote for another chain root: the log of a node on another network
    OtherNetwork(usize),
}
/// Reads the vote log of a node on the chain with root `root`: the links of every line (empty lines are skipped). Err at the first
/// line that is not a valid log line or is a vote for another root; the node must then not vote (it cannot know what it signed).
pub fn parse_vote_log(text: &str, root: &str) -> Result<Vec<Link>, VoteLogError> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() { continue; }
        let l = serde_json::from_str::<Value>(line).ok().and_then(|v| v.get("oy").and_then(|x| x.as_str()).and_then(Link::parse)).ok_or(VoteLogError::Broken(i + 1))?;
        if &*l.root != root { return Err(VoteLogError::OtherNetwork(i + 1)); }
        out.push(l);
    }
    Ok(out)
}

// ---------------------------------------------------------------- the depth rule

/// The height where the chains of `a` and `b` meet (their highest common block), if they share their lowest block.
pub fn fork_height<T: BlockTree + ?Sized>(tree: &T, a: &Checkpoint, b: &Checkpoint) -> Option<i64> {
    let low = 0;
    if tree.ancestor_at(&a.hash, low)? != tree.ancestor_at(&b.hash, low)? { return None; }
    let (mut lo, mut hi) = (low, a.height.min(b.height));
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if tree.ancestor_at(&a.hash, mid) == tree.ancestor_at(&b.hash, mid) { lo = mid; } else { hi = mid - 1; }
    }
    Some(lo)
}
/// The chains of `a` and `b` share their block at `height` (they fork at or above it). A height below the lowest block counts
/// as shared; a height above either block does not.
pub fn share_block_at<T: BlockTree + ?Sized>(tree: &T, a: &Checkpoint, b: &Checkpoint, height: i64) -> bool {
    if height <= 0 { return true; }
    match (tree.ancestor_at(&a.hash, height), tree.ancestor_at(&b.hash, height)) { (Some(x), Some(y)) => x == y, _ => false }
}
/// The depth rule (fork choice from finalityV2Height on): may a node whose current tip has branch state `current` switch to
/// the chain of `candidate` (whose branch state is `candidate_state`)? Never to a chain without the current branch's highest
/// final F. Below tip - E (the candidate does not share the current chain's block at tip - E) only when the candidate is
/// better in finality without RECOVERY: its highest final is above F and none of its finals above F is RECOVERY. That is
/// what lets the side of a partition longer than E that did not finalize follow the side that did, once it has the other side's
/// blocks; a running node does not load a fork deeper than stateDepth (`sync_chain`, `Chain::prune_tree`). `allow_deep`: the operator
/// override (`--allow-deep-reorg`), which lifts all of it.
pub fn reorg_allowed<T: BlockTree + ?Sized>(tree: &T, current: &BranchState, candidate: &Checkpoint, candidate_state: &BranchState, rules: &Rules, allow_deep: bool) -> bool {
    if allow_deep { return true; }
    let f = current.highest_final();
    if !tree.is_ancestor_or_self(&f, candidate) { return false; }
    if share_block_at(tree, &current.tip, candidate, current.tip.height - rules.epoch_blocks) { return true; }
    candidate_state.highest_final().height > f.height && candidate_state.marks().range(f.height + 1..).all(|(_, m)| !m.recovery)
}

// ---------------------------------------------------------------- the honest member

/// The honest fork choice (one function for the node and the simulator). `leaves` are the known leaf blocks with their branch
/// states, `work` the total work of a block, `ours` the branch of the tip the node is on.
/// - Conflicting finals are settled first (`resolve_conflicts`, the halt rule): a branch it ignores takes no further part; Err means
///   the node stops voting and producing blocks (CONFLICTING FINALITY).
/// - F = the highest final checkpoint of the remaining leaves.
/// - Only leaves whose chain contains F (never switch to a branch without the final block).
/// - J = the highest justified checkpoint of those leaves (the honest source).
/// - Tip = the heaviest of those leaves whose OWN state has J justified (ties: smaller hash). A branch that merely contains
///   the block J may never be able to justify it (its voters may already have other votes at that height there), and votes
///   from J would not count on it.
pub fn honest_fork_choice<T: BlockTree + ?Sized>(tree: &T, leaves: &[(Checkpoint, &BranchState)], work: &dyn Fn(&Checkpoint) -> f64, ours: Option<&Ours>) -> Result<Option<(usize, Checkpoint)>, Box<Conflict>> {
    honest_fork_choice_among(tree, leaves, work, &|_| true, ours)
}
/// `honest_fork_choice` where only the leaves for which `eligible(i)` holds can be chosen (a node's depth rule, its V1 final);
/// conflicting finals are still looked for among ALL leaves. This is the one fork choice of a node: tip, next block, votes.
/// Ok(None): no leaf that is not ignored is eligible.
pub fn honest_fork_choice_among<T: BlockTree + ?Sized>(tree: &T, leaves: &[(Checkpoint, &BranchState)], work: &dyn Fn(&Checkpoint) -> f64, eligible: &dyn Fn(usize) -> bool, ours: Option<&Ours>) -> Result<Option<(usize, Checkpoint)>, Box<Conflict>> {
    let ignored: BTreeSet<usize> = resolve_conflicts(tree, leaves, ours)?.into_iter().map(|(i, _)| i).collect();
    let ok: Vec<usize> = (0..leaves.len()).filter(|i| !ignored.contains(i) && eligible(*i)).collect();
    let fin = match ok.iter().map(|i| leaves[*i].1.highest_final()).max_by(higher) { Some(f) => f, None => return Ok(None) };
    let cands: Vec<usize> = ok.into_iter().filter(|i| tree.is_ancestor_or_self(&fin, &leaves[*i].0)).collect();
    let j = cands.iter().map(|i| leaves[*i].1.highest_justified()).max_by(higher).unwrap();
    let tip = cands.into_iter().filter(|i| leaves[*i].1.at(&leaves[*i].1.justified, &j))
        .max_by(|a, b| work(&leaves[*a].0).total_cmp(&work(&leaves[*b].0)).then(leaves[*b].0.hash.cmp(&leaves[*a].0.hash))).unwrap();
    Ok(Some((tip, j)))
}
/// by height, ties: the smaller hash is higher
fn higher(a: &Checkpoint, b: &Checkpoint) -> std::cmp::Ordering { a.height.cmp(&b.height).then(b.hash.cmp(&a.hash)) }

// ---------------------------------------------------------------- the halt rule (conflicting finals)

/// One side of a conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Side {
    /// the branch's tip when the conflict was judged
    pub tip: Checkpoint,
    /// its LOWEST final above the fork, and how that one became final
    pub first_final: Checkpoint,
    pub mark: FinalMark,
    /// the block that decided it. Every descendant of this block has the same first final with the same mark.
    pub decided: Checkpoint,
}
/// The four cases, by whether the first final above the fork is RECOVERY on our side and on the other side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictCase {
    /// the fork lies below a final of ours that was decided more than W ago: not judged at all; the branch is refused, the node goes on
    Settled,
    /// only the other side: the other branch is ignored, the node goes on
    OnlyTheirs,
    /// neither: more than 1/3 of a common epoch set signed slashable votes; halt
    Neither,
    /// both: no guarantee covers either side; halt
    Both,
    /// only ours: the other side has the guarantee and ours has not; halt, an operator decides
    OnlyOurs,
}
impl ConflictCase {
    pub fn halts(self) -> bool { !matches!(self, ConflictCase::OnlyTheirs | ConflictCase::Settled) }
    pub fn text(self) -> &'static str {
        match self {
            ConflictCase::Settled => "the fork lies below a final of this node that was decided more than W = 2 epochs ago, which is not revisited (the way around is --finality-checkpoint)",
            ConflictCase::OnlyTheirs => "only the other branch went through RECOVERY",
            ConflictCase::Neither => "neither branch went through RECOVERY: more than 1/3 of a member set signed conflicting votes",
            ConflictCase::Both => "both branches went through RECOVERY",
            ConflictCase::OnlyOurs => "only this node's branch went through RECOVERY",
        }
    }
}
/// Two branches with conflicting finals. `fork`: the height of their highest common block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict { pub fork: i64, pub ours: Side, pub theirs: Side, pub case: ConflictCase }

/// the height of the highest common block of two chains, walking down from both (so it costs the depth of the fork)
fn fork_below<T: BlockTree + ?Sized>(tree: &T, a: &Checkpoint, b: &Checkpoint) -> Option<i64> {
    let mut h = a.height.min(b.height);
    let (mut x, mut y) = (tree.ancestor_at(&a.hash, h)?, tree.ancestor_at(&b.hash, h)?);
    while x != y { x = tree.parent(x)?; y = tree.parent(y)?; h -= 1; }
    Some(h)
}
/// The node's own side for the halt rule: the branch of its tip and the highest final on it that was decided more than W ago
/// (`BranchState::final_decided_by`).
#[derive(Clone, Copy)]
pub struct Ours<'a> { pub branch: &'a BranchState, pub settled: Option<&'a Checkpoint> }
impl BranchState {
    /// The highest final that a block at or below `height` decided
    pub fn final_decided_by(&self, height: i64) -> Option<Checkpoint> {
        let mut found: Option<(Checkpoint, i64)> = None;
        for e in self.events() {
            let (c, m) = match e { Event::Final(c, m) if m.decided_at <= height => (c, m), _ => continue };
            match &found { Some((_, d)) if m.decided_at < *d => break, Some((f, _)) if f.height >= c.height => {} _ => found = Some((c.clone(), m.decided_at)) }
        }
        found.map(|x| x.0)
    }
    /// The lowest final above `height`, with its mark. Once it exists it stays the same on every extension of the branch: a later
    /// block finalizes only checkpoints at or above the highest final (links with a target at or below it never count).
    pub fn first_final_above(&self, height: i64) -> Option<(Checkpoint, FinalMark)> {
        let mut found: Option<(Checkpoint, FinalMark)> = None;
        let mut last_block: Option<i64> = None;
        for e in self.events() {
            let (c, m) = match e { Event::Final(c, m) => (c, m), _ => continue };
            // newest first: blocks before the one that decided a final at or below `height` decided nothing above it
            if last_block.map_or(false, |b| m.decided_at < b) { break; }
            if c.height <= height { last_block.get_or_insert(m.decided_at); }
            else if found.as_ref().map_or(true, |(f, _)| c.height < f.height) { found = Some((c.clone(), *m)); }
        }
        found
    }
    fn side<T: BlockTree + ?Sized>(&self, tree: &T, fork: i64) -> Option<Side> {
        let (first_final, mark) = self.first_final_above(fork)?;
        let decided = Checkpoint::new(mark.decided_at, tree.ancestor_at(&self.tip.hash, mark.decided_at)?);
        Some(Side { tip: self.tip.clone(), first_final, mark, decided })
    }
}
/// Judges two branches whose highest finals conflict (None if they do not).
///
/// Each branch is judged by its LOWEST final above the fork and by nothing after it. The safety argument (module doc) uses the marks of
/// exactly those two finals: if neither is RECOVERY, more than 1/3 of a common epoch set signed slashable votes, whatever either branch
/// does later. "Any RECOVERY after the fork" would be a different rule: a branch could change its own verdict by stalling later, and one
/// public RECOVERY would change the verdict on every older fork (tests/halt_rule.rs). The first finals and their marks are the same for every
/// later tip of both branches, so WITHIN W this verdict does not depend on when a node looks. `resolve_conflicts` asks for it only within W:
/// once our first final above the fork was decided more than W ago, the branch is refused instead (`Ours::settled`). Near that limit two
/// nodes can end differently, because their clocks, their tips and the moment they see the branch differ: one halts, the other warns.
pub fn judge_conflict<T: BlockTree + ?Sized>(tree: &T, ours: &BranchState, theirs: &BranchState) -> Option<Conflict> {
    if !conflicting(tree, &ours.highest_final(), &theirs.highest_final()) { return None; }
    let fork = fork_below(tree, &ours.highest_final(), &theirs.highest_final())?;
    let (a, b) = (ours.side(tree, fork)?, theirs.side(tree, fork)?);
    let case = match (a.mark.recovery, b.mark.recovery) {
        (false, true) => ConflictCase::OnlyTheirs,
        (false, false) => ConflictCase::Neither,
        (true, true) => ConflictCase::Both,
        (true, false) => ConflictCase::OnlyOurs,
    };
    Some(Conflict { fork, ours: a, theirs: b, case })
}
/// The halt rule over all known leaves. Ok: the leaves to ignore, each with its conflict. Err: the conflict that halts the node.
/// A node never revisits a final older than W; conflicts within W are judged by the halt rule (`judge_conflict`).
/// Every leaf is compared with `ours` first. Two other leaves can conflict with each other while our tip has no final above their fork
/// yet: the side our tip lies on counts as ours; if it lies on neither, a branch that alone went through RECOVERY is ignored and
/// anything else halts. Work plays no part.
pub fn resolve_conflicts<T: BlockTree + ?Sized>(tree: &T, leaves: &[(Checkpoint, &BranchState)], ours: Option<&Ours>) -> Result<Vec<(usize, Conflict)>, Box<Conflict>> {
    let mut out: Vec<(usize, Conflict)> = Vec::new();
    let mut left: Vec<usize> = Vec::new();
    for (i, (_, s)) in leaves.iter().enumerate() {
        let judged = ours.and_then(|o| judge_conflict(tree, o.branch, s).map(|mut c| {
            if o.settled.as_ref().map_or(false, |f| f.height > c.fork) { c.case = ConflictCase::Settled; }
            c
        }));
        match judged {
            None => left.push(i),
            Some(c) if c.case.halts() => return Err(Box::new(c)),
            Some(c) => out.push((i, c)),
        }
    }
    while let Some(&top) = left.iter().max_by(|a, b| higher(&leaves[**a].1.highest_final(), &leaves[**b].1.highest_final())) {
        let (i, c) = match left.iter().find_map(|i| judge_conflict(tree, leaves[top].1, leaves[*i].1).map(|c| (*i, c))) { Some(x) => x, None => break };
        let on_side = |x: &Checkpoint| ours.map_or(false, |o| o.branch.tip.height > c.fork && tree.ancestor_at(&o.branch.tip.hash, c.fork + 1) == tree.ancestor_at(&x.hash, c.fork + 1));
        // which one counts as ours: the one our tip lies on, otherwise the one that did not go through RECOVERY
        let (mine, other) = if on_side(&c.ours.tip) { (top, i) } else if on_side(&c.theirs.tip) { (i, top) } else if c.case == ConflictCase::OnlyOurs { (i, top) } else { (top, i) };
        let c = judge_conflict(tree, leaves[mine].1, leaves[other].1).expect("the same pair");
        if c.case.halts() { return Err(Box::new(c)); }
        left.retain(|x| *x != other);
        out.push((other, c));
    }
    Ok(out)
}
/// At most one piece of slashing evidence per voter (`find_evidence` finds every pair; a long conflict has far too many).
pub fn evidence_per_voter<'a, I: IntoIterator<Item = &'a Vote>>(votes: I) -> Vec<Evidence> {
    let mut by_voter: BTreeMap<&str, BTreeSet<&Vote>> = BTreeMap::new();
    for v in votes { by_voter.entry(v.voter.as_str()).or_default().insert(v); }
    let one = |l: &BTreeSet<&Vote>| -> Option<Evidence> {
        let mut roots: BTreeMap<&str, Vec<&Vote>> = BTreeMap::new();
        for v in l { roots.entry(&*v.link.root).or_default().push(v); }
        roots.into_values().find_map(|mut l| {
            let mut at: BTreeMap<i64, &Vote> = BTreeMap::new();
            for v in &l { match at.get(&v.link.target.height) { Some(o) if o.link != v.link => return Some(Evidence { first: (*o).clone(), second: (*v).clone() }), _ => { at.insert(v.link.target.height, v); } } }
            // a surround: among the votes with a lower source, the highest target is above this vote's target
            l.sort_by_key(|v| v.link.source.height);
            let (mut outer, mut i): (Option<&Vote>, usize) = (None, 0);
            while i < l.len() {
                let same = l[i..].iter().take_while(|v| v.link.source.height == l[i].link.source.height).count();
                for v in &l[i..i + same] { if let Some(o) = outer.filter(|o| surrounds(&o.link, &v.link)) { return Some(Evidence { first: o.clone(), second: (*v).clone() }); } }
                outer = l[i..i + same].iter().copied().chain(outer).max_by_key(|v| v.link.target.height);
                i += same;
            }
            None
        })
    };
    by_voter.values().filter_map(one).collect()
}
/// The honest vote for a fork-choice result on the chain with root `root`: (J -> tip), only if the tip is above J and above every target height the member
/// has voted for (one vote per target height), and the vote forms no slashable pair with the member's own votes (an honest
/// member never surrounds its own votes). The member must write the vote to its vote log (fsync) before sending it.
pub fn honest_vote(root: &str, own: &[Link], tip: &Checkpoint, source: &Checkpoint) -> Option<Link> {
    if source.height >= tip.height || own.iter().any(|o| o.target.height >= tip.height) { return None; }
    let link = Link::new(root, source.clone(), tip.clone());
    if own.iter().any(|o| is_slashable(o, &link)) { return None; }
    Some(link)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A chain's history has several entries per block. Releasing it must not need stack for each of them: a deep resync that fails drops a
    /// whole chain on a thread of its own, and a stack overflow there ends the process.
    #[test]
    fn a_long_history_is_released_without_recursion() {
        let c = Checkpoint::new(1, "0");
        let mark = FinalMark { recovery: false, decided_at: 1 };
        let mut h: Option<Arc<History>> = None;
        for _ in 0..1_000_000 { h = Some(Arc::new(History { event: Event::Final(c.clone(), mark), prev: h })); }
        // a second owner of the older half, as two states of one chain share it
        let mut shared = h.clone();
        for _ in 0..500_000 { shared = shared.unwrap().prev.clone(); }
        std::thread::Builder::new().stack_size(128 * 1024).spawn(move || drop(h)).unwrap().join().unwrap();
        let mut n = 0;
        let mut cur = shared.as_deref();
        while let Some(x) = cur { n += 1; cur = x.prev.as_deref(); }
        assert_eq!(n, 500_000, "what somebody still holds stays whole");
        std::thread::Builder::new().stack_size(128 * 1024).spawn(move || drop(shared)).unwrap().join().unwrap();
    }
}

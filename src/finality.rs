//! Block finality, version 4 (rules key `finalityV2Height`, CONSENSUS-FIXES.md section 4): Casper-FFG-style finality where
//! every block is a checkpoint and the member set changes per EPOCH of `finalityEpochBlocks` (E) blocks. NOT wired into `Chain`
//! or the node yet: nothing here is called by `add_block`, `apply_tx` or the node, so chains without `finalityV2Height` behave
//! exactly as before.
//!
//! - A vote is the text `kilit2|<h_t>|<t>|<h_s>|<s>` signed (ed25519) by a member: source s at height h_s, target t at height h_t.
//! - Epochs: `epoch_of(h) = floor(h / E)`. The set of epoch e, S(e), is computed from the state of the block at the snapshot
//!   height `snapshot_height(e) = max((e - 1) * E, start height)` on the same chain: candidates (score), minus exclusions
//!   (`kanit`), minus members with no `oy` record in the L blocks ending at the snapshot (inactivity), and the change from S(e - 1)
//!   is limited to delta joins and delta leaves (`next_epoch_set`; the excess waits for later epochs, in address order).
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
//!
//! Proof sketch (CONSENSUS-FIXES.md section 4). Let f be the fork height, A the lowest final above f on either branch, B the
//! lowest final above f on the other, h_A <= h_B, neither branch with a RECOVERY finalization decided after f.
//! It does NOT assume the branches agree on finals at or below f (votes for shared blocks can sit in post-fork blocks a miner
//! withholds). It uses only: A's own previous final P_A is <= f (A is the lowest above f) and h_A - P_A < E (not RECOVERY), so
//! h_A < f + E and the snapshots of epoch(h_A) and epoch(h_A + 1) are at or below f: both branches have the same sets there.
//! Every slashable pair of the FFG case analysis falls in those epochs: a double vote at h_A or h_A + 1, or a link of B's
//! canonical justification chain surrounding (A -> A'), which spans epoch(h_A + 1) and, not being an escape link (B is not
//! RECOVERY), counts its set. Two supermajorities of one set share more than 1/3 of it.
use crate::chain::{scores, sig_valid, Config, State, THRESHOLD};
use std::collections::{BTreeMap, BTreeSet};

/// first field of a vote text
pub const VOTE_TAG: &str = "kilit2";

/// A checkpoint: a block (every block is one), by height and hash.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Checkpoint { pub height: i64, pub hash: String }
impl Checkpoint {
    pub fn new(height: i64, hash: &str) -> Checkpoint { Checkpoint { height, hash: hash.to_string() } }
}

/// A link (source -> target), the content of a vote.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Link { pub source: Checkpoint, pub target: Checkpoint }

/// a block hash in a vote text: 64 lowercase hex characters
fn hash_ok(s: &str) -> bool { s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) }
/// a height in a vote text: canonical decimal (digits only, no sign, no leading zero), at most 15 digits
fn height_of(s: &str) -> Option<i64> {
    if s.is_empty() || s.len() > 15 || !s.bytes().all(|c| c.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) { return None; }
    s.parse().ok()
}

impl Link {
    pub fn new(source: Checkpoint, target: Checkpoint) -> Link { Link { source, target } }
    /// The signed text: `kilit2|h_t|t|h_s|s`.
    pub fn text(&self) -> String {
        format!("{}|{}|{}|{}|{}", VOTE_TAG, self.target.height, self.target.hash, self.source.height, self.source.hash)
    }
    /// Reads a vote text. Only the canonical form is accepted (so `parse(x).text() == x`): five fields, the tag, canonical
    /// heights, 64-hex hashes, and h_t > h_s (a vote whose target is not above its source can never count and is refused).
    pub fn parse(text: &str) -> Option<Link> {
        let f: Vec<&str> = text.split('|').collect();
        if f.len() != 5 || f[0] != VOTE_TAG || !hash_ok(f[2]) || !hash_ok(f[4]) { return None; }
        let (ht, hs) = (height_of(f[1])?, height_of(f[3])?);
        if ht <= hs { return None; }
        Some(Link { source: Checkpoint::new(hs, f[4]), target: Checkpoint::new(ht, f[2]) })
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
/// the two votes of one member form slashing evidence
pub fn is_slashable(a: &Link, b: &Link) -> bool { is_double(a, b) || surrounds(a, b) || surrounds(b, a) }

/// `kanit`: two signed votes of one member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence { pub first: Vote, pub second: Vote }
impl Evidence {
    pub fn voter(&self) -> &str { &self.first.voter }
}
/// Branch-independent check of evidence: one voter, both signatures valid, and the two links slashable. Only the two signed
/// texts are looked at; whether the sources are justified or the blocks exist on any branch is NOT asked.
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
pub fn candidates(d: &State, config: &Config) -> MemberSet {
    MemberSet(scores(d, config, "mesaj").into_iter().filter(|(_, p)| *p >= THRESHOLD).map(|(a, _)| a).collect())
}
/// The epoch of a block height: floor(h / E).
pub fn epoch_of(height: i64, epoch_blocks: i64) -> i64 { height.div_euclid(epoch_blocks) }
/// The snapshot height of an epoch: (e - 1) * E, but never below the start block (the first epochs after activation use the
/// start block, which every branch shares and which is final).
pub fn snapshot_height(epoch: i64, epoch_blocks: i64, start_height: i64) -> i64 { ((epoch - 1) * epoch_blocks).max(start_height) }
/// delta: how many members may join, and how many leave, from a set of `prev_len` members to the next epoch's set
pub fn change_limit(prev_len: usize, rules: &Rules) -> usize {
    ((prev_len as i64 * rules.change_bps / 10_000).max(rules.change_min)).max(0) as usize
}
/// The wanted set at a snapshot: candidates minus excluded identities (`kanit` on the chain up to the snapshot) minus
/// candidates with no `oy` record in the L blocks ending at the snapshot (heights snapshot-L+1 ..= snapshot). The inactivity
/// part applies only once that window lies wholly after the start block. Every candidate is judged, members and non-members
/// alike: a candidate that is not (yet) a member votes too, and its records are valid as activity (`extend_with`), so a
/// newcomer joins once it has voted and a member removed for inactivity stays out until it votes again.
pub fn wanted_set(candidates: &MemberSet, excluded: &BTreeSet<String>, last_vote: &BTreeMap<String, i64>, snapshot: i64, start_height: i64, rules: &Rules) -> MemberSet {
    let l = rules.inactivity_blocks;
    let check_inactive = snapshot - l >= start_height;
    MemberSet(candidates.0.iter().filter(|a| !excluded.contains(*a)
        && !(check_inactive && last_vote.get(*a).map_or(true, |&h| h <= snapshot - l))).cloned().collect())
}
/// S(e) from S(e - 1) and the wanted set at the snapshot of e: at most delta of S(e - 1) \ wanted leave and at most delta of
/// wanted \ S(e - 1) join, each in address order; the rest waits (it is still wanted at later snapshots, or not).
pub fn next_epoch_set(prev: &MemberSet, wanted: &MemberSet, rules: &Rules) -> MemberSet {
    let delta = change_limit(prev.len(), rules);
    let leave: Vec<&String> = prev.0.iter().filter(|a| !wanted.contains(a)).take(delta).collect();
    let join: Vec<&String> = wanted.0.iter().filter(|a| !prev.contains(a)).take(delta).collect();
    let mut s = prev.0.clone();
    for a in leave { s.remove(a); }
    for a in join { s.insert(a.clone()); }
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
    /// E: `finalityEpochBlocks`
    pub epoch_blocks: i64,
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
            epoch_blocks: config.param("finalityEpochBlocks", height),
            inactivity_blocks: config.param("finalityInactivityBlocks", height),
            min_members: config.param("finalityMinMembers", height) as usize,
            change_bps: config.param("finalityChangeBps", height),
            change_min: config.param("finalityChangeMin", height),
            span_epochs: config.param("finalitySpanEpochs", height),
            activity_per_block: config.param("finalityActivityPerBlock", height) as usize,
            checks: Checks::ALL,
        }
    }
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

/// Justified and final checkpoints of ONE branch, as a function of its blocks from the start block (H - 1) up to `tip`.
/// Every justified and final checkpoint of a branch lies on the branch, so both are kept by height.
#[derive(Clone, Debug)]
pub struct BranchState {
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
    tally: BTreeMap<Link, BTreeSet<String>>,
    /// links that passed (their effect is permanent)
    counted: BTreeSet<Link>,
    /// (voter, target height) of every `oy` record on the branch
    voted: BTreeSet<(String, i64)>,
    /// (voter, epoch of the carrying block) of every activity record on the branch
    activity: BTreeSet<(String, i64)>,
    /// voter -> height of the last block of the branch with an `oy` record of the voter (inactivity at the next snapshot)
    last_vote: BTreeMap<String, i64>,
    /// height of the last block at which a new checkpoint became final (the start block's height at first)
    last_finality_block: i64,
    /// identities with a `kanit` record on the branch (excluded at the next snapshot)
    evidence: BTreeSet<String>,
    /// version 3 only (diagnostics): a link was counted while the old inactivity rule had removed someone
    pub inactivity_used: bool,
    /// the first link this branch counted through the span escape (span > K, target set only), and the block that counted it
    pub first_escape: Option<(Link, i64)>,
}

/// The member set behind a checkpoint. In version 4 (consensus) the checkpoint is a SNAPSHOT block and the value is S(e) of
/// the epoch whose snapshot it is (the caller computes S(e) with `wanted_set` and `next_epoch_set` along the chain).
/// With `Checks::finality_sets` (version 3, tests only) the checkpoint is a final block X and the value is M(X).
pub type Sets<'a> = dyn Fn(&Checkpoint) -> MemberSet + 'a;
/// Is an address a candidate (score above the threshold) in the state of the carrier's parent. A candidate's `oy` record is
/// valid even when it is in none of the link's sets: an activity record, counted only for the inactivity rule.
pub type Candidates<'a> = dyn Fn(&str) -> bool + 'a;

impl BranchState {
    /// At activation: the start block (height finalityV2Height - 1) is justified and final (not RECOVERY).
    pub fn start(start: Checkpoint) -> BranchState {
        let mut justified = BTreeMap::new();
        justified.insert(start.height, start.hash.clone());
        let mut marks = BTreeMap::new();
        marks.insert(start.height, FinalMark { recovery: false, decided_at: start.height });
        BranchState {
            tip: start.clone(), justified: justified.clone(), finals: justified, marks, justified_by: BTreeMap::new(), tally: BTreeMap::new(),
            counted: BTreeSet::new(), voted: BTreeSet::new(), activity: BTreeSet::new(), last_vote: BTreeMap::new(), last_finality_block: start.height,
            evidence: BTreeSet::new(), inactivity_used: false, first_escape: None, start,
        }
    }
    fn at(&self, m: &BTreeMap<i64, String>, cp: &Checkpoint) -> bool { m.get(&cp.height) == Some(&cp.hash) }
    pub fn is_justified(&self, cp: &Checkpoint) -> bool { self.at(&self.justified, cp) }
    pub fn is_final(&self, cp: &Checkpoint) -> bool { self.at(&self.finals, cp) }
    pub fn justified(&self) -> Vec<Checkpoint> { self.justified.iter().map(|(h, x)| Checkpoint::new(*h, x)).collect() }
    pub fn finals(&self) -> Vec<Checkpoint> { self.finals.iter().map(|(h, x)| Checkpoint::new(*h, x)).collect() }
    pub fn highest_justified(&self) -> Checkpoint { let (h, x) = self.justified.iter().next_back().unwrap(); Checkpoint::new(*h, x) }
    pub fn highest_final(&self) -> Checkpoint { let (h, x) = self.finals.iter().next_back().unwrap(); Checkpoint::new(*h, x) }
    /// how the final checkpoint at `height` became final (None if no final checkpoint there)
    pub fn mark(&self, height: i64) -> Option<FinalMark> { self.marks.get(&height).copied() }
    pub fn marks(&self) -> &BTreeMap<i64, FinalMark> { &self.marks }
    /// a RECOVERY finalization decided in a block above `height` on this branch (for a fork after `height`)
    pub fn recovery_after(&self, height: i64) -> bool { self.marks.values().any(|m| m.recovery && m.decided_at > height) }
    /// the first counted link that justified the checkpoint at `height`, and whether it went through the span escape
    pub fn justification(&self, height: i64) -> Option<&(Link, bool)> { self.justified_by.get(&height) }
    /// What to show for the block at `height` of this branch: Open above the highest final; otherwise Final or Recovery by the
    /// mark of the first final checkpoint at or above it. So a RECOVERY final R and the blocks it finalized (back to the final
    /// before it) stay "recovery"; the blocks above R become "kilit" once the next non-RECOVERY final covers them.
    pub fn lock(&self, height: i64) -> Lock {
        match self.marks.range(height..).next() {
            None => Lock::Open,
            Some((_, m)) => if m.recovery { Lock::Recovery } else { Lock::Final },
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
    /// all member votes of the branch's `oy` records, per link
    pub fn tally(&self) -> &BTreeMap<Link, BTreeSet<String>> { &self.tally }

    /// the snapshot block of the epoch of `height`, on the chain of `on` (a block at or above `height`)
    fn snapshot<T: BlockTree + ?Sized>(&self, tree: &T, on: &str, height: i64, rules: &Rules) -> Option<Checkpoint> {
        let h = snapshot_height(epoch_of(height, rules.epoch_blocks), rules.epoch_blocks, self.start.height);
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
        let (es, et) = (epoch_of(s.height, rules.epoch_blocks), epoch_of(t.height, rules.epoch_blocks));
        let set_of = |e: i64| {
            let h = snapshot_height(e, rules.epoch_blocks, self.start.height);
            tree.ancestor_at(&t.hash, h).map(|x| sets(&Checkpoint::new(h, x)))
        };
        let epochs: Vec<i64> = if rules.checks.span {
            if et - es + 1 > rules.span_epochs { return (set_of(et).into_iter().collect(), true); }
            (es..=et).collect()
        } else if rules.checks.source_epoch && es != et { vec![et, es] } else { vec![et] };
        (epochs.into_iter().filter_map(set_of).collect(), false)
    }

    /// Rules of one `oy` record in the block `carrier` (whose parent is `self.tip`). Any failure makes the block invalid.
    /// - the signature is valid;
    /// - the target is a strict ancestor of the carrier, and the heights in the text are the real heights;
    /// - the source is an ancestor of the target at or above the start block;
    /// - no earlier record on the branch (or in this block) of the same voter for the same target height;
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
        if !v.sig_ok() { return Err("oy-signature"); }
        let (s, t) = (&v.link.source, &v.link.target);
        if t.height >= carrier.height || tree.ancestor_at(&carrier.hash, t.height) != Some(t.hash.as_str()) { return Err("oy-target"); }
        if s.height < self.start.height || tree.ancestor_at(&t.hash, s.height) != Some(s.hash.as_str()) { return Err("oy-source"); }
        if self.voted.contains(&(v.voter.clone(), t.height)) { return Err("oy-repeat"); }
        let mut both = *rules;
        both.checks.source_epoch = true;
        if self.link_sets(tree, &v.link, sets, &both).0.iter().any(|m| m.contains(&v.voter)) { return Ok(false); }
        if !candidate(&v.voter) { return Err("oy-member"); }
        if self.evidence.contains(&v.voter) { return Err("oy-excluded"); }
        if self.activity.contains(&(v.voter.clone(), epoch_of(carrier.height, rules.epoch_blocks))) { return Err("oy-activity-repeat"); }
        Ok(true)
    }
    /// Rules of one `kanit` record in `carrier`: the evidence itself (`check_evidence`, branch-independent), once per identity on
    /// the branch, and the voter is a member of the set of the carrier's epoch or of a vote source's epoch (sources on this branch).
    pub fn check_evidence_record<T: BlockTree + ?Sized>(&self, tree: &T, carrier: &Checkpoint, e: &Evidence, sets: &Sets, rules: &Rules) -> Result<(), &'static str> {
        check_evidence(e)?;
        let voter = e.voter();
        if self.evidence.contains(voter) { return Err("kanit-repeat"); }
        let mut heights = vec![carrier.height];
        for v in [&e.first, &e.second] {
            let s = &v.link.source;
            if s.height >= self.start.height && s.height < carrier.height && tree.ancestor_at(&carrier.hash, s.height) == Some(s.hash.as_str()) { heights.push(s.height); }
        }
        let member = heights.iter().any(|&h| {
            if rules.checks.finality_sets { sets(&self.f1(h)).contains(voter) || sets(&self.f2(h)).contains(voter) }
            else { self.snapshot(tree, &carrier.hash, h, rules).map_or(false, |c| sets(&c).contains(voter)) }
        });
        if member { Ok(()) } else { Err("kanit-member") }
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
        if tree.parent(&block.hash) != Some(self.tip.hash.as_str()) || block.height != self.tip.height + 1 { return Err("parent"); }
        let mut st = self.clone();
        st.tip = block.clone();
        let mut touched = BTreeSet::new();
        let mut activity = 0usize;
        for v in votes {
            let is_activity = st.check_vote_with(tree, block, v, sets, rules, candidate)?;
            if is_activity { activity += 1; if activity > rules.activity_per_block { return Err("oy-activity-limit"); } }
            st.add_vote(v, block.height, is_activity, rules);
            if !is_activity { touched.insert(v.link.clone()); }
        }
        for e in evidence {
            st.check_evidence_record(tree, block, e, sets, rules)?;
            st.evidence.insert(e.voter().to_string());
        }
        st.settle(tree, block.height, sets, rules, touched);
        Ok(st)
    }
    /// Like `extend`, but records that break a rule are left out instead of invalidating the block (what a miner does when
    /// choosing records to include). Returns the state and the records that were included.
    pub fn extend_filtered<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules) -> Result<(BranchState, Vec<Vote>, Vec<Evidence>), &'static str> {
        self.extend_filtered_with(tree, block, votes, evidence, sets, rules, &|_| false)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn extend_filtered_with<T: BlockTree + ?Sized>(&self, tree: &T, block: &Checkpoint, votes: &[Vote], evidence: &[Evidence], sets: &Sets, rules: &Rules, candidate: &Candidates) -> Result<(BranchState, Vec<Vote>, Vec<Evidence>), &'static str> {
        if tree.parent(&block.hash) != Some(self.tip.hash.as_str()) || block.height != self.tip.height + 1 { return Err("parent"); }
        let mut st = self.clone();
        st.tip = block.clone();
        let (mut vin, mut ein) = (Vec::new(), Vec::new());
        let mut touched = BTreeSet::new();
        let mut activity = 0usize;
        for v in votes {
            match st.check_vote_with(tree, block, v, sets, rules, candidate) {
                Ok(true) if activity >= rules.activity_per_block => {}
                Ok(is_activity) => {
                    if is_activity { activity += 1; } else { touched.insert(v.link.clone()); }
                    st.add_vote(v, block.height, is_activity, rules);
                    vin.push(v.clone());
                }
                Err(_) => {}
            }
        }
        for e in evidence { if st.check_evidence_record(tree, block, e, sets, rules).is_ok() { st.evidence.insert(e.voter().to_string()); ein.push(e.clone()); } }
        st.settle(tree, block.height, sets, rules, touched);
        Ok((st, vin, ein))
    }
    fn add_vote(&mut self, v: &Vote, h: i64, is_activity: bool, rules: &Rules) {
        self.voted.insert((v.voter.clone(), v.link.target.height));
        if is_activity { self.activity.insert((v.voter.clone(), epoch_of(h, rules.epoch_blocks))); }
        else { self.tally.entry(v.link.clone()).or_default().insert(v.voter.clone()); }
        self.last_vote.insert(v.voter.clone(), h);
    }
    /// could (voter, target height) still enter this branch
    pub fn has_voted(&self, voter: &str, target_height: i64) -> bool { self.voted.contains(&(voter.to_string(), target_height)) }

    /// version 3 only: is `voter` removed by the old inactivity rule at block height `h`
    fn inactive_v3(&self, voter: &str, h: i64, rules: &Rules) -> bool {
        rules.checks.finality_sets && h - self.last_finality_block >= rules.inactivity_blocks
            && self.last_vote.get(voter).map_or(true, |&b| b <= h - rules.inactivity_blocks)
    }
    /// does the set have a supermajority among `voters` (version 3: after the old inactivity rule)
    fn passes(&self, set: &MemberSet, voters: &BTreeSet<String>, h: i64, rules: &Rules) -> (bool, bool) {
        let effective: BTreeSet<&String> = set.0.iter().filter(|a| !self.inactive_v3(a, h, rules)).collect();
        let reduced = effective.len() < set.len();
        if effective.len() < rules.min_members.max(1) { return (false, reduced); }
        let n = effective.iter().filter(|a| voters.contains(**a)).count();
        (n * 3 > effective.len() * 2, reduced)
    }
    /// The mark of a checkpoint that becomes final now: RECOVERY if it is E or more blocks above the previous final of the
    /// branch, or if its justification chain down to that previous final went through the span escape.
    fn mark_for(&self, f: &Checkpoint, h: i64, rules: &Rules) -> FinalMark {
        let prev = self.finals.range(..f.height).next_back().map(|(x, _)| *x).unwrap_or(self.start.height);
        let mut escape = false;
        let mut cur = f.height;
        while let Some((l, esc)) = self.justified_by.get(&cur) {
            if *esc { escape = true; break; }
            if l.source.height <= prev { break; }
            cur = l.source.height;
        }
        FinalMark { recovery: rules.checks.stall_rule && (f.height - prev >= rules.epoch_blocks || escape), decided_at: h }
    }
    /// Counts links until nothing changes. Each round evaluates the pending links against the same snapshot (finals, justified)
    /// and then applies all that passed (justifications first, then finalizations), so the result does not depend on the
    /// order of links. In version 4 whether a link passes depends only on its voters, on its source being justified and on
    /// heights (its epoch sets are fixed for the branch, and the source bound only ever refuses more), so a round looks only at
    /// links that got votes in this block or whose source was just justified. Version 3 (sets follow finality) looks at every link.
    fn settle<T: BlockTree + ?Sized>(&mut self, tree: &T, h: i64, sets: &Sets, rules: &Rules, touched: BTreeSet<Link>) {
        let mut todo: Vec<Link> = if rules.checks.finality_sets { self.tally.keys().cloned().collect() } else { touched.into_iter().collect() };
        loop {
            let mut passed: Vec<(Link, bool)> = Vec::new();
            for link in &todo {
                let voters = match self.tally.get(link) { Some(v) => v, None => continue };
                if self.counted.contains(link) || !self.is_justified(&link.source) { continue; }
                let (s, t) = (&link.source, &link.target);
                let finalizes = rules.checks.two_stage && t.height == s.height + 1 && !self.is_final(s);
                if self.is_justified(t) && !finalizes && rules.checks.two_stage { continue; }      // nothing left to gain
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
                if !self.is_justified(t) {
                    new_sources.push(t.clone());
                    self.justified.insert(t.height, t.hash.clone());
                    self.justified_by.insert(t.height, (link.clone(), *escape));
                }
            }
            for (link, _) in &passed {
                let (s, t) = (&link.source, &link.target);
                let new_final = if rules.checks.two_stage { (t.height == s.height + 1).then(|| s.clone()) } else { Some(t.clone()) };
                if let Some(f) = new_final {
                    if !self.is_final(&f) {
                        let m = self.mark_for(&f, h, rules);
                        self.finals.insert(f.height, f.hash.clone());
                        self.marks.insert(f.height, m);
                        self.last_finality_block = h;
                    }
                }
            }
            for (link, _) in passed { self.counted.insert(link); }
            todo = if rules.checks.finality_sets { self.tally.keys().cloned().collect() } else {
                let mut v = Vec::new();
                for src in &new_sources {
                    let lo = Link::new(src.clone(), Checkpoint::new(i64::MIN, ""));
                    let hi = Link::new(src.clone(), Checkpoint::new(i64::MAX, "~"));
                    v.extend(self.tally.range(lo..=hi).map(|(l, _)| l.clone()));
                }
                v
            };
        }
    }
}

// ---------------------------------------------------------------- the honest member

/// The honest fork choice (one function: the simulator uses it, and the node will). `leaves` are the known leaf blocks with
/// their branch states, `work` the total work of a block.
/// - F = the highest final checkpoint of all leaves. If some leaf's highest final conflicts with F, Err: two conflicting
///   finals are known; the node stops voting and producing blocks (CONFLICTING FINALITY).
/// - Only leaves whose chain contains F (never switch to a branch without the final block).
/// - J = the highest justified checkpoint of those leaves (the honest source).
/// - Tip = the heaviest of those leaves whose OWN state has J justified (ties: smaller hash). A branch that merely contains
///   the block J may never be able to justify it (its voters may already have other votes at that height there), and votes
///   from J would not count on it.
pub fn honest_fork_choice<T: BlockTree + ?Sized>(tree: &T, leaves: &[(Checkpoint, &BranchState)], work: &dyn Fn(&Checkpoint) -> f64) -> Result<(usize, Checkpoint), (Checkpoint, Checkpoint)> {
    let better = |a: &Checkpoint, b: &Checkpoint| a.height.cmp(&b.height).then(b.hash.cmp(&a.hash));
    let fin = leaves.iter().map(|(_, s)| s.highest_final()).max_by(|a, b| better(a, b)).expect("at least one leaf");
    if let Some((_, s)) = leaves.iter().find(|(_, s)| conflicting(tree, &fin, &s.highest_final())) { return Err((fin, s.highest_final())); }
    let cands: Vec<usize> = (0..leaves.len()).filter(|i| tree.is_ancestor_or_self(&fin, &leaves[*i].0)).collect();
    let j = cands.iter().map(|i| leaves[*i].1.highest_justified()).max_by(|a, b| better(a, b)).unwrap();
    let tip = cands.into_iter().filter(|i| leaves[*i].1.is_justified(&j))
        .max_by(|a, b| work(&leaves[*a].0).total_cmp(&work(&leaves[*b].0)).then(leaves[*b].0.hash.cmp(&leaves[*a].0.hash))).unwrap();
    Ok((tip, j))
}
/// The honest vote for a fork-choice result: (J -> tip), only if the tip is above J and above every target height the member
/// has voted for (one vote per target height), and the vote forms no slashable pair with the member's own votes (an honest
/// member never surrounds its own votes). The member must write the vote to its vote log (fsync) before sending it.
pub fn honest_vote(own: &[Link], tip: &Checkpoint, source: &Checkpoint) -> Option<Link> {
    if source.height >= tip.height || own.iter().any(|o| o.target.height >= tip.height) { return None; }
    let link = Link::new(source.clone(), tip.clone());
    if own.iter().any(|o| is_slashable(o, &link)) { return None; }
    Some(link)
}

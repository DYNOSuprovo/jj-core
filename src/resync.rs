//! Loading a fork deeper than `stateDepth` (finality v2 only): the engine. It runs beside the node, on its own thread and its own `Chain`:
//! nothing in the node's chain changes until a complete, verified branch is handed over (`Chain::attach`), and an attempt that ends in any other
//! way leaves nothing behind.
//!
//! One attempt (`attempt`):
//!   1. the peer's tip and the final it claims, from one answer;
//!   2. its blocks from the tip downward, until one that this node has stored (the fork point); every block must have the hash it was asked
//!      for and the next lower height; capped in blocks, bytes and time;
//!   3. the header chain: form, heights, times, required work and proof of work of every block, before any state work;
//!   4. the state at the fork point, rebuilt by replaying this node's own stored blocks from the root (their proof of work was checked when
//!      they were stored; everything else is checked again);
//!   5. the peer's blocks on top, fully verified, and then the claim: the claimed block must be final on that chain.
//! A block or claim that does not verify is the peer's lie (`Fail::Lie`); limits, timeouts, silence and a block from the future are not
//! (`Fail::Later`). What the branch means (follow, ignore, halt) is not decided here but by `judge_conflict` and `reorg_allowed` after `attach`.
use crate::chain::{block_hash, block_hash_legacy, Branch, Chain, Config, RX_EPOCH, RX_LAG, WINDOW};
use crate::finality::{BlockTree, Checkpoint};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct Limits { pub blocks: usize, pub bytes: usize, pub time: Duration }
impl Default for Limits {
    fn default() -> Self { Limits { blocks: 20_000, bytes: 256 * 1024 * 1024, time: Duration::from_secs(2 * 3600) } }
}
impl Limits {
    /// for a resync the operator asked for with --finality-checkpoint: ten times as much
    pub fn operator() -> Limits { let l = Limits::default(); Limits { blocks: l.blocks * 10, bytes: l.bytes * 10, time: l.time * 10 } }
}

/// The peer, over an authenticated channel
pub trait Source {
    /// the hash of its tip and the highest final it claims there, from one answer
    fn tip(&mut self) -> Option<(String, Option<Checkpoint>)>;
    /// blocks from `hash` downward, at least that one
    fn blocks(&mut self, hash: &str) -> Option<Vec<Value>>;
}
/// This node's stored chain, read while the node goes on working
pub trait Own {
    /// height of a stored block, and whether it lies on a branch the halt rule ignored
    fn known(&mut self, hash: &str) -> Option<(i64, bool)>;
    /// the stored blocks on the chain of `upto`, from height `from` on, lowest first; as many as fit in one answer, empty above `upto`
    fn chain(&mut self, upto: &str, from: i64) -> Option<Vec<Value>>;
    /// our settled final (`Chain::settled`): a fork below it is not looked at
    fn settled(&mut self) -> Option<Checkpoint>;
    /// the settled final that the chain of a stored block does not contain (`Chain::settled_fork`)
    fn settled_fork(&mut self, hash: &str) -> Option<Checkpoint>;
    /// the age of our highest final against a chain with this tip height, and W (`Chain::own_final_age`)
    fn final_age(&mut self, peer_tip: i64) -> Option<(i64, i64)>;
}
/// what the attempt is for
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goal {
    /// the peer claims a final this node cannot verify
    Claim,
    /// the operator named a block that is not stored (`--finality-checkpoint`): the peer's chain must contain it
    Checkpoint(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// the peer sent something that does not verify: it is dropped and remembered
    Lie(String),
    /// nothing is proven against the peer: it is asked again after a pause
    Later(String),
    /// the fork, or our own final, is older than W: nothing is wrong with the peer, but only the operator can decide
    TooOld(String),
}
/// A verified branch and what was found on the way
pub struct Verified { pub branch: Branch, pub fork: i64, pub tip: Checkpoint, pub claim: Option<Checkpoint> }

fn lie<T>(why: impl Into<String>) -> Result<T, Fail> { Err(Fail::Lie(why.into())) }
fn later<T>(why: impl Into<String>) -> Result<T, Fail> { Err(Fail::Later(why.into())) }
fn too_old<T>(why: impl Into<String>) -> Result<T, Fail> { Err(Fail::TooOld(why.into())) }
fn hash_of(b: &Value) -> &str { b["hash"].as_str().unwrap_or("") }
fn height_of(b: &Value) -> i64 { crate::chain::height_of(b).unwrap_or(-1) }

/// One attempt. `now`: the network clock (ms). `keep`: called with every block of the new chain from the root on, lowest first, as it is
/// verified (the node writes the new chain file with it); false stops the attempt. `stop`: set from outside to end it.
pub fn attempt(config: &Config, src: &mut dyn Source, own: &mut dyn Own, goal: &Goal, limits: &Limits, now: &dyn Fn() -> i64, stop: &AtomicBool, keep: &mut dyn FnMut(&Value) -> bool) -> Result<Verified, Fail> {
    let started = Instant::now();
    let go_on = || -> Result<(), Fail> {
        if stop.load(Ordering::SeqCst) { return later("stopped"); }
        if started.elapsed() > limits.time { return later("time limit"); }
        Ok(())
    };
    // 1. what the peer says
    let Some((tip, claim)) = src.tip() else { return later("no answer") };
    let claim = match goal { Goal::Claim => match claim { Some(c) => Some(c), None => return later("the peer claims no final now") }, Goal::Checkpoint(_) => None };

    // 2. its blocks, downward; without an order of the operator not below our settled final, so a fork that is too old costs little
    let settled = if *goal == Goal::Claim { own.settled() } else { None };
    let old_fork = |f: &Checkpoint| format!("it forks below our final block {}, which was decided more than W ago", f.height);
    let (mut side, mut bytes, mut want): (Vec<Value>, usize, String) = (Vec::new(), 0, tip.clone());
    let fork = loop {
        go_on()?;
        if let Some((h, ignored)) = own.known(&want) {
            if ignored { return lie("its chain is on an ignored branch"); }
            if *goal == Goal::Claim { if let Some(f) = own.settled_fork(&want) { return too_old(old_fork(&f)); } }
            break (want.clone(), h);
        }
        if side.last().map_or(false, |b| height_of(b) <= 1) { return lie("its chain does not meet ours"); }
        if let (Some(f), Some(b)) = (&settled, side.last()) { if height_of(b) <= f.height { return too_old(old_fork(f)); } }
        let Some(l) = src.blocks(&want) else { return later("blocks missing") };
        if l.is_empty() { return later("blocks missing"); }
        for b in l {
            if hash_of(&b) != want || (block_hash(&b) != want && block_hash_legacy(&b) != want) { return lie("a block without the hash it was asked for"); }
            if side.last().map_or(height_of(&b) < 1, |above| height_of(&b) != height_of(above) - 1) { return lie("heights do not go down by one"); }
            bytes += b.to_string().len();
            if side.len() >= limits.blocks || bytes > limits.bytes { return later(format!("over the limit of {} blocks or {} bytes", limits.blocks, limits.bytes)); }
            want = b["onceki"].as_str().unwrap_or("").to_string();
            side.push(b);
            // its tip height is known now: is our own highest final recent enough to judge what goes on above it
            if side.len() == 1 && *goal == Goal::Claim {
                if let Some((age, w)) = own.final_age(height_of(&side[0])) { if age > w { return too_old(format!("our own highest final is {} blocks old, more than W = {}", age, w)); } }
            }
            if own.known(&want).is_some() { break; }
        }
    };
    let (fork_hash, fork) = fork;
    if side.is_empty() { return later("its tip is already stored"); }
    if height_of(side.last().unwrap()) != fork + 1 { return lie("heights do not go down by one"); }
    side.reverse();
    let last = Checkpoint::new(height_of(side.last().unwrap()), &tip);

    // 3. headers and proof of work, on as many of our own blocks below the fork as the rules look back
    let back = (config.window.unwrap_or(WINDOW) as i64 + 2).max(if config.randomx_height.is_some() { config.randomx_epoch.unwrap_or(RX_EPOCH) + config.randomx_lag.unwrap_or(RX_LAG) + 2 } else { 0 });
    let mut heads = Chain::new_(config.clone());
    let mut from = (fork - back).max(1);
    while from <= fork {
        go_on()?;
        let l = match own.chain(&fork_hash, from) { Some(l) if !l.is_empty() => l, _ => return later("own blocks not readable") };
        from += l.len() as i64;
        for b in &l { heads.put_header(b); }
    }
    for b in &side {
        go_on()?;
        match heads.add_header(b, now()) { Ok(()) => {} Err("time-ahead") => return later("a block from the future"), Err(e) => return lie(format!("block {}: {}", height_of(b), e)) }
    }
    drop(heads);

    // 4. the state at the fork. One state is enough while replaying, so this part needs no more memory than that.
    let mut z = Chain::new_(Config { state_depth: Some(1), ..config.clone() });
    let mut from = 1;
    while from <= fork {
        go_on()?;
        let l = match own.chain(&fork_hash, from) { Some(l) if !l.is_empty() => l, _ => return later("own blocks not readable") };
        from += l.len() as i64;
        for b in &l {
            if let Err(e) = z.add_known_block(b, i64::MAX) { return later(format!("own block {} does not replay: {}", height_of(b), e)); }
            if !keep(b) { return later("the new chain file cannot be written"); }
        }
    }
    if z.tip != fork_hash && fork > 0 { return later("own blocks do not lead to the fork"); }

    // 5. the peer's blocks, fully verified, and its claim
    z.config.state_depth = config.state_depth;
    for b in &side {
        go_on()?;
        // the proof of work was checked in step 3
        match z.add_known_block(b, now()) { Ok(()) => {} Err("time-ahead") => return later("a block from the future"), Err(e) => return lie(format!("block {}: {}", height_of(b), e)) }
        if !keep(b) { return later("the new chain file cannot be written"); }
    }
    if z.tip != tip { return lie("its tip is not the tip of its own chain"); }
    if let Some(c) = &claim {
        if !z.finality_v2_tip().map_or(false, |f| f.branch.is_final(c)) { return lie(format!("the claimed final block {} is not final on its chain", c.height)); }
    }
    if let Goal::Checkpoint(c) = goal {
        if !z.height(c).map_or(false, |h| z.ancestor_at(&tip, h) == Some(c.as_str())) { return later("its chain does not contain the checkpoint"); }
    }
    let states = side.iter().filter_map(|b| z.states.get(hash_of(b)).map(|d| (hash_of(b).to_string(), d.clone()))).collect();
    Ok(Verified { branch: Branch { blocks: side, states }, fork, tip: last, claim })
}

/// How old this node's own final is, in blocks, for the limit W = 2E. Counted up to the highest of our tip, the peer's tip and the height the
/// chain should have by the clock: a node that was switched off for weeks has a tip right above its final, yet the keys that could sign another
/// history from there are weeks old.
pub fn final_age(final_height: i64, final_time: Option<i64>, own_tip: i64, peer_tip: i64, now: i64, block_time: f64) -> i64 {
    let by_clock = final_time.map_or(0, |t| ((now - t).max(0) as f64 / block_time.max(1.0)) as i64);
    (own_tip.max(peer_tip) - final_height).max(by_clock)
}

/// Which peers may be asked again when, by identity. In memory only.
#[derive(Default)]
pub struct Pauses { until: HashMap<String, (u32, i64)>, liars: std::collections::VecDeque<String> }
pub const PAUSE_MS: i64 = 600_000;
pub const PAUSE_MAX_MS: i64 = 24 * 3_600_000;
const REMEMBERED: usize = 1_000;
impl Pauses {
    pub fn may_ask(&self, id: &str, now: i64) -> bool { !self.liars.iter().any(|x| x == id) && self.until.get(id).map_or(true, |(_, t)| now >= *t) }
    /// after every attempt that did not bring a branch: 10 minutes, doubled each time, at most a day
    pub fn failed(&mut self, id: &str, now: i64) {
        if self.until.len() >= REMEMBERED && !self.until.contains_key(id) { if let Some(k) = self.until.iter().min_by_key(|(_, x)| x.1).map(|(k, _)| k.clone()) { self.until.remove(&k); } }
        let n = self.until.get(id).map_or(0, |x| x.0);
        self.until.insert(id.to_string(), (n + 1, now + (PAUSE_MS << n.min(10)).min(PAUSE_MAX_MS)));
    }
    /// the peer lied: never again until a restart
    pub fn lied(&mut self, id: &str) {
        if self.liars.iter().any(|x| x == id) { return; }
        self.liars.push_back(id.to_string());
        if self.liars.len() > REMEMBERED { self.liars.pop_front(); }
    }
    pub fn worked(&mut self, id: &str) { self.until.remove(id); }
}

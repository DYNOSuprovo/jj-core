//! The node's finality vote log and the safe restart after a lost or restored one.
//!
//! Files in the data directory: `oy-kaydi.jsonl`, one signed vote per line, fsynced before the vote is sent; and
//! `vote-log-marker.json`, written after every append: whose log it is, its number of votes and their running hash. The marker is
//! left out of backups on purpose (`supervisor::BACKUP_FILES`), so a log that does not match a marker next to it is not the log
//! this node wrote last:
//! - marker with this identity, and the log is exactly the marked one (or one vote longer: a stop between the two writes):
//!   continued, the node votes at once;
//! - anything else (no marker, no log, an older log under a newer marker, another log): votes may be forgotten, QUARANTINE.
//! A new identity gets an empty marker in the moment its key is made (`mark_new_identity`); it never voted, so it starts as a
//! continued log. An identity file without a marker is never taken for a new one.
//! A vote of this identity seen anywhere that the log does not have also proves that the log is not complete: quarantine.
//!
//! Quarantine. Two votes are not slashable if the source of one is at or above the target of the other. So every new vote's source
//! must be above every forgotten target. Those are bounded by B, the highest of: every block ever stored here (so also the tip
//! after the sync), what the peers report (a height whose blocks nobody delivers counts for at most 2E above the stored ones, so
//! a lying peer delays but cannot silence), and the targets of this identity's votes found in blocks or returned by peers. The
//! node votes only from a source above the floor B + 2E. Votes as a candidate (activity) are the same signed text and wait too.
//! What remains: a forgotten vote more than 2E above everything seen. Nothing local can exclude it.
//!
//! A disk image brings an old log AND its marker back. The marker also holds the highest recent tip seen, so a start that finds the
//! chain more than 2E above it counts as a restore too (`at_tip`). An image younger than that is not noticed this way.
use crate::chain::sha;
use crate::finality::{is_slashable, parse_vote_log, vote_log_line, Link, Vote, VoteLogError};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const LOG_FILE: &str = "oy-kaydi.jsonl";
pub const MARKER_FILE: &str = "vote-log-marker.json";

/// The floor: B + 2E (see above). `stored`: highest block ever stored; `reported`: highest height a peer reports; `own`: highest
/// target among the known votes of this identity.
pub fn floor_of(stored: i64, reported: i64, own: i64, epoch_blocks: i64) -> i64 {
    let span = 2 * epoch_blocks;
    stored.max(reported.min(stored + span)).max(own) + span
}

/// in the reason of a quarantine whose floor rests on one peer's answers
pub const SINGLE_PEER: &str = "WARNING: only one peer answered, the floor rests on it alone";
/// seconds: how long to wait for a second peer, and for the blocks of reported tips that nobody delivers
pub const SYNC_WAIT: u64 = 600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sync { Wait, Ready { reported: i64, single_peer: bool } }
/// When the node counts as synced for the floor. Answers are kept per peer (its newest) while the quarantine waits, and the highest
/// counts. Needed: two peers' answers, or one peer's after SYNC_WAIT; at least one reported tip is stored here; and every
/// reported tip above the stored blocks has arrived, or has been missing for SYNC_WAIT while no sync ran.
#[derive(Default)]
pub struct SyncGate { answers: BTreeMap<String, (String, i64)>, first: Option<u64>, missing: Option<u64> }
impl SyncGate {
    pub fn answer(&mut self, peer: &str, tip: &str, height: i64) { self.answers.insert(peer.into(), (tip.into(), height)); }
    pub fn peers(&self) -> usize { self.answers.len() }
    /// `now`: seconds of any steady clock; `stored`: the highest block ever stored; `busy`: a sync is running
    pub fn decide(&mut self, now: u64, stored: i64, busy: bool, has: &dyn Fn(&str) -> bool) -> Sync {
        if self.answers.is_empty() { return Sync::Wait; }
        let first = *self.first.get_or_insert(now);
        let single_peer = self.answers.len() < 2;
        if single_peer && now < first + SYNC_WAIT { return Sync::Wait; }
        if !self.answers.values().any(|(h, _)| has(h)) { return Sync::Wait; }
        let reported = self.answers.values().filter(|(h, y)| *y > stored && !has(h)).map(|(_, y)| *y).max();
        match reported {
            None => Sync::Ready { reported: 0, single_peer },
            Some(_) if busy => Sync::Wait,
            Some(y) => if now >= *self.missing.get_or_insert(now) + SYNC_WAIT { Sync::Ready { reported: y, single_peer } } else { Sync::Wait },
        }
    }
}

/// The votes seen per voter (evidence, `/votes-of`). Anyone can sign votes with fresh keys, so voters that matter (in an epoch set,
/// candidates, with a bond: the caller's `known`) are kept apart from strangers, who can only push out each other.
#[derive(Default)]
pub struct VoteMemory { known: HashMap<String, VecDeque<Vote>>, strangers: HashMap<String, VecDeque<Vote>>, order: VecDeque<String> }
impl VoteMemory {
    pub const KNOWN: usize = 10_000;
    pub const PER_KNOWN: usize = 512;
    pub const STRANGERS: usize = 1000;
    pub const PER_STRANGER: usize = 32;
    pub fn of(&self, voter: &str) -> impl Iterator<Item = &Vote> { self.known.get(voter).or_else(|| self.strangers.get(voter)).into_iter().flatten() }
    /// Remembers a vote. None: it was there already. Some(x): it is new, x an earlier vote it is slashable with.
    pub fn add(&mut self, v: &Vote, known: &dyn Fn(&str) -> bool) -> Option<Option<Vote>> {
        let a = &v.voter;
        if !self.known.contains_key(a) && known(a) {
            if self.known.len() >= Self::KNOWN { self.known.retain(|x, _| known(x)); }                // those that no longer matter first
            if self.known.len() >= Self::KNOWN {                                                       // then the one silent for longest
                let top = |l: &VecDeque<Vote>| l.iter().map(|v| v.link.target.height).max();
                if let Some(x) = self.known.iter().min_by_key(|(_, l)| top(l)).map(|(x, _)| x.clone()) { self.known.remove(&x); }
            }
            let before = self.strangers.remove(a).unwrap_or_default();
            if !before.is_empty() { self.order.retain(|x| x != a); }
            self.known.insert(a.clone(), before);
        }
        let (list, most) = match self.known.get_mut(a) {
            Some(l) => (l, Self::PER_KNOWN),
            None => {
                if !self.strangers.contains_key(a) {
                    if self.strangers.len() >= Self::STRANGERS { if let Some(x) = self.order.pop_front() { self.strangers.remove(&x); } }
                    self.order.push_back(a.clone());
                }
                (self.strangers.entry(a.clone()).or_default(), Self::PER_STRANGER)
            }
        };
        if list.contains(v) { return None; }
        let found = list.iter().find(|o| is_slashable(&o.link, &v.link)).cloned();
        list.push_back(v.clone());
        if list.len() > most { list.pop_front(); }
        Some(found)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Guard {
    Open,
    /// votes may be forgotten and the node has not synced since: no votes
    Waiting(String),
    /// votes may be forgotten: only votes with a source above the floor
    Floor(String, i64),
}

pub struct VoteLog {
    dir: Option<PathBuf>, address: String, root: String,
    votes: Vec<Link>, have: HashSet<Link>, hash: String,
    guard: Guard, broken: Option<String>, unguarded: bool,
    /// the highest recent tip seen (in the marker), and whether this start has yet to be compared with it
    seen: Option<i64>, unchecked: bool,
}
/// `VoteLog::at_tip`
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtTip { Go, CatchingUp, Restored(String) }

/// Why no vote of this node counts although nothing is withheld (for /status): the epoch set at the tip is too small to justify
/// anything, or the node is not in it. `set`: its size; `min`: `finalityMinMembers`. None: the node is a member of a set that counts.
pub fn no_count_reason(member: bool, candidate: bool, set: usize, min: usize) -> Option<String> {
    let me = match (member, candidate) {
        (true, _) => "",
        (false, true) => "this node is a candidate, not in the epoch set: its votes are activity records and do not count yet",
        (false, false) => "this node does not vote: it is neither in the epoch set nor a candidate (probe score below 0.6, no locked bond once bonds are required, or excluded)",
    };
    if set >= min { return if me.is_empty() { None } else { Some(me.into()) }; }
    let small = format!("finality cannot advance: the epoch set has {} members, finalityMinMembers is {}; it changes only at an epoch's start (the first set is the candidates at the start block)", set, min);
    Some(if me.is_empty() { small } else { format!("{}; {}", small, me) })
}

fn next_hash(hash: &str, l: &Link) -> String { sha(&format!("{}|{}", hash, l.text())) }
/// replaces a file through a temporary one, both fsynced
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}
fn marker_json(address: &str, count: usize, hash: &str, guard: &Guard, seen: Option<i64>) -> String {
    let mut m = json!({ "address": address, "count": count, "hash": hash });
    if let Some(h) = seen { m["seen"] = h.into(); }
    match guard {
        Guard::Open => m["state"] = "open".into(),
        Guard::Waiting(why) => { m["state"] = "waiting".into(); m["why"] = why.clone().into(); }
        Guard::Floor(why, f) => { m["state"] = "floor".into(); m["why"] = why.clone().into(); m["floor"] = (*f).into(); }
    }
    m.to_string()
}
/// Called only when the identity key was made just now: this identity has never voted.
pub fn mark_new_identity(dir: &Path, address: &str) -> std::io::Result<()> { replace(&dir.join(MARKER_FILE), &marker_json(address, 0, "", &Guard::Open, None)) }

impl VoteLog {
    /// Opens the log of `address` on the chain with root `root`. No data directory: memory only, for an identity made for this run.
    /// `unguarded`: the operator override, no quarantine at all (dangerous with a bond). Returns the log and what to tell the operator.
    pub fn open(dir: Option<&Path>, address: &str, root: &str, unguarded: bool) -> (VoteLog, Vec<String>) {
        let mut l = VoteLog { dir: dir.map(|d| d.to_path_buf()), address: address.into(), root: root.into(), votes: vec![], have: HashSet::new(), hash: String::new(), guard: Guard::Open, broken: None, unguarded, seen: None, unchecked: false };
        let dir = match dir { Some(d) => d, None => return (l, vec![]) };
        let text = match std::fs::read_to_string(dir.join(LOG_FILE)) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => { l.broken = Some(format!("vote log not readable: {}", e)); return (l, vec![format!("WARNING: cannot read the finality vote log {}: {}: this node does NOT vote", LOG_FILE, e)]); }
        };
        let votes = match parse_vote_log(text.as_deref().unwrap_or(""), root) {
            Ok(v) => v,
            Err(VoteLogError::OtherNetwork(n)) => { l.broken = Some(format!("vote log of another network (line {})", n)); return (l, vec![format!("WARNING: finality vote log {} has a vote for another network at line {}: this node does NOT vote (use a separate data directory per network)", LOG_FILE, n)]); }
            Err(VoteLogError::Broken(n)) => { l.broken = Some(format!("vote log broken at line {}", n)); return (l, vec![format!("WARNING: finality vote log {} is broken at line {}: this node does NOT vote (repair it; without the file the node starts in quarantine)", LOG_FILE, n)]); }
        };
        let marker = std::fs::read_to_string(dir.join(MARKER_FILE)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let wanted = marker.as_ref().and_then(|m| m["count"].as_u64()).map(|n| n as usize);
        let mut at_mark = None;                              // the running hash of the first `count` votes
        if wanted == Some(0) { at_mark = Some(String::new()); }
        for (i, v) in votes.iter().enumerate() { l.hash = next_hash(&l.hash, v); if wanted == Some(i + 1) { at_mark = Some(l.hash.clone()); } }
        let why = match (&marker, wanted) {
            (Some(m), Some(n)) if m["address"].as_str() == Some(address) && at_mark.is_some() && m["hash"].as_str() == at_mark.as_deref() && votes.len() <= n + 1 => {
                let why = m["why"].as_str().unwrap_or("").to_string();
                match (m["state"].as_str(), m["floor"].as_i64()) {
                    (Some("open"), _) => None,
                    (Some("floor"), Some(f)) => { l.guard = Guard::Floor(why, f); None }
                    _ => Some(why),
                }
            }
            (Some(m), Some(_)) if m["address"].as_str() != Some(address) => Some("the marker next to the vote log belongs to another identity".into()),
            (Some(_), Some(n)) if votes.len() < n => Some(format!("the vote log has {} votes, this node had written {}", votes.len(), n)),
            (Some(_), _) => Some("the vote log is not the one this node wrote last".into()),
            (None, _) if text.is_none() => Some("no vote log, and the identity is not new".into()),
            (None, _) => Some("the vote log has no marker (restored from a backup, or written by an older version)".into()),
        };
        match why {
            Some(w) => l.guard = Guard::Waiting(w),
            None => { l.seen = marker.as_ref().and_then(|m| m["seen"].as_i64()); l.unchecked = l.seen.is_some() && !unguarded; }
        }
        l.have = votes.iter().cloned().collect();
        l.votes = votes;
        let mut say = Vec::new();
        if unguarded {
            if l.guard != Guard::Open { say.push(format!("WARNING: {}. --finality-vote-now: the quarantine is SKIPPED by the operator; a forgotten vote can now cost half the bond", l.text())); }
            l.guard = Guard::Open;
        } else if l.guard != Guard::Open { say.push(format!("WARNING: finality votes withheld: {}", l.text())); }
        if !l.write_marker() { l.broken = Some("vote log marker not writable".into()); say.push(format!("WARNING: cannot write {}: this node does NOT vote", MARKER_FILE)); }
        (l, say)
    }
    pub fn votes(&self) -> &[Link] { &self.votes }
    pub fn guard(&self) -> &Guard { &self.guard }
    pub fn is_broken(&self) -> bool { self.broken.is_some() }
    pub fn is_waiting(&self) -> bool { self.broken.is_none() && matches!(self.guard, Guard::Waiting(_)) }
    /// may this node sign a vote whose source has this height
    pub fn may_vote_from(&self, source_height: i64) -> bool {
        self.broken.is_none() && match &self.guard { Guard::Open => true, Guard::Waiting(_) => false, Guard::Floor(_, f) => source_height > *f }
    }
    /// for /status and the log ("ok": nothing withheld for a source at any height)
    pub fn text(&self) -> String {
        if let Some(b) = &self.broken { return b.clone(); }
        match &self.guard {
            Guard::Open => "ok".into(),
            Guard::Waiting(w) => format!("quarantine: {}; waiting for the sync with peers", w),
            Guard::Floor(w, f) => format!("quarantine: {}; no vote until a block above {} is justified", w, f),
        }
    }
    fn write_marker(&self) -> bool {
        match &self.dir { None => true, Some(d) => replace(&d.join(MARKER_FILE), &marker_json(&self.address, self.votes.len(), &self.hash, &self.guard, self.seen)).is_ok() }
    }
    /// Appends votes: the log first, then the marker, both fsynced. False: one of them failed, the votes must not be sent.
    pub fn append(&mut self, links: &[Link]) -> bool {
        if links.is_empty() { return true; }
        if self.broken.is_some() { return false; }
        if let Some(d) = &self.dir {
            let text: String = links.iter().map(|l| vote_log_line(l) + "\n").collect();
            let written = std::fs::OpenOptions::new().create(true).append(true).open(d.join(LOG_FILE)).and_then(|mut f| { f.write_all(text.as_bytes())?; f.sync_all() });
            if written.is_err() { return false; }
        }
        for l in links { self.hash = next_hash(&self.hash, l); self.have.insert(l.clone()); self.votes.push(l.clone()); }
        self.write_marker()
    }
    /// Votes signed by this identity seen in a block or at a peer (signature already checked). One that is not in the log goes into
    /// it and proves the log incomplete. Returns what to tell the operator.
    pub fn learned(&mut self, mut links: Vec<Link>, epoch_blocks: i64) -> Option<String> {
        if self.broken.is_some() { return None; }
        links.retain(|l| *l.root == *self.root && !self.have.contains(l));
        links.sort();
        links.dedup();
        let top = links.iter().map(|l| l.target.height).max()?;
        let n = links.len();
        let mut say = None;
        if !self.unguarded {
            match &mut self.guard {
                Guard::Open => {
                    self.guard = Guard::Waiting("a vote of this identity that is not in its log was seen: an old copy of the log, or the identity runs twice".into());
                    say = Some(format!("WARNING: finality votes withheld: {}", self.text()));
                }
                Guard::Floor(_, f) => *f = (*f).max(top + 2 * epoch_blocks),
                Guard::Waiting(_) => {}
            }
        }
        if !self.append(&links) { self.broken = Some("vote log not writable".into()); return Some("WARNING: cannot write the finality vote log: this node does NOT vote".into()); }
        say.or_else(|| Some(format!("{} own finality votes read back into the vote log (highest target {})", n, top)))
    }
    /// Before voting on a tip. `recent`: the tip's time is about now, so the node is not catching up. After a start with a log that looks
    /// continued: nothing until a recent tip (older ones were voted on before the stop, or somebody else has gone past them); if the
    /// tip is then more than 2E above the one in the marker, the files are an old copy, or the node was off so long that it left the
    /// set anyway: quarantine. Otherwise the marker follows the tip, in steps of E/8 or with the next vote.
    pub fn at_tip(&mut self, height: i64, recent: bool, epoch_blocks: i64) -> AtTip {
        if self.broken.is_some() || self.is_waiting() { return AtTip::Go; }
        if self.unchecked {
            let seen = self.seen.unwrap_or(height);
            if height > seen + 2 * epoch_blocks {
                self.unchecked = false;
                self.guard = Guard::Waiting(format!("the chain is at {}, this node's vote log was last used at {}: an old copy of the disk, or the node was off for long", height, seen));
                if !self.write_marker() { self.broken = Some("vote log marker not writable".into()); }
                return AtTip::Restored(format!("WARNING: finality votes withheld: {}", self.text()));
            }
            if !recent { return AtTip::CatchingUp; }
            self.unchecked = false;
        }
        if recent && self.seen.map_or(true, |s| height > s) {
            let step = self.seen.map_or(true, |s| height >= s + (epoch_blocks / 8).max(1));
            if step {
                self.seen = Some(height);
                if !self.write_marker() { self.broken = Some("vote log marker not writable".into()); }
            }
        }
        AtTip::Go
    }
    /// for /status: (why, the height a justified block must reach; None before the sync). None: no quarantine.
    pub fn quarantine(&self) -> Option<(&str, Option<i64>)> {
        match &self.guard { Guard::Open => None, Guard::Waiting(w) => Some((w, None)), Guard::Floor(w, f) => Some((w, Some(f + 1))) }
    }
    /// The node has synced: the floor is set once (a later start keeps it). Returns what to tell the operator.
    pub fn synced(&mut self, stored: i64, reported: i64, epoch_blocks: i64, single_peer: bool) -> Option<String> {
        let mut why = match &self.guard { Guard::Waiting(w) if self.broken.is_none() => w.clone(), _ => return None };
        if single_peer && !why.contains(SINGLE_PEER) { why = format!("{} ({})", why, SINGLE_PEER); }
        self.seen = Some(stored);
        let own = self.votes.iter().map(|l| l.target.height).max().unwrap_or(0);
        self.guard = Guard::Floor(why, floor_of(stored, reported, own, epoch_blocks));
        if !self.write_marker() { self.broken = Some("vote log marker not writable".into()); }
        Some(format!("finality votes withheld: {}", self.text()))
    }
}

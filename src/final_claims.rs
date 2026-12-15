//! Finals claimed by peers that this node cannot verify (finality v2 only). A peer says its highest final in `/tip` (`final`:
//! { height, hash }). A claim is compared with this node's own chain and at most produces a warning in the log and in /status: it
//! is not proof, so it never halts the node, moves its tip or stops its votes. No consensus effect.
//!
//!   conflicting : the claimed block cannot be on one chain with this node's highest final
//!   higher      : the claimed block is above this node's highest final, and this node's final has not moved for `grace_ms` since the
//!                 peer first claimed a higher one. A peer that is merely a few blocks ahead is therefore not reported.
use crate::chain::Chain;
use crate::finality::{BlockTree, Checkpoint};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// the same warning about the same peer is logged again only after this long
pub const LOG_EVERY_MS: i64 = 3_600_000;
/// a claim about a known block this far below our final is not followed back through the chain
const WALK_LIMIT: i64 = 50_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind { Conflicting, Higher }

/// the `final` field of a peer's /tip answer (None: absent or malformed)
pub fn parse(tip: &Value) -> Option<Checkpoint> {
    let (h, x) = (crate::chain::full(tip["final"].get("height"))?, tip["final"]["hash"].as_str()?);
    (h > 0 && x.len() == 64 && x.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))).then(|| Checkpoint::new(h, x))
}
/// our highest final, if the tip has v2 data
pub fn own_final(z: &Chain) -> Option<Checkpoint> { z.finality_v2_tip().map(|f| f.branch.highest_final()) }
/// How a claimed final relates to ours. None: nothing to warn about (it is on our chain at or below our final, or v2 is off).
pub fn judge(z: &Chain, claim: &Checkpoint) -> Option<Kind> {
    let ours = own_final(z)?;
    match z.height(&claim.hash) {
        Some(h) if h != claim.height => Some(Kind::Conflicting),                         // no such block
        Some(h) if h > ours.height => Some(if z.is_ancestor_or_self(&ours, claim) { Kind::Higher } else { Kind::Conflicting }),
        Some(h) => (ours.height - h <= WALK_LIMIT && !z.is_ancestor_or_self(claim, &ours)).then_some(Kind::Conflicting),
        None => Some(if claim.height > ours.height { Kind::Higher } else { Kind::Conflicting }),
    }
}

struct Entry { claim: Checkpoint, kind: Kind, id: Option<String>, ours: i64, since: i64 }
/// The current claims of the peers that this node cannot verify.
pub struct Claims { grace_ms: i64, now: BTreeMap<String, Entry>, logged: BTreeMap<(String, Kind), i64> }
impl Claims {
    pub fn new(grace_ms: i64) -> Claims { Claims { grace_ms, now: BTreeMap::new(), logged: BTreeMap::new() } }
    /// One answer of `peer` (with its pinned identity, if known). Returns the line to log now, if any.
    pub fn seen(&mut self, z: &Chain, peer: &str, id: Option<&str>, claim: Option<Checkpoint>, now: i64) -> Option<String> {
        let (claim, kind, ours) = match claim.and_then(|c| judge(z, &c).map(|k| (c, k))) {
            Some((c, k)) => (c, k, own_final(z)?.height),
            None => { self.now.remove(peer); return None; }
        };
        // the clock of a higher claim runs only while our own final stands still
        let since = self.now.get(peer).filter(|e| e.kind == kind && (kind == Kind::Conflicting || e.ours == ours)).map_or(now, |e| e.since);
        self.now.insert(peer.to_string(), Entry { claim, kind, id: id.map(String::from), ours, since });
        if !self.shown(&self.now[peer], now) { return None; }
        let key = (peer.to_string(), kind);
        if self.logged.get(&key).map_or(false, |t| now - t < LOG_EVERY_MS) { return None; }
        if self.logged.len() > 1000 { self.logged.clear(); }
        self.logged.insert(key, now);
        Some(Self::line(peer, &self.now[peer]))
    }
    /// the peers with a claim that is shown now, and the claim: what a deep resync is for
    pub fn unverified(&self, now: i64) -> Vec<(String, Checkpoint)> { self.now.iter().filter(|(_, e)| self.shown(e, now)).map(|(p, e)| (p.clone(), e.claim.clone())).collect() }
    /// forgets peers that left the list
    pub fn keep(&mut self, peers: &[String]) { self.now.retain(|p, _| peers.contains(p)); }
    fn shown(&self, e: &Entry, now: i64) -> bool { e.kind == Kind::Conflicting || now - e.since >= self.grace_ms }
    fn line(peer: &str, e: &Entry) -> String {
        format!("{}{} claims final block {} {}, {} this node's final block {}; not verified by this node, nothing was stopped", peer,
            e.id.as_ref().map(|i| format!(" (identity {})", i)).unwrap_or_default(), e.claim.height, &e.claim.hash[..10],
            if e.kind == Kind::Conflicting { "which conflicts with" } else { "above" }, e.ours)
    }
    /// for /status `peerWarnings`
    pub fn lines(&self, now: i64) -> Vec<String> { self.now.iter().filter(|(_, e)| self.shown(e, now)).map(|(p, e)| Self::line(p, e)).collect() }
    /// for /status `finalityV2.unverifiedFinals`
    pub fn status(&self, now: i64) -> Vec<Value> {
        self.now.iter().filter(|(_, e)| self.shown(e, now)).map(|(p, e)| json!({ "peer": p, "identity": e.id, "height": e.claim.height, "hash": e.claim.hash,
            "kind": if e.kind == Kind::Conflicting { "conflicting" } else { "higher" }, "since": e.since })).collect()
    }
}

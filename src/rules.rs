//! Where a node's rules come from. Rules decide what is valid, so they are never learned from whoever answers on the wire:
//!   1. rules.json in the data directory (a broken file refuses the start; with --rules-hash it must also match the hash);
//!   2. --rules-hash <sha256>: the file is fetched from a peer and taken only if its canonical form has exactly that hash, so
//!      the plain connection it comes over does not matter;
//!   3. a new chain: the options (--block-time ...) make the rules locally; no peer is asked.
//! With none of these a node that names a network, or whose peers serve the rules of a network made by this software, does not
//! start. After the start a peer's /rules is only compared, as they apply at the current tip (`compare`).
//!
//! LEGACY EXCEPTION, the weaker mode: the live network that predates these rules has neither `network` nor `p2pEncryption` in
//! its rules, and nodes join it with --peers alone, taking the rules from a peer over plain HTTP. That is kept for rules of that
//! shape only. An attacker on the path can give such a node other legacy-shaped rules; --rules-hash closes that too.
use crate::chain::sha;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Canonical form: compact JSON, keys in the order the file carries them (the rule of the block byte measure, PROTOCOL.md)
pub fn canonical(rules: &Value) -> String { rules.to_string() }
/// SHA-256 of the canonical form, lower-case hex: what --rules-hash takes and /status `rulesHash` shows
pub fn hash(rules: &Value) -> String { sha(&canonical(rules)) }
/// rules of the live network from before named networks and the encrypted transport
pub fn is_legacy(rules: &Value) -> bool { rules.is_object() && rules.get("network").is_none() && rules.get("p2pEncryption").is_none() }
pub fn network(rules: &Value) -> &str { rules.get("network").and_then(|v| v.as_str()).unwrap_or("") }

/// What comparing a peer's rules with ours says at a tip
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Same,
    /// they differ only above the tip: the first height from which the peer has rules we do not have, and the reverse
    Future { theirs: Option<i64>, ours: Option<i64> },
    /// the peer must go; the reason, as the log shows it
    Drop(String),
}
/// The rules as facts: (height from which it applies, key) -> values. None: the key has no height and applies always.
///   - a key ending in "Height" with an integer value applies from that height; 0 and null mean unset (Config::from_rules);
///   - `params` and every key ending in "Schedule": one fact per entry, from the entry's height;
///   - `finalityV2Start` applies from `finalityV2Height`, so a rollout ahead of that height is a future difference;
///   - anything else, and anything malformed, has no height.
/// By the names, not by a list: a newer peer announces keys this release does not know yet.
fn facts(rules: &Value) -> BTreeMap<(Option<i64>, &str), Vec<&Value>> {
    let mut f: BTreeMap<(Option<i64>, &str), Vec<&Value>> = BTreeMap::new();
    for (key, v) in rules.as_object().into_iter().flatten() {
        if key.ends_with("Height") {
            if v.is_null() || v.as_i64() == Some(0) { continue; }
            f.insert((v.as_i64(), key), vec![v]);
        } else if key == "params" || key.ends_with("Schedule") {
            let heights: Option<Vec<i64>> = v.as_array().and_then(|l| l.iter().map(|e| e.get("height").and_then(|h| h.as_i64())).collect());
            match heights { Some(hs) => for (h, e) in hs.into_iter().zip(v.as_array().unwrap()) { f.entry((Some(h), key)).or_default().push(e); }, None => { f.insert((None, key), vec![v]); } }
        } else if key == "finalityV2Start" && !v.is_null() {
            // says which chain is valid from finalityV2Height on
            f.insert((rules.get("finalityV2Height").and_then(|h| h.as_i64()).filter(|h| *h != 0), key), vec![v]);
        } else { f.insert((None, key), vec![v]); }
    }
    f
}
/// Compares a peer's rules with ours as they apply at `tip`. A difference in force (no height, or a height at or below the tip)
/// drops the peer; one that only starts above the tip does not, until the tip reaches it. Between two legacy rule sets
/// only keys with a height count: their other keys may differ, as before, and a node without any rules yet (`{}`) is not judged.
/// This decides only whom a node keeps as a peer. What a peer announces never makes its blocks valid, whether it says `{}` or repeats our own rules:
/// every block is checked with this node's rules (`Chain::add_block`).
pub fn compare(ours: &Value, theirs: &Value, tip: i64) -> Verdict {
    if network(ours) != network(theirs) { return Verdict::Drop(format!("other network): network '{}', ours '{}'", network(theirs), network(ours))); }
    let legacy = is_legacy(ours) && is_legacy(theirs);
    if ours == theirs || (legacy && [ours, theirs].iter().any(|k| k.as_object().map_or(false, |o| o.is_empty()))) { return Verdict::Same; }
    let drop = || Verdict::Drop(format!("other rules): rules hash {}, ours {}", hash(theirs), hash(ours)));
    if !theirs.is_object() { return drop(); }
    let (us, them) = (facts(ours), facts(theirs));
    let (mut from_them, mut from_us): (Option<i64>, Option<i64>) = (None, None);
    for (one, other, first) in [(&them, &us, &mut from_them), (&us, &them, &mut from_us)] {
        for (k, _) in one.iter().filter(|(k, v)| other.get(*k) != Some(*v)) {
            if legacy && k.0.is_none() { continue; }
            match k.0 { Some(h) if h > tip => *first = Some(first.map_or(h, |x: i64| x.min(h))), _ => return drop() }
        }
    }
    if from_them.is_none() && from_us.is_none() { Verdict::Same } else { Verdict::Future { theirs: from_them, ours: from_us } }
}
/// the lines a future-only difference shows in the log and in /status `peerWarnings`
pub fn future_notes(peer: &str, theirs: Option<i64>, ours: Option<i64>) -> Vec<String> {
    let mut l = Vec::new();
    if let Some(h) = theirs { l.push(format!("{}: peer announces rules from height {} that this node does not have", peer, h)); }
    if let Some(h) = ours { l.push(format!("{}: this node has rules from height {} that the peer does not announce", peer, h)); }
    l
}
/// May a discovered node become a peer? Legacy nodes need equal rules, as before, or rules that differ only from a height ahead on.
pub fn may_admit(ours: &Value, theirs: &Value, tip: i64) -> bool {
    match compare(ours, theirs, tip) {
        Verdict::Same => ours == theirs || !(is_legacy(ours) && is_legacy(theirs)),
        Verdict::Future { .. } => true,
        Verdict::Drop(_) => false,
    }
}
/// The future-only differences of the current peers: the lines for /status, and what was logged already (once per peer, again only
/// when its lines change).
#[derive(Default)]
pub struct Notes { now: BTreeMap<String, Vec<String>>, logged: BTreeMap<String, Vec<String>> }
impl Notes {
    /// one comparison of `peer`; the lines to log now
    pub fn set(&mut self, peer: &str, v: &Verdict) -> Vec<String> {
        let Verdict::Future { theirs, ours } = v else { self.now.remove(peer); return Vec::new() };
        let l = future_notes(peer, *theirs, *ours);
        self.now.insert(peer.to_string(), l.clone());
        if self.logged.get(peer) == Some(&l) { return Vec::new(); }
        if self.logged.len() > 1000 { self.logged.clear(); }
        self.logged.insert(peer.to_string(), l.clone());
        l
    }
    /// forgets peers that left the list
    pub fn keep(&mut self, peers: &[String]) { self.now.retain(|p, _| peers.contains(p)); }
    pub fn lines(&self) -> Vec<String> { self.now.values().flatten().cloned().collect() }
}

/// what the operator gave the node
#[derive(Default)]
pub struct Given<'a> {
    /// content of rules.json, if the file exists
    pub file: Option<&'a str>,
    pub hash: Option<&'a str>,
    pub network: Option<&'a str>,
    /// new data directory and --block-time: the options make the rules
    pub create: bool,
    pub peers: &'a [String],
    /// how often the peers are asked
    pub rounds: usize,
    /// the data directory already holds a chain
    pub has_chain: bool,
}
#[derive(Debug, PartialEq)]
pub enum Start {
    File(Value),
    /// from a peer, with exactly the hash the operator gave
    Verified(Value),
    Create,
    /// the legacy exception: from a peer, unverified
    Legacy(Value),
    /// the legacy default: no rules, and no peer that has any
    Bare,
}
const BOTH: &str = "give this node the network's rules first: put the rules file in the data directory as rules.json, or pass --rules-hash <sha256 of the canonical rules> (an operator you trust reads it from /status rulesHash or the start log) to take exactly that file from a peer. (Only a NEW chain starts from options: --block-time)";

/// Decides where the rules come from. `fetch` asks one peer for /rules; `pause` waits between rounds. Err: the node must not start.
pub fn load(g: &Given, mut fetch: impl FnMut(&str) -> Option<Value>, mut pause: impl FnMut()) -> Result<Start, String> {
    if let Some(h) = g.hash { if h.len() != 64 || !h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) { return Err(format!("RULES HASH INVALID: '{}' is not 64 lower-case hex characters", h)); } }
    if let Some(text) = g.file {
        let k = serde_json::from_str::<Value>(text).ok().filter(|k| k.is_object()).ok_or("RULES FILE BROKEN: rules.json in the data directory is not a JSON object; restore it")?;
        if let Some(h) = g.hash { if hash(&k) != h { return Err(format!("RULES HASH MISMATCH: rules.json has hash {}, --rules-hash says {}", hash(&k), h)); } }
        return Ok(Start::File(k));
    }
    if let Some(h) = g.hash {
        let mut seen: Vec<String> = Vec::new();
        for round in 0..g.rounds.max(1) {
            if round > 0 { pause(); }
            for e in g.peers { if let Some(k) = fetch(e) {
                let theirs = hash(&k);
                if theirs == h && k.is_object() { return Ok(Start::Verified(k)); }
                let line = format!("{} has {}", e, theirs);
                if !seen.contains(&line) { seen.push(line); }
            } }
        }
        return Err(if seen.is_empty() { "RULES NOT FOUND: --rules-hash was given but no peer answered with rules (is --peers right, and is one of them up?)".to_string() } else { format!("RULES HASH MISMATCH: no peer serves the rules with hash {} ({})", h, seen.join("; ")) });
    }
    if g.create { return Ok(Start::Create); }
    if g.has_chain && g.network.is_none() { return Err(format!("RULES MISSING: the data directory has a chain (zincir.jsonl) but no rules.json. Without its rules the chain cannot be read, and blocks of another chain would be added to the same file; {}", BOTH)); }
    if let Some(n) = g.network { return Err(format!("RULES MISSING: joining network '{}' needs its rules; {}", n, BOTH)); }
    let mut refused = None;
    for round in 0..g.rounds.max(1) {
        if g.peers.is_empty() { break; }
        if round > 0 { pause(); }
        for e in g.peers { if let Some(k) = fetch(e) { if is_legacy(&k) { return Ok(Start::Legacy(k)); } refused = Some(e.clone()); } }
        if refused.is_some() { break; }
    }
    match refused { Some(e) => Err(format!("RULES MISSING: {} serves rules, but rules are not taken from a peer unchecked; {}", e, BOTH)), None => Ok(Start::Bare) }
}

/// An empty rule set (Start::Bare)
pub fn bare() -> Value { json!({}) }

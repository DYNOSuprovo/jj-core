//! Where a node's rules come from. Rules decide what is valid, so they are never learned from whoever answers on the wire:
//!   1. rules.json in the data directory (a broken file refuses the start; with --rules-hash it must also match the hash);
//!   2. --rules-hash <sha256>: the file is fetched from a peer and taken only if its canonical form has exactly that hash, so
//!      the plain connection it comes over does not matter;
//!   3. a new chain: the options (--block-time ...) make the rules locally; no peer is asked.
//! With none of these a node that names a network, or whose peers serve the rules of a network made by this software, does not
//! start. After the start a peer's /rules is only compared (`peer_mismatch`).
//!
//! LEGACY EXCEPTION, the weaker mode: the live network that predates these rules has neither `network` nor `p2pEncryption` in
//! its rules, and nodes join it with --peers alone, taking the rules from a peer over plain HTTP. That is kept for rules of that
//! shape only. An attacker on the path can give such a node other legacy-shaped rules; --rules-hash closes that too.
use crate::chain::sha;
use serde_json::{json, Value};

/// Canonical form: compact JSON, keys in the order the file carries them (the rule of the block byte measure, PROTOCOL.md)
pub fn canonical(rules: &Value) -> String { rules.to_string() }
/// SHA-256 of the canonical form, lower-case hex: what --rules-hash takes and /status `rulesHash` shows
pub fn hash(rules: &Value) -> String { sha(&canonical(rules)) }
/// rules of the live network from before named networks and the encrypted transport
pub fn is_legacy(rules: &Value) -> bool { rules.is_object() && rules.get("network").is_none() && rules.get("p2pEncryption").is_none() }
pub fn network(rules: &Value) -> &str { rules.get("network").and_then(|v| v.as_str()).unwrap_or("") }

/// Why a peer serving `theirs` must be dropped; None if it may stay. Between two legacy rule sets only the network name counts,
/// as before; everywhere else the rules must be equal.
pub fn peer_mismatch(ours: &Value, theirs: &Value) -> Option<String> {
    if network(ours) != network(theirs) { return Some(format!("other network): network '{}', ours '{}'", network(theirs), network(ours))); }
    if ours == theirs || (is_legacy(ours) && is_legacy(theirs)) { return None; }
    Some(format!("other rules): rules hash {}, ours {}", hash(theirs), hash(ours)))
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

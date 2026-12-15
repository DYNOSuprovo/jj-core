//! The entry checkpoint of a node: one block that the chain must contain (join.rs says where it comes from).
//!
//! It is a rule of admission, not of the fork choice: up to the checkpoint's height the node takes only the checkpoint block and its
//! ancestors, so no other chain can grow in the node at all, whatever its work or its finality votes say. Which blocks are the
//! ancestors follows from the hashes: a block's hash covers its parent's hash, so the list of blocks that a peer serves downward from
//! the checkpoint cannot be forged. A chain above the checkpoint contains it, because every block needs its parent.
//!
//! Why `Chain::checkpoint` (--finality-checkpoint) is not enough for a new node: it is asked in the fork choice between branches that are
//! already loaded. While the checkpoint block is not loaded it excludes nothing, and without finality v2 it is not asked at all. A
//! new node could settle on another chain first and throw away the states it needs to leave it.
use crate::chain::{block_hash, block_hash_legacy};
use crate::chain_file::Lines;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub height: i64,
    pub hash: String,
    /// verified ancestors of the checkpoint (and itself); emptied once the checkpoint block is in the chain
    path: HashSet<String>,
    /// the tip the node followed when the checkpoint was set (a chain file from before it)
    from: Option<String>,
}
impl Pin {
    pub fn new(height: i64, hash: &str) -> Pin { Pin { height, hash: hash.into(), path: HashSet::new(), from: None } }
    pub fn learn(&mut self, path: Vec<String>) { self.path.extend(path); }
    /// may this block enter the chain while the checkpoint block is not in it yet
    pub fn allows(&self, height: i64, hash: &str) -> bool { height > self.height || self.path.contains(hash) }
    /// `tip`: what the node follows now; if that turns out to be another branch, the node reports that it left it
    pub fn following(mut self, tip: &str) -> Pin { self.from = Some(tip.into()); self }
    /// the checkpoint block is stored; gives back the tip of `following`
    pub fn reached(&mut self) -> Option<String> { self.path = HashSet::new(); self.from.take() }
}
/// A branch the node had followed and gave up, because it does not contain the checkpoint block
#[derive(Debug, Clone, PartialEq)]
pub struct Left {
    /// its highest block
    pub tip: String,
    pub height: i64,
    /// the last block it shares with the checkpoint's chain (0: none)
    pub after: i64,
    /// the hashes of its blocks, highest first
    pub blocks: Vec<String>,
}
impl Left {
    pub fn text(&self, pin: &Pin) -> String {
        format!("BRANCH LEFT: this node followed a branch up to block {} {}. It leaves the chain after block {} and does not contain the signed checkpoint block {} {}, so the node gave it up and follows the chain with that block. Payments in the {} blocks of the branch do not count",
            self.height, self.tip, self.after, pin.height, pin.hash, self.blocks.len())
    }
    /// for /status and join.json; `file`: where its blocks are now
    pub fn json(&self, file: Option<String>) -> Value { serde_json::json!({ "height": self.height, "tip": self.tip, "after": self.after, "blocks": self.blocks.len(), "why": "does not contain the checkpoint block", "file": file }) }
}
/// Stored blocks that a chain file holds besides the checkpoint's chain, collected while the file is read: the one among them that the node would
/// have followed without the checkpoint is the branch it leaves.
#[derive(Default)]
pub struct Aside(HashMap<String, (String, i64, f64)>);
impl Aside {
    /// Block `b`, refused with `why`. `work`: total work up to its parent on the chain, if the chain has it. True: it belongs to such a branch.
    pub fn note(&mut self, b: &Value, why: &str, parent_work: Option<f64>, own_work: f64) -> bool {
        let (Some(hash), Some(prev), Some(h)) = (b["hash"].as_str(), b["onceki"].as_str(), b["yukseklik"].as_i64()) else { return false };
        let below = match self.0.get(prev) { Some(x) if why == "unknown-parent" || why == "checkpoint" => Some(x.2), _ if why == "checkpoint" => Some(parent_work.unwrap_or(0.0)), _ => None };
        if let Some(w) = below { self.0.insert(hash.to_string(), (prev.to_string(), h, w + own_work)); }
        below.is_some()
    }
    /// the branch with the most work, if that is more than `work`, the total work of the chain that was loaded
    pub fn left(&self, work: f64) -> Option<Left> {
        let (tip, (_, height, _)) = self.0.iter().filter(|(_, x)| x.2 > work).max_by(|a, b| a.1 .2.total_cmp(&b.1 .2).then(b.0.cmp(a.0)))?;
        let (mut blocks, mut x) = (Vec::new(), tip.as_str());
        while let Some((prev, _, _)) = self.0.get(x) { blocks.push(x.to_string()); x = prev; }
        Some(Left { tip: tip.clone(), height: *height, after: height - blocks.len() as i64, blocks })
    }
}
/// From `blocks` (in any order): the checkpoint block and its ancestors, as far down as they are there. Every hash is computed from the
/// content. None if the checkpoint block is not among them, or is not at `height`.
pub fn path_to(blocks: &[Value], height: i64, hash: &str) -> Option<Vec<String>> {
    let by_hash: HashMap<&str, &Value> = blocks.iter().filter_map(|b| Some((b["hash"].as_str()?, b))).collect();
    path_with(|h| by_hash.get(h).map(|b| Cow::Borrowed(*b)), height, hash)
}
/// `path_to` for the blocks in a chain file, which is not kept in memory for it
pub fn path_in_file(file: &Path, height: i64, hash: &str) -> std::io::Result<Option<Vec<String>>> {
    let (mut lines, mut places) = (Lines::open(file)?, HashMap::<String, (u64, usize)>::new());
    while let Some((_, at, line)) = lines.read()? { if let Some(h) = serde_json::from_str::<Value>(line).ok().as_ref().and_then(|b| b["hash"].as_str()) { places.insert(h.to_string(), (at, line.len())); } }
    if !places.contains_key(hash) { return Ok(None); }
    let mut f = std::fs::File::open(file)?;
    let mut read = |(at, len): (u64, usize)| -> Option<Value> { let mut b = vec![0; len]; f.seek(SeekFrom::Start(at)).ok()?; f.read_exact(&mut b).ok()?; serde_json::from_slice(&b).ok() };
    Ok(path_with(|h| places.get(h).and_then(|p| read(*p)).map(Cow::Owned), height, hash))
}
fn path_with<'a>(mut block: impl FnMut(&str) -> Option<Cow<'a, Value>>, height: i64, hash: &str) -> Option<Vec<String>> {
    let (mut path, mut at, mut h) = (Vec::new(), hash.to_string(), height);
    while let Some(b) = block(&at) {
        // with the finality records field or without it, as in the sync; add_block decides which one the height needs
        if b["yukseklik"].as_i64() != Some(h) || (block_hash(&b) != at && block_hash_legacy(&b) != at) { break; }
        path.push(std::mem::replace(&mut at, b["onceki"].as_str().unwrap_or("").to_string()));
        h -= 1;
    }
    (!path.is_empty()).then_some(path)
}

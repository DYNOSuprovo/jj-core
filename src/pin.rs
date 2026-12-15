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
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub height: i64,
    pub hash: String,
    /// verified ancestors of the checkpoint (and itself); emptied once the checkpoint block is in the chain
    path: HashSet<String>,
}
impl Pin {
    pub fn new(height: i64, hash: &str) -> Pin { Pin { height, hash: hash.into(), path: HashSet::new() } }
    pub fn learn(&mut self, path: Vec<String>) { self.path.extend(path); }
    /// may this block enter the chain while the checkpoint block is not in it yet
    pub fn allows(&self, height: i64, hash: &str) -> bool { height > self.height || self.path.contains(hash) }
    pub fn reached(&mut self) { self.path = HashSet::new(); }
}
/// From `blocks` (in any order): the checkpoint block and its ancestors, as far down as they are there. Every hash is computed from the
/// content. None if the checkpoint block is not among them, or is not at `height`.
pub fn path_to(blocks: &[Value], height: i64, hash: &str) -> Option<Vec<String>> {
    let by_hash: HashMap<&str, &Value> = blocks.iter().filter_map(|b| Some((b["hash"].as_str()?, b))).collect();
    let (mut path, mut at, mut h) = (Vec::new(), hash, height);
    while let Some(b) = by_hash.get(at) {
        // with the finality records field or without it, as in the sync; add_block decides which one the height needs
        if b["yukseklik"].as_i64() != Some(h) || (block_hash(b) != at && block_hash_legacy(b) != at) { break; }
        path.push(at.to_string());
        at = b["onceki"].as_str().unwrap_or("");
        h -= 1;
    }
    (!path.is_empty()).then_some(path)
}

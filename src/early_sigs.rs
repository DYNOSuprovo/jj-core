//! Finality signatures (v1) that arrive before their block. Who may sign a block is known only with the state before it, so these
//! cannot be judged yet. They are checked (the signature itself), kept within limits and not passed on; the node takes them out and
//! judges them when the block arrives.
//!
//! Anyone can make addresses and sign made-up hashes, so a valid signature alone is worth little. An address that is a finality member
//! at this node's tip is very likely one for the missing block too: its signatures have their own room, which nobody else can take.
//! All other addresses share a small room (a node that is far behind does not know the members yet). What finds no room is not
//! lost for good: peers serve the signatures of final blocks (`/finality-votes`), and those are asked for after the block.
use std::collections::{HashMap, VecDeque};

/// signatures per block hash from addresses that are no members at the tip
pub const OTHERS_PER_BLOCK: usize = 128;
/// block hashes that only such addresses signed; the oldest goes first
pub const OTHERS_BLOCKS: usize = 128;
/// missing blocks one member's signatures are kept for; its own oldest goes first
pub const BLOCKS_PER_MEMBER: usize = 64;

pub struct Early { pub address: String, pub sig: String, pub sender: Option<String>, member: bool }
#[derive(Default)]
pub struct EarlySigs {
    blocks: HashMap<String, Vec<Early>>,
    /// blocks without a member's signature, oldest first
    others: VecDeque<String>,
    /// member -> the blocks it signed, oldest first
    members: HashMap<String, VecDeque<String>>,
}
impl EarlySigs {
    /// Offers a signature for a block this node does not have. `valid` (the expensive part) is asked last, only if there is room for
    /// the signature. True: kept.
    pub fn offer(&mut self, hash: &str, address: &str, sig: &str, sender: Option<&str>, member: bool, valid: impl FnOnce() -> bool) -> bool {
        if let Some(l) = self.blocks.get(hash) {
            if l.iter().any(|x| x.address == address) { return false; }
            if !member && l.iter().filter(|x| !x.member).count() >= OTHERS_PER_BLOCK { return false; }
        }
        if !valid() { return false; }
        let l = self.blocks.entry(hash.to_string()).or_default();
        let had_member = l.iter().any(|x| x.member);
        let new_block = l.is_empty();
        l.push(Early { address: address.to_string(), sig: sig.to_string(), sender: sender.map(String::from), member });
        if member {
            if !had_member && !new_block { self.others.retain(|x| x != hash); }
            let own = self.members.entry(address.to_string()).or_default();
            own.push_back(hash.to_string());
            let oldest = if own.len() > BLOCKS_PER_MEMBER { own.pop_front() } else { None };
            if let Some(old) = oldest { self.drop_member_sig(&old, address); }
        } else if new_block { self.others.push_back(hash.to_string()); }
        while self.others.len() > OTHERS_BLOCKS { if let Some(old) = self.others.pop_front() { self.blocks.remove(&old); } }
        true
    }
    fn drop_member_sig(&mut self, hash: &str, address: &str) {
        let Some(l) = self.blocks.get_mut(hash) else { return };
        l.retain(|x| x.address != address);
        if l.is_empty() { self.blocks.remove(hash); } else if !l.iter().any(|x| x.member) { self.others.push_back(hash.to_string()); }
    }
    /// The block arrived: its signatures, in the order they came.
    pub fn take(&mut self, hash: &str) -> Vec<Early> {
        let Some(l) = self.blocks.remove(hash) else { return Vec::new() };
        if !l.iter().any(|x| x.member) { self.others.retain(|x| x != hash); }
        for x in l.iter().filter(|x| x.member) {
            if let Some(own) = self.members.get_mut(&x.address) { own.retain(|h| h != hash); if own.is_empty() { self.members.remove(&x.address); } }
        }
        l
    }
    /// (blocks, signatures) held
    pub fn size(&self) -> (usize, usize) { (self.blocks.len(), self.blocks.values().map(|l| l.len()).sum()) }
}

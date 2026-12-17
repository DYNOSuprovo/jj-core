//! Locked coins for swaps with another chain (rules key `swapHeight`; docs/SPECIFICATION.md, 5.6). `takas-kilit` locks coins for a recipient
//! under a SHA-256 hash; `takas-al` gives them to the recipient for the secret behind the hash, or, without them, back to the sender. What nobody
//! took returns to the sender by itself. This module holds the locks of one chain state; `chain` applies the transactions and the end of a block.
//!
//! A lock is over when a height AND a time are reached. Height alone could come early against the clock of the other chain (blocks can come fast
//! until the difficulty follows). Time alone could pass while no block was made, and the recipient would have had no block to take the coins in.
//!
//! Only the recipient can take the coins, with the fee out of them. If anybody could, the sender, who knows the secret, could let a claim with
//! a low fee wait in the queues and so keep out the recipient's own.
//!
//! The secret can have any length up to `SECRET_MAX`. Its maker shows it on the other chain first; the recipient needs it here afterwards. A secret that
//! the other chain takes and this one refuses would cost the recipient everything, and a hash does not show the length of what is behind it.
use crate::chain::Config;
use crate::pmap::PMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    /// who locked the coins and gets back what is not taken
    pub from: String,
    /// who can take them
    pub to: String,
    pub amount: i64,
    /// SHA-256 of the secret that opens the lock, hex
    pub hash: String,
    /// the lock is over at the end of the first block with a height of at least `height` and a time of at least `time`
    pub height: i64,
    pub time: i64,
    /// From which time on it returns: None until its end height is reached, then the later of its end time and the time of the block that reached the
    /// height. Returns go in this order, so a lock that is over waits only for those in front of it: no end time can name a place further ahead.
    pub returns: Option<i64>,
}
/// Every open lock of a chain state, by id (SHA-256 of the signed text of its `takas-kilit`), with the order in which they end.
/// The order is kept, not searched: a block must not have to look at every lock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swaps {
    open: PMap<str, Lock>,
    /// (end height, id) of the locks whose height has not been reached
    early: PMap<(i64, String), ()>,
    /// (return time, id) of the locks whose height has been reached
    due: PMap<(i64, String), ()>,
}
impl Swaps {
    pub fn get(&self, id: &str) -> Option<&Lock> { self.open.get(id) }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Lock)> { self.open.iter() }
    /// the part of the supply held in locks
    pub fn total(&self) -> i64 { self.open.values().map(|l| l.amount).sum() }
    /// `l` with `returns` None. The id is new: it covers the sender and the sequence number.
    pub fn lock(&mut self, id: String, l: Lock) {
        self.early.insert((l.height, id.clone()), ());
        self.open.insert(id, l);
    }
    pub fn take(&mut self, id: &str) -> Option<Lock> {
        let l = self.open.remove(id)?;
        match l.returns { None => self.early.remove(&(l.height, id.to_string())), Some(t) => self.due.remove(&(t, id.to_string())) };
        Some(l)
    }
    /// End of the block at `height` with the time `time`: the locks whose height is reached become due, then the due ones whose return time is reached leave;
    /// returns them. At most `limit` of each in one block, the others follow in the next ones.
    pub fn release(&mut self, height: i64, time: i64, limit: usize) -> Vec<Lock> {
        let reached: Vec<(i64, String)> = self.early.keys().take_while(|k| k.0 <= height).take(limit).cloned().collect();
        for k in reached {
            self.early.remove(&k);
            let l = self.open.get_mut(&k.1).unwrap();
            let t = l.time.max(time);
            l.returns = Some(t);
            self.due.insert((t, k.1), ());
        }
        let over: Vec<(i64, String)> = self.due.keys().take_while(|k| k.0 <= time).take(limit).cloned().collect();
        over.into_iter().filter_map(|k| self.take(&k.1)).collect()
    }
}

/// The limits for one block, from the parameter schedule (`chain::PARAMS`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwapRules { pub min: i64, pub min_blocks: i64, pub max_blocks: i64, pub max_time: i64, pub returns: usize }
impl SwapRules {
    /// None without `swapHeight` and below it: there are no locks
    pub fn at(config: &Config, height: i64) -> Option<SwapRules> {
        config.swap_height.filter(|s| height >= *s)?;
        let p = |name: &str| config.param(name, height);
        Some(SwapRules { min: p("swapMin"), min_blocks: p("swapMinBlocks"), max_blocks: p("swapMaxBlocks"), max_time: p("swapMaxTime"), returns: p("swapReturnsPerBlock") as usize })
    }
}
/// The longest secret, in bytes: what the XRP Ledger allows at most; Nimiq and Stellar allow 64. A claim with it has at most 700 code units, whatever
/// the network's name and the amounts (tests/swap_rules.rs).
pub const SECRET_MAX: usize = 128;
/// Is this the one way to write a secret: lower-case hex of 0 to `SECRET_MAX` bytes?
pub fn is_secret(s: &str) -> bool { s.len() % 2 == 0 && s.len() <= 2 * SECRET_MAX && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) }
/// Does this secret (`is_secret`) open a lock with this hash?
pub fn opens(secret: &str, hash: &str) -> bool {
    use sha2::{Digest, Sha256};
    hex::decode(secret).map_or(false, |b| hex::encode(Sha256::digest(&b)) == hash)
}

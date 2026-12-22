//! Another chain, as a swap needs it. One module per chain implements `Other`; the runner (`swap_run`), the checks (`deal`), the texts and the files are the
//! same for all of them. What a new chain has to bring is this trait, an entry in `deal::COUNTERPARTS` and a row in PROTOCOL.md, "Locked swaps".
//!
//! How the truth about the chain is found is part of every module: the terms of a lock from its own signed bytes, never from what a node says about it; that it
//! is there and final only if every named node says so. The one exception is `shown`: a secret proves itself by its hash.
use crate::deal::{Counterpart, OtherLock};
use serde_json::Value;

pub type Outcome<T> = Result<T, String>;
/// A lock that was made and not yet sent. `id`: what the module finds it by again; `until`: after this time (ms) the bytes can enter no block any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made { pub id: String, pub bytes: Vec<u8>, pub until: i64 }
/// Where the coins of a lock are
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// not in the chain
    Nowhere,
    /// in the lock
    Open,
    /// at the recipient; `true`: final
    Taken(bool),
    /// back at the sender; `true`: final
    Returned(bool),
}
pub trait Other {
    /// name, network, limits (`deal::COUNTERPARTS`)
    fn about(&self) -> &'static Counterpart;
    /// Are there enough nodes, and does every one of them run the network of this coin? Asked before every step.
    fn check(&self) -> Outcome<()>;
    /// the own address, where locked coins return to and taken ones arrive
    fn address(&self) -> String;
    fn is_address(&self, text: &str) -> bool;
    /// Can this address lock the amount: is there enough, with fees and whatever the chain keeps back?
    fn can_lock(&self, amount: i64) -> Outcome<()>;
    /// Is this much at an address of somebody else now? Only a hint for people: anybody can name an address with coins. None: it could not be seen
    fn holds(&self, _address: &str, _amount: i64) -> Option<bool> { None }
    /// Can this address take coins out of a lock? Asked before the JJ are locked. On some chains an address has to exist, or needs coins for the fee.
    fn can_take(&self) -> Outcome<()>;
    fn lock(&self, to: &str, amount: i64, hash: &[u8; 32], end: i64, now: i64) -> Outcome<Made>;
    /// To every node. Their answers are not looked at: whether it arrived is seen in the chain.
    fn send(&self, bytes: &[u8]);
    /// The locks with this hash that this sender made, read from their own bytes and shown by every node; and why one was left out
    fn find(&self, from: &str, hash: &str) -> Outcome<(Vec<(String, OtherLock)>, Option<String>)>;
    /// Every node has to agree. An error if one is silent.
    fn place(&self, id: &str) -> Outcome<Place>;
    /// The secret, if any node shows a transaction with it, also a failed one
    fn shown(&self, id: &str, hash: &[u8; 32]) -> Option<Vec<u8>>;
    /// Signs anew and sends, every time it is called
    fn take(&self, id: &str, hash: &[u8; 32], secret: &[u8; 32]) -> Outcome<()>;
    fn refund(&self, id: &str) -> Outcome<()>;
}
/// A node's list of transactions, page after page to its end, or until `each` says that it has seen enough. Anybody can fill an address with junk for next to
/// nothing, so a list that is cut off is no answer: a claim, and the secret in it, could be buried under it. `page`: from where (null: the newest), to the
/// entries and where the next page begins (null: that was all).
pub fn pages(mut page: impl FnMut(&Value) -> Outcome<(Vec<Value>, Value)>, mut each: impl FnMut(&Value) -> bool) -> Outcome<()> {
    let (begun, mut at) = (std::time::Instant::now(), Value::Null);
    loop {
        let (entries, next) = page(&at)?;
        if entries.iter().any(|x| each(x)) || next.is_null() { return Ok(()); }
        if next == at || begun.elapsed().as_secs() > 600 { return Err("A node's list of transactions does not end. Use another node.".into()); }
        at = next;
    }
}
pub fn different<T: PartialEq>(all: impl IntoIterator<Item = T>) -> Vec<T> { let mut l = Vec::new(); for x in all { if !l.contains(&x) { l.push(x); } } l }
/// Enough different nodes for this coin?
pub fn enough(nodes: &[String], about: &Counterpart) -> Outcome<()> {
    let mut l: Vec<&String> = nodes.iter().collect();
    l.sort();
    l.dedup();
    if l.len() < about.nodes_needed { return Err(format!("{} different nodes are needed for {}.", about.nodes_needed, about.coin)); }
    Ok(())
}

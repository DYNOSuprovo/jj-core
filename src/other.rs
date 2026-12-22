//! Another chain, as a swap needs it. One module per chain implements `Other`; the runner (`swap_run`), the checks (`deal`), the texts and the files are the
//! same for all of them. What a new chain has to bring is this trait, an entry in `deal::COUNTERPARTS` and a row in PROTOCOL.md, "Locked swaps".
//!
//! How the truth about the chain is found is part of every module: the terms of a lock from its own signed bytes, never from what a node says about it; that it
//! is there and final only if every named node says so. The one exception is `shown`: a secret proves itself by its hash.
use crate::deal::{Counterpart, OtherLock};
use ed25519_dalek::{Signer, SigningKey};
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
/// A signature by the owner of an address of the other chain: public key and signature. It names one request (`deal::Ask`), so it is of no use for another
/// one. The text can be no transaction: XRP signs over "STX\0" first, and in a Nimiq one these first letters would be a length of 27,000 bytes.
fn owner_text(request: &str) -> String { format!("jj-takas-odeyen|{}", request) }
pub fn proof(key: &SigningKey, request: &str) -> String { format!("{}.{}", hex::encode(key.verifying_key().as_bytes()), hex::encode(key.sign(owner_text(request).as_bytes()).to_bytes())) }
/// Does this proof show that whoever made this request has the key of the address?
pub fn proves(coin: &str, address: &str, request: &str, proof: &str) -> bool {
    let Some((key, signature)) = proof.split_once('.') else { return false };
    if !key.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) { return false; }
    let Some(k) = hex::decode(key).ok().and_then(|k| <[u8; 32]>::try_from(k).ok()) else { return false };
    let its = match coin { "NIM" | "NIM-test" => crate::nimiq::write_address(&crate::nimiq::address_of(&k)), "XRP" | "XRP-test" => crate::xrp::write_address(&crate::xrp::address_of(&[&[0xED][..], &k].concat())), _ => return false };
    // the JJ form of a public key, and with it the strict check of signatures
    its == address && crate::chain::sig_valid(&format!("302a300506032b6570032100{}", hex::encode(k)), signature, owner_text(request).as_bytes())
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
    /// `proof` with the key of the own address
    fn prove(&self, request: &str) -> String;
    /// Is this much at an address of somebody else now? None: it could not be seen. Whose address it is, `proves` says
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_key_of_the_address_proves_it_and_for_one_request() {
        let (k, l) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
        let raw = |k: &SigningKey| *k.verifying_key().as_bytes();
        let nim = |k: &SigningKey| crate::nimiq::write_address(&crate::nimiq::address_of(&raw(k)));
        let xrp = |k: &SigningKey| crate::xrp::write_address(&crate::xrp::address_of(&[&[0xED][..], &raw(k)].concat()));
        for (coin, mine, theirs) in [("NIM-test", nim(&k), nim(&l)), ("XRP-test", xrp(&k), xrp(&l))] {
            let p = proof(&k, "r");
            assert!(proves(coin, &mine, "r", &p));
            assert!(!proves(coin, &mine, "s", &p) && !proves(coin, &theirs, "r", &p) && !proves(coin, &mine, "r", &proof(&l, "r")) && !proves("BTC", &mine, "r", &p));
            // one form only: no capitals, nothing before or after
            for bad in [p.to_uppercase(), format!("{p}."), format!(" {p}"), p[1..].into(), String::new(), ".".into()] { assert!(!proves(coin, &mine, "r", &bad), "{}", bad); }
        }
    }
}

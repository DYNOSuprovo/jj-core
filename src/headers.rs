//! What the node keeps in memory of every block of the chain, for as long as it runs: about a hundred bytes each (`Headers`). Hashes are text everywhere else, in the
//! protocol, the files and the functions of `Chain`; here they are 32 bytes (`Id`).
use std::collections::HashMap;

/// A block hash. Every hash of a stored block was computed by this program, so it has one spelling: 64 lower-case hex digits. The root of the
/// unnamed network is the text "0"; inside it is 32 zero bytes, and the text of 64 zeros is no hash at all: the two must not be taken for each other.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Id([u8; 32]);
const ZERO: Id = Id([0; 32]);
impl Id {
    /// None: not a hash in that spelling, so no known block has it
    pub fn of(text: &str) -> Option<Id> {
        if text == "0" { return Some(ZERO); }
        if text.len() != 64 || text.bytes().any(|c| c.is_ascii_uppercase()) { return None; }
        let mut k = [0; 32];
        hex::decode_to_slice(text, &mut k).ok()?;
        Some(Id(k)).filter(|k| *k != ZERO)
    }
    pub fn text(&self) -> String { if *self == ZERO { "0".into() } else { hex::encode(self.0) } }
    pub fn bytes(&self) -> [u8; 32] { self.0 }
}

/// "no such value" in a `Block`; the numbers of blocks stay within 2^53
const NONE: i64 = i64::MIN;
pub struct Block {
    pub prev: Id,
    pub height_field: i64,
    time: i64,
    work: i64,
    /// the work of its chain up to it
    pub total: f64,
}
impl Block {
    /// `time`, `work`: None for a block from before `timedHeight`
    pub fn new(height_field: i64, prev: Id, time: Option<i64>, work: Option<i64>, total: f64) -> Block { Block { prev, height_field, time: time.unwrap_or(NONE), work: work.unwrap_or(NONE), total } }
    pub fn time_(&self) -> Option<i64> { Some(self.time).filter(|x| *x != NONE) }
    pub fn work(&self) -> Option<i64> { Some(self.work).filter(|x| *x != NONE) }
}

/// Every known block by its hash, and the root, which is no block but has a height (0)
pub struct Headers { root: Id, pub root_height: i64, map: HashMap<Id, Block> }
impl Headers {
    pub fn new(root: &str) -> Headers { Headers { root: Id::of(root).expect("the root is a hash"), root_height: 0, map: HashMap::new() } }
    pub fn len(&self) -> usize { self.map.len() }
    pub fn is_empty(&self) -> bool { self.map.is_empty() }
    pub fn at(&self, id: &Id) -> Option<&Block> { self.map.get(id) }
    pub fn get(&self, hash: &str) -> Option<&Block> { self.at(&Id::of(hash)?) }
    /// is this a known block (the root is none)
    pub fn contains_key(&self, hash: &str) -> bool { self.get(hash).is_some() }
    /// the hash must be one (the caller has computed it)
    pub fn insert(&mut self, hash: &str, b: Block) { self.map.insert(Id::of(hash).expect("a computed hash"), b); }
    pub fn iter(&self) -> impl Iterator<Item = (String, &Block)> { self.map.iter().map(|(k, b)| (k.text(), b)) }
    pub fn values(&self) -> impl Iterator<Item = &Block> { self.map.values() }
    /// height of a block or of the root
    pub fn height(&self, id: &Id) -> Option<i64> { if *id == self.root { Some(self.root_height) } else { self.at(id).map(|b| b.height_field) } }
    /// The block or the root at `height` on the chain of `from`. None: `height` is above `from`, or not known.
    pub fn ancestor(&self, from: Id, height: i64) -> Option<Id> {
        let mut x = from;
        let mut h = self.height(&x)?;
        if h < height { return None; }
        while h > height { x = self.at(&x)?.prev; h -= 1; }
        Some(x)
    }
}
impl<Q: AsRef<str> + ?Sized> std::ops::Index<&Q> for Headers { type Output = Block; fn index(&self, hash: &Q) -> &Block { self.get(hash.as_ref()).expect("a known block") } }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{block_hash, find_work, Chain, Config};
    use serde_json::json;
    #[test]
    fn only_the_one_spelling_of_a_hash_is_a_hash() {
        let h = format!("{}a", "0".repeat(63));
        assert_eq!(Id::of(&h).unwrap().text(), h);
        assert_eq!(Id::of("0").unwrap().text(), "0");
        for x in ["", "00", &h.to_uppercase(), &h[1..], &format!("0{h}"), &"0".repeat(64), &"g".repeat(64), &format!("+{}", &h[1..]), &"\u{e9}".repeat(32)] { assert!(Id::of(x).is_none(), "{x:?}"); }
    }
    /// The root of the unnamed network is "0". A first block that names its parent with 64 zeros is another block, without a known parent.
    #[test]
    fn sixty_four_zeros_are_not_the_root() {
        for (parent, want) in [("0".repeat(64), Err("unknown-parent")), ("0".to_string(), Ok(()))] {
            let mut z = Chain::new_(Config::from_rules(&json!({}), 1));
            let (mut b, _) = z.candidate("m", 10, 0);
            b["onceki"] = json!(parent);
            find_work(&mut b, None, 1, 0, u64::MAX).unwrap();
            assert_eq!(b["hash"], block_hash(&b));
            assert_eq!((z.add_header(&b, 0), z.add_block(&b, 0)), (want, if want.is_ok() { Err("exists") } else { want }));
            assert_eq!((z.height_of(&parent), z.work_of(&parent)), if want.is_ok() { (Some(0), Some(0.0)) } else { (None, None) });
        }
    }
    #[test]
    fn a_block_costs_about_a_hundred_bytes() { assert_eq!(std::mem::size_of::<(Id, Block)>(), 96); }
}

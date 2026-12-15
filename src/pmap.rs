//! A persistent ordered map: `clone` copies one pointer, and what two copies have in common exists once. The states of the last blocks are held this way
//! (`chain::State`), and the data of finality (`finality::BranchState`).
//!
//! It is a B+ tree of nodes with at most `MOST` entries, every leaf at the same depth. The only way to a changeable node is `Arc::make_mut`, which
//! first copies a node that another map also holds: a write can never be seen by another copy, and nobody has to remember to undo anything.
//! - Order: by key, as in a `BTreeMap`. The shape of the tree depends on the order of the writes, and nothing a caller can ask for depends on the shape.
//! - Depth: every node that is split leaves two halves, so it is at most log(writes) to the base `MOST` / 2, whatever the keys are. Recursion (`put`, `take`,
//!   and the release of a tree) goes down the tree and no further. (A tree balanced by hashes of the keys would not do for
//!   addresses: somebody who looks for suitable ones can make it as deep as he pays for.)
//! - A node that becomes empty is removed; nodes that become small are not joined. That costs some memory after many deletions and nothing else.
use std::borrow::Borrow;
use std::sync::Arc;

/// entries per node. Measured with 8, 16 and 32: smaller nodes cost more pointers, larger ones more copying per changed entry.
const MOST: usize = 16;

/// `K` is the key as it is looked up (`str`); the map holds `Arc<K>`, so a copied node does not copy its keys.
pub struct PMap<K: ?Sized, V> { root: Option<Arc<Node<K, V>>>, len: usize }
enum Node<K: ?Sized, V> {
    Leaf(Vec<(Arc<K>, V)>),
    /// the children, each with a key that is not above any key in it and above every key before it. The first one's key is not looked at:
    /// everything below the second one's belongs there.
    Inner(Vec<(Arc<K>, Arc<Node<K, V>>)>),
}
impl<K: ?Sized, V: Clone> Clone for Node<K, V> {
    fn clone(&self) -> Self { match self { Node::Leaf(l) => Node::Leaf(l.clone()), Node::Inner(l) => Node::Inner(l.clone()) } }
}
impl<K: ?Sized, V> Clone for PMap<K, V> { fn clone(&self) -> Self { PMap { root: self.root.clone(), len: self.len } } }
impl<K: ?Sized, V> Default for PMap<K, V> { fn default() -> Self { PMap { root: None, len: 0 } } }

/// the child a key belongs to
fn child<K: ?Sized + Ord, T>(l: &[(Arc<K>, T)], k: &K) -> usize { l.partition_point(|x| *x.0 <= *k).max(1) - 1 }
fn find<K: ?Sized + Ord, T>(l: &[(Arc<K>, T)], k: &K) -> Result<usize, usize> { l.binary_search_by(|x| (*x.0).cmp(k)) }
/// Puts an entry into a node. Returns the upper half, with its first key, if that made the node too large.
fn add<K: ?Sized, T>(l: &mut Vec<(Arc<K>, T)>, i: usize, x: (Arc<K>, T)) -> Option<(Arc<K>, Vec<(Arc<K>, T)>)> {
    if l.len() == l.capacity() { l.reserve_exact(1); }          // most nodes are kept as they are for many blocks: no room to spare
    l.insert(i, x);
    if l.len() <= MOST { return None; }
    let upper = l.split_off(l.len() / 2);
    l.shrink_to_fit();
    Some((upper[0].0.clone(), upper))
}
impl<K: ?Sized + Ord, V: Clone> Node<K, V> {
    /// returns the value that was there, and the new node to put after this one if this one was split
    #[allow(clippy::type_complexity)]
    fn put(node: &mut Arc<Self>, k: Arc<K>, v: V) -> (Option<V>, Option<(Arc<K>, Arc<Self>)>) {
        match Arc::make_mut(node) {
            Node::Leaf(l) => match find(l, &k) {
                Ok(i) => (Some(std::mem::replace(&mut l[i].1, v)), None),
                Err(i) => (None, add(l, i, (k, v)).map(|(k, l)| (k, Arc::new(Node::Leaf(l))))),
            },
            Node::Inner(l) => {
                let i = child(l, &k);
                let (old, new) = Self::put(&mut l[i].1, k, v);
                (old, new.and_then(|x| add(l, i + 1, x)).map(|(k, l)| (k, Arc::new(Node::Inner(l)))))
            }
        }
    }
    /// takes out a key that is in this node; true: nothing is left
    fn take(node: &mut Arc<Self>, k: &K) -> (Option<V>, bool) {
        match Arc::make_mut(node) {
            Node::Leaf(l) => (find(l, k).ok().map(|i| l.remove(i).1), l.is_empty()),
            Node::Inner(l) => {
                let i = child(l, k);
                let (v, empty) = Self::take(&mut l[i].1, k);
                if empty { l.remove(i); }
                (v, l.is_empty())
            }
        }
    }
}
impl<K: ?Sized + Ord, V> PMap<K, V> {
    pub fn new() -> Self { PMap::default() }
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }
    /// the entry of a key, with the key as the map holds it
    pub fn get_entry(&self, k: &K) -> Option<(&Arc<K>, &V)> {
        let mut node = self.root.as_deref()?;
        loop {
            match node {
                Node::Leaf(l) => return find(l, k).ok().map(|i| (&l[i].0, &l[i].1)),
                Node::Inner(l) => node = &l[child(l, k)].1,
            }
        }
    }
    pub fn get(&self, k: &K) -> Option<&V> { self.get_entry(k).map(|x| x.1) }
    pub fn contains_key(&self, k: &K) -> bool { self.get(k).is_some() }
    /// every entry, in key order
    pub fn iter(&self) -> Iter<'_, K, V> {
        let mut i = Iter { above: Vec::new(), leaf: [].iter() };
        if let Some(n) = self.root.as_deref() { i.enter(n); }
        i
    }
    /// the entries whose key is `lo` or above, in key order
    pub fn from(&self, lo: &K) -> Iter<'_, K, V> {
        let mut i = Iter { above: Vec::new(), leaf: [].iter() };
        let mut next = self.root.as_deref();
        while let Some(n) = next.take() {
            match n {
                Node::Leaf(l) => i.leaf = l[l.partition_point(|x| *x.0 < *lo)..].iter(),
                Node::Inner(l) => { let c = child(l, lo); i.above.push(l[c + 1..].iter()); next = Some(&l[c].1); }
            }
        }
        i
    }
    pub fn keys(&self) -> impl Iterator<Item = &K> { self.iter().map(|x| x.0) }
    pub fn values(&self) -> impl Iterator<Item = &V> { self.iter().map(|x| x.1) }
}
impl<K: ?Sized + Ord, V: Clone> PMap<K, V> {
    /// returns the value that was there; the key that was there stays
    pub fn insert(&mut self, k: impl Into<Arc<K>>, v: V) -> Option<V> {
        let k = k.into();
        let Some(root) = self.root.as_mut() else {
            (self.root, self.len) = (Some(Arc::new(Node::Leaf(vec![(k, v)]))), 1);
            return None;
        };
        let (old, upper) = Node::put(root, k, v);
        if let Some(upper) = upper { let lower = (upper.0.clone(), root.clone()); *root = Arc::new(Node::Inner(vec![lower, upper])); }
        if old.is_none() { self.len += 1; }
        old
    }
    pub fn remove(&mut self, k: &K) -> Option<V> {
        if !self.contains_key(k) { return None; }          // nothing is copied for nothing
        let (v, empty) = Node::take(self.root.as_mut()?, k);
        self.len -= 1;
        if empty { self.root = None; }
        while let Some(Node::Inner(l)) = self.root.as_deref() { if l.len() > 1 { break; } let only = l[0].1.clone(); self.root = Some(only); }
        v
    }
    pub fn get_mut(&mut self, k: &K) -> Option<&mut V> {
        if !self.contains_key(k) { return None; }
        let mut node = self.root.as_mut()?;
        loop {
            match Arc::make_mut(node) {
                Node::Leaf(l) => return find(l, k).ok().map(|i| &mut l[i].1),
                Node::Inner(l) => { let i = child(l, k); node = &mut l[i].1; }
            }
        }
    }
    /// as in a `BTreeMap`: `entry(k).or_insert(v)`, `entry(k).or_default()`
    pub fn entry<Q: Borrow<K> + Into<Arc<K>>>(&mut self, k: Q) -> Entry<'_, K, V, Q> { Entry { map: self, key: k } }
    /// keeps the entries for which `keep` holds; only what leaves is written
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let mut gone: Vec<Arc<K>> = Vec::new();
        let mut i = self.iter();
        while let Some((k, v)) = i.next_entry() { if !keep(k, v) { gone.push(k.clone()); } }
        for k in gone { self.remove(&k); }
    }
}
pub struct Entry<'a, K: ?Sized, V, Q> { map: &'a mut PMap<K, V>, key: Q }
impl<'a, K: ?Sized + Ord, V: Clone, Q: Borrow<K> + Into<Arc<K>>> Entry<'a, K, V, Q> {
    pub fn or_insert(self, v: V) -> &'a mut V {
        if self.map.contains_key(self.key.borrow()) { return self.map.get_mut(self.key.borrow()).unwrap(); }
        let k: Arc<K> = self.key.into();
        self.map.insert(k.clone(), v);
        self.map.get_mut(&k).unwrap()
    }
    pub fn or_default(self) -> &'a mut V where V: Default { self.or_insert(V::default()) }
}

/// as a JSON object, in key order
impl<V: Clone + Into<serde_json::Value>> PMap<str, V> { pub fn json(&self) -> serde_json::Value { self.iter().map(|(k, v)| (k, v.clone())).collect() } }

/// The entries from some place on: the rest of a leaf, and above it the rest of every node on the way down.
pub struct Iter<'a, K: ?Sized, V> { above: Vec<std::slice::Iter<'a, (Arc<K>, Arc<Node<K, V>>)>>, leaf: std::slice::Iter<'a, (Arc<K>, V)> }
impl<'a, K: ?Sized, V> Iter<'a, K, V> {
    fn enter(&mut self, n: &'a Node<K, V>) { match n { Node::Leaf(l) => self.leaf = l.iter(), Node::Inner(l) => self.above.push(l.iter()) } }
    fn next_entry(&mut self) -> Option<(&'a Arc<K>, &'a V)> {
        loop {
            if let Some((k, v)) = self.leaf.next() { return Some((k, v)); }
            match self.above.last_mut()?.next() { Some((_, n)) => self.enter(n), None => { self.above.pop(); } }
        }
    }
}
impl<'a, K: ?Sized, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);
    fn next(&mut self) -> Option<Self::Item> { self.next_entry().map(|(k, v)| (&**k, v)) }
}
impl<'a, K: ?Sized + Ord, V> IntoIterator for &'a PMap<K, V> { type Item = (&'a K, &'a V); type IntoIter = Iter<'a, K, V>; fn into_iter(self) -> Iter<'a, K, V> { self.iter() } }
impl<K: ?Sized + Ord, V: Clone, Q: Into<Arc<K>>> Extend<(Q, V)> for PMap<K, V> { fn extend<I: IntoIterator<Item = (Q, V)>>(&mut self, l: I) { for (k, v) in l { self.insert(k, v); } } }
impl<K: ?Sized + Ord, V: Clone, Q: Into<Arc<K>>> FromIterator<(Q, V)> for PMap<K, V> { fn from_iter<I: IntoIterator<Item = (Q, V)>>(l: I) -> Self { let mut m = PMap::new(); m.extend(l); m } }
impl<K: ?Sized + Ord, V: PartialEq> PartialEq for PMap<K, V> { fn eq(&self, o: &Self) -> bool { self.len == o.len && self.iter().eq(o.iter()) } }
impl<K: ?Sized + Ord, V: Eq> Eq for PMap<K, V> {}
impl<K: ?Sized + Ord + std::fmt::Debug, V: std::fmt::Debug> std::fmt::Debug for PMap<K, V> { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.debug_map().entries(self.iter()).finish() } }
impl<Q: ?Sized + AsRef<str>, V> std::ops::Index<&Q> for PMap<str, V> { type Output = V; fn index(&self, k: &Q) -> &V { self.get(k.as_ref()).expect("no entry for this key") } }
impl<V> std::ops::Index<&(String, String)> for PMap<(String, String), V> { type Output = V; fn index(&self, k: &(String, String)) -> &V { self.get(k).expect("no entry for this key") } }

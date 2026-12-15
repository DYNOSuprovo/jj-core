//! Where a chain keeps the contents of its blocks. `Chain` itself holds only headers (parent, height, time, work); whoever needs the rest of a block (to serve
//! it, to give back the transactions of a branch that is left, to read its votes) asks `Chain::block`, and that asks the store behind this trait.
//!
//! `Memory` holds every block. `ChainFile` leaves them in the chain file and remembers where each line is; in memory stay the blocks that came last, and
//! every block whose line is not in the file. The places are not stored anywhere: a start reads the whole file anyway and finds them on the way.
//!
//! What is read back is checked: the bytes are the ones this node wrote or loaded (a short checksum per line, because the block hash covers only the
//! signatures of the transactions, not their other fields), the line parses, and the block has the hash it was asked for. A block that fails this
//! counts as missing: None, one warning in the log, `diskWarnings` in /status. The node goes on.
//!
//! Threads. An `ChainFile` is a handle that can be cloned; any thread may read. A line has a place only once it is written as a whole, so no reader sees a
//! half one. The file and the places change together in `replace`, behind one lock: readers finish the block they are at, the read handle is closed (on
//! Windows an open one can refuse the rename), the file is replaced, and the next reader opens the new one with the new places.
use crate::chain::{block_hash, block_hash_legacy};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

pub trait Blocks: Send {
    /// the contents of a block that has just been taken into the chain
    fn put(&mut self, hash: &str, block: &Value);
    /// None: not known here, or it cannot be read back
    fn get(&self, hash: &str) -> Option<Cow<'_, Value>>;
}

/// Every block in memory: a chain that has no file (tests, tools, a node without a data directory)
#[derive(Default)]
pub struct Memory(HashMap<String, Value>);
impl Blocks for Memory {
    fn put(&mut self, hash: &str, block: &Value) { self.0.insert(hash.to_string(), block.clone()); }
    fn get(&self, hash: &str) -> Option<Cow<'_, Value>> { self.0.get(hash).map(Cow::Borrowed) }
}

/// at most this much text of blocks that are also in the file stays in memory, and of blocks kept over a replaced file
pub const CACHE_BYTES: usize = 64 * 1024 * 1024;

type Key = [u8; 32];
fn key(hash: &str) -> Option<Key> { let mut k = [0; 32]; hex::decode_to_slice(hash, &mut k).ok().map(|_| k) }
/// where a block's line is in the file, without its line end, and a checksum of its bytes (against damage, not against an attacker)
#[derive(Clone, Copy)]
struct Place { offset: u64, len: u32, check: u32 }
impl Place { fn of(offset: u64, line: &[u8]) -> Place { Place { offset, len: line.len() as u32, check: check(line) } } }
/// Only for comparison within this run: a place lives in memory alone, is made anew at every start, and is never written to a file or sent. The standard
/// hasher may give other values in another Rust version, so a check value that outlives the process needs a fixed function (SHA-256) instead.
fn check(line: &[u8]) -> u32 { let mut h = DefaultHasher::new(); h.write(line); h.finish() as u32 }

/// The places in a new version of the chain file, noted while it is written (`replace`)
#[derive(Default)]
pub struct Places(Vec<(Key, Place)>);
impl Places {
    /// `line`: without its line end; `offset`: of its first byte
    pub fn add(&mut self, hash: &str, offset: u64, line: &str) { if let Some(k) = key(hash) { self.0.push((k, Place::of(offset, line.as_bytes()))); } }
}
/// How the file in force differs from the one before it
pub enum Changed {
    /// another content
    Whole(Places),
    /// the same without these parts (offset and length in the old file), in order
    Without(Vec<(u64, u64)>),
}

#[derive(Default)]
struct Index {
    places: HashMap<Key, Place>,
    /// blocks without a line in the file: never dropped before they have one
    held: HashMap<Key, Arc<str>>,
    /// the blocks that came last, as far as they are in the file
    cache: HashMap<Key, Arc<str>>, order: VecDeque<Key>, bytes: usize,
    /// while a line of the file is loaded: its place and text, for the block that may come out of it
    coming: Option<(u64, Arc<str>)>,
}
impl Index {
    fn in_memory(&self, k: &Key) -> Option<Arc<str>> { self.held.get(k).or_else(|| self.cache.get(k)).cloned() }
    fn cached(&mut self, k: Key, line: Arc<str>, most: usize) {
        self.bytes += line.len();
        if let Some(old) = self.cache.insert(k, line) { self.bytes -= old.len(); } else { self.order.push_back(k); }
        while self.order.len() > most || self.bytes > CACHE_BYTES { let Some(x) = self.order.pop_front() else { break }; if let Some(l) = self.cache.remove(&x) { self.bytes -= l.len(); } }
    }
}
#[derive(Default)]
struct Trouble { missing: HashSet<Key>, first: String, said: bool, say: Option<String> }
struct Shared { path: PathBuf, most: usize, /* None: not open */ file: RwLock<Option<File>>, index: RwLock<Index>, trouble: Mutex<Trouble> }
/// The blocks in the chain file
#[derive(Clone)]
pub struct ChainFile(Arc<Shared>);
impl ChainFile {
    /// `most`: how many of the last blocks stay in memory (within CACHE_BYTES). Nothing is read here: `loading` tells which block is where.
    pub fn new(path: &Path, most: usize) -> ChainFile { ChainFile(Arc::new(Shared { path: path.to_path_buf(), most, file: RwLock::new(None), index: Default::default(), trouble: Default::default() })) }
    fn name(&self) -> String { self.0.path.file_name().unwrap_or_default().to_string_lossy().to_string() }
    /// Runs `take`, which may put one block into the chain: the one in `line`, which is in the file at `offset`
    pub fn loading<T>(&self, offset: u64, line: &str, take: impl FnOnce() -> T) -> T {
        self.0.index.write().unwrap().coming = Some((offset, Arc::from(line)));
        let r = take();
        self.0.index.write().unwrap().coming = None;
        r
    }
    /// The line of this block is in the file now, as a whole, at `offset`
    pub fn written(&self, hash: &str, offset: u64, line: &str) {
        let Some(k) = key(hash) else { return };
        let mut i = self.0.index.write().unwrap();
        i.places.insert(k, Place::of(offset, line.as_bytes()));
        let text = i.held.remove(&k).unwrap_or_else(|| Arc::from(line));
        i.cached(k, text, self.0.most);
    }
    /// The block as its line in the file
    pub fn line(&self, hash: &str) -> Option<Arc<str>> { self.find(hash).map(|x| x.0) }
    fn find(&self, hash: &str) -> Option<(Arc<str>, Option<Value>)> {
        let k = key(hash)?;
        { let i = self.0.index.read().unwrap(); if let Some(l) = i.in_memory(&k) { return Some((l, None)); } if !i.places.contains_key(&k) { return None; } }
        match self.read(&k, hash) {
            Ok(x) => { let mut t = self.0.trouble.lock().unwrap(); if !t.missing.is_empty() { t.missing.remove(&k); } x }
            Err(why) => {
                let mut t = self.0.trouble.lock().unwrap();
                t.missing.insert(k);
                if !t.said {
                    (t.said, t.first) = (true, hash[..12].to_string());
                    t.say = Some(format!("WARNING: CANNOT READ BACK block {} from {}: {}. It counts as missing: this node does not serve it, and goes on. Check the disk; at the next start the node finds the damage and fetches the blocks from its peers (docs/UPGRADING.md)", &hash[..12], self.name(), why));
                }
                None
            }
        }
    }
    /// Ok(None): it has no place any more (the file was replaced meanwhile)
    #[allow(clippy::type_complexity)]
    fn read(&self, k: &Key, hash: &str) -> Result<Option<(Arc<str>, Option<Value>)>, String> {
        let (place, bytes) = loop {
            let f = self.0.file.read().unwrap();                                // held until the bytes are here: `replace` waits for it
            let Some(file) = f.as_ref() else {
                drop(f);
                let mut f = self.0.file.write().unwrap();
                if f.is_none() { *f = Some(File::open(&self.0.path).map_err(|e| e.to_string())?); }
                continue;
            };
            let place = { let i = self.0.index.read().unwrap(); if let Some(l) = i.in_memory(k) { return Ok(Some((l, None))); } match i.places.get(k) { Some(p) => *p, None => return Ok(None) } };
            let mut b = vec![0; place.len as usize];
            read_at(file, &mut b, place.offset).map_err(|e| e.to_string())?;
            break (place, b);
        };
        if check(&bytes) != place.check { return Err(format!("the {} bytes at {} are not the ones that were stored", place.len, place.offset)); }
        let line = String::from_utf8(bytes).map_err(|_| "not UTF-8")?;
        let b: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        // with the finality records field or without it; which one the height needs was decided when the block was taken
        if block_hash(&b) != hash && block_hash_legacy(&b) != hash { return Err("the block there has another hash".into()); }
        Ok(Some((Arc::from(line), Some(b))))
    }
    /// Runs `with`, which may replace the chain file, while nobody reads it and no read handle is open. If it did (Some), the places are those of the
    /// new file from then on; if it fails, everything is as before. Of the blocks that are only in the old file, those in `keep` stay in memory
    /// (the first ones first, at most CACHE_BYTES); the others are no longer known here.
    pub fn replace<T>(&self, keep: &[String], with: impl FnOnce() -> io::Result<(T, Option<Changed>)>) -> io::Result<T> {
        let (mut kept, mut room) = (Vec::new(), CACHE_BYTES);
        for h in keep { if let (Some(k), Some(l)) = (key(h), self.line(h)) { if l.len() > room { break; } room -= l.len(); kept.push((k, l)); } }
        let mut file = self.0.file.write().unwrap();
        *file = None;
        let (result, changed) = with()?;
        let Some(changed) = changed else { return Ok(result) };
        let mut guard = self.0.index.write().unwrap();
        let i = &mut *guard;
        match changed {
            Changed::Whole(new) => { i.places = new.0.into_iter().collect(); i.held.clear(); }
            Changed::Without(parts) => i.places.retain(|_, p| {
                let before = parts.partition_point(|(at, _)| *at <= p.offset);
                if before > 0 && p.offset < parts[before - 1].0 + parts[before - 1].1 { return false; }
                p.offset -= parts[..before].iter().map(|x| x.1).sum::<u64>();
                true
            }),
        }
        i.held.extend(kept.into_iter().filter(|(k, _)| !i.places.contains_key(k)));
        i.cache.retain(|k, _| i.places.contains_key(k));
        i.order.retain(|k| i.cache.contains_key(k));
        i.bytes = i.cache.values().map(|l| l.len()).sum();
        self.0.trouble.lock().unwrap().missing.retain(|k| i.places.contains_key(k));
        Ok(result)
    }
    /// the first time a block could not be read back: what to tell the operator, once
    pub fn warning(&self) -> Option<String> { self.0.trouble.lock().unwrap().say.take() }
    /// for /status, while there are such blocks
    pub fn status(&self) -> Option<String> { let t = self.0.trouble.lock().unwrap(); (!t.missing.is_empty()).then(|| format!("cannot read back {} blocks from {} (the first: {})", t.missing.len(), self.name(), t.first)) }
    /// blocks with a place in the file, blocks only in memory, blocks in the cache, and the bytes of the cache
    pub fn size(&self) -> (usize, usize, usize, usize) { let i = self.0.index.read().unwrap(); (i.places.len(), i.held.len(), i.cache.len(), i.bytes) }
}
impl Blocks for ChainFile {
    fn put(&mut self, hash: &str, block: &Value) {
        let Some(k) = key(hash) else { return };
        let mut i = self.0.index.write().unwrap();
        match i.coming.take() {
            Some((offset, line)) => { i.places.insert(k, Place::of(offset, line.as_bytes())); i.cached(k, line, self.0.most); }
            None => { if !i.places.contains_key(&k) { i.held.insert(k, Arc::from(block.to_string())); } }
        }
    }
    fn get(&self, hash: &str) -> Option<Cow<'_, Value>> {
        let (line, value) = self.find(hash)?;
        value.or_else(|| serde_json::from_str(&line).ok()).map(Cow::Owned)
    }
}

/// fills `b` from `offset` on; does not depend on, or disturb, another thread's reads of the same handle
fn read_at(f: &File, b: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    { std::os::unix::fs::FileExt::read_exact_at(f, b, offset) }
    #[cfg(windows)]
    {
        let mut done = 0;
        while done < b.len() { match std::os::windows::fs::FileExt::seek_read(f, &mut b[done..], offset + done as u64) { Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()), Ok(n) => done += n, Err(e) if e.kind() == io::ErrorKind::Interrupted => {} Err(e) => return Err(e) } }
        Ok(())
    }
}

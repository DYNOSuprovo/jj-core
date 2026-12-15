//! The files that only grow, one JSON line at a time (`Node::add`: the chain, the service records, the message envelopes). A write can fail half way,
//! usually on a full disk. Then the half line is taken back, as in the vote log (votelog.rs), so that the next line does not land behind it: that
//! would be damage in the middle of the file, and a damaged chain file stops the next start (chain_file.rs). If the half line cannot be taken
//! back, nothing more is written to that file until it can. The node itself goes on; the log says so once, and `/status` while it lasts.
//!
//! Records that could not be written are missing from their file. Blocks are not: a chain file with a hole cannot be used above it, and a node without
//! peers would lose everything after it. They wait (`Waiting`) and are written first, in the order they came, so the file is the one it would have been.
use std::collections::{BTreeMap, VecDeque};
use std::fs::{metadata, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

/// where the lines go; a file, or in tests something that fails
pub trait Target {
    fn len(&self) -> io::Result<u64>;
    /// may leave a part of `bytes` behind when it fails
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn cut(&mut self, len: u64) -> io::Result<()>;
}
pub struct InFile(pub PathBuf);
impl Target for InFile {
    fn len(&self) -> io::Result<u64> { match metadata(&self.0) { Ok(m) => Ok(m.len()), Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0), Err(e) => Err(e) } }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> { OpenOptions::new().create(true).append(true).open(&self.0)?.write_all(bytes) }
    fn cut(&mut self, len: u64) -> io::Result<()> { if self.len()? == len { return Ok(()); } OpenOptions::new().write(true).open(&self.0)?.set_len(len) }
}

/// a target that also keeps what was really appended, in order, and at which offsets (the node's statement about its chain file, verified.rs, and where its
/// blocks are, blocks.rs)
pub struct Noted<T> { pub to: T, pub stored: Vec<Vec<u8>>, pub at: Vec<u64> }
impl<T> Noted<T> { pub fn new(to: T) -> Noted<T> { Noted { to, stored: Vec::new(), at: Vec::new() } } }
impl<T: Target> Target for Noted<T> {
    fn len(&self) -> io::Result<u64> { self.to.len() }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> { let at = self.to.len()?; self.to.append(bytes)?; self.stored.push(bytes.to_vec()); self.at.push(at); Ok(()) }
    fn cut(&mut self, len: u64) -> io::Result<()> { self.to.cut(len) }
}

/// what a failed write means for what was to be written
#[derive(Clone, Copy, PartialEq)]
enum Kind { /// the line is missing from the file
    Lost, /// the line waits in memory
    Waits, /// a file that is replaced as a whole: the earlier version stays
    Whole }
/// one file that cannot be written at the moment
struct Trouble { error: String, count: u64, kind: Kind, /* the length to cut back to, while a half line is in the file */ half: Option<u64> }
enum Put { Stored, /* after this many lines that failed */ Again(u64), Failed(Option<String>) }
#[derive(Default)]
pub struct Appends(BTreeMap<String, Trouble>);
impl Appends {
    fn put(&mut self, name: &str, to: &mut dyn Target, line: &str, kind: Kind) -> Put {
        let before = match self.0.get(name).and_then(|t| t.half) {
            // a half line is still there: first that, and never a line behind it
            Some(len) => match to.cut(len) { Ok(()) => { self.0.get_mut(name).unwrap().half = None; Ok(len) } Err(_) => { self.0.get_mut(name).unwrap().count += 1; return Put::Failed(None) } },
            None => to.len(),
        };
        let (error, half) = match before {
            Err(e) => (e, None),                                              // nothing was written
            Ok(len) => match to.append(format!("{}\n", line).as_bytes()) {
                Ok(()) => return self.0.remove(name).map_or(Put::Stored, |t| Put::Again(if t.kind == Kind::Whole { 0 } else { t.count })),
                Err(e) => (e, to.cut(len).err().map(|_| len)),
            },
        };
        Put::Failed(self.trouble(name, &error, half, kind))
    }
    /// notes a failure; what to tell the operator, if it is new
    fn trouble(&mut self, name: &str, error: &io::Error, half: Option<u64>, kind: Kind) -> Option<String> {
        // a new version that could not be written cost no lines; a line that is lost now is another matter, and is said
        if kind != Kind::Whole && self.0.get(name).map_or(false, |t| t.kind == Kind::Whole) { self.0.remove(name); }
        let new = !self.0.contains_key(name);
        let t = self.0.entry(name.to_string()).or_insert(Trouble { error: String::new(), count: 0, kind, half: None });
        let stuck = half.is_some() && t.half.is_none();
        (t.error, t.half, t.kind, t.count) = (error.to_string(), half, kind, t.count + 1);
        if !new && !stuck { return None; }
        let file = match (kind, half) { (Kind::Whole, _) => "The earlier version of the file stays in force", (_, Some(_)) => "Half a line is in the file and cannot be taken back; nothing is written behind it", _ => "Nothing of the line was left in the file" };
        let then = match kind { Kind::Lost => "The node goes on, but what it gets from now on is not stored", Kind::Waits => "The node goes on; the blocks wait in memory and are written once the disk works again, but a stop before that loses them", Kind::Whole => "The node goes on" };
        Some(format!("WARNING: CANNOT WRITE {}: {}. {}. {}. Check the disk (full, or not writable)", name, t.error, file, then))
    }
    /// Appends one line to the file `name`. Returns what to tell the operator: when writing begins to fail, when a half line has to stay, and when
    /// it works again; not for every line in between.
    pub fn add(&mut self, name: &str, to: &mut dyn Target, line: &str) -> Option<String> {
        match self.put(name, to, line, Kind::Lost) {
            Put::Stored => None,
            Put::Again(0) => Some(format!("{} can be written again", name)),
            Put::Again(n) => Some(format!("{} can be written again. {} lines are missing from it", name, n)),
            Put::Failed(m) => m,
        }
    }
    /// a file that is replaced as a whole (`chain_file::replace`): the same warnings
    pub fn whole(&mut self, name: &str, result: &io::Result<()>) -> Option<String> {
        match result { Err(e) => self.trouble(name, e, None, Kind::Whole), Ok(()) => self.0.remove(name).map(|_| format!("{} can be written again", name)) }
    }
    /// the file was replaced by another version: what was known about the old one no longer holds
    pub fn replaced(&mut self, name: &str) { self.0.remove(name); }
    /// for /status, one line per file that cannot be written; file names only, /status is public
    pub fn warnings(&self) -> Vec<String> {
        self.0.iter().map(|(n, t)| match t.kind { Kind::Lost => format!("cannot write {}: {}; {} lines not stored", n, t.error, t.count), Kind::Waits => format!("cannot write {}: {}; {} blocks wait in memory", n, t.error, t.count), Kind::Whole => format!("cannot write {}: {}", n, t.error) }).collect()
    }
}

/// Lines on their way to a file, named by a key (for the chain file the block hash). Only the keys are kept: the blocks themselves stay in memory
/// until they have a line in the file (`blocks::ChainFile`), so there is no limit to forget something at.
#[derive(Default)]
pub struct Waiting(VecDeque<String>);
impl Waiting {
    pub fn push(&mut self, key: &str) { self.0.push_back(key.to_string()); }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
    /// Writes what waits, oldest first, at most `most` lines in one go, and stops at the first failure. `line_of`: the line of a key.
    pub fn flush(&mut self, files: &mut Appends, name: &str, to: &mut dyn Target, line_of: &dyn Fn(&str) -> Option<String>, most: usize) -> Option<String> {
        let mut say = None;
        for _ in 0..most {
            let Some(line) = self.0.front().map(|k| line_of(k)) else { break };
            match line.map_or(Put::Stored, |l| files.put(name, to, &l, Kind::Waits)) {
                Put::Stored => {}
                Put::Again(_) => say = Some(format!("{} can be written again: the {} blocks that waited are written now", name, self.0.len())),
                Put::Failed(m) => { if let Some(t) = files.0.get_mut(name) { t.count = self.0.len() as u64; } say = m.or(say); break; }
            }
            self.0.pop_front();
        }
        say
    }
}

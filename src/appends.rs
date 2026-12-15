//! The files that only grow, one JSON line at a time (`Node::add`: the chain, the service records, the message envelopes). A write can fail half way,
//! usually on a full disk. Then the half line is taken back, as in the vote log (votelog.rs), so that the next line does not land behind it: that
//! would be damage in the middle of the file, and a damaged chain file stops the next start (chain_file.rs). If the half line cannot be taken
//! back, nothing more is written to that file until it can. The node itself goes on; the log says so once, and `/status` while it lasts.
use std::collections::BTreeMap;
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

/// one file that cannot be written at the moment
struct Trouble { error: String, lost: u64, /* the length to cut back to, while a half line is in the file */ half: Option<u64> }
#[derive(Default)]
pub struct Appends(BTreeMap<String, Trouble>);
impl Appends {
    /// Appends one line to the file `name`. Returns what to tell the operator: when writing begins to fail, when a half line has to stay, and when
    /// it works again; not for every line in between.
    pub fn add(&mut self, name: &str, to: &mut dyn Target, line: &str) -> Option<String> {
        let before = match self.0.get(name).and_then(|t| t.half) {
            // a half line is still there: first that, and never a line behind it
            Some(len) => match to.cut(len) { Ok(()) => { self.0.get_mut(name).unwrap().half = None; Ok(len) } Err(_) => { self.0.get_mut(name).unwrap().lost += 1; return None } },
            None => to.len(),
        };
        let (error, half) = match before {
            Err(e) => (e, None),                                              // nothing was written
            Ok(len) => match to.append(format!("{}\n", line).as_bytes()) {
                Ok(()) => return self.0.remove(name).map(|t| format!("{} can be written again. {} lines are missing from it; blocks are fetched again from peers after the next start", name, t.lost)),
                Err(e) => (e, to.cut(len).err().map(|_| len)),
            },
        };
        let (new, error) = (!self.0.contains_key(name), error.to_string());
        let t = self.0.entry(name.to_string()).or_insert(Trouble { error: String::new(), lost: 0, half: None });
        let stuck = half.is_some() && t.half.is_none();
        (t.error, t.half, t.lost) = (error, half, t.lost + 1);
        if !new && !stuck { return None; }
        Some(format!("WARNING: CANNOT WRITE {}: {}. {}. The node goes on, but what it gets from now on is not stored. Check the disk (full, or not writable)", name, t.error,
            if half.is_some() { "Half a line is in the file and cannot be taken back; nothing is written behind it" } else { "Nothing of the line was left in the file" }))
    }
    /// the last line of this file was stored, and nothing is wrong with it
    pub fn fine(&self, name: &str) -> bool { !self.0.contains_key(name) }
    /// the file was replaced by another version: what was known about the old one no longer holds
    pub fn replaced(&mut self, name: &str) { self.0.remove(name); }
    /// for /status, one line per file that cannot be written; file names only, /status is public
    pub fn warnings(&self) -> Vec<String> { self.0.iter().map(|(n, t)| format!("cannot write {}: {}; {} lines not stored", n, t.error, t.lost)).collect() }
}

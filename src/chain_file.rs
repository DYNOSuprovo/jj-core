//! Files that must be whole after a crash: the chain file (replaced when another chain is adopted, checked at every start), the record files, the stored
//! CONFLICTING FINALITY halt, and through `replace` and `create` every small file whose loss would matter (docs/UPGRADING.md lists them).
//! A new version is written beside the old one, fsynced, and renamed over it, so the name always leads to one complete version.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

fn beside(path: &Path) -> PathBuf { let mut n = path.file_name().unwrap_or_default().to_os_string(); n.push(".new"); path.with_file_name(n) }
#[cfg(unix)]
fn sync_dir(path: &Path) -> io::Result<()> { File::open(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))?.sync_all() }
#[cfg(not(unix))]
fn sync_dir(_: &Path) -> io::Result<()> { Ok(()) }

/// The content of a file that only grows: its running hash, length and number of lines
#[derive(Clone, Default)]
pub struct Content { sha: Sha256, pub bytes: u64, pub lines: usize }
impl Content {
    /// whole lines, with their line ends
    pub fn add(&mut self, text: impl AsRef<[u8]>) { let t = text.as_ref(); self.sha.update(t); self.bytes += t.len() as u64; self.lines += t.iter().filter(|c| **c == b'\n').count(); }
    pub fn hash(&self) -> String { hex::encode(self.sha.clone().finalize()) }
}

/// The next version of a file, not in force until `commit`. Dropped without it: removed.
pub struct NewFile { out: Option<BufWriter<File>>, path: PathBuf, next: PathBuf, /** what `line` and `bytes` wrote so far */ pub content: Content }
impl NewFile {
    pub fn create(path: &Path) -> io::Result<NewFile> { NewFile::begin(path, false) }
    /// `private`: only the user who runs the program can read the file (keys, secrets). On Unix by its mode, from the first byte on; on Windows a file in the
    /// user's own folder is readable by that user and administrators only, and that is what it inherits.
    fn begin(path: &Path, private: bool) -> io::Result<NewFile> {
        let next = beside(path);
        let out = if private { private_file(&next)? } else { File::create(&next)? };
        Ok(NewFile { out: Some(BufWriter::new(out)), path: path.to_path_buf(), next, content: Content::default() })
    }
    pub fn line(&mut self, v: &Value) -> io::Result<()> { self.bytes(format!("{}\n", v).as_bytes()) }
    pub fn bytes(&mut self, b: &[u8]) -> io::Result<()> { self.out.as_mut().expect("not committed").write_all(b)?; self.content.add(b); Ok(()) }
    /// everything on disk; the old version is still the one in force
    pub fn finish(&mut self) -> io::Result<()> { let o = self.out.as_mut().expect("not committed"); o.flush()?; o.get_ref().sync_all() }
    /// puts the new version in force in one step
    pub fn commit(self) -> io::Result<()> { self.put_in_force()? }
    /// `commit` for callers that must know which version is in force now. Err: the old one. Ok: the new one, and whether the directory entry is on disk too
    /// (if not, a power loss can bring the old version back).
    pub fn put_in_force(mut self) -> io::Result<io::Result<()>> {
        self.finish()?;
        self.out = None;                                                      // closed before the rename (Windows)
        fs::rename(&self.next, &self.path)?;
        Ok(sync_dir(&self.path))
    }
}
/// Replaces a small file in one step: never half a file, and the old one if anything fails.
#[cfg(unix)]
fn private_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    // a file left over from before may be open to others, and `mode` counts only for a new one
    let _ = fs::remove_file(path);
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}
#[cfg(not(unix))]
fn private_file(path: &Path) -> io::Result<File> { File::create(path) }
/// `replace` for a file that holds a secret
pub fn replace_private(path: &Path, content: &[u8]) -> io::Result<()> { let mut f = NewFile::begin(path, true)?; f.bytes(content)?; f.commit() }
/// Removes such a file, and what a crash may have left of a version that was being written
pub fn remove_private(path: &Path) -> io::Result<()> { let _ = fs::remove_file(beside(path)); fs::remove_file(path) }
pub fn replace(path: &Path, content: &[u8]) -> io::Result<()> { let mut f = NewFile::create(path)?; f.bytes(content)?; f.commit() }
/// Makes a file that must not exist yet (keys, the keystore), whole or not at all. Never overwrites: `AlreadyExists`.
pub fn create(path: &Path, content: &[u8]) -> io::Result<()> {
    let taken = || io::Error::new(io::ErrorKind::AlreadyExists, format!("{} exists already", path.display()));
    if path.exists() { return Err(taken()); }
    let mut f = NewFile::begin(path, true)?;
    f.bytes(content)?;
    f.finish()?;
    // a second name fails if the first is taken meanwhile; a rename would overwrite, so only where there are no second names
    match fs::hard_link(&f.next, path) {
        Ok(()) => sync_dir(path),                                             // dropping `f` removes the other name
        Err(_) if path.exists() => Err(taken()),
        Err(_) => f.commit(),
    }
}
impl Drop for NewFile { fn drop(&mut self) { if self.out.take().is_some() { let _ = fs::remove_file(&self.next); } } }

// ---------------------------------------------------------------- the chain file at start

/// The lines of a file one after the other, so that a long file is never in memory as a whole
pub struct Lines { f: BufReader<File>, number: usize, offset: u64, line: Vec<u8> }
impl Lines {
    pub fn open(path: &Path) -> io::Result<Lines> { Ok(Lines { f: BufReader::with_capacity(1 << 18, File::open(path)?), number: 0, offset: 0, line: Vec::new() }) }
    /// The next line: its number from 0, the offset of its first byte, and its text without the line end. None: the file ends here.
    pub fn read(&mut self) -> io::Result<Option<(usize, u64, &str)>> {
        self.line.clear();
        let len = self.f.read_until(b'\n', &mut self.line)?;
        if len == 0 { return Ok(None); }
        let (n, at) = (self.number, self.offset);
        (self.number, self.offset) = (n + 1, at + len as u64);
        let text = std::str::from_utf8(&self.line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let text = text.strip_suffix('\n').map_or(text, |t| t.strip_suffix('\r').unwrap_or(t));
        Ok(Some((n, at, text)))
    }
}

/// How many blocks a chain file holds, by its line ends; nothing in it is read as a block
pub fn blocks_in(path: &Path) -> io::Result<u64> {
    let (mut f, mut part, mut n, mut last) = (File::open(path)?, vec![0u8; 1 << 18], 0u64, b'\n');
    loop { let k = f.read(&mut part)?; if k == 0 { return Ok(n + u64::from(last != b'\n')); } n += part[..k].iter().filter(|c| **c == b'\n').count() as u64; last = part[k - 1]; }
}
/// how many cut-off ends are kept beside the chain file (the oldest go first)
pub const TORN_KEPT: usize = 5;
/// What `check` found, and did, when the node may start
#[derive(Clone, Debug, PartialEq)]
pub enum Checked {
    Fine,
    /// the last block was whole, only its line end was missing: added
    Ended,
    /// the last line was not whole (the process or the machine stopped while it was written): cut off at `offset`, its bytes are in `kept`
    Cut { offset: u64, bytes: usize, kept: PathBuf },
}
/// Damage that the node must not pass over: where it is, and what is wrong. The file is as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Damage { pub path: PathBuf, pub line: usize, pub offset: u64, pub why: String }
impl std::fmt::Display for Damage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CHAIN FILE DAMAGED: {} at byte {} (line {}): {}. The blocks before it are whole; everything after it would be lost without a word. To go on: jjnet repair-chain --data \"{}\" (keeps the part before the damage, puts the damaged file aside under another name, deletes nothing; the missing blocks come back from peers), or restore a backup",
            self.path.display(), self.offset, self.line, self.why, self.path.parent().unwrap_or(Path::new(".")).display())
    }
}
/// (line number from 1, offset, what is wrong) of the first bad line, whether another line follows it, and whether the last line has its end
type Scan = (Option<(usize, u64, String)>, bool, bool);
fn scan(path: &Path) -> io::Result<Scan> {
    let mut f = BufReader::new(File::open(path)?);
    let (mut offset, mut n, mut line, mut bad, mut ended): (u64, usize, Vec<u8>, Option<(usize, u64, String)>, bool) = (0, 0, Vec::new(), None, true);
    loop {
        line.clear();
        let len = f.read_until(b'\n', &mut line)?;
        if len == 0 { return Ok((bad, false, ended)); }
        n += 1;
        ended = line.ends_with(b"\n");
        if line.iter().any(|c| !c.is_ascii_whitespace()) {
            if bad.is_some() { return Ok((bad, true, ended)); }
            let why = match std::str::from_utf8(&line) {
                Err(e) => Some(format!("a byte that is not UTF-8 at byte {}", offset + e.valid_up_to() as u64)),
                Ok(t) => match serde_json::from_str::<Value>(t) { Ok(Value::Object(_)) => None, Ok(_) => Some("a line that is not a block".into()), Err(e) => Some(format!("a line that is not whole JSON ({})", e)) },
            };
            if let Some(w) = why { bad = Some((n, offset, w)); }
        }
        offset += len as u64;
    }
}
/// a name beside `path` that is not taken: path.<what>, path.<what>-2, ...
fn free_name(path: &Path, what: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    (1..).map(|i| path.with_file_name(if i == 1 { format!("{}.{}", name, what) } else { format!("{}.{}-{}", name, what, i) })).find(|p| !p.exists()).unwrap()
}
/// What `set_aside` did: where the blocks are, which lines of the chain file they were (from 0) and which bytes
/// (offset, length), and the content of that file before and after
pub struct Moved { pub file: PathBuf, pub lines: Vec<usize>, pub cut: Vec<(u64, u64)>, pub before: Content, pub after: Content }
/// Moves the blocks in `out` (hashes) from the chain file into a file beside it, `<chain file>.<what>`, in the order they had. The new file is whole on
/// disk before the chain file is replaced in one step, so a crash in between leaves them in both and loses none. None: the file has none of them.
/// A half line at the end (a write that failed and could not be taken back, appends.rs) goes into neither: its block still waits to be written.
pub fn set_aside(path: &Path, out: &HashSet<String>, what: &str) -> io::Result<Option<Moved>> {
    if !path.exists() { return Ok(None); }
    let aside = free_name(path, what);
    let (mut keep, mut left, mut lines, mut cut, mut before, mut line) = (NewFile::create(path)?, NewFile::create(&aside)?, Vec::new(), Vec::new(), Content::default(), Vec::new());
    let mut f = BufReader::new(File::open(path)?);
    while { line.clear(); f.read_until(b'\n', &mut line)? > 0 } {
        let (n, at, block) = (before.lines, before.bytes, serde_json::from_slice::<Value>(&line).ok());
        before.add(&line);
        if !line.ends_with(b"\n") { if block.is_none() { break; } line.push(b'\n'); }
        if block.map_or(false, |b| b["hash"].as_str().map_or(false, |h| out.contains(h))) { left.bytes(&line)?; lines.push(n); cut.push((at, line.len() as u64)); } else { keep.bytes(&line)?; }
    }
    drop(f);                                                                  // closed before the rename (Windows)
    if lines.is_empty() { return Ok(None); }
    let after = keep.content.clone();
    left.commit()?;
    // a chain file that comes back after a power loss still has the blocks: no harm, so only the rename counts
    let _ = keep.put_in_force()?;
    Ok(Some(Moved { file: aside, lines, cut, before, after }))
}
/// Before the chain file is read: removes a new version that never came into force, then looks at every line. Damage in the LAST line is what a crash
/// leaves: it is cut off and its bytes are kept. Damage anywhere else is an error, and nothing is changed.
pub fn check(path: &Path) -> Result<Checked, Damage> {
    let io_error = |e: io::Error| Damage { path: path.to_path_buf(), line: 0, offset: 0, why: format!("it cannot be read or repaired ({})", e) };
    match fs::remove_file(beside(path)) { Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(io_error(e)), _ => {} }
    if !path.exists() { return Ok(Checked::Fine); }
    let (bad, more, ended) = scan(path).map_err(io_error)?;
    match bad {
        Some((line, offset, why)) if more => Err(Damage { path: path.to_path_buf(), line, offset, why }),
        Some((_, offset, _)) => cut_end(path, offset).map(|(bytes, kept)| Checked::Cut { offset, bytes, kept }).map_err(io_error),
        None if !ended => end_line(path).map(|_| Checked::Ended).map_err(io_error),
        None => Ok(Checked::Fine),
    }
}
/// cuts the file off at `offset`; the bytes behind it are first saved beside it. How many, and where.
fn cut_end(path: &Path, offset: u64) -> io::Result<(usize, PathBuf)> {
    let mut f = OpenOptions::new().read(true).write(true).open(path)?;
    let mut torn = Vec::new();
    f.seek(SeekFrom::Start(offset))?;
    f.read_to_end(&mut torn)?;
    let kept = free_name(path, &format!("torn-{}", offset));
    let mut k = File::create(&kept)?;
    k.write_all(&torn)?;
    k.sync_all()?;
    f.set_len(offset)?;                                                       // only now: the bytes are safe
    f.sync_all()?;
    forget_old_ends(path, &kept);
    Ok((torn.len(), kept))
}
fn end_line(path: &Path) -> io::Result<()> { let mut f = OpenOptions::new().append(true).open(path)?; f.write_all(b"\n")?; f.sync_all() }
/// A file of independent records, one JSON object per line (`hizmet.jsonl`, `zarflar.jsonl`), before it is read. A torn last line is cut off and kept, as
/// in the chain file. A damaged line elsewhere costs only itself: the whole lines go into a new version, the damaged file is kept under another name, so
/// this is said once. Returns the whole lines and what to tell the operator. No file: nothing.
pub fn records(path: &Path) -> (String, Vec<String>) {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let _ = fs::remove_file(beside(path));
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (String::new(), vec![]),
        Err(e) => return (String::new(), vec![format!("WARNING: cannot read {}: {}. The node goes on without what is in it", name, e)]),
    };
    let (mut text, mut say, mut bad, mut offset) = (String::new(), Vec::new(), Vec::<(usize, usize)>::new(), 0);
    let mut last = 0;                                                         // number of the last line that is not empty
    for (n, line) in bytes.split_inclusive(|c| *c == b'\n').enumerate() {
        if line.iter().any(|c| !c.is_ascii_whitespace()) {
            last = n + 1;
            match std::str::from_utf8(line).ok().filter(|t| matches!(serde_json::from_str::<Value>(t), Ok(Value::Object(_)))) {
                Some(t) => { text.push_str(t.trim_end_matches('\n')); text.push('\n'); }
                None => bad.push((n + 1, offset)),
            }
        }
        offset += line.len();
    }
    if bad.last().map_or(false, |(n, _)| *n == last) {
        let (_, at) = bad.pop().unwrap();
        say.push(match cut_end(path, at as u64) {
            Ok((n, kept)) => format!("WARNING: the last line of {} was not whole (a crash while it was written?): {} bytes cut off at byte {}, kept in {}", name, n, at, kept.display()),
            Err(e) => format!("WARNING: the last line of {} is not whole (byte {}) and could not be cut off: {}. The next record will be lost with it", name, at, e),
        });
    } else if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        if let Err(e) = end_line(path) { say.push(format!("WARNING: the last line of {} has no end, and it could not be added: {}", name, e)); }
    }
    if let Some((first, _)) = bad.first() {
        let aside = free_name(path, "damaged");
        let done = fs::hard_link(path, &aside).or_else(|_| fs::copy(path, &aside).and_then(|_| File::open(&aside)?.sync_all())).and_then(|_| replace(path, text.as_bytes()));
        // not under two names while it is still in use: what is appended would go into both
        if done.is_err() { let _ = fs::remove_file(&aside); }
        say.push(format!("WARNING: {}: {} damaged lines skipped, the first is line {}; the other records are used. {}", name, bad.len(), first, match done { Ok(()) => format!("The damaged file is kept as {}", aside.display()), Err(e) => format!("They are still in the file, because a new version could not be written: {}", e) }));
    }
    (text, say)
}
fn forget_old_ends(path: &Path, newest: &Path) {
    let start = format!("{}.torn-", path.file_name().unwrap_or_default().to_string_lossy());
    let mut l: Vec<(std::time::SystemTime, PathBuf)> = fs::read_dir(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&start) && e.path() != newest)
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    l.sort();
    for (_, p) in l.iter().take((l.len() + 1).saturating_sub(TORN_KEPT)) { let _ = fs::remove_file(p); }
}
/// `jjnet repair-chain`: the part before the first damage becomes the chain file, the damaged file stays beside it under another name. The chain
/// file's own name leads to a whole file at every moment. Returns what was done.
pub fn recover(path: &Path) -> Result<String, String> {
    let fail = |e: io::Error| format!("{}: {}", path.display(), e);
    let (bad, _, _) = scan(path).map_err(fail)?;
    let Some((line, offset, why)) = bad else { return Ok(format!("{} is not damaged, nothing was changed", path.display())) };
    let aside = free_name(path, "damaged");
    // a second name for the same file where the file system can do that, a copy otherwise
    if fs::hard_link(path, &aside).is_err() { fs::copy(path, &aside).and_then(|_| File::open(&aside)?.sync_all()).map_err(fail)?; }
    (|| {
        let mut new = NewFile::create(path)?;
        io::copy(&mut File::open(path)?.take(offset), new.out.as_mut().expect("just created"))?;
        new.commit()
    })().map_err(fail)?;
    Ok(format!("{}: {} at byte {}. Lines 1 to {} are kept; the damaged file is now {}. Start the node again: it fetches the missing blocks from its peers", path.display(), why, offset, line - 1, aside.display()))
}

/// Stored blocks the chain did not take while the file was read. Most are no reason to worry: a block stored twice, a side branch that is now older than
/// W, ignored or without the entry checkpoint, a side branch whose root is gone. What matters is a block ABOVE the tip after the last line: the chain should have gone on
/// there. That is damage which `check` cannot see (a changed digit, a missing line), other rules, or a wrong clock. Once the node has fetched the
/// blocks again they are further down in the file and the tip is above the old lines, so later starts say nothing.
#[derive(Default)]
pub struct Refused { aside: HashSet<String>, odd: Vec<(usize, &'static str, i64)> }
impl Refused {
    /// Line `line` (from 1) holds block `b`, refused with `why`. `parent`: the height of its parent, if the chain has it; `tip`: the height now.
    pub fn note(&mut self, line: usize, b: &Value, why: &'static str, parent: Option<i64>, tip: i64) {
        let settled = why == "settled" || why == "ignored-branch" || why == "checkpoint" || (why == "unknown-parent" && b["onceki"].as_str().map_or(false, |p| self.aside.contains(p)));
        if settled { if let Some(h) = b["hash"].as_str() { self.aside.insert(h.to_string()); } }
        // the parent says where a block belongs; its own height may be the damaged part
        if !settled && why != "exists" { self.odd.push((line, why, parent.map(|h| h + 1).or(crate::chain::height_of(b)).unwrap_or(tip + 1))); }
    }
    /// after the last line: one warning, or nothing
    pub fn warning(&self, tip: i64) -> Option<String> {
        let above: Vec<_> = self.odd.iter().filter(|(_, _, h)| *h > tip).collect();
        let (line, why, height) = above.first()?;
        let why = if *why == "unknown-parent" { "its parent is not in the file before it" } else { why };
        Some(format!("WARNING: CHAIN FILE: {} stored blocks are not used, the first at line {} (height {}): {}. The chain from the file ends at height {}; the node goes on from there and fetches the rest from peers. Causes: damage in the file, other rules than before, or a wrong clock", above.len(), line, height, why, tip))
    }
}

// ---------------------------------------------------------------- the stored halt (data directory, finality-halt.json)

/// A verified CONFLICTING FINALITY halt. It stays in force over restarts until the operator decides with --finality-checkpoint; after that the
/// file keeps the decision, so that the other branch does not halt the node again.
#[derive(Clone, Debug, PartialEq)]
pub struct Halt { pub reason: String, pub fork: i64, pub time: i64, pub resolved: Option<String> }
/// What the node does with a stored halt
#[derive(Clone, Debug, PartialEq)]
pub enum Stored {
    None,
    /// still halted, for this reason
    Halted(String),
    /// decided: only chains with this block are followed
    Resolved(String),
}
impl Halt {
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut f = NewFile::create(path)?;
        f.line(&json!({ "reason": self.reason, "fork": self.fork, "time": self.time, "resolved": self.resolved }))?;
        f.commit()
    }
    fn parse(text: &str) -> Option<Halt> {
        let v: Value = serde_json::from_str(text).ok()?;
        let resolved = match &v["resolved"] { Value::Null => None, x => Some(x.as_str()?.to_string()) };
        Some(Halt { reason: v["reason"].as_str()?.into(), fork: v["fork"].as_i64()?, time: v["time"].as_i64()?, resolved })
    }
    /// Ok(None): no halt stored. Err: there is a file that cannot be read; the node must stay halted.
    pub fn load(path: &Path) -> Result<Option<Halt>, String> {
        match fs::read_to_string(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{} cannot be read: {}", path.display(), e)),
            Ok(t) => Halt::parse(&t).map(Some).ok_or_else(|| format!("{} is broken", path.display())),
        }
    }
    /// The state of a stored halt on the loaded chain. `checkpoint`: --finality-checkpoint. `on_chain`: the height of a block on the chain of
    /// our tip (None: not there). A checkpoint decides only if it lies above the fork, because both branches contain every block below.
    pub fn state(&self, checkpoint: Option<&str>, on_chain: impl Fn(&str) -> Option<i64>) -> Stored {
        if let Some(c) = checkpoint {
            return match on_chain(c) {
                Some(h) if h > self.fork => Stored::Resolved(c.to_string()),
                Some(h) => Stored::Halted(format!("{} (the checkpoint at height {} does not decide: the branches fork at {}; name a block above it)", self.reason, h, self.fork)),
                None => Stored::Halted(format!("{} (the checkpoint block is not on this node's chain yet)", self.reason)),
            };
        }
        match &self.resolved { Some(c) => Stored::Resolved(c.clone()), None => Stored::Halted(self.reason.clone()) }
    }
}

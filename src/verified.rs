//! Which part of the chain file this node has verified before, so that a start need not compute the RandomX value of every stored block again.
//!
//! `verified-chain.json` beside the chain file says: the first `bytes` bytes of the chain file have the SHA-256 `sha256`, and I, this identity,
//! verified every block in them, except the lines in `refused`. The blocks of exactly those bytes go in without the RandomX value
//! (`Chain::add_known_block`); hash, form, parent, height, time, required work, transactions, payouts and finality records are checked as always.
//! Everything behind those bytes, and everything if the file does not fit, is verified in full.
//!
//! Why this is sound. Whether a proof of work holds depends on the block, on the blocks before it (they give the key) and on the rules in
//! `pow_rules`, and on nothing else (a later `finalityV2Height` changes what a block's hash covers, but then the hash check refuses the block). The running hash fixes the blocks, so a file that was swapped, edited, cut or restored from elsewhere does
//! not fit. Lines the chain did not take were not verified: `refused` names them, and they get the full check each time.
//!
//! What the identity adds. A hash alone anyone can compute: whoever hands over a chain file could hand over the matching statement. `mac` is keyed with
//! this node's identity, so a statement made by another node, or by someone who cannot read `kimlik.json`, does not count. It does NOT stop
//! somebody who can read and write the data directory: they have the key. They also have the node's votes, its rules file and its peers.
//!
//! Order: the chain file is synced first, then the statement replaced in one step. So it never speaks of bytes that a power loss can take away.
//! It is written after a start and then every MARK_EVERY blocks; what came later is verified in full at the next start. Never in a backup
//! (`supervisor::BACKUP_FILES`): a restored node checks its file once in full.
use crate::chain::{Chain, Config, RX_EPOCH, RX_LAG};
use crate::chain_file::{Content, Moved, NewFile};
use crate::services::Identity;
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::path::{Path, PathBuf};

pub const FILE: &str = "verified-chain.json";
/// a new statement after this many stored blocks
pub const MARK_EVERY: usize = 100;
/// with more refused lines than this in the chain file no statement is written
pub const REFUSED_MAX: usize = 20_000;
/// raised when the proof-of-work check itself is corrected: statements of older programs stop counting
const CHECK: i64 = 1;

/// the rules the proof of work of a stored block depends on, besides the blocks themselves
fn pow_rules(root: &str, c: &Config) -> String {
    json!([CHECK, root, c.timed_height, c.randomx_height, c.randomx_version == 2, c.randomx_epoch.unwrap_or(RX_EPOCH), c.randomx_lag.unwrap_or(RX_LAG)]).to_string()
}

pub struct Verified {
    chain: PathBuf, mark: PathBuf, key: [u8; 32], rules: String,
    /// the chain file as this run knows it
    now: Content,
    refused: Vec<usize>,
    /// the first lines of the file, verified by an earlier run; and the bytes the statement on disk speaks of
    known: usize, marked: u64,
    failed: bool,
    /// the file has lines this run did not verify (`moved`): no statement any more in this run
    lost: bool,
}
impl Verified {
    /// Reads the chain file once, after `chain_file::check` and before it is loaded. None: nothing to save here, the rules have no RandomX.
    /// `recheck`: the statement is not used (--recheck); a new one is written. Returns also a line for the log. Err: the file cannot be read.
    pub fn open(chain: &Path, identity: &Identity, root: &str, config: &Config, recheck: bool) -> std::io::Result<Option<(Verified, String)>> {
        if config.randomx_height.is_none() { return Ok(None); }
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&identity.seed()).expect("any key length");
        m.update(b"jj verified chain");
        let mut v = Verified { chain: chain.to_path_buf(), mark: chain.with_file_name(FILE), key: m.finalize().into_bytes().into(), rules: pow_rules(root, config), now: Content::default(), refused: vec![], known: 0, marked: 0, failed: false, lost: false };
        let (whole, found) = v.read(if recheck { Err("--recheck") } else { v.claim() })?;
        let said = match &found {
            Ok((c, _)) => format!("chain file: the first {} lines were verified by this node before; their proof of work is not computed again", c.lines),
            Err(why) if whole.bytes == 0 => format!("chain file: new ({})", why),
            Err(why) => format!("chain file: every block is verified in full ({}); this takes a while on a long chain", why),
        };
        if let Ok((c, refused)) = found { (v.known, v.marked, v.refused) = (c.lines, c.bytes, refused); }
        v.now = whole;
        Ok(Some((v, said)))
    }
    fn mac(&self, bytes: u64, sha256: &str, refused: &[usize]) -> String {
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("any key length");
        m.update(json!([self.rules, bytes, sha256, refused]).to_string().as_bytes());
        hex::encode(m.finalize().into_bytes())
    }
    /// what the statement on disk says, if it is by this node and for these rules: length, hash, refused lines
    fn claim(&self) -> Result<(u64, String, Vec<usize>), &'static str> {
        let s = std::fs::read_to_string(&self.mark).map_err(|_| "no statement of an earlier run")?;
        let v: Value = serde_json::from_str(&s).map_err(|_| "the statement of the earlier run is broken")?;
        let (bytes, sha, mac) = match (v["bytes"].as_u64(), v["sha256"].as_str(), v["mac"].as_str()) { (Some(b), Some(s), Some(m)) => (b, s, m), _ => return Err("the statement of the earlier run is broken") };
        let refused: Vec<usize> = v["refused"].as_array().map(|l| l.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect()).unwrap_or_default();
        if self.mac(bytes, sha, &refused) != mac { return Err("the statement is not by this node, or for other rules"); }
        Ok((bytes, sha.to_string(), refused))
    }
    /// The content of the whole chain file (none yet: empty), and of the part that the statement covers with its refused lines, or why it does not count
    #[allow(clippy::type_complexity)]
    fn read(&self, claim: Result<(u64, String, Vec<usize>), &'static str>) -> std::io::Result<(Content, Result<(Content, Vec<usize>), &'static str>)> {
        use std::io::Read;
        let upto = claim.as_ref().map_or(0, |c| c.0);
        let (mut whole, mut part, mut ended) = (Content::default(), (upto == 0).then(Content::default), true);
        let mut f = match std::fs::File::open(&self.chain) { Ok(f) => Some(f), Err(e) if e.kind() == std::io::ErrorKind::NotFound => None, Err(e) => return Err(e) };
        let mut piece = vec![0; 1 << 20];
        while let Some(f) = f.as_mut() {
            // a piece never goes over the end of the covered part
            let most = if part.is_none() { (upto - whole.bytes).min(piece.len() as u64) as usize } else { piece.len() };
            let n = match f.read(&mut piece[..most]) { Ok(0) => break, Ok(n) => n, Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue, Err(e) => return Err(e) };
            whole.add(&piece[..n]);
            if part.is_none() && whole.bytes == upto { ended = piece[n - 1] == b'\n'; part = Some(whole.clone()); }
        }
        let found = claim.and_then(|(_, sha, refused)| match part { Some(c) if ended && c.hash() == sha => Ok((c, refused)), _ => Err("the chain file is not the one this node verified") });
        Ok((whole, found))
    }
    /// Adds the block of line `n` (from 0) of the file. A block the chain does not take counts as not verified, now and at later starts.
    pub fn add(&mut self, z: &mut Chain, n: usize, b: &Value, now_: i64) -> Result<(), &'static str> {
        let known = n < self.known && self.refused.binary_search(&n).is_err();
        let r = if known { z.add_known_block(b, now_) } else { z.add_block(b, now_) };
        match (&r, self.refused.binary_search(&n)) {
            // refused although it was verified: for another reason (the entry checkpoint, an ignored branch); its proof of work stays verified
            (Err(_), Err(at)) if !known => { self.refused.insert(at, n); self.marked = 0; }
            (Ok(()), Ok(at)) => { self.refused.remove(at); self.marked = 0; }
            _ => {}
        }
        r
    }
    /// these lines are in the file now, with their line ends, in this order; each holds a block this node verified
    pub fn stored(&mut self, lines: &[Vec<u8>]) -> Option<String> {
        let before = self.now.lines;
        for l in lines { self.now.add(l); }
        if self.now.lines / MARK_EVERY > before / MARK_EVERY { self.write() } else { None }
    }
    /// Blocks of a branch that was given up were taken out of the file (`chain_file::set_aside`). What is left was verified as before, if the file was the
    /// one this node knows; if not, nothing is claimed until the next start has verified it.
    pub fn moved(&mut self, m: &Moved) -> Option<String> {
        let same = !self.lost && m.before.bytes == self.now.bytes && m.before.hash() == self.now.hash();
        self.now = m.after.clone();
        (self.known, self.marked) = (0, 0);
        if !same { self.lost = true; let _ = std::fs::remove_file(&self.mark); return Some(format!("the chain file was not the one this node wrote; {} is removed and the next start verifies the file in full", FILE)); }
        self.refused = self.refused.iter().filter(|n| m.lines.binary_search(n).is_err()).map(|n| n - m.lines.partition_point(|x| x < n)).collect();
        self.write()
    }
    /// the file was replaced by one in which this node verified every block (deep resync)
    pub fn replaced(&mut self, content: Content) -> Option<String> { self.now = content; self.lost = false; self.refused.clear(); (self.known, self.marked) = (0, 0); self.write() }
    /// Writes the statement for the file as it is now. Returns what to tell the operator, once: without it the next start only takes longer.
    pub fn write(&mut self) -> Option<String> {
        if self.lost || self.now.bytes == self.marked { return None; }
        let done = if self.refused.len() > REFUSED_MAX { Err("too many lines of the chain file are not usable".to_string()) } else { self.replace().map_err(|e| e.to_string()) };
        match done {
            Ok(()) => { self.marked = self.now.bytes; self.failed = false; None }
            Err(e) if !self.failed => { self.failed = true; Some(format!("{} is not written: {}. The next start verifies the chain file in full", FILE, e)) }
            Err(_) => None,
        }
    }
    fn replace(&self) -> std::io::Result<()> {
        let f = std::fs::OpenOptions::new().append(true).open(&self.chain)?;
        if f.metadata()?.len() != self.now.bytes { return Err(std::io::Error::other("the chain file has another length than this node wrote")); }
        f.sync_all()?;
        let sha = self.now.hash();
        let mut n = NewFile::create(&self.mark)?;
        n.line(&json!({ "bytes": self.now.bytes, "sha256": sha, "refused": self.refused, "mac": self.mac(self.now.bytes, &sha, &self.refused) }))?;
        n.commit()
    }
}

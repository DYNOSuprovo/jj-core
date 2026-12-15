//! Runs deep resyncs (resync.rs) for the node: when, from whom, and what happens with the result. One thread, lowest priority, so one attempt
//! at a time. It reads the node's chain through short requests to the main loop (`Event::Read`), which goes on mining, voting, syncing and
//! serving; only `Node::adopt` runs in the main loop itself.
//!   when  : a peer claims a final this node cannot verify (final_claims.rs), the ordinary sync from it ended at its floor (so a node that is
//!           only catching up does not start one), and no halt is in force; or --finality-checkpoint names a block
//!           that is not stored, also while halted; or the entry checkpoint (pin.rs) is not reached and the ordinary sync ended at its floor
//!   whom  : only over Noise, from an identity that does not change during the attempt; the operator's --peers first, then peers this node
//!           chose, then peers that announced themselves (`PeerSet::by_trust`)
use super::peer_http::peer_json_noise;
use super::*;
use crate::blocks::{Blocks, Places};
use crate::chain_file::NewFile;
use crate::finality::Checkpoint;
use std::path::Path;
use crate::resync::{attempt, Fail, Goal, Limits, Own, Pauses, Source, Verified};

const EVERY: Duration = Duration::from_secs(5);
/// a peer that did not answer, or has no such checkpoint, is asked again after this long (no attempt was made)
const SKIP_MS: i64 = 30_000;
/// per read of our own chain, so that the main loop is never held for long
const HASHES_PER_READ: usize = 5_000;
const BLOCKS_PER_READ: usize = 200;
const BYTES_PER_READ: usize = 4 * 1024 * 1024;

/// what the node wants resynced now
pub(super) struct Want { pub halted: bool, pub checkpoint: Option<String>, /** the checkpoint is the entry checkpoint (pin.rs) */ pub entry: bool, pub claimed: Vec<String>, pub clock: i64, pub config: Config }
/// an attempt that brought a verified branch, for `Node::adopt`
pub(super) struct Found { pub verified: Verified, pub goal: Goal, pub file: Option<NewChain>, pub peer: String }
/// the chain file for the new chain, not in force yet, and where its blocks are
pub(super) struct NewChain { file: NewFile, places: Places }
impl NewChain {
    pub(super) fn create(path: &Path) -> std::io::Result<NewChain> { Ok(NewChain { file: NewFile::create(path)?, places: Places::default() }) }
    pub(super) fn add(&mut self, b: &Value) -> std::io::Result<()> {
        let (line, at) = (format!("{}\n", b), self.file.content.bytes);
        self.file.bytes(line.as_bytes())?;
        self.places.add(b["hash"].as_str().unwrap_or(""), at, line.trim_end_matches('\n'));
        Ok(())
    }
}

fn read<T: Send + 'static>(main_: &mpsc::Sender<Event>, f: impl FnOnce(&Chain) -> T + Send + 'static) -> Option<T> {
    let (g, a) = mpsc::channel();
    main_.send(Event::Read(Box::new(move |z| { let _ = g.send(f(z)); }))).ok()?;
    a.recv().ok()
}
/// our stored chain, as `resync::attempt` reads it
struct NodeOwn { main_: mpsc::Sender<Event>, path: Option<(String, Vec<String>)>, /** the blocks are read from here, not through the main loop */ store: Option<ChainFile> }
impl NodeOwn {
    /// the hashes of the chain of `upto`, from height 1 on (read once per attempt: the fork point does not change)
    fn path(&mut self, upto: &str) -> Option<&Vec<String>> {
        if self.path.as_ref().map_or(true, |(h, _)| h != upto) {
            let (mut l, mut next): (Vec<String>, String) = (Vec::new(), upto.to_string());
            loop {
                let from = next.clone();
                let part = read(&self.main_, move |z| {
                    let (mut l, mut x) = (Vec::new(), from);
                    while l.len() < HASHES_PER_READ { match z.blocks.get(&x) { Some(b) => { l.push(x); x = b.prev.clone(); } None => break } }
                    (l, x)
                })?;
                next = part.1;
                let end = part.0.len() < HASHES_PER_READ;
                l.extend(part.0);
                if end { break; }
            }
            l.reverse();
            self.path = Some((upto.to_string(), l));
        }
        self.path.as_ref().map(|x| &x.1)
    }
}
impl Own for NodeOwn {
    fn known(&mut self, hash: &str) -> Option<(i64, bool)> { let h = hash.to_string(); read(&self.main_, move |z| z.height_.get(&h).map(|y| (*y, z.is_ignored(&h))))? }
    fn chain(&mut self, upto: &str, from: i64) -> Option<Vec<Value>> {
        let l: Vec<String> = self.path(upto)?.iter().skip((from - 1).max(0) as usize).take(BLOCKS_PER_READ).cloned().collect();
        fn take<'a>(l: &[String], get: impl Fn(&str) -> Option<std::borrow::Cow<'a, Value>>) -> Option<Vec<Value>> {
            let (mut out, mut bytes) = (Vec::new(), 0);
            for h in l { let b = get(h)?; bytes += b.to_string().len(); out.push(b.into_owned()); if bytes > BYTES_PER_READ { break; } }
            Some(out)
        }
        match &self.store { Some(s) => take(&l, |h| s.get(h)), None => read(&self.main_, move |z| take(&l, |h| z.block(h)))? }
    }
    // a fork below the entry checkpoint (pin.rs) would be refused by `Chain::attach`, so it is not looked at either
    fn settled(&mut self) -> Option<Checkpoint> { read(&self.main_, |z| [z.settled(), z.pinned()].into_iter().flatten().max_by_key(|c| c.height))? }
    fn settled_fork(&mut self, hash: &str) -> Option<Checkpoint> { let h = hash.to_string(); read(&self.main_, move |z| z.pinned().filter(|p| z.height_.get(&h).map_or(false, |y| *y < p.height)).or_else(|| z.settled_fork(&h)))? }
    fn final_age(&mut self, peer_tip: i64) -> Option<(i64, i64)> { read(&self.main_, move |z| z.own_final_age(peer_tip))? }
}
/// a peer over Noise; every answer must come from the same identity
struct NoisePeer { url: String, id: String }
impl NoisePeer { fn get(&self, path_: &str, ms: u64) -> Option<Value> { peer_json_noise(&format!("{}{}", self.url, path_), ms).filter(|(_, id)| *id == self.id).map(|x| x.0) } }
impl Source for NoisePeer {
    fn tip(&mut self) -> Option<(String, Option<Checkpoint>)> { let t = self.get("/tip", 5000)?; Some((t["tepe"].as_str().filter(|h| lower_hex(h, 64))?.to_string(), crate::final_claims::parse(&t))) }
    fn blocks(&mut self, hash: &str) -> Option<Vec<Value>> { match self.get(&format!("/blocks/{}", hash), 20_000)? { Value::Array(l) => Some(l), _ => None } }
}

pub(super) fn start(main_: mpsc::Sender<Event>, set: Arc<Mutex<PeerSet>>, busy: Arc<AtomicBool>, chain_file: Option<PathBuf>, store: Option<ChainFile>) {
    std::thread::spawn(move || {
        gentle::lowest_priority();
        let (mut pauses, mut skip): (Pauses, HashMap<String, i64>) = (Pauses::default(), HashMap::new());
        loop {
            std::thread::sleep(EVERY);
            let (g, a) = mpsc::channel();
            if main_.send(Event::ResyncWant(g)).is_err() { return; }
            let Ok(w) = a.recv() else { return };
            let (goal, urls) = match w.checkpoint {
                Some(c) => (Goal::Checkpoint(c), set.lock().unwrap().all()),
                None if w.halted || w.claimed.is_empty() || busy.load(Ordering::SeqCst) => continue,
                None => (Goal::Claim, w.claimed),
            };
            let order = set.lock().unwrap().by_trust(&urls);
            skip.retain(|_, t| *t > local_time());
            for url in order {
                if skip.contains_key(&url) { continue; }
                let wait = |skip: &mut HashMap<String, i64>| { skip.insert(url.clone(), local_time() + SKIP_MS); };
                let Some((_, id)) = peer_json_noise(&format!("{}/tip", url), 5000) else { wait(&mut skip); continue };
                if !pauses.may_ask(&id, local_time()) { continue; }
                let mut peer = NoisePeer { url: url.clone(), id: id.clone() };
                if let Goal::Checkpoint(c) = &goal { if peer.get(&format!("/block/{}", c), 5000).is_none() { wait(&mut skip); continue; } }
                let mut file = match chain_file.as_ref().map(|f| NewChain::create(f)).transpose() { Ok(f) => f, Err(e) => { let _ = main_.send(Event::ResyncNote(format!("not possible: the new chain file cannot be created: {}", e))); break; } };
                let _ = main_.send(Event::ResyncNote(format!("started from {} (identity {}){}", url, id, if goal == Goal::Claim { "" } else if !w.entry { ", ordered by --finality-checkpoint" } else { ", for the entry checkpoint" })));
                let limits = if goal == Goal::Claim { Limits::default() } else { Limits::operator() };
                let clock = w.clock;
                let mut own = NodeOwn { main_: main_.clone(), path: None, store: store.clone() };
                let r = attempt(&w.config, &mut peer, &mut own, &goal, &limits, &|| local_time() + clock, &AtomicBool::new(false), &mut |b| file.as_mut().map_or(true, |f| f.add(b).is_ok()))
                    .and_then(|v| match file.as_mut().map(|f| f.file.finish()) { Some(Err(e)) => Err(Fail::Later(format!("the new chain file cannot be written: {}", e))), _ => Ok(v) });
                let note = match r {
                    Ok(verified) => {
                        pauses.worked(&id);
                        let (g, a) = mpsc::channel();
                        if main_.send(Event::Resynced(Box::new(Found { verified, goal: goal.clone(), file, peer: url.clone() }), g)).is_err() { return; }
                        // not adopted: not asked for the same thing again at once
                        match a.recv() { Ok(Ok(())) => {} Ok(Err(_)) => pauses.failed(&id, local_time()), Err(_) => return }
                        break;
                    }
                    Err(Fail::Lie(why)) => { pauses.lied(&id); let _ = main_.send(Event::RefusePeer(url.clone(), format!("a deep resync found that {}", why))); format!("failed, {} is dropped: {}", url, why) }
                    Err(Fail::Later(why)) => { pauses.failed(&id, local_time()); format!("ended without a result from {}: {}", url, why) }
                    Err(Fail::TooOld(why)) => { pauses.failed(&id, local_time()); format!("refused, the chain of {} is not followed: {}. If that is the right chain, restart with --finality-checkpoint <a block hash on it, above the fork>", url, why) }
                };
                let _ = main_.send(Event::ResyncNote(note));
                break;                                                        // then ask again what is wanted
            }
        }
    });
}

impl Node {
    pub(super) fn resync_want(&self) -> Want {
        let stored = |h: &String| self.z.blocks.contains_key(h);
        let claimed = self.final_claims.unverified(local_time()).into_iter().filter(|(p, c)| !stored(&c.hash) && self.sync_floor.contains_key(p)).map(|x| x.0).collect();
        // the entry checkpoint is not reached, and the ordinary sync found its chain forking too deep below ours: loaded as one the operator named
        let pin = self.z.pin.as_ref().filter(|_| self.z.awaits_pin() && !self.sync_floor.is_empty()).map(|p| p.hash.clone());
        Want { halted: self.halted.is_some(), entry: pin.is_some(), checkpoint: pin.or_else(|| self.z.checkpoint.clone().filter(|c| !stored(c))).filter(|_| self.z.config.finality_v2_height.is_some()), claimed, clock: self.now_() - local_time(), config: self.z.config.clone() }
    }
    pub(super) fn resync_note(&mut self, text: &str) { self.write_(&format!("DEEP RESYNC: {}", text)); self.resync_last = Some(json!({ "time": local_time(), "text": text })); }
    /// Blocks that are not in the file of the new chain but may still be asked for, the likeliest first: the branch that is left (its tip was `old_tip`), for
    /// evidence and for the way back, and every other block whose state is kept
    fn only_in_the_old_file(&self, old_tip: &str, fork: i64) -> Vec<String> {
        let low = self.z.states.keys().filter_map(|h| self.z.height_.get(h)).min().copied().unwrap_or(0).min(fork);
        let chain = |from: &str, low: i64| { let (mut l, mut x) = (Vec::new(), from.to_string()); while let Some(b) = self.z.blocks.get(&x).filter(|b| b.height_field > low) { l.push(x); x = b.prev.clone(); } l };
        let new: HashSet<String> = chain(&self.z.tip, low).into_iter().collect();
        let mut l = chain(old_tip, fork);
        let mut others: Vec<(i64, String)> = self.z.states.keys().filter(|h| !new.contains(*h) && !l.contains(h)).filter_map(|h| Some((self.z.blocks.get(h)?.height_field, h.clone()))).collect();
        others.sort_by(|a, b| b.cmp(a));
        l.extend(others.into_iter().map(|x| x.1));
        l
    }
    /// Takes a verified branch. The existing rules decide what it means: follow it (then the chain file is replaced in one step), ignore it, halt,
    /// or stay. Ok: adopted.
    pub(super) fn adopt(&mut self, f: Found) -> Result<(), ()> {
        let Found { verified: v, goal, file, peer } = f;
        if self.halted.is_some() && goal == Goal::Claim { self.resync_note("dropped: this node halted meanwhile"); return Err(()); }
        let (count, tip, old_tip) = (v.branch.blocks.len(), v.tip.clone(), self.z.tip.clone());
        if let Err(e) = self.z.attach(v.branch) { self.resync_note(&format!("the verified chain of {} is refused: {}", peer, if e == "checkpoint" { "it does not contain this node's entry checkpoint (join.json)" } else { e })); return Err(()); }
        let adopted = self.z.tip == tip.hash;
        self.totals.borrow_mut().follow(&self.z, None);                         // while the branch that is left can still be read
        // before the chain file is replaced: the blocks of a branch given up for the entry checkpoint are kept
        if let Some(l) = self.z.take_left() { self.branch_left(l); }
        if adopted {
            let content = file.as_ref().map(|f| f.file.content.clone());
            let replaced = file.map(|NewChain { file, places }| match &self.store {
                Some(s) => s.replace(&self.only_in_the_old_file(&old_tip, v.fork), || Ok((file.put_in_force()?, Some(Changed::Whole(places))))),
                None => file.put_in_force(),
            });
            match replaced {
                Some(Err(e)) => self.write_(&format!("WARNING: the chain file could not be replaced: {}. This run follows the new chain, a restart starts from the old one and resyncs again", e)),
                Some(Ok(synced)) => {
                    if let Err(e) = synced { self.write_(&format!("WARNING: the new chain file is in force, but the directory could not be written: {}. A power loss now can bring the old file back", e)); }
                    self.appends.borrow_mut().replaced("zincir.jsonl");
                    // what waited for the old file: blocks of the new chain are in the new one, the others belong to what is left
                    self.unsaved = Default::default();
                    if let Some(m) = self.verified.as_mut().and_then(|v| v.replaced(content.unwrap_or_default())) { self.write_(&m); }
                }
                None => {}
            }
            self.resync_note(&format!("{} blocks above height {} taken from {}; the tip is now {} {}", count, v.fork, peer, tip.height, &tip.hash[..10]));
        }
        if self.stored_halt.is_some() { self.check_stored_halt(); }
        self.report_ignored();
        self.v2_sign();                                                        // halts if the finals conflict
        if self.z.is_ignored(&tip.hash) { self.refuse_peer(&peer, "served blocks of an ignored branch"); }
        if !adopted { self.resync_note(&format!("the chain of {} ({} blocks above height {}) is verified but not followed{}", peer, count, v.fork, if self.halted.is_some() { ": finals conflict" } else { "" })); return Err(()); }
        Ok(())
    }
}

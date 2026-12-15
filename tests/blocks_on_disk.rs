// The contents of blocks in the chain file (src/blocks.rs): the same chain as with every block in memory, and what happens when the disk is damaged, full, or
// the file is replaced while other threads read. `Disk` below does what Node::store_blocks and the start of node::run do.
// Run: cargo test --release --test blocks_on_disk
use jj_core::appends::{Appends, InFile, Noted, Target, Waiting};
use jj_core::blocks::{Blocks, ChainFile, Changed, Places};
use jj_core::chain::{find_work, payouts_sorted, tx_fee, Chain, Config};
use jj_core::chain_file::{check, recover, set_aside, Lines, NewFile, Refused};
use jj_core::services::Identity;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-blocks-{}-{}", std::process::id(), name)); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); Dir(d) }
    fn chain(&self) -> PathBuf { self.0.join("zincir.jsonl") }
    fn text(&self) -> String { std::fs::read_to_string(self.chain()).unwrap() }
}
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// a chain file on a disk with `room` bytes left
struct Full<'a>(InFile, &'a mut usize);
impl Target for Full<'_> {
    fn len(&self) -> std::io::Result<u64> { self.0.len() }
    fn append(&mut self, b: &[u8]) -> std::io::Result<()> { let n = b.len().min(*self.1); *self.1 -= n; self.0.append(&b[..n])?; if n < b.len() { Err(std::io::Error::other("full")) } else { Ok(()) } }
    fn cut(&mut self, len: u64) -> std::io::Result<()> { self.0.cut(len) }
}
struct Disk { z: Chain, store: ChainFile, files: Appends, waiting: Waiting, room: usize, file: PathBuf }
impl Disk {
    /// a start on this file; `most`: blocks in the cache
    fn start(file: &Path, most: usize) -> (Disk, Option<String>) {
        check(file).unwrap();
        let (mut z, store, mut refused) = (empty(), ChainFile::new(file, most), Refused::default());
        z.contents = Box::new(store.clone());
        if file.exists() {
            let mut lines = Lines::open(file).unwrap();
            while let Some((n, at, l)) = lines.read().unwrap() {
                let Ok(b) = serde_json::from_str::<Value>(l) else { continue };
                if let Err(why) = store.loading(at, l, || z.add_block(&b, i64::MAX)) { refused.note(n + 1, &b, why, b["onceki"].as_str().and_then(|p| z.height_.get(p).copied()), height(&z)); }
            }
        }
        let said = refused.warning(height(&z));
        (Disk { z, store, files: Appends::default(), waiting: Waiting::default(), room: usize::MAX, file: file.to_path_buf() }, said)
    }
    fn add(&mut self, b: &Value) -> Result<(), &'static str> { let r = self.z.add_block(b, i64::MAX); if r.is_ok() { self.waiting.push(id(b)); self.flush(); } r }
    fn flush(&mut self) {
        let (asked, mut to) = (std::cell::RefCell::new(vec![]), Noted::new(Full(InFile(self.file.clone()), &mut self.room)));
        self.waiting.flush(&mut self.files, "chain", &mut to, &|h| { asked.borrow_mut().push(h.to_string()); self.store.line(h).map(|l| l.to_string()) }, 500);
        for (h, (l, at)) in asked.borrow().iter().zip(to.stored.iter().zip(&to.at)) { self.store.written(h, *at, std::str::from_utf8(l).unwrap().trim_end()); }
    }
}
fn empty() -> Chain { Chain::new_(Config::from_rules(&json!({}), 1)) }
fn id(b: &Value) -> &str { b["hash"].as_str().unwrap() }
fn height(z: &Chain) -> i64 { z.height_[&z.tip] }
fn next(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let (height, fees) = (z.height_[parent] + 1, txs.iter().map(tx_fee).sum());
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": 1, "txler": txs, "odeme": payouts, "nonce": 0 });
    find_work(&mut b, None, 1, 0, u64::MAX).unwrap();
    b
}
fn pay(z: &Chain, at: &str, from: &Identity, to: &str, amount: i64) -> Value {
    let mut t = json!({ "tur": "para", "gon": from.address, "al": to, "miktar": amount, "ucret": 100_000, "sira": z.states[at].seq.get(&from.address).copied().unwrap_or(0) });
    t["imza"] = from.sign_(t.to_string().as_bytes()).into();
    t
}
/// changes one character of the file in place, as a failing disk does
fn damage(file: &Path, from: &str, to: &str) {
    use std::io::{Seek, SeekFrom, Write};
    assert_eq!(from.len(), to.len());
    let at = std::fs::read_to_string(file).unwrap().find(from).unwrap();
    let mut f = std::fs::OpenOptions::new().write(true).open(file).unwrap();
    f.seek(SeekFrom::Start(at as u64)).unwrap(); f.write_all(to.as_bytes()).unwrap();
}
/// `n` blocks, each but the first with one payment whose amount is 7000000 + its height
fn line_of_blocks(n: i64) -> (Identity, Vec<Value>) {
    let (me, mut z, mut l) = (Identity::new_(), empty(), vec![]);
    for h in 1..=n {
        let txs = if h > 1 { vec![pay(&z, &z.tip, &me, &"b".repeat(88), 7_000_000 + h)] } else { vec![] };
        let b = next(&z, &z.tip, &me.address, txs);
        z.add_block(&b, i64::MAX).unwrap();
        l.push(b);
    }
    (me, l)
}

/// Random forks up to 12 blocks deep with payments, a cache of 3 blocks, a disk that fails now and then, and restarts: after every block both ways of
/// keeping the contents have the same tip, the same queue (also what a reorg brings back) and the same blocks.
#[test]
fn both_ways_of_keeping_blocks_give_the_same_chain() {
    let mut seed = 7u64;
    let mut below = |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
    let (mut deep, mut came_back) = (0, 0);
    for round in 0..4 {
        let d = Dir::new(&format!("same-{round}"));
        let (miners, mut m) = ([Identity::new_(), Identity::new_()], empty());
        let (mut f, _) = Disk::start(&d.chain(), 3);
        let mut tips = vec![m.root.clone()];
        let mut rival: Option<String> = None;                                  // the tip of a branch that grows until it wins
        for step in 0..240 {
            if rival.is_none() && below(12) == 0 { let back = 1 + below(11) as usize; rival = m.path_(&m.tip).get(back).cloned(); }
            let racing = rival.is_some() && below(5) > 0;
            let parent = if racing { rival.clone().unwrap() } else if below(6) == 0 { let t = tips[below(tips.len() as u64) as usize].clone(); t } else { m.tip.clone() };
            let who = &miners[below(2) as usize];
            let rich = m.states[&parent].balance.get(&who.address).copied().unwrap_or(0) > 10_000_000;
            let amount = 1_000 + below(1_000_000) as i64;
            let txs = if rich { vec![pay(&m, &parent, who, &miners[0].address, amount)] } else { vec![] };
            let b = next(&m, &parent, &who.address, txs);
            if m.blocks.contains_key(id(&b)) { continue; }
            let before = m.tip.clone();
            let queued = m.pending.len();
            f.room = if below(6) == 0 { below(900) as usize } else { usize::MAX };
            assert_eq!((m.add_block(&b, i64::MAX), f.add(&b)), (Ok(()), Ok(())));
            let left = m.path_(&before).iter().filter(|h| !m.is_ancestor(h, &m.tip)).count();
            if left > 3 { deep += 1; if m.pending.len() > queued { came_back += 1; } }
            tips.push(id(&b).to_string());
            if racing { rival = (m.tip != id(&b)).then(|| id(&b).to_string()); }
            if tips.len() > 12 { tips.remove(0); }
            assert_eq!((&m.tip, &m.pending), (&f.z.tip, &f.z.pending), "round {round}, step {step}");
            if step % 40 == 39 {
                for h in m.blocks.keys() { assert_eq!(m.block(h).as_deref(), f.z.block(h).as_deref()); }
                f.room = usize::MAX; f.flush();
                let (again, said) = Disk::start(&d.chain(), 3);
                assert_eq!((said, &again.z.tip, again.z.blocks.len(), again.z.finalized_height), (None, &m.tip, m.blocks.len(), m.finalized_height));
                let pending = std::mem::take(&mut f.z.pending);
                f = again; f.z.pending = pending;
                let (places, held, cached, _) = f.store.size();
                assert_eq!((places, held, cached), (m.blocks.len(), 0, 3));
            }
        }
        assert_eq!(f.store.status(), None);
    }
    assert!(deep > 5 && came_back > 2, "the test met {deep} reorgs deeper than the cache, {came_back} with payments that came back");
}

/// The block hash covers the signatures of the transactions, not their amounts: a changed digit there is found too. One warning, the node goes on.
#[test]
fn a_block_that_cannot_be_read_back_counts_as_missing() {
    let (_, l) = line_of_blocks(12);
    for (name, from, to) in [("amount", "7000005", "7000006"), ("hash", id(&l[4]), &*"0".repeat(64)), ("form", "\"yukseklik\":5", "\"yukseklik\";5"), ("utf8", "\"yukseklik\":5", "\"y\u{fffd}klik\" :5")] {
        let d = Dir::new(&format!("damage-{name}"));
        let (mut f, _) = Disk::start(&d.chain(), 2);
        for b in &l { f.add(b).unwrap(); }
        assert!(f.z.block(id(&l[4])).is_some() && f.store.status().is_none() && f.store.warning().is_none());
        let good = std::fs::read(d.chain()).unwrap();
        damage(&d.chain(), from, to);
        for _ in 0..3 { assert!(f.z.block(id(&l[4])).is_none() && f.store.line(id(&l[4])).is_none(), "{name}"); }
        assert!(f.z.blocks.contains_key(id(&l[4])) && l.iter().enumerate().all(|(i, b)| i == 4 || f.z.block(id(b)).as_deref() == Some(b)), "only that one");
        let said = f.store.warning().expect("one warning");
        assert!(said.contains("CANNOT READ BACK") && said.contains(&id(&l[4])[..12]), "{said}");
        assert_eq!(f.store.warning(), None);
        assert!(f.store.status().unwrap().contains("1 blocks"));
        // the chain goes on, also over a reorg that leaves the missing block: its payment is the only one that does not come back
        let mut side = empty();
        for b in &l[..3] { side.add_block(b, i64::MAX).unwrap(); }
        for _ in 0..11 { let b = next(&side, &side.tip, &"c".repeat(88), vec![]); side.add_block(&b, i64::MAX).unwrap(); f.add(&b).unwrap(); }
        assert_eq!((&f.z.tip, f.z.pending.len()), (&side.tip, 8), "9 blocks left, 8 of them readable");
        // the disk gives the right bytes again
        use std::io::Write; std::fs::OpenOptions::new().write(true).open(d.chain()).unwrap().write_all(&good).unwrap();
        assert!(f.z.block(id(&l[4])).is_some() && f.store.status().is_none());
    }
    // the file ends early: the same
    let d = Dir::new("damage-short");
    let (mut f, _) = Disk::start(&d.chain(), 2);
    for b in &l { f.add(b).unwrap(); }
    std::fs::OpenOptions::new().write(true).open(d.chain()).unwrap().set_len(1000).unwrap();
    assert_eq!(l.iter().filter(|b| f.z.block(id(b)).is_some()).count(), 2 + d.text().lines().filter(|x| serde_json::from_str::<Value>(x).is_ok()).count());
    assert!(f.store.warning().is_some() && f.store.warning().is_none());
}

/// After damage, a hole or a cut-off end a start takes what is whole, and the places are those of the file as it is then
#[test]
fn a_start_after_damage_has_the_right_places() {
    let (_, l) = line_of_blocks(12);
    let whole: String = l.iter().map(|b| format!("{b}\n")).collect();
    let lines: Vec<&str> = whole.lines().collect();
    let hole = whole.replacen(&format!("{}\n", lines[5]), "", 1);
    let odd = format!("\n{}\r\n\n{}", lines[0], whole.split_once('\n').unwrap().1);
    for (name, text, tip, repair) in [("hole", hole, 5, false), ("digit", whole.replacen("7000006", "7000009", 1), 5, false), ("torn", whole[..whole.len() - 30].to_string(), 11, false), ("no-end", whole.trim_end().to_string(), 12, false),
                                      ("broken", whole.replacen(lines[5], &lines[5][9..], 1), 5, true), ("odd-ends", odd, 12, false)] {
        let d = Dir::new(&format!("start-{name}"));
        std::fs::write(d.chain(), text).unwrap();
        if repair { recover(&d.chain()).unwrap(); }
        let (mut f, _) = Disk::start(&d.chain(), 2);
        assert_eq!((height(&f.z), f.store.size().0), (tip, tip as usize), "{name}");
        for b in &l[tip as usize..] { f.add(b).unwrap(); }                       // from a peer
        for _ in 0..2 {
            assert!(l.iter().all(|b| f.z.block(id(b)).as_deref() == Some(b)) && f.store.warning().is_none(), "{name}");
            f = Disk::start(&d.chain(), 2).0;
            assert_eq!(height(&f.z), 12, "{name}");
        }
    }
}

#[test]
fn blocks_the_disk_did_not_take_stay_in_memory_until_it_does() {
    let (_, l) = line_of_blocks(40);
    let d = Dir::new("full");
    let (mut f, _) = Disk::start(&d.chain(), 2);
    for b in &l[..5] { f.add(b).unwrap(); }
    f.room = l[5].to_string().len() + 101;                                       // one more block, and half of the next
    for b in &l[5..30] { f.add(b).unwrap(); }
    assert_eq!((f.store.size().0, f.store.size().1, f.store.size().2), (6, 24, 2), "far more than the cache holds");
    assert!(l[..30].iter().all(|b| f.z.block(id(b)).as_deref() == Some(b)) && f.store.warning().is_none());
    assert_eq!(height(&Disk::start(&d.chain(), 2).0.z), 6, "a stop now loses what waits, and only that");
    f.room = usize::MAX;
    for b in &l[30..] { f.add(b).unwrap(); }
    assert_eq!((f.store.size().0, f.store.size().1, f.store.size().2), (40, 0, 2));
    assert_eq!(d.text(), l.iter().map(|b| format!("{b}\n")).collect::<String>());
    assert!(l.iter().all(|b| f.z.block(id(b)).as_deref() == Some(b)));
    assert_eq!(height(&Disk::start(&d.chain(), 2).0.z), 40);
}

/// the cache also has a limit in bytes, and the block that came last may be larger than all of it
#[test]
fn the_cache_is_bounded_in_bytes() {
    let d = Dir::new("bytes");
    let s = ChainFile::new(&d.chain(), 300);
    let mut at = 0;
    for i in 0..40u32 { let line = format!("{{\"x\":\"{}\"}}", "x".repeat(2_000_000)); s.written(&format!("{i:064x}"), at, &line); at += line.len() as u64 + 1; assert!(s.size().3 <= jj_core::blocks::CACHE_BYTES); }
    assert_eq!((s.size().0, s.size().2), (40, 33));
    s.written(&"f".repeat(64), at, &"y".repeat(jj_core::blocks::CACHE_BYTES + 1));
    assert_eq!((s.size().2, s.size().3), (0, 0));
}

/// Four threads read all the time while the file is replaced by others with the same blocks in other places (a deep resync), while a branch is taken out of
/// it, and while it grows. Every block is found every time, and always the right one. On Windows this also shows that no open handle stops the rename.
#[test]
fn readers_meet_no_wrong_block_while_the_file_is_replaced() {
    let (_, l) = line_of_blocks(60);
    let (common, branch) = (&l[..40], &l[40..]);
    let d = Dir::new("replaced");
    let (mut f, _) = Disk::start(&d.chain(), 1);
    for b in common { f.add(b).unwrap(); }
    let (stop, reads) = (AtomicBool::new(false), AtomicU64::new(0));
    std::thread::scope(|t| {
        for k in 0..4 {
            let (s, stop, reads) = (f.store.clone(), &stop, &reads);
            t.spawn(move || while !stop.load(Ordering::SeqCst) { for b in common.iter().skip(k) {
                let got = s.line(id(b)).unwrap_or_else(|| { stop.store(true, Ordering::SeqCst); panic!("a block is missing: {:?}", s.warning()) });
                assert_eq!(*got, *b.to_string());
                reads.fetch_add(1, Ordering::Relaxed);
            } });
        }
        let mut round = 0;
        while !stop.load(Ordering::SeqCst) && (round < 60 || (round < 2000 && reads.load(Ordering::SeqCst) < 5000)) {
            round += 1;
            // the branch is written, then taken out again
            for (i, b) in branch.iter().enumerate() { if i % 3 == round % 3 { let at = std::fs::metadata(d.chain()).unwrap().len(); InFile(d.chain()).append(format!("{b}\n").as_bytes()).unwrap(); f.store.written(id(b), at, &b.to_string()); } }
            let out = branch.iter().map(|b| id(b).to_string()).collect();
            let moved = f.store.replace(&[], || { let m = set_aside(&d.chain(), &out, "left")?; let c = m.as_ref().map(|m| Changed::Without(m.cut.clone())); Ok((m, c)) }).unwrap().unwrap();
            std::fs::remove_file(moved.file).unwrap();
            assert_eq!(f.store.size().0, common.len());
            // another file with the same blocks, rotated, and some of the branch between them: the next removal moves what is behind
            let (mut new, mut places) = (NewFile::create(&d.chain()).unwrap(), Places::default());
            for i in 0..common.len() * 5 / 4 { let b = if i % 5 == 0 { &branch[i / 5] } else { &common[(i - i / 5 - 1 + round) % common.len()] }; places.add(id(b), new.content.bytes, &b.to_string()); new.line(b).unwrap(); }
            f.store.replace(&[], || Ok((new.put_in_force()?, Some(Changed::Whole(places))))).unwrap().unwrap();
        }
        stop.store(true, Ordering::SeqCst);
    });
    assert!(reads.load(Ordering::SeqCst) >= 5000 && f.store.warning().is_none() && f.store.status().is_none(), "{} reads", reads.load(Ordering::SeqCst));
}

#[test]
fn a_replacement_keeps_what_is_asked_for_and_changes_nothing_if_it_fails() {
    let (_, l) = line_of_blocks(20);
    let d = Dir::new("keep");
    let (mut f, _) = Disk::start(&d.chain(), 2);
    for b in &l[..18] { f.add(b).unwrap(); }
    f.room = 0; for b in &l[18..] { f.add(b).unwrap(); }                          // two that wait
    let before = f.store.size();
    assert!(f.store.replace::<()>(&[id(&l[10]).into()], || Err(std::io::Error::other("no"))).is_err());
    assert_eq!(f.store.size(), before);
    assert!(l.iter().all(|b| f.z.block(id(b)).as_deref() == Some(b)), "also read from the old file again");
    // the new file has the first ten blocks and the last one
    let (mut new, mut places) = (NewFile::create(&d.chain()).unwrap(), Places::default());
    for b in l[..10].iter().chain(&l[19..]) { places.add(id(b), new.content.bytes, &b.to_string()); new.line(b).unwrap(); }
    f.store.replace(&[id(&l[15]).into(), id(&l[3]).into(), id(&l[18]).into()], || Ok((new.put_in_force()?, Some(Changed::Whole(places))))).unwrap().unwrap();
    let there: Vec<usize> = (0..20).filter(|i| f.z.block(id(&l[*i])).as_deref() == Some(&l[*i])).collect();
    assert_eq!(there, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 15, 18, 19]);
    assert_eq!((f.store.size().0, f.store.size().1, f.store.status(), f.store.warning()), (11, 2, None, None), "the others are gone without a warning: the disk is not at fault");
}

/// The bytes are the ones that were noted, but they are another block: a wrong place must not serve a wrong block
#[test]
fn a_line_with_another_block_is_not_given_out() {
    let (_, l) = line_of_blocks(3);
    let d = Dir::new("other");
    std::fs::write(d.chain(), l.iter().map(|b| format!("{b}\n")).collect::<String>()).unwrap();
    let s = ChainFile::new(&d.chain(), 1);
    let at = l[0].to_string().len() as u64 + 1;
    for b in &l { s.written(id(b), at, &l[1].to_string()); }                      // the last one is in the cache, the others are read
    assert_eq!((s.line(id(&l[0])), s.line(id(&l[1])).is_some()), (None, true));
    assert!(s.warning().unwrap().contains("another hash"));
}

/// a block that a file line did not lead to is never given that line's place
#[test]
fn a_refused_line_leaves_nothing_behind() {
    let (_, l) = line_of_blocks(3);
    let d = Dir::new("refused");
    let s = ChainFile::new(&d.chain(), 5);
    s.loading(0, &l[0].to_string(), || ());                                      // refused: nothing was put
    let mut w = s.clone(); w.put(id(&l[1]), &l[1]);
    assert_eq!(s.size(), (0, 1, 0, 0));
    assert_eq!((s.get(id(&l[1])).as_deref(), s.get(id(&l[0])), s.get("no hash")), (Some(&l[1]), None, None));
}

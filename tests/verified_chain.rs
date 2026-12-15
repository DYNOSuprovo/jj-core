// The statement about the verified part of the chain file (src/verified.rs): blocks this node verified before need no RandomX value at the next start; every
// other block does, and a statement that does not fit is worth nothing. Run: cargo test --release --test verified_chain
use jj_core::appends::{Appends, InFile, Noted, Target, Waiting};
use jj_core::chain::{block_hash, Chain, Config};
use jj_core::chain_file::{check, recover, set_aside, NewFile};
use jj_core::pin::{path_to, Pin};
use jj_core::services::Identity;
use jj_core::supervisor::{copy_node_data, BACKUP_FILES};
use jj_core::verified::{Verified, FILE, MARK_EVERY};
use serde_json::{json, Value};
use std::path::PathBuf;

const MINER: &str = "302a300506032b6570032100aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BLOCKS: usize = 10;
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-verified-{}-{}", std::process::id(), name)); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); Dir(d) }
    fn chain(&self) -> PathBuf { self.0.join("zincir.jsonl") }
    fn mark(&self) -> PathBuf { self.0.join(FILE) }
    fn text(&self) -> String { std::fs::read_to_string(self.chain()).unwrap() }
    fn me(&self) -> Identity { Identity::from_file(&self.0.join("kimlik.json")).unwrap() }
}
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn rules() -> Value { json!({ "timedHeight": 1, "randomxHeight": 1, "randomxInitialWork": 16, "blockTime": 60000 }) }
fn empty(rules: &Value) -> Chain { Chain::new_(Config::from_rules(rules, 1)) }
/// BLOCKS blocks, a minute apart, mined once for all tests
fn blocks() -> &'static Vec<Value> {
    static B: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    B.get_or_init(|| { let mut z = empty(&rules()); (0..BLOCKS as i64).map(|i| { let b = z.decode_(MINER, 0, 1_000_000 + i * 60_000); z.add_block(&b, i64::MAX).unwrap(); b }).collect() })
}
fn file_of(l: &[Value]) -> String { l.iter().map(|b| format!("{}\n", b)).collect() }
/// the same block with the next nonce that is NOT a proof of work; hash and form are right
fn without_work(b: &Value) -> Value {
    let z = empty(&rules());
    let (mut b, key) = (b.clone(), z.rx_key("", 1).unwrap());
    let is_work = |b: &Value| { let n = b["nonce"].as_u64().unwrap() as u32; jj_core::chain::rx_enough(&z.rx_value(&key, &jj_core::chain::rx_blob(b, false, n), false), b["is"].as_i64().unwrap()) };
    while is_work(&b) { b["nonce"] = (b["nonce"].as_u64().unwrap() + 1).into(); }
    b["hash"] = block_hash(&b).into();
    b
}
fn open(d: &Dir) -> Verified { let z = empty(&rules()); Verified::open(&d.chain(), &d.me(), &z.root, &z.config, &d.text(), false).unwrap().0 }
fn statement(d: &Dir) -> Value { serde_json::from_slice(&std::fs::read(d.mark()).unwrap()).unwrap() }
fn id(b: &Value) -> &str { b["hash"].as_str().unwrap() }
/// what node::run does with the chain file: (chain, RandomX values computed, refused lines with their reasons)
fn start_with(d: &Dir, me: &Identity, rules: &Value, recheck: bool) -> (Chain, u64, Vec<(usize, &'static str)>) { load(d, me, empty(rules), recheck) }
fn load(d: &Dir, me: &Identity, mut z: Chain, recheck: bool) -> (Chain, u64, Vec<(usize, &'static str)>) {
    check(&d.chain()).unwrap();
    let (text, mut refused) = (d.text(), vec![]);
    let (mut v, _) = Verified::open(&d.chain(), me, &z.root, &z.config, &text, recheck).unwrap();
    for (n, l) in text.lines().enumerate() { if let Ok(b) = serde_json::from_str::<Value>(l) { if let Err(e) = v.add(&mut z, n, &b, i64::MAX) { refused.push((n, e)); } } }
    assert_eq!(v.write(), None);
    let checks = z.rx_checks.get();
    (z, checks, refused)
}
fn start(d: &Dir) -> (Chain, u64, Vec<(usize, &'static str)>) { start_with(d, &d.me(), &rules(), false) }
fn started(name: &str) -> Dir { let d = Dir::new(name); std::fs::write(d.chain(), file_of(blocks())).unwrap(); let (_, n, r) = start(&d); assert_eq!((n, r.len()), (BLOCKS as u64, 0), "the first start verifies everything"); d }

#[test]
fn the_second_start_computes_nothing_again_and_ends_at_the_same_state() {
    let d = started("second");
    let full = start_with(&d, &d.me(), &rules(), true).0;
    let (z, n, refused) = start(&d);
    assert_eq!((n, refused), (0, vec![]), "no RandomX value is computed for blocks this node verified");
    assert_eq!((&z.tip, z.state().supply, &z.state().balance), (&full.tip, full.state().supply, &full.state().balance));
    assert_eq!(start_with(&d, &d.me(), &rules(), true).1, BLOCKS as u64, "--recheck computes all of them");
    assert_eq!(start(&d).1, 0, "and leaves a statement behind");
}

#[test]
fn only_what_was_added_behind_the_statement_is_verified() {
    let d = Dir::new("tail");
    std::fs::write(d.chain(), file_of(&blocks()[..6])).unwrap(); start(&d);
    std::fs::write(d.chain(), file_of(blocks())).unwrap();
    let (z, n, refused) = start(&d);
    assert_eq!((n, refused.len(), &z.tip), (4, 0, &blocks()[BLOCKS - 1]["hash"].as_str().unwrap().to_string()));
    // a block without a proof of work there is refused
    std::fs::write(d.chain(), file_of(&blocks()[..6])).unwrap(); start(&d);
    let mut l = blocks()[..6].to_vec(); l.push(without_work(&blocks()[6]));
    std::fs::write(d.chain(), file_of(&l)).unwrap();
    assert_eq!(start(&d).2, vec![(6, "bad-pow")]);
}

/// A foreign line is refused by the full check. The statement written after it must not turn it into a verified one at the next start.
#[test]
fn a_refused_line_stays_refused_at_every_start() {
    let d = Dir::new("refused");
    let mut l = blocks()[..4].to_vec(); l.push(without_work(&blocks()[4]));
    std::fs::write(d.chain(), file_of(&l)).unwrap();
    for i in 0..3 { assert_eq!(start(&d).2, vec![(4, "bad-pow")], "start {i}"); }
}

#[test]
fn a_changed_swapped_or_cut_file_is_verified_in_full() {
    let good = file_of(blocks());
    // another proof-less block in the verified part, with a right hash: the file as somebody else would edit it
    let d = started("changed");
    let mut l = blocks()[..5].to_vec(); l[4] = without_work(&l[4]);
    std::fs::write(d.chain(), file_of(&l)).unwrap();
    let (_, n, refused) = start(&d);
    assert_eq!((n, refused), (5, vec![(4, "bad-pow")]), "shorter than the statement");
    // one character that leaves a valid block line (a space): same blocks, other bytes
    let d = started("space");
    std::fs::write(d.chain(), good.replacen("\"yukseklik\":3,", "\"yukseklik\": 3,", 1)).unwrap();
    assert_eq!(start(&d).1, BLOCKS as u64);
    // the same length, other content behind a whole verified part
    let d = started("swap");
    let mut l = blocks().to_vec(); l[BLOCKS - 1] = without_work(&l[BLOCKS - 1]);
    std::fs::write(d.chain(), file_of(&l)).unwrap();
    assert_eq!(start(&d).2, vec![(BLOCKS - 1, "bad-pow")]);
    // repaired: the statement speaks of more than the file has
    let d = started("repaired");
    let lines: Vec<&str> = good.lines().collect();
    std::fs::write(d.chain(), good.replacen(lines[6], &lines[6][9..], 1)).unwrap();
    recover(&d.chain()).unwrap();
    assert_eq!((start(&d).1, start(&d).1), (6, 0));
}

#[test]
fn a_statement_by_another_node_for_other_rules_or_by_hand_does_not_count() {
    let d = started("mine");
    let mark = std::fs::read(d.mark()).unwrap();
    let other = Dir::new("other");
    std::fs::copy(d.chain(), other.chain()).unwrap(); std::fs::copy(d.mark(), other.mark()).unwrap();
    assert_eq!(start(&other).1, BLOCKS as u64, "chain file and statement of another node");
    // the key of a RandomX epoch is part of the rules: the same file under other rules was never verified
    let mut r = rules(); r["randomxLag"] = 63.into();
    assert_eq!(start_with(&d, &d.me(), &r, false).1, BLOCKS as u64);
    // rules that the proof of work does not depend on do not cost a full check
    std::fs::write(d.mark(), &mark).unwrap();
    let mut r = rules(); r["params"] = json!([{ "height": 5000, "values": { "blockMaxTxs": 900 } }]);
    assert_eq!(start_with(&d, &d.me(), &r, false).1, 0);
    // by hand: a file with a proof-less block, length and hash right, the old mac
    let mut l = blocks().to_vec(); l[BLOCKS - 1] = without_work(&l[BLOCKS - 1]);
    let text = file_of(&l);
    std::fs::write(d.chain(), &text).unwrap();
    let mut v: Value = serde_json::from_slice(&mark).unwrap();
    v["bytes"] = text.len().into(); v["sha256"] = jj_core::chain::sha(&text).into();
    std::fs::write(d.mark(), v.to_string()).unwrap();
    assert_eq!(start(&d).2, vec![(BLOCKS - 1, "bad-pow")]);
    // the refused lines are covered too
    let mut v: Value = serde_json::from_slice(&std::fs::read(d.mark()).unwrap()).unwrap();
    assert_eq!(v["refused"], json!([BLOCKS - 1])); v["refused"] = json!([]);
    std::fs::write(d.mark(), v.to_string()).unwrap();
    assert_eq!(start(&d).2, vec![(BLOCKS - 1, "bad-pow")]);
    for broken in ["", "{", "{}", "[1]", "{\"bytes\":1e99}"] { std::fs::write(d.mark(), broken).unwrap(); assert_eq!(start(&d).1, BLOCKS as u64, "{broken}"); }
}

/// Everything but the RandomX value is still checked for a block of the verified part: with the statement made by the node itself, for a file whose
/// blocks break another rule (here the required work, after a change of blockTime that the statement does not cover)
#[test]
fn the_other_rules_are_checked_for_verified_blocks_too() {
    let d = started("rules");
    let mut r = rules(); r["blockTime"] = 120_000.into();
    let (z, n, refused) = start_with(&d, &d.me(), &r, false);
    assert_eq!(n, 0);
    assert!(refused[0].1 == "bad-pow" && refused[0].0 >= 4 && z.height_[&z.tip] == refused[0].0 as i64, "{refused:?}");
}

#[test]
fn the_running_node_renews_the_statement_and_it_never_speaks_of_a_file_it_did_not_write() {
    let d = started("running");
    let mut v = open(&d);
    let line = || vec![b"{}\n".to_vec()];
    let add = |text: &str| { use std::io::Write; std::fs::OpenOptions::new().append(true).open(d.chain()).unwrap().write_all(text.as_bytes()).unwrap(); };
    let before = std::fs::read(d.mark()).unwrap();
    for i in BLOCKS..MARK_EVERY - 1 { add("{}\n"); assert_eq!(v.stored(&line()), None, "{i}"); }
    assert_eq!(std::fs::read(d.mark()).unwrap(), before, "not at every block");
    add("{}\n"); assert_eq!(v.stored(&line()), None);
    let after: Value = serde_json::from_slice(&std::fs::read(d.mark()).unwrap()).unwrap();
    assert_eq!(after["sha256"], json!(jj_core::chain::sha(&d.text())));
    // something else wrote to the file: no statement, and one line in the log
    add("{}\n"); for _ in 0..MARK_EVERY - 1 { assert_eq!(v.stored(&line()), None); }
    let said = v.stored(&line()).unwrap();
    assert!(said.contains("another length") && said.contains("in full"), "{said}");
    assert_eq!(std::fs::read(d.mark()).unwrap(), serde_json::to_vec(&after).map(|mut x| { x.push(b'\n'); x }).unwrap());
}

/// the chain file on a disk that is full after `room` more bytes, and may refuse to take a half line back
struct Disk { file: InFile, room: usize, stuck: bool }
impl Target for Disk {
    fn len(&self) -> std::io::Result<u64> { self.file.len() }
    fn append(&mut self, b: &[u8]) -> std::io::Result<()> { let n = b.len().min(self.room); self.room -= n; self.file.append(&b[..n])?; if n < b.len() { Err(std::io::Error::other("full")) } else { Ok(()) } }
    fn cut(&mut self, len: u64) -> std::io::Result<()> { if self.stuck { Err(std::io::Error::other("stuck")) } else { self.file.cut(len) } }
}
/// Node::store_blocks on a disk that fails for a while: the statement covers what is in the file, in its order; not what waits, and no half line
#[test]
fn blocks_that_wait_for_the_disk_are_not_in_the_statement_until_they_are_in_the_file() {
    let d = Dir::new("waiting");
    std::fs::write(d.chain(), file_of(&blocks()[..2])).unwrap(); start(&d);
    let (mut v, mut files, mut waiting) = (open(&d), Appends::default(), Waiting::default());
    let line_of = |h: &str| blocks().iter().find(|b| id(b) == h).map(|b| b.to_string());
    let one = blocks()[2].to_string().len() + 1;
    let mut disk = Noted { to: Disk { file: InFile(d.chain()), room: one + 50, stuck: true }, stored: vec![] };
    let mut store = |v: &mut Verified, disk: &mut Noted<Disk>, b: Option<&Value>| { if let Some(b) = b { waiting.push(id(b)); } disk.stored.clear(); waiting.flush(&mut files, "zincir.jsonl", disk, &line_of, 500); assert_eq!(v.stored(&disk.stored), None); };
    for b in &blocks()[2..6] { store(&mut v, &mut disk, Some(b)); }
    assert!(d.text().starts_with(&file_of(&blocks()[..3])) && !d.text().ends_with('\n'), "block 3 is stored, half of block 4 cannot be taken back");
    assert!(v.write().unwrap().contains("another length"), "with the half line in the file nothing is claimed");
    assert_eq!(statement(&d)["bytes"], json!(file_of(&blocks()[..2]).len()));
    // it can be taken back, there is still no room: the statement is for the three blocks that are there
    disk.to.stuck = false; store(&mut v, &mut disk, None);
    assert_eq!((d.text(), v.write()), (file_of(&blocks()[..3]), None));
    assert_eq!(statement(&d)["sha256"], json!(jj_core::chain::sha(&d.text())));
    // a stop now: the next start has three blocks, none is computed again
    let crash = Dir::new("waiting-crash");
    for f in ["zincir.jsonl", FILE, "kimlik.json"] { std::fs::copy(d.0.join(f), crash.0.join(f)).unwrap(); }
    let (z, n, _) = start(&crash); assert_eq!((z.height_[&z.tip], n), (3, 0));
    // room again: what waited comes first, then the new one
    disk.to.room = usize::MAX; store(&mut v, &mut disk, Some(&blocks()[6]));
    assert_eq!((d.text(), v.write()), (file_of(&blocks()[..7]), None));
    let (z, n, refused) = start(&d); assert_eq!((z.height_[&z.tip], n, refused.len()), (7, 0, 0));
}
/// many waiting blocks go to the disk in one go, past a point where the statement is renewed: it is renewed once, for the file as it is then
#[test]
fn a_batch_of_waiting_blocks_renews_the_statement_for_the_whole_file() {
    let d = started("batch");
    let mut v = open(&d);
    let lines = vec![b"{}\n".to_vec(); MARK_EVERY + 5];
    use std::io::Write; std::fs::OpenOptions::new().append(true).open(d.chain()).unwrap().write_all(&lines.concat()).unwrap();
    assert_eq!(v.stored(&lines), None);
    assert_eq!((statement(&d)["sha256"].clone(), statement(&d)["bytes"].clone()), (json!(jj_core::chain::sha(&d.text())), json!(d.text().len())));
}

/// five blocks that leave the chain after block 2, and the whole chain, as they arrived
fn two_branches() -> (&'static [Value], Vec<Value>) {
    static W: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    let w = W.get_or_init(|| { let mut z = empty(&rules()); for b in &blocks()[..2] { z.add_block(b, i64::MAX).unwrap(); } (0..5i64).map(|i| { let b = z.decode_(MINER, 0, 1_150_000 + i * 60_000); z.add_block(&b, i64::MAX).unwrap(); b }).collect() });
    (w, [&blocks()[..2], w, &blocks()[2..]].concat())
}
fn pinned(all: &[Value]) -> Chain { let mut z = empty(&rules()); let c = &blocks()[4]; let mut p = Pin::new(5, id(c)); p.learn(path_to(all, 5, id(c)).unwrap()); z.pin = Some(p); z }
/// A start with an entry checkpoint passes over the lines of the other branch. They keep their numbers, and a line that was verified stays verified when
/// it is refused for the checkpoint; a line without work that was never verified stays listed.
#[test]
fn a_pinned_start_keeps_line_numbers_and_refused_lines() {
    let (_, mut all) = two_branches();
    all.insert(4, without_work(&blocks()[2]));                                  // line 4 (from 0), between the branches' blocks
    let d = Dir::new("pinned");
    std::fs::write(d.chain(), file_of(&all)).unwrap();
    let (_, n, refused) = start(&d);
    assert_eq!((n, refused, statement(&d)["refused"].clone()), (16, vec![(4, "bad-pow")], json!([4])));
    let (z, n, refused) = load(&d, &d.me(), pinned(&all), false);
    assert_eq!((z.tip.as_str(), n), (id(&blocks()[BLOCKS - 1]), 0), "the checkpoint's chain, and nothing is computed again");
    assert_eq!(refused.iter().map(|r| r.0).collect::<Vec<_>>(), vec![2, 3, 4, 5, 6, 7]);
    assert!(refused.iter().all(|r| ["checkpoint", "unknown-parent"].contains(&r.1)), "{refused:?}");
    assert_eq!(statement(&d)["refused"], json!([4]));
    // without the checkpoint again: the other branch is still verified, line 4 still is not
    let (_, n, refused) = start(&d);
    assert_eq!((n, refused), (1, vec![(4, "bad-pow")]));
    // the first start of all with the checkpoint: what it passes over was not verified and is listed
    std::fs::remove_file(d.mark()).unwrap();
    assert_eq!((load(&d, &d.me(), pinned(&all), false).1, statement(&d)["refused"].clone()), (BLOCKS as u64, json!([2, 3, 4, 5, 6, 7])));
    assert_eq!(start(&d).1, 6, "so a start without it verifies exactly those");
}

/// Node::branch_left: the blocks of the other branch leave the chain file, the statement follows
#[test]
fn the_statement_follows_when_a_branch_is_taken_out_of_the_file() {
    let (w, mut all) = two_branches();
    all.insert(4, without_work(&blocks()[2])); all.insert(1, without_work(&blocks()[1]));          // refused lines before and between the branch's
    let out = w.iter().map(|b| id(b).to_string()).collect();
    let d = Dir::new("moved");
    std::fs::write(d.chain(), file_of(&all)).unwrap(); start(&d);
    assert_eq!(statement(&d)["refused"], json!([1, 5]));
    let (mut v, old) = (open(&d), std::fs::read(d.mark()).unwrap());
    let moved = set_aside(&d.chain(), &out, "left-3").unwrap().unwrap();
    assert_eq!(moved.lines, [3, 4, 6, 7, 8]);
    // the process ends here: the old statement does not fit the new file
    let crash = Dir::new("moved-crash");
    for f in ["zincir.jsonl", "kimlik.json"] { std::fs::copy(d.0.join(f), crash.0.join(f)).unwrap(); }
    std::fs::write(crash.mark(), old).unwrap();
    assert_eq!(start(&crash).1, BLOCKS as u64 + 2);
    assert_eq!(v.moved(&moved), None);
    assert_eq!((statement(&d)["refused"].clone(), statement(&d)["sha256"].clone()), (json!([1, 3]), json!(jj_core::chain::sha(&d.text()))));
    let (z, n, refused) = start(&d);
    assert_eq!((z.tip.as_str(), n, refused), (id(&blocks()[BLOCKS - 1]), 2, vec![(1, "bad-pow"), (3, "bad-pow")]), "only the two lines that were never verified");
}
/// The file was changed by somebody else while the node ran: taking the branch out must not turn the foreign lines into verified ones
#[test]
fn the_statement_is_dropped_when_the_file_was_not_the_nodes_own() {
    let (w, all) = two_branches();
    let out = w.iter().map(|b| id(b).to_string()).collect();
    let d = Dir::new("foreign");
    std::fs::write(d.chain(), file_of(&all)).unwrap(); start(&d);
    let mut v = open(&d);
    let mut l = all.clone(); let last = l.len() - 1; l[last] = without_work(&l[last]);
    std::fs::write(d.chain(), file_of(&l)).unwrap();
    let said = v.moved(&set_aside(&d.chain(), &out, "left-3").unwrap().unwrap()).unwrap();
    assert!(said.contains("verifies the file in full") && !d.mark().exists(), "{said}");
    assert_eq!((v.stored(&vec![b"{}\n".to_vec(); MARK_EVERY]), v.write(), d.mark().exists()), (None, None, false), "nothing is claimed in this run any more");
    let (_, n, refused) = start(&d);
    assert_eq!((n, refused), (BLOCKS as u64, vec![(BLOCKS - 1, "bad-pow")]));
}
/// Half a line at the end (a write that failed and could not be taken back) must not become damage in the middle of the new file
#[test]
fn taking_a_branch_out_leaves_no_half_line_behind() {
    let (w, all) = two_branches();
    let out = w.iter().map(|b| id(b).to_string()).collect();
    let d = Dir::new("half");
    std::fs::write(d.chain(), file_of(&all) + "{\"yuksek").unwrap();
    let moved = set_aside(&d.chain(), &out, "left-3").unwrap().unwrap();
    assert_eq!((d.text(), moved.after.hash()), (file_of(blocks()), jj_core::chain::sha(&file_of(blocks()))));
    // a whole last block that only lacks its line end is kept
    std::fs::write(d.chain(), file_of(&all).trim_end()).unwrap();
    set_aside(&d.chain(), &out, "left-3").unwrap().unwrap();
    assert_eq!(d.text(), file_of(blocks()));
}

/// A deep resync replaces the chain file (node/resync_run.rs): the statement for the new file is the content `NewFile` wrote
#[test]
fn after_the_file_was_replaced_the_statement_is_for_the_new_one() {
    let d = Dir::new("replaced");
    std::fs::write(d.chain(), file_of(&blocks()[..3])).unwrap(); start(&d);
    let z = empty(&rules());
    let (mut v, _) = Verified::open(&d.chain(), &d.me(), &z.root, &z.config, &d.text(), false).unwrap();
    let mut f = NewFile::create(&d.chain()).unwrap();
    for b in blocks() { f.line(b).unwrap(); }
    let content = f.content.clone(); f.commit().unwrap();
    assert_eq!(start(&d).1, BLOCKS as u64 - 3, "the old statement covers the bytes that both files begin with, and no more");
    std::fs::remove_file(d.mark()).unwrap();
    assert_eq!(v.replaced(content), None);
    assert_eq!(start(&d).1, 0);
}

#[test]
fn it_is_in_no_backup_and_not_written_without_randomx() {
    assert!(!BACKUP_FILES.contains(&FILE));
    let (d, b) = (started("backup"), Dir::new("backup-copy"));
    copy_node_data(&d.0, &b.0).unwrap();
    assert!(d.mark().exists() && !b.mark().exists());
    assert_eq!(start(&b).1, BLOCKS as u64, "a restored node verifies its file once");
    let z = empty(&json!({ "timedHeight": 1 }));
    assert!(Verified::open(&d.chain(), &d.me(), &z.root, &z.config, "", false).is_none());
}

#[test]
fn verify_chain_always_verifies_in_full() {
    let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/bin/verify-chain.rs")).unwrap();
    assert!(source.contains("z.add_block(&b, i64::MAX)") && !source.contains("Verified") && !source.contains("verified::") && !source.contains("add_known_block"));
}

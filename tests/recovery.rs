// What a node does today with a damaged or restored data directory (docs/UPGRADING.md, "Recovery drill"). These tests record the
// behaviour, the weak points included ("GAP"); they do not say that it is good. node::run loads the chain file inline, so `load`
// and `append` below repeat its two lines; `the_node_still_loads_and_appends_this_way` fails when those lines change.
// Run: cargo test --release --test recovery
use jj_core::chain::{find_work, payouts_sorted, Chain, Config};
use jj_core::finality::{honest_vote, is_slashable, parse_vote_log, vote_log_line, Checkpoint, Link, VoteLogError};
use jj_core::rules::{hash, load as load_rules, Given, Start};
use jj_core::services::Identity;
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

const DIFF: i64 = 1;
const MINER: &str = "302a300506032b6570032100aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-recovery-{}-{}", std::process::id(), name)); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); Dir(d) }
    fn file(&self, name: &str) -> PathBuf { self.0.join(name) }
}
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

fn empty() -> Chain { Chain::new_(Config::from_rules(&json!({}), DIFF)) }
fn next(z: &Chain) -> Value {
    let height = z.height_[&z.tip] + 1;
    let payouts: Map<String, Value> = payouts_sorted(z.state(), &z.config, height, MINER, 0).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": z.tip, "kazan": MINER, "zorluk": DIFF, "txler": [], "odeme": payouts, "nonce": 0 });
    find_work(&mut b, None, DIFF, 0, u64::MAX).expect("pow");
    b
}
/// node::run: the whole file as UTF-8 text, else nothing; a line that is not JSON or not a valid block is skipped without a word
fn load(file: &Path) -> Chain {
    let mut z = empty();
    if let Some(text) = std::fs::read_to_string(file).ok() { for l in text.lines() { if let Ok(b) = serde_json::from_str::<Value>(l) { let _ = z.add_block(&b, i64::MAX); } } }
    z
}
/// Node::add
fn append(file: &Path, b: &Value) { std::fs::OpenOptions::new().create(true).append(true).open(file).unwrap().write_all(format!("{}\n", b).as_bytes()).unwrap(); }
/// mines `n` blocks on z and appends them, as a node does
fn grow(z: &mut Chain, file: &Path, n: usize) { for _ in 0..n { let b = next(z); z.add_block(&b, i64::MAX).unwrap(); append(file, &b); } }
fn height(z: &Chain) -> i64 { z.height_[&z.tip] }

#[test]
fn the_node_still_loads_and_appends_this_way() {
    let node = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/node.rs")).unwrap();
    for line in ["if let Some(text) = chain_file.as_ref().and_then(|z| std::fs::read_to_string(z).ok()) {",
                 "for line_ in text.lines() { if let Ok(b) = serde_json::from_str::<Value>(line_) {", "let _ = d.z.add_block(&b, now_);",
                 "let _ = f.write_all(format!(\"{}\\n\", line_).as_bytes());"] {
        assert!(node.contains(line), "node.rs no longer has `{line}`: update this file and the drill section of docs/UPGRADING.md");
    }
}

#[test]
fn a_block_cut_off_at_the_end_costs_that_block_then_a_second_start_loses_more() {
    let d = Dir::new("torn"); let f = d.file("zincir.jsonl");
    grow(&mut empty(), &f, 10);
    let bytes = std::fs::read(&f).unwrap();
    std::fs::write(&f, &bytes[..bytes.len() - 40]).unwrap();                     // the process died while it wrote block 10
    let mut z = load(&f);
    assert_eq!(height(&z), 9, "first start: only the cut-off block is missing");
    grow(&mut z, &f, 5);
    assert_eq!(height(&z), 14);
    // GAP: the new block 10 was appended to the cut-off line, so that line is still no JSON and 11 to 14 have no parent on disk
    assert_eq!(height(&load(&f)), 9, "second start: every block since the crash is gone from this node");
}

#[test]
fn a_damaged_line_in_the_middle_drops_everything_after_it_until_the_blocks_come_back() {
    let d = Dir::new("middle"); let f = d.file("zincir.jsonl");
    let mut whole = empty(); grow(&mut whole, &f, 10);
    let text = std::fs::read_to_string(&f).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let bad = lines[4].replacen("yukseklik", "yuksekli", 1);
    std::fs::write(&f, text.replacen(lines[4], &bad, 1)).unwrap();
    let mut z = load(&f);
    assert_eq!(height(&z), 4, "GAP: blocks 6 to 10 are intact in the file but unused, and nothing is logged");
    // a peer sends 5 to 10 again: appended at the end, and the next start reads them there
    for l in &lines[4..] { let b: Value = serde_json::from_str(l).unwrap(); z.add_block(&b, i64::MAX).unwrap(); append(&f, &b); }
    assert_eq!((height(&load(&f)), load(&f).tip), (10, whole.tip), "healed from a peer; the bad line stays in the file");
}

#[test]
fn one_byte_that_is_not_utf8_hides_the_whole_chain_file_at_every_start() {
    let d = Dir::new("utf8"); let f = d.file("zincir.jsonl");
    grow(&mut empty(), &f, 10);
    let mut bytes = std::fs::read(&f).unwrap();
    let at = bytes.len() - 30; bytes[at] = 0xff;                                 // in the last block
    std::fs::write(&f, &bytes).unwrap();
    let mut z = load(&f);
    assert_eq!(height(&z), 0, "GAP: nine good blocks are ignored without a word; the node starts from nothing");
    grow(&mut z, &f, 3);
    assert_eq!(height(&load(&f)), 0, "GAP: what it downloads is appended to the same unreadable file, so every start begins at 0");
}

#[test]
fn a_missing_or_broken_rules_file() {
    let peers = vec!["http://a:1".to_string()];
    let named = json!({ "timedHeight": 1, "blockTime": 1000, "network": "test-1" });
    // named on the command line, or a peer answers with the rules of a named network: refused
    assert!(load_rules(&Given { network: Some("test-1"), peers: &peers, rounds: 1, ..Given::default() }, |_| Some(named.clone()), || ()).unwrap_err().starts_with("RULES MISSING"));
    assert!(load_rules(&Given { peers: &peers, rounds: 1, ..Given::default() }, |_| Some(named.clone()), || ()).unwrap_err().starts_with("RULES MISSING"));
    // the way back: the hash and a peer, or the file
    assert_eq!(load_rules(&Given { network: Some("test-1"), hash: Some(&hash(&named)), peers: &peers, rounds: 1, ..Given::default() }, |_| Some(named.clone()), || ()), Ok(Start::Verified(named.clone())));
    // GAP: no --network and no peer answers: the node STARTS, with no rules at all, also next to an existing chain file
    assert_eq!(load_rules(&Given { peers: &peers, rounds: 1, ..Given::default() }, |_| None, || ()), Ok(Start::Bare));
    assert_eq!(load_rules(&Given { rounds: 1, ..Given::default() }, |_| None, || ()), Ok(Start::Bare));
    for bad in ["", "{\"timedHeight\":1", "[]", "null"] {
        assert!(load_rules(&Given { file: Some(bad), rounds: 1, ..Given::default() }, |_| Some(named.clone()), || ()).unwrap_err().starts_with("RULES FILE BROKEN"), "{bad:?}");
    }
}

#[test]
fn a_chain_of_a_named_network_does_not_load_under_no_rules() {
    let d = Dir::new("bare"); let f = d.file("zincir.jsonl");
    let mut z = Chain::new_(Config::from_rules(&json!({ "network": "test-1", "networkSigHeight": 1 }), DIFF));
    grow(&mut z, &f, 3);
    assert_eq!(height(&load(&f)), 0, "Start::Bare on it: height 0, and a mining node would add blocks of another chain to the same file");
}

fn link(s: (i64, char), t: (i64, char)) -> Link { let c = |(h, x): (i64, char)| Checkpoint::new(h, &x.to_string().repeat(64)); Link::new("0", c(s), c(t)) }

#[test]
fn a_restored_vote_log_misses_the_votes_since_the_backup() {
    // votes before the backup, and one after it, from a source the restored node does not know to be justified
    let (kept, forgotten) = (link((0, 'a'), (10, 'b')), link((10, 'b'), (30, 'c')));
    let text = format!("{}\n", vote_log_line(&kept));
    let restored = parse_vote_log(&text, "0").unwrap();
    // the node on the restored chain votes for the block it sees at height 30: the log holds nothing against it
    let again = honest_vote("0", &restored, &Checkpoint::new(30, &"d".repeat(64)), &Checkpoint::new(10, &"b".repeat(64))).expect("the rules alone allow it");
    assert!(is_slashable(&forgotten, &again), "with the forgotten vote this is a double vote");
    assert_eq!(honest_vote("0", &[kept, forgotten], &again.target, &again.source), None, "with the complete log it is not signed");
}

#[test]
fn a_damaged_vote_log_is_refused_also_when_only_its_last_line_is_cut_off() {
    let good = vote_log_line(&link((0, 'a'), (10, 'b')));
    assert_eq!(parse_vote_log(&format!("{good}\n{}", &good[..40]), "0"), Err(VoteLogError::Broken(2)), "safe: the node does not vote until an operator acts");
    assert_eq!(parse_vote_log(&good, &"9".repeat(64)), Err(VoteLogError::OtherNetwork(1)));
}

#[test]
fn a_missing_identity_file_is_replaced_by_a_new_identity_and_a_broken_one_is_not() {
    let d = Dir::new("identity"); let f = d.file("kimlik.json");
    let first = Identity::from_file(&f).unwrap().address;
    assert_eq!(Identity::from_file(&f).unwrap().address, first);
    std::fs::write(&f, "{").unwrap();
    assert!(Identity::from_file(&f).is_err(), "broken: refused, the file is kept");
    std::fs::remove_file(&f).unwrap();
    assert_ne!(Identity::from_file(&f).unwrap().address, first, "missing: the node starts as somebody else; compare `adres` in /status");
}

// Whole recovery cases with real blocks (docs/UPGRADING.md, "Recovery drill"): a damaged chain file, a restored backup, a lost identity. The parts are
// tested where they live: chain_file.rs, votelog_rules.rs, rules_source.rs. node::run reads the chain file inline after `chain_file::check`, so `start`
// and `append` below repeat those lines; `the_node_still_loads_and_appends_this_way` fails when they change. GAP marks a known weak point.
// Run: cargo test --release --test recovery
use jj_core::chain::{find_work, payouts_sorted, Chain, Config};
use jj_core::chain_file::{check, recover, Checked, Damage};
use jj_core::finality::{honest_vote, is_slashable, Checkpoint, Link};
use jj_core::services::Identity;
use jj_core::supervisor::copy_node_data;
use jj_core::votelog::{mark_new_identity, VoteLog};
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
/// node::run: chain_file::check, then every line; a line that is JSON but no valid block here is skipped without a word
fn start(file: &Path) -> Result<Chain, Damage> {
    check(file)?;
    let mut z = empty();
    for l in std::fs::read_to_string(file).unwrap().lines() { if let Ok(b) = serde_json::from_str::<Value>(l) { let _ = z.add_block(&b, i64::MAX); } }
    Ok(z)
}
/// Node::add
fn append(file: &Path, b: &Value) { std::fs::OpenOptions::new().create(true).append(true).open(file).unwrap().write_all(format!("{}\n", b).as_bytes()).unwrap(); }
/// mines `n` blocks on z and appends them, as a node does
fn grow(z: &mut Chain, file: &Path, n: usize) { for _ in 0..n { let b = next(z); z.add_block(&b, i64::MAX).unwrap(); append(file, &b); } }
fn height(z: &Chain) -> i64 { z.height_[&z.tip] }

#[test]
fn the_node_still_loads_and_appends_this_way() {
    let node = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/node.rs")).unwrap();
    let mut at = 0;
    for line in ["let _ = f.write_all(format!(\"{}\\n\", line_).as_bytes());", "match crate::chain_file::check(f) {",
                 "if let Some(text) = chain_file.as_ref().and_then(|z| std::fs::read_to_string(z).ok()) {",
                 "for line_ in text.lines() { if let Ok(b) = serde_json::from_str::<Value>(line_) {", "let _ = d.z.add_block(&b, now_);"] {
        at += node[at..].find(line).unwrap_or_else(|| panic!("node.rs no longer has `{line}` in this order: update this file and the drill section of docs/UPGRADING.md"));
    }
}

#[test]
fn after_a_cut_off_last_block_the_node_goes_on_and_keeps_what_it_adds() {
    let d = Dir::new("torn"); let f = d.file("zincir.jsonl");
    grow(&mut empty(), &f, 10);
    let bytes = std::fs::read(&f).unwrap();
    std::fs::write(&f, &bytes[..bytes.len() - 40]).unwrap();                     // the process died while it wrote block 10
    let mut z = start(&f).unwrap();
    assert_eq!(height(&z), 9, "only the cut-off block is missing");
    grow(&mut z, &f, 5);
    let again = start(&f).unwrap();
    assert_eq!((height(&again), &again.tip), (14, &z.tip), "the next start has every block added since");
}

#[test]
fn after_damage_in_the_middle_repair_chain_and_a_peer_bring_the_chain_back() {
    let d = Dir::new("middle"); let f = d.file("zincir.jsonl");
    let mut whole = empty(); grow(&mut whole, &f, 10);
    let text = std::fs::read_to_string(&f).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    std::fs::write(&f, text.replacen(lines[4], &lines[4][9..], 1)).unwrap();
    assert_eq!(start(&f).err().expect("no start").line, 5);
    recover(&f).unwrap();
    let mut z = start(&f).unwrap();
    assert_eq!(height(&z), 4);
    for l in &lines[4..] { let b: Value = serde_json::from_str(l).unwrap(); z.add_block(&b, i64::MAX).unwrap(); append(&f, &b); }
    assert_eq!(start(&f).unwrap().tip, whole.tip);
}

/// GAP: the check at start looks at the form of a line only. A changed character that leaves valid JSON, or a line that is gone, stops the chain
/// there: the node starts lower and the log does not say why. A peer heals it; `recovery-drill.mjs check` finds a missing parent.
#[test]
fn gap_damage_that_is_still_json_is_not_noticed_at_the_start() {
    let d = Dir::new("json"); let f = d.file("zincir.jsonl");
    let mut whole = empty(); grow(&mut whole, &f, 10);
    let text = std::fs::read_to_string(&f).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    for damaged in [text.replacen(lines[4], &lines[4].replacen("aaaa", "abaa", 1), 1), text.replacen(&format!("{}\n", lines[4]), "", 1)] {
        assert_ne!(damaged, text);
        std::fs::write(&f, &damaged).unwrap();
        assert_eq!(check(&f), Ok(Checked::Fine));
        let mut z = start(&f).unwrap();
        assert_eq!(height(&z), 4);
        for l in &lines[4..] { let b: Value = serde_json::from_str(l).unwrap(); z.add_block(&b, i64::MAX).unwrap(); append(&f, &b); }
        assert_eq!(start(&f).unwrap().tip, whole.tip, "healed from a peer");
    }
}

/// The supervisor's backup of a member, put into an empty directory: same chain, same identity, and no vote, because the votes signed after the
/// backup are not in it. The last part shows why: nothing in the old log speaks against a vote that conflicts with a forgotten one.
#[test]
fn a_restored_backup_keeps_chain_and_identity_and_withholds_votes() {
    let (d, b) = (Dir::new("member"), Dir::new("member-backup"));
    let mut z = empty(); grow(&mut z, &d.file("zincir.jsonl"), 10);
    let me = Identity::from_file(&d.file("kimlik.json")).unwrap().address;
    mark_new_identity(&d.0, &me).unwrap();
    let cp = |h: i64, x: char| Checkpoint::new(h, &x.to_string().repeat(64));
    let link = |s: Checkpoint, t: Checkpoint| Link::new("0", s, t);
    let (kept, forgotten) = (link(cp(0, 'a'), cp(10, 'b')), link(cp(10, 'b'), cp(30, 'c')));
    let mut log = VoteLog::open(Some(&d.0), &me, "0", false).0;
    assert!(log.may_vote_from(0) && log.append(&[kept.clone()]));
    copy_node_data(&d.0, &b.0).unwrap();
    assert!(log.append(&[forgotten.clone()]));
    assert!(VoteLog::open(Some(&d.0), &me, "0", false).0.may_vote_from(10), "the node itself goes on after a restart");

    assert_eq!(start(&b.file("zincir.jsonl")).unwrap().tip, z.tip);
    assert_eq!(Identity::from_file(&b.file("kimlik.json")).unwrap().address, me);
    let restored = VoteLog::open(Some(&b.0), &me, "0", false).0;
    assert!(restored.is_waiting() && !restored.may_vote_from(1_000_000) && restored.votes() == [kept]);
    let again = honest_vote("0", restored.votes(), &cp(30, 'd'), &cp(10, 'b')).expect("the log alone allows it");
    assert!(is_slashable(&forgotten, &again));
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

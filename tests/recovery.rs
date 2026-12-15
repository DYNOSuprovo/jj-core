// Whole recovery cases with real blocks (docs/UPGRADING.md, "Recovery drill"): a damaged chain file, a restored backup, a lost identity. The parts are
// tested where they live: chain_file.rs, votelog_rules.rs, rules_source.rs. node::run reads the chain file inline after `chain_file::check`, so `start`
// and `append` below repeat those lines (without the shortcut for verified blocks, which needs RandomX: verified_chain.rs); `the_node_still_loads_and_appends_this_way` fails when they change.
// Run: cargo test --release --test recovery
use jj_core::appends::{Appends, InFile};
use jj_core::chain::{find_work, payouts_sorted, Chain, Config};
use jj_core::chain_file::{check, recover, Checked, Damage, Refused};
use jj_core::finality::{honest_vote, is_slashable, Checkpoint, Link};
use jj_core::services::Identity;
use jj_core::supervisor::copy_node_data;
use jj_core::votelog::{mark_new_identity, VoteLog};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const DIFF: i64 = 1;
const MINER: &str = "302a300506032b6570032100aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "302a300506032b6570032100bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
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
/// node::run: chain_file::check, then every line; what the chain refuses is noted, and worth at most one warning
fn start_on(mut z: Chain, file: &Path) -> Result<(Chain, Option<String>), Damage> {
    check(file)?;
    let mut refused = Refused::default();
    for (n, l) in std::fs::read_to_string(file).unwrap().lines().enumerate() { if let Ok(b) = serde_json::from_str::<Value>(l) {
        if let Err(why) = z.add_block(&b, i64::MAX) { refused.note(n + 1, &b, why, b["onceki"].as_str().and_then(|p| z.height_.get(p).copied()), height(&z)); }
    } }
    let said = refused.warning(height(&z));
    Ok((z, said))
}
fn start(file: &Path) -> Result<Chain, Damage> { start_on(empty(), file).map(|(z, _)| z) }
/// Node::add
fn append(file: &Path, b: &Value) { assert_eq!(Appends::default().add("chain", &mut InFile(file.to_path_buf()), &b.to_string()), None); }
/// mines `n` blocks on z and appends them, as a node does
fn grow(z: &mut Chain, file: &Path, n: usize) { for _ in 0..n { let b = next(z); z.add_block(&b, i64::MAX).unwrap(); append(file, &b); } }
fn height(z: &Chain) -> i64 { z.height_[&z.tip] }

#[test]
fn the_node_still_loads_and_appends_this_way() {
    let node = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/node.rs")).unwrap();
    let mut at = 0;
    for line in ["self.appends.borrow_mut().add(name, &mut crate::appends::InFile(d), &line_.to_string())", "match crate::chain_file::check(f) {",
                 "if let Some(text) = chain_file.as_ref().and_then(|z| std::fs::read_to_string(z).ok()) {",
                 "for (n, line_) in text.lines().enumerate() { if let Ok(b) = serde_json::from_str::<Value>(line_) {", "let taken = match verified.as_mut() { Some(v) => v.add(&mut d.z, n, &b, now_), None => d.z.add_block(&b, now_) };", "if let Err(why) = taken { refused.note(n + 1, &b, why,", "refused.warning(d.height())"] {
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

/// A changed character that leaves valid JSON, or a line that is gone: `check` cannot see it, the chain stops there, and the node says so once.
#[test]
fn damage_that_is_still_json_is_warned_about_until_the_blocks_are_back() {
    let d = Dir::new("json"); let f = d.file("zincir.jsonl");
    let mut whole = empty(); grow(&mut whole, &f, 10);
    let text = std::fs::read_to_string(&f).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let changed = |a: &str, b: &str| text.replacen(lines[4], &lines[4].replacen(a, b, 1), 1);
    for (damaged, first, count) in [(changed("aaaa", "abaa"), "line 5 (height 5)", 6), (changed("\"yukseklik\":5", "\"yukseklik\":9005"), "line 5 (height 5)", 6),
                                    (text.replacen(&format!("{}\n", lines[4]), "", 1), "line 5 (height 6): its parent is not in the file", 5)] {
        assert_ne!(damaged, text);
        std::fs::write(&f, &damaged).unwrap();
        assert_eq!(check(&f), Ok(Checked::Fine));
        let (mut z, said) = start_on(empty(), &f).unwrap();
        let said = said.expect("a warning");
        assert!(height(&z) == 4 && said.contains("WARNING: CHAIN FILE") && said.contains(&format!("{count} stored blocks")) && said.contains(first) && said.contains("ends at height 4"), "{said}");
        for l in &lines[4..] { let b: Value = serde_json::from_str(l).unwrap(); z.add_block(&b, i64::MAX).unwrap(); append(&f, &b); }
        let (z, said) = start_on(empty(), &f).unwrap();
        assert_eq!((&z.tip, said), (&whole.tip, None), "healed from a peer: the old lines are still there, and no start speaks of them again");
    }
}

/// Files of undamaged nodes: side branches, also one whose root is far below the tip, and a block stored twice.
#[test]
fn ordinary_side_branches_never_warn() {
    let d = Dir::new("side"); let f = d.file("zincir.jsonl");
    let short = || Chain::new_(Config::from_rules(&json!({ "stateDepth": 5 }), DIFF));
    let mut z = short();
    grow(&mut z, &f, 3);
    let side = { let mut y = short(); for l in std::fs::read_to_string(&f).unwrap().lines() { y.add_block(&serde_json::from_str(l).unwrap(), i64::MAX).unwrap(); }
        (0..3).map(|_| { let mut b = next(&y); b["kazan"] = json!(OTHER); let p: Map<String, Value> = payouts_sorted(y.state(), &y.config, height(&y) + 1, OTHER, 0).into_iter().map(|(k, v)| (k, json!(v))).collect(); b["odeme"] = p.into();
            b.as_object_mut().unwrap().remove("hash"); find_work(&mut b, None, DIFF, 0, u64::MAX).unwrap(); y.add_block(&b, i64::MAX).unwrap(); b }).collect::<Vec<_>>() };
    grow(&mut z, &f, 1);
    z.add_block(&side[0], i64::MAX).unwrap(); append(&f, &side[0]);               // stored while it was near the tip
    assert_ne!(z.tip, side[0]["hash"].as_str().unwrap());
    grow(&mut z, &f, 19);
    append(&f, &side[0]); append(&f, &side[1]); append(&f, &side[2]);             // a duplicate, a block on a pruned state, and its child
    let (y, said) = start_on(short(), &f).unwrap();
    assert_eq!((height(&y), y.tip, said), (23, z.tip, None));
}

#[test]
fn refused_for_a_normal_reason_is_not_a_warning_even_above_the_tip() {
    let b = |h: &str, p: &str, y: i64| json!({ "hash": h, "onceki": p, "yukseklik": y });
    for why in ["settled", "ignored-branch"] {
        let mut l = Refused::default();
        l.note(7, &b("s1", "known", 51), why, Some(50), 60);
        for i in 2..30 { l.note(6 + i, &b(&format!("s{i}"), &format!("s{}", i - 1), 50 + i as i64), "unknown-parent", None, 60); }      // its descendants, past the tip
        l.note(50, &b("x", "y", 61), "exists", None, 60);
        assert_eq!(l.warning(60), None, "{why}");
        l.note(51, &b("z", "gone", 62), "unknown-parent", None, 60);
        assert!(l.warning(60).unwrap().contains("1 stored blocks are not used, the first at line 51"));
        assert_eq!(l.warning(62), None, "the chain reached that height another way");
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

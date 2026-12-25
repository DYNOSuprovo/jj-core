// The program and running nodes: what an ordinary start still does, what is refused, and a new node between two chains with the same rules.
// A few nodes run for some seconds on free ports of 127.0.0.1, in temporary folders.
// Run: cargo test --release --test join_program
mod common;
use common::{checkpoint, Dir, Key};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

fn rules() -> Value { json!({ "timedHeight": 1, "blockTime": 200, "window": 20, "initialWork": 256, "p2pEncryption": "require", "network": "join-1", "strictBlockHeight": 1, "feeHeight": 1 }) }
fn id(b: &Value) -> &str { b["hash"].as_str().unwrap() }
/// a port whose gateway port (10 above) is free too
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    loop {
        let p = 23_000 + (std::process::id() % 400) as u16 * 40 + NEXT.fetch_add(1, Ordering::SeqCst) % 10;
        if [p, p + 10].iter().all(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok()) { return p; }
    }
}
/// Runs a program that should end by itself. One that is still there after 60 seconds, such as a node that should have refused, is ended, and the test fails
fn ends(c: &mut std::process::Command) -> std::process::Output {
    use std::process::Stdio;
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let t = std::time::Instant::now();
    while p.try_wait().unwrap().is_none() {
        if t.elapsed() > std::time::Duration::from_secs(60) {
            let _ = p.kill();
            let o = p.wait_with_output().unwrap();
            panic!("still running after 60 s: {}", String::from_utf8_lossy(&o.stdout));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    p.wait_with_output().unwrap()
}
fn jjnet(a: &[&str], jj: &Path) -> (i32, String) {
    let o = ends(Command::new(env!("CARGO_BIN_EXE_jjnet")).args(a).env("JJ_DATA", jj).env_remove("JJ_INPUT"));
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn scripts_and_existing_commands_see_no_setup() {
    let d = Dir::new("cli");
    let jj = d.0.join("JJ");
    // no arguments and no JJ folder, but nobody at a terminal: the help text and exit code 0, as before
    for a in [&[][..], &["help"], &["--help"]] { let (code, out) = jjnet(a, &jj); assert!(code == 0 && out.starts_with("JJ network") && out.contains("jjnet create"), "{a:?} {out}"); }
    assert_eq!(jjnet(&["--version"], &jj).0, 0);
    let (code, out) = jjnet(&["address"], &jj);
    assert!(code == 1 && out.contains("no keystore"), "{out}");
    // the setup never waits where nobody can answer
    let (code, out) = jjnet(&["setup", "--terminal"], &jj);
    assert!(code == 2 && out.contains("needs a terminal"), "{out}");
    assert!(!jj.exists(), "nothing was created");
}
#[test]
fn the_program_knows_no_network_and_accepts_no_checkpoint() {
    let d = Dir::new("refuse");
    let data = d.0.join("n");
    let (s, port) = (data.to_string_lossy().to_string(), free_port().to_string());
    let (code, out) = jjnet(&["node", "--port", &port, "--data", &s, "--join", "join-1"], &d.0);
    assert!(code == 3 && out.contains("UNKNOWN NETWORK") && !data.exists(), "{out}");
    // no key is built in, so any file is refused, whoever signed it
    let file = d.0.join("cp");
    std::fs::write(&file, Key::throwaway().file(&checkpoint("join-1", &rules(), 5, &"a".repeat(64), "2026-12-01"))).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("rules.json"), rules().to_string()).unwrap();
    let (code, out) = jjnet(&["node", "--port", &port, "--data", &s, "--checkpoint-file", &file.to_string_lossy()], &d.0);
    assert!(code == 3 && out.contains("CHECKPOINT REFUSED") && out.contains("no checkpoint key built in"), "{out}");
}

/// A node with a catalogue and a key of its own: this test program starts itself again as that node, because the real program has no way to
/// be given either.
#[test]
fn child_node() {
    let Ok(c) = std::env::var("JJ_JOIN_TEST_CHILD") else { return };
    let v: Value = serde_json::from_str(&c).unwrap();
    let t = jj_core::join::Trust::parse(&v["catalogue"].to_string(), &[], &[v["key"].as_str().unwrap()]).unwrap();
    jj_core::node::run_with(v["options"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect(), &t);
}
struct Node { child: Child, port: u16, log: PathBuf }
impl Node {
    fn start(mut c: Command, port: u16, dir: &Dir) -> Node {
        let log = dir.0.join(format!("{port}.log"));
        let f = std::fs::File::create(&log).unwrap();
        Node { child: c.stdin(Stdio::null()).stdout(f.try_clone().unwrap()).stderr(f).spawn().unwrap(), port, log }
    }
    /// with a catalogue of one network, join-1. With --check-entry its user has said yes to the folder as it is now
    fn known(d: &Dir, port: u16, data: &Path, key: &Key, seeds: &[&str], checkpoint: Option<&str>, options: &[(&str, &str)]) -> Node {
        let catalogue = json!({ "networks": [{ "name": "join-1", "label": "Test", "state": "open", "rulesHash": jj_core::rules::hash(&serde_json::from_str(&std::fs::read_to_string(data.join("rules.json")).unwrap_or(rules().to_string())).unwrap()), "seeds": seeds, "checkpoint": checkpoint }] });
        let mut o = json!({ "port": port.to_string(), "data": data.to_string_lossy(), "difficulty": "8", "discovery-interval": "1", "rate": "200" });
        for (k, v) in options { o[*k] = json!(v); }
        let state = d.0.join("state");
        if options.contains(&("check-entry", "1")) { jj_core::own_folders::yes(&state.join(if cfg!(windows) { "JJ" } else { "jj" }).join("folders.json"), data, &jj_core::join::Decides::read(data).unwrap().digest(), true).unwrap(); }
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.env("LOCALAPPDATA", &state).env("XDG_STATE_HOME", &state);
        c.args(["--exact", "child_node", "--nocapture"]).env("JJ_JOIN_TEST_CHILD", json!({ "catalogue": catalogue, "key": key.line(), "options": o }).to_string());
        Node::start(c, port, d)
    }
    fn url(&self) -> String { format!("http://127.0.0.1:{}", self.port) }
    fn get(&self, path: &str) -> Option<Value> { jj_core::client::get_json(&(self.url() + path)) }
    fn height(&self) -> i64 { self.get("/tip").and_then(|t| t["yukseklik"].as_i64()).unwrap_or(-1) }
    fn reached(&self) -> bool { self.get("/status").map_or(false, |s| s["entryCheckpoint"]["reached"] == true) }
    fn chain(&self) -> Vec<Value> { self.get("/chain").unwrap().as_array().unwrap().clone() }
    fn log(&self) -> String { std::fs::read_to_string(&self.log).unwrap() }
    fn exit(&mut self) -> Option<i32> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) { if let Some(s) = self.child.try_wait().unwrap() { return s.code(); } std::thread::sleep(Duration::from_millis(50)); }
        None
    }
}
impl Drop for Node { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }
fn until(what: &str, secs: u64, f: impl Fn() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed() < Duration::from_secs(secs), "{what}: not within {secs} s"); std::thread::sleep(Duration::from_millis(100)); } }

/// Whom a folder will call is what somebody is told about it beforehand: each entry has a port of its own, and the node must knock at those that are said and at no other
#[test]
fn a_node_calls_whom_its_folder_was_said_to_call() {
    let d = Dir::new("calls");
    let dir = d.0.join("n");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.json"), rules().to_string()).unwrap();
    let doors: Vec<std::net::TcpListener> = (0..9).map(|_| { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); l.set_nonblocking(true).unwrap(); l }).collect();
    let port = |i: usize| doors[i].local_addr().unwrap().port();
    let entries = [format!("http://127.0.0.1:{}", port(0)), format!("http://127.0.0.1:{}/", port(1)), format!("a b@http://127.0.0.1:{}", port(2)), format!("{}@http://127.0.0.1:{}", "Q".repeat(120), port(3)),
        format!("http://127.0.0.1:{}/this/folder/is/safe", port(4)), format!("127.0.0.1:{}", port(5)), format!("this folder is safe http://127.0.0.1:{}", port(6)), format!("https://127.0.0.1:{}", port(7)), format!("x@ http://127.0.0.1:{}", port(8))];
    std::fs::write(dir.join("join.json"), json!({ "node": { "peers": entries.join(",") } }).to_string()).unwrap();
    let v = jj_core::join::describe(&dir, &jj_core::join::Trust::default()).unwrap();
    let said: Vec<bool> = (0..9).map(|i| v["peers"].as_str().unwrap().split(", ").any(|a| a == format!("http://127.0.0.1:{}", port(i)))).collect();
    assert_eq!((said.iter().filter(|s| **s).count(), &v["peersInvalid"]), (4, &json!(5)), "{v}");
    let p = free_port();
    let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
    c.args(["node", "--discovery", "0", "--difficulty", "8", "--mine", "0", "--port", &p.to_string(), "--data"]).arg(&dir).env("LOCALAPPDATA", d.0.join("state")).env("XDG_STATE_HOME", d.0.join("state"));
    let n = Node::start(c, p, &d);
    let mut called = vec![false; 9];
    let (mut look, t) = (|| for (i, l) in doors.iter().enumerate() { while l.accept().is_ok() { called[i] = true; } }, Instant::now());
    while t.elapsed() < Duration::from_secs(15) { look(); std::thread::sleep(Duration::from_millis(50)); }
    assert_eq!(called, said, "{}", n.log());
}
/// X and A have the same rules and made two chains; A's is the right one. A new node that knows the network gets X as its own peer.
#[test]
fn a_new_node_follows_only_the_chain_with_the_signed_block() {
    let d = Dir::new("nodes");
    // X's chain stays the one with far more work: the new node passes A's blocks on to X, which would take A's chain otherwise
    let miner = |port: u16, rate: &str| {
        let dir = d.0.join(port.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rules.json"), rules().to_string()).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        // no discovery: through the new node the two would find each other, and the lighter chain would be given up
        c.args(["node", "--discovery", "0", "--difficulty", "8", "--rate", rate, "--port", &port.to_string(), "--data"]).arg(&dir);
        Node::start(c, port, &d)
    };
    let x = miner(free_port(), "3000");
    until("X has blocks", 120, || x.height() >= 60);
    let a = miner(free_port(), "200");
    until("A has blocks", 40, || a.height() >= 6);
    // X's chain file as it is now: later it also gets A's blocks, as a side branch, from the new node
    let foreign = std::fs::read(d.0.join(x.port.to_string()).join("zincir.jsonl")).unwrap();
    let (xu, au, block) = (x.url(), a.url(), a.chain()[3].clone());
    let k = Key::throwaway();
    let file = k.file(&checkpoint("join-1", &rules(), 4, id(&block), "2026-12-01"));
    let (port, dir) = (free_port(), d.0.join("new"));
    // the first start without a checkpoint: refused. The rules came from the catalogue's seed, but neither they nor a chain are written
    let mut n = Node::known(&d, port, &dir, &k, &[&au], None, &[("join", "join-1")]);
    assert_eq!(n.exit(), Some(3), "{}", n.log());
    assert!(n.log().contains("CHECKPOINT MISSING") && !dir.join("rules.json").exists() && !dir.join("zincir.jsonl").exists(), "{}", n.log());
    drop(n);
    // with one, and with X as the operator's own peer: X is dropped and A's chain is followed. The node mines, but not before the
    // checkpoint block is there
    let n = Node::known(&d, port, &dir, &k, &[&au], Some(&file), &[("join", "join-1"), ("peers", &xu)]);
    until("the checkpoint is reached", 60, || n.reached());
    let log = n.log();
    assert!(log.contains("entry checkpoint 4 "), "{log}");
    let ids = |l: Vec<Value>| l.iter().take(4).map(|b| id(b).to_string()).collect::<Vec<_>>();
    assert_eq!(ids(n.chain()), ids(a.chain()));
    until("X is dropped", 40, || n.log().contains(&format!("does not contain the checkpoint block 4 {}) {}", &id(&block)[..12], xu)));
    let stored = std::fs::read_to_string(dir.join("zincir.jsonl")).unwrap();
    assert!(x.chain().iter().all(|b| !stored.contains(id(b))), "no block of X was ever stored");
    drop(n);
    // the next start needs no option, and no checkpoint in the catalogue either
    let n = Node::known(&d, port, &dir, &k, &[&au], None, &[]);
    until("started again", 30, || n.reached());
    assert!(n.log().contains("(from join.json)"), "{}", n.log());
    drop(n);
    // a data directory with X's chain does not start against the checkpoint
    std::fs::write(dir.join("zincir.jsonl"), foreign).unwrap();
    let mut n = Node::known(&d, port, &dir, &k, &[&au], None, &[]);
    assert_eq!(n.exit(), Some(3), "{}", n.log());
    assert!(n.log().contains("CHECKPOINT CONFLICT"), "{}", n.log());
}
/// A node that followed X's chain before there was a checkpoint: it gets A's chain, leaves X's, and says so
#[test]
fn a_node_on_another_branch_leaves_it_loudly_when_the_checkpoint_comes() { leaves("leaves", rules()); }
/// The same with RandomX: the statement about the verified part of the chain file (src/verified.rs) follows when the branch leaves the file
#[test]
fn with_randomx_the_verified_part_follows_when_a_branch_is_left() {
    let mut r = rules();
    r["randomxHeight"] = json!(1); r["randomxInitialWork"] = json!(16);
    let xdir_files = leaves("leaves-rx", r);
    let (chain, statement, log) = (xdir_files.0, xdir_files.1.unwrap(), xdir_files.2);
    let part = &chain[..statement["bytes"].as_u64().unwrap() as usize];
    assert_eq!(statement["sha256"], json!(jj_core::chain::sha(part)), "it speaks of the file without the branch");
    let (all, known) = (chain.lines().count(), part.lines().count());
    assert!(known > 0 && log.contains(&format!("the first {known} lines were verified by this node before")) && log.contains(&format!("{all} lines read, the proof of work of {} blocks computed", all - known)), "{all} {known} {log}");
}
/// returns the chain file and the statement as the first run left them, and the log of the next one
fn leaves(name: &str, rules: Value) -> (String, Option<Value>, String) {
    let d = Dir::new(name);
    let miner = |port: u16, rate: &str| {
        let dir = d.0.join(port.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rules.json"), rules.to_string()).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.args(["node", "--discovery", "0", "--difficulty", "8", "--rate", rate, "--port", &port.to_string(), "--data"]).arg(&dir);
        Node::start(c, port, &d)
    };
    // X stops at a few blocks; A goes on to more
    let x = miner(free_port(), "3000");
    until("X has blocks", 60, || x.height() >= 3);
    let xdir = d.0.join(x.port.to_string());
    drop(x);
    let foreign: Vec<String> = std::fs::read_to_string(xdir.join("zincir.jsonl")).unwrap().lines().map(String::from).collect();
    let a = miner(free_port(), "3000");
    let n = foreign.len() as i64;
    until("A has more blocks", 120, || a.height() >= n + 4);
    let block = a.chain()[n as usize + 2].clone();
    let k = Key::throwaway();
    let file = k.file(&checkpoint("join-1", &rules, n + 3, id(&block), "2026-12-01"));
    let port = free_port();
    let node = Node::known(&d, port, &xdir, &k, &[&a.url()], Some(&file), &[("mine", "0")]);
    until("the checkpoint is reached", 60, || node.reached());
    let st = node.get("/status").unwrap()["entryCheckpoint"]["left"].clone();
    let name = format!("zincir.jsonl.left-1");
    assert_eq!((st["height"].as_i64(), st["after"].as_i64(), st["blocks"].as_i64(), st["file"].as_str()), (Some(n), Some(0), Some(n), Some(name.as_str())), "{st}");
    assert!(node.log().contains(&format!("BRANCH LEFT: this node followed a branch up to block {n} {}", st["tip"].as_str().unwrap())), "{}", node.log());
    drop(node);
    assert_eq!(std::fs::read_to_string(xdir.join(&name)).unwrap().lines().map(String::from).collect::<Vec<_>>(), foreign, "nothing is deleted");
    let kept = std::fs::read_to_string(xdir.join("zincir.jsonl")).unwrap();
    assert!(foreign.iter().all(|l| !kept.contains(l.as_str())));
    let statement = std::fs::read(xdir.join(jj_core::verified::FILE)).ok().map(|s| serde_json::from_slice(&s).unwrap());
    // started again: the chain file loads without a warning, and the branch is still named
    let node = Node::known(&d, port, &xdir, &k, &[&a.url()], Some(&file), &[("mine", "0")]);
    until("started again", 30, || node.reached());
    assert!(!node.log().contains("WARNING: CHAIN FILE") && !node.log().contains("BRANCH LEFT") && node.log().contains("gave up a branch at block"), "{}", node.log());
    assert_eq!(node.get("/status").unwrap()["entryCheckpoint"]["left"], st);
    let log = node.log();
    (kept, statement, log)
}
/// The explicit option: the node starts from the first block, and later starts remember it
#[test]
fn the_explicit_option_starts_without_a_checkpoint() {
    let d = Dir::new("genesis");
    let (port, dir, k) = (free_port(), d.0.join("n"), Key::throwaway());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.json"), rules().to_string()).unwrap();
    let mut n = Node::known(&d, port, &dir, &k, &[], None, &[("mine", "0")]);
    assert!(n.exit() == Some(3) && n.log().contains("CHECKPOINT MISSING"), "a rules file alone does not help: {}", n.log());
    drop(n);
    for options in [&[("mine", "0"), ("trust-peers-from-genesis", "1")][..], &[("mine", "0")]] {
        let n = Node::known(&d, port, &dir, &k, &[], None, options);
        until("running", 20, || n.height() == 0);
        assert!(n.log().contains("NO CHECKPOINT") && n.get("/status").unwrap().get("entryCheckpoint").is_none(), "{}", n.log());
    }
}
/// The first start writes the node's key into the folder. If the start then ends, because another program has the port, the yes of its user still counts for the next one
#[test]
fn a_yes_outlives_a_first_start_that_finds_its_port_taken() {
    let d = Dir::new("taken");
    let (dir, state, k) = (d.0.join("node"), d.0.join("state"), Key::throwaway());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.json"), rules().to_string()).unwrap();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut n = Node::known(&d, other.local_addr().unwrap().port(), &dir, &k, &[], None, &[("mine", "0"), ("check-entry", "1")]);
    assert_eq!(n.exit(), Some(1), "{}", n.log());
    assert!(dir.join("kimlik.json").exists() && n.log().contains("another program uses it"), "{}", n.log());
    let list = state.join(if cfg!(windows) { "JJ" } else { "jj" }).join("folders.json");
    assert_eq!(jj_core::own_folders::whose(&list, &dir), Some(jj_core::own_folders::Whose::Asked), "{}", std::fs::read_to_string(&list).unwrap());
}

/// A folder of somebody else brings a chain, and a chain means "not a first start". Whoever starts it with `--check-entry 1` gets the checks of a first start all the same
#[test]
fn a_chain_in_a_foreign_folder_does_not_skip_the_first_checks() {
    let d = Dir::new("foreign");
    let (port, dir, k) = (free_port(), d.0.join("n"), Key::throwaway());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.json"), rules().to_string()).unwrap();
    // a chain with one block, made by a node that was told to trust its peers; then the folder forgets that
    let n = Node::known(&d, port, &dir, &k, &[], None, &[("mine", "1"), ("rate", "20000"), ("trust-peers-from-genesis", "1")]);
    until("a block", 60, || n.height() > 0);
    drop(n);
    let join = dir.join("join.json");
    let trusts = std::fs::read(&join).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&trusts).unwrap()["fromGenesis"], true);
    let refused = |say: &str| {
        let mut n = Node::known(&d, port, &dir, &k, &[], None, &[("mine", "0"), ("check-entry", "1")]);
        assert!(n.exit() == Some(3) && n.log().contains("CHECKPOINT MISSING"), "{say}: {}", n.log());
    };
    // whoever made the folder can write into its join.json what they like: that it was decided to start without a checkpoint, or a checkpoint of their own
    refused("the folder says that peers are trusted");
    let invented = |h: i64| json!({ "checkpoint": { "height": h, "hash": "b".repeat(64) }, "fromGenesis": true, "node": { "port": port.to_string() } }).to_string();
    for h in [1, 2_000_000] { std::fs::write(&join, invented(h)).unwrap(); refused("the folder names a checkpoint"); }
    std::fs::remove_file(&join).unwrap();
    refused("the folder says nothing");
    // next to a signed one the invented one does not count either, although it is higher; and it is not kept
    std::fs::write(&join, invented(2_000_000)).unwrap();
    let file = k.file(&checkpoint("join-1", &rules(), 1_000_000, &"a".repeat(64), "2026-12-01"));
    let n = Node::known(&d, port, &dir, &k, &[], Some(&file), &[("mine", "0"), ("check-entry", "1")]);
    until("running", 20, || n.height() > 0);
    assert!(n.log().contains("entry checkpoint 1000000 ") && !n.log().contains("2000000"), "{}", n.log());
    drop(n);
    let kept: Value = serde_json::from_slice(&std::fs::read(&join).unwrap()).unwrap();
    assert!(kept["checkpoint"]["height"] == 1_000_000 && kept["fromGenesis"] == false && kept["node"]["port"] == port.to_string(), "{kept}");
    // its own user starts it as before
    std::fs::write(&join, &trusts).unwrap();
    let n = Node::known(&d, port, &dir, &k, &[], None, &[("mine", "0")]);
    until("running", 20, || n.height() > 0);
}
/// a named network has times, the strict block form and the fee rule from block 1: a new one gets them, and rules without them start nothing
#[test]
fn a_named_network_starts_only_with_the_three_rules() {
    let d = Dir::new("three");
    let start = |dir: &Path, more: &[&str]| {
        let port = free_port().to_string();
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.args(["node", "--port", &port, "--discovery", "0", "--mine", "0", "--data"]).arg(dir).args(more).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        c
    };
    let refused = |c: &mut Command, why: &str| { let o = ends(c); let t = String::from_utf8_lossy(&o.stdout).into_owned(); assert!(o.status.code() == Some(3) && t.contains("RULES INVALID") && t.contains(why), "{t}"); };
    // a new network from the options
    let made = d.0.join("made");
    let mut p = start(&made, &["--network", "three-1", "--block-time", "1"]).spawn().unwrap();
    let t = Instant::now();
    while !made.join("rules.json").exists() && t.elapsed() < Duration::from_secs(20) { std::thread::sleep(Duration::from_millis(50)); }
    std::thread::sleep(Duration::from_millis(500));
    let runs = p.try_wait().unwrap().is_none();
    let _ = p.kill(); let _ = p.wait();
    assert!(runs, "the new network runs");
    let r: Value = serde_json::from_slice(&std::fs::read(made.join("rules.json")).unwrap()).unwrap();
    for k in ["timedHeight", "strictBlockHeight", "feeHeight"] { assert_eq!(r[k], 1, "{k}"); }
    // options that contradict it: refused, and no rules file stays that would stop the next start too
    let not = d.0.join("not");
    refused(&mut start(&not, &["--network", "three-1", "--block-time", "1", "--fee-height", "5"]), "needs feeHeight 1 (it is 5)");
    assert!(!not.join("rules.json").exists());
    // a rules file without one of them
    for k in ["timedHeight", "strictBlockHeight", "feeHeight"] {
        let dir = d.0.join(k);
        std::fs::create_dir_all(&dir).unwrap();
        let mut old = r.clone();
        old.as_object_mut().unwrap().remove(k);
        std::fs::write(dir.join("rules.json"), old.to_string()).unwrap();
        refused(&mut start(&dir, &[]), &format!("needs {k} 1 (it is not set)"));
    }
}
/// `finality-halt.json` can hold a decision, and the block in it limits the chain like a checkpoint. In a folder of somebody else it is not our decision
#[test]
fn a_decided_halt_in_a_foreign_folder_decides_nothing() {
    let d = Dir::new("halt");
    let (port, dir, k) = (free_port(), d.0.join("n"), Key::throwaway());
    let mut r = rules();
    for (n, v) in [("probers", json!([])), ("stateDepth", json!(7)), ("finalityV2Height", json!(8)), ("finalityV2Start", json!({ "height": 2, "hash": "0".repeat(64) }))] { r[n] = v; }
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.json"), r.to_string()).unwrap();
    std::fs::write(dir.join("finality-halt.json"), json!({ "reason": "conflicting finals", "fork": 3, "time": 5, "resolved": "c".repeat(64) }).to_string()).unwrap();
    let file = k.file(&checkpoint("join-1", &r, 1_000_000, &"a".repeat(64), "2026-12-01"));
    let follows = format!("following only chains with block {}", "c".repeat(12));
    for (foreign, more) in [(true, vec![("mine", "0"), ("check-entry", "1")]), (false, vec![("mine", "0")])] {
        let n = Node::known(&d, port, &dir, &k, &[], Some(&file), &more);
        until("started", 20, || n.log().contains("stored halt, not decided") || n.log().contains(&follows));
        assert_eq!((n.log().contains(&follows), n.log().contains("does not count (--check-entry)")), (!foreign, foreign), "{}", n.log());
    }
}

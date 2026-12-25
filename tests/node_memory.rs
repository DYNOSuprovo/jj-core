// How much memory a whole node uses on Linux, by the length of its chain. Run by hand: .github/workflows/by-hand.yml (docs/LONG-RUNS.md), or
//   cargo test --release --test node_memory -- --ignored --nocapture
// It makes chains with 5 finality members and one prober, starts the real program on each, and reads /proc. One worker thread of the test, no peers, no mining.
#![cfg(target_os = "linux")]
mod common;
use jj_core::chain::{find_work, payouts_sorted, sha, Chain, Config};
use jj_core::finality::{self as fin, Link, Vote};
use jj_core::wallet::{account_from_seed, Account};
use jj_core::{probes, rules};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

fn key(name: &str) -> Account { account_from_seed(hex::decode(sha(&format!("JJ TEST SEED {}", name))).unwrap().try_into().unwrap()) }

/// A chain of `blocks` blocks: one record of the prober every 15 blocks, and with `votes` a vote of every member in every block from 41 on.
/// The last 10 blocks have RandomX (with the least work), so that the node has its cache in memory as a real one has.
fn make(dir: &Path, blocks: i64, votes: bool) {
    let (miner, p) = (key("miner"), key("prober-1"));
    let who: Vec<Account> = (1..=5).map(|i| key(&format!("member-{}", i))).collect();
    let mut nodes: Vec<String> = who.iter().map(|a| a.address.clone()).collect();
    nodes.sort();          // the order a record wants
    let mut k = json!({ "timedHeight": 1, "blockTime": 60_000, "window": 20, "initialWork": 16, "scoreHeight": 1, "feeHeight": 1, "proberSetHeight": 1, "proberRecordHeight": 1, "strictBlockHeight": 1,
        "probers": [p.address], "randomxHeight": blocks - 9, "randomxInitialWork": 1, "difficulty": 1 });
    if votes { k["finalityV2Height"] = json!(41); k["finalityV2Start"] = json!({ "height": 40, "hash": "0".repeat(64) }); }
    let mut z = Chain::new_(Config::from_rules(&k, 1));
    let mut file = std::io::BufWriter::new(std::fs::File::create(dir.join("zincir.jsonl")).unwrap());
    let (mut seq, mut time) = (0i64, now_ms() - blocks * 60_000);
    for h in 1..=blocks {
        time += 60_000;
        let mut txs: Vec<Value> = Vec::new();
        // a record in every one of the first blocks, so that all are members at 40; then one round every 15 blocks
        if h <= 12 || h % 15 == 0 {
            let first = seq == 0;
            let known: &[String] = if first { &[] } else { &nodes };
            let good = 0x80u8;          // message test good, nothing else tested
            let (old, new): (String, String) = if first { (String::new(), nodes.iter().map(|n| format!("{}{:02x}", n, good)).collect()) } else { (nodes.iter().map(|_| format!("{:02x}", good)).collect(), String::new()) };
            txs.push(p.signed(vec![("tur", json!("denemeler")), ("gon", json!(p.address)), ("liste", json!(probes::list_digest(known.iter()))), ("sonuc", json!(old)), ("yeni", json!(new)), ("sira", json!(seq))]));
            seq += 1;
        }
        let parent = z.tip.clone();
        let paid: Map<String, Value> = payouts_sorted(&z.states[&parent], &z.config, h, &miner.address, 0).into_iter().map(|(a, m)| (a, json!(m))).collect();
        let mut b = json!({ "yukseklik": h, "onceki": parent, "kazan": miner.address, "zorluk": 1, "txler": txs, "odeme": paid, "nonce": 0, "zaman": time, "is": z.next_work(&parent) as i64 });
        if votes && h > 41 {
            let f = z.finality_v2(&parent).unwrap();
            let l = Link::new(&z.root, f.branch.highest_justified(), f.branch.tip.clone());
            let text = l.text();
            b["oylar"] = who.iter().map(|a| fin::vote_record(&Vote { voter: a.address.clone(), sig: a.sign_(text.as_bytes()), link: l.clone() })).collect();
        }
        let work = b["is"].as_i64();
        if z.rx_on(h) { z.rx_find(&mut b, work.unwrap(), 0, 1 << 32).unwrap(); } else { find_work(&mut b, work, 1, 0, u64::MAX).unwrap(); }
        // the start checkpoint: a real network reads its hash from the chain
        if votes && h == 40 { z.config.finality_v2_start.as_mut().unwrap().1 = b["hash"].as_str().unwrap().into(); k["finalityV2Start"]["hash"] = b["hash"].clone(); }
        z.add_block(&b, i64::MAX).unwrap_or_else(|e| panic!("block {}: {}", h, e));
        writeln!(file, "{}", b).unwrap();
    }
    if votes { assert!(z.finality_v2_tip().unwrap().branch.highest_final().height > blocks - 5, "no finality in the chain"); }
    std::fs::write(dir.join("rules.json"), rules::canonical(&k)).unwrap();
}
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 }
fn memory(pid: u32, what: &str) -> i64 {
    let s = std::fs::read_to_string(format!("/proc/{}/status", pid)).unwrap_or_default();
    s.lines().find(|l| l.starts_with(what)).and_then(|l| l.split_whitespace().nth(1)).and_then(|n| n.parse().ok()).unwrap_or(-1) / 1024
}
fn height(port: u16) -> Option<i64> {
    let o = std::process::Command::new("curl").args(["-s", "-m", "5", &format!("http://127.0.0.1:{}/tip", port)]).output().ok()?;
    serde_json::from_slice::<Value>(&o.stdout).ok()?["yukseklik"].as_i64()
}

#[test]
#[ignore]
fn sweep_memory_of_a_whole_node() {
    println!("| Chain | File | Start with a full check | Memory after the start | after 1 minute | Highest | Second start | Memory |\n|---|---|---|---|---|---|---|---|");
    for (blocks, votes) in [(2_000i64, false), (20_000, false), (100_000, false), (20_000, true)] {
        let dir = std::env::temp_dir().join(format!("jj-memory-{}-{}-{}", std::process::id(), blocks, votes));
        std::fs::create_dir_all(&dir).unwrap();
        make(&dir, blocks, votes);
        let mb = std::fs::metadata(dir.join("zincir.jsonl")).unwrap().len() / 1_000_000;
        let start = || {
            let log = std::fs::File::create(dir.join("log.txt")).unwrap();
            let t = Instant::now();
            let port = common::node_port();
            let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["node", "--port", &port.to_string(), "--mine", "0", "--data"]).arg(&dir).stdin(std::process::Stdio::null()).stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap();
            while height(port) != Some(blocks) {
                let ended = c.try_wait().unwrap();
                if ended.is_some() || t.elapsed() > Duration::from_secs(1500) { let _ = c.kill(); panic!("{:?}: {}", ended, std::fs::read_to_string(dir.join("log.txt")).unwrap()); }
                std::thread::sleep(Duration::from_millis(200));
            }
            (c, t.elapsed())
        };
        let (mut c, t1) = start();
        let now = memory(c.id(), "VmRSS");
        std::thread::sleep(Duration::from_secs(60));
        let (later, top) = (memory(c.id(), "VmRSS"), memory(c.id(), "VmHWM"));
        // an orderly stop, as systemd does it
        let _ = std::process::Command::new("kill").arg(c.id().to_string()).status();
        let _ = c.wait();
        let (mut c, t2) = start();
        println!("| {} blocks, 5 nodes{} | {} MB | {:.1} s | {} MB | {} MB | {} MB | {:.1} s | {} MB |", blocks, if votes { ", votes" } else { "" }, mb, t1.as_secs_f64(), now, later, top, t2.as_secs_f64(), memory(c.id(), "VmRSS"));
        let _ = c.kill();
        let _ = c.wait();
        assert!(later > 0 && later < 1500, "{} MB after a minute", later);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

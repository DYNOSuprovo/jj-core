//! Verifies a chain file (zincir.jsonl) from start to end and writes the resulting state as JSON.
//! Usage: verify-chain <chain.jsonl> <rules.json> <output.json> [difficulty=16]
use jj_core::chain::{Config, Chain};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 4 { eprintln!("usage: verify-chain <chain.jsonl> <rules.json> <output.json> [difficulty]"); std::process::exit(2); }
    let difficulty: i64 = a.get(4).and_then(|x| x.parse().ok()).unwrap_or(16);
    let rules: Value = serde_json::from_str(&std::fs::read_to_string(&a[2]).expect("could not read rules")).expect("rules are broken");
    let mut config = Config::from_rules(&rules, difficulty);
    if let Err(e) = config.check_params() { eprintln!("rules invalid: {}", e); std::process::exit(2); }
    config.state_depth = Some(1_000_000_000);       // states are never pruned, so forks get verified too
    let mut z = Chain::new_(config);
    let file_ = std::fs::read_to_string(&a[1]).expect("could not read chain");
    let t0 = Instant::now();
    let (mut accept, mut ret): (u64, BTreeMap<String, u64>) = (0, BTreeMap::new());
    for line_ in file_.lines() {
        if line_.is_empty() { continue; }
        let b: Value = match serde_json::from_str(line_) { Ok(b) => b, Err(_) => { *ret.entry("bad-line".into()).or_insert(0) += 1; continue; } };
        match z.add_block(&b, i64::MAX) { Ok(()) => accept += 1, Err(n) => *ret.entry(n.to_string()).or_insert(0) += 1 }
    }
    let ms = t0.elapsed().as_millis();
    let d = z.state();
    let output = json!({
        "tepe": z.tip, "yukseklik": z.height_[&z.tip], "toplamIs": z.work[&z.tip], "kabul": accept, "ret": ret,
        "arz": d.supply, "bakiye": d.balance, "sira": d.seq, "odulAdres": d.reward_address, "puan": jj_core::chain::all_scores(d, &z.config),
        "isimler": d.names.iter().map(|(k, v)| (k.clone(), json!({ "sahip": v.owner, "bitis": v.expiry }))).collect::<BTreeMap<_, _>>(),
    });
    std::fs::write(&a[3], serde_json::to_string(&output).unwrap()).expect("could not write output");
    println!("rust: {} blocks accepted, rejected {:?}, height {}, {} ms", accept, ret, z.height_[&z.tip], ms);
}

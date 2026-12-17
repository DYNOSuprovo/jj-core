//! Verifies a chain file (zincir.jsonl) from start to end and writes the resulting state as JSON.
//! Usage: verify-chain <chain.jsonl> <rules.json> <output.json> [difficulty] [--finality-v2-height H [--finality-v2-start S]]
//! difficulty: only for rules without the key `difficulty` (16 if neither says it).
//! `--finality-v2-height H` is a rehearsal: it sets `finalityV2Height` = H in the rules before loading (H may lie in the past), and
//! `finalityV2Start` to the file's block at height S (default H - 1; of several blocks at S, the one of the chain without finality v2),
//! and `strictBlockHeight` to H unless it is already lower, so every existing block is checked with finality v2 on from H; the output then has a `finalityV2` part (start block, the first
//! epoch's members, highest justified and final).
use jj_core::chain::{Config, Chain};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Instant;

/// hash of the block at `height` on the chain the file ends with, loaded without finality v2
fn block_at(file: &str, rules: &Value, difficulty: i64, height: i64) -> Option<String> {
    let mut r = rules.clone();
    for k in ["finalityV2Height", "finalityV2Start", "bondHeight"] { r.as_object_mut()?.remove(k); }
    let mut z = Chain::new_(Config::from_rules(&r, difficulty));
    for line in std::fs::read_to_string(file).ok()?.lines() { if let Ok(b) = serde_json::from_str::<Value>(line) { let _ = z.add_block(&b, i64::MAX); } }
    use jj_core::finality::BlockTree;
    z.ancestor_at(&z.tip, height).filter(|_| height > 0)
}

fn main() {
    let mut a: Vec<String> = std::env::args().collect();
    let rehearsal: Option<i64> = a.iter().position(|x| x == "--finality-v2-height").map(|i| {
        let h = a.get(i + 1).and_then(|x| x.parse().ok()).unwrap_or_else(|| { eprintln!("--finality-v2-height needs a height"); std::process::exit(2) });
        a.drain(i..i + 2);
        h
    });
    let start: Option<i64> = a.iter().position(|x| x == "--finality-v2-start").map(|i| {
        let h = a.get(i + 1).and_then(|x| x.parse().ok()).unwrap_or_else(|| { eprintln!("--finality-v2-start needs a height"); std::process::exit(2) });
        a.drain(i..i + 2);
        h
    });
    if a.len() < 4 { eprintln!("usage: verify-chain <chain.jsonl> <rules.json> <output.json> [difficulty]"); std::process::exit(2); }
    let mut rules: Value = serde_json::from_str(&std::fs::read_to_string(&a[2]).expect("could not read rules")).expect("rules are broken");
    let difficulty = Config::start_difficulty(&rules, a.get(4).and_then(|x| x.parse().ok())).unwrap_or_else(|e| { eprintln!("rules invalid: {}", e); std::process::exit(2) });
    if let Some(h) = rehearsal {
        rules["finalityV2Height"] = h.into();
        if !rules["strictBlockHeight"].as_i64().map_or(false, |s| s != 0 && s <= h) { rules["strictBlockHeight"] = h.into(); }          // check_params needs it
        if h > 1 {
            let s = start.unwrap_or(h - 1);
            let hash = block_at(&a[1], &rules, difficulty, s).unwrap_or_else(|| { eprintln!("the chain has no block at height {}", s); std::process::exit(2) });
            rules["finalityV2Start"] = json!({ "height": s, "hash": hash });
        }
    }
    let mut config = Config::from_rules(&rules, difficulty);
    if let Err(e) = config.check_params() { eprintln!("rules invalid: {}", e); std::process::exit(2); }
    config.state_depth = Some(1_000_000_000);       // states are never pruned, so forks get verified too; each costs what its block changed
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
    let kilit2 = z.finality_v2_tip().map(|f| json!({
        "start": f.branch.start.height, "startHash": f.branch.start.hash, "members": f.sets.init.0.iter().collect::<Vec<_>>(),
        "justified": f.branch.highest_justified().height, "final": f.branch.highest_final().height,
    }));
    let output = json!({
        "tepe": z.tip, "yukseklik": z.height_at(&z.tip), "toplamIs": z.work_at(&z.tip), "kabul": accept, "ret": ret,
        "arz": d.supply, "bakiye": d.balance.json(), "sira": d.seq.json(), "odulAdres": d.reward_address.json(), "puan": jj_core::chain::all_scores(d, &z.config),
        "isimler": d.names.iter().map(|(k, v)| (k, json!({ "sahip": v.owner, "bitis": v.expiry }))).collect::<BTreeMap<_, _>>(),
    });
    let mut output = output;
    if z.config.bond_height.is_some() { output["bonds"] = d.bonds.0.iter().map(|(a, b)| (a, json!({ "amount": b.amount, "since": b.since, "until": b.until }))).collect::<BTreeMap<_, _>>().into_iter().collect(); }
    if z.config.swap_height.is_some() { output["swaps"] = d.swaps.iter().map(|(id, l)| (id.to_string(), json!({ "from": l.from, "to": l.to, "amount": l.amount, "hash": l.hash, "height": l.height, "time": l.time, "returns": l.returns }))).collect(); }
    if rehearsal.is_some() { output["finalityV2"] = kilit2.unwrap_or(Value::Null); }
    std::fs::write(&a[3], serde_json::to_string(&output).unwrap()).expect("could not write output");
    println!("rust: {} blocks accepted, rejected {:?}, height {}, {} ms", accept, ret, z.height_at(&z.tip), ms);
    if let Some(f) = z.finality_v2_tip() {
        println!("finality v2 rehearsal: start block {} ({}), first epoch members {}, highest justified {}, highest final {}",
            f.branch.start.height, &f.branch.start.hash[..12.min(f.branch.start.hash.len())], f.sets.init.len(), f.branch.highest_justified().height, f.branch.highest_final().height);
    }
}

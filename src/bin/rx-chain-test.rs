//! Test of the RandomX block rule (test chain, does not touch the live network). For both versions:
//! 5 blocks are mined with the old method, then 35 with RandomX; a second node verifies them all; forged blocks must be rejected.
//! Usage: rx-chain-test
use jj_core::randomx::{work_value, commitment, Light};
use jj_core::chain::{block_hash, find_work, rx_blob, rx_enough, Config, Chain, RX_NONCE_OFFSET};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::Instant;

const MINER: &str = "302a300506032b65700321001111111111111111111111111111111111111111111111111111111111111111";
const T0: i64 = 1_800_000_000_000;

struct Counter { ok_: u32, remaining: u32 }
impl Counter {
    fn check(&mut self, name: &str, condition: bool, extra: &str) {
        if condition { self.ok_ += 1; println!("  ok    {}", name); } else { self.remaining += 1; println!("  FAIL  {}  -> {}", name, extra); }
    }
}
fn config(version: i64) -> Config {
    Config { difficulty: 4, timed_height: Some(1), initial_work: Some(64.0), block_time: Some(60_000.0), window: Some(20), randomx_height: Some(6), randomx_version: version, randomx_epoch: Some(8), randomx_lag: Some(2), randomx_initial_work: Some(8.0), ..Default::default() }
}
fn decision(z: &mut Chain, b: &Value, now_: i64) -> String {
    match z.add_block(b, now_) { Ok(()) => "accepted".into(), Err(n) => n.to_string() }
}
/// changes the block's nonce and rewrites its identity (hash)
fn put_nonce(b: &mut Value, n: Value) {
    b["nonce"] = n;
    let h = block_hash(b);
    b["hash"] = h.into();
}

fn main() {
    let mut s = Counter { ok_: 0, remaining: 0 };
    let o = Light::new_(b"test key 000", true).map(|mut m| m.hash_(b"This is a test")).expect("could not build machine");
    s.check("commitment matches the official sample value (the library's Commitment test)", hex::encode(commitment(b"This is a test", &o)) == "133be717399046b03ae82ce8ddd9d1ee4d3ea7fca03a50dec09b6848cbb98e18", "");

    for version in [1i64, 2] {
        let v2 = version == 2;
        println!("\nRandomX v{}", version);
        // --- A mines
        let t = Instant::now();
        let mut a = Chain::new_(config(version));
        let mut blocks: Vec<Value> = Vec::new();
        let mut keys_: BTreeSet<String> = BTreeSet::new();
        let mut all_ = true;
        for n in 1..=40i64 {
            if a.rx_on(n) { keys_.insert(hex::encode(a.rx_key(&a.tip, n).unwrap())); }
            let b = a.decode_(MINER, 50, T0 + n * 60_000);
            if a.add_block(&b, T0 + n * 60_000).is_err() { all_ = false; }
            blocks.push(b);
        }
        let duration = t.elapsed().as_secs_f64();
        s.check(&format!("40 blocks mined and accepted (5 old method, 35 RandomX; {:.1} s)", duration), all_ && a.height_at(&a.tip) == 40, "");
        s.check("required work resets at the switch to RandomX (64 with the old method, 8 with RandomX)", blocks[4]["is"] == json!(64) && blocks[5]["is"] == json!(8), &format!("{} {}", blocks[4]["is"], blocks[5]["is"]));
        s.check("key changes every 8 blocks (5 distinct keys in 35 blocks)", keys_.len() == 5, &keys_.len().to_string());
        a.rx_release();

        // --- B verifies
        let mut chain_b = Chain::new_(config(version));
        let accept = blocks.iter().enumerate().filter(|(i, b)| chain_b.add_block(b, T0 + (*i as i64 + 1) * 60_000).is_ok()).count();
        s.check("second node verified all 40 blocks, same tip", accept == 40 && chain_b.tip == a.tip, &accept.to_string());
        chain_b.rx_release();

        // --- as xmrig sees it: job blob is 76 bytes, nonce at byte 39; value = last 8 bytes of the hash (little-endian) < target
        let mut woken = 0;
        for b in &blocks[5..] {
            let (h, prev, work) = (b["yukseklik"].as_i64().unwrap(), b["onceki"].as_str().unwrap(), b["is"].as_i64().unwrap());
            let mut data = rx_blob(b, v2, 0);                                   // what the pool gives the miner: nonce slot empty
            data[RX_NONCE_OFFSET..RX_NONCE_OFFSET + 4].copy_from_slice(&(b["nonce"].as_u64().unwrap() as u32).to_le_bytes());   // what the miner writes
            let value = a.rx_value(&a.rx_key(prev, h).unwrap(), &data, v2);
            let (last8, target) = (u64::from_le_bytes(value[24..32].try_into().unwrap()), u64::MAX / work as u64);
            if last8 <= target { woken += 1; }
        }
        s.check("the 35 mined blocks also pass xmrig's target comparison", woken == 35, &woken.to_string());
        a.rx_release();

        // --- forged blocks: block 21 on top of a 20-block node
        let mut d = Chain::new_(config(version));
        for (i, b) in blocks[..20].iter().enumerate() { d.add_block(b, T0 + (i as i64 + 1) * 60_000).unwrap(); }
        let now_ = T0 + 21 * 60_000;
        let (candidate, work) = d.candidate(MINER, 50, now_);
        let work = work.unwrap();
        let correct = d.rx_key(&d.tip, 21).unwrap();
        let valid_for = |d: &Chain, b: &Value, n: u32| rx_enough(&d.rx_value(&correct, &rx_blob(b, v2, n), v2), work);

        let mut b1 = candidate.clone();
        let n1 = (0u32..).find(|&n| !valid_for(&d, &candidate, n)).unwrap();
        put_nonce(&mut b1, n1.into());
        s.check("block with a nonce that fails proof of work is rejected", decision(&mut d, &b1, now_) == "bad-pow", "");

        let mut b2 = candidate.clone();
        let mut n2 = 0u64;
        loop { find_work(&mut b2, Some(work), 4, n2, u64::MAX); n2 = b2["nonce"].as_u64().unwrap(); if !valid_for(&d, &candidate, n2 as u32) { break; } n2 += 1; }
        s.check("block mined with the old method (SHA-256) is rejected at RandomX height", decision(&mut d, &b2, now_) == "bad-pow", "");

        let mut wrong_version = Light::new_(&correct, !v2).unwrap();
        let n3 = (0u32..).find(|&n| rx_enough(&work_value(&mut wrong_version, &rx_blob(&candidate, !v2, n), !v2), work) && !valid_for(&d, &candidate, n)).unwrap();
        drop(wrong_version);
        let mut b3 = candidate.clone();
        put_nonce(&mut b3, n3.into());
        s.check(&format!("block mined with the other version (v{}) is rejected", if v2 { 1 } else { 2 }), decision(&mut d, &b3, now_) == "bad-pow", "");

        let old_key = d.rx_key(&blocks[9]["onceki"].as_str().unwrap().to_string(), 10).unwrap();      // key of block 10 (the initial key)
        let mut wrong = Light::new_(&old_key, v2).unwrap();
        let n4 = (0u32..).find(|&n| rx_enough(&work_value(&mut wrong, &rx_blob(&candidate, v2, n), v2), work) && !valid_for(&d, &candidate, n)).unwrap();
        drop(wrong);
        let mut b4 = candidate.clone();
        put_nonce(&mut b4, n4.into());
        s.check("block mined with an old key is rejected", old_key != correct && decision(&mut d, &b4, now_) == "bad-pow", "");

        let (mut b5, mut b6) = (candidate.clone(), candidate.clone());
        put_nonce(&mut b5, json!(4_294_967_296u64));
        put_nonce(&mut b6, json!("5"));
        s.check("block whose nonce does not fit 32 bits or is not a number is rejected", decision(&mut d, &b5, now_) == "rules" && decision(&mut d, &b6, now_) == "rules", "");

        let good = d.decode_(MINER, 50, now_);
        s.check("properly mined block 21 is accepted", decision(&mut d, &good, now_) == "accepted", "");
    }
    println!("\n{} ok, {} failed", s.ok_, s.remaining);
    std::process::exit(if s.remaining > 0 { 1 } else { 0 });
}

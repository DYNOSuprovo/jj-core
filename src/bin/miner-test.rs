//! Test miner: connects to the work endpoint the way xmrig does and mines. It does NOT know the chain rules; it only follows the steps
//! in the xmrig source (Client.cpp, Job.cpp, CpuWorker.cpp): login, get job, write the nonce at byte 39, RandomX hash
//! (commitment on rx/2), compare the last 8 bytes of the hash with the target, submit the result. It is NOT the real xmrig.
//! Usage: miner-test [127.0.0.1:7833] [block count=12] [login name (reward address)=test]
use jj_core::randomx::{commitment, Light};
use serde_json::{json, Value};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

struct Work { no: String, data: Vec<u8>, seed: Vec<u8>, target: u64, height: u64, v2: bool, algo: String }
fn decode_work(j: &Value) -> Option<Work> {
    let target = hex::decode(j["target"].as_str()?).ok()?;
    let algo = j["algo"].as_str()?.to_string();
    Some(Work { no: j["job_id"].as_str()?.to_string(), data: hex::decode(j["blob"].as_str()?).ok()?, seed: hex::decode(j["seed_hash"].as_str()?).ok()?, target: u64::from_le_bytes(target.try_into().ok()?), height: j["height"].as_u64()?, v2: algo == "rx/2", algo })
}
struct Line { b: TcpStream, buffer: Vec<u8> }
impl Line {
    fn send_(&mut self, v: Value) { self.b.write_all(format!("{}\n", v).as_bytes()).expect("write failed"); }
    /// reads pending lines (waits up to `wait_`)
    fn lines_(&mut self, wait_: Duration) -> Vec<Value> {
        let _ = self.b.set_read_timeout(Some(wait_));
        let mut read_bytes = [0u8; 4096];
        match self.b.read(&mut read_bytes) {
            Ok(0) => panic!("endpoint closed the connection"),
            Ok(n) => self.buffer.extend_from_slice(&read_bytes[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
            Err(e) => panic!("read failed: {}", e),
        }
        let mut o = Vec::new();
        while let Some(place) = self.buffer.iter().position(|&c| c == b'\n') {
            let line_: Vec<u8> = self.buffer.drain(..=place).collect();
            if let Ok(v) = serde_json::from_slice(&line_) { o.push(v); }
        }
        o
    }
    /// waits for the response to request `id`; a new job notification arriving meanwhile is stored in `work`
    fn response(&mut self, id: u64, work: &mut Option<Work>) -> Value {
        let t = Instant::now();
        loop {
            // every line of one read is handled: the node writes the reply and the next job notification back to back, and both
            // often arrive in one read. Returning at the reply used to drop the job that came with it, and the node, having
            // announced that job once, did not send it again (the "no new job" failures, #40).
            let mut reply = None;
            for v in self.lines_(Duration::from_millis(200)) {
                if v["method"] == "job" { if let Some(y) = decode_work(&v["params"]) { *work = Some(y); } }
                else if v["id"] == json!(id) { reply = Some(v); }
            }
            if let Some(v) = reply { return v; }
            if t.elapsed() > Duration::from_secs(20) { panic!("no response"); }
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let address = a.get(1).cloned().unwrap_or_else(|| "127.0.0.1:7833".into());
    let wanted: u64 = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(12);
    let login_name = a.get(3).cloned().unwrap_or_else(|| "test".into());
    let (mut ok_, mut remaining) = (0u32, 0u32);
    let mut check = |name: String, condition: bool| { if condition { ok_ += 1; println!("  ok     {}", name); } else { remaining += 1; println!("  FAIL   {}", name); } };

    let mut line = Line { b: TcpStream::connect(&address).expect("could not connect to endpoint"), buffer: Vec::new() };
    let mut work: Option<Work> = None;
    line.send_(json!({ "id": 1, "jsonrpc": "2.0", "method": "login", "params": { "login": login_name, "pass": "x", "agent": "jj-test-miner/0.1", "algo": ["rx/0", "rx/2"] } }));
    let entry_ = line.response(1, &mut work);
    let session = entry_["result"]["id"].as_str().unwrap_or("").to_string();
    work = decode_work(&entry_["result"]["job"]);
    check(format!("logged in, first job received (data {} bytes, key {} bytes, {})", work.as_ref().map(|i| i.data.len()).unwrap_or(0), work.as_ref().map(|i| i.seed.len()).unwrap_or(0), work.as_ref().map(|i| i.algo.clone()).unwrap_or_default()),
        !session.is_empty() && work.as_ref().map(|i| i.data.len() >= 43 && i.data.len() < 408 && i.seed.len() == 32 && i.data[39..43] == [0, 0, 0, 0]).unwrap_or(false));

    let (mut seq, mut found, mut tried, mut keys_) = (1u64, 0u64, 0u64, 0u64);
    let mut machine: Option<(Vec<u8>, bool, Light)> = None;
    let (mut cheat_tried, mut old_work): (bool, Option<String>) = (false, None);
    let t0 = Instant::now();
    while found < wanted {
        let i = work.take().expect("no job");
        if machine.as_ref().map(|(t, v, _)| *t != i.seed || *v != i.v2).unwrap_or(true) {
            drop(machine.take());                                              // free the old one first (256 MB)
            machine = Some((i.seed.clone(), i.v2, Light::new_(&i.seed, i.v2).expect("could not build machine")));
            keys_ += 1;
        }
        let m = &mut machine.as_mut().unwrap().2;
        let mut data = i.data.clone();
        let value = |m: &mut Light, data: &[u8]| { let o = m.hash_(data); let o = if i.v2 { commitment(data, &o) } else { o }; (u64::from_le_bytes(o[24..32].try_into().unwrap()), o) };

        // once: send a result that misses the target and one for a stale job; both must be rejected
        let mut new_during_cheat: Option<Work> = None;     // a job notification arriving during the two rejected submits is kept
        if found == 2 && !cheat_tried {
            cheat_tried = true;
            let bad = (0u32..).find(|n| { data[39..43].copy_from_slice(&n.to_le_bytes()); value(m, &data).0 >= i.target }).unwrap();
            seq += 1;
            line.send_(json!({ "id": seq, "jsonrpc": "2.0", "method": "submit", "params": { "id": session, "job_id": i.no, "nonce": hex::encode(bad.to_le_bytes()), "result": hex::encode(value(m, &data).1), "algo": i.algo } }));
            let c = line.response(seq, &mut new_during_cheat);
            check(format!("result missing the target rejected (\"{}\")", c["error"]["message"].as_str().unwrap_or("")), c["error"]["message"] == "Low difficulty share");
            if let Some(old) = &old_work {
                seq += 1;
                line.send_(json!({ "id": seq, "jsonrpc": "2.0", "method": "submit", "params": { "id": session, "job_id": old, "nonce": "00000000", "result": "00", "algo": i.algo } }));
                let c = line.response(seq, &mut new_during_cheat);
                check(format!("result for a stale job rejected (\"{}\")", c["error"]["message"].as_str().unwrap_or("")), c["error"].is_object());
            }
        }

        if let Some(w) = new_during_cheat { work = Some(w); continue; }      // a newer job came during the rejected submits: mine that one
        let mut new_: Option<Work> = None;
        let mut nonce = 0u32;
        let was_found = loop {
            data[39..43].copy_from_slice(&nonce.to_le_bytes());
            let (last8, hash_) = value(m, &data);
            tried += 1;
            if last8 < i.target { break Some(hash_); }
            nonce += 1;
            if nonce % 16 == 0 {                                              // has new work arrived meanwhile
                for v in line.lines_(Duration::from_millis(1)) { if v["method"] == "job" { new_ = decode_work(&v["params"]); } }
                if new_.is_some() { break None; }
            }
        };
        match was_found {
            None => work = new_,
            Some(hash_) => {
                seq += 1;
                line.send_(json!({ "id": seq, "jsonrpc": "2.0", "method": "submit", "params": { "id": session, "job_id": i.no, "nonce": hex::encode(nonce.to_le_bytes()), "result": hex::encode(hash_), "algo": i.algo } }));
                let c = line.response(seq, &mut work);
                if c["result"]["status"] == "OK" { found += 1; old_work = Some(i.no.clone()); println!("  block {} found and accepted (nonce {})", i.height, nonce); }
                else if c["error"]["message"] == "Block expired" { println!("  another miner was first for block {}", i.height); }       // normal with several miners
                else { check(format!("block {} result should have been accepted, rejected: {}", i.height, c["error"]["message"]), false); }
                let t = Instant::now();
                while work.is_none() {                                           // after acceptance a new job notification is expected
                    for v in line.lines_(Duration::from_millis(200)) { if v["method"] == "job" { work = decode_work(&v["params"]); } }
                    if t.elapsed() > Duration::from_secs(10) { panic!("no new job"); }
                }
            }
        }
    }
    let duration = t0.elapsed().as_secs_f64();
    check(format!("{} blocks mined ({:.1} s, {} tries, {:.0} hashes per second, {} distinct keys)", found, duration, tried, tried as f64 / duration, keys_), found == wanted);
    seq += 1;
    line.send_(json!({ "id": seq, "jsonrpc": "2.0", "method": "keepalived", "params": { "id": session } }));
    check("keepalive answered".into(), line.response(seq, &mut work)["result"]["status"] == "KEEPALIVED");
    println!("\n{} ok, {} failed", ok_, remaining);
    std::process::exit(if remaining > 0 { 1 } else { 0 });
}

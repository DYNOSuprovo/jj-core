//! Work endpoint: hands out RandomX work in the protocol xmrig (the Monero miner) speaks, and turns a found result into a block.
//! For now it runs on a TEST CHAIN (in memory, starts from zero); it is not connected to the live network. Only local connections (127.0.0.1).
//! Protocol (xmrig source src/base/net/stratum/Client.cpp): line-delimited JSON; `login`, `getjob`, `submit`, `keepalived`; new work arrives as a `job` notification.
//! Usage: stratum [--port 7833] [--version 1|2] [--block-time 60000] [--initial-work 1000] [--epoch 2048] [--lag 64] [--expiry N] [--miner <address>] [--prune N]
use jj_core::chain::{block_hash, rx_blob, Config, Chain};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
struct Work { no: u64, data: String, seed: String, target: String, height: i64, algo: &'static str }
impl Work {
    fn json(&self) -> Value {
        json!({ "blob": self.data, "job_id": self.no.to_string(), "target": self.target, "algo": self.algo, "height": self.height, "seed_hash": self.seed })
    }
}
struct Outbox { no: u64, nonce: u32, result: String, raw_: String, response: mpsc::Sender<Result<(), String>> }

fn now_() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
fn option(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}
fn number(name: &str, otherwise: i64) -> i64 {
    option(name).and_then(|x| x.parse().ok()).unwrap_or(otherwise)
}

/// Talks to one miner: answers requests, notifies when the work changes
fn miner_(mut connection: TcpStream, current: Arc<Mutex<Work>>, queue: mpsc::Sender<Outbox>, session: u64) {
    let _ = connection.set_read_timeout(Some(Duration::from_millis(200)));
    let (mut buffer, mut read_bytes) = (Vec::<u8>::new(), [0u8; 4096]);
    let (mut input, mut announced) = (false, 0u64);
    let write_ = |b: &mut TcpStream, v: Value| b.write_all(format!("{}\n", v).as_bytes()).is_ok();
    loop {
        match connection.read(&mut read_bytes) {
            Ok(0) => return,
            Ok(n) => buffer.extend_from_slice(&read_bytes[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
            Err(_) => return,
        }
        if buffer.len() > 65536 { return; }                                  // request without a line end: connection is closed
        while let Some(place) = buffer.iter().position(|&c| c == b'\n') {
            let line_: Vec<u8> = buffer.drain(..=place).collect();
            let request: Value = match serde_json::from_slice(&line_) { Ok(v) => v, Err(_) => continue };
            let (id, method) = (request["id"].clone(), request["method"].as_str().unwrap_or(""));
            let ok_ = |result: Value| json!({ "id": id, "jsonrpc": "2.0", "error": null, "result": result });
            let error = |message: &str| json!({ "id": id, "jsonrpc": "2.0", "error": { "code": -1, "message": message } });
            let response = match method {
                "login" => { let work = current.lock().unwrap().clone(); input = true; announced = work.no; ok_(json!({ "id": session.to_string(), "job": work.json(), "extensions": ["algo"], "status": "OK" })) }
                "getjob" => { let work = current.lock().unwrap().clone(); announced = work.no; ok_(work.json()) }
                "keepalived" => ok_(json!({ "status": "KEEPALIVED" })),
                "submit" => {
                    let p = &request["params"];
                    let no = p["job_id"].as_str().and_then(|x| x.parse::<u64>().ok());
                    let nonce = p["nonce"].as_str().filter(|x| x.len() == 8).and_then(|x| hex::decode(x).ok()).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
                    match (no, nonce) {
                        (Some(no), Some(nonce)) => {
                            let (send_, get_json) = mpsc::channel();
                            if queue.send(Outbox { no, nonce, result: p["result"].as_str().unwrap_or("").to_string(), raw_: p["commitment"].as_str().unwrap_or("").to_string(), response: send_ }).is_err() { return; }
                            match get_json.recv() { Ok(Ok(())) => ok_(json!({ "status": "OK" })), Ok(Err(m)) => error(&m), Err(_) => return }
                        }
                        _ => error("Malformed submit"),
                    }
                }
                _ => error("Unknown method"),
            };
            if !write_(&mut connection, response) { return; }
        }
        if input {
            let work = current.lock().unwrap().clone();
            if work.no != announced { announced = work.no; if !write_(&mut connection, json!({ "jsonrpc": "2.0", "method": "job", "params": work.json() })) { return; } }
        }
    }
}

fn main() {
    let port = number("--port", 7833);
    let version = number("--version", 1);
    let expiry = number("--expiry", 0);
    let mut prune = number("--prune", 0);
    let miner = option("--miner").unwrap_or_else(|| "302a300506032b65700321001111111111111111111111111111111111111111111111111111111111111111".into());
    let config = Config { difficulty: 4, timed_height: Some(1), block_time: Some(number("--block-time", 60_000) as f64), randomx_height: Some(1), randomx_version: version, randomx_epoch: Some(number("--epoch", 2048)), randomx_lag: Some(number("--lag", 64)), randomx_initial_work: Some(number("--initial-work", 1000) as f64), ..Default::default() };
    let v2 = version == 2;
    let mut z = Chain::new_(config.clone());
    let mut candidates: HashMap<u64, (Value, String)> = HashMap::new();
    let mut counter = 0u64;
    // builds the candidate for the next block and turns it into work for the miner
    let mut new_work = |z: &Chain, candidates: &mut HashMap<u64, (Value, String)>| -> Work {
        counter += 1;
        let (b, work) = z.candidate(&miner, 50, now_());
        let height = jj_core::chain::height_of(&b).unwrap_or(0);
        let key = z.rx_key(&z.tip, height).expect("key not found");
        let target = u64::MAX / work.unwrap_or(1).max(1) as u64;
        let i = Work { no: counter, data: hex::encode(rx_blob(&b, v2, 0)), seed: hex::encode(key), target: hex::encode(target.to_le_bytes()), height, algo: if v2 { "rx/2" } else { "rx/0" } };
        candidates.insert(counter, (b, z.tip.clone()));
        candidates.retain(|no, _| *no + 8 > counter);
        i
    };
    let current = Arc::new(Mutex::new(new_work(&z, &mut candidates)));
    let (queue, receiver) = mpsc::channel::<Outbox>();

    let listener = TcpListener::bind(("127.0.0.1", port as u16)).expect("could not open port");
    println!("work endpoint 127.0.0.1:{} · RandomX v{} · test chain", port, version);
    {
        let current = current.clone();
        std::thread::spawn(move || {
            let mut session = 0u64;
            for b in listener.incoming().flatten() {
                session += 1;
                let (g, k, o) = (current.clone(), queue.clone(), session);
                std::thread::spawn(move || miner_(b, g, k, o));
            }
        });
    }

    let mut last_work = Instant::now();
    let mut blocks: Vec<Value> = Vec::new();
    loop {
        match receiver.recv_timeout(Duration::from_millis(500)) {
            Ok(Outbox { no, nonce, result: incoming_result, raw_: incoming_raw, response }) => {
                // --prune: for the first rejected results, print the miner's value next to our own computation
                if prune > 0 { if let Some((candidate, tip)) = candidates.get(&no) { if *tip == z.tip {
                    let height = jj_core::chain::height_of(&candidate).unwrap_or(0);
                    let key = z.rx_key(&z.tip, height).unwrap();
                    let data = rx_blob(candidate, v2, nonce);
                    let our = z.rx_value(&key, &data, v2);
                    if hex::encode(our) != incoming_result {
                        prune -= 1;
                        let raw_ = jj_core::randomx::Light::new_(&key, v2).map(|mut m| hex::encode(m.hash_(&data))).unwrap_or_default();
                        println!("PRUNE height {} nonce {}
  data         {}
  miner value  {}
  our value    {}
  miner raw    {}
  our raw      {}", height, nonce, hex::encode(data), incoming_result, hex::encode(our), incoming_raw, raw_);
                    }
                } } }
                let result = match candidates.get(&no) {
                    None => Err("Unknown job".to_string()),
                    Some((_, tip)) if *tip != z.tip => Err("Block expired".to_string()),
                    Some((candidate, _)) => {
                        let mut b = candidate.clone();
                        b["nonce"] = nonce.into();
                        let h = block_hash(&b);
                        b["hash"] = h.into();
                        match z.add_block(&b, now_()) {
                            Ok(()) => { println!("block {} accepted · work {} · nonce {} · {}", b["yukseklik"], b["is"], nonce, &b["hash"].as_str().unwrap_or("")[..12]); blocks.push(b); Ok(()) }
                            Err("bad-pow") => Err("Low difficulty share".to_string()),
                            Err(n) => Err(format!("Rejected: {}", n)),
                        }
                    }
                };
                let accept = result.is_ok();
                if let Err(m) = &result { println!("reject · job {} · nonce {} · {}", no, nonce, m); }
                let _ = response.send(result);
                if accept { *current.lock().unwrap() = new_work(&z, &mut candidates); last_work = Instant::now(); }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // work is refreshed even without a new block, so the block timestamp does not go stale
                if last_work.elapsed() > Duration::from_secs(20) { *current.lock().unwrap() = new_work(&z, &mut candidates); last_work = Instant::now(); }
            }
            Err(_) => break,
        }
        if expiry > 0 && blocks.len() as i64 >= expiry { break; }
    }
    // on exit: the produced chain is verified from the start on a second node built from zero
    std::thread::sleep(Duration::from_millis(600));        // let the last response reach the miner
    z.rx_release();
    let mut second = Chain::new_(config);
    let accept = blocks.iter().filter(|b| second.add_block(b, now_()).is_ok()).count();
    println!("shutdown: {} blocks produced, second node verified {}, tip {}", blocks.len(), accept, if second.tip == z.tip { "same" } else { "DIFFERENT" });
    std::process::exit(if accept == blocks.len() && second.tip == z.tip { 0 } else { 1 });
}

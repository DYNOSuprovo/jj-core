// A swap with the real program, two wallets and a JJ network of its own on this computer; the other chain is a model that answers like a node (tests/nimiq_model).
// Every program is killed in the middle and started again, and each side walks away once. tests/swap_run.rs tries many more cases, without processes.
// Run: cargo test --release --test swap_program   (about 2 minutes)
use jj_core::deal::{Kept, ANSWER_MS, CLOSE_MS};
use jj_core::chain::UNIT;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

mod nimiq_model;
use nimiq_model::Nim;

const PASSWORD: &str = "throwaway password";
const HOUR: i64 = 3_600_000;
const NIM: u64 = 100_000;
const FEES: i64 = UNIT / 50;
fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 }
fn pause(ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }
fn until(what: &str, seconds: u64, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() { assert!(t.elapsed().as_secs() < seconds, "not in time: {}", what); pause(200); }
}
/// killed when the test ends, also when it fails
struct Program(Child);
impl Drop for Program { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }

// ---------------------------------------------------------------- the other chain
/// `ahead`: how far its clock is ahead of this computer's
struct Other { nim: Mutex<Nim>, ahead: Mutex<i64> }
fn other_chain() -> (Arc<Other>, String) {
    let o = Arc::new(Other { nim: Mutex::new(Nim { height: 10, name: "TestAlbatross", ..Default::default() }), ahead: Mutex::new(0) });
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", l.local_addr().unwrap());
    let c = o.clone();
    std::thread::spawn(move || loop { pause(200); let t = now() + *c.ahead.lock().unwrap(); let mut n = c.nim.lock().unwrap(); n.height += 19; n.block(t); });
    let c = o.clone();
    std::thread::spawn(move || for s in l.incoming().flatten() { answer(s, &c); });
    (o, url)
}
fn answer(mut s: TcpStream, o: &Other) -> Option<()> {
    let mut r = BufReader::new(s.try_clone().ok()?);
    let mut length = 0;
    loop {
        let mut line = String::new();
        r.read_line(&mut line).ok()?;
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") { length = n.trim().parse().ok()?; }
        if line.trim().is_empty() { break; }
    }
    let mut body = vec![0; length];
    r.read_exact(&mut body).ok()?;
    let q: Value = serde_json::from_slice(&body).ok()?;
    let a = match o.nim.lock().unwrap().say(q["method"].as_str()?, &q["params"]) { Some(d) => json!({ "jsonrpc": "2.0", "id": 1, "result": { "data": d } }), None => json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -1 } }) }.to_string();
    s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", a.len(), a).as_bytes()).ok()
}

// ---------------------------------------------------------------- JJ and the two people
struct World { dir: PathBuf, port: u16, other: Arc<Other>, other_url: String, node: Option<Program> }
impl Drop for World { fn drop(&mut self) { self.node = None; pause(300); let _ = std::fs::remove_dir_all(&self.dir); } }
impl World {
    fn new() -> World {
        let dir = std::env::temp_dir().join(format!("jj-swap-program-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in ["node", "seller", "buyer"] { std::fs::create_dir_all(dir.join(d)).unwrap(); }
        // quick blocks: a lock lasts at least 720 of them
        let rules = json!({ "network": "swap-program", "networkSigHeight": 1, "difficulty": 4, "timedHeight": 1, "blockTime": 100, "window": 20, "initialWork": 1000, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": 1 });
        std::fs::write(dir.join("node").join("rules.json"), rules.to_string()).unwrap();
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let (other, other_url) = other_chain();
        World { dir, port, other, other_url, node: None }
    }
    /// killed, not asked to stop, and started again; `ahead`: how far its clock is ahead
    fn restart_node(&mut self, reward: &str, ahead: i64) {
        self.node = None;
        let d = self.dir.join("node");
        let c = Command::new(env!("CARGO_BIN_EXE_jjnet"))
            .args(["node", "--name", "swap", "--discovery", "0", "--mine", "1", "--rate", "20000", "--reward", reward, "--port", &self.port.to_string(), "--clock-offset", &ahead.to_string(), "--data"]).arg(&d)
            .env("JJ_DATA", &d).env_remove("JJ_INPUT").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        self.node = Some(Program(c));
        until("the node answers", 60, || self.get("/tip").is_some());
    }
    fn url(&self) -> String { format!("http://127.0.0.1:{}", self.port) }
    fn get(&self, path: &str) -> Option<Value> {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
        s.write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n", path).as_bytes()).ok()?;
        let mut t = Vec::new();
        s.read_to_end(&mut t).ok()?;
        let t = String::from_utf8_lossy(&t).to_string();
        serde_json::from_str(t.split_once("\r\n\r\n")?.1).ok()
    }
    fn jj(&self, who: &str) -> i64 { self.get(&format!("/balance/{}", self.address(who))).and_then(|b| b["bakiye"].as_i64()).unwrap_or(0) }
    fn nim(&self, address: &str) -> u64 { self.other.nim.lock().unwrap().balance.get(address).copied().unwrap_or(0) }
    fn address(&self, who: &str) -> String { serde_json::from_slice::<Value>(&std::fs::read(self.dir.join(who).join("cuzdan.json")).unwrap()).unwrap()["adresler"][0].as_str().unwrap().into() }
    fn start(&self, who: &str, args: &[&str], input: &str) -> Program {
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.args(args).env("JJ_DATA", self.dir.join(who)).env_remove("JJ_INPUT").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if args[0] != "create" { c.args(["--node", &self.url(), "--nimiq", &self.other_url]); }
        let mut p = Program(c.spawn().unwrap());
        p.0.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        p
    }
    fn run(&self, who: &str, args: &[&str]) -> (bool, String) {
        let mut p = self.start(who, args, &if args[0] == "create" { format!("{PASSWORD}\n{PASSWORD}\n") } else { format!("{PASSWORD}\nyes\n") });
        let (mut a, mut b) = (String::new(), String::new());
        p.0.stdout.take().unwrap().read_to_string(&mut a).unwrap();
        p.0.stderr.take().unwrap().read_to_string(&mut b).unwrap();
        (p.0.wait().unwrap().success(), a + &b)
    }
    fn watch(&self, who: &str) -> Watch {
        let mut p = self.start(who, &["swaps", "--watch", "1"], &format!("{PASSWORD}\n"));
        let (tx, rx) = mpsc::channel();
        for r in [Box::new(p.0.stdout.take().unwrap()) as Box<dyn Read + Send>, Box::new(p.0.stderr.take().unwrap())] {
            let tx = tx.clone();
            std::thread::spawn(move || for l in BufReader::new(r).lines().map_while(Result::ok) { let _ = tx.send(l); });
        }
        Watch { p, rx, seen: String::new() }
    }
    /// request, answer, and the JJ lock in a block; the answer and its lock's id
    fn agreed(&self) -> (String, String, String) {
        let (ok, t) = self.run("buyer", &["swap-ask", "5", "NIM-test", "70"]);
        assert!(ok, "{}", t);
        let (request, pays_from) = (word(&t, "jj-takas-istek."), word(&t, "NQ"));
        self.other.nim.lock().unwrap().balance.insert(pays_from.clone(), 100 * NIM);
        let (ok, t) = self.run("seller", &["swap-lock", &request]);
        assert!(ok, "{}", t);
        let answer = word(&t, "jj-takas-soz.");
        let lock = jj_core::deal::Deal::from_text(&answer).unwrap().lock;
        until("the JJ are locked", 60, || self.locked(&lock));
        (answer, lock, pays_from)
    }
    fn locked(&self, lock: &str) -> bool { self.get(&format!("/swap/{}", lock)).map_or(false, |v| v["lock"].is_object()) }
    /// changes the only file of this wallet in which `which` is true
    fn change(&self, who: &str, which: impl Fn(&Kept) -> bool, f: impl FnOnce(&mut Kept)) {
        let read = |p: &Path| Kept::read(&serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()).unwrap();
        let mut l: Vec<PathBuf> = std::fs::read_dir(self.dir.join(who).join("takas")).unwrap().map(|e| e.unwrap().path()).filter(|p| which(&read(p))).collect();
        assert_eq!(l.len(), 1);
        let old = l.pop().unwrap();
        let mut k = read(&old);
        f(&mut k);
        std::fs::remove_file(&old).unwrap();
        std::fs::write(old.with_file_name(format!("{}.json", k.ask.id())), k.json().to_string()).unwrap();
    }
}
fn word(text: &str, start: &str) -> String { text.split_whitespace().find(|w| w.starts_with(start)).unwrap_or_else(|| panic!("no {} in {}", start, text)).trim_end_matches('.').to_string() }
struct Watch { p: Program, rx: mpsc::Receiver<String>, seen: String }
impl Watch {
    fn says(&mut self, text: &str) {
        let end = Instant::now() + Duration::from_secs(120);
        while !self.seen.contains(text) {
            let l = self.rx.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap_or_else(|_| panic!("it never said \"{}\", but:\n{}", text, self.seen));
            self.seen += &(l + "\n");
        }
    }
    fn killed_after(mut self, text: &str) { self.says(text); }
    /// ends by itself, without an error
    fn ends_after(mut self, text: &str) {
        self.says(text);
        until("the program ends by itself", 60, || self.p.0.try_wait().unwrap().is_some());
        assert!(self.p.0.wait().unwrap().success());
    }
}

#[test]
fn killed_programs_and_people_who_walk_away() {
    let mut w = World::new();
    for who in ["seller", "buyer"] { let (ok, t) = w.run(who, &["create", "--network", "swap-program"]); assert!(ok, "{}", t); }
    let (seller, nobody) = (w.address("seller"), jj_core::wallet::account_from_seed([9; 32]).address);
    w.restart_node(&seller, 0);
    until("the seller has JJ", 120, || w.jj("seller") > 40 * UNIT);
    // from here on the seller mines nothing: what changes on the balance comes from the swaps
    w.restart_node(&nobody, 0);
    let (jj_seller, jj_buyer) = (w.jj("seller"), w.jj("buyer"));

    // ---- 1. a swap in which every program is killed once
    let (answer, lock, pays_from) = w.agreed();
    let receives_at = jj_core::deal::Deal::from_text(&answer).unwrap().receives_at;
    w.watch("seller").killed_after("has not locked anything yet");
    w.restart_node(&nobody, 0);
    assert!(w.locked(&lock), "the lock is still there after the node was killed");
    let (ok, t) = w.run("buyer", &["swap-pay", &answer]);
    assert!(ok, "{}", t);
    w.watch("buyer").killed_after("Waiting for the seller");
    // the seller's program shows the secret, the claim is lost on the way, and the program dies
    until("the coins are locked", 30, || !w.other.nim.lock().unwrap().locks.is_empty());
    w.other.nim.lock().unwrap().lose = true;
    w.watch("seller").killed_after("They are being taken now");
    pause(1000);
    assert_eq!(w.nim(&receives_at), 0);
    w.other.nim.lock().unwrap().lose = false;
    w.watch("seller").ends_after("The swap is complete");
    assert_eq!((w.nim(&receives_at), w.nim(&pays_from)), (70 * NIM, 30 * NIM));
    w.watch("buyer").killed_after("Your JJ are being taken now");
    w.watch("buyer").ends_after("The swap is complete");
    let gone = jj_seller - w.jj("seller");
    let came = w.jj("buyer") - jj_buyer;
    assert!((5 * UNIT..=5 * UNIT + FEES).contains(&gone) && (5 * UNIT - FEES..=5 * UNIT).contains(&came), "{} {}", gone, came);

    // ---- 2. the seller locks, the buyer pays, and the seller never comes back: the buyer has the coins again after the two hours
    let before = w.jj("seller");
    let (answer, second, pays_from) = w.agreed();
    let (ok, t) = w.run("buyer", &["swap-pay", &answer]);
    assert!(ok, "{}", t);
    until("the coins are locked", 30, || w.nim(&pays_from) == 30 * NIM);
    // the wallet has no option for another clock, so two hours pass by an earlier end in its file; the other chain judges by the lock itself
    *w.other.ahead.lock().unwrap() = 2 * HOUR + 60_000;
    w.change("buyer", |k| !k.notes.contains_key("over"), |k| { let e = k.notes["pay"]["end"].as_i64().unwrap(); k.notes["pay"]["end"] = json!(e - 2 * HOUR - 60_000); });
    w.watch("buyer").killed_after("They are being taken back");
    w.watch("buyer").ends_after("Your NIM-test are back");
    assert_eq!(w.nim(&pays_from), 100 * NIM);

    // ---- 3. the seller locks, and the buyer never pays. The request ends, and the buyer's program with it
    let (_, third, _) = w.agreed();
    w.change("buyer", |k| !k.notes.contains_key("over"), |k| k.ask.until = now() - ANSWER_MS - CLOSE_MS - 1000);
    w.watch("buyer").ends_after("The request is over");
    w.watch("seller").killed_after("has not locked anything yet");
    let held = before - w.jj("seller");
    assert!((10 * UNIT..=10 * UNIT + FEES).contains(&held), "{}", held);
    // ---- a day later both locks of the seller have come back by themselves
    w.restart_node(&nobody, 24 * HOUR + 10 * 60_000);
    until("the locks are over", 600, || !w.locked(&second) && !w.locked(&third));
    w.watch("seller").ends_after("Your JJ are back");
    let lost = before - w.jj("seller");
    assert!((0..=FEES).contains(&lost), "only the fees of the two locks: {}", lost);
    assert_eq!(std::fs::read_dir(w.dir.join("seller").join("takas")).unwrap().count(), 0, "nothing is open");
}

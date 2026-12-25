// An offer is taken and becomes a whole swap: the real program for both people, each at a node of its own, on a JJ chain that is really mined, against small
// models of the two other chains behind HTTP. Both directions, both coins. Also: what the maker's program does when the terms change under its feet.
// Run: cargo test --release --test take_run   (about 90 s)
mod common;
use common::{node_port, went_well};
use jj_core::chain::UNIT;
use jj_core::client::get_json;
use jj_core::deal::{Kept, ANSWER_MS, CLOSE_MS};
use jj_core::nimiq::{self, Nimiq};
use jj_core::wallet::{account, new_mnemonic, seed, write_keystore};
use jj_core::xrp::{self, Xrp};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
#[path = "models/ledger.rs"]
mod ledger;
#[path = "nimiq_model/mod.rs"]
mod nim;

const PASSWORD: &str = "throwaway password";
fn now() -> i64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as i64 }

// ---------------------------------------------------------------- the other chains behind HTTP
enum Model { Nim(nim::Nim), Xrp(ledger::Ledger) }
impl Model {
    fn tick(&mut self) {
        match self {
            // a batch for each tick: what is in the chain is final soon
            Model::Nim(n) => { n.block(now()); n.height += 60; }
            Model::Xrp(l) => { let known = l.waiting.iter().map(|b| (b.clone(), ledger::from_bytes(b))).collect(); l.close(now(), &known); }
        }
    }
    fn say(&mut self, q: &Value) -> Value {
        let m = q["method"].as_str().unwrap();
        match self {
            Model::Nim(n) => n.say(m, &q["params"]).map_or(json!({ "error": "no" }), |v| json!({ "result": { "data": v } })),
            Model::Xrp(l) => json!({ "result": l.say(m, &q["params"][0]) }),
        }
    }
    fn has(&self, a: &str) -> u64 { match self { Model::Nim(n) => n.balance.get(a), Model::Xrp(l) => l.balance.get(a) }.copied().unwrap_or(0) }
    fn give(&mut self, a: &str, amount: u64) { match self { Model::Nim(n) => { n.balance.insert(a.into(), amount); } Model::Xrp(l) => { l.balance.insert(a.into(), amount); l.sequence.insert(a.into(), 7); } } }
}
fn serve(m: Arc<Mutex<Model>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", l.local_addr().unwrap());
    let m2 = m.clone();
    std::thread::spawn(move || loop { std::thread::sleep(Duration::from_secs(1)); m2.lock().unwrap().tick(); });
    std::thread::spawn(move || for s in l.incoming().flatten() { let m = m.clone(); std::thread::spawn(move || answer(s, &m)); });
    url
}
fn answer(s: TcpStream, m: &Mutex<Model>) -> Option<()> {
    let mut r = BufReader::new(s.try_clone().ok()?);
    let mut length = 0;
    loop { let mut l = String::new(); r.read_line(&mut l).ok()?; if l.trim().is_empty() { break; } if let Some(n) = l.to_lowercase().strip_prefix("content-length:") { length = n.trim().parse().ok()?; } }
    let mut b = vec![0; length];
    r.read_exact(&mut b).ok()?;
    let v = m.lock().unwrap().say(&serde_json::from_slice(&b).ok()?).to_string();
    let mut s = s;
    write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", v.len(), v).ok()
}

// ---------------------------------------------------------------- the two people and their nodes
struct Person { dir: PathBuf, seed: [u8; 64], address: String }
struct Setup { dir: PathBuf, maker: Person, taker: Person, nodes: Vec<Child>, ports: [u16; 2], other: String, model: Arc<Mutex<Model>>, coin: &'static str }
impl Drop for Setup { fn drop(&mut self) {
    for n in &mut self.nodes { let _ = n.kill(); let _ = n.wait(); }
    // a test that failed: what its nodes wrote, the last of it
    if std::thread::panicking() { for i in 0..2 { let t = std::fs::read_to_string(self.dir.join(format!("node{i}.txt"))).unwrap_or_default(); let l: Vec<&str> = t.lines().collect(); println!("node {i}:\n{}", l[l.len().saturating_sub(25)..].join("\n")); } }
    let _ = std::fs::remove_dir_all(&self.dir);
} }
fn program(dir: &PathBuf) -> Command { let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet")); c.env("JJ_DATA", dir).env_remove("JJ_INPUT").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()); c }
fn until(what: &str, seconds: u64, f: impl Fn() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed().as_secs() < seconds, "waited {} s for: {}", seconds, what); std::thread::sleep(Duration::from_millis(300)); } }
/// `sells`: the maker's offer. Whoever sells the JJ is the miner; whoever buys them gets coins.
fn setup(name: &str, coin: &'static str, sells: bool) -> Setup {
    let dir = std::env::temp_dir().join(format!("jj-take-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let person = |n: &str| { let d = dir.join(n); std::fs::create_dir_all(&d).unwrap(); let w = new_mnemonic(); let mut k = write_keystore(&w, PASSWORD, 1).unwrap(); k["network"] = json!("take-test"); std::fs::write(d.join("cuzdan.json"), k.to_string()).unwrap(); let s = seed(&w, ""); Person { address: account(&s, 0).address, seed: s, dir: d } };
    let (maker, taker) = (person("maker"), person("taker"));
    let model = Arc::new(Mutex::new(if coin == "NIM-test" { Model::Nim(nim::Nim { height: 1000, name: "TestAlbatross", ..Default::default() }) } else { Model::Xrp(ledger::Ledger { seq: 100, network: 1, ..Default::default() }) }));
    let mut s = Setup { ports: [node_port(), node_port()], other: serve(model.clone()), dir, maker, taker, nodes: Vec::new(), model, coin };
    let (buyer, seller) = if sells { (&s.taker, &s.maker) } else { (&s.maker, &s.taker) };
    s.model.lock().unwrap().give(&s.at(buyer), 100 * s.unit());
    if coin == "XRP-test" { s.model.lock().unwrap().give(&s.at(seller), 2 * s.unit()); }
    let rules = json!({ "network": "take-test", "networkSigHeight": 1, "difficulty": 8, "timedHeight": 1, "blockTime": 3000, "window": 20, "initialWork": 2000, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": 1 }).to_string();
    let seller = seller.address.clone();
    for i in 0..2 {
        let d = s.dir.join(format!("node{i}"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("rules.json"), &rules).unwrap();
        let mut c = program(&d);
        c.args(["node", "--port", &s.ports[i].to_string(), "--name", &format!("take-{i}"), "--data"]).arg(&d).args(["--peer-interval", "2", "--discovery", "0"]);
        if i == 0 { c.args(["--mine", "1", "--reward", &seller, "--rate", "20000"]); } else { c.args(["--mine", "0", "--peers", &format!("http://127.0.0.1:{}", s.ports[0])]); }
        let log = std::fs::File::create(s.dir.join(format!("node{i}.txt"))).unwrap();
        s.nodes.push(c.stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap());
    }
    let t = Instant::now();
    while (0..2).any(|i| s.jj(i, &seller) <= 20 * UNIT) {
        for (i, n) in s.nodes.iter_mut().enumerate() { if let Some(e) = n.try_wait().unwrap() { panic!("node {i} ended: {e}\n{}", std::fs::read_to_string(s.dir.join(format!("node{i}.txt"))).unwrap_or_default()); } }
        assert!(t.elapsed().as_secs() < 120, "waited 120 s for: JJ of the seller");
        std::thread::sleep(Duration::from_millis(300));
    }
    s
}
impl Setup {
    fn unit(&self) -> u64 { if self.coin == "NIM-test" { 100_000 } else { 1_000_000 } }
    /// a person's address on the other chain
    fn at(&self, p: &Person) -> String { if self.coin == "NIM-test" { nimiq::write_address(&nimiq::address_of(Nimiq::key(&p.seed, 0).unwrap().verifying_key().as_bytes())) } else { xrp::write_address(&xrp::address_of(&[&[0xED][..], Xrp::key(&p.seed, 0, xrp::TEST).unwrap().verifying_key().as_bytes()].concat())) } }
    fn url(&self, i: usize) -> String { format!("http://127.0.0.1:{}", self.ports[i]) }
    fn jj(&self, i: usize, a: &str) -> i64 { get_json(&format!("{}/balance/{}", self.url(i), a)).and_then(|v| v["bakiye"].as_i64()).unwrap_or(0) }
    fn offers(&self, i: usize) -> Vec<Value> { get_json(&format!("{}/offers", self.url(i))).and_then(|v| v["offers"].as_array().cloned()).unwrap_or_default() }
    /// the maker is at node 0, the taker at node 1
    fn wallet(&self, maker: bool, args: &[&str]) -> Wallet {
        self.wallet_at(&self.url(usize::from(!maker)), maker, args)
    }
    fn wallet_at(&self, node: &str, maker: bool, args: &[&str]) -> Wallet {
        let mut c = program(if maker { &self.maker.dir } else { &self.taker.dir });
        let mut p = c.args(args).args(["--node", node, if self.coin == "NIM-test" { "--nimiq" } else { "--xrp" }, &self.other]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let (text, mut out) = (Arc::new(Mutex::new(String::new())), BufReader::new(p.stdout.take().unwrap()));
        let t2 = text.clone();
        std::thread::spawn(move || loop { let mut l = String::new(); match out.read_line(&mut l) { Ok(n) if n > 0 => t2.lock().unwrap().push_str(&l), _ => return } });
        let mut w = Wallet { input: p.stdin.take(), p, text };
        w.type_(PASSWORD);
        w
    }
}
struct Wallet { p: Child, input: Option<ChildStdin>, text: Arc<Mutex<String>> }
impl Drop for Wallet { fn drop(&mut self) { let _ = self.p.kill(); let _ = self.p.wait(); } }
impl Wallet {
    fn type_(&mut self, l: &str) { writeln!(self.input.as_ref().unwrap(), "{}", l).unwrap(); }
    fn text(&self) -> String { self.text.lock().unwrap().clone() }
    fn see(&self, what: &str, seconds: u64) { let t = Instant::now(); while !self.text().contains(what) { assert!(t.elapsed().as_secs() < seconds, "waited {} s for \"{}\" in:\n{}", seconds, what, self.text()); std::thread::sleep(Duration::from_millis(200)); } }
    fn ended(&mut self) -> bool { let t = Instant::now(); let r = loop { if let Some(r) = self.p.try_wait().unwrap() { break r; } assert!(t.elapsed().as_secs() < 90, "it does not end:\n{}", self.text()); std::thread::sleep(Duration::from_millis(100)); }; std::thread::sleep(Duration::from_millis(300)); went_well(r) }
}

/// 3 of 5 JJ: the other coins arrive, the JJ arrive, and 2 JJ stay on the board
fn whole(coin: &'static str, sells: bool) {
    let s = setup(&format!("{coin}-{sells}"), coin, sells);
    let (buyer, seller) = if sells { (&s.taker, &s.maker) } else { (&s.maker, &s.taker) };
    let mut p = s.wallet(true, &["offer-post", if sells { "sell" } else { "buy" }, "5", coin, "70", "--least", "2"]);
    assert!(p.ended(), "{}", p.text());
    until("the offer at the other node", 30, || s.offers(1).len() == 1);
    let mut maker = s.wallet(true, &["swaps", "--watch", "1"]);
    maker.see("Waiting for somebody to take it", 30);
    let address = jj_core::services::write_address(&s.maker.address).unwrap();
    let mut taker = s.wallet(false, &["offer-take", &address, "3"]);
    taker.see("Type yes to take the offer", 30);
    taker.type_("yes");
    taker.see("on its way to the maker", 60);
    // a yes without the right number does nothing
    maker.see("type: yes 1", 60);
    for l in ["yes", "yes 7", "ok 1"] { maker.type_(l); }
    maker.see("number 7 is not open", 30);
    assert_eq!(s.jj(0, &buyer.address), 0);
    let terms = maker.text();
    for x in ["3,00 JJ", &format!("42 {coin}")] { assert!(terms.contains(x), "{}: {}", x, terms); }
    maker.type_("yes 1");
    if !sells { maker.see("The seller is asked to lock the JJ", 30); taker.see("type: yes 1", 60); taker.type_("yes 1"); }
    let (sell, buy, number) = if sells { (&maker, &mut taker, 1) } else { (&taker, &mut maker, 2) };
    sell.see("The JJ are being locked", 60);
    buy.see("has locked the JJ for you", 120);
    assert_eq!(s.model.lock().unwrap().has(&s.at(buyer)), 100 * s.unit(), "the JJ first: nothing was paid before the yes");
    buy.see(&format!("type: yes {number}"), 5);
    buy.type_(&format!("yes {number}"));
    buy.see("The swap is complete. The JJ are at", 150);
    sell.see("The swap is complete. The coins are at", 60);
    assert!(s.jj(0, &buyer.address) > 3 * UNIT - UNIT / 10 && s.jj(0, &buyer.address) <= 3 * UNIT);
    let got = s.model.lock().unwrap().has(&s.at(seller)) - if coin == "XRP-test" { 2 * s.unit() } else { 0 };
    assert!(got <= 42 * s.unit() && got > 42 * s.unit() - s.unit() / 10, "{}", got);
    until("what is left of the offer, everywhere", 30, || (0..2).all(|i| s.offers(i).iter().map(|v| (v["offer"]["jj"].as_i64().unwrap(), v["offer"]["other"].as_u64().unwrap())).eq([(2 * UNIT, 28 * s.unit())])));
}
#[test]
fn an_offer_to_sell_against_nim() { whole("NIM-test", true); }
#[test]
fn an_offer_to_buy_against_nim() { whole("NIM-test", false); }
#[test]
fn an_offer_to_sell_against_xrp() { whole("XRP-test", true); }
#[test]
fn an_offer_to_buy_against_xrp() { whole("XRP-test", false); }

/// The maker has two offers and says yes to a take of each, one right after the other. The taker's node is like one at home: it asks its peer, and the peer cannot call it. The second yes
/// has to arrive as soon as the first, not with the minute that lies between two looks at a board that is no different.
#[test]
fn a_second_yes_arrives_as_soon_as_the_first() {
    let s = setup("second-yes", "NIM-test", false);
    for slot in ["0", "1"] { assert!(s.wallet(true, &["offer-post", "buy", "2", "NIM-test", "28", "--least", "1", "--slot", slot]).ended()); }
    until("the offers at the other node", 30, || s.offers(1).len() == 2);
    let address = jj_core::services::write_address(&s.maker.address).unwrap();
    let mut maker = s.wallet(true, &["swaps", "--watch", "1"]);
    maker.see("Waiting for somebody to take one", 30);
    let mut takers = Vec::new();
    for i in 0..2 {
        let mut t = s.wallet(false, &["offer-take", &address, "2", "--slot", &i.to_string()]);
        t.see("Type yes to take the offer", 30);
        t.type_("yes");
        t.see("on its way to the maker", 60);
        maker.see(&format!("type: yes {}", i + 1), 60);
        takers.push(t);
    }
    maker.type_("yes 1");
    takers[0].see("type: yes 1", 100);
    maker.type_("yes 2");
    // a yes is sent with a proof of work: some seconds, and by chance several times that. Only the way after it is measured here
    until("the maker's own node has the second yes", 90, || maker.text().matches("The seller is asked to lock the JJ").count() == 2);
    // the wallet looks every 15 s, the node every 3
    takers[0].see("type: yes 2", 30);
}

/// A node that hears of the maker's new offer before the yes holds neither the take nor the answer for a moment. The taker's program goes on waiting: the
/// answer comes. Between the program and its node is a relay that shows this moment for as long as it is told to.
#[test]
fn a_take_that_is_gone_for_a_moment_is_still_waited_for() {
    let s = setup("gone", "NIM-test", false);
    assert!(s.wallet(true, &["offer-post", "buy", "5", "NIM-test", "70", "--least", "2"]).ended());
    until("the offer at the other node", 30, || s.offers(1).len() == 1);
    let address = jj_core::services::write_address(&s.maker.address).unwrap();
    let mut maker = s.wallet(true, &["swaps", "--watch", "1"]);
    maker.see("Waiting for somebody to take it", 30);
    let hides = Arc::new(Hides::default());
    let mut taker = s.wallet_at(&relay(s.ports[1], hides.clone()), false, &["offer-take", &address, "3"]);
    taker.see("Type yes to take the offer", 30);
    taker.type_("yes");
    taker.see("waiting for the answer of", 60);
    maker.see("type: yes 1", 60);
    hides.on.store(true, SeqCst);
    until("the program has asked for its takes and got none", 40, || hides.times.load(SeqCst) > 0);
    maker.type_("yes 1");
    maker.see("The seller is asked to lock the JJ", 30);
    std::thread::sleep(Duration::from_secs(2));
    assert!(taker.p.try_wait().unwrap().is_none(), "it ended while somebody was answering:\n{}", taker.text());
    hides.on.store(false, SeqCst);
    taker.see("type: yes 1", 60);
    assert!(!taker.text().contains("No swap is open"), "{}", taker.text());
}
/// And when the offer is really gone, it says so and ends
#[test]
fn a_take_whose_offer_is_taken_back_ends_with_a_word() {
    let s = setup("back", "NIM-test", false);
    assert!(s.wallet(true, &["offer-post", "buy", "5", "NIM-test", "70", "--least", "2"]).ended());
    until("the offer at the other node", 30, || s.offers(1).len() == 1);
    let address = jj_core::services::write_address(&s.maker.address).unwrap();
    let mut taker = s.wallet(false, &["offer-take", &address, "3"]);
    taker.see("Type yes to take the offer", 30);
    taker.type_("yes");
    taker.see("waiting for the answer of", 60);
    assert!(s.wallet(true, &["offer-cancel"]).ended());
    let t = Instant::now();
    taker.see("Your node does not hold this any more, and no answer came. Nothing of yours is locked.", 150);
    assert!(t.elapsed() > Duration::from_secs(55), "given up after {:?}", t.elapsed());
    assert!(taker.ended(), "{}", taker.text());
}
/// The node does not answer for longer than a take is waited for: that says nothing about the take. Then the yes comes, the question is asked, the node is
/// silent again, and the question is still there and takes its yes.
#[test]
fn a_node_that_does_not_answer_ends_nothing() {
    let s = setup("silent", "NIM-test", false);
    assert!(s.wallet(true, &["offer-post", "buy", "5", "NIM-test", "70", "--least", "2"]).ended());
    until("the offer at the other node", 30, || s.offers(1).len() == 1);
    let address = jj_core::services::write_address(&s.maker.address).unwrap();
    let mut maker = s.wallet(true, &["swaps", "--watch", "1"]);
    maker.see("Waiting for somebody to take it", 30);
    let hides = Arc::new(Hides { busy: AtomicBool::new(true), ..Default::default() });
    let mut taker = s.wallet_at(&relay(s.ports[1], hides.clone()), false, &["offer-take", &address, "3"]);
    let silent = |n: usize| { hides.times.store(0, SeqCst); hides.on.store(true, SeqCst); until("the program has asked its silent node", 60 + 15 * n as u64, || hides.times.load(SeqCst) >= n); };
    taker.see("Type yes to take the offer", 30);
    taker.type_("yes");
    taker.see("waiting for the answer of", 60);
    maker.see("type: yes 1", 60);
    silent(6);
    assert!(taker.p.try_wait().unwrap().is_none(), "{}", taker.text());
    assert_eq!(taker.text().matches("Your JJ node does not answer.").count(), 1, "said once:\n{}", taker.text());
    hides.on.store(false, SeqCst);
    maker.type_("yes 1");
    taker.see("type: yes 1", 60);
    silent(2);
    assert!(taker.p.try_wait().unwrap().is_none() && !taker.text().contains("is not open any more"), "{}", taker.text());
    hides.on.store(false, SeqCst);
    taker.type_("yes 1");
    taker.see("The JJ are being locked", 60);
}
/// The maker declines one of two takes of the same offer by the same person: that ends both, at once and with the reason
#[test]
fn a_decline_ends_every_take_of_that_offer() {
    let s = setup("no", "NIM-test", false);
    assert!(s.wallet(true, &["offer-post", "buy", "5", "NIM-test", "70", "--least", "2"]).ended());
    until("the offer at the other node", 30, || s.offers(1).len() == 1);
    let address = jj_core::services::write_address(&s.maker.address).unwrap();
    let mut maker = s.wallet(true, &["swaps", "--watch", "1"]);
    maker.see("Waiting for somebody to take it", 30);
    let mut takers = Vec::new();
    for amount in ["2", "3"] {
        let mut t = s.wallet(false, &["offer-take", &address, amount]);
        t.see("Type yes to take the offer", 30);
        t.type_("yes");
        t.see("waiting for the answer of", 60);
        takers.push(t);
    }
    maker.see("type: yes 2", 60);
    // both programs have seen both takes
    for t in &takers { until("both takes", 60, || t.text().matches("waiting for the answer of").count() == 2); }
    maker.type_("no 1");
    for t in &mut takers { until("the reason, for both", 40, || t.text().matches("The maker of the offer has declined. Nothing of yours is locked.").count() == 2); assert!(t.ended(), "{}", t.text()); }
}
#[derive(Default)]
struct Hides { on: AtomicBool, times: AtomicUsize, busy: AtomicBool }
/// passes every request on to the node; while `on`, the list of takes is empty, or, with `busy`, not given
fn relay(port: u16, h: Arc<Hides>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || for s in l.incoming().flatten() { let h = h.clone(); std::thread::spawn(move || pass(s, port, &h)); });
    url
}
fn pass(mut s: TcpStream, port: u16, h: &Hides) -> Option<()> {
    let mut r = BufReader::new(s.try_clone().ok()?);
    let (mut head, mut length) = (String::new(), 0);
    loop { let at = head.len(); if r.read_line(&mut head).ok()? == 0 { return None; } let l = head[at..].to_lowercase(); if l.trim().is_empty() { break; } if let Some(n) = l.strip_prefix("content-length:") { length = n.trim().parse().ok()?; } }
    let mut b = vec![0; length];
    r.read_exact(&mut b).ok()?;
    if h.on.load(SeqCst) && head.starts_with("GET /takes/") {
        let (code, v) = if h.busy.load(SeqCst) { ("503 Service Unavailable", json!({ "hata": "opening" }).to_string()) } else { ("200 OK", json!({ "time": now(), "takes": [], "declined": [] }).to_string()) };
        h.times.fetch_add(1, SeqCst);
        return write!(s, "HTTP/1.1 {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", code, v.len(), v).ok();
    }
    let mut n = TcpStream::connect(("127.0.0.1", port)).ok()?;
    // the node closes after its answer, whatever the program asked for: so the end of the answer is seen
    let head: String = head.split_inclusive("\r\n").filter(|l| !l.to_lowercase().starts_with("connection:") && *l != "\r\n").collect();
    write!(n, "{}Connection: close\r\n\r\n", head).ok()?;
    n.write_all(&b).ok()?;
    std::io::copy(&mut n, &mut s).ok().map(|_| ())
}

/// The maker changes the price while a take waits: its number is gone, and a yes to it locks nothing. And what `offer-take` itself refuses.
#[test]
fn a_yes_to_changed_terms_does_nothing() {
    let s = setup("changed", "NIM-test", true);
    assert!(s.wallet(true, &["offer-post", "sell", "5", "NIM-test", "70", "--least", "2"]).ended());
    until("the offer at the other node", 30, || s.offers(1).len() == 1);
    let address = jj_core::services::write_address(&s.maker.address).unwrap();
    for (args, says) in [(vec!["offer-take", &address, "1"], "this offer is for 2,00 to 5,00 JJ"), (vec!["offer-take", &address, "--slot", "3"], "no such offer")] {
        let node = s.url(1);
        let o = program(&s.taker.dir).args(&args).args(["--node", &node, "--nimiq", &s.other]).stdout(Stdio::piped()).stderr(Stdio::piped()).output().unwrap();
        assert!(!went_well(o.status) && String::from_utf8_lossy(&o.stderr).contains(says), "{:?}: {}", args, String::from_utf8_lossy(&o.stderr));
    }
    let mut maker = s.wallet(true, &["swaps", "--watch", "1"]);
    let mut taker = s.wallet(false, &["offer-take", &address, "3"]);
    taker.see("Type yes to take the offer", 30);
    taker.type_("yes");
    maker.see("type: yes 1", 60);
    assert!(s.wallet(true, &["offer-post", "sell", "5", "NIM-test", "90", "--least", "2"]).ended());
    maker.type_("yes 1");
    maker.see("Nothing was done", 30);
    maker.see("Number 1 is not open any more", 60);
    assert!(get_json(&format!("{}/swaps/{}", s.url(0), s.maker.address)).unwrap()["locks"].as_array().unwrap().is_empty(), "nothing is locked");
    assert!(!taker.text().contains("has locked"), "{}", taker.text());
    // the taker's request has the same end as one that was made by hand: long after its time the file is closed, and the program ends by itself
    drop(taker);
    let file = std::fs::read_dir(s.taker.dir.join("takas")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().map_or(false, |x| x == "json")).unwrap();
    let mut k = Kept::read(&serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap()).unwrap();
    k.ask.until = now() - ANSWER_MS - CLOSE_MS - 1000;
    std::fs::remove_file(&file).unwrap();
    std::fs::write(file.with_file_name(format!("{}.json", k.ask.id())), k.json().to_string()).unwrap();
    let mut taker = s.wallet(false, &["swaps", "--watch", "1"]);
    taker.see("The request is over", 30);
    assert!(taker.ended());
}

/// The buyer's coins are gone: the maker's program declines by itself, asks its owner nothing, and the buyer is told and cannot come back to this offer.
/// After a change it can, and then the maker says no by hand.
#[test]
fn a_buyer_without_coins_is_declined() {
    let s = setup("declined", "NIM-test", true);
    let post = |other: &str| { assert!(s.wallet(true, &["offer-post", "sell", "5", "NIM-test", other, "--least", "2"]).ended()); until("the offer at the other node", 30, || s.offers(1).first().map_or(false, |v| v["offer"]["other"].as_u64() == Some(other.parse::<u64>().unwrap() * s.unit()))); };
    let address = jj_core::services::write_address(&s.maker.address).unwrap();
    let take = |coins: u64| {
        s.model.lock().unwrap().give(&s.at(&s.taker), 100 * s.unit());
        let mut t = s.wallet(false, &["offer-take", &address, "3"]);
        t.see("Type yes to take the offer", 30);
        s.model.lock().unwrap().give(&s.at(&s.taker), coins * s.unit());
        t.type_("yes");
        t
    };
    post("70");
    let mut maker = s.wallet(true, &["swaps", "--watch", "1"]);
    let taker = take(1);
    maker.see("Your program declines people", 60);
    // node 0 names no peer: node 1 learns of it with its next look at the list, once a minute
    taker.see("The maker of the offer has declined", 120);
    assert!(!maker.text().contains("takes your offer"), "{}", maker.text());
    until("no place is held, at both nodes", 30, || (0..2).all(|i| get_json(&format!("{}/takes/{}", s.url(i), s.maker.address)).map_or(false, |v| v["takes"].as_array().unwrap().is_empty())));
    drop(taker);
    let mut again = take(100);
    assert!(!again.ended(), "{}", again.text());
    post("80");
    let taker = take(100);
    maker.see("type: no 1", 90);
    maker.type_("no 1");
    maker.see("Declined. The place is free", 30);
    taker.see("The maker of the offer has declined", 120);
    assert!(get_json(&format!("{}/swaps/{}", s.url(0), s.maker.address)).unwrap()["locks"].as_array().unwrap().is_empty(), "nothing is locked");
}

// ---------------------------------------------------------------- the same for a program with a window: `swap-room`
struct Room { w: Wallet, nr: i64 }
impl Setup {
    fn data(&self, maker: bool, command: &[&str], password: bool) -> Wallet {
        let (person, node) = (if maker { &self.maker } else { &self.taker }, self.url(usize::from(!maker)));
        let mut p = program(&person.dir).env("JJ_INPUT", "json").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let (text, mut out) = (Arc::new(Mutex::new(String::new())), BufReader::new(p.stdout.take().unwrap()));
        let t2 = text.clone();
        std::thread::spawn(move || loop { let mut l = String::new(); match out.read_line(&mut l) { Ok(n) if n > 0 => t2.lock().unwrap().push_str(&l), _ => return } });
        let mut w = Wallet { input: p.stdin.take(), p, text };
        let mut options = json!({ "node": node });
        options[if self.coin == "NIM-test" { "nimiq" } else { "xrp" }] = json!(self.other);
        let once = command[0] != "swap-room";
        if once { options["data"] = json!("1"); }
        w.type_(&json!({ "kalan": command, "sec": options, "parola": if password { PASSWORD } else { "" } }).to_string());
        if once { w.input = None; }
        w
    }
    fn room(&self, maker: bool) -> Room { Room { w: self.data(maker, &["swap-room"], true), nr: 0 } }
}
impl Room {
    /// everything that was said; every line is JSON
    fn all(&self) -> Vec<Value> { let t = self.w.text(); t[..t.rfind('\n').map_or(0, |i| i + 1)].lines().map(|l| serde_json::from_str(l).unwrap_or_else(|_| panic!("no data: {}", l))).collect() }
    fn state(&self) -> Value { self.all().into_iter().rev().find(|v| v["type"] == "state").unwrap_or_default() }
    fn say(&mut self, mut v: Value) -> Value {
        self.nr += 1;
        v["nr"] = json!(self.nr);
        self.w.type_(&v.to_string());
        let n = self.nr;
        until("an answer", 90, || self.all().iter().any(|v| v["type"] == "answer" && v["to"] == n));
        self.all().into_iter().find(|v| v["type"] == "answer" && v["to"] == n).unwrap()
    }
    fn question(&self, step: &str) -> Value {
        let find = || self.state()["questions"].as_array().and_then(|l| l.iter().find(|q| q["step"] == step).cloned());
        let t = Instant::now();
        loop { if let Some(q) = find() { return q; } assert!(t.elapsed().as_secs() < 150, "no {} in {}", step, self.w.text()); std::thread::sleep(Duration::from_millis(300)); }
    }
    fn ended(&self, state: &str) { until(state, 200, || self.state()["ended"].as_array().map_or(false, |l| l.iter().any(|x| x["state"] == state))); }
    fn yes(&mut self, q: &Value, amount: &str) -> Value { self.say(json!({ "do": "yes", "terms": q["terms"], "amount": amount })) }
}
/// Fixed fields, and no sentence in any of them
fn only_data(v: &Value) {
    let fields = ["type", "swaps", "ended", "questions", "offers", "trouble", "id", "buysJJ", "jj", "other", "state", "until", "onAgain", "by", "withinMs", "elseLost", "coin", "units", "places", "text", "maker", "slot", "sellsJJ", "least",
        "step", "swap", "offer", "with", "give", "get", "getAt", "giveTo", "paysFrom", "coinsThere", "lockedForMs", "otherLockedForMs", "mustBeOnWithinMs", "answerWithinMs", "mayDecline", "fee", "claimFeeUpTo", "claimFeeAtMost", "otherFeeEach", "terms", "to", "ok", "error"];
    match v {
        Value::Object(o) => for (k, v) in o {
            assert!(fields.contains(&k.as_str()), "field {}", k);
            // the written amount is the only text with a decimal mark
            if k == "text" { let t = v.as_str().unwrap(); assert!(!t.is_empty() && t.len() < 40 && t.chars().all(|c| c.is_ascii_digit() || ".,".contains(c)), "no amount: {}", t); } else { only_data(v); }
        },
        Value::Array(l) => l.iter().for_each(only_data),
        Value::String(t) => assert!(t.len() < 100 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'), "a sentence: {}", t),
        _ => {}
    }
}
/// The program that opens the room in `the_room_ends_with_whoever_opened_it`; does nothing as a test
#[test]
fn opens_a_room_and_is_killed() {
    let Ok(dir) = std::env::var("JJ_TEST_ROOM") else { return };
    let p = program(&PathBuf::from(dir)).env("JJ_INPUT", "json").stdin(Stdio::piped()).stdout(Stdio::inherit()).spawn().unwrap();
    writeln!(p.stdin.as_ref().unwrap(), "{}", json!({ "kalan": ["swap-room"], "sec": { "node": std::env::var("JJ_TEST_NODE").unwrap() }, "parola": PASSWORD })).unwrap();
    println!("opened");
    std::thread::sleep(Duration::from_secs(150));
}
/// Killed, not closed, and the room just waits for a node that does not answer: it is gone within seconds all the same
#[test]
fn the_room_ends_with_whoever_opened_it() {
    let s = setup("killed", "NIM-test", true);
    // a node that takes connections and says nothing
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mute = format!("http://{}", silent.local_addr().unwrap());
    let (asked, met) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let mut held = Vec::new(); while let Ok((c, _)) = silent.accept() { held.push(c); let _ = asked.send(()); } });
    for node in [s.url(1), mute.clone()] {
        let mut p = Command::new(std::env::current_exe().unwrap()).args(["--exact", "opens_a_room_and_is_killed", "--nocapture"]).env("JJ_TEST_ROOM", &s.taker.dir).env("JJ_TEST_NODE", &node).stdout(Stdio::piped()).spawn().unwrap();
        // both write to this pipe: it ends when both are gone
        let (tx, out) = (std::sync::mpsc::channel(), BufReader::new(p.stdout.take().unwrap()));
        let (tx, rx) = tx;
        std::thread::spawn(move || { for l in out.lines().map_while(Result::ok) { let _ = tx.send(l); } });
        if node == mute { met.recv_timeout(Duration::from_secs(60)).expect("the room asks its node"); }
        else { while !rx.recv_timeout(Duration::from_secs(60)).expect("a state").contains("\"type\":\"state\"") {} }
        p.kill().unwrap();
        p.wait().unwrap();
        let t = Instant::now();
        loop { match rx.recv_timeout(Duration::from_secs(10)) { Ok(_) => assert!(t.elapsed().as_secs() < 10), Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break, Err(_) => panic!("the room is still there") } }
    }
}
fn error(a: &Value) -> &str { assert_eq!(a["ok"], false, "{}", a); a["error"].as_str().unwrap() }

/// A whole swap by data alone. Nothing happens on other terms than those that were shown, or on another amount, and nothing secret goes out.
#[test]
fn a_swap_by_data() {
    let s = setup("room", "NIM-test", true);
    let post = |other: &str| assert!(s.wallet(true, &["offer-post", "sell", "5", "NIM-test", other, "--least", "2"]).ended());
    post("70");
    until("the offer at the other node", 30, || s.offers(1).len() == 1);
    // the list needs no password
    let mut l = s.data(false, &["offers"], false);
    assert!(l.ended());
    let l: Value = serde_json::from_str(&l.text()).unwrap();
    let old = l["offers"][0].clone();
    assert_eq!((&old["jj"]["text"], &old["other"]["units"], &old["other"]["places"], &old["sellsJJ"]), (&json!("5"), &json!(70 * s.unit()), &json!(5), &json!(true)));
    // a password that is not the one: the program ends by itself, while whoever opened it still holds the pipe
    let mut wrong = s.data(false, &["swap-room"], false);
    let t = Instant::now();
    while wrong.p.try_wait().unwrap().is_none() { assert!(t.elapsed().as_secs() < 30, "the room does not end"); std::thread::sleep(Duration::from_millis(100)); }
    assert!(!wrong.ended());
    let (mut maker, mut taker) = (s.room(true), s.room(false));
    let take = |jj: &str, offer: &Value| json!({ "do": "take", "offer": offer["id"], "jj": jj });
    assert_eq!(error(&taker.say(take("1", &old))), "amount");
    assert_eq!(error(&taker.say(json!({ "do": "take", "offer": "x", "jj": "3" }))), "changed");
    // nothing else can be done through this pipe, whatever is asked for
    let (to, before) = (&s.maker.address, s.jj(1, &s.taker.address));
    for other in [json!({ "do": "send", "to": to, "amount": "1", "jj": "1" }), json!({ "do": "name", "name": "room" }), json!({ "do": "words" }), json!({ "kalan": ["send", to, "1"], "sec": {}, "parola": PASSWORD }), json!({ "do": ["yes"], "terms": 1 }), json!({ "do": "pay" }),
        json!({ "do": "offer-post" }), json!({ "do": "yes ", "terms": "0".repeat(64) }), json!({ "do": null }), json!({})] { assert_eq!(error(&taker.say(other.clone())), "input", "{}", other); }
    taker.w.type_("no json");
    assert!(get_json(&format!("{}/pending", s.url(1))).unwrap().as_array().unwrap().is_empty() && s.jj(1, &s.taker.address) == before);
    assert!(taker.say(take("3", &old))["ok"] == true);
    let terms = |r: &Room| r.all().into_iter().rev().find(|v| v["type"] == "terms").unwrap()["terms"].clone();
    let first = terms(&taker);
    assert_eq!((&first["step"], &first["give"]["text"], &first["get"]["text"]), (&json!("take-offer"), &json!("42"), &json!("3")));
    for wrong in ["", "3", "41", "42,1", "yes"] { assert_eq!(error(&taker.yes(&first, wrong)), "amount", "{}", wrong); }
    // the maker changes the price before the yes
    post("80");
    until("the new price at the other node", 60, || s.offers(1)[0]["offer"]["other"].as_u64() == Some(80 * s.unit()));
    assert_eq!(error(&taker.yes(&first, "42")), "changed");
    assert!(s.offers(0).len() == 1 && get_json(&format!("{}/takes/{}", s.url(1), s.taker.address)).unwrap()["takes"].as_array().unwrap().is_empty(), "nobody was told anything");
    let mut l = s.data(false, &["offers"], false);
    assert!(l.ended());
    let new = serde_json::from_str::<Value>(&l.text()).unwrap()["offers"][0].clone();
    assert!(taker.say(take("3", &new))["ok"] == true);
    let second = terms(&taker);
    assert!(taker.yes(&second, "48")["ok"] == true);
    // the maker sees the terms, and locks only on exactly these
    let q = maker.question("lock-jj");
    assert_eq!((&q["give"]["text"], &q["get"]["text"], &q["coinsThere"], &q["paysFrom"]), (&json!("3"), &json!("48"), &json!(true), &json!(s.at(&s.taker))));
    // what locking costs is part of the terms: a yes is a yes to this fee
    assert_eq!((&q["fee"]["units"], &q["fee"]["coin"]), (&json!(jj_core::chain::MIN_FEE), &json!("JJ")));
    assert!(first["fee"].is_null(), "this step pays none");
    assert_eq!(error(&maker.yes(&q, "48")), "amount");
    assert_eq!(error(&maker.yes(&first, "3")), "changed");
    assert_eq!(error(&maker.say(json!({ "do": "yes", "amount": "3" }))), "input");
    // the coins are gone after the terms were shown
    s.model.lock().unwrap().give(&s.at(&s.taker), 1);
    assert_eq!(error(&maker.yes(&q, "3")), "changed");
    s.model.lock().unwrap().give(&s.at(&s.taker), 100 * s.unit());
    assert!(get_json(&format!("{}/swaps/{}", s.url(0), s.maker.address)).unwrap()["locks"].as_array().unwrap().is_empty(), "nothing is locked");
    // and the program declines that buyer, who is told so and can take the offer again once it has changed
    until("declined", 150, || taker.state()["swaps"].as_array().map_or(false, |l| l.iter().any(|x| x["state"] == "declined")));
    for v in taker.all() { assert!(v["swaps"].as_array().map_or(true, |l| l.len() < 2), "one request, one line: {}", v); }
    post("90");
    until("the third price at the other node", 60, || s.offers(1)[0]["offer"]["other"].as_u64() == Some(90 * s.unit()));
    let mut l = s.data(false, &["offers"], false);
    assert!(l.ended());
    let third = serde_json::from_str::<Value>(&l.text()).unwrap()["offers"][0].clone();
    assert!(taker.say(take("3", &third))["ok"] == true);
    let terms = terms(&taker);
    assert!(taker.yes(&terms, "54,0")["ok"] == true);
    let q = maker.question("lock-jj");
    assert_eq!(maker.yes(&q, "3")["ok"], true);
    assert_eq!(error(&maker.yes(&q, "3")), "changed", "once");
    let q = taker.question("lock-coins");
    // the claim that follows costs something too, and that is said before the coins are locked
    assert_eq!((&q["claimFeeUpTo"]["units"], &q["claimFeeUpTo"]["coin"], &q["otherFeeEach"]), (&json!(jj_core::wallet_cli::FEE_CAP), &json!("JJ"), &json!(null)));
    // both sides of the promise about the fee stand in what is agreed to
    assert_eq!((q["claimFeeUpTo"]["units"].as_i64(), q["claimFeeAtMost"]["units"].as_i64()), (Some(UNIT / 100), q["get"]["units"].as_i64().map(|n| n / 2)), "{q}");
    assert_eq!((&q["give"]["text"], &q["get"]["text"], &q["mayDecline"]), (&json!("54"), &json!("3"), &json!(false)));
    assert_eq!(error(&taker.say(json!({ "do": "no", "terms": q["terms"] }))), "failed");
    let open = maker.state()["swaps"][0].clone();
    assert!(open["onAgain"]["withinMs"].as_i64().unwrap() > 3_600_000 && open["onAgain"]["elseLost"] == false && open["buysJJ"] == false && open["until"].as_i64().unwrap() > now() + 20 * 3_600_000, "{}", open);
    assert!(taker.yes(&q, "54")["ok"] == true);
    // seen without the password: this swap needs the program
    let mut l = s.data(false, &["swaps"], false);
    assert!(l.ended());
    assert!(serde_json::from_str::<Value>(&l.text()).unwrap()["swaps"].as_array().unwrap().iter().any(|x| x["state"] == "locked" && x["onAgain"]["elseLost"] == true && x["onAgain"]["by"].as_i64().unwrap() > now() + 20 * 3_600_000), "{}", l.text());
    taker.ended("complete");
    maker.ended("complete");
    assert!(s.jj(0, &s.taker.address) > 2 * UNIT);
    for r in [&maker, &taker] { for v in r.all() { only_data(&v); } }
    for (r, p) in [(&maker, &s.maker), (&taker, &s.taker)] {
        let t = r.w.text();
        let keystore = std::fs::read_to_string(p.dir.join("cuzdan.json")).unwrap();
        let files: Vec<String> = std::fs::read_dir(p.dir.join("takas")).unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path()).ok()).collect();
        let secret = files.iter().filter_map(|f| serde_json::from_str::<Value>(f).ok()).find_map(|v| v["notes"]["secret"].as_str().map(String::from));
        for bad in [Some(PASSWORD.to_string()), Some(hex::encode(&p.seed[..16])), secret, serde_json::from_str::<Value>(&keystore).unwrap()["sifre"]["veri"].as_str().map(String::from), Some(p.dir.display().to_string())].into_iter().flatten() { assert!(!t.contains(&bad), "{} went out", bad); }
    }
    // the window is closed: the program ends
    maker.w.input = None;
    let t = Instant::now();
    while maker.w.p.try_wait().unwrap().is_none() { assert!(t.elapsed().as_secs() < 10, "still there"); std::thread::sleep(Duration::from_millis(200)); }
    assert!(maker.w.ended(), "it ends in order");
}

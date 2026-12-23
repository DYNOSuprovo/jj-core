// An offer is taken and becomes a whole swap: the real program for both people, each at a node of its own, on a JJ chain that is really mined, against small
// models of the two other chains behind HTTP. Both directions, both coins. Also: what the maker's program does when the terms change under its feet.
// Run: cargo test --release --test take_run   (about 90 s)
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
impl Drop for Setup { fn drop(&mut self) { for n in &mut self.nodes { let _ = n.kill(); let _ = n.wait(); } let _ = std::fs::remove_dir_all(&self.dir); } }
fn program(dir: &PathBuf) -> Command { let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet")); c.env("JJ_DATA", dir).env_remove("JJ_INPUT").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()); c }
fn until(what: &str, seconds: u64, f: impl Fn() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed().as_secs() < seconds, "waited {} s for: {}", seconds, what); std::thread::sleep(Duration::from_millis(300)); } }
/// `sells`: the maker's offer. Whoever sells the JJ is the miner; whoever buys them gets coins.
fn setup(name: &str, coin: &'static str, sells: bool) -> Setup {
    let dir = std::env::temp_dir().join(format!("jj-take-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let person = |n: &str| { let d = dir.join(n); std::fs::create_dir_all(&d).unwrap(); let w = new_mnemonic(); std::fs::write(d.join("cuzdan.json"), write_keystore(&w, PASSWORD, 1).unwrap().to_string()).unwrap(); let s = seed(&w, ""); Person { address: account(&s, 0).address, seed: s, dir: d } };
    let (maker, taker) = (person("maker"), person("taker"));
    let model = Arc::new(Mutex::new(if coin == "NIM-test" { Model::Nim(nim::Nim { height: 1000, name: "TestAlbatross", ..Default::default() }) } else { Model::Xrp(ledger::Ledger { seq: 100, network: 1, ..Default::default() }) }));
    let free = || TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut s = Setup { ports: [free(), free()], other: serve(model.clone()), dir, maker, taker, nodes: Vec::new(), model, coin };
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
        s.nodes.push(c.spawn().unwrap());
    }
    for i in 0..2 { until("JJ of the seller", 120, || s.jj(i, &seller) > 20 * UNIT); }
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
        let node = self.url(usize::from(!maker));
        let mut c = program(if maker { &self.maker.dir } else { &self.taker.dir });
        let mut p = c.args(args).args(["--node", &node, if self.coin == "NIM-test" { "--nimiq" } else { "--xrp" }, &self.other]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let (text, mut out) = (Arc::new(Mutex::new(String::new())), BufReader::new(p.stdout.take().unwrap()));
        let t2 = text.clone();
        std::thread::spawn(move || loop { let mut l = String::new(); match out.read_line(&mut l) { Ok(n) if n > 0 => t2.lock().unwrap().push_str(&l), _ => return } });
        let mut w = Wallet { input: p.stdin.take().unwrap(), p, text };
        w.type_(PASSWORD);
        w
    }
}
struct Wallet { p: Child, input: ChildStdin, text: Arc<Mutex<String>> }
impl Drop for Wallet { fn drop(&mut self) { let _ = self.p.kill(); let _ = self.p.wait(); } }
impl Wallet {
    fn type_(&mut self, l: &str) { writeln!(self.input, "{}", l).unwrap(); }
    fn text(&self) -> String { self.text.lock().unwrap().clone() }
    fn see(&self, what: &str, seconds: u64) { let t = Instant::now(); while !self.text().contains(what) { assert!(t.elapsed().as_secs() < seconds, "waited {} s for \"{}\" in:\n{}", seconds, what, self.text()); std::thread::sleep(Duration::from_millis(200)); } }
    fn ended(&mut self) -> bool { let r = self.p.wait().unwrap(); std::thread::sleep(Duration::from_millis(300)); r.success() }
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
        assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains(says), "{:?}: {}", args, String::from_utf8_lossy(&o.stderr));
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

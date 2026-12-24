// A whole swap of JJ against NIM between two people (src/swap_run.rs), on a real JJ chain in memory and a small model of Nimiq's chain that follows the
// rules of its locks. Every way to stop in the middle has to end with both paid or both refunded. Run: cargo test --release --test swap_run
use jj_core::chain::{Chain, Config, MIN_FEE, UNIT};
use jj_core::deal::*;
use jj_core::nimiq::{self, read_address, write_address, Nimiq};
use jj_core::swap_run::*;
use jj_core::wallet::account_from_seed;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};

mod nimiq_model;
use nimiq_model::{after, Nim};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const NIM: u64 = 100_000;

// ---------------------------------------------------------------- JJ: the real chain, and the answers of a node
/// `hides`: from this height down it hands out no block
struct Node { z: RefCell<Chain>, now: Cell<i64>, hides: Cell<i64> }
impl Node {
    fn new() -> Node {
        let r = json!({ "network": "jj-x", "networkSigHeight": 1, "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": 1 });
        Node { z: RefCell::new(Chain::new_(Config::from_rules(&r, 1))), now: Cell::new(1_800_000_000_000), hides: Cell::new(0) }
    }
    fn block(&self, miner: &str) {
        let mut z = self.z.borrow_mut();
        let tip = z.tip.clone();
        // the difficulty is not what is tried here
        let (mut b, work) = z.candidate(miner, 500, self.now.get());
        jj_core::chain::find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        z.add_block(&b, i64::MAX).unwrap_or_else(|e| panic!("{} on {}", e, tip));
    }
}
impl Jj for Node {
    fn get(&self, path: &str) -> Option<Value> {
        let z = self.z.borrow();
        let d = z.state();
        let part = path.rsplit('/').next().unwrap();
        Some(match path.split('/').nth(1).unwrap() {
            "rules" => json!({ "network": "jj-x", "minFee": MIN_FEE, "swapHeight": 1 }),
            "pending" => json!(z.pending),
            "seq" => json!({ "sira": d.seq.get(part).copied().unwrap_or(0) + z.pending.iter().filter(|t| t["gon"] == part).count() as i64 }),
            "tip" => json!({ "tepe": z.tip }),
            "block" => { let b = (*z.block(part)?).clone(); if b["yukseklik"].as_i64().unwrap() <= self.hides.get() { json!({ "hata": "none" }) } else { b } }
            "swap" => { let l = d.swaps.get(part); json!({ "height": z.height_at(&z.tip), "time": d.time, "lock": l.map(|l| json!({ "from": l.from, "to": l.to, "amount": l.amount, "hash": l.hash, "height": l.height, "time": l.time, "returns": l.returns })), "final": l.is_some() }) }
            x => panic!("{}", x),
        })
    }
    fn send(&self, tx: &Value) -> Option<Value> { Some(json!({ "sonuc": self.z.borrow_mut().admit_tx(tx, 5000, 100) })) }
}
// ---------------------------------------------------------------- the two people
struct Person { keys: Keys, nim: SigningKey, disk: RefCell<Option<Value>>, crash: Cell<bool> }
impl Person { fn nim_address(&self) -> String { write_address(&nimiq::address_of(self.nim.verifying_key().as_bytes())) } fn new(n: u8) -> Person { Person { keys: Keys { jj: account_from_seed([n; 32]), secrets: [n + 50; 32] }, nim: SigningKey::from_bytes(&[n + 100; 32]), disk: RefCell::new(None), crash: Cell::new(false) } } }
/// what the node "b" says instead of the truth: method, parameters, the true answer
type Lie = Box<dyn Fn(&str, &Value, Option<Value>) -> Option<Value>>;
/// A JJ node that asks for another fee
struct Costly<'a>(&'a Node, i64);
impl Jj for Costly<'_> {
    fn get(&self, path: &str) -> Option<Value> { let mut v = self.0.get(path)?; if path == "/rules" { v["minFee"] = json!(self.1); } Some(v) }
    fn send(&self, tx: &Value) -> Option<Value> { self.0.send(tx) }
}
struct Both { lie: RefCell<Option<Lie>>, jj: Node, nim: RefCell<Nim>, seller: Person, buyer: Person, coin: &'static str, nodes: Vec<String> }
const NETWORK: &str = "jj-x";
const JJ: i64 = 4 * UNIT;
const PRICE: i64 = 70 * NIM as i64;
impl Both {
    fn new(coin: &'static str) -> Both {
        let b = Both { lie: RefCell::new(None), jj: Node::new(), nim: RefCell::new(Nim { height: 10, name: if coin == "NIM" { "MainAlbatross" } else { "TestAlbatross" }, ..Default::default() }), seller: Person::new(1), buyer: Person::new(2), coin, nodes: vec!["a".into(), "b".into(), "c".into()] };
        for _ in 0..4 { b.jj.now.set(b.jj.now.get() + MINUTE); b.jj.block(&b.seller.keys.jj.address); }
        b.nim.borrow_mut().balance.insert(b.buyer.nim_address(), 100 * NIM);
        b
    }
    /// what this person's program does; what it knows comes from the disk and goes there
    fn with<T>(&self, p: &Person, f: impl FnOnce(&World) -> T) -> T {
        let ask = |u: &str, m: &str, v: Value| { let t = self.nim.borrow_mut().say(m, &v); match &*self.lie.borrow() { Some(l) if u == "b" => l(m, &v, t), _ => t } };
        let save = |k: &Kept| { *p.disk.borrow_mut() = Some(k.json()); if p.crash.replace(false) { Err("crash".to_string()) } else { Ok(()) } };
        let chain = Nimiq { key: p.nim.clone(), net: nimiq::net(self.coin).unwrap(), nodes: &self.nodes, ask: &ask };
        f(&World { jj: &self.jj, network: NETWORK, other: &chain, now: self.jj.now.get(), save: &save })
    }
    fn file(&self, p: &Person) -> Kept { Kept::read(p.disk.borrow().as_ref().unwrap()).unwrap() }
    fn secret(&self) -> String { let k = self.file(&self.seller); hex::encode(secret(&self.seller.keys, &k.ask, k.salt.as_ref().unwrap())) }
    fn go(&self, p: &Person) -> Result<Said, String> { let mut k = self.file(p); self.with(p, |w| go_on(&mut k, &p.keys, w, None)) }
    /// a minute passes on both chains
    fn minute(&self) { for _ in 0..6 { self.jj.now.set(self.jj.now.get() + 10_000); self.nim.borrow_mut().height += 9; self.nim.borrow_mut().block(self.jj.now.get()); } self.jj.block(&account_from_seed([9; 32]).address); }
    fn money(&self) -> (i64, i64, u64, u64) {
        let z = self.jj.z.borrow();
        let j = |p: &Person| z.state().balance.get(&p.keys.jj.address).copied().unwrap_or(0);
        let n = |p: &Person| self.nim.borrow().balance.get(&p.nim_address()).copied().unwrap_or(0);
        (j(&self.seller), j(&self.buyer), n(&self.seller), n(&self.buyer))
    }
    fn asked(&self) -> Ask { let k = self.with(&self.buyer, |w| ask(&self.buyer.keys, w.other, "jj-x", JJ, PRICE, self.jj.now.get() + HOUR)); *self.buyer.disk.borrow_mut() = Some(k.json()); Ask::from_text(&k.ask.text(&self.buyer.keys.jj)).unwrap() }
    /// up to the seller's answer, with the JJ locked in a block
    fn locked(&self) -> Deal {
        let a = self.asked();
        let k = self.with(&self.seller, |w| lock(&a, &self.seller.keys, w, None)).unwrap();
        self.minute();
        Deal::from_text(&k.deal.unwrap().text(&self.seller.keys.jj)).unwrap()
    }
    fn pay(&self, d: Deal) -> Result<(), String> { let mut k = self.file(&self.buyer); self.with(&self.buyer, |w| pay(&mut k, d, &self.buyer.keys, w, jj_core::swap_run::claim_most(None, JJ))) }
    /// both programs run, or one of them; until both say Done or the time is up
    fn run(&self, seller: bool, buyer: bool, minutes: i64) -> (Option<String>, Option<String>) {
        let mut done = (None, None);
        for _ in 0..minutes {
            if seller && done.0.is_none() { if let Ok(Said::Done(t)) = self.go(&self.seller) { done.0 = Some(t.to_string()); } }
            if buyer && done.1.is_none() { if let Ok(Said::Done(t)) = self.go(&self.buyer) { done.1 = Some(t.to_string()); } }
            if (done.0.is_some() || !seller) && (done.1.is_some() || !buyer) { break; }
            self.minute();
        }
        done
    }
    /// JJ and NIM changed hands, or neither did
    fn swapped(&self, before: (i64, i64, u64, u64)) -> bool {
        let (s, b, ns, nb) = self.money();
        let fees = 3 * MIN_FEE;
        let paid = before.0 - s >= JJ && before.0 - s <= JJ + fees && b - before.1 >= JJ - fees && ns == PRICE as u64 && before.3 - nb == PRICE as u64;
        let back = before.0 - s <= fees && s <= before.0 && b == before.1 && ns == 0 && nb == before.3;
        assert!(paid || back, "before {:?}, after {:?}", before, (s, b, ns, nb));
        paid
    }
}

#[test]
fn both_are_paid() {
    for coin in ["NIM", "NIM-test"] {
        let b = Both::new(coin);
        let before = b.money();
        let d = b.locked();
        b.pay(d).unwrap();
        let (s, y) = b.run(true, true, 30);
        assert!(s.unwrap().starts_with("The swap is complete") && y.unwrap().starts_with("The swap is complete"));
        assert!(b.swapped(before), "{}", coin);
        // once more changes nothing
        let after = b.money();
        for p in [&b.seller, &b.buyer] { assert!(matches!(b.go(p), Ok(Said::Done(_)))); }
        b.minute();
        assert_eq!(b.money(), after);
    }
}
/// The same two people swap once more: the lock of the first swap, empty by now, has nothing to do with the second one
#[test]
fn an_older_lock_of_the_same_buyer_does_not_confuse() {
    let b = Both::new("NIM");
    let d = b.locked();
    b.pay(d).unwrap();
    b.run(true, true, 30);
    b.nim.borrow_mut().balance.insert(b.seller.nim_address(), 0);
    let before = b.money();
    let d = b.locked();
    for _ in 0..3 { let Ok(Said::Wait(t)) = b.go(&b.seller) else { panic!() }; assert!(t.contains("has not locked anything yet"), "{}", t); b.minute(); }
    b.nim.borrow_mut().balance.insert(b.buyer.nim_address(), 100 * NIM);
    let before = (before.0, before.1, before.2, 100 * NIM);
    b.pay(d).unwrap();
    b.run(true, true, 30);
    assert_eq!(b.money().2, PRICE as u64);
    assert!(b.money().1 - before.1 >= JJ - 3 * MIN_FEE);
}
#[test]
fn the_buyer_never_pays() {
    let b = Both::new("NIM");
    let before = b.money();
    b.locked();
    let (s, _) = b.run(true, false, 26 * 60);
    assert!(s.unwrap().contains("Your JJ are back"));
    assert!(!b.swapped(before));
}
/// A request that nobody answers ends by itself. Until then an answer that was made in time can be used, and afterwards none: coins that were locked for
/// a request that is closed would be forgotten.
#[test]
fn a_request_without_an_answer_ends() {
    let b = Both::new("NIM");
    let a = b.asked();
    let before = b.money();
    let last = a.until + ANSWER_MS;
    let text = |now: i64| { b.jj.now.set(now); match b.go(&b.buyer) { Ok(Said::Wait(t)) => (false, t), Ok(Said::Done(t)) => (true, t), x => panic!("{:?}", x) } };
    assert!(text(a.until).1.contains("Wait for the seller's answer"));
    assert!(text(a.until + 1).1.contains("can still be used until"));
    assert!(!text(last + CLOSE_MS).0);
    let (over, t) = text(last + CLOSE_MS + 1);
    assert!(over && t.contains("you have not locked anything"), "{}", t);
    assert_eq!(b.money(), before);
}
/// The seller locks in the last moment, and the answer arrives after the end of the request
#[test]
fn an_answer_that_was_made_in_time_can_be_used_after_the_end() {
    for minutes in [90, 125] {
        let b = Both::new("NIM");
        let a = b.asked();
        while b.jj.now.get() + MINUTE <= a.until { b.minute(); }
        let before = b.money();
        let k = b.with(&b.seller, |w| lock(&a, &b.seller.keys, w, None)).unwrap();
        for _ in 0..minutes { b.minute(); }
        assert!(matches!(b.go(&b.buyer), Ok(Said::Wait(_))));
        let paid = b.pay(k.deal.unwrap());
        assert_eq!(paid.is_ok(), minutes == 90, "{:?}", paid);
        if paid.is_ok() { b.run(true, true, 30); assert!(b.swapped(before)); }
    }
}
/// Also when the clock is set back afterwards, or the lock would be long enough
#[test]
fn nothing_is_paid_for_a_request_that_is_over() {
    let b = Both::new("NIM");
    let d = b.locked();
    let mut k = b.file(&b.buyer);
    k.notes.insert("over".into(), json!("The request is over."));
    let e = b.with(&b.buyer, |w| pay(&mut k, d, &b.buyer.keys, w, jj_core::swap_run::claim_most(None, JJ))).unwrap_err();
    assert!(e.contains("over") && b.nim.borrow().waiting.is_empty(), "{}", e);
}
#[test]
fn the_seller_never_takes() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.pay(d).unwrap();
    let (_, y) = b.run(false, true, 4 * 60);
    assert!(y.unwrap().contains("Your NIM are back"));
    b.run(true, false, 25 * 60);
    assert!(!b.swapped(before));
}
/// The seller takes the coins in the last moment that the program allows, and the buyer's computer is off for the next 19 hours
#[test]
fn the_buyer_sleeps_for_nineteen_hours() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.pay(d).unwrap();
    for _ in 0..75 { b.minute(); }
    let (s, _) = b.run(true, false, 10);
    assert!(s.unwrap().starts_with("The swap is complete"));
    for _ in 0..19 * 60 { b.minute(); }
    let (_, y) = b.run(false, true, 10);
    assert!(y.unwrap().starts_with("The swap is complete"));
    assert!(b.swapped(before));
}
/// The program dies right after it has written the file, before it sends anything, at every step in turn
#[test]
fn a_crash_at_every_step() {
    for crash in 0..8 {
        let b = Both::new("NIM");
        let before = b.money();
        let a = b.asked();
        let mut count = 0;
        let mut dies = |p: &Person| { if count == crash { p.crash.set(true); } count += 1; };
        dies(&b.seller);
        let r = b.with(&b.seller, |w| lock(&a, &b.seller.keys, w, None));
        assert_eq!(r.is_err(), crash == 0);
        for _ in 0..3 { let _ = b.go(&b.seller); b.minute(); }
        let d = b.file(&b.seller).deal.unwrap();
        dies(&b.buyer);
        let r = b.pay(d);
        assert_eq!(r.is_err(), crash == 1, "{:?}", r);
        for _ in 0..12 {
            dies(&b.seller);
            let _ = b.go(&b.seller);
            dies(&b.buyer);
            let _ = b.go(&b.buyer);
            b.seller.crash.set(false);
            b.buyer.crash.set(false);
            b.minute();
        }
        b.run(true, true, 30);
        assert!(b.swapped(before), "crash {}", crash);
    }
}
/// A block takes in the claim just when the buyer's program, started again, has written the next one into its file: the JJ have arrived, and it says so
#[test]
fn an_earlier_claim_of_the_buyer_counts() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.pay(d).unwrap();
    while !matches!(b.go(&b.buyer), Ok(Said::Did(_))) { let _ = b.go(&b.seller); b.minute(); }
    let mut k = b.file(&b.buyer);
    k.notes["take"]["imza"] = json!("ab".repeat(64));
    *b.buyer.disk.borrow_mut() = Some(k.json());
    let (_, y) = b.run(true, true, 30);
    assert!(y.as_ref().unwrap().starts_with("The swap is complete"), "{:?}", y);
    assert!(b.swapped(before));
}
/// The node does not hand out the block that would tell where the JJ went: nobody is told an end, neither a good nor a bad one, until it does
#[test]
fn where_the_jj_went_is_never_guessed() {
    // the swap went through / nobody paid / the buyer came back when the JJ had returned
    for case in 0..3 {
        let b = Both::new("NIM");
        let d = b.locked();
        let low = b.jj.get("/swap/x").unwrap()["height"].as_i64().unwrap();
        b.go(&b.seller).unwrap();
        if case != 1 { b.pay(d.clone()).unwrap(); }
        let who = if case == 1 { &b.seller } else { &b.buyer };
        if case == 0 { while !matches!(b.go(&b.buyer), Ok(Said::Did(_))) { let _ = b.go(&b.seller); b.minute(); } b.minute(); }
        else { b.run(case == 2, false, 30); for _ in 0..25 * 60 { b.minute(); } }
        assert!(b.jj.get(&format!("/swap/{}", d.lock)).unwrap()["lock"].is_null());
        let end = b.jj.get("/swap/x").unwrap()["height"].as_i64().unwrap();
        // the newest block is missing, or only the one with the lock: a claim could stand in any of them
        for hidden in if case == 0 { vec![end] } else { vec![end, low + 1, low] } {
            b.jj.hides.set(hidden);
            for _ in 0..2 { match b.go(who) { Ok(Said::Wait(t)) => assert!(t.contains("cannot be seen yet"), "{}", t), x => panic!("case {}, hidden {}: {:?}", case, hidden, x) } }
        }
        // what stands below the lock is not needed
        b.jj.hides.set(low - 1);
        let Ok(Said::Done(t)) = b.go(who) else { panic!() };
        assert!(t.contains(["The swap is complete", "Your JJ are back", "have returned to the seller"][case]), "case {}: {}", case, t);
    }
}
/// A claim that fails on Nimiq is in the chain all the same, with the secret in it. The buyer can take the JJ with it, so the seller must get the NIM too.
#[test]
fn a_failed_claim_shows_the_secret() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.pay(d.clone()).unwrap();
    for _ in 0..3 { b.minute(); }
    assert!(matches!(b.go(&b.seller), Ok(Said::Did(_))));
    // this block refuses it
    { let mut n = b.nim.borrow_mut(); let mut t = n.waiting.pop().unwrap(); t["blockNumber"] = json!(n.height); t["executionResult"] = json!(false); n.all.push(t); }
    b.run(true, true, 30);
    assert!(b.swapped(before));
}
/// Somebody read the seller's file and gave the secret to the buyer, who takes the JJ at once
fn leak(b: &Both, d: &Deal) {
    let secret = b.secret();
    let t = b.buyer.keys.jj.signed(vec![("tur", json!("takas-al")), ("gon", json!(d.ask.buyer)), ("kilit", json!(d.lock)), ("acar", json!(secret)), ("ucret", json!(MIN_FEE)), ("sira", json!(0)), ("ag", json!("jj-x"))]);
    assert_eq!(b.jj.send(&t).unwrap()["sonuc"], json!(null));
    b.minute();
}
#[test]
fn a_secret_that_leaks_after_the_coins_are_locked_costs_the_seller_nothing() {
    // at once, and also so late that the program would not show the secret any more
    for wait in [1, 100] {
        let b = Both::new("NIM");
        let before = b.money();
        let d = b.locked();
        b.go(&b.seller).unwrap();
        b.pay(d.clone()).unwrap();
        for _ in 0..wait { b.minute(); }
        leak(&b, &d);
        assert!(b.run(true, false, 10).0.unwrap().starts_with("The swap is complete"), "{}", wait);
        assert!(b.swapped(before));
    }
}
/// What is on the seller's disk is worth nothing without the key from the wallet's words: the secret is not in it, and another wallet makes another one.
#[test]
fn the_disk_of_the_seller_does_not_hold_the_secret() {
    let b = Both::new("NIM");
    let d = b.locked();
    b.go(&b.seller).unwrap();
    let (secret_, disk) = (b.secret(), b.seller.disk.borrow().as_ref().unwrap().to_string());
    assert!(!disk.contains(&secret_));
    let k = b.file(&b.seller);
    let hash = |x: &[u8]| hex::encode(<sha2::Sha256 as sha2::Digest>::digest(x));
    assert_eq!(hash(&hex::decode(&secret_).unwrap()), d.hash);
    // nothing that can be read there opens the lock: no text, no number, nor its bytes
    let words: Vec<String> = disk.split(|c: char| !c.is_ascii_alphanumeric()).map(String::from).collect();
    for w in &words { assert!(hash(w.as_bytes()) != d.hash && hex::decode(w).map_or(true, |x| hash(&x) != d.hash)); }
    // the thief has the file and his own wallet: no secret is shown, also when the NIM are there
    b.pay(d).unwrap();
    for _ in 0..3 { b.minute(); }
    let thief = Keys { jj: account_from_seed([1; 32]), secrets: [77; 32] };
    let mut x = k.clone();
    assert!(b.with(&b.seller, |w| go_on(&mut x, &thief, w, None)).unwrap_err().contains("did not make the secret"));
}
/// PROTOCOL.md, "Agreeing on a swap": how the secret is made, computed here once more from the text of the document
#[test]
fn how_the_secret_is_made() {
    use hmac::{Hmac, Mac};
    let mac = |key: &[u8], text: &[u8]| { let mut m = Hmac::<sha2::Sha512>::new_from_slice(key).unwrap(); m.update(text); m.finalize().into_bytes().to_vec() };
    let seed = [42u8; 64];
    let k = Keys::from_seed(&seed, account_from_seed([1; 32]));
    let b = Both::new("NIM");
    let (a, salt) = (b.asked(), "ab".repeat(32));
    let s: [u8; 32] = secret(&k, &a, &salt);
    assert_eq!(s.to_vec(), mac(&mac(&seed, b"jj takas sirri")[..32], format!("jj-x|{}|{}", a.id(), salt).as_bytes())[..32]);
    // another network, request, number or wallet: another secret
    let other_net = Ask { network: "jj-y".into(), ..a.clone() };
    assert_ne!(a.id(), other_net.id(), "the id covers the network as well");
    let other_key = Keys::from_seed(&[43; 64], account_from_seed([1; 32]));
    for x in [secret(&k, &other_net, &salt), secret(&k, &Ask { nonce: jj_core::chain::sha("x"), ..a.clone() }, &salt), secret(&k, &a, &"ac".repeat(32)), secret(&other_key, &a, &salt)] { assert_ne!(x, s); }
    // the label is used for swaps only
    let labels: Vec<&str> = jj_core::wire::SIGNED_TEXTS.iter().map(|l| l.0).filter(|l| l.starts_with("jj takas sirri")).collect();
    assert_eq!(labels, ["jj takas sirri"]);
    let uses: usize = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten().filter(|e| e.path().is_file() && e.file_name() != "wire.rs").map(|e| std::fs::read_to_string(e.path()).unwrap().matches("b\"jj takas sirri\"").count()).sum();
    assert_eq!(uses, 1);
    // the same request locked twice: another number each time, of 32 bytes, and what goes over the wire opens the lock
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..20 {
        let b = Both::new("NIM");
        let d = b.locked();
        let k = b.file(&b.seller);
        assert_eq!(k.salt.as_ref().unwrap().len(), 64);
        assert!(seen.insert(k.salt.unwrap()) && seen.insert(b.secret()));
        assert_eq!(hex::encode(<sha2::Sha256 as sha2::Digest>::digest(hex::decode(b.secret()).unwrap())), d.hash);
    }
}
/// The seller's computer starts again while the NIM are locked. Without the password the program says until when it is needed; with it, it goes on.
#[test]
fn after_a_restart_the_password_is_needed_in_time() {
    for given in [true, false] {
        let b = Both::new("NIM");
        let before = b.money();
        let d = b.locked();
        let says = |p: &Person| b.with(p, |w| waits_for(&b.file(p), w)).unwrap();
        assert!(says(&b.seller).contains("no NIM are locked for you yet"));
        b.pay(d).unwrap();
        for _ in 0..3 { b.minute(); }
        b.nim.borrow_mut().off = true;
        assert!(says(&b.seller).contains("cannot be seen now"), "a node that is silent does not mean that nothing is there");
        b.nim.borrow_mut().off = false;
        let t = says(&b.seller);
        assert!(t.contains("have to be taken before") && t.contains("nothing is lost"), "{}", t);
        assert!(says(&b.buyer).contains("the JJ have to be taken before"));
        if given {
            for _ in 0..70 { b.minute(); }
            b.run(true, true, 30);
            assert!(b.swapped(before));
        } else {
            // the last moment that was named is the last one in which the program would act: 30 minutes and the slack before the end
            for _ in 0..75 { b.minute(); }
            assert!(says(&b.seller).contains("have to be taken before"));
            for _ in 0..10 { b.minute(); }
            assert!(says(&b.seller).contains("too late"));
            assert!(b.run(false, true, 120).1.unwrap().contains("Your NIM are back"));
            for _ in 0..25 * 60 { b.minute(); }
            assert!(!b.swapped(before), "both have their own again, without the seller's program");
        }
    }
}
/// Before that no program can help. It must say so plainly, and not that the JJ "are back".
#[test]
fn a_secret_that_leaks_before_the_coins_are_locked_costs_the_jj() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.go(&b.seller).unwrap();
    leak(&b, &d);
    let Ok(Said::Wait(t)) = b.go(&b.seller) else { panic!() };
    assert!(t.contains("never showed it"), "{}", t);
    // if the buyer pays in spite of it, the coins are taken
    assert!(b.run(true, false, 26 * 60).0.unwrap().contains("the JJ are lost"));
    assert!(b.money().0 <= before.0 - JJ);
}
#[test]
fn transactions_that_get_lost_are_sent_again() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.nim.borrow_mut().lose = true;
    b.pay(d).unwrap();
    b.run(true, true, 5);
    b.nim.borrow_mut().lose = false;
    b.run(true, true, 5);
    b.nim.borrow_mut().off = true;
    let (x, y) = (b.go(&b.seller), b.go(&b.buyer));
    assert!(x.is_err(), "a node that does not answer: {:?}", x);
    // the buyer has the secret and the JJ by now: the other chain is not needed any more
    assert!(matches!(&y, Ok(Said::Done(t)) if t.starts_with("The swap is complete")), "{:?}", y);
    for _ in 0..5 { b.minute(); }
    b.nim.borrow_mut().off = false;
    b.run(true, true, 30);
    assert!(b.swapped(before));
}

// ---------------------------------------------------------------- one person cheats, the other one's program refuses
/// what the buyer's program sends instead of the agreed lock
fn cheat(b: &Both, d: &Deal, f: impl FnOnce(&mut nimiq::Tx)) {
    let mut t = nimiq::create(&b.buyer.nim, read_address(&d.receives_at).unwrap(), PRICE as u64, hex::decode(&d.hash).unwrap().try_into().unwrap(), (b.jj.now.get() + 2 * HOUR) as u64, b.nim.borrow().height as u32, nimiq::MAIN);
    f(&mut t);
    t.recipient = t.creates();
    t.proof = t.signature(&b.buyer.nim);
    b.nim.borrow_mut().say("sendRawTransaction", &json!([hex::encode(t.bytes())])).unwrap();
}
#[test]
fn the_seller_does_not_show_the_secret_for_a_wrong_lock() {
    let end = |t: &mut nimiq::Tx, ms: i64| { let n = t.data.len(); let at = u64::from_be_bytes(t.data[n - 8..].try_into().unwrap()) as i64 + ms; t.data[n - 8..].copy_from_slice(&(at as u64).to_be_bytes()); };
    let wrong: Vec<(&str, Box<dyn Fn(&mut nimiq::Tx)>)> = vec![
        ("one Luna less", Box::new(|t| t.value -= 1)),
        ("two rounds", Box::new(|t| t.data[73] = 2)),
        ("Blake2b", Box::new(|t| t.data[40] = 1)),
        ("another hash", Box::new(|t| t.data[50] ^= 1)),
        ("for somebody else", Box::new(|t| t.data[25] ^= 1)),
        ("too short", Box::new(move |t| end(t, -90 * MINUTE))),
    ];
    for (what, f) in wrong {
        let b = Both::new("NIM");
        let before = b.money();
        let d = b.locked();
        cheat(&b, &d, f);
        for _ in 0..20 { b.minute(); assert!(matches!(b.go(&b.seller), Ok(Said::Wait(_))), "{}", what); }
        assert!(!b.file(&b.seller).notes.contains_key("claim"), "{}", what);
        let secret = b.secret();
        assert!(!b.nim.borrow().all.iter().chain(&b.nim.borrow().waiting).any(|t| t.to_string().contains(&secret)), "{}: the secret was shown", what);
        b.run(true, false, 26 * 60);
        assert!(b.money().0 >= before.0 - 3 * MIN_FEE, "{}: the JJ are back", what);
    }
}
#[test]
fn the_buyer_does_not_pay_for_a_wrong_lock() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    let wrong = [
        ("no such lock", Deal { lock: jj_core::chain::sha("x"), ..d.clone() }),
        ("another hash", Deal { hash: jj_core::chain::sha("x"), ..d.clone() }),
        ("another seller", Deal { seller: account_from_seed([7; 32]).address, ..d.clone() }),
        ("a changed price", Deal { ask: Ask { other: PRICE + 1, ..d.ask.clone() }, ..d.clone() }),
        ("no Nimiq address", Deal { receives_at: "NQ07SELLER".into(), ..d.clone() }),
    ];
    for (what, x) in wrong { assert!(b.pay(x).is_err(), "{}", what); }
    // five hours later the JJ lock ends too soon for a new lock on Nimiq
    for _ in 0..5 * 60 { b.minute(); }
    let e = b.pay(d).unwrap_err();
    assert!(e.contains("ends after too few blocks"), "{}", e);
    assert_eq!((b.money().3, b.nim.borrow().waiting.len()), (before.3, 0), "nothing was paid");
}
// ---------------------------------------------------------------- one node lies
/// The node "b" shows a lock for the seller that does not exist, final and with all coins, and that fits the deal to the last byte
fn invented_lock(b: &Both, d: &Deal) {
    let net = if b.coin == "NIM" { nimiq::MAIN } else { nimiq::TEST };
    let t = nimiq::create(&b.buyer.nim, read_address(&d.receives_at).unwrap(), PRICE as u64, hex::decode(&d.hash).unwrap().try_into().unwrap(), (b.jj.now.get() + 2 * HOUR) as u64, b.nim.borrow().height as u32, net);
    let mut v = Nim::read(&t.bytes()).unwrap();
    v["blockNumber"] = json!(1);
    v["executionResult"] = json!(true);
    let (lock, payer) = (write_address(&t.recipient), d.ask.pays_from.clone());
    *b.lie.borrow_mut() = Some(Box::new(move |m, p, truth| match m {
        "getTransactionsByAddress" if p[0] == payer.as_str() => Some(json!(after(&[v.clone()], p))),
        "getTransactionByHash" if p[0] == v["hash"] => Some(v.clone()),
        "getAccountByAddress" if p[0] == lock.as_str() => Some(json!({ "type": "htlc", "balance": PRICE })),
        _ => truth,
    }));
}
#[test]
fn a_lock_that_only_one_node_shows_is_not_believed() {
    for coin in ["NIM", "NIM-test"] {
        let b = Both::new(coin);
        let before = b.money();
        let d = b.locked();
        invented_lock(&b, &d);
        for _ in 0..20 { b.minute(); assert!(matches!(b.go(&b.seller), Ok(Said::Wait(_)))); }
        assert!(!b.nim.borrow().waiting.iter().chain(&b.nim.borrow().all).any(|t| t.to_string().contains(&b.secret())), "the secret was shown");
        assert!(b.run(true, false, 26 * 60).0.unwrap().contains("Your JJ are back"));
        assert!(!b.swapped(before));
    }
}
/// Why real coins stay closed as long as the program believes one node (PROTOCOL.md, "Locked swaps", third condition): alone, the same liar gets the secret
#[test]
fn one_lying_node_alone_gets_the_secret() {
    let mut b = Both::new("NIM-test");
    let d = b.locked();
    invented_lock(&b, &d);
    b.nodes = vec!["b".into()];
    b.go(&b.seller).unwrap();
    assert!(b.nim.borrow().waiting.iter().any(|t| t.to_string().contains(&b.secret())));
}
/// The liar hides the claim from the buyer. One honest node is enough to find the secret.
#[test]
fn a_hidden_claim_is_found_by_the_other_node() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.pay(d).unwrap();
    for _ in 0..3 { b.minute(); }
    *b.lie.borrow_mut() = Some(Box::new(|m, _, truth| if m == "getTransactionsByAddress" { Some(json!([])) } else { truth }));
    for _ in 0..3 { let _ = b.go(&b.buyer); b.minute(); }
    *b.lie.borrow_mut() = None;
    assert!(b.run(true, false, 10).0.unwrap().starts_with("The swap is complete"));
    *b.lie.borrow_mut() = Some(Box::new(|m, _, truth| if m == "getTransactionsByAddress" { Some(json!([])) } else { truth }));
    assert!(b.run(false, true, 10).1.unwrap().starts_with("The swap is complete"));
    assert!(b.swapped(before));
}
/// The seller takes the coins and then buries the claim under failed transactions to the lock's address, which cost nothing there. The buyer is away.
#[test]
fn a_claim_under_a_heap_of_junk_is_found() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.pay(d).unwrap();
    assert!(b.run(true, false, 12).0.unwrap().starts_with("The swap is complete"));
    let lock = b.file(&b.seller).notes["claim"]["lock"].clone();
    for i in 0..1700 { let t = json!({ "hash": format!("junk{}", i), "from": "x", "to": lock, "blockNumber": b.nim.borrow().height, "executionResult": false, "proof": "", "flags": 0 }); b.nim.borrow_mut().all.push(t); }
    assert!(b.run(false, true, 10).1.unwrap().starts_with("The swap is complete"));
    assert!(b.swapped(before));
}
/// The secret is out, and its claim was lost. One node is silent now, or names a wrong height and a wrong amount, and the seller's own JJ node is off.
/// The claim is sent again all the same.
#[test]
fn nothing_holds_up_a_claim_once_the_secret_is_out() {
    for which in 0..2 {
        let b = Both::new("NIM");
        let d = b.locked();
        b.pay(d).unwrap();
        b.nim.borrow_mut().lose = false;
        for _ in 0..200 { b.minute(); b.nim.borrow_mut().lose = true; let _ = b.go(&b.seller); if b.file(&b.seller).notes.contains_key("claim") { break; } b.nim.borrow_mut().lose = false; }
        assert!(b.file(&b.seller).notes.contains_key("claim"));
        b.nim.borrow_mut().lose = false;
        *b.lie.borrow_mut() = Some(if which == 0 { Box::new(|_, _, _| None) } else { Box::new(|m, _, truth| match m { "getBlockNumber" => Some(json!(1)), "getAccountByAddress" => truth.map(|mut a| { if a["type"] == "htlc" { a["balance"] = json!(a["balance"].as_u64().unwrap() + 1); } a }), _ => truth }) });
        let n = b.money().2;
        b.go(&b.seller).unwrap();
        b.minute();
        assert_eq!(b.money().2, n + PRICE as u64, "{}", which);
    }
}
/// The liar says that all is over: that the coins have arrived, or that the lock is empty. Nobody stops looking because of it.
#[test]
fn nobody_stops_because_one_node_says_that_it_is_over() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.pay(d.clone()).unwrap();
    for _ in 0..3 { b.minute(); }
    // the seller has shown the secret, the claim is lost, and the liar says that it went through
    b.nim.borrow_mut().lose = true;
    assert!(matches!(b.go(&b.seller), Ok(Said::Did(_))));
    let (lock, to) = (b.file(&b.buyer).notes["pay"]["lock"].as_str().unwrap().to_string(), d.receives_at.clone());
    *b.lie.borrow_mut() = Some(Box::new(move |m, p, truth| match m {
        "getTransactionsByAddress" if p[0] == to.as_str() => Some(json!([{ "hash": "ab", "from": lock, "to": to, "blockNumber": 1, "executionResult": true, "proof": "", "flags": 0 }])),
        "getAccountByAddress" => Some(json!({ "type": "basic", "balance": 0 })),
        _ => truth,
    }));
    for _ in 0..3 { b.minute(); for p in [&b.seller, &b.buyer] { assert!(!matches!(b.go(p), Ok(Said::Done(_)))); } }
    b.nim.borrow_mut().lose = false;
    b.run(true, true, 30);
    assert!(b.swapped(before));
}
/// A silent node is not an empty one: after the end nobody is told that nothing ever arrived
#[test]
fn silence_is_not_an_empty_list() {
    let b = Both::new("NIM");
    let before = b.money();
    let d = b.locked();
    b.pay(d).unwrap();
    for _ in 0..3 * 60 { b.minute(); }
    *b.lie.borrow_mut() = Some(Box::new(|m, _, truth| if m == "getNetworkId" { truth } else { None }));
    for p in [&b.seller, &b.buyer] { assert!(b.go(p).unwrap_err().contains("does not answer")); }
    *b.lie.borrow_mut() = None;
    assert!(b.run(false, true, 10).1.unwrap().contains("Your NIM are back"));
    for _ in 0..25 * 60 { b.minute(); }
    assert!(!b.swapped(before));
}
#[test]
fn test_coins_and_real_ones_are_kept_apart() {
    // the deal says test coins, the nodes are on the main network: nobody does anything
    let b = Both::new("NIM-test");
    let d = b.locked();
    b.nim.borrow_mut().name = "MainAlbatross";
    assert!(b.pay(d.clone()).unwrap_err().contains("Wrong Nimiq network"));
    b.nim.borrow_mut().name = "TestAlbatross";
    b.pay(d).unwrap();
    b.nim.borrow_mut().name = "MainAlbatross";
    for p in [&b.seller, &b.buyer] { assert!(b.go(p).unwrap_err().contains("Wrong Nimiq network")); }
    // real coins need three different nodes
    let mut b = Both::new("NIM");
    let d = b.locked();
    for few in [&["a"][..], &["a", "b"], &["a", "b", "a"]] { b.nodes = few.iter().map(|x| x.to_string()).collect(); assert!(b.pay(d.clone()).unwrap_err().contains("3 different")); }
}
/// A step of a swap never stands behind an older transaction of the same address that waits with a low fee
#[test]
fn an_address_with_something_waiting_is_refused() {
    let b = Both::new("NIM");
    let a = b.asked();
    let t = jj_core::wallet::transfer_tx_(&b.seller.keys.jj, &b.buyer.keys.jj.address, 5, MIN_FEE, 0, Some("jj-x"));
    assert_eq!(b.jj.send(&t).unwrap()["sonuc"], json!(null));
    assert!(b.with(&b.seller, |w| lock(&a, &b.seller.keys, w, None)).unwrap_err().contains("waiting"));
}

/// The lock pays exactly the fee that stood in the terms, whatever the node asks for by then
#[test]
fn a_lock_pays_the_fee_that_was_agreed_to_or_nothing_is_locked() {
    let b = Both::new("NIM-test");
    let a = b.asked();
    let at = |least: i64, fee: Option<i64>| { let node = Costly(&b.jj, least); b.with(&b.seller, |w| lock(&a, &b.seller.keys, &World { jj: &node, network: NETWORK, other: w.other, now: w.now, save: w.save }, fee)) };
    assert_eq!(jj_core::swap_run::fee_now(&Costly(&b.jj, MIN_FEE), NETWORK, None).unwrap(), MIN_FEE);
    // far too much: not without a fee that was chosen, and not with a lower one either
    let much = 500 * MIN_FEE;
    assert!(jj_core::swap_run::fee_now(&Costly(&b.jj, much), NETWORK, None).is_err());
    assert!(jj_core::swap_run::fee_now(&Costly(&b.jj, much), NETWORK, Some(MIN_FEE)).is_err());
    assert_eq!(jj_core::swap_run::fee_now(&Costly(&b.jj, much), NETWORK, Some(much)).unwrap(), much);
    // the terms said the least fee; the node wants a little more when the yes comes
    assert!(at(2 * MIN_FEE, Some(MIN_FEE)).unwrap_err().contains("fee has changed"));
    assert!(b.jj.z.borrow().pending.is_empty(), "nothing was sent");
    at(MIN_FEE, Some(3 * MIN_FEE)).unwrap();
    assert_eq!(b.jj.z.borrow().pending[0]["ucret"], 3 * MIN_FEE);
}

/// Before the buyer locks, a network that asks for more than was agreed to stops the swap. Afterwards nothing does: the claim goes out with the fee the node asks for, and the
/// program says that it is more. A claim that is not sent loses all the JJ.
#[test]
fn a_dear_claim_stops_the_swap_before_the_lock_and_never_after_it() {
    use jj_core::swap_run::claim_most;
    use jj_core::wallet_cli::FEE_CAP;
    assert_eq!((claim_most(None, JJ), claim_most(Some(MIN_FEE), JJ), claim_most(Some(9 * FEE_CAP), JJ)), (FEE_CAP, FEE_CAP, 9 * FEE_CAP));
    assert_eq!((claim_most(Some(JJ), JJ), claim_most(None, FEE_CAP), jj_core::swap_run::claim_limit(JJ)), (JJ / 2, FEE_CAP / 2, JJ / 2), "never more than half");
    for (asks, chosen, pays, says) in [
        (MIN_FEE, None, MIN_FEE, ""), (FEE_CAP, None, FEE_CAP, ""), (MIN_FEE, Some(3 * MIN_FEE), 3 * MIN_FEE, ""), (3 * FEE_CAP, Some(3 * FEE_CAP), 3 * FEE_CAP, ""),
        (FEE_CAP + 1, None, FEE_CAP + 1, "more than the 0,01 JJ you agreed to"), (JJ / 2, Some(MIN_FEE), JJ / 2, "more than the 0,01 JJ you agreed to"),
        // above half of the lock the node is not followed; nor is an own --fee
        (JJ / 2 + 1, None, JJ / 2, "an impossible fee"), (JJ, None, JJ / 2, "an impossible fee"), (1 << 52, None, JJ / 2, "an impossible fee"), (MIN_FEE, Some(JJ), JJ / 2, ""),
    ] {
        let b = Both::new("NIM");
        let d = b.locked();
        let ask_of = |least: i64, f: &mut dyn FnMut(&World)| { let node = Costly(&b.jj, least); b.with(&b.buyer, |w| f(&World { jj: &node, network: NETWORK, other: w.other, now: w.now, save: w.save })) };
        let mut k = b.file(&b.buyer);
        ask_of(FEE_CAP + 1, &mut |w| assert!(pay(&mut k, d.clone(), &b.buyer.keys, w, FEE_CAP).unwrap_err().contains("unusually high fee")));
        // agreed to or not: a fee above half of the JJ stops it here
        ask_of(JJ / 2 + 1, &mut |w| { assert!(pay(&mut k, d.clone(), &b.buyer.keys, w, JJ).unwrap_err().contains("more than half")); assert!(jj_core::swap_run::payable(&k.ask, &d, w, JJ).is_err()); });
        assert!(!b.file(&b.buyer).notes.contains_key("pay"), "nothing was locked");
        b.pay(d).unwrap();
        assert_eq!(b.file(&b.buyer).notes["claimFee"], FEE_CAP);
        let mut said = None;
        for _ in 0..60 {
            let mut k = b.file(&b.buyer);
            ask_of(asks, &mut |w| said = Some(go_on(&mut k, &b.buyer.keys, w, chosen)));
            if b.file(&b.buyer).notes.contains_key("take") { break; }
            let _ = b.go(&b.seller);
            b.minute();
        }
        let Some(Ok(Said::Did(t))) = &said else { panic!("{asks}: {said:?}") };
        assert!(t.contains(says) && (says.is_empty() == !t.contains("agreed") || asks > JJ / 2), "{asks}: {}", t.1);
        assert_eq!(b.file(&b.buyer).notes["take"]["ucret"], pays, "{asks} {chosen:?}");
        b.minute();
        // the chain takes it, and the end says it once more
        let Ok(Said::Done(t)) = b.go(&b.buyer) else { panic!("{asks}: the JJ did not come") };
        assert!(t.0 == "complete" && t.contains(says), "{}", t.1);
    }
}

/// A JJ node that gives its network another name (None: no name)
struct Renamed<'a>(&'a Node, Option<&'a str>);
impl Jj for Renamed<'_> {
    fn get(&self, path: &str) -> Option<Value> { let mut v = self.0.get(path)?; if path == "/rules" { match self.1 { Some(n) => v["network"] = json!(n), None => { v.as_object_mut().unwrap().shift_remove("network"); } } } Some(v) }
    fn send(&self, tx: &Value) -> Option<Value> { self.0.send(tx) }
}
/// The steps that lock coins refuse a JJ network without a name themselves, whoever calls them
#[test]
fn nothing_is_locked_on_a_network_without_a_name() {
    let b = Both::new("NIM");
    let a = Ask { network: "".into(), ..b.asked() };
    let node = Renamed(&b.jj, None);
    b.with(&b.seller, |w| assert!(lock(&a, &b.seller.keys, &World { jj: &node, network: "", other: w.other, now: w.now, save: w.save }, None).unwrap_err().contains("has no name")));
    assert!(b.jj.z.borrow().pending.is_empty() && b.seller.disk.borrow().is_none(), "nothing was signed");
    let b = Both::new("NIM");
    let d = b.locked();
    let (node, mut k) = (Renamed(&b.jj, None), b.file(&b.buyer));
    b.with(&b.buyer, |w| assert!(pay(&mut k, d, &b.buyer.keys, &World { jj: &node, network: "", other: w.other, now: w.now, save: w.save }, jj_core::swap_run::claim_most(None, JJ)).unwrap_err().contains("has no name")));
    assert!(!k.notes.contains_key("pay"));
}
/// What is signed names the network of the wallet and of the swap, whatever the node calls itself by then
#[test]
fn a_node_that_changes_its_name_gets_no_lock_and_no_claim_for_another_network() {
    for name in [None, Some("jj-y")] {
        let b = Both::new("NIM");
        // the request names the network that the node names: only the wallet's own name is left to stop it
        let a = Ask { network: name.unwrap_or("").into(), ..b.asked() };
        let node = Renamed(&b.jj, name);
        b.with(&b.seller, |w| assert!(lock(&a, &b.seller.keys, &World { jj: &node, network: NETWORK, other: w.other, now: w.now, save: w.save }, None).unwrap_err().contains("another network")));
        assert!(b.jj.z.borrow().pending.is_empty() && b.seller.disk.borrow().is_none(), "nothing was signed");

        let b = Both::new("NIM");
        let d = b.locked();
        let node = Renamed(&b.jj, name);
        let mut k = b.file(&b.buyer);
        b.with(&b.buyer, |w| assert!(pay(&mut k, d.clone(), &b.buyer.keys, &World { jj: &node, network: NETWORK, other: w.other, now: w.now, save: w.save }, jj_core::swap_run::claim_most(None, JJ)).unwrap_err().contains("another network")));
        b.pay(d).unwrap();
        for _ in 0..60 {
            let mut k = b.file(&b.buyer);
            // a wallet of another network leaves this swap alone
            b.with(&b.buyer, |w| { let _ = go_on(&mut k.clone(), &b.buyer.keys, &World { jj: &node, network: "jj-y", other: w.other, now: w.now, save: &|k| { assert!(!k.notes.contains_key("take")); Ok(()) } }, None); });
            b.with(&b.buyer, |w| { let _ = go_on(&mut k, &b.buyer.keys, &World { jj: &node, network: NETWORK, other: w.other, now: w.now, save: w.save }, None); });
            if b.file(&b.buyer).notes.contains_key("take") { break; }
            let _ = b.go(&b.seller);
            b.minute();
        }
        assert_eq!(b.file(&b.buyer).notes["take"]["ag"], NETWORK, "{name:?}");
        b.minute();
        assert!(matches!(b.go(&b.buyer), Ok(Said::Done(t)) if t.0 == "complete"), "the claim counts");
    }
}

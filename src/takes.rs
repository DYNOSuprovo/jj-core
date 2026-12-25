//! Taking an offer of the board (`offers`): the few words that the two sides need before a swap, carried by the nodes like the offers, in memory only and for
//! minutes. Nothing here moves a coin, and nothing here is believed: amounts come from the offer, times and hashes from the own rules and the chain.
//! PROTOCOL.md, "Taking an offer".
//!
//! An offer to sell JJ: the taker sends its request (`deal::Ask`), the maker locks the JJ and answers (`deal::Deal`).
//! An offer to buy JJ: the taker says that it would sell, the maker sends its request, the taker locks the JJ and answers.
//! In both cases the JJ are locked first.
//!
//! Every word carries work like an offer. When there is no room, new takes are refused; one that is there is never pushed out by somebody else's.
use crate::chain::{full, sha, sig_valid};
use crate::deal::{Ask, Deal};
use crate::join::name_ok;
use crate::offers::{work, Board, Posted, OFFER_BITS};
use crate::services::is_address;
use crate::wallet::Account;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// How long a word waits for the next one
pub const TAKE_MS: i64 = 20 * 60_000;
/// How far the clock of whoever wrote it may be ahead. Whoever dates a take ahead holds its place for longer, so it is only what clocks differ by
const AHEAD_MS: i64 = 60_000;
/// Takes on a node, of one offer, and by one address
pub const ROOM: usize = 2000;
pub const PER_OFFER: usize = 20;
pub const PER_TAKER: usize = 5;
/// So many of each offer have a place also when the room is full, up to `MOST`: nobody closes the whole board with takes of offers of their own
pub const FIRST: usize = 2;
pub const MOST: usize = 8000;       // measured: at most 5071 bytes each, so 41 MB, and 8 MB for the declined
/// So many declined takers are remembered; the oldest goes first
pub const DECLINED: usize = 10_000;
/// What is given to another node at once; it accepts 32 MB
const SENT_MAX: usize = 24_000_000;
/// A request has about 750 characters, an answer 1300
const TEXT_MAX: usize = 2000;

/// One message. Those with an even number come from the taker, those with an odd one from the maker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    /// the JJ network's name; "" on the network without one
    pub network: String,
    /// `Offer::id`: the hash of all that the offer says, its maker, its place and its price
    pub offer: String,
    pub maker: String,
    pub taker: String,
    /// how much of the offer
    pub jj: i64,
    pub step: i64,
    /// id of the word before; "" in the first
    pub before: String,
    pub text: String,
    /// with a request: that the address it names as the paying one is the buyer's own (`other::proof`); otherwise ""
    pub proof: String,
    /// ms
    pub made: i64,
    pub until: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed { pub word: Word, pub signature: String, pub stamp: i64 }
/// A take with everything that was said to it. Always sent as a whole, so that a node that missed the beginning needs no second question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Take { pub offer: Posted, pub words: Vec<Signed> }

/// What a word brings
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Brings { Nothing, Ask, Deal }
fn brings(sells: bool, step: usize) -> Option<Brings> { match (sells, step) { (false, 0) => Some(Brings::Nothing), (true, 0) | (false, 1) => Some(Brings::Ask), (true, 1) | (false, 2) => Some(Brings::Deal), _ => None } }

impl Word {
    pub fn json(&self) -> Value { json!({ "network": self.network, "offer": self.offer, "maker": self.maker, "taker": self.taker, "jj": self.jj, "step": self.step, "before": self.before, "text": self.text, "proof": self.proof, "made": self.made, "until": self.until }) }
    fn read(v: &Value) -> Option<Word> {
        let (s, n) = (|k: &str| v[k].as_str().map(String::from), |k: &str| full(v.get(k)));
        let w = Word { network: s("network")?, offer: s("offer")?, maker: s("maker")?, taker: s("taker")?, jj: n("jj")?, step: n("step")?, before: s("before")?, text: s("text")?, proof: s("proof")?, made: n("made")?, until: n("until")? };
        let good = (w.network.is_empty() || name_ok(&w.network)) && is_address(&w.maker) && is_address(&w.taker) && w.maker != w.taker && w.text.len() <= TEXT_MAX && w.proof.len() <= 200 && w.made > 0 && w.until > w.made && w.until - w.made <= TAKE_MS;
        (good && w.json() == *v).then_some(w)
    }
    pub fn id(&self) -> String { sha(&self.json().to_string()) }
    fn by(&self) -> &str { if self.step % 2 == 0 { &self.taker } else { &self.maker } }
    fn sign(self, who: &Account) -> Signed {
        let stamp = crate::wallet::prepare_stamp(&format!("teklif-al|{}", self.id()), OFFER_BITS);
        Signed { signature: who.sign_(format!("jj-teklif-al|{}", self.id()).as_bytes()), word: self, stamp: stamp as i64 }
    }
}
impl Signed {
    fn json(&self) -> Value { json!({ "word": self.word.json(), "signature": self.signature, "stamp": self.stamp }) }
    fn read(v: &Value) -> Option<Signed> { Some(Signed { word: Word::read(&v["word"])?, signature: v["signature"].as_str()?.into(), stamp: full(v.get("stamp")).filter(|n| *n >= 0)? }) }
}
/// Whose turn it is, and to do what
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// an offer to buy: the maker chooses this seller and sends the request
    Request,
    /// whoever sells locks the JJ for this request
    Lock(Ask),
    /// the answer is there: the buyer checks the lock on the chain and pays
    Pay(Deal),
}
impl Take {
    /// `text`, `proof`: the request, if the offer is to sell JJ, otherwise "". None: the offer does not allow this part
    pub fn new(offer: &Posted, jj: i64, text: String, proof: String, taker: &Account, now: i64) -> Option<Take> {
        let o = &offer.offer;
        o.for_part(jj)?;
        let w = Word { network: o.network.clone(), offer: o.id(), maker: o.maker.clone(), taker: taker.address.clone(), jj, step: 0, before: String::new(), text, proof, made: now, until: now + TAKE_MS };
        Some(Take { offer: offer.clone(), words: vec![w.sign(taker)] })
    }
    /// The next word, by whoever's turn it is
    pub fn answer(&self, text: String, proof: String, who: &Account, now: i64) -> Take {
        let last = &self.last().word;
        let w = Word { step: last.step + 1, before: last.id(), text, proof, made: now, until: now + TAKE_MS, ..last.clone() };
        let mut t = self.clone();
        t.words.push(w.sign(who));
        t
    }
    fn first(&self) -> &Word { &self.words[0].word }
    fn last(&self) -> &Signed { &self.words[self.words.len() - 1] }
    pub fn id(&self) -> String { self.first().id() }
    pub fn maker(&self) -> &str { &self.first().maker }
    pub fn taker(&self) -> &str { &self.first().taker }
    pub fn jj(&self) -> i64 { self.first().jj }
    pub fn until(&self) -> i64 { self.last().word.until }
    /// The last word, by its id and its text
    pub fn last_id(&self) -> String { self.last().word.id() }
    pub fn text(&self) -> &str { &self.last().word.text }
    /// Everything has been said: the rest happens on the two chains
    pub fn finished(&self) -> bool { brings(self.offer.offer.sells, self.words.len() - 1) == Some(Brings::Deal) }
    pub fn answered(&self) -> bool { self.words.len() > 1 }
    /// The maker does not want this one: its place is free at once. No work: a node looks at it only if it holds the take, and once
    pub fn decline(&self, maker: &Account) -> Value { let id = self.id(); json!({ "signature": maker.sign_(decline_text(&id).as_bytes()), "decline": id }) }
    /// The request in it, if there is one yet
    pub fn ask(&self) -> Option<Ask> { (0..self.words.len()).find_map(|i| self.ask_in(i)) }
    /// What the part costs. From the offer: no word names a price
    pub fn other(&self) -> i64 { self.offer.offer.for_part(self.jj()).unwrap_or(0) }
    /// The address of the side that sells the JJ, and of the one that buys them
    pub fn seller(&self) -> &str { if self.offer.offer.sells { self.maker() } else { self.taker() } }
    pub fn buyer(&self) -> &str { if self.offer.offer.sells { self.taker() } else { self.maker() } }
    pub fn json(&self) -> Value { json!({ "offer": self.offer.json(), "words": self.words.iter().map(|w| w.json()).collect::<Vec<_>>() }) }

    /// The form, and that the words belong together and to the offer. No signature and no work yet, neither of the words nor of the offer.
    fn form(offer: Posted, v: &Value) -> Option<Take> {
        let l = v["words"].as_array().filter(|l| (1..=3).contains(&l.len()))?;
        let t = Take { offer, words: l.iter().map(Signed::read).collect::<Option<_>>()? };
        let (o, first) = (&t.offer.offer, t.first());
        let same = o.id() == first.offer && o.network == first.network && o.maker == first.maker && first.before.is_empty() && first.made < o.until && !o.cancels() && o.for_part(first.jj).is_some();
        let mut good = same;
        for (i, s) in t.words.iter().enumerate() {
            let w = &s.word;
            good &= w.step == i as i64 && brings(o.sells, i).is_some();
            if i > 0 {
                let b = &t.words[i - 1].word;
                good &= w.before == b.id() && w.made < b.until && (&w.network, &w.offer, &w.maker, &w.taker, w.jj) == (&b.network, &b.offer, &b.maker, &b.taker, b.jj);
            }
        }
        good.then_some(t)
    }
    /// Work, signature and text of the words from number `from` on; the least costly first
    fn check(&self, from: usize) -> Result<(), &'static str> {
        for s in &self.words[from..] { if work(&format!("teklif-al|{}", s.word.id()), s.stamp) < OFFER_BITS { return Err("stamp"); } }
        for (i, s) in self.words.iter().enumerate().skip(from) {
            if !sig_valid(s.word.by(), &s.signature, format!("jj-teklif-al|{}", s.word.id()).as_bytes()) { return Err("signature"); }
            let good = match brings(self.offer.offer.sells, i) { Some(Brings::Nothing) => s.word.text.is_empty() && s.word.proof.is_empty(), Some(Brings::Ask) => self.ask_in(i).is_some(), Some(Brings::Deal) => self.deal_in(i).is_some() && s.word.proof.is_empty(), None => false };
            if !good { return Err("text"); }
            if let (Some(Brings::Ask), Some(a)) = (brings(self.offer.offer.sells, i), self.ask_in(i)) { if !crate::other::proves(&a.coin, &a.pays_from, &a.id(), &s.word.proof) { return Err("proof"); } }
        }
        Ok(())
    }
    /// A request counts only if it says exactly what follows from the offer: network, buyer, amounts, coin, and an end that is the word's own
    fn ask_in(&self, i: usize) -> Option<Ask> {
        let (o, w) = (&self.offer.offer, &self.words[i].word);
        Ask::from_text(&w.text).filter(|a| a.network == o.network && a.buyer == self.buyer() && a.jj == w.jj && a.coin == o.coin && Some(a.other) == o.for_part(w.jj) && a.until == w.until)
    }
    /// An answer only if it is this seller's, to the request before it. Whether the lock is there, and as agreed, the buyer sees on the chain (`Deal::may_pay`).
    fn deal_in(&self, i: usize) -> Option<Deal> { let a = self.ask_in(i.checked_sub(1)?)?; Deal::from_text(&self.words[i].word.text).filter(|d| d.ask == a && d.seller == self.seller()) }
    /// For a wallet: everything is checked, a node is not believed. Who asks for the time besides, is `until`.
    pub fn read(v: &Value) -> Result<Take, &'static str> {
        let t = Take::form(Posted::read(&v["offer"])?, v).ok_or("invalid")?;
        t.check(0)?;
        Ok(t)
    }
    /// What `me` has to do now, if it is my turn
    pub fn turn(&self, me: &str) -> Option<Turn> {
        let i = self.words.len() - 1;
        match brings(self.offer.offer.sells, i)? {
            Brings::Nothing => (me == self.buyer()).then_some(Turn::Request),
            Brings::Ask => (me == self.seller()).then(|| self.ask_in(i)).flatten().map(Turn::Lock),
            Brings::Deal => (me == self.buyer()).then(|| self.deal_in(i)).flatten().map(Turn::Pay),
        }
    }
}

fn decline_text(take: &str) -> String { format!("jj-teklif-ret|{}", take) }
/// For a wallet: did this maker decline this take?
pub fn declined(v: &Value, take: &str, maker: &str) -> bool { v["decline"] == take && v["signature"].as_str().map_or(false, |s| sig_valid(maker, s, decline_text(take).as_bytes())) }

/// Whom a maker has declined, for one offer
struct Declined { take: String, signature: String, maker: String, slot: i64, made: i64, until: i64, count: u64 }
impl Declined { fn json(&self) -> Value { json!({ "decline": self.take, "signature": self.signature }) } }

/// What a node holds
#[derive(Default)]
pub struct Takes { takes: BTreeMap<String, Take>, declined: BTreeMap<(String, String), Declined>, count: u64 }
impl Takes {
    /// The maker declines a take that is here and not answered. All that this address has said to this offer goes, and it can take the offer again only after
    /// a change (another `made`). Its next address costs it another stamp, and coins there.
    fn put_decline(&mut self, v: &Value, board: &Board, now: i64) -> Result<Option<Value>, &'static str> {
        let id = v["decline"].as_str().ok_or("invalid")?;
        self.sweep(board, now);
        if self.declined.values().any(|d| d.take == id) { return Ok(None); }
        let t = self.takes.get(id).ok_or("unknown")?;
        if t.answered() { return Err("answered"); }
        if !declined(v, id, t.maker()) { return Err("signature"); }
        let (key, o) = ((t.first().offer.clone(), t.taker().to_string()), &t.offer.offer);
        // until its time is over also when the offer is gone: otherwise it could be sent again
        let until = self.takes.values().filter(|k| k.first().offer == key.0 && k.taker() == key.1).map(|k| k.until()).max().unwrap_or(now);
        let d = Declined { take: id.into(), signature: v["signature"].as_str().unwrap_or("").into(), maker: o.maker.clone(), slot: o.slot, made: o.made, until, count: self.count };
        self.count += 1;
        if self.declined.len() >= DECLINED { if let Some(k) = self.declined.iter().min_by_key(|(_, d)| d.count).map(|(k, _)| k.clone()) { self.declined.remove(&k); } }
        self.takes.retain(|_, k| k.answered() || k.first().offer != key.0 || k.taker() != key.1);
        let new = d.json();
        self.declined.insert(key, d);
        Ok(Some(new))
    }
    /// `balance`: of an address, at the tip. Ok(Some): new, and what to pass on; Ok(None): known already
    pub fn put(&mut self, v: &Value, board: &Board, network: &str, now: i64, balance: impl Fn(&str) -> i64) -> Result<Option<Value>, &'static str> {
        if v.get("decline").is_some() { return self.put_decline(v, board, now); }
        let posted = Posted::form(&v["offer"]).ok_or("invalid")?;
        let mut t = Take::form(posted, v).ok_or("invalid")?;
        if t.first().network != network { return Err("network"); }
        self.sweep(board, now);
        let id = t.id();
        let known = self.takes.get(&id).map_or(0, |k| k.words.len());
        if let Some(k) = self.takes.get(&id) {
            if k.words.iter().zip(&t.words).any(|(a, b)| a.word != b.word) { return Err("other-answer"); }
            if t.words.len() <= known { return Ok(None); }
        }
        if t.until() <= now { return Err("expired"); }
        if t.words.iter().any(|w| w.word.made > now + AHEAD_MS) { return Err("time"); }
        if !crate::deal::counterpart(&t.offer.offer.coin).map_or(false, |c| c.test) { return Err("coin"); }
        if known == 0 {
            // A take is for the offer that stands here, word for word. One that the maker has answered stays good when the offer is changed afterwards
            let stands = board.standing(&t.offer.offer, now).cloned();
            if stands.is_none() && !t.answered() { return Err("offer"); }
            if self.declined.contains_key(&(t.first().offer.clone(), t.taker().to_string())) { return Err("declined"); }
            let count = |f: &dyn Fn(&Take) -> bool| self.takes.values().filter(|k| f(k)).count();
            let same = count(&|k| k.first().offer == t.first().offer);
            if self.takes.len() >= if same < FIRST { MOST } else { ROOM } || same >= PER_OFFER || count(&|k| k.taker() == t.taker()) >= PER_TAKER { return Err("full"); }
            if !t.answered() && !t.offer.offer.sells {
                let all = self.takes.values().filter(|k| k.taker() == t.taker() && !k.offer.offer.sells).fold(t.jj(), |n, k| n.saturating_add(k.jj()));
                if all > balance(t.taker()) { return Err("balance"); }
            }
            t.check(0)?;
            // with the signatures that were checked: here, or when the offer came
            t.offer = match stands { Some(p) => p, None => Posted::read(&v["offer"])? };
        } else {
            t.check(known)?;
            if let Some(mut k) = self.takes.remove(&id) { k.words.extend(t.words.into_iter().skip(known)); t = k; }
        }
        let new = t.json();
        self.takes.insert(id, t);
        Ok(Some(new))
    }
    /// Gone at its end; and as long as the maker has not answered, together with its offer
    fn sweep(&mut self, board: &Board, now: i64) { self.takes.retain(|_, t| t.until() > now && (t.answered() || board.standing(&t.offer.offer, now).is_some())); self.declined.retain(|_, d| d.until > now || board.made(&d.maker, d.slot, now) == Some(d.made)); }
    /// For another node: first who was declined, because it may still hold the take
    pub fn all(&mut self, board: &Board, now: i64) -> Vec<Value> {
        self.sweep(board, now);
        let mut size = 0;
        self.declined.values().filter(|d| d.until > now).map(|d| d.json()).chain(self.takes.values().map(|t| t.json())).take_while(|v| { size += v.to_string().len(); size < SENT_MAX }).collect()
    }
    /// The takes by or to this address that were declined not long ago
    pub fn declined_of(&self, address: &str, now: i64) -> Vec<Value> { self.declined.iter().filter(|((_, taker), d)| d.until > now && (taker == address || d.maker == address)).map(|(_, d)| d.json()).collect() }
    /// Those that this address has made or received
    pub fn of(&mut self, address: &str, board: &Board, now: i64) -> Vec<Value> { self.sweep(board, now); self.takes.values().filter(|t| t.maker() == address || t.taker() == address).map(|t| t.json()).collect() }
    /// The same for two nodes that hold the same. A declined take is not the same as one that waits
    pub fn trace(&mut self, board: &Board, now: i64) -> String { self.sweep(board, now); sha(&self.takes.values().map(|t| t.last().word.id()).chain(self.declined.values().filter(|d| d.until > now).map(|d| format!("-{}", d.take))).collect::<String>()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::UNIT;
    use crate::offers::{rest, Offer};
    use crate::wallet::account_from_seed;
    const NOW: i64 = 1_800_000_000_000;
    fn who(n: u8) -> Account { account_from_seed([n; 32]) }
    fn offer(maker: u8, sells: bool) -> Posted { Offer { network: "t".into(), maker: who(maker).address, slot: 0, sells, jj: 5 * UNIT, least: 2 * UNIT, coin: "NIM-test".into(), other: 70, made: NOW, until: NOW + 3_600_000 }.post(&who(maker), OFFER_BITS) }
    fn rich(_: &str) -> i64 { 100 * UNIT }
    fn board(p: &Posted) -> Board { let mut b = Board::default(); b.put(&p.json(), "t", NOW, rich).unwrap(); b }
    fn ask(p: &Posted, buyer: u8, jj: i64, until: i64) -> Ask { Ask { network: "t".into(), buyer: who(buyer).address, jj, coin: "NIM-test".into(), other: p.offer.for_part(jj).unwrap(), pays_from: crate::nimiq::write_address(&crate::nimiq::address_of(key(buyer).verifying_key().as_bytes())), until, nonce: sha("n") } }
    fn key(n: u8) -> ed25519_dalek::SigningKey { ed25519_dalek::SigningKey::from_bytes(&[n; 32]) }
    fn proof(a: &Ask, n: u8) -> String { crate::other::proof(&key(n), &a.id()) }
    /// somebody asks for 3 JJ
    fn wants(p: &Posted, buyer: u8, now: i64) -> Take { let a = ask(p, buyer, 3 * UNIT, now + TAKE_MS); Take::new(p, 3 * UNIT, a.text(&who(buyer)), proof(&a, buyer), &who(buyer), now).unwrap() }
    fn deal(a: &Ask, seller: u8) -> String { Deal { ask: a.clone(), seller: who(seller).address, receives_at: "NQ78".into(), lock: sha("l"), hash: sha("h") }.text(&who(seller)) }
    /// somebody (2) buys 3 JJ of what 1 offers
    fn bought(p: &Posted) -> Take { wants(p, 2, NOW) }
    /// fills the room without the work
    fn fill(t: &mut Takes, like: &Take, n: usize, offer: Option<&str>, taker: Option<&str>) { for i in 0..n { let mut x = like.clone(); let w = &mut x.words[0].word; w.offer = offer.map_or(sha(&format!("o{i}")), String::from); w.taker = taker.map_or(format!("{:088x}", i), String::from); w.made += i as i64; x.words.push(x.words[0].clone()); t.takes.insert(x.id(), x); } }

    #[test]
    fn both_directions_word_by_word() {
        for sells in [true, false] {
            let p = offer(1, sells);
            let (b, mut t) = (board(&p), Takes::default());
            let (buyer, seller) = if sells { (2, 1) } else { (1, 2) };
            let first = if sells { bought(&p) } else { Take::new(&p, 3 * UNIT, String::new(), String::new(), &who(2), NOW).unwrap() };
            assert_eq!((first.buyer(), first.seller()), (&who(buyer).address[..], &who(seller).address[..]));
            // rounded in favour of the maker: 70 for 5 is 42 for 3
            assert_eq!(first.other(), 42);
            assert!(t.put(&first.json(), &b, "t", NOW, rich).unwrap().is_some());
            assert_eq!(t.put(&first.json(), &b, "t", NOW, rich), Ok(None), "known");
            let a = ask(&p, buyer, 3 * UNIT, NOW + TAKE_MS);
            let asked = if sells { first.clone() } else { assert_eq!((first.turn(&who(1).address), first.turn(&who(2).address)), (Some(Turn::Request), None)); first.answer(a.text(&who(1)), proof(&a, 1), &who(1), NOW) };
            assert_eq!((asked.turn(&who(seller).address), asked.turn(&who(buyer).address)), (Some(Turn::Lock(a.clone())), None), "the JJ are locked first");
            let done = asked.answer(deal(&a, seller), String::new(), &who(seller), NOW + 5);
            assert!(matches!(done.turn(&who(buyer).address), Some(Turn::Pay(d)) if d.ask == a) && done.finished() && done.turn(&who(seller).address).is_none());
            // the whole at once, on a node that missed the beginning, and on the one that has it
            for x in [&mut t, &mut Takes::default()] {
                assert_eq!(x.put(&done.json(), &b, "t", NOW + 5, rich), Ok(Some(done.json())));
                assert_eq!(x.put(&first.json(), &b, "t", NOW + 5, rich), Ok(None), "an older state changes nothing");
                assert_eq!(x.of(&who(1).address, &b, NOW + 5), vec![done.json()]);
                assert!(x.of(&who(3).address, &b, NOW + 5).is_empty());
                assert!(x.all(&b, NOW + 5 + TAKE_MS).is_empty(), "gone after minutes");
            }
            assert_eq!(Take::read(&done.json()), Ok(done));
        }
    }
    /// An offer to buy: the maker's yes changes the offer too. A node that hears of the changed offer first has nothing until the yes comes, and then all
    #[test]
    fn a_yes_that_comes_after_the_changed_offer_is_taken() {
        let p = offer(1, false);
        let take = Take::new(&p, 3 * UNIT, String::new(), String::new(), &who(2), NOW).unwrap();
        let a = ask(&p, 1, 3 * UNIT, NOW + 1 + TAKE_MS);
        let yes = take.answer(a.text(&who(1)), proof(&a, 1), &who(1), NOW + 1);
        let (mut b, mut t) = (board(&p), Takes::default());
        t.put(&take.json(), &b, "t", NOW, rich).unwrap();
        let mut o = p.offer.clone();
        (o.jj, o.other, o.made) = (2 * UNIT, 28, NOW + 1);
        b.put(&o.post(&who(1), OFFER_BITS).json(), "t", NOW + 1, rich).unwrap();
        assert!(t.of(&who(2).address, &b, NOW + 1).is_empty());
        assert_eq!(t.put(&yes.json(), &b, "t", NOW + 1, rich), Ok(Some(yes.json())));
    }
    #[test]
    fn a_changed_offer_voids_the_take_and_an_answered_one_stays() {
        let p = offer(1, true);
        let take = bought(&p);
        for cancels in [false, true] {
            let (mut b, mut t) = (board(&p), Takes::default());
            t.put(&take.json(), &b, "t", NOW, rich).unwrap();
            let mut o = p.offer.clone();
            o.made += 1;
            if cancels { (o.jj, o.least, o.other) = (0, 0, 0); } else { o.other += 1; }
            b.put(&o.post(&who(1), OFFER_BITS).json(), "t", NOW + 1, rich).unwrap();
            assert!(t.all(&b, NOW + 1).is_empty());
            assert_eq!(t.put(&take.json(), &b, "t", NOW + 1, rich), Err("offer"), "not even again");
            let done = take.answer(deal(&ask(&p, 2, 3 * UNIT, NOW + TAKE_MS), 1), String::new(), &who(1), NOW + 1);
            assert!(t.put(&done.json(), &b, "t", NOW + 1, rich).unwrap().is_some());
            // but not with an offer that its maker never signed
            let mut v = done.json();
            v["offer"]["signature"] = json!("ab");
            assert_eq!(Takes::default().put(&v, &b, "t", NOW + 1, rich), Err("signature"));
        }
    }
    #[test]
    fn what_a_node_refuses() {
        let (p, other) = (offer(1, true), offer(4, true));
        let b = { let mut b = board(&p); b.put(&other.json(), "t", NOW, rich).unwrap(); b };
        let good = bought(&p);
        let no = |v: &Value, now: i64| Takes::default().put(v, &b, "t", now, rich).unwrap_err();
        assert_eq!(Takes::default().put(&good.json(), &b, "x", NOW, rich), Err("network"));
        assert_eq!(no(&good.json(), NOW + TAKE_MS), "expired");
        assert_eq!(no(&good.json(), NOW - AHEAD_MS - 1), "time");
        // to another maker, or another offer: as it is, and signed anew by somebody else
        let mut v = good.json(); v["offer"] = other.json(); assert_eq!(no(&v, NOW), "invalid");
        let to = |f: &dyn Fn(&mut Word), by: u8| { let mut w = good.words[0].word.clone(); f(&mut w); let mut t = good.clone(); t.words = vec![w.sign(&who(by))]; t };
        let mut moved = to(&|w| { w.offer = other.offer.id(); w.maker = who(4).address; }, 3);
        moved.offer = other.clone();
        assert_eq!(no(&moved.json(), NOW), "signature", "only the taker can address it");
        assert_eq!(no(&to(&|w| w.taker = who(3).address, 3).json(), NOW), "text", "the request is somebody else's");
        for (what, t) in [("a part below the least", to(&|w| w.jj = UNIT, 2)), ("more than the offer", to(&|w| w.jj = 6 * UNIT, 2)), ("a day", to(&|w| w.until = NOW + 86_400_000, 2)), ("one's own offer", to(&|w| w.taker = w.maker.clone(), 1)), ("another step", to(&|w| w.step = 1, 2)), ("long", to(&|w| w.text = "x".repeat(2001), 2))] { assert_eq!(no(&t.json(), NOW), "invalid", "{}", what); }
        // a request with anything else than what follows from the offer
        let a = ask(&p, 2, 3 * UNIT, NOW + TAKE_MS);
        let bad: [(&str, Ask); 6] = [("price", Ask { other: a.other - 1, ..a.clone() }), ("amount", Ask { jj: a.jj + 1, ..a.clone() }), ("coin", Ask { coin: "XRP-test".into(), ..a.clone() }), ("end", Ask { until: a.until + 1, ..a.clone() }), ("network", Ask { network: "x".into(), ..a.clone() }), ("buyer", Ask { buyer: who(3).address, ..a.clone() })];
        for (what, x) in bad { let t = to(&|w| { w.text = x.text(&who(if what == "buyer" { 3 } else { 2 })); w.proof = proof(&x, 2); }, 2); assert_eq!((no(&t.json(), NOW), Take::read(&t.json())), ("text", Err("text")), "{}", what); }
        for (k, x, e) in [("stamp", json!(1), "stamp"), ("signature", json!("ab"), "signature")] { let mut v = good.json(); v["words"][0][k] = x; assert_eq!(no(&v, NOW), e); }
        // the paying address: nothing shown, somebody else's key, a proof for another request, and somebody else's address
        for bad in [String::new(), "ab.cd".into(), proof(&a, 3), proof(&Ask { nonce: sha("m"), ..a.clone() }, 2)] { let t = to(&|w| w.proof = bad.clone(), 2); assert_eq!((no(&t.json(), NOW), Take::read(&t.json())), ("proof", Err("proof")), "{}", bad); }
        let theirs = Ask { pays_from: ask(&p, 3, 3 * UNIT, 1).pays_from, ..a.clone() };
        assert_eq!(no(&to(&|w| { w.text = theirs.text(&who(2)); w.proof = proof(&theirs, 2); }, 2).json(), NOW), "proof");
        // an answer by somebody else, to another request, or a second one
        let mut t = Takes::default();
        t.put(&good.json(), &b, "t", NOW, rich).unwrap();
        assert_eq!(t.put(&good.answer(deal(&a, 1), String::new(), &who(3), NOW).json(), &b, "t", NOW, rich), Err("signature"));
        assert_eq!(t.put(&good.answer(deal(&Ask { nonce: sha("m"), ..a.clone() }, 1), String::new(), &who(1), NOW).json(), &b, "t", NOW, rich), Err("text"));
        assert_eq!(t.put(&good.answer(deal(&a, 3), String::new(), &who(1), NOW).json(), &b, "t", NOW, rich), Err("text"));
        t.put(&good.answer(deal(&a, 1), String::new(), &who(1), NOW).json(), &b, "t", NOW, rich).unwrap();
        assert_eq!(t.put(&good.answer(deal(&a, 1), String::new(), &who(1), NOW + 1).json(), &b, "t", NOW + 1, rich), Err("other-answer"));
        assert_eq!(t.put(&good.answer(deal(&a, 1), String::new(), &who(1), NOW).answer(String::new(), String::new(), &who(2), NOW).json(), &b, "t", NOW, rich), Err("invalid"), "nothing after the last word");
    }
    /// Whoever wants to sell to a buyer has the JJ, over all of his takes
    #[test]
    fn a_seller_has_the_jj() {
        let (p, q) = (offer(1, false), offer(4, false));
        let mut b = board(&p);
        b.put(&q.json(), "t", NOW, rich).unwrap();
        let sell = |p: &Posted| Take::new(p, 3 * UNIT, String::new(), String::new(), &who(2), NOW).unwrap().json();
        let mut t = Takes::default();
        assert_eq!(t.put(&sell(&p), &b, "t", NOW, |_| 3 * UNIT - 1), Err("balance"));
        assert!(t.put(&sell(&p), &b, "t", NOW, |_| 5 * UNIT).is_ok());
        assert_eq!(t.put(&sell(&q), &b, "t", NOW, |_| 5 * UNIT), Err("balance"));
        assert!(t.put(&sell(&q), &b, "t", NOW, |_| 6 * UNIT).is_ok());
    }
    /// Many takes against one maker: they fill that offer's places and nobody else's, none pushes another one out, and minutes later all is as before
    #[test]
    fn a_flood_fills_places_and_pushes_nobody_out() {
        let (p, q) = (offer(1, true), offer(4, true));
        let mut b = board(&p);
        b.put(&q.json(), "t", NOW, rich).unwrap();
        let honest = bought(&p);
        let mut t = Takes::default();
        t.put(&honest.json(), &b, "t", NOW, rich).unwrap();
        fill(&mut t, &honest, PER_OFFER - 1, Some(&p.offer.id()), None);
        let late = wants(&p, 3, NOW);
        assert_eq!(t.put(&late.json(), &b, "t", NOW, rich), Err("full"));
        assert!(t.takes.contains_key(&honest.id()) && t.takes.len() == PER_OFFER);
        // the maker can still answer the honest one, and another maker is not touched
        assert!(t.put(&honest.answer(deal(&ask(&p, 2, 3 * UNIT, NOW + TAKE_MS), 1), String::new(), &who(1), NOW).json(), &b, "t", NOW, rich).is_ok());
        let there = wants(&q, 3, NOW);
        assert!(t.put(&there.json(), &b, "t", NOW, rich).is_ok());
        let later = NOW + TAKE_MS + 1000;
        let again = wants(&p, 3, later);
        assert!(t.put(&again.json(), &b, "t", later, rich).is_ok(), "the places are free again");
        // one address
        let mut t = Takes::default();
        fill(&mut t, &honest, PER_TAKER, None, Some(&who(3).address));
        assert_eq!((t.put(&late.json(), &b, "t", NOW, rich), t.put(&honest.json(), &b, "t", NOW, rich).is_ok()), (Err("full"), true));
        // the whole room: the first of each offer have a place all the same, up to a last limit
        let mut t = Takes::default();
        fill(&mut t, &honest, ROOM, None, None);
        for n in [2, 3, 5] { assert_eq!(t.put(&wants(&p, n, NOW).json(), &b, "t", NOW, rich).is_ok(), n < 5, "{}", n); }
        assert_eq!(t.takes.len(), ROOM + FIRST);
        fill(&mut t, &honest, MOST, None, None);
        assert_eq!(t.put(&wants(&q, 2, NOW).json(), &b, "t", NOW, rich), Err("full"));
    }
    /// The maker frees a place at once; whom it has declined comes back only after the offer has changed
    #[test]
    fn a_declined_take_frees_its_place() {
        let p = offer(1, true);
        let (mut b, mut t) = (board(&p), Takes::default());
        let (one, two) = (bought(&p), { let a = Ask { nonce: sha("2"), ..ask(&p, 2, 3 * UNIT, NOW + 5 + TAKE_MS) }; Take::new(&p, 3 * UNIT, a.text(&who(2)), proof(&a, 2), &who(2), NOW + 5).unwrap() });
        for x in [&one, &two] { t.put(&x.json(), &b, "t", NOW, rich).unwrap(); }
        fill(&mut t, &one, PER_OFFER - 2, Some(&p.offer.id()), None);
        assert_eq!(t.put(&wants(&p, 3, NOW).json(), &b, "t", NOW, rich), Err("full"));
        let no = one.decline(&who(1));
        assert_eq!(t.put(&one.decline(&who(3)), &b, "t", NOW, rich), Err("signature"), "only the maker");
        assert_eq!(Takes::default().put(&no, &b, "t", NOW, rich), Err("unknown"), "a node that has no such take keeps and passes on nothing");
        assert_eq!(t.put(&no, &b, "t", NOW, rich), Ok(Some(no.clone())));
        assert_eq!(t.put(&no, &b, "t", NOW, rich), Ok(None), "once");
        assert_eq!(t.takes.len(), PER_OFFER - 2, "both of this address");
        assert!(t.put(&wants(&p, 3, NOW).json(), &b, "t", NOW, rich).is_ok(), "the place is free");
        for x in [&one, &two] { assert_eq!(t.put(&x.json(), &b, "t", NOW, rich), Err("declined")); }
        assert_eq!((t.declined_of(&who(2).address, NOW), t.declined_of(&who(3).address, NOW).len()), (vec![no.clone()], 0));
        assert!(declined(&no, &one.id(), &who(1).address) && !declined(&no, &two.id(), &who(1).address) && !declined(&no, &one.id(), &who(3).address));
        // another node that still holds it learns of it with the list
        let mut other = Takes::default();
        other.put(&one.json(), &b, "t", NOW, rich).unwrap();
        assert_ne!(other.trace(&b, NOW), t.trace(&b, NOW));
        assert_eq!(t.all(&b, NOW)[0], no);
        let (mut open, mut closed) = (Takes::default(), Takes::default());
        for x in [&mut open, &mut closed] { x.put(&one.json(), &b, "t", NOW, rich).unwrap(); }
        closed.put(&no, &b, "t", NOW, rich).unwrap();
        assert_ne!(open.trace(&b, NOW), closed.trace(&b, NOW), "also when this is the only one");
        assert!(other.put(&no, &b, "t", NOW, rich).is_ok() && other.takes.is_empty());
        // as long as the offer stands, also after the take's time
        let later = NOW + 2 * TAKE_MS;
        assert_eq!(t.put(&wants(&p, 2, later).json(), &b, "t", later, rich), Err("declined"));
        let mut o = p.offer.clone(); o.made += 1; o.other = 75;
        let q = o.post(&who(1), OFFER_BITS);
        b.put(&q.json(), "t", later, rich).unwrap();
        assert!(t.put(&wants(&q, 2, later).json(), &b, "t", later, rich).is_ok() && t.declined.is_empty(), "the offer has changed");
        // an answered one can not be declined any more
        let x = wants(&q, 2, later);
        let done = x.answer(deal(&x.ask().unwrap(), 1), String::new(), &who(1), later);
        t.put(&done.json(), &b, "t", later, rich).unwrap();
        assert_eq!(t.put(&x.decline(&who(1)), &b, "t", later, rich), Err("answered"));
    }
    #[test]
    fn the_declined_are_capped_and_the_oldest_goes_first() {
        let p = offer(1, true);
        let (b, mut t) = (board(&p), Takes::default());
        for i in 0..DECLINED as u64 { t.declined.insert((p.offer.id(), format!("{:088x}", i)), Declined { take: format!("{:064x}", i), signature: String::new(), maker: who(1).address, slot: 0, made: NOW, until: NOW + 1, count: i }); }
        t.count = DECLINED as u64;
        let one = bought(&p);
        t.put(&one.json(), &b, "t", NOW, rich).unwrap();
        t.put(&one.decline(&who(1)), &b, "t", NOW, rich).unwrap();
        assert!(t.declined.len() == DECLINED && !t.declined.contains_key(&(p.offer.id(), format!("{:088x}", 0))) && t.declined.contains_key(&(p.offer.id(), who(2).address)));
    }
    #[test]
    fn what_is_left_of_an_offer() {
        let p = offer(1, true).offer;
        let r = rest(&p, 3 * UNIT, NOW + 9);
        assert_eq!((r.jj, r.other, r.least, r.made, r.slot, r.until), (2 * UNIT, 28, 2 * UNIT, NOW + 9, 0, p.until));
        assert!(rest(&p, 4 * UNIT, NOW).cancels() && rest(&p, 5 * UNIT, NOW).cancels(), "less than the smallest part");
        assert!(rest(&p, 3 * UNIT, NOW).made > p.made);
    }
}

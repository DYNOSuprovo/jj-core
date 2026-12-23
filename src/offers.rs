//! The offer board: "I sell 5 JJ for 70 NIM". Nodes carry offers from one to the next, in memory only; nothing of it enters the chain, and an offer is gone
//! when it ends, within a day. An offer binds nobody. Only a lock does (`deal`). PROTOCOL.md, "Offers".
//!
//! Against junk: every offer carries work, an offer to sell JJ needs the JJ on the maker's address, and when the board is full the offer with the least work
//! leaves. Nobody, the node included, can see whether somebody who wants to buy JJ has the other coin; those offers have a room of their own.
use crate::chain::{full, sha, sig_valid, UNIT};
use crate::deal::counterpart;
use crate::join::name_ok;
use crate::services::is_address;
use crate::wallet::Account;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// How long an offer may stand
pub const LIFE_MS: i64 = 24 * 3_600_000;
/// How far the clock of whoever made it may be ahead
const AHEAD_MS: i64 = 10 * 60_000;
/// An address has this many places for offers. A newer one takes the place of the older one; one over 0 JJ empties it.
pub const SLOTS: i64 = 10;
/// The least work, in bits: eight times that of a mail
pub const OFFER_BITS: i64 = 22;
/// Nobody sells less than this: a swap costs fees on both chains
pub const LEAST: i64 = UNIT;
/// Room for offers to sell JJ, and for offers to buy JJ
const ROOM: [usize; 2] = [2000, 1000];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// the JJ network's name; "" on the network without one
    pub network: String,
    /// JJ address of whoever makes the offer
    pub maker: String,
    pub slot: i64,
    /// true: gives JJ for the other coin; false: wants JJ for it
    pub sells: bool,
    pub jj: i64,
    /// the smallest part, in JJ; the same as `jj`: only as a whole
    pub least: i64,
    pub coin: String,
    /// for all of the JJ
    pub other: i64,
    /// when it was made, ms. Of two in the same place the later one counts.
    pub made: i64,
    pub until: i64,
}
/// An offer as it travels
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posted { pub offer: Offer, pub signature: String, pub stamp: i64 }
pub fn stamp_text(o: &Offer) -> String { format!("teklif|{}", o.id()) }
/// The work in a stamp over a text: zero bits at the front of the hash
pub(crate) fn work(text: &str, stamp: i64) -> i64 {
    let h = sha(&format!("{}|{}", text, stamp));
    let zeros = h.bytes().take_while(|c| *c == b'0').count();
    4 * zeros as i64 + h.as_bytes().get(zeros).and_then(|c| (*c as char).to_digit(16)).map_or(0, |d| i64::from(d.leading_zeros()) - 28)
}
impl Offer {
    pub fn json(&self) -> Value { json!({ "network": self.network, "maker": self.maker, "slot": self.slot, "sells": self.sells, "jj": self.jj, "least": self.least, "coin": self.coin, "other": self.other, "made": self.made, "until": self.until }) }
    /// What can be said without a clock and a chain. An offer over 0 JJ is a cancellation.
    fn read(v: &Value) -> Option<Offer> {
        let (s, n) = (|k: &str| v[k].as_str().map(String::from), |k: &str| full(v.get(k)));
        let o = Offer { network: s("network")?, maker: s("maker")?, slot: n("slot")?, sells: v["sells"].as_bool()?, jj: n("jj")?, least: n("least")?, coin: s("coin")?, other: n("other")?, made: n("made")?, until: n("until")? };
        let amounts = if o.jj == 0 { o.least == 0 && o.other == 0 } else { o.least >= LEAST && o.least <= o.jj && o.other > 0 && o.for_part(o.least).is_some() };
        let good = (o.network.is_empty() || name_ok(&o.network)) && is_address(&o.maker) && (0..SLOTS).contains(&o.slot) && amounts && counterpart(&o.coin).is_some() && o.made > 0 && o.until > o.made && o.until - o.made <= LIFE_MS;
        (good && o.json() == *v).then_some(o)
    }
    pub fn id(&self) -> String { sha(&self.json().to_string()) }
    pub fn cancels(&self) -> bool { self.jj == 0 }
    /// What a part costs in the other coin, rounded in favour of the maker. None: the offer does not allow this part
    pub fn for_part(&self, jj: i64) -> Option<i64> {
        if jj < self.least || jj > self.jj || jj <= 0 { return None; }
        let (a, b) = (i128::from(self.other) * i128::from(jj), i128::from(self.jj));
        i64::try_from(if self.sells { (a + b - 1) / b } else { a / b }).ok().filter(|n| *n > 0)
    }
    /// `work_bits`: at least `OFFER_BITS`; more keeps the offer on a board that is full
    pub fn post(self, maker: &Account, work_bits: i64) -> Posted {
        let stamp = crate::wallet::prepare_stamp(&stamp_text(&self), work_bits);
        Posted { signature: maker.sign_(format!("jj-teklif|{}", self.id()).as_bytes()), offer: self, stamp: stamp as i64 }
    }
}
impl Posted {
    pub fn json(&self) -> Value { json!({ "offer": self.offer.json(), "signature": self.signature, "stamp": self.stamp }) }
    /// Only the form: neither the work nor the signature
    pub(crate) fn form(v: &Value) -> Option<Posted> { Some(Posted { offer: Offer::read(&v["offer"])?, signature: v["signature"].as_str()?.into(), stamp: full(v.get("stamp")).filter(|n| *n >= 0)? }) }
    /// The work first, because it costs the least to check. Also used by the wallet: a node is not believed.
    pub fn read(v: &Value) -> Result<Posted, &'static str> {
        let p = Posted { offer: Offer::read(&v["offer"]).ok_or("invalid")?, signature: v["signature"].as_str().ok_or("invalid")?.into(), stamp: full(v.get("stamp")).filter(|n| *n >= 0).ok_or("stamp")? };
        if work(&stamp_text(&p.offer), p.stamp) < OFFER_BITS { return Err("stamp"); }
        if !sig_valid(&p.offer.maker, &p.signature, format!("jj-teklif|{}", p.offer.id()).as_bytes()) { return Err("signature"); }
        Ok(p)
    }
}
/// The cheapest JJ first among offers to sell, the best paid first among offers to buy
pub fn best_first(a: &Offer, b: &Offer) -> std::cmp::Ordering {
    let (x, y) = (i128::from(a.other) * i128::from(b.jj), i128::from(b.other) * i128::from(a.jj));
    if a.sells { x.cmp(&y) } else { y.cmp(&x) }.then_with(|| a.made.cmp(&b.made)).then_with(|| a.maker.cmp(&b.maker))
}

/// What is left of an offer after a part was agreed: the rest for the rest of the price, in the same place. Less than the smallest part: a cancellation.
pub fn rest(o: &Offer, taken: i64, now: i64) -> Offer {
    let mut r = Offer { made: now.max(o.made + 1), jj: o.jj - taken, other: o.other - o.for_part(taken).unwrap_or(o.other), ..o.clone() };
    r.until = o.until.max(r.made + 1);
    if r.jj < r.least || r.for_part(r.least).is_none() { (r.jj, r.least, r.other) = (0, 0, 0); }
    r
}

/// What a node holds
#[derive(Default)]
pub struct Board { offers: BTreeMap<(String, i64), (Posted, i64)> }
impl Board {
    /// `balance`: of an address, at the tip. Ok(true): new, pass it on; Ok(false): known already
    pub fn put(&mut self, v: &Value, network: &str, now: i64, balance: impl Fn(&str) -> i64) -> Result<bool, &'static str> {
        let o = Offer::read(&v["offer"]).ok_or("invalid")?;
        let at = (o.maker.clone(), o.slot);
        // the cheap checks first: a copy from another peer is the usual case
        if let Some((old, _)) = self.offers.get(&at) { if old.offer == o { return Ok(false); } if old.offer.made >= o.made { return Err("old-version"); } }
        if o.network != network { return Err("network"); }
        // as in the wallet: coins of value are not open (PROTOCOL.md, "Locked swaps")
        if !counterpart(&o.coin).map_or(false, |c| c.test) { return Err("coin"); }
        if o.until <= now { return Err("expired"); }
        if o.made > now + AHEAD_MS { return Err("time"); }
        let p = Posted::read(v)?;
        self.sweep(now);
        if o.sells && !o.cancels() && self.offered(&o.maker, o.slot).saturating_add(o.jj) > balance(&o.maker) { return Err("balance"); }
        let bits = work(&stamp_text(&o), p.stamp);
        // Who has a place already can always change or cancel what stands there. A cancellation counts among the offers to buy: it must not push out what is
        // for sale
        let room = |o: &Offer| usize::from(!o.sells || o.cancels());
        let kind = room(&o);
        {
            let there: Vec<_> = self.offers.iter().filter(|(k, (p, _))| **k != at && room(&p.offer) == kind).collect();
            if there.len() >= ROOM[kind] {
                let (weakest, least) = there.iter().map(|(k, (_, b))| ((*k).clone(), *b)).min_by_key(|(_, b)| *b).unwrap();
                if least >= bits && !self.offers.contains_key(&at) { return Err("full"); }
                self.offers.remove(&weakest);
            }
        }
        self.offers.insert(at, (p, bits));
        Ok(true)
    }
    fn offered(&self, maker: &str, but: i64) -> i64 { (0..SLOTS).filter(|s| *s != but).filter_map(|s| self.offers.get(&(maker.to_string(), s))).filter(|(p, _)| p.offer.sells).fold(0, |n, (p, _)| n.saturating_add(p.offer.jj)) }
    /// Exactly this offer, if it stands here now. A later one in its place, a cancellation or its end: None
    pub fn standing(&self, o: &Offer, now: i64) -> Option<&Posted> { self.offers.get(&(o.maker.clone(), o.slot)).map(|(p, _)| p).filter(|p| p.offer == *o && !o.cancels() && o.until > now) }
    /// When the offer that stands in this place now was made
    pub fn made(&self, maker: &str, slot: i64, now: i64) -> Option<i64> { self.offers.get(&(maker.to_string(), slot)).map(|(p, _)| &p.offer).filter(|o| !o.cancels() && o.until > now).map(|o| o.made) }
    fn sweep(&mut self, now: i64) { self.offers.retain(|_, (p, _)| p.offer.until > now); }
    /// All of them, with the cancellations, for another node
    pub fn all(&mut self, now: i64) -> Vec<Value> { self.sweep(now); self.offers.values().map(|(p, _)| p.json()).collect() }
    /// For people: what stands, the best first. Offers of JJ that the maker has spent by now are left out.
    pub fn open(&mut self, now: i64, balance: impl Fn(&str) -> i64) -> Vec<Value> {
        self.sweep(now);
        let mut l: Vec<&Posted> = self.offers.values().map(|(p, _)| p).filter(|p| !p.offer.cancels() && (!p.offer.sells || balance(&p.offer.maker) >= p.offer.jj)).collect();
        l.sort_by(|a, b| b.offer.sells.cmp(&a.offer.sells).then_with(|| a.offer.coin.cmp(&b.offer.coin)).then_with(|| best_first(&a.offer, &b.offer)));
        l.into_iter().map(|p| p.json()).collect()
    }
    /// The same for two nodes that hold the same: then nothing has to be sent
    pub fn trace(&mut self, now: i64) -> String { self.sweep(now); sha(&self.offers.values().map(|(p, _)| p.offer.id()).collect::<String>()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::account_from_seed;
    const NOW: i64 = 1_800_000_000_000;
    fn offer(n: u8, slot: i64, sells: bool, jj: i64, other: i64) -> Offer { Offer { network: "t".into(), maker: account_from_seed([n; 32]).address, slot, sells, jj: jj * UNIT, least: if jj == 0 { 0 } else { UNIT }, coin: "NIM-test".into(), other, made: NOW, until: NOW + 3_600_000 } }
    fn post(n: u8, o: Offer) -> Value { o.post(&account_from_seed([n; 32]), OFFER_BITS).json() }
    /// puts offers into the board without their work, to fill it
    fn fill(b: &mut Board, o: Offer, bits: i64) { b.offers.insert((o.maker.clone(), o.slot), (Posted { offer: o, signature: String::new(), stamp: 0 }, bits)); }

    #[test]
    fn an_offer_is_taken_once_replaced_and_cancelled() {
        let (mut b, rich) = (Board::default(), |_: &str| 100 * UNIT);
        let first = post(1, offer(1, 0, true, 5, 70));
        assert_eq!((b.put(&first, "t", NOW, rich), b.put(&first, "t", NOW, rich)), (Ok(true), Ok(false)));
        let mut newer = offer(1, 0, true, 6, 80);
        newer.made += 1;
        let newer = post(1, newer);
        assert_eq!((b.put(&newer, "t", NOW, rich), b.put(&first, "t", NOW, rich)), (Ok(true), Err("old-version")));
        assert_eq!(b.open(NOW, rich), vec![newer.clone()]);
        let mut none = offer(1, 0, true, 0, 0);
        none.made += 2;
        let none = post(1, none);
        assert_eq!(b.put(&none, "t", NOW, rich), Ok(true));
        assert!(b.open(NOW, rich).is_empty() && b.all(NOW) == vec![none]);
        assert_eq!(b.put(&newer, "t", NOW, rich), Err("old-version"), "a cancelled offer does not come back from another node");
        assert!(b.all(NOW + 3_600_000).is_empty(), "gone at its end");
    }
    #[test]
    fn what_a_node_refuses() {
        let mut b = Board::default();
        let good = post(1, offer(1, 0, true, 5, 70));
        let ten = |_: &str| 10 * UNIT;
        assert_eq!(b.put(&good, "other", NOW, ten), Err("network"));
        assert_eq!(b.put(&good, "t", NOW + 3_600_000, ten), Err("expired"));
        assert_eq!(b.put(&good, "t", NOW - 3_600_000, ten), Err("time"));
        assert_eq!(b.put(&good, "t", NOW, |_| 5 * UNIT - 1), Err("balance"));
        for (k, v, e) in [("stamp", json!(1), "stamp"), ("stamp", json!(-1), "stamp"), ("signature", json!("ab"), "signature"), ("offer", json!({}), "invalid")] { let mut x = good.clone(); x[k] = v; assert_eq!(b.put(&x, "t", NOW, ten), Err(e), "{}", k); }
        // each offer alone is covered, all together are not
        assert_eq!(b.put(&good, "t", NOW, ten), Ok(true));
        assert_eq!(b.put(&post(1, offer(1, 1, true, 5, 70)), "t", NOW, ten), Ok(true));
        assert_eq!(b.put(&post(1, offer(1, 2, true, 1, 70)), "t", NOW, ten), Err("balance"));
        // whoever buys needs no JJ
        assert_eq!(b.put(&post(2, offer(2, 0, false, 5, 70)), "t", NOW, |_| 0), Ok(true));
        let bad: Vec<(&str, Box<dyn Fn(&mut Offer)>)> = vec![("slot", Box::new(|o| o.slot = 10)), ("slot", Box::new(|o| o.slot = -1)), ("less than 1 JJ", Box::new(|o| o.least = UNIT - 1)), ("a part above the whole", Box::new(|o| o.least = o.jj + 1)), ("for nothing", Box::new(|o| o.other = 0)),
            ("more than a day", Box::new(|o| o.until = o.made + LIFE_MS + 1)), ("no such coin", Box::new(|o| o.coin = "X".into())), ("a name that is none", Box::new(|o| o.network = "a b".into())), ("a cancellation with a price", Box::new(|o| { o.jj = 0; o.least = 0; }))];
        for (what, f) in bad { let mut o = offer(3, 0, true, 5, 70); f(&mut o); assert_eq!(b.put(&json!({ "offer": o.json(), "signature": "", "stamp": 0 }), "t", NOW, ten), Err("invalid"), "{}", what); }
        let mut more = good.clone();
        more["offer"]["note"] = json!("visit my page");
        assert_eq!(b.put(&more, "t", NOW, ten), Err("invalid"), "nothing else travels with an offer");
    }
    /// Coins of value are not open, whatever a wallet sends
    #[test]
    fn no_offers_against_coins_of_value() {
        for c in crate::deal::COUNTERPARTS { let mut o = offer(1, 0, false, 5, 70); o.coin = c.coin.into(); assert_eq!(Board::default().put(&post(1, o), "t", NOW, |_| 0), if c.test { Ok(true) } else { Err("coin") }, "{}", c.coin); }
    }
    #[test]
    fn on_a_full_board_the_least_work_leaves() {
        let mut b = Board::default();
        let maker = |i: usize| format!("{:088x}", i);
        for i in 0..ROOM[1] { let mut o = offer(1, 0, false, 5, 70); o.maker = maker(i); fill(&mut b, o, if i == 7 { 5 } else { 60 }); }
        for i in 0..3 { let mut o = offer(1, 0, true, 5, 70); o.maker = maker(5000 + i); fill(&mut b, o, 1); }
        assert_eq!(b.put(&post(2, offer(2, 0, false, 5, 70)), "t", NOW, |_| 0), Ok(true));
        assert!(b.offers.len() == ROOM[1] + 3 && !b.offers.contains_key(&(maker(7), 0)));
        // 60 bits are out of reach: no room, but what is there can still be replaced and cancelled
        b.offers.get_mut(&(offer(2, 0, false, 5, 70).maker, 0)).unwrap().1 = 60;
        assert_eq!(b.put(&post(3, offer(3, 0, false, 5, 70)), "t", NOW, |_| 0), Err("full"));
        let mut mine = offer(2, 0, false, 0, 0);
        mine.made += 1;
        assert_eq!(b.put(&post(2, mine), "t", NOW, |_| 0), Ok(true));
        // also from the other room into this one, and the room does not grow
        let mut o = offer(1, 0, true, 5, 70);
        assert_eq!(b.put(&post(1, o.clone()), "t", NOW, |_| 5 * UNIT), Ok(true));
        (o.made, o.jj, o.least, o.other) = (NOW + 1, 0, 0, 0);
        assert_eq!(b.put(&post(1, o), "t", NOW, |_| 0), Ok(true));
        assert_eq!(b.offers.values().filter(|(p, _)| !p.offer.sells || p.offer.cancels()).count(), ROOM[1]);
        assert_eq!(b.put(&post(4, offer(4, 0, true, 5, 70)), "t", NOW, |_| 5 * UNIT), Ok(true), "offers to sell have their own room");
    }
    #[test]
    fn the_best_price_stands_first_and_parts_are_rounded_for_the_maker() {
        let mut b = Board::default();
        for (n, sells, jj, other) in [(1, true, 5, 70), (2, true, 10, 130), (3, false, 5, 50), (4, false, 1, 11), (5, true, 1, 15)] { fill(&mut b, offer(n, 0, sells, jj, other), 30); }
        let l: Vec<(bool, i64)> = b.open(NOW, |_| 100 * UNIT).iter().map(|v| (v["offer"]["sells"] == true, v["offer"]["other"].as_i64().unwrap())).collect();
        assert_eq!(l[..], [(true, 130), (true, 70), (true, 15), (false, 11), (false, 50)]);
        assert_eq!(b.open(NOW, |_| 5 * UNIT).len(), 4, "the JJ of one offer are spent");
        let o = |sells| offer(1, 0, sells, 3, 100);
        assert_eq!((o(true).for_part(UNIT), o(false).for_part(UNIT), o(true).for_part(3 * UNIT)), (Some(34), Some(33), Some(100)));
        assert_eq!((o(true).for_part(UNIT - 1), o(true).for_part(3 * UNIT + 1)), (None, None));
    }
    #[test]
    fn equal_boards_have_equal_traces() {
        let (mut a, mut b) = (Board::default(), Board::default());
        for n in [1, 2, 3] { fill(&mut a, offer(n, 0, true, 5, 70), 30); }
        for n in [3, 1] { fill(&mut b, offer(n, 0, true, 5, 70), 30); }
        assert_ne!(a.trace(NOW), b.trace(NOW));
        fill(&mut b, offer(2, 0, true, 5, 70), 30);
        assert_eq!(a.trace(NOW), b.trace(NOW));
    }
}

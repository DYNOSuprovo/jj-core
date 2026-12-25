//! Taking an offer in the wallet, and watching over open swaps: `offer-take`, `swaps [--watch 1]`. What is said between the two people travels through the nodes
//! (`crate::takes`); every step that locks something waits for a typed yes, next to the full terms.
use super::*;
use crate::offers::{rest, OFFER_BITS};
use crate::swap_run::Keys;
use crate::takes::{declined, Take, Turn, TAKE_MS};
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const HOUR: i64 = 3_600_000;
/// New questions in one round: each may ask a slow node of the other chain something, and an open swap must not wait for that
const NEW_PER_ROUND: usize = 5;
/// So many addresses of the other chain are looked at in one round, and each again after this time: coins can move on
const LOOKS_PER_ROUND: usize = 20;
const LOOK_AGAIN: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------- the own offers
pub(super) fn post_offer(node_: &str, p: &Posted) -> Outcome<()> {
    let v = send_to(&format!("{}/offer", node_), &p.json()).ok_or_else(|| format!("cannot reach node: {}", node_))?;
    if v["tamam"] == true { return Ok(()); }
    Err(match v["hata"].as_str().unwrap_or("") {
        "balance" => "there are not enough JJ at this address for all that you offer. Nothing was posted.".into(),
        "full" => "the board is full. Try again later.".into(),
        "swaps" => "this JJ network has no swaps yet, so there are no offers.".into(),
        n => format!("the node did not take the offer: {}", n),
    })
}
/// For each of the own offers: when it was made, and how much of it has been agreed. So a node that still shows an old one, or somebody who took it before
/// it was changed, gets nothing for the old price; and nothing is sold twice.
struct Book(PathBuf, Value);
impl Book {
    fn open(keystore: &Path) -> Outcome<Book> {
        let p = swaps_folder(keystore).join("my-offers");
        let v = match std::fs::read(&p) { Ok(b) => serde_json::from_slice(&b).ok().filter(|v: &Value| v.is_object()).ok_or_else(|| format!("the file {} cannot be read. It says which of your offers still count; post them again after moving it away.", p.display()))?, Err(_) => json!({}) };
        Ok(Book(p, v))
    }
    fn key(o: &Offer) -> String { format!("{}|{}|{}", o.network, o.maker, o.slot) }
    /// How much of this offer is agreed already. None: a later one has taken its place
    fn agreed(&self, o: &Offer) -> Option<i64> { let e = &self.1[Self::key(o)]; match e["made"].as_i64() { Some(m) if m > o.made => None, Some(m) if m == o.made => Some(e["agreed"].as_i64().unwrap_or(0)), _ => Some(0) } }
    fn write(&mut self, o: &Offer, agreed: i64) -> Outcome<()> {
        self.1[Self::key(o)] = json!({ "made": o.made, "agreed": agreed });
        if let Some(d) = self.0.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
        crate::chain_file::replace_private(&self.0, self.1.to_string().as_bytes()).map_err(|e| format!("cannot write {}: {}. Nothing was sent.", self.0.display(), e))
    }
}
/// Written down before the offer goes out: from then on the one before it does not count any more
pub(super) fn remember(keystore: &Path, o: &Offer) -> Outcome<()> { Book::open(keystore)?.write(o, 0) }

fn send_take(node_: &str, t: &Take) -> Outcome<()> { tell(node_, &t.json())? }
/// The outer error: no answer, so nobody knows whether it arrived. The inner one: the node refused it
fn tell(node_: &str, t: &Value) -> Outcome<Outcome<()>> {
    let v = send_to(&format!("{}/take", node_), t).ok_or_else(|| format!("cannot reach node: {}", node_))?;
    if v["tamam"] == true { return Ok(Ok(())); }
    Ok(Err(match v["hata"].as_str().unwrap_or("") {
        "offer" => "this offer does not stand any more. See what does: offers".into(),
        "full" => "too many people are taking offers at the moment, or this one, or you have taken five. Try again in twenty minutes, or agree by hand: swap-ask, swap-lock, swap-pay.".into(),
        "balance" => "there are not enough JJ at your address for this.".into(),
        "swaps" => "this JJ network has no swaps yet, so there are no offers.".into(),
        "declined" => "the maker has declined you for this offer. Take another one, or wait until the maker changes it.".into(),
        "time" => "the clock of this computer is ahead. Set it right and try again.".into(),
        "expired" => "it took too long: twenty minutes are over.".into(),
        n => format!("the node did not take it: {}", if n.is_empty() { "it may be of an older version" } else { n }),
    }))
}
fn address_text(a: &str) -> String { write_address(a).unwrap_or_default() }

/// A sentence for people. A program that reads data (`room`) gets none
macro_rules! out { ($desk:expr, $($x:tt)*) => { if !$desk.data { println!($($x)*) } } }

/// Everything that a swap of this wallet needs. `data`: what is said goes to a program (`room`)
pub(super) struct Desk<'a> { pub keystore: &'a Path, pub node_: &'a str, pub net: &'a Net, pub pick: &'a HashMap<String, String>, pub seed: &'a [u8; 64], pub no: u32, pub keys: &'a Keys, pub data: bool }
pub(super) enum Step { Request, Lock(Ask), Pay(Box<(Kept, Deal)>) }
pub(super) struct Question { number: usize, pub key: String, pub take: Option<Take>, pub step: Step, /// what locking the JJ costs, as it stood in the terms
    pub fee: Option<i64> }
/// What was said already, and what waits for a yes
#[derive(Default)]
pub(super) struct Talk {
    pub data: bool,
    /// for `room`: what is open and what has ended, with a name for where it stands
    pub open: Vec<Value>, pub ended: Vec<Value>,
    pub questions: Vec<Question>, count: usize, said: HashMap<String, String>,
    /// coin and address of the other chain -> which request may count on its coins
    holder: HashMap<String, String>,
    /// request -> when its address was looked at, and whether the coins were there
    looks: HashMap<String, (Instant, Option<bool>)>,
    /// own takes of offers to buy, up to the own yes: the wallet has no file for them before that, only this
    waits: BTreeMap<String, Waits>,
}
/// `take`: as the node held it last. `gone`: since when the node answers without it
struct Waits { name: String, take: Take, item: Option<Value>, gone: Option<Instant> }
impl Waits {
    /// Why a take that the node does not hold is given up now; None: not yet. `declined`: the maker has declined this address for the offer. Only what was seen
    /// is said: that a take is gone does not tell why
    fn end(&self, now: i64, declined: bool) -> Option<&'static str> {
        let t = &self.take;
        if declined && !t.answered() { return Some("The maker of the offer has declined. Nothing of yours is locked."); }
        if t.until() <= now { return Some("The time for this is over. Nothing of yours is locked."); }
        if self.gone.map_or(true, |g| g.elapsed() < GONE) { return None; }
        Some(if t.answered() { "Your node does not hold this any more. Nothing of yours is locked. If it comes back, this finds it: swaps --watch 1" }
            else if t.offer.offer.until <= now { "The offer has run out, and no answer came. Nothing of yours is locked." }
            else { "Your node does not hold this any more, and no answer came. Nothing of yours is locked. If a yes still comes, this finds it: swaps --watch 1" })
    }
}
/// A take that the maker has not answered leaves a node together with its offer, and the maker's yes changes the offer: a node that hears of the new offer
/// before the yes has neither for a while. It asks its peers for the yes every few seconds, and the wallet looks every 15 s.
const GONE: Duration = Duration::from_secs(60);
enum Judged { Fine, Later, Declined }
impl Talk {
    pub fn for_data() -> Talk { Talk { data: true, ..Default::default() } }
    /// the next question about these coins goes to the other chain
    pub fn look_again(&mut self, request: &str) { self.looks.remove(request); }
    fn say(&mut self, key: &str, name: &str, text: &str) { if self.said.insert(key.into(), text.into()).as_deref() != Some(text) && !self.data { println!("{}  {}{}{}", date_text(now_()), name, if name.is_empty() { "" } else { ": " }, text); } }
}

impl Desk<'_> {
    fn me(&self) -> &str { &self.keys.jj.address }
    fn chain(&self, coin: &str) -> Outcome<Box<dyn crate::other::Other>> { other_chain(self.pick, coin, Some((self.seed, self.no))) }
    fn with<T>(&self, other: &dyn crate::other::Other, f: impl FnOnce(&World) -> Outcome<T>) -> Outcome<T> { f(&World { jj: &NodeAt(self.node_), network: self.net.signs()?.unwrap_or(""), other, now: now_(), save: &|k| keep_swap(self.keystore, k) }) }
    fn amounts(&self, jj_: i64, other: i64, coin: &str) -> Outcome<(String, String)> { Ok((format!("{} JJ", jj(jj_)), format!("{} {}", amount_text(other, open_coin(coin)?.unit), coin))) }

    /// Where coins of the other chain arrive
    pub(super) fn own_address(&self, coin: &str) -> Outcome<String> { Ok(self.chain(coin)?.address()) }
    pub(super) fn is_address(&self, coin: &str, text: &str) -> bool { self.chain(coin).map_or(false, |c| c.is_address(text)) }

    // ---- `offer-take`
    pub(super) fn can_take(&self, o: &Offer, amount: i64) -> Outcome<()> {
        let other = o.for_part(amount).ok_or("the offer does not allow this part")?;
        let chain = self.chain(&o.coin)?;
        chain.check()?;
        if o.sells { chain.can_lock(other) } else { chain.can_take() }
    }
    pub(super) fn take(&self, input: &mut Input, offer: Posted, amount: i64) -> Outcome<()> {
        self.can_take(&offer.offer, amount)?;
        if !input.ask("Type yes to take the offer: ", false).trim().eq_ignore_ascii_case("yes") { return Err("the offer was not taken.".into()); }
        self.tell_maker(offer, amount)
    }
    pub(super) fn tell_maker(&self, offer: Posted, amount: i64) -> Outcome<()> {
        self.net.for_swaps()?;
        let o = offer.offer.clone();
        let other = o.for_part(amount).ok_or("the offer does not allow this part")?;
        let chain = self.chain(&o.coin)?;
        let now = now_();
        let gone = || String::from("the offer does not allow this part");
        if o.sells {
            let mut kept = swap_run::ask(self.keys, &*chain, &o.network, amount, other, now + TAKE_MS);
            let t = Take::new(&offer, amount, kept.ask.text(&self.keys.jj), chain.prove(&kept.ask.id()), &self.keys.jj, now).ok_or_else(gone)?;
            kept.notes.insert("take".into(), json!(t.id()));
            kept.notes.insert("maker".into(), json!(o.maker));
            keep_swap(self.keystore, &kept)?;
            // refused: this request never went out, so there is nothing to wait for. Without an answer it stays, like every other request
            if let Err(e) = tell(self.node_, &t.json())? { let _ = std::fs::remove_file(swap_file(self.keystore, &kept)); return Err(e); }
        } else { send_take(self.node_, &Take::new(&offer, amount, String::new(), String::new(), &self.keys.jj, now).ok_or_else(gone)?)?; }
        out!(self, "Your answer is on its way to the maker of the offer. Nothing is locked. Leave this program on: it tells you when the other side has answered.");
        Ok(())
    }

    // ---- what others want from this wallet
    /// Are the coins at the address that pays? Asked once a minute. None: not in this round any more
    pub(super) fn coins_there(&self, talk: &mut Talk, a: &Ask, looks: &mut usize) -> Option<Option<bool>> {
        if let Some((when, there)) = talk.looks.get(&a.id()) { if when.elapsed() < LOOK_AGAIN { return Some(*there); } }
        if *looks == 0 { return None; }
        *looks -= 1;
        let there = self.chain(&a.coin).ok().and_then(|c| c.holds(&a.pays_from, a.other));
        // the other chain does not answer: an open swap must not wait for more of this
        if there.is_none() { *looks = 0; }
        talk.looks.insert(a.id(), (Instant::now(), there));
        Some(there)
    }
    /// Whoever takes the own offer to sell has to have the coins, and not have named them for another take of it already. Otherwise the place is freed for
    /// somebody else. That the address is the buyer's own, `Take::read` has checked.
    fn judge(&self, talk: &mut Talk, t: &Take, a: &Ask, kept: &[Kept], looks: &mut usize) -> Judged {
        let place = format!("{} {}", a.coin, a.pays_from);
        let busy = kept.iter().any(|k| k.salt.is_some() && !k.notes.contains_key("over") && k.ask.coin == a.coin && k.ask.pays_from == a.pays_from) || talk.holder.get(&place).map_or(false, |h| *h != a.id());
        let there = if busy { None } else { match self.coins_there(talk, a, looks) { Some(t) => t, None => return Judged::Later } };
        if !busy && there != Some(false) { talk.holder.insert(place, a.id()); return Judged::Fine; }
        talk.holder.retain(|_, h| *h != a.id());
        talk.say("declined", "", "Your program declines people who take your offer without having the coins, or who name the same coins twice. You need not do anything.");
        let _ = tell(self.node_, &t.decline(&self.keys.jj));
        Judged::Declined
    }
    /// Ok: how many things are still open
    pub(super) fn round(&self, talk: &mut Talk, watch: bool) -> Outcome<usize> {
        let (me, now) = (self.me(), now_());
        let network = self.net.signs()?.unwrap_or("");
        let (mut open, mut fresh, mut alive) = (0, 0, HashSet::new());
        let kept = read_swaps(self.keystore)?;
        let answer = crate::client::request("GET", &format!("{}/takes/{}", self.node_, me), None, 5000).and_then(|(_, b)| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_default();
        // A node that does not answer, or not with a list, has not said that it holds nothing: then everything stays as it is. A network without swaps has none
        let silent = !answer["takes"].is_array() && answer["hata"] != "swaps";
        if silent { open += 1; talk.say("node", "", "Your JJ node does not answer. What is open here stays open, and this program asks again."); } else { talk.said.remove("node"); }
        let list = answer["takes"].as_array().cloned().unwrap_or_default();
        let nos: Vec<Value> = answer["declined"].as_array().cloned().unwrap_or_default();
        let mut waiting: Vec<(String, Option<Take>, Step)> = Vec::new();
        let list: Vec<Take> = list.iter().take(500).filter_map(|v| Take::read(v).ok()).filter(|t| t.until() > now && t.offer.offer.network == network && open_coin(&t.offer.offer.coin).is_ok()).collect();
        let asks: HashSet<String> = list.iter().filter_map(|t| t.ask()).map(|a| a.id()).collect();
        if !silent {
            talk.holder.retain(|_, a| asks.contains(a));
            talk.looks.retain(|a, _| asks.contains(a));
        }
        let mut looks = LOOKS_PER_ROUND;
        // after the own yes there is a file, and the swap goes on from there
        let locked = |t: &Take| t.ask().map_or(false, |a| kept.iter().any(|k| k.salt.is_some() && k.ask == a));
        talk.waits.retain(|_, w| !locked(&w.take));
        // one that the node does not hold may come back, with the answer
        let held: HashSet<String> = list.iter().map(|t| t.id()).collect();
        // a decline names one take and ends all that this address has said to the offer
        let ended: HashSet<String> = talk.waits.iter().filter(|(id, w)| nos.iter().any(|v| declined(v, id, w.take.maker()))).map(|(_, w)| w.take.offer.offer.id()).collect();
        for (id, mut w) in std::mem::take(&mut talk.waits) {
            if !held.contains(&id) {
                w.gone = if silent { None } else { w.gone.or_else(|| Some(Instant::now())) };
                if let Some(why) = w.end(now, ended.contains(&w.take.offer.offer.id())) { talk.say(&id, &w.name, why); continue; }
                open += 1;
                talk.open.extend(w.item.clone());
            }
            talk.waits.insert(id, w);
        }
        for t in list {
            let id = t.id();
            match t.turn(me) {
                None if t.finished() => {}
                None => {
                    open += 1;
                    let (a, b) = self.amounts(t.jj(), t.other(), &t.offer.offer.coin)?;
                    // a request of one's own that has its file already is listed from there, below
                    let filed = kept.iter().any(|k| self.before_payment(k) && (t.ask().as_ref() == Some(&k.ask) || k.notes.get("take") == Some(&json!(id))));
                    let shown = if self.data && !filed { Some(item(&id, t.buyer() == me, t.jj(), t.other(), &t.offer.offer.coin, "waiting-for-answer", t.until())?) } else { None };
                    talk.open.extend(shown.clone());
                    if t.taker() == me && !t.offer.offer.sells && !t.answered() { talk.waits.insert(id.clone(), Waits { name: format!("{} against {}", a, b), take: t.clone(), item: shown, gone: None }); }
                    talk.say(&id, &format!("{} against {}", a, b), &format!("waiting for the answer of {} until {}. Nothing of yours is locked for this yet.", address_text(if t.maker() == me { t.taker() } else { t.maker() }), date_text(t.until())));
                }
                // the answer comes into the swap's file: from here on the lock on the chain counts, not the board
                Some(Turn::Pay(d)) => if let Some(k) = kept.iter().find(|k| k.salt.is_none() && k.ask == d.ask && !["answer", "pay", "over"].iter().any(|n| k.notes.contains_key(*n))) { let mut k = k.clone(); k.notes.insert("answer".into(), json!(t.text())); keep_swap(self.keystore, &k)?; }
                Some(turn) => {
                    // a word that was made and may not have arrived: again
                    let mine = match &turn { Turn::Lock(a) => kept.iter().find(|k| k.salt.is_some() && k.ask == *a), _ => kept.iter().find(|k| k.salt.is_none() && k.notes.get("take") == Some(&json!(id))) };
                    if let Some(k) = mine {
                        open += 1;
                        let again = match (&k.salt, &k.deal) { (None, _) => self.chain(&k.ask.coin).ok().map(|c| t.answer(k.ask.text(&self.keys.jj), c.prove(&k.ask.id()), &self.keys.jj, k.ask.until - TAKE_MS)), (_, Some(d)) if k.notes.contains_key("seen") => Some(t.answer(d.text(&self.keys.jj), String::new(), &self.keys.jj, now)), _ => None };
                        if let Some(Err(e)) = again.map(|t| send_take(self.node_, &t)) { talk.say(&id, "", &e); }
                        continue;
                    }
                    // an offer of mine that has changed since, or of which too little is left
                    if t.maker() == me && Book::open(self.keystore)?.agreed(&t.offer.offer).map_or(true, |a| a + t.jj() > t.offer.offer.jj) { continue; }
                    if let (Turn::Lock(a), true, true) = (&turn, watch, t.maker() == me) { match self.judge(talk, &t, a, &kept, &mut looks) { Judged::Fine => {} Judged::Later => { open += 1; continue; } Judged::Declined => continue } }
                    open += 1;
                    if t.taker() == me && !t.offer.offer.sells { let (a, b) = self.amounts(t.jj(), t.other(), &t.offer.offer.coin)?; talk.waits.insert(id, Waits { name: format!("{} against {}", a, b), take: t.clone(), item: None, gone: None }); }
                    waiting.push((t.last_id(), Some(t), match turn { Turn::Lock(a) => Step::Lock(a), _ => Step::Request }));
                }
            }
        }
        // what this wallet asked for, up to the payment
        for mut k in read_swaps(self.keystore)?.into_iter().filter(|k| self.before_payment(k)) {
            let (a, b) = self.amounts(k.ask.jj, k.ask.other, &k.ask.coin)?;
            let name = format!("{} against {}", a, b);
            // one ending for every request, whatever was said about it: `unanswered`
            let waits = match swap_run::unanswered(&k.ask, now) {
                Said::Done(t) => { end_swap(self.keystore, &mut k, &t)?; if self.data { talk.ended.push(of_swap(&k, t.0)?); } talk.say(&k.ask.id(), &name, &t); continue; }
                Said::Wait(t) | Said::Did(t) => t,
            };
            open += 1;
            let at = talk.open.len();
            if self.data { talk.open.push(of_swap(&k, waits.0)?); }
            let stands = |talk: &mut Talk, code: &str| if let Some(x) = talk.open.get_mut(at) { x["state"] = json!(code); };
            let Some(d) = k.notes.get("answer").and_then(|x| x.as_str()).and_then(Deal::from_text) else {
                let note = |n: &str| k.notes.get(n).and_then(|x| x.as_str()).unwrap_or("").to_string();
                if now > k.ask.until { talk.say(&k.ask.id(), &name, &waits); }
                else if nos.iter().any(|v| declined(v, &note("take"), &note("maker"))) { stands(talk, "declined"); talk.say(&k.ask.id(), &name, "The maker of the offer has declined. Nothing of yours is locked. You can take another offer; you need not wait for this one."); }
                continue;
            };
            let chain = self.chain(&k.ask.coin)?;
            let most = self.claim_most(d.ask.jj)?;
            let text = match self.with(&*chain, |w| swap_run::payable(&k.ask, &d, w, most)) {
                Ok(Ok(())) => { stands(talk, "answered"); waiting.push((k.ask.id(), None, Step::Pay(Box::new((k, d))))); continue; }
                // the lock may still wait for its block
                Ok(Err(n)) if n.0 == "lock" => { stands(talk, "lock-awaited"); "The seller has answered, but the lock on the JJ is not in a block. You have paid nothing.".into() }
                Ok(Err(n)) => { stands(talk, "answer-refused"); format!("{} You have paid nothing.", n.1) }
                Err(e) => { stands(talk, "answer-unseen"); e }
            };
            talk.say(&k.ask.id(), &name, &text);
        }
        for (key, take, step) in waiting {
            alive.insert(key.clone());
            if talk.questions.iter().any(|q| q.key == key) { continue; }
            if !watch { out!(self, "Somebody waits for your answer. To see the terms and to answer: swaps --watch 1"); return Ok(open); }
            if fresh == NEW_PER_ROUND { continue; }
            fresh += 1;
            talk.count += 1;
            let fee = match &step { Step::Lock(_) => Some(self.lock_fee()?), Step::Pay(p) => Some(self.claim_most(p.0.ask.jj)?), Step::Request => None };
            if !self.data { println!("\n{}", self.terms(talk.count, take.as_ref(), &step, fee)?); }
            talk.questions.push(Question { number: talk.count, key, take, step, fee });
        }
        // the node says nothing: a question from the board stays until its time is over or this wallet has said yes to it
        if silent { for q in &talk.questions { if q.take.as_ref().map_or(false, |t| t.until() > now && !locked(t) && !kept.iter().any(|k| k.notes.get("take") == Some(&json!(t.id())))) { alive.insert(q.key.clone()); } } }
        for q in talk.questions.iter().filter(|q| !alive.contains(&q.key)) { out!(self, "{}  Number {} is not open any more.", date_text(now), q.number); }
        talk.questions.retain(|q| alive.contains(&q.key));
        // an own offer that stands is a reason to stay on
        let own = get_json(&format!("{}/offers", self.node_)).and_then(|v| v["offers"].as_array().cloned()).unwrap_or_default().iter().filter(|v| v["offer"]["maker"] == me).count();
        if own > 0 && watch { open += 1; talk.say("offers", "", &format!("{} of your offers on the board. Waiting for somebody to take {}.", own, if own == 1 { "it" } else { "one" })); }
        Ok(open)
    }
    /// A request of this wallet that came or went over the board and is not paid: `round` looks after it, not `swap_run::go_on`
    fn before_payment(&self, k: &Kept) -> bool { k.salt.is_none() && k.ask.buyer == self.me() && k.notes.contains_key("take") && !k.notes.contains_key("pay") && !k.notes.contains_key("over") }
    /// The full terms, next to the number that a yes has to name
    fn terms(&self, n: usize, t: Option<&Take>, step: &Step, fee: Option<i64>) -> Outcome<String> {
        let whose = |t: &Take| if t.maker() == self.me() { format!("({}) {} takes your offer.", n, address_text(t.taker())) } else { format!("({}) {} has answered.", n, address_text(t.maker())) };
        let more = |coin: &str| -> Outcome<String> { let c = open_coin(coin)?; Ok(if c.fee > 0 { format!("\n    {}", other_fee(c)) } else { String::new() }) };
        Ok(match (step, t) {
            (Step::Request, Some(t)) => {
                let (a, b) = self.amounts(t.jj(), t.other(), &t.offer.offer.coin)?;
                format!("{}\n    You get:   {}\n    You give:  {}\n    First the seller locks the JJ. Nothing of yours is locked before you say yes a second time.\n    Until {}. To ask this seller to lock the JJ, type: yes {}\n    To decline, type: no {}", whose(t), a, b, date_text(t.until()), n, n)
            }
            (Step::Lock(a), Some(t)) => {
                let chain = self.chain(&a.coin)?;
                let (give, get) = self.amounts(a.jj, a.other, &a.coin)?;
                let has = match chain.holds(&a.pays_from, a.other) { Some(true) => "There is enough at the address of the buyer, who has shown that it is their own.", Some(false) => "CAREFUL: at the address of the buyer there is not enough for this now.", None => "Whether the buyer has the coins could not be seen." };
                format!("{}\n    You give:  {}, to {}\n    You pay:   {} JJ network fee\n    You get:   {}, at {}{}\n    {}\n    Your JJ are locked first, for about {} hours; the other coins after that, for {}. If the other person does nothing, your JJ return by themselves after that time.\n    Until {}. To lock the JJ, type: yes {}{}",
                    whose(t), give, address_text(&a.buyer), jj(fee.unwrap_or(0)), get, chain.address(), more(&a.coin)?, has, crate::deal::JJ_LOCK_MS / HOUR, crate::deal::OTHER_LOCK_MS / HOUR, date_text(a.until), n, if t.maker() == self.me() { format!("\n    To decline, type: no {}", n) } else { String::new() })
            }
            (Step::Pay(p), _) => {
                let (get, give) = self.amounts(p.0.ask.jj, p.0.ask.other, &p.0.ask.coin)?;
                format!("({}) {} has locked the JJ for you: seen on the chain, with the agreed amount.\n    You give:  {}, to {}\n    You get:   {}, less a network fee when you take them: normally up to {} JJ; if the network's fee has risen since, more, at most half of what you receive ({} JJ){}\n    Your {} are locked for about {} hours. If the seller does nothing, this program takes them back. After the seller has taken them, this program has to be on once within the next {} hours to take your JJ.\n    To lock the {}, type: yes {}",
                    n, address_text(&p.1.seller), give, p.1.receives_at, get, jj(fee.unwrap_or(0)), jj(swap_run::claim_limit(p.0.ask.jj)), more(&p.0.ask.coin)?, p.0.ask.coin, crate::deal::OTHER_LOCK_MS / HOUR, crate::deal::GAP_MS / HOUR, p.0.ask.coin, n)
            }
            _ => return Err("nothing to answer".into()),
        })
    }
    pub(super) fn decline(&self, t: &Take) -> Outcome<()> { if t.maker() == self.me() { tell(self.node_, &t.decline(&self.keys.jj))? } else { Err("only the maker of the offer can decline.".into()) } }
    /// A line that was typed while watching
    fn typed(&self, talk: &mut Talk, line: &str) -> Outcome<()> {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.is_empty() { return Ok(()); }
        if let (true, 2, Some(n)) = (w[0].eq_ignore_ascii_case("no"), w.len(), w.get(1).and_then(|n| n.parse::<usize>().ok())) {
            let t = talk.questions.iter().find(|q| q.number == n).and_then(|q| q.take.as_ref()).filter(|t| t.maker() == self.me()).ok_or_else(|| format!("Nothing was done: there is no number {} to decline.", n))?;
            self.decline(t)?;
            println!("Declined. The place is free for somebody else.");
            return Ok(());
        }
        let n = match (w.first().map(|x| x.eq_ignore_ascii_case("yes")), w.get(1).and_then(|n| n.parse::<usize>().ok()), w.len()) { (Some(true), Some(n), 2) => n, _ => return Err("Nothing was done. To accept, type yes and the number, for example: yes 1".into()) };
        let Some(q) = talk.questions.iter().find(|q| q.number == n) else { return Err(format!("Nothing was done: number {} is not open.", n)) };
        self.accept(q, q.fee)
    }
    /// What locking JJ costs now
    pub(super) fn lock_fee(&self) -> Outcome<i64> { swap_run::fee_now(&NodeAt(self.node_), self.net.signs()?.unwrap_or(""), chosen_fee(self.pick)?) }
    /// The most that taking the JJ normally costs, once the own coins are locked
    pub(super) fn claim_most(&self, jj: i64) -> Outcome<i64> { Ok(swap_run::claim_most(chosen_fee(self.pick)?, jj)) }
    /// After the yes: the next step of this swap. What it locks is checked here once more. `fee`: the one in the terms that were agreed to; for locking coins the most that the
    /// claim may cost. No other is paid
    pub(super) fn accept(&self, q: &Question, fee: Option<i64>) -> Outcome<()> {
        self.net.for_swaps()?;
        match (&q.step, &q.take) {
            (Step::Pay(p), _) => {
                let (mut kept, d) = (*p).as_ref().clone();
                let chain = self.chain(&kept.ask.coin)?;
                self.with(&*chain, |w| swap_run::pay(&mut kept, d, self.keys, w, fee.ok_or("Nothing was done: the fee was not part of the terms.")?))?;
                out!(self, "The coins are being locked. Leave the program on until the swap is complete.");
            }
            (Step::Request, Some(t)) => {
                let (o, now) = (&t.offer.offer, now_());
                if now >= t.until() { return Err("Nothing was done: the time for this is over.".into()); }
                let chain = self.chain(&o.coin)?;
                chain.check()?;
                chain.can_lock(t.other())?;
                self.agree(t)?;
                let mut kept = swap_run::ask(self.keys, &*chain, &o.network, t.jj(), t.other(), now + TAKE_MS);
                kept.notes.insert("take".into(), json!(t.id()));
                keep_swap(self.keystore, &kept)?;
                send_take(self.node_, &t.answer(kept.ask.text(&self.keys.jj), chain.prove(&kept.ask.id()), &self.keys.jj, now))?;
                out!(self, "The seller is asked to lock the JJ. You will be asked again before you pay.");
                self.shrink(t);
            }
            (Step::Lock(a), Some(t)) => {
                let chain = self.chain(&a.coin)?;
                chain.check()?;
                let have = get_json(&format!("{}/balance/{}", self.node_, self.me())).and_then(|v| full(v.get("bakiye"))).ok_or("Your JJ node does not answer. Nothing was done.")?;
                let fee = fee.ok_or("Nothing was done: the fee was not part of the terms.")?;
                if have < a.jj.saturating_add(fee) { return Err(format!("Nothing was done: there are {} JJ at your address, and the swap needs {} and a fee of {}.", jj(have), jj(a.jj), jj(fee))); }
                let own = t.maker() == self.me();
                if own { self.agree(t)?; }
                let kept = match self.with(&*chain, |w| swap_run::lock(a, self.keys, w, Some(fee))) {
                    Ok(k) => k,
                    // nothing was written, so nothing was sent: the offer is as it was
                    Err(e) => { if own && !read_swaps(self.keystore)?.iter().any(|k| k.salt.is_some() && k.ask == *a) { let mut b = Book::open(self.keystore)?; let was = b.agreed(&t.offer.offer).unwrap_or(0); b.write(&t.offer.offer, (was - t.jj()).max(0))?; } return Err(e); }
                };
                let text = kept.deal.as_ref().unwrap().text(&self.keys.jj);
                out!(self, "The JJ are being locked. They come back by themselves if the swap does not happen. Leave the program on until the swap is complete.");
                if let Err(e) = send_take(self.node_, &t.answer(text.clone(), String::new(), &self.keys.jj, now_())) { out!(self, "The buyer has not been told yet: {} This program tries again. You can also send this answer yourself; the buyer uses it with swap-pay:\n\n{}\n", e, text); }
                if own { self.shrink(t); }
            }
            _ => {}
        }
        Ok(())
    }
    /// Notes how much of the own offer is agreed, before anything is done for it
    fn agree(&self, t: &Take) -> Outcome<()> {
        let mut b = Book::open(self.keystore)?;
        match b.agreed(&t.offer.offer) { Some(a) if a + t.jj() <= t.offer.offer.jj => b.write(&t.offer.offer, a + t.jj()), _ => Err("Nothing was done: this offer has changed since, or too little of it is left.".into()) }
    }
    /// The board shows only what is still to be had
    fn shrink(&self, t: &Take) {
        let o = &t.offer.offer;
        let r = Book::open(self.keystore).and_then(|b| { let r = rest(o, b.agreed(o).unwrap_or(o.jj), now_()); let p = r.post(&self.keys.jj, OFFER_BITS); remember(self.keystore, &p.offer)?; post_offer(self.node_, &p).map(|_| p.offer) });
        match r {
            Ok(r) if r.cancels() => out!(self, "Your offer in place {} is off the board. If the swap does not happen, post it again.", o.slot),
            Ok(r) => out!(self, "Your offer in place {} now stands at {} JJ. If the swap does not happen, post the whole again.", o.slot, jj(r.jj)),
            Err(e) => out!(self, "Your offer in place {} could not be changed on the board: {} The old one counts no more; post a new one, or: offer-cancel --slot {}", o.slot, e, o.slot),
        }
    }

    // ---- `swaps`
    pub(super) fn watch(&self, input: &mut Input, watch: bool) -> Outcome<()> {
        let typed = if watch { input.lines() } else { None };
        let (mut last, mut talk): (HashMap<String, String>, Talk) = Default::default();
        loop {
            let open = self.go_round(&mut last, &mut talk, watch)?;
            if open == 0 { println!("No swap is open."); }
            if !watch || open == 0 { return Ok(()); }
            if let Some(line) = pause(typed.as_ref(), Duration::from_secs(15)) { if let Err(e) = self.typed(&mut talk, &line) { println!("{}", e); } }
        }
    }
    /// The next step of every swap, and what is new on the board. Ok: how many things are still open
    pub(super) fn go_round(&self, last: &mut HashMap<String, String>, talk: &mut Talk, watch: bool) -> Outcome<usize> {
        let mut open = 0;
        for mut k in read_swaps(self.keystore)? {
            // another account's swap, or one that is over
            let me = if k.salt.is_some() { k.deal.as_ref().map_or(false, |d| d.seller == self.me()) } else { k.ask.buyer == self.me() };
            if !me || k.notes.contains_key("over") || self.before_payment(&k) { continue; }
            let (a, b) = self.amounts(k.ask.jj, k.ask.other, &k.ask.coin)?;
            let chain = self.chain(&k.ask.coin)?;
            let fee = chosen_fee(self.pick)?;
            let r = self.with(&*chain, |w| swap_run::go_on(&mut k, self.keys, w, fee));
            let (code, over, text) = match r { Ok(Said::Done(t)) => { end_swap(self.keystore, &mut k, &t)?; (t.0, true, t.1) } Ok(Said::Did(t)) | Ok(Said::Wait(t)) => (t.0, false, t.1), Err(t) => ("trouble", false, t) };
            if !over { open += 1; }
            if self.data { let x = of_swap(&k, code)?; if over { talk.ended.push(x); } else { talk.open.push(x); } }
            if last.insert(format!("{}{}", k.ask.id(), k.salt.is_some()), text.clone()).as_ref() != Some(&text) { out!(self, "{}  {} against {}: {}", date_text(now_()), a, b, text); }
        }
        match self.round(talk, watch) { Ok(n) => open += n, Err(e) => { open += 1; talk.say("round", "", &e); if self.data { return Err(e); } } }
        Ok(open)
    }
}
/// An amount for a program: in the smallest unit, with the number of places, and as text
pub(super) fn money(n: i64, coin: &str) -> Outcome<Value> {
    let unit = if coin == "JJ" { UNIT } else { open_coin(coin)?.unit };
    Ok(json!({ "coin": coin, "units": n, "places": unit.ilog10(), "text": amount_text(n, unit) }))
}
/// One open or ended swap. `until`: up to when the present state can last
pub(super) fn item(id: &str, buys: bool, jj_: i64, other: i64, coin: &str, state: &str, until: i64) -> Outcome<Value> {
    Ok(json!({ "id": id, "buysJJ": buys, "jj": money(jj_, "JJ")?, "other": money(other, coin)?, "state": state, "until": until }))
}
/// Until when the program has to be on again if it is closed now (`swap_run::back`)
pub(super) fn on_again(k: &Kept) -> Value {
    match swap_run::back(k) {
        None => Value::Null,
        Some(swap_run::Back::By { at, lost }) => json!({ "by": at, "withinMs": null, "elseLost": lost }),
        Some(swap_run::Back::Within { ms, lost }) => json!({ "by": null, "withinMs": ms, "elseLost": lost }),
    }
}
/// The end: of the own lock, if there is one, otherwise of the request
fn of_swap(k: &Kept, state: &str) -> Outcome<Value> {
    let end = if k.salt.is_some() { full(k.notes.get("lockTx").and_then(|t| t.get("vakit"))) } else { full(k.notes.get("pay").and_then(|p| p.get("end"))) };
    let mut x = item(&k.ask.id(), k.salt.is_none(), k.ask.jj, k.ask.other, &k.ask.coin, state, end.unwrap_or(k.ask.until))?;
    x["onAgain"] = on_again(k);
    // taking the JJ cost more than was agreed to
    if let Some(d) = k.notes.get("dear") { x["claimFee"] = money(d["pays"].as_i64().unwrap_or(0), "JJ")?; }
    Ok(x)
}
/// Waits, but not longer than until something is typed
fn pause(typed: Option<&Receiver<String>>, time: Duration) -> Option<String> {
    let end = Instant::now() + time;
    match typed.map(|r| r.recv_timeout(time)) { Some(Ok(line)) => return Some(line), Some(Err(RecvTimeoutError::Timeout)) => {} _ => std::thread::sleep(end.saturating_duration_since(Instant::now())) }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::UNIT;
    use crate::offers::Offer;
    use crate::wallet::account_from_seed;

    #[test]
    fn why_a_take_is_given_up() {
        let (maker, taker, now) = (account_from_seed([1; 32]), account_from_seed([2; 32]), 1_800_000_000_000);
        let p = Offer { network: "t".into(), maker: maker.address.clone(), slot: 0, sells: false, jj: UNIT, least: UNIT, coin: "NIM-test".into(), other: 70, made: now, until: now + 60_000 }.post(&maker, OFFER_BITS);
        let take = Take::new(&p, UNIT, String::new(), String::new(), &taker, now).unwrap();
        let mut w = Waits { name: String::new(), take: take.clone(), item: None, gone: None };
        let says = |w: &Waits, at: i64, no: bool, x: &str| assert!(w.end(now + at, no).map_or(x.is_empty(), |s| !x.is_empty() && s.contains(x)), "{:?}, not {:?}", w.end(now + at, no), x);
        says(&w, 1, false, "");
        says(&w, 1, true, "has declined");
        // a node that says nothing: only the time ends it
        says(&w, TAKE_MS - 1, false, "");
        says(&w, TAKE_MS, false, "The time for this is over");
        w.gone = Some(Instant::now());
        says(&w, 1, false, "");
        w.gone = Instant::now().checked_sub(GONE);
        says(&w, 1, false, "no answer came. Nothing of yours is locked. If a yes");
        says(&w, 60_000, false, "The offer has run out");
        w.take = take.answer(String::new(), String::new(), &maker, now);
        says(&w, 1, true, "If it comes back");
    }
}

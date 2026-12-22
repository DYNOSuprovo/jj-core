//! The swaps as data, for a program with a window (`swap-room`; PROTOCOL.md, "Swaps for a program"). One JSON line for each thing said, both ways. The first
//! line that comes in is the record with the command and the password, as everywhere (`JJ_INPUT=json`).
//!
//! What locks or promises something needs two lines from outside: the terms go out with a hash over all of them, and nothing happens before a line comes back
//! with this hash and the amount that is given, typed again. The terms are made anew at that moment; if anything in them is different, the answer is `changed`.
//! No password, key, secret or file is in anything that goes out.
use super::takes::{item, money, Desk, Question, Step, Talk};
use super::*;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::Duration;

/// How long between two rounds, and how many addresses of the other chain are looked at in one
const ROUND: Duration = Duration::from_secs(15);
const LOOKS: usize = 20;

/// Why a line was refused: a name for the program, and a sentence
struct Not(&'static str, String);
impl From<String> for Not { fn from(t: String) -> Not { Not("failed", t) } }
impl From<&str> for Not { fn from(t: &str) -> Not { Not("failed", t.into()) } }
type Answer = Result<(), Not>;

fn say(v: &Value) { println!("{}", v); }
/// Closes the terms: from here on nothing in them can change without another hash
fn sealed(mut v: Value) -> Value { let h = crate::chain::sha(&v.to_string()); v["terms"] = json!(h); v }

pub(super) fn offer_data(o: &Offer) -> Outcome<Value> {
    Ok(json!({ "id": o.id(), "maker": write_address(&o.maker).unwrap_or_default(), "slot": o.slot, "sellsJJ": o.sells, "jj": money(o.jj, "JJ")?, "least": money(o.least, "JJ")?, "other": money(o.other, &o.coin)?, "until": o.until }))
}
/// What stands on the board of this network now, checked here again: signature, work, end
pub(super) fn board(node_: &str) -> Outcome<Vec<Posted>> {
    let v = get_json(&format!("{}/offers", node_)).ok_or_else(|| format!("cannot reach node: {}", node_))?;
    if v["hata"] == "swaps" { return Err("this JJ network has no swaps yet, so there are no offers.".into()); }
    let network = network_name(node_)?.unwrap_or_default();
    Ok(v["offers"].as_array().ok_or("the node's answer cannot be read")?.iter().filter_map(|x| Posted::read(x).ok()).filter(|p| !p.offer.cancels() && p.offer.network == network && p.offer.until > now_()).collect())
}
/// Without the password: which swaps are open, and whether one of them needs the program now
pub(super) fn open_swaps(keystore: &Path, node_: &str, pick: &HashMap<String, String>) -> Outcome<Value> {
    let mut l = Vec::new();
    for k in read_swaps(keystore)?.into_iter().filter(|k| !k.notes.contains_key("over")) {
        let chain = other_chain(pick, &k.ask.coin, None)?;
        let waits = swap_run::waits_for(&k, &World { jj: &NodeAt(node_), other: &*chain, now: now_(), save: &|_| Ok(()) }).is_some();
        l.push(item(&k.ask.id(), k.salt.is_none(), k.ask.jj, k.ask.other, &k.ask.coin, if waits { "locked" } else { "asked" }, k.ask.until)?);
    }
    Ok(json!({ "type": "open", "swaps": l }))
}

struct Room<'a> { desk: Desk<'a>, talk: Talk, last: HashMap<String, String>, wanted: Option<(String, i64)> }
impl Room<'_> {
    fn terms(&mut self, q: usize, looks: &mut usize) -> Outcome<Value> {
        let desk = &self.desk;
        // out of the list, because looking at the coins writes into `talk`
        let ask = match &self.talk.questions[q].step { Step::Lock(a) => Some(a.clone()), _ => None };
        let there = match &ask { Some(a) => desk.coins_there(&mut self.talk, a, looks).flatten(), None => None };
        let Question { take, step, .. } = &self.talk.questions[q];
        let who = |a: &str| write_address(a).unwrap_or_default();
        Ok(sealed(match (step, take) {
            // an own offer to buy JJ was taken: the seller is asked to lock. Nothing of the own is locked by this
            (Step::Request, Some(t)) => json!({ "step": "ask-seller", "swap": t.id(), "with": who(t.taker()), "give": money(t.other(), &t.offer.offer.coin)?, "get": money(t.jj(), "JJ")?, "until": t.until(), "mayDecline": true }),
            (Step::Lock(a), t) => json!({ "step": "lock-jj", "swap": a.id(), "with": who(&a.buyer), "give": money(a.jj, "JJ")?, "get": money(a.other, &a.coin)?, "getAt": desk.own_address(&a.coin)?, "paysFrom": a.pays_from,
                "coinsThere": there, "until": a.until, "lockedForMs": crate::deal::JJ_LOCK_MS, "otherLockedForMs": crate::deal::OTHER_LOCK_MS, "mayDecline": t.as_ref().map_or(false, |t| t.maker() == desk.keys.jj.address) }),
            (Step::Pay(p), _) => json!({ "step": "lock-coins", "swap": p.0.ask.id(), "with": who(&p.1.seller), "give": money(p.0.ask.other, &p.0.ask.coin)?, "giveTo": p.1.receives_at, "get": money(p.0.ask.jj, "JJ")?,
                "until": p.0.ask.until + crate::deal::ANSWER_MS, "lockedForMs": crate::deal::OTHER_LOCK_MS, "mustBeOnWithinMs": crate::deal::GAP_MS, "mayDecline": false }),
            _ => return Err("nothing to answer".into()),
        }))
    }
    /// The terms of taking an offer that stands on the board now: the offer itself, and what this part of it means
    fn wanted(&self) -> Result<Option<(Posted, i64, Value)>, Not> {
        let Some((id, jj_)) = self.wanted.clone() else { return Ok(None) };
        let p = board(self.desk.node_)?.into_iter().find(|p| p.offer.id() == id).ok_or_else(|| Not("changed", "this offer does not stand any more.".into()))?;
        let o = &p.offer;
        if o.maker == self.desk.keys.jj.address { return Err("this is your own offer.".into()); }
        let other = o.for_part(jj_).ok_or_else(|| Not("amount", format!("this offer is for {} to {} JJ.", jj(o.least), jj(o.jj))))?;
        let (a, b) = (money(jj_, "JJ")?, money(other, &o.coin)?);
        let v = json!({ "step": "take-offer", "offer": id, "with": write_address(&o.maker).unwrap_or_default(), "give": if o.sells { &b } else { &a }, "get": if o.sells { &a } else { &b }, "until": o.until, "answerWithinMs": crate::takes::TAKE_MS, "mayDecline": false });
        Ok(Some((p, jj_, sealed(v))))
    }
    /// One line from outside
    fn line(&mut self, v: &Value) -> Answer {
        let text = |k: &str| v[k].as_str().unwrap_or("");
        match text("do") {
            "take" => {
                self.wanted = None;
                self.wanted = Some((text("offer").into(), units(text("jj"), UNIT).ok_or_else(|| Not("amount", "that is no amount of JJ.".into()))?));
                let r = self.wanted().and_then(|w| { let (p, n, terms) = w.ok_or("nothing to take")?; self.desk.can_take(&p.offer, n)?; Ok(terms) });
                match r { Ok(terms) => { say(&json!({ "type": "terms", "terms": terms })); Ok(()) } Err(e) => { self.wanted = None; Err(e) } }
            }
            "leave" => { self.wanted = None; Ok(()) }
            "yes" | "no" => {
                let hash = text("terms").to_string();
                if hash.len() != 64 { return Err(Not("input", "the hash of the terms is missing.".into())); }
                let changed = || Not("changed", "Nothing was done: these terms do not stand any more. Look at the new ones.".into());
                let yes = text("do") == "yes";
                // the amount that is given, typed again
                let typed = |terms: &Value| {
                    let g = &terms["give"];
                    let unit = if g["coin"] == "JJ" { UNIT } else { open_coin(g["coin"].as_str().unwrap_or(""))?.unit };
                    if units(text("amount"), unit).map(|n| json!(n)).as_ref() == Some(&g["units"]) { Ok(()) } else { Err(Not("amount", "Nothing was done: the amount is not the one in the terms.".into())) }
                };
                if let Some((p, n, terms)) = if yes { self.wanted().unwrap_or(None) } else { None } {
                    if terms["terms"] == hash.as_str() {
                        typed(&terms)?;
                        self.desk.can_take(&p.offer, n)?;
                        self.wanted = None;
                        self.desk.tell_maker(p, n)?;
                        return Ok(());
                    }
                }
                for q in 0..self.talk.questions.len() {
                    // looked at anew: the coins may have gone since the terms were shown
                    if let Step::Lock(a) = &self.talk.questions[q].step { let id = a.id(); self.talk.look_again(&id); }
                    let terms = self.terms(q, &mut 1)?;
                    if terms["terms"] != hash.as_str() { continue; }
                    if yes { typed(&terms)?; self.desk.accept(&self.talk.questions[q])?; } else { self.desk.decline(self.talk.questions[q].take.as_ref().ok_or("this cannot be declined; it ends by itself.")?)?; }
                    self.talk.questions.remove(q);
                    return Ok(());
                }
                Err(changed())
            }
            _ => Err(Not("input", "unknown line".into())),
        }
    }
    fn state(&mut self) -> Value {
        self.talk.open.clear();
        let mut trouble = self.desk.go_round(&mut self.last, &mut self.talk, true).err();
        let (mut questions, mut looks) = (Vec::new(), LOOKS);
        for q in 0..self.talk.questions.len() { match self.terms(q, &mut looks) { Ok(t) => questions.push(t), Err(e) => trouble = Some(e) } }
        let mine: Vec<Value> = match board(self.desk.node_) { Ok(l) => l.iter().filter(|p| p.offer.maker == self.desk.keys.jj.address).filter_map(|p| offer_data(&p.offer).ok()).collect(), Err(e) => { trouble = trouble.or(Some(e)); Vec::new() } };
        json!({ "type": "state", "swaps": self.talk.open, "ended": self.talk.ended, "questions": questions, "offers": mine, "trouble": trouble })
    }
}
/// Until the other end closes. Swaps that are open then go on when the room is opened again
pub(super) fn run(desk: Desk, lines: Receiver<String>) -> Outcome<()> {
    let mut room = Room { desk, talk: Talk::for_data(), last: HashMap::new(), wanted: None };
    let mut shown = Value::Null;
    loop {
        let state = room.state();
        if state != shown { say(&state); shown = state; }
        let mut line = match lines.recv_timeout(ROUND) { Ok(l) => Some(l), Err(RecvTimeoutError::Timeout) => None, Err(RecvTimeoutError::Disconnected) => return Ok(()) };
        while let Some(l) = line {
            let v: Value = serde_json::from_str(&l).unwrap_or(Value::Null);
            let mut a = match room.line(&v) { Ok(()) => json!({ "type": "answer", "ok": true }), Err(Not(code, text)) => json!({ "type": "answer", "ok": false, "error": code, "text": text }) };
            a["to"] = v["nr"].clone();
            say(&a);
            line = match lines.try_recv() { Ok(l) => Some(l), Err(TryRecvError::Empty) => None, Err(TryRecvError::Disconnected) => return Ok(()) };
        }
    }
}

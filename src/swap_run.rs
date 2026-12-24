//! Carries out an agreed swap of JJ against a coin of another chain (`deal` has the texts and the checks, `other` what a chain has to bring). `go_on` looks at both chains and does the
//! next step, if it is time for one. It can be called again at any moment, also after a crash: everything it needs is in the swap's file, and that is
//! written before each step (`save`), never after it.
use crate::chain::{full, sha, MIN_FEE};
use crate::deal::*;
use crate::other::{Other, Outcome, Place};
use crate::wallet::Account;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// The own JJ node
pub trait Jj { fn get(&self, path: &str) -> Option<Value>; fn send(&self, tx: &Value) -> Option<Value>; }
/// `network`: the network of the wallet that signs. The node may only agree with it (`rules`), never name another
pub struct World<'a> { pub jj: &'a dyn Jj, pub network: &'a str, pub other: &'a dyn Other, pub now: i64, pub save: &'a dyn Fn(&Kept) -> Result<(), String> }
/// `secrets`: what the secrets of the own offers are made from (`from_seed`)
pub struct Keys { pub jj: Account, pub secrets: [u8; 32] }
impl Drop for Keys { fn drop(&mut self) { zeroize::Zeroize::zeroize(&mut self.secrets); } }   // the signing key wipes itself
impl Keys { pub fn from_seed(seed: &[u8; 64], jj: Account) -> Keys { Keys { jj, secrets: crate::wallet::swap_secrets_key(seed) } } }
/// Where a swap stands: a name for programs, which does not change with the wording, and a sentence for people
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told(pub &'static str, pub String);
impl std::ops::Deref for Told { type Target = str; fn deref(&self) -> &str { &self.1 } }
impl std::fmt::Display for Told { fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str(&self.1) } }
/// What to tell the user. `Done`: nothing is open any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said { Wait(Told), Did(Told), Done(Told) }
fn wait(code: &'static str, t: impl Into<String>) -> Said { Said::Wait(Told(code, t.into())) }
fn did(code: &'static str, t: impl Into<String>) -> Said { Said::Did(Told(code, t.into())) }
fn done(code: &'static str, t: impl Into<String>) -> Said { Said::Done(Told(code, t.into())) }

const OFF: &str = "Your JJ node does not answer. Nothing was done.";
fn refused(n: No) -> String { n.1 }
/// The secret of one offer: HMAC-SHA512 of the JJ network's name, the request's id and the offer's random number; the first 32 of its 64 bytes.
/// Nobody can tell it from a random one without the key, and no two offers have the same.
pub fn secret(k: &Keys, ask: &Ask, salt: &str) -> [u8; 32] { crate::wallet::hmac512(&k.secrets, &[ask.network.as_bytes(), b"|", ask.id().as_bytes(), b"|", salt.as_bytes()])[..32].try_into().unwrap() }
fn id_of(tx: &Value) -> String { let mut b = tx.as_object().cloned().unwrap_or_default(); b.shift_remove("imza"); sha(&Value::Object(b).to_string()) }
fn note<'a>(k: &'a Kept, n: &str) -> Option<&'a str> { k.notes.get(n).and_then(|v| v.as_str()) }

struct Rules { fee: i64, on: i64 }
fn rules(w: &World, fee: Option<i64>) -> Outcome<Rules> { rules_of(w.jj, w.network, fee) }
/// The fee that the next step on the JJ side pays now. What locks the own JJ is asked about with this number first, and `lock` then takes no other
pub fn fee_now(jj: &dyn Jj, network: &str, chosen: Option<i64>) -> Outcome<i64> { Ok(rules_of(jj, network, chosen)?.fee) }
fn rules_of(jj: &dyn Jj, network: &str, fee: Option<i64>) -> Outcome<Rules> {
    let r = jj.get("/rules").ok_or(OFF)?;
    let least = full(r.get("minFee")).unwrap_or(MIN_FEE);
    let chosen = fee;
    let fee = chosen.unwrap_or(least).max(least);
    if least > crate::wallet_cli::FEE_CAP && chosen.map_or(true, |f| f < least) { return Err("The node asks for an unusually high fee. Choose it yourself with --fee.".into()); }
    if r.get("network").map_or("", |n| if n.is_null() { "" } else { n.as_str().unwrap_or("?") }) != network { return Err("Your JJ node runs another network than this wallet. Nothing was done.".into()); }
    Ok(Rules { fee, on: full(r.get("swapHeight")).unwrap_or(0) })
}
/// What taking the JJ normally costs at most, as agreed to before the own coins are locked; it is kept with the swap. A network that asks for more by then stops the swap;
/// after that nothing stops the claim (`take_jj`), which then pays more, but never above `claim_limit`
pub fn claim_most(chosen: Option<i64>, jj: i64) -> i64 { chosen.unwrap_or(0).max(crate::wallet_cli::FEE_CAP).min(claim_limit(jj)) }
/// No claim pays more than half of the JJ that it takes, whatever a node asks for
pub fn claim_limit(jj: i64) -> i64 { jj / 2 }
/// The buyer's look at the network before the own coins are locked
fn claim_can_be_paid(w: &World, jj: i64, most: i64) -> Outcome<()> {
    let least = full(w.jj.get("/rules").ok_or(OFF)?.get("minFee")).unwrap_or(MIN_FEE);
    if least > claim_limit(jj) { return Err("The network's fee for taking the JJ would be more than half of them. Pay nothing.".into()); }
    rules(w, Some(most)).map(|_| ())
}
fn view(w: &World, id: &str, network: &str) -> Outcome<JjView> { w.jj.get(&format!("/swap/{}", id)).and_then(|v| JjView::read(&v, network)).ok_or_else(|| OFF.into()) }
/// The next sequence number, if nothing of this address waits: a step of a swap must not stand behind an older payment with a low fee
fn free_sequence(w: &World, a: &str) -> Outcome<i64> {
    let waits = w.jj.get("/pending").and_then(|l| l.as_array().map(|l| l.iter().any(|t| t["gon"] == a))).ok_or(OFF)?;
    if waits { return Err("This JJ address still has a transaction waiting. Wait until it is in a block, or use another account for the swap.".into()); }
    w.jj.get(&format!("/seq/{}", a)).and_then(|s| full(s.get("sira"))).ok_or_else(|| OFF.into())
}
fn with_network(mut f: Vec<(&'static str, Value)>, network: &str) -> Vec<(&'static str, Value)> { if !network.is_empty() { f.push(("ag", json!(network))); } f }
/// Were the JJ of this lock taken with the secret (by `who`, if given)? Looks from the tip down to the block that made the lock: a claim can only stand above it.
/// None: the node did not hand out every block down to there, so nobody knows. Where coins went is never guessed.
fn taken(w: &World, lock: &str, who: Option<&str>) -> Option<bool> {
    let mut h = w.jj.get("/tip")?["tepe"].as_str()?.to_string();
    loop {
        let b = w.jj.get(&format!("/block/{}", h)).filter(|b| b["hash"] == h.as_str())?;
        let l = b["txler"].as_array()?;
        if l.iter().any(|t| t["tur"] == "takas-al" && t["kilit"] == lock && t.get("acar").is_some() && who.map_or(true, |a| t["gon"] == a)) { return Some(true); }
        if full(b.get("yukseklik"))? <= 1 || l.iter().any(|t| t["tur"] == "takas-kilit" && id_of(t) == lock) { return Some(false); }
        h = b["onceki"].as_str()?.to_string();
    }
}
const UNKNOWN: &str = "The lock on the JJ is gone. Your JJ node does not show all blocks now, so it cannot be seen yet where the JJ went. Leave the program on.";
fn send(w: &World, tx: &Value) -> Outcome<()> {
    let r = w.jj.send(tx).ok_or("Your JJ node does not answer. It is not known whether it took the transaction; start again to go on.")?;
    match r["sonuc"].as_str() { None if r.get("sonuc").map_or(false, |x| x.is_null()) => Ok(()), Some("seq") => Ok(()), x => Err(format!("The node refused the transaction: {}.", x.filter(|s| s.len() <= 40 && s.bytes().all(|c| c.is_ascii_lowercase() || c == b'-')).unwrap_or("no reason that can be read"))) }
}

// ---------------------------------------------------------------- before the swap
/// Offers and new swaps are only for a JJ network with a name. What is locked already still ends: taking and taking back ask for no name.
pub fn named(network: &str) -> Outcome<&str> {
    if network.is_empty() { return Err("This JJ network has no name. Offers and swaps are only for networks with a name. Nothing was done.".into()); }
    Ok(network)
}
/// The buyer's request, to be sent to the seller
pub fn ask(k: &Keys, o: &dyn Other, network: &str, jj: i64, other: i64, until: i64) -> Kept {
    Kept { ask: Ask { network: network.into(), buyer: k.jj.address.clone(), jj, coin: o.about().coin.into(), other, pays_from: o.address(), until, nonce: hex::encode(crate::services::random32()) }, deal: None, salt: None, notes: Map::new() }
}
/// The seller locks the JJ for this request. The random number of the secret and the transaction are in the file before anything is sent.
pub fn lock(a: &Ask, k: &Keys, w: &World, fee: Option<i64>) -> Outcome<Kept> {
    named(w.network)?;
    let r = rules(w, fee)?;
    if fee.map_or(false, |f| f != r.fee) { return Err("the network fee has changed since the terms were shown. Nothing was locked; look at the new terms.".into()); }
    a.may_lock(w.network, &k.jj.address, w.now).map_err(refused)?;
    same_coin(a, w)?;
    if !w.other.is_address(&a.pays_from) { return Err(format!("The buyer's {} address is not valid. Nothing was done.", a.coin)); }
    w.other.can_take()?;
    let tip = view(w, &"0".repeat(64), w.network)?;
    if r.on == 0 || tip.tip + 1 < r.on { return Err("This JJ network has no swaps (yet).".into()); }
    if w.now - tip.tip_time > TIP_AGE_MS { return Err("Your JJ node has not seen a new block for more than an hour. Wait until it has caught up.".into()); }
    let salt = hex::encode(crate::services::random32());
    let hash = hex::encode(Sha256::digest(secret(k, a, &salt)));
    let tx = k.jj.signed(with_network(vec![("tur", json!("takas-kilit")), ("gon", json!(k.jj.address)), ("al", json!(a.buyer)), ("miktar", json!(a.jj)), ("ozet", json!(hash)), ("son", json!(tip.tip + 1 + JJ_LOCK_BLOCKS)),
        ("vakit", json!(w.now.max(tip.tip_time) + JJ_LOCK_MS)), ("ucret", json!(r.fee)), ("sira", json!(free_sequence(w, &k.jj.address)?))], w.network));
    let deal = Deal { ask: a.clone(), seller: k.jj.address.clone(), receives_at: w.other.address(), lock: id_of(&tx), hash };
    let kept = Kept { ask: a.clone(), deal: Some(deal), salt: Some(salt), notes: json!({ "lockTx": tx }).as_object().unwrap().clone() };
    (w.save)(&kept)?;
    send(w, &tx)?;
    Ok(kept)
}
/// Would `pay` find anything against this answer now? The outer error: a node is silent.
pub fn payable(mine: &Ask, d: &Deal, w: &World, most: i64) -> Outcome<Check> { claim_can_be_paid(w, d.ask.jj, most)?; Ok(d.may_pay(mine, &view(w, &d.lock, w.network)?, w.now)) }
/// The buyer locks the other coin, after all checks of `Deal::may_pay`. The transaction is in the file before it is sent.
/// `most`: what taking the JJ may cost later, as agreed to (`claim_most`). If the network asks for more already now, nothing is locked.
pub fn pay(kept: &mut Kept, d: Deal, k: &Keys, w: &World, most: i64) -> Outcome<()> {
    named(w.network)?;
    if kept.notes.contains_key("pay") { return Err("You have already locked your coins for this swap.".into()); }
    // a closed file is not looked at again: coins that were locked for it would be forgotten
    if kept.notes.contains_key("over") { return Err("This request is over. Pay nothing, and make a new one.".into()); }
    same_coin(&kept.ask, w)?;
    if kept.ask.buyer != k.jj.address || kept.ask.pays_from != w.other.address() { return Err("This request was made with another account.".into()); }
    w.other.check()?;
    claim_can_be_paid(w, d.ask.jj, most)?;
    d.may_pay(&kept.ask, &view(w, &d.lock, w.network)?, w.now).map_err(refused)?;
    if !w.other.is_address(&d.receives_at) { return Err(format!("The seller's {} address is not valid. Pay nothing.", d.ask.coin)); }
    let hash = hash32(&d.hash).ok_or("The hash is not valid. Pay nothing.")?;
    w.other.can_lock(kept.ask.other)?;
    let m = w.other.lock(&d.receives_at, kept.ask.other, &hash, w.now + OTHER_LOCK_MS, w.now)?;
    kept.deal = Some(d);
    kept.notes.insert("claimFee".into(), json!(most));
    kept.notes.insert("pay".into(), json!({ "lock": m.id, "bytes": hex::encode(&m.bytes), "until": m.until, "end": w.now + OTHER_LOCK_MS }));
    (w.save)(kept)?;
    w.other.send(&m.bytes);
    Ok(())
}
fn same_coin(a: &Ask, w: &World) -> Outcome<()> { if a.coin == w.other.about().coin { Ok(()) } else { Err(format!("This swap is against {}, not {}.", a.coin, w.other.about().coin)) } }

// ---------------------------------------------------------------- the next step
pub fn go_on(kept: &mut Kept, k: &Keys, w: &World, fee: Option<i64>) -> Outcome<Said> {
    same_coin(&kept.ask, w)?;
    if kept.salt.is_some() { seller(kept, k, w) } else { buyer(kept, k, w, fee) }
}
fn seller(kept: &mut Kept, k: &Keys, w: &World) -> Outcome<Said> {
    let d = kept.deal.clone().ok_or("The file of this swap is damaged: the deal is missing.")?;
    let hash = hash32(&d.hash).ok_or("The file of this swap is damaged.")?;
    // The secret has been shown: only the coins count now. No node that is silent, here or there, may hold up the claim, so nothing is asked before this
    if let Some(id) = kept.notes.get("claim").map(|c| c["lock"].as_str().unwrap_or("").to_string()) {
        return match w.other.place(&id) {
            // only what is final cannot turn into a refund any more
            Ok(Place::Taken(true)) => Ok(done("complete", format!("The swap is complete. The coins are at {}.", d.receives_at))),
            Ok(Place::Taken(false)) => Ok(wait("coins-arriving", "The coins have arrived. Waiting until that is final.")),
            Ok(Place::Returned(true)) => Ok(done("coins-gone", "The coins were gone before they could be taken: the other person got them back, and may know the secret. If the other person does not take your JJ, they return by themselves.")),
            // signed anew each time, so that it never runs out: the secret is known anyway, and every second counts
            Ok(Place::Open | Place::Nowhere | Place::Returned(false)) | Err(_) => { w.other.take(&id, &hash, &secret_of(kept, k)?)?; Ok(wait("taking-coins", "The coins are being taken. Leave the program on.")) }
        };
    }
    w.other.check()?;
    let v = view(w, &d.lock, &d.ask.network)?;
    if v.lock.is_some() && kept.notes.get("seen").is_none() { kept.notes.insert("seen".into(), json!(true)); (w.save)(kept)?; }
    // The JJ are gone although this program never showed the secret: somebody else knows it. Then there is nothing left to protect, only to take
    let leaked = v.lock.is_none() && kept.notes.contains_key("seen") && match taken(w, &d.lock, None) { Some(t) => t, None => return Ok(wait("jj-unseen", UNKNOWN)) };
    if v.lock.is_none() && !leaked {
        if kept.notes.contains_key("seen") { return Ok(done("returned", "The swap did not happen. Your JJ are back.")); }
        let tx = kept.notes.get("lockTx").cloned().ok_or("The file of this swap is damaged: the lock is missing.")?;
        return match send(w, &tx) { Ok(()) => Ok(wait("locking-jj", "Your JJ are being locked. Wait for the next block.")), Err(e) => Err(e) };
    }
    let (found, mut why) = w.other.find(&d.ask.pays_from, &d.hash)?;
    for (id, other) in found {
        if let Err(n) = d.may_show(&other, w.now) { if !leaked || other.to != d.receives_at || !other.plain_sha256 { why = Some(n.1); continue; } }
        // from here on the secret counts as shown, whatever happens to the transaction
        let s = secret_of(kept, k)?;
        kept.notes.insert("claim".into(), json!({ "lock": id }));
        (w.save)(kept)?;
        w.other.take(&id, &hash, &s)?;
        return Ok(did("taking-coins", "The other person's coins are locked for you, and everything is as agreed. They are being taken now."));
    }
    if leaked {
        let t = "Your JJ were taken with the secret, but this program never showed it: somebody has read the file of this swap.";
        let over = kept.notes.get("lockTx").and_then(|t| full(t.get("vakit"))).map_or(true, |end| w.now > end);
        return Ok(if over { done("leaked-lost", format!("{} No coins were locked for you, so the JJ are lost.", t)) } else { wait("leaked", format!("{} If the other person has locked coins for you, they are being taken. Leave the program on.", t)) });
    }
    Ok(match why { Some(t) => wait("other-lock-wrong", t), None => wait("jj-locked", "Your JJ are locked. The other person has not locked anything yet. If nothing comes, your JJ return by themselves.") })
}
fn hash32(h: &str) -> Option<[u8; 32]> { hex::decode(h).ok()?.try_into().ok() }
/// Never shows a secret that does not open the lock: with the words of another wallet, or a damaged file, it would be another one
fn secret_of(kept: &Kept, k: &Keys) -> Outcome<[u8; 32]> {
    let s = kept.salt.as_deref().map(|x| secret(k, &kept.ask, x)).ok_or("The file of this swap is damaged: the number of the secret is missing.")?;
    if kept.deal.as_ref().map(|d| d.hash.as_str()) != Some(hex::encode(Sha256::digest(s)).as_str()) { return Err("This wallet did not make the secret of this swap (other words), or the file is damaged.".into()); }
    Ok(s)
}
/// Until when the program has to be on again if it is closed now. `lost`: whoever comes later can lose coins; otherwise only the swap does not happen
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back { By { at: i64, lost: bool }, Within { ms: i64, lost: bool } }
/// So long before the JJ lock can end at the earliest the buyer should be back: the claim has to get into a block
const CLAIM_MS: i64 = crate::deal::HOUR;
/// From the file alone, so that no silent node can hide it. None: nothing of one's own is locked.
pub fn back(kept: &Kept) -> Option<Back> {
    if kept.notes.contains_key("over") { return None; }
    if kept.salt.is_none() {
        // the seller can take the coins until the end, and shows the secret with it; `may_pay` has made sure that the JJ stay locked for GAP_MS after that
        return Some(Back::By { at: kept.notes.get("pay")?["end"].as_i64()? + GAP_MS - CLAIM_MS, lost: true });
    }
    // the secret has been shown: the coins have to be taken before their lock ends
    if kept.notes.contains_key("claim") { return Some(Back::Within { ms: 0, lost: true }); }
    // the buyer can lock at any moment from now on. Whoever is not there to take the coins gets the JJ back
    let slack = crate::deal::counterpart(&kept.ask.coin)?.slack_ms;
    Some(Back::Within { ms: OTHER_LOCK_MS - SHOW_MS - slack, lost: false })
}
/// What an open swap waits for while the wallet is locked, and until when; needs no key. None: nothing is open in this file.
pub fn waits_for(kept: &Kept, w: &World) -> Option<String> {
    if kept.notes.contains_key("over") { return None; }
    if kept.salt.is_none() {
        let end = kept.notes.get("pay")?["end"].as_i64()?;
        let until = kept.deal.as_ref()?;
        let jj_end = view(w, &until.lock, &until.ask.network).ok().and_then(|v| v.lock).map(|l| l.time);
        return Some(match jj_end {
            Some(t) => format!("your {} are locked. If the seller takes them, the JJ have to be taken before {}; if not, your {} can be taken back from {} on.", kept.ask.coin, time_text(t - JJ_SLACK_MS), kept.ask.coin, time_text(end)),
            None => format!("your {} can be taken back from {} on, if the seller has not taken them.", kept.ask.coin, time_text(end)),
        });
    }
    let d = kept.deal.as_ref()?;
    if kept.notes.contains_key("claim") { return Some(format!("the {} are being taken, and the secret has been shown. Give the password now.", kept.ask.coin)); }
    // silence is not the same as "nothing is there"
    let found = match same_coin(&kept.ask, w).and_then(|_| w.other.check()).and_then(|_| w.other.find(&d.ask.pays_from, &d.hash)) {
        Ok((l, _)) => l.into_iter().next(),
        Err(e) => return Some(format!("it cannot be seen now whether {} are locked for you ({}) Give the password soon: once they are locked, they have to be taken within two hours.", kept.ask.coin, e)),
    };
    let slack = w.other.about().slack_ms;
    Some(match found {
        Some((_, l)) => {
            let last = l.end - slack - SHOW_MS;
            if w.now < last { format!("{} are locked for you. They have to be taken before {}. After that they go back to the buyer, and your JJ return by themselves: nothing is lost, but the swap does not happen.", kept.ask.coin, time_text(last)) }
            else { format!("it is too late to take the {} safely. They go back to the buyer, and your JJ return by themselves.", kept.ask.coin) }
        }
        None => format!("your JJ are locked, and no {} are locked for you yet. If that stays so, your JJ return by themselves.", kept.ask.coin),
    })
}
fn time_text(ms: i64) -> String { crate::wallet_cli::date_text(ms) }

/// A request for which this wallet has not paid. It ends by itself, but only when `Deal::may_pay` has refused every answer for a while (`CLOSE_MS`).
pub fn unanswered(a: &Ask, now: i64) -> Said {
    let last = a.until + ANSWER_MS;
    if now <= a.until { wait("asked", "You have not locked anything yet. Wait for the seller's answer.") }
    else if now <= last + CLOSE_MS { wait("asked-late", format!("The time of your request is over, and you have not locked anything. An answer that was made in time can still be used until {}. Then the request ends by itself.", time_text(last))) }
    else { done("over", "The request is over. It was not used in time, and you have not locked anything.") }
}
fn buyer(kept: &mut Kept, k: &Keys, w: &World, fee: Option<i64>) -> Outcome<Said> {
    let coin = kept.ask.coin.clone();
    let (Some(d), Some(p)) = (kept.deal.clone(), kept.notes.get("pay").cloned()) else { return Ok(unanswered(&kept.ask, w.now)) };
    let (Some(id), Some(end), Some(until), Some(bytes), Some(hash)) = (p["lock"].as_str(), p["end"].as_i64(), p["until"].as_i64(), p["bytes"].as_str().and_then(|b| hex::decode(b).ok()), hash32(&d.hash)) else { return Err("The file of this swap is damaged.".into()) };
    // 1. has the secret been shown? A failed claim shows it too
    if note(kept, "secret").is_none() {
        if let Some(s) = w.other.shown(id, &hash) { kept.notes.insert("secret".into(), json!(hex::encode(s))); (w.save)(kept)?; }
    }
    if let Some(s) = note(kept, "secret").map(String::from) { return take_jj(kept, &d, k, w, &s, fee); }
    // 2. where are the coins?
    w.other.check()?;
    Ok(match w.other.place(id)? {
        // what is final cannot turn into a claim any more: only then is it over
        Place::Returned(true) => done("returned", format!("The swap did not happen. Your {} are back.", coin)),
        Place::Returned(false) => wait("coins-returning", format!("Your {} are coming back. Waiting until that is final.", coin)),
        // the claim is there, so the secret is too; no node has shown it yet
        Place::Taken(_) => wait("coins-taken", format!("The seller has taken your {}. Looking for the secret that opens the JJ. Leave the program on.", coin)),
        Place::Nowhere if w.now > until => done("not-sent", format!("The swap did not happen. Your lock never reached the other chain and cannot any more, so your {} are still at your address.", coin)),
        Place::Nowhere => { if w.now < end { w.other.send(&bytes); } wait("locking-coins", format!("Your {} are being locked.", coin)) }
        // 3. over: take them back at once. Until that is final the secret is still looked for (step 1)
        Place::Open if w.now > end + 5_000 => { w.other.refund(id)?; did("coins-returning", format!("The seller did not take your {} in time. They are being taken back.", coin)) }
        Place::Open => wait("coins-locked", format!("Your {} are locked. Waiting for the seller. Leave the program on.", coin)),
    })
}
/// What is said when taking the JJ costs more than was agreed to
fn dear(kept: &Kept) -> String {
    let Some(d) = kept.notes.get("dear") else { return String::new() };
    let of = |k: &str| crate::wallet_cli::jj(d[k].as_i64().unwrap_or(0));
    if d["pays"] == d["asks"] { format!(" The network now asks for a fee of {} JJ, more than the {} JJ you agreed to. It is paid, because a claim that waits could lose all the JJ.", of("pays"), of("agreed")) }
    else { format!(" Your JJ node asks for an impossible fee, {} JJ, so look at the node. The claim was sent with {} JJ: this program never pays more than half of the JJ it takes.", of("asks"), of("pays")) }
}
/// The secret is known: the JJ, as long as their lock is open
fn take_jj(kept: &mut Kept, d: &Deal, k: &Keys, w: &World, secret: &str, fee: Option<i64>) -> Outcome<Said> {
    if d.ask.network != w.network { return Err("This swap belongs to another JJ network than this wallet. Open the wallet that made it.".into()); }
    let v = view(w, &d.lock, &d.ask.network)?;
    let Some(l) = v.lock else {
        // Any claim of this address counts, not only the last one in the file: a block can take in the first claim just when this program, started again, makes
        // the next one
        match taken(w, &d.lock, Some(&k.jj.address)) {
            Some(true) => return Ok(done("complete", format!("The swap is complete. The JJ are at {}.{}", crate::services::write_address(&k.jj.address).unwrap_or_default(), dear(kept)))),
            Some(false) => {}
            None => return Ok(wait("jj-unseen", UNKNOWN)),
        }
        return Ok(if kept.notes.contains_key("take") { done("jj-missed", "The JJ could not be taken in time: the lock was over before the claim was in a block. They have returned to the seller.") } else { done("jj-gone", "The lock on the JJ is gone, and this program did not take them. If you did not take them yourself, they have returned to the seller.") });
    };
    // one transaction as long as it waits; a new one if it was lost
    let waits = w.jj.get("/pending").and_then(|x| x.as_array().map(|x| x.iter().any(|t| t["tur"] == "takas-al" && t["kilit"] == d.lock.as_str()))).ok_or(OFF)?;
    if waits { return Ok(wait("taking-jj", format!("Your JJ are being taken. Wait for the next block.{}", dear(kept)))); }
    let seq = w.jj.get(&format!("/seq/{}", k.jj.address)).and_then(|s| full(s.get("sira"))).ok_or(OFF)?;
    // The own coins are gone, so a claim is never held up over its fee: one that is late or refused loses the JJ. It pays what the node asks for, also above what was agreed
    // to, and says so. Above half of the lock the node is not followed any more: the claim still goes out, with half of the lock.
    let r = w.jj.get("/rules").ok_or(OFF)?;
    let least = full(r.get("minFee")).unwrap_or(MIN_FEE);
    let agreed = kept.notes.get("claimFee").and_then(|v| v.as_i64()).unwrap_or(0).max(claim_most(fee, l.amount)).min(claim_limit(l.amount));
    let fee = fee.unwrap_or(least).max(least).min(claim_limit(l.amount));
    if least > agreed { kept.notes.insert("dear".into(), json!({ "asks": least, "pays": fee, "agreed": agreed })); } else { kept.notes.shift_remove("dear"); }
    let tx = k.jj.signed(with_network(vec![("tur", json!("takas-al")), ("gon", json!(k.jj.address)), ("kilit", json!(d.lock)), ("acar", json!(secret)), ("ucret", json!(fee)), ("sira", json!(seq))], &d.ask.network));
    kept.notes.insert("take".into(), tx.clone());
    (w.save)(kept)?;
    send(w, &tx)?;
    Ok(did("taking-jj", format!("The seller has taken the coins. Your JJ are being taken now. Leave the program on until they are there.{}", dear(kept))))
}

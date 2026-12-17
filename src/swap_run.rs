//! Carries out an agreed swap of JJ against NIM (`deal` has the texts and the checks, `nimiq` the other chain). `go_on` looks at both chains and does the
//! next step, if it is time for one. It can be called again at any moment, also after a crash: everything it needs is in the swap's file, and that is
//! written before each step (`save`), never after it.
use crate::chain::{full, sha, MIN_FEE};
use crate::deal::*;
use crate::nimiq::{self, AskNode, Net, Unsure};
use crate::wallet::Account;
use ed25519_dalek::SigningKey;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

/// The own JJ node
pub trait Jj { fn get(&self, path: &str) -> Option<Value>; fn send(&self, tx: &Value) -> Option<Value>; }
pub struct World<'a> { pub jj: &'a dyn Jj, pub nodes: &'a [String], pub ask: AskNode<'a>, pub now: i64, pub save: &'a dyn Fn(&Kept) -> Result<(), String> }
/// `secrets`: what the secrets of the own offers are made from (`from_seed`)
pub struct Keys { pub jj: Account, pub nim: SigningKey, pub secrets: [u8; 32] }
impl Keys {
    /// The Nimiq key comes from the same 24 words, at the place that Nimiq's keyguard uses for its first address (`DEFAULT_DERIVATION_PATH`,
    /// m/44'/242'/0'/0'). tests/nimiq_rules.rs checks the derivation with their test words; that their wallet opens ours has not been tried.
    pub fn from_seed(seed: &[u8; 64], jj: Account) -> Result<Keys, &'static str> {
        let nim = SigningKey::from_bytes(&crate::wallet::derive_(seed, &format!("m/44'/242'/0'/{}'", jj.no))?);
        Ok(Keys { jj, nim, secrets: crate::wallet::swap_secrets_key(seed) })
    } pub fn nim_address(&self) -> String { nimiq::write_address(&nimiq::address_of(self.nim.verifying_key().as_bytes())) } }
/// What to tell the user. `Done`: nothing is open any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said { Wait(String), Did(String), Done(String) }
type Outcome<T> = Result<T, String>;

const OFF: &str = "Your JJ node does not answer. Nothing was done.";
fn refused(n: No) -> String { n.1 }
fn unsure(u: &Unsure) -> String {
    match u {
        Unsure::NoAnswer(n) => format!("{} does not answer.", n),
        Unsure::TooFewNodes(n) => format!("{} different Nimiq nodes are needed for this coin.", n),
        Unsure::WrongNetwork(t) => format!("Wrong Nimiq network: {}.", t),
        Unsure::NotThere => "The lock is not in Nimiq's chain yet.".into(),
        Unsure::NoLock(t) => format!("That is no lock: {}.", t),
        Unsure::Gone => "The coins in the lock have been taken out.".into(),
        Unsure::Disagree => "The Nimiq nodes say different things.".into(),
    }
}
/// The secret of one offer: HMAC-SHA512 of the JJ network's name, the request's id and the offer's random number; the first 32 of its 64 bytes. Nobody can tell it from a random one without the key, and no
/// two offers have the same.
pub fn secret(k: &Keys, ask: &Ask, salt: &str) -> [u8; 32] { crate::wallet::hmac512(&k.secrets, &[ask.network.as_bytes(), b"|", ask.id().as_bytes(), b"|", salt.as_bytes()])[..32].try_into().unwrap() }
fn id_of(tx: &Value) -> String { let mut b = tx.as_object().cloned().unwrap_or_default(); b.shift_remove("imza"); sha(&Value::Object(b).to_string()) }
fn note<'a>(k: &'a Kept, n: &str) -> Option<&'a str> { k.notes.get(n).and_then(|v| v.as_str()) }

struct Rules { network: String, fee: i64, on: i64 }
fn rules(w: &World, fee: Option<i64>) -> Outcome<Rules> {
    let r = w.jj.get("/rules").ok_or(OFF)?;
    let least = full(r.get("minFee")).unwrap_or(MIN_FEE);
    let fee = fee.unwrap_or(least).max(least);
    if least > crate::wallet_cli::FEE_CAP && fee == least { return Err("The node asks for an unusually high fee. Choose it yourself with --fee.".into()); }
    Ok(Rules { network: r["network"].as_str().unwrap_or("").into(), fee, on: full(r.get("swapHeight")).unwrap_or(0) })
}
fn view(w: &World, id: &str, network: &str) -> Outcome<JjView> { w.jj.get(&format!("/swap/{}", id)).and_then(|v| JjView::read(&v, network)).ok_or_else(|| OFF.into()) }
/// The next sequence number, if nothing of this address waits: a step of a swap must not stand behind an older payment with a low fee
fn free_sequence(w: &World, a: &str) -> Outcome<i64> {
    let waits = w.jj.get("/pending").and_then(|l| l.as_array().map(|l| l.iter().any(|t| t["gon"] == a))).ok_or(OFF)?;
    if waits { return Err("This JJ address still has a transaction waiting. Wait until it is in a block, or use another account for the swap.".into()); }
    w.jj.get(&format!("/seq/{}", a)).and_then(|s| full(s.get("sira"))).ok_or_else(|| OFF.into())
}
fn with_network(mut f: Vec<(&'static str, Value)>, network: &str) -> Vec<(&'static str, Value)> { if !network.is_empty() { f.push(("ag", json!(network))); } f }
/// Is there a transaction like this in one of the last 2000 blocks?
fn mined(w: &World, like: impl Fn(&Value) -> bool) -> Outcome<bool> {
    let mut h = w.jj.get("/tip").and_then(|t| t["tepe"].as_str().map(String::from)).ok_or(OFF)?;
    for _ in 0..2000 {
        let Some(b) = w.jj.get(&format!("/block/{}", h)) else { return Ok(false) };
        if b["txler"].as_array().map_or(false, |l| l.iter().any(&like)) { return Ok(true); }
        match b["onceki"].as_str() { Some(p) => h = p.into(), None => return Ok(false) }
    }
    Ok(false)
}
fn send(w: &World, tx: &Value) -> Outcome<()> {
    let r = w.jj.send(tx).ok_or("Your JJ node does not answer. It is not known whether it took the transaction; start again to go on.")?;
    match r["sonuc"].as_str() { None if r.get("sonuc").map_or(false, |x| x.is_null()) => Ok(()), Some("seq") => Ok(()), x => Err(format!("The node refused the transaction: {}.", x.unwrap_or("no reason given"))) }
}

// ---------------------------------------------------------------- before the swap
/// The buyer's request, to be sent to the seller
pub fn ask(k: &Keys, network: &str, jj: i64, coin: &str, other: i64, until: i64) -> Kept {
    Kept { ask: Ask { network: network.into(), buyer: k.jj.address.clone(), jj, coin: coin.into(), other, pays_from: k.nim_address(), until, nonce: hex::encode(crate::services::random32()) }, deal: None, salt: None, notes: Map::new() }
}
/// The seller locks the JJ for this request. The random number of the secret and the transaction are in the file before anything is sent.
pub fn lock(a: &Ask, k: &Keys, w: &World, fee: Option<i64>) -> Outcome<Kept> {
    let r = rules(w, fee)?;
    a.may_lock(&r.network, &k.jj.address, w.now).map_err(refused)?;
    nimiq::net(&a.coin).ok_or("This program can swap against NIM only.")?;
    let tip = view(w, &"0".repeat(64), &r.network)?;
    if r.on == 0 || tip.tip + 1 < r.on { return Err("This JJ network has no swaps (yet).".into()); }
    if w.now - tip.tip_time > TIP_AGE_MS { return Err("Your JJ node has not seen a new block for more than an hour. Wait until it has caught up.".into()); }
    let salt = hex::encode(crate::services::random32());
    let hash = hex::encode(Sha256::digest(secret(k, a, &salt)));
    let tx = k.jj.signed(with_network(vec![("tur", json!("takas-kilit")), ("gon", json!(k.jj.address)), ("al", json!(a.buyer)), ("miktar", json!(a.jj)), ("ozet", json!(hash)), ("son", json!(tip.tip + 1 + JJ_LOCK_BLOCKS)),
        ("vakit", json!(w.now.max(tip.tip_time) + JJ_LOCK_MS)), ("ucret", json!(r.fee)), ("sira", json!(free_sequence(w, &k.jj.address)?))], &r.network));
    let deal = Deal { ask: a.clone(), seller: k.jj.address.clone(), receives_at: k.nim_address(), lock: id_of(&tx), hash };
    let kept = Kept { ask: a.clone(), deal: Some(deal), salt: Some(salt), notes: json!({ "lockTx": tx }).as_object().unwrap().clone() };
    (w.save)(&kept)?;
    send(w, &tx)?;
    Ok(kept)
}
/// The buyer locks the NIM, after all checks of `Deal::may_pay`. The transaction is in the file before it is sent.
pub fn pay(kept: &mut Kept, d: Deal, k: &Keys, w: &World) -> Outcome<()> {
    if kept.notes.contains_key("pay") { return Err("You have already locked your coins for this swap.".into()); }
    if kept.ask.buyer != k.jj.address || kept.ask.pays_from != k.nim_address() { return Err("This request was made with another account.".into()); }
    let net = nimiq::net(&kept.ask.coin).ok_or("This program can swap against NIM only.")?;
    nimiq::right_network(w.nodes, net, w.ask).map_err(|u| unsure(&u))?;
    d.may_pay(&kept.ask, &view(w, &d.lock, &rules(w, None)?.network)?, w.now).map_err(refused)?;
    let to = nimiq::read_address(&d.receives_at).ok_or("The seller's Nimiq address is not valid. Pay nothing.")?;
    let hash: [u8; 32] = hex::decode(&d.hash).ok().and_then(|h| h.try_into().ok()).ok_or("The hash is not valid. Pay nothing.")?;
    let have = (w.ask)(&w.nodes[0], "getAccountByAddress", json!([kept.ask.pays_from])).and_then(|a| a["balance"].as_u64()).ok_or("The Nimiq node does not answer. Nothing was done.")?;
    if have < kept.ask.other as u64 { return Err("There is not enough NIM at your address for this swap.".into()); }
    let tx = nimiq::create(&k.nim, to, kept.ask.other as u64, hash, (w.now + OTHER_LOCK_MS) as u64, height(w)?, net);
    kept.deal = Some(d);
    kept.notes.insert("pay".into(), json!({ "hash": tx.hash(), "bytes": hex::encode(tx.bytes()), "lock": nimiq::write_address(&tx.recipient), "end": w.now + OTHER_LOCK_MS }));
    (w.save)(kept)?;
    give(w, &tx.bytes());
    Ok(())
}
fn height(w: &World) -> Outcome<u32> { (w.ask)(&w.nodes[0], "getBlockNumber", json!([])).and_then(|v| v.as_u64()).and_then(|n| u32::try_from(n).ok()).ok_or_else(|| "The Nimiq node does not answer. Nothing was done.".into()) }
/// To every node; whether it arrived is seen in the chain, not in their answers
fn give(w: &World, bytes: &[u8]) { for u in w.nodes { (w.ask)(u, "sendRawTransaction", json!([hex::encode(bytes)])); } }

// ---------------------------------------------------------------- the next step
pub fn go_on(kept: &mut Kept, k: &Keys, w: &World, fee: Option<i64>) -> Outcome<Said> {
    if w.nodes.is_empty() { return Err("No Nimiq node is named.".into()); }
    let net = nimiq::net(&kept.ask.coin).ok_or("This program can swap against NIM only.")?;
    nimiq::right_network(w.nodes, net, w.ask).map_err(|u| unsure(&u))?;
    if kept.salt.is_some() { seller(kept, k, w, net) } else { buyer(kept, k, w, net, fee) }
}
/// One node's list of transactions for an address
fn list_of(w: &World, node: &String, address: &str) -> Option<Vec<Value>> { (w.ask)(node, "getTransactionsByAddress", json!([address, 100, null])).and_then(|l| l.as_array().cloned()) }
/// What EVERY named node lists for an address, with the same block and the same result. One lying node can so neither invent a transaction nor undo one.
/// An error if one of them is silent: silence is not the same as an empty list.
fn agreed(w: &World, address: &str) -> Outcome<Vec<Value>> {
    let mut lists = Vec::new();
    for u in w.nodes { lists.push(list_of(w, u, address).ok_or_else(|| unsure(&Unsure::NoAnswer(u.clone())))?); }
    let same = |a: &Value, b: &Value| ["hash", "blockNumber", "executionResult"].iter().all(|k| a[*k] == b[*k]);
    let (first, others) = lists.split_first().ok_or("No Nimiq node is named.")?;
    Ok(first.iter().filter(|t| others.iter().all(|l| l.iter().any(|x| same(t, x)))).cloned().collect())
}
/// The shown secret, if ANY node lists a claim with it. Here one honest node is enough, and has to be: the secret proves itself by its hash, so nobody can
/// invent one, but a node could hide the claim and so cost the buyer the JJ.
fn shown_secret(w: &World, lock: &str, hash: &[u8; 32]) -> Option<Vec<u8>> {
    w.nodes.iter().filter_map(|u| list_of(w, u, lock)).flatten().filter_map(|t| t["proof"].as_str().and_then(|x| hex::decode(x).ok())).find_map(|x| nimiq::secret_in(&x, hash))
}
/// The locks that the buyer has made. Nimiq's nodes list a lock for the one who paid and for the lock itself, not for its recipient; the payer is in the
/// request. Whether one of them is the agreed lock is checked by its own bytes.
/// `hash`: of this swap; the same buyer may have made other locks before.
fn locks_by(w: &World, payer: &str, hash: &str) -> Outcome<Vec<Value>> {
    let fits = |t: &Value| t["recipientData"].as_str().and_then(|x| hex::decode(x).ok()).and_then(|x| nimiq::Terms::read(&x)).map_or(false, |x| hex::encode(x.hash) == hash);
    Ok(agreed(w, payer)?.into_iter().filter(|t| t["flags"] == 1 && t["toType"] == 2 && fits(t)).collect())
}
fn seller(kept: &mut Kept, k: &Keys, w: &World, net: Net) -> Outcome<Said> {
    let d = kept.deal.clone().ok_or("The file of this swap is damaged: the deal is missing.")?;
    let v = view(w, &d.lock, &d.ask.network)?;
    if v.lock.is_some() && kept.notes.get("seen").is_none() { kept.notes.insert("seen".into(), json!(true)); (w.save)(kept)?; }
    // the secret has been shown: only the coins count now
    if let Some(c) = kept.notes.get("claim").cloned() {
        let mine = agreed(w, &d.receives_at)?;
        if mine.iter().any(|t| t["from"].as_str().and_then(nimiq::read_address) == c["lock"].as_str().and_then(nimiq::read_address) && t["executionResult"] == true && t["blockNumber"].is_u64()) {
            // only what is final cannot turn into a refund any more
            let lock = c["lock"].as_str().and_then(nimiq::read_address).ok_or("The file of this swap is damaged.")?;
            return Ok(if final_move(w, &mine, &lock) { Said::Done(format!("The swap is complete. The coins are at {}.", d.receives_at)) } else { Said::Wait("The coins have arrived. Waiting until that is final.".into()) });
        }
        let gone = |t: &&Value| t["from"].as_str().and_then(nimiq::read_address) == c["lock"].as_str().and_then(nimiq::read_address) && t["executionResult"] == true;
        if agreed(w, c["lock"].as_str().unwrap_or(""))?.iter().any(|t| gone(&t)) {
            return Ok(Said::Done("The coins were gone before they could be taken: the other person got them back, and may know the secret. If the other person does not take your JJ, they return by themselves.".into()));
        }
        // signed anew each time, so that it never runs out: the secret is known anyway, and every second counts
        let (Some(lock), Some(value), Some(hash)) = (c["lock"].as_str().and_then(nimiq::read_address), c["value"].as_u64(), hash32(&d.hash)) else { return Err("The file of this swap is damaged.".into()) };
        give(w, &nimiq::take(&k.nim, lock, value, hash, secret_of(kept, k)?, height(w)?, net).bytes());
        return Ok(Said::Wait("The coins are being taken. Leave the program on.".into()));
    }
    // The JJ are gone although this program never showed the secret: somebody else knows it. Then there is nothing left to protect, only to take
    let leaked = v.lock.is_none() && kept.notes.contains_key("seen") && mined(w, |t| t["tur"] == "takas-al" && t["kilit"] == d.lock.as_str() && t.get("acar").is_some())?;
    if v.lock.is_none() && !leaked {
        if kept.notes.contains_key("seen") { return Ok(Said::Done("The swap did not happen. Your JJ are back.".into())); }
        let tx = kept.notes.get("lockTx").cloned().ok_or("The file of this swap is damaged: the lock is missing.")?;
        return match send(w, &tx) { Ok(()) => Ok(Said::Wait("Your JJ are being locked. Wait for the next block.".into())), Err(e) => Err(e) };
    }
    let mut why = String::new();
    for t in locks_by(w, &d.ask.pays_from, &d.hash)? {
        let Some(h) = t["hash"].as_str() else { continue };
        let (lock, other) = match nimiq::read_lock(w.nodes, net, h, w.ask) { Ok(x) => x, Err(u) => { why = unsure(&u); continue; } };
        if other.hash != d.hash { continue; }
        if let Err(n) = d.may_show(&other, w.now) { if !leaked || other.to != d.receives_at || !other.plain_sha256 { why = n.1; continue; } }
        // from here on the secret counts as shown, whatever happens to the transaction
        let tx = nimiq::take(&k.nim, lock, other.amount as u64, hash32(&d.hash).ok_or("The file of this swap is damaged.")?, secret_of(kept, k)?, height(w)?, net);
        kept.notes.insert("claim".into(), json!({ "lock": nimiq::write_address(&lock), "value": other.amount }));
        (w.save)(kept)?;
        give(w, &tx.bytes());
        return Ok(Said::Did("The other person's coins are locked for you, and everything is as agreed. They are being taken now.".into()));
    }
    if leaked {
        let t = "Your JJ were taken with the secret, but this program never showed it: somebody has read the file of this swap.";
        let over = kept.notes.get("lockTx").and_then(|t| full(t.get("vakit"))).map_or(true, |end| w.now > end);
        return Ok(if over { Said::Done(format!("{} No coins were locked for you, so the JJ are lost.", t)) } else { Said::Wait(format!("{} If the other person has locked coins for you, they are being taken. Leave the program on.", t)) });
    }
    Ok(Said::Wait(if why.is_empty() { "Your JJ are locked. The other person has not locked anything yet. If nothing comes, your JJ return by themselves.".into() } else { why }))
}
fn hash32(h: &str) -> Option<[u8; 32]> { hex::decode(h).ok()?.try_into().ok() }
/// Never shows a secret that does not open the lock: with the words of another wallet, or a damaged file, it would be another one
fn secret_of(kept: &Kept, k: &Keys) -> Outcome<[u8; 32]> {
    let s = kept.salt.as_deref().map(|x| secret(k, &kept.ask, x)).ok_or("The file of this swap is damaged: the number of the secret is missing.")?;
    if kept.deal.as_ref().map(|d| d.hash.as_str()) != Some(hex::encode(Sha256::digest(s)).as_str()) { return Err("This wallet did not make the secret of this swap (other words), or the file is damaged.".into()); }
    Ok(s)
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
    let net = nimiq::net(&kept.ask.coin)?;
    if kept.notes.contains_key("claim") { return Some(format!("the {} are being taken, and the secret has been shown. Give the password now.", kept.ask.coin)); }
    // silence is not the same as "nothing is there"
    if let Err(u) = nimiq::right_network(w.nodes, net, w.ask) { return Some(format!("it cannot be seen now whether {} are locked for you ({}) Give the password soon: once they are locked, they have to be taken within two hours.", kept.ask.coin, unsure(&u))); }
    let slack = counterpart(&kept.ask.coin).map_or(0, |c| c.slack_ms);
    let found = locks_by(w, &d.ask.pays_from, &d.hash).unwrap_or_default().iter().filter_map(|t| nimiq::read_lock(w.nodes, net, t["hash"].as_str()?, w.ask).ok()).find(|l| l.1.hash == d.hash);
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

fn buyer(kept: &mut Kept, k: &Keys, w: &World, net: Net, fee: Option<i64>) -> Outcome<Said> {
    let (Some(d), Some(p)) = (kept.deal.clone(), kept.notes.get("pay").cloned()) else { return Ok(Said::Wait("You have not locked anything yet. Wait for the seller's answer.".into())) };
    let (Some(lock), Some(end), Some(bytes), Some(hash)) = (p["lock"].as_str().and_then(nimiq::read_address), p["end"].as_i64(), p["bytes"].as_str().and_then(|b| hex::decode(b).ok()), hash32(&d.hash)) else { return Err("The file of this swap is damaged.".into()) };
    let at = nimiq::write_address(&lock);
    // 1. has the secret been shown? A failed claim shows it too
    if note(kept, "secret").is_none() {
        if let Some(s) = shown_secret(w, &at, &hash) { kept.notes.insert("secret".into(), json!(hex::encode(s))); (w.save)(kept)?; }
    }
    if let Some(s) = note(kept, "secret").map(String::from) {
        let v = view(w, &d.lock, &d.ask.network)?;
        let Some(l) = v.lock else {
            if let Some(t) = kept.notes.get("take") { if !mined(w, |x| x["imza"] == t["imza"])? { return Ok(Said::Done("The JJ could not be taken in time: the lock was over before the claim was in a block. They have returned to the seller.".into())); } }
            if kept.notes.contains_key("take") { return Ok(Said::Done(format!("The swap is complete. The JJ are at {}.", crate::services::write_address(&k.jj.address).unwrap_or_default()))); }
            return Ok(Said::Done("The lock on the JJ is gone, and this program did not take them. If you did not take them yourself, they have returned to the seller.".into()));
        };
        let r = rules(w, fee)?;
        // one transaction as long as it waits; a new one if it was lost
        let waits = w.jj.get("/pending").and_then(|x| x.as_array().map(|x| x.iter().any(|t| t["tur"] == "takas-al" && t["kilit"] == d.lock.as_str()))).ok_or(OFF)?;
        if waits { return Ok(Said::Wait("Your JJ are being taken. Wait for the next block.".into())); }
        let seq = w.jj.get(&format!("/seq/{}", k.jj.address)).and_then(|s| full(s.get("sira"))).ok_or(OFF)?;
        let tx = k.jj.signed(with_network(vec![("tur", json!("takas-al")), ("gon", json!(k.jj.address)), ("kilit", json!(d.lock)), ("acar", json!(s)), ("ucret", json!(r.fee.min(l.amount))), ("sira", json!(seq))], &r.network));
        kept.notes.insert("take".into(), tx.clone());
        (w.save)(kept)?;
        send(w, &tx)?;
        return Ok(Said::Did("The seller has taken the coins. Your JJ are being taken now. Leave the program on until they are there.".into()));
    }
    // 2. is the lock there?
    let moves = agreed(w, &at)?;
    let mut holds = 0;
    for u in w.nodes {
        let a = (w.ask)(u, "getAccountByAddress", json!([at])).ok_or_else(|| unsure(&Unsure::NoAnswer(u.clone())))?;
        // one node that shows coins is enough to go on looking after them
        if a["type"] == "htlc" { holds = holds.max(a["balance"].as_u64().unwrap_or(0)); }
    }
    let came_back = moves.iter().any(|t| t["from"].as_str().and_then(nimiq::read_address) == Some(lock) && t["executionResult"] == true);
    if holds == 0 {
        // what is final cannot turn into a claim any more: only then is it over
        if came_back { return Ok(match final_move(w, &moves, &lock) { true => Said::Done("The swap did not happen. Your NIM are back.".into()), false => Said::Wait("Your NIM are coming back. Waiting until that is final.".into()) }); }
        if w.now >= end { return Ok(Said::Done("The swap did not happen. Your lock never reached Nimiq's chain, so your NIM are still at your address.".into())); }
        give(w, &bytes);
        return Ok(Said::Wait("Your NIM are being locked.".into()));
    }
    // 3. over: take them back at once. Until that is final the secret is still looked for (step 1)
    if w.now > end + 5_000 {
        give(w, &nimiq::refund(&k.nim, lock, holds, height(w)?, net).bytes());
        return Ok(Said::Did("The seller did not take your NIM in time. They are being taken back.".into()));
    }
    Ok(Said::Wait("Your NIM are locked. Waiting for the seller. Leave the program on.".into()))
}
/// Does every node show the move out of the lock in an earlier batch than its newest block?
fn final_move(w: &World, moves: &[Value], lock: &nimiq::Address) -> bool {
    let Some(n) = moves.iter().filter(|t| t["from"].as_str().and_then(nimiq::read_address) == Some(*lock)).filter_map(|t| t["blockNumber"].as_u64()).max() else { return false };
    let batch = |u: &String, m: &str, p: Value| (w.ask)(u, m, p).and_then(|b| b["batch"].as_u64());
    w.nodes.iter().all(|u| matches!((batch(u, "getBlockByNumber", json!([n, false])), batch(u, "getLatestBlock", json!([false]))), (Some(a), Some(b)) if a < b))
}

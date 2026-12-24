//! The XRP Ledger as the other chain of a swap: its built-in escrow with a condition (PREIMAGE-SHA-256). No contract. Written from the source of the ledger's
//! server (XRPLF/rippled, develop, 17.12.2026: conditions/, tx/transactors/escrow/) and its documentation; the byte strings in tests/xrp_rules.rs are from
//! the tests of Ripple's own library (XRPLF/xrpl.js at 8cb95b6).
//!
//! What is different from Nimiq:
//! - A transaction does not carry the network: one for the test network would be valid on the main network too, if the same key had coins there. So each
//!   network has a key of its own (`key`), and nothing made for the one can ever be used on the other.
//! - An address exists only with 1 XRP on it, and an open lock keeps 0.2 XRP more back.
//! - A validated ledger is final at once.
//! - Anybody may send the claim once the secret is known; the coins go to the recipient all the same.
use crate::deal::{Counterpart, OtherLock};
use crate::other::{self, Made, Other, Outcome, Place};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256, Sha512};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Net { pub coin: &'static str, pub id: u64 }
/// `network_id` in the answer of `server_info`
pub const MAIN: Net = Net { coin: "XRP", id: 0 };
pub const TEST: Net = Net { coin: "XRP-test", id: 1 };
pub fn net(coin: &str) -> Option<Net> { [MAIN, TEST].into_iter().find(|n| n.coin == coin) }
impl Net { pub fn about(&self) -> &'static Counterpart { crate::deal::counterpart(self.coin).expect("on the list of the deals") } }

// ---------------------------------------------------------------- addresses
/// RIPEMD-160, only for the address of a key (ISO/IEC 10118-3); the vectors of its authors are in the tests
pub fn ripemd160(m: &[u8]) -> [u8; 20] {
    const R: [u8; 80] = [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15, 7,4,13,1,10,6,15,3,12,0,9,5,2,14,11,8, 3,10,14,4,9,15,8,1,2,7,0,6,13,11,5,12, 1,9,11,10,0,8,12,4,13,3,7,15,14,5,6,2, 4,0,5,9,7,12,2,10,14,1,3,8,11,6,15,13];
    const Q: [u8; 80] = [5,14,7,0,9,2,11,4,13,6,15,8,1,10,3,12, 6,11,3,7,0,13,5,10,14,15,8,12,4,9,1,2, 15,5,1,3,7,14,6,9,11,8,12,2,10,0,4,13, 8,6,4,1,3,11,15,0,5,12,2,13,9,7,10,14, 12,15,10,4,1,5,8,7,6,2,13,14,0,3,9,11];
    const S: [u8; 80] = [11,14,15,12,5,8,7,9,11,13,14,15,6,7,9,8, 7,6,8,13,11,9,7,15,7,12,15,9,11,7,13,12, 11,13,6,7,14,9,13,15,14,8,13,6,5,12,7,5, 11,12,14,15,14,15,9,8,9,14,5,6,8,6,5,12, 9,15,5,11,6,8,13,12,5,12,13,14,11,8,5,6];
    const T: [u8; 80] = [8,9,9,11,13,15,15,5,7,7,8,11,14,14,12,6, 9,13,15,7,12,8,9,11,7,7,12,7,6,15,13,11, 9,7,15,11,8,6,6,14,12,13,5,14,13,13,7,5, 15,5,8,11,14,14,6,14,6,9,12,9,12,5,15,8, 8,5,12,9,12,5,14,6,8,13,6,5,15,13,11,11];
    const K: [u32; 5] = [0, 0x5a827999, 0x6ed9eba1, 0x8f1bbcdc, 0xa953fd4e];
    const L: [u32; 5] = [0x50a28be6, 0x5c4dd124, 0x6d703ef3, 0x7a6d76e9, 0];
    let f = |j: usize, x: u32, y: u32, z: u32| match j { 0 => x ^ y ^ z, 1 => (x & y) | (!x & z), 2 => (x | !y) ^ z, 3 => (x & z) | (y & !z), _ => x ^ (y | !z) };
    let mut h: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut d = m.to_vec();
    d.push(0x80);
    while d.len() % 64 != 56 { d.push(0); }
    d.extend_from_slice(&(m.len() as u64 * 8).to_le_bytes());
    for b in d.chunks(64) {
        let x: Vec<u32> = b.chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
        let (mut a, mut c) = (h, h);
        for j in 0..80 {
            let step = |v: &mut [u32; 5], g: u32, w: u32, k: u32, s: u8| { let t = v[0].wrapping_add(g).wrapping_add(w).wrapping_add(k).rotate_left(u32::from(s)).wrapping_add(v[4]); *v = [v[4], t, v[1], v[2].rotate_left(10), v[3]]; };
            let g = f(j / 16, a[1], a[2], a[3]);
            step(&mut a, g, x[R[j] as usize], K[j / 16], S[j]);
            let g = f(4 - j / 16, c[1], c[2], c[3]);
            step(&mut c, g, x[Q[j] as usize], L[j / 16], T[j]);
        }
        h = [h[1].wrapping_add(a[2]).wrapping_add(c[3]), h[2].wrapping_add(a[3]).wrapping_add(c[4]), h[3].wrapping_add(a[4]).wrapping_add(c[0]), h[4].wrapping_add(a[0]).wrapping_add(c[1]), h[0].wrapping_add(a[1]).wrapping_add(c[2])];
    }
    let mut o = [0u8; 20];
    for (i, w) in h.iter().enumerate() { o[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes()); }
    o
}
pub type Address = [u8; 20];
const LETTERS: &[u8; 58] = b"rpshnaf39wBUDNEGHJKLM4PQRST7VWXYZ2bcdeCg65jkm8oFqi1tuvAxyz";
fn check_of(b: &[u8]) -> [u8; 4] { Sha256::digest(Sha256::digest(b))[..4].try_into().unwrap() }
pub fn write_address(a: &Address) -> String {
    let mut b = vec![0u8];
    b.extend_from_slice(a);
    b.extend_from_slice(&check_of(&b));
    let mut n: Vec<u8> = Vec::new();          // digits in base 58, lowest first
    for x in &b { let mut c = u32::from(*x); for y in n.iter_mut() { c += u32::from(*y) << 8; *y = (c % 58) as u8; c /= 58; } while c > 0 { n.push((c % 58) as u8); c /= 58; } }
    b.iter().take_while(|x| **x == 0).map(|_| 'r').chain(n.iter().rev().map(|y| LETTERS[*y as usize] as char)).collect()
}
/// None: not an address, or a typing error
pub fn read_address(text: &str) -> Option<Address> {
    if !(25..=35).contains(&text.len()) { return None; }
    let mut b = [0u8; 25];
    for c in text.bytes() { let mut v = LETTERS.iter().position(|l| *l == c)? as u32; for x in b.iter_mut().rev() { v += u32::from(*x) * 58; *x = v as u8; v >>= 8; } if v != 0 { return None; } }
    let a: Address = b[1..21].try_into().ok()?;
    (b[0] == 0 && check_of(&b[..21]) == b[21..] && write_address(&a) == text).then_some(a)
}
/// the 33 bytes that stand for an ed25519 key
fn public(key: &SigningKey) -> Vec<u8> { [&[0xED][..], key.verifying_key().as_bytes()].concat() }
pub fn address_of(public_key: &[u8]) -> Address { ripemd160(&Sha256::digest(public_key)) }

// ---------------------------------------------------------------- transactions (the fields in the order of their codes)
const CREATE: u16 = 1;
const FINISH: u16 = 2;
const CANCEL: u16 = 4;
/// One of the three transactions with an escrow. Fields that are not there are None or empty; there are no others in ours, and one with others is not read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tx {
    pub kind: u16, pub flags: Option<u32>, pub sequence: Option<u32>, pub tag: Option<u32>, pub offer: Option<u32>, pub last: Option<u32>, pub cancel: Option<u32>, pub finish: Option<u32>,
    pub amount: Option<u64>, pub fee: Option<u64>, pub key: Option<Vec<u8>>, pub signature: Option<Vec<u8>>, pub secret: Option<Vec<u8>>, pub condition: Option<Vec<u8>>,
    pub account: Address, pub owner: Option<Address>, pub to: Option<Address>,
}
impl Tx {
    fn write(&self, signed: bool) -> Vec<u8> {
        let mut o = vec![0x12];
        o.extend_from_slice(&self.kind.to_be_bytes());
        for (code, v) in [(&[0x22][..], self.flags), (&[0x24], self.sequence), (&[0x2E], self.tag), (&[0x20, 25], self.offer), (&[0x20, 27], self.last), (&[0x20, 36], self.cancel), (&[0x20, 37], self.finish)] {
            if let Some(v) = v { o.extend_from_slice(code); o.extend_from_slice(&v.to_be_bytes()); }
        }
        for (code, v) in [(0x61, self.amount), (0x68, self.fee)] { if let Some(v) = v { o.push(code); o.extend_from_slice(&(v | 1 << 62).to_be_bytes()); } }
        // every text of ours is shorter than 193 bytes: one byte of length
        for (code, v) in [(&[0x73][..], &self.key), (&[0x74], &self.signature), (&[0x70, 16], &self.secret), (&[0x70, 17], &self.condition)] {
            if let Some(v) = v.as_ref().filter(|_| signed || code != [0x74]) { o.extend_from_slice(code); o.push(v.len() as u8); o.extend_from_slice(v); }
        }
        for (code, v) in [(0x81, Some(self.account)), (0x82, self.owner), (0x83, self.to)] { if let Some(v) = v { o.extend_from_slice(&[code, 20]); o.extend_from_slice(&v); } }
        o
    }
    pub fn bytes(&self) -> Vec<u8> { self.write(true) }
    pub fn hash(&self) -> String { hex::encode_upper(&Sha512::digest([b"TXN\0", &self.bytes()[..]].concat())[..32]) }
    pub fn sign(&mut self, key: &SigningKey) { self.key = Some(public(key)); self.signature = Some(key.sign(&[b"STX\0", &self.write(false)[..]].concat()).to_bytes().to_vec()); }
    /// From a server's JSON. None if there is a field that is not known here: then its bytes cannot be built, and nothing is believed.
    pub fn read(v: &Value) -> Option<Tx> {
        let kind = match v["TransactionType"].as_str()? { "EscrowCreate" => CREATE, "EscrowFinish" => FINISH, "EscrowCancel" => CANCEL, _ => return None };
        let mut t = Tx { kind, ..Default::default() };
        for (k, x) in v.as_object()? {
            let number = || x.as_u64().and_then(|n| u32::try_from(n).ok());
            let drops = || x.as_str().and_then(|s| s.parse::<u64>().ok()).filter(|n| *n <= 100_000_000_000_000_000);
            let data = || x.as_str().and_then(|s| hex::decode(s).ok()).filter(|b| b.len() < 193);
            let who = || x.as_str().and_then(read_address);
            match k.as_str() {
                "TransactionType" | "hash" | "date" | "ledger_index" | "inLedger" | "ctid" | "DeliverMax" | "close_time_iso" | "ledger_hash" | "meta" | "validated" => {}
                "Flags" => t.flags = Some(number()?), "Sequence" => t.sequence = Some(number()?), "DestinationTag" => t.tag = Some(number()?), "OfferSequence" => t.offer = Some(number()?),
                "LastLedgerSequence" => t.last = Some(number()?), "CancelAfter" => t.cancel = Some(number()?), "FinishAfter" => t.finish = Some(number()?),
                "Amount" => t.amount = Some(drops()?), "Fee" => t.fee = Some(drops()?),
                "SigningPubKey" => t.key = Some(data()?), "TxnSignature" => t.signature = Some(data()?), "Fulfillment" => t.secret = Some(data()?), "Condition" => t.condition = Some(data()?),
                "Account" => t.account = who()?, "Owner" => t.owner = Some(who()?), "Destination" => t.to = Some(who()?),
                _ => return None,
            }
        }
        Some(t)
    }
}
/// The condition for a secret of exactly 32 bytes: the hash, and the length ("cost") next to it. A secret of another length does not fit it.
pub fn condition(hash: &[u8; 32]) -> Vec<u8> { [&[0xA0, 0x25, 0x80, 0x20][..], hash, &[0x81, 0x01, 0x20]].concat() }
fn hash_in(condition: &[u8]) -> Option<&[u8]> { (condition.len() >= 36 && condition[0] == 0xA0 && condition[2..4] == [0x80, 0x20]).then(|| &condition[4..36]) }
pub fn fulfillment(secret: &[u8; 32]) -> Vec<u8> { [&[0xA0, 0x22, 0x80, 0x20][..], secret].concat() }
/// The secret in a fulfillment, if it is the one behind the hash
pub fn secret_in(f: &[u8], hash: &[u8; 32]) -> Option<Vec<u8>> { (0..f.len()).map(|i| &f[i..]).find(|s| s.len() <= 128 && Sha256::digest(s)[..] == hash[..]).map(|s| s.to_vec()) }
/// Seconds since 1.1.2000, as the ledger counts
const EPOCH: i64 = 946_684_800;
fn ledger_time(ms: i64) -> u32 { u32::try_from(ms / 1000 - EPOCH).unwrap_or(0) }
fn unix_ms(t: u32) -> i64 { (i64::from(t) + EPOCH) * 1000 }
const LOCK_FEE: u64 = 1_000;
/// the ledger asks for 10 drops times 32 + (length of the fulfillment / 16), and 10 more: 350. More, so that it is not in vain when many want to get in
const TAKE_FEE: u64 = 5_000;
#[cfg(test)]
#[test]
fn the_terms_name_the_highest_fee() { for c in ["XRP", "XRP-test"] { assert_eq!(crate::deal::counterpart(c).unwrap().fee as u64, TAKE_FEE.max(LOCK_FEE)); } }

// ---------------------------------------------------------------- what the servers say (JSON-RPC)
pub type AskNode<'a> = &'a dyn Fn(&str, &str, Value) -> Option<Value>;
/// `result`, also if it is an error of the ledger ("entryNotFound"). None: no answer.
pub fn ask_node(url: &str, method: &str, params: Value) -> Option<Value> {
    let body = json!({ "method": method, "params": [params] }).to_string();
    let v: Value = serde_json::from_slice(&crate::bridge::send_json(url, &body, 15_000)?).ok()?;
    v.get("result").cloned()
}
/// As the other chain of a swap. A lock is found again by `<sender>/<sequence number>/<recipient>/<a ledger before it>`.
pub struct Xrp<'a> { pub key: SigningKey, pub net: Net, pub nodes: &'a [String], pub ask: AskNode<'a> }
struct Id { owner: String, sequence: u32, to: String, since: u32 }
fn id_of(id: &str) -> Outcome<Id> {
    let p: Vec<&str> = id.split('/').collect();
    match (p.len(), p.first().and_then(|a| read_address(a)), p.get(1).and_then(|n| n.parse().ok()), p.get(2).and_then(|a| read_address(a)), p.get(3).and_then(|n| n.parse().ok())) { (4, Some(_), Some(sequence), Some(_), Some(since)) => Ok(Id { owner: p[0].into(), sequence, to: p[2].into(), since }), _ => Err("The name of the lock is damaged.".into()) }
}
impl Xrp<'_> {
    /// From the wallet's 24 words, for each network another one: a transaction here does not say for which network it is. The path is our own, because other
    /// wallets use another kind of key; so the coins are reached with this program only.
    pub fn key(seed: &[u8], account: u32, net: Net) -> Outcome<SigningKey> { Ok(SigningKey::from_bytes(&crate::wallet::derive_(seed, &format!("m/44'/144'/{}'/{}'", account, net.id))?)) }
    fn one(&self, node: &str, method: &str, params: Value) -> Outcome<Value> {
        match (self.ask)(node, method, params) { Some(v) if v["error"].is_null() || ["entryNotFound", "actNotFound", "txnNotFound"].contains(&v["error"].as_str().unwrap_or("")) => Ok(v), _ => Err(format!("{} does not answer.", node)) }
    }
    fn first(&self) -> Outcome<&String> { self.nodes.first().ok_or_else(|| "No server of the XRP Ledger is named.".into()) }
    /// balance and sequence number; None: the address does not exist yet
    fn account(&self, address: &str) -> Outcome<Option<(u64, u32, u64)>> { self.account_at(self.first()?, address) }
    fn account_at(&self, node: &str, address: &str) -> Outcome<Option<(u64, u32, u64)>> {
        let v = self.one(node, "account_info", json!({ "account": address, "ledger_index": "current" }))?;
        if v["error"] == "actNotFound" { return Ok(None); }
        let d = &v["account_data"];
        match (d["Balance"].as_str().and_then(|b| b.parse().ok()), d["Sequence"].as_u64().and_then(|n| u32::try_from(n).ok()), d["OwnerCount"].as_u64()) { (Some(b), Some(s), Some(o)) => Ok(Some((b, s, o))), _ => Err("The answer of the XRP Ledger cannot be read.".into()) }
    }
    /// One server's transactions of an address in validated ledgers since `since`, the OLDEST first: the transaction, its result, its ledger.
    /// A lock has no address of its own here, so its claim stands among everything else that the sender and the recipient do. Read forwards from the lock,
    /// nothing that is sent after the claim can bury it.
    fn list(&self, node: &str, address: &str, since: u32, mut each: impl FnMut(&Value) -> bool) -> Outcome<()> {
        other::pages(|at| {
            let mut p = json!({ "account": address, "ledger_index_min": since, "ledger_index_max": -1, "limit": 200, "forward": true });
            if !at.is_null() { p["marker"] = at.clone(); }
            let v = self.one(node, "account_tx", p)?;
            if v["error"] == "actNotFound" { return Ok((Vec::new(), Value::Null)); }
            Ok((v["transactions"].as_array().ok_or_else(|| format!("{} does not answer.", node))?.clone(), v["marker"].clone()))
        }, |t| t["validated"] == true && each(t))
    }
    /// What every server lists, with the same result. `one`: there can be only one such transaction, so each list is read up to it
    fn listed(&self, address: &str, since: u32, one: bool, wanted: impl Fn(&Value) -> bool) -> Outcome<Vec<Value>> {
        let mut lists = Vec::new();
        for u in self.nodes { let mut l = Vec::new(); self.list(u, address, since, |t| { let w = wanted(t); if w { l.push(t.clone()); } w && one })?; lists.push(l); }
        let same = |a: &Value, b: &Value| a["tx"]["hash"] == b["tx"]["hash"] && a["meta"]["TransactionResult"] == b["meta"]["TransactionResult"];
        let (first, others) = lists.split_first().ok_or("No server of the XRP Ledger is named.")?;
        let all: Vec<Value> = first.iter().filter(|t| others.iter().all(|l| l.iter().any(|x| same(t, x)))).cloned().collect();
        // some know of one and they do not agree: that is not "there is none"
        if one && all.is_empty() && lists.iter().any(|l| !l.is_empty()) { return Err("The servers of the XRP Ledger say different things. Waiting until they agree.".into()); }
        Ok(all)
    }
    /// Is the escrow in the last validated ledger? `Some(true)`: every server shows it; `Some(false)`: none does; None: they differ
    fn open(&self, id: &Id) -> Outcome<Option<bool>> {
        let mut said = Vec::new();
        for u in self.nodes { said.push(self.one(u, "ledger_entry", json!({ "escrow": { "owner": id.owner, "seq": id.sequence }, "ledger_index": "validated" }))?["error"].is_null()); }
        Ok(if said.iter().all(|x| *x) { Some(true) } else if said.iter().all(|x| !*x) { Some(false) } else { None })
    }
    /// The last validated ledger: the lowest that a server names, so that a wrong one hides nothing and lets no transaction live longer
    fn newest(&self) -> Outcome<u32> { self.nodes.iter().filter_map(|u| self.one(u, "server_info", json!({})).ok()?["info"]["validated_ledger"]["seq"].as_u64().and_then(|n| u32::try_from(n).ok())).min().ok_or_else(|| "The XRP Ledger does not answer.".into()) }
    /// valid up to and with ledger `last`; there is one every 3 to 5 seconds
    fn signed(&self, mut t: Tx, sequence: u32, last: u32) -> Tx {
        t.account = address_of(&public(&self.key));
        (t.sequence, t.last, t.flags) = (Some(sequence), Some(last), Some(0));
        t.sign(&self.key);
        t
    }
    /// For a claim or a refund: with every sequence number that a server names. Only the right one can enter the ledger, and no server can keep the coins in
    /// the lock by being silent or by saying something wrong.
    fn out(&self, t: Tx) -> Outcome<()> {
        let own = self.address();
        let all = other::different(self.nodes.iter().filter_map(|u| self.account_at(u, &own).ok().flatten()).map(|a| a.1));
        if all.is_empty() { return Err("The XRP Ledger does not answer, or your address is not there.".into()); }
        let newest = other::different(self.nodes.iter().filter_map(|u| self.one(u, "server_info", json!({})).ok()?["info"]["validated_ledger"]["seq"].as_u64().and_then(|n| u32::try_from(n).ok())));
        for s in all { for n in &newest { self.send(&self.signed(t.clone(), s, n.saturating_add(20)).bytes()); } }
        Ok(())
    }
}
impl Other for Xrp<'_> {
    fn about(&self) -> &'static Counterpart { self.net.about() }
    fn check(&self) -> Outcome<()> {
        other::enough(self.nodes, self.about())?;
        for u in self.nodes {
            let id = self.one(u, "server_info", json!({}))?["info"]["network_id"].as_u64();
            if id != Some(self.net.id) { return Err(format!("Wrong network: {} belongs to network {}, and {} to network {}.", u, id.map_or("unknown".into(), |n| n.to_string()), self.net.coin, self.net.id)); }
        }
        Ok(())
    }
    fn address(&self) -> String { write_address(&address_of(&public(&self.key))) }
    fn prove(&self, request: &str) -> String { other::proof(&self.key, request) }
    fn is_address(&self, text: &str) -> bool { read_address(text).is_some() }
    /// 1 XRP stays on every address, and 0.2 XRP for each thing it has in the ledger, such as this lock
    fn can_lock(&self, amount: i64) -> Outcome<()> {
        let l = self.one(self.first()?, "server_info", json!({}))?["info"]["validated_ledger"].clone();
        let drops = |k: &str| l[k].as_f64().map(|x| (x * 1e6).round() as u64).ok_or("The XRP Ledger does not answer.");
        let (base, each) = (drops("reserve_base_xrp")?, drops("reserve_inc_xrp")?);
        let (have, _, things) = self.account(&self.address())?.unwrap_or((0, 0, 0));
        let need = amount as u64 + base + each * (things + 1) + LOCK_FEE + 2 * TAKE_FEE;
        if have < need { return Err(format!("There is not enough XRP at your address: {} are needed, with what the ledger keeps back as long as the lock is open.", need as f64 / 1e6)); }
        Ok(())
    }
    fn holds(&self, address: &str, amount: i64) -> Option<bool> { Some(self.account(address).ok()?.map_or(false, |(have, _, _)| have >= amount as u64)) }
    fn can_take(&self) -> Outcome<()> {
        match self.account(&self.address())? {
            Some((have, _, _)) if have >= 10 * TAKE_FEE => Ok(()),
            _ => Err(format!("Your XRP address {} has to exist before you can take coins there: send 1 XRP to it first. It stays yours.", self.address())),
        }
    }
    fn lock(&self, to: &str, amount: i64, hash: &[u8; 32], end: i64, now: i64) -> Outcome<Made> {
        let to_ = read_address(to).ok_or("The seller's XRP address is not valid. Pay nothing.")?;
        let (sequence, newest) = (self.account(&self.address())?.ok_or("Your address does not exist on the XRP Ledger yet: it needs 1 XRP.")?.1, self.newest()?);
        // 150 ledgers: ten minutes at most, and twenty before it is said that it never arrived
        let t = self.signed(Tx { kind: CREATE, amount: Some(amount as u64), fee: Some(LOCK_FEE), condition: Some(condition(hash)), cancel: Some(ledger_time(end)), to: Some(to_), ..Default::default() }, sequence, newest + 150);
        Ok(Made { id: format!("{}/{}/{}/{}", self.address(), sequence, to, newest), bytes: t.bytes(), until: now + 1_200_000 })
    }
    fn send(&self, bytes: &[u8]) { for u in self.nodes { (self.ask)(u, "submit", json!({ "tx_blob": hex::encode_upper(bytes) })); } }
    fn find(&self, from: &str, hash: &str) -> Outcome<(Vec<(String, OtherLock)>, Option<String>)> {
        let (mut found, mut why) = (Vec::new(), None);
        // two days back: a lock lasts two hours
        let since = self.newest()?.saturating_sub(60_000);
        for v in self.listed(from, since, false, |v| v["tx"]["TransactionType"] == "EscrowCreate")? {
            // the terms are read from bytes that have the hash of the transaction, not from what the server writes next to it
            let Some(t) = Tx::read(&v["tx"]).filter(|t| t.kind == CREATE && Some(t.hash().as_str()) == v["tx"]["hash"].as_str() && write_address(&t.account) == from) else { continue };
            let (Some(c), Some(to), Some(amount), Some(sequence)) = (&t.condition, t.to, t.amount, t.sequence) else { continue };
            if hash_in(c).map(hex::encode).as_deref() != Some(hash) || v["meta"]["TransactionResult"] != "tesSUCCESS" { continue; }
            let id = Id { owner: from.into(), sequence, to: write_address(&to), since };
            match self.open(&id)? { Some(true) => {} Some(false) => { why = Some("The coins in the lock have been taken out.".into()); continue; } None => { why = Some("The servers of the XRP Ledger say different things. Waiting until they agree.".into()); continue; } }
            let exact = hex::decode(hash).ok().and_then(|h| h.try_into().ok()).map_or(false, |h: [u8; 32]| *c == condition(&h));
            found.push((format!("{}/{}/{}/{}", id.owner, sequence, id.to, since), OtherLock {
                coin: self.net.coin.into(), to: id.to, amount: i64::try_from(amount).unwrap_or(0), hash: hash.into(),
                // a time before which it cannot be opened, no end, another kind of condition or a tag: not what was agreed
                plain_sha256: exact && t.finish.is_none() && t.cancel.is_some() && t.tag.is_none(), end: t.cancel.map_or(0, unix_ms), is_final: true,
            }));
        }
        Ok((found, why))
    }
    fn place(&self, id: &str) -> Outcome<Place> {
        let i = id_of(id)?;
        match self.open(&i)? { Some(true) => return Ok(Place::Open), None => return Err("The servers of the XRP Ledger say different things. Waiting until they agree.".into()), Some(false) => {} }
        let of = |v: &Value, kind: &str| v["tx"]["TransactionType"] == kind && v["meta"]["TransactionResult"] == "tesSUCCESS" && v["tx"]["Owner"] == i.owner.as_str() && v["tx"]["OfferSequence"].as_u64() == Some(u64::from(i.sequence));
        let moves = self.listed(&i.owner, i.since, true, |v| of(v, "EscrowFinish") || of(v, "EscrowCancel"))?;
        Ok(if moves.iter().any(|v| of(v, "EscrowFinish")) { Place::Taken(true) } else if moves.iter().any(|v| of(v, "EscrowCancel")) { Place::Returned(true) } else { Place::Nowhere })
    }
    /// A claim that failed is listed for the one who sent it, so both addresses are looked at
    fn shown(&self, id: &str, hash: &[u8; 32]) -> Option<Vec<u8>> {
        let i = id_of(id).ok()?;
        for u in self.nodes {
            for a in [&i.owner, &i.to] {
                let mut s = None;
                let _ = self.list(u, a, i.since, |v| { s = v["tx"]["Fulfillment"].as_str().and_then(|x| hex::decode(x).ok()).and_then(|f| secret_in(&f, hash)); s.is_some() });
                if s.is_some() { return s; }
            }
        }
        None
    }
    fn take(&self, id: &str, hash: &[u8; 32], secret: &[u8; 32]) -> Outcome<()> {
        let i = id_of(id)?;
        // a claim that comes too late would show the secret once more and cost a fee; if nobody can say, it is sent
        if self.open(&i) == Ok(Some(false)) { return Ok(()); }
        self.out(Tx { kind: FINISH, fee: Some(TAKE_FEE), owner: read_address(&i.owner), offer: Some(i.sequence), condition: Some(condition(hash)), secret: Some(fulfillment(secret)), ..Default::default() })
    }
    fn refund(&self, id: &str) -> Outcome<()> {
        let i = id_of(id)?;
        self.out(Tx { kind: CANCEL, fee: Some(LOCK_FEE), owner: read_address(&i.owner), offer: Some(i.sequence), ..Default::default() })
    }
}

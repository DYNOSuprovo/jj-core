//! Nimiq as the other chain of a swap: addresses, the bytes of the transactions that create, take and refund a lock ("HTLC account"), and what its nodes
//! say about one. Written from the source of Nimiq's node (core-rs-albatross at 7adda3d; the file names are at each part). The lock is part of their
//! protocol, so there is no contract.
//!
//! The lock's terms are never taken from a node's word: the creating transaction is fetched, its hash is computed here, and the terms are read from its
//! bytes. What a node has to be believed is that this transaction is in the chain and final. So real coins need three nodes that say the same.
//!
//! The coin of a deal is bound to the network that the nodes name (`Net`): "NIM" to the main network, "NIM-test" to the test network. Every transaction
//! carries the network's number in its signed bytes as well.
use crate::deal::{Counterpart, OtherLock};
use crate::other::{self, Made, Other, Outcome, Place};
use crate::randomx::blake2b256;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};

/// networks.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Net { pub coin: &'static str, pub id: u8, pub name: &'static str }
pub const MAIN: Net = Net { coin: "NIM", id: 24, name: "MainAlbatross" };
pub const TEST: Net = Net { coin: "NIM-test", id: 5, name: "TestAlbatross" };
pub fn net(coin: &str) -> Option<Net> { [MAIN, TEST].into_iter().find(|n| n.coin == coin) }
impl Net { pub fn about(&self) -> &'static Counterpart { crate::deal::counterpart(self.coin).expect("on the list of the deals") } }

// ---------------------------------------------------------------- addresses (keys/src/address.rs)
pub type Address = [u8; 20];
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKLMNPQRSTUVXY";
/// IBAN check: the text with its first four characters at the end, letters as two digits, mod 97
fn iban(t: &str) -> Option<u32> {
    let (head, tail) = t.split_at_checked(4)?;
    let mut r = 0u32;
    for c in tail.bytes().chain(head.bytes()) {
        r = match c { b'0'..=b'9' => r * 10 + u32::from(c - b'0'), b'A'..=b'Z' => r * 100 + u32::from(c - b'A') + 10, _ => return None } % 97;
    }
    Some(r)
}
/// "NQ07 0000 ..." without the spaces
pub fn write_address(a: &Address) -> String {
    let (mut t, mut acc, mut bits) = (String::new(), 0u32, 0);
    for b in a { acc = acc << 8 | u32::from(*b); bits += 8; while bits >= 5 { bits -= 5; t.push(LETTERS[(acc >> bits & 31) as usize] as char); } }
    format!("NQ{:02}{}", 98 - iban(&format!("NQ00{}", t)).unwrap_or(0), t)
}
/// With or without spaces, capitals only as Nimiq writes them. None: not an address, or a typing error (the check digits do not fit)
pub fn read_address(text: &str) -> Option<Address> {
    let t: String = text.chars().filter(|c| *c != ' ').collect();
    if t.len() != 36 || !t.is_ascii() || !t.starts_with("NQ") || iban(&t)? != 1 { return None; }
    let (mut a, mut acc, mut bits, mut n) = ([0u8; 20], 0u32, 0, 0);
    for c in t.bytes().skip(4) {
        acc = acc << 5 | LETTERS.iter().position(|l| *l == c)? as u32;
        bits += 5;
        if bits >= 8 { bits -= 8; a[n] = (acc >> bits) as u8; n += 1; }
    }
    (write_address(&a) == t).then_some(a)
}
pub fn address_of(public_key: &[u8; 32]) -> Address { blake2b256(public_key)[..20].try_into().unwrap() }

// ---------------------------------------------------------------- transactions (primitives/transaction/src/lib.rs)
const BASIC: u8 = 0;
const HTLC: u8 = 2;
const CREATES: u8 = 1;
/// hash kinds in account/htlc_contract.rs
const SHA256: u8 = 3;
/// `sender_data` is not used for any of ours
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tx { pub sender: Address, pub sender_type: u8, pub recipient: Address, pub recipient_type: u8, pub data: Vec<u8>, pub value: u64, pub fee: u64, pub start: u32, pub network: u8, pub flags: u8, pub proof: Vec<u8> }
fn length(n: usize, o: &mut Vec<u8>) { let mut n = n; while n > 127 { o.push(n as u8 | 128); n >>= 7; } o.push(n as u8); }
impl Tx {
    /// what is signed and hashed (`serialize_content`)
    pub fn content(&self) -> Vec<u8> {
        let mut o = (self.data.len() as u16).to_be_bytes().to_vec();
        o.extend_from_slice(&self.data);
        o.extend_from_slice(&self.sender);
        o.push(self.sender_type);
        o.extend_from_slice(&self.recipient);
        o.push(self.recipient_type);
        o.extend_from_slice(&self.value.to_be_bytes());
        o.extend_from_slice(&self.fee.to_be_bytes());
        o.extend_from_slice(&self.start.to_be_bytes());
        o.extend_from_slice(&[self.network, self.flags, 0]);          // the last one: length of the sender data
        o
    }
    pub fn hash(&self) -> String { hex::encode(blake2b256(&self.content())) }
    /// the address of the account that this transaction creates
    pub fn creates(&self) -> Address { blake2b256(&Tx { recipient: [0; 20], ..self.clone() }.content())[..20].try_into().unwrap() }
    /// the whole transaction, as a node takes it (the extended form)
    pub fn bytes(&self) -> Vec<u8> {
        let mut o = vec![1];
        o.extend_from_slice(&self.sender);
        o.extend_from_slice(&[self.sender_type, 0]);
        o.extend_from_slice(&self.recipient);
        o.push(self.recipient_type);
        length(self.data.len(), &mut o);
        o.extend_from_slice(&self.data);
        o.extend_from_slice(&self.value.to_be_bytes());
        o.extend_from_slice(&self.fee.to_be_bytes());
        o.extend_from_slice(&self.start.to_be_bytes());
        o.extend_from_slice(&[self.network, self.flags]);
        length(self.proof.len(), &mut o);
        o.extend_from_slice(&self.proof);
        o
    }
    /// signature_proof.rs: kind ed25519 without flags, public key, empty Merkle path, signature
    pub fn signature(&self, key: &SigningKey) -> Vec<u8> {
        let mut o = vec![0];
        o.extend_from_slice(key.verifying_key().as_bytes());
        o.push(0);
        o.extend_from_slice(&key.sign(&self.content()).to_bytes());
        o
    }
}

// ---------------------------------------------------------------- locks (primitives/transaction/src/account/htlc_contract.rs)
/// The terms in the creating transaction
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terms { pub sender: Address, pub recipient: Address, pub hash_kind: u8, pub hash: Vec<u8>, pub rounds: u8, pub timeout: u64 }
impl Terms {
    fn bytes(&self) -> Vec<u8> { [&self.sender[..], &self.recipient, &[self.hash_kind], &self.hash, &[self.rounds], &self.timeout.to_be_bytes()].concat() }
    /// 82 bytes; 114 for SHA-512
    pub fn read(d: &[u8]) -> Option<Terms> {
        let kind = *d.get(40)?;
        let n = match kind { 1 | SHA256 => 32, 4 => 64, _ => return None };
        if d.len() != 50 + n { return None; }
        Some(Terms { sender: d[..20].try_into().ok()?, recipient: d[20..40].try_into().ok()?, hash_kind: kind, hash: d[41..41 + n].to_vec(), rounds: d[41 + n], timeout: u64::from_be_bytes(d[42 + n..].try_into().ok()?) })
    }
}
/// Locks `value` for `recipient` until `timeout` (ms). `hash`: SHA-256 of the secret. The coins go back to the same address.
pub fn create(key: &SigningKey, recipient: Address, value: u64, hash: [u8; 32], timeout: u64, start: u32, net: Net) -> Tx {
    let sender = address_of(key.verifying_key().as_bytes());
    let data = Terms { sender, recipient, hash_kind: SHA256, hash: hash.to_vec(), rounds: 1, timeout }.bytes();
    let mut t = Tx { sender, sender_type: BASIC, recipient: [0; 20], recipient_type: HTLC, data, value, fee: 0, start, network: net.id, flags: CREATES, proof: Vec::new() };
    t.recipient = t.creates();
    t.proof = t.signature(key);
    t
}
fn out(lock: Address, to: Address, value: u64, start: u32, net: Net) -> Tx { Tx { sender: lock, sender_type: HTLC, recipient: to, recipient_type: BASIC, data: Vec::new(), value, fee: 0, start, network: net.id, flags: 0, proof: Vec::new() } }
/// Takes everything in the lock to the recipient's own address. From the moment this is sent everybody can read the secret.
pub fn take(key: &SigningKey, lock: Address, value: u64, hash: [u8; 32], secret: [u8; 32], start: u32, net: Net) -> Tx {
    let mut t = out(lock, address_of(key.verifying_key().as_bytes()), value, start, net);
    t.proof = [&[0, 1, SHA256][..], &hash, &[32], &secret, &t.signature(key)].concat();
    t
}
/// Back to the sender, once the time of the lock is over
pub fn refund(key: &SigningKey, lock: Address, value: u64, start: u32, net: Net) -> Tx {
    let mut t = out(lock, address_of(key.verifying_key().as_bytes()), value, start, net);
    t.proof = [&[2][..], &t.signature(key)].concat();
    t
}
/// The secret in a transaction that took a lock: what SHA-256 turns into `hash`. Several rounds are followed, and a secret of 64 bytes is found too.
pub fn secret_in(proof: &[u8], hash: &[u8; 32]) -> Option<Vec<u8>> {
    use sha2::{Digest, Sha256};
    if *proof.first()? != 0 || proof.get(2) != Some(&SHA256) || proof.get(3..35)? != hash { return None; }
    let n = *proof.get(35)? as usize;
    if n != 32 && n != 64 { return None; }
    let mut s = proof.get(36..36 + n)?.to_vec();
    for _ in 0..*proof.get(1)? {
        let next = Sha256::digest(&s).to_vec();
        if next == hash { return Some(s); }
        s = next;
    }
    None
}

// ---------------------------------------------------------------- what the nodes say (JSON-RPC)
/// Asks one node: method and parameters -> `result.data`. None: no answer, or an error.
pub type AskNode<'a> = &'a dyn Fn(&str, &str, Value) -> Option<Value>;
pub fn ask_node(url: &str, method: &str, params: Value) -> Option<Value> {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let v: Value = serde_json::from_slice(&crate::bridge::send_json(url, &body, 15_000)?).ok()?;
    v["result"].get("data").cloned()
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unsure {
    /// a node did not answer, or not in the expected form
    NoAnswer(String),
    /// fewer nodes than this network needs
    TooFewNodes(usize),
    /// a node runs another network than the coin of the deal belongs to
    WrongNetwork(String),
    /// no such transaction in the chain
    NotThere,
    /// the transaction is there, but is no lock, or its bytes do not fit its hash
    NoLock(&'static str),
    /// the coins have been taken or refunded
    Gone,
    Disagree,
}
impl std::fmt::Display for Unsure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Unsure::NoAnswer(n) => write!(f, "{} does not answer.", n),
            Unsure::TooFewNodes(n) => write!(f, "{} different Nimiq nodes are needed for this coin.", n),
            Unsure::WrongNetwork(t) => write!(f, "Wrong Nimiq network: {}.", t),
            Unsure::NotThere => write!(f, "The lock is not in Nimiq's chain yet."),
            Unsure::NoLock(t) => write!(f, "That is no lock: {}.", t),
            Unsure::Gone => write!(f, "The coins in the lock have been taken out."),
            Unsure::Disagree => write!(f, "The Nimiq nodes say different things."),
        }
    }
}
/// the transaction as a node writes it, read back into bytes; None if it is not what its hash says
fn tx_of(v: &Value, hash: &str) -> Option<Tx> {
    let n = |k: &str| v[k].as_u64();
    let t = Tx { sender: read_address(v["from"].as_str()?)?, sender_type: n("fromType")? as u8, recipient: read_address(v["to"].as_str()?)?, recipient_type: n("toType")? as u8, data: hex::decode(v["recipientData"].as_str()?).ok()?,
        value: n("value")?, fee: n("fee")?, start: u32::try_from(n("validityStartHeight")?).ok()?, network: n("networkId")? as u8, flags: n("flags")? as u8, proof: hex::decode(v["proof"].as_str()?).ok()? };
    (v["senderData"].as_str().unwrap_or("").is_empty() && t.hash() == hash).then_some(t)
}
/// Does every node run the network of this coin, and are they enough?
pub fn right_network(nodes: &[String], net: Net, ask: AskNode) -> Result<(), Unsure> {
    other::enough(nodes, net.about()).map_err(|_| Unsure::TooFewNodes(net.about().nodes_needed))?;
    for u in nodes {
        match ask(u, "getNetworkId", json!([])).as_ref().and_then(|v| v.as_str()) {
            Some(n) if n == net.name => {}
            Some(n) => return Err(Unsure::WrongNetwork(format!("{} runs {}, not {}", u, n, net.name))),
            None => return Err(Unsure::NoAnswer(u.clone())),
        }
    }
    Ok(())
}
/// The lock that the transaction `hash` created, if every node shows it open and untouched.
/// Final: the block that holds it lies in an earlier batch than the newest block; a macro block closed that batch, and what it closed cannot be undone.
pub fn read_lock(nodes: &[String], net: Net, hash: &str, ask: AskNode) -> Result<(Address, OtherLock), Unsure> {
    right_network(nodes, net, ask)?;
    let mut found: Option<(Address, OtherLock)> = None;
    for u in nodes {
        let q = |m: &str, p: Value| ask(u, m, p).ok_or_else(|| Unsure::NoAnswer(u.clone()));
        let v = ask(u, "getTransactionByHash", json!([hash])).ok_or(Unsure::NotThere)?;
        let t = tx_of(&v, hash).ok_or(Unsure::NoLock("the transaction does not fit its hash"))?;
        if t.network != net.id { return Err(Unsure::WrongNetwork(format!("the transaction belongs to network {}", t.network))); }
        if t.flags != CREATES || t.recipient_type != HTLC || t.recipient != t.creates() { return Err(Unsure::NoLock("the transaction creates no lock")); }
        let terms = Terms::read(&t.data).ok_or(Unsure::NoLock("the terms cannot be read"))?;
        let block = v["blockNumber"].as_u64().ok_or(Unsure::NotThere)?;
        let batch = |v: Value| v["batch"].as_u64().ok_or_else(|| Unsure::NoAnswer(u.clone()));
        let is_final = batch(q("getBlockByNumber", json!([block, false]))?)? < batch(q("getLatestBlock", json!([false]))?)?;
        let a = q("getAccountByAddress", json!([write_address(&t.recipient)]))?;
        if a["type"] != "htlc" || a["balance"].as_u64() != Some(t.value) { return Err(Unsure::Gone); }
        let one = (t.recipient, OtherLock {
            coin: net.coin.into(), to: write_address(&terms.recipient), amount: i64::try_from(t.value).map_err(|_| Unsure::NoLock("the amount is too large"))?, hash: hex::encode(&terms.hash),
            plain_sha256: terms.hash_kind == SHA256 && terms.rounds == 1, end: i64::try_from(terms.timeout).unwrap_or(i64::MAX), is_final,
        });
        match &mut found {
            None => found = Some(one),
            Some(f) => { f.1.is_final &= one.1.is_final; if (f.0, OtherLock { is_final, ..f.1.clone() }) != (one.0, OtherLock { is_final, ..one.1 }) { return Err(Unsure::Disagree); } }
        }
    }
    found.ok_or(Unsure::TooFewNodes(1))
}

// ---------------------------------------------------------------- as the other chain of a swap. A lock is found again by its address.
pub struct Nimiq<'a> { pub key: SigningKey, pub net: Net, pub nodes: &'a [String], pub ask: AskNode<'a> }
const NO_TIME: &str = "No Nimiq node answers.";
impl Nimiq<'_> {
    /// The key comes from the wallet's 24 words, at the place that Nimiq's keyguard uses for its first address (`DEFAULT_DERIVATION_PATH`, m/44'/242'/0'/0').
    /// tests/nimiq_rules.rs checks the derivation with their test words; that their wallet opens ours has not been tried.
    pub fn key(seed: &[u8], account: u32) -> Outcome<SigningKey> { Ok(SigningKey::from_bytes(&crate::wallet::derive_(seed, &format!("m/44'/242'/0'/{}'", account))?)) }
    /// The newest block, as each node that answers says it
    fn heights(&self) -> Outcome<Vec<u32>> {
        let l = other::different(self.nodes.iter().filter_map(|u| (self.ask)(u, "getBlockNumber", json!([])).and_then(|v| v.as_u64()).and_then(|n| u32::try_from(n).ok())));
        if l.is_empty() { Err(NO_TIME.into()) } else { Ok(l) }
    }
    fn height(&self) -> Outcome<u32> { self.heights().map(|l| l.into_iter().min().unwrap_or(0)) }
    /// One node's transactions of an address, the newest first. Their nodes list a lock for the one who paid and for the lock itself, not for its recipient.
    fn list(&self, node: &str, address: &str, each: impl FnMut(&Value) -> bool) -> Outcome<()> {
        other::pages(|at| {
            let l = (self.ask)(node, "getTransactionsByAddress", json!([address, 500, at])).and_then(|l| l.as_array().cloned()).ok_or_else(|| Unsure::NoAnswer(node.into()).to_string())?;
            // the next page begins after this transaction; the end is an empty page, because a node may give fewer than it was asked for
            let next = l.last().map_or(Value::Null, |t| t["hash"].clone());
            Ok((l, next))
        }, each)
    }
    /// What every node lists, with the same block and the same result, not older than block `since`. One lying node can so neither invent a transaction nor
    /// undo one. An error if one of them is silent: silence is not the same as an empty list.
    /// `one`: something has to have happened there, so it is an error too if only some of them know of it.
    fn listed(&self, address: &str, since: u64, one: bool, wanted: impl Fn(&Value) -> bool) -> Outcome<Vec<Value>> {
        let mut lists = Vec::new();
        for u in self.nodes {
            let mut l = Vec::new();
            self.list(u, address, |t| { if wanted(t) { l.push(t.clone()); } t["blockNumber"].as_u64().map_or(false, |n| n < since) })?;
            lists.push(l);
        }
        let same = |a: &Value, b: &Value| ["hash", "blockNumber", "executionResult"].iter().all(|k| a[*k] == b[*k]);
        let (first, others) = lists.split_first().ok_or("No Nimiq node is named.")?;
        let all: Vec<Value> = first.iter().filter(|t| others.iter().all(|l| l.iter().any(|x| same(t, x)))).cloned().collect();
        // some know of one and they do not agree: that is not "there is none"
        if one && all.is_empty() && lists.iter().any(|l| !l.is_empty()) { return Err(Unsure::Disagree.to_string()); }
        Ok(all)
    }
    /// For a claim or a refund: every height and every amount that a node names. Only the right ones can enter a block, and no node can keep the coins in the
    /// lock by being silent or by saying something wrong.
    fn out(&self, id: &str, make: impl Fn(u64, u32) -> Tx) -> Outcome<()> {
        let said: Vec<Value> = self.nodes.iter().filter_map(|u| (self.ask)(u, "getAccountByAddress", json!([id]))).collect();
        if said.is_empty() { return Err(NO_TIME.into()); }
        let held = other::different(said.iter().filter(|a| a["type"] == "htlc").filter_map(|a| a["balance"].as_u64()).filter(|n| *n > 0));
        if held.is_empty() { return Ok(()); }
        for h in self.heights()? { for v in &held { self.send(&make(*v, h).bytes()); } }
        Ok(())
    }
    /// What is in the lock. The most that any node says: one that shows coins is enough to go on looking after them.
    fn holds(&self, id: &str) -> Outcome<u64> {
        let mut most = 0;
        for u in self.nodes {
            let a = (self.ask)(u, "getAccountByAddress", json!([id])).ok_or_else(|| Unsure::NoAnswer(u.clone()).to_string())?;
            if a["type"] == "htlc" { most = most.max(a["balance"].as_u64().unwrap_or(0)); }
        }
        Ok(most)
    }
    /// Final: every node shows the block in an earlier batch than its newest one
    fn is_final(&self, block: u64) -> bool {
        let batch = |u: &str, m: &str, p: Value| (self.ask)(u, m, p).and_then(|b| b["batch"].as_u64());
        self.nodes.iter().all(|u| matches!((batch(u, "getBlockByNumber", json!([block, false])), batch(u, "getLatestBlock", json!([false]))), (Some(a), Some(b)) if a < b))
    }
}
impl Other for Nimiq<'_> {
    fn about(&self) -> &'static Counterpart { self.net.about() }
    fn check(&self) -> Outcome<()> { right_network(self.nodes, self.net, self.ask).map_err(|u| u.to_string()) }
    fn address(&self) -> String { write_address(&address_of(self.key.verifying_key().as_bytes())) }
    fn prove(&self, request: &str) -> String { other::proof(&self.key, request) }
    fn is_address(&self, text: &str) -> bool { read_address(text).is_some() }
    fn can_lock(&self, amount: i64) -> Outcome<()> {
        let have = (self.ask)(self.nodes.first().ok_or(NO_TIME)?, "getAccountByAddress", json!([self.address()])).and_then(|a| a["balance"].as_u64()).ok_or(NO_TIME)?;
        if have < amount as u64 { return Err("There is not enough NIM at your address for this swap.".into()); }
        Ok(())
    }
    fn holds(&self, address: &str, amount: i64) -> Option<bool> { Some((self.ask)(self.nodes.first()?, "getAccountByAddress", json!([address]))?["balance"].as_u64()? >= amount as u64) }
    /// An address needs nothing to take coins: there is no fee
    fn can_take(&self) -> Outcome<()> { Ok(()) }
    fn lock(&self, to: &str, amount: i64, hash: &[u8; 32], end: i64, now: i64) -> Outcome<Made> {
        let t = create(&self.key, read_address(to).ok_or("The seller's Nimiq address is not valid. Pay nothing.")?, amount as u64, *hash, end as u64, self.height()?, self.net);
        // valid for 120 batches of 60 blocks, about a second each (policy.rs); twenty minutes more for a chain that is slow
        Ok(Made { id: write_address(&t.recipient), bytes: t.bytes(), until: now + 7_200_000 + 1_200_000 })
    }
    fn send(&self, bytes: &[u8]) { for u in self.nodes { (self.ask)(u, "sendRawTransaction", json!([hex::encode(bytes)])); } }
    fn find(&self, from: &str, hash: &str) -> Outcome<(Vec<(String, OtherLock)>, Option<String>)> {
        // the same buyer may have made other locks before: only those with the hash of this swap
        let fits = |t: &Value| t["recipientData"].as_str().and_then(|x| hex::decode(x).ok()).and_then(|x| Terms::read(&x)).map_or(false, |x| hex::encode(x.hash) == hash);
        let (mut found, mut why) = (Vec::new(), None);
        // two days back: a lock lasts two hours
        let since = u64::from(self.height()?).saturating_sub(172_800);
        for t in self.listed(from, since, false, |t| t["flags"] == 1 && t["toType"] == 2 && fits(t))? {
            let Some(h) = t["hash"].as_str() else { continue };
            match read_lock(self.nodes, self.net, h, self.ask) { Ok((a, l)) if l.hash == hash => found.push((write_address(&a), l)), Ok(_) => {} Err(u) => why = Some(u.to_string()) }
        }
        Ok((found, why))
    }
    fn place(&self, id: &str) -> Outcome<Place> {
        if self.holds(id)? > 0 { return Ok(Place::Open); }
        let at = read_address(id);
        let moves = self.listed(id, 0, true, |t| t["from"].as_str().and_then(read_address) == at && t["executionResult"] == true && t["blockNumber"].is_u64())?;
        let Some(out) = moves.first() else { return Ok(Place::Nowhere) };
        // a claim is variant 0 of the proofs; the two others need the sender's signature
        let claimed = out["proof"].as_str().map_or(false, |p| p.starts_with("00"));
        let is_final = self.is_final(out["blockNumber"].as_u64().unwrap_or(u64::MAX));
        Ok(if claimed { Place::Taken(is_final) } else { Place::Returned(is_final) })
    }
    fn shown(&self, id: &str, hash: &[u8; 32]) -> Option<Vec<u8>> {
        self.nodes.iter().find_map(|u| {
            let mut s = None;
            let _ = self.list(u, id, |t| { s = t["proof"].as_str().and_then(|x| hex::decode(x).ok()).and_then(|x| secret_in(&x, hash)); s.is_some() });
            s
        })
    }
    fn take(&self, id: &str, hash: &[u8; 32], secret: &[u8; 32]) -> Outcome<()> {
        let at = read_address(id).ok_or("The address of the lock is damaged.")?;
        self.out(id, |value, height| take(&self.key, at, value, *hash, *secret, height, self.net))
    }
    fn refund(&self, id: &str) -> Outcome<()> {
        let at = read_address(id).ok_or("The address of the lock is damaged.")?;
        self.out(id, |value, height| refund(&self.key, at, value, height, self.net))
    }
}

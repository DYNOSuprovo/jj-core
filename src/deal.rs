//! A swap of JJ against a coin of another chain, agreed between two people: the two texts they give each other, and the checks before each step that
//! cannot be taken back. Pure: no network, no clock, no keys of the other chain. PROTOCOL.md, "Agreeing on a swap".
//!
//! 1. The buyer of the JJ sends an `Ask`: amounts, coin, own addresses.
//! 2. The seller locks the JJ (`takas-kilit`) and answers with a `Deal`: the ask, the lock's id and hash, and where to receive the other coin.
//! 3. The buyer locks the other coin: only if `Deal::may_pay` finds nothing.
//! 4. The seller takes it and so shows the secret: only if `Deal::may_show` finds nothing.
//! 5. The buyer takes the JJ with the secret.
//!
//! Every refusal names its reason in a plain sentence. There is no way around one: a check that can be skipped protects nobody.
use crate::chain::{full, sha, sig_valid};
use crate::join::name_ok;
use crate::services::{base64_decode, base64_encode, is_address};
use crate::wallet::Account;
use serde_json::{json, Map, Value};

const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 60 * MINUTE;
/// How long the seller locks the JJ: this time, and at least this many blocks
pub const JJ_LOCK_MS: i64 = 24 * HOUR;
pub const JJ_LOCK_BLOCKS: i64 = 720;
/// How long the buyer locks the other coin
pub const OTHER_LOCK_MS: i64 = 2 * HOUR;
/// What has to be left for the buyer between the end of the other lock and the earliest end of the JJ lock. The secret can be shown in the last
/// moment of the other lock, and then the buyer's computer may be off for a night.
pub const GAP_MS: i64 = 20 * HOUR;
/// and how many blocks before the JJ lock can end: a time alone could pass without a block to take the coins in
pub const GAP_BLOCKS: i64 = 600;
/// What has to be left of the other lock when the seller shows the secret, besides the clock slack of that chain. A claim that comes too late shows
/// the secret and brings nothing.
pub const SHOW_MS: i64 = 30 * MINUTE;
/// How long after the end of a request (`until`) the buyer may still pay for it. A seller who locked in the last moment needs time to send the answer; after
/// this time a lock that was made before the end is too short anyway (`GAP_MS`).
pub const ANSWER_MS: i64 = JJ_LOCK_MS - GAP_MS - OTHER_LOCK_MS;
/// How long after that the buyer's file of an unanswered request is closed: more than any step takes that began while paying was still allowed
pub const CLOSE_MS: i64 = 10 * MINUTE;
/// The newest block may be this old. Older: the node is behind or cut off, and what it says about the lock may be over.
pub const TIP_AGE_MS: i64 = HOUR;
/// How far the time of a JJ block may be ahead of the clock (`futureLimit`, the default): the end time can come this much early
pub const JJ_SLACK_MS: i64 = 180_000;

/// A chain that a swap may use (PROTOCOL.md, "Locked swaps", has the reasons). JJ is where the secret is used last, so it has to take every secret
/// that the other chain takes.
#[derive(Debug, PartialEq, Eq)]
pub struct Counterpart {
    /// name in the texts
    pub coin: &'static str,
    /// the coins have no value: then a JJ lock need not be final, because nobody can lose anything
    pub test: bool,
    /// longest secret that its lock takes, in bytes
    pub longest_secret: usize,
    /// how far block times there may be from the true time
    pub slack_ms: i64,
    /// smallest units in one coin
    pub unit: i64,
    /// how many different nodes have to say the same; more than one for every coin of value
    pub nodes_needed: usize,
    /// the most that one transaction of a swap costs there, in smallest units; it stands in the terms
    pub fee: i64,
}
pub const COUNTERPARTS: &[Counterpart] = &[
    Counterpart { coin: "NIM", test: false, longest_secret: 64, slack_ms: 600_000, unit: 100_000, nodes_needed: 3, fee: 0 },
    Counterpart { coin: "XRP", test: false, longest_secret: 128, slack_ms: 60_000, unit: 1_000_000, nodes_needed: 3, fee: 5000 },
    Counterpart { coin: "XRP-test", test: true, longest_secret: 128, slack_ms: 60_000, unit: 1_000_000, nodes_needed: 1, fee: 5000 },
    Counterpart { coin: "NIM-test", test: true, longest_secret: 64, slack_ms: 600_000, unit: 100_000, nodes_needed: 1, fee: 0 },
];
pub fn counterpart(coin: &str) -> Option<&'static Counterpart> { COUNTERPARTS.iter().find(|c| c.coin == coin) }

/// Why a step is refused: a name for programs and a sentence for people
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct No(pub &'static str, pub String);
pub type Check = Result<(), No>;
fn no<T>(name: &'static str, text: impl Into<String>) -> Result<T, No> { Err(No(name, text.into())) }

/// What the buyer of the JJ wants. Signed with the JJ address that will take them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// the JJ network's name; "" on the network without one
    pub network: String,
    /// the buyer's JJ address: the recipient of the lock
    pub buyer: String,
    pub jj: i64,
    pub coin: String,
    pub other: i64,
    /// the buyer's address on the other chain: the sender of the lock there, and where the coins return to
    pub pays_from: String,
    /// until when the seller may lock the JJ
    pub until: i64,
    /// tells two equal asks apart
    pub nonce: String,
}
/// The seller's answer, after the JJ are locked. Signed with the JJ address that locked them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deal {
    pub ask: Ask,
    pub seller: String,
    /// the seller's address on the other chain
    pub receives_at: String,
    /// id of the JJ lock
    pub lock: String,
    pub hash: String,
}

fn hex64(s: &str) -> bool { s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) }
/// an address of another chain is checked by that chain's module; here only that it cannot break a text
fn plain(s: &str) -> bool { (1..=120).contains(&s.len()) && s.bytes().all(|c| (33..=126).contains(&c)) }
impl Ask {
    fn json(&self) -> Value { json!({ "network": self.network, "buyer": self.buyer, "jj": self.jj, "coin": self.coin, "other": self.other, "paysFrom": self.pays_from, "until": self.until, "nonce": self.nonce }) }
    fn read(v: &Value) -> Option<Ask> {
        let (s, n) = (|k: &str| v[k].as_str().map(String::from), |k: &str| full(v.get(k)));
        let a = Ask { network: s("network")?, buyer: s("buyer")?, jj: n("jj")?, coin: s("coin")?, other: n("other")?, pays_from: s("paysFrom")?, until: n("until")?, nonce: s("nonce")? };
        let good = (a.network.is_empty() || name_ok(&a.network)) && is_address(&a.buyer) && a.jj > 0 && a.other > 0 && counterpart(&a.coin).is_some() && plain(&a.pays_from) && a.until > 0 && hex64(&a.nonce);
        (good && a.json() == *v).then_some(a)
    }
    pub fn id(&self) -> String { sha(&self.json().to_string()) }
    pub fn text(&self, buyer: &Account) -> String { write("jj-takas-istek", &self.json(), buyer) }
    /// None: not such a text, damaged, or not signed by the buyer it names
    pub fn from_text(text: &str) -> Option<Ask> { let (v, sig) = open("jj-takas-istek", text)?; let a = Ask::read(&v)?; signed("jj-takas-istek", &v, &a.buyer, &sig).then_some(a) }
    /// Before the seller locks JJ for this ask
    pub fn may_lock(&self, network: &str, seller: &str, now: i64) -> Check {
        if self.network != network { return no("network", format!("This request is for the JJ network \"{}\", and your node runs \"{}\".", self.network, network)); }
        if self.buyer == seller { return no("self", "This request comes from your own address."); }
        if now > self.until { return no("late", "This request is over. Ask the other person for a new one."); }
        Ok(())
    }
}
impl Deal {
    fn json(&self) -> Value { json!({ "ask": self.ask.json(), "seller": self.seller, "receivesAt": self.receives_at, "lock": self.lock, "hash": self.hash }) }
    fn read(v: &Value) -> Option<Deal> {
        let s = |k: &str| v[k].as_str().map(String::from);
        let d = Deal { ask: Ask::read(&v["ask"])?, seller: s("seller")?, receives_at: s("receivesAt")?, lock: s("lock")?, hash: s("hash")? };
        (is_address(&d.seller) && plain(&d.receives_at) && hex64(&d.lock) && hex64(&d.hash) && d.json() == *v).then_some(d)
    }
    pub fn text(&self, seller: &Account) -> String { write("jj-takas-soz", &self.json(), seller) }
    pub fn from_text(text: &str) -> Option<Deal> { let (v, sig) = open("jj-takas-soz", text)?; let d = Deal::read(&v)?; signed("jj-takas-soz", &v, &d.seller, &sig).then_some(d) }

    /// Before the buyer locks the other coin. `mine`: the ask this wallet made and kept; `jj`: the lock as the buyer's own node shows it.
    pub fn may_pay(&self, mine: &Ask, jj: &JjView, now: i64) -> Check {
        if self.ask != *mine { return no("ask", "The answer does not belong to your request: something in it was changed."); }
        let c = counterpart(&self.ask.coin).ok_or_else(|| No("coin", format!("{} is not on the list of chains that a swap may use.", self.ask.coin)))?;
        if c.longest_secret > crate::swap::SECRET_MAX { return no("coin", format!("{} allows secrets that JJ would refuse.", c.coin)); }
        if jj.network != mine.network { return no("network", "Your node runs another JJ network than your request names."); }
        if now - jj.tip_time > TIP_AGE_MS { return no("node", "Your node has not seen a new block for more than an hour. Wait until it has caught up."); }
        let Some(l) = &jj.lock else { return no("lock", "The seller's JJ are not locked on the chain. Pay nothing.") };
        if l.from != self.seller || l.to != mine.buyer { return no("lock-people", "The locked JJ are not from this seller, or not for you. Pay nothing."); }
        if l.amount != mine.jj { return no("lock-amount", "Not the agreed amount of JJ is locked. Pay nothing."); }
        if l.hash != self.hash { return no("lock-hash", "The lock on the JJ has another hash than the answer says. Pay nothing."); }
        if !jj.lock_final && !c.test { return no("not-final", "The lock on the JJ is not final yet: it could still disappear. Wait."); }
        if l.returns.is_some() || l.height - jj.tip < GAP_BLOCKS { return no("blocks", "The lock on the JJ ends after too few blocks. Pay nothing, and ask for a new one."); }
        if l.time - JJ_SLACK_MS - (now + OTHER_LOCK_MS + c.slack_ms) < GAP_MS { return no("time", "The lock on the JJ ends too soon after yours would. Pay nothing, and ask for a new one."); }
        if now > mine.until + ANSWER_MS { return no("late", "This answer comes too late: your request is over. Pay nothing, and make a new one."); }
        Ok(())
    }
    /// Before the seller takes the other coin: from then on everybody knows the secret. `other`: the lock there, read by that chain's module.
    pub fn may_show(&self, other: &OtherLock, now: i64) -> Check {
        let c = counterpart(&self.ask.coin).ok_or_else(|| No("coin", format!("{} is not on the list of chains that a swap may use.", self.ask.coin)))?;
        if other.coin != c.coin { return no("coin", format!("The lock is on another chain than agreed: {}.", other.coin)); }
        if !other.plain_sha256 { return no("kind", "The other lock does not open completely with the secret alone (another kind of hash, or several rounds). Do not take it: that would show the secret."); }
        if other.hash != self.hash { return no("hash", "The other lock has another hash: your secret does not open it."); }
        if other.to != self.receives_at { return no("recipient", "The other lock is not for your address."); }
        if other.amount < self.ask.other { return no("amount", "Less than the agreed amount is locked for you. Do not take it: that would show the secret."); }
        if !other.is_final { return no("not-final", "The other lock is not final yet. Wait."); }
        if other.end - c.slack_ms - now < SHOW_MS { return no("late", "Too little time is left to take the coins safely. Let it run out; your JJ come back by themselves."); }
        Ok(())
    }
}
/// The JJ lock and the chain around it, as the own node shows them (`GET /swap/<id>`)
#[derive(Clone, Debug)]
pub struct JjView { pub network: String, pub tip: i64, pub tip_time: i64, pub lock: Option<crate::swap::Lock>, pub lock_final: bool }
impl JjView {
    /// `v`: the answer of /swap/<id>; `network`: from the node's rules
    pub fn read(v: &Value, network: &str) -> Option<JjView> {
        let l = &v["lock"];
        let s = |k: &str| l[k].as_str().map(String::from);
        let lock = if l.is_null() { None } else {
            Some(crate::swap::Lock { from: s("from")?, to: s("to")?, amount: full(l.get("amount"))?, hash: s("hash")?, height: full(l.get("height"))?, time: full(l.get("time"))?, returns: if l["returns"].is_null() { None } else { Some(full(l.get("returns"))?) } })
        };
        Some(JjView { network: network.into(), tip: full(v.get("height"))?, tip_time: full(v.get("time"))?, lock, lock_final: v["final"].as_bool()? })
    }
}
/// A lock on the other chain, as that chain's module read it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherLock {
    pub coin: String,
    pub to: String,
    pub amount: i64,
    pub hash: String,
    /// one SHA-256 of the secret opens all of it: no other kind of hash, no second round, no further condition
    pub plain_sha256: bool,
    /// from when on the sender can take it back, ms
    pub end: i64,
    pub is_final: bool,
}

// ---------------------------------------------------------------- the texts people copy: <kind>.<base64url of the JSON>.<signature>
fn message(kind: &str, v: &Value) -> String { format!("{}|{}", kind, sha(&v.to_string())) }
fn write(kind: &str, v: &Value, who: &Account) -> String {
    let body = base64_encode(v.to_string().as_bytes()).replace('+', "-").replace('/', "_").replace('=', "");
    format!("{}.{}.{}", kind, body, who.sign_(message(kind, v).as_bytes()))
}
/// Line breaks and spaces that a mail program put in are left out. Longer than 4000 characters: no such text.
fn open(kind: &str, text: &str) -> Option<(Value, String)> {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).take(4001).collect();
    let p: Vec<&str> = t.split('.').collect();
    if t.len() > 4000 || p.len() != 3 || p[0] != kind { return None; }
    let v: Value = serde_json::from_slice(&base64_decode(p[1])).ok()?;
    v.is_object().then(|| (v, p[2].to_string()))
}
fn signed(kind: &str, v: &Value, by: &str, sig: &str) -> bool { sig_valid(by, sig, message(kind, v).as_bytes()) }

// ---------------------------------------------------------------- what a wallet keeps about a swap
/// The file of one swap. It is written BEFORE the step it describes, so that a crash never loses a secret or forgets a lock.
/// `salt` is only in the seller's file. The secret itself is in no file: it is made from the wallet's 24 words and this number (`swap_run::secret`), so
/// whoever reads the disk without the keystore's password has nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Kept { pub ask: Ask, pub deal: Option<Deal>, pub salt: Option<String>, pub notes: Map<String, Value> }
impl Kept {
    pub fn json(&self) -> Value { json!({ "version": 1, "ask": self.ask.json(), "deal": self.deal.as_ref().map(|d| d.json()), "salt": self.salt, "notes": self.notes }) }
    pub fn read(v: &Value) -> Option<Kept> {
        if v["version"] != 1 { return None; }
        let deal = if v["deal"].is_null() { None } else { Some(Deal::read(&v["deal"])?) };
        let salt = match &v["salt"] { Value::Null => None, x => Some(x.as_str().filter(|s| hex64(s))?.to_string()) };
        Some(Kept { ask: Ask::read(&v["ask"])?, deal, salt, notes: v["notes"].as_object()?.clone() })
    }
}

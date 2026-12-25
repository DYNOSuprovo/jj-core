//! Compact prober records (tx kind `denemeler`, rules key `proberRecordHeight`; PROTOCOL.md "Prober records"): one signed tx per prober
//! and round with the results for all its nodes. Here: the exact form, the list that gives a prober's nodes their numbers, and the
//! prober's side (writing a record, and handing rounds over without losing or doubling one). What a record does to the state is in
//! `chain::apply_tx`.
use crate::chain::sha;
use crate::wallet::Account;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Arc;

pub const KIND: &str = "denemeler";
/// the work kinds in the order of their bits, highest first
pub const WORKS: [&str; 4] = ["mesaj", "site", "mail", "isim"];
/// what a record may hold beside two characters per numbered node: its other fields (about 400 bytes) and at least 16 new nodes
pub const ROOM: i64 = 2000;
/// characters of one new node: address and result byte
const NEW: usize = 90;

/// the most bytes a record may have as compact JSON, with `proberNodesMax` = `nodes_max`
pub fn size_limit(nodes_max: i64) -> i64 { 2 * nodes_max + ROOM }
pub fn is_record(t: &Value) -> bool { t.get("tur").and_then(|v| v.as_str()) == Some(KIND) }
/// what a record says about the list it numbers: the first 16 bytes of a SHA-256, in hex
pub fn list_digest<S: AsRef<str>>(nodes: impl Iterator<Item = S>) -> String {
    let mut text = String::from("JJ dugum listesi|");
    for n in nodes { text.push_str(n.as_ref()); }
    sha(&text)[..32].to_string()
}
/// the result of one kind in a node's byte: None not tested
pub fn result(byte: u8, work: usize) -> Option<bool> { match byte >> (6 - 2 * work) & 3 { 1 => Some(false), 2 => Some(true), _ => None } }
fn byte_ok(b: u8) -> bool { (0..4).all(|i| b >> (2 * i) & 3 != 3) }
fn hex_byte(s: &[u8]) -> Option<u8> {
    let d = |c: u8| match c { b'0'..=b'9' => Some(c - b'0'), b'a'..=b'f' => Some(c - b'a' + 10), _ => None };
    Some(d(s[0])? << 4 | d(s[1])?)
}
fn lower_hex(s: &str) -> bool { s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) }

/// The nodes of one prober, by number. Only its own records add to it, so no other prober can move or use up its numbers.
/// It is part of the state: every block has its own, so the names are shared and the list is copied only when it changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProbeList {
    /// heights of the prober's first and last record, and how many it has written
    pub first: i64, pub last: i64, pub records: i64,
    /// the prober has scores only for nodes of this list. Before that it can have others: from single results below proberRecordHeight, or
    /// copied when it joined
    pub only: bool,
    pub nodes: Arc<Vec<Seen>>,
}
/// a node, with the height and the number (the first is 1) of the prober's last record that had a result for it
#[derive(Clone, Debug, PartialEq)]
pub struct Seen { pub node: Arc<str>, pub height: i64, pub record: i64 }
impl ProbeList {
    pub fn digest(&self) -> String { list_digest(self.nodes.iter().map(|x| &x.node)) }
    /// Has the prober given up what it last tested in its record number `record` at `height`? Both must have passed since: `idle` blocks, and
    /// `rounds` records of its own. The second one makes its silence, however long, count for nothing.
    fn given_up(&self, height: i64, record: i64, idle: i64, rounds: i64) -> bool { self.last - height >= idle && self.records - record >= rounds }
    /// Right after a record: takes the nodes out that the prober has given up and returns them; the others keep their order.
    pub fn give_up(&mut self, idle: i64, rounds: i64) -> Vec<Arc<str>> {
        let gone: Vec<Arc<str>> = self.nodes.iter().filter(|x| self.given_up(x.height, x.record, idle, rounds)).map(|x| x.node.clone()).collect();
        if !gone.is_empty() {
            let mut nodes = std::mem::take(&mut self.nodes);
            Arc::make_mut(&mut nodes).retain(|x| !self.given_up(x.height, x.record, idle, rounds));
            self.nodes = nodes;
        }
        gone
    }
    /// Right after a record: is it time for the scores of nodes that never came into the list? They count as tested in the first record. True once.
    pub fn give_up_the_rest(&mut self, idle: i64, rounds: i64) -> bool {
        let now = !self.only && self.given_up(self.first, 1, idle, rounds);
        self.only |= now;
        now
    }
}

/// the content of a record in the exact form
pub struct Record<'a> { pub from: &'a str, pub list: &'a str, pub seq: i64, pub network: Option<&'a str>, pub numbered: Vec<u8>, pub new: Vec<(&'a str, u8)> }
/// Reads a record; None: not the exact form. `named`: the network has a name, so the record must carry one. There is one way to write
/// a record: the fields in this order and no other, the number as an integer, hex in lower case, no trailing node without a result,
/// new nodes by ascending address and each with a result.
pub fn parse(t: &Map<String, Value>, named: bool, limit: i64) -> Option<Record<'_>> {
    const FIELDS: [&str; 8] = ["tur", "gon", "liste", "sonuc", "yeni", "sira", "ag", "imza"];
    if !t.keys().map(|k| k.as_str()).eq(FIELDS.into_iter().filter(|k| named || *k != "ag")) { return None; }
    let text = |k: &str| t.get(k).and_then(|v| v.as_str());
    let (from, list, numbers, new) = (text("gon")?, text("liste")?, text("sonuc")?, text("yeni")?);
    text("imza")?;
    let network = if named { Some(text("ag")?) } else { None };
    // the long fields first, so that an oversized record is not written out to measure it
    if (numbers.len() + new.len()) as i64 > limit || serde_json::to_string(t).ok()?.len() as i64 > limit { return None; }
    let seq = t.get("sira")?.as_i64().filter(|s| *s >= 0)?;
    if from.len() != 88 || !lower_hex(from) || list.len() != 32 || !lower_hex(list) || numbers.len() % 2 != 0 || new.len() % NEW != 0 || !new.is_ascii() { return None; }
    let numbered: Vec<u8> = numbers.as_bytes().chunks(2).map(|x| hex_byte(x).filter(|b| byte_ok(*b))).collect::<Option<_>>()?;
    if numbered.last() == Some(&0) { return None; }
    let new: Vec<(&str, u8)> = (0..new.len() / NEW).map(|i| {
        let (address, b) = new[i * NEW..(i + 1) * NEW].split_at(88);
        hex_byte(b.as_bytes()).filter(|b| *b != 0 && byte_ok(*b) && lower_hex(address)).map(|b| (address, b))
    }).collect::<Option<_>>()?;
    if (numbered.is_empty() && new.is_empty()) || new.windows(2).any(|w| w[0].0 >= w[1].0) { return None; }
    Some(Record { from, list, seq, network, numbered, new })
}

// ---------------------------------------------------------------- the prober's side
/// one result of a round
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome { pub address: String, pub work: &'static str, pub success: bool }
/// What a node says to the prober (`GET /probe-list/<address>`, `Chain::probe_view`), all of it for the next block
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// height of the next block
    pub height: i64,
    /// the next block takes records, not single results
    pub compact: bool,
    /// the prober's next sequence number in the chain, and how many txs of it wait in the node's queue
    pub mined: i64, pub waiting: i64,
    /// how many of its txs in the chain are records
    pub records: i64,
    pub nodes_max: i64,
    pub nodes: Vec<String>,
}
impl View {
    pub fn json(&self) -> Value { json!({ "height": self.height, "compact": self.compact, "mined": self.mined, "waiting": self.waiting, "records": self.records, "nodesMax": self.nodes_max, "nodes": self.nodes }) }
    pub fn from_json(v: &Value) -> Option<View> {
        Some(View { height: v["height"].as_i64()?, compact: v["compact"].as_bool()?, mined: v["mined"].as_i64()?, waiting: v["waiting"].as_i64()?, records: v["records"].as_i64()?, nodes_max: v["nodesMax"].as_i64()?,
            nodes: v["nodes"].as_array()?.iter().map(|x| x.as_str().map(String::from)).collect::<Option<_>>()? })
    }
}
/// A round as a record on the list of `view`. Returns the record (None: nothing fits) and the results that did not fit: new nodes beyond
/// the size limit, and those for which the list has no room (second list). Two results for one node and kind in a round (two addresses of
/// one node): the good one counts.
pub fn write(k: &Account, view: &View, round: &[Outcome], seq: i64, network: Option<&str>) -> (Option<Value>, Vec<Outcome>, Vec<Outcome>) {
    let mut results: BTreeMap<&str, [Option<bool>; 4]> = BTreeMap::new();
    for o in round { if let Some(w) = WORKS.iter().position(|w| *w == o.work) { let x = &mut results.entry(&o.address).or_default()[w]; *x = Some(x.unwrap_or(false) || o.success); } }
    let byte = |r: &[Option<bool>; 4]| r.iter().fold(0u8, |b, x| b << 2 | match x { None => 0, Some(false) => 1, Some(true) => 2 });
    let mut numbered: Vec<u8> = view.nodes.iter().map(|n| results.get(n.as_str()).map_or(0, byte)).collect();
    while numbered.last() == Some(&0) { numbered.pop(); }
    let known: HashSet<&str> = view.nodes.iter().map(|n| n.as_str()).collect();
    let mut new: Vec<(&str, u8)> = results.iter().filter(|(n, _)| !known.contains(**n)).map(|(n, r)| (*n, byte(r))).collect();
    let tx = |new: &[(&str, u8)]| {
        let mut f = vec![("tur", json!(KIND)), ("gon", json!(k.address)), ("liste", json!(list_digest(view.nodes.iter()))), ("sonuc", json!(hex::encode(&numbered))),
            ("yeni", json!(new.iter().map(|(n, b)| format!("{}{:02x}", n, b)).collect::<String>())), ("sira", json!(seq))];
        if let Some(a) = network { f.push(("ag", json!(a))); }
        k.signed(f)
    };
    let of = |l: &[(&str, u8)]| { let names: HashSet<&str> = l.iter().map(|x| x.0).collect(); round.iter().filter(|o| names.contains(o.address.as_str())).cloned().collect::<Vec<_>>() };
    let full = new.split_off(new.len().min((view.nodes_max - view.nodes.len() as i64).max(0) as usize));
    let later = new.split_off(new.len().min(((size_limit(view.nodes_max) - tx(&[]).to_string().len() as i64).max(0) / NEW as i64) as usize));
    ((!numbered.is_empty() || !new.is_empty()).then(|| tx(&new)), of(&later), of(&full))
}

/// what became of a tx that was sent
pub enum Answer { Taken, Refused(String), Unknown }
/// A result, and where its txs would stand. A sequence number alone does not say whether the result is in a chain: at `proberRecordHeight` a round that needed
/// a number for each result needs one for all of them, so on two branches the same number can belong to different rounds. What is kept here means the same on
/// every branch, because the results always go out in the same order:
/// `single`: its number as a single result. All single results come before the first record, so it is in a chain whose records begin above it.
/// `records`: (the number at which the prober's records begin, how many records come before its own). Where they begin says which results went in as single
/// ones, and so which record is whose. One entry for every such branch it was sent on.
/// `mined`: the height of the node's next block when the result was first seen in its chain. A reorg can still take it back.
struct Item { round: u64, result: Outcome, single: Option<i64>, records: Vec<(i64, i64)>, mined: Option<i64> }
/// The results that are not in the chain yet, oldest first. With `proberRecordHeight` in the rules the prober hands everything over
/// through it: single results below the height, then one record per block. What a node no longer has (the height came before its single
/// results were mined, a restart, a reorg, a list that changed) goes out again. A result in the chain is forgotten when no reorg can reach it any more.
/// Not covered: something else that uses the prober's key (a second program, or a payment while the crossing of the height can still be taken back), and a
/// round given up between two branches. Those move the numbers, and a round can be missing or stand twice.
#[derive(Default)]
pub struct Outbox {
    items: VecDeque<Item>, next_round: u64, high: i64, behind: u32,
    /// the greatest height at which a result was first seen in the chain
    seen: i64,
    /// `stateDepth` of the rules: a node follows no fork that is deeper
    pub depth: Option<i64>,
}
/// rounds that wait at most; with more the oldest is given up (the chain stands still, or the prober is not in the rules)
pub const WAITING: u64 = 100;
/// looks at a node whose tip is below one seen before, until it is believed (blocks were left for others, or no better node is there)
const BEHIND: u32 = 60;
impl Outbox {
    /// nothing waits for the chain
    pub fn is_empty(&self) -> bool { self.items.iter().all(|i| i.mined.is_some()) }
    /// false: an old round had to be given up
    pub fn push(&mut self, round: Vec<Outcome>) -> bool {
        let number = self.next_round;
        self.next_round += 1;
        self.items.extend(round.into_iter().map(|result| Item { round: number, result, single: None, records: Vec::new(), mined: None }));
        let given_up = self.items.iter().any(|i| i.mined.is_none() && i.round + WAITING <= number);
        self.items.retain(|i| i.round + WAITING > number);
        !given_up
    }
    /// One step: compares with what the node has, and sends what can go now. Returns what the operator should know.
    pub fn step(&mut self, k: &Account, view: &View, network: Option<&str>, mut send: impl FnMut(&Value) -> Answer) -> Vec<String> {
        let mut notes = Vec::new();
        // a node that is behind knows neither the txs of the last blocks nor, at the height, the form: a round would be lost or written twice
        if view.height < self.high && self.behind < BEHIND { self.behind += 1; return notes; }
        // However long it lasts: a chain that ends below a block with a result of ours is no reason to send that result again. A branch that really is lower
        // for now grows past it
        if view.height < self.seen { return notes; }
        (self.high, self.behind) = (view.height, 0);
        let begin = view.mined - view.records;
        // Nothing is left that was ever a single result: the height was passed too long ago for a reorg, and only the count of the records matters
        let passed = self.items.iter().all(|i| i.single.is_none());
        for i in &mut self.items {
            let there = i.single.map_or(false, |s| s < begin) || i.records.iter().any(|(b, n)| (passed || *b == begin) && *n < view.records);
            if there && i.mined.is_none() { self.seen = self.seen.max(view.height); }
            i.mined = there.then(|| i.mined.unwrap_or(view.height));
        }
        let depth = self.depth.unwrap_or(300);
        self.items.retain(|i| i.mined.map_or(true, |h| view.height <= h + depth));
        let refused = |why: &str| (why == "unauthorized" || why == "format").then(|| format!("a round was refused: {}", why));
        let mut seq = view.mined + view.waiting;
        if view.compact {
            // a block takes one record of a prober: the next one waits until this one is in the chain
            let Some(round) = self.items.iter().find(|i| i.mined.is_none()).map(|i| i.round).filter(|_| view.waiting == 0) else { return notes };
            let results: Vec<Outcome> = self.items.iter().filter(|i| i.round == round && i.mined.is_none()).map(|i| i.result.clone()).collect();
            let (tx, later, full) = write(k, view, &results, seq, network);
            let names = |l: &[Outcome]| l.iter().map(|o| o.address.clone()).collect::<HashSet<_>>();
            let (later, full) = (names(&later), names(&full));
            if !full.is_empty() {
                notes.push(format!("the list is full ({} nodes): the results of {} nodes are not written", view.nodes_max, full.len()));
                self.items.retain(|i| i.round != round || i.mined.is_some() || !full.contains(&i.result.address));
            }
            let Some(tx) = tx else { return notes };
            match send(&tx) {
                Answer::Refused(why) => if let Some(n) = refused(&why) { notes.push(n); self.items.retain(|i| i.round != round || i.mined.is_some()); },
                _ => for i in self.items.iter_mut().filter(|i| i.round == round && i.mined.is_none()) {
                    i.records.retain(|(b, _)| *b != begin);
                    if !later.contains(&i.result.address) { i.records.push((begin, view.records)); }
                },
            }
            return notes;
        }
        let (mut given_up, first) = (None, seq);
        for i in self.items.iter_mut().filter(|i| i.mined.is_none() && i.single.map_or(true, |s| s >= first)) {
            let mut f = vec![("tur", json!("deneme")), ("gon", json!(k.address)), ("dugum", json!(i.result.address)), ("is", json!(i.result.work)), ("basari", json!(i.result.success)), ("sira", json!(seq))];
            if let Some(a) = network { f.push(("ag", json!(a))); }
            match send(&k.signed(f)) {
                Answer::Taken => { i.single = Some(seq); seq += 1; }
                Answer::Unknown => { i.single = Some(seq); break; }
                Answer::Refused(why) => match refused(&why) { Some(n) => { notes.push(n); given_up = Some(i.round); break; } None => break },
            }
        }
        // the rest of a refused round: nothing of it was sent after the refusal
        if let Some(round) = given_up { self.items.retain(|i| i.round != round || i.mined.is_some() || i.single.map_or(false, |s| s < seq)); }
        notes
    }
}

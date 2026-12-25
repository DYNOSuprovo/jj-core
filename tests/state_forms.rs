// The states of the blocks share what they have in common (src/pmap.rs). Here: the map against a `BTreeMap`, and whole random histories in both forms side by side: the
// chain with shared states, and every block's state computed once more with the plain maps and the code from before (tests/plain_state). After every
// block EVERY state the chain still keeps is compared entry by entry, scores by their bits: a change that shows in another block's state cannot hide.
// Run: cargo test --release --test state_forms
mod plain_state;
use jj_core::chain::*;
use jj_core::finality as fin;
use jj_core::pmap::PMap;
use jj_core::probes::{self, Outcome, View};
use jj_core::wallet::{account_from_seed, Account};
use plain_state::Plain;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

struct Dice(u64);
impl Dice {
    fn below(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 11) as usize % n }
    /// one time in `n`
    fn one_in(&mut self, n: usize) -> bool { self.below(n) == 0 }
}

// ---------------------------------------------------------------- the map
fn same(m: &PMap<str, i64>, b: &BTreeMap<String, i64>) { assert!(m.len() == b.len() && m.iter().eq(b.iter().map(|(k, v)| (k.as_str(), v))), "{m:?}\n{b:?}"); }
#[test]
fn the_map_is_a_btreemap_whose_copies_never_change() {
    for (round, keys) in [(0, 3), (1, 20), (2, 200), (3, 5000)] {
        let (mut r, mut m, mut b) = (Dice(11 + round), PMap::<str, i64>::new(), BTreeMap::<String, i64>::new());
        let mut copies: Vec<(PMap<str, i64>, BTreeMap<String, i64>)> = vec![];
        for step in 0..20_000i64 {
            let k = format!("{:x}", r.below(keys) * 7919 % 10_007);
            // long stretches in which the map mostly grows, and others in which it mostly shrinks, down to nothing
            let shrink = step / 3000 % 2 == 1;
            match r.below(12) {
                0..=2 => assert_eq!(m.insert(k.as_str(), step), b.insert(k, step)),
                3..=5 if shrink => assert_eq!(m.remove(&k), b.remove(&k)),
                3 => assert_eq!(m.remove(&k), b.remove(&k)),
                4 | 5 => { *m.entry(k.as_str()).or_insert(5) += 1; *b.entry(k).or_insert(5) += 1; }
                6 => { let (x, y) = (m.get_mut(&k), b.get_mut(&k)); assert_eq!(x, y); if let (Some(x), Some(y)) = (x, y) { (*x, *y) = (-step, -step); } }
                7 => { assert_eq!((m.get(&k), m.contains_key(&k)), (b.get(&k), b.contains_key(&k))); assert!(m.from(&k).take(40).eq(b.range(k..).map(|(k, v)| (k.as_str(), v)).take(40))); }
                8 if step % 50 == 0 => { let n = r.below(9) as i64 + 2; m.retain(|_, v| v % n != 0); b.retain(|_, v| *v % n != 0); }
                9 if shrink && step % 900 == 0 => { m.retain(|_, _| false); b.clear(); }
                10 if step % 20 == 0 => { if copies.len() > 30 { copies.swap_remove(r.below(30)); } copies.push((m.clone(), b.clone())); }
                11 if !copies.is_empty() && r.one_in(200) => { let c = &copies[r.below(copies.len())]; (m, b) = (c.0.clone(), c.1.clone()); }          // on from an older copy, as a side branch
                _ => {}
            }
            if step % 97 == 0 { same(&m, &b); for (m, b) in &copies { same(m, b); } }
        }
        let again: PMap<str, i64> = b.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        assert!(again == m && (b.is_empty() || { let mut x = again.clone(); x.remove(b.keys().next().unwrap()); x != m }), "equal by content, whatever the order of the writes was");
    }
}
#[test]
fn neither_many_nor_chosen_keys_need_a_deep_stack() {
    std::thread::Builder::new().stack_size(96 * 1024).spawn(|| {
        let key = |i: u64| format!("{i:020}");
        for step in [1u64, 999_983] {                                           // ascending, and all over the place
            let mut m: PMap<str, u64> = PMap::new();
            for i in 0..300_000 { m.insert(key(i * step % 300_000), i); }
            let copy = m.clone();
            for i in 0..299_990 { assert!(m.remove(&key(i)).is_some()); }
            assert_eq!((m.len(), m.iter().count(), copy.iter().count()), (10, 10, 300_000));
            drop(copy);
        }
    }).unwrap().join().unwrap();
}

// ---------------------------------------------------------------- the histories
/// the height of the chain's root here, far enough up for names to run out
const ROOT: i64 = 600_000;
const DEPTH: usize = 20;
fn acct(n: u8) -> &'static Account { static ALL: OnceLock<Vec<Account>> = OnceLock::new(); &ALL.get_or_init(|| (0..40).map(|n| account_from_seed([n; 32])).collect())[n as usize] }
fn id(b: &Value) -> &str { b["hash"].as_str().unwrap() }
#[derive(Clone, Copy, PartialEq)]
enum Finality { Off, V1, V2 }
fn rules(finality: Finality) -> Value {
    let h = |n: i64| ROOT + n;
    let p = |l: std::ops::Range<u8>| l.map(|n| acct(n).address.clone()).collect::<Vec<_>>();
    let mut r = json!({ "stateDepth": DEPTH, "probers": p(1..3), "blockLimitHeight": h(5), "transferHeight": h(10), "scoreHeight": h(20), "strictBlockHeight": h(30), "feeHeight": h(40),
        "proberSetHeight": h(60), "proberSchedule": [{ "height": h(90), "probers": p(1..4) }, { "height": h(170), "probers": p(2..5) }, { "height": h(230), "probers": p(1..5) }, { "height": h(330), "probers": p(1..4) }],
        "nameCommitHeight": h(80), "proberRecordHeight": h(110),
        "params": [{ "height": 0, "values": { "nameCommitMinAge": 1, "nameCommitMaxAge": 12, "nameGraceBlocks": 1441, "nameCommitsPerSender": 3, "proberNodeIdle": 15, "proberNodeIdleRounds": 4, "finalityEpochBlocks": DEPTH + 2,
            "finalityInactivityBlocks": 2 * DEPTH + 4, "finalitySpanEpochs": 2, "bondAmount": UNIT, "bondUnbondBlocks": 4 * DEPTH + 8, "bondGraceEpochs": 1, "bondGraceMax": 3 } }, { "height": h(200), "values": { "nameCommitMaxAge": 9, "bondSlashBps": 3000 } }] });
    match finality {
        Finality::Off => {}
        Finality::V1 => {
            // a network with a name has these three from its first block; the time of a block decides here how heavy the ones after it are
            for k in ["timedHeight", "strictBlockHeight", "feeHeight"] { r[k] = 1.into(); }
            (r["blockTime"], r["initialWork"], r["window"]) = (1000.into(), 16.into(), 10.into());
            r["network"] = "two-1".into(); r["networkSigHeight"] = h(50).into(); r["finalityMembers"] = json!(p(20..24));
        }
        Finality::V2 => { r["finalityV2Height"] = h(130).into(); r["finalityV2Start"] = json!({ "height": h(125), "hash": "0".repeat(64) }); r["bondHeight"] = h(140).into(); }
    }
    r
}
/// The state everything starts from: payers with money, 300 more addresses (so that the maps have more than one level), names that run out soon.
fn first_state() -> State {
    let mut d = State::empty();
    d.height = ROOT;
    for i in 0..300 { d.balance.insert(format!("302a300506032b6570032100{}", sha(&format!("address {i}"))), i); d.supply += i; }
    for n in 1..30 { d.balance.insert(acct(n).address.clone(), 3000 * UNIT); d.supply += 3000 * UNIT; }
    for i in 0..20 { d.names.insert(name(i), Name { owner: acct(10 + i as u8 % 6).address.clone(), expiry: ROOT + 8 * i as i64, reg: -1, prev_end: -1 }); }
    d
}
fn name(i: usize) -> String { format!("somename{i}") }
fn empty(config: &Config) -> Chain {
    let mut z = Chain::new_(config.clone());
    let root = z.root.clone();
    z.blocks.root_height = ROOT;
    z.states.insert(root, std::sync::Arc::new(first_state()));
    z
}

struct History {
    dice: Dice,
    /// the second opinion: the state of every block there ever was
    plain: HashMap<String, Plain>,
    blocks: HashMap<String, Value>,
    /// accepted blocks in the order of the chain file
    file: Vec<Value>,
    /// commitments that can be revealed: (sender, name, salt)
    promised: Vec<(u8, String, String)>,
    votes: HashMap<u8, Vec<fin::Link>>,
    /// share of the members that vote, in tenths; changes now and then
    awake: usize,
    stamps: usize,
    /// the chain holds a branch that is not in `file`
    gap: bool,
    seen: BTreeMap<String, usize>,
}
impl History {
    fn note(&mut self, what: &str) { *self.seen.entry(what.to_string()).or_default() += 1; }
    /// Some tx for the block after `d` (`d` has that block's height and the txs before this one). Most are valid.
    fn tx(&mut self, d: &Plain, c: &Config) -> Value {
        let r = &mut self.dice;
        let (who, other) = (acct(10 + r.below(14) as u8), acct(10 + r.below(14) as u8));          // 20..24 are nodes, too
        let seq = |a: &Account| d.seq.get(&a.address).copied().unwrap_or(0);
        let fee = MIN_FEE + r.below(900) as i64;
        let net = c.network.as_deref().filter(|_| !r.one_in(90));
        let sign = |k: &Account, mut f: Vec<(&str, Value)>| { if let Some(n) = net { f.push(("ag", json!(n))); } k.signed(f) };
        let node = |r: &mut Dice| acct(if r.one_in(3) { 20 + r.below(10) as u8 } else { 20 + r.below(4) as u8 }).address.clone();          // 20..24 mostly: they become members
        let good = |r: &mut Dice, n: &str| !r.one_in(if (20..24).any(|k| acct(k).address == n) { 12 } else { 2 });
        match r.below(20) {
            0..=3 => {
                let to = if r.one_in(3) { format!("302a300506032b6570032100{}", sha(&format!("new {}", r.below(1 << 30)))) } else { other.address.clone() };
                let amount = if r.one_in(25) { i64::pow(10, 12) } else { 1 + r.below(1_000_000) as i64 };
                sign(&who, vec![("tur", json!("para")), ("gon", json!(who.address)), ("al", json!(to)), ("miktar", json!(amount)), ("ucret", json!(fee)), ("sira", json!(seq(&who)))])
            }
            4..=9 if probe_records(c, d.height) => {
                let p = acct(1 + r.below(4) as u8);
                let nodes: Vec<String> = d.probe_lists.get(&p.address).map(|l| l.nodes.iter().map(|x| x.node.to_string()).collect()).unwrap_or_default();
                let mut round = vec![];
                // one prober looks at few nodes, so that the others leave its list
                for n in 20..if p.address == acct(2).address && d.height % 120 > 50 { 25 } else { 32 } { for work in probes::WORKS { if !r.one_in(4) { let a = acct(n).address.clone(); let success = good(r, &a); round.push(Outcome { address: a, work, success }); } } }
                let view = View { height: d.height, compact: true, mined: seq(&p), waiting: 0, records: 0, nodes_max: 20, nodes };
                probes::write(&p, &view, &round, seq(&p), net).0.unwrap()
            }
            4..=9 => {
                let (p, n) = (acct(1 + r.below(4) as u8), node(r));
                let ok = good(r, &n);
                sign(&p, vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(n)), ("is", json!(probes::WORKS[r.below(4)])), ("basari", json!(ok)), ("sira", json!(seq(&p)))])
            }
            10 if !fee_on_at(c, d.height) || (self.stamps > 0 && r.one_in(if net.is_some() { 6 } else { 60 })) => {
                let k = if r.one_in(2) { acct(20 + r.below(4) as u8) } else { who };
                let make = |n: u64| { let mut f = vec![("tur", json!("bag")), ("gon", json!(k.address)), ("odul", json!(other.address)), ("sira", json!(seq(&k))), ("damga", json!(n))]; if let Some(a) = net { f.push(("ag", json!(a))); } f };
                let mut n = 0;
                if fee_on_at(c, d.height) {
                    self.stamps -= 1;
                    let text = make(987_654_321_987).into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Map<_, _>>(); let text = Value::Object(text).to_string();
                    let (a, b) = text.split_once("987654321987").unwrap();
                    while !work_ok(&sha(&format!("{a}{n}{b}")), BIND_BITS as i64) { n += 1; }
                }
                k.signed(make(n))
            }
            10 | 11 => {
                let k = r.below(26);
                let owner = d.names.get(&name(k)).map(|x| x.owner.clone()).and_then(|o| (10..16).map(acct).find(|a| a.address == o));
                let from = owner.filter(|_| !r.one_in(5)).unwrap_or(who);
                if r.one_in(2) { sign(&from, vec![("tur", json!("devir")), ("gon", json!(from.address)), ("isim", json!(name(k))), ("al", json!(acct(10 + r.below(6) as u8).address)), ("ucret", json!(fee)), ("sira", json!(seq(&from)))]) }
                else { sign(&from, vec![("tur", json!("isim")), ("gon", json!(from.address)), ("isim", json!(name(k))), ("sira", json!(seq(&from)))]) }
            }
            12 | 13 => {
                let (k, n, salt) = (10 + r.below(6) as u8, name(r.below(26)), format!("{:032x}", r.below(1 << 40)));
                let a = acct(k);
                let t = sign(&a, vec![("tur", json!("isim-niyet")), ("gon", json!(a.address)), ("ozet", json!(name_commit_hash(&n, &salt, &a.address))), ("depozito", json!([0, UNIT / 10, UNIT / 2, 3 * UNIT][r.below(4)])), ("sira", json!(seq(&a))), ("ucret", json!(fee))]);
                self.promised.push((k, n, salt));
                if self.promised.len() > 30 { self.promised.remove(0); }
                t
            }
            14..=16 if !self.promised.is_empty() => {
                let open: Vec<&(u8, String, String)> = self.promised.iter().filter(|(k, n, s)| d.commits.get(&(acct(*k).address.clone(), name_commit_hash(n, s, &acct(*k).address))).map_or(false, |c| !c.used && c.height < d.height)).collect();
                let (k, n, s) = if open.is_empty() { self.promised[r.below(self.promised.len())].clone() } else { open[r.below(open.len())].clone() };
                let a = acct(k);
                sign(&a, vec![("tur", json!("isim")), ("gon", json!(a.address)), ("isim", json!(n)), ("sira", json!(seq(&a))), ("tuz", json!(s))])
            }
            _ => {
                let k = if r.one_in(4) { who } else { acct(20 + r.below(6) as u8) };
                let kind = if d.bonds.holds(&k.address) && r.one_in(4) { "uye-cik" } else { "uye-ol" };
                sign(&k, vec![("tur", json!(kind)), ("gon", json!(k.address)), ("sira", json!(seq(&k))), ("ucret", json!(fee))])
            }
        }
    }
    /// the finality records for a block after `parent`: votes of the members that are awake, seldom a proof against one of them
    fn records(&mut self, z: &Chain, parent: &str) -> Vec<Value> {
        let height = z.height_at(parent) + 1;
        let (Some(f), true) = (z.finality_v2(parent), z.config.v2_on(height)) else { return vec![] };
        let (rules, tip) = (fin::Rules::at(&z.config, height), fin::Checkpoint::new(height - 1, parent));
        let (mut votes, mut evidence) = (vec![], vec![]);
        for k in 20..26u8 {
            let a = acct(k);
            if self.dice.below(10) >= self.awake { continue; }
            let own = self.votes.entry(k).or_default();
            if let Some(link) = fin::honest_vote(&z.root, own, &tip, &f.branch.highest_justified()) {
                own.push(link.clone());
                votes.push(fin::Vote { voter: a.address.clone(), sig: a.sign_(link.text().as_bytes()), link });
            }
        }
        if self.dice.one_in(50) {
            let a = acct(20 + self.dice.below(6) as u8);
            let v = |t: &str| { let l = fin::Link::new(&z.root, fin::Checkpoint::new(5, &sha("far")), fin::Checkpoint::new(7, &sha(t))); fin::Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l } };
            evidence.push(fin::Evidence { first: v("one"), second: v("two") });
        }
        let d = &z.states[parent];
        votes.sort();
        let (v, e) = f.select(z, &votes, &evidence, &rules, &fin::candidates(d, &z.config), &|a| d.bonds.holds(a));
        for _ in &e { self.note("evidence"); }
        v.iter().map(fin::vote_record).chain(e.iter().map(fin::evidence_record)).collect()
    }
    /// A block after `parent`; `weight`: its difficulty, and where blocks have times, how soon it comes (the work then rises). With `broken` something in it is wrong that only its parent's state shows.
    fn block(&mut self, z: &Chain, parent: &str, weight: i64, broken: bool) -> Value {
        let before = self.plain[parent].clone();
        let mut d = before.clone();
        d.height += 1;
        plain_state::begin_block(&mut d, &z.config);
        let (mut txs, mut fees) = (vec![], 0);
        for _ in 0..self.dice.below(7) {
            let t = self.tx(&d, &z.config);
            match plain_state::apply_tx(&mut d, &t, &z.config) {
                None => { fees += tx_fee(&t); txs.push(t); }
                Some(why) => { self.note(&format!("refused {why}")); if broken { txs.push(t); } }
            }
        }
        let miner = acct(10 + self.dice.below(3) as u8).address.clone();
        let mut pay: Map<String, Value> = plain_state::payouts_sorted(&before, &z.config, d.height, &miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
        if broken && self.dice.one_in(2) { let x = pay.values_mut().next().unwrap(); *x = json!(x.as_i64().unwrap() + 1); }
        let mut b = json!({ "yukseklik": d.height, "onceki": parent, "kazan": miner, "zorluk": weight, "txler": txs, "odeme": pay, "nonce": 0 });
        let l = self.records(z, parent);
        if !l.is_empty() { b[fin::RECORDS_FIELD] = Value::Array(l); }
        let work = z.timed(d.height).then(|| z.next_work(parent) as i64);
        if let Some(i) = work {
            b["zaman"] = json!(z.next_time(parent, 0) + 1500 - 150 * weight + self.dice.below(50) as i64);
            b["is"] = json!(i);
        }
        find_work(&mut b, work, weight, 0, u64::MAX).unwrap();
        b
    }
    /// Gives the block to the chain and to the second opinion, and compares.
    fn add(&mut self, z: &mut Chain, b: &Value) -> Result<(), &'static str> {
        // the start checkpoint is the first block at its height (a real network knows it beforehand)
        if let Some(s) = z.config.finality_v2_start.as_mut().filter(|s| s.1.starts_with("00000000") && b["yukseklik"] == s.0) { s.1 = id(b).into(); }
        let told = z.add_block(b, i64::MAX);
        let parent = b["onceki"].as_str().unwrap();
        match (told, self.plain[parent].after(z, b)) {
            (Ok(()), p) => {
                let p = p.unwrap_or_else(|e| panic!("only the chain takes block {}: {e}", b["yukseklik"]));
                for t in b["txler"].as_array().unwrap() { self.note(t["tur"].as_str().unwrap()); }
                let old = &self.plain[parent];
                if p.bonds.0.len() < old.bonds.0.len() { *self.seen.entry("bond returned".into()).or_default() += 1; }
                if p.prober_score.iter().any(|(w, m)| old.prober_score.get(w).map_or(0, |m| m.values().map(|c| c.len()).sum::<usize>()) > m.values().map(|c| c.len()).sum()) { *self.seen.entry("scores deleted".into()).or_default() += 1; }
                if p.names.iter().any(|(n, k)| old.names.get(n).map_or(false, |o| k.reg > o.reg)) { *self.seen.entry("name taken over".into()).or_default() += 1; }
                if p.finality.as_ref().map_or(false, |f| f.branch.finals().len() > 1) { *self.seen.entry("finals".into()).or_default() += 1; }
                if p.finality.as_ref().map_or(false, |f| f.sets.bonded_from.is_some()) { *self.seen.entry("bonds required".into()).or_default() += 1; }
                self.plain.insert(id(b).into(), p);
                self.blocks.insert(id(b).into(), b.clone());
            }
            (Err("settled" | "ignored-branch" | "v2-start" | "unknown-parent"), _) => self.note("branch refused"),          // not for its state
            (Err(e), p) => { assert_eq!(Some(e), p.err()); self.note("block refused"); }
        }
        self.compare(z);
        told
    }
    fn compare(&self, z: &Chain) {
        // (the finality data is written out as text to compare it: of the other states only at times)
        let all = self.blocks.len() % 8 == 0;
        for (h, d) in &z.states { if let Some(what) = self.plain[h].differs(d, all || *h == z.tip) { panic!("tip {}: the state of block {} differs: {what}", z.height_at(&z.tip), z.height_at(h)); } }
    }
    /// The queue and the next block of the miner, which work on copies of the tip's state
    fn queue(&mut self, z: &mut Chain) {
        let start = |s: &Self, z: &Chain| { let mut d = s.plain[&z.tip].clone(); d.height += 1; plain_state::begin_block(&mut d, &z.config); d };
        z.probe_view("");                                                       // brings the queue to the tip
        let mut d = start(self, z);
        let mut later = HashSet::new();                                         // a prober's records of several blocks: one can go into the next block, the others wait
        for t in &z.pending { if let Some(r) = plain_state::apply_tx(&mut d, t, &z.config) { assert!(r == "probe-twice" || later.contains(&t["gon"]), "{r}"); later.insert(&t["gon"]); } }
        for _ in 0..4 {
            let t = self.tx(&d, &z.config);
            assert_eq!(z.add_tx(&t), plain_state::apply_tx(&mut d, &t, &z.config));
        }
        let (miner, limit) = (acct(10).address.clone(), 1 + self.dice.below(12));
        let (b, _) = z.candidate(&miner, limit, 0);
        let (mut d, mut picked, mut fees) = (start(self, z), vec![], 0);
        for t in fee_order(&z.pending) { if picked.len() < limit && plain_state::apply_tx(&mut d, t, &z.config).is_none() { fees += tx_fee(t); picked.push(t.clone()); } }
        assert_eq!(b["txler"], Value::Array(picked));
        let pay: Map<String, Value> = plain_state::payouts_sorted(&self.plain[&z.tip], &z.config, d.height, &miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
        assert_eq!(b["odeme"].to_string(), Value::Object(pay).to_string(), "the list in its written order");
        self.compare(z);
    }
    /// A branch that another chain has verified from the start joins as a whole, as a deep resync does it. `back`: how deep the fork is.
    fn attach(&mut self, z: &mut Chain, back: usize, n: usize) {
        let path: Vec<String> = z.path_(&z.tip).into_iter().skip(back).collect();
        if path.len() < 2 { return; }
        let mut y = empty(&z.config);
        for h in path.iter().rev() { y.add_block(&self.blocks[h], i64::MAX).unwrap(); }
        let mut side = vec![];
        for _ in 0..n { let b = self.block(&y, &y.tip, 4, false); if self.add(&mut y, &b).is_err() { break; } side.push(b); }
        if side.is_empty() { return; }
        let states = side.iter().filter_map(|b| y.states.get(id(b)).map(|d| (id(b).to_string(), d.clone()))).collect();
        z.config.finality_v2_start = y.config.finality_v2_start.clone();          // the side may have brought the first block at its height
        drop(y);
        let before = z.tip.clone();
        match z.attach(Branch { blocks: side.clone(), states }) {
            Ok(()) if back < DEPTH => { if z.tip != before { self.note("branch attached"); } self.file.extend(side); }
            Ok(()) if z.tip != before => {
                // the file a deep resync leaves has this branch only, and a start reads it
                self.note("deep branch attached");
                self.file = z.path_(&z.tip).iter().rev().map(|h| self.blocks[h].clone()).collect();
                self.gap = false;
                self.restart(z, true);
            }
            // not chosen, and it forks off below the states a start keeps
            Ok(()) => self.gap = true,
            Err(e) => assert!(["settled", "ignored-branch"].contains(&e), "{e}"),
        }
        self.compare(z);
    }
    /// The blocks as they come back from the chain file
    fn restart(&mut self, z: &mut Chain, same_tip: bool) {
        let file = std::env::temp_dir().join(format!("jj-forms-{}-{:?}.jsonl", std::process::id(), std::thread::current().id()));
        std::fs::write(&file, self.file.iter().map(|b| format!("{b}\n")).collect::<String>()).unwrap();
        let mut new = empty(&z.config);
        for l in std::fs::read_to_string(&file).unwrap().lines() { let _ = new.add_block(&serde_json::from_str(l).unwrap(), i64::MAX); }
        std::fs::remove_file(&file).unwrap();
        self.compare(&new);
        assert!(new.states.len() > 1);
        self.note("restart");
        if !same_tip || self.gap { return; }
        assert_eq!((&new.tip, new.work_at(&new.tip)), (&z.tip, z.work_at(&z.tip)));
        new.pending = std::mem::take(&mut z.pending);
        *z = new;
    }
}
/// One history up to `blocks` blocks above the root. Returns what happened in it.
fn history(finality: Finality, seed: u64, blocks: i64) -> BTreeMap<String, usize> {
    let config = Config::from_rules(&rules(finality), 1);
    config.check_params().unwrap();
    let mut z = empty(&config);
    let root = z.root.clone();
    let mut h = History { dice: Dice(seed), plain: HashMap::from([(root, Plain::of(&first_state()))]), blocks: HashMap::new(), file: vec![], promised: vec![], votes: HashMap::new(), awake: 10, stamps: if finality == Finality::V1 { 4 } else { 1 }, gap: false, seen: BTreeMap::new() };
    let mut rival: Option<String> = None;                                      // the tip of a branch that grows until it wins, is left behind or, kept out by a final block, is far ahead
    let mut tries = 0;
    while z.height_at(&z.tip) < ROOT + blocks {
        tries += 1;
        assert!(tries < 6 * blocks, "the chain stands still at {}", z.height_at(&z.tip));
        let height = z.height_at(&z.tip);
        if h.dice.one_in(60) { h.awake = [10, 10, 9, 5][h.dice.below(4)]; }
        if rival.as_ref().map_or(true, |x| !z.states.contains_key(x) || (height - z.height_at(x)).abs() > DEPTH as i64) { rival = None; }
        if rival.is_none() && h.dice.one_in(14) { let back = 1 + h.dice.below(DEPTH); rival = z.path_(&z.tip).get(back).filter(|x| z.states.contains_key(*x)).cloned(); }
        let racing = rival.is_some() && !h.dice.one_in(4);
        let parent = if racing { rival.clone().unwrap() } else if h.dice.one_in(12) { let mut l: Vec<&String> = z.states.keys().collect(); l.sort(); l[h.dice.below(l.len())].clone() } else { z.tip.clone() };
        let broken = h.dice.one_in(15);
        let weight = if racing { 4 } else { 1 + h.dice.below(2) as i64 };
        let b = h.block(&z, &parent, weight, broken);
        if z.blocks.contains_key(id(&b)) { continue; }
        let before = z.tip.clone();
        if h.add(&mut z, &b).is_ok() {
            h.file.push(b.clone());
            if racing { rival = (z.tip != id(&b)).then(|| id(&b).to_string()); }
            let left = z.path_(&before).iter().take(DEPTH + 1).filter(|x| !z.is_ancestor(x, &z.tip)).count();
            if left > 0 { h.note("reorg"); }
            let most = h.seen.entry("deepest reorg".into()).or_default();
            *most = left.max(*most);
        }
        if h.dice.one_in(6) { h.queue(&mut z); }
        if finality == Finality::V1 && h.dice.one_in(25) {
            let at = z.path_(&z.tip).get(h.dice.below(DEPTH)).cloned().unwrap_or(z.tip.clone());
            let sigs: Vec<Value> = (20..23).map(acct).map(|a| json!({ "adres": a.address, "imza": a.sign_(format!("kilit|{at}").as_bytes()) })).collect();
            if z.finality(&at, &json!(sigs)) { h.note("v1 final"); }
            h.compare(&z);
        }
        if h.dice.one_in(90) { let (back, n) = (1 + h.dice.below(if finality == Finality::Off { 3 * DEPTH } else { DEPTH - 1 }), 5 + h.dice.below(30)); h.attach(&mut z, back, n); }
        if h.dice.one_in(90) { h.restart(&mut z, finality != Finality::V1); }
    }
    h.seen
}
fn fee_on_at(c: &Config, height: i64) -> bool { c.fee_height.map_or(false, |f| height >= f) }
fn histories(finality: Finality, seeds: std::ops::Range<u64>, blocks: i64, wanted: &[&str]) {
    let mut all: BTreeMap<String, usize> = BTreeMap::new();
    for s in seeds { for (k, n) in history(finality, 0x9E37_79B9 + s * 7_919, blocks) { let x = all.entry(k.clone()).or_default(); if k == "deepest reorg" { *x = n.max(*x); } else { *x += n; } } }
    println!("{all:?}");
    let common = ["para", "deneme", "denemeler", "bag", "isim", "devir", "isim-niyet", "reorg", "branch attached", "restart", "scores deleted", "name taken over", "block refused", "refused balance", "refused name-commit", "refused name-taken"];
    let missing: HashSet<&str> = common.iter().chain(wanted).copied().filter(|k| !all.contains_key(*k)).collect();
    assert!(missing.is_empty(), "never happened: {missing:?}");
    assert!(all["deepest reorg"] >= DEPTH / 2, "{}", all["deepest reorg"]);
}
#[test]
fn random_histories_have_the_same_states_in_both_forms() { histories(Finality::Off, 0..3, 420, &["deep branch attached"]); }
#[test]
fn also_with_finals_of_the_old_rule_on_a_named_network() { histories(Finality::V1, 0..2, 380, &["v1 final", "refused network"]); }
#[test]
fn also_with_finality_v2_and_bonds() { histories(Finality::V2, 0..2, 420, &["uye-ol", "uye-cik", "evidence", "bond returned", "finals", "bonds required"]); }

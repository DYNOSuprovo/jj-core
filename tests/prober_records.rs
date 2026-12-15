// Compact prober records (rules key `proberRecordHeight`, PROTOCOL.md "Prober records"): one signed tx per prober and round with the
// results for all its nodes. The records here are written by the helpers of this file from the text of PROTOCOL.md, not by the program.
// Run: cargo test --release --test prober_records
use jj_core::chain::{all_scores, apply_tx, find_work, payouts_sorted, sha, tx_fee, Chain, Config, State, MIN_FEE, UNIT};
use jj_core::wallet::{account_from_seed, transfer_tx_, Account};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const KINDS: [&str; 4] = ["mesaj", "site", "mail", "isim"];
/// the size limit of a record with the default `proberNodesMax` of 5000: 2 x 5000 + 2000 bytes
const LIMIT: usize = 12_000;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
/// many node addresses; no key is needed for them
fn node(n: usize) -> String { format!("302a300506032b6570032100{}", sha(&format!("node {}", n))) }
fn sorted_nodes(n: usize) -> Vec<String> { let mut l: Vec<String> = (0..n).map(node).collect(); l.sort(); l }
fn chain(rules: Value) -> Chain { let c = Config::from_rules(&rules, 1); c.check_params().expect("rules"); Chain::new_(c) }
fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let height = z.height_[parent] + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": txs, "odeme": Value::Object(payouts), "nonce": 0 });
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}
fn mine(z: &mut Chain, txs: Vec<Value>) -> Result<(), &'static str> {
    let b = block_on(z, &z.tip.clone(), &acct(99).address, txs);
    z.add_block(&b, i64::MAX)
}

// ---------------------------------------------------------------- the form, written a second time
/// the byte of a node: two bits per kind, `mesaj` highest; 0 not tested, 1 failed, 2 good
fn byte(r: [Option<bool>; 4]) -> u8 { r.iter().fold(0, |b, x| b << 2 | match x { None => 0, Some(false) => 1, Some(true) => 2 }) }
fn digest(list: &[String]) -> String { sha(&format!("JJ dugum listesi|{}", list.concat()))[..32].to_string() }
fn fields(a: &Account, list: &[String], numbered: &[u8], new: &[(String, u8)], seq: i64, net: Option<&str>) -> Vec<(&'static str, Value)> {
    let mut f = vec![("tur", json!("denemeler")), ("gon", json!(a.address)), ("liste", json!(digest(list))), ("sonuc", json!(hex::encode(numbered))),
        ("yeni", json!(new.iter().map(|(n, b)| format!("{}{:02x}", n, b)).collect::<String>())), ("sira", json!(seq))];
    if let Some(n) = net { f.push(("ag", json!(n))); }
    f
}
fn record(a: &Account, list: &[String], numbered: &[u8], new: &[(String, u8)], seq: i64) -> Value { a.signed(fields(a, list, numbered, new, seq, None)) }
fn probe(a: &Account, node: &str, work: &str, good: bool, seq: i64) -> Value {
    a.signed(vec![("tur", json!("deneme")), ("gon", json!(a.address)), ("dugum", json!(node)), ("is", json!(work)), ("basari", json!(good)), ("sira", json!(seq))])
}
/// the list of one prober, kept as PROTOCOL.md says
#[derive(Default, Clone)]
struct List(Vec<(String, i64)>);
impl List {
    fn names(&self) -> Vec<String> { self.0.iter().map(|x| x.0.clone()).collect() }
    /// at a height that is a multiple of `idle`, before the records of the block; the number of nodes that left
    fn sweep(&mut self, height: i64, idle: i64) -> usize { let n = self.0.len(); if height % idle == 0 { self.0.retain(|x| x.1 > height - idle); } n - self.0.len() }
    /// a round as a record: (bytes by number, new nodes). The list is then the one after it
    fn round(&mut self, results: &BTreeMap<String, [Option<bool>; 4]>, height: i64) -> (Vec<u8>, Vec<(String, u8)>) {
        let mut numbered: Vec<u8> = self.0.iter().map(|(n, _)| results.get(n).map_or(0, |r| byte(*r))).collect();
        while numbered.last() == Some(&0) { numbered.pop(); }
        for (i, b) in numbered.iter().enumerate() { if *b != 0 { self.0[i].1 = height; } }
        let known: BTreeSet<String> = self.names().into_iter().collect();
        let new: Vec<(String, u8)> = results.iter().filter(|(n, r)| !known.contains(*n) && byte(**r) != 0).map(|(n, r)| (n.clone(), byte(*r))).collect();
        self.0.extend(new.iter().map(|(n, _)| (n.clone(), height)));
        (numbered, new)
    }
}
fn rules(probers: &[&Account]) -> Value { json!({ "feeHeight": 1, "scoreHeight": 1, "proberSetHeight": 1, "proberRecordHeight": 10, "probers": probers.iter().map(|p| p.address.clone()).collect::<Vec<_>>() }) }
fn config(probers: &[&Account]) -> Config { let c = Config::from_rules(&rules(probers), 1); c.check_params().expect("rules"); c }
fn at(height: i64) -> State { let mut d = State::empty(); d.height = height; d }
/// every column with the bits of its score
fn bits(d: &State) -> Vec<(String, String, String, u64)> {
    d.prober_score.iter().flat_map(|(w, m)| m.iter().flat_map(move |(n, c)| c.iter().map(move |(q, p)| (w.clone(), n.clone(), q.clone(), p.to_bits())))).collect()
}
fn median_bits(z: &Chain) -> Vec<(String, String, u64)> { all_scores(z.state(), &z.config).into_iter().flat_map(|(w, m)| m.into_iter().map(move |(n, p)| (w.clone(), n, p.to_bits()))).collect() }

// ---------------------------------------------------------------- what a record does
#[test]
fn a_record_counts_like_the_single_records_and_gives_the_nodes_their_numbers() {
    let (p, c, nodes) = (acct(1), config(&[&acct(1)]), sorted_nodes(3));
    let mut d = at(10);
    let all = byte([Some(true), Some(false), None, Some(true)]);
    assert_eq!(all, 0b10_01_00_10);
    assert_eq!(apply_tx(&mut d, &record(&p, &[], &[], &[(nodes[0].clone(), all), (nodes[2].clone(), 0x80)], 0), &c), None);
    let column = |d: &State, w: &str, n: &str| d.prober_score.get(w).and_then(|m| m.get(n)).and_then(|x| x.get(&p.address)).copied();
    let (good, failed) = (0.5 * 0.9 + 0.1, 0.5 * 0.9);
    assert_eq!(KINDS.map(|k| column(&d, k, &nodes[0])), [Some(good), Some(failed), None, Some(good)]);
    assert_eq!(KINDS.map(|k| column(&d, k, &nodes[2])), [Some(good), None, None, None]);
    // the next block: by number, and one more node, which comes behind the others whatever its address
    d.height = 11;
    let list = vec![nodes[0].clone(), nodes[2].clone()];
    assert_eq!(apply_tx(&mut d, &record(&p, &list, &[0x00, 0x40], &[(nodes[1].clone(), 0x80)], 1), &c), None);
    assert_eq!(column(&d, "mesaj", &nodes[2]), Some(good * 0.9));
    assert_eq!(column(&d, "mesaj", &nodes[0]), Some(good), "not tested: not touched");
    d.height = 12;
    let list = vec![nodes[0].clone(), nodes[2].clone(), nodes[1].clone()];
    assert_eq!(apply_tx(&mut d, &record(&p, &list, &[0, 0, 0x40], &[], 2), &c), None);
    assert_eq!(column(&d, "mesaj", &nodes[1]), Some(good * 0.9));
    assert_eq!(d.seq[&p.address], 3);
}
#[test]
fn every_other_form_is_refused_and_changes_nothing() {
    let (p, other, n) = (acct(1), acct(2), sorted_nodes(4));
    let c = config(&[&p]);
    let mut before = at(10);
    assert_eq!(apply_tx(&mut before, &record(&p, &[], &[], &[(n[0].clone(), 0x80), (n[1].clone(), 0x80)], 0), &c), None);
    before.height = 11;
    let list = n[..2].to_vec();
    let good = || fields(&p, &list, &[0x80, 0x40], &[(n[2].clone(), 0x80), (n[3].clone(), 0x40)], 1, None);
    let with = |key: &str, v: Value| p.signed(good().into_iter().map(|(k, x)| if k == key { (k, v.clone()) } else { (k, x) }).collect());
    let one = |node: &str, b: &str| format!("{}{}", node, b);
    let refused = |what: &str, t: &Value, why: &str| {
        let mut d = before.clone();
        assert_eq!(apply_tx(&mut d, t, &c), Some(why), "{}", what);
        assert!(bits(&d) == bits(&before) && d.seq == before.seq, "{} changed the state", what);
        // the same list still holds: the good record goes in
        assert_eq!(apply_tx(&mut d, &p.signed(good()), &c), None, "{}", what);
    };
    // numbers: length, digits, values
    for s in ["8", "804", "8g40", "8040 ", " 8040", "0x80", "804A", "80c0", "8003", "8030", "800c", "8000", "00", "0000"] { refused(&format!("sonuc {:?}", s), &with("sonuc", json!(s)), "format"); }
    refused("sonuc longer than the list", &with("sonuc", json!("804040")), "probe-list");
    for v in [json!(null), json!(8040), json!(["80", "40"]), json!({})] { refused("sonuc of another type", &with("sonuc", v), "format"); }
    // new nodes: form, order, twice, known ones, without a result
    for (what, s) in [("cut", n[2][..87].to_string()), ("no result", n[2].clone()), ("zero", one(&n[2], "00")), ("three", one(&n[2], "c0")), ("capital result", one(&n[2], "A0")), ("capital address", one(&n[2].to_uppercase(), "80")),
        ("descending", one(&n[3], "80") + &one(&n[2], "80")), ("twice", one(&n[2], "80") + &one(&n[2], "80")), ("comma", one(&n[2], "80") + "," + &one(&n[3], "80")), ("not hex", one(&"z".repeat(88), "80")), ("two bytes per character", one(&"\u{e9}".repeat(44), "80"))] {
        refused(&format!("yeni: {}", what), &with("yeni", json!(s)), "format");
    }
    for v in [json!(null), json!([one(&n[2], "80")]), json!(1)] { refused("yeni of another type", &with("yeni", v), "format"); }
    refused("a known node by address", &with("yeni", json!(one(&n[1], "80"))), "probe-list");
    refused("no result at all", &p.signed(fields(&p, &list, &[], &[], 1, None)), "format");
    // the list
    for l in [vec![], n[..1].to_vec(), n[..3].to_vec(), vec![n[1].clone(), n[0].clone()]] { refused("another list", &with("liste", json!(digest(&l))), "probe-list"); }
    let d = digest(&list);
    assert_ne!(d, d.to_uppercase());
    for v in [json!(d[..31]), json!(format!("{}0", d)), json!(d.to_uppercase()), json!(null), json!("")] { refused("liste", &with("liste", v), "format"); }
    // the sequence number: exactly one spelling, exactly the next one
    for (v, why) in [(json!(1.0), "format"), (json!("1"), "format"), (json!(-1), "format"), (json!(null), "format"), (json!(u64::MAX), "format"), (json!(0), "seq"), (json!(2), "seq")] { refused(&format!("sira {}", v), &with("sira", v), why); }
    // the fields: all of them, no other, in this order
    let mut f = good(); f.push(("not", json!("x"))); refused("one field more", &p.signed(f), "format");
    for i in 1..6 { let mut f = good(); let k = f.remove(i).0; refused(&format!("without {}", k), &p.signed(f), "format"); }
    for i in 0..5 { let mut f = good(); f.swap(i, i + 1); refused(&format!("order {}", i), &p.signed(f), "format"); }
    let mut t = p.signed(good()); let sig = t.as_object_mut().unwrap().shift_remove("imza").unwrap();
    refused("unsigned", &t, "format");
    let mut first = json!({ "imza": sig }); for (k, v) in good() { first[k] = v; }
    refused("signature in front", &first, "format");
    refused("a network name on the unnamed network", &p.signed({ let mut f = good(); f.push(("ag", json!("x"))); f }), "format");
    // who signs
    refused("signed by another key", &other.signed(good()), "sig");
    let mut t = p.signed(good()); t["sonuc"] = json!("4080"); refused("changed after signing", &t, "sig");
    refused("an address that is no prober", &record(&other, &[], &[], &[(n[2].clone(), 0x80)], 0), "unauthorized");
    refused("another kind of the same form", &with("tur", json!("denemeleri")), "kind");
}
#[test]
fn on_a_named_network_a_record_always_names_it() {
    let p = acct(1);
    let mut r = rules(&[&p]);
    r["network"] = json!("a\u{11f}-1");          // networkSigHeight is not set: single records could leave the name out
    let c = Config::from_rules(&r, 1);
    let new = [(node(0), 0x80)];
    let with = |net: Option<&str>| p.signed(fields(&p, &[], &[], &new, 0, net));
    assert_eq!(apply_tx(&mut at(10), &with(Some("a\u{11f}-1")), &c), None);
    assert_eq!(apply_tx(&mut at(10), &with(None), &c), Some("format"));
    assert_eq!(apply_tx(&mut at(10), &with(Some("other")), &c), Some("network"));
    let mut f = fields(&p, &[], &[], &new, 0, Some("a\u{11f}-1")); let ag = f.pop().unwrap(); f.insert(1, ag);
    assert_eq!(apply_tx(&mut at(10), &p.signed(f), &c), Some("format"), "the place of the name is fixed too");
}

// ---------------------------------------------------------------- the height
#[test]
fn the_height_switches_from_one_form_to_the_other() {
    let p = acct(1);
    let (c, new, old) = (config(&[&p]), record(&p, &[], &[], &[(node(0), 0x80)], 0), probe(&p, &node(0), "mesaj", true, 0));
    for (h, n, o) in [(1, Some("kind"), None), (9, Some("kind"), None), (10, None, Some("kind")), (11, None, Some("kind"))] {
        assert_eq!(apply_tx(&mut at(h), &new, &c), n, "new form at {}", h);
        assert_eq!(apply_tx(&mut at(h), &old, &c), o, "old form at {}", h);
    }
    // without the key the new form never exists, and a height of 0 is no key
    for v in [json!(null), json!(0)] {
        let mut r = rules(&[&p]); r["proberRecordHeight"] = v;
        let c = Config::from_rules(&r, 1);
        assert_eq!((apply_tx(&mut at(1_000_000), &new, &c), apply_tx(&mut at(1_000_000), &old, &c)), (Some("kind"), None));
    }
}
#[test]
fn the_key_needs_the_columns_and_room_in_the_block() {
    let p = acct(1);
    let check = |change: &dyn Fn(&mut Value)| { let mut r = rules(&[&p]); change(&mut r); Config::from_rules(&r, 1).check_params() };
    assert_eq!(check(&|_| {}), Ok(()));
    assert!(check(&|r| r["proberSetHeight"] = json!(null)).unwrap_err().contains("proberSetHeight"));
    assert!(check(&|r| r["proberSetHeight"] = json!(11)).unwrap_err().contains("proberSetHeight"));
    assert_eq!(check(&|r| r["proberSetHeight"] = json!(10)), Ok(()));
    // the records of all probers together take at most a quarter of a block, at every height from the key on
    let many: Vec<String> = (1..=21).map(|i| acct(i).address).collect();
    assert_eq!(check(&|r| r["probers"] = json!(many)), Ok(()), "without a block limit there is nothing to fit into");
    assert!(check(&|r| { r["probers"] = json!(many); r["blockLimitHeight"] = json!(1); }).unwrap_err().contains("proberNodesMax"));
    assert_eq!(check(&|r| { r["probers"] = json!(many[..20]); r["blockLimitHeight"] = json!(1); }), Ok(()), "20 x 12,000 bytes");
    assert!(check(&|r| { r["probers"] = json!(many); r["blockLimitHeight"] = json!(900); }).is_err(), "a block limit that comes later");
    assert!(check(&|r| { r["blockLimitHeight"] = json!(1); r["proberSchedule"] = json!([{ "height": 500, "probers": many }]); }).is_err());
    assert_eq!(check(&|r| { r["blockLimitHeight"] = json!(1); r["proberSchedule"] = json!([{ "height": 2, "probers": many }, { "height": 9, "probers": many[..3] }]); }), Ok(()), "before the key it does not matter");
    assert!(check(&|r| { r["blockLimitHeight"] = json!(1); r["params"] = json!([{ "height": 700, "values": { "blockMaxBytes": 40000 } }]); }).is_err());
    assert_eq!(check(&|r| { r["blockLimitHeight"] = json!(1); r["params"] = json!([{ "height": 700, "values": { "blockMaxBytes": 40000, "proberNodesMax": 100 } }]); }), Ok(()));
}

// ---------------------------------------------------------------- limits
#[test]
fn one_record_per_prober_and_block() {
    let (p, q) = (acct(1), acct(2));
    let mut z = chain(json!({ "feeHeight": 1, "scoreHeight": 1, "proberSetHeight": 1, "proberRecordHeight": 1, "probers": [p.address, q.address] }));
    let list = vec![node(0)];
    let (one, two) = (record(&p, &[], &[], &[(node(0), 0x80)], 0), record(&p, &list, &[0x80], &[], 1));
    assert_eq!(mine(&mut z, vec![one.clone(), two.clone()]), Err("tx-probe-twice"));
    assert_eq!(mine(&mut z, vec![one, record(&q, &[], &[], &[(node(0), 0x40)], 0)]), Ok(()), "each prober has its own");
    assert_eq!(mine(&mut z, vec![two]), Ok(()), "and one in the next block");
}
#[test]
fn the_size_and_the_length_of_the_list_are_limited() {
    let (p, nodes) = (acct(1), sorted_nodes(5001));
    let c = config(&[&p]);
    let new = |r: std::ops::Range<usize>| nodes[r].iter().map(|n| (n.clone(), 0xaau8)).collect::<Vec<_>>();
    let size = |t: &Value| t.to_string().len();
    let empty = size(&record(&p, &[], &[], &new(0..0), 0));
    let fit = (LIMIT - empty) / 90;
    let (most, over) = (record(&p, &[], &[], &new(0..fit), 0), record(&p, &[], &[], &new(0..fit + 1), 0));
    assert!(size(&most) <= LIMIT && size(&over) > LIMIT);
    assert_eq!((apply_tx(&mut at(10), &over, &c), apply_tx(&mut at(10), &most, &c)), (Some("format"), None));
    // exactly at the limit, and one byte above: the length of the network's name makes the size
    for (longer, want) in [(0, None), (1, Some("format"))] {
        let mut r = rules(&[&p]);
        let name = "n".repeat(LIMIT - size(&record(&p, &[], &[], &new(0..100), 0)) - r#","ag":"""#.len() + longer);
        r["network"] = json!(name);
        let t = p.signed(fields(&p, &[], &[], &new(0..100), 0, Some(&name)));
        assert_eq!((size(&t), apply_tx(&mut at(10), &t, &Config::from_rules(&r, 1))), (LIMIT + longer, want));
    }
    // fill the list: 5000 nodes, then no more, while the known ones go on
    let (mut d, mut list, mut seq) = (at(10), Vec::new(), 0);
    while list.len() < 5000 {
        let r = list.len()..(list.len() + 10).min(5000);
        assert_eq!(apply_tx(&mut d, &record(&p, &list, &[], &new(r.clone()), seq), &c), None);
        list.extend(nodes[r].iter().cloned());
        (seq, d.height) = (seq + 1, d.height + 1);
    }
    assert_eq!(apply_tx(&mut d, &record(&p, &list, &[0xaa; 5000], &new(5000..5001), seq), &c), Some("probe-full"));
    let full = record(&p, &list, &[0xaa; 5000], &[], seq);
    assert!(size(&full) < LIMIT);
    assert_eq!(apply_tx(&mut d, &full, &c), None);
}
#[test]
fn a_node_that_its_prober_stops_testing_loses_its_number_and_keeps_its_score() {
    let (p, q, n) = (acct(1), acct(2), sorted_nodes(2));
    let mut z = chain(json!({ "feeHeight": 1, "scoreHeight": 1, "proberSetHeight": 1, "proberRecordHeight": 1, "probers": [p.address, q.address], "params": [{ "height": 0, "values": { "proberNodeIdle": 4 } }],
        "proberSchedule": [{ "height": 13, "probers": [q.address] }, { "height": 14, "probers": [p.address, q.address] }] }));
    let both = vec![(n[0].clone(), 0x80), (n[1].clone(), 0x80)];
    mine(&mut z, vec![]).unwrap();
    mine(&mut z, vec![record(&p, &[], &[], &both, 0), record(&q, &[], &[], &both, 0)]).unwrap();             // height 2
    mine(&mut z, vec![record(&p, &n, &[0, 0x80], &[], 1)]).unwrap();                                           // 3: p tests only the second
    mine(&mut z, vec![record(&p, &n, &[0, 0x80], &[], 2)]).unwrap();                                           // 4: a sweep, but nothing is that old yet
    for _ in 5..=7 { mine(&mut z, vec![]).unwrap(); }
    let names = |z: &Chain| bits(z.state()).into_iter().map(|x| (x.0, x.1, x.2)).collect::<Vec<_>>();
    let before = names(&z);
    // 8: everything last tested at 4 or before leaves
    assert_eq!(mine(&mut z, vec![record(&p, &n, &[0, 0x80], &[], 3)]), Err("tx-probe-list"), "signed for the list before the sweep");
    mine(&mut z, vec![record(&p, &[], &[], &both, 3)]).unwrap();
    assert_eq!(names(&z), before, "no column went or came");
    let score = |z: &Chain, who: &Account| f64::from_bits(bits(z.state()).iter().find(|x| x.1 == n[0] && x.2 == who.address).unwrap().3);
    assert_eq!((score(&z, &p), score(&z, &q)), ((0.5 * 0.9 + 0.1) * 0.9 + 0.1, 0.5 * 0.9 + 0.1), "the new number goes on with the old score");
    for _ in 9..=11 { mine(&mut z, vec![]).unwrap(); }
    mine(&mut z, vec![record(&p, &[], &[], &both[..1], 4)]).unwrap();                                          // 12: swept again
    // 13: p is out; 14: back, with an empty list
    mine(&mut z, vec![]).unwrap();
    assert_eq!(mine(&mut z, vec![record(&p, &n[..1], &[0x80], &[], 5)]), Err("tx-probe-list"));
    assert_eq!(mine(&mut z, vec![record(&p, &[], &[], &both[..1], 5)]), Ok(()));
}

// ---------------------------------------------------------------- the same scores, bit for bit
/// xorshift64, seeded: the same history on every run
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn chance(&mut self, percent: u64) -> bool { self.next() % 100 < percent }
    fn below(&mut self, n: usize) -> usize { (self.next() % n as u64) as usize }
}
#[test]
fn the_same_random_history_gives_the_same_bits_in_both_forms() {
    const BLOCKS: i64 = 160;
    const IDLE: i64 = 12;
    let (mut records, mut results, mut swept) = (0, 0, 0);
    for seed in 1..=4u64 {
        let mut r = Rng(0x5eed_0b17 + seed * 7919);
        let probers: Vec<Account> = (1..=5).map(acct).collect();
        let set = |l: &[usize]| l.iter().map(|i| probers[*i].address.clone()).collect::<Vec<_>>();
        let nodes: Vec<String> = (0..14).map(|i| node(seed as usize * 100 + i)).collect();
        // the set shrinks to an even number and to one, grows, and takes somebody back
        let schedule: Vec<(i64, Vec<usize>)> = vec![(0, vec![0, 1, 2]), (30, vec![0, 1]), (45, vec![0, 1, 3, 4]), (70, vec![1, 2, 3, 4, 0]), (100, vec![4]), (110, vec![4, 0, 2])];
        let base = json!({ "feeHeight": 1, "scoreHeight": 3, "proberSetHeight": 5, "probers": set(&schedule[0].1), "params": [{ "height": 0, "values": { "proberNodeIdle": IDLE } }],
            "proberSchedule": schedule[1..].iter().map(|(h, l)| json!({ "height": h, "probers": set(l) })).collect::<Vec<_>>() });
        let mut with_key = base.clone();
        with_key["proberRecordHeight"] = json!(20);
        // single records in the defined order; single records of each round in a random order; compact records
        let (mut single, mut mixed, mut compact) = (chain(base.clone()), chain(base), chain(with_key));
        let (mut lists, mut old_seq, mut new_seq) = (vec![List::default(); 5], [0i64; 5], [0i64; 5]);
        // a node is alive for a time; dead, every test of it fails
        let life: Vec<(i64, i64)> = nodes.iter().map(|_| (r.below(60) as i64, 60 + r.below(120) as i64)).collect();
        for h in 1..=BLOCKS {
            let allowed = &schedule.iter().rev().find(|(x, _)| *x <= h).unwrap().1;
            for (i, l) in lists.iter_mut().enumerate() { if h >= 20 { swept += l.sweep(h, IDLE); } if !allowed.contains(&i) { *l = List::default(); } }
            let (mut a, mut b, mut c) = (Vec::new(), Vec::new(), Vec::new());
            for &q in allowed {
                if !r.chance(if (120..140).contains(&h) { 5 } else { 70 }) { continue; }                          // a gap: hardly any round for 20 blocks
                let mut round: BTreeMap<String, [Option<bool>; 4]> = BTreeMap::new();
                for (i, n) in nodes.iter().enumerate() {
                    if (h / 25 + i as i64 + q as i64) % 5 == 0 { continue; }                                      // not among this prober's nodes now
                    let alive = (life[i].0..life[i].1).contains(&h);
                    let x: [Option<bool>; 4] = std::array::from_fn(|_| if r.chance(80) { Some(alive && r.chance(95)) } else { None });
                    if x != [None; 4] { round.insert(n.clone(), x); }
                }
                if round.is_empty() { continue; }
                // the defined order: the numbered nodes by number, then the new ones by address; per node mesaj, site, mail, isim
                let mut order: Vec<String> = lists[q].names().into_iter().filter(|n| round.contains_key(n)).collect();
                let known: BTreeSet<String> = order.iter().cloned().collect();
                order.extend(round.keys().filter(|n| !known.contains(*n)).cloned());
                let flat: Vec<(String, &str, bool)> = order.iter().flat_map(|n| round[n].iter().zip(KINDS).filter_map(move |(x, k)| x.map(|g| (n.clone(), k, g)))).collect();
                let p = &probers[q];
                let sign = |l: &[(String, &str, bool)]| l.iter().enumerate().map(|(i, (n, k, g))| probe(p, n, k, *g, old_seq[q] + i as i64)).collect::<Vec<_>>();
                let mut shuffled = flat.clone();
                for i in (1..shuffled.len()).rev() { shuffled.swap(i, r.below(i + 1)); }
                a.extend(sign(&flat));
                b.extend(sign(&shuffled));
                if h >= 20 {
                    let before = lists[q].names();
                    let (numbered, new) = lists[q].round(&round, h);
                    c.push(record(p, &before, &numbered, &new, new_seq[q]));
                    new_seq[q] += 1;
                    records += 1;
                } else { c.extend(sign(&flat)); new_seq[q] += flat.len() as i64; }
                old_seq[q] += flat.len() as i64;
                results += flat.len();
            }
            mine(&mut single, a).unwrap();
            mine(&mut mixed, b).unwrap();
            mine(&mut compact, c).unwrap_or_else(|e| panic!("seed {} height {}: {}", seed, h, e));
            for (what, other) in [("shuffled", &mixed), ("compact", &compact)] {
                assert_eq!(bits(single.state()), bits(other.state()), "{} columns, seed {} height {}", what, seed, h);
                assert_eq!(median_bits(&single), median_bits(other), "{} medians, seed {} height {}", what, seed, h);
                assert_eq!(single.blocks[&single.tip].value["odeme"], other.blocks[&other.tip].value["odeme"], "{} payouts, seed {} height {}", what, seed, h);
            }
            if h > 60 { assert!(median_bits(&single).len() > 20); }
        }
    }
    println!("{} records, {} results, {} numbers given back", records, results, swept);
    assert!(records > 900 && results > 20_000 && swept > 100, "{} records, {} results, {} numbers given back", records, results, swept);
}
/// Where the order of single records inside a block does matter: two results of one prober for the same node and kind. One record cannot
/// hold two, and a block cannot hold two records of one prober, so the question does not exist in the new form.
#[test]
fn only_two_results_for_one_column_in_one_block_depend_on_the_order() {
    let p = acct(1);
    let score = |a: bool, b: bool| {
        let mut z = chain(json!({ "feeHeight": 1, "scoreHeight": 1, "proberSetHeight": 1, "probers": [p.address] }));
        mine(&mut z, vec![probe(&p, &node(0), "mesaj", a, 0), probe(&p, &node(0), "mesaj", b, 1)]).unwrap();
        median_bits(&z)[0].2
    };
    assert_ne!(score(true, false), score(false, true));
}

// ---------------------------------------------------------------- the queue
/// a chain at height 10, so that the next block takes records; `acct(99)` mined it and can pay
fn running(p: &Account) -> Chain {
    let mut z = chain(rules(&[p]));
    for _ in 0..10 { mine(&mut z, vec![]).unwrap(); }
    z
}
#[test]
fn a_full_queue_takes_a_record_and_holds_one_per_prober() {
    let (p, rich) = (acct(1), acct(99));
    let mut z = running(&p);
    for i in 0..3 { assert_eq!(z.admit_tx(&transfer_tx_(&rich, &acct(3).address, UNIT, 9 * MIN_FEE, i, None), 3, 100), None); }
    let (one, two) = (record(&p, &[], &[], &[(node(0), 0x80)], 0), record(&p, &[node(0)], &[0x80], &[], 1));
    assert_eq!(z.admit_tx(&one, 3, 100), None, "it takes nobody's place and nobody keeps it out");
    assert_eq!(z.pending.len(), 4);
    assert_eq!(z.admit_tx(&two, 3, 100), Some("probe-twice"));
    assert_eq!(z.admit_tx(&record(&acct(2), &[], &[], &[(node(0), 0x80)], 0), 3, 100), Some("unauthorized"));
    // a better payer pushes out a payer, never the record
    assert_eq!(z.admit_tx(&transfer_tx_(&acct(3), &rich.address, 1, 99 * MIN_FEE, 0, None), 3, 100), None);
    while let Some(t) = z.remove_cheapest() { assert_eq!(t["tur"], "para"); }
    assert_eq!(z.pending, vec![one.clone()]);
    // it goes to the front of the block, and then the next one can come
    for i in 0..3 { assert_eq!(z.admit_tx(&transfer_tx_(&rich, &acct(3).address, UNIT, 9 * MIN_FEE, i, None), 9, 100), None); }
    assert_eq!(z.candidate(&rich.address, 2, 0).0["txler"][0], one);
    mine(&mut z, vec![one]).unwrap();
    assert_eq!(z.admit_tx(&two, 3, 100), None);
}
#[test]
fn at_the_height_waiting_single_records_leave_the_queue() {
    let p = acct(1);
    let mut z = chain(rules(&[&p]));
    for _ in 0..8 { mine(&mut z, vec![]).unwrap(); }
    for i in 0..100 { assert_eq!(z.admit_tx(&probe(&p, &node(i), "mesaj", true, i as i64), 5000, 100), None); }
    let new = record(&p, &[], &[], &[(node(0), 0x80)], 0);
    assert_eq!(z.admit_tx(&new, 5000, 100), Some("kind"), "the next block is 9");
    mine(&mut z, vec![]).unwrap();
    assert!(z.candidate(&p.address, 200, 0).0["txler"].as_array().unwrap().is_empty(), "none of them can enter block 10");
    assert_eq!(z.admit_tx(&new, 5000, 100), None, "100 dead records do not count against their sender");
    assert_eq!(z.pending, vec![new]);
}
#[test]
fn records_of_several_left_blocks_all_come_back() {
    let p = acct(1);
    let mut z = running(&p);
    let (root, n) = (z.tip.clone(), vec![node(0)]);
    let l: Vec<Value> = (0..3).map(|i| if i == 0 { record(&p, &[], &[], &[(node(0), 0x80)], 0) } else { record(&p, &n, &[0x80], &[], i) }).collect();
    for t in &l { mine(&mut z, vec![t.clone()]).unwrap(); }
    // a longer branch without them
    let mut parent = root;
    for _ in 0..4 { let b = block_on(&z, &parent, &acct(98).address, vec![]); z.add_block(&b, i64::MAX).unwrap(); parent = b["hash"].as_str().unwrap().into(); }
    assert_eq!((&z.tip, z.pending.len()), (&parent, 3));
    // something else arrives and the queue is checked again: only the first can enter the next block, the others wait for theirs
    for (i, t) in l.iter().enumerate() {
        assert_eq!(z.add_tx(&transfer_tx_(&acct(99), &p.address, 1, MIN_FEE, i as i64, None)), None);
        let txs = z.candidate(&acct(98).address, 200, 0).0["txler"].as_array().unwrap().clone();
        assert_eq!(txs.iter().filter(|x| x["tur"] == "denemeler").collect::<Vec<_>>(), vec![t], "block {}", i);
        mine(&mut z, txs).unwrap();
    }
    assert!(z.pending.is_empty());
}

// ---------------------------------------------------------------- sizes and time
/// Bytes in the chain per day and the time of `apply_tx`, for 3 probers, 96 rounds a day (900 s) and 4 kinds. The table in docs/PROBERS.md
/// comes from here: cargo test --release --test prober_records what_a_record_costs -- --nocapture
#[test]
fn what_a_record_costs() {
    use std::time::Instant;
    let (p, net) = (acct(1), "jj-test-1");
    let r = json!({ "network": net, "networkSigHeight": 1, "feeHeight": 1, "scoreHeight": 1, "proberSetHeight": 1, "proberRecordHeight": 10, "probers": [p.address, acct(2).address, acct(3).address] });
    let c = Config::from_rules(&r, 1);
    let seq = 123_456;
    let single = p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(node(0))), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(seq)), ("ag", json!(net))]);
    for n in [5usize, 50, 500, 5000] {
        let names = sorted_nodes(n);
        let mut d = at(9);
        d.seq.insert(p.address.clone(), seq);
        for m in KINDS { for x in &names { d.prober_score.entry(m.into()).or_default().entry(x.clone()).or_default().extend((1..=3).map(|q| (acct(q).address, 0.9))); } }
        let mut one = d.clone();
        d.height = 10;
        let list = jj_core::probes::ProbeList { last: 9, nodes: std::sync::Arc::new(names.iter().map(|x| (x.as_str().into(), 9)).collect()) };
        d.probe_lists.insert(p.address.clone(), list);
        let t = p.signed(fields(&p, &names, &vec![0xaa; n], &[], seq, Some(net)));
        let bytes = t.to_string().len();
        let t0 = Instant::now();
        assert_eq!(apply_tx(&mut d, &t, &c), None);
        let compact = t0.elapsed();
        let t0 = Instant::now();
        assert_eq!(apply_tx(&mut one, &single, &c), None);
        let old = t0.elapsed() * 4 * n as u32;
        // one byte more: the comma between transactions
        let (day_old, day_new) = (3 * 96 * 4 * n * (single.to_string().len() + 1), 3 * 96 * (bytes + 1));
        println!("{:5} nodes: record {:6} bytes, a day {:>9} -> {:>8} bytes ({:.1} % less); a round of one prober {:?} -> {:?}", n, bytes, day_old, day_new, 100.0 - 100.0 * day_new as f64 / day_old as f64, old, compact);
        assert!(bytes < 420 + 2 * n && bytes as i64 <= jj_core::probes::size_limit(5000));
    }
}

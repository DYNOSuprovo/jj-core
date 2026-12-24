// The test vectors of docs/SPECIFICATION.md (tests/vectors/spec/*.json). They are made by the real code; this test makes them again and compares,
// so the files, the specification and the code cannot drift apart. `the_chain_files_replay` reads the chains back from the files alone.
//
// Run:        cargo test --release --test spec_vectors
// Regenerate: JJ_WRITE_VECTORS=1 cargo test --release --test spec_vectors     (then read the diff: a changed value is a changed consensus rule)
//
// Every key is a throwaway key: its seed is sha256("JJ TEST SEED " + name), public by design. Nothing comes from an existing chain.
use jj_core::bond::{Bond, BondRules, Bonds};
use jj_core::pmap::PMap;
use jj_core::chain::{self, apply_tx, block_hash, block_hash_legacy, find_work, name_commit_hash, name_free_at, name_price, name_taken, payouts_sorted, reward, rx_blob_with, rx_enough, scores, sha, sig_valid, tx_fee, Chain, Config, Name, State, MIN_FEE, PARAMS, UNIT};
use jj_core::finality::{self as fin, BlockTree, Checkpoint, Evidence, Link, MemberSet, Rules, Vote};
use jj_core::{probes, services};
use jj_core::randomx::{commitment, Light};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

const NAMES: [&str; 20] = ["miner", "other-miner", "alice", "bob", "carol", "prober-1", "prober-2", "prober-3", "member-1", "member-2", "member-3", "member-4", "member-5", "member-6", "member-7", "member-8", "member-9", "member-10", "member-11", "member-12"];
fn seed(name: &str) -> [u8; 32] { hex::decode(sha(&format!("JJ TEST SEED {}", name))).unwrap().try_into().unwrap() }
fn key(name: &str) -> Account { assert!(NAMES.contains(&name)); account_from_seed(seed(name)) }
fn addr(name: &str) -> String { key(name).address }
/// a node address without a key
fn node(n: usize) -> String { format!("302a300506032b6570032100{}", sha(&format!("JJ TEST NODE {}", n))) }
fn fake_hash(n: usize) -> String { sha(&format!("JJ TEST BLOCK {}", n)) }
/// the bits of a double, 16 hexadecimal digits, sign first
fn bits(x: f64) -> String { format!("{:016x}", x.to_bits()) }
fn merged(a: Value, b: Value) -> Value { let mut a = a; for (k, v) in b.as_object().unwrap() { a[k] = v.clone(); } a }
fn config(rules: &Value, difficulty: i64) -> Config { let c = Config::from_rules(rules, difficulty); assert_eq!(c.check_params(), Ok(()), "{}", rules); c }

// ---------------------------------------------------------------- transactions
fn tx(a: &Account, kind: &str, rest: Vec<(&str, Value)>) -> Value { let mut f = vec![("tur", json!(kind)), ("gon", json!(a.address))]; f.extend(rest); a.signed(f) }
fn pay(a: &Account, to: &str, amount: i64, fee: i64, seq: i64) -> Value { tx(a, "para", vec![("al", json!(to)), ("miktar", json!(amount)), ("ucret", json!(fee)), ("sira", json!(seq))]) }
fn probe(a: &Account, node: &str, work: &str, good: bool, seq: i64) -> Value { tx(a, "deneme", vec![("dugum", json!(node)), ("is", json!(work)), ("basari", json!(good)), ("sira", json!(seq))]) }
fn bond(a: &Account, kind: &str, seq: i64) -> Value { tx(a, kind, vec![("sira", json!(seq)), ("ucret", json!(MIN_FEE))]) }
fn lock(a: &Account, to: &str, amount: i64, secret: &[u8], end: i64, time: i64, seq: i64) -> Value {
    tx(a, "takas-kilit", vec![("al", json!(to)), ("miktar", json!(amount)), ("ozet", json!(hex::encode(<sha2::Sha256 as sha2::Digest>::digest(secret)))), ("son", json!(end)), ("vakit", json!(time)), ("ucret", json!(MIN_FEE)), ("sira", json!(seq))])
}
/// without a secret: gives the coins back
fn take(a: &Account, lock: &Value, secret: Option<&[u8]>, fee: i64, seq: i64) -> Value {
    let mut f = vec![("kilit", json!(sha(&signed_text(lock))))];
    if let Some(s) = secret { f.push(("acar", json!(hex::encode(s)))); }
    f.extend([("ucret", json!(fee)), ("sira", json!(seq))]);
    tx(a, "takas-al", f)
}
fn give_name(a: &Account, name: &str, to: &str, seq: i64) -> Value { tx(a, "devir", vec![("isim", json!(name)), ("al", json!(to)), ("ucret", json!(MIN_FEE)), ("sira", json!(seq))]) }
/// a reward binding with the smallest stamp that has 20 zero bits
fn bind(a: &Account, to: &str, seq: i64) -> Value {
    for stamp in 0i64.. {
        let f = vec![("tur", json!("bag")), ("gon", json!(a.address)), ("odul", json!(to)), ("sira", json!(seq)), ("damga", json!(stamp))];
        let body: Map<String, Value> = f.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        if chain::work_ok(&sha(&Value::Object(body).to_string()), 20) { return a.signed(f); }
    }
    unreachable!()
}
fn commit(a: &Account, name: &str, salt: &str, deposit: i64, seq: i64) -> Value { tx(a, "isim-niyet", vec![("ozet", json!(name_commit_hash(name, salt, &a.address))), ("depozito", json!(deposit)), ("sira", json!(seq)), ("ucret", json!(MIN_FEE))]) }
fn register(a: &Account, name: &str, seq: i64, salt: Option<&str>) -> Value { let mut f = vec![("isim", json!(name)), ("sira", json!(seq))]; if let Some(s) = salt { f.push(("tuz", json!(s))); } tx(a, "isim", f) }
fn record(a: &Account, list: &[String], numbered: &str, new: &[(String, u8)], seq: i64) -> Value {
    tx(a, "denemeler", vec![("liste", json!(probes::list_digest(list.iter()))), ("sonuc", json!(numbered)), ("yeni", json!(new.iter().map(|(n, b)| format!("{}{:02x}", n, b)).collect::<String>())), ("sira", json!(seq))])
}
fn unsigned(t: &Value) -> Vec<(&str, Value)> { t.as_object().unwrap().iter().filter(|(k, _)| *k != "imza").map(|(k, v)| (k.as_str(), v.clone())).collect() }
fn signed_text(t: &Value) -> String { Value::Object(unsigned(t).into_iter().map(|(k, v)| (k.to_string(), v)).collect()).to_string() }
/// the same transaction on a named network: `ag` before the signature
fn named(a: &Account, t: &Value, network: &str) -> Value { let mut f = unsigned(t); f.push(("ag", json!(network))); a.signed(f) }
/// the same transaction with one field changed or added (None: removed), signed again
fn changed(a: &Account, t: &Value, field: &str, v: Option<Value>) -> Value {
    let mut f = unsigned(t);
    let at = f.iter().position(|x| x.0 == field);
    match (at, v) { (Some(i), Some(v)) => f[i].1 = v, (Some(i), None) => { f.remove(i); } (None, Some(v)) => f.push((field, v)), _ => {} }
    a.signed(f)
}

const SALT: &str = "000102030405060708090a0b0c0d0e0f";
const SALT_2: &str = "ffffffffffffffffffffffffffffffff";
fn all_on() -> Value { json!({ "feeHeight": 1, "scoreHeight": 1, "transferHeight": 1, "nameCommitHeight": 1, "proberSetHeight": 1, "proberRecordHeight": 1 }) }
fn vote(a: &Account, root: &str, s: &Checkpoint, t: &Checkpoint) -> Vote { let l = Link::new(root, s.clone(), t.clone()); Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l } }

fn transactions() -> Value {
    let (a, b, p) = (key("alice"), addr("bob"), key("prober-1"));
    let forms: Vec<(&str, Value)> = vec![
        ("para", pay(&a, &b, 250_000_000, MIN_FEE, 0)),
        ("para on the named network `vectors`", named(&a, &pay(&a, &b, 250_000_000, MIN_FEE, 0), "vectors")),
        ("isim without a commitment", register(&a, "alice", 1, None)),
        ("isim-niyet", commit(&a, "alice", SALT, 10_000_000, 2)),
        ("isim with the salt of its commitment", register(&a, "alice", 3, Some(SALT))),
        ("devir", give_name(&a, "alice", &b, 4)),
        ("bag", bind(&a, &b, 5)),
        ("uye-ol", bond(&a, "uye-ol", 6)),
        ("uye-cik", bond(&a, "uye-cik", 7)),
        ("takas-kilit", lock(&a, &b, 250_000_000, &[7; 32], 1500, 1_700_000_600_000, 8)),
        ("takas-al", take(&key("bob"), &lock(&a, &b, 250_000_000, &[7; 32], 1500, 1_700_000_600_000, 8), Some(&[7; 32]), MIN_FEE, 0)),
        ("takas-al that gives back, on the named network `vectors`", named(&key("bob"), &take(&key("bob"), &lock(&a, &b, 250_000_000, &[7; 32], 1500, 1_700_000_600_000, 8), None, MIN_FEE, 0), "vectors")),
        ("deneme", probe(&p, &a.address, "mesaj", true, 0)),
        ("denemeler", record(&p, &[node(1), node(2)], "0092", &[], 1)),
        ("denemeler with new nodes on the named network `vectors`", { let mut n = [(node(3), 0x92u8), (node(4), 0x40)]; n.sort(); named(&p, &record(&p, &[], "", &n, 0), "vectors") }),
    ];
    let forms: Vec<Value> = forms.into_iter().map(|(what, t)| {
        let text = signed_text(&t);
        assert!(sig_valid(t["gon"].as_str().unwrap(), t["imza"].as_str().unwrap(), text.as_bytes()));
        let whole = t.to_string();
        json!({ "kind": what, "signedText": text, "signature": t["imza"], "tx": whole, "bytes": whole.len(), "utf16Units": whole.encode_utf16().count(), "feeToMiner": tx_fee(&t) })
    }).collect();
    json!({ "about": "`tx` is the compact JSON of the whole transaction, `signedText` the text its signature covers.", "forms": forms })
}

/// single transactions against a small state: the result is null or the name of the error
fn tx_checks() -> Value {
    let (a, b, c) = (key("alice"), key("bob"), addr("carol"));
    let mut cases: Vec<Value> = Vec::new();
    let mut case = |what: &str, rules: &Value, height: i64, before: &[&Value], t: &Value, want: Option<&'static str>| {
        let cfg = config(rules, 1);
        let mut d = State::empty();
        d.height = height;
        for who in ["alice", "bob"] { d.balance.insert(addr(who), 1000 * UNIT); }
        d.supply = 2000 * UNIT;
        for s in before { assert_eq!(apply_tx(&mut d, s, &cfg), None, "{}: {}", what, s); }
        let r = apply_tx(&mut d, t, &cfg);
        assert_eq!(r, want, "{}", what);
        cases.push(json!({ "what": what, "rules": rules, "height": height, "before": before, "tx": t, "result": r }));
    };
    let (on, off) = (all_on(), json!({}));
    let p0 = pay(&a, &b.address, UNIT, MIN_FEE, 0);
    let sum = |amount: i64, fee: i64| pay(&a, &b.address, amount, fee, 0);
    case("a payment", &on, 1, &[], &p0, None);
    case("a field that is not in the list", &on, 1, &[], &changed(&a, &p0, "x", Some(json!(1))), Some("format"));
    case("the same below feeHeight", &off, 1, &[], &changed(&a, &p0, "x", Some(json!(1))), None);
    case("another field order is another signed text, and valid", &on, 1, &[], &a.signed(unsigned(&p0).into_iter().rev().collect()), None);
    case("sequence number too high", &on, 1, &[], &pay(&a, &b.address, UNIT, MIN_FEE, 1), Some("seq"));
    case("sequence number used", &on, 1, &[&p0], &sum(1, MIN_FEE), Some("seq"));
    case("amount 0", &on, 1, &[], &sum(0, MIN_FEE), Some("amount"));
    case("negative amount", &on, 1, &[], &sum(-1, MIN_FEE), Some("amount"));
    case("amount as text", &on, 1, &[], &changed(&a, &p0, "miktar", Some(json!("1"))), Some("amount"));
    case("amount 2^53", &on, 1, &[], &sum(9_007_199_254_740_992, MIN_FEE), Some("amount"));
    case("fee below minFee", &on, 1, &[], &sum(UNIT, MIN_FEE - 1), Some("fee"));
    case("fee 0 below feeHeight", &off, 1, &[], &sum(UNIT, 0), None);
    case("recipient of 87 characters", &on, 1, &[], &changed(&a, &p0, "al", Some(json!(b.address[1..]))), Some("recipient"));
    case("recipient of 88 hexadecimal characters that is not a key", &on, 1, &[], &changed(&a, &p0, "al", Some(json!("0".repeat(88)))), None);
    case("to oneself", &on, 1, &[], &changed(&a, &p0, "al", Some(json!(a.address))), None);
    case("all of the balance", &on, 1, &[], &sum(1000 * UNIT - MIN_FEE, MIN_FEE), None);
    case("one unit too much", &on, 1, &[], &sum(1000 * UNIT - MIN_FEE + 1, MIN_FEE), Some("balance"));
    case("signed by somebody else", &on, 1, &[], &merged(p0.clone(), json!({ "imza": b.sign_(signed_text(&p0).as_bytes()) })), Some("sig"));
    case("a signature in capitals", &on, 1, &[], &merged(p0.clone(), json!({ "imza": p0["imza"].as_str().unwrap().to_uppercase() })), Some("sig"));
    case("unknown kind", &on, 1, &[], &changed(&a, &p0, "tur", Some(json!("pay"))), Some("kind"));
    case("a network name on the unnamed network, from feeHeight on", &on, 1, &[], &named(&a, &p0, "vectors"), Some("format"));
    case("a network name on the unnamed network, below feeHeight", &off, 1, &[], &named(&a, &p0, "vectors"), Some("network"));
    let net = merged(all_on(), json!({ "network": "vectors", "networkSigHeight": 5, "timedHeight": 1, "strictBlockHeight": 1 }));
    case("the network's name", &net, 5, &[], &named(&a, &p0, "vectors"), None);
    case("another network's name", &net, 1, &[], &named(&a, &p0, "other"), Some("network"));
    case("no name at networkSigHeight", &net, 5, &[], &p0, Some("network"));
    case("no name below networkSigHeight", &net, 4, &[], &p0, None);
    // names without commitments
    let old = json!({ "feeHeight": 1, "transferHeight": 5 });
    let r0 = register(&a, "alice", 0, None);
    case("a name", &old, 1, &[], &r0, None);
    case("a name with a capital letter", &old, 1, &[], &register(&a, "Alice", 0, None), Some("name-format"));
    case("a name that starts with a hyphen", &old, 1, &[], &register(&a, "-alice", 0, None), Some("name-format"));
    case("a name of 33 characters", &old, 1, &[], &register(&a, &"a".repeat(33), 0, None), Some("name-format"));
    case("a name that somebody has", &old, 1, &[&r0], &register(&b, "alice", 0, None), Some("name-taken"));
    case("renewal", &old, 1, &[&r0], &register(&a, "alice", 1, None), None);
    case("a salt below nameCommitHeight", &old, 1, &[], &register(&a, "alice", 0, Some(SALT)), Some("format"));
    case("a name transfer below transferHeight", &old, 4, &[&r0], &give_name(&a, "alice", &b.address, 1), Some("kind"));
    case("a name transfer", &old, 5, &[&r0], &give_name(&a, "alice", &b.address, 1), None);
    case("a transfer of a name that the sender does not have", &old, 5, &[], &give_name(&a, "alice", &b.address, 0), Some("name-owner"));
    // commitments, with the parameters at their defaults
    case("a registration without a commitment", &on, 1, &[], &r0, Some("name-commit"));
    let c0 = commit(&a, "alice", SALT, UNIT / 10, 0);
    case("a commitment", &on, 1, &[], &c0, None);
    case("the same commitment again", &on, 1, &[&c0], &commit(&a, "alice", SALT, UNIT / 10, 1), Some("commit-exists"));
    case("a commitment without a deposit", &on, 1, &[], &commit(&a, "alice", SALT, 0, 0), None);
    case("a reveal in the block of its commitment", &on, 1, &[&c0], &register(&a, "alice", 1, Some(SALT)), Some("name-commit"));
    case("a salt of the wrong length", &on, 1, &[&c0], &register(&a, "alice", 1, Some("00")), Some("format"));
    // reward binding
    let bound = bind(&a, &c, 0);
    case("a reward binding", &on, 1, &[], &bound, None);
    case("a reward binding without the work", &on, 1, &[], &changed(&a, &bound, "damga", Some(json!(bound["damga"].as_i64().unwrap() + 1))), Some("stamp"));
    case("a reward binding without a stamp, below feeHeight", &off, 1, &[], &changed(&a, &bound, "damga", None), None);
    case("a reward binding to something that is not an address", &on, 1, &[], &changed(&a, &bound, "odul", Some(json!("x"))), Some("reward"));
    // probers
    let p = key("prober-1");
    let single = json!({ "feeHeight": 1, "scoreHeight": 1, "probers": [p.address] });
    let result = probe(&p, &node(1), "mesaj", true, 0);
    case("a result", &single, 1, &[], &result, None);
    case("a result from a key that is no prober", &single, 1, &[], &probe(&a, &node(1), "mesaj", true, 0), Some("unauthorized"));
    case("a result of an unknown work kind", &single, 1, &[], &probe(&p, &node(1), "dns", true, 0), Some("work"));
    case("a result that is not true or false", &single, 1, &[], &changed(&p, &result, "basari", Some(json!(1))), Some("format"));
    let rec = merged(all_on(), json!({ "probers": [p.address] }));
    let first = record(&p, &[], "", &[(node(1), 0x92)], 0);
    case("a record", &rec, 1, &[], &first, None);
    case("a single result from proberRecordHeight on", &rec, 1, &[], &result, Some("kind"));
    case("a second record in the same block", &rec, 1, &[&first], &record(&p, &[node(1)], "80", &[], 1), Some("probe-twice"));
    case("a record for another list", &rec, 1, &[], &record(&p, &[node(2)], "80", &[], 0), Some("probe-list"));
    case("a record without a result", &rec, 1, &[], &record(&p, &[], "", &[], 0), Some("format"));
    case("a record with the forbidden value 3", &rec, 1, &[], &record(&p, &[], "", &[(node(1), 0xc0)], 0), Some("format"));
    case("a record whose fields stand in another order", &rec, 1, &[], &{ let mut f = unsigned(&first); f.swap(2, 3); p.signed(f) }, Some("format"));
    let short = json!({ "params": [{ "height": 0, "values": { "nameCommitsPerSender": 1, "proberNodesMax": 1 } }] });
    case("more open commitments than nameCommitsPerSender", &merged(on.clone(), short.clone()), 1, &[&c0], &commit(&a, "bob", SALT, UNIT / 10, 1), Some("too-many-commits"));
    case("a record for more nodes than proberNodesMax", &merged(rec.clone(), short), 1, &[], &record(&p, &[], "", &[(node(1), 0x92), (node(2), 0x92)], 0), Some("probe-full"));
    // 700: UTF-16 code units of the whole transaction, not bytes and not characters
    let long = |n: usize, c: &str| register(&a, &c.repeat(n), 0, None);
    let room = 700 - long(0, "x").to_string().encode_utf16().count();
    case("a transaction of 700 code units in more than 1000 bytes", &on, 1, &[], &long(room, "\u{e9}"), Some("name-format"));
    case("a transaction of 701 code units", &on, 1, &[], &long(room + 1, "\u{e9}"), Some("format"));
    case("a transaction of 701 code units in fewer characters", &on, 1, &[], &long(room / 2 + 1, "\u{1f600}"), Some("format"));
    case("the same below feeHeight, where there is no limit", &off, 1, &[], &long(room + 1, "\u{e9}"), Some("name-format"));
    case("a bond below bondHeight", &on, 1, &[], &bond(&a, "uye-ol", 0), Some("kind"));
    json!({ "about": "Every case starts from an empty state in which alice and bob have 1000 JJ each; the transactions of `before` are applied first, all at `height`. `result`: null, or the name of the first check that fails.", "cases": cases })
}

fn swap_checks() -> Value {
    const H: i64 = 5;
    const TIME: i64 = 1_700_000_000_000;
    let (a, b, c) = (key("alice"), key("bob"), key("carol"));
    let on = json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": H });
    let mut cases: Vec<Value> = Vec::new();
    let mut case = |what: &str, rules: &Value, height: i64, time: i64, before: &[&Value], t: &Value, want: Option<&str>| {
        let cfg = config(rules, 1);
        let mut d = chain::State::empty();
        (d.height, d.time, d.supply) = (height, time, 2000 * UNIT);
        for who in ["alice", "bob"] { d.balance.insert(addr(who), 1000 * UNIT); }
        for s in before { assert_eq!(apply_tx(&mut d, s, &cfg), None, "{}: {}", what, s); }
        let r = apply_tx(&mut d, t, &cfg);
        assert_eq!(r, want, "{}", what);
        let left = |who: &str| d.balance.get(addr(who).as_str()).copied().unwrap_or(0);
        cases.push(json!({ "what": what, "rules": rules, "height": height, "parentTime": time, "before": before, "tx": t, "result": r, "after": { "alice": left("alice"), "bob": left("bob"), "carol": left("carol"), "locked": d.swaps.total() } }));
    };
    let secret = [7u8; 32];
    let l = lock(&a, &c.address, 2 * UNIT, &secret, H + 60, TIME + 600_000, 0);
    let other = |k: &str, v: Value| changed(&a, &l, k, Some(v));
    case("a lock", &on, H, TIME, &[], &l, None);
    case("a lock below swapHeight", &on, H - 1, TIME, &[], &l, Some("kind"));
    case("a lock for oneself", &on, H, TIME, &[], &other("al", json!(a.address)), Some("recipient"));
    case("a recipient that is not an address", &on, H, TIME, &[], &other("al", json!("carol")), Some("recipient"));
    case("one unit below swapMin", &on, H, TIME, &[], &other("miktar", json!(UNIT - 1)), Some("amount"));
    case("swapMin", &on, H, TIME, &[], &other("miktar", json!(UNIT)), None);
    case("a hash in capital digits", &on, H, TIME, &[], &other("ozet", json!("AB".repeat(32))), Some("format"));
    case("a hash of 62 characters", &on, H, TIME, &[], &other("ozet", json!("ab".repeat(31))), Some("format"));
    case("a fee below minFee", &on, H, TIME, &[], &other("ucret", json!(MIN_FEE - 1)), Some("fee"));
    case("an end one block too near", &on, H, TIME, &[], &other("son", json!(H + 59)), Some("swap-end"));
    case("the farthest end", &on, H, TIME, &[], &other("son", json!(H + 10_080)), None);
    case("an end one block too far", &on, H, TIME, &[], &other("son", json!(H + 10_081)), Some("swap-end"));
    case("the latest end time", &on, H, TIME, &[], &other("vakit", json!(TIME + 604_800_000)), None);
    case("an end time one millisecond too late", &on, H, TIME, &[], &other("vakit", json!(TIME + 604_800_001)), Some("swap-end"));
    case("an end time that is over: only the height counts", &on, H, TIME, &[], &other("vakit", json!(0)), None);
    case("a negative end time", &on, H, TIME, &[], &other("vakit", json!(-1)), Some("swap-end"));
    case("a lock without an end time", &on, H, TIME, &[], &changed(&a, &l, "vakit", None), Some("swap-end"));
    case("a parent without a time counts as 0", &on, H, 0, &[], &l, Some("swap-end"));
    case("all of the balance", &on, H, TIME, &[], &other("miktar", json!(1000 * UNIT - MIN_FEE)), None);
    case("one unit more than the balance", &on, H, TIME, &[], &other("miktar", json!(1000 * UNIT - MIN_FEE + 1)), Some("balance"));
    case("several faults: the recipient is checked before the amount", &on, H, TIME, &[], &changed(&a, &other("al", json!(a.address)), "miktar", Some(json!(0))), Some("recipient"));
    case("the hash is checked before the fee", &on, H, TIME, &[], &changed(&a, &other("ozet", json!("")), "ucret", Some(json!(0))), Some("format"));
    case("the fee is checked before the end", &on, H, TIME, &[], &changed(&a, &other("son", json!(0)), "ucret", Some(json!(0))), Some("fee"));
    let t = take(&c, &l, Some(&secret), 3 * MIN_FEE, 0);
    let claim = |k: &str, v: Value| changed(&c, &t, k, Some(v));
    case("a claim by a recipient without any coins: the fee comes out of the lock", &on, H, TIME, &[&l], &t, None);
    case("a claim of a lock that is not there", &on, H, TIME, &[], &t, Some("no-swap"));
    case("a second claim", &on, H, TIME, &[&l, &t], &take(&c, &l, Some(&secret), MIN_FEE, 1), Some("no-swap"));
    case("an id in capital digits", &on, H, TIME, &[&l], &claim("kilit", json!(sha(&signed_text(&l)).to_uppercase())), Some("format"));
    case("another secret", &on, H, TIME, &[&l], &claim("acar", json!("08".repeat(32))), Some("swap-secret"));
    case("a secret in capital digits", &on, H, TIME, &[&lock(&a, &c.address, UNIT, &[0xab; 32], H + 60, 0, 0)], &changed(&c, &take(&c, &lock(&a, &c.address, UNIT, &[0xab; 32], H + 60, 0, 0), None, MIN_FEE, 0), "acar", Some(json!("AB".repeat(32)))), Some("format"));
    let long = lock(&a, &c.address, UNIT, &[7; 33], H + 60, 0, 0);
    case("a secret of 33 bytes", &on, H, TIME, &[&long], &take(&c, &long, Some(&[7; 33]), MIN_FEE, 0), None);
    for (n, what, want) in [(64usize, "a secret of 64 bytes, as Nimiq takes it", None), (0, "an empty secret, where the hash is the one of nothing", None), (128, "the longest secret", None), (129, "a secret of 129 bytes", Some("format"))] {
        let x = lock(&a, &c.address, UNIT, &vec![9; n], H + 60, 0, 0);
        case(what, &on, H, TIME, &[&x], &take(&c, &x, Some(&vec![9; n]), MIN_FEE, 0), want);
    }
    case("an empty secret for another hash", &on, H, TIME, &[&l], &claim("acar", json!("")), Some("swap-secret"));
    case("a secret with an odd number of digits", &on, H, TIME, &[&l], &claim("acar", json!("07".repeat(31) + "0")), Some("format"));
    case("a secret that is not hexadecimal", &on, H, TIME, &[&l], &claim("acar", json!("zz")), Some("format"));
    let text = lock(&a, &c.address, UNIT, "07".repeat(32).as_bytes(), H + 60, 0, 0);
    case("the hash is over the bytes, not over the hexadecimal text", &on, H, TIME, &[&text], &take(&c, &text, Some(&secret), MIN_FEE, 0), Some("swap-secret"));
    case("the sender cannot take the coins, with the secret", &on, H, TIME, &[&l], &take(&a, &l, Some(&secret), MIN_FEE, 1), Some("swap-recipient"));
    case("nor can a stranger", &on, H, TIME, &[&l], &take(&b, &l, Some(&secret), MIN_FEE, 0), Some("swap-recipient"));
    case("a fee of the whole amount", &on, H, TIME, &[&l], &claim("ucret", json!(2 * UNIT)), None);
    case("a fee above the amount", &on, H, TIME, &[&l], &claim("ucret", json!(2 * UNIT + 1)), Some("fee"));
    case("the fee is checked before the secret", &on, H, TIME, &[&l], &changed(&c, &claim("acar", json!("08".repeat(32))), "ucret", Some(json!(0))), Some("fee"));
    case("given back without the secret", &on, H, TIME, &[&l], &take(&c, &l, None, MIN_FEE, 0), None);
    case("given back with more than minFee", &on, H, TIME, &[&l], &take(&c, &l, None, MIN_FEE + 1, 0), Some("fee"));
    case("acar null is not the same as absent", &on, H, TIME, &[&l], &claim("acar", json!(null)), Some("format"));
    json!({ "about": "Locks and claims one by one. Every case starts from a state in which alice and bob have 1000 JJ each and the parent has the time `parentTime`; the transactions of `before` are applied first, all at `height`. `result`: null, or the name of the first check that fails. `after`: balances and locked coins then.", "cases": cases })
}

// ---------------------------------------------------------------- texts, numbers, signatures
fn json_text() -> Value {
    let nested = |n: usize| "[".repeat(n) + &"]".repeat(n);
    let cases: Vec<Value> = ["{ \"b\" : 1, \"a\" : [ true, null ] }", "{\"a\":1,\"b\":2,\"a\":3}", "\"\\u00e9 \\/ \\u2028 \\ud83d\\ude00\"", "\"\\u0000\\u001f\\b\\t\\n\\f\\r\\\"\\\\\"", "\"\\u007f\"",
        "9007199254740991", "9007199254740992", "18446744073709551615", "18446744073709551616", "-1", "0", "-0", "5.0", "5e0", "1e3", "9007199252738332e0", "9007199254740993.0", "1e15", "1e16", "1.5e300", "0.1", "0.00001", "0.000001", "1e-7", "1e23", "5e-324", "1e400", "[1,]", "01", "+1", "1.", "NaN", "\"\\ud800\"", "[1] 2", nested(127).as_str(), nested(128).as_str()].iter().map(|s| { let v = serde_json::from_str::<Value>(s).ok(); json!({ "in": s, "out": v.as_ref().map(|v| v.to_string()), "plain": v.as_ref().map(chain::plain_numbers) }) }).collect();
    json!({ "about": "A JSON text as it arrives, and the compact form that is signed, hashed and measured. `out` null: the text is refused. `plain`: all its numbers are plain integers.", "cases": cases })
}
fn signatures() -> Value {
    // the order L of the group, little-endian
    const L: [u8; 32] = [0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10];
    let spki = "302a300506032b6570032100";
    let a = key("alice");
    let m = "JJ signature vector";
    let good = a.sign_(m.as_bytes());
    let mut s: Vec<u8> = hex::decode(&good).unwrap();
    let mut carry = 0u16;
    for i in 0..32 { let t = s[32 + i] as u16 + L[i] as u16 + carry; s[32 + i] = t as u8; carry = t >> 8; }
    let identity = format!("01{}", "00".repeat(31));
    let weak_sig = format!("{}{}", identity, "00".repeat(32));
    let mixed = format!("{}4b22ca60072f48d83e9d6bdfb4d972e6cd64ec5e0b0ebac6d295e9a6f41b0a58", spki);
    let cases: Vec<Value> = [
        ("valid", a.address.clone(), good.clone()), ("S + L in place of S", a.address.clone(), hex::encode(&s)),
        // the key of alice plus a point of order 8: such a key is allowed, and its signature counts only where the equation holds without the factor 8
        ("a key of mixed order, R = S*B - k*A", mixed.clone(), "c9a3f86aae465f0e56513864510f3997561fa2c9e85ea21dc2292309f3cd6022413b2e5175e8d146c25e87b52c8085fc609b84e5b4ee290d9d6d2c849358f50b".into()),
        ("a key of mixed order, only 8*R = 8*(S*B - k*A)", mixed, "58666666666666666666666666666666666666666666666666666666666666669d8e3aca282a9153454d11dd744accae13e2447547bd042ef755c72ebf8e3307".into()), ("R of small order (the identity)", a.address.clone(), format!("{}{}", identity, &good[64..])),
        ("key of small order (the identity), R = identity, S = 0", format!("{}{}", spki, identity), weak_sig.clone()),
        ("the identity written as y = p + 1", format!("{}ee{}7f", spki, "ff".repeat(30)), weak_sig),
        ("signature in capital hexadecimal digits", a.address.clone(), good.to_uppercase()), ("address in capital hexadecimal digits", a.address.to_uppercase(), good.clone()),
        ("address with another prefix", format!("302a300506032b6571032100{}", &a.address[24..]), good.clone()), ("signature of 63 bytes", a.address.clone(), good[..126].into()),
    ].into_iter().map(|(what, address, sig)| json!({ "what": what, "address": address, "message": m, "signature": sig, "valid": sig_valid(&address, &sig, m.as_bytes()) })).collect();
    assert_eq!(cases.iter().filter(|c| c["valid"] == true).count(), 2);
    json!({ "about": "tests/vectors/wycheproof_ed25519_test.json has many more cases for the general part.", "cases": cases })
}
/// not consensus: what the stamps of mail and messages are made over
fn stamps() -> Value {
    let spki = "302a300506032b656e032100";
    let z = json!({ "gecici": format!("{}{}", spki, fake_hash(1)), "iv": &fake_hash(2)[..24], "etiket": &fake_hash(3)[..32], "icerik": "00ff" });
    let tag = &fake_hash(4)[..24];
    let with = |k: &str, v: Option<Value>| { let mut o = z.clone(); match v { Some(v) => o[k] = v, None => { o.as_object_mut().unwrap().remove(k); } } o };
    let list = [("an envelope", z.clone()), ("the same fields in another order", json!({ "icerik": z["icerik"], "iv": z["iv"], "gecici": z["gecici"], "etiket": z["etiket"] })), ("another iv", with("iv", Some(json!(&fake_hash(5)[..24])))),
        ("without gecici", with("gecici", None)), ("content in base64", with("icerik", Some(json!("AP8=/+"))))];
    let cases: Vec<Value> = list.into_iter().map(|(what, e)| {
        let (m, n) = (services::mail_stamp_text(tag, &e), services::message_stamp_text(tag, &e));
        let least = |t: &str, bits: i64| (0u64..).find(|k| chain::work_ok(&sha(&format!("{}|{}", t, k)), bits)).unwrap();
        json!({ "what": what, "tag": tag, "envelope": e, "mailText": m, "leastMailStamp": least(&m, services::MAIL_BITS), "messageText": n, "leastMessageStamp": least(&n, services::MESSAGE_BITS) })
    }).collect();
    json!({ "about": "PROTOCOL.md, Work-stamp inputs. sha256(text + \"|\" + stamp) begins with `mailBits` or `messageBits` zero bits; given is the least such stamp.", "mailBits": services::MAIL_BITS, "messageBits": services::MESSAGE_BITS, "cases": cases })
}
fn names() -> Value {
    let price: Vec<Value> = ["a", "jj", "abc", "abcd", "abcde", "a-long-name"].iter().map(|n| json!({ "name": n, "price": name_price(n), "leastDepositAt1000Bps": chain::min_name_deposit(name_price(n), 1000), "leastDepositAt3Bps": chain::min_name_deposit(name_price(n), 3) })).collect();
    let commits: Vec<Value> = ["alice", "bob"].iter().map(|n| json!({ "text": format!("JJ isim|jj|{}|{}", SALT, addr(n)), "hash": name_commit_hash("jj", SALT, &addr(n)) })).collect();
    for c in &commits { assert_eq!(json!(sha(c["text"].as_str().unwrap())), c["hash"]); }
    let c = config(&merged(all_on(), json!({ "nameCommitHeight": 1000 })), 1);
    let k = |expiry: i64, reg: i64, prev_end: i64| Name { owner: addr("alice"), expiry, reg, prev_end };
    // expires below nameCommitHeight: no grace; at it: 10080 blocks
    let taken: Vec<Value> = [(999, 999), (999, 1000), (1000, 1000), (1000, 11_080), (1000, 11_081)].iter().map(|(e, h)| json!({ "expiry": e, "height": h, "taken": name_taken(&k(*e, -1, -1), &c, *h) })).collect();
    let free: Vec<Value> = [(5000, 4000, 4500), (5000, 4000, 4000), (5000, 4000, 4001), (5000, 4000, 5000), (5000, 4000, 4999)].iter().map(|(reg, prev, commit)| json!({ "registeredAt": reg, "previousEnd": prev, "commitment": commit, "freeAtCommitment": name_free_at(Some(&k(reg + 525_600, *reg, *prev)), &c, *commit, 5001) })).collect();
    json!({ "about": "`taken`: nameCommitHeight 1000, nameGraceBlocks 10080. `free`: judged at height 5001.", "price": price, "commitment": commits, "taken": taken, "free": free })
}

// ---------------------------------------------------------------- scores and payouts
fn score_updates() -> Value {
    let p = key("prober-1");
    let run = |start: &str, rules: Value, results: &[bool]| {
        let c = config(&merged(rules, json!({ "probers": [p.address] })), 1);
        let mut d = State::empty();
        d.height = 1;
        let steps: Vec<Value> = results.iter().enumerate().map(|(i, good)| { assert_eq!(apply_tx(&mut d, &probe(&p, &node(1), "mesaj", *good, i as i64), &c), None); json!([good, bits(d.score["mesaj"][&node(1)])]) }).collect();
        json!({ "start": start, "goodAndScoreAfter": steps })
    };
    let r = [true, true, true, true, false, false, true, false, true, true, true, true, true, true, true, true, true, true, true, true, false, false, false, false, false, false, false];
    // the lower median, and a prober that has not reported the node
    let all = ["prober-1", "prober-2", "prober-3"];
    let median: Vec<Value> = [(vec![0.9, 0.2, 0.7], 3), (vec![0.9, 0.2], 3), (vec![0.9], 3), (vec![0.9, 0.2], 2), (vec![0.9], 2), (vec![0.9], 1)].into_iter().map(|(values, allowed)| {
        let c = config(&json!({ "scoreHeight": 1, "proberSetHeight": 1, "probers": all[..allowed].iter().map(|n| addr(n)).collect::<Vec<_>>() }), 1);
        let mut d = State::empty();
        d.height = 1;
        for (i, v) in values.iter().enumerate() { d.prober_score.entry("mesaj").or_default().entry(node(1)).or_default().insert(addr(all[i]), *v); }
        json!({ "allowedProbers": allowed, "values": values.iter().map(|v| bits(*v)).collect::<Vec<_>>(), "effective": bits(scores(&d, &c, "mesaj")[&node(1)]) })
    }).collect();
    json!({ "about": "Scores as the 64 bits of the double, sign first.", "updates": [run("0.7 (below scoreHeight)", json!({}), &r[..8]), run("0.5 (from scoreHeight on)", json!({ "scoreHeight": 1 }), &r)], "threshold": bits(chain::THRESHOLD), "median": median })
}
fn payouts() -> Value {
    let c = config(&json!({ "scoreHeight": 1 }), 1);
    let case = |what: &str, height: i64, fees: i64, miner: &str, rows: &[(&str, &[f64])], bound: &[(usize, &str)]| {
        let mut d = State::empty();
        d.height = height - 1;
        for (w, l) in rows { for (i, p) in l.iter().enumerate() { d.score.get_mut(*w).unwrap().insert(node(i), *p); } }
        for (i, a) in bound { d.reward_address.insert(node(*i), addr(a)); }
        let paid = payouts_sorted(&d, &c, height, &addr(miner), fees);
        assert_eq!(paid.iter().map(|x| x.1).sum::<i64>(), reward(height) as i64 + fees);
        let of = |m: &PMap<str, f64>| m.iter().map(|(a, p)| (a.to_string(), json!(bits(*p)))).collect::<Map<_, _>>();
        json!({ "what": what, "height": height, "fees": fees, "miner": addr(miner), "scores": d.score.iter().filter(|(_, m)| !m.is_empty()).map(|(w, m)| (w.to_string(), json!(of(m)))).collect::<Map<_, _>>(),
            "rewardAddresses": d.reward_address.json(), "odeme": paid.into_iter().map(|(a, m)| (a, json!(m))).collect::<Map<_, _>>() })
    };
    // scores as they come from updates, so that their sum depends on its order
    let s = |n: usize| (0..n).fold(0.5, |p, i| p * 0.9 + if i % 5 != 4 { 0.1 } else { 0.0 });
    let l: Vec<f64> = (0..7).map(|i| s(12 + 3 * i)).collect();
    // the scores of nodes 0 to 2, given in the order of their addresses
    let mut order = [0usize, 1, 2];
    order.sort_by_key(|i| node(*i));
    let by_address = |l: [f64; 3]| { let mut o = [0.0; 3]; for (p, i) in l.into_iter().zip(order) { o[i] = p; } o };
    let cases = vec![
        case("summed from the last address on, two shares would be one unit larger or smaller", 10, 0, "miner", &[("mesaj", &by_address([0.75, 0.85, 0.8]))], &[]),
        case("pool * (score / sum) instead of pool * score / sum would give one unit less", 10, 0, "miner", &[("mesaj", &by_address([0.7, 0.95, 0.85]))], &[]),
        case("nobody has a score", 1, 0, "miner", &[], &[]),
        case("several nodes in every kind", 10, 300_000, "miner", &[("mesaj", &l), ("site", &l[1..6]), ("mail", &l[2..5]), ("isim", &l[..2])], &[]),
        case("scores at and below the threshold", 10, 0, "miner", &[("mesaj", &[0.6, 0.599_999_999_999_999_9, 0.7]), ("site", &[0.1])], &[]),
        case("two nodes and the miner with one reward address", 10, 0, "carol", &[("mesaj", &l[..3]), ("isim", &l[..3])], &[(0, "carol"), (2, "carol"), (1, "bob")]),
    ];
    let rewards: Vec<Value> = [1, 2_102_399, 2_102_400, 4_204_799, 4_204_800, 6_307_200, 8_409_599, 8_409_600, 100_000_000].iter().map(|h| json!([h, reward(*h) as i64])).collect();
    json!({ "about": "`odeme` in the order in which the payouts are computed. `reward`: height and units.", "reward": rewards, "cases": cases })
}

// ---------------------------------------------------------------- blocks and proof of work
fn plain_block(extra: Value) -> Value {
    let a = key("alice");
    merged(json!({ "yukseklik": 7, "onceki": fake_hash(6), "kazan": addr("miner"), "zorluk": 16, "txler": [pay(&a, &addr("bob"), UNIT, MIN_FEE, 0), register(&a, "alice", 1, None)], "odeme": { addr("miner"): 500_100_000 }, "nonce": 12345 }), extra)
}
fn block_hashes() -> Value {
    let voted = fin::vote_record(&vote(&key("member-1"), "0", &Checkpoint::new(5, &fake_hash(5)), &Checkpoint::new(6, &fake_hash(6))));
    // written here a second time, from the specification
    let hashed = |b: &Value, records: bool| {
        let mut m = Map::new();
        for (to, from) in [("y", "yukseklik"), ("o", "onceki"), ("k", "kazan"), ("n", "nonce"), ("z", "zorluk")] { if let Some(v) = b.get(from) { m.insert(to.into(), v.clone()); } }
        m.insert("t".into(), b["txler"].as_array().map(|l| l.iter().map(|t| t["imza"].clone()).collect::<Vec<_>>()).unwrap_or_default().into());
        if let Some(v) = b.get("odeme") { m.insert("d".into(), v.clone()); }
        for (to, from) in [("s", "zaman"), ("i", "is")] { if let Some(v) = b.get(from) { m.insert(to.into(), v.clone()); } }
        if records { if let Some(v) = b.get("oylar") { m.insert("v".into(), v.clone()); } }
        Value::Object(m).to_string()
    };
    let without = |l: &[&str]| { let mut b = plain_block(json!({})); for k in l { b.as_object_mut().unwrap().remove(*k); } b };
    let timed = json!({ "zaman": 1_700_000_000_000i64, "is": 4096 });
    let with_votes = merged(timed.clone(), json!({ "oylar": [voted] }));
    let cases: Vec<Value> = [("without time", plain_block(json!({})), true), ("with time", plain_block(timed), true), ("with finality records, from finalityV2Height on", plain_block(with_votes.clone()), true),
        ("the same block where finality v2 is off: the field is outside the hash", plain_block(with_votes), false),
        ("fields that are missing: only t is always there", without(&["kazan", "txler", "odeme", "nonce"]), true), ("fields that are null, and a transaction without a signature", plain_block(json!({ "kazan": null, "odeme": null, "txler": [{ "tur": "para" }, 5] })), true)].into_iter().map(|(what, b, v2)| {
        let hash = if v2 { block_hash(&b) } else { block_hash_legacy(&b) };
        let text = hashed(&b, v2);
        assert_eq!(sha(&text), hash);
        let whole = merged(b, json!({ "hash": hash }));
        json!({ "what": what, "hashedText": text, "hash": hash, "sizeInBytes": whole.to_string().len(), "block": whole })
    }).collect();
    let root: Vec<Value> = ["vectors", "testnet-1"].iter().map(|n| json!({ "network": n, "root": chain::root_hash(Some(n)) })).collect();
    let (half, third) = ("80".to_string() + &"00".repeat(31), "55".repeat(32));
    let targets: Vec<Value> = [(half.clone(), 1), (half, 2), ("7f".to_string() + &"ff".repeat(31), 2), ("00000001".to_string() + &"00".repeat(28), 1i64 << 32), ("00000000".to_string() + &"ff".repeat(28), 1i64 << 32), (third.clone(), 3), (third[..63].to_string() + "6", 3)]
        .iter().map(|(h, w)| json!({ "hash": h, "is": w, "enough": chain::work_enough(h, *w) })).collect();
    json!({ "about": "The blocks are not valid blocks of a chain; they show the hashed text. `sha256Work`: hash x is < 2^256.", "unnamedRoot": chain::root_hash(None), "roots": root, "blocks": cases, "sha256Work": targets })
}
fn randomx() -> Value {
    let b = plain_block(json!({ "zaman": 1_700_000_000_000i64, "is": 4096 }));
    let bytes = |s: String| -> [u8; 32] { hex::decode(s).unwrap().try_into().unwrap() };
    let (first, later) = (bytes(sha("JJ RandomX tohum 0")), bytes(fake_hash(2048)));
    let mut cases = Vec::new();
    for (version, k) in [(1, first), (1, later), (2, first), (2, later)] {
        let mut m = Light::new_(&k, version == 2).expect("256 MB");
        let n = 0x0102_0304u32;
        let blob = rx_blob_with(&b, version == 2, n, true);
        let h = m.hash_(&blob);
        let value = if version == 2 { commitment(&blob, &h) } else { h };
        // the largest work this value is enough for, found with the rule itself
        let (mut lo, mut hi) = (1i64, 1i64 << 52);
        while lo < hi { let mid = lo + (hi - lo + 1) / 2; if rx_enough(&value, mid) { lo = mid; } else { hi = mid - 1; } }
        cases.push(json!({ "randomxVersion": version, "key": hex::encode(k), "nonce": n, "blob": hex::encode(blob), "randomxHash": hex::encode(h), "value": hex::encode(value), "enoughForWorkUpTo": lo }));
    }
    let heights = |epoch: i64, lag: i64, l: &[i64]| { let z = Chain::new_(config(&json!({ "timedHeight": 1, "randomxHeight": 1, "randomxEpoch": epoch, "randomxLag": lag }), 1)); json!({ "randomxEpoch": epoch, "randomxLag": lag, "heightAndSeedHeight": l.iter().map(|h| json!([h, z.rx_seed_height(*h)])).collect::<Vec<_>>() }) };
    json!({ "about": "One block, with nonce 16909060, under two keys and in both versions. `blob` is what RandomX hashes; its bytes 7 to 38 are `blockDigest`.",
        "block": b, "blockDigest": hex::encode(&rx_blob_with(&b, false, 0, true)[7..39]), "cases": cases,
        "seed": [heights(2048, 64, &[1, 2048, 2112, 2113, 4160, 4161, 6208, 6209]), heights(2, 1, &[1, 2, 3, 4, 5, 6, 7])] })
}
fn difficulty() -> Value {
    let mut out = Vec::new();
    for (what, window, times) in [("window 20", 20usize, vec![60_000i64; 6]), ("window 4, uneven times", 4, vec![60_000, 1, 1, 1, 1, 1, 500_000, 600_000, 900_000, 61_234, 59_999, 1_234, 60_000]), ("window 2: never enough blocks", 2, vec![60_000; 5])] {
        let mut n = Net::new(json!({ "timedHeight": 2, "blockTime": 60_000, "window": window, "initialWork": 100 }), 1);
        let mut time = 1_000_000;
        n.block("miner", vec![], None);
        let mut rows = Vec::new();
        for dt in times { time += dt; n.time = time; let b = n.block("miner", vec![], None); rows.push(json!([b["yukseklik"], time, b["is"]])); }
        out.push(json!({ "what": what, "window": window, "blockTime": 60_000, "initialWork": 100, "timedHeight": 2, "blocks": rows }));
    }
    json!({ "about": "Each row of `blocks`: height, `zaman`, the `is` that the block needs.", "chains": out })
}

// ---------------------------------------------------------------- finality, bonds, probers
fn finality() -> Value {
    let (s, t, u) = (Checkpoint::new(5, &fake_hash(5)), Checkpoint::new(6, &fake_hash(6)), Checkpoint::new(6, &fake_hash(60)));
    let m = key("member-1");
    let root = chain::root_hash(Some("vectors"));
    let (v, w) = (vote(&m, &root, &s, &t), vote(&m, &root, &s, &u));
    let parse: Vec<Value> = [v.text(), vote(&m, "0", &Checkpoint::new(0, "0"), &t).text(), format!("kilit2|{}|06|{}|5|{}", root, t.hash, s.hash), format!("kilit2|{}|5|{}|5|{}", root, t.hash, s.hash), format!("kilit2|{}|6|{}|5|0", root, t.hash), format!("kilit2|{}|6|{}|5|{}|", root, t.hash, s.hash), format!("kilit2|{}|6|{}|5|{}", root, t.hash.to_uppercase(), s.hash)]
        .iter().map(|x| json!({ "text": x, "isAVote": Link::parse(x).is_some() })).collect();
    let l = |hs: i64, ht: i64, x: usize| Link::new("0", Checkpoint::new(hs, &fake_hash(hs as usize)), Checkpoint::new(ht, &fake_hash(x)));
    let pairs: Vec<Value> = [(l(1, 4, 4), l(1, 4, 40)), (l(1, 4, 4), l(2, 4, 4)), (l(1, 4, 4), l(1, 4, 4)), (l(1, 6, 6), l(2, 5, 5)), (l(1, 6, 6), l(1, 5, 5)), (l(1, 6, 6), l(2, 7, 7)), (l(1, 3, 3), l(3, 5, 5))].iter()
        .map(|(a, b)| json!({ "sourcesAndTargets": [[a.source.height, a.target.height], [b.source.height, b.target.height]], "sameTargetBlock": a.target == b.target, "slashable": fin::is_slashable(a, b) })).collect();
    let c = config(&json!({ "finalityV2Height": 100, "strictBlockHeight": 100, "finalityV2Start": { "height": 90, "hash": fake_hash(90) } }), 1);
    let r = Rules::at(&c, 100);
    let epochs: Vec<Value> = [90, 100, 819, 820, 1539, 1540, 2260].iter().map(|h| json!([h, r.epoch(*h), r.snapshot(r.epoch(*h), 90)])).collect();
    let who: Vec<String> = (0..6).map(node).collect();
    let mut ranks: Vec<(String, usize)> = who.iter().enumerate().map(|(i, a)| (fin::change_rank(&s.hash, a), i)).collect();
    ranks.sort();
    let set = |l: &[usize]| MemberSet::of(l.iter().map(|i| node(*i)));
    let names = |m: &MemberSet| who.iter().enumerate().filter(|(_, a)| m.contains(a)).map(|(i, _)| i).collect::<Vec<_>>();
    let changes: Vec<Value> = [(vec![0, 1, 2], vec![0, 1, 2, 3, 4, 5]), (vec![0, 1, 2, 3], vec![4, 5]), (vec![0, 1, 2, 3, 4, 5], vec![0])].into_iter().map(|(p, w)| json!({ "previous": p, "wanted": w, "limit": fin::change_limit(p.len(), &r), "next": names(&fin::next_epoch_set(&set(&p), &set(&w), &s.hash, &r)) })).collect();
    let limits: Vec<Value> = [0, 3, 4, 7, 8, 11, 12, 100].iter().map(|n| json!([n, fin::change_limit(*n, &r)])).collect();
    // once bonds are required: joiners by the height of their bond, members without one leave whatever the limit
    let locked: BTreeMap<String, i64> = [(0, 5), (1, 5), (2, 5), (4, 9), (5, 8)].iter().map(|(i, h)| (node(*i), *h)).collect();
    let bonded = fin::next_bonded_set(&set(&[0, 1, 2, 3]), &set(&[0, 1, 2, 4, 5]), &locked, &s.hash, &r);
    let passes: Vec<Value> = [(3usize, 2usize), (3, 3), (4, 2), (4, 3), (5, 3), (5, 4), (6, 4), (6, 5)].iter().map(|(n, v)| json!({ "members": n, "votes": v, "enough": set(&(0..*n).collect::<Vec<_>>()).supermajority(&(0..*v).map(node).collect()) })).collect();
    json!({ "about": "Votes, evidence, epochs and changes of member sets. `heightEpochSnapshot`: H 100, start checkpoint 90, E 720. `ranks`: rank and index in `identities`, lowest first. `changes` (finalityChangeBps 2500, finalityChangeMin 1) and `bondedChange` name identities by index.",
        "v1": { "text": format!("kilit|{}", t.hash), "voter": m.address, "signature": m.sign_(format!("kilit|{}", t.hash).as_bytes()) },
        "vote": { "root": root, "text": v.text(), "record": fin::vote_record(&v).to_string(), "evidence": fin::evidence_record(&Evidence { first: v, second: w }).to_string() },
        "parse": parse, "slashable": pairs, "heightEpochSnapshot": epochs, "identities": who, "snapshotHash": s.hash, "ranks": ranks, "setSizeAndChangeLimit": limits, "changes": changes,
        "bondedChange": { "previous": [0, 1, 2, 3], "wanted": [0, 1, 2, 4, 5], "bondHeights": { "0": 5, "1": 5, "2": 5, "4": 9, "5": 8 }, "next": names(&bonded) }, "supermajority": passes })
}
fn bonds() -> Value {
    let rules = |values: Value| { let c = config(&json!({ "finalityV2Height": 1, "strictBlockHeight": 1, "bondHeight": 1000, "params": [{ "height": 0, "values": values }] }), 1); BondRules::at(&c, 1000).unwrap() };
    let slash: Vec<Value> = [(1_000_000_000i64, 5000, 500), (1_000_000_001, 5000, 500), (3, 5000, 5000), (1, 1, 5000), (999_999_999, 3333, 777), (7, 10_000, 0)].iter().map(|(amount, bps, reward)| {
        let r = rules(json!({ "bondSlashBps": bps, "bondSlashRewardBps": reward }));
        let mut b = Bonds::default();
        b.bond("x", *amount, 1000).unwrap();
        let s = b.slash("x", 1500, &r).unwrap();
        let Bond { amount: left, until, .. } = b.get("x").unwrap().clone();
        json!({ "bond": amount, "bondSlashBps": bps, "bondSlashRewardBps": reward, "toMiner": s.reward, "burned": s.burned, "left": left, "returnsAt": until })
    }).collect();
    let r = rules(json!({ "bondAmount": 1 }));
    let grace: Vec<Value> = [(1440, 9usize), (2439, 9), (2440, 2), (2440, 3), (6759, 2), (6760, 0)].iter().map(|(h, n)| json!({ "snapshot": h, "bondedCandidates": n, "graceEnds": r.grace_ends(*h, 720, *n, 3) })).collect();
    json!({ "about": "`slash`: in the block at height 1500, bondUnbondBlocks 2880. `grace`: bondHeight 1000, finalityEpochBlocks 720, bondGraceEpochs 2, bondGraceMax 8, finalityMinMembers 3.", "slash": slash, "grace": grace })
}
fn prober_records() -> Value {
    let list = vec![node(1), node(2), node(3)];
    let bytes: Vec<Value> = [0x92u8, 0x00, 0xaa, 0x55, 0x80, 0x01].iter().map(|b| json!({ "byte": format!("{:02x}", b), "mesaj": probes::result(*b, 0), "site": probes::result(*b, 1), "mail": probes::result(*b, 2), "isim": probes::result(*b, 3) })).collect();
    let (good, bad) = (record(&key("prober-1"), &list, "8092", &[(node(4), 0x40)], 3), record(&key("prober-1"), &list, "809200", &[(node(4), 0x40)], 3));
    let valid = |t: &Value| probes::parse(t.as_object().unwrap(), false, 12_000).is_some();
    assert!(valid(&good) && !valid(&bad));
    json!({ "about": "`bytes`: true good, false failed, null not tested. chain-probers.json has records in blocks.", "list": list, "digestText": format!("JJ dugum listesi|{}", list.concat()), "digest": probes::list_digest(list.iter()), "emptyListDigest": probes::list_digest(std::iter::empty::<&str>()), "bytes": bytes,
        "record": good.to_string(), "invalidBecauseOfTheLastByte": bad.to_string(), "sizeLimitFor5000Nodes": probes::size_limit(5000) })
}

// ---------------------------------------------------------------- small chains
/// a chain, and what was given to it
struct Net { z: Chain, rules: Value, difficulty: i64, time: i64, steps: Vec<Value> }
impl Net {
    fn new(rules: Value, difficulty: i64) -> Net { Net { z: Chain::new_(config(&rules, difficulty)), rules, difficulty, time: 1_700_000_000_000, steps: Vec::new() } }
    fn tip(&self) -> String { self.z.tip.clone() }
    /// a block on `parent`; `tweak` changes it before the proof of work is searched
    fn make(&self, parent: &str, miner: &str, txs: Vec<Value>, records: Option<Vec<Value>>, tweak: impl FnOnce(&mut Value)) -> Value {
        let height = self.z.height_at(parent) + 1;
        let fees: i64 = txs.iter().map(tx_fee).sum();
        let paid: Map<String, Value> = payouts_sorted(&self.z.states[parent], &self.z.config, height, &addr(miner), fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
        let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": addr(miner), "zorluk": self.difficulty, "txler": txs, "odeme": paid, "nonce": 0 });
        if let Some(r) = records { b["oylar"] = json!(r); }
        if self.z.timed(height) { b["zaman"] = json!(self.time); b["is"] = json!(self.z.next_work(parent) as i64); }
        tweak(&mut b);
        let work = b.get("is").and_then(|v| v.as_i64());
        if self.z.rx_on(height) { self.z.rx_find(&mut b, work.unwrap(), 0, 1 << 32).unwrap(); } else { find_work(&mut b, work, self.difficulty, 0, u64::MAX).unwrap(); }
        b
    }
    /// gives a block to the chain and writes down what comes of it ("ok" or the error)
    fn give(&mut self, b: &Value, clock: Option<i64>, note: &str) -> &'static str {
        let r = self.z.add_block(b, clock.unwrap_or(i64::MAX)).err().unwrap_or("ok");
        let mut step = json!({ "block": b, "result": r });
        if !note.is_empty() { step["note"] = json!(note); }
        if let Some(c) = clock { step["clock"] = json!(c); }
        if r == "ok" { step["tip"] = json!(self.z.tip); if matches!(self.z.v2_choice(), Some(Err(_))) { step["halted"] = json!(true); } step["state"] = dump(&self.z, b["hash"].as_str().unwrap()); }
        self.steps.push(step);
        r
    }
    /// the next block on the tip; the one after it comes one block time later
    fn noted(&mut self, miner: &str, txs: Vec<Value>, records: Option<Vec<Value>>, note: &str) -> Value {
        let b = self.make(&self.tip(), miner, txs, records, |_| {});
        assert_eq!(self.give(&b, None, note), "ok", "block {} {}", b["yukseklik"], note);
        self.time += 60_000;
        b
    }
    fn block(&mut self, miner: &str, txs: Vec<Value>, records: Option<Vec<Value>>) -> Value { self.noted(miner, txs, records, "") }
    /// a block on the tip that must be refused
    fn refused(&mut self, why: &str, note: &str, txs: Vec<Value>, records: Option<Vec<Value>>, tweak: impl FnOnce(&mut Value)) {
        let b = self.make(&self.tip(), "miner", txs, records, tweak);
        assert_eq!(self.give(&b, None, note), why, "{}", note);
    }
    /// a block on the tip whose time is `by` ms ahead of the clock
    fn ahead(&mut self, by: i64, note: &str) {
        let b = self.make(&self.tip(), "miner", vec![], None, |_| {});
        assert_eq!(self.give(&b, Some(self.time - by), note), "time-ahead");
    }
    fn file(self, about: &str) -> Value { json!({ "about": about, "rules": self.rules, "difficulty": self.difficulty, "root": self.z.root, "steps": self.steps }) }
}
/// The state after a block. Addresses are written as `@name` and `@node-<n>`; empty parts are left out.
fn dump(z: &Chain, hash: &str) -> Value {
    let d = &z.states[hash];
    let mut o = Map::new();
    o.insert("height".into(), json!(z.height_at(hash)));
    o.insert("totalWork".into(), { let w = z.work_at(hash); if w.fract() == 0.0 { json!(w as i64) } else { json!(w) } });
    o.insert("supply".into(), json!(d.supply));
    let mut put = |k: &str, v: Map<String, Value>| if !v.is_empty() { o.insert(k.into(), Value::Object(v)); };
    fn numbers<A: ToString>(m: impl Iterator<Item = (A, f64)>) -> Value { json!(m.map(|(a, p)| (a.to_string(), json!(bits(p)))).collect::<Map<_, _>>()) }
    put("balances", d.balance.iter().map(|(a, m)| (a.to_string(), json!(m))).collect());
    put("sequence", d.seq.iter().map(|(a, m)| (a.to_string(), json!(m))).collect());
    put("rewardAddresses", d.reward_address.iter().map(|(a, m)| (a.to_string(), json!(m))).collect());
    put("names", d.names.iter().map(|(n, k)| (n.to_string(), json!({ "owner": k.owner, "expiry": k.expiry, "registeredAt": k.reg, "previousEnd": k.prev_end }))).collect());
    put("commitments", d.commits.iter().map(|((a, h), c)| (format!("{} {}", a, h), json!({ "height": c.height, "deposit": c.deposit, "used": c.used }))).collect());
    put("scores", chain::all_scores(d, &z.config).iter().filter(|(_, m)| !m.is_empty()).map(|(w, m)| (w.clone(), numbers(m.iter().map(|(a, p)| (a, *p))))).collect());
    put("scoresOfProbers", d.prober_score.iter().filter(|(_, m)| !m.is_empty()).map(|(w, m)| (w.to_string(), json!(m.iter().map(|(a, c)| (a.to_string(), numbers(c.iter().map(|(q, p)| (q, *p))))).collect::<Map<_, _>>()))).collect());
    put("lists", d.probe_lists.iter().map(|(p, l)| (p.to_string(), json!({ "firstRecord": l.first, "records": l.records, "nodeHeightRecord": l.nodes.iter().map(|x| json!([&*x.node, x.height, x.record])).collect::<Vec<_>>() }))).collect());
    put("bonds", d.bonds.0.iter().map(|(a, b)| (a.to_string(), json!({ "amount": b.amount, "since": b.since, "returnsAt": b.until }))).collect());
    put("swaps", d.swaps.iter().map(|(i, l)| (i.to_string(), json!({ "from": l.from, "to": l.to, "amount": l.amount, "hash": l.hash, "height": l.height, "time": l.time, "returns": l.returns }))).collect());
    if let Some(f) = &d.finality {
        o.insert("finality".into(), json!({ "justified": f.branch.justified().iter().map(|c| c.height).collect::<Vec<_>>(), "final": f.branch.marks().iter().map(|(h, m)| json!([h, if m.recovery { "RECOVERY" } else { "normal" }, m.decided_at])).collect::<Vec<_>>(),
            "excluded": f.branch.excluded(), "setOfEpochs0And1": f.sets.init.0, "setsOfLaterEpochs": f.sets.sets.iter().map(|(e, m)| (e.to_string(), json!(m.0))).collect::<Map<_, _>>(), "bondsRequiredFrom": f.sets.bonded_from }));
    }
    let mut text = Value::Object(o).to_string();
    for n in NAMES { text = text.replace(&addr(n), &format!("@{}", n)); }
    for n in 0..10 { text = text.replace(&node(n), &format!("@node-{}", n)); }
    serde_json::from_str(&text).unwrap()
}

fn chain_basic() -> Value {
    let p = key("prober-1");
    let (m, a, b) = (key("miner"), key("alice"), key("bob"));
    let mut n = Net::new(json!({ "probers": [p.address], "timedHeight": 5, "blockTime": 60_000, "window": 4, "initialWork": 4, "scoreHeight": 7, "feeHeight": 9, "transferHeight": 9, "timeHeight": 11 }), 2);
    // exactly two zero bits, where the block states 2.5
    let mut first = n.make(&n.tip(), "miner", vec![], None, |_| {});
    first["zorluk"] = json!(2.5);
    for k in 0u64.. { first["nonce"] = json!(k); let h = block_hash(&first); if u8::from_str_radix(&h[..2], 16).unwrap().leading_zeros() == 2 { first["hash"] = json!(h); break; } }
    assert_eq!(n.give(&first, None, "two zero bits are enough for a stated 2.5, which counts as 2^2.5 in the total work"), "ok");
    n.time += 60_000;
    n.noted("miner", vec![probe(&p, &node(1), "mesaj", true, 0), probe(&p, &node(1), "site", false, 1), probe(&p, &node(2), "mesaj", true, 2), changed(&m, &pay(&m, "", 1, 0, 0), "al", None)], None, "below feeHeight a payment without a recipient goes to the balance `undefined`");
    let fork = n.tip();
    n.noted("miner", vec![pay(&m, &a.address, 3 * UNIT, 0, 1)], None, "the scores of block 2 take part in the reward from here on");
    let tie = n.make(&fork, "other-miner", vec![], None, |_| {});
    assert_eq!(n.give(&tie, None, "a second block at height 3 with the same work: the tip stays"), "ok");
    let next = n.make(tie["hash"].as_str().unwrap(), "other-miner", vec![pay(&m, &a.address, 4 * UNIT, 0, 1)], None, |_| {});
    assert_eq!(n.give(&next, None, "this branch has more work now: the tip changes"), "ok");
    assert_eq!(n.z.tip, next["hash"].as_str().unwrap());
    n.refused("payouts", "the miner takes one unit too much", vec![], None, |b| { let x = b["odeme"][addr("miner")].as_i64().unwrap(); b["odeme"][addr("miner")] = json!(x + 1); });
    n.block("miner", vec![], None);
    n.refused("time-behind", "the time of the parent", vec![], None, |b| { b["zaman"] = json!(b["zaman"].as_i64().unwrap() - 60_000); });
    n.refused("bad-pow", "`is` is not the required work", vec![], None, |b| { b["is"] = json!(b["is"].as_i64().unwrap() + 1); });
    n.ahead(7_200_001, "more than two hours ahead of the clock");
    n.block("miner", vec![probe(&p, &node(3), "mesaj", true, 3), probe(&p, &a.address, "mesaj", true, 4)], None);
    n.block("miner", vec![probe(&p, &node(4), "mesaj", true, 5), probe(&p, &node(3), "mesaj", false, 6)], None);
    n.time += 400_000;
    n.block("miner", vec![], None);
    n.refused("tx-fee", "fee 0 from feeHeight on", vec![pay(&a, &b.address, 1, 0, 0)], None, |_| {});
    n.noted("bob", vec![pay(&a, &b.address, UNIT, 2 * MIN_FEE, 0), register(&a, "alice", 1, None)], None, "the price of the name is burned, the fee goes to the miner");
    let have = n.z.state().balance[&m.address];
    n.refused("tx-balance", "a miner cannot spend the reward of the same block", vec![pay(&m, &a.address, have, MIN_FEE, 2)], None, |_| {});
    n.noted("miner", vec![give_name(&a, "alice", &b.address, 2), register(&b, "alice", 0, None), bind_like(&a, 3)], None, "alice, who has a share, sets a reward address: this block still pays alice, the next one carol");
    n.ahead(180_001, "from timeHeight on: more than futureLimit ahead");
    n.block("miner", vec![], None);
    n.block("miner", vec![], None);
    n.file("From blocks without time to timed blocks, fees and name transfers: scores, shares, a tie and a change of branch.")
}
fn bind_like(a: &Account, seq: i64) -> Value { bind(a, &addr("carol"), seq) }
fn chain_names() -> Value {
    let (m, a, b, c) = (key("miner"), key("alice"), key("bob"), key("carol"));
    let net = |who: &Account, t: Value| named(who, &t, "vectors");
    let mut n = Net::new(json!({ "timedHeight": 1, "blockTime": 60_000, "window": 20, "initialWork": 2, "scoreHeight": 1, "feeHeight": 1, "transferHeight": 1, "timeHeight": 1, "network": "vectors", "networkSigHeight": 1, "nameCommitHeight": 6, "blockLimitHeight": 1, "strictBlockHeight": 1,
        "params": [{ "height": 0, "values": { "nameCommitMinAge": 1, "nameCommitMaxAge": 3 } }, { "height": 13, "values": { "blockMaxTxs": 1 } }] }), 1);
    for _ in 0..4 { n.block("miner", vec![], None); }
    n.block("miner", vec![net(&m, pay(&m, &a.address, 5 * UNIT, MIN_FEE, 0)), net(&m, pay(&m, &b.address, 5 * UNIT, MIN_FEE, 1)), net(&m, pay(&m, &c.address, 5 * UNIT, MIN_FEE, 2)), net(&m, register(&m, "before", 3, None))], None);
    n.refused("tx-name-commit", "from nameCommitHeight on a registration needs a commitment", vec![net(&a, register(&a, "shared", 0, Some(SALT)))], None, |_| {});
    n.noted("other-miner", vec![net(&a, commit(&a, "shared", SALT, UNIT / 10, 0)), net(&b, commit(&b, "shared", SALT, UNIT / 2, 0)), net(&c, commit(&c, "shared", SALT, UNIT / 10 - 1, 0)), net(&c, commit(&c, "never", SALT, 7, 1))], None, "three commitments to one name, and one that is never revealed");
    n.refused("format", "a field that the hash does not cover", vec![], None, |x| { x["x"] = json!(1); });
    n.refused("tx-deposit-low", "a deposit below a tenth of the price", vec![net(&c, register(&c, "shared", 2, Some(SALT)))], None, |_| {});
    n.noted("other-miner", vec![net(&b, register(&b, "shared", 1, Some(SALT)))], None, "bob is first: half a JJ from the deposit, half from the balance");
    n.noted("other-miner", vec![net(&a, register(&a, "shared", 1, Some(SALT))), net(&c, register(&c, "shared", 2, Some(SALT))), net(&a, commit(&a, "shared", SALT_2, UNIT / 5, 2))], None, "alice lost the race and gets the deposit back; carol lost it too, with a deposit that was too low: it is burned. A new commitment to the name that is taken");
    n.noted("other-miner", vec![net(&a, register(&a, "shared", 3, Some(SALT_2)))], None, "a commitment made while the name was taken: the deposit is burned");
    n.noted("other-miner", vec![net(&b, register(&b, "shared", 2, None)), net(&m, register(&m, "before", 4, None))], None, "plain renewals; the deposit of carol's commitment to the name never is burned at the end of this block");
    n.block("other-miner", vec![net(&b, give_name(&b, "shared", &c.address, 3))], None);
    n.block("other-miner", vec![net(&c, commit(&c, "shared", SALT_2, 0, 3))], None);
    n.refused("too-large", "blockMaxTxs is 1 from height 13 on", vec![net(&m, pay(&m, &a.address, 1, MIN_FEE, 5)), net(&m, pay(&m, &a.address, 1, MIN_FEE, 6))], None, |_| {});
    n.noted("other-miner", vec![net(&c, register(&c, "shared", 4, Some(SALT_2)))], None, "a renewal through a commitment, by the owner: the least deposit is not asked for");
    n.block("other-miner", vec![net(&m, pay(&m, &a.address, 1, MIN_FEE, 5))], None);
    n.file("Names with commitments on a named network with the strict block form, block limits and a parameter change.")
}
fn chain_swaps() -> Value {
    const M: i64 = 60_000;
    let (m, a, b, c) = (key("miner"), key("alice"), key("bob"), key("carol"));
    let mut n = Net::new(json!({ "timedHeight": 1, "blockTime": 60_000, "window": 20, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": 4,
        "params": [{ "height": 0, "values": { "swapMin": 1_000_000, "swapMinBlocks": 1, "swapMaxBlocks": 40, "swapMaxTime": 100 * M, "swapReturnsPerBlock": 2 } }, { "height": 21, "values": { "swapMin": UNIT, "swapReturnsPerBlock": 1 } }] }), 1);
    n.block("miner", vec![], None);
    n.block("miner", vec![], None);
    n.refused("tx-kind", "a lock below swapHeight", vec![lock(&m, &a.address, UNIT, &[1; 32], 9, 0, 0)], None, |_| {});
    n.block("miner", vec![pay(&m, &a.address, 2 * UNIT, MIN_FEE, 0)], None);
    let t = n.time;
    let l1 = lock(&m, &b.address, UNIT, &[1; 32], 8, t, 1);
    let l2 = lock(&a, &c.address, UNIT, &[2; 32], 6, t + 5 * M, 0);
    n.noted("miner", vec![l1.clone(), l2.clone()], None, "swapHeight: two locks. The end time of the first one is over at once, the end height of the second one comes first");
    n.refused("tx-swap-secret", "the secret of the other lock", vec![take(&b, &l1, Some(&[2; 32]), MIN_FEE, 0)], None, |_| {});
    n.noted("other-miner", vec![take(&b, &l1, Some(&[1; 32]), 2 * MIN_FEE, 0), pay(&b, &a.address, UNIT / 2, MIN_FEE, 1)], None, "bob had nothing, takes the coins and spends them in the same block; the fee of the claim goes to the miner");
    n.refused("tx-no-swap", "taken already", vec![take(&b, &l1, Some(&[1; 32]), MIN_FEE, 2)], None, |_| {});
    n.noted("miner", vec![], None, "height 6: the second lock is due, its time is not over");
    n.noted("miner", vec![], None, "");
    n.time -= 59_999;
    n.noted("miner", vec![], None, "a block one millisecond after the one before: blocks alone end nothing");
    n.time = t + 5 * M - 1;
    n.noted("miner", vec![], None, "one millisecond before the end time");
    let before_the_end = n.tip();
    n.time = t + 5 * M;
    let last = n.make(&before_the_end, "miner", vec![take(&c, &l2, Some(&[2; 32]), MIN_FEE, 0)], None, |_| {});
    assert_eq!(n.give(&last, None, "the block that ends the lock: the claim in it still counts"), "ok");
    let without = n.make(&before_the_end, "other-miner", vec![], None, |_| {});
    assert_eq!(n.give(&without, None, "the same height without the claim: the coins return to alice"), "ok");
    n.time += M;
    let after = n.make(without["hash"].as_str().unwrap(), "other-miner", vec![], None, |_| {});
    assert_eq!(n.give(&after, None, "this branch has more work: the claim is undone"), "ok");
    assert_eq!(n.tip(), after["hash"].as_str().unwrap());
    n.time += M;
    n.refused("tx-no-swap", "and it is too late for it here", vec![take(&c, &l2, Some(&[2; 32]), MIN_FEE, 0)], None, |_| {});
    let l3 = lock(&a, &c.address, UNIT, &[3; 32], n.z.height_at(&n.tip()) + 9, 0, 1);
    n.block("miner", vec![l3.clone()], None);
    n.refused("tx-fee", "giving back costs exactly minFee", vec![take(&c, &l3, None, 2 * MIN_FEE, 0)], None, |_| {});
    n.noted("miner", vec![take(&c, &l3, None, MIN_FEE, 0)], None, "carol gives the coins back to alice");
    n.noted("miner", vec![lock(&a, &c.address, UNIT, &[4; 32], n.z.height_at(&n.tip()) + 3, 0, 2)], None, "a lock whose end time is over from the start");
    n.block("miner", vec![], None);
    assert_eq!(n.z.state().swaps.total(), UNIT);
    n.noted("miner", vec![], None, "its end height: it becomes due and returns in the same block");
    assert_eq!(n.z.state().swaps.total(), 0);
    // many that end together: two in a block, and from height 21 on one
    let (now, h) = (n.time, n.z.height_at(&n.tip()) + 1);
    let many: Vec<Value> = (0..9).map(|i| lock(&m, &b.address, 1_000_000 + i, &[i as u8; 32], h + 2 + i % 2, now + (4 + i % 3) * M, 2 + i)).collect();
    n.noted("other-miner", many.clone(), None, "nine locks with two end heights and three end times");
    let mut blocks = 0;
    while n.z.state().swaps.total() > 0 {
        blocks += 1;
        let note = match blocks { 2 => "the first end height: two become due", 3 => "two more become due, in the order of end height and id", 6 => "the first end time was reached two blocks ago; what is due returns in the order of end time and id", _ => "" };
        let mut txs = vec![];
        if blocks == 4 {
            assert_eq!(n.z.height_at(&n.tip()), 20);
            n.refused("tx-amount", "swapMin is 1 JJ from this height on", vec![lock(&m, &a.address, UNIT - 1, &[1; 32], 40, 0, 11)], None, |_| {});
            let open = many.iter().filter(|l| n.z.state().swaps.get(&sha(&signed_text(l))).is_some()).last().unwrap();
            let i = open["miktar"].as_i64().unwrap() - 1_000_000;
            txs.push(take(&b, open, Some(&[i as u8; 32]), MIN_FEE, 2));
        }
        n.noted("other-miner", txs, None, if blocks == 4 { "one lock is taken while others wait to become due" } else { note });
    }
    assert!(n.z.height_at(&n.tip()) > 21, "the limit of one has to be used");
    n.file("Locked swaps: claims, the two ends, a branch that undoes a claim, coins given back, and returns that wait behind the limit.")
}
fn chain_probers() -> Value {
    let (p, q, r) = (key("prober-1"), key("prober-2"), key("prober-3"));
    let mut n = Net::new(json!({ "feeHeight": 1, "scoreHeight": 1, "proberSetHeight": 3, "proberRecordHeight": 5, "probers": [p.address, q.address], "proberSchedule": [{ "height": 8, "probers": [p.address, q.address, r.address] }, { "height": 12, "probers": [q.address, r.address] }],
        "params": [{ "height": 0, "values": { "proberNodeIdle": 2, "proberNodeIdleRounds": 2 } }] }), 1);
    n.block("miner", vec![probe(&p, &node(1), "mesaj", true, 0), probe(&q, &node(1), "mesaj", true, 0), probe(&p, &node(2), "isim", true, 1)], None);
    n.block("miner", vec![probe(&q, &node(1), "mesaj", true, 1), probe(&p, &node(1), "mesaj", true, 2)], None);
    n.noted("miner", vec![probe(&p, &node(1), "mesaj", false, 3)], None, "proberSetHeight: every allowed prober starts with the single score, then the result moves only its own");
    n.block("miner", vec![probe(&q, &node(3), "mail", true, 2)], None);
    n.refused("tx-kind", "a single result from proberRecordHeight on", vec![probe(&p, &node(1), "mesaj", true, 4)], None, |_| {});
    let new = |l: &[(usize, u8)]| { let mut v: Vec<(String, u8)> = l.iter().map(|(i, b)| (node(*i), *b)).collect(); v.sort(); v };
    let first = new(&[(1, 0x92), (4, 0x80)]);
    let mut list: Vec<String> = first.iter().map(|x| x.0.clone()).collect();
    n.block("miner", vec![record(&p, &[], "", &first, 4), record(&q, &[], "", &new(&[(1, 0x80)]), 3)], None);
    n.refused("tx-probe-list", "a record for the empty list", vec![record(&p, &[], "", &new(&[(5, 0x80)]), 5)], None, |_| {});
    // prober-1 tests only node 1 from here on
    let node_1 = |l: &[String]| format!("{}80", "00".repeat(l.iter().position(|x| *x == node(1)).unwrap()));
    n.noted("miner", vec![record(&p, &list, &node_1(&list), &new(&[(5, 0x80)]), 5)], None, "a new node gets the next number");
    list.push(node(5));
    n.noted("miner", vec![record(&p, &list, &node_1(&list), &[], 6)], None, "prober-1 gives up node 4 (last result two blocks and two records ago), and its scores for nodes that never were in its list");
    list.retain(|x| *x != node(4));
    n.noted("miner", vec![record(&r, &[], "", &new(&[(1, 0x40)]), 0)], None, "prober-3 joins: before the transactions it gets the effective scores of the block before");
    n.noted("miner", vec![record(&p, &list, &node_1(&list), &[], 7), record(&q, &[node(1)], "80", &[], 4)], None, "prober-1 gives up node 5");
    n.block("miner", vec![], None);
    n.block("miner", vec![record(&r, &[node(1)], "", &new(&[(6, 0xaa)]), 1)], None);
    n.noted("miner", vec![], None, "prober-1 is not allowed any more: its list and scores are gone");
    n.refused("tx-auth", "a record of a prober that left", vec![record(&p, &[], "", &new(&[(1, 0x80)]), 8)], None, |_| {});
    n.block("miner", vec![], None);
    n.file("Single results, one score per prober from height 3, records from height 5, probers that join and leave, nodes that are given up.")
}
fn chain_finality() -> Value {
    let who: Vec<Account> = (1..=6).map(|i| key(&format!("member-{}", i))).collect();
    let (p, m) = (key("prober-1"), key("miner"));
    let mut n = Net::new(json!({ "probers": [p.address], "feeHeight": 1, "stateDepth": 3, "strictBlockHeight": 6, "finalityV2Height": 6, "finalityV2Start": { "height": 4, "hash": "0".repeat(64) }, "bondHeight": 10,
        "params": [{ "height": 0, "values": { "finalityEpochBlocks": 4, "finalityInactivityBlocks": 12, "finalitySpanEpochs": 2, "finalityActivityPerBlock": 2, "bondAmount": UNIT, "bondUnbondBlocks": 16, "bondGraceEpochs": 1, "bondGraceMax": 3 } }] }), 1);
    // everybody but member-5 is scored in block 1; scoreHeight is not set, so one good result gives 0.73
    n.block("miner", [0, 1, 2, 3, 5].iter().enumerate().map(|(s, i)| probe(&p, &who[*i].address, "mesaj", true, s as i64)).collect(), None);
    n.block("miner", vec![], None);
    n.block("miner", who.iter().enumerate().map(|(s, a)| pay(&m, &a.address, UNIT + UNIT / 10, MIN_FEE, s as i64)).collect(), None);
    let start = n.make(&n.tip(), "miner", vec![], None, |_| {});
    // a real network reads this hash from its chain
    n.z.config.finality_v2_start.as_mut().unwrap().1 = start["hash"].as_str().unwrap().into();
    n.rules["finalityV2Start"]["hash"] = start["hash"].clone();
    assert_eq!(n.give(&start, None, "the start checkpoint: its candidates are the set of epochs 0 and 1"), "ok");
    /// the vote of one member for the tip, from the highest justified block
    fn own(n: &Net, a: &Account) -> Vote { let f = n.z.finality_v2_tip().unwrap(); vote(a, &n.z.root, &f.branch.highest_justified(), &f.branch.tip) }
    let of = |n: &Net, l: &[usize]| -> Vec<Value> { l.iter().map(|i| fin::vote_record(&own(n, &who[i - 1]))).collect() };
    let one = |v: Vote| Some(vec![fin::vote_record(&v)]);
    let early = merged(n.make(&n.tip(), "miner", vec![], None, |_| {}), json!({ "oylar": [] }));
    assert_eq!(n.give(&early, None, "the records field below finalityV2Height"), "oylar-height");
    {
        // another block at the height of the start checkpoint: such a branch is never the tip, and ends below H
        let mut at = start["onceki"].as_str().unwrap().to_string();
        for _ in 4..=5 { let x = n.make(&at, "other-miner", vec![], None, |_| {}); assert_eq!(n.give(&x, None, "a branch with another block at the start checkpoint's height"), "ok"); at = x["hash"].as_str().unwrap().into(); }
        let x = n.make(&at, "other-miner", vec![], None, |_| {});
        assert_eq!(n.give(&x, None, "that branch at finalityV2Height"), "v2-start");
    }
    n.block("miner", vec![], None);
    let v = of(&n, &[1]);
    n.refused("oy-target", "a target below finalityV2Height", vec![], Some(v), |_| {});
    n.block("miner", vec![], None);
    let good = own(&n, &who[0]);
    let (s, t) = (good.link.source.clone(), good.link.target.clone());
    n.refused("oy-root", "a vote for another network", vec![], one(vote(&who[0], &fake_hash(0), &s, &t)), |_| {});
    n.refused("oy-source", "a source that is not on the chain", vec![], one(vote(&who[0], "0", &Checkpoint::new(5, &fake_hash(5)), &t)), |_| {});
    let foreign = own(&n, &who[1]).sig;
    n.refused("oy-signature", "somebody else's signature", vec![], one(Vote { sig: foreign, ..good.clone() }), |_| {});
    n.refused("oy-repeat", "the same vote twice", vec![], Some(vec![fin::vote_record(&good), fin::vote_record(&good)]), |_| {});
    let outside = own(&n, &key("carol"));
    n.refused("oy-member", "neither a member nor a candidate", vec![], one(outside), |_| {});
    n.refused("oylar-format", "an empty list of records", vec![], Some(vec![]), |_| {});
    for h in 7..=48i64 {
        if h == 46 {
            // two blocks without votes on 45, then one with votes: less work, but a higher justified block
            let parent = n.tip();
            let x = n.make(&parent, "other-miner", vec![], None, |_| {});
            let votes = of(&n, &[1, 2, 5]);
            let b = n.make(&parent, "miner", vec![], Some(votes), |_| {});
            assert_eq!(n.give(&x, None, "a branch without votes"), "ok");
            let y = n.make(x["hash"].as_str().unwrap(), "other-miner", vec![], None, |_| {});
            assert_eq!(n.give(&y, None, "two blocks of work"), "ok");
            assert_eq!(n.z.tip, y["hash"].as_str().unwrap());
            assert_eq!(n.give(&b, None, "one block of work, with the votes that justify 45: it becomes the tip"), "ok");
            assert_eq!(n.z.tip, b["hash"].as_str().unwrap());
            continue;
        }
        // member-6 never votes; member-5 does as soon as it is a candidate (once per epoch until it is in the set); 3 and 4 until they are out
        let mut l = match h { 7..=25 => vec![1, 2, 3, 4], 26..=29 => vec![1, 2, 3], 32..=40 => vec![], _ => vec![1, 2] };
        if h == 10 || (14..=31).contains(&h) || h >= 41 { l.push(5); }
        let (mut txs, mut records, mut note) = (Vec::new(), of(&n, &l), "");
        match h {
            9 => txs.push(probe(&p, &who[4].address, "mesaj", true, 5)),
            10 => { txs = [0, 1, 2, 3, 5].iter().map(|i| bond(&who[*i], "uye-ol", 0)).collect(); note = "bondHeight: five bonds; member-5 is a candidate now: its vote counts as activity, and it joins the set of epoch 2 at this snapshot"; }
            11 => { n.refused("tx-no-bond", "asked to leave without a bond", vec![bond(&who[4], "uye-cik", 0)], None, |_| {}); txs.push(bond(&who[4], "uye-ol", 0)); }
            13 => {
                let c = key("carol");
                let (x, y) = (own(&n, &c), vote(&c, &n.z.root, &s, &Checkpoint::new(t.height, &fake_hash(2))));
                let late = vote(&c, &n.z.root, &s, &t);
                assert!(x.link != late.link);
                n.refused("kanit-member", "evidence against somebody who makes a bond in the same block: the state before the block counts", vec![pay(&m, &c.address, 2 * UNIT, MIN_FEE, 6), bond(&c, "uye-ol", 0)], Some(vec![fin::evidence_record(&Evidence { first: late, second: y })]), |_| {});
            }
            12 => n.refused("tx-bond-exists", "a second bond", vec![bond(&who[0], "uye-ol", 1)], None, |_| {}),
            14 => note = "the first snapshot with the grace over: from here on sets hold only identities with a bond",
            18 => note = "member-6 has not voted in the 12 blocks up to this snapshot: it is out of the set of epoch 4",
            19 => {
                let a = own(&n, &who[3]);
                let b = vote(&who[3], "0", &a.link.source, &Checkpoint::new(a.link.target.height, &fake_hash(1)));
                n.refused("kanit-not-slashable", "the same vote twice is no evidence", vec![], Some(vec![fin::evidence_record(&Evidence { first: a.clone(), second: a.clone() })]), |_| {});
                records.push(fin::evidence_record(&Evidence { first: a, second: b }));
                note = "evidence against member-4: half of the bond is taken, 5% of that goes to the miner, the rest starts unbonding";
            }
            23 => { txs.push(bond(&who[2], "uye-cik", 1)); note = "member-3 asks to leave: out at the next snapshot (26), so a member up to block 29"; }
            24 => n.refused("tx-bond-unbonding", "asked twice", vec![bond(&who[2], "uye-cik", 2)], None, |_| {}),
            32 => note = "nobody votes in blocks 32 to 40",
            35 => note = "member-4's bond returns (19 + 16)",
            36 => n.refused("tx-bond-excluded", "an identity with evidence against it never bonds again", vec![bond(&who[3], "uye-ol", 1)], None, |_| {}),
            39 => note = "member-3's bond returns (23 + 16)",
            41 => note = "votes again: the link from 30 to 40 spans three epochs, more than finalitySpanEpochs, so only the set of the target's epoch counts",
            42 => note = "40 becomes final, as RECOVERY",
            _ => {}
        }
        n.noted("miner", txs, (!records.is_empty()).then_some(records), note);
        if h == 8 {
            let late = { let f = n.z.finality_v2_tip().unwrap(); vote(&who[5], "0", &f.branch.start, &Checkpoint::new(6, &n.z.ancestor_at(&n.z.tip, 6).unwrap())) };
            n.refused("oy-final", "a target that is final already", vec![], one(late), |_| {});
        }
    }
    let f = n.z.finality_v2_tip().unwrap();
    assert!(f.branch.mark(40).unwrap().recovery && !f.branch.mark(41).unwrap().recovery && f.branch.first_escape.is_some() && f.branch.highest_final().height == 46, "{:?}", f.branch.marks());
    assert_eq!(f.sets.bonded_from, Some(14));
    n.file("Finality v2 with bonds: H = 6, start checkpoint 4, epochs of 4 blocks, bondHeight 10. Links, sets, activity, inactivity, evidence, unbonding, a stall, RECOVERY and the choice between branches.")
}
/// a small random generator with a fixed sequence (xorshift), so that the files are the same at every run
struct Dice(u64);
impl Dice {
    fn below(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 11) as usize % n }
    fn percent(&mut self, n: usize) -> bool { self.below(100) < n }
}
/// A long chain with everything that finality v2 and bonds have, mixed at random: twelve identities whose scores rise and fall, bonds that come and
/// go, votes for the tip and for older blocks from different sources, stretches with few votes or none, evidence, side branches with more and with less work. What a
/// reader gets wrong by one block, one member or one order shows here sooner or later.
fn mixed(seed: u64, blocks: usize) -> (Value, BTreeMap<&'static str, usize>) {
    const E: i64 = 5;
    let mut seen: BTreeMap<&'static str, usize> = BTreeMap::new();
    let who: Vec<Account> = (1..=12).map(|i| key(&format!("member-{}", i))).collect();
    let (p, m) = (key("prober-1"), key("miner"));
    let mut n = Net::new(json!({ "probers": [p.address], "feeHeight": 1, "stateDepth": 4, "strictBlockHeight": 9, "finalityV2Height": 9, "finalityV2Start": { "height": 5, "hash": "0".repeat(64) }, "bondHeight": 34,
        "params": [{ "height": 0, "values": { "finalityEpochBlocks": E, "finalityInactivityBlocks": 2 * E + 2, "finalitySpanEpochs": 2, "finalityActivityPerBlock": 2, "finalityChangeBps": 2000, "bondAmount": UNIT, "bondUnbondBlocks": 4 * E, "bondGraceEpochs": 1, "bondGraceMax": 4 } }] }), 2);
    n.block("miner", who.iter().take(9).enumerate().map(|(s, a)| probe(&p, &a.address, "mesaj", true, s as i64)).collect(), None);
    n.block("miner", vec![], None);
    n.block("miner", who.iter().enumerate().map(|(s, a)| pay(&m, &a.address, UNIT / 2 + UNIT / 10, MIN_FEE, s as i64)).collect(), None);
    n.block("miner", vec![], None);
    let start = n.make(&n.tip(), "miner", vec![], None, |_| {});
    n.z.config.finality_v2_start.as_mut().unwrap().1 = start["hash"].as_str().unwrap().into();
    n.rules["finalityV2Start"]["hash"] = start["hash"].clone();
    assert_eq!(n.give(&start, None, "the start checkpoint"), "ok");
    n.block("miner", who.iter().enumerate().map(|(s, a)| pay(&m, &a.address, UNIT * 6 / 10, MIN_FEE, 12 + s as i64)).collect(), None);
    let (mut d, mut cast, mut tops): (Dice, BTreeMap<usize, Vec<Vote>>, Vec<String>) = (Dice(0x9E37_79B9_7F4A_7C15 ^ seed), BTreeMap::new(), vec![n.tip()]);
    while n.steps.len() < blocks {
        // mostly on the tip, now and then on one of the last blocks, whose state is still there
        let parent = match d.below(9) { 0 => tops[tops.len() - 1 - d.below(tops.len().min(4))].clone(), _ => n.tip() };
        let Some(before) = n.z.states.get(&parent).cloned() else { continue };
        let h = n.z.height_at(&parent) + 1;
        let mut st = (*before).clone();
        st.height = h;
        chain::begin_block(&mut st, &n.z.config);
        // transactions that the state takes
        let mut txs = Vec::new();
        for _ in 0..d.below(5) {
            let i = d.below(who.len());
            let (a, seq) = (&who[i], |st: &State, a: &Account| st.seq.get(&a.address).copied().unwrap_or(0));
            let t = match d.below(8) {
                0..=3 => probe(&p, &a.address, ["mesaj", "mesaj", "site", "mail"][d.below(4)], d.percent(62), seq(&st, &p)),
                4 | 5 => bond(a, "uye-ol", seq(&st, a)),
                6 => bond(a, "uye-cik", seq(&st, a)),
                _ => pay(a, &who[d.below(12)].address, 1 + d.below(5000) as i64, MIN_FEE, seq(&st, a)),
            };
            if apply_tx(&mut st, &t, &n.z.config).is_none() { *seen.entry(match t["tur"].as_str().unwrap() { "uye-ol" => "bond", "uye-cik" => "exit", "deneme" => "probe", _ => "payment" }).or_default() += 1; txs.push(t); }
        }
        // votes: in stretches by almost all, by about half, or by nobody
        let mut records: Vec<Value> = Vec::new();
        if let Some(f) = n.z.finality_v2(&parent).cloned().filter(|_| h > 9) {
            let share = [92, 92, 92, 45, 88, 92, 0, 92, 75][(h as usize / 9) % 9];
            let rules = Rules::at(&n.z.config, h);
            let cand = fin::candidates(&before, &n.z.config);
            let (just, height) = (f.branch.justified(), f.branch.tip.height);
            for (i, a) in who.iter().enumerate() {
                if i == 11 && h % 15 > 4 || !d.percent(share) { continue; }
                let t = if d.percent(12) { let x = height - d.below(3) as i64; if x < 9 { continue; } Checkpoint::new(x, &n.z.ancestor_at(&parent, x).unwrap()) } else { f.branch.tip.clone() };
                let s = if d.percent(8) { just[d.below(just.len())].clone() } else { f.branch.highest_justified() };
                if s.height >= t.height { continue; }
                cast.entry(i).or_default().push(vote(a, &n.z.root, &s, &t));
            }
            let votes: Vec<Vote> = cast.values().flatten().filter(|v| v.link.target.height + 3 > height).cloned().collect();
            let evidence: Vec<Evidence> = if d.percent(7) { fin::find_evidence(cast.values().flatten()) } else { vec![] };
            let (v, e) = f.select(&n.z, &votes, &evidence[..evidence.len().min(1)], &rules, &cand, &|a| before.bonds.holds(a));
            records = v.iter().map(fin::vote_record).chain(e.iter().map(fin::evidence_record)).collect();
            if !e.is_empty() { *seen.entry("evidence").or_default() += 1; }
        }
        let more = d.percent(15) as i64;
        let (miner, old) = (["miner", "other-miner"][d.below(2)], n.tip());
        let b = n.make(&parent, miner, txs, (!records.is_empty()).then_some(records), |_| {});
        // sometimes a block states, and has, twice the work
        let b = if more == 1 { let mut b = b; b["zorluk"] = json!(3); find_work(&mut b, None, 3, 0, u64::MAX).unwrap(); b } else { b };
        assert_eq!(n.give(&b, None, ""), "ok", "block {} of seed {}", h, seed);
        assert!(!matches!(n.z.v2_choice(), Some(Err(_))), "seed {}: the votes of this chain make the node halt", seed);
        // full states make the file large: every fourth block, and whenever the tip moved to another branch
        let moved = n.z.tip != old && n.z.blocks[&n.z.tip].prev.text() != old;
        if moved { *seen.entry("reorg").or_default() += 1; }
        if n.steps.len() % 4 != 0 && !moved && n.steps.len() != blocks { n.steps.last_mut().unwrap().as_object_mut().unwrap().remove("state"); }
        tops.push(b["hash"].as_str().unwrap().into());
    }
    let f = n.z.finality_v2_tip().unwrap();
    for (_, x) in f.branch.marks() { *seen.entry(if x.recovery { "RECOVERY" } else { "final" }).or_default() += 1; }
    if f.branch.first_escape.is_some() { seen.insert("escape", 1); }
    if let Some(h) = f.sets.bonded_from { seen.insert("bonds required from", h as usize); }
    let tip = n.tip();
    let deep = n.z.ancestor_at(&tip, n.z.height_at(&tip) - 12).unwrap();
    let mut b = n.make(&tip, "miner", vec![], None, |_| {});
    let again = |b: &mut Value, n: &Net| { find_work(b, None, n.difficulty, 0, u64::MAX).unwrap(); };
    b["yukseklik"] = json!(n.z.height_at(&tip) + 2);
    again(&mut b, &n);
    assert_eq!(n.give(&b, None, "a height that does not follow the parent's"), "height");
    b["onceki"] = json!(fake_hash(7));
    again(&mut b, &n);
    assert_eq!(n.give(&b, None, "a parent that nobody knows"), "unknown-parent");
    b["onceki"] = json!(deep);
    b["yukseklik"] = json!(n.z.height_at(&deep) + 1);
    again(&mut b, &n);
    assert_eq!(n.give(&b, None, "a parent whose state is no longer kept"), "unknown-parent");
    b["hash"] = json!(fake_hash(8));
    assert_eq!(n.give(&b, None, "a hash that is not the block's"), "hash");
    (n.file("Finality v2 and bonds, mixed at random (a fixed sequence): H = 9, start checkpoint 5, epochs of 5 blocks, bondHeight 34. Steps without `state`: the block is valid, the state is left out to keep the file small."), seen)
}
/// looks for a seed that has everything: cargo test --release --test spec_vectors -- --ignored --nocapture sweep     (JJ_SEEDS=<folder>: writes each chain there)
#[test]
#[ignore]
fn sweep_seeds_of_the_mixed_chain() { for seed in 1..60u64 { match std::panic::catch_unwind(|| mixed(seed, 170)) { Ok((v, x)) => { println!("{seed}: {x:?}"); if let Ok(d) = std::env::var("JJ_SEEDS") { std::fs::write(format!("{}/chain-mixed-{}.json", d, seed), written(&v)).unwrap(); } } Err(_) => println!("{seed}: halts or fails") } } }
/// members 1 to `members`, votes for the tip, and what one can do with them without bonds
struct Voting { n: Net, who: Vec<Account> }
impl Voting {
    fn new(epoch: i64, depth: i64, members: usize, all: usize) -> Voting {
        let who: Vec<Account> = (1..=all).map(|i| key(&format!("member-{}", i))).collect();
        let p = key("prober-1");
        let mut n = Net::new(json!({ "probers": [p.address], "feeHeight": 1, "stateDepth": depth, "strictBlockHeight": 6, "finalityV2Height": 6, "finalityV2Start": { "height": 4, "hash": "0".repeat(64) },
            "params": [{ "height": 0, "values": { "finalityEpochBlocks": epoch, "finalityInactivityBlocks": 4 * epoch, "finalitySpanEpochs": 2, "finalityActivityPerBlock": 2 } }] }), 2);
        n.block("miner", who[..members].iter().enumerate().map(|(s, a)| probe(&p, &a.address, "mesaj", true, s as i64)).collect(), None);
        n.block("miner", vec![], None);
        n.block("miner", vec![], None);
        let start = n.make(&n.tip(), "miner", vec![], None, |_| {});
        n.z.config.finality_v2_start.as_mut().unwrap().1 = start["hash"].as_str().unwrap().into();
        n.rules["finalityV2Start"]["hash"] = start["hash"].clone();
        assert_eq!(n.give(&start, None, "the start checkpoint"), "ok");
        n.block("miner", who[members..].iter().enumerate().map(|(s, a)| probe(&p, &a.address, "mesaj", true, (members + s) as i64)).collect(), None);
        n.block("miner", vec![], None);
        Voting { n, who }
    }
    /// the votes of some members for the block `at`, from the highest justified block of its chain
    fn votes(&self, at: &str, who: &[usize]) -> Vec<Value> {
        let f = self.n.z.finality_v2(at).unwrap();
        who.iter().map(|i| fin::vote_record(&vote(&self.who[i - 1], &self.n.z.root, &f.branch.highest_justified(), &f.branch.tip))).collect()
    }
    /// a block on `parent` with the votes of these members for `parent`
    fn on(&mut self, parent: &str, miner: &str, who: &[usize], want: &str, note: &str) -> String {
        let votes = if who.is_empty() { None } else { Some(self.votes(parent, who)) };
        let b = self.n.make(parent, miner, vec![], votes, |_| {});
        assert_eq!(self.n.give(&b, None, note), want, "{}", note);
        self.n.time += 60_000;
        b["hash"].as_str().unwrap().into()
    }
    /// the vote of everybody for a link between two heights of the tip's chain
    fn link(&self, s: i64, t: i64) -> Vec<Value> {
        let at = |h: i64| Checkpoint::new(h, &self.n.z.ancestor_at(&self.n.z.tip, h).unwrap());
        self.who.iter().map(|a| fin::vote_record(&vote(a, &self.n.z.root, &at(s), &at(t)))).collect()
    }
    fn halted(&self) -> bool { matches!(self.n.z.v2_choice(), Some(Err(_))) }
}
/// the names of the checks for records that chain-finality does not reach
fn chain_records() -> Value {
    let mut v = Voting::new(4, 3, 5, 9);
    let (root, tip) = (v.n.z.root.clone(), v.n.tip());
    let (s, t) = { let f = v.n.z.finality_v2_tip().unwrap(); (f.branch.start.clone(), f.branch.tip.clone()) };
    let other = Checkpoint::new(6, &fake_hash(1));
    let twice = |a: &Account, root: &str| Evidence { first: vote(a, root, &s, &t), second: vote(a, root, &s, &other) };
    let one = |e: &Evidence| Some(vec![fin::evidence_record(e)]);
    let third = v.votes(&tip, &[6, 7, 8]);
    v.n.refused("oy-activity-limit", "three votes of candidates, finalityActivityPerBlock is 2", vec![], Some(third), |_| {});
    let bad = twice(&v.who[3], &fake_hash(0));
    v.n.refused("kanit-root", "evidence from another network", vec![], one(&bad), |_| {});
    let mut bad = twice(&v.who[3], &root);
    bad.second.sig = bad.first.sig.clone();
    v.n.refused("kanit-signature", "evidence whose second signature is the first one again", vec![], one(&bad), |_| {});
    v.n.refused("kanit-member", "evidence against somebody who was never a member", vec![], one(&twice(&key("carol"), &root)), |_| {});
    let tip = v.on(&tip, "miner", &[1, 2, 3, 4, 5, 6], "ok", "the vote of member-6, a candidate, is its one activity vote of this epoch");
    let again = v.votes(&tip, &[6]);
    v.n.refused("oy-activity-repeat", "the second one in the same epoch", vec![], Some(again), |_| {});
    let e = twice(&v.who[3], &root);
    let mut records = v.votes(&tip, &[1, 2, 3, 5]);
    records.push(fin::evidence_record(&e));
    v.n.noted("miner", vec![], Some(records), "evidence against member-4: without a bond it stays a member until a snapshot leaves it out");
    v.n.refused("kanit-repeat", "evidence against the same identity again", vec![], one(&e), |_| {});
    let (mut refused, mut gone) = (false, false);
    let mut sets: BTreeMap<i64, MemberSet> = BTreeMap::new();
    for h in 9..=60 {
        let tip = v.n.tip();
        let f = v.n.z.finality_v2_tip().unwrap().clone();
        sets.extend(f.sets.sets.iter().map(|(e, m)| (*e, (**m).clone())));
        // a source three epochs ago (finalitySpanEpochs is 2), by somebody who was in the set then and is not now
        let (c, at) = ((h - 6) / 4, (h - 6) / 4 * 4 - 12 + 6);
        if !gone && (h - 6) % 4 == 2 && sets.contains_key(&(c - 3)) {
            let now = &sets[&c];
            if let Some(a) = v.who.iter().find(|a| sets[&(c - 3)].contains(&a.address) && !now.contains(&a.address) && !f.branch.excluded().contains(&a.address)) {
                let s = Checkpoint::new(at, &v.n.z.ancestor_at(&tip, at).unwrap());
                let e = Evidence { first: vote(a, &root, &s, &Checkpoint::new(at + 1, &fake_hash(1))), second: vote(a, &root, &s, &Checkpoint::new(at + 1, &fake_hash(2))) };
                v.n.refused("kanit-member", "evidence whose source lies three epochs back, where its signer was a member: that set does not count any more", vec![], one(&e), |_| {});
                gone = true;
            }
        }
        if refused && gone { break; }
        let own = v.votes(&tip, &[4]);
        let b = v.n.make(&tip, "miner", vec![], Some(own.clone()), |_| {});
        let mut test = Chain::new_(v.n.z.config.clone());
        for x in v.n.steps.iter().filter(|x| x["result"] == "ok") { test.add_block(&x["block"], i64::MAX).unwrap(); }
        if !refused && test.add_block(&b, i64::MAX) == Err("oy-excluded") { refused = true; v.n.refused("oy-excluded", "member-4 is in no set any more: its votes are refused also as activity", vec![], Some(own), |_| {}); }
        // exactly two thirds (4 of 6) are not enough
        let who: &[usize] = if h % 4 == 1 { &[1, 2, 3] } else { &[1, 2, 3, 5] };
        v.on(&tip, "miner", who, "ok", "");
    }
    assert!(refused && gone, "{} {}", refused, gone);
    v.n.file("Finality v2 without bonds: the checks of records one by one, and evidence against a member. H = 6, start checkpoint 4, epochs of 4 blocks.")
}
/// two branches with conflicting normal finals
fn chain_halt() -> Value {
    let mut v = Voting::new(8, 7, 5, 5);
    let all = [1, 2, 3, 4, 5];
    let mut tip = v.n.tip();
    tip = v.on(&tip, "miner", &all, "ok", "");
    let mut other = tip.clone();
    for _ in 8..=10 { tip = v.on(&tip, "miner", &all, "ok", ""); }
    for h in 8..=10 {
        assert!(!v.halted());
        other = v.on(&other, "other-miner", &all, "ok", if h == 10 { "the same members made a block final on both branches: the node halts" } else { "another branch, with votes of the same members" });
    }
    assert!(v.halted());
    let child = v.on(&tip, "miner", &all, "ok", "a child of the tip: checked and stored, but the tip stays");
    assert!(v.n.z.tip == tip && v.halted());
    v.on(&other, "other-miner", &all, "ok", "a child on the other branch, the same");
    v.on(&child, "miner", &all, "ok", "");
    assert_eq!(v.n.z.tip, tip);
    v.n.file("Conflicting finals, both normal: the node halts. `halted`: the node is halted after this block.")
}
/// a branch with a RECOVERY final against ours with a normal one; then a fork that is older than W
fn chain_ignored() -> Value {
    let mut v = Voting::new(8, 7, 5, 5);
    let all = [1, 2, 3, 4, 5];
    let mut tip = v.n.tip();
    tip = v.on(&tip, "miner", &all, "ok", "");
    let low = tip.clone();
    for _ in 8..=10 { tip = v.on(&tip, "miner", &all, "ok", ""); }
    let mut other = low.clone();
    let mut last = String::new();
    for h in 8..=40 {
        // the other branch: nobody votes for more than two epochs, then everybody
        let who: &[usize] = if h < 32 { &[] } else { &all };
        last = v.on(&other, "other-miner", who, "ok", if h == 8 { "another branch: much more work, no votes for a long time" } else { "" });
        assert_eq!(v.n.z.tip, tip, "{}", h);
        if v.n.z.is_ignored(&last) { break; }
        other = last.clone();
    }
    assert!(v.n.z.is_ignored(&last) && !v.halted());
    v.n.steps.last_mut().unwrap()["note"] = json!("its first final is RECOVERY, ours is normal: this branch is ignored from now on");
    let x = v.n.make(&last, "other-miner", vec![], None, |_| {});
    assert_eq!(v.n.give(&x, None, "a child on the ignored branch"), "ignored-branch");
    let x = v.n.make(&low, "bob", vec![], None, |_| {});
    for h in 11..=40 {
        // the fork at 7 lies below 8, which block 10 made final: refused as older than W once the tip is more than 16 blocks above 10
        if v.n.z.settled_fork(&low).is_some() { assert_eq!(v.n.give(&x, None, "a fork below a final that was decided more than W = 16 blocks ago"), "settled"); assert!(h > 20); return v.n.file("Conflicting finals, ours normal and the other one RECOVERY: the other branch is ignored and the node goes on. Then a fork older than W = 2E."); }
        tip = v.on(&tip, "miner", &all, "ok", "");
    }
    panic!("never settled");
}
/// late first votes, two rounds in one block, a source below a final, and the depth rule
fn chain_late() -> Value {
    let mut v = Voting::new(8, 7, 5, 5);
    let all = [1, 2, 3, 4, 5];
    let mut tip = v.n.tip();
    let final_height = |v: &Voting| v.n.z.finality_v2_tip().unwrap().branch.highest_final().height;
    let justified = |v: &Voting, h: i64| v.n.z.finality_v2_tip().unwrap().branch.justified().iter().any(|c| c.height == h);
    for _ in 7..=12 { tip = v.on(&tip, "miner", &[], "ok", ""); }
    tip = v.on(&tip, "miner", &all, "ok", "the first votes: from the start checkpoint 4 to 12");
    tip = v.on(&tip, "miner", &all, "ok", "12 is final: normal, for a stall is counted from H = 6, not from the start checkpoint");
    assert!(final_height(&v) == 12 && !v.n.z.finality_v2_tip().unwrap().branch.mark(12).unwrap().recovery);
    v.on(&tip, "miner", &[], "ok", "");
    let mut records = v.link(14, 15);
    records.extend(v.link(13, 14));
    v.n.noted("miner", vec![], Some(records), "votes from 14 to 15 and from 13 to 14 in one block: 14 is justified in the first round, 15 in the second");
    assert!(justified(&v, 15) && final_height(&v) == 14);
    let records = v.link(13, 16);
    v.n.noted("miner", vec![], Some(records), "everybody votes from 13, below the final 14, to 16: the votes are valid, but 16 is not justified");
    assert!(!justified(&v, 16) && v.n.tip() != tip);
    tip = v.n.tip();
    let fork = v.n.z.ancestor_at(&tip, 16).unwrap();
    let mut other = fork;
    for _ in 18..=19 { tip = v.on(&tip, "miner", &[], "ok", ""); }
    for h in 17..=24 {
        other = v.on(&other, "other-miner", &[], "ok", if h == 17 { "another branch, from 16 on, without votes" } else { "" });
        tip = v.on(&tip, "miner", &[], "ok", "");
    }
    assert!(v.n.z.tip == tip && v.n.z.height_at(&tip) == 27);
    for h in 25..=30 { other = v.on(&other, "other-miner", &[], "ok", if h == 28 { "more work than the tip 27, but at height 27 - 8 it has another block and no final of its own: the tip stays" } else { "" }); }
    assert_eq!(v.n.z.tip, tip);
    v.n.file("Finality v2, the late start and the depth rule: H = 6, start checkpoint 4, epochs of 8 blocks.")
}
/// RECOVERY that shows only in the way a block was justified
fn chain_surround() -> Value {
    let mut v = Voting::new(8, 7, 5, 5);
    for _ in 7..=23 { let tip = v.n.tip(); v.on(&tip, "miner", &[], "ok", ""); }
    for (s, t, note) in [(4, 22, "from 4 to 22: three epochs, so only the set of the last one counts"), (4, 19, "from 4 to 19: the same members vote inside their own earlier vote; each of them could be excluded for it, but the votes count"),
        (19, 20, "19 is final, as RECOVERY: 13 blocks without a final since H"), (22, 23, "22 is final 3 blocks after the final 19, and still RECOVERY: it was justified by the link over three epochs")] {
        let records = v.link(s, t);
        v.n.noted("miner", vec![], Some(records), note);
    }
    let b = &v.n.z.finality_v2_tip().unwrap().branch;
    assert!(b.highest_final().height == 22 && b.mark(22).unwrap().recovery && b.mark(19).unwrap().recovery);
    v.n.file("Finality v2: a final that is RECOVERY because of the justifications that lead to it. H = 6, start checkpoint 4, epochs of 8 blocks.")
}
fn chain_numbers() -> Value {
    let a = key("miner");
    let spelled = |seq: i64, text: &str| { let t = pay(&a, &addr("bob"), 5, MIN_FEE, seq); changed(&a, &t, "miktar", Some(serde_json::from_str(text).unwrap())) };
    let mut n = Net::new(json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 4, "difficulty": 1 }), 1);
    n.block("miner", vec![], None);
    let b = n.make(&n.tip(), "miner", vec![spelled(0, "5e0")], None, |b| { b["yukseklik"] = json!(2.0); b["zaman"] = json!(1_700_000_060_000.0); });
    assert_eq!(n.give(&b, None, "below strictBlockHeight the value counts: the height is 2.0, the amount arrived as 5e0"), "ok");
    n.time += 60_000;
    n.block("miner", vec![spelled(1, "5")], None);
    n.refused("format", "strictBlockHeight: a height with a point", vec![], None, |b| b["yukseklik"] = json!(4.0));
    n.refused("format", "a time with a point", vec![], None, |b| b["zaman"] = json!(b["zaman"].as_i64().unwrap() as f64));
    n.refused("format", "an amount with a point in a transaction", vec![spelled(2, "5.0")], None, |_| {});
    n.refused("format", "a sequence number -0", vec![changed(&key("bob"), &pay(&key("bob"), &a.address, 1, MIN_FEE, 0), "sira", Some(serde_json::from_str("-0").unwrap()))], None, |_| {});
    n.block("miner", vec![spelled(2, "5")], None);
    n.file("Numbers in other spellings below strictBlockHeight, and refused from it on.")
}
fn chain_randomx(version: i64) -> Value {
    let mut n = Net::new(json!({ "timedHeight": 1, "blockTime": 60_000, "window": 20, "initialWork": 4096, "randomxHeight": 3, "randomxVersion": version, "randomxEpoch": 4, "randomxLag": 1, "randomxInitialWork": 4, "strictBlockHeight": 1 }), 12);
    for h in 1..=9 { n.noted("miner", vec![], None, match h { 3 => "the first block with RandomX: work starts again from randomxInitialWork", 6 => "the first block whose key is the hash of block 4", 7 => "four blocks with RandomX are there: the work is computed from here on", _ => "" }); }
    let mut bad = n.make(&n.tip(), "miner", vec![], None, |_| {});
    let key = n.z.rx_key(&n.z.tip, 10).unwrap();
    let nonce = (0u32..).find(|k| !rx_enough(&n.z.rx_value(&key, &rx_blob_with(&bad, version == 2, *k, false), version == 2), bad["is"].as_i64().unwrap())).unwrap();
    bad["nonce"] = json!(nonce);
    bad["hash"] = json!(block_hash(&bad));
    assert_eq!(n.give(&bad, None, "a nonce that is not enough; the key is the hash of block 8"), "bad-pow");
    n.file("Two blocks with SHA-256, then RandomX with a key change every 4 blocks.")
}

// ---------------------------------------------------------------- files
fn keys() -> Value { json!({ "about": "Throwaway keys of these files: seed = sha256(\"JJ TEST SEED \" + name). Never use them for anything else. In the states of the chain files `@name` stands for the address; `@node-<n>` is 302a300506032b6570032100 followed by sha256(\"JJ TEST NODE <n>\"), an address without a known key.",
    "keys": NAMES.iter().map(|n| json!({ "name": n, "seed": hex::encode(seed(n)), "address": addr(n) })).collect::<Vec<_>>() }) }
/// rules files that are accepted, and that stop the start of a node
fn rules_files() -> Value {
    let hash = fake_hash(1);
    let p = |values: Value| json!([{ "height": 0, "values": values }]);
    let keys = |l: &[&str]| l.iter().map(|n| addr(n)).collect::<Vec<_>>();
    let v2 = |extra: Value| merged(json!({ "strictBlockHeight": 2000, "finalityV2Height": 2000, "finalityV2Start": { "height": 1999, "hash": hash } }), extra);
    let named = |v: Value| merged(json!({ "network": "vectors", "timedHeight": 1, "strictBlockHeight": 1, "feeHeight": 1 }), v);
    let swaps = |v: Value| merged(json!({ "timedHeight": 5, "feeHeight": 5, "strictBlockHeight": 5, "swapHeight": 5 }), v);
    let records = |extra: Value| merged(json!({ "scoreHeight": 1, "proberSetHeight": 5, "proberRecordHeight": 9 }), extra);
    let list: Vec<(&str, Value, bool)> = vec![
        ("nothing", json!({}), true), ("an unknown key", json!({ "somethingElse": [1] }), true), ("null counts as absent", json!({ "feeHeight": null, "probers": null }), true), ("height 0 is never", json!({ "feeHeight": 0 }), true),
        ("a height as text", json!({ "feeHeight": "5" }), false), ("a height with a point", json!({ "feeHeight": 5.0 }), false), ("a negative height", json!({ "feeHeight": -1 }), false),
        ("the largest height, 2^53 - 1", json!({ "feeHeight": 9_007_199_254_740_991i64 }), true), ("2^53", json!({ "feeHeight": 9_007_199_254_740_992i64 }), false),
        ("difficulty 52", json!({ "difficulty": 52 }), true), ("difficulty 53", json!({ "difficulty": 53 }), false), ("window 0", json!({ "window": 0 }), false), ("blockTime 0", json!({ "blockTime": 0 }), false), ("initialWork 0", json!({ "initialWork": 0 }), false),
        ("randomxVersion 2", json!({ "randomxVersion": 2 }), true), ("randomxVersion 3", json!({ "randomxVersion": 3 }), false), ("a network name that is no text", json!({ "network": 5 }), false),
        ("probers", json!({ "probers": keys(&["prober-1", "prober-2"]) }), true), ("probers as text", json!({ "probers": addr("prober-1") }), false), ("a prober in capital digits", json!({ "probers": [addr("prober-1").to_uppercase()] }), false),
        ("a prober with another prefix", json!({ "probers": ["0".repeat(88)] }), false), ("seeds", json!({ "seeds": ["http://192.0.2.1:7801"] }), true), ("a seed that is no text", json!({ "seeds": [1] }), false),
        ("a schedule of probers", json!({ "proberSchedule": [{ "height": 9, "probers": [] }, { "height": 5, "probers": keys(&["prober-1"]) }] }), true), ("two entries at one height", json!({ "proberSchedule": [{ "height": 5, "probers": [] }, { "height": 5, "probers": [] }] }), false),
        ("an entry with a third field", json!({ "proberSchedule": [{ "height": 5, "probers": [], "note": "x" }] }), false),
        ("parameters", json!({ "params": p(json!({ "blockMaxTxs": 5 })) }), true), ("parameters that are no list", json!({ "params": {} }), false), ("an unknown parameter", json!({ "params": p(json!({ "blockMaxTx": 5 })) }), false),
        ("a parameter above its range", json!({ "params": p(json!({ "blockMaxTxs": 100_001 })) }), false), ("a parameter with a point", json!({ "params": p(json!({ "blockMaxTxs": 5.0 })) }), false), ("an entry without values", json!({ "params": p(json!({})) }), false),
        ("two entries of parameters at one height", json!({ "params": [{ "height": 5, "values": { "blockMaxTxs": 5 } }, { "height": 5, "values": { "blockMaxBytes": 20_000 } }] }), false),
        ("nameCommitMinAge equal to nameCommitMaxAge", json!({ "params": p(json!({ "nameCommitMinAge": 10, "nameCommitMaxAge": 10 })) }), false),
        ("a grace that is no longer than nameCommitMaxAge", json!({ "params": p(json!({ "nameGraceBlocks": 1440 })) }), false),
        ("a long nameCommitMaxAge at one height, a short grace only later", json!({ "params": [{ "height": 5, "values": { "nameCommitMaxAge": 5000 } }, { "height": 9, "values": { "nameCommitMaxAge": 100, "nameGraceBlocks": 4000 } }] }), false),
        ("votes every 2 blocks", json!({ "params": p(json!({ "finalityCheckpointEvery": 2 })) }), false),
        ("finality v2", v2(json!({})), true), ("the strict form later than finality v2", v2(json!({ "strictBlockHeight": 2001 })), false), ("no strict form", v2(json!({ "strictBlockHeight": null })), false),
        ("no start checkpoint", v2(json!({ "finalityV2Start": null })), false), ("a start checkpoint at finalityV2Height", v2(json!({ "finalityV2Start": { "height": 2000, "hash": hash } })), false), ("a start checkpoint at height 0", v2(json!({ "finalityV2Start": { "height": 0, "hash": "0" } })), false),
        ("a start hash in capital digits", v2(json!({ "finalityV2Start": { "height": 1999, "hash": hash.to_uppercase() } })), false), ("a start checkpoint without finality v2", json!({ "finalityV2Start": { "height": 5, "hash": hash } }), false),
        ("finality v2 from block 1", json!({ "strictBlockHeight": 1, "finalityV2Height": 1 }), true), ("the same with a start checkpoint", json!({ "strictBlockHeight": 1, "finalityV2Height": 1, "finalityV2Start": { "height": 1, "hash": hash } }), false),
        ("an epoch as long as stateDepth", v2(json!({ "stateDepth": 720 })), false), ("an epoch one block longer", v2(json!({ "stateDepth": 719 })), true),
        ("another epoch length from finalityV2Height on", v2(json!({ "params": [{ "height": 2000, "values": { "finalityEpochBlocks": 800 } }] })), false), ("another epoch length from the block before it on", v2(json!({ "params": [{ "height": 1999, "values": { "finalityEpochBlocks": 800 } }] })), true),
        ("finalitySpanEpochs 1", v2(json!({ "params": p(json!({ "finalitySpanEpochs": 1 })) })), false), ("finalityInactivityBlocks below an epoch", v2(json!({ "params": p(json!({ "finalityInactivityBlocks": 719 })) })), false),
        ("bonds", v2(json!({ "bondHeight": 2000 })), true), ("bonds before finality v2", v2(json!({ "bondHeight": 1999 })), false), ("bonds without finality v2", json!({ "bondHeight": 5 }), false),
        ("bonds that return before 4 epochs are over", v2(json!({ "bondHeight": 2000, "params": p(json!({ "bondUnbondBlocks": 2879 })) })), false), ("bondGraceEpochs above bondGraceMax", v2(json!({ "bondHeight": 2000, "params": p(json!({ "bondGraceEpochs": 9, "bondGraceMax": 8 })) })), false),
        ("locked swaps", swaps(json!({})), true), ("locked swaps without times", swaps(json!({ "timedHeight": 6 })), false), ("locked swaps before feeHeight", swaps(json!({ "feeHeight": 6 })), false), ("locked swaps without the strict form", swaps(json!({ "strictBlockHeight": null })), false),
        ("swapMinBlocks above swapMaxBlocks", swaps(json!({ "params": p(json!({ "swapMinBlocks": 11, "swapMaxBlocks": 10 })) })), false), ("the same at one height only, before swapHeight", swaps(json!({ "params": [{ "height": 0, "values": { "swapMinBlocks": 11, "swapMaxBlocks": 10 } }, { "height": 5, "values": { "swapMinBlocks": 10 } }] })), true),
        ("locked swaps with a network name of 32 characters", swaps(json!({ "network": "n".repeat(32), "timedHeight": 1, "strictBlockHeight": 1, "feeHeight": 1 })), true), ("locked swaps with a longer one", swaps(json!({ "network": "n".repeat(33), "timedHeight": 1, "strictBlockHeight": 1, "feeHeight": 1 })), false),
        ("a name, with times, the strict form and the fee rule from block 1", named(json!({})), true), ("a name without times", named(json!({ "timedHeight": null })), false), ("a name with times from block 2", named(json!({ "timedHeight": 2 })), false), ("a name without the strict form", named(json!({ "strictBlockHeight": null })), false), ("a name without the fee rule", named(json!({ "feeHeight": null })), false), ("an empty name is none", json!({ "network": "" }), true),
        ("swapMin below minFee", swaps(json!({ "params": p(json!({ "swapMin": 99_999 })) })), false), ("swapMin below a higher minFee", swaps(json!({ "minFee": 100_000_001 })), false), ("the same numbers without swapHeight", json!({ "minFee": 100_000_001 }), true),
        ("one score per prober before scores start at 0.5", json!({ "scoreHeight": 6, "proberSetHeight": 5 }), false), ("at the same height", json!({ "scoreHeight": 5, "proberSetHeight": 5 }), true),
        ("records", records(json!({})), true), ("records before one score per prober", records(json!({ "proberSetHeight": 10 })), false), ("records of all probers in a quarter of a block", records(json!({ "blockLimitHeight": 1, "probers": keys(&["prober-1", "prober-2"]), "params": p(json!({ "blockMaxBytes": 50_000 })) })), false),
        ("the same without a block limit", records(json!({ "probers": keys(&["prober-1", "prober-2"]), "params": p(json!({ "blockMaxBytes": 50_000 })) })), true),
    ];
    json!({ "about": "Rules files. `accepted` false: a node with this file does not start. The message is the one of this program, not part of the rules.", "cases": list.into_iter().map(|(what, rules, accepted)| {
        let r = Config::from_rules(&rules, 16).check_params();
        assert_eq!(r.is_ok(), accepted, "{}: {:?}", what, r);
        json!({ "what": what, "rules": rules, "accepted": accepted, "message": r.err() })
    }).collect::<Vec<_>>() })
}
fn parameters() -> Value { json!({ "about": "Each row of `params`: name, default, smallest and largest value.", "params": PARAMS.iter().map(|(n, d, lo, hi)| json!([n, d, lo, hi])).collect::<Vec<_>>() }) }
fn all() -> Vec<(&'static str, Value)> {
    vec![("keys", keys()), ("json", json_text()), ("signatures", signatures()), ("stamps", stamps()), ("transactions", transactions()), ("tx-checks", tx_checks()), ("swap-checks", swap_checks()), ("names", names()), ("block-hash", block_hashes()), ("randomx", randomx()), ("difficulty", difficulty()),
        ("scores", score_updates()), ("payouts", payouts()), ("prober-records", prober_records()), ("finality", finality()), ("bonds", bonds()), ("parameters", parameters()), ("rules", rules_files()),
        ("chain-basic", chain_basic()), ("chain-names", chain_names()), ("chain-swaps", chain_swaps()), ("chain-probers", chain_probers()), ("chain-finality", chain_finality()), ("chain-mixed-1", mixed(10, 170).0), ("chain-mixed-2", mixed(22, 170).0), ("chain-records", chain_records()), ("chain-halt", chain_halt()), ("chain-ignored", chain_ignored()), ("chain-late", chain_late()), ("chain-surround", chain_surround()), ("chain-numbers", chain_numbers()), ("chain-randomx-v1", chain_randomx(1)), ("chain-randomx-v2", chain_randomx(2))]
}
fn dir() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/spec") }
/// one line per entry of a list, so that a diff shows what changed
fn written(v: &Value) -> String {
    let parts: Vec<String> = v.as_object().unwrap().iter().map(|(k, v)| match v {
        Value::Array(l) if l.iter().any(|x| x.is_object() || x.is_array()) => format!("{}: [\n{}\n]", json!(k), l.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",\n")),
        x => format!("{}: {}", json!(k), x),
    }).collect();
    format!("{{\n{}\n}}\n", parts.join(",\n"))
}
/// a checkout on Windows may have changed the line ends
fn read(name: &str) -> String { std::fs::read_to_string(dir().join(format!("{}.json", name))).unwrap_or_else(|e| panic!("{}.json: {} (see the top of tests/spec_vectors.rs)", name, e)).replace("\r\n", "\n") }

#[test]
fn the_files_are_what_the_code_does() {
    let files = all();
    if std::env::var("JJ_WRITE_VECTORS").map_or(false, |v| v == "1") {
        std::fs::create_dir_all(dir()).unwrap();
        for (name, v) in &files { std::fs::write(dir().join(format!("{}.json", name)), written(v)).unwrap(); }
    }
    for (name, v) in &files {
        let (want, have) = (written(v), read(name));
        assert_eq!(serde_json::from_str::<Value>(&want).unwrap(), *v, "{}: the file form loses something", name);
        for (i, (w, h)) in want.lines().zip(have.lines()).enumerate() { assert!(w == h, "tests/vectors/spec/{}.json, line {}:\n  file: {}\n  code: {}", name, i + 1, h, w); }
        assert_eq!(want.len(), have.len(), "{}", name);
    }
    let mut there: Vec<String> = std::fs::read_dir(dir()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.ends_with(".json")).collect();
    there.sort();
    let mut made: Vec<String> = files.iter().map(|(n, _)| format!("{}.json", n)).collect();
    made.sort();
    assert_eq!(there, made, "a file that nothing makes");
}

/// The chains from their files alone, as another implementation reads them
#[test]
fn the_chain_files_replay() {
    for name in ["chain-basic", "chain-names", "chain-swaps", "chain-probers", "chain-finality", "chain-mixed-1", "chain-mixed-2", "chain-records", "chain-halt", "chain-ignored", "chain-late", "chain-surround", "chain-numbers", "chain-randomx-v1", "chain-randomx-v2"] {
        let f: Value = serde_json::from_str(&read(name)).unwrap();
        let mut z = Chain::new_(config(&f["rules"], f["difficulty"].as_i64().unwrap()));
        assert_eq!(z.root, f["root"]);
        for (i, s) in f["steps"].as_array().unwrap().iter().enumerate() {
            let r = z.add_block(&s["block"], s["clock"].as_i64().unwrap_or(i64::MAX)).err().unwrap_or("ok");
            assert_eq!(r, s["result"], "{} step {}", name, i);
            if r == "ok" {
                assert_eq!(json!(z.tip), s["tip"], "{} step {}", name, i);
                assert_eq!(matches!(z.v2_choice(), Some(Err(_))), s.get("halted").is_some(), "{} step {}", name, i);
                if let Some(x) = s.get("state") { assert_eq!(dump(&z, s["block"]["hash"].as_str().unwrap()), *x, "{} step {}", name, i); }
            }
        }
    }
}

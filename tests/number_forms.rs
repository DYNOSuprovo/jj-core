// Numbers in other spellings: JSON writes one value in several ways (5, 5.0, 5e0). What a node accepts must mean the same to every node that
// reads it again, and from strictBlockHeight on a block has plain integers only (docs/SPECIFICATION.md 2.1, 3.5).
// Run: cargo test --release --test number_forms
use jj_core::chain::{apply_tx, find_work, payouts_sorted, plain_numbers, sha, tx_fee, work_ok, Chain, Config, State, MIN_FEE, UNIT};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn read(s: &str) -> Value { serde_json::from_str(s).unwrap_or_else(|e| panic!("{}: {}", s, e)) }
fn chain(rules: Value) -> Chain { let c = Config::from_rules(&rules, 1); assert_eq!(c.check_params(), Ok(())); Chain::new_(c) }
fn unsigned(t: &Value) -> Vec<(&str, Value)> { t.as_object().unwrap().iter().filter(|(k, _)| *k != "imza").map(|(k, v)| (k.as_str(), v.clone())).collect() }
/// a transaction as it arrives: one number in the spelling `text`, signed over what a node reads
fn spelled(a: &Account, t: &Value, field: &str, text: &str) -> Value {
    let v = read(text);
    a.signed(unsigned(t).into_iter().map(|(k, x)| if k == field { (k, v.clone()) } else { (k, x) }).collect())
}
fn pay(a: &Account, to: &str, amount: i64, seq: i64) -> Value { a.signed(vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(to)), ("miktar", json!(amount)), ("ucret", json!(MIN_FEE)), ("sira", json!(seq))]) }
/// a reward binding whose stamp arrives as `9007199252738332e0`: a double near 2^53 that has the work for this key
fn bind() -> Value {
    let a = acct(7);
    let f = || vec![("tur", json!("bag")), ("gon", json!(a.address)), ("odul", json!(a.address)), ("sira", json!(0)), ("damga", read("9007199252738332e0"))];
    let body: Map<String, Value> = f().into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    assert!(work_ok(&sha(&Value::Object(body).to_string()), 20));
    a.signed(f())
}
/// the next block of `z`; `change` edits it before the proof of work
fn block(z: &Chain, txs: Vec<Value>, change: impl FnOnce(&mut Value)) -> Value {
    let h = z.height_at(&z.tip) + 1;
    let fees = txs.iter().map(tx_fee).sum();
    let pay: Map<String, Value> = payouts_sorted(z.state(), &z.config, h, &acct(1).address, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": h, "onceki": z.tip, "kazan": acct(1).address, "zorluk": 1, "txler": txs, "odeme": pay, "nonce": 0 });
    let work = z.timed(h).then(|| z.next_work(&z.tip) as i64);
    if let Some(w) = work { b["zaman"] = json!(1_700_000_000_000i64 + h * 60_000); b["is"] = json!(w); }
    change(&mut b);
    find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
    b
}
/// xorshift64*
struct Dice(u64);
impl Dice { fn roll(&mut self) -> u64 { self.0 ^= self.0 >> 12; self.0 ^= self.0 << 25; self.0 ^= self.0 >> 27; self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) } }

/// Any number text: what a node reads and writes is read as the same value and written as the same bytes by the next one, and the next
#[test]
fn a_number_that_was_read_is_written_the_same_way_for_ever() {
    let mut l: Vec<String> = ["0", "-0", "0.0", "-0.0", "5.0", "5e0", "5E+0", "0.1", "1e15", "1e16", "1e21", "1e-7", "1e23", "8.5e22", "5e-324", "2.2250738585072011e-308", "2.2250738585072014e-308", "1.7976931348623157e308", "9007199254740991.0", "9007199252738332e0", "9007199254740993",
        "9007199254740993.0", "9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775809", "18446744073709551615", "18446744073709551616", "123456789012345678901234567890", "0.30000000000000004", "1801440595112861.0"].map(String::from).to_vec();
    let mut d = Dice(7);
    for _ in 0..400_000 {
        let (a, b, c) = (d.roll(), d.roll(), d.roll());
        l.push(match c % 6 {
            // any double
            0 => { let x = f64::from_bits(a); if !x.is_finite() { continue; } format!("{:e}", x) }
            // whole numbers of every length, with a point, an exponent or neither
            1 => format!("{}.0", a >> (b % 64)),
            2 => format!("{}e0", a >> (b % 64)),
            3 => format!("{}{}", if b & 1 == 0 { "" } else { "-" }, a >> (b % 64)),
            // many digits and a moderate exponent
            4 => format!("{}.{}e{}", a % 1000, b, (c >> 8) as i64 % 250),
            _ => format!("{}{}.{}", a, b, c),
        });
    }
    for s in &l {
        let Ok(one) = serde_json::from_str::<Value>(s) else { continue };          // too large for a double: refused by every node
        let first = one.to_string();
        let two = read(&first);
        assert!(two.to_string() == first && read(&two.to_string()).to_string() == first, "{} is written as {} and then as {}", s, first, two);
        assert_eq!(one.as_f64().map(f64::to_bits), two.as_f64().map(f64::to_bits), "{}", s);
    }
    // the same inside a signed body: the signature still holds for the next reader
    let (a, c) = (acct(7), Config::from_rules(&json!({}), 1));
    for s in l.iter().step_by(400) {
        if serde_json::from_str::<Value>(s).is_err() { continue; }
        let t = a.signed(vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!("x")), ("miktar", json!(1)), ("ucret", json!(0)), ("sira", json!(0)), ("not", read(s))]);
        for t in [t.clone(), read(&t.to_string()), read(&read(&t.to_string()).to_string())] {
            let mut d = State::empty();
            d.height = 1;
            d.balance.insert(a.address.clone(), 1);
            assert_eq!(apply_tx(&mut d, &t, &c), None, "{}", s);
        }
    }
}
/// A block with a number in another spelling, below the strict form: one node builds it, the other one reads it from its text
#[test]
fn a_block_means_the_same_to_the_node_that_made_it_and_to_the_one_that_reads_it() {
    let rules = json!({ "feeHeight": 1 });
    let (mut one, mut two) = (chain(rules.clone()), chain(rules));
    let b = block(&one, vec![bind()], |_| {});
    assert_eq!(one.add_block(&b, i64::MAX), Ok(()));
    assert_eq!(two.add_block(&read(&b.to_string()), i64::MAX), Ok(()));
    assert_eq!(one.tip, two.tip);
}
#[test]
fn the_strict_form_takes_plain_integers_only() {
    let rules = |strict: i64| json!({ "timedHeight": 1, "initialWork": 2, "strictBlockHeight": strict });
    let a = acct(1);
    let start = |strict: i64| { let mut z = chain(rules(strict)); let b = block(&z, vec![], |_| {}); z.add_block(&b, i64::MAX).unwrap(); z };
    let t = pay(&a, &acct(2).address, 5, 0);
    let in_tx = |field: &str, text: &str| block(&start(3), vec![spelled(&a, &t, field, text)], |_| {});
    let float = |b: &mut Value, k: &str| b[k] = json!(b[k].as_i64().unwrap() as f64);
    let cases: Vec<(&str, Value)> = vec![
        ("height", block(&start(3), vec![], |b| float(b, "yukseklik"))), ("time", block(&start(3), vec![], |b| float(b, "zaman"))), ("work", block(&start(3), vec![], |b| float(b, "is"))),
        ("a payout", block(&start(3), vec![], |b| for (_, v) in b["odeme"].as_object_mut().unwrap() { *v = json!(v.as_i64().unwrap() as f64); })),
        ("amount 5.0", in_tx("miktar", "5.0")), ("amount 5e0", in_tx("miktar", "5e0")), ("fee", in_tx("ucret", "1e5")), ("sequence -0", in_tx("sira", "-0")),
        // a field that nothing reads, below feeHeight: nested, not a whole number, or beyond 2^53 - 1
        ("nested", block(&start(3), vec![a.signed([unsigned(&t), vec![("not", json!({ "x": [1, { "y": 1.5 }] }))]].concat())], |_| {})),
        ("2^53", block(&start(3), vec![a.signed([unsigned(&t), vec![("not", json!(9_007_199_254_740_992i64))]].concat())], |_| {})),
        ("2^64 - 1", block(&start(3), vec![a.signed([unsigned(&t), vec![("not", json!(u64::MAX))]].concat())], |_| {})),
        ("2^64", block(&start(3), vec![a.signed([unsigned(&t), vec![("not", read("18446744073709551616"))]].concat())], |_| {})),
        ("-2^63", block(&start(3), vec![a.signed([unsigned(&t), vec![("not", json!(i64::MIN))]].concat())], |_| {})),
    ];
    for (what, b) in cases {
        assert_eq!(start(3).add_block(&b, i64::MAX), Ok(()), "{}: below the strict form", what);
        assert_eq!(start(2).add_block(&b, i64::MAX), Err("format"), "{}: at its height", what);
    }
    let edge = block(&start(2), vec![a.signed([unsigned(&t), vec![("not", json!([9_007_199_254_740_991i64, -9_007_199_254_740_991i64, 0]))]].concat())], |_| {});
    assert_eq!(start(2).add_block(&edge, i64::MAX), Ok(()), "the largest and the smallest integer");
    // the nonce has the same range; its spelling would otherwise give one RandomX proof several hashes
    for n in [json!(9_007_199_254_740_992u64), json!(1.0), json!(-1)] {
        let mut b = block(&start(2), vec![], |_| {});
        b["nonce"] = n;
        b["hash"] = json!(jj_core::chain::block_hash(&b));
        assert_eq!(start(2).add_block(&b, i64::MAX), Err("format"));
    }
}
/// Without any height: such a transaction neither waits nor gets into a block that this node builds
#[test]
fn the_queue_and_the_block_builder_take_plain_integers_only() {
    let a = acct(1);
    let mut z = chain(json!({}));
    for _ in 0..2 { let b = block(&z, vec![], |_| {}); z.add_block(&b, i64::MAX).unwrap(); }
    let fork = z.tip.clone();
    let t = pay(&a, &acct(2).address, UNIT, 0);
    for text in ["100000000.0", "1e8"] {
        let t = spelled(&a, &t, "miktar", text);
        assert!(!plain_numbers(&t));
        assert_eq!(z.admit_tx(&t, 100, 100), Some("format"));
        assert_eq!(z.add_tx(&t), Some("format"));
        z.pending.push(t);          // whatever way it got there
        assert_eq!(z.candidate(&a.address, 100, 0).0["txler"], json!([]));
        z.pending.clear();
    }
    // a branch that had one in a block is left: it does not come back to the queue, the plain one does
    let b = block(&z, vec![spelled(&a, &t, "miktar", "1e8")], |_| {});
    z.add_block(&b, i64::MAX).unwrap();
    let plain = pay(&acct(1), &acct(3).address, 7, 1);
    let b = block(&z, vec![plain.clone()], |_| {});
    z.add_block(&b, i64::MAX).unwrap();
    let mut other = chain(json!({}));
    for h in z.path_(&fork).iter().rev() { other.add_block(&z.block(h).unwrap(), i64::MAX).unwrap(); }
    for _ in 0..3 { let mut b = block(&other, vec![], |b| b["kazan"] = json!(acct(4).address)); let pay = b["odeme"].as_object().unwrap().values().next().unwrap().clone(); b["odeme"] = json!({ acct(4).address: pay }); find_work(&mut b, None, 1, 0, u64::MAX).unwrap(); other.add_block(&b, i64::MAX).unwrap(); z.add_block(&b, i64::MAX).unwrap(); }
    assert_eq!(z.tip, other.tip);
    assert_eq!(z.pending, vec![plain]);
    assert_eq!(z.candidate(&a.address, 100, 0).0["txler"], json!([]), "its sequence number is not due yet");
}

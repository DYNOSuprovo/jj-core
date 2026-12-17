// Fuzz smoke test (TEST-PLAN.md section 3e, FEATURES.md "PR 4" fuzz targets): a fast, deterministic stand-in for the cargo-fuzz
// project in `fuzz/` that runs in normal CI without nightly. Each public parser / validator below gets ~20,000 inputs from a seeded
// xorshift generator: random text and random JSON built from protocol keys, plus structure-aware mutations of VALID inputs
// (signed txs, blocks, site manifests, bind records, keystores, envelopes). Every call runs under catch_unwind, so a panic reports
// the input that caused it. Besides "no panic" each target checks invariants:
//   read_address   : read_address(write_address(x)) == x; anything accepted re-encodes to the (trimmed, lower-cased) input
//   parse_percent  : no '%' -> unchanged; full percent-encoding round-trips; never longer than the input
//   base64_decode  : decode(encode(b)) == b; output length bound; unknown characters are skipped
//   verify_site / verify_mailbox_manifest : a mutated govde or imza is never accepted; accepted sites respect the limits
//   bind_decode    : a signature is never valid for another name / address / time (eth: another signer; sol: rejected)
//   apply_tx       : a mutated signed tx never applies; applied txs keep supply == sum of balances, no negative balance,
//                    the sender's sequence +1; the same tx never applies twice
//   add_block      : accepted (mutated) blocks keep supply == sum of balances and no negative balance; height = parent + 1
//   open_keystore  : a mutated keystore opens to the original words or not at all (scrypt cost capped for random input)
//   open_envelope  : a mutated envelope opens to the original text or not at all
// Not reachable without changing src (private functions): node.rs parse_parts (chunked HTTP replies), the HTTP request parser in
// connection(), public_key_of (IPv6 /64 grouping). Those are covered end to end by tests/e2e/p2p-robustness-test.mjs.
// Run: cargo test --release --test fuzz_smoke            known defects: cargo test --release --test fuzz_smoke -- --ignored
use jj_core::bridge::{bind_decode, bind_text, eth_address, eth_sign, is_bridge_name, sol_address, sol_sign};
use jj_core::chain::{apply_tx, block_hash, find_work, payouts_sorted, sig_valid, tx_fee, Chain, Config, Name, State, MIN_FEE, UNIT};
use jj_core::services::{base64_decode, base64_encode, content_type_ok, parse_percent, read_address, verify_mailbox_manifest, verify_site, write_address, FILE_LIMIT, SITE_FILE_COUNT, SITE_LIMIT};
use jj_core::wallet::{account_from_seed, derive_mailbox, mailbox_manifest, name_tx, open_envelope, open_keystore, seal_envelope, site_manifest, transfer_tx, transfer_tx_, Account};
use serde_json::{json, Map, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};

const N: usize = 20_000;
const SPKI: &str = "302a300506032b6570032100";

// ---------------------------------------------------------------- deterministic generator (xorshift64)
struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Rng { Rng(seed | 1) }
    fn next(&mut self) -> u64 { let mut x = self.0; x ^= x << 13; x ^= x >> 7; x ^= x << 17; self.0 = x; x }
    fn below(&mut self, n: usize) -> usize { if n == 0 { 0 } else { (self.next() % n as u64) as usize } }
    fn chance(&mut self, percent: usize) -> bool { self.below(100) < percent }
    fn bytes(&mut self, n: usize) -> Vec<u8> { (0..n).map(|_| self.next() as u8).collect() }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T { &v[self.below(v.len())] }
    fn some_bytes(&mut self, max: usize) -> Vec<u8> { let n = self.below(max); self.bytes(n) }
}

/// Runs `f`; if it panics, fails the test naming the function and the input (first 2000 characters).
fn guard<T>(what: &str, input: &str, f: impl FnOnce() -> T) -> T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => v,
        Err(_) => panic!("{} panicked on input (first 2000 chars): {:?}", what, input.chars().take(2000).collect::<String>()),
    }
}

// ---------------------------------------------------------------- random and mutated inputs
const KEYS: &[&str] = &["tur", "gon", "al", "miktar", "ucret", "sira", "imza", "isim", "odul", "damga", "dugum", "is", "basari", "ag",
    "govde", "sahip", "surum", "dosyalar", "ozet", "boy", "kutu", "kdf", "N", "r", "p", "tuz", "sifre", "iv", "veri", "etiket", "gecici",
    "icerik", "yukseklik", "onceki", "kazan", "zorluk", "txler", "odeme", "nonce", "zaman", "hash", "adres", "imzalayan", "index.html", "", "__proto__"];
const PIECES: &[&str] = &["", "a", "z", "0", "1", "9", "q", "p", "jj", "jj1", "JJ1", "%", "%2", "%2e", "%2F", "%zz", "%+1", "%-1", "%C4%9F", "%FF", "%00",
    "/", "\\", "..", ".", " ", "\t", "\n", "\r\n", "\"", "{", "}", "[", "]", ":", ",", "=", "+", "-", "_", "ğ", "İ", "ı", "\u{212A}", "€", "😀", "\u{0}",
    "\u{FEFF}", "\u{200B}", "ff", "00", "0x", "AAAA", "////", "====", "QUJD", "eth", ".eth", ".sol", ".kaia", ".base.eth", "x", "-", "302a300506032b6570032100"];

fn random_text(r: &mut Rng, max_pieces: usize) -> String {
    let n = r.below(max_pieces + 1);
    let mut s = String::new();
    for _ in 0..n {
        match r.below(4) {
            0 => s.push_str(&hex::encode(r.some_bytes(40))),
            1 => s.push(char::from_u32(r.below(0x3000) as u32).unwrap_or('?')),
            _ => s.push_str(*r.pick(PIECES)),
        }
    }
    s
}
fn interesting(r: &mut Rng) -> Value {
    match r.below(26) {
        0 => Value::Null, 1 => json!(true), 2 => json!(false), 3 => json!(0), 4 => json!(-1), 5 => json!(1),
        6 => json!(9_007_199_254_740_991i64), 7 => json!(9_007_199_254_740_993i64), 8 => json!(i64::MAX), 9 => json!(u64::MAX), 10 => json!(i64::MIN),
        11 => json!(0.5), 12 => json!(-0.0), 13 => json!(1e300), 14 => json!(""), 15 => json!("0"), 16 => json!([]), 17 => json!({}),
        18 => json!("a".repeat(r.below(3000))), 19 => json!(hex::encode(r.some_bytes(70))), 20 => json!(1.5e15), 21 => json!(-9_007_199_254_740_991i64),
        22 => json!(random_text(r, 6)), 23 => json!(r.next() as i64), 24 => json!(r.below(5000)), _ => json!(1_800_000_000_000i64),
    }
}
fn random_json(r: &mut Rng, depth: usize) -> Value {
    if depth > 4 || r.chance(40) { return interesting(r); }
    if r.chance(60) {
        let mut m = Map::new();
        for _ in 0..r.below(8) { let k = r.pick(KEYS).to_string(); let v = random_json(r, depth + 1); m.insert(k, v); }
        Value::Object(m)
    } else {
        Value::Array((0..r.below(6)).map(|_| random_json(r, depth + 1)).collect())
    }
}
fn mutate_str(s: &str, r: &mut Rng) -> String {
    let mut c: Vec<char> = s.chars().collect();
    for _ in 0..1 + r.below(3) {
        let i = r.below(c.len() + 1);
        match r.below(10) {
            0 if i < c.len() => { c.remove(i); }
            1 => { let p: Vec<char> = r.pick(PIECES).chars().collect(); for (k, x) in p.into_iter().enumerate() { c.insert(i + k, x); } }
            2 if i < c.len() => { c[i] = char::from_u32(r.below(0x80) as u32).unwrap_or('x'); }
            3 if i < c.len() => { let up: Vec<char> = c[i].to_uppercase().collect(); c[i] = up[0]; }
            4 => { c.truncate(i); }
            5 if !c.is_empty() => { let j = r.below(c.len()); let x = c[j]; c.insert(i.min(c.len()), x); }
            6 if i + 1 < c.len() => { c.swap(i, i + 1); }
            7 if i < c.len() => { c[i] = *r.pick(&['0', 'f', 'a', 'q', 'l', '1', ' ', '%', 'G', 'é']); }
            8 => { c = c.iter().flat_map(|x| x.to_uppercase()).collect(); }
            _ => { c.push(char::from_u32(r.below(0x250) as u32).unwrap_or('y')); }
        }
    }
    c.into_iter().collect()
}
fn tweak_number(v: &Value, r: &mut Rng) -> Value {
    match v.as_i64() {
        Some(n) => match r.below(7) {
            0 => json!(n.wrapping_add(1)), 1 => json!(n.wrapping_sub(1)), 2 => json!(n.wrapping_neg()), 3 => json!(n as f64),
            4 => json!(n.wrapping_mul(1 << r.below(40))), 5 => json!(n.to_string()), _ => json!(n as f64 + 0.5),
        },
        None => interesting(r),
    }
}
fn mutate_once(v: &mut Value, r: &mut Rng, depth: usize) {
    let kind = match v { Value::Object(m) if !m.is_empty() => 1, Value::Array(a) if !a.is_empty() => 2, Value::String(_) => 3, Value::Number(_) => 4, _ => 0 };
    let descend = depth < 8 && r.chance(75);
    match kind {
        1 if descend => {
            let m = v.as_object_mut().unwrap();
            let keys: Vec<String> = m.keys().cloned().collect();
            let k = r.pick(&keys).clone();
            match r.below(12) {
                0 => { m.shift_remove(&k); }
                1 => { let nk = r.pick(KEYS).to_string(); let nv = interesting(r); m.insert(nk, nv); }
                2 => { let x = m.shift_remove(&k).unwrap(); m.insert(k, x); }            // moves the key to the end (changes field order)
                _ => { let c = m.get_mut(&k).unwrap(); mutate_once(c, r, depth + 1); }
            }
        }
        2 if descend => {
            let a = v.as_array_mut().unwrap();
            let i = r.below(a.len());
            match r.below(8) { 0 => { a.remove(i); } 1 => { let c = a[i].clone(); a.push(c); } 2 => { a.insert(i, interesting(r)); } _ => mutate_once(&mut a[i], r, depth + 1) }
        }
        3 if r.chance(80) => { let s = v.as_str().unwrap().to_string(); *v = json!(mutate_str(&s, r)); }
        4 if r.chance(70) => { let n = tweak_number(v, r); *v = n; }
        _ => { *v = if r.chance(70) { interesting(r) } else { random_json(r, depth + 1) }; }
    }
}
fn mutate_value(v: &Value, r: &mut Rng) -> Value {
    let mut out = v.clone();
    for _ in 0..1 + r.below(3) { mutate_once(&mut out, r, 0); }
    out
}
/// byte-level mutation of a JSON text (for the parser path); returns None if the result does not parse
fn mutate_json_text(v: &Value, r: &mut Rng) -> Option<Value> {
    let mut b = v.to_string().into_bytes();
    for _ in 0..1 + r.below(4) {
        let i = r.below(b.len() + 1);
        match r.below(4) {
            0 if i < b.len() => { b.remove(i); }
            1 => { b.insert(i.min(b.len()), *r.pick(b"0123456789abcdef\"{}[],:-.eE \\u")); }
            2 if i < b.len() => { b[i] ^= 1 << r.below(8); }
            _ => { b.truncate(i); }
        }
    }
    serde_json::from_slice(&b).ok()
}
fn sum_ok(d: &State) -> Result<(), String> {
    let total: i64 = d.balance.values().sum::<i64>() + d.swaps.total();
    if total != d.supply { return Err(format!("supply {} != sum of balances {}", d.supply, total)); }
    if let Some((a, b)) = d.balance.iter().find(|(_, b)| **b < 0) { return Err(format!("negative balance {} for {}", b, a)); }
    Ok(())
}

/// After a single apply_tx (outside a block) the fee has left the sender's balance but is paid to the miner only by the
/// block, so supply exceeds the balances by exactly the fee collected: either 0 (no fee charged) or the tx's fee.
fn sum_ok_with_fee(d: &State, t: &Value) -> Result<(), String> {
    let total: i64 = d.balance.values().sum::<i64>() + d.swaps.total();
    let held = d.supply - total;
    if held != 0 && held != tx_fee(t) { return Err(format!("supply {} - sum of balances {} = {}, expected 0 or the fee {}", d.supply, total, held, tx_fee(t))); }
    if let Some((a, b)) = d.balance.iter().find(|(_, b)| **b < 0) { return Err(format!("negative balance {} for {}", b, a)); }
    Ok(())
}

// ---------------------------------------------------------------- read_address / write_address
#[test]
fn read_address_never_panics_and_round_trips() {
    let mut r = Rng::new(0x5eed_0001);
    let check = |s: &str| {
        if let Some(a) = guard("read_address", s, || read_address(s)) {
            let back = write_address(&a);
            assert_eq!(back.as_deref(), Some(s.trim().to_lowercase().as_str()), "read_address accepted {:?} (-> {}) but it does not re-encode to the same text", s, a);
        }
    };
    for _ in 0..N / 2 {
        let raw = format!("{}{}", SPKI, hex::encode(r.bytes(32)));
        let j = write_address(&raw).expect("write_address of a valid 88-char address");
        assert_eq!(read_address(&j).as_deref(), Some(raw.as_str()));
        assert_eq!(read_address(&j.to_uppercase()).as_deref(), Some(raw.as_str()));
        let m = mutate_str(&j, &mut r);
        check(&m);
    }
    for _ in 0..N / 2 {
        let mut s = random_text(&mut r, 8);
        if r.chance(50) { s = format!("jj1{}", s); }
        check(&s);
        let raw = random_text(&mut r, 4);
        let _ = guard("write_address", &raw, || write_address(&raw));
    }
}

/// BIP-173 / BIP-350: the data part may only use the 32 charset characters (ASCII). U+212A KELVIN SIGN is an upper-case letter whose
/// Unicode lower case is ASCII 'k'; with full Unicode case folding "JJ1...\u{212A}..." would decode to the same account as "jj1...k...".
/// Was a known defect (#36): read_address now accepts printable ASCII only and folds case with ASCII rules.
#[test]
fn read_address_rejects_non_ascii_kelvin_sign() {
    let (raw, j) = (0u8..=255).map(|n| { let raw = account_from_seed([n; 32]).address; let j = write_address(&raw).unwrap(); (raw, j) })
        .find(|(_, j)| j[3..].contains('k')).expect("an address with a 'k' in its data part");
    let up = j.to_uppercase();
    let at = 3 + up[3..].find('K').unwrap();
    let spoof = format!("{}\u{212A}{}", &up[..at], &up[at + 1..]);
    assert_ne!(spoof, up);
    assert_eq!(read_address(&up).as_deref(), Some(raw.as_str()), "control: the ASCII upper-case form is valid");
    assert_eq!(read_address(&spoof), None, "{:?} contains U+212A and must not decode", spoof);
}

// ---------------------------------------------------------------- parse_percent
#[test]
fn parse_percent_never_panics() {
    let mut r = Rng::new(0x5eed_0002);
    for _ in 0..N {
        let s = random_text(&mut r, 10);
        let out = guard("parse_percent", &s, || parse_percent(&s));
        if !s.contains('%') { assert_eq!(out.as_deref(), Some(s.as_str()), "no '%': must come back unchanged"); }
        if let Some(o) = &out { assert!(o.len() <= s.len(), "decoded text longer than the input: {:?} -> {:?}", s, o); }
        // full percent-encoding of any UTF-8 text decodes back to it (upper and lower case hex)
        let lower = r.chance(50);
        let enc: String = s.bytes().map(|b| if lower { format!("%{:02x}", b) } else { format!("%{:02X}", b) }).collect();
        assert_eq!(guard("parse_percent", &enc, || parse_percent(&enc)).as_deref(), Some(s.as_str()), "round trip of {:?}", s);
    }
}

// ---------------------------------------------------------------- base64_decode
#[test]
fn base64_decode_never_panics_and_round_trips() {
    let mut r = Rng::new(0x5eed_0003);
    for _ in 0..N {
        let b = r.some_bytes(300);
        let e = base64_encode(&b);
        assert_eq!(base64_decode(&e), b);
        // lenient on purpose (like Node's Buffer.from(x, 'base64')): URL-safe alphabet and unknown characters are accepted / skipped
        let url = e.replace('+', "-").replace('/', "_");
        assert_eq!(base64_decode(&url), b);
        let mut spaced = e.clone();
        if !spaced.is_empty() { let i = r.below(spaced.len()); if spaced.is_char_boundary(i) { spaced.insert(i, '\n'); } }
        assert_eq!(base64_decode(&spaced), b, "a line break is skipped");
        let s = if r.chance(50) { random_text(&mut r, 10) } else { mutate_str(&e, &mut r) };
        let out = guard("base64_decode", &s, || base64_decode(&s));
        assert!(out.len() <= s.len() * 3 / 4 + 1, "{} bytes out of {} characters", out.len(), s.len());
    }
}

// ---------------------------------------------------------------- verify_site / verify_mailbox_manifest
#[test]
fn verify_site_never_accepts_a_mutated_manifest() {
    let mut r = Rng::new(0x5eed_0004);
    let owner = account_from_seed([7; 32]);
    let files = vec![("index.html".to_string(), b"<h1>fuzz</h1>".to_vec()), ("css/a.css".to_string(), b"h1{color:red}".to_vec()), ("img/x.png".to_string(), vec![0x89, 0x50, 0x4e, 0x47])];
    let good = site_manifest(&owner, &files, 3);
    let site = verify_site(&good).expect("a fresh manifest is valid");
    assert_eq!((site.owner.as_str(), site.version, site.files.len()), (owner.address.as_str(), 3, 3));
    let (mut accepted, mut rejected) = (0, 0);
    for _ in 0..N {
        let m = match r.below(10) {
            0..=4 => mutate_value(&good, &mut r),
            5 | 6 => { let mut g = good.clone(); g["govde"] = json!(mutate_str(good["govde"].as_str().unwrap(), &mut r)); g }
            7 => mutate_json_text(&good, &mut r).unwrap_or(Value::Null),
            _ => random_json(&mut r, 0),
        };
        let text = m.to_string();
        match guard("verify_site", &text, || verify_site(&m)) {
            Ok(s) => {
                accepted += 1;
                assert_eq!((&m["govde"], &m["imza"]), (&good["govde"], &good["imza"]), "verify_site accepted a changed body or signature: {}", text);
                assert!(sig_valid(&s.owner, m["imza"].as_str().unwrap(), m["govde"].as_str().unwrap().as_bytes()));
                assert!(!s.files.is_empty() && s.files.len() <= SITE_FILE_COUNT && s.files.iter().any(|f| f.path_ == "index.html"));
                assert!(s.files.iter().all(|f| f.height >= 1 && f.height <= FILE_LIMIT && content_type_ok(&f.kind)) && s.files.iter().map(|f| f.height).sum::<usize>() <= SITE_LIMIT);
            }
            Err(_) => rejected += 1,
        }
    }
    assert!(rejected > N / 2 && accepted > 0, "accepted {} rejected {}", accepted, rejected);
}

#[test]
fn verify_mailbox_manifest_never_accepts_a_mutated_manifest() {
    let mut r = Rng::new(0x5eed_0005);
    let owner = account_from_seed([8; 32]);
    let (_, public) = derive_mailbox(&[1u8; 64], 0);
    let good = mailbox_manifest(&owner, &public, 2);
    assert_eq!(verify_mailbox_manifest(&good), Ok((owner.address.clone(), 2)));
    for _ in 0..N / 2 {
        let m = match r.below(4) { 0 | 1 => mutate_value(&good, &mut r), 2 => { let mut g = good.clone(); g["govde"] = json!(mutate_str(good["govde"].as_str().unwrap(), &mut r)); g } _ => random_json(&mut r, 0) };
        let text = m.to_string();
        if guard("verify_mailbox_manifest", &text, || verify_mailbox_manifest(&m)).is_ok() {
            assert_eq!((&m["govde"], &m["imza"]), (&good["govde"], &good["imza"]), "accepted a changed mailbox manifest: {}", text);
        }
    }
}

// ---------------------------------------------------------------- bind_decode
#[test]
fn bind_decode_signature_is_not_transferable() {
    let mut r = Rng::new(0x5eed_0006);
    let jj1 = write_address(&account_from_seed([3; 32]).address).unwrap();
    let t = 1_800_000_000_000i64;
    let eth_secret = "11".repeat(32);
    let eth = eth_address(&eth_secret).unwrap();
    let eth_rec = json!({ "isim": "alice.eth", "adres": jj1, "zaman": t, "imza": eth_sign(&eth_secret, &bind_text("alice.eth", &jj1, t)).unwrap() });
    let sol_secret = "22".repeat(32);
    let sol = sol_address(&sol_secret).unwrap();
    let sol_rec = json!({ "isim": "bob.sol", "adres": jj1, "zaman": t, "imza": sol_sign(&sol_secret, &bind_text("bob.sol", &jj1, t)).unwrap(), "imzalayan": sol });
    let other_name = json!({ "isim": "carol.base.eth", "adres": jj1, "zaman": t, "imza": eth_sign(&eth_secret, &bind_text("carol.base.eth", &jj1, t)).unwrap() });
    let templates = [(eth_rec, "alice.eth", eth.clone()), (sol_rec, "bob.sol", sol.clone()), (other_name, "carol.base.eth", eth.clone())];
    for (rec, name, signer) in &templates { let b = bind_decode(rec).expect("valid record"); assert_eq!((b.name_.as_str(), b.signer.as_str(), b.time_), (*name, signer.as_str(), t)); }
    for i in 0..N {
        let (rec, name, signer) = &templates[i % templates.len()];
        let m = match r.below(10) { 0..=6 => mutate_value(rec, &mut r), 7 => mutate_json_text(rec, &mut r).unwrap_or(Value::Null), _ => random_json(&mut r, 0) };
        let text = m.to_string();
        if let Ok(b) = guard("bind_decode", &text, || bind_decode(&m)) {
            let adres = m["adres"].as_str().unwrap_or("");
            assert!(is_bridge_name(&b.name_) && b.time_ > 0, "{}", text);
            assert_eq!(read_address(adres).as_deref(), Some(b.address.as_str()), "{}", text);
            let same_text = b.name_ == *name && adres == jj1 && b.time_ == t;
            if !same_text { assert_ne!(&b.signer, signer, "the signature of {} also 'signs' {} / {} / {}", name, b.name_, adres, b.time_); }
            if name.ends_with(".sol") && rec["isim"] == m["isim"] { assert!(same_text, "a .sol record decoded with another text: {}", text); }
        }
    }
}

// ---------------------------------------------------------------- apply_tx
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }

#[test]
fn apply_tx_never_applies_a_mutated_tx_and_keeps_supply() {
    let mut r = Rng::new(0x5eed_0007);
    let a: Vec<Account> = (1..=4u8).map(acct).collect();
    let prober = &a[3];
    let mut base = State::empty();
    base.height = 10;
    for x in &a { base.balance.insert(x.address.clone(), 1000 * UNIT); }
    base.supply = 4000 * UNIT;
    base.names.insert("beta", Name { owner: a[1].address.clone(), expiry: 1_000_000, reg: -1, prev_end: -1 });
    let plain = Config { difficulty: 1, probers: vec![prober.address.clone()], transfer_height: Some(1), ..Default::default() };
    let strict = Config { fee_height: Some(1), ..plain.clone() };
    let named = Config { network: Some("fuzznet".into()), network_sig_height: Some(1), ..plain.clone() };
    let probe = |net: Option<&str>| { let mut f = vec![("tur", json!("deneme")), ("gon", json!(prober.address)), ("dugum", json!(a[1].address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(0))]; if let Some(n) = net { f.push(("ag", json!(n))); } prober.signed(f) };
    let txs = |net: Option<&str>| vec![
        transfer_tx_(&a[0], &a[1].address, 5 * UNIT, MIN_FEE, 0, net),
        name_tx(&a[0], "alpha", 0, net),
        transfer_tx(&a[1], "beta", &a[2].address, MIN_FEE, 0, net),
        probe(net),
    ];
    let mut cases: Vec<(&Config, Value)> = Vec::new();
    for t in txs(None) { cases.push((&plain, t.clone())); cases.push((&strict, t)); }
    for t in txs(Some("fuzznet")) { cases.push((&named, t)); }
    // a lock, and a claim of one that is there (the secret is 07 07 ...)
    base.swaps.lock("ab".repeat(32), jj_core::swap::Lock { from: a[0].address.clone(), to: a[2].address.clone(), amount: UNIT, hash: "4bb06f8e4e3a7715d201d573d0aa423762e55dabd61a2c02278fa56cc6d294e0".into(), height: 1000, time: 0, returns: None });
    base.supply += UNIT;
    let swaps = Config { swap_height: Some(1), ..strict.clone() };
    for t in [
            a[1].signed(vec![("tur", json!("takas-kilit")), ("gon", json!(a[1].address)), ("al", json!(a[2].address)), ("miktar", json!(3 * UNIT)), ("ozet", json!("cd".repeat(32))), ("son", json!(500)), ("vakit", json!(1000)), ("ucret", json!(MIN_FEE)), ("sira", json!(0))]),
            a[2].signed(vec![("tur", json!("takas-al")), ("gon", json!(a[2].address)), ("kilit", json!("ab".repeat(32))), ("acar", json!("07".repeat(32))), ("ucret", json!(MIN_FEE)), ("sira", json!(0))]),
    ] { cases.push((&swaps, t)); }
    cases.push((&plain, a[2].signed(vec![("tur", json!("bag")), ("gon", json!(a[2].address)), ("odul", json!(a[0].address)), ("sira", json!(0))])));
    for (cfg, t) in &cases {
        let mut d = base.clone();
        assert_eq!(apply_tx(&mut d, t, cfg), None, "template must be valid: {}", t);
        sum_ok_with_fee(&d, t).unwrap();
        assert_eq!(apply_tx(&mut d, t, cfg), Some("seq"), "the same tx must not apply twice: {}", t);
    }
    for i in 0..N {
        let (cfg, t) = &cases[i % cases.len()];
        let m = match r.below(10) { 0..=6 => mutate_value(t, &mut r), 7 => mutate_json_text(t, &mut r).unwrap_or(Value::Null), _ => random_json(&mut r, 0) };
        let text = m.to_string();
        let mut d = base.clone();
        let res = guard("apply_tx", &text, || apply_tx(&mut d, &m, cfg));
        if res.is_none() {
            assert_eq!(&m, t, "a changed tx was applied: {}", text);
            sum_ok_with_fee(&d, &m).unwrap_or_else(|e| panic!("{} after {}", e, text));
            let from = m["gon"].as_str().unwrap();
            assert_eq!(d.seq.get(from).copied(), Some(base.seq.get(from).copied().unwrap_or(0) + 1));
        }
    }
}

/// The same for the compact prober record: edits that break the signature never apply; edits that are signed again reach the checks behind
/// it, and what applies has the one exact form.
#[test]
fn a_changed_prober_record_applies_only_in_the_exact_form() {
    use jj_core::probes;
    let mut r = Rng::new(0x5eed_0018);
    let (prober, mut n) = (acct(4), (1..=4u8).map(|i| acct(i).address).collect::<Vec<_>>());
    n.sort();
    let cfg = Config { difficulty: 1, probers: vec![prober.address.clone()], fee_height: Some(1), score_height: Some(1), prober_set_height: Some(1), prober_record_height: Some(1), ..Default::default() };
    let mut base = State::empty();
    base.height = 10;
    base.probe_lists.insert(prober.address.clone(), probes::ProbeList { first: 9, last: 9, records: 1, only: false, nodes: std::sync::Arc::new(n[..2].iter().map(|x| probes::Seen { node: x.as_str().into(), height: 9, record: 1 }).collect()) });
    let fields = |sonuc: &str, yeni: &str| vec![("tur", json!(probes::KIND)), ("gon", json!(prober.address)), ("liste", json!(base.probe_lists[&prober.address].digest())), ("sonuc", json!(sonuc)), ("yeni", json!(yeni)), ("sira", json!(0))];
    let t = prober.signed(fields("8061", &format!("{}80{}12", n[2], n[3])));
    assert_eq!(apply_tx(&mut base.clone(), &t, &cfg), None, "template must be valid");
    let (mut applied, mut refused) = (0, 0);
    for i in 0..N {
        let mut m = match r.below(10) { 0..=3 => mutate_value(&t, &mut r), 4 => mutate_json_text(&t, &mut r).unwrap_or(Value::Null), 5 => random_json(&mut r, 0),
            // close to valid: random bytes and addresses in the two result fields
            _ => {
                let hex = |r: &mut Rng, k: usize| (0..r.below(k)).map(|_| format!("{:02x}", [0x00, 0x80, 0x55, 0xaa, 0x03, 0x10][r.below(6)])).collect::<String>();
                let sonuc = hex(&mut r, 4);
                let yeni: String = (0..r.below(4)).map(|_| n[r.below(4)].clone() + &hex(&mut r, 3)).collect();
                prober.signed(fields(&sonuc, &yeni))
            } };
        if i % 2 == 0 { if let Some(o) = m.as_object().cloned() { let mut o = o; o.shift_remove("imza"); m = prober.signed(o.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()); } }
        let mut d = base.clone();
        if guard("apply_tx", &m.to_string(), || apply_tx(&mut d, &m, &cfg)).is_some() { assert!(d.prober_score.is_empty() && d.seq.is_empty()); refused += 1; continue; }
        if !probes::is_record(&m) { continue; }          // an edit turned it into another kind
        applied += 1;
        let x = probes::parse(m.as_object().unwrap(), false, probes::size_limit(5000)).unwrap();
        assert_eq!(m["sonuc"], json!(hex::encode(&x.numbered)));
        assert_eq!(m["yeni"], json!(x.new.iter().map(|(n, b)| format!("{}{:02x}", n, b)).collect::<String>()));
        let names: std::collections::BTreeSet<_> = d.probe_lists[&prober.address].nodes.iter().map(|x| x.node.clone()).collect();
        assert_eq!(names.len(), 2 + x.new.len(), "a node twice: {}", m);
        assert!(d.prober_score.values().flat_map(|w| w.values()).flat_map(|c| c.values()).all(|p| (0.0..=1.0).contains(p)));
    }
    assert!(applied > 100 && refused > 1000, "{} applied, {} refused", applied, refused);
}

// ---------------------------------------------------------------- add_block
fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let height = z.height_at(parent) + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": txs, "odeme": Value::Object(payouts), "nonce": 0 });
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}

#[test]
fn add_block_keeps_invariants_for_any_accepted_block() {
    let mut r = Rng::new(0x5eed_0008);
    const NOW: i64 = 1_800_000_000_000;
    let (miner, other) = (acct(9), acct(10));
    // difficulty 0: every hash is "enough", so mutated blocks with a recomputed hash get past the proof of work and reach the tx and payout rules
    let mut z = Chain::new_(Config { difficulty: 0, ..Default::default() });
    let mut templates = Vec::new();
    for h in 0..3 {
        let txs = if h == 1 { vec![transfer_tx_(&miner, &other.address, UNIT, 0, 0, None)] } else { vec![] };
        let tip = z.tip.clone();
        let b = block_on(&z, &tip, &miner.address, txs);
        z.add_block(&b, NOW).expect("template block");
        templates.push(b);
    }
    let tip = z.tip.clone();
    templates.push(block_on(&z, &tip, &other.address, vec![transfer_tx_(&other, &miner.address, UNIT / 2, 0, 0, None)]));
    let mut accepted = 0;
    for _ in 0..N {
        let t = r.pick(&templates).clone();
        let mut b = match r.below(10) { 0..=7 => mutate_value(&t, &mut r), 8 => mutate_json_text(&t, &mut r).unwrap_or(Value::Null), _ => random_json(&mut r, 0) };
        if b.is_object() && r.chance(70) { let h = block_hash(&b); b["hash"] = json!(h); }
        let text = b.to_string();
        let res = guard("add_block", &text, || z.add_block(&b, NOW));
        if res.is_ok() {
            accepted += 1;
            let h = b["hash"].as_str().unwrap().to_string();
            let prev = z.blocks[&h].prev.text();
            assert_eq!(z.height_at(&h), z.height_at(&prev) + 1);
            assert_eq!(z.block(&h).as_deref(), Some(&b));
            if let Some(d) = z.states.get(&h) { sum_ok(d).unwrap_or_else(|e| panic!("{} after accepting {}", e, text)); }
        }
    }
    sum_ok(z.state()).unwrap();
    assert!(accepted > 0, "no mutated block was accepted at difficulty 0 (the mutator should find valid siblings)");
}

// ---------------------------------------------------------------- open_keystore
/// A keystore in the wallet's format with a tiny scrypt cost (N = 16) so thousands of opens stay fast. open_keystore reads N, r, p
/// from the record itself, so this is the same code path as a real keystore (write_keystore always uses N = 32768).
fn keystore_n16(words: &str, password: &str) -> Value {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes256Gcm, Nonce};
    let (salt, iv) = ([5u8; 16], [6u8; 12]);
    let params = scrypt::Params::new(4, 8, 1, 32).unwrap();
    let mut key = [0u8; 32];
    scrypt::scrypt(password.as_bytes(), &salt, &params, &mut key).unwrap();
    let c = Aes256Gcm::new_from_slice(&key).unwrap().encrypt(Nonce::from_slice(&iv), words.as_bytes()).unwrap();
    let (data, tag) = c.split_at(c.len() - 16);
    json!({ "surum": 1, "ag": "JJ", "kdf": { "ad": "scrypt", "N": 16, "r": 8, "p": 1, "tuz": hex::encode(salt) },
        "sifre": { "ad": "aes-256-gcm", "iv": hex::encode(iv), "veri": hex::encode(data), "etiket": hex::encode(tag) }, "adresler": [] })
}

#[test]
fn open_keystore_opens_to_the_original_or_not_at_all() {
    let mut r = Rng::new(0x5eed_0009);
    let (words, pw) = ("fuzz words are not checked by open_keystore", "correct horse");
    let good = keystore_n16(words, pw);
    assert_eq!(open_keystore(&good, pw).as_deref(), Ok(words));
    assert_eq!(open_keystore(&good, "wrong"), Err("wrong password"));
    let mut skipped = 0;
    for _ in 0..N {
        let m = match r.below(10) { 0..=6 => mutate_value(&good, &mut r), 7 => mutate_json_text(&good, &mut r).unwrap_or(Value::Null), _ => random_json(&mut r, 0) };
        // scrypt cost comes from the record: cap it for random input (memory = 128 * r * N bytes; a hostile file could ask for terabytes)
        let k = &m["kdf"];
        if k["N"].as_u64().map(|n| n > 1024).unwrap_or(false) || k["r"].as_u64().map(|x| x > 16).unwrap_or(false) || k["p"].as_u64().map(|x| x > 4).unwrap_or(false) { skipped += 1; continue; }
        let text = m.to_string();
        if let Ok(w) = guard("open_keystore", &text, || open_keystore(&m, pw)) { assert_eq!(w, words, "a changed keystore opened to other words: {}", text); }
    }
    assert!(skipped < N / 2, "too many skipped: {}", skipped);
}

// ---------------------------------------------------------------- open_envelope
#[test]
fn open_envelope_opens_to_the_original_or_not_at_all() {
    let mut r = Rng::new(0x5eed_000a);
    let (secret, public) = derive_mailbox(&[4u8; 64], 0);
    let (other, _) = derive_mailbox(&[5u8; 64], 0);
    let text = "{\"ic\":\"fuzz\",\"imza\":\"00\"}";
    let good = seal_envelope(text, &public).expect("seal");
    assert_eq!(open_envelope(&good, &secret).as_deref(), Some(text));
    assert_eq!(open_envelope(&good, &other), None);
    for _ in 0..N {
        let m = match r.below(10) { 0..=6 => mutate_value(&good, &mut r), 7 => mutate_json_text(&good, &mut r).unwrap_or(Value::Null), _ => random_json(&mut r, 0) };
        let s = m.to_string();
        let got = guard("open_envelope", &s, || open_envelope(&m, &secret));
        assert!(got.is_none() || got.as_deref() == Some(text), "a changed envelope opened to other text: {} -> {:?}", s, got);
    }
}

// The XRP Ledger as the other chain of a swap (src/xrp.rs): bytes, addresses, conditions, and whole swaps against a small model of the ledger. The byte strings
// are from the tests of Ripple's own library (XRPLF/xrpl.js at 8cb95b6, ripple-binary-codec/test/fixtures/escrow-*, ripple-keypairs/test/fixtures/api.json).
// Run: cargo test --release --test xrp_rules
use ed25519_dalek::SigningKey;
use jj_core::other::{Other, Place};
use jj_core::xrp::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

fn key(n: u8) -> SigningKey { SigningKey::from_bytes(&[n; 32]) }
const SECRET: [u8; 32] = [9; 32];
fn hash() -> [u8; 32] { Sha256::digest(SECRET).into() }

#[test]
fn ripemd160_is_the_standard_one() {
    for (m, h) in [("", "9c1185a5c5e9fc54612808977ee8f548b2258d31"), ("abc", "8eb208f7e05d987a9b044a8e98c6b087f15a0bfc"), ("abcdefghijklmnopqrstuvwxyz", "f71c27109c692c1b56bbdceb5b9d2865b3708dbc"), ("12345678901234567890123456789012345678901234567890123456789012345678901234567890", "9b752e45573d4b39f4dbd3323cab82bf63326bfb")] { assert_eq!(hex::encode(ripemd160(m.as_bytes())), h); }
}
#[test]
fn addresses_are_the_ones_of_their_library() {
    for (public, address) in [("ED01FA53FA5A7E77798F882ECE20B1ABC00BB358A9E55A202D0D0676BD0CE37A63", "rLUEXYuLiQptky37CqLcm9USQpPiz5rkpD"), ("030D58EB48B4420B1F7B9DF55087E0E29FEF0E8468F9A6825B01CA2C361042D435", "rU6K7V3Po4snVhBBaU29sesqs2qTQJWDw1")] {
        let a = address_of(&hex::decode(public).unwrap());
        assert_eq!((write_address(&a).as_str(), read_address(address)), (address, Some(a)));
        for i in 0..address.len() { for c in "rpsh9zA".chars() { let mut w: Vec<char> = address.chars().collect(); if w[i] != c { w[i] = c; assert_eq!(read_address(&w.iter().collect::<String>()), None); } } }
    }
    assert_eq!(write_address(&[0; 20]), "rrrrrrrrrrrrrrrrrrrrrhoLvTp", "the address of nobody, with many zeros in front");
    for bad in ["", "r", "0rLUEXYuLiQptky37CqLcm9USQpPiz5rkp", "rLUEXYuLiQptky37CqLcm9USQpPiz5rkpDr", "rrrrrrrrrrrrrrrrrrrrhoLvTp"] { assert_eq!(read_address(bad), None, "{}", bad); }
}
#[test]
fn the_bytes_are_the_ones_of_their_library() {
    let cases = [
        (r#"{"Account":"r4jQDHCUvgcBAa5EzcB1D8BHGcjYP9eBC2","Amount":"100","CancelAfter":630000001,"Condition":"A0258020E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855810100","Destination":"rHb9CJAWyB4rj91VRWn96DkukG4bwdtyTh","DestinationTag":23480,"FinishAfter":630000000,"TransactionType":"EscrowCreate"}"#,
         "1200012E00005BB82024258D09812025258D0980614000000000000064701127A0258020E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B8558101008114EE5F7CF61504C7CF7E0C22562EB19CC7ACB0FCBA8314B5F762798A53D543A014CAF8B297CFF8F2F937E8"),
        (r#"{"Account":"r4jQDHCUvgcBAa5EzcB1D8BHGcjYP9eBC2","OfferSequence":25,"Owner":"r4jQDHCUvgcBAa5EzcB1D8BHGcjYP9eBC2","TransactionType":"EscrowCancel"}"#,
         "1200042019000000198114EE5F7CF61504C7CF7E0C22562EB19CC7ACB0FCBA8214EE5F7CF61504C7CF7E0C22562EB19CC7ACB0FCBA"),
    ];
    for (j, b) in cases { assert_eq!(hex::encode_upper(Tx::read(&serde_json::from_str(j).unwrap()).unwrap().bytes()), b); }
    // a real one from the main network, with its hash
    let t = json!({ "Account": "rMYPppnVNQ7crMizv8D6wF45kYuSupygyr", "Fee": "10", "Flags": 2147483648u32, "OfferSequence": 2, "Owner": "rMYPppnVNQ7crMizv8D6wF45kYuSupygyr", "Sequence": 3, "SigningPubKey": "028DB04DA8B702272B2A29FAF3DBCF40D01386208E6A9541DB497BE962FEF96A9C", "TransactionType": "EscrowFinish",
        "TxnSignature": "3045022100E3C860D54E88AFA8584FBED99AA38BCB512AB1D69D87F3F71EF38ACB6EA4B7A202204CC1BB34DAA221416DB8946B583D4F33C7E22C130F9FA49353FB6ADB2DF6C69D" });
    assert_eq!(Tx::read(&t).unwrap().hash(), "1A76D4BA47A53A66B539D4BD4C30826A5E51C78D0B7344758EACAC77A6753C3C");
    // a claim with condition and secret: their signed answer and its id
    let blob = "12000222800000002400000001201900000002201B0000006668400000000000000C732102A8A44DB3D4C73EEEE11DFE54D2029103B776AA8A8D293A91D645977C9DF5F54474473045022100E25FC5955339151288F286174BC6C13FBEADC0BFAC4B6E60C24CA5B08564FB4E0220563051FC7730B3970A174A9302FB7F3D560237B259BC8BE5468462A1C9A8CB4F70102074686973206D757374206861766520333220636861726163746572732E2E2E2E701120712C36933822AD3A3D136C5DF97AA863B69F9CE88B2D6CE6BDD11BFDE290C19D8114B3263BD0A9BF9DFDBBBBD07F536355FF477BF0E98214B5F762798A53D543A014CAF8B297CFF8F2F937E8";
    let t = json!({ "TransactionType": "EscrowFinish", "Account": "rHLEki8gPUMnF72JnuALvnAMRhRemzhRke", "Owner": "rHb9CJAWyB4rj91VRWn96DkukG4bwdtyTh", "OfferSequence": 2, "Condition": "712C36933822AD3A3D136C5DF97AA863B69F9CE88B2D6CE6BDD11BFDE290C19D", "Fulfillment": "74686973206D757374206861766520333220636861726163746572732E2E2E2E",
        "Flags": 2147483648u32, "LastLedgerSequence": 102, "Fee": "12", "Sequence": 1, "SigningPubKey": "02A8A44DB3D4C73EEEE11DFE54D2029103B776AA8A8D293A91D645977C9DF5F544", "TxnSignature": "3045022100E25FC5955339151288F286174BC6C13FBEADC0BFAC4B6E60C24CA5B08564FB4E0220563051FC7730B3970A174A9302FB7F3D560237B259BC8BE5468462A1C9A8CB4F" });
    let t = Tx::read(&t).unwrap();
    assert_eq!((hex::encode_upper(t.bytes()).as_str(), t.hash().as_str()), (blob, "57403FD0788EB7CCB25A255A3B0B509ED727DB83AE7950402DBACB999A2576B3"));
    // a field that is not known: not read at all
    let mut other = serde_json::to_value(json!({ "TransactionType": "EscrowCancel", "Account": "rHLEki8gPUMnF72JnuALvnAMRhRemzhRke" })).unwrap();
    assert!(Tx::read(&other).is_some());
    other["Memos"] = json!([]);
    assert!(Tx::read(&other).is_none());
}
#[test]
fn a_signature_and_a_condition() {
    // api.json: the key, the message and the signature of their ed25519 example
    let k = SigningKey::from_bytes(&hex::decode("B4C4E046826BD26190D09715FC31F4E6A728204EADD112905B08B14B7F15C4F3").unwrap().try_into().unwrap());
    assert_eq!(hex::encode_upper(ed25519_dalek::Signer::sign(&k, b"test message").to_bytes()), "CB199E1BFD4E3DAA105E4832EEDFA36413E1F44205E4EFB9E27E826044C21E3E2E848BBC8195E8959BADF887599B7310AD1B7047EF11B682E0D068F73749750E");
    let mut t = Tx { kind: 4, ..Default::default() };
    t.sign(&k);
    let unsigned = Tx { signature: None, ..t.clone() };
    let sig = ed25519_dalek::Signature::from_slice(t.signature.as_ref().unwrap()).unwrap();
    assert!(ed25519_dalek::Verifier::verify(&k.verifying_key(), &[b"STX\0", &unsigned.bytes()[..]].concat(), &sig).is_ok());
    // the empty secret of their example has cost 0; ours always says 32
    let c = condition(&hash());
    assert_eq!((c.len(), c[..4].to_vec(), c[36..].to_vec()), (39, vec![0xA0, 0x25, 0x80, 0x20], vec![0x81, 1, 32]));
    assert_eq!(secret_in(&fulfillment(&SECRET), &hash()), Some(SECRET.to_vec()));
    for n in [0usize, 1, 64, 128] { let s = vec![3u8; n]; let h: [u8; 32] = Sha256::digest(&s).into(); let f = [&[0xA0, (n + 2) as u8, 0x80, n as u8][..], &s].concat(); if n > 0 { assert_eq!(secret_in(&f, &h), Some(s)); } }
    assert_eq!(secret_in(&fulfillment(&[8; 32]), &hash()), None);
}
/// A transaction does not say for which network it is. So the same words give different keys for the two networks.
#[test]
fn every_network_has_a_key_of_its_own() {
    let seed = [5u8; 64];
    let (a, b) = (Xrp::key(&seed, 0, MAIN).unwrap(), Xrp::key(&seed, 0, TEST).unwrap());
    assert_ne!(a.to_bytes(), b.to_bytes());
    assert_ne!(a.to_bytes(), Xrp::key(&seed, 1, MAIN).unwrap().to_bytes());
    assert_ne!(Xrp::key(&seed, 1, MAIN).unwrap().to_bytes(), b.to_bytes(), "not the key of the next account either");
}

// ---------------------------------------------------------------- the ledger, as far as escrows need it
#[derive(Clone)]
struct Escrow { to: String, amount: u64, condition: Vec<u8>, cancel: Option<u32>, finish: Option<u32> }
#[derive(Default)]
pub struct Ledger { seq: u32, close: u32, network: u64, balance: BTreeMap<String, u64>, sequence: BTreeMap<String, u32>, open: BTreeMap<(String, u32), Escrow>, all: Vec<(Vec<String>, Value)>, waiting: Vec<Vec<u8>>, off: bool, lose: bool }
impl Ledger {
    /// back from the bytes to the JSON, by trying: every transaction that was made in these tests is kept by its bytes
    fn close(&mut self, unix: i64, known: &BTreeMap<Vec<u8>, Tx>) {
        self.seq += 1;
        let parent = self.close;
        self.close = (unix / 1000 - 946_684_800) as u32;
        for b in std::mem::take(&mut self.waiting) {
            let t = known[&b].clone();
            let (from, fee) = (write_address(&t.account), t.fee.unwrap());
            if t.sequence != self.sequence.get(&from).copied() || t.last.unwrap() < self.seq { continue; }
            let have = self.balance.get_mut(&from).unwrap();
            *have -= fee;
            *self.sequence.get_mut(&from).unwrap() += 1;
            let own = |o: &Option<Address>| write_address(&o.unwrap());
            let mut who = vec![from.clone()];
            let result = match t.kind {
                1 => {
                    let to = own(&t.to);
                    if !self.balance.contains_key(&to) { "tecNO_DST" } else {
                        *self.balance.get_mut(&from).unwrap() -= t.amount.unwrap();
                        self.open.insert((from.clone(), t.sequence.unwrap()), Escrow { to: to.clone(), amount: t.amount.unwrap(), condition: t.condition.clone().unwrap(), cancel: t.cancel, finish: t.finish });
                        who.push(to);
                        "tesSUCCESS"
                    }
                }
                kind => {
                    let at = (own(&t.owner), t.offer.unwrap());
                    match self.open.get(&at).cloned() {
                        None => "tecNO_TARGET",
                        Some(e) => {
                            let over = e.cancel.map_or(false, |c| parent > c);
                            let good = if kind == 2 { !over && e.finish.map_or(true, |f| parent > f) && t.condition.as_ref() == Some(&e.condition) && t.secret.as_ref().map_or(false, |f| Sha256::digest(&f[4..])[..] == e.condition[4..36] && f[3] == e.condition[38]) } else { over };
                            if good { self.open.remove(&at); let gets = if kind == 2 { e.to.clone() } else { at.0.clone() }; *self.balance.get_mut(&gets).unwrap() += e.amount; who.extend([at.0, e.to]); "tesSUCCESS" } else if kind == 2 && !over { "tecCRYPTOCONDITION_ERROR" } else { "tecNO_PERMISSION" }
                        }
                    }
                }
            };
            self.all.push((who, json!({ "tx": to_json(&t), "meta": { "TransactionResult": result }, "validated": true, "ledger": self.seq })));
        }
    }
    fn say(&mut self, m: &str, p: &Value) -> Option<Value> {
        if self.off { return None; }
        let a = p["account"].as_str().unwrap_or("").to_string();
        Some(match m {
            "server_info" => json!({ "info": { "network_id": self.network, "validated_ledger": { "seq": self.seq, "reserve_base_xrp": 1, "reserve_inc_xrp": 0.2 } } }),
            "account_info" => match self.balance.get(&a) { None => json!({ "error": "actNotFound" }), Some(b) => json!({ "account_data": { "Balance": b.to_string(), "Sequence": self.sequence[&a], "OwnerCount": self.open.keys().filter(|k| k.0 == a).count() } }) },
            "account_tx" => {
                let from = p["marker"]["seq"].as_u64().unwrap_or(0) as usize;
                assert_eq!(p["forward"], true);
                let l: Vec<Value> = self.all.iter().filter(|t| t.0.contains(&a) && t.1["ledger"].as_u64() >= p["ledger_index_min"].as_u64()).map(|t| t.1.clone()).collect();
                let mut v = json!({ "transactions": l.iter().skip(from).take(200).collect::<Vec<_>>() });
                if from + 200 < l.len() { v["marker"] = json!({ "seq": from + 200 }); }
                v
            }
            "ledger_entry" => if self.open.contains_key(&(p["escrow"]["owner"].as_str()?.to_string(), p["escrow"]["seq"].as_u64()? as u32)) { json!({ "node": {} }) } else { json!({ "error": "entryNotFound" }) },
            "submit" => { if !self.lose { self.waiting.push(hex::decode(p["tx_blob"].as_str()?).ok()?); } json!({ "engine_result": "tesSUCCESS" }) }
            _ => panic!("{}", m),
        })
    }
}
fn to_json(t: &Tx) -> Value {
    let mut v = json!({ "TransactionType": match t.kind { 1 => "EscrowCreate", 2 => "EscrowFinish", _ => "EscrowCancel" }, "Account": write_address(&t.account), "hash": t.hash() });
    for (k, x) in [("Flags", t.flags), ("Sequence", t.sequence), ("DestinationTag", t.tag), ("OfferSequence", t.offer), ("LastLedgerSequence", t.last), ("CancelAfter", t.cancel), ("FinishAfter", t.finish)] { if let Some(x) = x { v[k] = json!(x); } }
    for (k, x) in [("Amount", t.amount), ("Fee", t.fee)] { if let Some(x) = x { v[k] = json!(x.to_string()); } }
    for (k, x) in [("SigningPubKey", &t.key), ("TxnSignature", &t.signature), ("Fulfillment", &t.secret), ("Condition", &t.condition)] { if let Some(x) = x { v[k] = json!(hex::encode_upper(x)); } }
    for (k, x) in [("Owner", t.owner), ("Destination", t.to)] { if let Some(x) = x { v[k] = json!(write_address(&x)); } }
    assert_eq!(Tx::read(&v).as_ref(), Some(t));
    v
}
/// the model's way back from bytes: the fields one after the other
fn from_bytes(b: &[u8]) -> Tx {
    let mut t = Tx { kind: u16::from_be_bytes([b[1], b[2]]), ..Default::default() };
    let mut i = 3;
    let n4 = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    while i < b.len() {
        match b[i] {
            0x22 => { t.flags = Some(n4(i + 1)); i += 5; } 0x24 => { t.sequence = Some(n4(i + 1)); i += 5; } 0x2E => { t.tag = Some(n4(i + 1)); i += 5; }
            0x20 => { let v = Some(n4(i + 2)); match b[i + 1] { 25 => t.offer = v, 27 => t.last = v, 36 => t.cancel = v, 37 => t.finish = v, x => panic!("{}", x) } i += 6; }
            c @ (0x61 | 0x68) => { let v = Some(u64::from_be_bytes(b[i + 1..i + 9].try_into().unwrap()) & !(1 << 62)); if c == 0x61 { t.amount = v } else { t.fee = v } i += 9; }
            c @ (0x70 | 0x73 | 0x74) => { let at = if c == 0x70 { i + 2 } else { i + 1 }; let v = Some(b[at + 1..at + 1 + b[at] as usize].to_vec()); match (c, b[i + 1]) { (0x73, _) => t.key = v, (0x74, _) => t.signature = v, (_, 16) => t.secret = v, _ => t.condition = v } i = at + 1 + b[at] as usize; }
            c @ 0x81..=0x83 => { let v: Address = b[i + 2..i + 22].try_into().unwrap(); match c { 0x81 => t.account = v, 0x82 => t.owner = Some(v), _ => t.to = Some(v) } i += 22; }
            x => panic!("field {:x}", x),
        }
    }
    assert_eq!(t.bytes(), b);
    t
}
struct World { l: RefCell<Ledger>, now: Cell<i64>, nodes: Vec<String> }
const XRP: i64 = 1_000_000;
impl World {
    fn new(net: Net) -> World {
        let w = World { l: RefCell::new(Ledger { seq: 100, network: net.id, ..Default::default() }), now: Cell::new(1_800_000_000_000), nodes: (0..net.about().nodes_needed).map(|i| i.to_string()).collect() };
        for n in [1, 2] { let a = write_address(&address_of(&[&[0xED][..], key(n).verifying_key().as_bytes()].concat())); w.l.borrow_mut().balance.insert(a.clone(), 100 * XRP as u64); w.l.borrow_mut().sequence.insert(a, 7); }
        w
    }
    fn with<T>(&self, n: u8, net: Net, f: impl FnOnce(&Xrp) -> T) -> T { let ask = |_: &str, m: &str, p: Value| self.l.borrow_mut().say(m, &p); f(&Xrp { key: key(n), net, nodes: &self.nodes, ask: &ask }) }
    fn pass(&self, seconds: i64) {
        self.now.set(self.now.get() + seconds * 1000);
        for _ in 0..2 { let known = self.l.borrow().waiting.iter().map(|b| (b.clone(), from_bytes(b))).collect(); self.l.borrow_mut().close(self.now.get(), &known); }
    }
}
fn lock_of(w: &World, net: Net, end: i64) -> String { let to = w.with(2, net, |x| x.address()); w.with(1, net, |x| { let m = x.lock(&to, 30 * XRP, &hash(), end, w.now.get()).unwrap(); x.send(&m.bytes); m.id }) }

#[test]
fn a_lock_is_made_found_taken_and_shows_the_secret() {
    for net in [TEST, MAIN] {
        let w = World::new(net);
        let end = w.now.get() + 7_200_000;
        let (buyer, seller) = (w.with(1, net, |x| x.address()), w.with(2, net, |x| x.address()));
        let h = hex::encode(hash());
        let id = lock_of(&w, net, end);
        assert_eq!(w.with(1, net, |x| x.place(&id)), Ok(Place::Nowhere));
        w.pass(5);
        assert_eq!(w.with(1, net, |x| x.place(&id)), Ok(Place::Open));
        let (found, _) = w.with(2, net, |x| x.find(&buyer, &h)).unwrap();
        let (i, l) = &found[0];
        let end_of = |x: &str| x.rsplit_once('/').unwrap().0.to_string();
        assert_eq!((found.len(), end_of(i), l.to.as_str(), l.amount, l.plain_sha256, l.is_final, l.coin.as_str(), l.end), (1, end_of(&id), seller.as_str(), 30 * XRP, true, true, net.coin, end));
        assert!(w.with(2, net, |x| x.find(&buyer, &"00".repeat(32))).unwrap().0.is_empty());
        assert_eq!(w.with(1, net, |x| x.shown(&id, &hash())), None);
        // a wrong secret is taken into the ledger as a failure, and opens nothing
        w.with(2, net, |x| x.take(&id, &hash(), &[1; 32])).unwrap();
        w.pass(5);
        assert_eq!((w.with(1, net, |x| x.place(&id)), w.with(1, net, |x| x.shown(&id, &hash()))), (Ok(Place::Open), None));
        w.with(2, net, |x| x.take(&id, &hash(), &SECRET)).unwrap();
        w.pass(5);
        assert_eq!(w.with(1, net, |x| x.place(&id)), Ok(Place::Taken(true)));
        assert_eq!(w.with(1, net, |x| x.shown(&id, &hash())), Some(SECRET.to_vec()));
        assert!(w.l.borrow().balance[&seller] > (129 * XRP) as u64);
    }
}
#[test]
fn back_to_the_sender_only_after_the_end() {
    let w = World::new(TEST);
    let id = lock_of(&w, TEST, w.now.get() + 600_000);
    w.pass(5);
    w.with(1, TEST, |x| x.refund(&id)).unwrap();
    w.pass(5);
    assert_eq!(w.with(1, TEST, |x| x.place(&id)), Ok(Place::Open), "too early");
    w.pass(601);
    // too late for the claim, but the secret is in the ledger all the same, and the buyer sees it: it is listed for the seller
    w.with(2, TEST, |x| x.take(&id, &hash(), &SECRET)).unwrap();
    w.pass(5);
    assert_eq!((w.with(1, TEST, |x| x.place(&id)), w.with(1, TEST, |x| x.shown(&id, &hash()))), (Ok(Place::Open), Some(SECRET.to_vec())));
    w.with(1, TEST, |x| x.refund(&id)).unwrap();
    w.pass(5);
    assert_eq!(w.with(1, TEST, |x| x.place(&id)), Ok(Place::Returned(true)));
}
/// What another program of a buyer could write into the lock, and the seller must not fall for
#[test]
fn a_lock_with_other_terms_is_seen() {
    let wrong: Vec<(&str, Box<dyn Fn(&mut Tx)>)> = vec![
        ("not before a time", Box::new(|t| t.finish = Some(t.cancel.unwrap() - 60))), ("no end", Box::new(|t| t.cancel = None)), ("a tag", Box::new(|t| t.tag = Some(5))),
        ("a secret of another length", Box::new(|t| t.condition.as_mut().unwrap()[38] = 31)), ("another kind of condition", Box::new(|t| t.condition.as_mut().unwrap()[1] = 0x26)),
    ];
    for (what, f) in wrong {
        let w = World::new(TEST);
        let (buyer, to) = (w.with(1, TEST, |x| x.address()), w.with(2, TEST, |x| x.address()));
        let made = w.with(1, TEST, |x| x.lock(&to, 30 * XRP, &hash(), w.now.get() + 7_200_000, w.now.get())).unwrap();
        let mut t = from_bytes(&made.bytes);
        f(&mut t);
        t.sign(&key(1));
        w.with(1, TEST, |x| x.send(&t.bytes()));
        w.pass(5);
        let (found, _) = w.with(2, TEST, |x| x.find(&buyer, &hex::encode(hash()))).unwrap();
        assert!(found.len() == 1 && !found[0].1.plain_sha256, "{}", what);
    }
}
#[test]
fn the_coin_is_bound_to_the_network_and_real_ones_need_three_servers() {
    let w = World::new(TEST);
    assert_eq!(w.with(1, TEST, |x| x.check()), Ok(()));
    w.l.borrow_mut().network = 0;
    assert!(w.with(1, TEST, |x| x.check()).unwrap_err().contains("Wrong network"));
    let mut w = World::new(MAIN);
    assert_eq!(w.with(1, MAIN, |x| x.check()), Ok(()));
    w.l.borrow_mut().network = 1;
    assert!(w.with(1, MAIN, |x| x.check()).unwrap_err().contains("Wrong network"));
    w.l.borrow_mut().network = 0;
    for few in [&["a"][..], &["a", "b", "a"]] { w.nodes = few.iter().map(|x| x.to_string()).collect(); assert!(w.with(1, MAIN, |x| x.check()).unwrap_err().contains("3 different")); }
    w.nodes = vec!["a".into(), "b".into(), "c".into()];
    w.l.borrow_mut().off = true;
    assert!(w.with(1, MAIN, |x| x.check()).unwrap_err().contains("does not answer"));
}
/// One server invents a lock, or hides a claim
#[test]
fn one_lying_server_changes_nothing() {
    let w = World::new(MAIN);
    let (buyer, seller) = (w.with(1, MAIN, |x| x.address()), w.with(2, MAIN, |x| x.address()));
    let made = w.with(1, MAIN, |x| x.lock(&seller, 30 * XRP, &hash(), w.now.get() + 7_200_000, w.now.get())).unwrap();
    let t = to_json(&from_bytes(&made.bytes));
    let lie = |u: &str, m: &str, p: Value| match m { "account_tx" if u == "1" => Some(json!({ "transactions": [{ "tx": t, "meta": { "TransactionResult": "tesSUCCESS" }, "validated": true }] })), "ledger_entry" if u == "1" => Some(json!({ "node": {} })), _ => w.l.borrow_mut().say(m, &p) };
    let h = hex::encode(hash());
    assert!(Xrp { key: key(2), net: MAIN, nodes: &w.nodes, ask: &lie }.find(&buyer, &h).unwrap().0.is_empty());
    assert!(Xrp { key: key(2), net: MAIN, nodes: &w.nodes, ask: &lie }.place(&made.id).is_err(), "they differ: nothing is concluded");
    // the lock is real now, and taken; the liar shows nothing of it
    w.with(1, MAIN, |x| x.send(&made.bytes));
    w.pass(5);
    w.with(2, MAIN, |x| x.take(&made.id, &hash(), &SECRET)).unwrap();
    w.pass(5);
    let hide = |u: &str, m: &str, p: Value| if u == "1" && m == "account_tx" { Some(json!({ "transactions": [] })) } else { w.l.borrow_mut().say(m, &p) };
    let buyer = Xrp { key: key(1), net: MAIN, nodes: &w.nodes, ask: &hide };
    assert_eq!(buyer.shown(&made.id, &hash()), Some(SECRET.to_vec()));
    assert!(buyer.place(&made.id).unwrap_err().contains("different things"), "not: it never arrived");
}
/// Hundreds of tiny payments to both addresses, before the claim and after it. What comes after it is not even read.
#[test]
fn a_claim_under_a_heap_of_junk_is_found() {
    let w = World::new(MAIN);
    let id = lock_of(&w, MAIN, w.now.get() + 7_200_000);
    w.pass(5);
    let who = vec![w.with(1, MAIN, |x| x.address()), w.with(2, MAIN, |x| x.address())];
    for i in 0..1800 {
        if i == 900 { w.with(2, MAIN, |x| x.take(&id, &hash(), &SECRET)).unwrap(); w.pass(5); }
        let l = w.l.borrow().seq; w.l.borrow_mut().all.push((who.clone(), json!({ "tx": { "TransactionType": "Payment", "hash": i.to_string() }, "meta": { "TransactionResult": "tesSUCCESS" }, "validated": true, "ledger": l })));
    }
    let asked = Cell::new(0);
    let count = |_: &str, m: &str, p: Value| { if m == "account_tx" { asked.set(asked.get() + 1); } w.l.borrow_mut().say(m, &p) };
    assert_eq!(Xrp { key: key(1), net: MAIN, nodes: &w.nodes, ask: &count }.shown(&id, &hash()), Some(SECRET.to_vec()));
    assert_eq!(asked.get(), 5, "the 900 before it, and no page more");
    assert_eq!((w.with(1, MAIN, |x| x.place(&id)), w.with(1, MAIN, |x| x.shown(&id, &hash()))), (Ok(Place::Taken(true)), Some(SECRET.to_vec())));
    let endless = |_: &str, m: &str, p: Value| if m == "account_tx" { Some(json!({ "transactions": [], "marker": 1 })) } else { w.l.borrow_mut().say(m, &p) };
    assert!(Xrp { key: key(1), net: MAIN, nodes: &w.nodes, ask: &endless }.place(&id).unwrap_err().contains("does not end"));
}
/// One server is silent, or names a wrong number: the claim reaches the ledger all the same. And no lock lives longer because a server names a late ledger.
#[test]
fn one_bad_server_cannot_hold_up_a_claim() {
    for which in 0..2 {
        let w = World::new(MAIN);
        let id = lock_of(&w, MAIN, w.now.get() + 7_200_000);
        w.pass(5);
        let bad = |u: &str, m: &str, p: Value| if u != "0" { w.l.borrow_mut().say(m, &p) } else if which == 0 { None } else { match m { "account_info" => Some(json!({ "account_data": { "Balance": "5000000", "Sequence": 99, "OwnerCount": 0 } })), "server_info" => Some(json!({ "info": { "network_id": 0, "validated_ledger": { "seq": 4_000_000_000u32 } } })), _ => w.l.borrow_mut().say(m, &p) } };
        let seller = Xrp { key: key(2), net: MAIN, nodes: &w.nodes, ask: &bad };
        seller.take(&id, &hash(), &SECRET).unwrap();
        w.pass(5);
        assert_eq!(w.with(1, MAIN, |x| x.place(&id)), Ok(Place::Taken(true)), "{}", which);
        if which == 1 { let t = from_bytes(&seller.lock(&w.with(1, MAIN, |x| x.address()), 1, &hash(), w.now.get() + 9_000_000, w.now.get()).unwrap().bytes); assert!(t.last.unwrap() < 1000); }
    }
}
#[test]
fn what_an_address_needs() {
    let w = World::new(TEST);
    // a new address cannot take anything: the seller hears it before the JJ are locked
    assert!(w.with(3, TEST, |x| x.can_take()).unwrap_err().contains("send 1 XRP to it first"));
    assert_eq!(w.with(2, TEST, |x| x.can_take()), Ok(()));
    // 100 XRP: 1 stays, 0.2 for the lock, and the fees
    assert_eq!(w.with(1, TEST, |x| x.can_lock(98 * XRP)), Ok(()));
    assert!(w.with(1, TEST, |x| x.can_lock(99 * XRP)).unwrap_err().contains("not enough"));
    assert!(w.with(3, TEST, |x| x.can_lock(1)).is_err());
}
/// On the XRP Ledger's test network, where coins have no value: a wrong secret opens nothing, the right one does, nothing comes back before the end, and
/// everything comes back after it. CI runs the ignored tests too and must not talk to anybody's server: only with JJ_XRP_NET=1.
/// Run: JJ_XRP_NET=1 JJ_XRP_TEST_KEY=<any text> cargo test --release --test xrp_rules on_their -- --ignored --nocapture
#[test]
#[ignore]
fn on_their_test_network() {
    if std::env::var("JJ_XRP_NET").as_deref() != Ok("1") { println!("not run: JJ_XRP_NET=1 is needed"); return; }
    let nodes = vec!["https://s.altnet.rippletest.net:51234/".to_string()];
    let key = SigningKey::from_bytes(&Sha256::digest(std::env::var("JJ_XRP_TEST_KEY").expect("JJ_XRP_TEST_KEY: any text, the key is made from it")).into());
    let x = Xrp { key, net: TEST, nodes: &nodes, ask: &ask_node };
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let wait = |s: u64| std::thread::sleep(std::time::Duration::from_secs(s));
    let until = |what: &str, done: &dyn Fn() -> bool| { for _ in 0..60 { if done() { println!("{}: ok", what); return; } wait(2); } panic!("{}: not within two minutes", what) };
    x.check().expect("the test network");
    println!("address {}", x.address());
    x.can_lock(3 * XRP).expect("test coins are needed: https://xrpl.org/resources/dev-tools/xrp-faucets");
    // to oneself: the ledger allows it, and one address is enough for the trial
    let secret: [u8; 32] = Sha256::digest(now().to_be_bytes()).into();
    let h: [u8; 32] = Sha256::digest(secret).into();
    let lock = |seconds: i64| { let m = x.lock(&x.address(), XRP, &h, now() + seconds * 1000, now()).unwrap(); x.send(&m.bytes); until("lock", &|| x.place(&m.id) == Ok(Place::Open)); m.id };
    let a = lock(3600);
    let (found, _) = x.find(&x.address(), &hex::encode(h)).unwrap();
    assert!(found.len() == 1 && found[0].1.plain_sha256 && found[0].1.amount == XRP);
    x.take(&a, &h, &[1; 32]).unwrap();
    wait(12);
    assert_eq!((x.place(&a), x.shown(&a, &h)), (Ok(Place::Open), None), "a wrong secret");
    x.refund(&a).unwrap();
    wait(12);
    assert_eq!(x.place(&a), Ok(Place::Open), "too early to come back");
    x.take(&a, &h, &secret).unwrap();
    until("claim", &|| x.place(&a) == Ok(Place::Taken(true)));
    assert_eq!(x.shown(&a, &h), Some(secret.to_vec()));
    let b = lock(40);
    wait(50);
    x.take(&b, &h, &secret).unwrap();
    wait(12);
    assert_eq!((x.place(&b), x.shown(&b, &h)), (Ok(Place::Open), Some(secret.to_vec())), "a claim after the end opens nothing, but shows the secret");
    x.refund(&b).unwrap();
    until("refund", &|| x.place(&b) == Ok(Place::Returned(true)));
}

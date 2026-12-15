// Finals claimed by peers (src/final_claims.rs): when a warning names a peer, and that a claim changes nothing in the chain.
// Run: cargo test --release --test final_claims
use jj_core::chain::{find_work, payouts_sorted, Chain, Config};
use jj_core::final_claims::{judge, own_final, parse, Claims, Kind, LOG_EVERY_MS};
use jj_core::finality::{vote_record, Checkpoint, Link, Vote};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map, Value};

const GRACE: i64 = 120_000;
/// `add_block`; the first block at the start checkpoint's height is made the one the rules name (a real network knows it beforehand)
fn put(z: &mut Chain, b: &Value) -> Result<(), &'static str> {
    if let Some(s) = z.config.finality_v2_start.as_mut().filter(|s| s.1.starts_with("00000000") && b["yukseklik"] == s.0) { s.1 = b["hash"].as_str().unwrap().into(); }
    z.add_block(b, i64::MAX)
}
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn add(z: &mut Chain, parent: &str, txs: Vec<Value>, records: Vec<Value>, who: u8) -> String {
    let (h, who) = (z.height_at(parent) + 1, acct(who).address);
    let pay: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, h, &who, 0).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": h, "onceki": parent, "kazan": who, "zorluk": 1, "txler": txs, "odeme": pay, "nonce": 0 });
    if !records.is_empty() { b["oylar"] = json!(records); }
    find_work(&mut b, None, 1, 0, u64::MAX).unwrap();
    put(z, &b).unwrap();
    b["hash"].as_str().unwrap().to_string()
}
/// three members, start block 2, blocks 1..=6, final block 3; and a fork block at height 3
fn chain() -> (Chain, Vec<String>, String) {
    let (p, m) = (acct(9), [acct(100), acct(101), acct(102)]);
    let r = json!({ "probers": [p.address], "stateDepth": 7, "strictBlockHeight": 3, "finalityV2Height": 3, "finalityV2Start": { "height": 2, "hash": "0".repeat(64) }, "params": [{ "height": 0, "values": { "finalityEpochBlocks": 8, "finalityInactivityBlocks": 16 } }] });
    let mut z = Chain::new_(Config::from_rules(&r, 1));
    let txs = m.iter().enumerate().map(|(i, a)| p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(a.address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(i))])).collect();
    let votes = |z: &Chain, s: &str, t: &str| -> Vec<Value> { m.iter().map(|a| {
        let link = Link::new("0", Checkpoint::new(z.height_at(s), s), Checkpoint::new(z.height_at(t), t));
        vote_record(&Vote { voter: a.address.clone(), sig: a.sign_(link.text().as_bytes()), link })
    }).collect() };
    let root = z.root.clone();
    let b1 = add(&mut z, &root, txs, vec![], 1);
    let b2 = add(&mut z, &b1, vec![], vec![], 1);
    let b3 = add(&mut z, &b2, vec![], vec![], 1);
    let side = add(&mut z, &b2, vec![], vec![], 2);
    let v = votes(&z, &b2, &b3); let b4 = add(&mut z, &b3, vec![], v, 1);
    let v = votes(&z, &b3, &b4); let b5 = add(&mut z, &b4, vec![], v, 1);
    let b6 = add(&mut z, &b5, vec![], vec![], 1);
    assert_eq!(own_final(&z), Some(Checkpoint::new(3, &b3)));
    (z, vec![b1, b2, b3, b4, b5, b6], side)
}
fn cp(h: i64, x: &str) -> Option<Checkpoint> { Some(Checkpoint::new(h, x)) }

#[test]
fn a_claim_is_judged_against_our_highest_final() {
    let (z, b, side) = chain();
    let unknown = "ab".repeat(32);
    for (name, claim, want) in [
        ("our final", cp(3, &b[2]), None),
        ("below our final, on our chain", cp(2, &b[1]), None),
        ("a known block of our chain above our final", cp(5, &b[4]), Some(Kind::Higher)),
        ("an unknown block above our final", cp(900, &unknown), Some(Kind::Higher)),
        ("another block at our final's height", cp(3, &side), Some(Kind::Conflicting)),
        ("an unknown block below our final", cp(2, &unknown), Some(Kind::Conflicting)),
        ("a known block with a false height", cp(900, &b[4]), Some(Kind::Conflicting)),
    ] { assert_eq!(judge(&z, &claim.unwrap()), want, "{name}"); }
    let off = Chain::new_(Config::from_rules(&json!({}), 1));
    assert_eq!(judge(&off, &Checkpoint::new(5, &unknown)), None, "no finality v2: no claims");
}

#[test]
fn malformed_claims_are_no_claims() {
    let h = "ab".repeat(32);
    assert_eq!(parse(&json!({ "final": { "height": 5, "hash": h } })), cp(5, &h));
    for t in [json!({}), json!({ "final": null }), json!({ "final": { "height": 5 } }), json!({ "final": { "height": -1, "hash": h } }), json!({ "final": { "height": "5", "hash": h } }),
        json!({ "final": { "height": 5, "hash": "AB".repeat(32) } }), json!({ "final": { "height": 5, "hash": "x\n" } })] { assert_eq!(parse(&t), None, "{t}"); }
}

#[test]
fn a_conflicting_claim_warns_at_once_names_the_peer_and_changes_nothing() {
    let (z, b, side) = chain();
    let tip = z.tip.clone();
    let mut c = Claims::new(GRACE);
    let line = c.seen(&z, "http://p:1", Some("id-of-p"), cp(3, &side), 0).expect("logged");
    assert!(line.contains("http://p:1") && line.contains("id-of-p") && line.contains("conflicts with") && line.contains(&side[..10]), "{line}");
    assert_eq!(c.lines(0), [line]);
    let s = &c.status(0)[0];
    assert_eq!((s["peer"].as_str(), s["identity"].as_str(), s["kind"].as_str(), s["height"].as_i64()), (Some("http://p:1"), Some("id-of-p"), Some("conflicting"), Some(3)));
    // the chain still has a tip and a vote target
    assert!(z.tip == tip && matches!(z.vote_choice(), Some(Ok((t, _))) if t == tip));
    // a peer that keeps changing its claim does not fill the log
    for i in 1..100 { assert_eq!(c.seen(&z, "http://p:1", None, cp(2, &format!("{i:064x}")), i), None); }
    assert!(c.seen(&z, "http://p:1", None, cp(3, &side), LOG_EVERY_MS).is_some());
    // it agrees with us now, or it left: the warning goes
    c.seen(&z, "http://p:1", None, cp(3, &b[2]), LOG_EVERY_MS);
    assert!(c.lines(LOG_EVERY_MS).is_empty());
    c.seen(&z, "http://q:1", None, cp(3, &side), 0);
    c.keep(&["http://p:1".into()]);
    assert!(c.lines(0).is_empty());
}

#[test]
fn a_higher_claim_warns_only_while_our_final_stands_still() {
    let (mut z, b, _) = chain();
    let far = "cd".repeat(32);
    let mut c = Claims::new(GRACE);
    assert_eq!(c.seen(&z, "p", None, cp(50, &far), 0), None);
    assert!(c.lines(GRACE - 1).is_empty());
    // our final moves from 3 to 4: the clock starts again
    let m = [acct(100), acct(101), acct(102)];
    let v = m.iter().map(|a| { let link = Link::new("0", Checkpoint::new(4, &b[3]), Checkpoint::new(5, &b[4])); vote_record(&Vote { voter: a.address.clone(), sig: a.sign_(link.text().as_bytes()), link }) }).collect();
    let tip = z.tip.clone();
    add(&mut z, &tip, vec![], v, 1);
    assert_eq!(own_final(&z).unwrap().height, 4);
    assert_eq!(c.seen(&z, "p", None, cp(51, &far), GRACE), None);
    // now it stands still while the peer claims higher ones
    let line = c.seen(&z, "p", None, cp(60, &far), 2 * GRACE).expect("logged");
    assert!(line.contains("claims final block 60") && line.contains("above this node's final block 4"), "{line}");
}

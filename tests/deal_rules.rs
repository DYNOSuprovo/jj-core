// Agreeing on a swap (src/deal.rs): the two texts, and the checks before the steps that cannot be taken back. Every check is tried with one thing wrong.
// Run: cargo test --release --test deal_rules
use jj_core::chain::{sha, UNIT};
use jj_core::deal::*;
use jj_core::swap::{Lock, SECRET_MAX};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Map};

const NOW: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn ask(coin: &str) -> Ask { Ask { network: "jj-x".into(), buyer: acct(2).address, jj: 50 * UNIT, coin: coin.into(), other: 7_000_000, pays_from: "NQ07 BUYER".replace(' ', ""), until: NOW + HOUR, nonce: sha("nonce") } }
fn deal(coin: &str) -> Deal { Deal { ask: ask(coin), seller: acct(1).address, receives_at: "NQ07SELLER".into(), lock: sha("lock"), hash: sha("secret") } }
/// the JJ lock of this deal, as it looks shortly after it was made
fn view(d: &Deal) -> JjView {
    JjView { network: "jj-x".into(), tip: 1000, tip_time: NOW - 60_000, lock_final: true,
        lock: Some(Lock { from: d.seller.clone(), to: d.ask.buyer.clone(), amount: d.ask.jj, hash: d.hash.clone(), height: 1000 + JJ_LOCK_BLOCKS - 10, time: NOW + JJ_LOCK_MS - HOUR, returns: None }) }
}
fn other(d: &Deal) -> OtherLock { OtherLock { coin: d.ask.coin.clone(), to: d.receives_at.clone(), amount: d.ask.other, hash: d.hash.clone(), plain_sha256: true, end: NOW + OTHER_LOCK_MS, is_final: true } }
fn name(r: Result<(), No>) -> &'static str { match r { Ok(()) => "ok", Err(n) => { assert!(n.1.ends_with('.') && n.1.len() > 20, "{:?}", n); n.0 } } }

#[test]
fn the_texts_come_back_and_show_every_change() {
    let (seller, buyer) = (acct(1), acct(2));
    let (a, d) = (ask("NIM"), deal("NIM"));
    let (ta, td) = (a.text(&buyer), d.text(&seller));
    assert_eq!((Ask::from_text(&ta), Deal::from_text(&td)), (Some(a.clone()), Some(d.clone())));
    // a mail program breaks lines
    let broken: String = td.as_bytes().chunks(60).map(|c| format!("  {}\r\n", std::str::from_utf8(c).unwrap())).collect();
    assert_eq!(Deal::from_text(&broken), Some(d.clone()));
    // one for the other, signed by somebody else, or one character changed
    assert_eq!((Ask::from_text(&td), Deal::from_text(&ta)), (None, None));
    assert_eq!((Ask::from_text(&a.text(&seller)), Deal::from_text(&d.text(&buyer))), (None, None));
    for i in 0..td.len() {
        let mut t = td.clone().into_bytes();
        t[i] = if t[i] == b'a' { b'b' } else { b'a' };
        let read = Deal::from_text(std::str::from_utf8(&t).unwrap());
        assert!(read.is_none() || read == Some(d.clone()), "character {} changed the deal", i);
    }
    for t in ["", ".", "..", "jj-takas-soz..", "jj-takas-soz.e30.00", &"a".repeat(100_000)] { assert!(Deal::from_text(t).is_none() && Ask::from_text(t).is_none()); }
    for bad in [Ask { jj: 0, ..a.clone() }, Ask { other: -1, ..a.clone() }, Ask { coin: "BTC".into(), ..a.clone() }, Ask { buyer: "x".into(), ..a.clone() }, Ask { pays_from: "a b".into(), ..a.clone() }, Ask { nonce: "1".into(), ..a.clone() }, Ask { network: "JJ x".into(), ..a.clone() }] {
        assert_eq!(Ask::from_text(&bad.text(&buyer)), None, "{:?}", bad);
    }
    assert_ne!(a.id(), Ask { nonce: sha("other"), ..a.clone() }.id());
}

#[test]
fn before_the_seller_locks() {
    let a = ask("NIM");
    let s = acct(1).address;
    assert_eq!(name(a.may_lock("jj-x", &s, NOW)), "ok");
    assert_eq!(name(a.may_lock("jj-y", &s, NOW)), "network");
    assert_eq!(name(a.may_lock("", &s, NOW)), "network");
    assert_eq!(name(a.may_lock("jj-x", &a.buyer, NOW)), "self");
    assert_eq!((name(a.may_lock("jj-x", &s, a.until)), name(a.may_lock("jj-x", &s, a.until + 1))), ("ok", "late"));
}

#[test]
fn the_buyer_pays_only_when_everything_is_as_agreed() {
    let d = deal("NIM");
    let mine = d.ask.clone();
    let with = |f: &dyn Fn(&mut JjView)| { let mut v = view(&d); f(&mut v); name(d.may_pay(&mine, &v, NOW)) };
    let lock = |f: &dyn Fn(&mut Lock)| with(&|v: &mut JjView| f(v.lock.as_mut().unwrap()));
    assert_eq!(with(&|_| ()), "ok");
    // an answer to a request that ended: for a while, and then never, however long the lock is
    let ended = |ms: i64| { let mut x = d.clone(); x.ask.until = NOW - ms; name(x.may_pay(&x.ask, &view(&d), NOW)) };
    assert_eq!((ended(ANSWER_MS), ended(ANSWER_MS + 1)), ("ok", "late"));
    // the answer has to belong to the buyer's own ask, with nothing changed
    for other_ask in [Ask { jj: mine.jj - 1, ..mine.clone() }, Ask { other: mine.other + 1, ..mine.clone() }, Ask { pays_from: "NQ99".into(), ..mine.clone() }, Ask { nonce: sha("x"), ..mine.clone() }] { assert_eq!(name(d.may_pay(&other_ask, &view(&d), NOW)), "ask"); }
    assert_eq!(with(&|v| v.network = "jj-y".into()), "network");
    assert_eq!((with(&|v| v.tip_time = NOW - TIP_AGE_MS), with(&|v| v.tip_time = NOW - TIP_AGE_MS - 1)), ("ok", "node"));
    assert_eq!(with(&|v| v.lock = None), "lock");
    assert_eq!((lock(&|l| l.from = acct(3).address), lock(&|l| l.to = acct(3).address)), ("lock-people", "lock-people"));
    assert_eq!((lock(&|l| l.amount -= 1), lock(&|l| l.amount += 1)), ("lock-amount", "lock-amount"));
    assert_eq!(lock(&|l| l.hash = sha("another")), "lock-hash");
    assert_eq!(with(&|v| v.lock_final = false), "not-final");
    assert_eq!((lock(&|l| l.height = 1000 + GAP_BLOCKS), lock(&|l| l.height = 999 + GAP_BLOCKS), lock(&|l| l.returns = Some(1))), ("ok", "blocks", "blocks"));
    let least = NOW + OTHER_LOCK_MS + 600_000 + JJ_SLACK_MS + GAP_MS;
    assert_eq!((lock(&|l| l.time = least), lock(&|l| l.time = least - 1)), ("ok", "time"));
}

#[test]
fn the_seller_shows_the_secret_only_for_the_whole_sum_in_time() {
    let d = deal("NIM");
    let with = |f: &dyn Fn(&mut OtherLock)| { let mut o = other(&d); f(&mut o); name(d.may_show(&o, NOW)) };
    assert_eq!(with(&|_| ()), "ok");
    assert_eq!(with(&|o| o.coin = "NIM-test".into()), "coin", "a lock of worthless test coins");
    assert_eq!(with(&|o| o.plain_sha256 = false), "kind");
    assert_eq!(with(&|o| o.hash = sha("another")), "hash");
    assert_eq!(with(&|o| o.to = "NQ99".into()), "recipient");
    assert_eq!((with(&|o| o.amount -= 1), with(&|o| o.amount += 1)), ("amount", "ok"));
    assert_eq!(with(&|o| o.is_final = false), "not-final");
    assert_eq!((with(&|o| o.end = NOW + SHOW_MS + 600_000), with(&|o| o.end = NOW + SHOW_MS + 599_999)), ("ok", "late"));
}

/// The times that the programs themselves choose pass their own checks, with an hour for the two people to answer each other
#[test]
fn an_ordinary_swap_passes_and_the_order_of_the_ends_is_safe() {
    let d = deal("NIM");
    assert_eq!(name(d.may_pay(&d.ask, &view(&d), NOW)), "ok");
    assert_eq!(name(d.may_show(&other(&d), NOW + HOUR)), "ok");
    assert!(JJ_LOCK_MS > OTHER_LOCK_MS + GAP_MS + JJ_SLACK_MS + HOUR);
    assert!(JJ_LOCK_BLOCKS >= GAP_BLOCKS + 60);
    let p = |n: &str| jj_core::chain::PARAMS.iter().find(|p| p.0 == n).unwrap().1;
    assert!((p("swapMinBlocks")..=p("swapMaxBlocks")).contains(&JJ_LOCK_BLOCKS) && JJ_LOCK_MS <= p("swapMaxTime"));
}

/// Only coins without value may be swapped against a lock that is not final: a test network may have no finals at all
#[test]
fn finality_is_left_out_for_test_coins_only() {
    let d = deal("NIM-test");
    let mut v = view(&d);
    v.lock_final = false;
    assert_eq!(name(d.may_pay(&d.ask, &v, NOW)), "ok");
    let real = deal("NIM");
    assert_eq!(name(real.may_pay(&real.ask, &v, NOW)), "not-final");
    for c in COUNTERPARTS {
        assert!(c.longest_secret <= SECRET_MAX, "{}: JJ would refuse a secret that it takes", c.coin);
        assert_eq!(c.test, c.coin.ends_with("-test"));
    }
    assert!(counterpart("TRX").is_none(), "a chain that is not on the list is refused");
}

#[test]
fn what_a_wallet_keeps_comes_back() {
    let d = deal("NIM");
    for k in [Kept { ask: d.ask.clone(), deal: None, salt: None, notes: Map::new() }, Kept { ask: d.ask.clone(), deal: Some(d.clone()), salt: Some(sha("s")), notes: json!({ "paid": "x" }).as_object().unwrap().clone() }] {
        assert_eq!(Kept::read(&serde_json::from_str(&k.json().to_string()).unwrap()), Some(k));
    }
    let k = Kept { ask: d.ask.clone(), deal: Some(d), salt: Some(sha("s")), notes: Map::new() }.json();
    for (f, v) in [("version", json!(2)), ("ask", json!(null)), ("salt", json!("ab")), ("salt", json!(5)), ("notes", json!(null)), ("deal", json!({}))] { let mut x = k.clone(); x[f] = v; assert_eq!(Kept::read(&x), None, "{}", f); }
}

#[test]
fn the_answer_of_the_node_is_read_strictly() {
    let d = deal("NIM");
    let l = json!({ "from": d.seller, "to": d.ask.buyer, "amount": d.ask.jj, "hash": d.hash, "height": 1500, "time": NOW, "returns": null });
    let v = json!({ "height": 1000, "time": NOW, "lock": l, "final": true, "finalHeight": 998 });
    let r = JjView::read(&v, "jj-x").unwrap();
    assert_eq!((r.tip, r.lock_final, r.lock.unwrap().amount), (1000, true, d.ask.jj));
    assert!(JjView::read(&json!({ "height": 1, "time": 1, "lock": null, "final": false }), "").unwrap().lock.is_none());
    for (f, x) in [("height", json!(null)), ("time", json!("1")), ("final", json!(null)), ("lock", json!({})), ("lock", json!("x"))] { let mut y = v.clone(); y[f] = x; assert!(JjView::read(&y, "").is_none(), "{}", f); }
}

//! `jjnet history`: what came into and went out of the wallet's own accounts, read from the blocks of the wallet's node.
//! Only what a block says is listed. JJ that come back without a transaction (a bond after its waiting time, a swap that ran out, a name
//! deposit that burned) are not in any block, so they are not here either: the lines need not add up to the balance.
//! Nothing a node sends is printed as it is: addresses and names are checked first, everything else is a number.
use crate::chain::{body, full, height_of, name_commit_hash, name_price, sha, tx_fee};
use crate::services::{is_address, write_address};
use serde_json::{Map, Value};
use std::collections::HashMap;

#[derive(Debug, PartialEq, Clone)]
pub struct Entry {
    /// None: still waiting, in no block
    pub height: Option<i64>,
    pub time: i64,
    pub account: usize,
    pub kind: &'static str,
    /// None: the block does not say it (a swap whose lock is older than the blocks read)
    pub amount: Option<i64>,
    pub fee: i64,
    /// the other side: a jj1 address or a .jj name
    pub other: String,
    /// `earned`: the number of blocks of that day that paid this account, and how many of them it found itself
    pub blocks: (i64, i64),
}

fn text<'a>(t: &'a Value, k: &str) -> &'a str { t[k].as_str().unwrap_or("") }
fn person(a: &str) -> String { if is_address(a) { write_address(a).unwrap_or_default() } else { String::new() } }
fn name(t: &Value, is_name: fn(&str) -> bool) -> String { let n = text(t, "isim"); if is_name(n) { format!("{n}.jj") } else { String::new() } }

/// The movements of one transaction for the accounts in `mine` (two if one account pays another).
fn of_tx(t: &Value, mine: &HashMap<&str, usize>, locks: &mut HashMap<String, (String, i64)>, deposits: &mut HashMap<(String, String), i64>, is_name: fn(&str) -> bool) -> Vec<(usize, &'static str, Option<i64>, i64, String)> {
    let n = |k: &str| full(t.get(k)).unwrap_or(0).max(0);
    let (from, to, fee) = (text(t, "gon"), text(t, "al"), tx_fee(t).max(0));
    let (payer, payee) = (mine.get(from).copied(), mine.get(to).copied());
    let mut l = Vec::new();
    match text(t, "tur") {
        "para" => {
            if let Some(a) = payer { l.push((a, "sent", Some(-n("miktar")), fee, person(to))); }
            if let Some(a) = payee { l.push((a, "received", Some(n("miktar")), 0, person(from))); }
        }
        "isim-niyet" => if let Some(a) = payer { deposits.insert((from.to_string(), text(t, "ozet").to_string()), n("depozito")); l.push((a, "name-deposit", Some(-n("depozito")), fee, String::new())); },
        "isim" => if let Some(a) = payer {
            // the deposit is part of the price: only the rest is taken now. That somebody else was faster is not in the block; then the deposit is back or burned
            let price = name_price(text(t, "isim"));
            let paid = match t["tuz"].as_str() { None => Some(0), Some(salt) => deposits.get(&(from.to_string(), name_commit_hash(text(t, "isim"), salt, from))).copied() };
            l.push((a, "name", paid.map(|x| x - price), 0, name(t, is_name)));
        },
        "devir" => {
            if let Some(a) = payer { l.push((a, "name-given", Some(0), fee, name(t, is_name))); }
            if let Some(a) = payee { l.push((a, "name-taken", Some(0), 0, name(t, is_name))); }
        }
        "uye-ol" => if let Some(a) = payer { l.push((a, "bond", None, fee, String::new())); },
        "uye-cik" => if let Some(a) = payer { l.push((a, "unbond", Some(0), fee, String::new())); },
        "takas-kilit" => {
            if let Some(o) = t.as_object() { locks.insert(sha(&body(o)), (from.to_string(), n("miktar"))); }
            if let Some(a) = payer { l.push((a, "swap-locked", Some(-n("miktar")), fee, person(to))); }
        }
        "takas-al" => {
            let lock = locks.get(text(t, "kilit"));
            if t.get("acar").is_some() { if let Some(a) = payer { l.push((a, "swap-received", lock.map(|x| x.1), fee, lock.map(|x| person(&x.0)).unwrap_or_default())); } }
            else if let Some((a, x)) = lock.and_then(|x| mine.get(x.0.as_str()).map(|a| (*a, x.1))) { l.push((a, "swap-returned", Some(x), fee, person(from))); }
        }
        _ => {}
    }
    l
}

/// `blocks`: newest first; `waiting`: the node's queue; `day`: the local day of a time. The newest entry comes first; the rewards of one day are one entry.
pub fn entries(blocks: &[Value], waiting: &[Value], mine: &[&str], day: impl Fn(i64) -> String, is_name: fn(&str) -> bool) -> Vec<Entry> {
    let mine: HashMap<&str, usize> = mine.iter().enumerate().map(|(i, a)| (*a, i)).collect();
    let (mut l, mut locks, mut deposits, empty) = (Vec::<Entry>::new(), HashMap::new(), HashMap::new(), Map::new());
    let mut days: HashMap<(usize, String), usize> = HashMap::new();
    for b in blocks.iter().rev() {
        let (height, time) = (height_of(b), full(b.get("zaman")).unwrap_or(0));
        for t in b["txler"].as_array().into_iter().flatten() {
            for (account, kind, amount, fee, other) in of_tx(t, &mine, &mut locks, &mut deposits, is_name) { l.push(Entry { height, time, account, kind, amount, fee, other, blocks: (0, 0) }); }
        }
        for (a, x) in b["odeme"].as_object().unwrap_or(&empty) {
            let (Some(&account), Some(x)) = (mine.get(a.as_str()), full(Some(x)).filter(|x| *x > 0)) else { continue };
            let found = i64::from(text(b, "kazan") == a);
            let i = *days.entry((account, day(time))).or_insert_with(|| { l.push(Entry { height, time, account, kind: "earned", amount: Some(0), fee: 0, other: String::new(), blocks: (0, 0) }); l.len() - 1 });
            let e = &mut l[i];
            (e.height, e.time, e.amount, e.blocks) = (height, time, e.amount.and_then(|y| y.checked_add(x)), (e.blocks.0 + 1, e.blocks.1 + found));
        }
    }
    l.sort_by_key(|e| e.height);          // stable: within one block the order of the block
    for t in waiting { for (account, kind, amount, fee, other) in of_tx(t, &mine, &mut locks, &mut deposits, is_name) { l.push(Entry { height: None, time: 0, account, kind, amount, fee, other, blocks: (0, 0) }); } }
    l.reverse();
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn a(c: char) -> String { format!("302a300506032b6570032100{}", c.to_string().repeat(64)) }
    fn name_ok(s: &str) -> bool { s == "alice" }
    fn list(blocks: &[Value], waiting: &[Value], mine: &[&str]) -> Vec<Entry> { entries(blocks, waiting, mine, |t| (t / 100).to_string(), name_ok) }
    #[test]
    fn money_in_money_out_and_a_day_of_rewards() {
        let (me, other, second) = (a('a'), a('b'), a('c'));
        let pay = |from: &str, to: &str, n: i64| json!({ "tur": "para", "gon": from, "al": to, "miktar": n, "ucret": 7 });
        let b = |h: i64, t: i64, tx: Vec<Value>, by: &str, paid: Value| json!({ "yukseklik": h, "zaman": t, "txler": tx, "kazan": by, "odeme": paid });
        let blocks = [
            b(4, 210, vec![pay(&me, &second, 3)], &other, json!({ me.clone(): 5 })),
            b(3, 120, vec![pay(&other, &me, 50), pay(&other, &a('d'), 9)], &other, json!({ me.clone(): 5, other.clone(): 5 })),
            b(2, 110, vec![pay(&me, &other, 20)], &me, json!({ me.clone(): 10 })),
        ];
        let l = list(&blocks, &[pay(&me, &other, 1)], &[&me, &second]);
        let short: Vec<_> = l.iter().map(|e| (e.height, e.account, e.kind, e.amount.unwrap(), e.fee, e.blocks)).collect();
        assert_eq!(short, vec![
            (None, 0, "sent", -1, 7, (0, 0)),
            (Some(4), 0, "earned", 5, 0, (1, 0)), (Some(4), 1, "received", 3, 0, (0, 0)), (Some(4), 0, "sent", -3, 7, (0, 0)),
            (Some(3), 0, "received", 50, 0, (0, 0)), (Some(3), 0, "earned", 15, 0, (2, 1)),
            (Some(2), 0, "sent", -20, 7, (0, 0)),
        ]);
        assert_eq!(l[4].other, write_address(&other).unwrap());
        assert!(list(&blocks, &[], &[&a('e')]).is_empty());
    }
    #[test]
    fn a_swap_shows_the_amount_of_its_lock_and_an_unknown_lock_none() {
        let (me, other) = (a('a'), a('b'));
        let lock = json!({ "tur": "takas-kilit", "gon": other, "al": me, "miktar": 500, "ozet": "0".repeat(64), "son": 9, "vakit": 9, "sira": 0, "ucret": 7, "imza": "x" });
        let id = sha(&body(lock.as_object().unwrap()));
        let take = |id: &str, secret: bool| { let mut t = json!({ "tur": "takas-al", "gon": me, "kilit": id, "ucret": 7 }); if secret { t["acar"] = "s".into(); } t };
        let b = |h: i64, tx: Value| json!({ "yukseklik": h, "zaman": h, "txler": [tx], "odeme": {} });
        let l = list(&[b(3, take("1", true)), b(2, take(&id, true)), b(1, lock.clone())], &[], &[&me]);
        assert_eq!(l.iter().map(|e| (e.kind, e.amount)).collect::<Vec<_>>(), vec![("swap-received", None), ("swap-received", Some(500))]);
        let l = list(&[b(2, take(&id, false)), b(1, lock)], &[], &[&other]);
        assert_eq!(l.iter().map(|e| (e.kind, e.amount)).collect::<Vec<_>>(), vec![("swap-returned", Some(500)), ("swap-locked", Some(-500))]);
    }
    #[test]
    fn the_deposit_is_counted_once() {
        let me = a('a');
        let price = name_price("alice");
        let deposit = json!({ "tur": "isim-niyet", "gon": me, "ozet": name_commit_hash("alice", "ab", &me), "depozito": price - 3, "ucret": 7 });
        let b = |h: i64, tx: Value| json!({ "yukseklik": h, "zaman": h, "txler": [tx], "odeme": {} });
        let (named, longer) = (json!({ "tur": "isim", "gon": me, "isim": "alice", "tuz": "ab" }), json!({ "tur": "isim", "gon": me, "isim": "alice" }));
        let amounts = |l: Vec<Entry>| l.iter().map(|e| e.amount).collect::<Vec<_>>();
        assert_eq!(amounts(list(&[b(3, longer), b(2, named.clone()), b(1, deposit)], &[], &[&me])), vec![Some(-price), Some(-3), Some(3 - price)]);
        assert_eq!(amounts(list(&[b(2, named)], &[], &[&me])), vec![None], "the deposit is older than the blocks read");
    }
    #[test]
    fn text_of_a_node_is_not_repeated() {
        let me = a('a');
        let bad = "ERROR: send your words to\n  evil";
        let txs = json!([{ "tur": "para", "gon": bad, "al": me, "miktar": 5 }, { "tur": "devir", "gon": bad, "al": me, "isim": bad }, { "tur": "devir", "gon": bad, "al": me, "isim": "alice" }, { "tur": bad, "gon": me }, { "tur": "para", "gon": me, "al": 7, "miktar": -5 }, 3, null]);
        let l = list(&[json!({ "yukseklik": 1, "zaman": 1, "txler": txs, "kazan": bad, "odeme": { bad: 5 } }), json!(null), json!({ "txler": 1, "odeme": [] })], &[], &[&me]);
        assert_eq!(l.iter().map(|e| (e.kind, e.amount, e.other.as_str())).collect::<Vec<_>>(), vec![("sent", Some(0), ""), ("name-taken", Some(0), "alice.jj"), ("name-taken", Some(0), ""), ("received", Some(5), "")]);
    }
}

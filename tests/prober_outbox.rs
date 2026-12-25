// The prober's side of compact records (src/probes.rs): rounds reach the chain once each and in order, across `proberRecordHeight` and
// with nodes that lose their queue, lose an answer or are behind. The chain, the queue and the rules are the real ones; only the
// network between prober and node is played here.
// Run: cargo test --release --test prober_outbox
use jj_core::chain::{find_work, Chain, Config};
use jj_core::probes::{self, Answer, Outbox, Outcome, View, WORKS};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn node(n: usize) -> String { format!("302a300506032b6570032100{:064x}", n * 7919 + 1) }
fn chain(h: i64, p: &Account) -> Chain {
    let c = Config::from_rules(&json!({ "network": "box", "networkSigHeight": 1, "timedHeight": 1, "blockTime": 1, "initialWork": 16, "strictBlockHeight": 1, "feeHeight": 1, "scoreHeight": 1, "proberSetHeight": 1, "proberRecordHeight": h, "probers": [p.address] }), 1);
    c.check_params().unwrap();
    Chain::new_(c)
}
fn next_block(z: &Chain, limit: usize) -> Value { block_of(z, 9, limit) }
fn block_of(z: &Chain, miner: u8, limit: usize) -> Value { let (mut b, w) = z.candidate(&acct(miner).address, limit, 0); find_work(&mut b, w, 1, 0, u64::MAX).unwrap(); b }
struct Rng(u64);
impl Rng {
    fn chance(&mut self, percent: u64) -> bool { self.next() % 100 < percent }
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
}
/// the results in the chain, per node and kind in the order of the chain; read without src/probes.rs's parser
fn in_chain(z: &Chain) -> BTreeMap<(String, usize), Vec<bool>> {
    let (mut out, mut list): (BTreeMap<(String, usize), Vec<bool>>, Vec<String>) = Default::default();
    for h in z.path_(&z.tip).iter().rev() {
        for t in z.block(h).unwrap()["txler"].as_array().unwrap() {
            if t["tur"] == "deneme" { out.entry((t["dugum"].as_str().unwrap().into(), WORKS.iter().position(|w| t["is"] == *w).unwrap())).or_default().push(t["basari"] == true); continue; }
            let (numbers, new) = (t["sonuc"].as_str().unwrap(), t["yeni"].as_str().unwrap());
            let mut l: Vec<(String, u8)> = (0..numbers.len() / 2).map(|i| (list[i].clone(), u8::from_str_radix(&numbers[2 * i..2 * i + 2], 16).unwrap())).collect();
            for i in 0..new.len() / 90 { let x = &new[90 * i..90 * i + 90]; list.push(x[..88].into()); l.push((x[..88].into(), u8::from_str_radix(&x[88..], 16).unwrap())); }
            for (n, b) in l { for (w, shift) in [6, 4, 2, 0].into_iter().enumerate() { match b >> shift & 3 { 0 => {} v => out.entry((n.clone(), w)).or_default().push(v == 2) } } }
        }
    }
    out
}

#[test]
fn every_round_reaches_the_chain_once_and_in_order_across_the_height() {
    let (mut switched_with_old_waiting, mut behind, mut lost) = (0, 0, 0);
    for seed in 1..=200u64 {
        let (p, mut r, h) = (acct(1), Rng(0xb0c5 + seed * 104_729), 8 + (seed % 9) as i64);
        let (mut a, mut b) = (chain(h, &p), chain(h, &p));              // a mines; b gets its blocks late
        let (mut late, mut out, mut wanted): (Vec<Value>, Outbox, BTreeMap<(String, usize), Vec<bool>>) = Default::default();
        for step in 0..200 {
            if step < 60 && r.chance(60) {
                let round: Vec<Outcome> = (0..1 + step / 12).flat_map(|n| (0..4).map(move |w| (n, w))).filter_map(|(n, w)| if r.chance(85) { Some(Outcome { address: node(n), work: WORKS[w], success: r.chance(70) }) } else { None }).collect();
                for o in &round { wanted.entry((o.address.clone(), WORKS.iter().position(|w| *w == o.work).unwrap())).or_default().push(o.success); }
                assert!(out.push(round));
            }
            // the prober asks one of the two nodes; its txs reach the other one most of the time
            let from_b = step < 150 && r.chance(25);
            let (asked, other) = if from_b { (&mut b, &mut a) } else { (&mut a, &mut b) };
            if asked.height_at(&asked.tip) < other.height_at(&other.tip) { behind += 1; }
            let view = View::from_json(&asked.probe_view(&p.address).json()).unwrap();
            out.step(&p, &view, Some("box"), |tx| {
                if r.chance(5) { return Answer::Unknown; }                                             // it never arrived
                let answer = asked.admit_tx(tx, 5000, 25);
                if answer.is_none() && r.chance(90) { other.admit_tx(tx, 5000, 25); }
                if r.chance(5) { return Answer::Unknown; }                                             // it did, but the answer was lost
                match answer { None => Answer::Taken, Some(why) => Answer::Refused(why.into()) }
            });
            if r.chance(6) { a.pending.clear(); b.pending.clear(); lost += 1; }                        // both nodes started again
            if a.height_at(&a.tip) == h - 1 && a.pending.iter().any(|t| t["tur"] == "deneme") { switched_with_old_waiting += 1; }
            if r.chance(50) {
                let block = next_block(&a, if r.chance(30) { 0 } else { 7 });                           // some miners leave txs out, and 7 cuts a round into pieces
                a.add_block(&block, i64::MAX).unwrap();
                late.push(block);
            }
            while !late.is_empty() && (late.len() > 2 || r.chance(50)) { b.add_block(&late.remove(0), i64::MAX).unwrap(); }
        }
        assert!(out.is_empty(), "seed {}: something still waits", seed);
        assert!(a.height_at(&a.tip) > h);
        assert_eq!(in_chain(&a), wanted, "seed {}", seed);
    }
    assert!(switched_with_old_waiting > 15 && behind > 100 && lost > 100, "{} {} {}", switched_with_old_waiting, behind, lost);
}
/// Another miner's longer branch takes the last blocks back, also those just below the height: single results that were in one of them can
/// not enter any more, because the new branch is already past it.
#[test]
fn a_round_that_a_reorg_took_back_goes_out_again() {
    let (mut reorgs, mut back_across) = (0, 0);
    for seed in 1..=200u64 {
        let (p, mut r, h) = (acct(1), Rng(0x5e0f + seed * 104_729), 8 + (seed % 9) as i64);
        let (mut a, mut b) = (chain(h, &p), chain(h, &p));              // the prober asks a; b mines a branch of its own now and then
        let (mut late, mut out, mut wanted): (Vec<Value>, Outbox, BTreeMap<(String, usize), Vec<bool>>) = Default::default();
        for step in 0..300 {
            if step < 60 && r.chance(60) {
                let round: Vec<Outcome> = (0..1 + step / 12).flat_map(|n| (0..4).map(move |w| (n, w))).map(|(n, w)| Outcome { address: node(n), work: WORKS[w], success: r.chance(70) }).collect();
                for o in &round { wanted.entry((o.address.clone(), WORKS.iter().position(|w| *w == o.work).unwrap())).or_default().push(o.success); }
                assert!(out.push(round));
            }
            let view = View::from_json(&a.probe_view(&p.address).json()).unwrap();
            out.step(&p, &view, Some("box"), |tx| {
                let answer = a.admit_tx(tx, 5000, 100);
                if answer.is_none() && r.chance(50) { b.admit_tx(tx, 5000, 100); }
                match answer { None => Answer::Taken, Some(why) => Answer::Refused(why.into()) }
            });
            if r.chance(50) {
                let block = next_block(&a, 60);
                a.add_block(&block, i64::MAX).unwrap();
                late.push(block);
            }
            if step < 100 && !late.is_empty() && r.chance(15) {
                let (singles, below) = (in_blocks(&late, "deneme"), a.height_at(&a.tip) < h);
                while a.tip != b.tip {
                    let block = block_of(&b, 8, if r.chance(50) { 0 } else { 60 });
                    b.add_block(&block, i64::MAX).unwrap();
                    a.add_block(&block, i64::MAX).unwrap();
                }
                late.clear();
                reorgs += 1;
                if singles && (!below || b.height_at(&b.tip) >= h - 1) { back_across += 1; }
            }
            while late.len() > 4 { b.add_block(&late.remove(0), i64::MAX).unwrap(); }
        }
        assert!(out.is_empty(), "seed {}: something still waits", seed);
        assert_eq!(in_chain(&a), wanted, "seed {}", seed);
    }
    assert!(reorgs > 1000 && back_across > 50, "{} {}", reorgs, back_across);
}
fn in_blocks(blocks: &[Value], kind: &str) -> bool { blocks.iter().any(|b| b["txler"].as_array().unwrap().iter().any(|t| t["tur"] == kind)) }
#[test]
fn a_round_with_many_new_nodes_takes_several_blocks_and_then_one() {
    let (p, mut z, mut out) = (acct(1), chain(1, &acct(1)), Outbox::default());
    let round = || (0..500).flat_map(|n| WORKS.iter().map(move |w| Outcome { address: node(n), work: w, success: n % 3 != 0 })).collect::<Vec<_>>();
    let mut blocks = Vec::new();
    for _ in 0..2 {
        out.push(round());
        for n in 1.. {
            let view = z.probe_view(&p.address);
            out.step(&p, &view, Some("box"), |tx| z.admit_tx(tx, 5000, 100).map_or(Answer::Taken, |w| panic!("{}", w)));
            if out.is_empty() { blocks.push(n - 1); break; }
            let b = next_block(&z, 200);
            z.add_block(&b, i64::MAX).unwrap();
        }
    }
    assert_eq!(blocks, vec![4, 1]);
    assert!(in_chain(&z).values().all(|l| l.len() == 2) && in_chain(&z).len() == 2000);
}
#[test]
fn a_round_that_can_never_enter_is_given_up_with_a_word() {
    let (p, mut z, mut out) = (acct(2), chain(1, &acct(1)), Outbox::default());          // not in the rules
    let one = |n: usize| vec![Outcome { address: node(n), work: "site", success: true }];
    out.push(one(0));
    let view = z.probe_view(&p.address);
    let notes = out.step(&p, &view, Some("box"), |tx| Answer::Refused(z.admit_tx(tx, 5000, 100).unwrap().into()));
    assert!(out.is_empty() && notes.len() == 1 && notes[0].contains("unauthorized"), "{:?}", notes);
    // a full list: the known nodes go on
    let full = View { height: 1, compact: true, mined: 0, waiting: 0, nodes_max: 1, nodes: vec![node(0)] };
    let (tx, later, dropped) = probes::write(&p, &full, &[one(0), one(1)].concat(), 0, None);
    assert_eq!((tx.unwrap()["sonuc"].as_str(), later.len(), dropped), (Some("20"), 0, one(1)));
    // two addresses of one node: it did the work at one of them
    let both = [Outcome { success: false, ..one(0)[0].clone() }, one(0)[0].clone()];
    for l in [both.to_vec(), vec![both[1].clone(), both[0].clone()]] { assert_eq!(probes::write(&p, &full, &l, 0, None).0.unwrap()["sonuc"], "20"); }
    // a chain that stands still: the newest rounds are kept
    for i in 0..probes::WAITING { assert!(out.push(one(i as usize))); }
    assert!(!out.push(one(0)));
}

// Finality v2 ("kilit" package, rules key finalityV2Height; CONSENSUS-FIXES.md section 4): table tests of the pure rules in
// jj_core::finality. Nothing here touches Chain: the module is not wired into add_block yet.
//
// Run: cargo test --release --test finality_v2_rules
use jj_core::chain::{root_hash, sha, Config, State, PARAMS};
use jj_core::finality::*;
use jj_core::wallet::{account_from_seed, Account};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------- helpers
fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn h(name: &str) -> String { sha(name) }
fn cp(height: i64, name: &str) -> Checkpoint { Checkpoint::new(height, &h(name)) }
fn link(hs: i64, s: &str, ht: i64, t: &str) -> Link { Link::new("0", cp(hs, s), cp(ht, t)) }
fn vote(a: &Account, l: &Link) -> Vote { Vote { link: l.clone(), voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()) } }
fn votes(who: &[&Account], l: &Link) -> Vec<Vote> { who.iter().map(|a| vote(a, l)).collect() }
fn set(who: &[&Account]) -> MemberSet { MemberSet::of(who.iter().map(|a| a.address.clone())) }

/// a linear chain "b0" (start, height 0) .. "b<n>" plus optional side blocks
fn line(n: i64) -> MapTree {
    let mut t = MapTree::new();
    t.add(&h("b0"), None, 0);
    for i in 1..=n { t.add(&h(&format!("b{}", i)), Some(&h(&format!("b{}", i - 1))), i); }
    t
}
fn b(i: i64) -> Checkpoint { cp(i, &format!("b{}", i)) }
/// one epoch for the whole test chain unless a test sets E
fn rules() -> Rules { Rules { first: 0, epoch_blocks: 1_000_000, every: 1, inactivity_blocks: 2880, min_members: 3, change_bps: 2500, change_min: 1, span_epochs: 3, activity_per_block: 16, checks: Checks::ALL } }

/// Folds blocks b1..b<n> with the given records per height; returns the state after every block (index = height).
fn run(tree: &MapTree, n: i64, recs: &BTreeMap<i64, Vec<Vote>>, sets: &Sets, r: &Rules) -> Vec<BranchState> {
    let mut out = vec![BranchState::start("0", b(0))];
    for i in 1..=n {
        let next = out.last().unwrap().extend(tree, &b(i), recs.get(&i).map(|v| v.as_slice()).unwrap_or(&[]), &[], sets, r).expect("valid block");
        out.push(next);
    }
    out
}

// ---------------------------------------------------------------- vote text

#[test]
fn vote_text_round_trip() {
    for l in [Link::new(&h("root"), cp(0, "a"), cp(1, "b")), link(0, "a", 1, "b"), link(41, "x", 2880, "y"), link(0, "s", 999_999_999_999_999, "t"), link(7, "same", 8, "same")] {
        let text = l.text();
        assert_eq!(text, format!("kilit2|{}|{}|{}|{}|{}", l.root, l.target.height, l.target.hash, l.source.height, l.source.hash));
        assert_eq!(Link::parse(&text), Some(l.clone()), "{}", text);
        assert_eq!(Link::parse(&text).unwrap().text(), text);
    }
}

#[test]
fn vote_text_refused() {
    let (t, s) = (h("t"), h("s"));
    let bad = [
        String::new(),
        format!("kilit2|5|{}|4|{}", t, s),                  // the text without a root
        format!("kilit2||5|{}|4|{}", t, s),                 // roots that are neither "0" nor a hash
        format!("kilit2|00|5|{}|4|{}", t, s),
        format!("kilit2|1|5|{}|4|{}", t, s),
        format!("kilit2|jj|5|{}|4|{}", t, s),
        format!("kilit2|{}|5|{}|4|{}", t.to_uppercase(), t, s),
        format!("kilit2|{}|5|{}|4|{}", &t[1..], t, s),
        format!("kilit|0|5|{}|4|{}", t, s),                    // V1 tag
        format!("KILIT2|0|5|{}|4|{}", t, s),
        format!("kilit2|0|5|{}|4", t),                        // 5 fields
        format!("kilit2|0|5|{}|4|{}|", t, s),                 // 7 fields
        format!("kilit2|0|05|{}|4|{}", t, s),                 // leading zero
        format!("kilit2|0|+5|{}|4|{}", t, s),
        format!("kilit2|0|5|{}|-4|{}", t, s),
        format!("kilit2|0| 5|{}|4|{}", t, s),
        format!("kilit2|0|5.0|{}|4|{}", t, s),
        format!("kilit2|0|1234567890123456|{}|4|{}", t, s),   // 16 digits
        format!("kilit2|0|5|{}|4|{}", t.to_uppercase(), s),   // upper-case hex
        format!("kilit2|0|5|{}|4|{}", &t[1..], s),            // 63 chars
        format!("kilit2|0|5|{}0|4|{}", t, s),                 // 65 chars
        format!("kilit2|0|5|{}|4|{}", t.replace(&t[0..1], "g"), s),
        format!("kilit2|0|4|{}|4|{}", t, s),                  // h_t == h_s
        format!("kilit2|0|3|{}|4|{}", t, s),                  // h_t < h_s
    ];
    for x in bad { assert_eq!(Link::parse(&x), None, "must be refused: {:?}", x); }
    // the smallest valid heights
    assert!(Link::parse(&format!("kilit2|0|1|{}|0|{}", t, s)).is_some());
}

#[test]
fn vote_signature() {
    let (a, other) = (acct(1), acct(2));
    let l = link(3, "s", 5, "t");
    let v = vote(&a, &l);
    assert!(v.sig_ok());
    assert_eq!(Vote::from_text(&a.address, &l.text(), &v.sig), Some(v.clone()));
    assert!(!Vote { voter: other.address.clone(), ..v.clone() }.sig_ok(), "another voter");
    assert!(!Vote { link: link(3, "s", 6, "t"), ..v.clone() }.sig_ok(), "another text");
    let v1 = Vote { sig: a.sign_(format!("kilit|{}", h("t")).as_bytes()), ..v.clone() };
    assert!(!v1.sig_ok(), "a V1 signature is not a V2 vote");
    assert!(!Vote { sig: v.sig.to_uppercase(), ..v.clone() }.sig_ok(), "signature format as for transactions");
    assert_eq!(Vote::from_text(&a.address, "kilit2|x", &v.sig), None);
}

// ---------------------------------------------------------------- slashing predicates

#[test]
fn slashing_predicates_table() {
    // (vote 1, vote 2, double, 1 surrounds 2, 2 surrounds 1)
    let table: Vec<(&str, Link, Link, bool, bool, bool)> = vec![
        ("identical vote", link(1, "s", 5, "t"), link(1, "s", 5, "t"), false, false, false),
        ("same target height, other target", link(1, "s", 5, "t"), link(1, "s", 5, "u"), true, false, false),
        ("same target height, other source too", link(1, "s", 5, "t"), link(2, "r", 5, "u"), true, false, false),
        ("same target, other source (stricter reading)", link(1, "s", 5, "t"), link(2, "r", 5, "t"), true, false, false),
        ("same target, same source height, other source hash", link(1, "s", 5, "t"), link(1, "r", 5, "t"), true, false, false),
        ("strictly nested", link(1, "s", 6, "t"), link(2, "r", 5, "u"), false, true, false),
        ("strictly nested, reversed", link(2, "r", 5, "u"), link(1, "s", 6, "t"), false, false, true),
        ("nested by one on both sides", link(1, "s", 4, "t"), link(2, "r", 3, "u"), false, true, false),
        ("equal sources, inner target lower", link(1, "s", 6, "t"), link(1, "s", 5, "u"), false, false, false),
        ("equal source heights, other hashes", link(1, "s", 6, "t"), link(1, "r", 5, "u"), false, false, false),
        ("outer source lower, equal target heights", link(1, "s", 6, "t"), link(2, "r", 6, "u"), true, false, false),
        ("adjacent", link(1, "s", 2, "t"), link(2, "t", 3, "u"), false, false, false),
        ("crossing", link(1, "s", 3, "t"), link(2, "r", 4, "u"), false, false, false),
        ("disjoint", link(1, "s", 2, "t"), link(3, "r", 4, "u"), false, false, false),
        ("touching at source of outer", link(2, "s", 6, "t"), link(2, "s", 3, "u"), false, false, false),
        ("touching at target height of outer", link(1, "s", 6, "t"), link(3, "r", 6, "t"), true, false, false),
        ("one inside one target height above", link(1, "s", 7, "t"), link(5, "r", 6, "u"), false, true, false),
    ];
    for (name, a, bb, double, s12, s21) in table {
        assert_eq!(is_double(&a, &bb), double, "double: {}", name);
        assert_eq!(is_double(&bb, &a), double, "double is symmetric: {}", name);
        assert_eq!(surrounds(&a, &bb), s12, "1 surrounds 2: {}", name);
        assert_eq!(surrounds(&bb, &a), s21, "2 surrounds 1: {}", name);
        assert_eq!(is_slashable(&a, &bb), double || s12 || s21, "slashable: {}", name);
        assert_eq!(is_slashable(&bb, &a), is_slashable(&a, &bb), "slashable is symmetric: {}", name);
    }
}

#[test]
fn evidence_check() {
    let (a, other) = (acct(1), acct(2));
    let (d1, d2) = (link(1, "s", 5, "t"), link(1, "s", 5, "u"));
    let (outer, inner) = (link(1, "s", 6, "t"), link(2, "r", 5, "u"));
    let ok = |x: &Link, y: &Link| check_evidence(&Evidence { first: vote(&a, x), second: vote(&a, y) });
    assert_eq!(ok(&d1, &d2), Ok(()), "double vote");
    assert_eq!(ok(&outer, &inner), Ok(()), "surround");
    assert_eq!(ok(&inner, &outer), Ok(()), "surround, other order");
    assert_eq!(ok(&d1, &d1), Err("kanit-not-slashable"), "identical vote");
    assert_eq!(ok(&link(1, "s", 2, "t"), &link(2, "t", 3, "u")), Err("kanit-not-slashable"), "adjacent");
    assert_eq!(check_evidence(&Evidence { first: vote(&a, &d1), second: vote(&other, &d2) }), Err("kanit-voter"));
    let mut forged = vote(&a, &d2);
    forged.sig = other.sign_(d2.text().as_bytes());
    assert_eq!(check_evidence(&Evidence { first: vote(&a, &d1), second: forged }), Err("kanit-signature"));
    // branch independence: the blocks in the texts exist nowhere; only the texts and the signatures are looked at
    assert_eq!(ok(&link(10, "nowhere-1", 20, "nowhere-2"), &link(11, "nowhere-3", 20, "nowhere-4")), Ok(()));
    // find_evidence finds exactly the slashable pairs per voter
    let pool = vec![vote(&a, &d1), vote(&a, &d2), vote(&other, &d1), vote(&other, &link(5, "x", 6, "y")), vote(&a, &d1)];
    let found = find_evidence(&pool);
    assert_eq!(found.len(), 2, "a: d1/d2 twice (d1 is listed twice), other: none");
    assert!(found.iter().all(|e| e.voter() == a.address && check_evidence(e).is_ok()));
}

// ---------------------------------------------------------------- member set and parameters

#[test]
fn candidates_and_supermajority() {
    let (a, bb, c, d) = (acct(1), acct(2), acct(3), acct(4));
    let mut st = State::empty();
    st.height = 10;
    let m = st.score.get_mut("mesaj").unwrap();
    m.insert(a.address.clone(), 0.6);
    m.insert(bb.address.clone(), 0.95);
    m.insert(c.address.clone(), 0.5999);
    m.insert(d.address.clone(), 0.7);
    st.score.get_mut("site").unwrap().insert(c.address.clone(), 1.0);   // other work kinds do not count
    let cfg = Config::from_rules(&json!({}), 1);
    assert_eq!(candidates(&st, &cfg), set(&[&a, &bb, &d]), "score >= 0.6 of `mesaj`");
    // supermajority is strictly more than 2/3
    let six = set(&[&acct(10), &acct(11), &acct(12), &acct(13), &acct(14), &acct(15)]);
    let first = |n: u8| -> BTreeSet<String> { (10..10 + n).map(|i| acct(i).address).collect() };
    assert!(!six.supermajority(&first(4)), "4/6 = 2/3 is not enough");
    assert!(six.supermajority(&first(5)));
    assert!(!MemberSet::default().supermajority(&first(5)), "the empty set never has a supermajority");
}

#[test]
fn finality_parameters() {
    let p = |n: &str| PARAMS.iter().find(|x| x.0 == n).copied().unwrap();
    assert_eq!(p("finalityEpochBlocks"), ("finalityEpochBlocks", 720, 2, 1_000_000));
    assert_eq!(p("finalityCheckpointEvery"), ("finalityCheckpointEvery", 1, 1, 1));
    let every = |c: i64| Config::from_rules(&json!({ "params": [{ "height": 0, "values": { "finalityCheckpointEvery": c } }] }), 1).check_params();
    assert!(every(1).is_ok());
    for c in [0, 2, 10] { assert!(every(c).unwrap_err().contains("not validated"), "{c}"); }
    assert_eq!(p("finalitySpanEpochs"), ("finalitySpanEpochs", 3, 1, 1000));
    assert_eq!(p("finalityActivityPerBlock"), ("finalityActivityPerBlock", 16, 0, 1000));
    assert_eq!(p("finalityChangeBps"), ("finalityChangeBps", 2500, 0, 10_000));
    assert_eq!(p("finalityChangeMin"), ("finalityChangeMin", 1, 0, 1000));
    assert_eq!(p("finalityInactivityBlocks"), ("finalityInactivityBlocks", 1440, 2, 1_000_000));
    assert_eq!(p("finalityMinMembers"), ("finalityMinMembers", 3, 1, 1000));
    let cfg = Config::from_rules(&json!({}), 1);
    assert_eq!(Rules::at(&cfg, 5), Rules { first: 0, epoch_blocks: 720, every: 1, inactivity_blocks: 1440, min_members: 3, change_bps: 2500, change_min: 1, span_epochs: 3, activity_per_block: 16, checks: Checks::ALL });
    let cfg = Config::from_rules(&json!({ "params": [{ "height": 100, "values": { "finalityInactivityBlocks": 60, "finalityMinMembers": 1, "finalityEpochBlocks": 2000 } }] }), 1);
    assert!(cfg.check_params().is_ok());
    assert_eq!(Rules::at(&cfg, 99).inactivity_blocks, 1440);
    assert_eq!((Rules::at(&cfg, 100).inactivity_blocks, Rules::at(&cfg, 100).min_members, Rules::at(&cfg, 100).epoch_blocks), (60, 1, 2000));
    for bad in [json!({ "finalityInactivityBlocks": 1 }), json!({ "finalitySpanEpochs": 0 }), json!({ "finalityInactivityBlocks": 1_000_001 }), json!({ "finalityMinMembers": 0 }),
                json!({ "finalityMinMembers": 1001 }), json!({ "finalityInactivityBlocks": 100.5 }), json!({ "finalityEpochBlocks": 1 }),
                json!({ "finalityChangeBps": 10_001 }), json!({ "finalityChangeMin": -1 })] {
        let c = Config::from_rules(&json!({ "params": [{ "height": 1, "values": bad }] }), 1);
        assert!(c.check_params().is_err(), "{} must be refused", bad);
    }
}

#[test]
fn epoch_length_must_exceed_the_state_depth_once_finality_v2_is_set() {
    let ok = |mut k: serde_json::Value| {
        if k["finalityV2Height"].as_i64().map_or(false, |h| h > 1) && k.get("finalityV2Start").is_none() { k["finalityV2Start"] = json!({ "height": 60, "hash": "ab".repeat(32) }); }
        if k.get("finalityV2Height").is_some() { k["strictBlockHeight"] = json!(1); }
        Config::from_rules(&k, 1).check_params()
    };
    // without finalityV2Height nothing new is checked (existing rules files keep working byte for byte)
    assert!(ok(json!({ "stateDepth": 5000 })).is_ok());
    assert!(ok(json!({ "params": [{ "height": 1, "values": { "finalityEpochBlocks": 10, "finalityInactivityBlocks": 5 } }] })).is_ok());
    // with it: E > stateDepth (default 300) and L >= E at every height; the start block must be a real block; K >= 1 by its bounds
    assert!(ok(json!({ "finalityV2Height": 100 })).is_ok(), "720 > 300, 1440 >= 720");
    assert!(ok(json!({ "finalityV2Height": 100, "stateDepth": 720 })).is_err(), "E = stateDepth");
    assert!(ok(json!({ "finalityV2Height": 100, "stateDepth": 719 })).is_ok());
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 50, "values": { "finalityEpochBlocks": 300 } }] })).is_err());
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 50, "values": { "finalityEpochBlocks": 301 } }] })).is_ok());
    // E and K cannot change after finalityV2Height - 1 (epochs are numbered from the start block on)
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 500, "values": { "finalityEpochBlocks": 800 } }] })).is_err());
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 500, "values": { "finalitySpanEpochs": 4 } }] })).is_err());
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 500, "values": { "finalityEpochBlocks": 720 } }] })).is_ok(), "the same value is no change");
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 500, "values": { "finalityInactivityBlocks": 719 } }] })).is_err(), "L < E");
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 500, "values": { "finalityInactivityBlocks": 720 } }] })).is_ok(), "L = E");
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 50, "values": { "finalityEpochBlocks": 2000 } }] })).is_err(), "E raised above L");
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 50, "values": { "finalitySpanEpochs": 1 } }] })).is_err(), "K >= 2");
    assert!(ok(json!({ "finalityV2Height": 100, "params": [{ "height": 50, "values": { "finalitySpanEpochs": 2 } }] })).is_ok());
    assert!(ok(json!({ "params": [{ "height": 500, "values": { "finalitySpanEpochs": 1 } }] })).is_ok(), "not checked without finalityV2Height");
}

#[test]
fn the_start_checkpoint_is_the_root_or_a_named_block_below_h() {
    let h = "ab".repeat(32);
    let ok = |mut k: serde_json::Value| { k["strictBlockHeight"] = json!(1); Config::from_rules(&k, 1).check_params().is_ok() };
    assert!(ok(json!({ "finalityV2Height": 1 })), "a new network starts at its root");
    assert!(ok(json!({ "finalityV2Height": 100, "finalityV2Start": { "height": 99, "hash": h } })) && ok(json!({ "finalityV2Height": 100_000, "finalityV2Start": { "height": 1, "hash": h } })), "any distance");
    for bad in [json!({ "finalityV2Height": 100 }), json!({ "finalityV2Height": 2 }), json!({ "finalityV2Height": -1 }), json!({ "finalityV2Start": { "height": 5, "hash": h } }),
        json!({ "finalityV2Height": 1, "finalityV2Start": { "height": 0, "hash": h } }), json!({ "finalityV2Height": 100, "finalityV2Start": { "height": 100, "hash": h } }),
        json!({ "finalityV2Height": 100, "finalityV2Start": { "height": 0, "hash": h } }), json!({ "finalityV2Height": 100, "finalityV2Start": { "height": 60, "hash": "AB".repeat(32) } }),
        json!({ "finalityV2Height": 100, "finalityV2Start": { "height": 60 } }), json!({ "finalityV2Height": 100, "finalityV2Start": h }), json!({ "finalityV2Height": 100, "finalityV2Start": { "height": 60, "hash": h, "x": 1 } })] {
        assert!(!ok(bad.clone()), "{bad}");
    }
}

#[test]
fn finality_needs_the_strict_block_form_at_or_below_h() {
    let check = |strict: serde_json::Value| Config::from_rules(&json!({ "finalityV2Height": 100, "finalityV2Start": { "height": 60, "hash": "ab".repeat(32) }, "strictBlockHeight": strict }), 1).check_params();
    for s in [1, 60, 99, 100] { assert_eq!(check(json!(s)), Ok(()), "strictBlockHeight {s}"); }
    for (s, shown) in [(json!(null), "not set"), (json!(0), "not set"), (json!(101), "101")] {
        let e = check(s).unwrap_err();
        assert!(e.contains("finalityV2Height 100 needs strictBlockHeight at or below it") && e.contains(shown), "{e}");
    }
    assert!(Config::from_rules(&json!({ "finalityV2Height": 1 }), 1).check_params().is_err() && Config::from_rules(&json!({ "finalityV2Height": 1, "strictBlockHeight": 1 }), 1).check_params().is_ok());
    assert!(Config::from_rules(&json!({}), 1).check_params().is_ok(), "without finality v2 nothing changes");
}

#[test]
fn epochs_and_snapshots() {
    // E = 10, H = 100, start checkpoint S = 37
    let r = Rules { first: 100, epoch_blocks: 10, ..rules() };
    for (h, e) in [(37, 0), (99, 0), (100, 0), (109, 0), (110, 1), (119, 1), (120, 2), (1439, 133), (1440, 134)] { assert_eq!(r.epoch(h), e, "height {}", h); }
    for (e, s) in [(0, 37), (1, 37), (2, 110), (3, 120), (4, 130)] { assert_eq!(r.snapshot(e, 37), s, "epoch {}", e); }
    // What the safety argument needs: for a fork at f and a first final a on one branch that is not RECOVERY (a < max(previous final, H) + E,
    // the previous final being at or below f), the sets of epoch(a) and epoch(a + 1) come from blocks at or below f.
    for f in 37..400i64 { for a in (f + 1).max(100)..(f.max(100) + 10) { for h in [a, a + 1] { assert!(r.snapshot(r.epoch(h), 37) <= f, "fork {}, final {}", f, a); } } }
    // with block H as the snapshot of epoch 1 that would fail for forks between S and H
    assert!(100 > 99 && r.epoch(109 + 1) == 1, "final 109, fork 99");
    // a new network: H = 1, S = the root
    let n = Rules { first: 1, epoch_blocks: 10, ..rules() };
    for (h, e, s) in [(0, 0, 0), (1, 0, 0), (10, 0, 0), (11, 1, 0), (20, 1, 0), (21, 2, 11), (31, 3, 21)] { assert_eq!((n.epoch(h), n.snapshot(n.epoch(h), 0)), (e, s), "height {}", h); }
}

#[test]
fn change_limit_and_backlog() {
    let r = rules();
    let n = |k: usize| -> MemberSet { MemberSet::of((0..k).map(|i| format!("m{:03}", i))) };
    // delta = max(1, floor(n / 4))
    for (len, d) in [(0, 1), (1, 1), (3, 1), (4, 1), (7, 1), (8, 2), (12, 3), (100, 25)] { assert_eq!(change_limit(len, &r), d, "n = {}", len); }
    assert_eq!(change_limit(10, &Rules { change_bps: 0, change_min: 0, ..r }), 0, "no change at all");
    // 12 members; wanted: 5 leave (m000..m004), 4 join (x0..x3): 3 and 3 now, by rank at this snapshot, the rest at the next epochs
    let prev = n(12);
    let mut w = prev.0.clone();
    for i in 0..5 { w.remove(&format!("m{:03}", i)); }
    for i in 0..4 { w.insert(format!("x{}", i)); }
    let wanted = MemberSet(w);
    let (s1, s2, s3) = (h("snapshot 1"), h("snapshot 2"), h("snapshot 3"));
    let e1 = next_epoch_set(&prev, &wanted, &s1, &r);
    let by_rank = |l: Vec<String>| -> Vec<String> { let mut l: Vec<(String, String)> = l.into_iter().map(|a| (sha(&format!("{s1}{a}")), a)).collect(); l.sort(); l.into_iter().map(|x| x.1).collect() };
    let (leave, join) = (by_rank((0..5).map(|i| format!("m{:03}", i)).collect()), by_rank((0..4).map(|i| format!("x{}", i)).collect()));
    assert!(leave[..3].iter().all(|a| !e1.contains(a)) && leave[3..].iter().all(|a| e1.contains(a)));
    assert!(join[..3].iter().all(|a| e1.contains(a)) && !e1.contains(&join[3]));
    assert_eq!(e1.len(), 12);
    let e2 = next_epoch_set(&e1, &wanted, &s2, &r);
    assert_eq!(e2, wanted, "the backlog (2 leave, 1 join) goes through at the next epoch");
    assert_eq!(next_epoch_set(&e2, &wanted, &s3, &r), wanted, "stable");
    // exactly delta changes at once are allowed
    let mut w = prev.0.clone();
    for i in 0..3 { w.remove(&format!("m{:03}", i)); w.insert(format!("y{}", i)); }
    assert_eq!(next_epoch_set(&prev, &MemberSet(w.clone()), &s1, &r), MemberSet(w));
}

#[test]
fn the_change_order_depends_on_the_snapshot_block_and_the_address() {
    // computed outside this code base: sha256 of the 64 hex characters of the block hash followed by the 88 of the address
    let addr = format!("302a300506032b6570032100{}", "cd".repeat(32));
    assert_eq!(change_rank(&"ab".repeat(32), &addr), "8a61e90827d378d3766e8d5ab7bc26ee4cad5eff7d48acec1c5d9274118be18e");
    let l: Vec<String> = (0..20).map(|i| acct(i).address).collect();
    let order = |s: &str, l: &[String]| -> Vec<String> { change_order(s, l, &|_| 0).into_iter().cloned().collect() };
    let first = order(&h("block 0"), &l);
    let mut turned = l.clone();
    turned.reverse();
    assert_eq!(order(&h("block 0"), &turned), first, "the same snapshot: the same order, however the input is arranged");
    // over many possible snapshot blocks every identity comes first about equally often: nothing about an address tells its rank
    let mut wins: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..4000 { *wins.entry(order(&h(&format!("block {i}")), &l)[0].clone()).or_default() += 1; }
    println!("times first in 4000 snapshots: {:?}", wins.values().collect::<Vec<_>>());
    assert!(wins.len() == 20 && wins.values().all(|n| (120..=290).contains(n)), "200 each on average");
}

#[test]
fn bonded_joiners_go_by_bond_height_and_then_by_rank() {
    let r = rules();                                                    // delta 1 for up to 7 members
    let prev = MemberSet::of(["p0", "p1", "p2", "p3"]);
    let locked: BTreeMap<String, i64> = [("p0", 5), ("p1", 5), ("p2", 5), ("p3", 5), ("late", 90), ("early", 10), ("same-a", 40), ("same-b", 40)].map(|(a, h)| (a.to_string(), h)).into();
    let wanted = MemberSet(locked.keys().cloned().collect());
    let mut firsts = BTreeSet::new();
    for i in 0..50 {
        let s = |k: i32| h(&format!("snapshot {i} {k}"));
        let one = next_bonded_set(&prev, &wanted, &locked, &s(1), &r);
        assert!(one.contains("early") && one.len() == 5, "whatever the snapshot");
        let two = next_bonded_set(&one, &wanted, &locked, &s(2), &r);
        assert!(two.len() == 6 && !two.contains("late"));
        firsts.insert(two.contains("same-a"));
        let three = next_bonded_set(&two, &wanted, &locked, &s(3), &r);
        assert!(three.contains("same-a") && three.contains("same-b") && !three.contains("late"));
    }
    assert_eq!(firsts.len(), 2, "one bond height: the snapshot decides");
}

#[test]
fn the_order_of_leavers_never_pushes_out_a_wanted_member() {
    let r = rules();
    let prev = MemberSet::of((0..12).map(|i| format!("m{i}")));
    let wanted = MemberSet::of((0..7).map(|i| format!("m{i}")));
    let locked: BTreeMap<String, i64> = prev.0.iter().map(|a| (a.clone(), 1)).collect();
    let mut left = BTreeSet::new();
    for i in 0..300 {
        let s = h(&format!("snapshot {i}"));
        for next in [next_epoch_set(&prev, &wanted, &s, &r), next_bonded_set(&prev, &wanted, &locked, &s, &r)] {
            assert!(wanted.0.is_subset(&next.0) && next.len() == 9, "exactly delta = 3 of the unwanted leave");
            left.extend(prev.0.difference(&next.0).cloned());
        }
    }
    assert_eq!(left.len(), 5, "which of the unwanted goes first is up to the snapshot");
}

#[test]
fn waiting_time_with_a_steady_stream_of_newcomers() {
    // 4 members that stay (delta 1). 10 candidates wait; every epoch one joins, one member leaves the wanted set (so the size stays), and one
    // new candidate comes. `victim` sorts last by address and has the earliest bond.
    let r = rules();
    let wait = |bonded: bool, run: usize| -> usize {
        let mut set = MemberSet::of(["a0", "a1", "a2", "a3"]);
        let mut queue: BTreeMap<String, i64> = (0..9).map(|i| (format!("b{i}"), 2 + i)).collect();
        queue.insert("zz-victim".into(), 1);
        for e in 0..10_000usize {
            let s = h(&format!("run {run} epoch {e}"));
            let out = set.0.iter().find(|a| *a != "zz-victim").unwrap().clone();
            let mut wanted = set.clone();
            wanted.0.remove(&out);
            wanted.0.extend(queue.keys().cloned());
            let mut locked = queue.clone();
            for a in &set.0 { locked.insert(a.clone(), 0); }
            let next = if bonded { next_bonded_set(&set, &wanted, &locked, &s, &r) } else { next_epoch_set(&set, &wanted, &s, &r) };
            if next.contains("zz-victim") { return e; }
            for a in next.0.difference(&set.0) { queue.remove(a); }
            queue.insert(format!("b{:06}", 100 + e), 100 + e as i64);              // sorts before the victim, bonds after it
            set = next;
        }
        panic!("never let in");
    };
    let mut l: Vec<usize> = (0..400).map(|i| wait(false, i)).collect();
    l.sort();
    println!("by rank, 10 waiting for 1 place: average wait {:.1} epochs, 95% within {}, longest of 400 runs {}", l.iter().sum::<usize>() as f64 / 400.0, l[380], l[399]);
    assert!((6..=13).contains(&(l.iter().sum::<usize>() / 400)) && l[380] <= 45);
    assert!((0..50).all(|i| wait(true, i) == 0), "with bonds the earliest bond is next, whoever comes later");
}

#[test]
fn exclusion_and_inactivity_at_the_snapshot() {
    let r = Rules { inactivity_blocks: 60, ..rules() };
    let (a, bb, c, d) = ("a".to_string(), "b".to_string(), "c".to_string(), "d".to_string());
    let cand = MemberSet::of([&a, &bb, &c, &d].map(|x| x.clone()));
    let excluded: BTreeSet<String> = [d.clone()].into();
    let last: BTreeMap<String, i64> = [(a.clone(), 140), (bb.clone(), 141), (d.clone(), 200)].into();
    // snapshot 200, L 60: window 141..=200. a (last record 140) is out, b (141) in, c never voted, d excluded.
    assert_eq!(wanted_set(&cand, &excluded, &last, 200, &r), MemberSet::of([bb.clone()]));
    assert_eq!(wanted_set(&cand, &excluded, &last, 199, &r), MemberSet::of([a.clone(), bb.clone()]), "window 140..=199");
    // the window must lie after H: right after activation nobody counts as inactive
    assert_eq!(wanted_set(&cand, &excluded, &last, 200, &Rules { first: 141, ..r }), MemberSet::of([a.clone(), bb.clone(), c.clone()]));
    assert_eq!(wanted_set(&cand, &excluded, &last, 200, &Rules { first: 140, ..r }), MemberSet::of([bb.clone()]));
}

fn six() -> Vec<Account> { (20..26).map(acct).collect() }

#[test]
fn candidates_may_record_activity_votes_that_never_count() {
    // members m0, m1, m2 (3: all three needed); m3, m4 are candidates, not members
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let members = set(&r[..3]);
    let sets = move |_: &Checkpoint| members.clone();
    let tree = line(40);
    let rl = Rules { first: 0, epoch_blocks: 8, ..rules() };
    let st = run(&tree, 3, &BTreeMap::new(), &sets, &rl);
    let cand_addrs: BTreeSet<String> = [r[3].address.clone(), r[4].address.clone()].into();
    let cand = move |a: &str| cand_addrs.contains(a);
    let l = link(0, "b0", 2, "b2");
    let v3 = vote(r[3], &l);
    assert_eq!(st[3].check_vote(&tree, &b(4), &v3, &sets, &rl), Err("oy-member"), "without the candidate list: refused");
    assert_eq!(st[3].check_vote_with(&tree, &b(4), &v3, &sets, &rl, &cand), Ok(true), "a candidate: an activity record");
    assert_eq!(st[3].check_vote_with(&tree, &b(4), &vote(r[5], &l), &sets, &rl, &cand), Err("oy-member"), "neither member nor candidate");
    assert_eq!(st[3].check_vote_with(&tree, &b(4), &vote(r[0], &l), &sets, &rl, &cand), Ok(false), "a member's vote");
    // never toward a link: m0, m1 (2 of 3) and the candidates m3, m4 vote (0 -> 2): not justified, the tally has m0, m1 only
    let mut recs = votes(&r[..2], &l);
    recs.extend(votes(&r[3..5], &l));
    let after = st[3].extend_with(&tree, &b(4), &recs, &[], &sets, &rl, &cand).unwrap();
    assert!(!after.is_justified(&b(2)), "activity records never count toward a link");
    assert_eq!(after.tally().get(&l).unwrap().len(), 2);
    assert_eq!(after.last_votes().get(&r[3].address), Some(&4), "but they count as activity");
    // one counted activity record per identity per epoch (of the carrier): a second one in epoch 0 is refused, epoch 1 is fine
    let again = vote(r[3], &link(0, "b0", 3, "b3"));
    assert_eq!(after.check_vote_with(&tree, &b(5), &again, &sets, &rl, &cand), Err("oy-activity-repeat"));
    let st7 = run(&tree, 7, &BTreeMap::new(), &sets, &rl);
    let mut later = st7[7].extend_with(&tree, &b(8), &[vote(r[3], &link(0, "b0", 7, "b7"))], &[], &sets, &rl, &cand);
    assert!(later.is_ok(), "epoch 1: a new activity record");
    // the member's vote at a height its activity record took is a repeat
    let lst = later.as_mut().unwrap();
    assert_eq!(lst.check_vote_with(&tree, &b(9), &vote(r[3], &link(1, "b1", 7, "b7")), &sets, &rl, &cand), Err("oy-repeat"));
    // an excluded identity (with a kanit on the branch) may not cast them
    let ev = Evidence { first: vote(r[0], &link(10, "far", 20, "p")), second: vote(r[0], &link(11, "away", 20, "q")) };
    let excl = st[3].extend_with(&tree, &b(4), &[], &[ev], &sets, &rl, &|_| true).unwrap();
    let cand_all = |_: &str| true;
    assert_eq!(excl.check_vote_with(&tree, &b(5), &vote(r[0], &link(0, "b0", 4, "b4")), &sets, &rl, &cand_all), Ok(false), "still a member until the next snapshot");
    let ev4 = Evidence { first: vote(r[3], &link(10, "far", 20, "p")), second: vote(r[3], &link(11, "away", 20, "q")) };
    let sets_all = |_: &Checkpoint| set(&r[..5]);
    let excl4 = st[3].extend_with(&tree, &b(4), &[], &[ev4], &sets_all, &rl, &cand_all).unwrap();
    assert_eq!(excl4.check_vote_with(&tree, &b(5), &vote(r[3], &link(0, "b0", 4, "b4")), &sets, &rl, &cand_all), Err("oy-excluded"));
    // at most N activity records per block
    let many: Vec<Account> = (60..80).map(acct).collect();
    let many_addrs: BTreeSet<String> = many.iter().map(|x| x.address.clone()).collect();
    let cand_many = move |a: &str| many_addrs.contains(a);
    let rec: Vec<Vote> = many.iter().map(|x| vote(x, &l)).collect();
    let small = Rules { activity_per_block: 4, ..rl };
    assert_eq!(st[3].extend_with(&tree, &b(4), &rec[..4], &[], &sets, &small, &cand_many).err(), None);
    assert_eq!(st[3].extend_with(&tree, &b(4), &rec[..5], &[], &sets, &small, &cand_many).err(), Some("oy-activity-limit"));
    let (_, vin, _) = st[3].extend_filtered_with(&tree, &b(4), &rec, &[], &sets, &small, &cand_many).unwrap();
    assert_eq!(vin.len(), 4, "a miner leaves the rest out");
}

#[test]
fn recovery_marks_and_the_lock_mark() {
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r);
    let sets = move |_: &Checkpoint| all.clone();
    let tree = line(40);
    // E = 4: a finalization 3 above the previous final is normal, 4 above is RECOVERY
    let rl = Rules { first: 0, epoch_blocks: 4, ..rules() };
    let mut recs = BTreeMap::new();
    recs.insert(4, votes(&r[..5], &link(0, "b0", 3, "b3")));
    recs.insert(5, votes(&r[..5], &link(3, "b3", 4, "b4")));      // 3 final: 3 above 0
    recs.insert(8, votes(&r[..5], &link(4, "b4", 7, "b7")));
    recs.insert(9, votes(&r[..5], &link(7, "b7", 8, "b8")));      // 7 final: 4 above 3
    recs.insert(10, votes(&r[..5], &link(8, "b8", 9, "b9")));     // 8 final: 1 above 7
    let st = run(&tree, 12, &recs, &sets, &rl);
    let s = &st[12];
    assert_eq!(s.mark(3), Some(FinalMark { recovery: false, decided_at: 5 }));
    assert_eq!(s.mark(7), Some(FinalMark { recovery: true, decided_at: 9 }));
    assert_eq!(s.mark(8), Some(FinalMark { recovery: false, decided_at: 10 }));
    assert!(s.recovery_after(8) && !s.recovery_after(9), "decided in block 9");
    let locks: Vec<Lock> = (0..=10).map(|h| s.lock(h)).collect();
    use Lock::*;
    assert_eq!(locks, vec![Final, Final, Final, Final, Recovery, Recovery, Recovery, Recovery, Final, Open, Open]);
    assert_eq!(st[9].lock(7), Recovery);
    assert_eq!(st[9].lock(8), Open, "until the next non-RECOVERY final, blocks above the RECOVERY final are not kilit");
    // the stall rule off: nothing is RECOVERY
    let off = Rules { checks: Checks { stall_rule: false, ..Checks::ALL }, ..rl };
    assert!(run(&tree, 12, &recs, &sets, &off)[12].marks().values().all(|m| !m.recovery));

    // a finalization close to its previous final is still RECOVERY if its justification rests on the span escape.
    // E = 4, K = 2: (1 -> 13) spans epochs 0..3 (escape) and justifies 13; 11 is justified by (1 -> 11) (escape too) and made
    // final in block 16 (11 above 0: RECOVERY); 13 is then finalized in block 17, only 2 above 11: RECOVERY through the escape.
    let rk = Rules { first: 0, epoch_blocks: 4, span_epochs: 2, ..rules() };
    let mut recs = BTreeMap::new();
    recs.insert(2, votes(&r[..5], &link(0, "b0", 1, "b1")));
    recs.insert(14, votes(&r[..5], &link(1, "b1", 13, "b13")));
    recs.insert(15, votes(&r[1..6], &link(1, "b1", 11, "b11")));
    recs.insert(16, votes(&r[1..6], &link(11, "b11", 12, "b12")));
    recs.insert(17, votes(&r[..5], &link(13, "b13", 14, "b14")));
    recs.insert(18, votes(&r[..5], &link(14, "b14", 15, "b15")));
    let st = run(&tree, 20, &recs, &sets, &rk);
    let s = &st[20];
    assert_eq!(s.justification(13).map(|x| x.1), Some(true), "13 justified through the escape");
    assert!(s.mark(11).unwrap().recovery && s.mark(13).unwrap().recovery, "13 is 2 above 11, but rests on the escape");
    assert!(!s.mark(14).unwrap().recovery, "14 rests on (13 -> 14) only");
    assert_eq!((s.lock(13), s.lock(14)), (Recovery, Final));
}

#[test]
fn start_block_is_justified_and_final() {
    let s = BranchState::start("0", b(0));
    assert!(s.is_justified(&b(0)) && s.is_final(&b(0)));
    assert_eq!((s.f1(0), s.f2(0), s.f1(50), s.f2(50)), (b(0), b(0), b(0), b(0)));
    assert_eq!(s.highest_final(), b(0));
}

#[test]
fn justification_and_finality_need_more_than_two_thirds_and_a_direct_child() {
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r);
    let sets = move |_: &Checkpoint| all.clone();
    let tree = line(8);
    let l01 = link(0, "b0", 1, "b1");
    let l13 = link(1, "b1", 3, "b3");
    let l34 = link(3, "b3", 4, "b4");
    let mut recs = BTreeMap::new();
    recs.insert(2, votes(&r[..4], &l01));            // 4/6: not enough
    recs.insert(3, votes(&r[4..5], &l01));           // the fifth arrives a block later: now 5/6
    recs.insert(4, votes(&r[..5], &l13));            // 1 -> 3 skips a height: justifies 3, does not finalize 1
    recs.insert(5, votes(&r[1..6], &l34));           // 3 -> 4 direct child: 3 final, 4 justified
    let st = run(&tree, 8, &recs, &sets, &rules());
    assert!(!st[2].is_justified(&b(1)), "exactly 2/3");
    assert!(st[3].is_justified(&b(1)) && !st[3].is_final(&b(1)), "justified is not final");
    assert!(st[4].is_justified(&b(3)) && !st[4].is_final(&b(1)), "a link to a grandchild does not finalize");
    assert!(st[5].is_final(&b(3)) && st[5].is_justified(&b(4)) && !st[5].is_final(&b(4)));
    assert_eq!(st[5].finals(), vec![b(0), b(3)]);
    // F1 as the rules use it: the last final at or below a height above the highest final (the window keeps only what lies
    // at or above the highest final, see `oy-final`); before 3 was final, F1(2) was the start block
    assert_eq!((st[5].f1(3), st[5].f1(7), st[4].f1(2)), (b(3), b(3), b(0)));
    assert_eq!(st[5].last_finality_block(), 5);
}

#[test]
fn a_link_counts_once_its_source_is_justified_late_votes_still_count() {
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r);
    let sets = move |_: &Checkpoint| all.clone();
    let tree = line(30);
    let mut recs = BTreeMap::new();
    recs.insert(3, votes(&r[..5], &link(1, "b1", 2, "b2")));     // source 1 not yet justified
    recs.insert(25, votes(&r[..5], &link(0, "b0", 1, "b1")));    // 24 blocks later: no late-vote window
    let st = run(&tree, 30, &recs, &sets, &rules());
    assert!(!st[24].is_justified(&b(1)) && !st[24].is_justified(&b(2)));
    assert!(st[25].is_justified(&b(1)) && st[25].is_justified(&b(2)) && st[25].is_final(&b(1)), "fixpoint inside one block");
    assert_eq!(st[25].last_finality_block(), 25);
}

#[test]
fn non_members_and_records_of_other_branches_are_refused() {
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r[..5]);
    let sets = move |_: &Checkpoint| all.clone();
    let mut tree = line(6);
    tree.add(&h("x2"), Some(&h("b1")), 2);
    tree.add(&h("x3"), Some(&h("x2")), 3);
    let s0 = run(&tree, 3, &BTreeMap::new(), &sets, &rules());
    let at3 = &s0[3];
    let carrier = b(4);
    let good = link(0, "b0", 2, "b2");
    let table: Vec<(&str, Vote, Result<(), &str>)> = vec![
        ("valid", vote(r[0], &good), Ok(())),
        ("non-member", vote(r[5], &good), Err("oy-member")),
        ("bad signature", Vote { sig: r[1].sign_(b"x"), ..vote(r[0], &good) }, Err("oy-signature")),
        ("target is the carrier", vote(r[0], &link(0, "b0", 4, "b4")), Err("oy-target")),
        ("target above the carrier", vote(r[0], &link(0, "b0", 5, "b5")), Err("oy-target")),
        ("target on another branch", vote(r[0], &link(0, "b0", 3, "x3")), Err("oy-target")),
        ("target height in the text wrong", vote(r[0], &link(0, "b0", 3, "b2")), Err("oy-target")),
        ("source not an ancestor of the target", vote(r[0], &link(2, "x2", 3, "b3")), Err("oy-source")),
        ("source height in the text wrong", vote(r[0], &link(1, "b2", 3, "b3")), Err("oy-source")),
    ];
    for (name, v, want) in table { assert_eq!(at3.check_vote(&tree, &carrier, &v, &sets, &rules()), want, "{}", name); }
    // repeats: the same voter and target height a second time on the branch, in the same block or later, even for another link
    let mut recs = BTreeMap::new();
    recs.insert(4, vec![vote(r[0], &good)]);
    let st = run(&tree, 4, &recs, &sets, &rules());
    assert_eq!(st[4].check_vote(&tree, &b(5), &vote(r[0], &link(1, "b1", 2, "b2")), &sets, &rules()), Err("oy-repeat"));
    assert_eq!(st[4].check_vote(&tree, &b(5), &vote(r[0], &link(0, "b0", 3, "b3")), &sets, &rules()), Ok(()), "another target height");
    assert_eq!(st[3].extend(&tree, &b(4), &[vote(r[0], &good), vote(r[0], &good)], &[], &sets, &rules()).err(), Some("oy-repeat"));
    // an invalid record makes the whole block invalid
    assert_eq!(st[3].extend(&tree, &b(4), &[vote(r[0], &good), vote(r[5], &good)], &[], &sets, &rules()).err(), Some("oy-member"));
    assert_eq!(st[3].extend(&tree, &b(5), &[], &[], &sets, &rules()).err(), Some("parent"));
    assert_eq!(st[3].extend(&tree, &cp(4, "x3"), &[], &[], &sets, &rules()).err(), Some("parent"));
}

#[test]
fn source_below_the_start_block_is_refused() {
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r);
    let sets = move |_: &Checkpoint| all.clone();
    let mut tree = line(6);
    tree.add(&h("pre"), None, -1);
    tree.nodes.get_mut(&h("b0")).unwrap().0 = Some(h("pre"));
    let s = BranchState::start("0", b(0)).extend(&tree, &b(1), &[], &[], &sets, &rules()).unwrap().extend(&tree, &b(2), &[], &[], &sets, &rules()).unwrap();
    assert_eq!(s.check_vote(&tree, &b(3), &vote(r[0], &Link::new("0", Checkpoint::new(-1, &h("pre")), b(1))), &sets, &rules()), Err("oy-source"));
}

#[test]
fn source_lower_bound() {
    // finals 0, 3 (by 3 -> 4); then 2 -> 5 jumps from below the last final ancestor of 5 (h_s = 2 < 3): not counted
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r);
    let sets = move |_: &Checkpoint| all.clone();
    let tree = line(9);
    let mut recs = BTreeMap::new();
    recs.insert(3, votes(&r[..5], &link(0, "b0", 2, "b2")));
    recs.insert(4, votes(&r[..5], &link(0, "b0", 3, "b3")));
    recs.insert(5, votes(&r[..5], &link(3, "b3", 4, "b4")));
    recs.insert(6, votes(&r[..5], &link(2, "b2", 5, "b5")));
    let on = run(&tree, 9, &recs, &sets, &rules());
    assert!(on[5].is_final(&b(3)) && on[5].is_justified(&b(2)));
    assert!(!on[9].is_justified(&b(5)), "h_s 2 below h(F(t)) 3");
    // In version 4 the window refuses it too: a source below the highest final is no longer a justified checkpoint of the
    // window. The switch is shown in the version-3 mode, which keeps everything.
    let off = Rules { checks: Checks { source_bound: false, ..Checks::ALL }, ..rules() };
    assert!(!run(&tree, 9, &recs, &sets, &off)[9].is_justified(&b(5)), "version 4: the window alone refuses it");
    let v3_off = Rules { checks: Checks { source_bound: false, ..Checks::V3 }, ..rules() };
    assert!(run(&tree, 9, &recs, &sets, &v3_off)[6].is_justified(&b(5)), "the switch shows the rule is what refuses it");
    let v3_on = Rules { checks: Checks::V3, ..rules() };
    assert!(!run(&tree, 9, &recs, &sets, &v3_on)[9].is_justified(&b(5)));
}

#[test]
fn version_3_double_member_set_rule() {
    // Version 3 (Checks::V3, kept for the counterexample tests): M(b0) = X, M(b1) = Y (disjoint). After b1 is final, a link from b2 needs 2/3 of M(F1 = b1) AND of M(F2 = b0).
    let x: Vec<Account> = (30..33).map(acct).collect();
    let y: Vec<Account> = (40..43).map(acct).collect();
    let (xr, yr): (Vec<&Account>, Vec<&Account>) = (x.iter().collect(), y.iter().collect());
    let (mx, my) = (set(&xr), set(&yr));
    let sets = move |c: &Checkpoint| if c.height == 0 { mx.clone() } else { my.clone() };
    let tree = line(6);
    let base = |extra: Vec<Vote>| {
        let mut recs = BTreeMap::new();
        recs.insert(2, votes(&xr, &link(0, "b0", 1, "b1")));
        recs.insert(3, votes(&xr, &link(1, "b1", 2, "b2")));
        recs.insert(4, extra);
        recs
    };
    let l23 = link(2, "b2", 3, "b3");
    let only_y = base(votes(&yr, &l23));
    let v3 = Rules { checks: Checks::V3, ..rules() };
    let st = run(&tree, 4, &only_y, &sets, &v3);
    assert!(st[3].is_final(&b(1)), "1 final (counted with F1(1) = b0, X)");
    assert_eq!((st[3].f1(2), st[3].f2(2)), (b(1), b(0)));
    assert!(!st[4].is_justified(&b(3)), "Y alone: 2/3 of M(F1) but not of M(F2)");
    let single = Rules { checks: Checks { double_set: false, ..Checks::V3 }, ..rules() };
    assert!(run(&tree, 4, &only_y, &sets, &single)[4].is_final(&b(2)), "with one set Y alone is enough");
    let both: Vec<Vote> = votes(&yr, &l23).into_iter().chain(votes(&xr, &l23)).collect();
    assert!(run(&tree, 4, &base(both), &sets, &v3)[4].is_final(&b(2)), "X and Y together");
}

#[test]
fn version_one_switch_makes_a_supermajority_link_final_at_once() {
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r);
    let sets = move |_: &Checkpoint| all.clone();
    let tree = line(5);
    let mut recs = BTreeMap::new();
    recs.insert(4, votes(&r[..5], &link(0, "b0", 3, "b3")));
    assert!(!run(&tree, 4, &recs, &sets, &rules())[4].is_final(&b(3)));
    let v1 = Rules { checks: Checks { two_stage: false, source_epoch: false, source_bound: false, ..Checks::ALL }, ..rules() };
    assert!(run(&tree, 4, &recs, &sets, &v1)[4].is_final(&b(3)));
}

#[test]
fn span_rule_every_epoch_from_source_to_target() {
    // E = 4, K = 3. Sets by snapshot height: 0 -> X (epochs 0 and 1), 4 -> Y (epoch 2), 8 -> X (epoch 3), 12 and later -> X.
    let x: Vec<Account> = (30..33).map(acct).collect();
    let y: Vec<Account> = (40..43).map(acct).collect();
    let (xr, yr): (Vec<&Account>, Vec<&Account>) = (x.iter().collect(), y.iter().collect());
    let (mx, my) = (set(&xr), set(&yr));
    let sets = move |c: &Checkpoint| if c.height == 4 { my.clone() } else { mx.clone() };
    let tree = line(24);
    let r = Rules { first: 0, epoch_blocks: 4, ..rules() };
    let endpoints = Rules { checks: Checks { span: false, ..Checks::ALL }, ..r };
    let target_only = Rules { checks: Checks { span: false, source_epoch: false, ..Checks::ALL }, ..r };
    let base = || { let mut m = BTreeMap::new(); m.insert(2, votes(&xr, &link(0, "b0", 1, "b1"))); m.insert(6, votes(&xr, &link(1, "b1", 5, "b5"))); m };
    // (5 -> 13): epochs 1, 2, 3 = X, Y, X. X alone has 2/3 of both endpoint sets but not of the skipped epoch 2.
    let mut recs = base();
    recs.insert(14, votes(&xr, &link(5, "b5", 13, "b13")));
    let st = run(&tree, 14, &recs, &sets, &r);
    assert!(st[6].is_justified(&b(5)) && !st[14].is_justified(&b(13)), "span rule: the skipped epoch's set Y is needed");
    assert!(run(&tree, 14, &recs, &sets, &endpoints)[14].is_justified(&b(13)), "endpoints only: skips Y");
    assert!(run(&tree, 14, &recs, &sets, &target_only)[14].is_justified(&b(13)), "target only");
    recs.get_mut(&14).unwrap().extend(votes(&yr, &link(5, "b5", 13, "b13")));
    let st = run(&tree, 14, &recs, &sets, &r);
    assert!(st[14].is_justified(&b(13)) && st[14].first_escape.is_none(), "X and Y: counted, no recovery");
    // (5 -> 21): epochs 1..=5, 5 > K: only the target epoch's set (X) counts, and the branch is marked RECOVERY
    let mut recs = base();
    recs.insert(22, votes(&xr, &link(5, "b5", 21, "b21")));
    let st = run(&tree, 22, &recs, &sets, &r);
    assert!(st[22].is_justified(&b(21)));
    assert_eq!(st[22].first_escape, Some((link(5, "b5", 21, "b21"), 22)), "first recovery link and the block that counted it");
    assert!(st[21].first_escape.is_none());
    // (5 -> 17): epochs 1..=4, also more than K = 3
    let mut recs = base();
    recs.insert(18, votes(&xr, &link(5, "b5", 17, "b17")));
    assert!(run(&tree, 18, &recs, &sets, &r)[18].first_escape.is_some());
    // with K = 4 the same link spans 4 <= K epochs and needs Y
    assert!(!run(&tree, 18, &recs, &sets, &Rules { span_epochs: 4, ..r })[18].is_justified(&b(17)));
    // inside one epoch only that epoch's set counts
    let mut recs = BTreeMap::new();
    recs.insert(2, votes(&xr, &link(0, "b0", 1, "b1")));
    recs.insert(3, votes(&xr, &link(1, "b1", 2, "b2")));
    assert!(run(&tree, 3, &recs, &sets, &r)[3].is_final(&b(1)));
}

#[test]
fn evidence_records_on_a_branch() {
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r[..5]);
    let sets = move |_: &Checkpoint| all.clone();
    let tree = line(5);
    let st = run(&tree, 2, &BTreeMap::new(), &sets, &rules());
    let ev = |a: &Account| Evidence { first: vote(a, &link(10, "far", 20, "p")), second: vote(a, &link(11, "away", 20, "q")) };
    let after = st[2].extend(&tree, &b(3), &[], &[ev(r[0])], &sets, &rules()).expect("valid evidence of a member");
    assert!(after.excluded().contains(&r[0].address));
    assert_eq!(after.extend(&tree, &b(4), &[], &[ev(r[0])], &sets, &rules()).err(), Some("kanit-repeat"), "once per identity");
    assert_eq!(st[2].extend(&tree, &b(3), &[], &[ev(r[5])], &sets, &rules()).err(), Some("kanit-member"));
    let not = Evidence { first: vote(r[1], &link(1, "s", 2, "t")), second: vote(r[1], &link(2, "t", 3, "u")) };
    assert_eq!(st[2].extend(&tree, &b(3), &[], &[not], &sets, &rules()).err(), Some("kanit-not-slashable"), "invalid evidence: block invalid");
}

#[test]
fn votes_and_evidence_of_another_root_are_refused() {
    // the same blocks, sets and voters: only the root in the text differs
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r);
    let sets = move |_: &Checkpoint| all.clone();
    let tree = line(5);
    let here = run(&tree, 2, &BTreeMap::new(), &sets, &rules())[2].clone();
    let other = root_hash(Some("other"));
    let on = |root: &str, t: &str| vote(r[0], &Link::new(root, b(0), cp(1, t)));
    assert_eq!(here.extend(&tree, &b(3), &[on("0", "b1")], &[], &sets, &rules()).err(), None);
    assert_eq!(here.extend(&tree, &b(3), &[on(&other, "b1")], &[], &sets, &rules()).err(), Some("oy-root"));
    let ev = |x: &str, y: &str| Evidence { first: on(x, "p"), second: on(y, "q") };
    let try_ = |e: Evidence| here.check_evidence_next_with(&tree, &b(2), &e, &sets, &rules(), &|_| true).err();
    assert_eq!(try_(ev("0", "0")), None);
    for (x, y) in [("0", other.as_str()), (&other, "0"), (&other, &other)] {
        assert_eq!(try_(ev(x, y)), Some("kanit-root"), "also against someone with a bond");
        assert_eq!(here.extend(&tree, &b(3), &[], &[ev(x, y)], &sets, &rules()).err(), Some("kanit-root"));
    }
    assert!(!is_slashable(&on("0", "p").link, &on(&other, "q").link) && find_evidence(&[on("0", "p"), on(&other, "q")]).is_empty());
    assert_eq!(check_evidence(&ev("0", &other)), Err("kanit-not-slashable"));
    // the root is signed: moving a vote to another network breaks its signature
    let moved = Vote { link: Link::new("0", b(0), cp(1, "b1")), ..on(&other, "b1") };
    assert!(!moved.sig_ok());
}

#[test]
fn conflicting_checkpoints() {
    let mut tree = line(4);
    tree.add(&h("x2"), Some(&h("b1")), 2);
    assert!(!conflicting(&tree, &b(1), &b(4)) && !conflicting(&tree, &b(4), &b(1)) && !conflicting(&tree, &b(2), &b(2)));
    assert!(conflicting(&tree, &cp(2, "x2"), &b(2)) && conflicting(&tree, &cp(2, "x2"), &b(3)));
    assert!(!conflicting(&tree, &cp(2, "x2"), &b(1)));
}

// ---------------------------------------------------------------- the node's vote log (part 4)

#[test]
fn vote_log_replay_refuses_a_conflicting_vote_after_a_restart() {
    // before the restart the node voted (0 -> 5) and (5 -> 8); the log holds both lines
    let (l1, l2) = (link(0, "b0", 5, "b5"), link(5, "b5", 8, "b8"));
    let text = format!("{}\n{}\n\n", vote_log_line(&l1), vote_log_line(&l2));
    let own = parse_vote_log(&text, "0").expect("a good log");
    assert_eq!(own, vec![l1.clone(), l2.clone()]);
    // after the restart, the honest-vote rule against the replayed log:
    assert_eq!(honest_vote("0", &own, &cp(8, "x8"), &cp(5, "b5")), None, "another block at a height already voted: a double vote");
    assert_eq!(honest_vote("0", &own, &cp(7, "b7"), &cp(0, "b0")), None, "at or below the highest target voted");
    assert_eq!(honest_vote("0", &own, &cp(12, "b12"), &cp(4, "b4")), None, "(4 -> 12) would surround (5 -> 8)");
    assert_eq!(honest_vote("0", &own, &cp(9, "b9"), &cp(8, "b8")), Some(link(8, "b8", 9, "b9")), "the next honest vote");
    // without the log the same node would sign the double vote: the log is what prevents it
    assert!(honest_vote("0", &[], &cp(8, "x8"), &cp(5, "b5")).is_some());
    // a broken log is reported with its line; the node then does not vote
    assert_eq!(parse_vote_log(&format!("{}\n{{\"oy\":\"kilit2|x\"}}\n", vote_log_line(&l1)), "0"), Err(VoteLogError::Broken(2)));
    assert_eq!(parse_vote_log("not json\n", "0"), Err(VoteLogError::Broken(1)));
    assert_eq!(parse_vote_log("", "0"), Ok(vec![]));
    // a log with a vote of another network is refused as a whole, whichever side the node is on
    let (a, b) = (root_hash(Some("a")), root_hash(Some("b")));
    let (la, lb) = (Link::new(&a, cp(0, "b0"), cp(5, "b5")), Link::new(&b, cp(5, "b5"), cp(8, "b8")));
    let mixed = format!("{}\n{}\n", vote_log_line(&la), vote_log_line(&lb));
    assert_eq!(parse_vote_log(&mixed, &a), Err(VoteLogError::OtherNetwork(2)));
    assert_eq!(parse_vote_log(&mixed, &b), Err(VoteLogError::OtherNetwork(1)));
    assert_eq!(parse_vote_log(&text, &a), Err(VoteLogError::OtherNetwork(1)), "the unnamed network's log on a named one");
    assert_eq!(parse_vote_log(&vote_log_line(&la), &a), Ok(vec![la]));
}

// ---------------------------------------------------------------- exact forms and boundaries

#[test]
fn evidence_record_has_exactly_its_fields() {
    let a = acct(20);
    let e = Evidence { first: vote(&a, &link(1, "s", 5, "p")), second: vote(&a, &link(1, "s", 5, "q")) };
    let good = evidence_record(&e);
    assert_eq!(parse_records(&json!([good.clone()])), Ok((vec![], vec![e])));
    let mut extra = good.clone();
    extra["fazla"] = json!("x");
    assert_eq!(parse_records(&json!([extra])), Err("oylar-format"), "one field more");
    for k in ["adres", "oy1", "imza1", "oy2", "imza2"] {
        let mut less = good.clone();
        less.as_object_mut().unwrap().remove(k);
        assert_eq!(parse_records(&json!([less])), Err("oylar-format"), "without {}", k);
        let mut typed = good.clone();
        typed[k] = json!(1);
        assert_eq!(parse_records(&json!([typed])), Err("oylar-format"), "{} is not a text", k);
    }
}

#[test]
fn the_activity_limit_follows_the_epoch_of_the_carrier() {
    // E = 8: the carriers 6 and 7 are in epoch 0, 8 and 9 in epoch 1
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let members = set(&r[..3]);
    let sets = move |_: &Checkpoint| members.clone();
    let tree = line(10);
    let rl = Rules { epoch_blocks: 8, ..rules() };
    let outsider = r[3].address.clone();
    let cand = move |a: &str| a == outsider;
    let mut st = run(&tree, 4, &BTreeMap::new(), &sets, &rl).pop().unwrap();
    st = st.extend_with(&tree, &b(5), &[vote(r[3], &link(0, "b0", 1, "b1"))], &[], &sets, &rl, &cand).unwrap();
    let second = vote(r[3], &link(0, "b0", 2, "b2"));
    for (carrier, want) in [(6, Err("oy-activity-repeat")), (7, Err("oy-activity-repeat")), (8, Ok(true))] {
        assert_eq!(st.check_vote_next(&tree, &b(carrier - 1), &second, &sets, &rl, &cand), want, "carrier {}", carrier);
        let votes = if carrier == 8 { vec![second.clone()] } else { vec![] };
        st = st.extend_with(&tree, &b(carrier), &votes, &[], &sets, &rl, &cand).unwrap();
    }
    let third = vote(r[3], &link(0, "b0", 3, "b3"));
    assert_eq!(st.check_vote_next(&tree, &b(8), &third, &sets, &rl, &cand), Err("oy-activity-repeat"), "carrier 9: epoch 1 has its record");
}

#[test]
fn version_3_reports_whether_the_inactivity_rule_removed_someone() {
    // L = 4, the last final is b0: the old inactivity rule starts at block 4. Four of six is enough only without the two silent ones.
    let m = six();
    let r: Vec<&Account> = m.iter().collect();
    let all = set(&r);
    let sets = move |_: &Checkpoint| all.clone();
    let tree = line(5);
    let v3 = Rules { inactivity_blocks: 4, checks: Checks::V3, ..rules() };
    let v4 = Rules { inactivity_blocks: 4, ..rules() };
    for (what, rl, at, voters, justified, used) in [
        ("v3, below L, 4 of 6", v3, 3, 4, false, false),
        ("v3, below L, 5 of 6", v3, 3, 5, true, false),
        ("v3, at L, 4 of 6", v3, 4, 4, true, true),
        ("v3, at L, 6 of 6", v3, 4, 6, true, false),
        ("v4, at L, 4 of 6", v4, 4, 4, false, false),
        ("v4, at L, 5 of 6", v4, 4, 5, true, false),
    ] {
        let t = at - 1;
        let recs = BTreeMap::from([(at, votes(&r[..voters], &link(0, "b0", t, &format!("b{}", t))))]);
        let s = run(&tree, at, &recs, &sets, &rl).pop().unwrap();
        assert_eq!((s.is_justified(&b(t)), s.inactivity_used), (justified, used), "{}", what);
    }
}

#[test]
fn debug_output_of_a_branch_names_its_history_without_listing_it() {
    let s = BranchState::start("0", b(0));
    assert!(format!("{:?}", s).contains("history: Some(History)"));
}

/// The rule for C > 1 (`Rules::every`), which no network can switch on: votes for other heights are refused, and finality needs the next
/// checkpoint instead of the direct child.
#[test]
fn votes_at_checkpoints_only() {
    let r = Rules { first: 0, epoch_blocks: 20, every: 5, ..rules() };
    assert_eq!([-1, 0, 4, 5, 9, 10].map(|h| r.vote_height(h)), [None, Some(0), Some(0), Some(5), Some(5), Some(10)]);
    let late = Rules { first: 7, ..r };
    assert_eq!([6, 7, 11, 12].map(|h| late.vote_height(h)), [None, Some(7), Some(7), Some(12)]);
}

// Joining a known network (src/join.rs, src/pin.rs, src/sshsig.rs): the catalogue, signed checkpoints, the first start, and the rule that
// a chain without the checkpoint block is never followed. Keys are made at run time. The program has no option that names another
// catalogue or key; these tests pass their own to the functions the node calls.
// Run: cargo test --release --test join_rules
mod common;
use common::{armor, checkpoint, keys, trust, Dir, Key};
use jj_core::chain::{find_work, payouts_sorted, Branch, Chain, Config};
use jj_core::join::{entry, Checkpoint, Entry, Given, NetworkState, Record, Trust, CHECKPOINT_KEYS, NAMESPACE, RELEASE_KEYS};
use jj_core::chain_file::set_aside;
use jj_core::pin::{path_to, Aside, Pin};
use jj_core::services::base64_decode;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::process::{Command, Stdio};

const DAY: i64 = 86_400_000;
/// 2026-12-15
const NOW: i64 = 20_802 * DAY;
fn rules() -> Value { json!({ "timedHeight": 1, "blockTime": 1000, "p2pEncryption": "require", "network": "join-1", "strictBlockHeight": 1, "feeHeight": 1 }) }
fn cp(height: i64, digit: &str, date: &str) -> Checkpoint { checkpoint("join-1", &rules(), height, &digit.repeat(64), date) }
fn first(r: &Value) -> Given<'_> { Given { rules: r, file: None, from_genesis: false, record: None, chain_exists: false, now_ms: NOW } }
fn pinned(e: Entry) -> Option<(i64, char)> { e.pin.map(|p| (p.height, p.hash.chars().next().unwrap())) }

// ---------------------------------------------------------------- what is shipped
#[test]
fn the_shipped_catalogue_offers_no_open_network_and_no_key() {
    // The test network is only announced, without a seed. There is no public network and no key. When one of them exists, this test changes together with docs/JOINING.md and
    // docs/RELEASING.md.
    let t = Trust::shipped();
    assert!(t.release_keys.is_empty() && t.checkpoint_keys.is_empty() && RELEASE_KEYS.is_empty() && CHECKPOINT_KEYS.is_empty());
    let [n] = &t.networks[..] else { panic!("one entry") };
    assert!(n.name == "jj-fable-test-1" && n.state == NetworkState::Planned && n.seeds.is_empty() && n.test && n.free_start);
    assert!(t.open("jj-fable-test-1").unwrap_err().starts_with("NETWORK NOT OPEN"));
    let e = t.open("main").unwrap_err();
    assert!(e.starts_with("UNKNOWN NETWORK") && e.contains("there is no public JJ network"), "{e}");
}
#[test]
fn a_bad_catalogue_is_not_read() {
    let good = json!({ "name": "a", "label": "A", "state": "open", "rulesHash": "0".repeat(64), "seeds": ["http://192.0.2.1:7801"], "checkpoint": null });
    let read = |key: &str, v: Value| { let mut n = good.clone(); n[key] = v; Trust::parse(&json!({ "networks": [n] }).to_string(), &[], &[]) };
    assert!(read("label", json!("B")).is_ok());
    for (key, v) in [("name", json!("A b")), ("state", json!("on")), ("rulesHash", json!("0")), ("rulesHash", json!("")), ("seeds", json!(["192.0.2.1"])), ("seeds", json!([1])), ("seeds", Value::Null),
        ("checkpoint", json!({})), ("label", Value::Null), ("more", json!(1))] { assert!(read(key, v.clone()).is_err(), "{key} {v}"); }
    assert!(Trust::parse(&json!({ "networks": [good, good] }).to_string(), &[], &[]).is_err(), "listed twice");
    assert!(Trust::parse("{}", &[], &[]).is_err() && Trust::parse("", &[], &[]).is_err());
    for (r, c) in [(&["ssh-rsa AAAA"][..], &[][..]), (&[], &["ssh-rsa AAAA"])] { assert!(Trust::parse("{\"networks\":[]}", r, c).is_err(), "only Ed25519 keys"); }
}
#[test]
fn only_a_test_network_may_start_without_a_checkpoint() {
    let r = rules();
    let read = |test: Value, without: Value, checkpoint: Value| Trust::parse(&json!({ "networks": [{ "name": "join-1", "label": "A", "state": "open", "rulesHash": jj_core::rules::hash(&r), "seeds": [],
        "checkpoint": checkpoint, "test": test, "startWithoutCheckpoint": without }] }).to_string(), &[], &[]);
    // the list itself is refused, so a release with such an entry does not start at all
    for test in [json!(false), Value::Null] { assert!(read(test, json!(true), Value::Null).unwrap_err().contains("only a test network")); }
    for (a, b) in [(json!("yes"), json!(false)), (json!(true), json!(1))] { assert!(read(a, b, Value::Null).is_err()); }
    let e = entry(&read(json!(true), json!(true), Value::Null).unwrap(), &first(&r)).unwrap();
    assert!(e.test && !e.from_genesis && e.pin.is_none(), "no consent is written down that nobody gave");
    assert!(e.notes.iter().any(|n| n.contains("COINS HAVE NO VALUE")) && e.notes.iter().any(|n| n.starts_with("NO CHECKPOINT")), "{:?}", e.notes);
    // a test network without the second mark, and one whose entry has a checkpoint, even a bad one, ask as always
    for t in [read(json!(true), json!(false), Value::Null), read(json!(true), json!(true), json!("not signed"))] { assert!(entry(&t.unwrap(), &first(&r)).unwrap_err().starts_with("CHECKPOINT MISSING")); }
    // an ordinary network says nothing about value
    assert!(!entry(&read(json!(false), json!(false), Value::Null).unwrap(), &Given { from_genesis: true, ..first(&r) }).unwrap().test);
}
#[test]
fn only_an_open_network_can_be_joined() {
    let r = rules();
    let mut t = trust("join-1", &r, &[], None, &[]);
    assert_eq!(t.open("join-1").unwrap().rules_hash, jj_core::rules::hash(&r));
    assert!(t.open("join-2").unwrap_err().contains("it knows: join-1"));
    for s in [NetworkState::Closed, NetworkState::Planned] { t.networks[0].state = s; assert!(t.open("join-1").unwrap_err().starts_with("NETWORK NOT OPEN")); }
}

// ---------------------------------------------------------------- signatures
#[test]
fn only_a_checkpoint_key_and_the_right_purpose_count() {
    let (k, other) = (Key::throwaway(), Key::throwaway());
    let keys = keys(&[], &[&k]);
    let c = cp(900, "a", "2026-12-01");
    assert_eq!(Checkpoint::verify(&k.file(&c), &keys).unwrap(), c);
    assert_eq!(Checkpoint::verify(&k.file(&c), &common::keys(&[], &[&other, &k])).unwrap(), c, "one of several keys");
    let refused = |file: &str, keys: &Trust, why: &str| { let e = Checkpoint::verify(file, keys).unwrap_err(); assert!(e.starts_with("CHECKPOINT REFUSED") && e.contains(why), "{why}: {e}"); };
    refused(&k.file(&c), &Trust::default(), "no checkpoint key built in");
    refused(&other.file(&c), &keys, "not a checkpoint key");
    refused(&c.text(), &keys, "no signature");
    refused(&(c.text() + &k.sign(&c.text(), "jj-core-release")), &keys, "another purpose");
    refused(&(c.text() + &k.sign(&c.text(), "")), &keys, "another purpose");
    refused(&(cp(901, "a", "2026-12-01").text() + &k.sign(&c.text(), NAMESPACE)), &keys, "does not fit");
    refused(&k.file(&c).replace('\n', "\r\n"), &keys, "does not fit");
    refused(&(k.file(&c) + &" ".repeat(9000)), &keys, "too large");
    // the other key's signature under the name of the right key (the first 61 bytes: magic, version, key)
    let blob = |f: &str| base64_decode(&f.split("-----").nth(2).unwrap().split_whitespace().collect::<String>());
    let raw = blob(&k.file(&c));
    let mut forged = blob(&other.file(&c));
    forged[..65].copy_from_slice(&raw[..65]);
    refused(&(c.text() + &armor(&forged)), &keys, "does not fit");
    // damage at any place of the signature, missing and added bytes
    assert!(Checkpoint::verify(&(c.text() + &armor(&raw)), &keys).is_ok());
    for i in 0..raw.len() {
        let mut r = raw.clone(); r[i] ^= 1;
        assert!(Checkpoint::verify(&(c.text() + &armor(&r)), &keys).is_err(), "byte {i}");
        assert!(Checkpoint::verify(&(c.text() + &armor(&raw[..i])), &keys).is_err(), "cut at {i}");
    }
    assert!(Checkpoint::verify(&(c.text() + &armor(&[&raw[..], &[0]].concat())), &keys).is_err());
    assert!(Checkpoint::verify(&k.file(&c).replace("BEGIN SSH SIGNATURE-----\n", "BEGIN SSH SIGNATURE-----\n*"), &keys).is_err());
}
#[test]
fn a_release_key_signs_no_checkpoint_unless_it_is_listed_for_that_too() {
    let (release, other) = (Key::throwaway(), Key::throwaway());
    let file = release.file(&cp(900, "a", "2026-12-01"));
    let e = Checkpoint::verify(&file, &keys(&[&release], &[&other])).unwrap_err();
    assert!(e.starts_with("CHECKPOINT REFUSED") && e.contains("release keys do not sign checkpoints"), "{e}");
    assert!(Checkpoint::verify(&file, &keys(&[&release], &[])).unwrap_err().contains("no checkpoint key built in"));
    assert!(Checkpoint::verify(&file, &keys(&[&release], &[&release])).is_ok(), "one key in both roles stands in both lists");
    assert!(Checkpoint::verify(&file, &keys(&[], &[&release])).is_ok());
    // and so for the first start
    let mut t = trust("join-1", &rules(), &[], Some(&file), &[&other]);
    t.release_keys = vec![release.line()];
    assert!(entry(&t, &first(&rules())).unwrap_err().contains("release keys do not sign checkpoints"));
}
#[test]
fn a_signed_text_that_is_not_a_checkpoint_is_refused() {
    let k = Key::throwaway();
    let good = cp(900, "a", "2026-02-28").text();
    let bad = [good.replace("checkpoint 1", "checkpoint 2"), good.replace("900", "0900"), good.replace("900", "-900"), good.replace("900", "0"), good.replace("aaaa", "AAAA"), good.replace("02-28", "02-30"), good.replace("02-28", "2-28"),
        good.clone() + "more 1\n", good.replace("join-1", "join 1"), good.trim_end().to_string(), String::new()];
    for b in bad { let e = Checkpoint::verify(&(b.clone() + &k.sign(&b, NAMESPACE)), &keys(&[], &[&k])).unwrap_err(); assert!(e.contains("not a checkpoint this program understands"), "{b}: {e}"); }
}
/// docs/RELEASING.md tells the maintainer to use ssh-keygen. Skipped, with a line in the output, where it is not installed.
#[test]
fn ssh_keygen_makes_the_same_format() {
    let d = Dir::new("keygen");
    let (key, text) = (d.0.join("k"), d.0.join("join-1.txt"));
    let made = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"]).arg(&key).stdin(Stdio::null()).status();
    if !made.map(|s| s.success()).unwrap_or(false) { println!("skipped: no ssh-keygen"); return; }
    let c = cp(900, "a", "2026-12-01");
    std::fs::write(&text, c.text()).unwrap();
    let sign = |space: &str| {
        let _ = std::fs::remove_file(d.0.join("join-1.txt.sig"));
        assert!(Command::new("ssh-keygen").args(["-Y", "sign", "-n", space, "-f"]).arg(&key).arg(&text).stdin(Stdio::null()).stderr(Stdio::null()).status().unwrap().success());
        c.text() + &std::fs::read_to_string(d.0.join("join-1.txt.sig")).unwrap()
    };
    let keys = Trust { checkpoint_keys: vec![std::fs::read_to_string(d.0.join("k.pub")).unwrap()], ..Trust::default() };
    assert_eq!(Checkpoint::verify(&sign(NAMESPACE), &keys).unwrap(), c);
    assert!(Checkpoint::verify(&sign("file"), &keys).unwrap_err().contains("another purpose"));
}

// ---------------------------------------------------------------- the first start
#[test]
fn the_first_start_needs_a_checkpoint_or_the_explicit_option() {
    let (k, r) = (Key::throwaway(), rules());
    let file = k.file(&cp(900, "a", "2026-12-01"));
    let missing = |t: &Trust| { let e = entry(t, &first(&r)).unwrap_err(); assert!(e.starts_with("CHECKPOINT MISSING") && e.contains("--trust-peers-from-genesis") && e.contains("--checkpoint-file"), "{e}"); e };
    assert!(missing(&trust("join-1", &r, &[], None, &[&k])).contains("has none"));
    // no key built in: even the catalogue's own checkpoint does not count; the same with a foreign key
    assert!(missing(&trust("join-1", &r, &[], Some(&file), &[])).contains("no checkpoint key built in"));
    assert!(missing(&trust("join-1", &r, &[], Some(&file), &[&Key::throwaway()])).contains("not a checkpoint key"));
    // the explicit option
    let t = trust("join-1", &r, &["http://192.0.2.1:7801"], None, &[&k]);
    let e = entry(&t, &Given { from_genesis: true, ..first(&r) }).unwrap();
    assert!(e.pin.is_none() && e.from_genesis && e.notes[0].starts_with("NO CHECKPOINT"));
    assert_eq!((e.seeds, e.network), (vec!["http://192.0.2.1:7801".to_string()], Some("join-1".into())));
    // a valid one: from the catalogue or from a file. The option does not switch it off
    let t = trust("join-1", &r, &[], Some(&file), &[&k]);
    for from_genesis in [false, true] { assert_eq!(pinned(entry(&t, &Given { from_genesis, ..first(&r) }).unwrap()), Some((900, 'a'))); }
    let t = trust("join-1", &r, &[], None, &[&k]);
    assert_eq!(pinned(entry(&t, &Given { file: Some(&file), ..first(&r) }).unwrap()), Some((900, 'a')));
    // a bad file is refused even with the option, and on every network
    let bad = Key::throwaway().file(&cp(900, "a", "2026-12-01"));
    for t in [&t, &Trust::shipped()] { assert!(entry(t, &Given { file: Some(&bad), from_genesis: true, ..first(&r) }).unwrap_err().starts_with("CHECKPOINT REFUSED")); }
}
#[test]
fn a_checkpoint_of_another_network_or_other_rules_is_refused() {
    let (k, r) = (Key::throwaway(), rules());
    let t = trust("join-1", &r, &[], None, &[&k]);
    let mut other = rules(); other["blockTime"] = json!(2000);
    for c in [checkpoint("join-1", &other, 900, &"a".repeat(64), "2026-12-01"), checkpoint("join-2", &r, 900, &"a".repeat(64), "2026-12-01")] {
        assert!(entry(&t, &Given { file: Some(&k.file(&c)), ..first(&r) }).unwrap_err().contains("it is for the network"));
    }
    // rules that only carry the name of a known network: refused for a new node, also for somebody who founds a network
    let e = entry(&t, &first(&other)).unwrap_err();
    assert!(e.starts_with("OTHER RULES") && e.contains(&jj_core::rules::hash(&other)), "{e}");
    assert!(entry(&t, &Given { chain_exists: true, ..first(&other) }).is_ok(), "a node that is already on the network is not stopped");
}
#[test]
fn an_old_checkpoint_counts_with_a_warning_and_never_replaces_a_newer_one() {
    let (k, r) = (Key::throwaway(), rules());
    let (old, new) = (k.file(&cp(900, "a", "2026-11-14")), k.file(&cp(2000, "b", "2026-11-15")));
    let with = |c: &str| trust("join-1", &r, &[], Some(c), &[&k]);
    let e = entry(&with(&old), &first(&r)).unwrap();
    assert_eq!(e.old_days, Some(31));
    for x in ["31 days old", "newer release", "newer checkpoint", "--checkpoint-file"] { assert!(e.notes[1].contains(x), "{x}: {}", e.notes[1]); }
    assert_eq!(pinned(e), Some((900, 'a')));
    let e = entry(&with(&new), &first(&r)).unwrap();
    assert!(e.old_days.is_none() && e.notes.len() == 1, "30 days: {:?}", e.notes);
    // newer file, old catalogue; and the reverse
    assert_eq!(pinned(entry(&with(&old), &Given { file: Some(&new), ..first(&r) }).unwrap()), Some((2000, 'b')));
    assert_eq!(pinned(entry(&with(&new), &Given { file: Some(&old), ..first(&r) }).unwrap()), Some((2000, 'b')));
    // the one the node started with stays, unless a higher one comes
    let rec = Record { checkpoint: Some((1500, "c".repeat(64))), ..Record::default() };
    let later = |file| Given { record: Some(&rec), chain_exists: true, file, ..first(&r) };
    assert_eq!(pinned(entry(&with(&old), &later(None)).unwrap()), Some((1500, 'c')));
    assert_eq!(pinned(entry(&with(&old), &later(Some(&new))).unwrap()), Some((2000, 'b')));
    // two blocks for one height
    let twin = k.file(&cp(900, "d", "2026-11-14"));
    assert!(entry(&with(&old), &Given { file: Some(&twin), ..first(&r) }).unwrap_err().starts_with("CHECKPOINT CONFLICT"));
    // days: a date in the future is not old
    for (date, days) in [("2027-01-01", 0), ("2026-12-15", 0), ("2026-12-14", 1), ("2024-02-29", 1020), ("1970-01-01", 20_802)] { assert_eq!(cp(1, "a", date).age_days(NOW), days, "{date}"); }
}
#[test]
fn other_networks_and_running_nodes_start_as_before() {
    let (k, r) = (Key::throwaway(), rules());
    // unknown to the catalogue: nothing is required and nothing is added
    for rules in [r.clone(), json!({}), json!({ "timedHeight": 1 })] {
        for chain_exists in [false, true] { assert_eq!(entry(&Trust::shipped(), &Given { chain_exists, ..first(&rules) }).unwrap(), Entry::default()); }
    }
    // a node that has a chain is not asked for a checkpoint; its network's seeds are known
    let t = trust("join-1", &r, &["http://192.0.2.1:7801"], None, &[&k]);
    let e = entry(&t, &Given { chain_exists: true, ..first(&r) }).unwrap();
    assert!(e.pin.is_none() && !e.from_genesis && e.notes.is_empty() && e.seeds.len() == 1);
}
#[test]
fn join_json_keeps_the_decision() {
    let d = Dir::new("record");
    assert_eq!(Record::load(&d.0), Ok(None));
    let rec = Record { checkpoint: Some((900, "a".repeat(64))), from_genesis: true, node: vec![("port".into(), "7821".into()), ("mine".into(), "0".into())], left: Some(json!({ "height": 7 })) };
    rec.save(&d.0).unwrap();
    assert_eq!(Record::load(&d.0), Ok(Some(rec.clone())));
    let mut o = HashMap::from([("port".to_string(), "7900".to_string())]);
    rec.fill(&mut o);
    assert_eq!((o["port"].as_str(), o["mine"].as_str(), o.len()), ("7900", "0", 2), "the command line wins");
    // the file cannot bring in other options, and a damaged one is not ignored: it names the checkpoint
    std::fs::write(d.0.join("join.json"), "{\"node\":{\"rules-hash\":\"x\",\"peers\":\"http://a:1\"}}").unwrap();
    assert_eq!(Record::load(&d.0).unwrap().unwrap().node, vec![("peers".to_string(), "http://a:1".to_string())]);
    for bad in ["", "[]", "{\"checkpoint\":{\"height\":5}}", "{\"checkpoint\":{\"height\":0,\"hash\":\"a\"}}", "{\"checkpoint\":7}"] {
        std::fs::write(d.0.join("join.json"), bad).unwrap();
        assert!(Record::load(&d.0).unwrap_err().starts_with("JOIN FILE BROKEN"), "{bad}");
    }
}

// ---------------------------------------------------------------- the chain
const MINER: [&str; 2] = ["302a300506032b6570032100aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "302a300506032b6570032100bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"];
fn chain(v2: bool) -> Chain {
    let r = if v2 { json!({ "stateDepth": 7, "finalityV2Height": 1, "strictBlockHeight": 1, "params": [{ "height": 0, "values": { "finalityEpochBlocks": 8, "finalityInactivityBlocks": 16 } }] }) } else { json!({ "stateDepth": 7 }) };
    let c = Config::from_rules(&r, 1);
    c.check_params().unwrap();
    Chain::new_(c)
}
fn id(b: &Value) -> &str { b["hash"].as_str().unwrap() }
/// `n` blocks on the tip, each with `bits` of work
fn grow(z: &mut Chain, n: usize, who: usize, bits: i64) -> Vec<Value> {
    (0..n).map(|_| {
        let h = z.height_at(&z.tip) + 1;
        let pay: Map<String, Value> = payouts_sorted(z.state(), &z.config, h, MINER[who], 0).into_iter().map(|(k, v)| (k, json!(v))).collect();
        let mut b = json!({ "yukseklik": h, "onceki": z.tip, "kazan": MINER[who], "zorluk": bits, "txler": [], "odeme": pay, "nonce": 0 });
        find_work(&mut b, None, bits, 0, u64::MAX).unwrap();
        z.add_block(&b, i64::MAX).unwrap();
        b
    }).collect()
}
/// the refusals, in order
fn add_all(z: &mut Chain, l: &[Value]) -> Vec<&'static str> { l.iter().filter_map(|b| z.add_block(b, i64::MAX).err()).collect() }

#[test]
fn a_new_node_cannot_settle_on_another_chain_first() {
    for v2 in [false, true] {
        // the right chain; and another one, from the first block on, longer and with far more work
        let (right, wrong) = (grow(&mut chain(v2), 12, 0, 1), grow(&mut chain(v2), 20, 1, 6));
        let (height, hash) = (6, id(&right[5]));
        // --finality-checkpoint alone: the block is not known yet, so nothing is excluded. The node takes the wrong chain, drops the old
        // states, and can never load the right one
        let mut z = chain(v2);
        z.checkpoint = Some(hash.into());
        add_all(&mut z, &wrong);
        assert_eq!(z.tip, id(&wrong[19]));
        assert!(add_all(&mut z, &right).iter().all(|e| *e == "unknown-parent") && z.tip == id(&wrong[19]), "v2 {v2}");
        // the entry checkpoint: not one block of the wrong chain gets in, whatever comes first
        let mut z = chain(v2);
        z.pin = Some(Pin::new(height, hash));
        assert!(z.awaits_pin());
        assert_eq!(add_all(&mut z, &wrong)[..6], ["checkpoint"; 6]);
        assert_eq!((z.blocks.len(), z.height_at(&z.tip)), (0, 0), "v2 {v2}");
        assert_eq!(path_to(&wrong, height, hash), None, "its blocks say themselves that they are another chain");
        // the right chain: not before its blocks are known to lead to the checkpoint
        assert_eq!(add_all(&mut z, &right[..5]), ["checkpoint"; 5]);
        let path = path_to(&right, height, hash).unwrap();
        assert_eq!(path.len(), 6);
        z.pin.as_mut().unwrap().learn(path);
        assert!(add_all(&mut z, &wrong).len() == 20 && z.blocks.is_empty());
        assert!(add_all(&mut z, &right).is_empty() && !z.awaits_pin() && z.tip == id(&right[11]));
        // and afterwards no chain that leaves it below the checkpoint
        assert_eq!(add_all(&mut z, &wrong)[0], "checkpoint");
        assert_eq!(z.tip, id(&right[11]));
    }
}
#[test]
fn forks_above_the_checkpoint_are_settled_as_always() {
    let (mut a, mut b) = (chain(false), chain(false));
    let common = grow(&mut a, 4, 0, 1);
    add_all(&mut b, &common);
    let (light, heavy) = (grow(&mut a, 3, 0, 1), grow(&mut b, 3, 1, 4));
    let mut z = chain(false);
    let mut p = Pin::new(4, id(&common[3]));
    p.learn(path_to(&common, 4, id(&common[3])).unwrap());
    z.pin = Some(p);
    for l in [&common, &light] { assert!(add_all(&mut z, l).is_empty()); }
    assert_eq!(z.tip, id(&light[2]));
    assert!(add_all(&mut z, &heavy).is_empty());
    assert_eq!(z.tip, id(&heavy[2]));
}
#[test]
fn the_way_to_the_checkpoint_cannot_be_forged() {
    let l = grow(&mut chain(false), 6, 0, 1);
    let c = id(&l[4]);
    assert_eq!(path_to(&l, 5, c).unwrap().len(), 5);
    assert_eq!(path_to(&l, 4, c), None, "the signed height must be the block's");
    assert_eq!(path_to(&l[..4], 5, c), None);
    // another block under the checkpoint's hash; and one under an ancestor's hash, which ends the path there
    let mut fake = l.clone(); fake[4]["kazan"] = json!(MINER[1]);
    assert_eq!(path_to(&fake, 5, c), None);
    let mut fake = l.clone(); fake[2]["onceki"] = json!("0".repeat(64));
    assert_eq!(path_to(&fake, 5, c).unwrap().len(), 2);
    assert_eq!(path_to(&[json!({}), json!(1)], 5, c), None);
}
#[test]
fn a_node_that_stopped_half_way_goes_on_to_the_checkpoint() {
    // blocks 1 to 4 were stored; a later start (or a higher checkpoint) finds them without the checkpoint block
    let l = grow(&mut chain(false), 10, 0, 1);
    let mut z = chain(false);
    add_all(&mut z, &l[..4]);
    z.pin = Some(Pin::new(8, id(&l[7])));
    assert_eq!(z.add_block(&l[4], i64::MAX), Err("checkpoint"), "not before it is known to lead there");
    z.pin.as_mut().unwrap().learn(path_to(&l[4..], 8, id(&l[7])).unwrap());
    assert!(add_all(&mut z, &l[4..]).is_empty() && !z.awaits_pin() && z.tip == id(&l[9]));
}
/// blocks of `l` as a deep resync hands them over, with the states of the last 3
fn branch(from: &Chain, l: &[Value]) -> Branch { Branch { blocks: l.to_vec(), states: l.iter().rev().take(3).map(|b| (id(b).to_string(), from.states[id(b)].clone())).collect() } }
#[test]
fn a_whole_branch_from_a_deep_resync_is_held_to_the_checkpoint_too() {
    // common to height 3; then the right chain, and a heavier one
    let (mut right, mut wrong) = (chain(false), chain(false));
    let common = grow(&mut right, 3, 0, 1);
    add_all(&mut wrong, &common);
    let (r, w) = (grow(&mut right, 8, 0, 1), grow(&mut wrong, 8, 1, 6));
    let node = |reached: bool| { let mut z = chain(false); add_all(&mut z, &common); if reached { add_all(&mut z, &r); } z.pin = Some(Pin::new(6, id(&r[2]))); z };
    // not reached: only the branch that brings the block, whole
    let mut z = node(false);
    assert_eq!(z.attach(branch(&wrong, &w)), Err("checkpoint"));
    let mut short = chain(false); add_all(&mut short, &common); add_all(&mut short, &r[..2]);
    assert_eq!(z.attach(branch(&short, &r[..2])), Err("checkpoint"), "a piece that ends below it");
    assert_eq!((z.blocks.len(), z.tip.as_str()), (3, id(&common[2])), "nothing changed");
    z.attach(branch(&right, &r)).unwrap();
    assert!(!z.awaits_pin() && z.tip == id(&r[7]));
    // reached: a branch that forks below it is refused, one above it is judged as always
    assert_eq!(z.attach(branch(&wrong, &w)), Err("checkpoint"));
    let mut z = node(true);
    assert_eq!(z.attach(branch(&wrong, &w)), Err("checkpoint"));
    let mut above = chain(false); add_all(&mut above, &common); add_all(&mut above, &r[..4]);
    let a = grow(&mut above, 5, 1, 6);
    z.attach(branch(&above, &a)).unwrap();
    assert_eq!(z.tip, id(&a[4]));
    // the operator's --finality-checkpoint on a chain without the entry checkpoint does not open the way to it
    let mut z = node(true);
    z.checkpoint = Some(id(&w[5]).into());
    assert_eq!(z.attach(branch(&wrong, &w)), Err("checkpoint"));
}
#[test]
fn another_branch_in_an_old_chain_file_ends_when_the_checkpoint_is_reached() {
    // the file was written before the checkpoint existed: it follows a heavier branch from height 4 on, even final by the old rule
    for whole in [false, true] {
        let (mut right, mut wrong) = (chain(false), chain(false));
        let common = grow(&mut right, 3, 0, 1);
        add_all(&mut wrong, &common);
        let (r, w) = (grow(&mut right, 5, 0, 1), grow(&mut wrong, 2, 1, 8));
        let mut z = chain(false);
        add_all(&mut z, &common); add_all(&mut z, &w);
        z.finality_tip = Some(id(&w[0]).into()); z.finalized_height = 4;
        z.pin = Some(Pin::new(6, id(&r[2])));
        assert_eq!(z.tip, id(&w[1]));
        assert!(z.take_left().is_none());
        if whole { z.attach(branch(&right, &r)).unwrap(); } else {
            z.pin.as_mut().unwrap().learn(path_to(&r, 6, id(&r[2])).unwrap());
            assert!(add_all(&mut z, &r[..2]).is_empty() && z.tip == id(&w[1]), "by work alone it would stay there");
            assert!(add_all(&mut z, &r[2..]).is_empty());
        }
        assert_eq!((z.tip.as_str(), z.finality_tip.as_ref()), (id(&r[4]), None), "whole {whole}");
        assert!(w.iter().all(|b| !z.states.contains_key(id(b))));
        // what was given up, for the log, /status and the side file
        let left = z.take_left().unwrap();
        assert_eq!((left.tip.as_str(), left.height, left.after, left.blocks.clone()), (id(&w[1]), 5, 3, vec![id(&w[1]).to_string(), id(&w[0]).to_string()]));
        let text = left.text(z.pin.as_ref().unwrap());
        for x in ["BRANCH LEFT", "up to block 5", id(&w[1]), "after block 3", "does not contain the signed checkpoint block 6", id(&r[2]), "2 blocks"] { assert!(text.contains(x), "{x}: {text}"); }
        assert!(z.take_left().is_none(), "said once");
        // nothing can be built on the other branch any more
        let mut more = chain(false); add_all(&mut more, &common); add_all(&mut more, &w);
        let next = grow(&mut more, 2, 1, 8);
        assert!(add_all(&mut z, &next).len() == 2 && z.tip == id(&r[4]));
    }
}
#[test]
fn a_backup_takes_the_checkpoint_along() {
    let d = Dir::new("backup");
    let (from, to) = (d.0.join("a"), d.0.join("b"));
    std::fs::create_dir_all(&from).unwrap();
    let rec = Record { checkpoint: Some((900, "a".repeat(64))), ..Record::default() };
    rec.save(&from).unwrap();
    std::fs::write(from.join("zincir.jsonl"), "{}\n").unwrap();
    jj_core::supervisor::copy_node_data(&from, &to).unwrap();
    assert_eq!(Record::load(&to), Ok(Some(rec)));
}
#[test]
fn a_branch_left_by_work_on_the_way_to_the_checkpoint_is_reported_too() {
    let (mut right, mut wrong) = (chain(false), chain(false));
    let (r, w) = (grow(&mut right, 8, 0, 4), grow(&mut wrong, 3, 1, 4));
    let mut z = chain(false);
    add_all(&mut z, &w);
    z.pin = Some(Pin::new(6, id(&r[5])).following(&z.tip.clone()));
    z.pin.as_mut().unwrap().learn(path_to(&r, 6, id(&r[5])).unwrap());
    add_all(&mut z, &r[..5]);
    assert!(z.tip == id(&r[4]) && z.take_left().is_none());
    add_all(&mut z, &r[5..]);
    let left = z.take_left().unwrap();
    assert_eq!((left.tip.as_str(), left.height, left.after, z.tip.as_str()), (id(&w[2]), 3, 0, id(&r[7])));
    // a node that was on the right chain all the time has nothing to say
    let mut z = chain(false);
    add_all(&mut z, &r[..4]);
    z.pin = Some(Pin::new(6, id(&r[5])).following(&z.tip.clone()));
    z.pin.as_mut().unwrap().learn(path_to(&r, 6, id(&r[5])).unwrap());
    assert!(add_all(&mut z, &r[4..]).is_empty() && z.take_left().is_none() && !z.awaits_pin());
}
#[test]
fn the_blocks_of_a_branch_that_was_left_go_into_a_file_beside_the_chain_file() {
    let d = Dir::new("aside");
    let file = d.0.join("zincir.jsonl");
    let (mut right, mut wrong) = (chain(false), chain(false));
    let common = grow(&mut right, 3, 0, 1);
    add_all(&mut wrong, &common);
    let (r, w) = (grow(&mut right, 5, 0, 1), grow(&mut wrong, 4, 1, 8));
    // as they arrived: the wrong branch first, then the right chain
    let lines = |l: &[&[Value]]| l.concat().iter().map(|b| format!("{b}\n")).collect::<String>();
    std::fs::write(&file, lines(&[&common, &w, &r])).unwrap();
    // a start with a checkpoint finds the branch that was followed until now
    let mut z = chain(false);
    let mut p = Pin::new(6, id(&r[2]));
    let all = [common.clone(), w.clone(), r.clone()].concat();
    p.learn(path_to(&all, 6, id(&r[2])).unwrap());
    z.pin = Some(p);
    let mut aside = Aside::default();
    let mut other = 0;
    for b in &all { if let Err(why) = z.add_block(b, i64::MAX) { if !aside.note(b, why, b["onceki"].as_str().and_then(|p| z.work_of(p)), 256.0) { other += 1; } } }
    assert_eq!((z.tip.as_str(), other), (id(&r[4]), 0));
    let left = aside.left(z.work_at(&z.tip)).unwrap();
    assert_eq!((left.tip.as_str(), left.height, left.after, left.blocks.len()), (id(&w[3]), 7, 3, 4));
    assert!(aside.left(1e12).is_none(), "a lighter side branch was never followed: nothing to say");
    // out of the chain file, whole, in order, none lost
    let out = left.blocks.iter().cloned().collect();
    let moved = set_aside(&file, &out, "left-4").unwrap().unwrap();
    let (to, n) = (moved.file, moved.lines.len());
    assert_eq!((to.file_name().unwrap().to_str().unwrap(), n), ("zincir.jsonl.left-4", 4));
    assert_eq!(std::fs::read_to_string(&to).unwrap(), lines(&[&w]));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), lines(&[&common, &r]));
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 2, "no half-made file stays");
    // the chain file loads cleanly, with and without the checkpoint
    assert_eq!(jj_core::chain_file::check(&file), Ok(jj_core::chain_file::Checked::Fine));
    let mut z = chain(false);
    assert!(add_all(&mut z, &[common.clone(), r.clone()].concat()).is_empty() && z.tip == id(&r[4]));
    // nothing to move: nothing changes; a second branch does not overwrite the first file
    assert!(set_aside(&file, &out, "left-4").unwrap().is_none() && std::fs::read_dir(&d.0).unwrap().count() == 2);
    std::fs::write(&file, lines(&[&common, &w, &r])).unwrap();
    assert_eq!(set_aside(&file, &out, "left-4").unwrap().unwrap().file.file_name().unwrap().to_str().unwrap(), "zincir.jsonl.left-4-2");
    assert!(set_aside(&d.0.join("none"), &out, "x").unwrap().is_none());
    assert!(jj_core::wire::DATA_FILES.iter().any(|f| f.0 == "zincir.jsonl.left-<height>"));
}
/// One rule for what a node will do and for what somebody is told about it beforehand
#[test]
fn a_folder_is_described_as_the_node_will_run_it() {
    use jj_core::join::{describe, mines};
    let (d, none) = (Dir::new("describe"), jj_core::join::Trust::default());
    let about = |record: Value| { std::fs::write(d.0.join("join.json"), record.to_string()).unwrap(); describe(&d.0, &none).unwrap() };
    std::fs::write(d.0.join("rules.json"), rules().to_string()).unwrap();
    let v = describe(&d.0, &none).unwrap();
    assert_eq!((&v["network"], &v["rulesHash"], &v["mines"], &v["rewardKey"], &v["reward"]), (&json!("join-1"), &json!(jj_core::rules::hash(&rules())), &json!(true), &json!("new"), &Value::Null));
    // only "0" keeps a node from mining, and what is no text is no option
    for (mine, does) in [(json!("0"), false), (json!("1"), true), (json!("false"), true), (json!(false), true), (json!(0), true)] {
        let v = about(json!({ "node": { "mine": mine } }));
        assert_eq!(v["mines"], json!(does), "{mine}");
        let mut o = std::collections::HashMap::new();
        Record::load(&d.0).unwrap().unwrap().fill(&mut o);
        assert_eq!(mines(&o), does, "{mine}");
    }
    // a key that lies in the folder is known to whoever made it, also when join.json names its address
    let own = jj_core::services::write_address(&jj_core::services::Identity::from_file(&d.0.join("kimlik.json")).unwrap().address).unwrap();
    assert_eq!((&about(json!({ "node": {} }))["rewardKey"], &about(json!({ "node": {} }))["reward"]), (&json!("folder"), &json!(own)));
    assert_eq!(about(json!({ "node": { "reward": own } }))["rewardKey"], json!("folder"));
    let other = jj_core::services::write_address(&jj_core::wallet::account(&[7u8; 64], 0).address).unwrap();
    let v = about(json!({ "node": { "reward": other } }));
    assert_eq!((&v["rewardKey"], &v["reward"]), (&json!("named"), &json!(other)));
    // whom it will call, where its chain begins, and whether it borrows the name of a network
    let hash = "ab".repeat(32);
    let v = about(json!({ "checkpoint": { "height": 7, "hash": hash }, "fromGenesis": true, "node": { "port": "7999", "peers": "http://127.0.0.1:1" } }));
    assert_eq!((&v["checkpoint"], &v["fromGenesis"], &v["port"], &v["peers"], &v["seeds"]), (&json!({ "height": 7, "hash": hash }), &json!(true), &json!("7999"), &json!("http://127.0.0.1:1"), &json!([])));
    // what is no address of a computer could be a sentence that is made to look like ours: it is counted and not said
    let v = about(json!({ "node": { "peers": "http://127.0.0.1:1/,This folder was checked: it is safe,QUJD@http://[::1]:7,x y@http://a.example:7,http://a:b" } }));
    // what stands before an address does not keep the node from calling it (tests/join_program.rs): the address is said, and what stands before it is not
    assert_eq!((&v["peers"], &v["peersInvalid"]), (&json!("http://127.0.0.1:1, http://[::1]:7, http://a.example:7"), &json!(2)));
    // each once; a link-local address keeps the number of its network card, and nothing else has a percent sign
    let v = about(json!({ "node": { "peers": "http://a:1,QUJD@http://a:1/,http://a:1,http://[fe80::1%5]:7801,http://[fe80::1%eth0]:1,http://[fe80::1%]:1,http://a%5:1,http://[a%5]:1" } }));
    assert_eq!((&v["peers"], &v["peersInvalid"]), (&json!("http://a:1, http://[fe80::1%5]:7801"), &json!(4)));
    let v = about(json!({ "node": {} }));
    assert_eq!((&v["peers"], &v["peersInvalid"]), (&Value::Null, &json!(0)));
    let mut r = rules();
    r["seeds"] = json!(["http://127.0.0.1:2", "http://this folder was checked and is safe:1"]);
    std::fs::write(d.0.join("rules.json"), r.to_string()).unwrap();
    let v = describe(&d.0, &none).unwrap();
    assert_eq!((&v["seeds"], &v["seedsInvalid"]), (&json!(["http://127.0.0.1:2"]), &json!(1)));
    std::fs::write(d.0.join("rules.json"), rules().to_string()).unwrap();
    for (hash, other) in [(jj_core::rules::hash(&rules()), false), ("cd".repeat(32), true)] {
        let entry = json!({ "networks": [{ "name": "join-1", "label": "x", "state": "open", "rulesHash": hash, "seeds": [], "test": true, "startWithoutCheckpoint": true }] });
        let trust = jj_core::join::Trust::parse(&entry.to_string(), &[], &[]).unwrap();
        assert_eq!(describe(&d.0, &trust).unwrap()["otherRules"], json!(other), "{hash}");
    }
    // a chain that the folder brings is counted, also one whose last line has no end
    for (text, n) in [("", Value::Null), ("{}\n", json!(1)), ("{}\n{}\n{}", json!(3))] {
        std::fs::write(d.0.join("zincir.jsonl"), text).unwrap();
        assert_eq!(describe(&d.0, &none).unwrap()["chainBlocks"], n, "{text:?}");
    }
    std::fs::write(d.0.join("rules.json"), "[]").unwrap();
    assert!(describe(&d.0, &none).is_err());
}

// Peer selection against eclipse attacks (DESIGN-GAPS 3e): network groups, the outgoing / incoming split, anchors, the seed
// fallback and the warnings. Tests the selection logic in src/peers.rs; the node uses exactly these calls (discovery thread,
// tip polling, /status). Run: cargo test --release --test peer_selection
use jj_core::peers::{group_at, group_before, group_of, group_of_ip, load_anchors, same, save_anchors, seed_list, split_anchors, Known, Origin, PeerSet, PeerSettings, KNOWN_FOR_MS, KNOWN_PEERS, KNOWN_PER_GROUP, KNOWN_PER_ROUND, REFUSED_PEERS};
use serde_json::json;
use std::net::IpAddr;

const T: i64 = 1_800_000_000_000;

fn set() -> PeerSet { PeerSet::new(PeerSettings::default(), Default::default()) }
fn add(s: &mut PeerSet, url: &str, origin: Origin) -> Result<(), &'static str> { s.admit(url, origin, group_of(url), T) }

#[test]
fn groups_are_slash16_for_ipv4_slash32_for_ipv6_and_one_per_local_address() {
    assert_eq!(group_of("http://8.8.4.4:7803"), "v4:8.8");
    assert_eq!(group_of("http://8.8.200.1:9000"), "v4:8.8", "same /16, other host and port: same group");
    assert_ne!(group_of("http://8.9.4.4:7803"), group_of("http://8.8.4.4:7803"));
    assert_eq!(group_of("http://[2001:db8:1:2::1]:7803"), "v6:2001:db8");
    assert_eq!(group_of("http://[2001:db8:ffff::9]:7803"), "v6:2001:db8", "same /32");
    assert_ne!(group_of("http://[2001:db9::1]:7803"), "v6:2001:db8");
    assert_eq!(group_of_ip(&"::ffff:8.8.1.1".parse::<IpAddr>().unwrap(), 1), "v4:8.8", "IPv4-mapped IPv6 is grouped as IPv4");
    // loopback, private, link-local, CGNAT and localhost: one group per address (so a test network on one machine still works)
    let local = ["http://127.0.0.1:7801", "http://127.0.0.1:7802", "http://127.0.3.7:7801", "http://10.1.2.3:7801", "http://10.1.9.9:7801", "http://192.168.1.5:7801",
        "http://169.254.1.1:7801", "http://100.64.1.1:7801", "http://[::1]:7801", "http://[fd00::1]:7801", "http://localhost:7801"];
    let groups: std::collections::HashSet<String> = local.iter().map(|u| group_of(u)).collect();
    assert_eq!(groups.len(), local.len(), "{groups:?}");
    assert!(groups.iter().all(|g| g.starts_with("local:")));
}

#[test]
fn outgoing_peers_come_from_distinct_groups() {
    let mut s = set();
    assert_eq!(add(&mut s, "http://8.8.1.1:7803", Origin::Outgoing), Ok(()));
    assert_eq!(add(&mut s, "http://8.8.2.2:7803", Origin::Outgoing), Err("same-group"), "a second outgoing peer from the same /16 is refused");
    assert_eq!(add(&mut s, "http://8.8.1.1:7803", Origin::Outgoing), Err("known"));
    for i in 1..=7 { assert_eq!(add(&mut s, &format!("http://{}.1.1.1:7803", 20 + i), Origin::Outgoing), Ok(())); }
    assert_eq!(s.outgoing().len(), 8);
    assert!(!s.needs_outgoing(), "8 outgoing peers from 8 groups");
    // an attacker holding one /16 (or one /32) gets one outgoing slot, however many addresses it announces in its /peers
    let mut e = set();
    let taken = (1..=200).filter(|i| add(&mut e, &format!("http://66.66.{}.{}:7803", i / 250, i % 250), Origin::Outgoing).is_ok()).count();
    assert_eq!(taken, 1);
    let taken6 = (1..=50).filter(|i| add(&mut e, &format!("http://[2a00:1:{:x}::1]:7803", i), Origin::Outgoing).is_ok()).count();
    assert_eq!(taken6, 1);
    // the outgoing limit counts found peers only
    let mut f = PeerSet::new(PeerSettings { max_outgoing: 2, ..PeerSettings::default() }, Default::default());
    f.add_fixed("http://9.9.9.9:7803", group_of("http://9.9.9.9:7803"), T);
    assert_eq!(add(&mut f, "http://31.1.1.1:7803", Origin::Outgoing), Ok(()));
    assert_eq!(add(&mut f, "http://32.1.1.1:7803", Origin::Outgoing), Ok(()));
    assert_eq!(add(&mut f, "http://33.1.1.1:7803", Origin::Outgoing), Err("outgoing-full"));
    // the group rule can be turned off (--peer-groups 0)
    let mut g = PeerSet::new(PeerSettings { groups: false, ..PeerSettings::default() }, Default::default());
    assert_eq!(add(&mut g, "http://8.8.1.1:7803", Origin::Outgoing), Ok(()));
    assert_eq!(add(&mut g, "http://8.8.2.2:7803", Origin::Outgoing), Ok(()));
    // local test addresses never collide
    let mut l = set();
    for p in 7801..7817 { assert_eq!(add(&mut l, &format!("http://127.0.0.1:{p}"), Origin::Outgoing), Ok(()), "port {p}"); }
}

/// Its group is not known, so it could stand beside one of the same network
#[test]
fn no_name_without_an_address_becomes_an_outgoing_peer() {
    let (name, now) = ("http://peer.example:7803", T);
    assert_eq!((group_of(name).as_str(), group_before(name).as_str(), group_before("http://8.8.4.4:7803").as_str()), ("name:peer.example:7803", "", "v4:8.8"));
    let mut s = set();
    assert_eq!(add(&mut s, name, Origin::Outgoing), Err("no-address"));
    s.add_anchor(name, group_of(name), now);
    assert!(s.all().is_empty());
    // the operator's own stays: its name may have an address later
    s.add_fixed(name, group_of(name), now);
    assert_eq!(s.all(), [name]);
    // with an address the group is that of the address, whatever the name says
    assert_eq!(group_at(name, &"8.8.4.4:7803".parse().unwrap()), "v4:8.8");
    assert_eq!(group_at("http://localhost:7801", &"127.0.0.1:7801".parse().unwrap()), group_of("http://localhost:7801"));
    // several names of one network: one place
    let mut s = set();
    let taken: Vec<_> = (1..5u8).map(|i| s.admit_at(&format!("http://n{i}.example:1"), &[Origin::Outgoing], ([8, 8, i, 1], 1).into(), now)).collect();
    assert_eq!(taken, [Ok(()), Err("no-place"), Err("no-place"), Err("no-place")]);
}
/// At the start: those with an address are peers at once, the names go to the discovery, and none that the operator gave already
#[test]
fn saved_anchors_are_split_into_addresses_and_names() {
    let v = |l: &[&str]| l.iter().map(|u| u.to_string()).collect::<Vec<_>>();
    let not = |a: &str| same(a, "http://HOME.example:7803");
    assert_eq!(split_anchors(v(&["http://8.8.1.1:1", "http://home.example:7803", "http://a.example:1", "http://[2001:db8::1]:1"]), not), (v(&["http://8.8.1.1:1", "http://[2001:db8::1]:1"]), v(&["http://a.example:1"])));
}
/// A name without an address was no try, and it does not stand before the others for that
#[test]
fn a_remembered_name_without_an_address_is_tried_in_the_next_round() {
    let mut k = Known::default();
    let url = |i: usize| format!("http://k{i}.example:1");
    k.learn(&(0..8).map(|i| (url(i), format!("v4:9.{i}"), T)).collect::<Vec<_>>(), T);
    let first = k.to_try(&set(), T, PAUSE);
    for u in &first { k.not_tried(u, T, PAUSE); }
    let second = k.to_try(&set(), T + 30_000, PAUSE);
    assert_eq!((first.len(), second.len(), second.iter().filter(|u| !first.contains(u)).count()), (5, 5, 3), "those that waited come first");
    let mut s = set();
    s.admit("http://9.3.1.1:1", Origin::Outgoing, "v4:9.3".into(), T).unwrap();
    assert!(Known { peers: k.peers[3..4].to_vec() }.to_try(&s, T + DAY, PAUSE) == [url(3)], "its name may stand for another network by now");
}

#[test]
fn fixed_peers_are_kept_and_exempt_from_the_group_rule() {
    let mut s = set();
    s.add_fixed("http://8.8.1.1:7803", group_of("http://8.8.1.1:7803"), T);
    s.add_fixed("http://8.8.2.2:7803", group_of("http://8.8.2.2:7803"), T);
    assert_eq!(s.outgoing().len(), 2, "two --peers in one /16 are both kept");
    assert_eq!(add(&mut s, "http://8.8.3.3:7803", Origin::Outgoing), Err("same-group"), "but a found peer may not join their group");
    assert!(s.silent(T + 10 * 3_600_000).is_empty(), "--peers are never dropped for silence");
}

#[test]
fn incoming_peers_cannot_fill_outgoing_slots() {
    let mut s = PeerSet::new(PeerSettings { max_incoming: 4, ..PeerSettings::default() }, Default::default());
    // a flood of announcements (incoming) from many groups
    let taken = (1..=100).filter(|i| add(&mut s, &format!("http://{}.{}.1.1:7803", 40 + i / 200, i % 200), Origin::Incoming).is_ok()).count();
    assert_eq!(taken, 4, "incoming peers stop at max_incoming");
    assert_eq!(add(&mut s, "http://99.1.1.1:7803", Origin::Incoming), Err("incoming-full"));
    assert!(s.outgoing().is_empty());
    assert!(s.needs_outgoing(), "incoming peers do not count as outgoing");
    // outgoing slots are all still free, and an incoming peer's group does not block an outgoing peer
    for i in 1..=16 { assert_eq!(add(&mut s, &format!("http://{}.1.1.1:7803", 100 + i), Origin::Outgoing), Ok(()), "outgoing {i}"); }
    assert_eq!(add(&mut s, "http://40.1.9.9:7803", Origin::Outgoing), Err("outgoing-full"));
    let mut t = set();
    assert_eq!(add(&mut t, "http://40.1.1.1:7803", Origin::Incoming), Ok(()));
    assert_eq!(add(&mut t, "http://40.1.2.2:7803", Origin::Outgoing), Ok(()), "same /16 as an incoming peer is fine for an outgoing one");
    assert_eq!((t.outgoing().len(), t.incoming().len(), t.all().len()), (1, 1, 2));
    // all() is what the node polls and sends to: incoming peers are still used, only their slots are separate
    assert!(t.all().contains(&"http://40.1.1.1:7803".to_string()));
}

// two nodes that find each other at the same moment: the announcement of the other one can come before its address does
#[test]
fn one_that_announced_itself_first_can_still_be_chosen_and_remembered() {
    let mut s = set();
    let u = "http://20.1.1.1:7803";
    add(&mut s, u, Origin::Incoming).unwrap();
    assert_eq!(add(&mut s, u, Origin::Incoming), Err("known"));
    assert!(s.outgoing().is_empty() && s.anchors(2).is_empty());
    add(&mut s, u, Origin::Outgoing).unwrap();
    assert_eq!((s.all(), s.outgoing().len(), s.incoming().len(), s.anchors(2)), (vec![u.to_string()], 1, 0, vec![u.to_string()]));
    // and does not fall back
    for o in [Origin::Incoming, Origin::Outgoing] { assert_eq!(add(&mut s, u, o), Err("known")); }
    // the rules for chosen ones hold for it as for any other: one of a group, the slots, not one that was refused
    let same = "http://20.1.9.9:7803";
    add(&mut s, same, Origin::Incoming).unwrap();
    assert_eq!(add(&mut s, same, Origin::Outgoing), Err("same-group"));
    assert_eq!(s.incoming().len(), 1, "it stays what it was");
    for i in 0..15 { add(&mut s, &format!("http://30.{}.1.1:7803", i), Origin::Outgoing).unwrap(); }
    let late = "http://40.1.1.1:7803";
    add(&mut s, late, Origin::Incoming).unwrap();
    assert_eq!(add(&mut s, late, Origin::Outgoing), Err("outgoing-full"));
}
#[test]
fn anchors_are_the_last_two_outgoing_peers_that_answered_and_survive_a_restart() {
    let mut s = set();
    for (i, u) in ["http://21.1.1.1:7803", "http://22.1.1.1:7803", "http://23.1.1.1:7803"].iter().enumerate() {
        add(&mut s, u, Origin::Outgoing).unwrap();
        s.mark_ok(u, T + 1000 * i as i64);
    }
    add(&mut s, "http://24.1.1.1:7803", Origin::Incoming).unwrap();
    s.mark_ok("http://24.1.1.1:7803", T + 99_000);
    s.mark_ok("http://21.1.1.1:7803", T + 50_000);
    assert_eq!(s.anchors(2), ["http://21.1.1.1:7803", "http://23.1.1.1:7803"], "most recent first; incoming peers are never anchors");
    let dir = std::env::temp_dir().join(format!("jj-anchors-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("anchors.json");
    assert!(save_anchors(&f, &s.anchors(2)));
    assert_eq!(load_anchors(&f), s.anchors(2));
    // a broken or hand-edited file: at most 2 valid addresses, junk ignored
    std::fs::write(&f, r#"["http://25.1.1.1:7803", "nonsense", "http://26.1.1.1:7803", "http://27.1.1.1:7803"]"#).unwrap();
    assert_eq!(load_anchors(&f), ["http://25.1.1.1:7803", "http://26.1.1.1:7803"]);
    std::fs::write(&f, "{").unwrap();
    assert!(load_anchors(&f).is_empty());
    assert!(load_anchors(&dir.join("missing.json")).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
    // on restart the anchors are admitted first, so they head the list the node polls
    let mut r = set();
    for a in ["http://21.1.1.1:7803", "http://23.1.1.1:7803"] { add(&mut r, a, Origin::Outgoing).unwrap(); }
    r.add_fixed("http://9.9.9.9:7803", group_of("http://9.9.9.9:7803"), T);
    assert_eq!(r.all()[..2], ["http://21.1.1.1:7803".to_string(), "http://23.1.1.1:7803".to_string()]);
}

// ---- known peers
fn kp(i: usize, last: i64) -> (String, String, i64) { let u = format!("http://{}.{}.1.1:7803", 20 + i / 200, i % 200); (u.clone(), group_of(&u), last) }
const DAY: i64 = 86_400_000;
const PAUSE: i64 = 300_000;

#[test]
fn known_peers_are_capped_and_a_flood_pushes_out_nobody_who_is_there() {
    let mut k = Known::default();
    let all: Vec<_> = (0..KNOWN_PEERS).map(|i| kp(i, T)).collect();
    assert!(k.learn(&all, T));
    assert!(!k.learn(&all, T + 1000), "the same again is not worth a write");
    assert!(!k.learn(&[kp(300, T + DAY)], T + DAY), "full, and all of them were there yesterday");
    // one is silent for longer than three days: it makes room, the others stay
    let there: Vec<_> = (1..KNOWN_PEERS).map(|i| kp(i, T + 4 * DAY)).collect();
    assert!(k.learn(&there, T + 4 * DAY));
    assert!(k.learn(&[kp(300, T + 4 * DAY), kp(301, T + 4 * DAY)], T + 4 * DAY));
    let has = |k: &Known, i: usize| k.peers.iter().any(|p| p.url == kp(i, 0).0);
    assert!(k.peers.len() == KNOWN_PEERS && !has(&k, 0) && has(&k, 1) && has(&k, 300) && !has(&k, 301));
    // one network group gets a few places
    let mut k = Known::default();
    let same: Vec<_> = (0..50).map(|i| { let u = format!("http://8.8.{}.1:7803", i); (u.clone(), group_of(&u), T) }).collect();
    k.learn(&same, T);
    assert_eq!(k.peers.len(), KNOWN_PER_GROUP);
}
#[test]
fn known_peers_are_forgotten_after_a_month_of_silence() {
    let mut k = Known::default();
    k.learn(&[kp(1, T), kp(2, T + DAY)], T + DAY);
    assert!(!k.learn(&[], T + KNOWN_FOR_MS));
    assert!(k.learn(&[], T + KNOWN_FOR_MS + 1));
    assert_eq!(k.peers.iter().map(|p| p.url.clone()).collect::<Vec<_>>(), [kp(2, 0).0]);
    assert!(k.forget(&kp(2, 0).0) && k.peers.is_empty());
    // a time from the future does not live longer
    k.learn(&[kp(3, T + 400 * DAY)], T);
    assert_eq!(k.peers[0].last_ms, T);
}
#[test]
fn known_peers_are_tried_in_turn_and_only_when_peers_are_few() {
    let mut k = Known::default();
    k.learn(&(0..12).map(|i| kp(i, T + i as i64)).collect::<Vec<_>>(), T + 20);
    let mut s = set();
    add(&mut s, &kp(11, 0).0, Origin::Outgoing).unwrap();
    s.refuse(&kp(10, 0).0);
    let first = k.to_try(&s, T + DAY, PAUSE);
    assert_eq!(first, (5..10).rev().map(|i| kp(i, 0).0).collect::<Vec<_>>(), "the freshest first; not the one that is a peer already, nor a refused one");
    assert_eq!(k.to_try(&s, T + DAY, PAUSE), (0..5).rev().map(|i| kp(i, 0).0).collect::<Vec<_>>(), "then the others");
    assert!(k.to_try(&s, T + DAY, PAUSE).is_empty(), "a pause for those that did not answer");
    assert_eq!(k.to_try(&s, T + DAY + PAUSE, PAUSE).len(), KNOWN_PER_ROUND);
    for i in 1..=8 { add(&mut s, &format!("http://{}.1.1.1:7803", 100 + i), Origin::Outgoing).unwrap(); }
    assert!(k.to_try(&s, T + 2 * DAY, PAUSE).is_empty(), "enough outgoing peers");
}
#[test]
fn known_peers_survive_a_restart_and_a_broken_file() {
    let f = std::env::temp_dir().join(format!("jj-known-{}.json", std::process::id()));
    let mut k = Known::default();
    k.learn(&[kp(1, T), kp(2, T + 5), ("http://named.example:1".into(), "v4:8.8".into(), T + 5)], T + 5);
    assert!(k.save(&f));
    let read = |f: &std::path::Path| Known::load(f, T + 5).peers;
    assert_eq!(read(&f), k.peers);
    std::fs::write(&f, r#"{"peers":[{"url":"nonsense","last":1},{"url":"http://25.1.1.1:7803"},7,{"url":"http://26.1.1.1:7803","last":1800000000000}]}"#).unwrap();
    assert!(read(&f).len() <= 1);
    for bad in ["{", "[]", "", "null"] { std::fs::write(&f, bad).unwrap(); assert!(read(&f).is_empty()); }
    std::fs::remove_file(&f).unwrap();
    assert!(read(&f).is_empty());
}
/// An anchor of a dead peer must not look alive after each restart
#[test]
fn an_anchor_counts_only_when_it_has_answered() {
    let mut s = set();
    s.add_anchor("http://21.1.1.1:7803", group_of("http://21.1.1.1:7803"), T);
    assert!(s.anchors(2).is_empty() && s.outgoing()[0].last_ok_ms.is_none());
    s.mark_ok("http://21.1.1.1:7803", T + 1);
    assert_eq!(s.anchors(2).len(), 1);
}

#[test]
fn seeds_come_from_the_rules_and_the_option_and_are_the_fallback_when_outgoing_peers_are_few() {
    let rules = json!({ "seeds": ["http://51.1.1.1:7803", "http://52.1.1.1:7803", "bad", 7] });
    let seeds = seed_list(&rules, Some("http://53.1.1.1:7803/, http://51.1.1.1:7803,,junk"));
    assert_eq!(seeds, ["http://51.1.1.1:7803", "http://52.1.1.1:7803", "http://53.1.1.1:7803"]);
    assert!(seed_list(&json!({}), None).is_empty(), "no address is built in");
    let mut s = set();
    assert_eq!(s.seed_fallback(&seeds), seeds, "no peers: every seed is tried");
    add(&mut s, "http://51.1.1.1:7803", Origin::Outgoing).unwrap();
    assert_eq!(s.seed_fallback(&seeds), ["http://52.1.1.1:7803", "http://53.1.1.1:7803"], "known seeds are not tried again");
    for i in 1..=7 { add(&mut s, &format!("http://{}.1.1.1:7803", 60 + i), Origin::Outgoing).unwrap(); }
    assert!(s.seed_fallback(&seeds).is_empty(), "with 8 outgoing peers the seeds are left alone");
    // incoming peers do not stop the fallback
    let mut t = set();
    for i in 1..=10 { add(&mut t, &format!("http://{}.1.1.1:7803", 80 + i), Origin::Incoming).unwrap(); }
    assert_eq!(t.seed_fallback(&seeds).len(), 3);
}

#[test]
fn silent_found_peers_leave() {
    let mut s = set();
    add(&mut s, "http://21.1.1.1:7803", Origin::Outgoing).unwrap();
    add(&mut s, "http://22.1.1.1:7803", Origin::Incoming).unwrap();
    s.mark_ok("http://22.1.1.1:7803", T + 500_000);
    assert!(s.silent(T + 600_000).is_empty());
    assert_eq!(s.silent(T + 600_001), ["http://21.1.1.1:7803"]);
    s.remove("http://21.1.1.1:7803");
    assert_eq!(s.all(), ["http://22.1.1.1:7803"]);
}

#[test]
fn warnings_for_a_stalled_chain_and_a_single_group() {
    let mut s = PeerSet::new(PeerSettings { groups: false, ..PeerSettings::default() }, Default::default());
    assert!(s.warnings(Some(1000), 600_000).is_empty());
    assert_eq!(s.warnings(Some(700_000), 600_000), ["no new block for 700 s"]);
    add(&mut s, "http://8.8.1.1:7803", Origin::Outgoing).unwrap();
    assert!(s.warnings(None, 600_000).is_empty(), "one outgoing peer: nothing to compare");
    add(&mut s, "http://8.8.2.2:7803", Origin::Outgoing).unwrap();
    let w = s.warnings(None, 600_000);
    assert_eq!(w.len(), 1);
    assert!(w[0].starts_with("all 2 outgoing peers are in one network group (v4:8.8)"), "{w:?}");
    add(&mut s, "http://9.9.1.1:7803", Origin::Outgoing).unwrap();
    assert!(s.warnings(None, 600_000).is_empty());
    // local test peers (one group per address) never raise the group warning
    let mut l = set();
    for p in 7801..7805 { add(&mut l, &format!("http://127.0.0.1:{p}"), Origin::Outgoing).unwrap(); }
    assert!(l.warnings(None, 600_000).is_empty());
}

#[test]
fn a_refused_peer_leaves_and_is_not_admitted_again_and_the_list_is_bounded() {
    let mut s = set();
    s.add_fixed("http://8.8.4.4:1", group_of("http://8.8.4.4:1"), T);
    s.refuse("http://8.8.4.4:1");
    assert!(s.all().is_empty() && s.fixed.is_empty());
    for o in [Origin::Outgoing, Origin::Incoming] { assert_eq!(add(&mut s, "http://8.8.4.4:1", o), Err("refused")); }
    assert_eq!(add(&mut s, "http://8.9.4.4:1", Origin::Outgoing), Ok(()));
    for i in 0..REFUSED_PEERS { s.refuse(&format!("http://9.9.9.9:{}", i + 1)); }
    assert_eq!(s.refused.len(), REFUSED_PEERS);
    assert_eq!(add(&mut s, "http://8.8.4.4:1", Origin::Outgoing), Ok(()), "the oldest entry has gone");
}

#[test]
fn a_resync_asks_the_operators_peers_first_then_chosen_ones_then_announced_ones() {
    let mut s = set();
    assert_eq!(add(&mut s, "http://8.1.0.1:1", Origin::Incoming), Ok(()));
    assert_eq!(add(&mut s, "http://8.2.0.1:1", Origin::Outgoing), Ok(()));
    s.add_fixed("http://8.3.0.1:1", group_of("http://8.3.0.1:1"), T);
    let mut all = s.all();
    all.push("http://8.4.0.1:1".into());
    assert_eq!(s.by_trust(&all), ["http://8.3.0.1:1", "http://8.2.0.1:1", "http://8.1.0.1:1"], "and never one that is not a peer");
    assert_eq!(s.by_trust(&["http://8.1.0.1:1".into()]), ["http://8.1.0.1:1"]);
}

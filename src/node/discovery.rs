//! One round of the discovery: which addresses are looked at, what they are asked, and which become peers. A name is looked up once in a round; the network
//! group comes from that address, the peer is asked there, and it keeps the address as long as it is a peer (`PeerSet::admit_at`).
use super::{is_peer_address, peer_http::{json_at, peer_address}};
use crate::names::{server, Missing};
use crate::p2p::Context;
use crate::peers::{Announced, group_at, group_before, next_round, same, Known, Origin, PeerSet};
use serde_json::Value;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::Duration;

/// How long a new address may take for its name, and for each of the two questions
const NAME: Duration = Duration::from_secs(2);
const QUESTION_MS: u64 = 2000;
/// For an answer that should be here already
const HERE: Duration = Duration::from_millis(100);
/// An announced name whose address does not come in time is looked at in so many further rounds: the node behind it may announce itself only once
const LATE: u8 = 2;
/// A saved anchor that does not answer is tried for so long from the time it has an address
const ANCHOR_MS: i64 = 600_000;

enum Seen { At(SocketAddr, bool), Without(Missing) }
/// `waiting`, `late`: announced addresses for the next round, and how often the name of one was late. `anchors`: those that are no peers yet, and since when they
/// have an address
#[derive(Default)]
pub(super) struct Discovery { pub known: Known, waiting: Vec<Announced>, late: HashMap<String, u8>, anchors: Vec<(String, Option<i64>)> }
/// What a round needs to know. `fits`: may a node with these rules be a peer? `now`: the time, in milliseconds. `pause_ms`: for a remembered peer that did not answer
pub(super) struct Around<'a> { pub ctx: &'a Context, pub set: &'a Mutex<PeerSet>, pub seeds: &'a [String], pub own: &'a str, pub fits: &'a (dyn Fn(&Value) -> bool + Sync), pub now: &'a dyn Fn() -> i64, pub pause_ms: i64 }

impl Discovery {
    pub fn new(known: Known, anchors: Vec<String>) -> Discovery { Discovery { known, anchors: anchors.into_iter().map(|u| (u, None)).collect(), ..Default::default() } }
    /// `theirs`: from the /peers of a peer; `announced`: by the nodes themselves, with their networks; `chance(n)`: a number below n. `changed` is called at once when the set has changed, with the new peer if there is one
    pub fn round(&mut self, a: &Around, theirs: Vec<String>, mut announced: Vec<Announced>, chance: impl FnMut(usize) -> usize, mut changed: impl FnMut(Option<&str>)) {
        let now_ms = (a.now)();
        let moved = self.moved(a, now_ms, &mut announced);
        if !moved.is_empty() { changed(None); }
        let place = |u: &str, origins: &[Origin], group: &str| a.set.lock().unwrap().place(u, origins, group).is_some();
        // a late name waits in the turns of all who announced it
        let mut by: HashMap<String, Vec<Announced>> = HashMap::new();
        for x in announced.iter().chain(&self.waiting) { let l = by.entry(server(&x.url)).or_default(); if !l.contains(x) { l.push(x.clone()); } }
        let (to_check, fixed) = {
            let set = a.set.lock().unwrap();
            self.anchors.retain(|(u, since)| !set.contains(u) && since.map_or(true, |t| now_ms - t < ANCHOR_MS));
            a.ctx.names.vouch(set.fixed.iter().cloned().chain(a.seeds.iter().cloned()).chain(self.known.peers.iter().map(|k| k.url.clone())).chain(self.anchors.iter().map(|x| x.0.clone())));
            // the anchors, the remembered ones and the seeds (both only while outgoing peers are too few) and addresses from a peer are outgoing; announced ones
            // are incoming. Each is checked against the peer set (slots, groups) before it is asked
            let mut found: Vec<String> = self.anchors.iter().map(|x| x.0.clone()).collect();
            found.extend(self.known.to_try(&set, now_ms, a.pause_ms));
            found.extend(set.seed_fallback(a.seeds));
            found.extend(theirs.into_iter().filter(|u| !moved.contains(u)));
            found.extend(moved);
            (next_round(found, announced, &mut self.waiting, |u| set.contains(u), chance, |u| is_peer_address(u) && !same(u, a.own)), set.fixed_named())
        };
        // the tip poll asks for these names all the time, so the answer is here if there is one
        for u in fixed { if let Ok(address) = peer_address(&a.ctx.names, &u, HERE) { a.set.lock().unwrap().set_group(&u, group_at(&u, &address)); } }
        let mut late = HashMap::new();
        // the own address may have a second name: then the handshake shows the own identity
        let itself = |u: &str| { let mut pins = a.ctx.pins.lock().unwrap(); let own = pins.pinned_id(u) == Some(a.ctx.local.id.as_str()); if own { pins.forget(u); pins.save(); } own };
        let look = |u: &str, origins: &[Origin]| {
            let address = match peer_address(&a.ctx.names, u, NAME) { Ok(x) => x, Err(why) => return Seen::Without(why) };
            Seen::At(address, place(u, origins, &group_at(u, &address))
                && json_at(a.ctx, address, &format!("{}/tip", u), QUESTION_MS).map_or(false, |t| t["tepe"].is_string())
                && json_at(a.ctx, address, &format!("{}/rules", u), QUESTION_MS).map_or(false, |k| (a.fits)(&k))
                && !itself(u))
        };
        // ten at a time: an address where nobody answers costs two seconds or more, and anybody can announce fifty of them
        for some in to_check.chunks(10) {
            // known, refused, or no place for it: nothing is looked up
            let some: Vec<(&String, &[Origin])> = some.iter().map(|(u, origins)| (u, &origins[..])).filter(|(u, origins)| place(u, origins, &group_before(u))).collect();
            let seen: Vec<Option<Seen>> = std::thread::scope(|s| {
                // no thread to be had, or one that failed: like an address that does not answer
                let l: Vec<_> = some.iter().map(|(u, origins)| std::thread::Builder::new().spawn_scoped(s, || look(u, origins)).ok()).collect();
                l.into_iter().map(|t| t.and_then(|t| t.join().ok())).collect()
            });
            for ((u, origins), seen) in some.into_iter().zip(seen).filter_map(|(x, s)| Some((x, s?))) {
                match seen {
                    Seen::At(address, good) => {
                        if let Some(x) = self.anchors.iter_mut().find(|x| x.0 == *u) { x.1.get_or_insert(now_ms); }
                        if good && a.set.lock().unwrap().admit_at(u, origins, address, (a.now)()).is_ok() { changed(Some(u)); }
                    }
                    Seen::Without(why) => {
                        self.known.not_tried(u, now_ms, a.pause_ms);
                        let times = self.late.get(&server(u)).copied().unwrap_or(0);
                        if why == Missing::Later && origins.contains(&Origin::Incoming) && times < LATE { late.insert(server(u), times + 1); self.waiting.extend(by.remove(&server(u)).unwrap_or_default()); }
                    }
                }
            }
        }
        // counted for those that still wait, also beyond the addresses of their host
        self.late.retain(|u, _| self.waiting.iter().any(|x| server(&x.url) == *u));
        self.late.extend(late);
    }
    /// Peers that fell silent and whose names have another address by now leave, and are judged at the new one in this round. One that still
    /// answers at the address it is held to stays: it was only not asked in the meantime, or its name has several addresses. Those that were outgoing are given
    /// back, the others are put to the announced ones. A name that takes longer than `NAME` is not noticed to have moved, unless its answer is still kept in the next round
    fn moved(&self, a: &Around, now_ms: i64, announced: &mut Vec<Announced>) -> Vec<String> {
        let mut out = Vec::new();
        let quiet = a.set.lock().unwrap().quiet(now_ms);
        let (ctx, set) = (a.ctx, a.set);
        let gone = |u: &str, held: SocketAddr| {
            if ctx.names.look_past(&crate::names::server(u), NAME).map_or(true, |x| x == held) { return false; }
            let here = json_at(ctx, held, &format!("{}/tip", u), QUESTION_MS).map_or(false, |t| t["tepe"].is_string());
            if here { set.lock().unwrap().mark_ok(u, now_ms); }
            !here
        };
        let gone: Vec<bool> = std::thread::scope(|s| {
            let l: Vec<_> = quiet.iter().map(|(u, _, held)| std::thread::Builder::new().spawn_scoped(s, || gone(u, *held)).ok()).collect();
            l.into_iter().map(|t| t.and_then(|t| t.join().ok()).unwrap_or(false)).collect()
        });
        for ((u, origin, _), _) in quiet.into_iter().zip(gone).filter(|x| x.1) {
            a.set.lock().unwrap().remove(&u);
            if origin == Origin::Outgoing { out.push(u); } else { announced.push(Announced { url: u, by: String::new() }); }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::Names;
    use crate::node::peer_http::peer_json_of;
    use crate::p2p::{Local, Mode, PinStore};
    use crate::peers::PeerSettings;
    use crate::services::Identity;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering}, Arc};

    const NAMED: &str = "http://peer.example:7803";
    /// a node that writes down what it is asked
    fn node() -> (SocketAddr, Arc<Mutex<Vec<String>>>) { node_until(Default::default()) }
    fn node_until(silent: Arc<AtomicBool>) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let (address, asked) = (l.local_addr().unwrap(), Arc::new(Mutex::new(Vec::new())));
        let a = asked.clone();
        std::thread::spawn(move || for mut c in l.incoming().flatten() {
            if silent.load(Ordering::SeqCst) { continue; }
            let mut lines = BufReader::new(c.try_clone().unwrap()).lines().map_while(|l| l.ok());
            let path = lines.next().and_then(|l| l.split(' ').nth(1).map(String::from)).unwrap_or_default();
            for l in lines { if l.is_empty() { break; } }
            a.lock().unwrap().push(path);
            let v = r#"{"tepe":"x"}"#;
            let _ = write!(c, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{}", v.len(), v);
        });
        (address, asked)
    }
    fn around(names: Names) -> (Context, Mutex<PeerSet>) {
        let set = PeerSet::new(PeerSettings::default(), names.clone());
        (Context { mode: Mode::Off, local: Local::new(&Identity::new_(), [1; 32], "0"), pins: Mutex::new(PinStore::new(None)), names, name: "t".into(), encrypted: AtomicU64::new(0), plain: AtomicU64::new(0), refused: AtomicU64::new(0) }, Mutex::new(set))
    }
    fn sent(l: &[&str]) -> Vec<Announced> { l.iter().map(|u| Announced { url: u.to_string(), by: "v4:9.9".into() }).collect() }
    fn go(d: &mut Discovery, (ctx, set): &(Context, Mutex<PeerSet>), theirs: &[&str], announced: &[&str], now_ms: i64) -> Vec<String> {
        let v = |l: &[&str]| l.iter().map(|u| u.to_string()).collect();
        let mut new = Vec::new();
        d.round(&Around { ctx, set, seeds: &[], own: "http://own.example:1", fits: &|_| true, now: &|| now_ms, pause_ms: 300_000 }, v(theirs), sent(announced), |_| 0, |u| new.extend(u.map(String::from)));
        new
    }
    fn set(a: &(Context, Mutex<PeerSet>)) -> std::sync::MutexGuard<'_, PeerSet> { a.1.lock().unwrap() }

    /// The name stands for one node when it is looked up first, and for another one from then on
    #[test]
    fn a_peer_is_asked_where_it_was_judged_and_stays_there() {
        let ((first, asked1), (second, asked2), n) = (node(), node(), Arc::new(AtomicUsize::new(0)));
        let count = n.clone();
        let a = around(Names::new(move |_| Some(if count.fetch_add(1, Ordering::SeqCst) == 0 { first } else { second }), Duration::ZERO));
        assert_eq!(go(&mut Discovery::default(), &a, &[NAMED], &[], 0), [NAMED]);
        assert_eq!((asked1.lock().unwrap().join(" "), n.load(Ordering::SeqCst)), ("/tip /rules".into(), 1));
        assert_eq!(set(&a).outgoing()[0].group, format!("local:127.0.0.1:{}", first.port()));
        // every later question as well, however the name is written
        for url in [format!("{NAMED}/time"), "http://PEER.example:7803/time".into()] { assert!(peer_json_of(&a.0, &url).is_some()); }
        assert_eq!((asked1.lock().unwrap().len(), asked2.lock().unwrap().len(), n.load(Ordering::SeqCst)), (4, 0, 1));
        // it leaves and is found again: looked up and judged anew
        set(&a).remove(NAMED);
        assert_eq!(go(&mut Discovery::default(), &a, &[], &[NAMED], 0), [NAMED]);
        assert_eq!((asked1.lock().unwrap().len(), asked2.lock().unwrap().join(" ")), (4, "/tip /rules".into()));
        assert_eq!(set(&a).incoming()[0].group, format!("local:127.0.0.1:{}", second.port()));
    }
    /// Its name takes longer than a round waits. It announced itself once, and is asked in the next round
    #[test]
    fn a_late_name_is_looked_at_again_but_not_for_ever() {
        let (address, asked) = node();
        let go_on = Arc::new(AtomicBool::new(false));
        let g = go_on.clone();
        let a = around(Names::new(move |n| { while n.starts_with("mute") || !g.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(5)); } Some(address) }, Duration::from_secs(60)));
        let mut d = Discovery::default();
        let other = Announced { url: "http://MUTE.example:01".into(), by: "v4:7.7".into() };
        d.waiting.push(other.clone());
        assert!(go(&mut d, &a, &[], &[NAMED, "http://mute.example:1"], 0).is_empty() && asked.lock().unwrap().is_empty());
        go_on.store(true, Ordering::SeqCst);
        assert_eq!(go(&mut d, &a, &[], &[], 30_000), [NAMED]);
        // announced by two, each in his own letters: it waits in the turns of both
        assert_eq!(d.waiting.len(), 2);
        assert!(sent(&["http://mute.example:1"]).iter().chain([&other]).all(|x| d.waiting.contains(x)));
        go(&mut d, &a, &[], &[], 60_000);
        assert!(d.waiting.is_empty() && d.late.is_empty());
        // another peer names it in other letters, and that is what is asked
        go(&mut d, &a, &["http://MUTE.example:1"], &["http://mute.example:1"], 90_000);
        assert_eq!(d.waiting, sent(&["http://mute.example:1"]));
        // of one host only two are looked at in a round: the third one goes on waiting, and its count stays
        d.waiting = sent(&["http://Mute.example:1", "http://Mute.example:2", "http://Mute.example:3"]);
        d.late = (1..4).map(|i| (format!("mute.example:{i}"), 1)).collect();
        go(&mut d, &a, &[], &[], 120_000);
        let mut counts: Vec<u8> = d.late.values().copied().collect();
        counts.sort();
        assert_eq!((counts, d.waiting.len()), (vec![1, 2, 2], 3));
    }
    /// At the start there is no name service yet
    #[test]
    fn anchors_and_remembered_peers_are_tried_until_their_names_have_an_address() {
        let ((anchor, _), (other, asked), up) = (node(), node(), Arc::new(AtomicBool::new(false)));
        let u = up.clone();
        let a = around(Names::new(move |n| u.load(Ordering::SeqCst).then(|| if n.starts_with("peer.") { anchor } else { other }), Duration::ZERO));
        let mut known = Known::default();
        known.learn(&[("http://known.example:1".into(), "v4:9.9".into(), 1)], 1);
        let mut d = Discovery::new(known, vec![NAMED.into()]);
        for i in 0..50 { assert!(go(&mut d, &a, &[], &[], 1_000_000 + i * 30_000).is_empty()); }
        up.store(true, Ordering::SeqCst);
        assert_eq!(go(&mut d, &a, &[], &[], 2_490_000), [NAMED, "http://known.example:1"]);
        assert!(go(&mut d, &a, &[], &[], 2_520_000).is_empty() && d.anchors.is_empty() && asked.lock().unwrap().len() == 2);
        // an anchor that has an address and does not answer is left alone after a while
        let closed = { let l = TcpListener::bind("127.0.0.1:0").unwrap(); l.local_addr().unwrap() };
        let (a, mut d) = (around(Names::new(move |_| Some(closed), Duration::ZERO)), Discovery::new(Known::default(), vec![NAMED.into()]));
        for now in [0, ANCHOR_MS - 1] { go(&mut d, &a, &[], &[], now); assert_eq!(d.anchors.len(), 1); }
        go(&mut d, &a, &[], &[], ANCHOR_MS);
        assert!(d.anchors.is_empty());
    }
    /// Somebody announces the name of the operator's own peer in capitals. It is no second peer, and the first one is not held to an address
    #[test]
    fn a_fixed_peer_announced_in_other_letters_is_not_held_to_an_address() {
        let ((first, asked1), (second, asked2), moved) = (node(), node(), Arc::new(AtomicBool::new(false)));
        let m = moved.clone();
        let a = around(Names::new(move |_| Some(if m.load(Ordering::SeqCst) { second } else { first }), Duration::ZERO));
        set(&a).add_fixed(NAMED, crate::peers::group_of(NAMED), 0);
        for name in ["http://PEER.example:7803", "http://peer.example:07803"] { assert!(go(&mut Discovery::default(), &a, &[name], &[name], 0).is_empty(), "{name}"); }
        assert_eq!((set(&a).all(), a.0.names.pinned(NAMED)), (vec![NAMED.to_string()], None));
        moved.store(true, Ordering::SeqCst);
        assert!(peer_json_of(&a.0, &format!("{NAMED}/time")).is_some());
        assert_eq!((asked1.lock().unwrap().len(), asked2.lock().unwrap().len()), (0, 1));
        // if it were in the set all the same, it would leave without a pin behind it
        set(&a).remove("http://PEER.example:7803");
        assert!(set(&a).all().is_empty() && set(&a).fixed.is_empty());
    }
    /// The name of a peer has another address. After two minutes without an answer it is judged there, unless it answers at the old one
    #[test]
    fn a_silent_peer_whose_name_has_moved_is_judged_at_its_new_address() {
        let (second, asked2) = node();
        for announced in [false, true] {
            let (moved, silent) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            let first = node_until(silent.clone()).0;
            let m = moved.clone();
            let a = around(Names::new(move |_| { std::thread::sleep(Duration::from_millis(300)); Some(if m.load(Ordering::SeqCst) { second } else { first }) }, Duration::ZERO));
            let mut d = Discovery::default();
            assert_eq!(if announced { go(&mut d, &a, &[], &[NAMED], 0) } else { go(&mut d, &a, &[NAMED], &[], 0) }, [NAMED]);
            silent.store(true, Ordering::SeqCst);
            assert!(go(&mut d, &a, &[], &[], 120_000).is_empty() && set(&a).all() == [NAMED], "silent, and its name has not moved");
            silent.store(false, Ordering::SeqCst);
            moved.store(true, Ordering::SeqCst);
            let before = asked2.lock().unwrap().len();
            assert!(go(&mut d, &a, &[], &[], 120_000).is_empty(), "it was only not asked");
            assert_eq!(a.0.names.pinned(NAMED), Some(first));
            silent.store(true, Ordering::SeqCst);
            assert!(go(&mut d, &a, &[], &[], 239_999).is_empty(), "silent for less than two minutes");
            // in this very round, though the name service takes a while
            assert_eq!(go(&mut d, &a, &[], &[], 240_000), [NAMED]);
            assert_eq!((a.0.names.pinned(NAMED), asked2.lock().unwrap().len() - before), (Some(second), 2));
            assert_eq!(set(&a).entries.iter().map(|e| (e.origin, e.added_ms)).collect::<Vec<_>>(), [(if announced { Origin::Incoming } else { Origin::Outgoing }, 240_000)]);
        }
    }
    /// Its own address in other letters, or a second name for it: then the handshake shows its own identity
    #[test]
    fn a_node_is_no_peer_of_itself() {
        let (address, asked) = node();
        let a = around(Names::new(move |_| Some(address), Duration::ZERO));
        for own in ["http://OWN.example:1", "http://own.example:01"] { assert!(go(&mut Discovery::default(), &a, &[own], &[own], 0).is_empty()); }
        assert!(asked.lock().unwrap().is_empty());
        for own in [true, false] {
            let (id, stranger) = (Identity::new_(), Identity::new_());
            let other = Local::new(if own { &id } else { &stranger }, [2; 32], "0");
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = l.local_addr().unwrap();
            std::thread::spawn(move || for mut c in l.incoming().flatten() {
                let (mut head, mut one) = (Vec::new(), [0u8; 1]);
                while !head.ends_with(b"\r\n\r\n") { if std::io::Read::read(&mut c, &mut one).unwrap_or(0) == 0 { break; } head.push(one[0]); }
                let _ = c.write_all(crate::p2p::UPGRADE_RESPONSE.as_bytes());
                let Ok((mut ch, _)) = crate::p2p::respond(&mut c, &other) else { continue };
                if ch.recv_message(&mut c, 1 << 16, std::time::Instant::now() + Duration::from_secs(5)).is_ok() { let _ = ch.send_message(&mut c, b"HTTP/1.1 200 OK\r\ncontent-length: 12\r\n\r\n{\"tepe\":\"x\"}"); }
            });
            let mut a = around(Names::new(move |_| Some(address), Duration::ZERO));
            (a.0.mode, a.0.local) = (Mode::Require, Local::new(&id, [1; 32], "0"));
            assert_eq!(go(&mut Discovery::default(), &a, &[NAMED], &[], 0).len(), if own { 0 } else { 1 });
            assert_eq!(a.0.pins.lock().unwrap().pinned_id(NAMED).is_none(), own);
        }
    }
    /// A round can take long: a peer counts as heard from the moment it was taken in
    #[test]
    fn a_peer_taken_in_late_in_a_round_is_no_older_than_that() {
        let ((address, _), clock) = (node(), std::sync::atomic::AtomicI64::new(0));
        let a = around(Names::new(move |_| Some(address), Duration::ZERO));
        Discovery::default().round(&Around { ctx: &a.0, set: &a.1, seeds: &[], own: "", fits: &|_| { true }, now: &|| clock.fetch_add(700_000, Ordering::SeqCst), pause_ms: 1 }, vec![NAMED.into()], vec![], |_| 0, |_| {});
        assert!(set(&a).entries[0].added_ms > 0);
    }
    /// What a stranger or another peer names is counted; what this node knows from elsewhere is not
    #[test]
    fn only_the_names_this_node_knows_from_elsewhere_are_not_counted() {
        let (a, url) = (around(Names::new(|_| None, Duration::ZERO)), |n: &str| format!("http://{n}.example:1"));
        set(&a).add_fixed(&url("fixed"), "name:".into(), 0);
        let mut known = Known::default();
        known.learn(&[(url("known"), "v4:9.9".into(), 1)], 1);
        let mut d = Discovery::new(known, vec![url("anchor")]);
        d.round(&Around { ctx: &a.0, set: &a.1, seeds: &[url("seed")], own: "", fits: &|_| true, now: &|| 0, pause_ms: 1 }, vec![url("theirs")], sent(&[&url("announced")]), |_| 0, |_| {});
        for (n, vouched) in [("fixed", true), ("known", true), ("anchor", true), ("seed", true), ("theirs", false), ("announced", false)] { assert_eq!(a.0.names.vouches(&url(n)), vouched, "{n}"); }
    }
    /// The operator's own peer had no address at the start; when it has one, nobody of its network is taken in beside it
    #[test]
    fn a_fixed_peer_gets_its_group_when_its_name_has_an_address() {
        let second = Arc::new(AtomicBool::new(false));
        let s = second.clone();
        let a = around(Names::new(move |_| Some(([8, if s.load(Ordering::SeqCst) { 9 } else { 8 }, 1, 1], 7803).into()), Duration::from_millis(1500)));
        set(&a).add_fixed(NAMED, crate::peers::group_of(NAMED), 0);
        assert_eq!(set(&a).check("http://8.8.2.2:1", Origin::Outgoing, "v4:8.8"), Ok(()));
        let until = |group: &str| { let t = std::time::Instant::now(); while set(&a).outgoing()[0].group != group { assert!(t.elapsed() < Duration::from_secs(30), "{group}"); go(&mut Discovery::default(), &a, &[], &[], 0); } };
        until("v4:8.8");
        assert_eq!(set(&a).check("http://8.8.2.2:1", Origin::Outgoing, "v4:8.8"), Err("same-group"));
        // and it follows the name
        second.store(true, Ordering::SeqCst);
        until("v4:8.9");
        assert_eq!(set(&a).check("http://8.8.2.2:1", Origin::Outgoing, "v4:8.8"), Ok(()));
    }
}

//! A peer answers a pushed block with "unknown-parent": it has missed one before it. It then asks this node for the gap (`sync_chain`), which works only if
//! it can reach this node. A miner at home behind a router cannot be reached. So this node hands over the missing blocks itself; otherwise the peer would
//! take no block from it any more, and it would go on alone. The same if the answer is lost, or if no further block comes: so this node also compares the
//! peers' tips with its own chain (`Behind`). PROTOCOL.md, "Handing over missing blocks".
use super::*;

/// How long the peer gets to fetch the blocks itself
const ITS_OWN_TIME: Duration = Duration::from_secs(5);
/// So many blocks to one peer, then a pause: a peer can answer whatever it likes, and a long gap must not fill the line of a home connection
const BATCH: usize = 300;
const PAUSE: Duration = Duration::from_secs(60);

/// The way to a peer, and to the own chain. A trait, so that the tests need no network.
pub(super) trait Way {
    /// Is it among the peers now? Blocks go only to those that get every new block too (`broadcast`): asked before each one.
    fn still_peer(&self) -> bool;
    fn peer_tip(&self) -> Option<String>;
    /// `after` for the own chain
    fn next(&self, from: &str) -> Option<(i64, Vec<String>)>;
    fn own(&self, hash: &str) -> Option<Value>;
    /// the peer's answer to the block; None: no answer
    fn push(&self, block: &Value) -> Option<Option<String>>;
    fn pause(&self, time: Duration);
}
/// Where the own chain leaves the one of `from`: the height of the last common block, and the own blocks after it, the oldest first, at most `BATCH`.
/// None: `from` is not known here (then this node has to fetch, not give), or the peer would have to go back more than `depth` blocks, which it does not do.
pub(super) fn after(z: &Chain, from: &str, depth: i64) -> Option<(i64, Vec<String>)> {
    use crate::finality::BlockTree;
    if from != z.root && !z.blocks.contains_key(from) { return None; }
    let (theirs, top) = (z.height_at(from), z.height_at(&z.tip));
    let mut fork = theirs.min(top);
    while fork > 0 && z.ancestor_at(from, fork) != z.ancestor_at(&z.tip, fork) { fork -= 1; if theirs - fork > depth { return None; } }
    let end = top.min(fork + BATCH as i64);
    let mut l = Vec::new();
    if end > fork { let mut x = z.ancestor_at(&z.tip, end)?; while l.len() < (end - fork) as usize { let prev = z.blocks.get(&x)?.prev.text(); l.push(x); x = prev; } }
    l.reverse();
    Some((fork, l))
}
/// Gives the peer everything it lacks, however much that is. Ends when it has caught up, refuses a block, does not answer or is no peer any more.
pub(super) fn hand_over(w: &dyn Way) -> usize {
    let (mut given, mut last) = (0, None::<String>);
    loop {
        if !w.still_peer() { return given; }
        // from the peer's newest block on, or from the last one it took: on another branch its newest block changes only when ours has more work
        let Some(tip) = w.peer_tip() else { return given };
        let Some((_, l)) = [Some(tip), last.clone()].into_iter().flatten().filter_map(|h| w.next(&h)).max_by_key(|x| x.0) else { return given };
        if l.is_empty() { return given; }
        let full = l.len() == BATCH;
        for h in l {
            let Some(b) = w.own(&h) else { return given };
            let (mut waits, mut silent) = (0, 0);
            loop {
                if !w.still_peer() { return given; }
                match w.push(&b) {
                    Some(None) => { given += 1; break }
                    Some(Some(n)) if n == "exists" => break,
                    // it checks only so many proofs of work at a time for somebody it does not know yet
                    Some(Some(n)) if n == "busy" && waits < 30 => { waits += 1; w.pause(Duration::from_secs(1)); }
                    // a connection that broke, or an answer that was lost: on a bad line every 40th push may end so. If the block did arrive, the answer is "exists"
                    None if silent < RETRIES => { silent += 1; w.pause(Duration::from_secs(1)); }
                    _ => return given,
                }
            }
            last = Some(h);
        }
        if full { w.pause(PAUSE); }
    }
}

struct Peer { main_: mpsc::Sender<Event>, peers: Peers, peer: String, self_addr: String }
impl Way for Peer {
    fn still_peer(&self) -> bool { self.peers.lock().unwrap().contains(&self.peer) }
    fn peer_tip(&self) -> Option<String> { peer_json(&format!("{}/tip", self.peer), 5000)?["tepe"].as_str().filter(|h| lower_hex(h, 64)).map(String::from) }
    fn next(&self, from: &str) -> Option<(i64, Vec<String>)> {
        let (g, a) = mpsc::channel();
        let from = from.to_string();
        self.main_.send(Event::Read(Box::new(move |z| { let _ = g.send(after(z, &from, z.config.state_depth.unwrap_or(300))); }))).ok()?;
        a.recv().ok()?
    }
    fn own(&self, hash: &str) -> Option<Value> { make_request(&self.main_, "GET", &format!("/block/{}", hash), Vec::new()).filter(|r| r.code_ == 200).and_then(|r| serde_json::from_slice(&r.body).ok()) }
    fn push(&self, block: &Value) -> Option<Option<String>> {
        let (code_, body) = peer_http("POST", &format!("{}/block", self.peer), Some(&json!({ "blok": block, "kimden": self.self_addr }).to_string()), 10_000)?;
        if code_ != 200 { return None; }
        let v: Value = serde_json::from_slice(&body).ok()?;
        Some(v.get("sonuc")?.as_str().map(String::from))
    }
    fn pause(&self, time: Duration) { std::thread::sleep(time); }
}
/// Peers whose newest block stays the same for this long although this node has more are behind
const STANDS_STILL: Duration = Duration::from_secs(30);
/// If a peer stands that long and lacks at least that many blocks, handing over has not helped, and the operator has to know
const SAY_SO: (Duration, i64) = (Duration::from_secs(180), 3);
/// What the round that asks the peers for their tips has seen: the tip of each peer, and since when it stands there
#[derive(Default)]
pub(super) struct Behind(HashMap<String, (String, Instant)>);
/// Peers that do not take this node's blocks: since when, their height, the own height
static STUCK: Mutex<BTreeMap<String, (Instant, i64, i64)>> = Mutex::new(BTreeMap::new());
/// For the log and /status. `peers`: all of them now; whoever is not among them any more is forgotten.
pub(super) fn warnings(peers: &[String]) -> Vec<String> { let mut l = STUCK.lock().unwrap(); l.retain(|p, _| peers.contains(p)); lines(&l, peers.len(), Instant::now()) }
fn lines(stuck: &BTreeMap<String, (Instant, i64, i64)>, peers: usize, now: Instant) -> Vec<String> {
    let secs = |t: &Instant| now.duration_since(*t).as_secs();
    let mut l = Vec::new();
    if let (true, Some(t)) = (stuck.len() == peers, stuck.values().map(|x| &x.0).max()) { l.push(format!("NO PEER TAKES MY BLOCKS for {} s: this node goes on alone, and what it mines counts nowhere else", secs(t))); }
    l.extend(stuck.iter().map(|(p, (t, theirs, ours))| format!("my blocks do not arrive at {} for {} s: it stands at height {}, this node is at {}", p, secs(t), theirs, ours)));
    l
}
impl Behind {
    /// `known`: the tip is a block that this node has, and not its newest. Whether the peer really lacks something is then checked by `hand_over`.
    /// `heights`: of the peer, as it says, and the own one
    pub(super) fn seen(&mut self, peer: &str, tip: &str, known: bool, heights: (i64, i64), now: Instant) -> bool {
        let still = self.stands(peer, tip, known, now);
        let mut stuck = STUCK.lock().unwrap();
        match still { Some(t) if now.duration_since(t) >= SAY_SO.0 && heights.1 - heights.0 >= SAY_SO.1 => { stuck.insert(peer.into(), (t, heights.0, heights.1)); } _ => { stuck.remove(peer); } }
        still.map_or(false, |t| now.duration_since(t) >= STANDS_STILL)
    }
    fn stands(&mut self, peer: &str, tip: &str, known: bool, now: Instant) -> Option<Instant> {
        if !known { self.0.remove(peer); return None; }
        if self.0.len() > 1000 { self.0.clear(); }
        let x = self.0.entry(peer.into()).or_insert_with(|| (tip.into(), now));
        if x.0 != tip { *x = (tip.into(), now); }
        Some(x.1)
    }
}
/// The other side of it: pushed blocks that follow on no block here. If they keep coming and the gap is not filled, somebody goes on without this node, or this
/// node without them. Nobody checks such a block before its parent is there, so anybody can cause the line; it says so.
#[derive(Default)]
pub(super) struct Orphans(Option<(Instant, Instant, i64)>);
impl Orphans {
    const LASTS: Duration = Duration::from_secs(600);
    pub(super) fn seen(&mut self, height: i64, now: Instant) {
        let since = self.0.filter(|x| now.duration_since(x.1) < Self::LASTS).map_or(now, |x| x.0);
        self.0 = Some((since, now, height));
    }
    /// `own`: the height of this node
    pub(super) fn warning(&mut self, own: i64, now: Instant) -> Option<String> {
        let (since, last, height) = self.0?;
        if own >= height || now.duration_since(last) >= Self::LASTS { self.0 = None; return None; }
        (now.duration_since(since) >= SAY_SO.0 && height - own >= SAY_SO.1).then(|| format!("blocks arrive that follow on none here for {} s: the last one says height {} (not checked), this node is at {}. A miner may be going on alone", now.duration_since(since).as_secs(), height, own))
    }
}
/// When each peer was last served; far in the future while it is being served
static SERVED: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());
/// For a peer that answered a block with "unknown-parent", or that is `Behind`. In a thread of its own: it takes as long as it takes.
pub(super) fn start(main_: mpsc::Sender<Event>, peers: Peers, peer: String, self_addr: String, name: &str) {
    {
        let mut l = SERVED.lock().unwrap();
        let now_ = Instant::now();
        l.retain(|_, t| *t > now_);
        if l.contains_key(&peer) { return; }
        l.insert(peer.clone(), now_ + Duration::from_secs(10 * 365 * 86_400));
    }
    std::thread::sleep(ITS_OWN_TIME);
    let n = hand_over(&Peer { main_, peers, peer: peer.clone(), self_addr });
    if n > 0 { println!("{} {} handed over {} missing blocks to {}", clock_text(), name, n, peer); }
    SERVED.lock().unwrap().insert(peer, Instant::now() + PAUSE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    #[test]
    fn a_peer_is_behind_when_its_tip_stands_still() {
        let (mut b, t) = (Behind::default(), Instant::now());
        let at = |s: u64| t + Duration::from_secs(s);
        let mut seen = |p: &str, tip: &str, known: bool, now: Instant| b.seen(p, tip, known, (5, 6), now);
        assert!(!seen("p", "a", true, at(0)) && !seen("p", "a", true, at(29)) && seen("p", "a", true, at(30)));
        assert!(!seen("p", "b", true, at(31)), "it goes on: from the beginning");
        assert!(!seen("p", "b", false, at(62)), "its tip is ours, or one we do not have");
        assert!(!seen("p", "b", true, at(63)) && !seen("q", "b", true, at(93)) && seen("p", "b", true, at(93)), "each peer for itself");
    }
    /// The seed of a test network on 19.12.2026: at 1639, with a block of the miner about once a minute
    #[test]
    fn a_seed_that_is_left_behind_says_so() {
        let (mut o, t) = (Orphans::default(), Instant::now());
        let at = |s: u64| t + Duration::from_secs(s);
        assert_eq!(o.warning(1639, at(0)), None);
        for i in 0..3 { assert_eq!(o.warning(1639, at(60 * i)), None); o.seen(1641 + i as i64, at(60 * i)); }
        o.seen(1644, at(180));
        assert!(o.warning(1639, at(185)).unwrap().starts_with("blocks arrive that follow on none here for 185 s: the last one says height 1644 (not checked), this node is at 1639"));
        assert!(o.warning(1642, at(186)).is_none(), "almost there");
        assert!(o.warning(1639, at(187)).is_some());
        assert!(o.warning(1644, at(188)).is_none() && o.warning(1639, at(189)).is_none(), "the gap was filled");
        o.seen(1700, at(200));
        assert!(o.warning(1650, at(379)).is_none() && o.warning(1650, at(380)).is_some() && o.warning(1650, at(800)).is_none(), "nothing for ten minutes: over");
        o.seen(1700, at(900));
        assert!(o.warning(1650, at(1000)).is_none(), "a new beginning");
    }
    /// What the operator gets to read, and when: not for a peer that is syncing, nor for one that has just missed a block
    #[test]
    fn the_operator_hears_that_blocks_do_not_arrive() {
        let (mut b, t) = (Behind::default(), Instant::now());
        let at = |s: u64| t + Duration::from_secs(s);
        let names: Vec<String> = ["test-a", "test-b"].map(String::from).to_vec();
        for (s, tip, has) in [(0, "x", 531), (179, "x", 531)] { b.seen("test-a", tip, true, (has, 560), at(s)); }
        assert!(warnings(&names).is_empty(), "not yet");
        b.seen("test-a", "x", true, (531, 554), at(180));
        let l = lines(&STUCK.lock().unwrap(), 2, at(200));
        assert_eq!(l, ["my blocks do not arrive at test-a for 200 s: it stands at height 531, this node is at 554"]);
        let l = lines(&STUCK.lock().unwrap(), 1, at(200));
        assert!(l.len() == 2 && l[0].starts_with("NO PEER TAKES MY BLOCKS for 200 s"), "{:?}", l);
        // one or two blocks: the next one is on its way
        b.seen("test-a", "x", true, (552, 554), at(201));
        assert!(warnings(&names).is_empty());
        b.seen("test-a", "x", true, (531, 554), at(202));
        assert_eq!(warnings(&names).len(), 1);
        b.seen("test-a", "y", true, (540, 554), at(203));
        assert!(warnings(&names).is_empty(), "it goes on");
        b.seen("test-a", "y", true, (540, 554), at(400));
        assert!(warnings(&names[1..].to_vec()).is_empty() && warnings(&names).is_empty(), "a peer that is gone is forgotten");
    }
    /// own blocks 1..=tip, and a peer that has those in `has`; `branch`: its newest block is one of its own, on top of that number
    struct Two { tip: Cell<usize>, has: RefCell<Vec<usize>>, branch: bool, grows: Cell<usize>, busy: Cell<usize>, refuses: Option<&'static str>, silent: bool, breaks: usize, pushes: Cell<usize>, leaves_after: usize, pauses: Cell<usize>, liar: bool }
    fn h(n: usize) -> String { format!("{:064x}", n) }
    fn n(h: &str) -> usize { usize::from_str_radix(h, 16).unwrap() }
    impl Two { fn top(&self) -> usize { self.has.borrow().last().copied().unwrap_or(0) } }
    impl Way for Two {
        fn still_peer(&self) -> bool { self.has.borrow().len() < self.leaves_after }
        fn peer_tip(&self) -> Option<String> { if self.silent { None } else if self.liar || (self.branch && self.top() < self.tip.get()) { Some(h(5)) } else { Some(h(self.top())) } }
        fn next(&self, from: &str) -> Option<(i64, Vec<String>)> { let f = n(from); Some((f as i64, (f + 1..=self.tip.get().min(f + BATCH)).map(h).collect())) }
        fn own(&self, x: &str) -> Option<Value> { Some(json!({ "hash": x })) }
        fn push(&self, b: &Value) -> Option<Option<String>> {
            self.pushes.set(self.pushes.get() + 1);
            // a broken connection: the block arrived every second time
            if self.breaks > 0 && self.pushes.get() % self.breaks == 0 { let x = n(b["hash"].as_str().unwrap()); if self.pushes.get() / self.breaks % 2 == 0 && x == self.top() + 1 { self.has.borrow_mut().push(x); } return None; }
            if self.breaks > 0 && n(b["hash"].as_str().unwrap()) <= self.top() { return Some(Some("exists".into())); }
            if self.busy.get() > 0 { self.busy.set(self.busy.get() - 1); return Some(Some("busy".into())); }
            if let Some(n) = self.refuses { return Some(Some(n.into())); }
            let x = n(b["hash"].as_str().unwrap());
            assert_eq!(x, self.top() + 1, "in order, each once");
            self.has.borrow_mut().push(x);
            if self.grows.get() > 0 { self.grows.set(self.grows.get() - 1); self.tip.set(self.tip.get() + 1); }
            Some(None)
        }
        fn pause(&self, t: Duration) { if t == PAUSE { self.pauses.set(self.pauses.get() + 1); } }
    }
    fn two(tip: usize, has: usize) -> Two { Two { tip: Cell::new(tip), has: RefCell::new((1..=has).collect()), branch: false, grows: Cell::new(0), busy: Cell::new(0), refuses: None, silent: false, breaks: 0, pushes: Cell::new(0), leaves_after: usize::MAX, pauses: Cell::new(0), liar: false } }

    /// 472 is the gap of a test network on 21.12.2026, after two days in which nobody looked
    #[test]
    fn a_gap_of_any_length_is_filled_in_order_and_with_pauses() {
        for (tip, has, pauses) in [(10, 9, 0), (10, 0, 0), (10, 10, 0), (300, 1, 0), (301, 1, 1), (2111, 1639, 1), (5000, 0, 16)] {
            let t = two(tip, has);
            assert_eq!((hand_over(&t), t.top(), t.pauses.get()), (tip - has, tip, pauses), "{} {}", tip, has);
        }
    }
    /// Found by the first run of the nightly suite: every broken connection ended the round, and the next one began a minute later
    #[test]
    fn a_line_that_breaks_now_and_then_does_not_stop_it() {
        for breaks in [2, 3, 40] { let t = Two { breaks, ..two(200, 5) }; hand_over(&t); assert_eq!((t.top(), t.pauses.get()), (200, 0), "every {}th", breaks); }
        let t = Two { breaks: 1, ..two(10, 5) };
        assert_eq!((hand_over(&t), t.pushes.get()), (0, 5), "nobody there any more: five times, then it is over");
    }
    #[test]
    fn blocks_that_are_found_meanwhile_follow() {
        let t = Two { grows: Cell::new(3), ..two(10, 5) };
        assert_eq!((hand_over(&t), t.tip.get(), t.top()), (8, 13, 13));
    }
    /// Its newest block stays the old one until our branch has more work: go on after the last block it took, do not begin again
    #[test]
    fn a_peer_on_another_branch() {
        let t = Two { branch: true, ..two(1000, 5) };
        assert_eq!((hand_over(&t), t.top()), (995, 1000));
    }
    /// A peer that this node drops, or that a partition takes away, gets no further block, in the middle of a batch too
    #[test]
    fn nothing_goes_to_somebody_who_is_no_peer_any_more() {
        for leaves_after in [5, 6, 17, 305] { let t = Two { leaves_after, ..two(1000, 5) }; assert_eq!((hand_over(&t), t.top()), (leaves_after - 5, leaves_after)); }
        let t = Two { leaves_after: 7, busy: Cell::new(3), ..two(1000, 5) };
        assert_eq!(hand_over(&t), 2);
    }
    /// What a peer answers cannot keep this node busy for ever
    #[test]
    fn a_peer_that_is_busy_silent_or_lies() {
        assert_eq!(hand_over(&Two { busy: Cell::new(20), ..two(10, 5) }), 5);
        let t = Two { busy: Cell::new(1000), ..two(10, 5) };
        assert_eq!((hand_over(&t), 1000 - t.busy.get()), (0, 31));
        assert_eq!(hand_over(&Two { silent: true, ..two(10, 5) }), 0);
        assert_eq!(hand_over(&Two { refuses: Some("bad-pow"), ..two(10, 5) }), 0);
        assert_eq!(hand_over(&Two { liar: true, ..two(700, 5) }), 695, "takes everything and says each time that it has nothing: once is enough");
    }
    /// `after` on a real chain with a branch
    #[test]
    fn where_the_chains_part() {
        let mut z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1 }), 1));
        let mut t = 1_800_000_000_000i64;
        let mut mine = |z: &mut Chain, who: &str| { t += 60_000; let (mut b, work) = z.candidate(who, 200, t); find_work(&mut b, work, 1, 0, u64::MAX).unwrap(); b };
        let who = crate::wallet::account_from_seed([1; 32]).address;
        let (mut own, mut blocks) = (vec![z.root.clone()], Vec::new());
        for _ in 0..6 { let b = mine(&mut z, &who); z.add_block(&b, i64::MAX).unwrap(); own.push(z.tip.clone()); blocks.push(b); }
        // a block beside number 5
        let mut side = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1 }), 1));
        for b in &blocks[..4] { side.add_block(b, i64::MAX).unwrap(); }
        let b = mine(&mut side, &crate::wallet::account_from_seed([2; 32]).address);
        z.add_block(&b, i64::MAX).unwrap();
        side.add_block(&b, i64::MAX).unwrap();
        let other = side.tip.clone();
        assert!(z.tip == own[6] && other != own[5]);
        assert_eq!(after(&z, &z.root, 300), Some((0, own[1..].to_vec())));
        assert_eq!(after(&z, &own[2], 300), Some((2, own[3..].to_vec())));
        assert_eq!(after(&z, &own[6], 300), Some((6, vec![])));
        assert_eq!(after(&z, &other, 1), Some((4, own[5..].to_vec())), "the peer goes back one block");
        assert_eq!(after(&z, &other, 0), None, "further than it goes back");
        assert_eq!(after(&z, &h(7), 300), None, "a block that is not known here");
    }
}

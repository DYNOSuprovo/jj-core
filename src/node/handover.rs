//! A peer answers a pushed block with "unknown-parent": it has missed one before it. It then asks this node for the gap (`sync_chain`), which works only if
//! it can reach this node. A miner at home behind a router cannot be reached. So this node hands over the missing blocks itself; otherwise the peer would
//! take no block from it any more, and it would go on alone. The same if the answer is lost, or if no further block comes: so this node also compares the
//! peers' tips with its own chain (`Behind`). PROTOCOL.md, "Handing over missing blocks".
use super::*;

/// How long the peer gets to fetch the blocks itself
const ITS_OWN_TIME: Duration = Duration::from_secs(5);
/// Not more often than this to the same peer: a peer can answer whatever it likes
const PAUSE: Duration = Duration::from_secs(60);
/// More blocks may be found while the old ones are on their way
const ROUNDS: usize = 5;

/// The way to a peer, and to the own chain. A trait, so that the tests need no network.
pub(super) trait Way {
    /// hash of the newest own block
    fn own_tip(&self) -> Option<String>;
    fn own(&self, hash: &str) -> Option<Value>;
    /// does the peer have this block? None: no answer
    fn knows(&self, hash: &str) -> Option<bool>;
    /// the peer's answer to the block; None: no answer
    fn push(&self, block: &Value) -> Option<Option<String>>;
    fn pause(&self, time: Duration);
}
/// How many blocks were taken. At most `depth` blocks back: further down no node follows another block by block (`stateDepth`).
pub(super) fn hand_over(w: &dyn Way, depth: usize) -> usize {
    let mut given = 0;
    for _ in 0..ROUNDS {
        // the own blocks from the newest back
        let Some(mut at) = w.own_tip() else { return given };
        if w.knows(&at) != Some(false) { return given; }
        let mut missing = Vec::new();
        let mut back = Vec::new();
        while back.len() < depth { let Some(b) = w.own(&at) else { break }; at = b["onceki"].as_str().unwrap_or("").to_string(); back.push(b); if !lower_hex(&at, 64) { break; } }
        // whoever has a block has all before it: the newest one that the peer has is found by halving. `lo`: it does not have; `hi`: it has, or the end
        let (mut lo, mut hi) = (0, back.len());
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            match w.knows(back[mid]["hash"].as_str().unwrap_or("")) { Some(true) => hi = mid, Some(false) => lo = mid, None => return given }
        }
        // nothing in common within the depth: it is on another branch or too far behind. Its first block follows on no block, so it is always known
        if hi == back.len() && lower_hex(&at, 64) && w.knows(&at) != Some(true) { return given; }
        missing.extend(back.drain(..hi));
        for b in missing.iter().rev() {
            let mut waits = 0;
            loop {
                match w.push(b) {
                    Some(None) => { given += 1; break }
                    // it checks only so many proofs of work at a time for somebody it does not know yet
                    Some(Some(n)) if n == "busy" && waits < 30 => { waits += 1; w.pause(Duration::from_secs(1)); }
                    Some(Some(n)) if n == "exists" => break,
                    _ => return given,
                }
            }
        }
    }
    given
}

struct Peer { main_: mpsc::Sender<Event>, peer: String, self_addr: String }
impl Peer { fn local(&self, path_: &str) -> Option<Value> { make_request(&self.main_, "GET", path_, Vec::new()).filter(|r| r.code_ == 200).and_then(|r| serde_json::from_slice(&r.body).ok()) } }
impl Way for Peer {
    fn own_tip(&self) -> Option<String> { self.local("/tip")?["tepe"].as_str().map(String::from) }
    fn own(&self, hash: &str) -> Option<Value> { self.local(&format!("/block/{}", hash)) }
    fn knows(&self, hash: &str) -> Option<bool> { let (code_, _) = peer_http("GET", &format!("{}/block/{}", self.peer, hash), None, 5000)?; match code_ { 200 => Some(true), 404 => Some(false), _ => None } }
    fn push(&self, block: &Value) -> Option<Option<String>> {
        let (code_, body) = peer_http("POST", &format!("{}/block", self.peer), Some(&json!({ "blok": block, "kimden": self.self_addr }).to_string()), 10_000)?;
        if code_ != 200 { return None; }
        let v: Value = serde_json::from_slice(&body).ok()?;
        Some(v.get("sonuc")?.as_str().map(String::from))
    }
    fn pause(&self, time: Duration) { std::thread::sleep(time); }
}
/// Further down no node follows another block by block
pub(super) fn depth(config: &Config) -> usize { config.state_depth.unwrap_or(300).max(1) as usize }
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
/// When each peer was last served; far in the future while it is being served
static SERVED: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());
/// For a peer that answered a block with "unknown-parent", or that is `Behind`. In a thread of its own: it takes as long as it takes.
pub(super) fn start(main_: mpsc::Sender<Event>, peer: String, self_addr: String, depth: usize, name: &str) {
    {
        let mut l = SERVED.lock().unwrap();
        let now_ = Instant::now();
        l.retain(|_, t| *t > now_);
        if l.contains_key(&peer) { return; }
        l.insert(peer.clone(), now_ + Duration::from_secs(86_400));
    }
    std::thread::sleep(ITS_OWN_TIME);
    let n = hand_over(&Peer { main_, peer: peer.clone(), self_addr }, depth);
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
    /// two chains of numbers: own blocks 1..=tip; the peer has those up to `has`, or a branch of its own
    struct Two { tip: Cell<usize>, has: RefCell<HashSet<String>>, asked: Cell<usize>, grows: Cell<usize>, busy: Cell<usize>, silent: bool, refuses: Option<&'static str>, order: RefCell<Vec<String>> }
    fn h(n: usize) -> String { format!("{:064x}", n) }
    impl Way for Two {
        fn own_tip(&self) -> Option<String> { Some(h(self.tip.get())) }
        fn own(&self, x: &str) -> Option<Value> { let n = usize::from_str_radix(x, 16).ok()?; (1..=self.tip.get()).contains(&n).then(|| json!({ "hash": h(n), "onceki": if n == 1 { "0".into() } else { h(n - 1) } })) }
        fn knows(&self, x: &str) -> Option<bool> { self.asked.set(self.asked.get() + 1); (!self.silent).then(|| self.has.borrow().contains(x)) }
        fn push(&self, b: &Value) -> Option<Option<String>> {
            if self.busy.get() > 0 { self.busy.set(self.busy.get() - 1); return Some(Some("busy".into())); }
            if let Some(n) = self.refuses { return Some(Some(n.into())); }
            let (x, prev) = (b["hash"].as_str().unwrap().to_string(), b["onceki"].as_str().unwrap());
            if prev != "0" && !self.has.borrow().contains(prev) { return Some(Some("unknown-parent".into())); }
            self.has.borrow_mut().insert(x.clone());
            self.order.borrow_mut().push(x);
            if self.grows.get() > 0 { self.grows.set(self.grows.get() - 1); self.tip.set(self.tip.get() + 1); }
            Some(None)
        }
        fn pause(&self, _: Duration) {}
    }
    fn two(tip: usize, has: usize) -> Two { Two { tip: Cell::new(tip), has: RefCell::new((1..=has).map(h).collect()), asked: Cell::new(0), grows: Cell::new(0), busy: Cell::new(0), silent: false, refuses: None, order: Default::default() } }

    #[test]
    fn the_gap_is_filled_in_order() {
        for (tip, has) in [(10, 9), (10, 8), (10, 1), (10, 0), (1, 0), (300, 1), (5000, 4701), (5000, 4999)] {
            let t = two(tip, has);
            assert_eq!(hand_over(&t, 300), tip - has, "{} {}", tip, has);
            assert_eq!(*t.order.borrow(), (has + 1..=tip).map(h).collect::<Vec<_>>());
            assert!(t.asked.get() <= 13, "{} questions for {} blocks", t.asked.get(), tip - has);
        }
    }
    #[test]
    fn nothing_to_do_or_nothing_in_common() {
        assert_eq!(hand_over(&two(10, 10), 300), 0);
        // further back than the depth, or another branch: not a single block is sent
        for t in [two(1000, 600), two(1000, 0)] { assert_eq!(hand_over(&t, 300), 0); assert!(t.order.borrow().is_empty()); }
    }
    #[test]
    fn blocks_that_are_found_meanwhile_follow() {
        let t = two(10, 5);
        t.grows.set(3);
        assert_eq!((hand_over(&t, 300), t.tip.get(), t.has.borrow().len()), (8, 13, 13));
    }
    /// What a peer answers cannot keep this node busy for ever
    #[test]
    fn a_peer_that_is_busy_silent_or_lies() {
        let t = two(10, 5);
        t.busy.set(20);
        assert_eq!(hand_over(&t, 300), 5);
        t.tip.set(12);
        t.busy.set(1000);
        assert_eq!(hand_over(&t, 300), 0);
        assert_eq!(1000 - t.busy.get(), 31);
        assert_eq!(hand_over(&Two { silent: true, ..two(10, 5) }, 300), 0);
        assert_eq!(hand_over(&Two { refuses: Some("bad-pow"), ..two(10, 5) }, 300), 0);
        // takes every block and says each time that it has none
        struct Liar(Two);
        impl Way for Liar { fn own_tip(&self) -> Option<String> { self.0.own_tip() } fn own(&self, x: &str) -> Option<Value> { self.0.own(x) } fn knows(&self, _: &str) -> Option<bool> { Some(false) } fn push(&self, b: &Value) -> Option<Option<String>> { self.0.order.borrow_mut().push(b["hash"].to_string()); Some(None) } fn pause(&self, _: Duration) {} }
        let l = Liar(two(200, 0));
        assert_eq!(hand_over(&l, 300), 200 * ROUNDS);
    }
}

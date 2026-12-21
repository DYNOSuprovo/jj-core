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
            let mut waits = 0;
            loop {
                if !w.still_peer() { return given; }
                match w.push(&b) {
                    Some(None) => { given += 1; break }
                    Some(Some(n)) if n == "exists" => break,
                    // it checks only so many proofs of work at a time for somebody it does not know yet
                    Some(Some(n)) if n == "busy" && waits < 30 => { waits += 1; w.pause(Duration::from_secs(1)); }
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
/// What the round that asks the peers for their tips has seen: the tip of each peer, and since when it stands there
#[derive(Default)]
pub(super) struct Behind(HashMap<String, (String, Instant)>);
impl Behind {
    /// `known`: the tip is a block that this node has, and not its newest. Whether the peer really lacks something is then checked by `hand_over`.
    pub(super) fn seen(&mut self, peer: &str, tip: &str, known: bool, now: Instant) -> bool {
        if !known { self.0.remove(peer); return false; }
        if self.0.len() > 1000 { self.0.clear(); }
        let x = self.0.entry(peer.into()).or_insert_with(|| (tip.into(), now));
        if x.0 != tip { *x = (tip.into(), now); }
        now.duration_since(x.1) >= STANDS_STILL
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
        assert!(!b.seen("p", "a", true, at(0)) && !b.seen("p", "a", true, at(29)) && b.seen("p", "a", true, at(30)));
        assert!(!b.seen("p", "b", true, at(31)), "it goes on: from the beginning");
        assert!(!b.seen("p", "b", false, at(62)), "its tip is ours, or one we do not have");
        assert!(!b.seen("p", "b", true, at(63)) && !b.seen("q", "b", true, at(93)) && b.seen("p", "b", true, at(93)), "each peer for itself");
    }
    /// own blocks 1..=tip, and a peer that has those in `has`; `branch`: its newest block is one of its own, on top of that number
    struct Two { tip: Cell<usize>, has: RefCell<Vec<usize>>, branch: bool, grows: Cell<usize>, busy: Cell<usize>, refuses: Option<&'static str>, silent: bool, leaves_after: usize, pauses: Cell<usize>, liar: bool }
    fn h(n: usize) -> String { format!("{:064x}", n) }
    fn n(h: &str) -> usize { usize::from_str_radix(h, 16).unwrap() }
    impl Two { fn top(&self) -> usize { self.has.borrow().last().copied().unwrap_or(0) } }
    impl Way for Two {
        fn still_peer(&self) -> bool { self.has.borrow().len() < self.leaves_after }
        fn peer_tip(&self) -> Option<String> { if self.silent { None } else if self.liar || (self.branch && self.top() < self.tip.get()) { Some(h(5)) } else { Some(h(self.top())) } }
        fn next(&self, from: &str) -> Option<(i64, Vec<String>)> { let f = n(from); Some((f as i64, (f + 1..=self.tip.get().min(f + BATCH)).map(h).collect())) }
        fn own(&self, x: &str) -> Option<Value> { Some(json!({ "hash": x })) }
        fn push(&self, b: &Value) -> Option<Option<String>> {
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
    fn two(tip: usize, has: usize) -> Two { Two { tip: Cell::new(tip), has: RefCell::new((1..=has).collect()), branch: false, grows: Cell::new(0), busy: Cell::new(0), refuses: None, silent: false, leaves_after: usize::MAX, pauses: Cell::new(0), liar: false } }

    /// 472 is the gap of a test network on 21.12.2026, after two days in which nobody looked
    #[test]
    fn a_gap_of_any_length_is_filled_in_order_and_with_pauses() {
        for (tip, has, pauses) in [(10, 9, 0), (10, 0, 0), (10, 10, 0), (300, 1, 0), (301, 1, 1), (2111, 1639, 1), (5000, 0, 16)] {
            let t = two(tip, has);
            assert_eq!((hand_over(&t), t.top(), t.pauses.get()), (tip - has, tip, pauses), "{} {}", tip, has);
        }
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

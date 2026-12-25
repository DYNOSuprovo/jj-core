//! The offer board at the node (`offers` module): `POST /offer`, `GET /offers` for people, `GET /offers-all` and `/offers-trace` for other nodes. Only on a
//! network with locked swaps. In memory only: after a start the node asks its peers. The same for what two people say to each other about an offer (`takes`
//! module): `POST /take`, `GET /takes/<address>` for a wallet, `GET /takes-all` and `/takes-trace` for other nodes.
use super::*;
use std::sync::atomic::AtomicUsize;

impl Node {
    fn swaps_open(&self) -> bool { self.z.config.swap_height.map_or(false, |s| self.height() + 1 >= s) }
    pub(super) fn put_offer(&mut self, b: &Value, sender: Option<&str>) -> Reply {
        if !self.swaps_open() { return error("swaps"); }
        let posted = json!({ "offer": b["offer"], "signature": b["signature"], "stamp": b["stamp"] });
        let network = self.z.config.network.clone().unwrap_or_default();
        let state = self.z.state();
        match self.offers.put(&posted, &network, local_time(), |a| state.balance.get(a).copied().unwrap_or(0)) {
            Ok(new) => { if new { self.broadcast("/offer", posted, sender); } ok_() }
            Err(n) => error(n),
        }
    }
    pub(super) fn offer_list(&mut self, path_: &str) -> Reply {
        if !self.swaps_open() { return error("swaps"); }
        let now = local_time();
        if path_ == "/offers-trace" { return j(200, json!({ "trace": self.offers.trace(now) })); }
        if path_ == "/offers-all" { return j(200, Value::Array(self.offers.all(now))); }
        let state = self.z.state();
        j(200, json!({ "time": now, "offers": self.offers.open(now, |a| state.balance.get(a).copied().unwrap_or(0)) }))
    }
    pub(super) fn put_take(&mut self, b: &Value, sender: Option<&str>) -> Reply {
        if !self.swaps_open() { return error("swaps"); }
        let network = self.z.config.network.clone().unwrap_or_default();
        let state = self.z.state();
        match self.takes.put(b, &self.offers, &network, local_time(), |a| state.balance.get(a).copied().unwrap_or(0)) {
            Ok(new) => { if let Some(t) = new { self.broadcast("/take", t, sender); } ok_() }
            Err(n) => error(n),
        }
    }
    pub(super) fn take_list(&mut self, path_: &str) -> Reply {
        if !self.swaps_open() { return error("swaps"); }
        let now = local_time();
        if path_ == "/takes-trace" { return j(200, json!({ "trace": self.takes.trace(&self.offers, now) })); }
        if path_ == "/takes-all" { return j(200, Value::Array(self.takes.all(&self.offers, now))); }
        let address = path_.strip_prefix("/takes/").unwrap_or("");
        if !crate::services::is_address(address) { return error("invalid"); }
        WATCHED.store(now, Ordering::Relaxed);
        j(200, json!({ "time": now, "takes": self.takes.of(address, &self.offers, now), "declined": self.takes.declined_of(address, now) }))
    }
}
/// When a wallet asked this node for its takes, in ms: somebody is waiting for a word
static WATCHED: AtomicI64 = AtomicI64::new(0);
const WATCH_MS: i64 = 20_000;
/// how often a node with such a wallet asks a peer
const LOOK: Duration = Duration::from_secs(3);
/// A word that got no answer is sent again after these pauses. With 2 s for each answer that is about ten seconds
pub(super) const AGAIN: [Duration; 3] = [Duration::from_millis(500), Duration::from_secs(1), Duration::from_secs(1)];
/// at most this many words wait to be sent again, for all peers together: a peer that is gone must not hold a thread for every word of a flood
const WAITING: usize = 64;
static WAITS: AtomicUsize = AtomicUsize::new(0);

/// Sends one word to one peer: once, and again after each pause while there is no answer. `send` gives the status of the answer. A refusal is an answer; "too many
/// connections" and "still opening" are not.
pub(super) fn send_word(send: impl Fn() -> Option<u16>, pauses: &[Duration]) -> bool {
    let sent = || send().map_or(false, |code| code != 429 && code != 503);
    if sent() { return true; }
    let place = WAITS.fetch_add(1, Ordering::SeqCst) < WAITING;
    let arrived = place && pauses.iter().any(|p| { std::thread::sleep(*p); sent() });
    WAITS.fetch_sub(1, Ordering::SeqCst);
    arrived
}
/// Until when a peer's takes are not fetched again. A short list costs little, and a word in it may be waited for; the longest list there can be (`takes::MOST`)
/// is worth a minute. So a peer that changes its list all the time makes this node read no more than about 700 kB a second.
fn pause_after(bytes: usize) -> Duration { Duration::from_millis((bytes / 700) as u64).clamp(LOOK, Duration::from_secs(60)) }
/// The takes this node missed, from its peers. A word goes to every peer by itself, but nobody can call a node at home: it has to ask. While a wallet waits for
/// a word (`WATCHED`) it asks every few seconds, otherwise as often as for everything else.
pub(super) fn follow_takes(main_: mpsc::Sender<Event>, peers: Peers, interval: Duration) {
    std::thread::spawn(move || {
        let (mut r, mut last, mut asked) = (Rng::new_(), HashMap::new(), Instant::now());
        let own = |m: &str, p: &str, b: Vec<u8>| make_request(&main_, m, p, b).and_then(|y| serde_json::from_slice(&y.body).ok());
        loop {
            std::thread::sleep(interval.min(LOOK));
            if local_time() - WATCHED.load(Ordering::Relaxed) > WATCH_MS && asked.elapsed() < interval { continue; }
            asked = Instant::now();
            if let Some(peer) = pick(&peers, &mut r) { catch_up_takes(&peer, &mut last, &own); }
        }
    });
}
/// Asks one peer for the takes that this node missed. `last`: when the peer's list may be fetched again, and what it was the last time: a list that is different from
/// ours and stays as it is brings nothing new, so a minute has to pass.
fn catch_up_takes(peer: &str, last: &mut HashMap<String, (Instant, Instant, String)>, own: &dyn Fn(&str, &str, Vec<u8>) -> Option<Value>) {
    if last.get(peer).map_or(false, |(_, next, _)| Instant::now() < *next) { return; }
    let trace = |v: Option<Value>| v.and_then(|v| v["trace"].as_str().map(String::from));
    let Some(ours) = trace(own("GET", "/takes-trace", Vec::new())) else { return };
    let Some(theirs) = trace(peer_json(&format!("{}/takes-trace", peer), 3000)) else { return };
    if theirs == ours || last.get(peer).map_or(false, |(when, _, t)| *t == theirs && when.elapsed() < Duration::from_secs(60)) { return; }
    let Some(Value::Array(l)) = peer_json(&format!("{}/takes-all", peer), 8000) else { return };
    let mut bytes = 0;
    for mut x in l.into_iter().take(crate::takes::MOST + crate::takes::DECLINED).filter(|x| x.is_object()) { x["kimden"] = json!(peer); let b = x.to_string().into_bytes(); bytes += b.len(); own("POST", "/take", b); }
    if last.len() > 1000 { last.clear(); }
    last.insert(peer.into(), (Instant::now(), Instant::now() + pause_after(bytes), theirs));
}
/// Asks one peer for the offers that this node missed. `seen`: the peer's board the last time, so that a lasting difference is not fetched again and again;
/// and when to ask again all the same: a node that is still reading the chain does not see the makers' JJ yet
pub(super) fn catch_up(peer: &str, seen: &mut HashMap<String, (String, Option<Instant>)>, own: &dyn Fn(&str, &str, Vec<u8>) -> Option<Value>) {
    let trace = |v: Option<Value>| v.and_then(|v| v["trace"].as_str().map(String::from));
    let Some(ours) = trace(own("GET", "/offers-trace", Vec::new())) else { return };
    let Some(theirs) = trace(peer_json(&format!("{}/offers-trace", peer), 3000)) else { return };
    if theirs == ours || seen.get(peer).map_or(false, |(t, again)| *t == theirs && again.map_or(true, |a| Instant::now() < a)) { return; }
    let Some(Value::Array(l)) = peer_json(&format!("{}/offers-all", peer), 8000) else { return };
    let mut poor = false;
    for mut x in l.into_iter().take(4000).filter(|x| x.is_object()) { x["kimden"] = json!(peer); poor |= own("POST", "/offer", x.to_string().into_bytes()).map_or(false, |r| r["hata"] == "balance"); }
    if seen.len() > 1000 { seen.clear(); }
    seen.insert(peer.into(), (theirs, poor.then(|| Instant::now() + Duration::from_secs(60))));
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_node;
    use super::*;
    use crate::offers::{Offer, OFFER_BITS};
    use crate::wallet::account_from_seed;

    #[test]
    fn a_word_without_an_answer_is_sent_again() {
        let pauses = [Duration::from_millis(1); 3];
        let run = |answers: &[Option<u16>]| { let n = std::cell::Cell::new(0); let r = send_word(|| { n.set(n.get() + 1); answers.get(n.get() - 1).copied().flatten() }, &pauses); (r, n.get()) };
        assert_eq!(run(&[Some(200)]), (true, 1));
        assert_eq!(run(&[None, Some(200)]), (true, 2), "one lost send");
        assert_eq!(run(&[Some(429), Some(503), Some(200)]), (true, 3), "a busy node, and one that is still opening");
        assert_eq!(run(&[Some(400)]), (true, 1), "a refusal is an answer");
        assert_eq!(run(&[]), (false, 4), "a peer that is gone: an end");
        assert!(AGAIN.iter().sum::<Duration>() + Duration::from_secs(2) * 4 < Duration::from_secs(11));
        WAITS.fetch_add(WAITING, Ordering::SeqCst);
        assert_eq!(run(&[None, Some(200)]), (false, 1), "enough of them wait already");
        WAITS.fetch_sub(WAITING, Ordering::SeqCst);
    }
    #[test]
    fn a_long_list_is_fetched_seldom() {
        assert_eq!((pause_after(0), pause_after(1_000_000), pause_after(41_000_000).as_secs()), (LOOK, LOOK, 58));
        assert_eq!((pause_after(7_000_000), pause_after(usize::MAX)), (Duration::from_secs(10), Duration::from_secs(60)));
    }
    #[test]
    fn the_board_over_http() {
        let mut d = test_node(mpsc::channel().0);
        let a = account_from_seed([1; 32]);
        let ask = |d: &mut Node, m: &str, p: &str, b: &Value| { let r = d.request(m, p, b.to_string().as_bytes()); (r.code_, serde_json::from_slice::<Value>(&r.body).unwrap()) };
        assert_eq!(ask(&mut d, "GET", "/offers", &json!({})), (400, json!({ "hata": "swaps" })), "a network without locked swaps has no board");
        d.z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": 1 }), 1));
        let o = |jj: i64| Offer { network: "".into(), maker: a.address.clone(), slot: 0, sells: true, jj, least: jj, coin: "NIM-test".into(), other: 70, made: local_time(), until: local_time() + 3_600_000 };
        let p = o(UNIT).post(&a, OFFER_BITS).json();
        assert_eq!(ask(&mut d, "POST", "/offer", &p), (400, json!({ "hata": "balance" })));
        let (mut b, work) = d.z.candidate(&a.address, 200, local_time());
        find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        d.z.add_block(&b, i64::MAX).unwrap();
        for _ in 0..2 { assert_eq!(ask(&mut d, "POST", "/offer", &p).0, 200); }
        assert_eq!((&ask(&mut d, "GET", "/offers", &json!({})).1["offers"], ask(&mut d, "GET", "/offers-all", &json!({})).1), (&json!([p]), json!([p])));
        assert_eq!(ask(&mut d, "GET", "/offers-trace", &json!({})).1["trace"].as_str().unwrap().len(), 64);
        for (m, x, open) in [("GET", "/offers", true), ("GET", "/offers-all", true), ("GET", "/offers-trace", true), ("POST", "/offer", true), ("POST", "/offers", false), ("POST", "/take", true), ("GET", "/takes-all", true), ("GET", "/takes-trace", true), ("GET", "/takes/ab", true), ("POST", "/takes", false)] { assert_eq!(public_allowed(m, x), open, "{} {}", m, x); }
    }
}

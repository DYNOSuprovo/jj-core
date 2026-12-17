//! The offer board at the node (`offers` module): `POST /offer`, `GET /offers` for people, `GET /offers-all` and `/offers-trace` for other nodes. Only on a
//! network with locked swaps. In memory only: after a start the node asks its peers.
use super::*;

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
    fn the_board_over_http() {
        let mut d = test_node(mpsc::channel().0);
        let a = account_from_seed([1; 32]);
        let ask = |d: &mut Node, m: &str, p: &str, b: &Value| { let r = d.request(m, p, b.to_string().as_bytes()); (r.code_, serde_json::from_slice::<Value>(&r.body).unwrap()) };
        assert_eq!(ask(&mut d, "GET", "/offers", &json!({})), (400, json!({ "hata": "swaps" })), "a network without locked swaps has no board");
        d.z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": 1 }), 1));
        let o = |jj: i64| Offer { network: "".into(), maker: a.address.clone(), slot: 0, sells: true, jj, least: jj, coin: "NIM-test".into(), other: 70, made: local_time(), until: local_time() + 60_000 };
        let p = o(UNIT).post(&a, OFFER_BITS).json();
        assert_eq!(ask(&mut d, "POST", "/offer", &p), (400, json!({ "hata": "balance" })));
        let (mut b, work) = d.z.candidate(&a.address, 200, local_time());
        find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        d.z.add_block(&b, i64::MAX).unwrap();
        for _ in 0..2 { assert_eq!(ask(&mut d, "POST", "/offer", &p).0, 200); }
        assert_eq!((&ask(&mut d, "GET", "/offers", &json!({})).1["offers"], ask(&mut d, "GET", "/offers-all", &json!({})).1), (&json!([p]), json!([p])));
        assert_eq!(ask(&mut d, "GET", "/offers-trace", &json!({})).1["trace"].as_str().unwrap().len(), 64);
        for (m, x, open) in [("GET", "/offers", true), ("GET", "/offers-all", true), ("GET", "/offers-trace", true), ("POST", "/offer", true), ("POST", "/offers", false)] { assert_eq!(public_allowed(m, x), open, "{} {}", m, x); }
    }
}

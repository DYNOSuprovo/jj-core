//! `GET /balance/<address>`: the balance and the next sequence number of one address. Its size does not depend on the number of addresses,
//! unlike the lists in `/status` and `/confirmed`.
use super::*;

impl Node {
    /// The last final state, as /confirmed reports it: its height, and the state if it is still kept. With finality v2 that is the highest
    /// block marked kilit on the tip's chain; a RECOVERY final does not count.
    pub(super) fn confirmed_state(&self) -> (Option<i64>, Option<&Arc<State>>) {
        match self.z.finality_v2_tip() {
            Some(f) => { let k = f.branch.highest_kilit(); (k.as_ref().map(|k| k.height), k.and_then(|k| self.z.states.get(&k.hash))) }
            None => (Some(self.z.finalized_height), self.z.finality_tip.as_ref().and_then(|k| self.z.states.get(k))),
        }
    }
    /// An address without an entry has 0. `kesin` is null while there is no last final state to read (none yet, or no longer kept).
    /// `own_only` for every address: page_refused in node.rs says why.
    pub(super) fn balance_of(&self, address: &str) -> Reply {
        if !is_address(address) { return error("address"); }
        let has = |d: &State| d.balance.get(address).copied().unwrap_or(0);
        let (height, last) = self.confirmed_state();
        own_only(j(200, json!({ "yukseklik": self.height(), "bakiye": has(self.z.state()), "sira": self.seq(address), "kilitYuksekligi": height, "kesin": last.map(|d| has(d)) })))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{http, test_node};
    use super::*;
    use crate::finality::{Checkpoint, Link, Vote};

    fn get(d: &mut Node, path_: &str) -> (u16, Value) { let r = d.request("GET", path_, b""); (r.code_, serde_json::from_slice(&r.body).unwrap()) }
    fn of(d: &mut Node, address: &str) -> Value { let (code_, v) = get(d, &format!("/balance/{}", address)); assert_eq!(code_, 200, "{}", v); v }
    /// mines the next block on the tip, with what waits in the pools
    fn mine(d: &mut Node, who: &str) -> Checkpoint {
        let (mut b, work) = d.z.candidate(who, 200, local_time());
        find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        if let Some(s) = d.z.config.finality_v2_start.as_mut().filter(|s| s.1 == "0".repeat(64) && b["yukseklik"] == s.0) { s.1 = b["hash"].as_str().unwrap().into(); }
        d.z.add_block(&b, i64::MAX).unwrap();
        Checkpoint::new(d.height(), &d.z.tip)
    }
    /// /balance says for this address what the lists of /status and /confirmed say
    fn agrees(d: &mut Node, address: &str) -> Value {
        let (one, all, last) = (of(d, address), get(d, "/status").1, get(d, "/confirmed").1);
        assert_eq!((&one["yukseklik"], one["bakiye"].as_i64()), (&all["yukseklik"], Some(all["bakiye"][address].as_i64().unwrap_or(0))));
        assert_eq!((&one["kilitYuksekligi"], one["kesin"].as_i64()), (&last["yukseklik"], last["bakiye"].as_object().map(|b| b.get(address).map_or(0, |x| x.as_i64().unwrap()))));
        assert_eq!(one["sira"], get(d, &format!("/seq/{}", address)).1["sira"]);
        one
    }

    #[test]
    fn existing_missing_and_malformed_addresses() {
        let mut d = test_node(mpsc::channel().0);
        let (a, b) = (crate::wallet::account_from_seed([1; 32]), Identity::new_());
        assert_eq!(of(&mut d, &a.address), json!({ "yukseklik": 0, "bakiye": 0, "sira": 0, "kilitYuksekligi": 0, "kesin": null }), "an empty chain");
        mine(&mut d, &a.address);
        let mined = d.z.state().balance[&a.address];
        assert_eq!(of(&mut d, &a.address), json!({ "yukseklik": 1, "bakiye": mined, "sira": 0, "kilitYuksekligi": 0, "kesin": null }), "nothing is final yet");
        assert_eq!(of(&mut d, &b.address), json!({ "yukseklik": 1, "bakiye": 0, "sira": 0, "kilitYuksekligi": 0, "kesin": null }), "no entry");
        // a waiting payment counts for the next sequence number (as in /seq), not for the balance
        let tx = a.signed(vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(b.address)), ("miktar", json!(5)), ("ucret", json!(MIN_FEE)), ("sira", json!(0))]);
        assert_eq!(d.z.add_tx(&tx), None);
        let waiting = agrees(&mut d, &a.address);
        assert_eq!((&waiting["bakiye"], &waiting["sira"]), (&json!(mined), &json!(1)));
        mine(&mut d, &"0".repeat(88));
        assert_eq!((agrees(&mut d, &b.address)["bakiye"].as_i64(), agrees(&mut d, &a.address)["sira"].as_i64()), (Some(5), Some(1)));
        let jj = write_address(&a.address).unwrap();
        for bad in ["", "x", &a.address[1..], &a.address.to_uppercase(), &format!("{}0", a.address), &"0".repeat(88), &format!("{}/", a.address), &jj] {
            assert_eq!(get(&mut d, &format!("/balance/{}", bad)), (400, json!({ "hata": "address" })), "{:?}", bad);
        }
        assert_eq!(get(&mut d, &format!("/balance/{}?x=1", a.address)).0, 200);
    }
    #[test]
    fn the_answer_does_not_grow_with_the_number_of_addresses() {
        let mut d = test_node(mpsc::channel().0);
        let (a, tip) = (Identity::new_(), d.z.tip.clone());
        let mut state = (*d.z.states[&tip]).clone();
        for i in 0..10_000 { state.balance.insert(format!("{:088x}", i), 1); }
        state.balance.insert(a.address.clone(), i64::MAX);
        d.z.states.insert(tip, Arc::new(state));
        assert!(d.request("GET", "/status", b"").body.len() > 900_000);
        let v = of(&mut d, &a.address);
        assert!(v["bakiye"] == i64::MAX && v.to_string().len() < 200, "{}", v);
    }
    #[test]
    fn the_balance_at_the_last_final_block_without_finality_v2() {
        let mut d = test_node(mpsc::channel().0);
        let (a, m) = (Identity::new_(), Identity::new_());
        d.z.config.finality_members = vec![m.address.clone()];
        mine(&mut d, &a.address);
        let first = d.z.state().balance[&a.address];
        let h = d.z.tip.clone();
        mine(&mut d, &a.address);
        assert_eq!(agrees(&mut d, &a.address)["kesin"], Value::Null);
        assert!(d.z.finality(&h, &json!([{ "adres": m.address, "imza": m.sign_(format!("kilit|{}", h).as_bytes()) }])));
        let v = agrees(&mut d, &a.address);
        assert_eq!((v["kilitYuksekligi"].as_i64(), v["kesin"].as_i64(), v["bakiye"].as_i64().unwrap() > first), (Some(1), Some(first), true));
        assert_eq!(agrees(&mut d, &m.address)["kesin"], 0, "an address without an entry, once something is final");
    }
    /// With finality v2 "final" means the highest block marked kilit: a RECOVERY final does not count, as in /confirmed.
    #[test]
    fn with_finality_v2_a_recovery_final_does_not_count() {
        let mut d = test_node(mpsc::channel().0);
        let rules = json!({ "stateDepth": 7, "finalityV2Height": 3, "strictBlockHeight": 3, "finalityV2Start": { "height": 2, "hash": "0".repeat(64) },
            "params": [{ "height": 0, "values": { "finalityEpochBlocks": 8, "finalityInactivityBlocks": 16 } }] });
        d.z = Chain::new_(Config::from_rules(&rules, 1));
        let (a, members): (Identity, Vec<Identity>) = (Identity::new_(), (0..4).map(|_| Identity::new_()).collect());
        let root = d.z.root.clone();
        let mut state = (*d.z.states[&root]).clone();
        for m in &members { state.score.entry("mesaj".into()).or_default().insert(m.address.clone(), 1.0); }
        d.z.states.insert(root, Arc::new(state));
        let vote = |d: &mut Node, s: &Checkpoint, t: &Checkpoint| for m in &members[..3] {
            let l = Link::new("0", s.clone(), t.clone());
            d.z.add_vote(Vote { voter: m.address.clone(), sig: m.sign_(l.text().as_bytes()), link: l }).unwrap();
        };
        let mut at = vec![Checkpoint::new(0, &d.z.tip)];          // at[h]: the block at height h
        let mut had = vec![0];                                    // had[h]: a's balance there
        let mut step = |d: &mut Node, at: &mut Vec<Checkpoint>| {
            at.push(mine(d, &a.address));
            had.push(d.z.state().balance[&a.address]);
            // the direct reading of the newest mark against the one over all marks of the branch
            if let Some(f) = d.z.finality_v2_tip() { assert_eq!(d.v2_kilit_height(), f.branch.marks().iter().filter(|(_, m)| !m.recovery).map(|(h, _)| *h).max()); }
            let v = agrees(d, &a.address);
            (v["kilitYuksekligi"].as_i64(), v["kesin"].as_i64().map(|k| had.iter().position(|x| *x == k).unwrap()))
        };
        let mut seen = Vec::new();
        for _ in 1..=12 { seen.push(step(&mut d, &mut at)); }
        assert_eq!((seen[0], seen[1]), ((Some(0), None), (Some(2), Some(2))), "before v2, and at its start block");
        assert_eq!(seen[11], (Some(2), None), "block 2 is still the last final one, but its state is no longer kept: no balance rather than a wrong one");
        // 12 is more than an epoch above 2: RECOVERY. 13 after it is an ordinary final.
        vote(&mut d, &at[2], &at[12]); step(&mut d, &mut at);
        vote(&mut d, &at[12], &at[13]);
        assert_eq!(step(&mut d, &mut at), (Some(2), None));
        assert_eq!(get(&mut d, "/confirmed?h=12").1["finalityV2"], json!({ "final": 12, "kilit": 2, "lock": "recovery", "h": 12 }));
        vote(&mut d, &at[13], &at[14]);
        assert_eq!(step(&mut d, &mut at), (Some(13), Some(13)));
    }
    #[test]
    fn both_ports_answer_and_web_pages_cannot_read_it() {
        let a = Identity::new_().address;
        for port in ["main", "public"] {
            let (code_, head, reached) = http(port, "GET", &format!("/balance/{}", a), &[("Host", "127.0.0.1:7801"), ("Origin", "http://page.example")], "");
            assert_eq!((code_, reached, head.contains("access-control-allow-origin")), (200, 1, false), "{}", port);
            assert_eq!(http(port, "GET", "/balance/x", &[("Host", "127.0.0.1:7801")], "").0, 400, "{}", port);
        }
        assert_eq!(http("main", "GET", &format!("/balance/{}", a), &[("Host", "page.example:7801")], "").0, 403, "DNS rebinding");
        assert_eq!(http("public", "GET", &format!("/balance/{}", a), &[("Host", "node.example:7981")], "").0, 200);
    }
}

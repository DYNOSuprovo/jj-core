//! `GET /swap/<id>`: one lock of a swap (`swap` module), and whether it is final. `GET /swaps/<address>`: the open locks from or for one address.
//! Everything in the answers is in the blocks already.
use super::*;

/// At most this many locks in one answer of /swaps
const LIST: usize = 200;
fn json_of(id: &str, l: &crate::swap::Lock) -> Value {
    json!({ "id": id, "from": l.from, "to": l.to, "amount": l.amount, "hash": l.hash, "height": l.height, "time": l.time, "returns": l.returns })
}
impl Node {
    /// `final`: the lock was open in the last final state (as /confirmed reads it), so it cannot vanish any more except by its own rules.
    /// False while nothing is final, also on a network that has no finals.
    pub(super) fn lock_of(&self, id: &str) -> Reply {
        if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) { return error("id"); }
        let d = self.z.state();
        let (height, last) = self.confirmed_state();
        let lock = d.swaps.get(id);
        j(200, json!({ "height": self.height(), "time": d.time, "lock": lock.map(|l| json_of(id, l)), "final": lock.is_some() && last.map_or(false, |s| s.swaps.get(id).is_some()), "finalHeight": height }))
    }
    pub(super) fn locks_of(&self, address: &str) -> Reply {
        if !is_address(address) { return error("address"); }
        let d = self.z.state();
        let mut l: Vec<(&str, &crate::swap::Lock)> = d.swaps.iter().filter(|(_, l)| l.from == address || l.to == address).take(LIST).collect();
        l.sort_by_key(|(id, l)| (l.time, *id));
        j(200, json!({ "height": self.height(), "time": d.time, "locks": l.into_iter().map(|(id, l)| json_of(id, l)).collect::<Vec<_>>() }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_node;
    use super::*;
    use crate::deal::JjView;
    use crate::wallet::account_from_seed;

    fn get(d: &mut Node, path_: &str) -> (u16, Value) { let r = d.request("GET", path_, b""); (r.code_, serde_json::from_slice(&r.body).unwrap()) }
    fn mine(d: &mut Node, who: &str) {
        let (mut b, work) = d.z.candidate(who, 200, local_time());
        find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        d.z.add_block(&b, i64::MAX).unwrap();
    }
    #[test]
    fn one_lock_and_the_locks_of_an_address() {
        let mut d = test_node(mpsc::channel().0);
        d.z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1, "swapHeight": 1 }), 1));
        let (a, b) = (account_from_seed([1; 32]), account_from_seed([2; 32]));
        mine(&mut d, &a.address);
        let t = a.signed(vec![("tur", json!("takas-kilit")), ("gon", json!(a.address)), ("al", json!(b.address)), ("miktar", json!(UNIT)), ("ozet", json!("ab".repeat(32))), ("son", json!(100)), ("vakit", json!(5)), ("ucret", json!(MIN_FEE)), ("sira", json!(0))]);
        let id = sha(&{ let mut b = t.as_object().unwrap().clone(); b.shift_remove("imza"); Value::Object(b).to_string() });
        assert_eq!(get(&mut d, &format!("/swap/{}", id)).1["lock"], json!(null), "not there yet");
        assert_eq!(d.z.add_tx(&t), None);
        assert_eq!(get(&mut d, &format!("/swap/{}", id)).1["lock"], json!(null), "a waiting one does not count");
        mine(&mut d, &a.address);
        let (code_, v) = get(&mut d, &format!("/swap/{}", id));
        assert_eq!((code_, &v["height"], &v["final"], &v["lock"]["amount"], &v["lock"]["to"], &v["lock"]["id"]), (200, &json!(2), &json!(false), &json!(UNIT), &json!(b.address), &json!(id)));
        assert!(JjView::read(&v, "").unwrap().lock.is_some(), "the wallet can read it");
        for x in [&a.address, &b.address] { let l = get(&mut d, &format!("/swaps/{}", x)).1; assert_eq!((l["locks"].as_array().unwrap().len(), &l["locks"][0]), (1, &v["lock"])); }
        assert_eq!(get(&mut d, &format!("/swaps/{}", "0".repeat(88))).0, 400);
        assert_eq!(get(&mut d, &format!("/swaps/{}", account_from_seed([3; 32]).address)).1["locks"], json!([]));
        // the final state decides what is final
        d.z.finality_tip = Some(d.z.tip.clone());
        d.z.finalized_height = 2;
        assert_eq!(get(&mut d, &format!("/swap/{}", id)).1["final"], json!(true));
        for bad in ["", "x", &id[1..], &id.to_uppercase(), &format!("{}0", id)] { assert_eq!(get(&mut d, &format!("/swap/{}", bad)), (400, json!({ "hata": "id" })), "{}", bad); }
        // both are there on the public port
        assert!(public_allowed("GET", &format!("/swap/{}", id)) && public_allowed("GET", &format!("/swaps/{}", a.address)) && !public_allowed("POST", &format!("/swap/{}", id)));
    }
}

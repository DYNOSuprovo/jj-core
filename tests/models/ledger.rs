// A small model of the XRP Ledger, as far as escrows need it, for the tests of swaps.
use jj_core::xrp::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone)]
pub struct Escrow { to: String, amount: u64, condition: Vec<u8>, cancel: Option<u32>, finish: Option<u32> }
#[derive(Default)]
pub struct Ledger { pub seq: u32, pub close: u32, pub network: u64, pub balance: BTreeMap<String, u64>, pub sequence: BTreeMap<String, u32>, pub open: BTreeMap<(String, u32), Escrow>, pub all: Vec<(Vec<String>, Value)>, pub waiting: Vec<Vec<u8>>, pub off: bool, pub lose: bool }
impl Ledger {
    /// back from the bytes to the JSON, by trying: every transaction that was made in these tests is kept by its bytes
    pub fn close(&mut self, unix: i64, known: &BTreeMap<Vec<u8>, Tx>) {
        self.seq += 1;
        let parent = self.close;
        self.close = (unix / 1000 - 946_684_800) as u32;
        for b in std::mem::take(&mut self.waiting) {
            let t = known[&b].clone();
            let (from, fee) = (write_address(&t.account), t.fee.unwrap());
            if t.sequence != self.sequence.get(&from).copied() || t.last.unwrap() < self.seq { continue; }
            let have = self.balance.get_mut(&from).unwrap();
            *have -= fee;
            *self.sequence.get_mut(&from).unwrap() += 1;
            let own = |o: &Option<Address>| write_address(&o.unwrap());
            let mut who = vec![from.clone()];
            let result = match t.kind {
                1 => {
                    let to = own(&t.to);
                    if !self.balance.contains_key(&to) { "tecNO_DST" } else {
                        *self.balance.get_mut(&from).unwrap() -= t.amount.unwrap();
                        self.open.insert((from.clone(), t.sequence.unwrap()), Escrow { to: to.clone(), amount: t.amount.unwrap(), condition: t.condition.clone().unwrap(), cancel: t.cancel, finish: t.finish });
                        who.push(to);
                        "tesSUCCESS"
                    }
                }
                kind => {
                    let at = (own(&t.owner), t.offer.unwrap());
                    match self.open.get(&at).cloned() {
                        None => "tecNO_TARGET",
                        Some(e) => {
                            let over = e.cancel.map_or(false, |c| parent > c);
                            let good = if kind == 2 { !over && e.finish.map_or(true, |f| parent > f) && t.condition.as_ref() == Some(&e.condition) && t.secret.as_ref().map_or(false, |f| Sha256::digest(&f[4..])[..] == e.condition[4..36] && f[3] == e.condition[38]) } else { over };
                            if good { self.open.remove(&at); let gets = if kind == 2 { e.to.clone() } else { at.0.clone() }; *self.balance.get_mut(&gets).unwrap() += e.amount; who.extend([at.0, e.to]); "tesSUCCESS" } else if kind == 2 && !over { "tecCRYPTOCONDITION_ERROR" } else { "tecNO_PERMISSION" }
                        }
                    }
                }
            };
            self.all.push((who, json!({ "tx": to_json(&t), "meta": { "TransactionResult": result }, "validated": true, "ledger": self.seq })));
        }
    }
    pub fn say(&mut self, m: &str, p: &Value) -> Option<Value> {
        if self.off { return None; }
        let a = p["account"].as_str().unwrap_or("").to_string();
        Some(match m {
            "server_info" => json!({ "info": { "network_id": self.network, "validated_ledger": { "seq": self.seq, "reserve_base_xrp": 1, "reserve_inc_xrp": 0.2 } } }),
            "account_info" => match self.balance.get(&a) { None => json!({ "error": "actNotFound" }), Some(b) => json!({ "account_data": { "Balance": b.to_string(), "Sequence": self.sequence[&a], "OwnerCount": self.open.keys().filter(|k| k.0 == a).count() } }) },
            "account_tx" => {
                let from = p["marker"]["seq"].as_u64().unwrap_or(0) as usize;
                assert_eq!(p["forward"], true);
                let l: Vec<Value> = self.all.iter().filter(|t| t.0.contains(&a) && t.1["ledger"].as_u64() >= p["ledger_index_min"].as_u64()).map(|t| t.1.clone()).collect();
                let mut v = json!({ "transactions": l.iter().skip(from).take(200).collect::<Vec<_>>() });
                if from + 200 < l.len() { v["marker"] = json!({ "seq": from + 200 }); }
                v
            }
            "ledger_entry" => if self.open.contains_key(&(p["escrow"]["owner"].as_str()?.to_string(), p["escrow"]["seq"].as_u64()? as u32)) { json!({ "node": {} }) } else { json!({ "error": "entryNotFound" }) },
            "submit" => { if !self.lose { self.waiting.push(hex::decode(p["tx_blob"].as_str()?).ok()?); } json!({ "engine_result": "tesSUCCESS" }) }
            _ => panic!("{}", m),
        })
    }
}
pub fn to_json(t: &Tx) -> Value {
    let mut v = json!({ "TransactionType": match t.kind { 1 => "EscrowCreate", 2 => "EscrowFinish", _ => "EscrowCancel" }, "Account": write_address(&t.account), "hash": t.hash() });
    for (k, x) in [("Flags", t.flags), ("Sequence", t.sequence), ("DestinationTag", t.tag), ("OfferSequence", t.offer), ("LastLedgerSequence", t.last), ("CancelAfter", t.cancel), ("FinishAfter", t.finish)] { if let Some(x) = x { v[k] = json!(x); } }
    for (k, x) in [("Amount", t.amount), ("Fee", t.fee)] { if let Some(x) = x { v[k] = json!(x.to_string()); } }
    for (k, x) in [("SigningPubKey", &t.key), ("TxnSignature", &t.signature), ("Fulfillment", &t.secret), ("Condition", &t.condition)] { if let Some(x) = x { v[k] = json!(hex::encode_upper(x)); } }
    for (k, x) in [("Owner", t.owner), ("Destination", t.to)] { if let Some(x) = x { v[k] = json!(write_address(&x)); } }
    assert_eq!(Tx::read(&v).as_ref(), Some(t));
    v
}
/// the model's way back from bytes: the fields one after the other
pub fn from_bytes(b: &[u8]) -> Tx {
    let mut t = Tx { kind: u16::from_be_bytes([b[1], b[2]]), ..Default::default() };
    let mut i = 3;
    let n4 = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    while i < b.len() {
        match b[i] {
            0x22 => { t.flags = Some(n4(i + 1)); i += 5; } 0x24 => { t.sequence = Some(n4(i + 1)); i += 5; } 0x2E => { t.tag = Some(n4(i + 1)); i += 5; }
            0x20 => { let v = Some(n4(i + 2)); match b[i + 1] { 25 => t.offer = v, 27 => t.last = v, 36 => t.cancel = v, 37 => t.finish = v, x => panic!("{}", x) } i += 6; }
            c @ (0x61 | 0x68) => { let v = Some(u64::from_be_bytes(b[i + 1..i + 9].try_into().unwrap()) & !(1 << 62)); if c == 0x61 { t.amount = v } else { t.fee = v } i += 9; }
            c @ (0x70 | 0x73 | 0x74) => { let at = if c == 0x70 { i + 2 } else { i + 1 }; let v = Some(b[at + 1..at + 1 + b[at] as usize].to_vec()); match (c, b[i + 1]) { (0x73, _) => t.key = v, (0x74, _) => t.signature = v, (_, 16) => t.secret = v, _ => t.condition = v } i = at + 1 + b[at] as usize; }
            c @ 0x81..=0x83 => { let v: Address = b[i + 2..i + 22].try_into().unwrap(); match c { 0x81 => t.account = v, 0x82 => t.owner = Some(v), _ => t.to = Some(v) } i += 22; }
            x => panic!("field {:x}", x),
        }
    }
    assert_eq!(t.bytes(), b);
    t
}

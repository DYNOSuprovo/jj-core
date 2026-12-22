// A small model of Nimiq's chain that follows the rules of its locks, and answers like one of their nodes. For tests/swap_run.rs and tests/swap_program.rs.
use jj_core::nimiq::{self, write_address, Terms};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Nim { pub height: u64, pub balance: BTreeMap<String, u64>, pub locks: BTreeMap<String, (Terms, u64)>, pub all: Vec<Value>, pub waiting: Vec<Value>, pub name: &'static str, pub off: bool, pub lose: bool }
impl Nim {
    /// reads the whole transaction back from its bytes (as their node does)
    pub fn read(b: &[u8]) -> Option<Value> {
        let n = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().unwrap());
        let (from, to) = (b.get(1..21)?, b.get(23..43)?);
        let len = b[44] as usize;
        let p = 45 + len;
        let (value, fee, start, net, flags) = (n(p), n(p + 8), u32::from_be_bytes(b[p + 16..p + 20].try_into().unwrap()), b[p + 20], b[p + 21]);
        let proof = &b[if b[p + 22] > 127 { p + 24 } else { p + 23 }..];
        let t = nimiq::Tx { sender: from.try_into().unwrap(), sender_type: b[21], recipient: to.try_into().unwrap(), recipient_type: b[43], data: b[45..p].to_vec(), value, fee, start, network: net, flags, proof: proof.to_vec() };
        assert_eq!(t.bytes(), b);
        Some(json!({ "hash": t.hash(), "from": write_address(&t.sender), "fromType": t.sender_type, "to": write_address(&t.recipient), "toType": t.recipient_type, "value": value, "fee": fee, "senderData": "", "recipientData": hex::encode(&t.data), "flags": flags, "validityStartHeight": start, "proof": hex::encode(proof), "networkId": net }))
    }
    pub fn block(&mut self, now: i64) {
        self.height += 1;
        for mut t in std::mem::take(&mut self.waiting) {
            let (from, to, value) = (t["from"].as_str().unwrap().to_string(), t["to"].as_str().unwrap().to_string(), t["value"].as_u64().unwrap());
            let proof = hex::decode(t["proof"].as_str().unwrap()).unwrap();
            let ok = if t["flags"] == 1 {
                let have = self.balance.entry(from).or_default();
                if *have >= value { *have -= value; self.locks.insert(to, (Terms::read(&hex::decode(t["recipientData"].as_str().unwrap()).unwrap()).unwrap(), value)); true } else { false }
            } else {
                let fits = self.locks.get(&from).map_or(false, |(l, v)| *v == value && match proof[0] {
                    0 => l.timeout >= now as u64 && to == write_address(&l.recipient) && nimiq::secret_in(&proof, &l.hash.clone().try_into().unwrap()).is_some(),
                    _ => l.timeout < now as u64 && to == write_address(&l.sender),
                });
                if fits { self.locks.remove(&from); *self.balance.entry(to).or_default() += value; }
                fits
            };
            t["blockNumber"] = json!(self.height);
            t["executionResult"] = json!(ok);
            self.all.push(t);
        }
    }
    pub fn say(&mut self, m: &str, p: &Value) -> Option<Value> {
        if self.off { return None; }
        let a = |i: usize| p[i].as_str().unwrap_or("").to_string();
        Some(match m {
            "getNetworkId" => json!(self.name),
            "getBlockNumber" => json!(self.height),
            "getLatestBlock" => json!({ "batch": self.height.div_ceil(60) }),
            "getBlockByNumber" => json!({ "batch": p[0].as_u64()?.div_ceil(60) }),
            "getTransactionByHash" => self.all.iter().find(|t| t["hash"] == p[0])?.clone(),
            // a lock is listed for the one who paid and for the lock itself, NOT for its recipient (seen on their test network, 17.12.2026)
            "getTransactionsByAddress" => { let x = a(0); let l: Vec<Value> = self.all.iter().rev().filter(|t| t["from"] == x.as_str() || t["to"] == x.as_str()).cloned().collect(); json!(after(&l, p)) }
            "getAccountByAddress" => match self.locks.get(&a(0)) { Some((_, v)) => json!({ "type": "htlc", "balance": v }), None => json!({ "type": "basic", "balance": self.balance.get(&a(0)).copied().unwrap_or(0) }) },
            "sendRawTransaction" => { if self.lose { return None; } let t = Self::read(&hex::decode(a(0)).unwrap())?; if self.all.iter().chain(&self.waiting).any(|x| x["hash"] == t["hash"]) { return None; } let h = t["hash"].clone(); self.waiting.push(t); h }
            _ => panic!("{}", m),
        })
    }
}
/// the entries after the one that is named (p[2]), at most p[1] of them
pub fn after(l: &[Value], p: &Value) -> Vec<Value> { let from = if p[2].is_null() { 0 } else { l.iter().position(|t| t["hash"] == p[2]).map_or(l.len(), |i| i + 1) }; l[from..].iter().take(p[1].as_u64().unwrap() as usize).cloned().collect() }

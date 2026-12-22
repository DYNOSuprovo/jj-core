//! The part of /metrics.json that comes from the whole chain (kinds of transactions, fees, miners, days), as running totals. They follow the tip: a block
//! that joins is added, one that is left in a reorg is taken back, so a request never goes through the chain. Public information, nothing depends on it.
use crate::chain::{full, name_price, Chain};
use crate::services::write_address;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

const DAY: i64 = 86_400_000;
/// "the last 1000 blocks" of the miner count; the other lists are shorter
const RECENT: usize = 1000;
/// this many blocks below them can be taken back without reading them again
const SPARE: usize = 300;

/// what the totals need of one block
#[derive(Clone, Default)]
struct Part { hash: String, height: i64, time: Option<i64>, work: Option<i64>, miner: String, txs: usize, kinds: Vec<(String, i64)>, fee: i64, burned: i64, printed: i64,
    /// what this block paid to the address that found it
    paid: i64 }
impl Part {
    /// `b`: None if the contents cannot be read back; then only what the header says counts
    fn of(z: &Chain, hash: &str, b: Option<&Value>) -> Part {
        let head = &z.blocks[hash];
        let mut p = Part { hash: hash.to_string(), height: head.height_field, time: head.time_(), work: head.work(), ..Part::default() };
        let Some(b) = b else { return p };
        p.miner = b["kazan"].as_str().unwrap_or("").to_string();
        p.paid = full(b["odeme"].get(&p.miner)).unwrap_or(0);
        p.printed = b["odeme"].as_object().map_or(0, |o| o.values().filter_map(|v| full(Some(v))).sum());
        for t in b["txler"].as_array().map(|l| l.as_slice()).unwrap_or(&[]) {
            let kind = t["tur"].as_str().unwrap_or("?");
            p.txs += 1;
            match p.kinds.iter_mut().find(|k| k.0 == kind) { Some(k) => k.1 += 1, None => p.kinds.push((kind.to_string(), 1)) }
            if kind == "para" || kind == "devir" || kind == "isim-niyet" { p.fee += full(t.get("ucret")).unwrap_or(0); }
            if kind == "isim" { p.burned += t["isim"].as_str().filter(|i| !i.is_empty()).map(name_price).unwrap_or(0); }
        }
        p
    }
    fn count(&self, kinds: &[&str]) -> i64 { self.kinds.iter().filter(|(k, _)| kinds.contains(&k.as_str())).map(|k| k.1).sum() }
}

#[derive(Default)]
pub struct Totals {
    kinds: BTreeMap<String, i64>, fee: i64, burned: i64, printed: i64,
    /// blocks per miner; per day: blocks, real transactions, probes, new names
    miners: HashMap<String, i64>, days: BTreeMap<i64, [i64; 4]>,
    /// per miner: what the blocks it found paid to it
    earned: HashMap<String, i64>,
    /// the last blocks up to the one the totals stand at, highest last
    recent: VecDeque<Part>,
    blocks: i64,
}
impl Totals {
    fn add(&mut self, p: &Part, sign: i64) {
        for (k, n) in &p.kinds { let x = self.kinds.entry(k.clone()).or_insert(0); *x += sign * n; if *x == 0 { self.kinds.remove(k); } }
        self.fee += sign * p.fee; self.burned += sign * p.burned; self.printed += sign * p.printed; self.blocks += sign;
        if !p.miner.is_empty() { let x = self.miners.entry(p.miner.clone()).or_insert(0); *x += sign; if *x == 0 { self.miners.remove(&p.miner); self.earned.remove(&p.miner); } else { *self.earned.entry(p.miner.clone()).or_insert(0) += sign * p.paid; } }
        if let Some(t) = p.time {
            let g = t.div_euclid(DAY);
            let d = self.days.entry(g).or_insert([0; 4]);
            for (x, n) in d.iter_mut().zip([1, p.count(&["para", "isim", "devir"]), p.count(&["deneme", crate::probes::KIND]), p.count(&["isim"])]) { *x += sign * n; }
            if d[0] == 0 { self.days.remove(&g); }
        }
    }
    /// Moves the totals to the chain's tip. `b`: a block that was just taken, so that it need not be read again if it is the tip.
    pub fn follow(&mut self, z: &Chain, b: Option<&Value>) {
        let mut at = self.recent.back().map_or(z.root.clone(), |p| p.hash.clone());
        if at == z.tip { return; }
        let (mut up, mut x, mut h) = (Vec::new(), z.tip.clone(), z.height_at(&z.tip));
        while x != at {
            if h > z.height_of(&at).unwrap_or(0) { up.push(x.clone()); x = z.blocks[&x].prev.text(); h -= 1; continue; }
            // `at` is not below the tip: taken back
            let p = match self.recent.pop_back() { Some(p) => p, None => Part::of(z, &at, z.block(&at).as_deref()) };
            at = z.blocks[&at].prev.text();
            self.add(&p, -1);
            if self.recent.is_empty() && at != z.root { self.recent.push_back(Part::of(z, &at, z.block(&at).as_deref())); }
        }
        for hash in up.iter().rev() {
            let p = match b.filter(|b| b["hash"].as_str() == Some(hash)) { Some(b) => Part::of(z, hash, Some(b)), None => Part::of(z, hash, z.block(hash).as_deref()) };
            self.add(&p, 1);
            self.recent.push_back(p);
            if self.recent.len() > RECENT + SPARE { self.recent.pop_front(); }
        }
    }
    /// For the live page of this node (`/live`): the last `most` blocks, newest first, and how many blocks of the chain paid `me`, and how much
    pub fn live(&mut self, z: &Chain, me: &str, most: usize) -> (Vec<Value>, i64, i64) {
        self.follow(z, None);
        let l = self.recent.iter().rev().take(most).map(|p| json!({ "height": p.height, "time": p.time, "paid": (p.miner == me).then_some(p.paid) })).collect();
        (l, self.miners.get(me).copied().unwrap_or(0), self.earned.get(me).copied().unwrap_or(0))
    }
    /// The answer's part, with the totals at the tip
    pub fn json(&mut self, z: &Chain) -> Value {
        self.follow(z, None);
        // after a reorg deeper than SPARE the lists below need blocks that were dropped from `recent`
        while (self.recent.len() as i64) < self.blocks.min(RECENT as i64) {
            let Some(prev) = self.recent.front().map(|p| z.blocks[&p.hash].prev.text()).filter(|p| *p != z.root) else { break };
            self.recent.push_front(Part::of(z, &prev, z.block(&prev).as_deref()));
        }
        let short = |a: &str| write_address(a).map(|j| if j.chars().count() > 20 { format!("{}…{}", j.chars().take(10).collect::<String>(), j.chars().skip(j.chars().count() - 6).collect::<String>()) } else { j }).unwrap_or_default();
        let last = || self.recent.iter().rev();
        let last_miners: HashSet<&str> = last().take(RECENT).map(|p| p.miner.as_str()).filter(|m| !m.is_empty()).collect();
        let times: Vec<i64> = last().filter_map(|p| p.time).take(101).collect();
        let last_blocks: Vec<Value> = last().take(15).map(|p| json!({ "yukseklik": p.height, "zaman": p.time, "kazan": short(&p.miner), "islem": p.txs, "is": p.work })).collect();
        let last_day = self.days.keys().next_back().copied().unwrap_or(0);
        let days: Vec<Value> = (0..14).rev().map(|k| { let g = last_day - k; let v = self.days.get(&g).copied().unwrap_or([0; 4]); json!({ "gun": g * DAY, "blok": v[0], "islem": v[1], "deneme": v[2], "isim": v[3] }) }).collect();
        let interval = if times.len() >= 2 { (times[0] - times[times.len() - 1]) as f64 / (times.len() - 1) as f64 } else { 0.0 };
        let kind = |k: &str| self.kinds.get(k).copied().unwrap_or(0);
        json!({ "islemTurleri": self.kinds, "gercekIslem": kind("para") + kind("isim") + kind("devir"),
            "denemeIslemi": kind("deneme") + kind(crate::probes::KIND), "toplamUcret": self.fee, "yakilan": self.burned, "basilan": self.printed - self.fee,
            "kazanAdres": self.miners.len(), "kazanAdresSon1000": last_miners.len(), "gunler": days, "sonBloklar": last_blocks, "blokAraligi": interval as i64 })
    }
}

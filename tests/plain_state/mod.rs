// The state of a block in the form it had before its maps shared their parts (src/pmap.rs): plain `BTreeMap`s, copied whole for every block. The functions below
// are the ones of src/chain.rs and src/bond.rs from that time, word for word, as the second opinion for tests/state_forms.rs. They are not kept up with later
// rules: a rule added to src/chain.rs has to be added here only if that test is to cover it.
#![allow(clippy::all)]
use jj_core::bond::{Bond, BondRules, BondView, Bonds, Slash};
use jj_core::chain::*;
use jj_core::finality as fin;
use jj_core::probes;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

const SAFE: f64 = 9_007_199_254_740_991.0;
#[derive(Clone, Debug, Default)]
pub struct Plain {
    pub balance: BTreeMap<String, i64>,
    pub seq: BTreeMap<String, i64>,
    pub score: BTreeMap<String, BTreeMap<String, f64>>,
    pub supply: i64,
    pub reward_address: BTreeMap<String, String>,
    pub names: BTreeMap<String, Name>,
    pub height: i64,
    pub prober_score: BTreeMap<String, BTreeMap<String, BTreeMap<String, f64>>>,
    pub probe_lists: BTreeMap<String, probes::ProbeList>,
    pub commits: BTreeMap<(String, String), Commit>,
    pub bonds: PlainBonds,
    pub finality: Option<Arc<fin::ChainFinality>>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlainBonds(pub BTreeMap<String, Bond>);
impl PlainBonds {
    pub fn holds(&self, a: &str) -> bool { self.0.contains_key(a) }
    pub fn is_locked(&self, a: &str) -> bool { self.0.get(a).map_or(false, |b| b.until.is_none()) }
    pub fn bond(&mut self, a: &str, amount: i64, height: i64) -> Result<(), &'static str> {
        if self.holds(a) { return Err("bond-exists"); }
        self.0.insert(a.to_string(), Bond { amount, since: height, until: None });
        Ok(())
    }
    pub fn unbond(&mut self, a: &str, height: i64, rules: &BondRules) -> Result<(), &'static str> {
        let b = self.0.get_mut(a).ok_or("no-bond")?;
        if b.until.is_some() { return Err("bond-unbonding"); }
        b.until = Some(height + rules.unbond_blocks);
        Ok(())
    }
    pub fn slash(&mut self, a: &str, height: i64, rules: &BondRules) -> Option<Slash> {
        let b = self.0.get_mut(a)?;
        let cut = (b.amount * rules.slash_bps + 9_999) / 10_000;
        let reward = cut * rules.reward_bps / 10_000;
        b.amount -= cut;
        b.until.get_or_insert(height + rules.unbond_blocks);
        Some(Slash { burned: cut - reward, reward })
    }
    pub fn release(&mut self, height: i64) -> Vec<(String, i64)> {
        let done: Vec<String> = self.0.iter().filter(|(_, b)| b.until.map_or(false, |u| u <= height)).map(|(a, _)| a.clone()).collect();
        done.into_iter().map(|a| { let b = self.0.remove(&a).unwrap(); (a, b.amount) }).collect()
    }
}
fn full(v: Option<&Value>) -> Option<i64> {
    let x = v?.as_f64()?;
    if x.fract() == 0.0 && x.abs() <= SAFE { Some(x as i64) } else { None }
}
fn text(v: Option<&Value>) -> Option<&str> {
    v.and_then(|x| x.as_str())
}
fn js_key(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) => "null".into(),
        Some(x) => x.to_string(),
    }
}
fn js_valid(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|x| x != 0.0 && !x.is_nan()).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}
fn is_address(s: &str) -> bool {
    s.len() == 88 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn is_name(s: &str) -> bool {
    let b = s.as_bytes();
    let letter = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty() && b.len() <= 32 && letter(b[0]) && letter(b[b.len() - 1]) && b.iter().all(|&c| letter(c) || c == b'-')
}
fn is_salt(s: &str) -> bool { s.len() == 32 && lower_hex(s) }
fn lower_hex(s: &str) -> bool {
    s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn body(t: &Map<String, Value>) -> String {
    let mut g = t.clone();
    g.shift_remove("imza");
    Value::Object(g).to_string()
}
fn sig_ok(t: &Map<String, Value>, address: Option<&str>) -> bool {
    match (address, text(t.get("imza"))) { (Some(a), Some(i)) => sig_valid(a, i, body(t).as_bytes()), _ => false }
}
fn fee_on(d: &Plain, config: &Config) -> bool {
    config.fee_height.map(|b| d.height >= b).unwrap_or(false)
}
fn name_commit_on(d: &Plain, config: &Config) -> bool {
    config.name_commit_height.map(|b| d.height >= b).unwrap_or(false)
}
fn allowed_fields(kind: &str, commit_on: bool, bond_on: bool) -> Option<&'static [&'static str]> {
    Some(match kind {
        "isim" if commit_on => &["tur", "gon", "isim", "sira", "tuz", "imza"],
        "isim-niyet" if commit_on => &["tur", "gon", "ozet", "depozito", "sira", "ucret", "imza"],
        "uye-ol" | "uye-cik" if bond_on => &["tur", "gon", "sira", "ucret", "imza"],
        "para" => &["tur", "gon", "al", "miktar", "ucret", "sira", "imza"],
        "deneme" => &["tur", "gon", "dugum", "is", "basari", "sira", "imza"],
        "bag" => &["tur", "gon", "odul", "sira", "damga", "imza"],
        "isim" => &["tur", "gon", "isim", "sira", "imza"],
        "devir" => &["tur", "gon", "isim", "al", "ucret", "sira", "imza"],
        _ => return None,
    })
}
fn prober_columns(config: &Config, height: i64) -> bool { config.prober_set_height.map(|h| height >= h).unwrap_or(false) }
fn start_score(config: &Config, height: i64) -> f64 { if config.score_height.map(|b| height >= b).unwrap_or(false) { 0.5 } else { 0.7 } }
fn prober_set(config: &Config, height: i64) -> std::collections::BTreeSet<&str> { probers_at(config, height).iter().map(|s| s.as_str()).collect() }
pub fn scores(d: &Plain, config: &Config, work: &str) -> BTreeMap<String, f64> {
    if !prober_columns(config, d.height) { return d.score.get(work).cloned().unwrap_or_default(); }
    median_scores(d, config, work, d.height)
}
fn median_scores(d: &Plain, config: &Config, work: &str, height: i64) -> BTreeMap<String, f64> {
    let (probers, start) = (prober_set(config, height), start_score(config, height));
    d.prober_score.get(work).map(|m| m.iter().filter_map(|(node, columns)| {
        if !probers.iter().any(|q| columns.contains_key(*q)) { return None; }
        let mut v: Vec<f64> = probers.iter().map(|q| columns.get(*q).copied().unwrap_or(start)).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        Some((node.clone(), v[(v.len() - 1) / 2]))
    }).collect()).unwrap_or_default()
}
pub fn begin_block(d: &mut Plain, config: &Config) {
    if !prober_columns(config, d.height) { return; }
    let now = prober_set(config, d.height);
    if !prober_columns(config, d.height - 1) {
        if now.is_empty() { return; }
        for (work, m) in d.score.iter_mut() {
            for (node, p) in std::mem::take(m) {
                let columns = d.prober_score.entry(work.clone()).or_default().entry(node).or_default();
                for q in &now { columns.insert(q.to_string(), p); }
            }
        }
        return;
    }
    let before = prober_set(config, d.height - 1);
    let joined: Vec<&str> = now.difference(&before).copied().collect();
    if joined.is_empty() { return; }
    let works: Vec<String> = d.prober_score.keys().cloned().collect();
    let seeds: Vec<(String, BTreeMap<String, f64>)> = works.into_iter().map(|w| { let e = median_scores(d, config, &w, d.height - 1); (w, e) }).collect();
    for (work, effective) in seeds {
        let m = d.prober_score.get_mut(&work).unwrap();
        for (node, p) in effective {
            let columns = m.get_mut(&node).unwrap();
            for q in &joined { columns.insert(q.to_string(), p); }
        }
    }
}
pub fn end_block(d: &mut Plain, config: &Config) {
    if !prober_columns(config, d.height) { return; }
    let probers = prober_set(config, d.height);
    for m in d.prober_score.values_mut() {
        m.retain(|_, columns| { columns.retain(|q, _| probers.contains(q.as_str())); !columns.is_empty() });
    }
    d.probe_lists.retain(|q, _| probers.contains(q.as_str()));
}
pub fn apply_tx(d: &mut Plain, t: &Value, config: &Config) -> Option<&'static str> {
    let t = match t.as_object() { Some(t) => t, None => return Some("sig") };
    let strict = fee_on(d, config);
    let commit_on = name_commit_on(d, config);
    let bonds = BondRules::at(config, d.height);
    let kind = text(t.get("tur"));
    if probe_records(config, d.height) {
        match kind { Some(probes::KIND) => return apply_record(d, t, config), Some("deneme") => return Some("kind"), _ => {} }
    }
    if strict {
        let permission = match kind.and_then(|k| allowed_fields(k, commit_on, bonds.is_some())) { Some(i) => i, None => return Some("kind") };
        if t.keys().any(|k| !permission.contains(&k.as_str()) && !(k == "ag" && config.network.is_some())) || Value::Object(t.clone()).to_string().encode_utf16().count() > TX_SIZE { return Some("format"); }
    }
    match (config.network.as_deref(), t.get("ag")) {
        (Some(a), Some(v)) => if v.as_str() != Some(a) { return Some("network"); },
        (Some(_), None) => if config.network_sig_height.map(|b| d.height >= b).unwrap_or(false) { return Some("network"); },
        (None, Some(_)) => return Some("network"),
        (None, None) => {}
    }
    let from_ = text(t.get("gon"));
    if !sig_ok(t, from_) { return Some("sig"); }
    let from_ = from_.unwrap().to_string();
    let seq = *d.seq.get(&from_).unwrap_or(&0);
    if t.get("sira").and_then(|v| v.as_f64()) != Some(seq as f64) { return Some("seq"); }
    let at_least = config.min_fee.unwrap_or(MIN_FEE);
    match kind {
        Some("para") => {
            let (amount, fee) = match (full(t.get("miktar")), full(t.get("ucret"))) { (Some(m), Some(u)) if m > 0 && u >= 0 => (m, u), _ => return Some("amount") };
            if strict && !text(t.get("al")).map(is_address).unwrap_or(false) { return Some("recipient"); }
            if strict && fee < at_least { return Some("fee"); }
            if *d.balance.get(&from_).unwrap_or(&0) < amount + fee { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= amount + fee;
            *d.balance.entry(js_key(t.get("al"))).or_insert(0) += amount;
        }
        Some("deneme") => {
            if !probers_at(config, d.height).contains(&from_) { return Some("unauthorized"); }
            let work = match text(t.get("is")) { Some(i) if d.score.contains_key(i) => i.to_string(), _ => return Some("work") };
            if strict && (!text(t.get("dugum")).map(is_address).unwrap_or(false) || !t.get("basari").map(|v| v.is_boolean()).unwrap_or(false)) { return Some("format"); }
            let first_ = start_score(config, d.height);
            let p = if prober_columns(config, d.height) {
                d.prober_score.entry(work).or_default().entry(js_key(t.get("dugum"))).or_default().entry(from_.clone()).or_insert(first_)
            } else {
                d.score.get_mut(&work).unwrap().entry(js_key(t.get("dugum"))).or_insert(first_)
            };
            count_result(p, js_valid(t.get("basari")));
        }
        Some("bag") => {
            let reward = match text(t.get("odul")) { Some(o) if is_address(o) => o.to_string(), _ => return Some("reward") };
            if strict && !(full(t.get("damga")).map(|x| x >= 0).unwrap_or(false) && work_ok(&sha(&body(t)), BIND_BITS as i64)) { return Some("stamp"); }
            d.reward_address.insert(from_.clone(), reward);
        }
        Some("isim") => {
            let name_ = match text(t.get("isim")) { Some(i) if is_name(i) => i.to_string(), _ => return Some("name-format") };
            let log = d.names.get(&name_).cloned();
            let price = name_price(&name_);
            if commit_on { return name_reveal(d, t, config, &from_, seq, name_, log, price); }
            let valid = log.as_ref().map(|k| k.expiry >= d.height).unwrap_or(false);
            if valid && log.as_ref().unwrap().owner != from_ { return Some("name-taken"); }
            if *d.balance.get(&from_).unwrap_or(&0) < price { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= price;
            d.supply -= price;
            let floor_ = if valid { log.unwrap().expiry } else { d.height };
            d.names.insert(name_, Name { owner: from_.clone(), expiry: floor_ + NAME_YEAR, reg: -1, prev_end: -1 });
        }
        Some("devir") => {
            if !config.transfer_height.map(|b| d.height >= b).unwrap_or(false) { return Some("kind"); }
            let (name_, get_json) = match (text(t.get("isim")), text(t.get("al"))) { (Some(i), Some(a)) if is_name(i) && is_address(a) => (i.to_string(), a.to_string()), _ => return Some("format") };
            let fee = match full(t.get("ucret")) { Some(u) if u >= at_least => u, _ => return Some("fee") };
            let log = match d.names.get(&name_) { Some(k) if k.expiry >= d.height && k.owner == from_ => k.clone(), _ => return Some("name-owner") };
            if *d.balance.get(&from_).unwrap_or(&0) < fee { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= fee;
            d.names.insert(name_, Name { owner: get_json, ..log });
        }
        Some("isim-niyet") if commit_on => {
            let hash = match text(t.get("ozet")) { Some(o) if o.len() == 64 && lower_hex(o) => o.to_string(), _ => return Some("format") };
            let deposit = match full(t.get("depozito")) { Some(m) if m >= 0 => m, _ => return Some("amount") };
            let fee = match full(t.get("ucret")) { Some(u) if u >= at_least => u, _ => return Some("fee") };
            let key = (from_.clone(), hash);
            if d.commits.contains_key(&key) { return Some("commit-exists"); }
            let oldest_usable = d.height - config.param("nameCommitMaxAge", d.height);
            let open = d.commits.range((from_.clone(), String::new())..).take_while(|((g, _), _)| *g == from_).filter(|(_, c)| !c.used && c.height >= oldest_usable).count();
            if open as i64 >= config.param("nameCommitsPerSender", d.height) { return Some("too-many-commits"); }
            if *d.balance.get(&from_).unwrap_or(&0) < fee + deposit { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= fee + deposit;
            d.commits.insert(key, Commit { height: d.height, deposit, used: false });
        }
        Some(k @ ("uye-ol" | "uye-cik")) if bonds.is_some() => {
            let rules = bonds.unwrap();
            let fee = match full(t.get("ucret")) { Some(u) if u >= at_least => u, _ => return Some("fee") };
            let have = *d.balance.get(&from_).unwrap_or(&0);
            let height = d.height;
            let cost = if k == "uye-ol" {
                if d.finality.as_ref().map_or(false, |f| f.branch.excluded().contains(&from_)) { return Some("bond-excluded"); }
                if d.bonds.holds(&from_) { return Some("bond-exists"); }
                if have < rules.amount + fee { return Some("balance"); }
                if let Err(e) = d.bonds.bond(&from_, rules.amount, height) { return Some(e); }
                rules.amount + fee
            } else {
                if have < fee { return Some("balance"); }
                if let Err(e) = d.bonds.unbond(&from_, height, &rules) { return Some(e); }
                fee
            };
            *d.balance.entry(from_.clone()).or_insert(0) -= cost;
        }
        _ => return Some("kind"),
    }
    d.seq.insert(from_, seq + 1);
    None
}
fn count_result(p: &mut f64, good: bool) { *p = *p * 0.9 + if good { 0.1 } else { 0.0 }; }
fn apply_record(d: &mut Plain, t: &Map<String, Value>, config: &Config) -> Option<&'static str> {
    let nodes_max = config.param("proberNodesMax", d.height);
    let r = match probes::parse(t, config.network.is_some(), probes::size_limit(nodes_max)) { Some(r) => r, None => return Some("format") };
    if r.network != config.network.as_deref() { return Some("network"); }
    if !probers_at(config, d.height).iter().any(|p| p == r.from) { return Some("unauthorized"); }
    if !sig_ok(t, Some(r.from)) { return Some("sig"); }
    if r.seq != *d.seq.get(r.from).unwrap_or(&0) { return Some("seq"); }
    let mut list = d.probe_lists.get(r.from).cloned().unwrap_or_default();
    if list.last == d.height { return Some("probe-twice"); }
    if r.numbered.len() > list.nodes.len() || list.digest() != r.list || list.nodes.iter().any(|x| r.new.binary_search_by(|n| n.0.cmp(&*x.node)).is_ok()) { return Some("probe-list"); }
    if !r.new.is_empty() && (list.nodes.len() + r.new.len()) as i64 > nodes_max { return Some("probe-full"); }
    let results: Vec<(Arc<str>, u8)> = r.numbered.iter().enumerate().filter(|(_, b)| **b != 0).map(|(i, b)| (list.nodes[i].node.clone(), *b)).chain(r.new.iter().map(|(n, b)| (Arc::from(*n), *b))).collect();
    (list.last, list.records) = (d.height, list.records + 1);
    if list.records == 1 { list.first = d.height; }
    let (nodes, record) = (Arc::make_mut(&mut list.nodes), list.records);
    for (i, _) in r.numbered.iter().enumerate().filter(|(_, b)| **b != 0) { (nodes[i].height, nodes[i].record) = (d.height, record); }
    nodes.extend(results[results.len() - r.new.len()..].iter().map(|(n, _)| probes::Seen { node: n.clone(), height: d.height, record }));
    let first_ = start_score(config, d.height);
    for (w, work) in probes::WORKS.into_iter().enumerate() {
        for (node, good) in results.iter().filter_map(|(n, b)| probes::result(*b, w).map(|g| (n, g))) {
            let columns = d.prober_score.entry(work.to_string()).or_default();
            if !columns.contains_key(&**node) { columns.insert(node.to_string(), BTreeMap::new()); }
            count_result(columns.get_mut(&**node).unwrap().entry(r.from.to_string()).or_insert(first_), good);
        }
    }
    let (idle, rounds) = (config.param("proberNodeIdle", d.height), config.param("proberNodeIdleRounds", d.height));
    let (gone, rest) = (list.give_up(idle, rounds), list.give_up_the_rest(idle, rounds));
    for m in d.prober_score.values_mut() {
        for node in &gone { if let Some(c) = m.get_mut(&**node) { c.remove(r.from); if c.is_empty() { m.remove(&**node); } } }
    }
    if rest {
        let listed: HashSet<&str> = list.nodes.iter().map(|x| &*x.node).collect();
        for m in d.prober_score.values_mut() { m.retain(|node, c| { if !listed.contains(node.as_str()) { c.remove(r.from); } !c.is_empty() }); }
    }
    d.probe_lists.insert(r.from.to_string(), list);
    d.seq.insert(r.from.to_string(), r.seq + 1);
    None
}
fn name_reveal(d: &mut Plain, t: &Map<String, Value>, config: &Config, from_: &str, seq: i64, name_: String, log: Option<Name>, price: i64) -> Option<&'static str> {
    let h = d.height;
    let taken = log.as_ref().map(|k| name_taken(k, config, h)).unwrap_or(false);
    let mine = taken && log.as_ref().unwrap().owner == from_;
    if mine && !t.contains_key("tuz") {
        if *d.balance.get(from_).unwrap_or(&0) < price { return Some("balance"); }
        *d.balance.entry(from_.to_string()).or_insert(0) -= price;
        d.supply -= price;
        let k = log.unwrap();
        d.names.insert(name_, Name { expiry: k.expiry + NAME_YEAR, ..k });
        d.seq.insert(from_.to_string(), seq + 1);
        return None;
    }
    let salt = match t.get("tuz") { None => return Some("name-commit"), Some(v) => match v.as_str() { Some(s) if is_salt(s) => s, _ => return Some("format") } };
    let key = (from_.to_string(), name_commit_hash(&name_, salt, from_));
    let ages = config.param("nameCommitMinAge", h)..=config.param("nameCommitMaxAge", h);
    let (c, deposit) = match d.commits.get(&key) { Some(x) if !x.used && ages.contains(&(h - x.height)) => (x.height, x.deposit), _ => return Some("name-commit") };
    let least = min_name_deposit(price, config.param("nameDepositBps", h));
    if taken && !mine {
        let k = log.as_ref().unwrap();
        let lost_race = k.prev_end < c && c < k.reg && deposit >= least;
        if lost_race { *d.balance.entry(from_.to_string()).or_insert(0) += deposit; } else { d.supply -= deposit; }
    } else if !taken && !name_free_at(log.as_ref(), config, c, h) {
        d.supply -= deposit;
    } else {
        if !taken && deposit < least { return Some("deposit-low"); }
        if *d.balance.get(from_).unwrap_or(&0) + deposit < price { return Some("balance"); }
        *d.balance.entry(from_.to_string()).or_insert(0) += deposit - price;
        d.supply -= price;
        let record = match log {
            Some(k) if taken => Name { expiry: k.expiry + NAME_YEAR, ..k },
            previous => Name { owner: from_.to_string(), expiry: h + NAME_YEAR, reg: h, prev_end: previous.map(|k| name_end(&k, config, h)).unwrap_or(-1) },
        };
        d.names.insert(name_, record);
    }
    let x = d.commits.get_mut(&key).unwrap();
    x.used = true;
    x.deposit = 0;
    d.seq.insert(from_.to_string(), seq + 1);
    None
}
fn name_commit_block_end(d: &mut Plain, max_age: i64) {
    let h = d.height;
    let mut burned = 0i64;
    d.commits.retain(|_, c| { let keep = h - c.height <= max_age; if !keep { burned += c.deposit; } keep });
    d.supply -= burned;
}
fn bond_block_end(d: &mut Plain, rules: &BondRules, evidence: &[fin::Evidence], miner: &str) {
    for e in evidence {
        if let Some(s) = d.bonds.slash(e.voter(), d.height, rules) {
            d.supply -= s.burned;
            if s.reward > 0 { *d.balance.entry(miner.to_string()).or_insert(0) += s.reward; }
        }
    }
    for (a, m) in d.bonds.release(d.height) { *d.balance.entry(a).or_insert(0) += m; }
}
pub fn payouts_sorted(d: &Plain, config: &Config, height_field: i64, miner: &str, fees: i64) -> Vec<(String, i64)> {
    fn add(paid: &mut Vec<(String, i64)>, to: &str, m: i64) {
        match paid.iter_mut().find(|(k, _)| k == to) { Some(x) => x.1 += m, None => paid.push((to.to_string(), m)) }
    }
    let total = reward(height_field);
    let mut paid: Vec<(String, i64)> = Vec::new();
    let mut given = 0f64;
    for (work, per_ten_thousand) in SHARE {
        let quota: Vec<(String, f64)> = scores(d, config, work).into_iter().filter(|(_, p)| *p >= THRESHOLD).collect();
        let p_sum = quota.iter().fold(0f64, |s, (_, p)| s + p);
        let pool = (total * per_ten_thousand / 10000.0).floor();
        if p_sum == 0.0 { continue; }
        for (address, p) in quota {
            let m = (pool * p / p_sum).floor();
            if m != 0.0 {
                let to = d.reward_address.get(&address).filter(|s| !s.is_empty()).unwrap_or(&address);
                add(&mut paid, to, m as i64);
                given += m;
            }
        }
    }
    add(&mut paid, miner, (total - given) as i64 + fees);
    paid
}
fn compute_payouts(d: &Plain, config: &Config, height_field: i64, miner: &str, fees: i64) -> BTreeMap<String, i64> {
    payouts_sorted(d, config, height_field, miner, fees).into_iter().collect()
}
pub fn tx_name(r: &'static str) -> &'static str {
    match r {
        "sig" => "tx-sig", "kind" => "tx-kind", "format" => "tx-format", "seq" => "tx-seq", "amount" => "tx-amount", "recipient" => "tx-recipient", "fee" => "tx-fee", "balance" => "tx-balance",
        "unauthorized" => "tx-auth", "work" => "tx-work", "reward" => "tx-reward", "stamp" => "tx-stamp", "name-format" => "tx-name-format", "name-taken" => "tx-name-taken", "name-owner" => "tx-name-owner",
        "name-commit" => "tx-name-commit", "commit-exists" => "tx-commit-exists", "too-many-commits" => "tx-too-many-commits", "deposit-low" => "tx-deposit-low",
        "probe-twice" => "tx-probe-twice", "probe-list" => "tx-probe-list", "probe-full" => "tx-probe-full",
        "bond-exists" => "tx-bond-exists", "bond-excluded" => "tx-bond-excluded", "no-bond" => "tx-no-bond", "bond-unbonding" => "tx-bond-unbonding",
        _ => "tx",
    }
}

fn candidates(d: &Plain, config: &Config) -> fin::MemberSet {
    let bonded = d.finality.as_ref().map_or(false, |f| f.sets.bonded_from.is_some());
    fin::MemberSet(scores(d, config, "mesaj").into_iter().filter(|(a, p)| *p >= THRESHOLD && (!bonded || d.bonds.is_locked(a))).map(|(a, _)| a).collect())
}
impl Plain {
    /// a copy of a state in today's form
    pub fn of(d: &State) -> Plain {
        fn map<V: Clone>(m: &jj_core::pmap::PMap<str, V>) -> BTreeMap<String, V> { m.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
        Plain { balance: map(&d.balance), seq: map(&d.seq), score: d.score.iter().map(|(w, m)| (w.to_string(), map(m))).collect(), supply: d.supply, reward_address: map(&d.reward_address), names: map(&d.names),
            height: d.height, prober_score: d.prober_score.iter().map(|(w, m)| (w.to_string(), m.iter().map(|(n, c)| (n.to_string(), map(c))).collect())).collect(), probe_lists: map(&d.probe_lists),
            commits: d.commits.iter().map(|(k, v)| (k.clone(), v.clone())).collect(), bonds: PlainBonds(map(&d.bonds.0)), finality: d.finality.clone() }
    }
    /// The state after `b`, as `Chain::add_block` computed it. The block is in `z` already if `z` took it (the finality data needs to see it there; the
    /// refusals that come before the finality records do not).
    pub fn after(&self, z: &Chain, b: &Value) -> Result<Plain, &'static str> {
        let (config, height, hash) = (&z.config, self.height + 1, b["hash"].as_str().unwrap());
        let mut d = self.clone();
        d.height = height;
        begin_block(&mut d, config);
        let mut fees = 0i64;
        for t in b["txler"].as_array().unwrap() {
            if let Some(r) = apply_tx(&mut d, t, config) { return Err(tx_name(r)); }
            fees += tx_fee(t);
        }
        end_block(&mut d, config);
        let miner = js_key(b.get("kazan"));
        let correct = compute_payouts(self, config, height, &miner, fees);
        let written: Option<BTreeMap<String, i64>> = b.get("odeme").and_then(|o| o.as_object()).map(|o| o.iter().filter_map(|(k, v)| full(Some(v)).map(|m| (k.clone(), m))).collect());
        if written.as_ref() != Some(&correct) { return Err("payouts"); }
        let mut printing = 0i64;
        for (a, m) in &correct { *d.balance.entry(a.clone()).or_insert(0) += m; printing += m; }
        d.supply += printing - fees;
        if name_commit_on(&d, config) { name_commit_block_end(&mut d, config.param("nameCommitMaxAge", height)); }
        let (votes, evidence) = match b.get(fin::RECORDS_FIELD) { Some(v) if config.v2_on(height) => fin::parse_records(v)?, _ => Default::default() };
        d.finality = None;
        if let (Some(_), Some((start, start_hash))) = (config.finality_v2_height, config.finality_v2_start.as_ref()) {
            if height == *start && hash == start_hash { d.finality = Some(Arc::new(fin::ChainFinality::start(&z.root, fin::Checkpoint::new(height, hash), candidates(&d, config)))); }
            else if let Some(parent) = self.finality.as_ref().filter(|_| height > *start) {
                let form = |b: &PlainBonds| Bonds(b.0.iter().map(|(k, v)| (k.as_str(), v.clone())).collect());
                let (before, after) = (form(&self.bonds), form(&d.bonds));
                let bonds = BondRules::at(config, height).map(|rules| BondView { rules, before: &before, after: &after });
                d.finality = Some(Arc::new(parent.extend_with_bonds(z, &fin::Checkpoint::new(height, hash), &votes, &evidence, &fin::Rules::at(config, height), &candidates(self, config), &candidates(&d, config), bonds.as_ref())?));
            }
        }
        if let Some(r) = BondRules::at(config, height) { bond_block_end(&mut d, &r, &evidence, &miner); }
        Ok(d)
    }
    /// Is `d` the same state, entry by entry, scores by their bits? The first difference otherwise. The finality data only if asked for.
    pub fn differs(&self, d: &State, with_finality: bool) -> Option<String> {
        fn bits(m: &BTreeMap<String, f64>) -> Vec<(&str, u64)> { m.iter().map(|(k, p)| (k.as_str(), p.to_bits())).collect() }
        fn bits_(m: &jj_core::pmap::PMap<str, f64>) -> Vec<(&str, u64)> { m.iter().map(|(k, p)| (k, p.to_bits())).collect() }
        fn same<V: PartialEq + Clone>(a: &BTreeMap<String, V>, b: &jj_core::pmap::PMap<str, V>) -> bool { a.len() == b.len() && a.iter().map(|(k, v)| (k.as_str(), v)).eq(b.iter()) }
        let part = |same: bool, what: &str| (!same).then(|| what.to_string());
        let scores = |a: &BTreeMap<String, BTreeMap<String, f64>>, b: &jj_core::pmap::PMap<str, jj_core::pmap::PMap<str, f64>>| a.len() == b.len() && a.iter().zip(b).all(|((n, c), (m, e))| n == m && bits(c) == bits_(e));
        part((self.height, self.supply) == (d.height, d.supply), "height or supply")
            .or_else(|| part(same(&self.balance, &d.balance), "balance")).or_else(|| part(same(&self.seq, &d.seq), "seq"))
            .or_else(|| part(same(&self.reward_address, &d.reward_address), "reward_address")).or_else(|| part(same(&self.names, &d.names), "names"))
            .or_else(|| part(scores(&self.score, &d.score), "score"))
            .or_else(|| part(self.prober_score.len() == d.prober_score.len() && self.prober_score.iter().zip(&d.prober_score).all(|((w, a), (v, b))| w == v && scores(a, b)), "prober_score"))
            .or_else(|| part(same(&self.probe_lists, &d.probe_lists), "probe_lists"))
            .or_else(|| part(self.commits.len() == d.commits.len() && self.commits.iter().eq(&d.commits), "commits")).or_else(|| part(same(&self.bonds.0, &d.bonds.0), "bonds"))
            .or_else(|| part(!with_finality || match (&self.finality, &d.finality) { (None, None) => true, (Some(a), Some(b)) => Arc::ptr_eq(a, b) || finality(a) == finality(b), _ => false }, "finality"))
    }
}
/// everything the finality data says, as text
fn finality(f: &fin::ChainFinality) -> String {
    let b = &f.branch;
    format!("{:?}", (&b.start, &b.tip, b.justified(), b.finals(), b.marks(), b.tally(), (b.excluded(), b.last_votes(), b.last_finality_block(), &b.first_escape), (&f.sets.start_height, &f.sets.init, &f.sets.sets, &f.sets.bonded_from)))
}

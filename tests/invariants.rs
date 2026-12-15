// Chain invariants, property style (TEST-PLAN.md section 3f), without new dependencies: a seeded xorshift PRNG drives ~200 blocks of
// random transfers, name registrations, name transfers and node probes (so blocks pay node shares too), with occasional competing forks
// (some win and reorganize the chain, some tie and lose; fork blocks often spend the same sequence number differently = double spends).
// Main-chain blocks are built by the honest builder (add_tx -> candidate -> add_block); fork blocks are built by hand from txs valid on
// the fork. After every block, for that block's state and for the tip, from the block list alone (an independent replay):
//   supply == sum of balances; supply + burned name prices == minted rewards; no negative balance;
//   per account, the included txs' sira run 0, 1, 2, ... and the state's seq equals the count;
//   every block: sum of payouts == subsidy + fees of its txs;
//   balances and name owners equal an independent ledger replayed from the blocks.
// At the end the same checks run on every stored state (all branches). Runs in about a second in release.
// Run: cargo test --release --test invariants
use jj_core::chain::{apply_tx, find_work, name_price, payouts_sorted, reward, tx_fee, Chain, Config, MIN_FEE, NAME_YEAR, SHARE};
use jj_core::wallet::{account_from_seed, name_tx, transfer_tx, transfer_tx_, Account};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const DIFF: i64 = 1;
const BLOCKS: usize = 200;
const NAMES: [&str; 8] = ["alfa", "beta", "gama", "dlta", "echo1", "kilo", "lima2", "mike"];

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }

/// xorshift64* (Vigna); fixed seed, so every run is the same sequence
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { let mut x = self.0; x ^= x >> 12; x ^= x << 25; x ^= x >> 27; self.0 = x; x.wrapping_mul(0x2545_F491_4F6C_DD1D) }
    fn below(&mut self, n: u64) -> u64 { self.next() % n.max(1) }
    fn chance(&mut self, percent: u64) -> bool { self.below(100) < percent }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T { &v[self.below(v.len() as u64) as usize] }
}

fn block_on(z: &Chain, parent: &str, miner: &str, txs: Vec<Value>) -> Value {
    let height = z.height_at(parent) + 1;
    let fees: i64 = txs.iter().map(tx_fee).sum();
    let payouts: Map<String, Value> = payouts_sorted(&z.states[parent], &z.config, height, miner, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": txs, "odeme": Value::Object(payouts), "nonce": 0 });
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}
/// next sequence number for `a` given the queue (call after refresh(): then every queued tx is valid in order)
fn next_seq(z: &Chain, a: &str) -> i64 { z.state().seq.get(a).copied().unwrap_or(0) + z.pending.iter().filter(|t| t["gon"] == a).count() as i64 }
/// makes the queue drop txs that are no longer valid on the current tip (add_tx rebuilds its state when the tip changed)
fn refresh(z: &mut Chain) { assert_eq!(z.add_tx(&Value::Null), Some("sig")); }
fn txs_of(b: &Value) -> &[Value] { b["txler"].as_array().map(|v| v.as_slice()).unwrap_or(&[]) }

#[derive(Default, Debug)]
struct Seen { reorgs: usize, ties: usize, rejected: usize }

/// All invariants for the state stored at block `at`, checked against an independent replay of the blocks from the root to `at`.
fn check(z: &Chain, at: &str) {
    let d = &z.states[at];
    let mut path = z.path_(at);
    path.reverse();
    assert_eq!(path.len() as i64, d.height, "state height = number of blocks");
    let (mut minted, mut burned) = (0i64, 0i64);
    let mut seq: BTreeMap<String, i64> = BTreeMap::new();
    let mut ledger: BTreeMap<String, i64> = BTreeMap::new();
    let mut owners: BTreeMap<String, (String, i64)> = BTreeMap::new();
    for (i, h) in path.iter().enumerate() {
        let (b, value) = (&z.blocks[h], z.block(h).unwrap());
        let height = i as i64 + 1;
        assert_eq!(b.height_field, height);
        let subsidy = reward(height) as i64;
        minted += subsidy;
        let mut fees = 0i64;
        for t in txs_of(&value) {
            let from = t["gon"].as_str().unwrap().to_string();
            let n = seq.entry(from.clone()).or_insert(0);
            assert_eq!(t["sira"].as_i64(), Some(*n), "height {height}: sira of {from} must be the next number");
            *n += 1;
            fees += tx_fee(t);
            match t["tur"].as_str().unwrap() {
                "para" => {
                    let (m, u) = (t["miktar"].as_i64().unwrap(), t["ucret"].as_i64().unwrap());
                    *ledger.entry(from).or_insert(0) -= m + u;
                    *ledger.entry(t["al"].as_str().unwrap().to_string()).or_insert(0) += m;
                }
                "isim" => {
                    let name = t["isim"].as_str().unwrap().to_string();
                    let price = name_price(&name);
                    burned += price;
                    *ledger.entry(from.clone()).or_insert(0) -= price;
                    let expiry = match owners.get(&name) {
                        Some((o, e)) if *e >= height => { assert_eq!(o, &from, "height {height}: a live name was registered by someone else"); e + NAME_YEAR }
                        _ => height + NAME_YEAR,
                    };
                    owners.insert(name, (from, expiry));
                }
                "devir" => {
                    let name = t["isim"].as_str().unwrap().to_string();
                    *ledger.entry(from.clone()).or_insert(0) -= t["ucret"].as_i64().unwrap();
                    let (o, e) = owners[&name].clone();
                    assert!(o == from && e >= height, "height {height}: name {name} transferred by a non-owner");
                    owners.insert(name, (t["al"].as_str().unwrap().to_string(), e));
                }
                "deneme" => {}
                other => panic!("unexpected tx kind {other}"),
            }
        }
        let paid = value["odeme"].as_object().unwrap();
        assert_eq!(paid.values().map(|v| v.as_i64().unwrap()).sum::<i64>(), subsidy + fees, "height {height}: payouts = subsidy + fees");
        for (k, v) in paid { *ledger.entry(k.clone()).or_insert(0) += v.as_i64().unwrap(); }
        assert!(ledger.values().all(|&x| x >= 0), "height {height}: negative balance in the replay");
    }
    let sum: i64 = d.balance.values().sum();
    assert_eq!(d.supply, sum, "height {}: supply = sum of balances", d.height);
    assert_eq!(d.supply + burned, minted, "height {}: supply + burned = minted", d.height);
    assert!(d.balance.values().all(|&x| x >= 0), "height {}: negative balance", d.height);
    let state_seq: BTreeMap<String, i64> = d.seq.iter().filter(|x| *x.1 != 0).map(|(k, v)| (k.to_string(), *v)).collect();
    assert_eq!(state_seq, seq, "height {}: seq = number of included txs per sender", d.height);
    let balances: BTreeMap<&str, i64> = d.balance.iter().filter(|x| *x.1 != 0).map(|(k, v)| (k, *v)).collect();
    assert_eq!(balances, ledger.iter().filter(|x| *x.1 != 0).map(|(k, v)| (k.as_str(), *v)).collect(), "height {}: balances = independent replay", d.height);
    let names: BTreeMap<String, (String, i64)> = d.names.iter().map(|(k, n)| (k.to_string(), (n.owner.clone(), n.expiry))).collect();
    assert_eq!(names, owners, "height {}: names = independent replay", d.height);
}

/// a few random txs offered to the queue; rejections must be ones the generator can cause honestly
fn offer_random_txs(z: &mut Chain, users: &[Account], outsiders: &[String], prober: &Account, rng: &mut Rng, seen: &mut Seen) {
    for _ in 0..rng.below(6) {
        let a = rng.pick(users);
        let to = if rng.chance(15) { rng.pick(outsiders).clone() } else { rng.pick(users).address.clone() };
        let seq = next_seq(z, &a.address);
        let tx = match rng.below(10) {
            0..=4 => {
                let bal = z.state().balance.get(&a.address).copied().unwrap_or(0);
                let amount = 1 + rng.below((bal / 3).max(1) as u64) as i64;
                transfer_tx_(a, &to, amount, MIN_FEE * (1 + rng.below(5) as i64), seq, None)
            }
            5 | 6 => name_tx(a, *rng.pick(&NAMES[..]), seq, None),
            7 => {
                let d = z.state();
                let mine: Vec<String> = d.names.iter().filter(|(_, n)| n.owner == a.address && n.expiry > d.height).map(|(k, _)| k.to_string()).collect();
                if mine.is_empty() { continue; }
                let name = rng.pick(&mine).clone();
                transfer_tx(a, &name, &rng.pick(users).address, MIN_FEE, seq, None)
            }
            _ => {
                let node = rng.pick(users).address.clone();
                let kind = rng.pick(&SHARE).0;
                let ok = rng.chance(70);
                prober.signed(vec![("tur", json!("deneme")), ("gon", json!(prober.address)), ("dugum", json!(node)), ("is", json!(kind)), ("basari", json!(ok)), ("sira", json!(next_seq(z, &prober.address)))])
            }
        };
        if let Some(e) = z.add_tx(&tx) {
            assert!(["balance", "name-taken", "name-owner"].contains(&e), "unexpected rejection {e} of {tx}");
            seen.rejected += 1;
        }
    }
}

/// A competing fork from `depth` blocks below the tip: depth + 1 blocks (wins) or depth blocks (ties, stays a side branch).
/// Fork blocks carry txs valid on the fork, often reusing sequence numbers already spent on the main chain.
fn fork(z: &mut Chain, users: &[Account], rng: &mut Rng, seen: &mut Seen) {
    let tip = z.tip.clone();
    let tip_height = z.height_at(&tip);
    let depth = (1 + rng.below(3) as i64).min(tip_height);
    let path = z.path_(&tip);
    let base = if (depth as usize) < path.len() { path[depth as usize].clone() } else { z.root.clone() };
    let wins = rng.chance(70);
    let len = if wins { depth + 1 } else { depth };
    let mut parent = base;
    for _ in 0..len {
        let mut s = (*z.states[&parent]).clone();
        s.height = z.height_at(&parent) + 1;
        let mut txs = Vec::new();
        for _ in 0..rng.below(4) {
            let a = rng.pick(users);
            let seq = s.seq.get(&a.address).copied().unwrap_or(0);
            let bal = s.balance.get(&a.address).copied().unwrap_or(0);
            let t = if rng.chance(20) { name_tx(a, *rng.pick(&NAMES[..]), seq, None) } else {
                if bal < 2 * MIN_FEE { continue; }
                transfer_tx_(a, &rng.pick(users).address, 1 + rng.below((bal / 2) as u64) as i64, MIN_FEE, seq, None)
            };
            if apply_tx(&mut s, &t, &z.config).is_none() { txs.push(t); }
        }
        let miner = rng.pick(users).address.clone();
        let b = block_on(z, &parent, &miner, txs);
        z.add_block(&b, i64::MAX).expect("fork block must be valid");
        parent = b["hash"].as_str().unwrap().to_string();
        check(z, &parent);
    }
    if wins {
        assert_eq!(z.tip, parent, "the longer (heavier) fork becomes the tip");
        seen.reorgs += 1;
    } else {
        assert_eq!(z.tip, tip, "an equally heavy fork does not replace the first seen tip");
        seen.ties += 1;
    }
    check(z, &z.tip.clone());
}

#[test]
fn random_blocks_keep_all_invariants() {
    let users: Vec<Account> = (1..=6).map(acct).collect();
    let prober = acct(7);
    let outsiders: Vec<String> = (40..44).map(|n| acct(n).address).collect();
    let mut z = Chain::new_(Config::from_rules(&json!({ "feeHeight": 1, "transferHeight": 1, "probers": [prober.address] }), DIFF));
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    let mut seen = Seen::default();
    for _ in 0..BLOCKS {
        refresh(&mut z);
        // no queued tx is already on the main chain
        let on_chain: std::collections::HashSet<String> = z.path_(&z.tip).iter().flat_map(|h| txs_of(&z.block(h).unwrap()).iter().map(|t| t["imza"].to_string()).collect::<Vec<_>>()).collect();
        assert!(z.pending.iter().all(|t| !on_chain.contains(&t["imza"].to_string())), "a mined tx is still queued");
        offer_random_txs(&mut z, &users, &outsiders, &prober, &mut rng, &mut seen);
        if z.height_at(&z.tip) >= 4 && rng.chance(10) { fork(&mut z, &users, &mut rng, &mut seen); refresh(&mut z); }
        let miner = rng.pick(&users).address.clone();
        let (mut b, work) = z.candidate(&miner, 200, 0);
        find_work(&mut b, work, DIFF, 0, u64::MAX).expect("pow");
        let parent = z.tip.clone();
        z.add_block(&b, i64::MAX).expect("the honest candidate must be valid");
        let h = b["hash"].as_str().unwrap().to_string();
        assert_eq!(z.blocks[&h].prev.text(), parent);
        assert_eq!(z.tip, h, "a block on the tip extends it");
        check(&z, &h);
    }
    let mut all: Vec<String> = z.states.keys().filter(|h| **h != z.root).cloned().collect();
    all.sort();
    for h in &all { check(&z, h); }

    // the run was not vacuous
    let path = z.path_(&z.tip);
    let kinds = |k: &str| path.iter().map(|h| txs_of(&z.block(h).unwrap()).iter().filter(|t| t["tur"] == k).count()).sum::<usize>();
    let shared = path.iter().filter(|h| z.block(*h).unwrap()["odeme"].as_object().unwrap().len() > 1).count();
    eprintln!("blocks {}, stored states {}, {:?} (queue rejections {}), para {}, isim {}, devir {}, deneme {}, blocks paying nodes {}",
        z.height_at(&z.tip), all.len(), seen, seen.rejected, kinds("para"), kinds("isim"), kinds("devir"), kinds("deneme"), shared);
    assert!(z.height_at(&z.tip) >= BLOCKS as i64);
    assert!(seen.reorgs >= 2 && seen.ties >= 1, "{seen:?}");
    assert!(kinds("para") >= 50 && kinds("isim") >= 2 && kinds("devir") >= 1 && kinds("deneme") >= 5, "too few txs of some kind");
    assert!(shared >= 10, "node shares were paid in only {shared} blocks");
}

// Timestamp games (DESIGN-GAPS 3f): how far can a miner move the difficulty with the timestamps it writes, under each time rule?
// Run: cargo test --release --test time_games -- --nocapture        (prints the measured numbers)
//
// Rules measured (chain.rs add_block / next_work; nothing here changes them):
//   untimed rule  (below timedHeight): blocks carry no time; the work is the fixed `zorluk`, and a block with `zaman` is "rules".
//   timed rule, before timeHeight: zaman > parent's zaman, zaman <= now + FUTURE_LIMIT (2 h).
//   timed rule, from timeHeight on: zaman > parent's zaman, zaman <= now + futureLimit (FUTURE_TIGHT, 3 min, by default).
//   next_work: total work of the last 20 blocks x 60 s / their time span, the span clamped to [1/4, 4] x 20 min.
//
// Model: the whole network has a fixed hash rate; the work of a block takes work / rate of real time (expected value, no luck),
// so the equilibrium work is rate x 60 s. A share p of the blocks is mined by the attacker (spread evenly), the rest by honest
// miners who write max(clock, parent + 1 ms). The attacker writes either clock + the future limit (push ahead) or parent + 1 ms
// (lag). Every timestamp is clamped into what add_block accepts; `timestamps_at_the_limits_are_accepted` checks those edges on
// real blocks. 3000 blocks per run, work relative to the equilibrium.
//
// Measured (3000 blocks; `measurement_table` prints them; same numbers in PROTOCOL.md "Timestamp games"):
//   untimed rule: no drift at all (no time field).
//   push ahead, 3 min limit (from timeHeight on), any share p from 0.1 to 1: the work dips once to 0.853..0.868 of the
//     equilibrium (the 20-block window seems to span 23 min instead of 20), never rises above 1.015, and returns to 1.000.
//     The chain's clock runs at most 3 min ahead of real time; long-run rate at most 1.0009 of the target, i.e. the 3 min
//     are gained once (at most 3 extra blocks), never again.
//   push ahead, 2 h limit (before timeHeight), any p: the work falls to 0.050 (the 2 h jump stays in the sliding window for 20
//     blocks and each clamped step compounds), overshoots to at most 2.25 (p = 0.1) while honest blocks are held at
//     parent + 1 ms, and returns to 1.000. Gain: the 2 h lead once (rate at most 1.006 over 3000 blocks). This is why
//     timeHeight tightened the limit to 3 min.
//   lag (parent + 1 ms), either limit: the span is newest minus oldest, so lagging only hides the attacker's own intervals.
//     p <= 0.5: work at most 1.053 (= 20/19); p = 0.75: 1.186; p = 0.9: 2.091, then a dip to 0.881 when an honest block
//     restores the span. The rate never exceeds the target (lagging slows the chain). Only if EVERY miner lags (p = 1) does the
//     work grow without bound (x4 per step at the span clamp) and the chain stalls; one honest block ends it. That needs all
//     miners to slow themselves down; it is not a gain for anyone.
use jj_core::chain::{block_hash, payouts_sorted, work_enough, Block, Chain, Config, State, FUTURE_LIMIT, FUTURE_TIGHT};
use jj_core::wallet::account_from_seed;
use serde_json::{json, Map, Value};

const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;
const RATE: f64 = 10.0;          // hashes per ms (any value: results are relative to the equilibrium)
const BLOCKS: usize = 3000;

#[derive(Clone, Copy, Debug)]
enum Attack { PushAhead, Lag }
#[derive(Debug)]
struct Run { lowest: f64, highest: f64, last: f64, rate: f64, max_lead_ms: i64 }

fn synth(z: &mut Chain, parent: &str, time: i64, work: i64) -> String {
    let height = z.height_[parent] + 1;
    let h = format!("synthetic-{}-{}", height, z.blocks.len());
    z.blocks.insert(h.clone(), Block { value: Value::Null, height_field: height, prev: parent.to_string(), time_: Some(time), work: Some(work) });
    z.height_.insert(h.clone(), height);
    h
}
/// p: the attacker's share of blocks; ahead: the future limit of the rule
fn run(p: f64, attack: Attack, ahead: i64) -> Run {
    let mut z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1 }), 1));
    let w_star = RATE * 60_000.0;
    let mut tip = z.root.clone();
    for i in 0..=20 { tip = synth(&mut z, &tip, T0 + i * MIN, w_star as i64); }
    let mut now = (T0 + 20 * MIN) as f64;
    let start = now;
    let (mut lowest, mut highest, mut max_lead) = (f64::MAX, 0f64, 0i64);
    for k in 0..BLOCKS {
        let w = z.next_work(&tip);
        lowest = lowest.min(w);
        highest = highest.max(w);
        now += w / RATE;
        let parent_time = z.blocks[&tip].time_.unwrap();
        let clock = now.floor() as i64;
        let attacker = ((k + 1) as f64 * p).floor() > (k as f64 * p).floor();
        let wanted = match (attacker, attack) { (false, _) => clock, (true, Attack::PushAhead) => clock + ahead, (true, Attack::Lag) => parent_time + 1 };
        let t = wanted.min(clock + ahead).max(parent_time + 1);          // what add_block accepts
        max_lead = max_lead.max(t - clock);
        tip = synth(&mut z, &tip, t, w as i64);
    }
    let last = z.blocks[&tip].work.unwrap() as f64;
    Run { lowest: lowest / w_star, highest: highest / w_star, last: last / w_star, rate: BLOCKS as f64 * 60_000.0 / (now - start), max_lead_ms: max_lead }
}

#[test]
fn untimed_rule_has_no_time_to_play_with() {
    // below timedHeight the work is the fixed difficulty: next_work does not read times, and a block may not carry one
    let mut z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1_000, "initialWork": 64 }), 1));
    let mut tip = z.root.clone();
    for i in 0..30 {
        let height = z.height_[&tip] + 1;
        let h = format!("u{i}");
        z.blocks.insert(h.clone(), Block { value: Value::Null, height_field: height, prev: tip.clone(), time_: None, work: None });
        z.height_.insert(h.clone(), height);
        tip = h;
    }
    assert_eq!(z.next_work(&tip), 64.0, "untimed blocks give no time span to the difficulty");
    let m = account_from_seed([9; 32]);
    let mut b = block(&Chain::new_(Config::from_rules(&json!({ "timedHeight": 1_000 }), 1)), "0", &m.address, Some(T0));
    b["zorluk"] = json!(1);
    seal(&mut b);
    assert_eq!(Chain::new_(Config::from_rules(&json!({ "timedHeight": 1_000 }), 1)).add_block(&b, T0), Err("rules"));
}

#[test]
fn honest_network_stays_at_the_equilibrium() {
    for ahead in [FUTURE_TIGHT, FUTURE_LIMIT] {
        let r = run(0.0, Attack::PushAhead, ahead);
        eprintln!("honest, limit {} min: {r:?}", ahead / MIN);
        assert!(r.lowest >= 0.99 && r.highest <= 1.01 && (0.99..=1.01).contains(&r.rate) && r.max_lead_ms == 0, "{r:?}");
    }
}

/// the long-run gain of a lead of `lead_ms` is at most lead / target blocks, once
fn gain_bound(lead_ms: i64) -> f64 { 1.0 + (lead_ms as f64 / MIN as f64) / BLOCKS as f64 }

#[test]
fn pushing_time_ahead_bounds() {
    for p in [0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
        let r = run(p, Attack::PushAhead, FUTURE_TIGHT);
        assert!(r.lowest >= 0.85, "3 min limit: one dip of at most 15% ({r:?})");
        assert!(r.highest <= 1.02, "3 min limit: no overshoot ({r:?})");
        assert!((0.99..=1.01).contains(&r.last), "3 min limit: the work returns to the equilibrium ({r:?})");
        assert!(r.rate <= gain_bound(FUTURE_TIGHT), "3 min limit: the 3 min are gained once, no lasting speed-up ({r:?})");
        assert_eq!(r.max_lead_ms, FUTURE_TIGHT, "the chain's clock runs at most 3 min ahead ({r:?})");

        let r = run(p, Attack::PushAhead, FUTURE_LIMIT);
        assert!(r.lowest >= 0.045, "2 h limit: the work falls to about 1/20, no further ({r:?})");
        assert!(r.highest <= 2.3, "2 h limit: overshoot while honest blocks sit at parent + 1 ms ({r:?})");
        assert!((0.99..=1.01).contains(&r.last), "2 h limit: the work returns to the equilibrium ({r:?})");
        assert!(r.rate <= gain_bound(FUTURE_LIMIT), "2 h limit: the 2 h are gained once ({r:?})");
        assert_eq!(r.max_lead_ms, FUTURE_LIMIT, "{r:?}");
    }
}

#[test]
fn lagging_timestamps_bounds() {
    for ahead in [FUTURE_TIGHT, FUTURE_LIMIT] {
        for (p, low, high) in [(0.1, 0.99, 1.06), (0.25, 0.99, 1.06), (0.5, 0.99, 1.06), (0.75, 0.98, 1.2), (0.9, 0.87, 2.1)] {
            let r = run(p, Attack::Lag, ahead);
            assert!(r.lowest >= low && r.highest <= high, "share {p}: work within [{low}, {high}] of the equilibrium ({r:?})");
            assert!(r.rate <= 1.0, "lagging slows the chain, it never speeds it up ({r:?})");
            assert!((0.99..=1.01).contains(&r.last) && r.max_lead_ms == 0, "{r:?}");
        }
        // every miner lagging: the work runs away and the chain stalls (no one gains; any honest block ends it)
        let r = run(1.0, Attack::Lag, ahead);
        assert!(r.highest > 1e6 && r.rate < 0.01 && r.lowest >= 0.99, "{r:?}");
    }
}

// ---------------------------------------------------------------- the edges the model uses are the real rule's edges
fn seal(b: &mut Value) {
    let work = { let o = b.as_object_mut().unwrap(); o.remove("hash"); o.get("is").and_then(|v| v.as_i64()) };
    for n in 0u64.. {
        b["nonce"] = json!(n);
        let h = block_hash(b);
        if work.map(|i| work_enough(&h, i)).unwrap_or(true) { b["hash"] = json!(h); return; }
    }
}
fn block(z: &Chain, parent: &str, miner: &str, time: Option<i64>) -> Value {
    let height = z.height_[parent] + 1;
    let empty = State::empty();
    let d = z.states.get(parent).map(|r| &**r).unwrap_or(&empty);
    let payouts: Map<String, Value> = payouts_sorted(d, &z.config, height, miner, 0).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": [], "odeme": Value::Object(payouts), "nonce": 0 });
    if let Some(t) = time { b["zaman"] = json!(t); b["is"] = json!(z.next_work(parent) as i64); }
    seal(&mut b);
    b
}
#[test]
fn timestamps_at_the_limits_are_accepted() {
    let m = account_from_seed([9; 32]);
    for (rules, ahead) in [(json!({ "timedHeight": 1, "timeHeight": 1, "initialWork": 4 }), FUTURE_TIGHT), (json!({ "timedHeight": 1, "initialWork": 4 }), FUTURE_LIMIT)] {
        let mut z = Chain::new_(Config::from_rules(&rules, 1));
        let first = block(&z, "0", &m.address, Some(T0));
        z.add_block(&first, T0).unwrap();
        let p = z.tip.clone();
        // lag: parent + 1 ms is accepted, the parent's own time is not
        assert_eq!(z.add_block(&block(&z, &p, &m.address, Some(T0)), T0), Err("time-behind"));
        let lag = block(&z, &p, &m.address, Some(T0 + 1));
        assert_eq!(z.add_block(&lag, T0), Ok(()));
        // push ahead: now + limit is accepted, one ms more is not
        assert_eq!(z.add_block(&block(&z, &p, &m.address, Some(T0 + ahead + 1)), T0), Err("time-ahead"));
        assert_eq!(z.add_block(&block(&z, &p, &m.address, Some(T0 + ahead)), T0), Ok(()));
    }
}

#[test]
fn measurement_table() {
    for ahead in [FUTURE_TIGHT, FUTURE_LIMIT] {
        for attack in [Attack::PushAhead, Attack::Lag] {
            for p in [0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
                let r = run(p, attack, ahead);
                eprintln!("TABLE limit {:>3} min {:?} p {p}: low {:.3} high {:.3} last {:.3} rate {:.4} lead {} s", ahead / MIN, attack, r.lowest, r.highest, r.last, r.rate, r.max_lead_ms / 1000);
            }
        }
    }
}

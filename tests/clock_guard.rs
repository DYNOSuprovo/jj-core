// Network clock correction (DESIGN-GAPS 3f, part 3). The node corrects its clock by the median of its peers' offsets (GET /time)
// together with its own clock (offset 0), as before, capped at ±10 min by default (node setting --clock-max-correction). Only when
// at least two peers answered and the median is still beyond the cap does it stop producing blocks and warn in /status
// (`clockWarning`) and the log until the clock is fixed; with 0 or 1 answers it never stops. The node's mining loop and its miner
// endpoint (mining_job / mining_result) produce nothing while ClockGuard::may_produce() is false; syncing and polling do not look at
// it. The guard itself is tested here (a whole node is not started in Rust tests).
// Run: cargo test --release --test clock_guard
use jj_core::node::{ClockGuard, CLOCK_MAX_CORRECTION};

const MIN: i64 = 60_000;
const HOUR: f64 = 3_600_000.0;

/// the correction the node computed before the cap was added: median of the peers' offsets and its own 0, clamped at ±70 min
fn old_correction(peers: &[f64]) -> Option<i64> {
    if peers.is_empty() { return None; }
    let mut f = vec![0.0];
    f.extend_from_slice(peers);
    f.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let m = if f.len() % 2 == 1 { f[(f.len() - 1) / 2] } else { (f[f.len() / 2 - 1] + f[f.len() / 2]) / 2.0 };
    Some((m.round() as i64).clamp(-4_200_000, 4_200_000))
}

#[test]
fn default_cap_is_ten_minutes() {
    assert_eq!(CLOCK_MAX_CORRECTION, 10 * MIN);
    let g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    assert!(g.may_produce() && g.warning().is_none() && g.diff == 0);
}

#[test]
fn within_the_cap_the_correction_is_exactly_the_old_one() {
    // small, noisy offsets as on one machine or a LAN (a slow /time reply, a relay, a lying peer that answers Date.now())
    let cases: &[&[f64]] = &[&[1500.0], &[-800.0], &[2.0, 900.0], &[100.0, -50.0, 900.0], &[100.0, 300.0, -50.0, 900.0], &[2000.0, 2100.0, 1900.0, HOUR, HOUR]];
    for &peers in cases {
        let (needed, answers) = ClockGuard::measure(peers).unwrap();
        assert_eq!((Some(needed), answers), (old_correction(peers), peers.len()), "{peers:?}");
        let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
        assert_eq!(g.apply(needed, answers), None, "{peers:?}: applied silently");
        assert_eq!(g.diff, needed);
        assert!(g.may_produce(), "{peers:?}: production goes on");
    }
    assert_eq!(ClockGuard::measure(&[]), None, "no answer, no measurement");
    assert_eq!(ClockGuard::measure(&[f64::NAN, 10.0]), Some((5, 1)), "a broken answer is ignored");
    // a minority of lying peers does not move the median far: 3 honest (about +2 s), 2 claiming +1 h
    assert_eq!(ClockGuard::measure(&[2000.0, 2100.0, 1900.0, HOUR, HOUR]), Some((2050, 5)));
}

#[test]
fn zero_or_one_answer_never_stops_production() {
    // a single peer (a relay, a partition side with one live peer, a lying peer next to an unreachable one) claims +2 h:
    // the correction is capped, nothing stops
    for one in [2.0 * HOUR, -2.0 * HOUR, 30.0 * MIN as f64] {
        let (needed, answers) = ClockGuard::measure(&[one]).unwrap();
        assert_eq!(answers, 1);
        let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
        assert_eq!(g.apply(needed, answers), None);
        assert_eq!(g.diff, needed.clamp(-CLOCK_MAX_CORRECTION, CLOCK_MAX_CORRECTION));
        assert!(g.may_produce() && g.warning().is_none(), "one answer of {one} ms stopped production");
    }
    // a stop already in force is lifted when only one peer is left to measure with
    let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    let (n, a) = ClockGuard::measure(&[HOUR, HOUR]).unwrap();
    assert!(g.apply(n, a).is_some() && !g.may_produce());
    let (n, a) = ClockGuard::measure(&[HOUR]).unwrap();
    assert!(g.apply(n, a).unwrap().starts_with("CLOCK OK AGAIN") && g.may_produce());
}

#[test]
fn a_correction_beyond_the_cap_is_capped_stops_production_and_warns_until_fixed() {
    let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    // most peers say +1 h (or this machine's clock is 1 h slow): the node moves its clock by 10 min only and stops producing blocks
    let (needed, answers) = ClockGuard::measure(&[HOUR, HOUR + 100.0, HOUR - 100.0, 0.0]).unwrap();
    let line = g.apply(needed, answers).expect("a warning in the log");
    assert!(line.starts_with("CLOCK WARNING") && line.contains(&needed.to_string()) && line.contains("600000"), "{line}");
    assert_eq!(g.diff, CLOCK_MAX_CORRECTION, "the correction is capped");
    assert!(!g.may_produce(), "no block production while the clock is beyond the cap");
    let w = g.warning().expect("/status clockWarning");
    assert_eq!((w["needed"].as_i64(), w["cap"].as_i64(), w["applied"].as_i64(), w["producing"].as_bool()), (Some(needed), Some(CLOCK_MAX_CORRECTION), Some(CLOCK_MAX_CORRECTION), Some(false)));
    // still off at the next measurement (every 20 s): still stopped, the log is not flooded (repeated every 10 min)
    assert_eq!(g.apply(needed + 500, answers), None);
    assert!(!g.may_produce() && g.warning().unwrap()["needed"].as_i64() == Some(needed + 500));
    // the other direction too (clock ahead), two peers are enough
    let mut back = ClockGuard::new(CLOCK_MAX_CORRECTION);
    let (n, a) = ClockGuard::measure(&[-11.0 * MIN as f64, -12.0 * MIN as f64]).unwrap();
    assert!(back.apply(n, a).is_some());
    assert_eq!(back.diff, -CLOCK_MAX_CORRECTION);
    assert!(!back.may_produce());
    // fixed (the clock was corrected, or the lying peers are gone): production resumes, the warning leaves /status, the log says so
    let line = g.apply(1200, 3).expect("a recovery line in the log");
    assert!(line.starts_with("CLOCK OK AGAIN"), "{line}");
    assert!(g.may_produce() && g.warning().is_none() && g.diff == 1200);
    assert_eq!(g.apply(900, 3), None, "nothing more to say once it is fine");
}

#[test]
fn the_cap_itself_is_still_within_bounds() {
    let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    assert_eq!(g.apply(CLOCK_MAX_CORRECTION, 5), None);
    assert_eq!(g.apply(-CLOCK_MAX_CORRECTION, 5), None);
    assert!(g.may_produce());
    assert!(g.apply(CLOCK_MAX_CORRECTION + 1, 5).is_some());
    assert!(!g.may_produce());
}

#[test]
fn cap_is_a_node_setting() {
    let mut g = ClockGuard::new(MIN);
    assert!(g.apply(2 * MIN, 2).is_some() && g.diff == MIN && !g.may_produce());
    let mut g = ClockGuard::new(30 * MIN);
    assert!(g.apply(20 * MIN, 2).is_none() && g.diff == 20 * MIN && g.may_produce());
    // cap 0: the node never corrects its clock, and stops producing on any difference that two peers agree on
    let mut g = ClockGuard::new(0);
    assert!(g.apply(1, 2).is_some() && g.diff == 0 && !g.may_produce());
}

#[test]
fn a_saved_correction_is_capped_on_restart_without_stopping() {
    // saat.json from an older node could hold up to 70 min; it is capped, and the next measurement decides about production
    let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    g.restore(4_200_000);
    assert_eq!(g.diff, CLOCK_MAX_CORRECTION);
    assert!(g.may_produce());
    g.restore(-4_200_000);
    assert_eq!(g.diff, -CLOCK_MAX_CORRECTION);
}

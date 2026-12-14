// Network clock correction (DESIGN-GAPS 3f, part 3): the node takes the median of its peers' clock offsets (GET /time), capped at
// ±10 min by default (node setting --clock-max-correction); beyond the cap it stops producing blocks and warns in /status
// (`clockWarning`) and the log until the clock is fixed. The node's mining loop and its miner endpoint (mining_job /
// mining_result) produce nothing while ClockGuard::may_produce() is false; the guard itself is tested here (a whole node is not
// started in Rust tests).
// Run: cargo test --release --test clock_guard
use jj_core::node::{ClockGuard, CLOCK_MAX_CORRECTION};

const MIN: i64 = 60_000;

#[test]
fn default_cap_is_ten_minutes() {
    assert_eq!(CLOCK_MAX_CORRECTION, 10 * MIN);
    let g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    assert!(g.may_produce() && g.warning().is_none() && g.diff == 0);
}

#[test]
fn correction_is_the_median_of_the_peers() {
    assert_eq!(ClockGuard::median(&[]), None, "no answer, no measurement");
    assert_eq!(ClockGuard::median(&[1500.0]), Some(1500));
    assert_eq!(ClockGuard::median(&[100.0, -50.0, 900.0]), Some(100));
    assert_eq!(ClockGuard::median(&[100.0, 300.0, -50.0, 900.0]), Some(200));
    assert_eq!(ClockGuard::median(&[f64::NAN, 10.0]), Some(10), "a broken answer is ignored");
    // a minority of lying peers does not move the median: 3 honest (about +2 s), 2 claiming +1 h
    assert_eq!(ClockGuard::median(&[2000.0, 2100.0, 1900.0, 3_600_000.0, 3_600_000.0]), Some(2100));
    let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    assert_eq!(g.apply(2100), None, "a small correction is applied silently");
    assert_eq!(g.diff, 2100);
    assert!(g.may_produce());
}

#[test]
fn a_correction_beyond_the_cap_is_capped_stops_production_and_warns_until_fixed() {
    let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    // most peers say +1 h (or this machine's clock is 1 h slow): the node moves its clock by 10 min only and stops producing blocks
    let needed = ClockGuard::median(&[3_600_000.0, 3_600_100.0, 3_599_900.0, 0.0]).unwrap();
    let line = g.apply(needed).expect("a warning in the log");
    assert!(line.starts_with("CLOCK WARNING") && line.contains(&needed.to_string()) && line.contains("600000"), "{line}");
    assert_eq!(g.diff, CLOCK_MAX_CORRECTION, "the correction is capped");
    assert!(!g.may_produce(), "no block production while the clock is beyond the cap");
    let w = g.warning().expect("/status clockWarning");
    assert_eq!((w["needed"].as_i64(), w["cap"].as_i64(), w["applied"].as_i64(), w["producing"].as_bool()), (Some(needed), Some(CLOCK_MAX_CORRECTION), Some(CLOCK_MAX_CORRECTION), Some(false)));
    // still off at the next measurement (every 20 s): still stopped, the log is not flooded (repeated every 10 min)
    assert_eq!(g.apply(needed + 500), None);
    assert!(!g.may_produce() && g.warning().unwrap()["needed"].as_i64() == Some(needed + 500));
    // the other direction too (clock ahead)
    let mut back = ClockGuard::new(CLOCK_MAX_CORRECTION);
    assert!(back.apply(-11 * MIN).is_some());
    assert_eq!(back.diff, -CLOCK_MAX_CORRECTION);
    assert!(!back.may_produce());
    // fixed (the clock was corrected, or the lying peers are gone): production resumes, the warning leaves /status, the log says so
    let line = g.apply(1200).expect("a recovery line in the log");
    assert!(line.starts_with("CLOCK OK AGAIN"), "{line}");
    assert!(g.may_produce() && g.warning().is_none() && g.diff == 1200);
    assert_eq!(g.apply(900), None, "nothing more to say once it is fine");
}

#[test]
fn the_cap_itself_is_still_within_bounds() {
    let mut g = ClockGuard::new(CLOCK_MAX_CORRECTION);
    assert_eq!(g.apply(CLOCK_MAX_CORRECTION), None);
    assert_eq!(g.apply(-CLOCK_MAX_CORRECTION), None);
    assert!(g.may_produce());
    assert!(g.apply(CLOCK_MAX_CORRECTION + 1).is_some());
    assert!(!g.may_produce());
}

#[test]
fn cap_is_a_node_setting() {
    let mut g = ClockGuard::new(MIN);
    assert!(g.apply(2 * MIN).is_some() && g.diff == MIN && !g.may_produce());
    let mut g = ClockGuard::new(30 * MIN);
    assert!(g.apply(20 * MIN).is_none() && g.diff == 20 * MIN && g.may_produce());
    // cap 0: the node never corrects its clock, and stops producing on any measured difference
    let mut g = ClockGuard::new(0);
    assert!(g.apply(1).is_some() && g.diff == 0 && !g.may_produce());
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

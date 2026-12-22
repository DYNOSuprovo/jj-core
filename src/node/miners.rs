//! How much of this computer the built-in miner may use: the number of threads, and whether it waits while somebody is at the computer. Both can change
//! while the node runs (POST /mine). There is one built-in miner per program, so its state is static.
use super::gentle;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The computer counts as idle after this long without mouse or keyboard.
const IDLE_AFTER: Duration = Duration::from_secs(60);
/// Over this long the speed is measured, at least.
const SPEED_OVER: Duration = Duration::from_secs(5);

static THREADS: AtomicU64 = AtomicU64::new(1);
static ONLY_IDLE: AtomicBool = AtomicBool::new(false);
static ATTEMPTS: AtomicU64 = AtomicU64::new(0);
static SPEED: Mutex<Option<(Instant, u64, f64)>> = Mutex::new(None);

/// the most threads that make sense here
pub fn cores() -> u64 { std::thread::available_parallelism().map_or(1, |n| n.get() as u64).clamp(1, 64) }
/// what a node made by the setup starts with: half of them
pub fn half() -> u64 { (cores() / 2).max(1) }
pub fn threads() -> u64 { THREADS.load(Relaxed) }
pub fn only_idle() -> bool { ONLY_IDLE.load(Relaxed) }
/// `threads`: 0 leaves the work to external miners
pub fn set(threads: Option<u64>, only_idle: Option<bool>) {
    if let Some(n) = threads { THREADS.store(n, Relaxed); }
    if let Some(x) = only_idle { ONLY_IDLE.store(x, Relaxed); }
}
/// whether this system tells when mouse and keyboard were last used
pub fn knows_idle() -> bool { gentle::since_input().is_some() }
fn waits(only_idle: bool, since_input: Option<Duration>) -> bool { only_idle && since_input.map_or(false, |t| t < IDLE_AFTER) }
/// the miner holds still because somebody is at the computer
pub fn waiting() -> bool { waits(only_idle(), gentle::since_input()) }
pub fn tried(n: u64) { ATTEMPTS.fetch_add(n, Relaxed); }

/// attempts per second since the last measurement that is at least `SPEED_OVER` old
fn speed(at_work: bool) -> f64 {
    if !at_work { *SPEED.lock().unwrap() = None; return 0.0; }
    let (mut s, now, all) = (SPEED.lock().unwrap(), Instant::now(), ATTEMPTS.load(Relaxed));
    let (since, before, last) = s.unwrap_or((now, all, 0.0));
    let passed = now - since;
    if s.is_some() && passed < SPEED_OVER { return last; }
    let new = if s.is_some() { (all - before) as f64 / passed.as_secs_f64() } else { 0.0 };
    *s = Some((now, all, new));
    new
}
/// for the answers of POST /mine and POST /miner
pub fn state(mining: bool) -> Value {
    json!({ "on": mining, "threads": threads(), "cores": cores(), "onlyIdle": only_idle(), "waiting": mining && waiting(), "speed": (speed(mining && !waiting()) * 10.0).round() / 10.0 })
}

/// What a request asks for: Err if it is no number of threads for this computer, or asks to wait for an idle computer where that cannot be known.
pub fn asked(b: &Value) -> Result<(Option<u64>, Option<bool>), &'static str> {
    let threads = match &b["threads"] { Value::Null => None, n => Some(n.as_u64().filter(|n| (1..=cores()).contains(n)).ok_or("threads")?) };
    let only_idle = match &b["onlyIdle"] { Value::Null => None, x => Some(x.as_bool().ok_or("invalid")?) };
    if only_idle == Some(true) && !knows_idle() { return Err("idle-unknown"); }
    Ok((threads, only_idle))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_waits_only_if_asked_and_only_while_somebody_is_there() {
        let (now, long_ago) = (Some(Duration::from_secs(1)), Some(IDLE_AFTER));
        assert_eq!([waits(true, now), waits(true, long_ago), waits(true, None), waits(false, now)], [true, false, false, false]);
    }
    #[test]
    fn a_request_names_threads_this_computer_has() {
        assert_eq!(asked(&json!({})), Ok((None, None)));
        assert_eq!(asked(&json!({ "threads": 1, "onlyIdle": false })), Ok((Some(1), Some(false))));
        assert_eq!(asked(&json!({ "threads": cores() })), Ok((Some(cores()), None)));
        for n in [json!(0), json!(cores() + 1), json!(-1), json!(1.5), json!("2")] { assert_eq!(asked(&json!({ "threads": n })), Err("threads"), "{n}"); }
        assert_eq!(asked(&json!({ "onlyIdle": 1 })), Err("invalid"));
        assert_eq!(asked(&json!({ "onlyIdle": true })), if knows_idle() { Ok((None, Some(true))) } else { Err("idle-unknown") });
        assert!(half() >= 1 && half() <= cores());
    }
}

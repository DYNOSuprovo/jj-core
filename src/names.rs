//! Looking up the name of a peer, with an end. The system gives a lookup none: with a name server that does not answer it takes as long as the
//! system likes, and it stood before every time limit of the node. Here it runs in a thread of its own, one for each name, and whoever asks waits as
//! long as it can afford. An answer that comes later is not lost: it is kept for a while, and the next one who asks has it at once.
use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Nobody waits longer than this for a name
pub const WAIT: Duration = Duration::from_secs(5);
/// An answer is used for so long
const KEPT: Duration = Duration::from_secs(60);
/// So many lookups of names that were only announced to this node run at once. Anybody can announce names whose servers never answer
const ANNOUNCED: usize = 64;

enum State { Asked { announced: bool }, Found(SocketAddr, Instant) }
pub struct Names { list: Mutex<HashMap<String, State>>, change: Condvar, ask: fn(&str) -> Option<SocketAddr>, kept: Duration }
impl Names {
    fn new(ask: fn(&str) -> Option<SocketAddr>, kept: Duration) -> Names { Names { list: Mutex::default(), change: Condvar::new(), ask, kept } }
    /// The address of `host:port`, or None: there is none, or it was not known in time
    pub fn look_up(&'static self, server: &str, wait: Duration, announced: bool) -> Option<SocketAddr> {
        if let Ok(a) = server.parse() { return Some(a); }
        let (name, end) = (server.to_ascii_lowercase(), Instant::now() + wait);
        let mut list = self.list.lock().unwrap();
        list.retain(|_, s| !matches!(s, State::Found(_, at) if at.elapsed() >= self.kept));
        if !list.contains_key(&name) {
            if wait.is_zero() || announced && list.values().filter(|s| matches!(s, State::Asked { announced: true })).count() >= ANNOUNCED { return None; }
            let n = name.clone();
            // the thread cannot write its answer before this lock is given back
            std::thread::Builder::new().spawn(move || {
                let answer = (self.ask)(&n);
                let mut list = self.list.lock().unwrap();
                match answer { Some(a) => { list.insert(n, State::Found(a, Instant::now())); } None => { list.remove(&n); } }
                self.change.notify_all();
            }).ok()?;
            list.insert(name.clone(), State::Asked { announced });
        }
        loop {
            match list.get(&name) { None => return None, Some(State::Found(a, _)) => return Some(*a), Some(State::Asked { .. }) => {} }
            let left = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
            list = self.change.wait_timeout(list, left).unwrap().0;
        }
    }
}
/// The names of this program, asked of the system
pub fn look_up(server: &str, wait: Duration, announced: bool) -> Option<SocketAddr> {
    static NAMES: OnceLock<Names> = OnceLock::new();
    NAMES.get_or_init(|| Names::new(|n| n.to_socket_addrs().ok()?.next(), KEPT)).look_up(server, wait.min(WAIT), announced)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    const HERE: ([u8; 4], u16) = ([9, 9, 9, 9], 1);
    fn names(ask: fn(&str) -> Option<SocketAddr>, kept: u64) -> &'static Names { Box::leak(Box::new(Names::new(ask, Duration::from_millis(kept)))) }
    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_slow_lookup_holds_nobody_and_its_answer_is_used_later() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        let n = names(|_| { ASKED.fetch_add(1, Ordering::SeqCst); std::thread::sleep(MS(2000)); Some(HERE.into()) }, 60_000);
        let t = Instant::now();
        // the same name, by several at once and in other letters: one lookup
        std::thread::scope(|s| for x in ["a.example:1", "A.example:1", "a.example:1"] { s.spawn(move || assert_eq!(n.look_up(x, MS(100), false), None)); });
        assert!(t.elapsed() < MS(1500), "{:?}", t.elapsed());
        assert_eq!(n.look_up("a.example:1", MS(20_000), false), Some(HERE.into()));
        assert_eq!(n.look_up("a.example:1", MS(0), false), Some(HERE.into()), "kept");
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn an_answer_is_kept_for_a_while_and_a_failure_not_at_all() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        let n = names(|x| { ASKED.fetch_add(1, Ordering::SeqCst); if x.starts_with("no") { None } else { Some(HERE.into()) } }, 0);
        for (name, answer) in [("no.example:1", None), ("yes.example:1", Some(HERE.into()))] {
            for _ in 0..2 { assert_eq!(n.look_up(name, MS(20_000), false), answer); }
        }
        assert_eq!(ASKED.load(Ordering::SeqCst), 4);
        // an address is no name
        for a in ["1.2.3.4:5", "[2001:db8::1]:5"] { assert_eq!(n.look_up(a, MS(0), true), a.parse().ok()); }
        assert_eq!(n.look_up("yes.example:1", MS(0), false), None, "no time, no lookup");
        assert_eq!(ASKED.load(Ordering::SeqCst), 4);
    }
    #[test]
    fn announced_names_without_an_answer_do_not_keep_the_others_waiting() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        let n = names(|x| { ASKED.fetch_add(1, Ordering::SeqCst); if x.starts_with("mute") { std::thread::sleep(MS(20_000)); } Some(HERE.into()) }, 60_000);
        for i in 0..ANNOUNCED + 10 { assert_eq!(n.look_up(&format!("mute{i}.example:1"), MS(1), true), None); }
        assert_eq!(n.look_up("c.example:1", MS(10_000), true), None, "no more of those");
        assert_eq!(n.look_up("b.example:1", MS(10_000), false), Some(HERE.into()));
        assert_eq!(ASKED.load(Ordering::SeqCst), ANNOUNCED + 1);
    }
}

//! Looking up the name of a peer, with an end. The system gives a lookup none: with a name server that does not answer it takes as long as the
//! system likes, and it stood before every time limit of the node. Here it runs in a thread of its own, one for each name, and whoever asks waits as
//! long as it can afford. An answer that comes later is not lost: it is kept for a minute, and the next one who asks has it at once.
//!
//! A peer that this node took in keeps the address it was judged by as long as it is a peer (`pin`). Else its name could stand for one machine when its
//! network group is judged and for another one afterwards, and many names could lead to the same one.
use std::collections::{HashMap, HashSet};
use std::net::{SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Nobody waits longer than this for a name
pub const WAIT: Duration = Duration::from_secs(5);
/// An answer is used for so long
const KEPT: Duration = Duration::from_secs(60);
/// So many lookups run at once, and so many of names that nobody vouches for (`Names::vouch`): anybody can write names whose servers never answer. The
/// difference is kept free for the others
const RUNNING: usize = 96;
const STRANGERS: usize = 64;

/// Why there is no address: the name has none, or the answer is not here yet (or there was no room to ask)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing { None, Later }
enum State { Asked { vouched: bool }, Found(SocketAddr, Instant) }
struct Inner { list: Mutex<HashMap<String, State>>, change: Condvar, ask: Box<dyn Fn(&str) -> Option<SocketAddr> + Send + Sync>, kept: Duration, vouched: Mutex<HashSet<String>>, pins: Mutex<HashMap<String, SocketAddr>> }
/// All clones are the same one
#[derive(Clone)]
pub struct Names(Arc<Inner>);
impl std::fmt::Debug for Names { fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Names({:?})", self.0.pins.lock().unwrap()) } }
impl Default for Names { fn default() -> Names { Names::new(|n| n.to_socket_addrs().ok()?.next(), KEPT) } }
/// The names of this program, asked of the system
pub fn system() -> Names { static NAMES: OnceLock<Names> = OnceLock::new(); NAMES.get_or_init(Names::default).clone() }
/// `http://host:port/path` or `host:port` -> host:port as a key: large and small letters, and a port with zeros before it, make no difference
pub fn server(url: &str) -> String {
    let s = url.strip_prefix("http://").unwrap_or(url).split('/').next().unwrap_or("").to_ascii_lowercase();
    match s.rsplit_once(':').and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?))) { Some((host, port)) => format!("{}:{}", host, port), None => s }
}
impl Names {
    /// `ask`: the lookup itself; `kept`: how long its answer is used
    pub fn new(ask: impl Fn(&str) -> Option<SocketAddr> + Send + Sync + 'static, kept: Duration) -> Names {
        Names(Arc::new(Inner { list: Mutex::default(), change: Condvar::new(), ask: Box::new(ask), kept, vouched: Mutex::default(), pins: Mutex::default() }))
    }
    /// The address of `host:port`
    pub fn look_up(&self, name: &str, wait: Duration) -> Result<SocketAddr, Missing> {
        let pinned = self.pinned(name);
        pinned.map_or_else(|| self.look_past(name, wait), Ok)
    }
    /// The address this peer is held to
    pub fn pinned(&self, url: &str) -> Option<SocketAddr> { self.0.pins.lock().unwrap().get(&server(url)).copied() }
    /// The address its name has now, whatever the peer is held to
    pub fn look_past(&self, name: &str, wait: Duration) -> Result<SocketAddr, Missing> {
        if let Ok(a) = name.parse() { return Ok(a); }
        let (n, name, end) = (&self.0, server(name), Instant::now() + wait.min(WAIT));
        let vouched = n.vouched.lock().unwrap().contains(&name);
        let mut list = n.list.lock().unwrap();
        list.retain(|_, s| !matches!(s, State::Found(_, at) if at.elapsed() >= n.kept));
        if !list.contains_key(&name) {
            let running = |only: bool| list.values().filter(|s| matches!(s, State::Asked { vouched } if !only || !*vouched)).count();
            if wait.is_zero() || running(false) >= RUNNING || !vouched && running(true) >= STRANGERS { return Err(Missing::Later); }
            let (all, key) = (self.clone(), name.clone());
            // the thread cannot write its answer before this lock is given back
            let begun = std::thread::Builder::new().spawn(move || {
                let answer = (all.0.ask)(&key);
                let mut list = all.0.list.lock().unwrap();
                match answer { Some(a) => { list.insert(key, State::Found(a, Instant::now())); } None => { list.remove(&key); } }
                all.0.change.notify_all();
            });
            if begun.is_err() { return Err(Missing::Later); }
            list.insert(name.clone(), State::Asked { vouched });
        }
        loop {
            match list.get(&name) { None => return Err(Missing::None), Some(State::Found(a, _)) => return Ok(*a), Some(State::Asked { .. }) => {} }
            let left = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(Missing::Later)?;
            list = n.change.wait_timeout(list, left).unwrap().0;
        }
    }
    /// The peers whose names do not come from a stranger: `--peers`, the seeds and those this node remembers. All others count as strange
    pub fn vouch(&self, urls: impl Iterator<Item = String>) { *self.0.vouched.lock().unwrap() = urls.map(|u| server(&u)).collect(); }
    #[cfg(test)]
    pub fn vouches(&self, url: &str) -> bool { self.0.vouched.lock().unwrap().contains(&server(url)) }
    /// From now on the name of this peer stands for this address only, until `unpin`
    pub fn pin(&self, url: &str, address: SocketAddr) { self.0.pins.lock().unwrap().insert(server(url), address); }
    pub fn unpin(&self, url: &str) { self.0.pins.lock().unwrap().remove(&server(url)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    const HERE: ([u8; 4], u16) = ([9, 9, 9, 9], 1);
    const MS: fn(u64) -> Duration = Duration::from_millis;
    fn here() -> Result<SocketAddr, Missing> { Ok(HERE.into()) }
    /// names that are asked of `f`, with a count
    fn names(f: fn(&str) -> Option<SocketAddr>, kept: Duration) -> (Names, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let a = asked.clone();
        (Names::new(move |n| { a.fetch_add(1, Ordering::SeqCst); f(n) }, kept), asked)
    }
    fn until(what: &str, f: impl Fn() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed() < MS(20_000), "{what}"); std::thread::sleep(MS(10)); } }

    #[test]
    fn a_slow_lookup_holds_nobody_and_its_answer_is_used_later() {
        let (n, asked) = names(|_| { std::thread::sleep(MS(2000)); Some(HERE.into()) }, KEPT);
        let t = Instant::now();
        // the same name, by several at once and in other letters: one lookup
        std::thread::scope(|s| for x in ["a.example:1", "A.example:1", "a.example:1"] { let n = &n; s.spawn(move || assert_eq!(n.look_up(x, MS(100)), Err(Missing::Later))); });
        assert!(t.elapsed() < MS(1500), "{:?}", t.elapsed());
        until("the answer", || n.look_up("a.example:1", MS(0)) == here());
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }
    #[test]
    fn nobody_waits_longer_than_five_seconds_whatever_he_can_afford() {
        let (n, _) = names(|_| { std::thread::sleep(MS(30_000)); None }, KEPT);
        let t = Instant::now();
        assert_eq!(n.look_up("mute.example:1", MS(25_000)), Err(Missing::Later));
        assert!(t.elapsed() >= MS(4900) && t.elapsed() < MS(10_000), "{:?}", t.elapsed());
    }
    #[test]
    fn an_answer_is_kept_for_a_while_and_a_failure_not_at_all() {
        let (n, asked) = names(|x| (!x.starts_with("no")).then(|| HERE.into()), MS(1500));
        for _ in 0..3 { assert_eq!(n.look_up("yes.example:1", MS(20_000)), here()); }
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        std::thread::sleep(MS(1600));
        assert_eq!((n.look_up("yes.example:1", MS(20_000)), asked.load(Ordering::SeqCst)), (here(), 2));
        for _ in 0..2 { assert_eq!(n.look_up("no.example:1", MS(20_000)), Err(Missing::None)); }
        assert_eq!(asked.load(Ordering::SeqCst), 4);
        assert_eq!(Names::default().0.kept, MS(60_000));
        // an address is no name, and without time there is no lookup
        for a in ["1.2.3.4:5", "[2001:db8::1]:5"] { assert_eq!(n.look_up(a, MS(0)), Ok(a.parse().unwrap())); }
        assert_eq!((n.look_up("other.example:1", MS(0)), asked.load(Ordering::SeqCst)), (Err(Missing::Later), 4));
    }
    #[test]
    fn strange_names_without_an_answer_leave_room_for_the_others() {
        let (n, asked) = names(|x| { if x.starts_with("mute") { std::thread::sleep(MS(30_000)); } Some(HERE.into()) }, KEPT);
        let seeds = (0..RUNNING).map(|i| format!("mute-seed{i}.example:1")).chain(["seed.example:1".to_string()]).collect::<Vec<_>>();
        n.vouch(seeds.iter().map(|s| format!("http://{s}")));
        assert_eq!((RUNNING, STRANGERS), (96, 64));
        // some of the seeds are mute as well: they take nothing from the share of the strangers
        for s in &seeds[..RUNNING - STRANGERS - 1] { assert_eq!(n.look_up(s, MS(1)), Err(Missing::Later)); }
        for i in 0..STRANGERS + 10 { assert_eq!(n.look_up(&format!("mute{i}.example:1"), MS(1)), Err(Missing::Later)); }
        until("all are asked", || asked.load(Ordering::SeqCst) == RUNNING - 1);
        assert_eq!(n.look_up("stranger.example:1", MS(10_000)), Err(Missing::Later), "no more of those");
        assert_eq!(n.look_up("Seed.example:1", MS(10_000)), here());
        // and there is an end for all together
        assert_eq!(n.look_up(&seeds[RUNNING - 1], MS(1)), Err(Missing::Later));
        n.vouch(["http://late.example:1".to_string()].into_iter());
        assert_eq!(n.look_up("late.example:1", MS(10_000)), Err(Missing::Later));
        until("the last one is asked", || asked.load(Ordering::SeqCst) == RUNNING + 1);
    }
}

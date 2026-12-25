//! JJ node (Rust).
//! Keeps the chain and writes it to disk, syncs with peers, propagates blocks and txs, tracks and signs block finality, mines;
//! relays message envelopes, stores mailbox records and mail, keeps and serves sites and their files, resolves names; site gateway (port + 10).
//! NOT INCLUDED: the old "fake ledger" endpoints and the cheating node kind (used only in tests).
//! Usage: node --port 7803 --data <dir> --peers http://127.0.0.1:7801,... [--name name] [--reward <address>] [--mine 0] [--difficulty 16] [--rate 3000]
//!        [--faucet 1] (test faucet POST /pay, off by default) [--finality 0] [--finality-min n] [--block-time s] [--fee-height h] [--prober address] [--score-height h] [--clock-offset ms]
//!        [--clock-max-correction s] (largest clock correction taken from peers, default 600; beyond it the node stops producing blocks)
//!        --difficulty: for a new chain, which gets it written into its rules, and for rules without the key `difficulty`
//!        [--allow-deep-reorg] (finality v2: lifts the depth rule, see README; off by default, an operator decision only)
//!        [--finality-checkpoint <block hash>] (finality v2: after a CONFLICTING FINALITY halt, follow only chains with this block; the halt and
//!        this decision are kept in finality-halt.json)
//!        [--finality-vote-now] (finality v2: skip the quarantine after a lost or restored vote log, see README; DANGEROUS with a bond)
//!        [--finality-v2-height 1] (a NEW chain only: finality v2 from its first block; an existing chain gets finalityV2Height and
//!        finalityV2Start through its rules file, see README)
//!        [--finality-epoch-blocks E] [--finality-inactivity-blocks L] [--finality-span-epochs K] [--state-depth n] (a NEW test chain only)
//!        [--recheck] (computes the proof of work of every stored block again at start, also of those this node verified before; verified.rs)
//!        [--mail-envelope-max bytes] [--message-envelope-max bytes] (largest encrypted mail / message body taken; node settings)
//!        [--rules-hash <sha256>] (joining: take exactly the rules file with this hash from a peer, rules.rs; else rules.json must
//!        be in the data directory; --block-time makes the rules of a NEW chain from the options)
//!        [--join <name>] (join.rs: a network in the list built into the program: its rules hash and seeds; the first start needs a signed
//!        checkpoint) [--checkpoint-file <file>] (a newer signed checkpoint) [--trust-peers-from-genesis] (start there without one)
//!        [--check-entry 1] (a folder that somebody else made: the checks of a first start count although it brings a chain, and what its files decide about where it begins does not: checkpoint and fromGenesis in join.json, the decision in finality-halt.json; it starts only if the folder is as its user was shown it, `jjnet folder-yes`)
//!        [--p2p-encryption off|prefer|require] (node-to-node Noise transport, p2p.rs; default from the rules, "require" on networks
//!        created by this binary; "off" behaves like an old node) — a --peers entry may pin an identity: <identity>@http://host:port
//!        [--discovery 0] (tests only: keep the peer list exactly --peers; no discovery, no announcements, no anchors or seeds)
//!        peer selection (peers.rs): [--seeds url,...] [--min-outgoing 8] [--max-outgoing 16] [--max-incoming 16] [--peer-groups 0]
//!        (one discovered outgoing peer per /16 or /32 group unless 0) [--peer-drop s] (drop a silent found peer, default 600) [--stall-warn s]
//!        for tests: [--cleanup-interval s] [--file-hold s] [--peer-interval s] [--exit-with-parent] (exits when the parent process exits)
use crate::services::{mail_stamp_text, message_stamp_text, ENVELOPE_FIELDS, content_type_ok, read_address, write_address, base64_decode, stamp_ok, file_hash, verify_mailbox_manifest, verify_site, site_proof, parse_percent, Identity, SiteFile, FILE_LIMIT, SITE_LIMIT, MAILBOX_BITS, MAIL_BITS, MESSAGE_BITS};
use crate::services::is_address;
use crate::bridge::{bind_decode, bind_fresh, bind_state, check_owner, endpoints, is_bridge_name, tomb_decode, tomb_fresh, tomb_key_jj, BindState, BridgeConfig, TombBy, Verdict, BIND_FAIL_LIMIT, BIND_MAX_AGE_MS};
use crate::randomx::{work_value, Light};
use crate::blocks::{Changed, ChainFile};
use crate::finality as fin;
use crate::votelog::{AtTip, Sync, SyncGate, VoteLog, VoteMemory};
use crate::peers::{PeerSet, PeerSettings};
use crate::headers::Id;
use crate::chain::{name_end, name_taken, block_hash, block_hash_legacy, find_work, full, height_of, work_ok, name_price, rx_blob, rx_enough, sha, Config, State, Chain, BIND_BITS, UNIT, MIN_FEE, THRESHOLD, RX_NONCE_OFFSET};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static QUEUE_LIMIT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(5000);      // pending tx limit (--queue-limit; lowered for tests)
// ---- site stake: a site stays published AS LONG AS the stake STAYS at its owner's address (1 JJ per started 8 MB; a valid name
// counts instead of the first 1 JJ; probers exempt). The stake is not spent, it stays with the owner; if withdrawn, the site is suspended SITE_GRACE blocks later
// (not served, files are NOT DELETED) and reopens by itself when the stake returns. Previously it was checked only at publish time: the same 1 JJ could be moved
// from address to address to open unlimited sites. The record is not cleared until the stake has stayed in place for SITE_GRACE blocks WITHOUT INTERRUPTION: moving the same JJ
// between addresses does not earn a fresh grace period each time; the site is suspended again the moment the stake leaves.
const SITE_ALLOWANCE: usize = 8 * 1024 * 1024;
static SITE_GRACE: AtomicI64 = AtomicI64::new(120);
fn site_suspended() -> &'static Mutex<HashMap<String, (i64, bool, bool, i64)>> { static S: std::sync::OnceLock<Mutex<HashMap<String, (i64, bool, bool, i64)>>> = std::sync::OnceLock::new(); S.get_or_init(|| Mutex::new(HashMap::new())) }      // owner -> (height when the stake was first seen missing, logged as suspended?, missing right now?, first height of uninterrupted presence)
const QUEUE_PER_SENDER: usize = 100;
/// most bytes of a `POST /tx` body: the largest prober record that any rules allow (`proberNodesMax` 20,000: 42,000 bytes) and the fields around it
const TX_BODY: usize = 48 * 1024;
/// any other transaction has at most this much; a larger body that is no prober record goes no further than its connection's thread
const TX_BODY_OTHER: usize = 8192;
fn tx_body_ok(body: &[u8]) -> bool { body.len() <= TX_BODY_OTHER || serde_json::from_slice::<Value>(body).map_or(false, |v| crate::probes::is_record(&v["tx"])) }
const ENVELOPE_LIMIT: usize = 200_000;
// Largest encrypted body (icerik) taken for a mail and for a message, in characters (wallets write hex: two per byte).
// Node settings (--mail-envelope-max / --message-envelope-max, in bytes), not consensus: envelopes never enter the chain, the
// limit only bounds what this node stores and relays (see the padding note in wallet.rs). The defaults match the wallet's padding.
static MAIL_ENVELOPE_CHARS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(2 * crate::wallet::MAIL_ENVELOPE_MAX);
static MESSAGE_ENVELOPE_CHARS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(2 * crate::wallet::MESSAGE_ENVELOPE_MAX);
const MAIL_BYTE_LIMIT: usize = 1_000_000_000;
const PENDING_FILE_LIMIT: usize = 64 * 1024 * 1024;
// files arriving with a signed site list wait in a separate pool: someone filling the unsigned pool with junk cannot block a real publish.
// Only files listed by an owner who has stake enter this pool; one site size per owner, 256 MB in total.
const SIGNED_FILE_LIMIT: usize = 256 * 1024 * 1024;
const WEEK: i64 = 7 * 86_400_000;
const MONTH: i64 = 30 * 86_400_000;
/// network traffic counters (bytes): everything this node sends and receives
static OUTGOING: AtomicU64 = AtomicU64::new(0);
static INCOMING: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------- low-priority mining
// The mining thread always runs at the LOWEST priority: it yields as soon as other work on the computer needs the CPU
// (it used to share priority with ordinary programs; mouse and windows could stutter). With --mine-low-priority 1, additionally,
// mining drops to a quarter rate while the computer is in use (mouse or keyboard in the last 20 seconds); full rate returns when idle.
static MINE_LOW_PRIORITY: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
mod gentle {
    #[repr(C)] struct LastInput { height: u32, time_: u32 }
    #[link(name = "kernel32")] extern "system" { fn GetCurrentThread() -> isize; fn SetThreadPriority(h: isize, priority: i32) -> i32; fn GetTickCount() -> u32; }
    #[link(name = "user32")] extern "system" { fn GetLastInputInfo(p: *mut LastInput) -> i32; }
    pub fn lowest_priority() { unsafe { SetThreadPriority(GetCurrentThread(), -15); } }      // THREAD_PRIORITY_IDLE
    /// time since mouse or keyboard were last used; None: this system does not tell
    pub fn since_input() -> Option<std::time::Duration> { unsafe { let mut g = LastInput { height: 8, time_: 0 }; (GetLastInputInfo(&mut g) != 0).then(|| std::time::Duration::from_millis(GetTickCount().wrapping_sub(g.time_) as u64)) } }
    pub fn in_use() -> bool { since_input().map_or(false, |t| t.as_secs() < 20) }
}
#[cfg(not(windows))]
mod gentle { pub fn lowest_priority() {} pub fn since_input() -> Option<std::time::Duration> { None } pub fn in_use() -> bool { false } }

// ---------------------------------------------------------------- public port (--public-port <port>): the node's internet-facing port
// Default OFF: without the option the node listens only on 127.0.0.1, as before. When open, only node-to-node
// traffic and public reads pass through this port (public_allowed); the wallet gateway, faucet (/pay), bridge page and binding do not. A newly added endpoint
// is CLOSED on this port until it is added to the list. There are per-address connection and request limits. While the public port is open, the node does not connect
// to private networks (127.x, 10.x, 192.168.x ...) from announced peer addresses: outsiders cannot use the node to probe the internal network.
static PUBLIC_MODE: AtomicBool = AtomicBool::new(false);
static PUBLIC_OPEN: AtomicU64 = AtomicU64::new(0);
const PUBLIC_CONN_LIMIT: u64 = 96;         // open connections at once (all addresses)
const PUBLIC_CONNS_PER_IP: u32 = 8;           // from one address at once
const PUBLIC_REQS_PER_IP: u32 = 600;            // from one address per 10 seconds (so a node downloading the chain from scratch does not stall)
struct PublicCounter { open_: u32, request: u32, window: std::time::Instant }
fn public_counters() -> &'static Mutex<HashMap<std::net::IpAddr, PublicCounter>> { static S: std::sync::OnceLock<Mutex<HashMap<std::net::IpAddr, PublicCounter>>> = std::sync::OnceLock::new(); S.get_or_init(|| Mutex::new(HashMap::new())) }
fn trusted_peers() -> &'static Mutex<Vec<String>> { static S: std::sync::OnceLock<Mutex<Vec<String>>> = std::sync::OnceLock::new(); S.get_or_init(|| Mutex::new(Vec::new())) }      // addresses given by the operator with --peers
fn trusted(url: &str) -> bool { trusted_peers().lock().unwrap().iter().any(|e| url == e || url.strip_prefix(e.as_str()).map(|k| k.starts_with('/')).unwrap_or(false)) }
fn private_address(ip: &std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(a) => { let o = a.octets(); a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || o[0] >= 224 || o[0] == 0 || (o[0] == 100 && (o[1] & 0xC0) == 64) }
        std::net::IpAddr::V6(a) => { let b = a.segments(); a.is_loopback() || a.is_unspecified() || (b[0] & 0xfe00) == 0xfc00 || (b[0] & 0xffc0) == 0xfe80 || (b[0] & 0xff00) == 0xff00 || (b[..5] == [0, 0, 0, 0, 0] && b[5] == 0xffff) }
    }
}
fn public_allowed(method: &str, full_path: &str) -> bool {
    let path_ = full_path.split('?').next().unwrap_or("");
    match method {
        "GET" => matches!(path_, "/metrics" | "/metrics.json" | "/tip" | "/rules" | "/time" | "/confirmed" | "/status" | "/binds" | "/bind-tombs" | "/peers" | "/pending" | "/finality-votes" | "/votes-of" | "/sites" | "/name-list" | "/mailboxes" | "/mailboxes-stamped" | "/mail-summary" | "/mail-ids" | "/mail-fetch" | "/offers" | "/offers-all" | "/offers-trace" | "/takes-all" | "/takes-trace")
            || ["/block/", "/blocks/", "/bind/", "/name/", "/names/", "/seq/", "/probe-list/", "/balance/", "/swap/", "/swaps/", "/takes/", "/mail/", "/envelope/", "/file/", "/site/", "/site-proof/", "/mailbox-of/", "/binds-by-address/"].iter().any(|o| path_.starts_with(o)),
        "POST" => matches!(path_, "/peer" | "/block" | "/finality" | "/vote" | "/evidence" | "/tx" | "/file" | "/site" | "/mailbox-of" | "/mail" | "/envelope" | "/offer" | "/take"),
        _ => false,
    }
}
/// Whether to accept a connection on the public port: total and per-address limits. If accepted, it is released with public_leave.
/// "One client" for the limits: an IPv4 address alone; for IPv6 the same /64 block (one home/server holds billions of addresses).
fn public_key_of(ip: &std::net::IpAddr) -> std::net::IpAddr {
    match ip {
        std::net::IpAddr::V6(a) => match a.to_ipv4_mapped() { Some(v4) => std::net::IpAddr::V4(v4), None => { let s = a.segments(); std::net::IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0)) } },
        v4 => *v4,
    }
}
struct PublicConn { who: std::net::IpAddr, started: std::time::Instant, stream: TcpStream }
fn public_registry() -> &'static Mutex<HashMap<u64, PublicConn>> { static S: std::sync::OnceLock<Mutex<HashMap<u64, PublicConn>>> = std::sync::OnceLock::new(); S.get_or_init(|| Mutex::new(HashMap::new())) }
/// New client while all slots are full: the oldest connection of the client holding the most slots is closed and the newcomer gets in.
/// So someone taking all 96 slots with slow connections from a handful of addresses cannot shut the port: a client with few slots always gets in.
fn public_make_room(ip: &std::net::IpAddr) -> bool {
    if PUBLIC_OPEN.load(Ordering::SeqCst) < PUBLIC_CONN_LIMIT { return false; }
    let (at_most, mine_) = {
        let m = public_counters().lock().unwrap();
        let mine_ = match m.get(ip) { Some(s) if s.open_ >= PUBLIC_CONNS_PER_IP || (s.request >= PUBLIC_REQS_PER_IP && s.window.elapsed() < Duration::from_secs(10)) => return false, Some(s) => s.open_, None => 0 };
        match m.iter().max_by_key(|(_, s)| s.open_) { Some((k, s)) if s.open_ > mine_ + 1 => (*k, mine_), _ => return false }
    };
    let _ = mine_;
    { let mut log = public_registry().lock().unwrap();
      let victim = log.iter().filter(|(_, b)| b.who == at_most).min_by_key(|(_, b)| b.started).map(|(n, _)| *n);
      match victim.and_then(|n| log.remove(&n)) { Some(b) => { let _ = b.stream.shutdown(std::net::Shutdown::Both); } None => return false } }
    let mut m = public_counters().lock().unwrap();
    let s = m.entry(*ip).or_insert(PublicCounter { open_: 0, request: 0, window: std::time::Instant::now() });
    if s.window.elapsed() >= Duration::from_secs(10) { s.window = std::time::Instant::now(); s.request = 0; }
    s.open_ += 1; s.request += 1; PUBLIC_OPEN.fetch_add(1, Ordering::SeqCst); true
}
fn public_enter(ip: &std::net::IpAddr) -> bool {
    if PUBLIC_OPEN.load(Ordering::SeqCst) >= PUBLIC_CONN_LIMIT { return false; }
    let mut m = public_counters().lock().unwrap();
    if m.len() > 4096 { m.retain(|_, s| s.open_ > 0 || s.window.elapsed() < Duration::from_secs(10)); }
    let s = m.entry(*ip).or_insert(PublicCounter { open_: 0, request: 0, window: std::time::Instant::now() });
    if s.window.elapsed() >= Duration::from_secs(10) { s.window = std::time::Instant::now(); s.request = 0; }
    if s.open_ >= PUBLIC_CONNS_PER_IP || s.request >= PUBLIC_REQS_PER_IP { return false; }
    s.open_ += 1; s.request += 1; PUBLIC_OPEN.fetch_add(1, Ordering::SeqCst); true
}
fn public_leave(ip: &std::net::IpAddr) {
    if let Some(s) = public_counters().lock().unwrap().get_mut(ip) { s.open_ = s.open_.saturating_sub(1); }
    PUBLIC_OPEN.fetch_sub(1, Ordering::SeqCst);
}
/// peer addresses: grows while the node runs (nodes learn about each other from their peers)
type Peers = Arc<Mutex<Vec<String>>>;
/// can this be a peer address: http://host:port, no path
pub(crate) fn is_peer_address(u: &str) -> bool {
    match u.strip_prefix("http://") { Some(k) => u.len() <= 80 && k.contains(':') && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b':' || c == b'-' || c == b'[' || c == b']') && k.rsplit(':').next().map(|p| p.parse::<u16>().is_ok()).unwrap_or(false) && crate::peers::host_port(u).is_some(), None => false }
}

/// An entry of `--peers`, `http://host:port` or `<identity>@http://host:port`: the identity to be pinned, and the address that is called. None: no address, nobody is called.
/// The node starts with this, and `join::describe` tells with it whom a folder will call, so that both say the same. An underscore: names in container networks have it
pub(crate) fn peer_entry(entry: &str) -> Option<(Option<String>, String)> {
    let (id, url) = match entry.split_once("@http://") { Some((id, rest)) => (Some(id.to_string()), format!("http://{}", rest)), None => (None, entry.to_string()) };
    let url = url.trim_end_matches('/');
    let plain = url.len() <= 300 && url.strip_prefix("http://").map_or(false, |k| k.bytes().all(|c| c.is_ascii_alphanumeric() || b".:-_[]".contains(&c) || (c == b'%' && k.starts_with('['))));
    (plain && crate::peers::host_port(url).map_or(false, |(host, _)| !host.is_empty())).then(|| (id, url.to_string()))
}
/// all entries of a `--peers` text: those that are called, each address once, and those that are no address. If an address stands there twice, the last identity counts
pub(crate) fn peer_entries(text: &str) -> (Vec<(Option<String>, String)>, Vec<&str>) {
    let (mut called, mut none): (Vec<(Option<String>, String)>, _) = (Vec::new(), Vec::new());
    for e in text.split(',').filter(|e| !e.is_empty()) {
        let Some((id, url)) = peer_entry(e) else { none.push(e); continue };
        match called.iter_mut().find(|c: &&mut (Option<String>, String)| c.1 == url) { Some(c) => if id.is_some() { c.0 = id }, None => called.push((id, url)) }
    }
    (called, none)
}

// ---------------------------------------------------------------- network clock
/// Default largest correction this node takes from its peers' clocks: 10 min. A node setting (--clock-max-correction <seconds>),
/// not a consensus parameter: it only decides how far this node trusts its peers over its own clock; blocks are judged by the same
/// rules whatever it is.
pub const CLOCK_MAX_CORRECTION: i64 = 600_000;
const CLOCK_WARN_EVERY: Duration = Duration::from_secs(600);
/// This node's correction to its own clock, from its peers' clocks (GET /time).
/// The correction is the median of the peers' offsets together with this node's own clock (offset 0), as before, capped at
/// `cap`: peers that lie about the time (even most of them) move this node's clock by at most `cap`, and within the cap the
/// correction is exactly the old one. Only when at least STOP_MIN_PEERS peers answered and the median is still beyond the cap
/// (so most of them agree that this clock is off by more than the cap) does the node stop producing blocks, and warn in /status
/// (`clockWarning`) and in the log until a measurement falls within the cap again. With 0 or 1 answers it only applies the
/// capped correction and keeps producing: one peer (or none) is no reason to stop. Syncing, polling and taking blocks from
/// others never depend on this.
#[derive(Debug, Clone)]
pub struct ClockGuard { pub cap: i64, pub diff: i64, pub needed: Option<i64>, warned: Option<Instant> }
impl ClockGuard {
    /// fewest peer answers in a measurement that can stop block production
    pub const STOP_MIN_PEERS: usize = 2;
    pub fn new(cap: i64) -> Self { ClockGuard { cap: cap.max(0), diff: 0, needed: None, warned: None } }
    /// a correction kept from an earlier run (saat.json), capped; no warning (the next measurement decides)
    pub fn restore(&mut self, diff: i64) { self.diff = diff.clamp(-self.cap, self.cap); }
    /// One measurement from the peers' offsets (ms): (median of the offsets and this node's own 0, number of peer answers).
    /// None without any answer.
    pub fn measure(peer_offsets: &[f64]) -> Option<(i64, usize)> {
        let answers: Vec<f64> = peer_offsets.iter().copied().filter(|x| x.is_finite()).collect();
        if answers.is_empty() { return None; }
        let n = answers.len();
        let mut all = answers;
        all.push(0.0);
        Some((Self::median(&all)?, n))
    }
    /// plain median (ms); None for an empty list
    pub fn median(offsets: &[f64]) -> Option<i64> {
        let mut f: Vec<f64> = offsets.iter().copied().filter(|x| x.is_finite()).collect();
        if f.is_empty() { return None; }
        f.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = f.len();
        let m = if n % 2 == 1 { f[n / 2] } else { (f[n / 2 - 1] + f[n / 2]) / 2.0 };
        Some(m.round().clamp(i64::MIN as f64 / 2.0, i64::MAX as f64 / 2.0) as i64)
    }
    /// Takes a measurement (the median `needed` from `answers` peers). Returns a log line when production stops, while it stays
    /// stopped (every 10 min), and when it resumes.
    pub fn apply(&mut self, needed: i64, answers: usize) -> Option<String> {
        self.diff = needed.clamp(-self.cap, self.cap);
        if needed.abs() <= self.cap || answers < Self::STOP_MIN_PEERS {
            self.warned = None;
            return self.needed.take().map(|_| format!("CLOCK OK AGAIN: correction {} ms is within the {} ms cap; block production resumes", needed, self.cap));
        }
        self.needed = Some(needed);
        if self.warned.map(|w| w.elapsed() < CLOCK_WARN_EVERY).unwrap_or(false) { return None; }
        self.warned = Some(Instant::now());
        Some(format!("CLOCK WARNING: the peers' clocks differ from this machine's clock by {} ms, more than the {} ms cap; this node does not produce blocks until the clock is fixed (correct the system clock, or check the peers)", needed, self.cap))
    }
    pub fn may_produce(&self) -> bool { self.needed.is_none() }
    /// the /status `clockWarning` object; None while the clock is within the cap (then /status has no such key)
    pub fn warning(&self) -> Option<Value> {
        self.needed.map(|n| json!({ "needed": n, "cap": self.cap, "applied": self.diff, "producing": false }))
    }
}

// ---------------------------------------------------------------- helpers
fn local_time() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
fn clock_text() -> String {
    let s = (local_time() / 1000) % 86400;
    format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60)
}
/// command line: --name value pairs (an option without a value counts as "1")
pub fn options(a: Vec<String>) -> HashMap<String, String> {
    let mut o = HashMap::new();
    let mut i = 0;
    while i < a.len() {
        if let Some(name) = a[i].strip_prefix("--") {
            if i + 1 < a.len() && !a[i + 1].starts_with("--") { o.insert(name.to_string(), a[i + 1].clone()); i += 1; } else { o.insert(name.to_string(), "1".into()); }
        }
        i += 1;
    }
    o
}
fn lower_hex(s: &str, height: usize) -> bool {
    s.len() == height && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
/// a small random number generator (only for picking peers and the starting nonce; not for security)
struct Rng(u64);
impl Rng {
    fn new_() -> Rng { Rng(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) ^ ((std::process::id() as u64) << 32) | 1) }
    fn next_(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
}

/// Whom to ask next for the tip: every peer once, in an order made by chance, then all of them again. By chance alone, a peer that lies about its tip and never
/// serves the block could be asked many times in a row while an honest one waits.
///
/// Two things are counted apart. A peer that names a block and does not give it is not asked for a block for a while; its tip is still asked for in every round,
/// so it goes on counting as one that answers, and what the node says of it stays true. It is asked for the block all the same if no other peer has given a
/// good one lately; so is a liar beside a node that gets its blocks unasked, and costs then what it would cost without pauses. A peer that does not even name a tip is not asked at all for a minute, unless all are like that: then our own line is the likely cause.
/// One that takes long to name it (`peer_tip`) is left alone in the same way, or the best way to hold this thread would be to answer slowly each time. What it says
/// counts, and it is asked all the same as long as it is the only one that gives good blocks: a quick peer beside it may be one that is behind, or lies.
struct Turns { round: Vec<String>, about: HashMap<String, About>, longest: Duration, all_mute: bool }
/// What is known of one peer. missed: how often in a row it did not give its block, `last_miss` the last time, `fetch_from` the end of its pause. mute: how often
/// in a row it named no tip, slow: how often it took long over it since its last quick one, `ask_from` the end of the pause for either. useful: when it last gave a good block; a name alone is not worth anything, it costs nothing. awaited: its block, whose
/// chain is being fetched
#[derive(Default)]
struct About { missed: usize, last_miss: Option<Instant>, fetch_from: Option<Instant>, mute: usize, slow: usize, ask_from: Option<Instant>, useful: Option<Instant>, awaited: Option<String> }
impl Turns {
    /// After the first time there is no pause: one request can always go wrong
    const PAUSES: [u64; 4] = [0, 60, 120, 120];
    /// No longer than this for a peer without a tip: what it said last counts for 90 seconds (`Node::live`)
    const MUTE: u64 = 60;
    /// After this long without another miss the next one is a first one again
    const FORGOTTEN: Duration = Duration::from_secs(600);
    /// So long a peer counts as one of use
    const USEFUL: Duration = Duration::from_secs(180);
    /// a quarter of `--peer-drop` at most, so that a found peer is heard several times before it would be dropped
    fn new(drop_after_ms: i64) -> Turns { Turns { round: Vec::new(), about: HashMap::new(), longest: Duration::from_millis(drop_after_ms.max(0) as u64 / 4), all_mute: false } }
    fn next_(&mut self, peers: &[String], r: &mut Rng, now: Instant) -> Option<String> {
        self.about.retain(|p, _| peers.contains(p));
        self.round.retain(|p| peers.contains(p));
        if self.round.is_empty() {
            self.all_mute |= !peers.is_empty() && peers.iter().all(|p| self.about.get(p).map_or(false, |a| a.mute + a.slow > 0));
            self.round = peers.iter().filter(|p| self.all_mute || self.about.get(*p).map_or(true, |a| !later(a.ask_from, now))).cloned().collect();
            for i in (1..self.round.len()).rev() { self.round.swap(i, (r.next_() % (i as u64 + 1)) as usize); }
        }
        self.round.pop()
    }
    /// It named no tip
    fn silent(&mut self, peer: &str, now: Instant) {
        let pause = Duration::from_secs(Self::MUTE).min(self.longest);
        let other = self.other_of_use(peer, now);
        let a = self.about.entry(peer.into()).or_default();
        a.mute += 1;
        a.ask_from = (a.mute > 1 || a.slow > 0 && (other || !a.of_use(now))).then(|| now + pause);
    }
    /// Does another peer give good blocks, one that is in no pause of either kind?
    fn other_of_use(&self, peer: &str, now: Instant) -> bool { self.about.iter().any(|(p, a)| p != peer && a.mute < 2 && !later(a.ask_from, now) && !later(a.fetch_from, now) && a.of_use(now)) }
    /// It named one, and took long over it
    fn slow(&mut self, peer: &str, now: Instant) {
        let pause = Duration::from_secs(Self::MUTE).min(self.longest);
        let other = self.other_of_use(peer, now);
        let a = self.about.entry(peer.into()).or_default();
        (a.slow, a.mute) = (a.slow + a.mute + 1, 0);
        a.ask_from = (a.slow > 1 && (other || !a.of_use(now))).then(|| now + pause);
    }
    /// It named a tip. That ends no pause for blocks: anybody can name a block that we have. The first tip after a time when nobody named one: our line is back,
    /// and what the others did not say in that time does not count
    fn spoke(&mut self, peer: &str) {
        let back = std::mem::take(&mut self.all_mute);
        for (_, a) in self.about.iter_mut().filter(|(p, _)| back || *p == peer) { (a.mute, a.slow, a.ask_from) = (0, 0, None); }
    }
    /// The block whose chain was to be fetched from this peer
    fn awaited(&self, peer: &str) -> Option<String> { self.about.get(peer).and_then(|a| a.awaited.clone()) }
    /// May this one be asked for its block? Not during its pause, unless no other peer has given a good block lately, or all those are in a pause that ends later
    fn may_fetch(&self, peers: &[String], peer: &str, now: Instant) -> bool {
        let Some(own) = self.about.get(peer).and_then(|a| a.fetch_from).filter(|t| *t > now) else { return true };
        let instead = |p: &String, a: &About| a.mute < 2 && a.of_use(now) && a.fetch_from.filter(|t| *t > now).map_or(true, |t| (t, p.as_str()) < (own, peer));
        !peers.iter().filter(|p| *p != peer).any(|p| self.about.get(p).map_or(false, |a| instead(p, a)))
    }
    /// What came of asking for the block `tip`. None: it did not come. Some(None): taken; Some(Some(why)): what the node said to it (`serve_block`)
    fn asked(&mut self, peer: &str, tip: &str, came: Option<Option<&str>>, now: Instant) {
        match came {
            Some(None) => self.served(peer, now),
            // the blocks before it are being fetched: when it is here, it was a good one
            Some(Some("unknown-parent")) => self.about.entry(peer.into()).or_default().awaited = Some(tip.into()),
            // This node ends, or its clock is behind the one of the miner, or the block came from somebody else in the meantime (then only the hash in the
            // answer was looked at, and anybody can write that): it says nothing about the peer
            Some(Some("closed" | "time-ahead" | "exists")) => {}
            _ => {
                let a = self.about.entry(peer.into()).or_default();
                if a.last_miss.map_or(true, |t| now.saturating_duration_since(t) >= Self::FORGOTTEN) { a.missed = 0; }
                let pause = Duration::from_secs(Self::PAUSES[a.missed.min(Self::PAUSES.len() - 1)]).min(self.longest);
                (a.missed, a.last_miss, a.fetch_from) = (a.missed + 1, Some(now), Some(now + pause));
            }
        }
    }
    /// It gave a good block
    fn served(&mut self, peer: &str, now: Instant) {
        let other = self.other_of_use(peer, now);
        let a = self.about.entry(peer.into()).or_default();
        // it was paused in this very turn, for the slow tip before the block
        if a.mute == 0 && !other { a.ask_from = None; }
        (a.missed, a.last_miss, a.fetch_from, a.useful, a.awaited) = (0, None, None, Some(now), None);
    }
}
impl About { fn of_use(&self, now: Instant) -> bool { self.useful.map_or(false, |t| now.saturating_duration_since(t) < Turns::USEFUL) } }
fn later(t: Option<Instant>, now: Instant) -> bool { t.map_or(false, |t| t > now) }
/// A block by its hash from a peer; None if the peer does not give it, or gives something else
fn block_of(peer: &str, hash_: &str) -> Option<Value> { peer_json(&format!("{}/block/{}", peer, hash_), 3000).filter(|b| b["hash"].as_str() == Some(hash_)) }

/// Votes for so many blocks are in one answer of `/finality-votes`; whoever sends more is not read further
const VOTES_LISTED: usize = 4;
/// Signatures of so many signers are read of one block, and so many are sent: the most nodes that a prober can have scores for. A block with more members (the
/// probers can test different nodes) may need the lists of several peers
const SIGNATURES_LISTED: usize = crate::chain::PROBER_NODES_MOST as usize;
/// Reads one answer of `/finality-votes`, of each block the signatures of at most `most` signers. All signatures are handed on first, so that no vote stands
/// behind a slow fetch; the node keeps those of a missing block until it comes (`EarlySigs`). Each is checked here, outside the thread that takes the blocks; a
/// peer passes on only what it has checked itself, so after a false one nothing more of the list is read, and no block is asked for.
/// Then the missing blocks, the lowest first: so one can attach to the other. `fetch`: get the block from the peer that sent the list. Some(true): it is in the
/// chain now; Some(false): it did not come, or what is below it has to be looked for first, and then no other block of this list is asked for; None: not now,
/// which says nothing about the others. Nothing here waits for a block.
fn read_votes(list: &[Value], most: usize, known: impl Fn(&str) -> bool, mut fetch: impl FnMut(&str, i64) -> Option<bool>, mut pass_on: impl FnMut(&str, &str, &str)) {
    let mut blocks: Vec<(i64, &str)> = Vec::new();
    for k in list.iter().take(VOTES_LISTED) {
        let hash_ = match k["ozet"].as_str() { Some(o) if lower_hex(o, 64) => o, _ => continue };
        blocks.push((height_of(k).unwrap_or(i64::MAX), hash_));
        let mut signers = HashSet::new();
        for i in k["imzalar"].as_array().into_iter().flatten() {
            let (address, sig) = match (i["adres"].as_str(), i["imza"].as_str()) { (Some(a), Some(s)) if is_address(a) && lower_hex(s, 128) => (a, s), _ => return };
            if signers.contains(address) { continue; }
            if signers.len() >= most { break; }
            if !crate::chain::sig_valid(address, sig, format!("kilit|{}", hash_).as_bytes()) { return; }
            signers.insert(address);
            pass_on(hash_, address, sig);
        }
    }
    blocks.sort();
    for (height, hash_) in blocks { if !known(hash_) && fetch(hash_, height) == Some(false) { return; } }
}
/// Takes over what a peer says about votes. `busy`: blocks are being fetched; `tip`: the height of ours; `block`: asks the peer for one
fn votes_from(main_: &mpsc::Sender<Event>, peer: &str, list: &[Value], busy: &AtomicBool, tip: &AtomicI64, block: impl Fn(&str) -> Option<Value>) {
    read_votes(list, SIGNATURES_LISTED, |h| ask(main_, Query::BlockKnown(h.to_string())), |h, height| {
        // while blocks are being fetched, one far above ours would only be thrown away again: its chain can not be looked for now
        if busy.load(Ordering::SeqCst) && height > tip.load(Ordering::Relaxed) + 1 { return None; }
        Some(block(h).map_or(false, |b| matches!(serve_block(main_, b, Some(peer.to_string())).as_deref(), None | Some("exists"))))
    }, |h, address, sig| { let _ = main_.send(Event::Sig { hash_: h.into(), address: address.into(), sig: sig.into(), sender: Some(peer.to_string()) }); });
}

// ---------------------------------------------------------------- HTTP (client)
fn parse_parts(v: &[u8]) -> Option<Vec<u8>> {
    let (mut o, mut i) = (Vec::new(), 0usize);
    loop {
        let last_ = v.get(i..)?.windows(2).position(|w| w == b"\r\n")? + i;
        let height = usize::from_str_radix(String::from_utf8_lossy(&v[i..last_]).split(';').next()?.trim(), 16).ok()?;
        if height == 0 { return Some(o); }
        let start = last_ + 2;
        o.extend_from_slice(v.get(start..start + height)?);
        i = start + height + 2;
    }
}
// node-to-node requests: node/peer_http.rs is the only way out (the plain socket code is private to it)
mod balance;
mod handover;
mod locks;
mod miners;
mod offers;
mod peer_http;
pub use peer_http::read_rules;
mod resync_run;
mod discovery;
mod service_file;
mod totals;
/// threads a node made by the setup mines with
pub fn half_the_cores() -> u64 { miners::half() }
use peer_http::{peer_binary, peer_http, peer_json, peer_tip, read_rules_plain, rules_to_compare};

// ---------------------------------------------------------------- events: the chain lives in one thread, everyone sends it events
struct Reply { code_: u16, kind: String, body: Vec<u8>, extra: Vec<(&'static str, String)> }
fn j(code_: u16, v: Value) -> Reply {
    Reply { code_, kind: "application/json; charset=utf-8".into(), body: v.to_string().into_bytes(), extra: vec![("access-control-allow-origin", "*".into())] }
}
/// An answer for this computer's own programs and pages only: without the CORS header a browser does not let another site's page read it.
fn own_only(mut y: Reply) -> Reply { y.extra.retain(|(k, _)| *k != "access-control-allow-origin"); y }
fn ok_() -> Reply { j(200, json!({ "tamam": true })) }
fn error(what: &str) -> Reply { j(400, json!({ "hata": what })) }
/// WALLET GATEWAY: a job a site asks of the wallet. The site leaves the request with the node (/.jj/cuzdan on the gateway); the wallet window on this computer
/// (live picture) sees the request (/wallet-requests), asks the user, has the wallet program do the job, and leaves the result back (/wallet-result).
/// Neither the key nor the password ever reaches the node or the site. state: 0 waiting, 1 ok, 2 rejected
struct GatewayRequest { no: String, site: String, owner: String, work: Value, time_: i64, state: u8, result: Value }
/// jobs sites may request (everything else is rejected)
const GATEWAY_JOBS: [&str; 5] = ["kimlik", "mail-oku", "mail-gonder", "ode", "imzala"];
/// converts a payment amount (a number or text like "1,5"; at most 8 decimals) to units; None if invalid
fn gateway_amount(v: &Value) -> Option<i64> {
    let s = match v { Value::String(s) => s.trim().replace(',', "."), Value::Number(n) => n.to_string(), _ => return None };
    if s.is_empty() || s.len() > 24 || !s.chars().all(|c| c.is_ascii_digit() || c == '.') || s.matches('.').count() > 1 { return None; }
    let (full, fraction) = s.split_once('.').unwrap_or((&s, ""));
    if fraction.len() > 8 || (full.is_empty() && fraction.is_empty()) { return None; }
    let full: i64 = if full.is_empty() { 0 } else { full.parse().ok()? };
    let b = full.checked_mul(UNIT)?.checked_add(format!("{:0<8}", fraction).parse::<i64>().ok()?)?;
    if b > 0 { Some(b) } else { None }
}
/// writes units in a single form ("2.5"): the window shows exactly the text the wallet sends
fn gateway_amount_text(b: i64) -> String { format!("{}.{:08}", b / UNIT, b % UNIT).trim_end_matches('0').trim_end_matches('.').to_string() }
/// What the main loop gives for a request: the answer, or the work that makes it, for the thread of the connection
enum Answer { Now(Reply), Later(Box<dyn FnOnce() -> Reply + Send>) }
impl Answer { fn reply(self) -> Reply { match self { Answer::Now(y) => y, Answer::Later(f) => f() } } }
/// The lines of these blocks as they are stored, up to the first that cannot be read; `one`: the block itself instead of a list
fn blocks_reply(hashes: &[String], one: bool, limit: usize, line: impl Fn(&str) -> Option<Arc<str>>) -> Reply {
    let mut body = Vec::new();
    for h in hashes {
        let Some(l) = line(h) else { break };
        if !one { body.push(if body.is_empty() { b'[' } else { b',' }); }
        body.extend_from_slice(l.as_bytes());
        if body.len() > limit { break; }
    }
    if body.is_empty() && (one || !hashes.is_empty()) { return none(); }
    if !one { if body.is_empty() { body.push(b'['); } body.push(b']'); }
    Reply { body, ..j(200, Value::Null) }
}
fn none() -> Reply { j(404, json!({ "hata": "none" })) }
/// when the name or page does not exist yet: an explanatory page that refreshes itself
fn wait_page(header: &str, description: &str) -> Reply {
    let body = format!("<!doctype html><meta charset=\"utf-8\"><meta http-equiv=\"refresh\" content=\"8\"><title>{b}</title><body style=\"margin:0;background:#1A0D2E;color:#e9e4f5;font:18px/1.7 system-ui,sans-serif;display:grid;place-items:center;min-height:100vh\"><div style=\"max-width:32em;padding:2em;border-left:2px solid #7C3AED\"><h1 style=\"font-weight:300;margin:0 0 .5em\">{b}</h1><p style=\"color:#cfc8de\">{a}</p><p style=\"color:#8d86a0\">This page refreshes itself.</p></div></body>", b = header, a = description);
    Reply { code_: 404, kind: "text/html; charset=utf-8".into(), body: body.into_bytes(), extra: vec![("cache-control", "no-store".into())] }
}
/// BindFresh(name, JJ address, time): whether a binding record could be taken (newer than the binding held and every tombstone covering it, not too old)
/// TombFresh(key, time): whether a signed tombstone is newer than the one held under its key (and not dated in the future)
/// BindHeld(name, JJ address, time): whether the node holds exactly that binding (already verified)
/// VoteQuarantine: whether finality votes are being withheld (votelog.rs)
enum Query { VoteQuarantine, BlockKnown(String), StateKnown(String), BindFresh(String, String, i64), TombFresh(String, i64), BindHeld(String, String, i64) }
enum Event {
    Request { method: String, path_: String, body: Vec<u8>, who: Option<std::net::IpAddr>, plain_net: bool, response: mpsc::Sender<Answer> },
    /// fetched_from: the peer this node itself asked for the block. `sender` may only be an address a pushed request named, so no peer is
    /// dropped because of it
    Block { block: Value, sender: Option<String>, fetched_from: Option<String>, propagate: bool, response: Option<mpsc::Sender<Option<String>>> },
    Sig { hash_: String, address: String, sig: String, sender: Option<String> },
    Query { what: Query, response: mpsc::Sender<bool> },
    FileEntry(Vec<u8>),
    Clock(i64, usize),
    /// a short read of the chain for another thread
    Read(Box<dyn FnOnce(&Chain) + Send>),
    /// deep resync (node/resync_run.rs): what is wanted now; a line for the log and /status; a verified branch (answer: Ok if it was adopted);
    /// a peer that lied and why
    ResyncWant(mpsc::Sender<resync_run::Want>),
    ResyncNote(String),
    /// a line for the log
    Say(String),
    Resynced(Box<resync_run::Found>, mpsc::Sender<Result<(), ()>>),
    RefusePeer(String, String),
    /// the ordinary sync from this peer reached its floor without finding a state to build on
    SyncFloor(String),
    /// finality vote quarantine: the peers' tips (peer, hash, height) and the `oy` records they hold for this node's identity
    VoteSync { tips: Vec<(String, String, i64)>, votes: Vec<Value> },
    /// a peer's /tip answer: its highest v2 final as it claims it (None: no claim) and its pinned identity (final_claims.rs)
    FinalClaim { peer: String, id: Option<String>, claim: Option<fin::Checkpoint> },
    /// entry checkpoint (pin.rs): what the peer's blocks say about it: the checkpoint block and its ancestors, or None if its chain has another block there
    Path { peer: String, path: Option<Vec<String>> },
    /// name bridge: verified bind record (signature and name owner checked in the calling thread)
    Bind { log: Value, sender: Option<String>, response: mpsc::Sender<Result<(), &'static str>> },
    /// name bridge: the name's owner changed (or it expired, or it is gone), the bind is dropped
    Unbind { name_: String, owner: String },
    /// name bridge: result of a periodic re-check that did not drop the bind. ok: the owner was read and matched · !ok: the network could not be read
    BindChecked { name_: String, owner: String, ok: bool },
    /// name bridge: a signed tombstone whose signature is valid and (owner form) whose signer was verified as the name's current owner
    Tomb { log: Value, sender: Option<String>, response: mpsc::Sender<Result<(), &'static str>> },
    /// name bridge: a signed owner tombstone that could not be verified (network unreadable): kept pending, not applied, retried by the re-check thread
    TombPending { log: Value },
    /// name bridge: the re-check thread takes the pending tombstones to retry them
    TombsPendingTake { response: mpsc::Sender<Vec<Value>> },
    /// miner endpoint: current job for this reward address (None if the RandomX rule is not active)
    MiningJob { reward: String, response: mpsc::Sender<Option<Value>> },
    /// miner endpoint: the result found by the miner
    MiningResult { no: u64, nonce: u32, response: mpsc::Sender<Result<(), String>> },
}
fn ask(main_: &mpsc::Sender<Event>, what: Query) -> bool {
    let (g, a) = mpsc::channel();
    main_.send(Event::Query { what, response: g }).is_ok() && a.recv().unwrap_or(false)
}
/// Hands a request to the node. If files of a site manifest are missing (internal code 599), downloads them from the node that sent the manifest, hands them to the node and retries.
fn make_request(main_: &mpsc::Sender<Event>, method: &str, path_: &str, body: Vec<u8>) -> Option<Reply> { make_request_from(main_, method, path_, body, None, false) }
/// who: sender's address if the request came via the public port (for limits and the RandomX penalty); None for internal requests
/// plain_net: the request came over a plain (unencrypted) network connection; under "require" its sender is a client, not a peer
fn make_request_from(main_: &mpsc::Sender<Event>, method: &str, path_: &str, body: Vec<u8>, who: Option<std::net::IpAddr>, plain_net: bool) -> Option<Reply> {
    for kind in 0..2 {
        let (g, a) = mpsc::channel();
        main_.send(Event::Request { method: method.into(), path_: path_.into(), body: body.clone(), who, plain_net, response: g }).ok()?;
        let y = a.recv().ok()?.reply();
        if y.code_ != 599 { return Some(y); }
        if kind == 1 { break; }
        let v: Value = serde_json::from_slice(&y.body).ok()?;
        // the files are fetched from there, so it has to be the address of a node and nothing else
        let Some(sender) = v["kimden"].as_str().filter(|s| is_peer_address(s) || trusted_peers().lock().unwrap().iter().any(|e| e == s)) else { return Some(error("broken")) };
        for x in v["eksik"].as_array().cloned().unwrap_or_default() {
            let (hash_, height) = (x["ozet"].as_str().unwrap_or(""), x["boy"].as_u64().unwrap_or(0) as usize);
            match peer_binary(&format!("{}/file/{}", sender, hash_), 15000) { Some(inner) if inner.len() == height && file_hash(&inner) == hash_ => { main_.send(Event::FileEntry(inner)).ok()?; } _ => return Some(error("missing-file")) }
        }
    }
    Some(error("missing-file"))
}
/// NAME BRIDGE: verifies a bind record and hands it to the node. The signer is recovered from the signature, the name's current address is read from Ethereum
/// (a network request, so it runs in the requesting thread, not in the chain thread); the record is valid if the two match.
fn apply_bind(main_: &mpsc::Sender<Event>, bridge: &BridgeConfig, log: &Value, sender: Option<String>) -> Reply {
    let binding = match bind_decode(log) { Ok(b) => b, Err(n) => return error(n) };
    match check_owner(bridge, &binding.name_, &binding.signer) {
        Err("unreadable") => return j(503, json!({ "hata": "unreadable" })), Err(n) => return error(n),
        Ok(Verdict::NoName) => return error("no-name"), Ok(Verdict::Expired) => return error("expired"), Ok(Verdict::NotOwner) => return error("not-owner"), Ok(Verdict::Owner) => {}
    }
    let (g, a) = mpsc::channel();
    if main_.send(Event::Bind { log: log.clone(), sender, response: g }).is_err() { return error("closed"); }
    match a.recv() { Ok(Ok(())) | Ok(Err("old-version")) => ok_(), Ok(Err(n)) => error(n), Err(_) => error("closed") }
}
/// NAME BRIDGE: verifies a signed tombstone and hands it to the node (see bridge.rs, "signed tombstones", for who may sign one).
/// Owner form: the signer must be the name's CURRENT owner on the external network. JJ form (scoped to bindings pointing to that JJ address): the
/// attached binding record must be one the node holds, or its signer must be the name's current owner. If the external network cannot be read the
/// tombstone is kept PENDING (not applied, not spread) and answered 503 "unreadable"; the re-check thread retries it.
fn apply_unbind(main_: &mpsc::Sender<Event>, bridge: &BridgeConfig, log: &Value, sender: Option<String>) -> Reply {
    let t = match tomb_decode(log) { Ok(t) => t, Err(n) => return error(n) };
    if !ask(main_, Query::TombFresh(t.key(), t.time_)) { return ok_(); }           // already held (or newer), or dated in the future: nothing to do
    let must_own = match &t.by {
        TombBy::Owner(signer) => Some(signer.clone()),
        TombBy::Jj { address, bind_signer, bind_time } => if ask(main_, Query::BindHeld(t.name_.clone(), address.clone(), *bind_time)) { None } else { Some(bind_signer.clone()) },
    };
    if let Some(signer) = must_own {
        match check_owner(bridge, &t.name_, &signer) {
            Ok(Verdict::Owner) => {}
            Ok(_) => return error("not-owner"),
            Err("unreadable") => { let _ = main_.send(Event::TombPending { log: log.clone() }); return j(503, json!({ "hata": "unreadable", "bekliyor": true })); }
            Err(n) => return error(n),
        }
    }
    let (g, a) = mpsc::channel();
    if main_.send(Event::Tomb { log: log.clone(), sender, response: g }).is_err() { return error("closed"); }
    match a.recv() { Ok(Ok(())) | Ok(Err("old-version")) => ok_(), Ok(Err(n)) => error(n), Err(_) => error("closed") }
}
/// So many blocks are fetched one by one before whole runs are asked for
const SINGLES: usize = 10;
const RETRIES: usize = 4;
/// Downloads missing ancestors from a peer and hands them to the node in order (however long the chain is)
/// Downloads missing blocks from a peer going backwards; once a known state is reached, hands them all to the node in order. Limits against attacks:
///  - every downloaded block must have the requested hash (the hash must match its content) and a height exactly one below the previous one
///  - floor: never goes below the pruned state or finality (if no known state is reached by then, this chain cannot be accepted anyway)
///  - a sync started by a block pushed from outside uses a separate slot and lasts at most 10 minutes: internal syncing (peer polling) does not wait for it
/// A few blocks are fetched one by one. More of them, from a peer that this node chose itself, in runs (`GET /blocks/<hash>`, up to 500 in one answer): over a
/// line with 90 ms one block takes about 0.4 s, and a node that was off for a weekend lacks thousands. A request without an answer is repeated a few times,
/// because everything is handed over only at the end, and one broken connection must not throw all of it away.
fn sync_chain(main_: mpsc::Sender<Event>, busy: Arc<AtomicBool>, peer: String, b: Value, b_fetched: bool, floor_: i64, from_public: bool, pin: Option<(i64, String, bool)>) {
    if busy.swap(true, Ordering::SeqCst) { return; }
    let started = Instant::now();
    // the peer's chain does not contain the entry checkpoint: the peer is dropped, but only if this node asked it for that chain (a block
    // pushed by somebody else names any address it likes)
    let other_chain = || { if b_fetched { let _ = main_.send(Event::Path { peer: peer.clone(), path: None }); } };
    // the two limits, asked after every block, also inside a run: a run must not carry the search past them down to the root that all chains share
    let below_pin = |last_height: i64| pin.as_ref().map_or(false, |(height, _, reached)| *reached && last_height <= height + 1);
    let below_floor = |last_height: i64| last_height - 1 <= floor_;
    let mut heap = vec![b];
    // a peer may have no runs to give, or the connection broke: then the next block comes alone, and after a few times all of them
    let (mut said, mut no_runs) = (false, 0);
    loop {
        let last_ = heap.last().unwrap();
        let (prev, last_height) = (last_["onceki"].as_str().unwrap_or("").to_string(), height_of(last_).unwrap_or(-1));
        if ask(&main_, Query::StateKnown(prev.clone())) { break; }
        let drop_it = |m: &Arc<AtomicBool>| m.store(false, Ordering::SeqCst);
        // our chain has the entry checkpoint and this one leaves it below: nothing of it could be taken
        if below_pin(last_height) { other_chain(); drop_it(&busy); return; }
        // the fork lies below what this way can load: only now is a deep resync worth it (node/resync_run.rs)
        if below_floor(last_height) { let _ = main_.send(Event::SyncFloor(peer.clone())); drop_it(&busy); return; }
        if !lower_hex(&prev, 64) || heap.len() > 5_000_000 || (from_public && started.elapsed() > Duration::from_secs(600)) { drop_it(&busy); return; }
        let mut run = None;
        if !from_public && heap.len() > SINGLES && no_runs < 3 {
            match peer_json(&format!("{}/blocks/{}", peer, prev), 20_000) { Some(Value::Array(l)) if !l.is_empty() => { no_runs = 0; run = Some(l); } _ => no_runs += 1 }
        }
        for i in 0..=if from_public { 0 } else { RETRIES } {
            if run.is_some() { break; }
            if i > 0 { std::thread::sleep(Duration::from_secs(1)); }
            run = peer_json(&format!("{}/block/{}", peer, prev), 3000).map(|x| vec![x]);
        }
        let run = match run { Some(l) => l, _ => { if said { let _ = main_.send(Event::Say(format!("fetching from {} broke off after {} blocks; it begins again by itself", peer, heap.len()))); } drop_it(&busy); return; } };
        let (mut want, mut height) = (prev, last_height - 1);
        let had = heap.len();
        for x in run {
            // a run goes further down than needed: what is known already is not looked at
            if heap.len() > had && (below_pin(height + 1) || below_floor(height + 1) || ask(&main_, Query::StateKnown(want.clone()))) { break; }
            // the hash with a finality records field (v2) or without it (as before); add_block decides which one the height needs
            if x["hash"].as_str() != Some(want.as_str()) || (crate::chain::block_hash(&x) != want && block_hash_legacy(&x) != want) || height_of(&x) != Some(height) { drop_it(&busy); return; }
            (want, height) = (x["onceki"].as_str().unwrap_or("").to_string(), height - 1);
            heap.push(x);
        }
        if heap.len() == had { drop_it(&busy); return; }
        if heap.len() > SINGLES && !from_public && !said { said = true; let _ = main_.send(Event::Say(format!("this node is behind {} by more than {} blocks: fetching them", peer, SINGLES))); }
    }
    // the entry checkpoint is not in our chain yet: nothing of this chain is taken before it is known to contain that block
    if let Some((height, hash, false)) = pin {
        match crate::pin::path_to(&heap, height, &hash) {
            None => { other_chain(); busy.store(false, Ordering::SeqCst); return; }
            path => { let _ = main_.send(Event::Path { peer: peer.clone(), path }); }
        }
    }
    if said { let _ = main_.send(Event::Say(format!("{} blocks from {} are here; checking them", heap.len(), peer))); }
    for (i, y) in heap.into_iter().enumerate().rev() {
        let fetched_from = (i > 0 || b_fetched).then(|| peer.clone());
        let _ = main_.send(Event::Block { block: y, sender: None, fetched_from, propagate: false, response: None });
    }
    busy.store(false, Ordering::SeqCst);
}
/// Hands a block fetched from `sender` to the node and waits for its decision (None: accepted)
fn serve_block(main_: &mpsc::Sender<Event>, block: Value, sender: Option<String>) -> Option<String> {
    let (g, a) = mpsc::channel();
    if main_.send(Event::Block { block, fetched_from: sender.clone(), sender, propagate: true, response: Some(g) }).is_err() { return Some("closed".into()); }
    a.recv().unwrap_or(Some("closed".into()))
}

// ---------------------------------------------------------------- node
struct SiteRecord { manifest: Value, version: i64, files: Vec<SiteFile>, height: usize }
struct MailboxRecord { manifest: Value, version: i64, stamp: Option<Value> }
/// a name on another network bound to a JJ address (name bridge). checked: time of the last successful verification (None: reloaded from disk and not
/// verified since this start; such a name does not resolve) · failures: consecutive re-checks that could not read the network (at bind_fail_limit the binding is suspended)
struct BindRecord { log: Value, address: String, time_: i64, owner: String, checked: Option<i64>, failures: u32 }
/// who: reconciliation id (short_id); nodes find each other's missing records by this number
struct EnvelopeRecord { envelope: Value, time_: i64, stamp: Option<Value>, who: u64 }
struct MailRecord { envelope: Value, time_: i64, stamp: Option<Value>, who: u64 }
/// a mail's line in `hizmet.jsonl`
fn mail_record(tag: &str, x: &MailRecord) -> Value { object(vec![("t", Some(json!("mail"))), ("e", Some(json!(tag))), ("zarf", Some(x.envelope.clone())), ("zaman", Some(json!(x.time_))), ("d", x.stamp.clone())]) }
/// Reconciliation id: 64 bits of the hash of the record's "seen" key. Same on every node (does not depend on local time).
fn short_id(key: &str) -> u64 { u64::from_str_radix(&sha(key)[..16], 16).unwrap_or(0) }
/// key for "all buckets of this kind" in the reconciliation memory (real bucket numbers are 0-15)
const ALL_BUCKETS: usize = 99;
/// Trace of the DIFFERENCE of two fingerprints ([count, xor]): count difference and xor of the xors. When two nodes receive the same new record this value does not change;
/// so as long as the difference set stays the same (e.g. old records that could not be fetched), there is no need to fetch the list again.
fn diff_trace(theirs: &Value, our: &Value) -> String {
    let x = |v: &Value| u64::from_str_radix(v[1].as_str().unwrap_or("0"), 16).unwrap_or(0);
    format!("{}|{:016x}", theirs[0].as_i64().unwrap_or(0) - our[0].as_i64().unwrap_or(0), x(theirs) ^ x(our))
}
/// X25519 SubjectPublicKeyInfo prefix of an envelope's ephemeral key (`gecici`), as the wallet writes it
const SPKI_X: &str = "302a300506032b656e032100";
/// A mail or message envelope arriving now must be in the one form wallets write, so the same envelope cannot be stored again
/// under another spelling: an object with no fields other than gecici, iv, etiket, icerik; icerik present; every field that is
/// present, other than icerik, a lower-case hex string of its exact size (gecici the X25519 SPKI prefix + 32 bytes, iv 12 bytes,
/// etiket 16 bytes); icerik a non-empty string. The node cannot open envelopes, so a field may be missing (it is then simply not openable).
fn envelope_canonical(z: &Value) -> bool {
    let o = match z.as_object() { Some(o) => o, None => return false };
    if o.keys().any(|k| !ENVELOPE_FIELDS.contains(&k.as_str())) { return false; }
    let text = |name: &str| o.get(name).map(|v| v.as_str());
    // the encoding of icerik is left to the client (wallets write hex, the prober base64); another spelling of it needs another stamp
    match text("icerik") { Some(Some(i)) if !i.is_empty() => {} _ => return false }
    let sized = |name: &str, n: usize| match text(name) { None => true, Some(Some(x)) => lower_hex(x, n), Some(None) => false };
    sized("iv", 24) && sized("etiket", 32) && match text("gecici") { None => true, Some(Some(g)) => g.len() == 88 && g.starts_with(SPKI_X) && lower_hex(g, 88), Some(None) => false }
}
/// Identity ("seen" key) of a stored mail or message: a hash of the tag and the WHOLE envelope (its four fields in a fixed order),
/// so a copy that only shares a prefix with a real envelope is another record and cannot hide it. Records loaded from disk that
/// were stored before the canonical-form rule get their key the same way from whatever their fields hold.
fn envelope_key(tag: &str, z: &Value) -> String {
    let fields: Map<String, Value> = ENVELOPE_FIELDS.iter().filter_map(|k| z.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
    sha(&format!("{}|{}", tag, Value::Object(fields)))
}
/// Fingerprint of a record set: [count, XOR of the ids]. Order does not matter; the same records on two nodes give the same value.
fn mail_trace(whom: &[u64], bucketed: bool) -> Value {
    let trace = |l: &[u64]| json!([l.len(), format!("{:016x}", l.iter().fold(0u64, |x, k| x ^ k))]);
    if !bucketed { return trace(whom); }
    let mut bucket: Vec<Vec<u64>> = vec![Vec::new(); 16];
    for k in whom { bucket[(k >> 60) as usize].push(*k); }
    json!({ "hepsi": trace(whom), "kova": bucket.iter().map(|l| trace(l)).collect::<Vec<_>>() })
}
/// finality votes in the blocks of the chain file: this node's own, and all of the last blocks by height
#[derive(Default)]
struct LoadedVotes { own: Vec<fin::Link>, recent: BTreeMap<i64, Vec<fin::Vote>> }
struct Node {
    z: Chain, name: String, self_addr: String, port: u16, peers: Peers, candidates: Arc<Mutex<Vec<crate::peers::Announced>>>, rules: Value, difficulty: i64,
    /// peer selection (outgoing / incoming, groups, anchors); `peers` is always its all()
    peer_set: Arc<Mutex<PeerSet>>, tip_seen: (String, Instant), stall_warn_ms: i64, peer_warnings: Vec<String>,
    /// peers whose rules differ from ours only above the tip (rules.rs)
    rule_notes: Arc<Mutex<crate::rules::Notes>>,
    /// finals claimed by peers that this node cannot verify (final_claims.rs): warnings only
    final_claims: crate::final_claims::Claims,
    /// the last branches the halt rule ignored, for /status
    ignored_notes: VecDeque<Value>,
    /// the warning about the start of finality v2 as last logged (`Chain::v2_start_warning`)
    start_warned: Option<String>,
    /// a CONFLICTING FINALITY halt as stored on disk (chain_file.rs), while it is not decided
    stored_halt: Option<crate::chain_file::Halt>,
    /// what this node has verified of its chain file (verified.rs); None without a data directory or without RandomX
    verified: Option<crate::verified::Verified>,
    /// peers whose chain the ordinary sync could not load, and when that was last seen
    sync_floor: HashMap<String, Instant>,
    /// rules.json was looked for beside the first block this run wrote
    rules_on_disk: bool,
    /// the last thing that happened with a deep resync, for /status
    resync_last: Option<Value>,
    /// the files written by `add` that cannot be written at the moment
    appends: std::cell::RefCell<crate::appends::Appends>,
    /// the branch given up for the entry checkpoint, for /status (`pin::Left::json`); kept in join.json
    left_branch: Option<Value>,
    /// the network is a test network of the list (`join::Network::test`)
    test_network: bool,
    /// the built-in miner is on, as far as the options go
    mining: bool,
    /// set by POST /stop
    stopping: bool,
    /// the height each peer last named, and when (only for the live page: nobody checks it)
    peer_heights: Arc<Mutex<HashMap<String, (i64, Instant)>>>,
    /// blocks of the chain that are not in the chain file yet, by hash (`store_blocks`)
    unsaved: crate::appends::Waiting,
    /// where the contents of the blocks are (blocks.rs); None without a data directory: then the chain holds them in memory
    store: Option<ChainFile>,
    /// running totals for /metrics.json
    totals: std::cell::RefCell<totals::Totals>,
    /// finality votes met while the chain file was read, for `load_vote_log`
    loaded_votes: LoadedVotes,
    data: Option<PathBuf>, finality_on: bool, finality_min: usize, identity: Identity, reward: String, faucet: bool,
    /// v1 finality signatures: for blocks this node has, only checked signatures of their members · for others, see early_sigs.rs ·
    /// members by the state before the block (a small memory; `members_after`)
    sigs: HashMap<String, Vec<(String, String)>>, early: crate::early_sigs::EarlySigs, member_sets: HashMap<String, Arc<Vec<String>>>, sig_order: VecDeque<String>, signed_by_me: HashMap<i64, String>,
    clock: ClockGuard, clock_offset: i64, mined: u64,
    envelopes: HashMap<String, Vec<EnvelopeRecord>>, envelope_seen: HashSet<String>,
    mailboxes: BTreeMap<String, MailboxRecord>, mails: HashMap<String, Vec<MailRecord>>, mail_seen: HashSet<String>, mail_bytes: usize,
    offers: crate::offers::Board, takes: crate::takes::Takes, orphans: handover::Orphans,
    sites: BTreeMap<String, SiteRecord>, memory_files: HashMap<String, Vec<u8>>, pending_files: HashMap<String, (usize, i64, Option<String>)>, site_request: u64, file_hold: i64,
    binds: BTreeMap<String, BindRecord>, bridge_on: bool,
    /// name bridge: per name, the time of its last removal (tombstone; a new record must be newer) · failed re-checks before suspension · max age of a new record (ms)
    bind_tombs: BTreeMap<String, i64>, bind_fail_limit: u32, bind_max_age: i64,
    /// name bridge: signed tombstones (shared): key ("name" or "name|JJ address") -> (time, record) · pending: owner tombstones not yet verified
    bind_signed_tombs: BTreeMap<String, (i64, Value)>, bind_pending_tombs: BTreeMap<String, Value>,
    gateway_requests: Vec<GatewayRequest>, gateway_key: String, gateway_wait: i64,
    /// miner endpoint: issued jobs (no -> candidate block, for which tip, job sent to the miner) and the last job of each reward address
    mining_jobs: HashMap<u64, (Value, String, Value)>, mining_last: HashMap<String, (u64, (usize, usize), Instant)>, mining_counter: u64,
    main_: mpsc::Sender<Event>, busy: Arc<AtomicBool>,
    /// slot for syncs started by a block pushed from outside (internal syncing does not wait for it) and the RandomX budget (window start, count)
    busy_public: Arc<AtomicBool>, rx_window: (Instant, u32),
    /// public-port address of the request being handled now; under RandomX, senders of fake proof of work (penalty expiry) and senders of valid blocks
    /// the request being handled came over a plain network connection (p2p.rs: under "require" its sender never becomes a peer)
    request_plain: bool,
    request_from: Option<std::net::IpAddr>, rx_penalty: HashMap<std::net::IpAddr, Instant>, rx_good: HashSet<std::net::IpAddr>,
    /// finality v2: the vote log with its quarantine (votelog.rs), the highest block in the chain file at the start, the peers'
    /// answers the quarantine waits for, when the withheld votes were last logged, the halt reason after conflicting finals, votes seen per voter (to build evidence), and whether
    /// the E/2 no-finality warning is out
    vote_log: VoteLog, file_high: i64, sync_gate: SyncGate, catching_up: bool, withheld_logged: Option<Instant>, halted: Option<String>, seen_votes: VoteMemory, known_voters: (String, HashSet<String>), warned_no_finality: bool,
}
const RX_PUBLIC_BUDGET: u32 = 20;
/// blocks written to the chain file in one go: a long backlog after a disk failure must not hold up the node
const BLOCKS_AT_ONCE: usize = 500;
/// a verified CONFLICTING FINALITY halt and the operator's decision about it (chain_file.rs)
pub(crate) const HALT_FILE: &str = "finality-halt.json";
fn lock_text(l: crate::finality::Lock) -> &'static str { match l { crate::finality::Lock::Open => "open", crate::finality::Lock::Final => "kilit", crate::finality::Lock::Recovery => "recovery" } }
/// { name: value } object; a field without a value (None) is not written (like undefined in JavaScript)
fn object(fields: Vec<(&str, Option<Value>)>) -> Value {
    Value::Object(fields.into_iter().filter_map(|(k, v)| v.map(|v| (k.to_string(), v))).collect())
}
impl Node {
    fn local(&self) -> i64 { local_time() + self.clock_offset }
    fn now_(&self) -> i64 { self.local() + self.clock.diff }
    fn write_(&self, m: &str) { println!("{} {} {}", clock_text(), self.name, m); }
    fn file_(&self, name: &str) -> Option<PathBuf> { self.data.as_ref().map(|v| v.join(name)) }
    /// one line to a file of the data directory that only grows; what happens when the disk refuses: appends.rs
    fn add(&self, name: &str, line_: &Value) {
        if let Some(d) = self.file_(name) { if let Some(m) = self.appends.borrow_mut().add(name, &mut crate::appends::InFile(d), &line_.to_string()) { self.write_(&m); } }
    }
    /// a block, tx or service record goes to everyone except the peer it came from
    fn broadcast(&self, path_: &str, mut body: Value, except: Option<&str>) {
        body["kimden"] = self.self_addr.clone().into();
        for peer in self.peers.lock().unwrap().iter() {
            if Some(peer.as_str()) == except { continue; }
            let (u, g) = (format!("{}{}", peer, path_), body.to_string());
            if path_ == "/take" { std::thread::spawn(move || offers::send_word(|| peer_http("POST", &u, Some(&g), 2000).map(|(code, _)| code), &offers::AGAIN)); continue; }
            if path_ != "/block" { std::thread::spawn(move || { peer_http("POST", &u, Some(&g), 2000); }); continue; }
            let (main_, peers, peer, self_addr, name) = (self.main_.clone(), self.peers.clone(), peer.clone(), self.self_addr.clone(), self.name.clone());
            std::thread::spawn(move || {
                let answer = peer_http("POST", &u, Some(&g), 2000).and_then(|(_, b)| serde_json::from_slice::<Value>(&b).ok());
                if answer.map_or(false, |a| a["sonuc"] == "unknown-parent") { handover::start(main_, peers, peer, self_addr, &name); }
            });
        }
    }
    fn height(&self) -> i64 { self.z.height_at(&self.z.tip) }
    /// peer selection warnings (no new block for a long time; all outgoing peers in one group): kept for /status, logged when they change
    fn check_peer_warnings(&mut self) {
        if self.tip_seen.0 != self.z.tip { self.tip_seen = (self.z.tip.clone(), Instant::now()); }
        let mut w = self.peer_set.lock().unwrap().warnings(Some(self.tip_seen.1.elapsed().as_millis() as i64), self.stall_warn_ms);
        w.extend(handover::warnings(&self.peers.lock().unwrap()));
        let own = self.height();
        w.extend(self.orphans.warning(own, Instant::now()));
        let kinds = |l: &[String]| -> Vec<String> { l.iter().map(|x| x.split(" for ").next().unwrap_or(x).to_string()).collect() };
        if kinds(&w) != kinds(&self.peer_warnings) {
            for x in w.iter().filter(|x| !kinds(&self.peer_warnings).contains(&kinds(&[(*x).clone()])[0])) { self.write_(&format!("PEER WARNING: {}", x)); }
            if w.is_empty() { self.write_("peer warnings cleared"); }
        }
        self.peer_warnings = w;
    }
    /// an unknown node announced itself: not added immediately; the discovery thread probes it first (is it up, is it on the same network)
    fn add_candidate(&self, u: &str) {
        if !is_peer_address(u) || crate::peers::same(u, &self.self_addr) || self.peers.lock().unwrap().iter().any(|e| crate::peers::same(e, u)) { return; }
        if PUBLIC_MODE.load(Ordering::SeqCst) && !trusted(u) {            // public port open: an address clearly pointing to a private network does not even become a candidate (those given by name are checked when connecting)
            let server = u.trim_start_matches("http://"); let host = server.rsplit_once(':').map(|(e, _)| e).unwrap_or(server).trim_matches(|c| c == '[' || c == ']');
            if host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().map(|ip| private_address(&ip)).unwrap_or(false) { return; }
        }
        crate::peers::announce(&mut self.candidates.lock().unwrap(), crate::peers::Announced { url: u.to_string(), by: self.request_from.map_or(String::new(), |ip| crate::peers::group_of_ip(&ip, 0)) });
    }
    fn strict(&self) -> bool {
        self.rules.get("feeHeight").and_then(|v| v.as_i64()).filter(|&b| b != 0).map(|b| self.height() + 1 >= b).unwrap_or(false)
    }
    fn seq(&self, address: &str) -> i64 {
        self.z.state().seq.get(address).copied().unwrap_or(0) + self.z.pending.iter().filter(|t| t["gon"].as_str() == Some(address)).count() as i64
    }
    /// With a data directory the contents of the blocks are read from the chain file (blocks.rs). Before the first block.
    fn open_store(&mut self) {
        let Some(f) = self.file_("zincir.jsonl") else { return };
        let s = ChainFile::new(&f, self.z.config.state_depth.unwrap_or(300).max(1) as usize);
        self.z.contents = Box::new(s.clone());
        self.store = Some(s);
    }
    fn chain_add(&mut self, b: &Value) -> Result<(), &'static str> {
        let r = self.z.add_block(b, self.now_());
        if r.is_ok() { self.totals.borrow_mut().follow(&self.z, Some(b)); }
        if let (Ok(()), Some(h), true) = (&r, b["hash"].as_str(), self.data.is_some()) { self.unsaved.push(h); self.store_blocks(); }
        r
    }
    /// Writes the blocks that are not in the chain file yet, oldest first: usually the one just added, after a disk failure also those it missed.
    fn store_blocks(&mut self) {
        // a chain is never on disk without its rules: a node that started without a rules file writes the rules it uses before the first block
        // (a restart beside a chain without rules.json is refused)
        if !self.rules_on_disk {
            if self.file_("rules.json").map_or(false, |f| !f.exists()) && !self.replace_file("rules.json", &crate::rules::canonical(&self.rules)) { return; }
            self.rules_on_disk = true;
        }
        let Some(f) = self.file_("zincir.jsonl") else { return };
        let mut file = crate::appends::Noted::new(crate::appends::InFile(f));
        let asked = std::cell::RefCell::new(Vec::new());                        // the blocks whose lines were tried, in order: a failure ends the run, so the first ones are those in `file.stored`
        let line_of = |h: &str| {
            let line = match &self.store { Some(s) => s.line(h).map(|l| l.to_string()), None => self.z.block(h).map(|b| b.to_string()) };
            if line.is_some() { asked.borrow_mut().push(h.to_string()); }
            line
        };
        let said = self.unsaved.flush(&mut self.appends.borrow_mut(), "zincir.jsonl", &mut file, &line_of, BLOCKS_AT_ONCE);
        if let Some(s) = &self.store {
            for (h, (line, at)) in asked.borrow().iter().zip(file.stored.iter().zip(&file.at)) { if let Ok(l) = std::str::from_utf8(line) { s.written(h, *at, l.trim_end_matches('\n')); } }
        }
        if let Some(m) = said { self.write_(&m); }
        // the statement about the verified part covers what is on the disk now, in the order of the file, not what still waits
        if let Some(m) = self.verified.as_mut().and_then(|v| v.stored(&file.stored)) { self.write_(&m); }
    }
    /// A branch was given up for the entry checkpoint: said loudly, its blocks moved from the chain file into one beside it, and noted in join.json,
    /// so that /status still says it after a restart
    fn branch_left(&mut self, left: crate::pin::Left) {
        let Some(pin) = self.z.pin.clone() else { return };
        self.write_(&left.text(&pin));
        self.totals.borrow_mut().follow(&self.z, None);                         // while the branch can still be read
        let mut name = None;
        if let Some(f) = self.file_("zincir.jsonl") {
            let set_aside = || crate::chain_file::set_aside(&f, &left.blocks.iter().cloned().collect(), &format!("left-{}", left.after + 1));
            let moved = match &self.store {
                // the places of all blocks behind them change; a block of the branch whose state is still kept stays in memory
                Some(s) => {
                    let keep: Vec<String> = left.blocks.iter().filter(|h| self.z.states.contains_key(*h)).cloned().collect();
                    s.replace(&keep, || { let m = set_aside()?; let cut = m.as_ref().map(|m| Changed::Without(m.cut.clone())); Ok((m, cut)) })
                }
                None => set_aside(),
            };
            match moved {
                Ok(Some(moved)) => {
                    self.appends.borrow_mut().replaced("zincir.jsonl");
                    self.write_(&format!("BRANCH LEFT: its {} blocks are out of the chain file and kept in {}", moved.lines.len(), moved.file.display()));
                    if let Some(m) = self.verified.as_mut().and_then(|v| v.moved(&moved)) { self.write_(&m); }
                    name = moved.file.file_name().map(|n| n.to_string_lossy().to_string());
                }
                Ok(None) => {}
                Err(e) => self.write_(&format!("WARNING: the blocks of the branch could not be moved out of the chain file: {}. They stay in it and are passed over at every start", e)),
            }
        }
        let noted = left.json(name);
        self.left_branch = Some(noted.clone());
        if let Some(v) = self.data.clone() {
            let saved = crate::join::Record::load(&v).and_then(|r| crate::join::Record { left: Some(noted), ..r.unwrap_or_default() }.save(&v));
            if let Err(e) = saved { self.write_(&format!("WARNING: {}", e)); }
        }
    }
    /// Replaces a small file of the data directory in one step (chain_file.rs). False: not possible, the earlier version stays; the log and /status say so.
    fn replace_file(&self, name: &str, text: &str) -> bool {
        let Some(f) = self.file_(name) else { return true };
        let done = crate::chain_file::replace(&f, text.as_bytes());
        if let Some(m) = self.appends.borrow_mut().whole(name, &done) { self.write_(&m); }
        done.is_ok()
    }
    /// None: accepted
    /// Whether the proof of work of a block from the public port will be computed with RandomX (yes if the cheap pre-checks passed)
    fn rx_needed(&self, b: &Value) -> bool {
        let (y, o, h) = match (height_of(b), b["onceki"].as_str(), b["hash"].as_str()) { (Some(y), Some(o), Some(h)) => (y, o, h), _ => return false };
        self.z.rx_on(y) && self.z.states.contains_key(o) && !self.z.is_ignored(o) && !self.z.blocks.contains_key(h) && full(b.get("is")).map(|i| i as f64) == Some(self.z.next_work(o))
    }
    /// Who gets a RandomX computation: an address that sent fake proof of work is penalized for 10 minutes (no more computing for it);
    /// an address that has brought a valid block before never waits; unknown addresses share 20 computations per 10 seconds.
    /// So someone flooding fake blocks neither wears out the node nor delays honest peers' blocks: each of its addresses gets one computation.
    fn rx_budget(&mut self, who: &std::net::IpAddr) -> bool {
        let now_ = Instant::now();
        if self.rx_penalty.get(who).map(|t| *t > now_).unwrap_or(false) { return false; }
        if self.rx_good.contains(who) { return true; }
        if now_.duration_since(self.rx_window.0) >= Duration::from_secs(10) { self.rx_window = (now_, 0); }
        if self.rx_window.1 >= RX_PUBLIC_BUDGET { return false; }
        self.rx_window.1 += 1; true
    }
    fn rx_result(&mut self, who: std::net::IpAddr, good: bool) {
        if good { if self.rx_good.len() < 10_000 { self.rx_good.insert(who); } self.rx_penalty.remove(&who); return; }
        self.rx_good.remove(&who);
        let now_ = Instant::now();
        if self.rx_penalty.len() > 100_000 { self.rx_penalty.retain(|_, t| *t > now_); }
        self.rx_penalty.insert(who, now_ + Duration::from_secs(600));
    }
    fn block_arrived(&mut self, b: &Value, sender: Option<&str>, propagate: bool) -> Option<String> { self.block_arrived_inner(b, sender, propagate, false, false) }
    fn block_arrived_inner(&mut self, b: &Value, sender: Option<&str>, propagate: bool, from_public: bool, fetched: bool) -> Option<String> {
        let rx_from = if from_public && self.rx_needed(b) { self.request_from } else { None };
        if let Some(k) = rx_from { if !self.rx_budget(&k) { return Some("busy".into()); } }
        // plausible height: tip + (blocks expected in the time since the last block) x 10 + 1000. A made-up high chain is not followed.
        let tip_height = self.height();
        let ceiling = match self.z.blocks.get(&self.z.tip).and_then(|x| x.time_()) {
            Some(tz) => { let duration = self.z.config.block_time.unwrap_or(crate::chain::BLOCK_TIME).max(1.0); tip_height + (((self.now_() - tz).max(0) as f64 / duration) * 10.0) as i64 + 1000 }
            None => tip_height + 2_000_000,
        };
        if height_of(b).map(|y| y > ceiling).unwrap_or(false) { return Some("height".into()); }
        let result = self.chain_add(b);
        if let Some(k) = rx_from { match &result { Ok(()) => self.rx_result(k, true), Err("bad-pow") => self.rx_result(k, false), _ => {} } }
        match result {
            Ok(()) => {
                if let Some(l) = self.z.take_left() { self.branch_left(l); }
                if self.stored_halt.is_some() { self.check_stored_halt(); }
                self.report_ignored();
                // a block of an ignored branch is not passed on
                if propagate && !b["hash"].as_str().map_or(false, |h| self.z.is_ignored(h)) { self.broadcast("/block", json!({ "blok": b }), sender); }
                if let Some(h) = b["hash"].as_str() { let h = h.to_string(); self.judge_early(&h); self.finality_check(&h); self.finality_sign(&h, height_of(b).unwrap_or(0)); }
                if let Some(r) = b.get(fin::RECORDS_FIELD) { if let Ok((votes, _)) = fin::parse_records(r) { for v in votes { self.vote_seen(&v); } } }
                self.v2_sign();
                None
            }
            Err("unknown-parent") if sender.is_some() => {
                if from_public || !fetched { self.orphans.seen(height_of(b).unwrap_or(0), Instant::now()); }
                let floor_ = (self.height() - self.z.config.state_depth.unwrap_or(300)).max(self.z.finalized_height);
                let (main_, busy, peer, b) = (self.main_.clone(), if from_public { self.busy_public.clone() } else { self.busy.clone() }, sender.unwrap().to_string(), b.clone());
                let pin = self.z.pin.as_ref().map(|p| (p.height, p.hash.clone(), !self.z.awaits_pin()));
                std::thread::spawn(move || sync_chain(main_, busy, peer, b, fetched, floor_, from_public, pin));
                Some("unknown-parent".into())
            }
            // A clock that is a little behind refuses a good block for a while. That explains the limit once more, and no block that is dated years ahead
            Err("time-ahead") if fetched && crate::chain::full(b.get("zaman")).map_or(true, |z| z > self.now_().saturating_add(self.z.ahead_limit(height_of(b).unwrap_or(0)).saturating_mul(2))) => Some("time-far-ahead".into()),
            Err(n) => Some(n.to_string()),
        }
    }
    // ---- block finality: working nodes (message score above the threshold) sign every new block; a block is finalized once more than two thirds have signed
    fn members(&self, h: &str) -> Vec<String> {
        self.z.blocks.get(h).map(|b| self.members_from(&b.prev.text())).unwrap_or_default()
    }
    /// the members of a block whose parent is `prev`, in address order; empty without that state or with fewer than finality_min
    fn members_from(&self, prev: &str) -> Vec<String> {
        let d = match self.z.states.get(prev) { Some(d) => d, None => return Vec::new() };
        let u: Vec<String> = crate::chain::scores(d, &self.z.config, "mesaj").into_iter().filter(|(_, p)| *p >= THRESHOLD).map(|(a, _)| a).collect();
        if u.len() >= self.finality_min { u } else { Vec::new() }
    }
    /// `members_from`, remembered: asked for every signature that arrives
    fn members_after(&mut self, prev: &str) -> Arc<Vec<String>> {
        if let Some(m) = self.member_sets.get(prev) { return m.clone(); }
        let m = Arc::new(self.members_from(prev));
        if self.member_sets.len() >= 64 { self.member_sets.clear(); }
        if !m.is_empty() { self.member_sets.insert(prev.to_string(), m.clone()); }
        m
    }
    fn finality_check(&mut self, h: &String) {
        if !self.finality_on || self.z.voted_final(h) || !self.z.blocks.contains_key(h) { return; }
        let l = match self.sigs.get(h) { Some(l) => l, None => return };
        let members = self.members(h);
        // `sigs` holds one signature per member, so too few of them cannot make the block final: the chain need not check them all each time
        if members.is_empty() || l.len() * 3 <= members.len() * 2 { return; }
        let sigs: Vec<Value> = l.iter().map(|(a, i)| json!({ "adres": a, "imza": i })).collect();
        self.z.config.finality_members = members;
        let sigs = Value::Array(sigs);
        if self.z.finality(h, &sigs) {
            let height = self.z.height_at(h);
            self.write_(&format!("finalized {} {}", height, &h[..10]));
            if self.z.finality_tip.as_deref() == Some(h.as_str()) { self.replace_file("kilit.json", &json!({ "ozet": h, "yukseklik": height, "imzalar": sigs }).to_string()); }
        }
    }
    /// A v1 finality signature from this node, a client or a peer. Kept and passed on only if its block is here, its signer is a member
    /// for that block (the set `finality_check` uses) and the signature is valid; cheap checks first. If the block is not here yet, the
    /// signature waits in `early` until it is (`judge_early`).
    fn add_sig(&mut self, h: &str, address: &str, sig: &str, sender: Option<&str>) {
        if !lower_hex(h, 64) || !is_address(address) || !lower_hex(sig, 128) { return; }
        if self.sigs.get(h).map(|l| l.iter().any(|(a, _)| a == address)).unwrap_or(false) { return; }
        let valid = || crate::chain::sig_valid(address, sig, format!("kilit|{}", h).as_bytes());
        let prev = match self.z.blocks.get(h) { Some(b) => b.prev.text(), None => {
            let tip = self.z.tip.clone();
            let member = self.members_after(&tip).binary_search_by(|m| m.as_str().cmp(address)).is_ok();
            self.early.offer(h, address, sig, sender.filter(|s| is_peer_address(s)), member, valid);
            return;
        } };
        if self.members_after(&prev).binary_search_by(|m| m.as_str().cmp(address)).is_err() || !valid() { return; }
        self.keep_sig(h, address, sig, sender);
        self.finality_check(&h.to_string());
    }
    /// stores and passes on a checked signature of a member
    fn keep_sig(&mut self, h: &str, address: &str, sig: &str, sender: Option<&str>) {
        if !self.sigs.contains_key(h) {
            if self.sigs.len() > 5000 { if let Some(old) = self.sig_order.pop_front() { self.sigs.remove(&old); } }
            self.sigs.insert(h.to_string(), Vec::new());
            self.sig_order.push_back(h.to_string());
        }
        self.sigs.get_mut(h).unwrap().push((address.to_string(), sig.to_string()));
        self.broadcast("/finality", json!({ "ozet": h, "adres": address, "imza": sig }), sender);
    }
    /// a block arrived: the (already checked) signatures that came before it are kept if their signers are its members, else dropped
    fn judge_early(&mut self, h: &str) {
        let early = self.early.take(h);
        if early.is_empty() { return; }
        let members = match self.z.blocks.get(h).map(|b| b.prev.text()) { Some(prev) => self.members_after(&prev), None => return };
        for x in early { if members.binary_search(&x.address).is_ok() { self.keep_sig(h, &x.address, &x.sig, x.sender.as_deref()); } }
    }
    /// sign the new block at the tip: only one block is signed per height (the first one seen)
    fn finality_sign(&mut self, h: &str, height_field: i64) {
        // with finalityV2Height = H set, V1 signs only below H and while the tip has no v2 data
        if let Some(v2) = self.z.config.finality_v2_height { if height_field >= v2 || self.z.finality_v2_tip().is_some() { return; } }
        if !self.finality_on || h != self.z.tip || self.signed_by_me.contains_key(&height_field) || !self.members(h).contains(&self.identity.address) { return; }
        self.signed_by_me.insert(height_field, h.to_string());
        let (address, sig) = (self.identity.address.clone(), self.identity.sign_(format!("kilit|{}", h).as_bytes()));
        self.add_sig(h, &address, &sig, None);
    }
    // ---- finality v2 (part 4): vote log, signing, gossip, evidence, halt. Inert without finalityV2Height.
    /// A block of the chain file was taken at start: its votes are noted for `load_vote_log` (the blocks are not all in memory afterwards)
    fn note_votes(&mut self, b: &Value) {
        if self.z.config.finality_v2_height.is_none() { return; }
        let Some(Ok((votes, _))) = b.get(fin::RECORDS_FIELD).map(fin::parse_records) else { return };
        if votes.is_empty() { return; }
        let height = height_of(b).unwrap_or(0);
        self.loaded_votes.own.extend(votes.iter().filter(|v| v.voter == self.identity.address).map(|v| v.link.clone()));
        self.loaded_votes.recent.entry(height).or_default().extend(votes);
        // twice what is needed in the end, in case the tip is lower then
        let low = self.height() - 8 * fin::Rules::at(&self.z.config, self.height()).epoch_blocks;
        while self.loaded_votes.recent.first_key_value().map_or(false, |(h, _)| *h <= low) { self.loaded_votes.recent.pop_first(); }
    }
    /// Adds this node's own votes found in the stored blocks to the vote log (one that was missing there: quarantine), and remembers the
    /// votes of the last 4E blocks, so that `/votes-of` can answer after a restart.
    fn load_vote_log(&mut self) {
        if self.z.config.finality_v2_height.is_none() { return; }
        let e = fin::Rules::at(&self.z.config, self.height()).epoch_blocks;
        let from = self.height() - 4 * e;
        let LoadedVotes { own, recent } = std::mem::take(&mut self.loaded_votes);
        let mut recent: Vec<(i64, fin::Vote)> = recent.into_iter().flat_map(|(h, l)| l.into_iter().map(move |v| (h, v))).filter(|(h, _)| *h > from).collect();
        recent.sort();
        for (_, v) in recent { self.remember_vote(&v); }
        if let Some(m) = self.vote_log.learned(own, e) { self.write_(&m); }
    }
    /// Into the vote memory; `VoteMemory::add`. Voters that matter: in an epoch set the tip's branch still holds, candidates, with a
    /// bond, and this node itself (computed once per tip).
    fn remember_vote(&mut self, v: &fin::Vote) -> Option<Option<fin::Vote>> {
        if self.known_voters.0 != self.z.tip {
            let mut s: HashSet<String> = HashSet::from([self.identity.address.clone()]);
            if let Some(f) = self.z.finality_v2_tip() {
                s.extend(f.sets.init.0.iter().filter(|_| f.sets.sets.len() < 3).cloned());
                s.extend(f.sets.sets.values().flat_map(|m| m.0.iter().cloned()));
            }
            s.extend(fin::candidates(self.z.state(), &self.z.config).0);
            s.extend(self.z.state().bonds.0.keys().map(String::from));
            self.known_voters = (self.z.tip.clone(), s);
        }
        let known = &self.known_voters.1;
        self.seen_votes.add(v, &|a| known.contains(a))
    }
    /// finality votes are withheld at the moment (votelog.rs)
    fn vote_quarantine(&self) -> bool {
        self.z.config.finality_v2_height.is_some() && !self.vote_log.is_broken() && !self.vote_log.may_vote_from(self.z.finality_v2_tip().map_or(-1, |f| f.branch.highest_justified().height))
    }
    /// Answers of the peers during the quarantine. Own votes go into the log; `SyncGate` decides when the floor can be set.
    fn vote_sync(&mut self, tips: &[(String, String, i64)], votes: &[Value]) {
        let e = fin::Rules::at(&self.z.config, self.height()).epoch_blocks;
        let own: Vec<fin::Link> = votes.iter().filter_map(|r| fin::Vote::from_text(r["adres"].as_str()?, r["oy"].as_str()?, r["imza"].as_str()?))
            .filter(|v| v.voter == self.identity.address && *v.link.root == *self.z.root && v.sig_ok()).map(|v| v.link).collect();
        if let Some(m) = self.vote_log.learned(own, e) { self.write_(&m); }
        if !self.vote_log.is_waiting() { return; }
        for (peer, h, y) in tips { self.sync_gate.answer(peer, h, *y); }
        let stored = self.z.blocks.values().map(|b| b.height_field).max().unwrap_or(0).max(self.file_high);
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let now = START.get_or_init(Instant::now).elapsed().as_secs();
        let (busy, blocks) = (self.busy.load(Ordering::SeqCst), &self.z.blocks);
        if let Sync::Ready { reported, single_peer } = self.sync_gate.decide(now, stored, busy, &|h| blocks.contains_key(h)) {
            self.sync_gate = SyncGate::default();
            if let Some(m) = self.vote_log.synced(stored, reported, e, single_peer, self.z.config.finality_v2_height.unwrap_or(1)) { self.write_(&m); }
        }
    }
    /// Signs at most one vote for the fork choice's tip (`Chain::vote_choice` + `finality::honest_vote`): only as a member of the
    /// target epoch's set or as a candidate (activity vote), never a double or surrounding vote against the log, and only after
    /// the vote is in the log. Conflicting finals: the node halts. Also the E/2 no-finality warning (it keeps signing).
    fn v2_sign(&mut self) {
        if self.z.config.finality_v2_height.is_none() || self.halted.is_some() { return; }
        // a start from an old disk image (votelog.rs): compared at the first tip that is at most 10 block times old. Also below H, so that
        // the marker knows a height before the first vote
        if self.finality_on {
            let block_time = self.z.config.block_time.unwrap_or(crate::chain::BLOCK_TIME).max(1000.0);
            let recent = self.z.blocks.get(&self.z.tip).and_then(|b| b.time_()).map_or(true, |t| (self.now_() - t) as f64 <= 10.0 * block_time);
            let e = fin::Rules::at(&self.z.config, self.height()).epoch_blocks;
            let at = self.vote_log.at_tip(self.height(), recent, e);
            self.catching_up = at == AtTip::CatchingUp;
            match at { AtTip::Go => {} AtTip::CatchingUp => return, AtTip::Restored(m) => { self.write_(&m); return; } }
        }
        let (tip, j) = match self.z.vote_choice() {
            None => return,
            Some(Err(c)) => { self.halt(&self.z.conflict_text(&c), c.fork); self.submit_evidence(&c); return; }
            Some(Ok(x)) => x,
        };
        if let Some(f) = self.z.finality_v2_tip() {
            let rules = fin::Rules::at(&self.z.config, self.height());
            let gap = self.z.height_at(&self.z.tip) - f.branch.last_finality_block().max(rules.first - 1);
            let half = rules.epoch_blocks / 2;
            if gap > half && !self.warned_no_finality { self.warned_no_finality = true; self.write_(&format!("WARNING: no finality for {} blocks (more than E/2 = {}); still signing", gap, half)); }
            if gap <= half { self.warned_no_finality = false; }
        }
        if !self.finality_on || self.vote_log.is_broken() || tip != self.z.tip || !self.z.v2_may_vote(&self.identity.address) { return; }
        if !self.z.config.v2_on(self.height()) { return; }          // votes target blocks from finalityV2Height on
        // quarantine (votelog.rs): every vote, a candidate's activity vote too
        if !self.vote_log.may_vote_from(j.height) {
            if self.withheld_logged.map_or(true, |t| t.elapsed() >= Duration::from_secs(600)) { self.withheld_logged = Some(Instant::now()); self.write_(&format!("finality vote withheld at {} (highest justified {}): {}", self.height(), j.height, self.vote_log.text())); }
            return;
        }
        if self.withheld_logged.take().is_some() { self.write_(&format!("finality vote quarantine over (highest justified {}): voting again", j.height)); }
        let t = fin::Checkpoint::new(self.z.height_at(&tip), &tip);
        let link = match fin::honest_vote(&self.z.root, self.vote_log.votes(), &t, &j) { Some(l) => l, None => return };
        if !self.vote_log.append(std::slice::from_ref(&link)) { self.write_("WARNING: could not write the finality vote log; vote not sent"); return; }
        let v = fin::Vote { voter: self.identity.address.clone(), sig: self.identity.sign_(link.text().as_bytes()), link };
        if self.z.add_vote(v.clone()).is_ok() { self.broadcast("/vote", fin::vote_record(&v), None); }
    }
    /// CONFLICTING FINALITY: stop mining and signing, keep serving; an operator decides (restart with --finality-checkpoint)
    fn halt(&mut self, why: &str, fork: i64) {
        if self.halted.is_some() { return; }
        self.halted = Some(why.to_string());
        let h = crate::chain_file::Halt { reason: why.to_string(), fork, time: self.now_(), resolved: None };
        if let Some(f) = self.file_(HALT_FILE) { if let Err(e) = crate::own_folders::writes(f.parent().unwrap_or(&f), || h.save(&f)) { self.write_(&format!("WARNING: the halt could not be written to {}: {}; a restart would forget it", f.display(), e)); } }
        self.stored_halt = Some(h);
        self.write_(&format!("CONFLICTING FINALITY: {}. Mining and finality signing STOPPED; the node keeps serving. Operator decision needed: pick the chain to follow and restart with --finality-checkpoint <a block hash on it>", why));
    }
    /// logs the warning about the start of finality v2 at start, or once the start block has been loaded
    fn warn_start(&mut self) {
        let w = self.z.v2_start_warning();
        if w == self.start_warned { return; }
        if let Some(t) = &w { self.write_(&format!("WARNING: {}", t)); }
        self.start_warned = w;
    }
    /// The branches the halt rule newly ignored: a warning, and the slashing evidence found in both branches. Mining and signing go on.
    fn report_ignored(&mut self) {
        for c in self.z.take_ignored() {
            let text = self.z.conflict_text(&c);
            self.write_(&format!("WARNING: a branch is ignored: {}. This node keeps its branch and goes on", text));
            self.ignored_notes.push_back(json!({ "fork": c.fork, "decidedBy": c.theirs.decided.hash, "text": text }));
            if self.ignored_notes.len() > 20 { self.ignored_notes.pop_front(); }
            self.submit_evidence(&c);
        }
    }
    /// evidence from the votes of both sides of a conflict: into the pool and to peers
    fn submit_evidence(&mut self, c: &fin::Conflict) {
        let l: Vec<fin::Evidence> = self.z.conflict_evidence(c).into_iter().filter(|e| self.z.add_evidence(e.clone()).is_ok()).collect();
        if !l.is_empty() { self.write_(&format!("finality evidence against {} members from the conflicting branches", l.len())); }
        for e in l { self.broadcast("/evidence", fin::evidence_record(&e), None); }
    }
    /// a peer that served blocks of an ignored branch or of a chain without the entry checkpoint, or lied in a deep resync, leaves the list until a restart
    fn refuse_peer(&mut self, peer: &str, why: &str) {
        let mut set = self.peer_set.lock().unwrap();
        let known = set.contains(peer);
        set.refuse(peer);
        *self.peers.lock().unwrap() = set.all();
        drop(set);
        trusted_peers().lock().unwrap().retain(|x| x != peer);
        if known { self.write_(&format!("PEER REMOVED ({}) {}", why, peer)); }
    }
    /// Applies a halt stored by an earlier run, once the chain is loaded and after every change of the tip while halted: it stays in force until
    /// the operator's checkpoint is on our chain, above the fork. The decision is stored too.
    fn check_stored_halt(&mut self) {
        use crate::chain_file::Stored;
        use crate::finality::BlockTree;
        let Some(h) = self.stored_halt.clone() else { return };
        let option = self.z.checkpoint.clone().filter(|c| h.resolved.as_ref() != Some(c));
        let on_chain = |x: &str| self.z.height(x).filter(|y| self.z.ancestor_at(&self.z.tip, *y).as_deref() == Some(x));
        match h.state(option.as_deref(), on_chain) {
            Stored::None => {}
            Stored::Halted(why) => {
                if self.halted.as_deref() != Some(why.as_str()) { self.write_(&format!("CONFLICTING FINALITY (stored halt, not decided): {}. Mining and finality signing are STOPPED; decide with --finality-checkpoint <a block hash above the fork>", why)); }
                self.halted = Some(why);
            }
            Stored::Resolved(c) => {
                if h.resolved.as_deref() != Some(c.as_str()) {
                    if let Some(f) = self.file_(HALT_FILE) { if let Err(e) = crate::own_folders::writes(f.parent().unwrap_or(&f), || (crate::chain_file::Halt { resolved: Some(c.clone()), ..h }).save(&f)) { self.write_(&format!("WARNING: the decision could not be written to {}: {}; keep --finality-checkpoint at the next start", f.display(), e)); } }
                    self.write_(&format!("the stored halt is decided: following only chains with block {}", &c[..12.min(c.len())]));
                }
                self.halted = None;
                self.stored_halt = None;
            }
        }
    }
    /// a vote seen (received, or inside a block): if it forms a slashable pair with an earlier vote of the same member, the
    /// evidence goes to the pool and to peers
    fn vote_seen(&mut self, v: &fin::Vote) {
        if self.z.config.finality_v2_height.is_none() { return; }
        let found = match self.remember_vote(v) { Some(f) => f, None => return };
        if v.voter == self.identity.address && *v.link.root == *self.z.root {
            let e = fin::Rules::at(&self.z.config, self.height()).epoch_blocks;
            if let Some(m) = self.vote_log.learned(vec![v.link.clone()], e) { self.write_(&m); }
        }
        if let Some(o) = found {
            let e = fin::Evidence { first: o, second: v.clone() };
            if self.z.add_evidence(e.clone()).is_ok() {
                self.write_(&format!("finality evidence against {}: two slashable votes", &v.voter[24..36.min(v.voter.len())]));
                self.broadcast("/evidence", fin::evidence_record(&e), None);
            }
        }
    }
    /// /status part for finality v2 (null without the key)
    fn v2_status(&self) -> Value {
        if self.z.config.finality_v2_height.is_none() { return Value::Null; }
        let mut st = self.v2_status_inner();
        if let Some(w) = self.z.v2_start_warning() { st["startWarning"] = json!(w); }          // also before finalityV2Height is reached
        st
    }
    fn v2_status_inner(&self) -> Value {
        let f = match self.z.finality_v2_tip() { Some(f) => f, None => return json!({ "active": false, "halted": self.halted, "voteLog": self.vote_log_text(), "voteQuarantine": self.vote_quarantine_json(), "voteWarning": self.vote_warning() }) };
        let br = &f.branch;
        let rules = fin::Rules::at(&self.z.config, self.height() + 1);
        let tip = fin::Checkpoint::new(self.height(), &self.z.tip);
        let set = f.epoch_set_for(&self.z, &tip, &rules);
        let (hj, hf) = (br.highest_justified(), br.highest_final());
        let gap = self.height() - br.last_finality_block().max(rules.first - 1);
        let mut st = json!({ "active": true, "start": br.start.height, "first": rules.first, "justified": { "height": hj.height, "hash": hj.hash }, "final": { "height": hf.height, "hash": hf.hash },
            "finalLock": lock_text(br.lock(hf.height)), "kilit": self.v2_kilit_height(), "epoch": rules.epoch(self.height()), "epochSetSize": set.len(),
            "member": set.contains(&self.identity.address), "candidate": fin::candidates(self.z.state(), &self.z.config).contains(&self.identity.address),
            "recovery": br.lock(hf.height) == fin::Lock::Recovery, "noFinalityBlocks": gap, "warning": gap > rules.epoch_blocks / 2,
            "halted": self.halted, "voteLog": self.vote_log_text(), "voteQuarantine": self.vote_quarantine_json(), "voteWarning": self.vote_warning(), "votes": self.vote_log.votes().len(), "pendingVotes": self.z.pending_votes.len(), "checkpoint": self.z.checkpoint });
        if !self.ignored_notes.is_empty() { st["ignoredBranches"] = json!(self.ignored_notes); }          // the last 20, only if there are any
        if let Some(r) = &self.resync_last { st["resync"] = r.clone(); }          // only once there was one
        let claims = self.final_claims.status(local_time());
        if !claims.is_empty() { st["unverifiedFinals"] = json!(claims); }          // only while there are any
        if self.z.config.bond_height.is_some() {              // without the key /status is unchanged
            let d = self.z.state();
            st["bonds"] = json!({ "count": d.bonds.0.len(), "total": d.bonds.total(), "requiredFrom": f.sets.bonded_from,
                "own": d.bonds.get(&self.identity.address).map(|b| json!({ "amount": b.amount, "since": b.since, "until": b.until })) });
        }
        st
    }
    /// /status: null, or whose votes are withheld, why, and the height a justified block must reach (null before the sync)
    fn vote_quarantine_json(&self) -> Value {
        if !self.vote_quarantine() { return Value::Null; }
        self.vote_log.quarantine().map_or(Value::Null, |(why, height)| json!({ "identity": self.identity.address, "why": why, "waitsForJustified": height }))
    }
    fn vote_warning(&self) -> Value {
        if !self.finality_on { return "this node does not vote: --finality 0".into(); }
        if self.halted.is_some() { return "this node does not vote: halted after conflicting finals".into(); }
        if self.vote_log.is_broken() { return format!("this node does not vote: {}", self.vote_log.text()).into(); }
        if self.catching_up { return "no finality votes until the chain has a recent block".into(); }
        if !self.vote_quarantine() {
            let f = match self.z.finality_v2_tip() { Some(f) => f, None => return self.z.config.finality_v2_height.map_or(Value::Null, |h| format!("finality v2 starts at height {}", h).into()) };
            let rules = fin::Rules::at(&self.z.config, self.height() + 1);
            let set = f.epoch_set_for(&self.z, &fin::Checkpoint::new(self.height(), &self.z.tip), &rules);
            let (me, out) = (&self.identity.address, f.branch.excluded());
            let candidate = fin::candidates(self.z.state(), &self.z.config).contains(me) && !out.contains(me);
            return crate::votelog::no_count_reason(set.contains(me), candidate, set.len(), rules.min_members).map_or(Value::Null, |x| x.into());
        }
        if self.vote_log.is_waiting() { return match self.sync_gate.peers() { 0 => "no peer has answered yet".into(), 1 => "only one peer has answered; waiting up to 10 minutes for a second".into(), _ => Value::Null }; }
        if self.vote_log.text().contains(crate::votelog::SINGLE_PEER) { crate::votelog::SINGLE_PEER.into() } else { Value::Null }
    }
    /// "ok", or why votes are withheld (also "ok" once the highest justified block is above the quarantine's floor)
    fn vote_log_text(&self) -> String { if self.vote_log.is_broken() || self.vote_quarantine() { self.vote_log.text() } else { "ok".into() } }
    /// the highest block shown as "kilit" on the tip's chain: the highest final whose mark is not RECOVERY
    fn v2_kilit_height(&self) -> Option<i64> {
        self.z.finality_v2_tip().and_then(|f| f.branch.highest_kilit()).map(|k| k.height)
    }
    /// a tx signed with the node's identity: fields are written in the given order, the signature is appended last
    fn signed_tx(&self, fields: Vec<(&str, Value)>) -> Value {
        let mut t: Map<String, Value> = fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        if let Some(a) = &self.z.config.network { if !t.contains_key("ag") { t.insert("ag".into(), json!(a)); } }       // on a named network a tx carries the network name
        let sig = self.identity.sign_(Value::Object(t.clone()).to_string().as_bytes());
        t.insert("imza".into(), sig.into());
        Value::Object(t)
    }
    /// reward bind: the node binds its identity to the reward address on chain once, so the service share also goes to the wallet
    fn reward_bind(&mut self) {
        let me = self.identity.address.clone();
        if self.reward == me || self.z.state().reward_address.get(&me) == Some(&self.reward) || self.z.pending.iter().any(|t| t["tur"] == "bag" && t["gon"].as_str() == Some(&me)) { return; }
        let mut fields = vec![("tur", json!("bag")), ("gon", json!(me)), ("odul", json!(self.reward)), ("sira", json!(self.seq(&me)))];
        if let Some(a) = &self.z.config.network { fields.push(("ag", json!(a))); }       // BEFORE the stamp: the stamp must be the last field of the body
        if self.rules.get("feeHeight").and_then(|v| v.as_i64()).unwrap_or(0) != 0 {       // when the rule is active it requires a work stamp
            let pre = { let mut m: Map<String, Value> = fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(); m.insert("damga".into(), json!(0)); let s = Value::Object(m).to_string(); s[..s.len() - 2].to_string() };
            let stamp = (0u64..).find(|n| work_ok(&sha(&format!("{}{}}}", pre, n)), BIND_BITS as i64)).unwrap();
            fields.push(("damga", json!(stamp)));
        }
        let tx = self.signed_tx(fields);
        if self.z.add_tx(&tx).is_none() { self.broadcast("/tx", json!({ "tx": tx }), None); self.write_("reward bind sent"); }
    }

    // ---- MINER ENDPOINT: serves RandomX jobs in the protocol xmrig speaks; the reward goes to the address the miner gave at login
    /// Current job for this reward address. Renewed when the tip or the pending txs change, or after 20 s (so the block time does not go stale).
    fn mining_job(&mut self, reward: &str) -> Option<Value> {
        let height = self.height() + 1;
        if !self.z.rx_on(height) || self.halted.is_some() || !self.clock.may_produce() || self.z.awaits_pin() { return None; }
        if let Some((no, queue, t)) = self.mining_last.get(reward) {
            if let Some((_, tip, work)) = self.mining_jobs.get(no) { if *tip == self.z.tip && *queue == self.z.queue_mark() && t.elapsed() < Duration::from_secs(20) { return Some(work.clone()); } }
        }
        let (b, work) = self.z.candidate(reward, 200, self.now_());
        let key = self.z.rx_key(&self.z.tip, height)?;
        let v2 = self.z.config.randomx_version == 2;
        self.mining_counter += 1;
        let no = self.mining_counter;
        let target = u64::MAX / work.unwrap_or(1).max(1) as u64;
        let json = json!({ "blob": hex::encode(rx_blob(&b, v2, 0)), "job_id": no.to_string(), "target": hex::encode(target.to_le_bytes()), "algo": if v2 { "rx/2" } else { "rx/0" }, "height": height, "seed_hash": hex::encode(key), "is": work.unwrap_or(1) });
        self.mining_jobs.insert(no, (b, self.z.tip.clone(), json.clone()));
        self.mining_jobs.retain(|n, _| *n + 256 > no);
        if self.mining_last.len() > 2000 { self.mining_last.clear(); }
        self.mining_last.insert(reward.to_string(), (no, self.z.queue_mark(), Instant::now()));
        Some(json)
    }
    fn mining_result(&mut self, no: u64, nonce: u32) -> Result<(), String> {
        if !self.clock.may_produce() { return Err("Clock beyond the correction cap".into()); }
        let mut b = match self.mining_jobs.get(&no) { None => return Err("Unknown job".into()), Some((_, tip, _)) if *tip != self.z.tip => return Err("Block expired".into()), Some((candidate, _, _)) => candidate.clone() };
        b["nonce"] = nonce.into();
        let h = block_hash(&b);
        b["hash"] = h.into();
        match self.block_arrived(&b, None, true) {
            None => { self.mined += 1; self.write_(&format!("miner found block {} {}", b["yukseklik"], &b["hash"].as_str().unwrap_or("")[..10])); Ok(()) }
            Some(n) if n == "bad-pow" => Err("Low difficulty share".into()),
            Some(n) => Err(format!("Rejected: {}", n)),
        }
    }

    // ---- files: stored by the hash of their content
    fn file_path(&self, hash_: &str) -> Option<PathBuf> { self.data.as_ref().map(|v| v.join("dosya").join(hash_)) }
    fn file_exists(&self, hash_: &str) -> bool { match self.file_path(hash_) { Some(y) => y.exists(), None => self.memory_files.contains_key(hash_) } }
    /// The stored bytes, only if they still hash to `hash_`: a file changed on disk after it was stored (disk fault, local tampering)
    /// is never served under a hash it does not have. The mismatch is logged once per file; a correct copy written by put_file replaces it.
    fn read_file(&self, hash_: &str) -> Option<Vec<u8>> {
        let inner = match self.file_path(hash_) { Some(y) => std::fs::read(y).ok(), None => self.memory_files.get(hash_).cloned() }?;
        if file_hash(&inner) == hash_ { return Some(inner); }
        static LOGGED: std::sync::OnceLock<Mutex<HashSet<String>>> = std::sync::OnceLock::new();
        let mut logged = LOGGED.get_or_init(|| Mutex::new(HashSet::new())).lock().unwrap();
        if logged.len() > 10_000 { logged.clear(); }
        if logged.insert(hash_.to_string()) { self.write_(&format!("stored file does not match its hash, not served: {}", hash_)); }
        None
    }
    fn put_file(&mut self, content: &[u8]) -> String {
        let hash_ = file_hash(content);
        if !self.file_exists(&hash_) || self.read_file(&hash_).is_none() { match self.file_path(&hash_) { Some(y) => { let _ = std::fs::write(y, content); } None => { self.memory_files.insert(hash_.clone(), content.to_vec()); } } }
        hash_
    }
    fn used(&self) -> HashSet<String> { self.sites.values().flat_map(|s| s.files.iter().map(|d| d.hash_.clone())).collect() }
    /// stray files: a file not listed by any site is deleted when the hold time expires
    fn clean_files(&mut self) {
        if !self.strict() { return; }
        let (k, now_, hold) = (self.used(), local_time(), self.file_hold);
        self.pending_files.retain(|own_hash, (_, time_, _)| !k.contains(own_hash) && now_ - *time_ <= hold);
        let mut deleted = 0;
        if let Some(dir) = self.file_("dosya") {
            for g in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let name = g.file_name().to_string_lossy().to_string();
                if !lower_hex(&name, 64) || k.contains(&name) { continue; }
                let age = g.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
                if age > hold && std::fs::remove_file(g.path()).is_ok() { deleted += 1; }
            }
        } else {
            let pending = &self.pending_files;
            let before = self.memory_files.len();
            self.memory_files.retain(|own_hash, _| k.contains(own_hash) || pending.contains_key(own_hash));
            deleted = before - self.memory_files.len();
        }
        if deleted > 0 { self.write_(&format!("stray files deleted: {}", deleted)); }
    }

    // ---- site, mailbox, mail: content arrives signed by a wallet; the node stores it, spreads it to peers, serves it on request
    /// Ok(None): stored · Ok(Some(missing)): files missing, must be downloaded first · Err: reason
    fn site_quota(&self, owner: &str, height: usize) -> bool {
        if crate::chain::probers_at(&self.z.config, self.height()).iter().any(|d| d == owner) { return true; }
        let (d, height_) = (self.z.state(), self.height());
        let share = ((height + SITE_ALLOWANCE - 1) / SITE_ALLOWANCE).max(1) as i64;
        let named = d.names.values().any(|k| k.owner == owner && name_taken(k, &self.z.config, height_));
        d.balance.get(owner).copied().unwrap_or(0) >= (share - if named { 1 } else { 0 }) * UNIT
    }
    fn is_site_suspended(&self, owner: &str) -> bool { site_suspended().lock().unwrap().get(owner).map(|(first_, _, missing, _)| *missing && self.height() - *first_ > SITE_GRACE.load(Ordering::Relaxed)).unwrap_or(false) }
    /// The stake is checked continuously (in the cleanup round): if missing, a counter starts and the site is suspended when the grace period ends; it reopens when the stake returns.
    fn check_site_stake(&mut self) {
        if !self.strict() { return; }
        let (height, grace) = (self.height(), SITE_GRACE.load(Ordering::Relaxed));
        let states: Vec<(String, bool)> = self.sites.iter().map(|(s, x)| (s.clone(), self.site_quota(s, x.height))).collect();
        let mut log = Vec::new();
        { let mut a = site_suspended().lock().unwrap();
          for (s, quota) in states {
              let short = write_address(&s).map(|j| j.chars().take(12).collect::<String>()).unwrap_or_default();
              match (quota, a.get(&s).copied()) {
                  (true, Some((first_, reported, true, _))) => { a.insert(s, (first_, false, false, height)); if reported { log.push(format!("site reopened: stake returned ({}…)", short)); } }
                  (true, Some((_, _, false, good))) if height - good > grace => { a.remove(&s); }
                  (false, None) => { a.insert(s, (height, false, true, 0)); }
                  (false, Some((first_, false, _, _))) if height - first_ > grace => { a.insert(s, (first_, true, true, 0)); log.push(format!("site suspended: no stake ({}…); its files are kept", short)); }
                  (false, Some((first_, b, false, _))) => { a.insert(s, (first_, b, true, 0)); }
                  _ => {}
              }
          }
          a.retain(|s, _| self.sites.contains_key(s)); }
        for k in log { self.write_(&k); }
    }
    /// Before a file from outside is written to disk: is the signed list valid, is the file listed, is the version newer, does the owner have stake.
    fn site_precheck(&self, manifest: &Value, inner: &[u8]) -> Result<crate::services::Site, &'static str> {
        let r = verify_site(manifest)?;
        if inner.is_empty() || inner.len() > FILE_LIMIT { return Err("size"); }
        let own_hash = file_hash(inner);
        if !r.files.iter().any(|x| x.hash_ == own_hash && x.height == inner.len()) { return Err("not-listed"); }
        if self.sites.get(&r.owner).map(|o| o.version >= r.version).unwrap_or(false) { return Err("old-version"); }
        if self.strict() && !self.site_quota(&r.owner, r.files.iter().map(|x| x.height).sum()) { return Err("no-quota"); }
        Ok(r)
    }
    fn put_site(&mut self, manifest: &Value, sender: Option<&str>, from_disk: bool) -> Result<Option<Vec<Value>>, &'static str> {
        let r = verify_site(manifest)?;
        if self.sites.get(&r.owner).map(|o| o.version >= r.version).unwrap_or(false) { return Err("old-version"); }
        if !from_disk && self.strict() && !self.site_quota(&r.owner, r.files.iter().map(|x| x.height).sum()) { return Err("no-quota"); }      // stake: site_quota (also checked after publishing: check_site_stake)
        let missing: Vec<Value> = r.files.iter().filter(|x| !self.file_exists(&x.hash_)).map(|x| json!({ "ozet": x.hash_, "boy": x.height })).collect();
        if !missing.is_empty() { return if sender.is_some() { Ok(Some(missing)) } else { Err("missing-file") }; }
        let height = r.files.iter().map(|x| x.height).sum();
        self.sites.insert(r.owner, SiteRecord { manifest: manifest.clone(), version: r.version, files: r.files, height });
        if !from_disk { self.add("hizmet.jsonl", &json!({ "t": "site", "beyan": manifest })); self.broadcast("/site", json!({ "beyan": manifest }), sender); }
        Ok(None)
    }
    fn put_mailbox(&mut self, manifest: &Value, sender: Option<&str>, from_disk: bool, stamp: Option<Value>) -> Result<(), &'static str> {
        let (owner, version) = verify_mailbox_manifest(manifest)?;
        if self.mailboxes.get(&owner).map(|o| o.version >= version).unwrap_or(false) { return Err("old-version"); }
        if !from_disk && self.strict() && !stamp_ok(&format!("kutu|{}", sha(&manifest.to_string())), stamp.as_ref(), MAILBOX_BITS) { return Err("stamp"); }       // so nobody can pile up mailbox records by generating unlimited addresses
        if !from_disk { self.add("hizmet.jsonl", &object(vec![("t", Some(json!("kutu"))), ("beyan", Some(manifest.clone())), ("d", stamp.clone())])); self.broadcast("/mailbox-of", object(vec![("beyan", Some(manifest.clone())), ("damga", stamp.clone())]), sender); }
        self.mailboxes.insert(owner, MailboxRecord { manifest: manifest.clone(), version, stamp });
        Ok(())
    }
    fn put_mail(&mut self, tag: &str, envelope: &Value, time_: i64, sender: Option<&str>, from_disk: bool, stamp: Option<Value>) -> Result<(), &'static str> {
        let content = match envelope["icerik"].as_str() { Some(i) if lower_hex(tag, 24) && i.encode_utf16().count() <= MAIL_ENVELOPE_CHARS.load(Ordering::Relaxed) => i, _ => return Err("invalid") };
        if !from_disk && self.strict() {
            if !stamp_ok(&mail_stamp_text(tag, envelope), stamp.as_ref(), MAIL_BITS) { return Err("stamp"); }
            if self.mail_bytes > MAIL_BYTE_LIMIT { return Err("full"); }
        }
        if !from_disk && !envelope_canonical(envelope) { return Err("invalid"); }
        // a peer's mail keeps the time it was first seen, so its month does not start again at every node; never later than now, or it
        // would not expire. The time is no part of the mail's identity (envelope_key): nodes with other times still see the same mail.
        let time_ = time_.min(local_time());
        if !from_disk && sender.is_some() && local_time().saturating_sub(time_) >= MONTH { return Err("expired"); }      // expired mail must not come back from a peer
        let identity = envelope_key(tag, envelope);
        let who = short_id(&identity);
        if !self.mail_seen.insert(identity) { return Err("exists"); }
        let l = self.mails.entry(tag.to_string()).or_default();
        if l.len() >= 500 { return Err("mailbox-full"); }
        let record = MailRecord { envelope: envelope.clone(), time_, stamp: stamp.clone(), who };
        let line_ = mail_record(tag, &record);
        l.push(record);
        self.mail_bytes += content.len();
        if !from_disk {
            self.add("hizmet.jsonl", &line_);
            self.broadcast("/mail", object(vec![("etiket", Some(json!(tag))), ("zarf", Some(envelope.clone())), ("zaman", Some(json!(time_))), ("damga", stamp)]), sender);
        }
        Ok(())
    }
    /// Whether mail or a message from `time_` may leave its file: expired after `life` ms by this computer's clock and by the newest block's time too.
    /// A clock that is far ahead hides records, but must not delete them. Without a block time nothing may go.
    fn expired_for_good(&self, time_: i64, life: i64) -> bool {
        self.z.blocks.get(&self.z.tip).and_then(|b| b.time_()).unwrap_or(0).min(local_time()).saturating_sub(time_) >= life
    }
    /// Reads the message envelopes (`zarflar.jsonl`) back from disk and drops the expired ones from the file (`expired_for_good`).
    fn load_envelopes(&mut self) {
        let text = self.stored_records("zarflar.jsonl");
        let (now_, mut remaining) = (local_time(), String::new());
        for line_ in text.lines() {
            let x: Value = match serde_json::from_str(line_) { Ok(x) => x, Err(_) => continue };
            let time_ = x["t"].as_i64().unwrap_or(0);
            if now_.saturating_sub(time_) >= WEEK {
                if !self.expired_for_good(time_, WEEK) { remaining.push_str(line_); remaining.push('\n'); }
                continue;
            }
            let tag = x["e"].as_str().unwrap_or("").to_string();
            let env_key = envelope_key(&tag, &x["z"]);
            let who = short_id(&env_key);
            if !self.envelope_seen.insert(env_key) { continue; }                    // if the same envelope is in the file twice, one is kept
            self.envelopes.entry(tag).or_default().push(EnvelopeRecord { envelope: x["z"].clone(), time_, stamp: x.get("d").cloned(), who });
            remaining.push_str(line_); remaining.push('\n');
        }
        if remaining != text { self.replace_file("zarflar.jsonl", &remaining); }
    }
    fn load_service_file(&mut self) { let text = self.stored_records("hizmet.jsonl"); self.load_services(&text); }
    /// the whole lines of a record file; damage is dealt with and said (chain_file.rs)
    fn stored_records(&self, name: &str) -> String {
        let Some((text, say)) = self.file_(name).map(|f| crate::chain_file::records(&f)) else { return String::new() };
        for m in say { self.write_(&m); }
        text
    }
    /// Reads the service records (`hizmet.jsonl`) back from disk, and takes out of the file what is no longer needed, if that is worth it (service_file.rs).
    fn load_services(&mut self, text: &str) {
        let now_ = local_time();
        let mut cleaning = service_file::Cleaning::default();
        let field = |manifest: &Value, name: &str| manifest["govde"].as_str().and_then(|g| serde_json::from_str::<Value>(g).ok()).and_then(|g| g[name].as_str().map(String::from)).unwrap_or_default();
        let mut ahead: BTreeMap<u64, (String, usize)> = BTreeMap::new();          // mail stored with a time in the future (earlier versions took it as sent): id -> tag, line
        for (n, line_) in text.lines().enumerate() {
            let k: Value = match serde_json::from_str(line_) { Ok(k) => k, Err(_) => continue };
            match k["t"].as_str() {
                Some("site") => { if let Some(inner) = k["icerik"].as_str() { let inner = base64_decode(inner); self.put_file(&inner); } let r = self.put_site(&k["beyan"], None, true); cleaning.newest(n, "site", &field(&k["beyan"], "sahip"), r.map(|_| ())); }
                Some("kutu") => { let r = self.put_mailbox(&k["beyan"], None, true, k.get("d").cloned()); cleaning.newest(n, "kutu", &field(&k["beyan"], "sahip"), r); }
                Some("bag") => { let r = self.bind_put(&k["kayit"], None, true); cleaning.newest(n, "bag", k["kayit"]["isim"].as_str().unwrap_or(""), r); }
                Some("bag-sil") if k.get("kayit").is_some() => {           // signed (shared) tombstone
                    let (name_, by) = (k["kayit"]["isim"].as_str().unwrap_or(""), k["kayit"]["adres"].as_str().and_then(crate::services::read_address));
                    let r = self.tomb_put(&k["kayit"], None, true);
                    cleaning.newest(n, "bag-sil", &by.map_or(name_.to_string(), |a| tomb_key_jj(name_, &a)), r);
                    if !self.binds.contains_key(name_) { cleaning.removed("bag", name_); }
                }
                Some("bag-sil") => {           // local tombstone (automatic drop): the removal time (older files have none: the removed record's time is used)
                    let name_ = k["isim"].as_str().unwrap_or("").to_string();
                    let removed = self.binds.remove(&name_).map(|b| b.time_);
                    cleaning.removed("bag", &name_);
                    cleaning.removal(n, &name_);
                    if let Some(t) = k["zaman"].as_i64().into_iter().chain(removed).max() { let e = self.bind_tombs.entry(name_).or_insert(t); *e = (*e).max(t); }
                }
                Some("mail") => {
                    let (tag, time_) = (k["e"].as_str().unwrap_or(""), k["zaman"].as_i64().unwrap_or(0));
                    let identity = envelope_key(tag, &k["zarf"]);
                    if cleaning.is_gone(n, &identity) { continue; }
                    let (who, expired) = (short_id(&identity), now_.saturating_sub(time_) >= MONTH);
                    let for_good = expired && self.expired_for_good(time_, MONTH);
                    if ahead.contains_key(&who) {          // the same mail again, with the corrected time written below at an earlier start: that one counts
                        if time_ > now_ { continue; }
                        let first = ahead.remove(&who).map(|(_, n)| n);
                        if for_good { cleaning.expired(&[first.unwrap_or(n), n], &identity); }
                        if let Some(l) = self.mails.get_mut(tag) {
                            if expired { l.retain(|x| x.who != who); self.mail_bytes = self.mail_bytes.saturating_sub(k["zarf"]["icerik"].as_str().map(|i| i.len()).unwrap_or(0)); }
                            for x in l.iter_mut().filter(|x| x.who == who) { x.time_ = time_; }
                            if l.is_empty() { self.mails.remove(tag); }
                        }
                        continue;
                    }
                    if expired {          // not taken back from a peer either
                        if self.mail_seen.insert(identity.clone()) && for_good { cleaning.expired(&[n], &identity); }
                        continue;
                    }
                    if self.put_mail(tag, &k["zarf"], time_, None, true, k.get("d").cloned()).is_ok() && time_ > now_ { ahead.insert(who, (tag.to_string(), n)); }
                }
                Some("mail-gone") => {
                    let ids: Vec<String> = k["ids"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).filter(|x| lower_hex(x, 64)).map(String::from).collect();
                    cleaning.known(&ids);
                    self.mail_seen.extend(ids);
                }
                _ => {}
            }
        }
        if let Some((new, lines)) = cleaning.cleaned(text, &self.bind_tombs) {
            if self.replace_file("hizmet.jsonl", &new) { self.write_(&format!("hizmet.jsonl: {} lines that are no longer needed taken out, {} KB before, {} KB now", lines, text.len() / 1024, new.len() / 1024)); }
        }
        // put_mail gave them the time of this start; written down, so their month does not start again at the next one
        for (who, (tag, _)) in ahead {
            if let Some(x) = self.mails.get(&tag).and_then(|l| l.iter().find(|x| x.who == who)) { self.add("hizmet.jsonl", &mail_record(&tag, x)); }
        }
    }
    /// Name bridge: stores and spreads a verified bind. A newer record for the same name replaces the old one.
    fn bind_put(&mut self, log: &Value, sender: Option<&str>, from_disk: bool) -> Result<(), &'static str> {
        let b = bind_decode(log)?;
        // newer than the binding held and than the name's last removal (tombstone: an older public record cannot be replayed after an unbind);
        // for records arriving now also: not dated in the future, not older than bind_max_age
        bind_fresh(b.time_, self.binds.get(&b.name_).map(|o| o.time_), self.tomb_time(&b.name_, &b.address), if from_disk { None } else { Some((self.now_(), self.bind_max_age)) })?;
        if !from_disk { self.add("hizmet.jsonl", &json!({ "t": "bag", "kayit": log, "sahip": b.signer })); self.broadcast("/bind", json!({ "bag": log }), sender); self.write_(&format!("name bound {}", b.name_)); }
        let checked = if from_disk { None } else { Some(self.now_()) };           // a record arriving now was verified just before (apply_bind)
        // the owner is who signed the record, not what the file says beside it: the re-check asks whether this one holds the name
        self.binds.insert(b.name_, BindRecord { log: log.clone(), address: b.address, time_: b.time_, owner: b.signer, checked, failures: 0 });
        Ok(())
    }
    /// latest tombstone covering a binding of `name_` pointing to `address`: local automatic drop, signed owner tombstone, signed JJ tombstone
    fn tomb_time(&self, name_: &str, address: &str) -> Option<i64> {
        [self.bind_tombs.get(name_).copied(), self.bind_signed_tombs.get(name_).map(|x| x.0), self.bind_signed_tombs.get(&tomb_key_jj(name_, address)).map(|x| x.0)].into_iter().flatten().max()
    }
    /// Name bridge: stores, applies and spreads a verified signed tombstone (forward only per key). Drops the held binding it covers.
    fn tomb_put(&mut self, log: &Value, sender: Option<&str>, from_disk: bool) -> Result<(), &'static str> {
        let t = tomb_decode(log)?;
        let key = t.key();
        tomb_fresh(t.time_, self.bind_signed_tombs.get(&key).map(|x| x.0), if from_disk { None } else { Some(self.now_()) })?;
        if self.bind_pending_tombs.get(&key).and_then(|p| p["zaman"].as_i64()).map(|p| p <= t.time_).unwrap_or(false) { self.bind_pending_tombs.remove(&key); }
        if !from_disk { self.add("hizmet.jsonl", &json!({ "t": "bag-sil", "isim": t.name_, "zaman": t.time_, "kayit": log })); self.broadcast("/unbind", json!({ "bag_sil": log }), sender); }
        self.bind_signed_tombs.insert(key, (t.time_, log.clone()));
        if self.binds.get(&t.name_).map(|b| t.covers(b.time_, &b.address)).unwrap_or(false) {
            self.binds.remove(&t.name_);
            if !from_disk { self.write_(&format!("name bind removed by a signed tombstone ({}) {}", if matches!(t.by, TombBy::Jj { .. }) { "its JJ address" } else { "the name's owner" }, t.name_)); }
        }
        Ok(())
    }
    /// state of a held binding: Verified, Unverified (re-check failing), Unchecked (from the disk, no successful check since this start) or Suspended
    fn bind_state_of(&self, b: &BindRecord) -> BindState {
        match bind_state(b.failures, self.bind_fail_limit) { BindState::Verified | BindState::Unverified if b.checked.is_none() => BindState::Unchecked, s => s }
    }
    /// a binding may be used (resolved, shown as a sender name): verified since this start, and not suspended
    fn bind_usable(&self, b: &BindRecord) -> bool { matches!(self.bind_state_of(b), BindState::Verified | BindState::Unverified) }
    fn bind_active(&self, name_: &str) -> Option<&BindRecord> { self.binds.get(name_).filter(|b| self.bind_usable(b)) }
    fn envelope_count(&self) -> usize { self.envelopes.values().map(|l| l.len()).sum() }
    fn mail_count(&self) -> usize { self.mails.values().map(|l| l.len()).sum() }
    /// reconciliation: ids of the mail or message records on this node
    fn mail_ids(&self, kind: &str) -> Vec<u64> {
        if kind == "mail" { self.mails.values().flat_map(|l| l.iter().map(|x| x.who)).collect() } else { self.envelopes.values().flat_map(|l| l.iter().map(|x| x.who)).collect() }
    }
    /// reconciliation: records for the requested ids (at most 40 records or ~1 MB; the asking node requests the rest in the next round)
    fn serve_mail(&self, kind: &str, wanted: &HashSet<u64>) -> Vec<Value> {
        let (mut o, mut byte) = (Vec::new(), 0usize);
        let mut put = |tag: &str, envelope: &Value, time_: i64, stamp: &Option<Value>, who: u64| -> bool {
            if !wanted.contains(&who) { return true; }
            byte += envelope["icerik"].as_str().map(|i| i.len()).unwrap_or(0);
            o.push(object(vec![("k", Some(json!(format!("{:016x}", who)))), ("etiket", Some(json!(tag))), ("zarf", Some(envelope.clone())), ("zaman", Some(json!(time_))), ("damga", stamp.clone())]));
            o.len() < 40 && byte < 1_000_000
        };
        if kind == "mail" { 'm: for (e, l) in &self.mails { for x in l { if !put(e, &x.envelope, x.time_, &x.stamp, x.who) { break 'm; } } } }
        else { 'z: for (e, l) in &self.envelopes { for x in l { if !put(e, &x.envelope, x.time_, &x.stamp, x.who) { break 'z; } } } }
        o
    }
    /// name, jj1 address or 88-hex address -> site owner
    fn site_owner(&self, name: &str) -> Option<String> {
        if name.len() == 62 && name.starts_with("jj1") && name.bytes().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()) { return read_address(name); }
        if lower_hex(name, 88) { return Some(name.to_string()); }
        if is_bridge_name(name) { return self.bind_active(name).map(|b| b.address.clone()); }           // a name on another network: the JJ address it is bound to (not if suspended or unchecked)
        self.z.state().names.get(name.strip_suffix(".jj").unwrap_or(name)).filter(|k| name_taken(k, &self.z.config, self.height())).map(|k| k.owner.clone())
    }
    /// serves a site file to the browser. An empty path means index.html; an unknown path without an extension also goes to index.html (single-page sites)
    fn serve_site(&mut self, owner: &str, path_of: &str, limited: bool) -> Reply {
        if self.is_site_suspended(owner) { return wait_page("This site is suspended", "The required stake is not at the owner's address. The site reopens by itself when the stake returns."); }
        let x = match self.sites.get(owner) { Some(x) => x, None => return wait_page("This address has no page yet", "The page appears here once it is published.") };
        let mut p = parse_percent(path_of.trim_start_matches('/')).unwrap_or_default();
        if p.is_empty() || p.ends_with('/') { p.push_str("index.html"); }
        let find_ = |y: &str| x.files.iter().find(|d| d.path_ == y);
        let with_extension = p.rsplit_once('.').map(|(_, u)| (1..=12).contains(&u.len()) && u.bytes().all(|c| c.is_ascii_alphanumeric())).unwrap_or(false);
        let log = find_(&p).or_else(|| find_(&format!("{}/index.html", p))).or_else(|| if with_extension { None } else { find_("index.html") });
        let (log, inner) = match log.and_then(|k| self.read_file(&k.hash_).map(|inner| (k, inner))) { Some(x) => x, None => return Reply { code_: 404, kind: "text/plain; charset=utf-8".into(), body: "this file is not on this node".into(), extra: vec![] } };
        let mut extra = vec![("x-jj-hash", log.hash_.clone()), ("x-jj-version", x.version.to_string()), ("cache-control", "no-store".into()), ("access-control-allow-origin", "*".into())];
        if limited { extra.push(("content-security-policy", "sandbox allow-scripts".into())); }
        // a type that is not plain `type/subtype; k=v` is never written into the header (manifests from before the rule may still hold one)
        let kind = if content_type_ok(&log.kind) { log.kind.clone() } else { "application/octet-stream".to_string() };
        let html = kind.starts_with("text/html");
        if html { self.site_request += 1; }
        Reply { code_: 200, kind, body: inner, extra }
    }
    /// the network's public numbers (/.jj/ag on the gateway): no balances, addresses or identities
    /// Network metrics: the network's real numbers and the trend of the last 14 days (public info; the /metrics page shows it).
    /// The part derived from the chain is kept as running totals (node/totals.rs); stored message, mail and peer counts are read fresh on each query.
    /// "real tx" = para, isim, devir. The prober's probe txs are counted separately so they do not inflate activity.
    /// What the live page shows (`setup::Page`, assets/setup). Not on the public port.
    fn live(&self) -> Value {
        let (blocks, mined, earned) = self.totals.borrow_mut().live(&self.z, &self.reward, 11);
        let peers = self.peers.lock().unwrap().clone();
        let heights: Vec<i64> = { let mut l = self.peer_heights.lock().unwrap(); l.retain(|p, (_, t)| peers.contains(p) && t.elapsed() < Duration::from_secs(90)); l.values().map(|x| x.0).collect() };
        json!({ "height": self.height(), "clock": self.now_(), "blocks": blocks, "peers": peers.len(), "answering": heights.len(), "best": heights.iter().max(), "fetching": self.busy.load(Ordering::SeqCst),
            "mining": self.mining, "mined": mined, "earned": earned, "unit": UNIT, "test": self.test_network })
    }
    fn metrics(&self) -> Value {
        let (d, height) = (self.z.state(), self.height());
        let chain_ = self.totals.borrow_mut().json(&self.z);
        let required = if self.z.timed(height + 1) { self.z.next_work(&self.z.tip) } else { 2f64.powi(self.difficulty as i32) };
        let duration = self.rules.get("blockTime").and_then(|v| v.as_f64()).filter(|x| *x > 0.0).unwrap_or(60_000.0);
        let live = json!({ "yukseklik": height, "kesin": self.z.finalized_height, "sonZaman": self.z.blocks.get(&self.z.tip).and_then(|b| b.time_()), "agSaati": self.now_(), "blockTime": duration as i64,
            "arz": d.supply, "hesap": d.balance.values().filter(|m| **m > 0).count(), "isim": d.names.values().filter(|k| name_taken(k, &self.z.config, height)).count(), "site": self.sites.len(),
            "duranMesaj": self.envelope_count(), "duranMail": self.mail_count(), "postaKutusu": self.mailboxes.len(), "disIsim": self.binds.len(), "bekleyenIslem": self.z.pending.len(),
            "kilitUyesi": self.members(&self.z.tip).len(), "bilinenEs": self.peers.lock().unwrap().len(), "gerekenIs": required as i64, "kazmaGucu": required / (duration / 1000.0),
            "minFee": self.rules.get("minFee").and_then(|v| v.as_i64()).unwrap_or(MIN_FEE), "birim": UNIT, "randomx": self.z.rx_on(height + 1), "ad": self.name });
        let mut all_ = live.as_object().cloned().unwrap_or_default();
        if let Some(z) = chain_.as_object() { for (k, v) in z { all_.insert(k.clone(), v.clone()); } }
        Value::Object(all_)
    }
    fn network_status(&self) -> Value {
        let (d, height) = (self.z.state(), self.height());
        let valid: Vec<(&str, i64)> = d.names.iter().filter(|(_, k)| name_taken(k, &self.z.config, height)).map(|(i, k)| (i, k.expiry)).collect();
        json!({ "yukseklik": height, "kesin": self.z.finalized_height, "sonZaman": self.z.blocks.get(&self.z.tip).and_then(|b| b.time_()), "agSaati": self.now_(), "blockTime": self.rules.get("blockTime").filter(|v| v.as_f64().unwrap_or(0.0) != 0.0),
            "dugum": self.members(&self.z.tip).len(), "isimSayisi": valid.len(), "sonIsim": valid.iter().max_by_key(|(_, b)| *b).map(|(i, _)| i), "siteSayisi": self.sites.len(), "zarf": self.envelope_count(), "mail": self.mail_count() })
    }

    // ---- wallet gateway
    fn gateway_authorized(&self, key: &str) -> bool { !key.is_empty() && key == self.gateway_key }
    /// Switches the node's own mining on or off while it runs (POST /mine, for the wallet window on this computer), and keeps the choice for the next
    /// start, unless the command line of that start says otherwise. `reward`: where the JJ go from now on (jj1... or the 88-hex form); None: as it is.
    fn switch_mining(&mut self, on: bool, reward: Option<&str>, (threads, only_idle): (Option<u64>, Option<bool>)) -> Result<(), &'static str> {
        let reward = match reward { Some(a) => Some(reward_address(a).ok_or("reward")?), None => None };
        if let Some(dir) = self.data.clone() {
            let mut kept = vec![("mine", if on { "1" } else { "0" })];
            if let Some(a) = &reward { kept.push(("reward", a)); }
            let threads = threads.map(|n| n.to_string());
            if let Some(n) = &threads { kept.push(("mining-thread", n)); }
            if let Some(x) = only_idle { kept.push(("mine-only-idle", if x { "1" } else { "0" })); }
            if let Err(e) = crate::own_folders::writes(&dir, || crate::join::Record::keep(&dir, &kept)) { self.write_(&e); return Err("not-kept"); }
        }
        if let Some(a) = reward { self.reward = a; }
        miners::set(threads, only_idle);
        if self.mining != on { self.write_(if on { "mining switched on" } else { "mining switched off" }); }
        self.mining = on;
        Ok(())
    }
    /// a pending request counts as rejected when it times out; finished requests are deleted after one minute
    fn gateway_clean(&mut self) {
        let (now_, hold) = (local_time(), self.gateway_wait);
        for k in self.gateway_requests.iter_mut() { if k.state == 0 && now_ - k.time_ > hold { k.state = 2; k.result = json!("zaman-asimi"); k.time_ = now_; } }
        self.gateway_requests.retain(|k| k.state == 0 || now_ - k.time_ < 60_000);
    }
    /// /.jj/cuzdan... on the gateway: the site's page leaves a request (POST) and asks for its result (GET /<no>). `.js`: small helper used by the page.
    fn gateway_site(&mut self, name: &str, server: &str, method: &str, source: &str, remaining: &str, body: &[u8]) -> Reply {
        let uncached = |mut y: Reply| { y.extra.push(("cache-control", "no-store".into())); y };
        if remaining == ".js" { return uncached(Reply { code_: 200, kind: "text/javascript; charset=utf-8".into(), body: include_str!("../gateway.js").as_bytes().to_vec(), extra: vec![] }); }
        self.gateway_clean();
        if method == "POST" && remaining.is_empty() {
            // the request must come from the site's OWN page: another site's page cannot leave a request on this site's behalf (the browser puts the source in the "origin" header)
            if source.split("://").nth(1).unwrap_or("").to_lowercase() != server { return uncached(j(403, json!({ "hata": "kaynak" }))); }
            let owner = match self.site_owner(name) { Some(s) => s, None => return uncached(error("site-yok")) };
            let mut work: Value = match serde_json::from_slice(body) { Ok(v) => v, Err(_) => return uncached(error("bozuk")) };
            if !work["is"].as_str().map(|i| GATEWAY_JOBS.contains(&i)).unwrap_or(false) { return uncached(error("is")); }
            match work["is"].as_str().unwrap_or("") {
                "ode" => {          // recipient and amount are checked here; the request is stored with only these three fields
                    let to = work["kime"].as_str().unwrap_or("").trim().to_string();
                    let unit = match gateway_amount(&work["miktar"]) { Some(b) if !to.is_empty() && to.chars().count() <= 100 => b, _ => return uncached(error("odeme")) };
                    work = json!({ "is": "ode", "kime": to, "miktar": gateway_amount_text(unit) });
                }
                "imzala" => {
                    let text = work["metin"].as_str().unwrap_or("").to_string();
                    if text.trim().is_empty() || text.chars().count() > 2000 { return uncached(error("imza-metni")); }
                    work = json!({ "is": "imzala", "metin": text });
                }
                _ => {}
            }
            if self.gateway_requests.iter().filter(|k| k.state == 0 && k.site == name).count() >= 3 || self.gateway_requests.len() >= 40 { return uncached(j(429, json!({ "hata": "cok-istek" }))); }
            let no = hex::encode(&crate::services::random32()[..16]);
            self.gateway_requests.push(GatewayRequest { no: no.clone(), site: name.to_string(), owner, work, time_: local_time(), state: 0, result: Value::Null });
            return uncached(j(200, json!({ "no": no })));
        }
        if method == "GET" {
            if let Some(no) = remaining.strip_prefix('/') {
                return uncached(match self.gateway_requests.iter().find(|k| k.no == no && k.site == name) {
                    Some(k) => j(200, match k.state { 0 => json!({ "durum": "bekliyor" }), 1 => json!({ "durum": "tamam", "sonuc": k.result }), _ => json!({ "durum": "red", "neden": k.result }) }),
                    None => j(404, json!({ "durum": "yok" })),
                });
            }
        }
        uncached(error("yol"))
    }

    // ---- endpoints
    /// `/block/<hash>`, `/blocks/<hash>` (a run of blocks from this one downward, highest first: at most 500 and about 4 MB, at least one; deep resync) and
    /// `/chain`; None for every other path. Which blocks to send is decided here, from the headers. They are read by whoever asks `Answer::reply`:
    /// the thread of the connection, so that the node goes on meanwhile. Only a chain without a file answers from memory at once.
    fn stored_blocks(&self, full_path: &str) -> Option<Answer> {
        const RUN: usize = 4 * 1024 * 1024;
        let path_ = full_path.split('?').next().unwrap_or("");
        let part = |pre: &str| path_.strip_prefix(pre).filter(|x| lower_hex(x, 64));
        let run = |from: &str, most: usize| { let (mut l, mut x) = (Vec::new(), from.to_string()); while let Some(b) = self.z.blocks.get(&x).filter(|_| l.len() < most) { l.push(x); x = b.prev.text(); } l };
        let (hashes, one, limit) = if let Some(h) = part("/blocks/") { (run(h, 500), false, RUN) } else if let Some(h) = part("/block/") { (run(h, 1), true, RUN) }
            else if path_ == "/chain" { let mut l = self.z.path_(&self.z.tip); l.reverse(); (l, false, usize::MAX) } else { return None };
        if hashes.first().map_or(path_ != "/chain", |h| path_ != "/chain" && self.z.is_ignored(h)) { return Some(Answer::Now(none())); }
        Some(match self.store.clone() {
            Some(s) => Answer::Later(Box::new(move || blocks_reply(&hashes, one, limit, |h| s.line(h)))),
            None => Answer::Now(blocks_reply(&hashes, one, limit, |h| self.z.block(h).map(|b| b.to_string().into()))),
        })
    }
    fn request(&mut self, method: &str, full_path: &str, body: &[u8]) -> Reply {
        if method == "GATEWAY" {           // site gateway: each site at its own address, http://<name>.jj.localhost:<port>/
            let mut part = full_path.splitn(4, '\n');
            let (server, gateway_method, source, path_) = (part.next().unwrap_or(""), part.next().unwrap_or("GET"), part.next().unwrap_or(""), part.next().unwrap_or("/"));
            let path_ = path_.split('?').next().unwrap_or("/");
            if path_ == "/.jj/ag" { let mut y = j(200, self.network_status()); y.extra.push(("cache-control", "no-store".into())); return y; }
            let server = server.to_lowercase();
            let name = match server.split(':').next().unwrap_or("").strip_suffix(".localhost") { Some(a) if !a.is_empty() => a.to_string(), _ => return Reply { code_: 404, kind: "text/plain; charset=utf-8".into(), body: format!("JJ gateway. To open a site: http://<name>.jj.localhost:{}/", self.port + 10).into_bytes(), extra: vec![] } };
            if let Some(remaining) = path_.strip_prefix("/.jj/cuzdan") { return self.gateway_site(&name, &server, gateway_method, source, remaining, body); }
            if path_ == "/.jj/imza" {         // signature check: is a signature the wallet made for a site genuine (anyone may ask; nothing secret is returned). If no site is given, this site is used
                let b: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
                let site = b["site"].as_str().unwrap_or(&name).to_string();
                let valid = match (b["adres"].as_str(), b["metin"].as_str(), b["imza"].as_str()) { (Some(a), Some(m), Some(i)) => crate::chain::sig_valid(a, i, crate::chain::site_sig_message(&site, m).as_bytes()), _ => false };
                let mut y = j(200, json!({ "gecerli": valid, "site": site })); y.extra.push(("cache-control", "no-store".into())); return y;
            }
            return match self.site_owner(&name) { Some(s) => self.serve_site(&s, path_, false), None => wait_page("This name is not on the chain yet", "If you just registered the name, wait for the next block; it takes about a minute.") };
        }
        let (path_, query) = full_path.split_once('?').unwrap_or((full_path, ""));
        let height_ = self.height();
        let outbox = method == "POST";
        let b: Value = if outbox { match serde_json::from_slice(body) { Ok(b) => b, Err(_) if body.is_empty() => json!({}), Err(_) => return error("broken") } } else { Value::Null };
        let sender = b["kimden"].as_str().map(String::from);
        let sender = sender.as_deref();
        // under "require" a sender on a plain connection is served as a client, never taken as a peer
        let client_only = self.request_plain && crate::p2p::context().map(|c| c.mode == crate::p2p::Mode::Require).unwrap_or(false);
        if let Some(k) = sender { if !client_only { self.add_candidate(k); } }
        match (outbox, path_) {
            (_, "/tip") => {
                let mut t = json!({ "tepe": self.z.tip, "yukseklik": height_ });
                if let Some(f) = crate::final_claims::own_final(&self.z) { t["final"] = json!({ "height": f.height, "hash": f.hash }); }          // without v2 data the answer is unchanged
                j(200, t)
            }
            (_, "/rules") => j(200, self.rules.clone()),
            (false, "/metrics.json") => { let mut y = j(200, self.metrics()); y.extra.push(("cache-control", "no-store".into())); y }
            (false, "/live") => own_only(j(200, self.live())),
            (_, "/time") => j(200, json!({ "saat": self.local(), "version": crate::version::PROGRAM })),
            (_, "/confirmed") if self.z.finality_v2_tip().is_some() => {
                // finality v2: "confirmed" is the highest block shown as kilit (a final that is not RECOVERY); ?h=<height> gives the
                // lock mark of one block of the tip's chain: open, kilit or recovery
                let br = &self.z.finality_v2_tip().unwrap().branch;
                let (kilit, last) = self.confirmed_state();
                let balance = last.map(|d| d.balance.json());
                let asked: Option<i64> = query.split('&').find_map(|p| p.strip_prefix("h=")).and_then(|x| x.parse().ok());
                own_only(j(200, json!({ "yukseklik": kilit, "bakiye": balance, "finalityV2": { "final": br.highest_final().height, "kilit": kilit,
                    "lock": asked.map(|h| lock_text(br.lock(h))), "h": asked } })))
            }
            (_, "/confirmed") => own_only(j(200, json!({ "yukseklik": self.z.finalized_height, "bakiye": self.z.finality_tip.as_ref().and_then(|k| self.z.states.get(k)).map(|d| d.balance.json()) }))),
            (_, "/status") => {
                let d = self.z.state();
                let score: Map<String, Value> = crate::chain::all_scores(d, &self.z.config).into_iter().map(|(work, m)| (work, Value::Object(m.into_iter().map(|(a, p)| (a, json!(p))).collect()))).collect();
                let required = if self.z.timed(height_ + 1) { self.z.next_work(&self.z.tip) } else { 2f64.powi(self.difficulty as i32) };
                let final_reward = self.z.finality_tip.as_ref().and_then(|k| self.z.states.get(k)).map(|k| k.balance.get(&self.reward).copied().unwrap_or(0));
                let mut st = json!({ "ad": self.name, "tur": "rust", "adres": self.identity.address, "tepe": self.z.tip, "yukseklik": height_, "kazdigi": self.mined, "arz": d.supply, "bakiye": d.balance.json(), "puan": score,
                    "zarf": self.envelope_count(), "kutu": 0, "bekleyen": self.z.pending.len(), "kilit": self.finality_on, "kilitYuksekligi": self.z.finalized_height, "uye": self.members(&self.z.tip).contains(&self.identity.address),
                    "odul": self.reward, "odulAdres": write_address(&self.reward), "bag": d.reward_address.get(&self.identity.address), "kilitEnAz": self.finality_min, "kapi": self.port + 10, "isimSayisi": d.names.len(),
                    "siteSayisi": self.sites.len(), "siteIstek": self.site_request, "mailSayisi": self.mail_count(), "adresKutu": self.mailboxes.len(), "kesinOdul": final_reward, "kural": self.rules,
                    "gerekenIs": required as i64, "sonZaman": self.z.blocks.get(&self.z.tip).and_then(|b| b.time_()), "agSaati": self.now_(), "saatFarki": self.clock.diff,
                    "bagSayisi": self.binds.len(), "kopru": self.bridge_on, "p2p": crate::p2p::context().map(|c| c.status()), "rulesHash": crate::rules::hash(&self.rules), "esSayisi": self.peers.lock().unwrap().len(), "trafik": { "giden": OUTGOING.load(Ordering::Relaxed), "gelen": INCOMING.load(Ordering::Relaxed) } });
                if self.z.config.finality_v2_height.is_some() { st["finalityV2"] = self.v2_status(); }          // without the key /status is unchanged
                let warnings: Vec<String> = self.peer_warnings.iter().cloned().chain(self.rule_notes.lock().unwrap().lines()).chain(self.final_claims.lines(local_time())).collect();
                if !warnings.is_empty() { st["peerWarnings"] = json!(warnings); }          // only while there is something to warn about
                if self.test_network { st["testNetwork"] = crate::join::TEST_NETWORK.into(); }          // only on a test network of the list (join.rs)
                if let Some(p) = &self.z.pin { st["entryCheckpoint"] = json!({ "height": p.height, "hash": p.hash, "reached": !self.z.awaits_pin() }); if let Some(l) = &self.left_branch { st["entryCheckpoint"]["left"] = l.clone(); } }          // only with an entry checkpoint (pin.rs)
                if let Some(w) = self.clock.warning() { st["clockWarning"] = w; }          // only while the clock is beyond the cap
                let mut disk = self.appends.borrow().warnings();
                disk.extend(self.store.as_ref().and_then(|s| s.status()));
                if !disk.is_empty() { st["diskWarnings"] = json!(disk); }          // only while a file cannot be written, or a stored block not read back
                st["mining"] = self.mining.into();
                st["version"] = crate::version::PROGRAM.into();
                st["peerVersionClaims"] = crate::version::PEERS.lock().unwrap().of(&self.peers.lock().unwrap());          // what they say, not checked
                own_only(j(200, st))
            }
            (_, "/chain") => self.stored_blocks(path_).map_or_else(none, Answer::reply),
            (_, "/bind-tombs") => j(200, Value::Array(self.bind_signed_tombs.values().take(5000).map(|x| x.1.clone()).collect())),        // signed tombstones (shared; local automatic drops are not listed)
            (_, "/binds") => j(200, Value::Array(self.binds.values().take(1000).map(|b| if query.contains("full=1") { json!({ "bag": b.log, "sahip": b.owner }) } else { b.log.clone() }).collect())),
            // wallet gateway, wallet window side: hands out pending site requests and takes results. Calls without the key are rejected.
            // The key comes in the body, never in the address: addresses end up in logs and lists of connections.
            (true, "/wallet-requests") => {
                if !self.gateway_authorized(b["anahtar"].as_str().unwrap_or("")) { return j(403, json!({ "hata": "anahtar" })); }
                self.gateway_clean();
                own_only(j(200, Value::Array(self.gateway_requests.iter().filter(|k| k.state == 0).map(|k| json!({ "no": k.no, "site": k.site, "sahip": k.owner, "is": k.work, "zaman": k.time_ })).collect())))
            }
            (true, "/wallet-result") => {
                if !self.gateway_authorized(b["anahtar"].as_str().unwrap_or("")) { return j(403, json!({ "hata": "anahtar" })); }
                self.gateway_clean();
                match self.gateway_requests.iter_mut().find(|k| k.state == 0 && Some(k.no.as_str()) == b["no"].as_str()) {
                    Some(k) => { if b.get("red").is_some() { k.state = 2; k.result = b["red"].clone(); } else { k.state = 1; k.result = b["sonuc"].clone(); } k.time_ = local_time(); ok_() }
                    None => error("no-request"),
                }
            }
            // starts or stops this node's own mining. With the key of the wallet gateway, which only programs on this computer can read
            (true, "/mine") => {
                if !self.gateway_authorized(b["anahtar"].as_str().unwrap_or("")) { return j(403, json!({ "hata": "anahtar" })); }
                // without "on" only the number of threads or the waiting changes
                let on = match &b["on"] { Value::Null if !b["threads"].is_null() || !b["onlyIdle"].is_null() => self.mining, x => match x.as_bool() { Some(on) => on, None => return error("invalid") } };
                match miners::asked(&b).and_then(|how| self.switch_mining(on, b["reward"].as_str(), how)) { Ok(()) => { let mut l = self.live(); l["miner"] = miners::state(self.mining); own_only(j(200, l)) } Err(why) => error(why) }
            }
            // how it mines, with the same key and not in /status: that would tell everyone whether somebody is at this computer
            (true, "/miner") => {
                if !self.gateway_authorized(b["anahtar"].as_str().unwrap_or("")) { return j(403, json!({ "hata": "anahtar" })); }
                own_only(j(200, json!({ "miner": miners::state(self.mining) })))
            }
            // ends the node, with the same key: the main loop ends after this answer, between two writes
            (true, "/stop") => {
                if !self.gateway_authorized(b["anahtar"].as_str().unwrap_or("")) { return j(403, json!({ "hata": "anahtar" })); }
                self.stopping = true;
                own_only(j(200, json!({ "stopping": true })))
            }
            (_, "/peers") => j(200, json!(*self.peers.lock().unwrap())),
            (true, "/peer") => ok_(),                                      // a node announcing itself: added to the candidate list above
            (_, "/pending") => j(200, json!(self.z.pending.iter().take(500).collect::<Vec<_>>())),
            (_, "/finality-votes") => {
                // ?after=<height>: the asking node already knows the finality votes up to this height; only newer ones are sent (less traffic)
                let after: i64 = query.split('&').find_map(|p| p.strip_prefix("after=")).and_then(|x| x.parse().ok()).unwrap_or(-1);
                let mut last_: Vec<(i64, &Id)> = self.z.finality_votes.iter().filter_map(|h| Some((self.z.blocks.at(h)?.height_field, h))).filter(|x| x.0 > after).collect();
                last_.sort_by_key(|x| -x.0);
                j(200, Value::Array(last_.into_iter().take(VOTES_LISTED).map(|(height, h)| (height, h.text())).map(|(height, h)| json!({ "ozet": h, "yukseklik": height, "imzalar": self.sigs.get(&h).map(|l| l.iter().take(SIGNATURES_LISTED).map(|(a, i)| json!({ "adres": a, "imza": i })).collect::<Vec<_>>()).unwrap_or_default() })).collect()))
            }
            // the votes this node holds for one voter, highest target first, at most 64 (a node that lost its vote log asks for its own)
            (_, "/votes-of") => {
                let voter = query.split('&').find_map(|p| p.strip_prefix("voter=")).unwrap_or("");
                let mut l: Vec<&fin::Vote> = self.seen_votes.of(voter).chain(self.z.pending_votes.iter().filter(|v| v.voter == voter)).collect();
                l.sort_by(|a, b| b.link.target.cmp(&a.link.target).then(a.cmp(b)));
                l.dedup();
                j(200, Value::Array(l.into_iter().take(64).map(fin::vote_record).collect()))
            }
            (true, "/block") => { let r = self.block_arrived_inner(&b["blok"], sender, true, true, false); j(200, json!({ "sonuc": r })) }
            (true, "/vote") => {
                let v = match fin::Vote::from_text(b["adres"].as_str().unwrap_or(""), b["oy"].as_str().unwrap_or(""), b["imza"].as_str().unwrap_or("")) { Some(v) => v, None => return error("format") };
                if *v.link.root != *self.z.root { return j(200, json!({ "sonuc": "oy-root" })); }
                if !v.sig_ok() { return j(200, json!({ "sonuc": "oy-signature" })); }
                self.vote_seen(&v);
                let r = self.z.add_vote(v.clone()).err();
                if r.is_none() { self.broadcast("/vote", fin::vote_record(&v), sender); }
                j(200, json!({ "sonuc": r }))
            }
            (true, "/evidence") => {
                let rec = json!([{ "tur": "kanit", "adres": b["adres"], "oy1": b["oy1"], "imza1": b["imza1"], "oy2": b["oy2"], "imza2": b["imza2"] }]);
                let e = match fin::parse_records(&rec) { Ok((_, mut e)) if e.len() == 1 => e.pop().unwrap(), _ => return error("format") };
                let r = self.z.add_evidence(e.clone()).err();
                if r.is_none() { self.broadcast("/evidence", fin::evidence_record(&e), sender); }
                j(200, json!({ "sonuc": r }))
            }
            (true, "/finality") => { self.add_sig(b["ozet"].as_str().unwrap_or(""), b["adres"].as_str().unwrap_or(""), b["imza"].as_str().unwrap_or(""), sender); ok_() }
            (true, "/tx") => {
                if self.strict() {
                    // queue policy (Chain::admit_tx): per-sender limit, free-record (bag) limits, and who leaves when the queue is full.
                    // A paying tx first replaces the oldest free record; otherwise it must pay more than the cheapest queued tx.
                    let r = self.z.admit_tx(&b["tx"], QUEUE_LIMIT.load(Ordering::Relaxed), QUEUE_PER_SENDER);
                    if r.is_none() { self.broadcast("/tx", json!({ "tx": b["tx"] }), sender); }
                    return j(200, json!({ "sonuc": r }));
                }
                let r = self.z.add_tx(&b["tx"]);
                if r.is_none() { self.broadcast("/tx", json!({ "tx": b["tx"] }), sender); }
                j(200, json!({ "sonuc": r }))
            }
            (true, "/pay") => {          // faucet for testing: the node sends from the JJ it mined itself. Off unless the node runs with --faucet 1.
                if !self.faucet { return j(403, json!({ "hata": "closed" })); }
                let fee = match full(b.get("ucret")).filter(|&u| u != 0) { Some(u) => u, None if self.rules.get("feeHeight").and_then(|v| v.as_i64()).unwrap_or(0) != 0 => self.rules.get("minFee").and_then(|v| v.as_i64()).unwrap_or(MIN_FEE), None => 0 };
                let tx = self.signed_tx(vec![("tur", json!("para")), ("gon", json!(self.identity.address)), ("al", b["al"].clone()), ("miktar", full(b.get("miktar")).map_or(b["miktar"].clone(), Value::from)), ("ucret", json!(fee)), ("sira", json!(self.seq(&self.identity.address)))]);
                let r = self.z.add_tx(&tx);
                if r.is_none() { self.broadcast("/tx", json!({ "tx": tx }), None); }
                j(200, json!({ "sonuc": r }))
            }
            // ---- site: file list signed by the owner + files named by their content
            (true, "/file") => {
                let inner = base64_decode(b["icerik"].as_str().unwrap_or(""));
                if inner.is_empty() || inner.len() > FILE_LIMIT { return error("size"); }
                // file arriving with a signed list: must be listed and the owner must have stake; goes into the separate (signed) pool
                let owner = if b["beyan"].is_object() {
                    let r = match self.site_precheck(&b["beyan"], &inner) { Ok(r) => r, Err(n) => return error(n) };
                    Some(r.owner)
                } else { None };
                if self.strict() {
                    let (k, now_) = (self.used(), local_time());
                    let pendings = self.pending_files.iter().filter(|(own_hash, (_, time_, _))| !k.contains(*own_hash) && now_ - *time_ < self.file_hold);
                    let (mut unsigned, mut signed, mut owners) = (0usize, 0usize, 0usize);
                    for (_, (height, _, s)) in pendings { match s { None => unsigned += height, Some(x) => { signed += height; if Some(x) == owner.as_ref() { owners += height; } } } }
                    let filled = match owner { None => unsigned + inner.len() > PENDING_FILE_LIMIT, Some(_) => owners + inner.len() > SITE_LIMIT };
                    if filled { return error("full"); }
                    // if the signed pool is full, the oldest pending files (not yet in any site) of OTHER owners are removed; the newcomer's own files are not touched.
                    // Even if someone with stake fills the pool and holds it, real publishing does not stop: to keep their files they would have to re-upload continuously.
                    if let Some(s) = owner.as_ref().filter(|_| signed + inner.len() > SIGNED_FILE_LIMIT) {
                        let mut candidates: Vec<(i64, String, usize)> = self.pending_files.iter().filter(|(own_hash, (_, _, x))| !k.contains(*own_hash) && x.as_ref().map(|x| x != s).unwrap_or(false)).map(|(own_hash, (height, time_, _))| (*time_, own_hash.clone(), *height)).collect();
                        candidates.sort();
                        let mut required = signed + inner.len() - SIGNED_FILE_LIMIT;
                        for (_, own_hash, height) in candidates {
                            if required == 0 { break; }
                            self.pending_files.remove(&own_hash);
                            match self.file_path(&own_hash) { Some(y) => { let _ = std::fs::remove_file(y); } None => { self.memory_files.remove(&own_hash); } }
                            required = required.saturating_sub(height);
                        }
                        if required > 0 { return error("full"); }
                    }
                }
                let own_hash = self.put_file(&inner);
                self.pending_files.insert(own_hash.clone(), (inner.len(), local_time(), owner));
                j(200, json!({ "ozet": own_hash }))
            }
            (true, "/site") => {
                // if content is given, a single-file (legacy) publish: the list and stake are verified first, then it is written to disk (unsigned junk never reaches the disk)
                if let Some(inner) = b["icerik"].as_str().filter(|s| !s.is_empty()) {
                    let inner = base64_decode(inner);
                    if let Err(n) = self.site_precheck(&b["beyan"], &inner) { return error(n); }
                    self.put_file(&inner);
                }
                match self.put_site(&b["beyan"], sender, false) { Ok(None) => ok_(), Ok(Some(missing)) => j(599, json!({ "eksik": missing, "kimden": sender })), Err(n) => error(n) }
            }
            (_, "/sites") => j(200, Value::Array(self.sites.iter().map(|(owner, x)| json!({ "askida": self.is_site_suspended(owner), "sahip": owner, "adres": write_address(owner), "surum": x.version, "boy": x.height, "dosya": x.files.len(), "ozetler": x.files.iter().take(40).map(|d| &d.hash_).collect::<Vec<_>>() })).collect())),
            // ---- name (.jj): returns the record on the chain
            (_, "/name-list") => j(200, json!(self.z.state().names.iter().filter(|(_, k)| name_taken(k, &self.z.config, height_)).map(|(i, _)| i).take(500).collect::<Vec<_>>())),
            // ---- mailbox manifest and mail
            (true, "/mailbox-of") => match self.put_mailbox(&b["beyan"], sender, false, b.get("damga").cloned()) { Ok(()) | Err("old-version") => ok_(), Err(n) => error(n) },
            (_, "/mailboxes") => j(200, Value::Array(self.mailboxes.values().map(|k| k.manifest.clone()).collect())),
            (_, "/mailboxes-stamped") => j(200, Value::Array(self.mailboxes.values().map(|k| object(vec![("beyan", Some(k.manifest.clone())), ("damga", k.stamp.clone())])).collect())),      // node-to-node reconciliation: with stamps
            // ---- reconciliation: a node that was down fetches the mail and messages it missed from a peer. First a short fingerprint is compared;
            //      if different, which of the 16 buckets differ, then that bucket's ids, and finally only the missing records are requested.
            (true, "/offer") => self.put_offer(&b, sender),
            (false, "/offers" | "/offers-all" | "/offers-trace") => self.offer_list(path_),
            (true, "/take") => self.put_take(&b, sender),
            (false, "/takes-all" | "/takes-trace") => self.take_list(path_),
            (false, _) if path_.starts_with("/takes/") => self.take_list(path_),
            (false, "/mail-summary") => {
                let bucketed = query.split('&').any(|p| p == "bucket=1");
                j(200, json!({ "mail": mail_trace(&self.mail_ids("mail"), bucketed), "zarf": mail_trace(&self.mail_ids("zarf"), bucketed) }))
            }
            (false, "/mail-ids") | (false, "/mail-fetch") => {
                let get_json = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name).and_then(|x| x.strip_prefix('=')));
                let kind = match get_json("kind") { Some(t) if t == "mail" || t == "zarf" => t, _ => return error("invalid") };
                if path_ == "/mail-ids" {
                    let bucket = match get_json("bucket").and_then(|k| u64::from_str_radix(k, 16).ok()) { Some(k) if k < 16 => k, _ => return error("invalid") };
                    return j(200, json!(self.mail_ids(kind).iter().filter(|k| *k >> 60 == bucket).map(|k| format!("{:016x}", k)).collect::<Vec<_>>()));
                }
                let wanted: HashSet<u64> = get_json("k").unwrap_or("").split(',').filter(|x| lower_hex(x, 16)).take(40).filter_map(|x| u64::from_str_radix(x, 16).ok()).collect();
                j(200, Value::Array(self.serve_mail(kind, &wanted)))
            }
            (true, "/mail") => {
                let time_ = match b["zaman"].as_f64() { Some(z) if sender.is_some() => z as i64, _ => local_time() };
                match self.put_mail(b["etiket"].as_str().unwrap_or(""), &b["zarf"], time_, sender, false, b.get("damga").cloned()) { Ok(()) | Err("exists") => ok_(), Err(n) => error(n) }
            }
            // ---- message relay: stores the encrypted envelope by its tag, serves it on request. Cannot read its content or who sent it.
            (true, "/envelope") => {
                let tag = match (b["etiket"].as_str(), b["zarf"]["icerik"].as_str()) { (Some(e), Some(i)) if lower_hex(e, 24) && !i.is_empty() && i.encode_utf16().count() <= MESSAGE_ENVELOPE_CHARS.load(Ordering::Relaxed) && envelope_canonical(&b["zarf"]) => e.to_string(), _ => return error("invalid") };
                let env_key = envelope_key(&tag, &b["zarf"]);
                if self.envelope_seen.contains(&env_key) { return ok_(); }                   // same envelope: stored once, propagated once
                // an envelope from a peer carries the time it was first seen (so the one-week lifetime does not restart as it passes from node to node)
                let now_ = local_time();
                let time_ = match b["zaman"].as_f64() { Some(z) if sender.is_some() => (z as i64).min(now_), _ => now_ };
                if now_.saturating_sub(time_) >= WEEK { return error("expired"); }
                let who = short_id(&env_key);
                let stamp = b.get("damga").cloned();
                if self.strict() {
                    if !stamp_ok(&message_stamp_text(&tag, &b["zarf"]), stamp.as_ref(), MESSAGE_BITS) { return error("stamp"); }
                    if self.envelope_count() >= ENVELOPE_LIMIT { return error("full"); }
                }
                if self.envelope_seen.len() >= 100_000 { self.envelope_seen.clear(); }
                self.envelope_seen.insert(env_key);
                self.broadcast("/envelope", object(vec![("etiket", Some(json!(tag))), ("zarf", Some(b["zarf"].clone())), ("zaman", Some(json!(time_))), ("damga", stamp.clone())]), sender);
                if self.envelopes.get(&tag).map(|l| l.len()).unwrap_or(0) < 200 {
                    self.add("zarflar.jsonl", &object(vec![("e", Some(json!(tag))), ("z", Some(b["zarf"].clone())), ("t", Some(json!(time_))), ("d", stamp.clone())]));
                    self.envelopes.entry(tag).or_default().push(EnvelopeRecord { envelope: b["zarf"].clone(), time_, stamp, who });
                }
                ok_()
            }
            _ => {
                let part = |pre: &str, height: usize| path_.strip_prefix(pre).filter(|x| lower_hex(x, height));
                if let Some(a) = self.stored_blocks(path_) { return a.reply(); }
                if let Some(name_) = path_.strip_prefix("/bind/").filter(|i| is_bridge_name(i)) {
                    // durum: dogrulandi / dogrulanamiyor (re-check failing; still resolved) / askida (suspended) / denetlenmedi (unchecked: from the
                    // disk, not verified since the node started). The last two are answered 503 without the address, and sends are refused.
                    // dogrulama: time of the last successful verification (ms; null if not verified since the node started). Between two re-checks
                    // (--bind-renew, default 600 s) a transfer on the other network is not yet seen: an accepted window, see the re-check thread.
                    return match self.binds.get(name_) {
                        Some(b) => {
                            let state = self.bind_state_of(b);
                            let mut v = json!({ "isim": name_, "zaman": b.time_, "sahip": b.owner, "durum": state.code(), "dogrulama": b.checked, "basarisiz": b.failures });
                            if !self.bind_usable(b) { v["hata"] = json!(if state == BindState::Suspended { "suspended" } else { "unchecked" }); j(503, v) } else { v["adres"] = json!(b.address); v["jj"] = json!(write_address(&b.address)); j(200, v) }
                        }
                        None => none(),
                    };
                }
                if let Some(a) = part("/binds-by-address/", 88) { return j(200, json!(self.binds.iter().filter(|(_, b)| b.address == a && self.bind_usable(b)).map(|(i, _)| i).collect::<Vec<_>>())); }       // names bound to this JJ address (to show the sender's name)
                if let Some(a) = path_.strip_prefix("/balance/") { return self.balance_of(a); }
                if let Some(x) = path_.strip_prefix("/swap/") { return self.lock_of(x); }
                if let Some(a) = path_.strip_prefix("/swaps/") { return self.locks_of(a); }
                if let Some(a) = part("/probe-list/", 88) { return j(200, self.z.probe_view(a).json()); }
                if let Some(a) = part("/seq/", 88) { return j(200, json!({ "sira": self.seq(a) })); }
                if let Some(own_hash) = part("/file/", 64) { return match self.read_file(own_hash) { Some(inner) => Reply { code_: 200, kind: "application/octet-stream".into(), body: inner, extra: vec![("access-control-allow-origin", "*".into())] }, None => none() }; }
                if let Some(s) = part("/site/", 88) { return match self.sites.get(s) { Some(x) => j(200, json!({ "beyan": x.manifest })), None => none() }; }
                if let Some(own_hash) = part("/site-proof/", 64) {
                    let salt = query.split('&').find_map(|p| p.strip_prefix("salt=")).unwrap_or("");
                    let valid = (16..=64).contains(&salt.len()) && salt.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
                    return match self.read_file(own_hash).filter(|_| valid).and_then(|inner| site_proof(&inner, salt)) { Some(k) => j(200, json!({ "kanit": k })), None => none() };
                }
                if let Some(s) = part("/mailbox-of/", 88) { return match self.mailboxes.get(s) { Some(k) => j(200, k.manifest.clone()), None => none() }; }
                if let Some(e) = part("/mail/", 24) { return j(200, Value::Array(self.mails.get(e).map(|l| l.iter().map(|x| json!({ "zarf": x.envelope, "zaman": x.time_ })).collect()).unwrap_or_default())); }
                if let Some(e) = part("/envelope/", 24) { return j(200, Value::Array(self.envelopes.get(e).map(|l| l.iter().map(|x| x.envelope.clone()).collect()).unwrap_or_default())); }
                if let Some(a) = part("/names/", 88) { return j(200, json!(self.z.state().names.iter().filter(|(_, k)| k.owner == a && name_taken(k, &self.z.config, height_)).map(|(i, _)| i).collect::<Vec<_>>())); }
                if let Some(name_) = path_.strip_prefix("/name/").filter(|i| (1..=32).contains(&i.len()) && i.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')) {
                    // a name in grace (after its expiry, under the commit-reveal rule) still resolves; `ekSureSonu` is the last height of its grace
                    return match self.z.state().names.get(name_).filter(|k| name_taken(k, &self.z.config, height_)) {
                        Some(k) => {
                            let mut r = json!({ "isim": name_, "sahip": k.owner, "adres": write_address(&k.owner), "bitis": k.expiry });
                            let end = name_end(k, &self.z.config, height_);
                            if end != k.expiry { r["ekSureSonu"] = end.into(); }
                            j(200, r)
                        }
                        None => j(200, json!({ "isim": name_, "bos": true, "fiyat": name_price(name_) })),
                    };
                }
                if let Some(remaining) = path_.strip_prefix("/s/") {           // path-based gateway: works in every browser; the site opens in a restricted origin
                    let (name, lower) = match remaining.find('/') { Some(i) => (&remaining[..i], Some(&remaining[i..])), None => (remaining, None) };
                    if (1..=88).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase() || c == b'.' || c == b'-') {
                        let owner = match self.site_owner(name) { Some(s) => s, None => { let mut r = wait_page("This name is not on the chain yet", "If you just registered the name, wait for the next block; it takes about a minute."); r.extra.push(("content-security-policy", "sandbox allow-scripts".into())); return r; } };
                        let mut reply = match lower { None => Reply { code_: 302, kind: "text/plain".into(), body: Vec::new(), extra: vec![("location", format!("{}/", path_))] }, Some(lower) => self.serve_site(&owner, lower, true) };
                        // every reply on the path-based gateway carries the sandbox policy (the node port is a shared origin)
                        if !reply.extra.iter().any(|(k, _)| *k == "content-security-policy") { reply.extra.push(("content-security-policy", "sandbox allow-scripts".into())); }
                        return reply;
                    }
                }
                none()
            }
        }
    }
}

// ---------------------------------------------------------------- miner endpoint (xmrig's protocol: line-delimited JSON; login, getjob, submit, keepalived; new jobs via the `job` notification)
/// BUILT-IN MINER (RandomX): the node's own mining runs in a separate thread; the main loop only handles events.
/// (While mining in the main loop, the node could answer only 11 requests per second.)
/// Gets its work the same way as external miners: `MiningJob` (current job) and `MiningResult` (found nonce). Waits while the RandomX rule is not active.
/// `rate`: maximum attempts per second of all threads together (to limit CPU use).
/// `seq`: number of this thread; those beyond the wanted number (`miners::threads`) stand still.
/// Its reward address is the node's own, so it stands empty in the request. While mining is switched off (`Node::mining`) it gets no work and gives
/// its memory back.
fn builtin_miner(main_: mpsc::Sender<Event>, rate: f64, seq: u64) {
    let mut r = Rng::new_();
    r.0 ^= (seq + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    gentle::lowest_priority();
    let mut machine: Option<([u8; 32], bool, Light)> = None;
    let (mut last_no, mut no, mut nonce, mut work, mut v2, mut data) = (String::new(), 0u64, 0u32, 1i64, false, Vec::<u8>::new());
    loop {
        if seq >= miners::threads() { machine = None; last_no.clear(); std::thread::sleep(Duration::from_secs(1)); continue; }
        let (g, a) = mpsc::channel();
        if main_.send(Event::MiningJob { reward: String::new(), response: g }).is_err() { return; }
        let job = match a.recv() { Ok(Some(j)) => j, Ok(None) => { machine = None; last_no.clear(); std::thread::sleep(Duration::from_secs(1)); continue; } Err(_) => return };
        let job_no = job["job_id"].as_str().unwrap_or("").to_string();
        if job_no != last_no {
            let key: [u8; 32] = match hex::decode(job["seed_hash"].as_str().unwrap_or("")).ok().and_then(|x| x.try_into().ok()) { Some(x) => x, None => { std::thread::sleep(Duration::from_secs(1)); continue; } };
            data = hex::decode(job["blob"].as_str().unwrap_or("")).unwrap_or_default();
            if data.len() < RX_NONCE_OFFSET + 4 { std::thread::sleep(Duration::from_secs(1)); continue; }
            v2 = job["algo"] == "rx/2";
            work = job["is"].as_i64().unwrap_or(1).max(1);
            no = job_no.parse().unwrap_or(0);
            if machine.as_ref().map(|(k, s, _)| *k != key || *s != v2).unwrap_or(true) {
                drop(machine.take());                                        // release the old one first
                machine = Light::new_(&key, v2).map(|m| (key, v2, m));
            }
            nonce = r.next_() as u32;
            last_no = job_no;
        }
        let m = match machine.as_mut() { Some(x) => &mut x.2, None => { std::thread::sleep(Duration::from_secs(1)); continue; } };
        // one slice: at most 8 attempts (about 0.2 s), then the current job is asked for again
        let (t0, mut done_, mut found) = (Instant::now(), 0u32, None);
        while done_ < 8 {
            data[RX_NONCE_OFFSET..RX_NONCE_OFFSET + 4].copy_from_slice(&nonce.to_le_bytes());
            let value = work_value(m, &data, v2);
            done_ += 1;
            if rx_enough(&value, work) { found = Some(nonce); break; }
            nonce = nonce.wrapping_add(1);
        }
        miners::tried(done_ as u64);
        if let Some(n) = found {
            let (g, a) = mpsc::channel();
            if main_.send(Event::MiningResult { no, nonce: n, response: g }).is_err() { return; }
            let _ = a.recv();
            last_no.clear();                                                 // a new job is taken whatever the result
        }
        if MINE_LOW_PRIORITY.load(Ordering::Relaxed) && gentle::in_use() { std::thread::sleep(t0.elapsed() * 3); }      // computer in use: quarter rate
        let target = Duration::from_secs_f64(done_ as f64 * miners::threads().max(1) as f64 / rate.max(0.1));
        if t0.elapsed() < target { std::thread::sleep(target - t0.elapsed()); }
    }
}
fn miner_connection(mut connection: TcpStream, main_: mpsc::Sender<Event>, session: u64) {
    let _ = connection.set_read_timeout(Some(Duration::from_millis(200)));
    let (mut buffer, mut read_bytes) = (Vec::<u8>::new(), [0u8; 4096]);
    let (mut reward, mut announced): (Option<String>, String) = (None, String::new());
    let write_ = |b: &mut TcpStream, v: Value| b.write_all(format!("{}\n", v).as_bytes()).is_ok();
    let take_job = |reward: &str| -> Option<Value> { let (g, a) = mpsc::channel(); main_.send(Event::MiningJob { reward: reward.to_string(), response: g }).ok()?; a.recv().ok()? };
    loop {
        match connection.read(&mut read_bytes) {
            Ok(0) => return,
            Ok(n) => buffer.extend_from_slice(&read_bytes[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => return,
        }
        if buffer.len() > 65536 { return; }
        while let Some(place) = buffer.iter().position(|&c| c == b'\n') {
            let line_: Vec<u8> = buffer.drain(..=place).collect();
            let request: Value = match serde_json::from_slice(&line_) { Ok(v) => v, Err(_) => continue };
            let (id, method) = (request["id"].clone(), request["method"].as_str().unwrap_or(""));
            let ok_ = |result: Value| json!({ "id": id, "jsonrpc": "2.0", "error": null, "result": result });
            let error = |message: &str| json!({ "id": id, "jsonrpc": "2.0", "error": { "code": -1, "message": message } });
            let response = match method {
                "login" => {
                    // login name = address the reward goes to (jj1... or the 88-hex on-chain form)
                    let entry_ = request["params"]["login"].as_str().unwrap_or("");
                    let address = if is_address(entry_) { Some(entry_.to_string()) } else { read_address(entry_) };
                    match address.and_then(|a| take_job(&a).map(|work| (a, work))) {
                        Some((a, work)) => { reward = Some(a); announced = work["job_id"].as_str().unwrap_or("").to_string(); ok_(json!({ "id": session.to_string(), "job": work, "extensions": ["algo"], "status": "OK" })) }
                        None => { let _ = write_(&mut connection, error("Invalid payout address, or RandomX is not active on this chain")); return; }
                    }
                }
                "getjob" => match reward.as_deref().and_then(|o| take_job(o)) { Some(work) => { announced = work["job_id"].as_str().unwrap_or("").to_string(); ok_(work) } None => error("Not logged in") },
                "keepalived" => ok_(json!({ "status": "KEEPALIVED" })),
                "submit" => {
                    let p = &request["params"];
                    let no = p["job_id"].as_str().and_then(|x| x.parse::<u64>().ok());
                    let nonce = p["nonce"].as_str().filter(|x| x.len() == 8).and_then(|x| hex::decode(x).ok()).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
                    match (no, nonce) {
                        (Some(no), Some(nonce)) if reward.is_some() => {
                            let (g, a) = mpsc::channel();
                            if main_.send(Event::MiningResult { no, nonce, response: g }).is_err() { return; }
                            match a.recv() { Ok(Ok(())) => ok_(json!({ "status": "OK" })), Ok(Err(m)) => error(&m), Err(_) => return }
                        }
                        _ => error("Malformed submit"),
                    }
                }
                _ => error("Unknown method"),
            };
            if !write_(&mut connection, response) { return; }
        }
        if let Some(o) = &reward {
            if let Some(work) = take_job(o) { let no = work["job_id"].as_str().unwrap_or("").to_string(); if no != announced { announced = no; if !write_(&mut connection, json!({ "jsonrpc": "2.0", "method": "job", "params": work })) { return; } } }
        }
    }
}

// ---------------------------------------------------------------- HTTP (server)
// ---- web pages and the main port. The port is bound to 127.0.0.1, but any page open in a browser on this computer can send requests to it.
/// host name of this node's own address (`--address`)
static OWN_HOST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
/// Reads that show the operator's addresses and balances.
const OWN_READS: [&str; 2] = ["/status", "/confirmed"];
/// the host of a Host header value or of an address after `http://`, without the port
fn host_of(x: &str) -> &str {
    let x = x.split('/').next().unwrap_or("");
    if x.starts_with('[') { return x.split(']').next().unwrap_or("").trim_start_matches('['); }
    x.split(':').next().unwrap_or("")
}
/// A host that cannot be another site's name pointed at this computer (DNS rebinding): an IP address, localhost, or the name in `--address`.
fn host_is_ours(host: &str) -> bool {
    let h = host_of(host.trim()).to_ascii_lowercase();
    h == "localhost" || h.ends_with(".localhost") || h.parse::<std::net::IpAddr>().is_ok() || (!h.is_empty() && OWN_HOST.get().map(|o| *o == h).unwrap_or(false))
}
/// Whether the main port refuses a request because of where it comes from. Browsers send Origin (and usually Referer) with every
/// cross-site POST, even one that needs no preflight (text/plain); programs, peers and the wallet send neither.
///  - POST with one of them: refused, whatever the path (each POST changes something: one with `kimden` adds a candidate peer). The one page that
///    posts here is the node's own bridge page: /bind is taken if the page and the request have the same host, and that host is ours.
///  - reads in OWN_READS: refused if the Host is not ours. A rebinding page is of the same origin to the browser, so no CORS header stops it.
///    /balance/<address> too, for every address: the operator's balance is in the answer as it is in /status, and a rule for the own address
///    alone would tell a page which address that is.
fn page_refused(method: &str, route: &str, host: Option<&str>, origin: Option<&str>, referer: Option<&str>) -> bool {
    if method != "POST" { return (OWN_READS.contains(&route) || route.starts_with("/balance/")) && host.map(|h| !host_is_ours(h)).unwrap_or(false); }
    if origin.is_none() && referer.is_none() { return false; }
    let same = |x: &str| host.map(|h| host_is_ours(h) && x.strip_prefix("http://").and_then(|r| r.split('/').next()).map(|r| r.eq_ignore_ascii_case(h)).unwrap_or(false)).unwrap_or(false);
    !(route == "/bind" && origin.map(same).unwrap_or(false) && referer.map(same).unwrap_or(true))
}
/// What an answer is written to. `answer`: so many bytes are to follow; from here on they have a time of their own
trait Caller: Read + Write { fn answer(&mut self, bytes: usize); }
/// a request that came encrypted: its answer is collected first, and `serve_noise` gives it its time
impl Caller for crate::p2p::Duplex { fn answer(&mut self, _: usize) {} }
/// A plain connection. `step`: for one write; `most`: for a whole answer, however large it is
struct Plain { s: crate::p2p::Timed, step: Duration, most: Duration }
impl Read for Plain { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.s.read(b) } }
impl Write for Plain { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.s.write(b) } fn flush(&mut self) -> std::io::Result<()> { self.s.flush() } }
impl Caller for Plain { fn answer(&mut self, bytes: usize) { self.s.limit(self.step, Instant::now() + time_to_answer(bytes, self.step, self.most)); } }
/// for one write of a plain answer: on the public port, and on the ports for this computer
const PUBLIC_STEP: u64 = 10;
const LOCAL_STEP: u64 = 60;
/// The longest time for a plain answer. Longer than between nodes (ANSWER_MOST): whoever fetches a page or a file over a slow line does wait, and nobody can
/// go on in the middle of a file. So the largest file there can be, with its head, still comes over the slowest line on every port. /chain can be larger
/// than any file; only the operator's own port gives it, and it has no more time than this either
const PLAIN_MOST: Duration = Duration::from_secs(LOCAL_STEP + FILE_LIMIT as u64 / crate::p2p::SLOWEST_LINE + 1);
/// the time for a plain answer of so many bytes
fn time_to_answer(bytes: usize, step: Duration, most: Duration) -> Duration { crate::p2p::time_to_send(bytes, step).min(most) }
fn connection(b: TcpStream, main_: mpsc::Sender<Event>, gateway: bool, public: bool, clock_offset: i64, ready: Arc<AtomicBool>, bridge: Arc<BridgeConfig>) {
    connection_(b, main_, gateway, public, clock_offset, ready, bridge, PLAIN_MOST)
}
/// The request has 20 s in all on the public port (`serve_http` asks for that too, between two reads). Elsewhere only programs of this computer or of its owner call
fn connection_(b: TcpStream, main_: mpsc::Sender<Event>, gateway: bool, public: bool, clock_offset: i64, ready: Arc<AtomicBool>, bridge: Arc<BridgeConfig>, most: Duration) {
    let peer = b.peer_addr().ok();
    let (read, whole) = if public { (5, 20) } else { (10, 3600) };
    let mut b = Plain { s: crate::p2p::Timed::new(b, Duration::from_secs(read), Instant::now() + Duration::from_secs(whole)), step: Duration::from_secs(if public { PUBLIC_STEP } else { LOCAL_STEP }), most };
    let who = if public { peer.map(|a| public_key_of(&a.ip())) } else { None };
    if serve_http(&mut b, &main_, gateway, public, clock_offset, &ready, &bridge, who, true, !gateway) { serve_noise(b.s.into_inner(), &main_, public, clock_offset, &ready, &bridge, who); }
}
/// Nobody who asks waits this long for an answer (the longest wait is twice 20 s), so none is sent for longer
const ANSWER_MOST: Duration = Duration::from_secs(120);
/// The node-to-node side of the /p2p upgrade (p2p.rs): 101, the Noise XX handshake as responder, then one tunnelled HTTP request
/// handled exactly like a plain one, and its response, encrypted.
/// Each part has one end for all of it (`p2p::Timed`): the handshake, the request, and the answer, whose time grows with its size up to ANSWER_MOST. A caller
/// that sends a byte now and then, or takes the answer as slowly, does not keep the connection.
fn serve_noise(b: TcpStream, main_: &mpsc::Sender<Event>, public: bool, clock_offset: i64, ready: &AtomicBool, bridge: &Arc<BridgeConfig>, who: Option<std::net::IpAddr>) {
    let Some(ctx) = crate::p2p::context() else { return };
    let mut b = crate::p2p::Timed::new(b, crate::p2p::HANDSHAKE_TIMEOUT, Instant::now() + crate::p2p::HANDSHAKE_TIMEOUT);
    if b.write_all(crate::p2p::UPGRADE_RESPONSE.as_bytes()).is_err() { return; }
    let mut ch = match crate::p2p::respond(&mut b, &ctx.local) { Ok((ch, _)) => ch, Err(_) => { ctx.refused.fetch_add(1, Ordering::Relaxed); return; } };
    let limit = Duration::from_secs(if public { 20 } else { 60 });
    let end = Instant::now() + limit;
    b.limit(limit, end);
    let inner = match ch.recv_message(&mut b, crate::p2p::REQUEST_LIMIT, end) { Ok(x) => x, Err(_) => return };
    let mut d = crate::p2p::Duplex::new(inner);
    serve_http(&mut d, main_, false, public, clock_offset, ready, bridge, who, false, false);
    let step = Duration::from_secs(if public { 10 } else { 60 });      // as for a plain answer (`connection`)
    b.limit(step, Instant::now() + crate::p2p::time_to_send(d.output.len(), step).min(ANSWER_MOST));
    if ch.send_message(&mut b, &d.output).is_ok() { ctx.encrypted.fetch_add(1, Ordering::Relaxed); }
}
/// Reads one HTTP request from `b` and writes the response. Returns true, having written nothing, when the request is a
/// node-to-node /p2p upgrade the caller must take over (only with `allow_upgrade`).
#[allow(clippy::too_many_arguments)]
/// The largest body of a request that has no limit of its own
const BODY: usize = 256 * 1024;
/// The largest body of a `POST /block` (`push_limit`), set when the node has its rules. A larger valid block still arrives: the node fetches it when
/// it sees the peer's tip.
static BLOCK_BODY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(BODY);
/// Follows `blockMaxBytes`, the largest value in force at any height from `blockLimitHeight` on, plus room for what stands around the block in the
/// request. Never below 256 KB, and never above 9 MB, the limit for files (one request in the encrypted transport may have 10 MB). Without
/// `blockLimitHeight` the rules know no largest block, and it stays at 256 KB.
fn push_limit(config: &Config) -> usize {
    let Some(from) = config.block_limit_height else { return BODY };
    let most = config.params.iter().map(|(h, _)| *h).filter(|h| *h > from).chain(std::iter::once(from)).map(|h| config.param("blockMaxBytes", h)).max().unwrap_or(0);
    (most.max(0) as usize).saturating_add(4096).clamp(BODY, 9 * 1024 * 1024)
}
/// What the log says about a pushed block over the limit: at most one line in 10 minutes, with the number of those in between
#[derive(Default)]
struct BigBlocks { said: Option<Instant>, silent: u64 }
impl BigBlocks {
    fn note(&mut self, bytes: usize, limit: usize, now: Instant) -> Option<String> {
        if self.said.map_or(false, |t| now.duration_since(t) < Duration::from_secs(600)) { self.silent += 1; return None; }
        self.said = Some(now);
        let more = std::mem::take(&mut self.silent);
        Some(format!("BLOCK TOO LARGE TO BE PUSHED: refused a POST /block of {} bytes, the limit is {}{}. A valid block is still fetched from the peer's chain", bytes, limit, if more > 0 { format!(" ({} more since the last line)", more) } else { String::new() }))
    }
}
fn big_block(bytes: usize, limit: usize) -> Option<String> {
    static SEEN: Mutex<BigBlocks> = Mutex::new(BigBlocks { said: None, silent: 0 });
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).note(bytes, limit, Instant::now())
}
fn serve_http<S: Caller>(b: &mut S, main_: &mpsc::Sender<Event>, gateway: bool, public: bool, clock_offset: i64, ready: &AtomicBool, bridge: &Arc<BridgeConfig>, who: Option<std::net::IpAddr>, plain_net: bool, allow_upgrade: bool) -> bool {
    let started = std::time::Instant::now(); let skip_ = |t: &std::time::Instant| public && t.elapsed() > Duration::from_secs(20);      // on the public port, a connection writing slowly is dropped after 20 seconds
    const HEADER_LIMIT: usize = 16384;      // the whole header block, its closing blank line included
    let (mut buffer, mut read_bytes) = (Vec::<u8>::new(), [0u8; 16384]);
    let start_end = loop {
        if let Some(i) = buffer.windows(4).position(|w| w == b"\r\n\r\n") { if i + 4 > HEADER_LIMIT { return false; } break i; }
        // no end of the header block within the limit: it cannot end inside the limit any more
        if buffer.len() >= HEADER_LIMIT || skip_(&started) { return false; }
        match b.read(&mut read_bytes) { Ok(0) | Err(_) => return false, Ok(n) => buffer.extend_from_slice(&read_bytes[..n]) }
    };
    let start = String::from_utf8_lossy(&buffer[..start_end]).to_string();
    let mut first_ = start.lines().next().unwrap_or("").split_whitespace();
    let (method, path_) = (first_.next().unwrap_or("").to_string(), first_.next().unwrap_or("").to_string());
    let header = |name: &str| start.lines().find_map(|l| { let (a, value) = l.split_once(':')?; if a.eq_ignore_ascii_case(name) { Some(value.trim().to_string()) } else { None } });
    let height: usize = header("content-length").and_then(|x| x.parse().ok()).unwrap_or(0);
    // the body limit is chosen by the path without its query string (request() routes "/tx?x" to /tx as well)
    let route = path_.split('?').next().unwrap_or("");
    // node-to-node upgrade (p2p.rs): taken over by the caller unless this node runs with --p2p-encryption off, in which case
    // /p2p is answered like on an old node (404, or 403 on the public port); while the node is opening, 503 (not "old node")
    if allow_upgrade && method == "GET" && route == "/p2p" && header("upgrade").map(|u| u.eq_ignore_ascii_case(crate::p2p::UPGRADE)).unwrap_or(false) {
        match crate::p2p::context() {
            Some(c) if c.mode != crate::p2p::Mode::Off => return buffer.len() == start_end + 4,      // nothing may follow the upgrade request
            Some(_) => {}
            None => { let _ = b.write_all(b"HTTP/1.1 503 Status\r\ncontent-type: application/json; charset=utf-8\r\ncontent-length: 18\r\nconnection: close\r\n\r\n{\"hata\":\"opening\"}"); return false; }
        }
    }
    let limit = if route == "/file" || route == "/site" { 9 * 1024 * 1024 } else if route == "/mail" { 600 * 1024 } else if route == "/tx" { TX_BODY } else if route == "/vote" || route == "/evidence" { 8192 } else if route == "/block" { BLOCK_BODY.load(Ordering::Relaxed) } else { BODY };
    // the gateway has its own rule (a site's own page), and the public port serves anyone
    let refused = !gateway && !public && page_refused(&method, route, header("host").as_deref(), header("origin").as_deref(), header("referer").as_deref());
    let reply = if public && !public_allowed(&method, &path_) { j(403, json!({ "hata": "closed" })) } else if refused { j(403, json!({ "hata": "closed" })) } else if !gateway && path_ == "/time" { j(200, json!({ "saat": local_time() + clock_offset, "version": crate::version::PROGRAM })) } else if !ready.load(Ordering::SeqCst) { j(503, json!({ "hata": "opening" })) } else if height > limit { if let Some(m) = (method == "POST" && route == "/block").then(|| big_block(height, limit)).flatten() { println!("{} {}", clock_text(), m); } error("too-large") } else {
        let mut body = buffer[start_end + 4..].to_vec();
        while body.len() < height { if skip_(&started) { return false; } match b.read(&mut read_bytes) { Ok(0) | Err(_) => return false, Ok(n) => body.extend_from_slice(&read_bytes[..n]) } }
        let result = if method == "POST" && route == "/tx" && !tx_body_ok(&body) { Some(error("too-large")) }
            else if gateway { make_request(&main_, "GATEWAY", &format!("{}\n{}\n{}\n{}", header("host").unwrap_or_default(), method, header("origin").unwrap_or_default(), path_), body) }
            else if method == "POST" && path_ == "/unbind" { Some(match serde_json::from_slice::<Value>(&body) { Ok(v) => apply_unbind(&main_, &bridge, &v["bag_sil"], v["kimden"].as_str().map(String::from)), Err(_) => error("broken") }) }
            else if method == "POST" && path_ == "/bind" { Some(match serde_json::from_slice::<Value>(&body) { Ok(v) => apply_bind(&main_, &bridge, &v["bag"], v["kimden"].as_str().map(String::from)), Err(_) => error("broken") }) }
            else if method == "GET" && path_.split('?').next() == Some("/metrics") { Some(Reply { code_: 200, kind: "text/html; charset=utf-8".into(), body: include_str!("../metrics-page.html").as_bytes().to_vec(), extra: vec![("cache-control", "no-store".into())] }) }
            else if method == "GET" && path_.split('?').next() == Some("/bridge") { Some(Reply { code_: 200, kind: "text/html; charset=utf-8".into(), body: include_str!("../bridge-page.html").as_bytes().to_vec(), extra: vec![("cache-control", "no-store".into())] }) }
            else { make_request_from(main_, &method, &path_, body, who, plain_net) };
        match result { Some(y) => y, None => return false }
    };
    let mut start = format!("HTTP/1.1 {} {}\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n", reply.code_, if reply.code_ == 200 { "OK" } else { "Status" }, reply.kind, reply.body.len());
    for (name, value) in &reply.extra { start.push_str(&format!("{}: {}\r\n", name, value)); }
    start.push_str("\r\n");
    INCOMING.fetch_add((start_end + 4 + height) as u64, Ordering::Relaxed);
    OUTGOING.fetch_add((start.len() + reply.body.len()) as u64, Ordering::Relaxed);
    b.answer(start.len() + reply.body.len());
    let _ = b.write_all(start.as_bytes()).and_then(|_| b.write_all(&reply.body));
    false
}

/// Why a port of this computer cannot be opened. Windows can reserve ranges of ports for itself (for Hyper-V and WSL, often other ones after a restart);
/// then no program at all holds the port, and the message must not send anybody looking for one.
fn port_trouble(port: u16, e: &std::io::Error) -> String {
    let why = match e.kind() {
        std::io::ErrorKind::AddrInUse => "another program uses it, perhaps a second node".to_string(),
        std::io::ErrorKind::PermissionDenied if cfg!(windows) => "Windows does not allow it, perhaps because it has reserved the port; `netsh int ipv4 show excludedportrange protocol=tcp` shows the reserved ones. Restart the computer or choose another --port".to_string(),
        std::io::ErrorKind::PermissionDenied => "the system does not allow it; ports below 1024 need more rights".to_string(),
        _ => e.to_string(),
    };
    format!("cannot open port {}: {}", port, why)
}

/// `Verified` for the chain file as it is now; says in the log how much of it was verified before
fn verified_part(d: &Node, recheck: bool) -> std::io::Result<Option<crate::verified::Verified>> {
    let Some(f) = d.file_("zincir.jsonl") else { return Ok(None) };
    let found = crate::verified::Verified::open(&f, &d.identity, &d.z.root, &d.z.config, recheck)?;
    Ok(found.map(|(v, said)| { if f.metadata().map_or(false, |m| m.len() > 0) { d.write_(&said); } v }))
}
/// Runs the node; does not return (runs until the process exits).
pub fn run(o: HashMap<String, String>) { run_with(o, &crate::join::Trust::shipped()) }
/// `run` with a given catalogue and keys. The program itself only ever passes `Trust::shipped()`.
/// where block rewards go, as an option or a program gives it: jj1..., or the 88-hex form of the chain
pub(crate) fn reward_address(a: &str) -> Option<String> { if is_address(a) { Some(a.to_string()) } else { read_address(a) } }
/// one of the peers, by chance
fn pick(peers: &Peers, r: &mut Rng) -> Option<String> { let l = peers.lock().unwrap(); if l.is_empty() { None } else { Some(l[(r.next_() % l.len() as u64) as usize].clone()) } }
pub fn run_with(mut o: HashMap<String, String>, trust: &crate::join::Trust) {
    let refuse = |why: String| -> ! { println!("{} {} (node not starting)", clock_text(), why); crate::own_console::exit(3) };
    // is the folder in the program's own list? The start writes the key, the rules and the checkpoint into it, and it is still ours after that
    let folder = o.get("data").and_then(|v| crate::join::Decides::read(std::path::Path::new(v)).ok());
    let noted = match (&folder, o.get("data"), crate::own_folders::list()) { (Some(f), Some(v), Some(l)) => crate::own_folders::whose_as(&l, std::path::Path::new(v), &f.digest()), _ => None };
    // join.json (join.rs): options kept by `jjnet setup`, and the entry checkpoint. Without the file nothing changes.
    let mut record = match o.get("data").map(|v| crate::join::Record::load(std::path::Path::new(v))) { Some(Ok(r)) => r, Some(Err(e)) => refuse(e), None => None };
    if let Some(r) = &record { r.fill(&mut o); }
    let foreign = o.get("check-entry").map_or(false, |k| k != "0");
    if foreign && noted.is_none() { refuse("FOLDER CHANGED: with --check-entry a node starts only in a folder as its user was shown it and said yes to (`jjnet folder`, `jjnet folder-yes`), and this one is not in the list like that. The picture asks again when you choose it".into()); }
    let read_record = record.clone();
    if foreign { record = record.map(|r| r.of_somebody_else()); }
    // --join <name>: the catalogue gives the rules hash, and its seeds can serve the rules
    let mut rule_seeds: Vec<String> = Vec::new();
    if let Some(n) = o.get("join").cloned() {
        let n = match trust.open(&n) { Ok(n) => n, Err(e) => refuse(e) };
        if let Some(h) = o.get("rules-hash").filter(|h| **h != n.rules_hash) { refuse(format!("RULES HASH MISMATCH: the network '{}' has rules hash {}, --rules-hash says {}", n.name, n.rules_hash, h)); }
        o.insert("rules-hash".into(), n.rules_hash.clone());
        rule_seeds = n.seeds.clone();
    }
    let checkpoint_file = match o.get("checkpoint-file").map(std::fs::read_to_string) { Some(Ok(t)) => Some(t), Some(Err(e)) => refuse(format!("CHECKPOINT REFUSED: cannot read {}: {}", o["checkpoint-file"], e)), None => None };
    let number = |name: &str, otherwise: i64| o.get(name).and_then(|x| x.parse::<f64>().ok()).map(|x| x as i64).unwrap_or(otherwise);
    let port = number("port", 7803) as u16;
    let name = o.get("name").cloned().unwrap_or_else(|| format!("r{}", port));
    // --peers url,... ; an entry may pin the peer's identity: <identity address>@http://host:port (p2p.rs)
    let (peer_entries, no_address) = peer_entries(o.get("peers").map_or("", |p| p));
    for e in no_address { println!("{} --peers: '{}' is no address of a computer (http://host:port); nobody is called for it", clock_text(), e.escape_default()); }
    let peers: Vec<String> = peer_entries.iter().map(|(_, u)| u.clone()).collect();
    let self_addr = o.get("address").filter(|a| is_peer_address(a)).cloned().unwrap_or_else(|| format!("http://127.0.0.1:{}", port));
    if let Some(a) = o.get("address").filter(|a| is_peer_address(a)) { let _ = OWN_HOST.set(host_of(&a["http://".len()..]).to_ascii_lowercase()); }
    let finality_height = Arc::new(AtomicI64::new(0));
    let tip_height = Arc::new(AtomicI64::new(0));
    let data: Option<PathBuf> = o.get("data").map(PathBuf::from);
    // `--discovery 0` (tests only): the peer list stays exactly --peers (no announcements, no peers learned from /peers, no anchors,
    // no seeds), so an e2e test can cut a network by stopping relay nodes
    let discovery_on = o.get("discovery").map(|k| k != "0").unwrap_or(true);
    // peer selection (peers.rs): the saved anchors first (tried first on restart), then the --peers given by the operator
    let peer_settings = { let d = PeerSettings::default(); PeerSettings { min_outgoing: number("min-outgoing", d.min_outgoing as i64).max(0) as usize, max_outgoing: number("max-outgoing", d.max_outgoing as i64).max(1) as usize,
        max_incoming: number("max-incoming", d.max_incoming as i64).max(0) as usize, groups: o.get("peer-groups").map(|k| k != "0").unwrap_or(true), drop_after_ms: number("peer-drop", d.drop_after_ms / 1000).max(1).saturating_mul(1000) } };
    let anchors_file = data.as_ref().map(|v| v.join("anchors.json"));
    let known_file = data.as_ref().map(|v| v.join("known-peers.json"));
    let names = crate::names::system();
    names.vouch(peers.iter().cloned());
    let mut peer_set = PeerSet::new(peer_settings, names.clone());
    // an anchor given by its name has to be looked up first: that is for the discovery, which tries it until the name has an address
    let saved = anchors_file.as_ref().filter(|_| discovery_on).map(|f| crate::peers::load_anchors(f)).unwrap_or_default();
    let (anchors, anchors_named) = crate::peers::split_anchors(saved, |a| crate::peers::same(a, &self_addr) || peers.iter().any(|p| crate::peers::same(p, a)));
    for a in &anchors { peer_set.add_anchor(a, crate::peers::group_of(a), local_time()); }
    for e in &peers {
        let group = names.look_up(e.trim_start_matches("http://"), crate::names::WAIT).map_or_else(|_| crate::peers::group_of(e), |a| crate::peers::group_at(e, &a));
        peer_set.add_fixed(e, group, local_time());
    }
    let (common_peers, candidates): (Peers, Arc<Mutex<Vec<_>>>) = (Arc::new(Mutex::new(peer_set.all())), Default::default());
    let peer_set = Arc::new(Mutex::new(peer_set));
    if let Some(v) = &data { std::fs::create_dir_all(v.join("dosya")).expect("cannot create data directory"); }
    let new_identity = data.as_ref().map_or(false, |v| !v.join("kimlik.json").exists());
    let identity = match &data { Some(v) => Identity::from_file(&v.join("kimlik.json")).expect("cannot read node identity"), None => Identity::new_() };
    // an identity made just now never voted: its empty vote log is marked as complete (votelog.rs)
    if new_identity { if let Some(v) = &data { crate::votelog::mark_new_identity(v, &identity.address).expect("cannot write the vote log marker"); } }
    // the key is new in the folder, and the folder is still ours: noted now, not at the end of the start. Whatever stops the start in between (a port that is taken) would leave a
    // folder that nobody said yes to, with a node's own files in it, and those are refused
    if new_identity { if let (Some(f), Some(v)) = (&folder, &data) { crate::own_folders::renew_as(v, noted, &f.digest_with(Some(&identity.address))); } }
    // an address that is none stops the start: the rewards would go to the node's own address without a word
    let reward = match o.get("reward") {
        None => identity.address.clone(),
        Some(a) => reward_address(a).unwrap_or_else(|| refuse(format!("--reward {}: not a JJ address (a character is wrong or missing)", a))),
    };
    let mine = crate::join::mines(&o);
    let rate = number("rate", 3000).max(1) as u64;
    let clock_offset = number("clock-offset", 0);
    if number("mail-envelope-max", 0) > 0 { MAIL_ENVELOPE_CHARS.store(2 * number("mail-envelope-max", 0) as usize, Ordering::Relaxed); }
    if number("message-envelope-max", 0) > 0 { MESSAGE_ENVELOPE_CHARS.store(2 * number("message-envelope-max", 0) as usize, Ordering::Relaxed); }
    if number("queue-limit", 0) > 0 { QUEUE_LIMIT.store(number("queue-limit", 0) as usize, Ordering::Relaxed); }
    if number("site-grace", 0) > 0 { SITE_GRACE.store(number("site-grace", 0), Ordering::Relaxed); }
    let (main_, receiver) = mpsc::channel::<Event>();
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|e| { println!("{} {} {} (node not starting)", clock_text(), name, port_trouble(port, &e)); crate::own_console::exit(1) });
    let gateway_listener = TcpListener::bind(("127.0.0.1", port + 10)).map_err(|e| println!("{} {} {}: pages of the network do not open on this computer", clock_text(), name, port_trouble(port + 10, &e))).ok();
    let ready = Arc::new(AtomicBool::new(false));
    // name bridge: read endpoints of the other networks. Without any the bridge is off; the node asks nowhere.
    // --eth-rpc: Ethereum (.eth names, UD names on Ethereum) · --polygon-rpc: Polygon (Unstoppable Domains names: .polygon, .crypto, .x ...)
    // --base-rpc: Base (.base.eth) · --kaia-rpc: Kaia (.kaia) · --sol-rpc: Solana (.sol)
    // Each takes several endpoints, comma-separated (--eth-rpc https://a,https://b,https://c): every read goes to all of them and a result counts only
    // when more than half agree. With a single endpoint the node warns at startup (that endpoint alone decides).
    // --bind-fail-limit N (default 6): consecutive failed re-checks after which a binding is suspended · --bind-max-age D (days, default 0 = off; an age limit makes nodes disagree):
    // largest age of a new binding record · --bind-renew S (default 600): re-check interval in seconds
    let read_url = |name: &str| o.get(name).map(|u| endpoints(u)).unwrap_or_default();
    let bridge = Arc::new(BridgeConfig { eth_rpc: read_url("eth-rpc"), polygon_rpc: read_url("polygon-rpc"), base_rpc: read_url("base-rpc"), kaia_rpc: read_url("kaia-rpc"), sol_rpc: read_url("sol-rpc") });
    { let (main_, ready, rpc) = (main_.clone(), ready.clone(), bridge.clone()); std::thread::spawn(move || { for b in listener.incoming().flatten() { let (a, h, r) = (main_.clone(), ready.clone(), rpc.clone()); std::thread::spawn(move || connection(b, a, false, false, clock_offset, h, r)); } }); }
    if let Some(k) = gateway_listener { let (main_, ready) = (main_.clone(), ready.clone()); std::thread::spawn(move || { for b in k.incoming().flatten() { let (a, h) = (main_.clone(), ready.clone()); std::thread::spawn(move || connection(b, a, true, false, clock_offset, h, Arc::new(BridgeConfig::default()))); } }); }
    // public port: opened only if --public-port is given (--public-ip selects the interface; all if omitted). Limits are in public_enter, allowed endpoints in public_allowed.
    *trusted_peers().lock().unwrap() = peers.clone();
    if let Some(mins) = o.get("public-port").and_then(|x| x.parse::<u16>().ok()).filter(|&k| k != 0 && k != port && k != port + 10) {
        let ip = o.get("public-ip").cloned().unwrap_or_else(|| "0.0.0.0".to_string());
        match TcpListener::bind((ip.as_str(), mins)) {
            Ok(listener) => {
                PUBLIC_MODE.store(true, Ordering::SeqCst);
                println!("{} {} PUBLIC PORT OPEN {}:{} (node-to-node traffic and public reads; the wallet gateway and faucet do not pass through this port)", clock_text(), name, ip, mins);
                let (main_, ready) = (main_.clone(), ready.clone());
                std::thread::spawn(move || { for mut b in listener.incoming().flatten() {
                    let who = match b.peer_addr() { Ok(a) => public_key_of(&a.ip()), Err(_) => continue };
                    if !public_enter(&who) && !public_make_room(&who) { let _ = b.set_write_timeout(Some(Duration::from_millis(200))); let _ = b.write_all(b"HTTP/1.1 429 Status\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"); continue; }
                    static NUM: AtomicU64 = AtomicU64::new(0);
                    let no = NUM.fetch_add(1, Ordering::Relaxed);
                    if let Ok(k) = b.try_clone() { public_registry().lock().unwrap().insert(no, PublicConn { who, started: std::time::Instant::now(), stream: k }); }
                    let (a, h) = (main_.clone(), ready.clone());
                    std::thread::spawn(move || { connection(b, a, false, true, clock_offset, h, Arc::new(BridgeConfig::default())); public_registry().lock().unwrap().remove(&no); public_leave(&who); });
                } });
            }
            Err(e) => println!("{} {} public port FAILED TO OPEN {}:{} ({})", clock_text(), name, ip, mins, e),
        }
    }
    if o.contains_key("exit-with-parent") { std::thread::spawn(|| { let mut t = [0u8; 256]; let mut g = std::io::stdin(); while let Ok(n) = g.read(&mut t) { if n == 0 { break; } } std::process::exit(0); }); }

    // network clock: median of the differences to the peers' clocks, capped (ClockGuard); the last applied correction is kept on disk
    let clock_file = data.as_ref().map(|v| v.join("saat.json"));
    let mut clock = ClockGuard::new(if o.contains_key("clock-max-correction") { number("clock-max-correction", 0).max(0).saturating_mul(1000) } else { CLOCK_MAX_CORRECTION });
    clock.restore(clock_file.as_ref().and_then(|d| std::fs::read_to_string(d).ok()).and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v["fark"].as_f64()).map(|x| x as i64).unwrap_or(0));
    // (median of the peers' offsets and our own 0, number of answers); None if no peer answered
    let clock_measure = move |peers: &[String]| -> Option<(i64, usize)> {
        let local = || local_time() + clock_offset;
        let mut f: Vec<f64> = Vec::new();
        for e in peers { let t0 = local(); if let Some(s) = peer_json(&format!("{}/time", e), 3000).and_then(|r| { crate::version::PEERS.lock().unwrap().heard(e, &r); r["saat"].as_f64() }) { f.push(s - (t0 + local()) as f64 / 2.0); } }
        ClockGuard::measure(&f)
    };
    // takes a measurement: applies it (capped), logs a warning or the recovery, and keeps the applied correction on disk
    let take_clock = |clock: &mut ClockGuard, (y, answers): (i64, usize), file: &Option<PathBuf>, name: &str| {
        let before = clock.diff;
        if let Some(m) = clock.apply(y, answers) { println!("{} {} {}", clock_text(), name, m); }
        if (clock.diff - before).abs() > 2000 { if let Some(f) = file { let _ = std::fs::write(f, json!({ "fark": clock.diff }).to_string()); } }
    };
    let mut clock_ok = peers.is_empty() || clock_file.as_ref().map(|d| d.exists()).unwrap_or(false);

    // network name (--network <name>): separates a test network from the main network. On a new chain it is written into the rules; if the rules came from disk or a peer and their network
    // does not match the requested one, the node does NOT START. Without a name, whatever the rules say applies (the main network has no name).
    let wanted_network: Option<String> = o.get("network").cloned();
    if let Some(a) = &wanted_network { if a.is_empty() || a.len() > 32 || !a.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') { println!("{} {} INVALID NETWORK NAME: '{}' (lowercase letters, digits, hyphen; at most 32)", clock_text(), name, a); crate::own_console::exit(3); } }
    // rules (rules.rs): rules.json on disk -> --rules-hash (exactly that file, from a peer) -> a new chain from the options;
    // never adopted unchecked from a peer, except for the legacy network
    let rules_file = data.as_ref().map(|v| v.join("rules.json"));
    if let (Some(d), Some(v)) = (&rules_file, data.as_ref()) { crate::wire::migrate_legacy_rules(v, d); }
    let chain_file = data.as_ref().map(|v| v.join("zincir.jsonl"));
    let mut rules: Value = json!({});
    let entry;
    let file_text = match rules_file.as_ref().map(std::fs::read_to_string) {
        Some(Ok(t)) => Some(t),
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => { println!("{} {} RULES FILE BROKEN: cannot read rules.json: {} (node not starting)", clock_text(), name, e); crate::own_console::exit(3); }
        _ => None,
    };
    let read_rules = file_text.as_deref().and_then(|t| serde_json::from_str::<Value>(t).ok());
    let mut own_rules = read_rules.clone();
    {
        use crate::rules::{Given, Start};
        let chain_exists = chain_file.as_ref().map(|d| d.exists()).unwrap_or(false);
        let rule_sources: Vec<String> = peers.iter().chain(rule_seeds.iter().filter(|s| !peers.contains(s))).cloned().collect();
        let given = Given { file: file_text.as_deref(), hash: o.get("rules-hash").map(|s| s.as_str()), network: wanted_network.as_deref(), create: o.contains_key("block-time") && !chain_exists, peers: &rule_sources, rounds: if chain_exists && !o.contains_key("rules-hash") { 1 } else { 6 }, has_chain: chain_exists };
        let start = match crate::rules::load(&given, |e| read_rules_plain(e, 3000), || std::thread::sleep(Duration::from_secs(1))) { Ok(x) => x, Err(e) => { println!("{} {} {} (node not starting)", clock_text(), name, e); crate::own_console::exit(3); } };
        let (mut save, mut source) = (false, "rules.json");
        match start {
            Start::File(k) => rules = k,
            Start::Verified(k) => { rules = k; save = true; source = "from a peer, --rules-hash matches"; }
            Start::Legacy(k) => { save = k.get("timedHeight").and_then(|v| v.as_i64()).unwrap_or(0) != 0; rules = k; source = "LEGACY NETWORK: taken from a peer over plain HTTP, unchecked; pass --rules-hash to check them"; }
            Start::Bare => { rules = crate::rules::bare(); source = "legacy default, no rules file"; }
            Start::Create => {
                save = true; source = "new chain, from the options";
                rules = json!({ "timedHeight": 1, "blockTime": (o["block-time"].parse::<f64>().unwrap_or(60.0) * 1000.0).round() as i64, "window": 20, "difficulty": number("difficulty", 16), "initialWork": 2f64.powi(number("difficulty", 16) as i32) as i64, "scoreHeight": 1 });
                if number("fee-height", 0) != 0 { rules["feeHeight"] = number("fee-height", 0).into(); }
                rules["p2pEncryption"] = "require".into();          // a network created by this binary never falls back to plain node-to-node HTTP (p2p.rs)
                if let Some(a) = wanted_network.as_ref() { rules["network"] = a.clone().into(); rules["networkSigHeight"] = 1.into(); rules["strictBlockHeight"] = 1.into(); if rules["feeHeight"].is_null() { rules["feeHeight"] = 1.into(); } }       // the network name is written into the new chain's rules (below: the root is bound to it)
                // RandomX rule on a new chain (for test chains): --randomx-height N [--randomx-version 1|2] [--randomx-epoch] [--randomx-lag] [--randomx-initial-work]
                if number("finality-v2-height", 0) != 0 { rules["finalityV2Height"] = number("finality-v2-height", 0).into(); rules["strictBlockHeight"] = 1.into(); }
                // small finality v2 values for test chains: --finality-epoch-blocks E --finality-inactivity-blocks L --finality-span-epochs K
                // and --state-depth (E must stay above it); rules.json then carries them as a params entry at height 0 and stateDepth
                let mut values = serde_json::Map::new();
                for (flag, name) in [("finality-epoch-blocks", "finalityEpochBlocks"), ("finality-inactivity-blocks", "finalityInactivityBlocks"), ("finality-span-epochs", "finalitySpanEpochs")] {
                    if number(flag, 0) != 0 { values.insert(name.into(), number(flag, 0).into()); }
                }
                if !values.is_empty() { rules["params"] = json!([{ "height": 0, "values": values }]); }
                if number("state-depth", 0) != 0 { rules["stateDepth"] = number("state-depth", 0).into(); }
                if number("randomx-height", 0) != 0 {
                    rules["randomxHeight"] = number("randomx-height", 0).into();
                    rules["randomxVersion"] = number("randomx-version", 1).into();
                    for (option, field) in [("randomx-epoch", "randomxEpoch"), ("randomx-lag", "randomxLag"), ("randomx-initial-work", "randomxInitialWork")] { if o.contains_key(option) { rules[field] = number(option, 0).into(); } }
                }
            }
        }
        // a known network: its first start needs a signed checkpoint or the explicit option; nothing is written before that is settled
        let empty = chain_file.as_ref().and_then(|d| std::fs::metadata(d).ok()).map_or(true, |m| m.len() == 0);
        entry = match crate::join::entry(trust, &crate::join::Given { rules: &rules, file: checkpoint_file.as_deref(), from_genesis: o.get(crate::join::FROM_GENESIS).map_or(false, |k| k != "0"), record: record.as_ref(), chain_exists: !empty && !foreign, now_ms: local_time() }) { Ok(e) => e, Err(e) => refuse(format!("{} {}", name, e)) };
        // nor rules that this program refuses: the next start would find them and refuse as well
        if save { if let Err(e) = Config::from_rules(&rules, number("difficulty", 16)).check_params() { println!("{} {} RULES INVALID: {}", clock_text(), name, e); crate::own_console::exit(3); } }
        // a rules file of another network is not left behind: the name is checked before it is written
        if save && wanted_network.as_deref().map(|a| a == crate::rules::network(&rules)).unwrap_or(true) { if let Some(d) = &rules_file { if let Err(e) = crate::chain_file::replace(d, crate::rules::canonical(&rules).as_bytes()) { println!("{} {} cannot write rules.json: {} (node not starting)", clock_text(), name, e); crate::own_console::exit(3); } own_rules = serde_json::from_str(&crate::rules::canonical(&rules)).ok(); } }
        println!("{} {} rules hash: {} ({})", clock_text(), name, crate::rules::hash(&rules), source);
    }
    let rules_network = rules.get("network").and_then(|v| v.as_str()).unwrap_or("").to_string();
    if let Some(a) = &wanted_network { if *a != rules_network { println!("{} {} NETWORK MISMATCH: requested '{}', rules say '{}' (wrong data dir or wrong peer; node not starting)", clock_text(), name, a, rules_network); crate::own_console::exit(3); } }
    let difficulty = match Config::start_difficulty(&rules, o.contains_key("difficulty").then(|| number("difficulty", 16))) { Ok(d) => d, Err(e) => refuse(format!("{} DIFFICULTY MISMATCH: {}; leave --difficulty out", name, e)) };
    let mut config = Config::from_rules(&rules, difficulty);
    BLOCK_BODY.store(push_limit(&config), Ordering::Relaxed);
    if let Some(d) = o.get("prober") { config.probers.insert(0, d.clone()); }
    if rules.get("finalityMembers").is_some() { println!("{} {} WARNING: finalityMembers in rules.json has no effect (finality members come from probe scores)", clock_text(), name); }
    if number("score-height", 0) != 0 { config.score_height = Some(number("score-height", 0)); }
    if let Err(e) = config.check_params() { println!("{} {} RULES INVALID: {}", clock_text(), name, e); crate::own_console::exit(3); }
    let finality_min = if number("finality-min", 0) != 0 { number("finality-min", 0) } else { rules.get("finalityMin").and_then(|v| v.as_i64()).filter(|&x| x != 0).unwrap_or(3) } as usize;

    // wallet gateway key: renewed at each start and written to the data dir. Only the wallet window on this computer reads it; sites cannot.
    let gateway_key = hex::encode(crate::services::random32());
    if let Some(v) = &data { let _ = std::fs::write(v.join("kapi-anahtari.txt"), &gateway_key); }
    let seeds = crate::peers::seed_list(&rules, Some(&[o.get("seeds").cloned().unwrap_or_default(), entry.seeds.join(",")].join(",")));
    let block_time_ms = rules.get("blockTime").and_then(|v| v.as_f64()).unwrap_or(crate::chain::BLOCK_TIME);
    let stall_warn_ms = if o.contains_key("stall-warn") { number("stall-warn", 0).max(1).saturating_mul(1000) } else { ((30.0 * block_time_ms) as i64).max(600_000) };
    let mut d = Node { z: Chain::new_(config), name, self_addr: self_addr.clone(), port, peers: common_peers.clone(), candidates: candidates.clone(), rules, difficulty, data,
        peer_set: peer_set.clone(), tip_seen: (String::new(), Instant::now()), stall_warn_ms, peer_warnings: Vec::new(), rule_notes: Arc::new(Mutex::new(crate::rules::Notes::default())), final_claims: crate::final_claims::Claims::new(((5.0 * block_time_ms) as i64).max(10_000)), ignored_notes: VecDeque::new(), start_warned: None, stored_halt: None, verified: None, resync_last: None, rules_on_disk: false, sync_floor: HashMap::new(), finality_on: o.get("finality").map(|k| k != "0").unwrap_or(true), finality_min, identity, reward, faucet: o.get("faucet").map(|k| k != "0").unwrap_or(false),
        sigs: HashMap::new(), early: Default::default(), member_sets: HashMap::new(), sig_order: VecDeque::new(), signed_by_me: HashMap::new(), clock, clock_offset, mined: 0,
        envelopes: HashMap::new(), envelope_seen: HashSet::new(), mailboxes: BTreeMap::new(), mails: HashMap::new(), mail_seen: HashSet::new(), mail_bytes: 0, offers: Default::default(), takes: Default::default(), orphans: Default::default(),
        sites: BTreeMap::new(), memory_files: HashMap::new(), pending_files: HashMap::new(), site_request: 0, request_plain: false, file_hold: number("file-hold", 900) * 1000, binds: BTreeMap::new(), bridge_on: bridge.open_(), bind_tombs: BTreeMap::new(), bind_signed_tombs: BTreeMap::new(), bind_pending_tombs: BTreeMap::new(), bind_fail_limit: (number("bind-fail-limit", BIND_FAIL_LIMIT as i64).max(1)) as u32, bind_max_age: if o.contains_key("bind-max-age") { number("bind-max-age", 0).max(0) * 86_400_000 } else { BIND_MAX_AGE_MS }, gateway_requests: Vec::new(), gateway_key: gateway_key.clone(), gateway_wait: number("gateway-wait", 120) * 1000, mining_jobs: HashMap::new(), mining_last: HashMap::new(), mining_counter: 0, main_: main_.clone(), busy: Arc::new(AtomicBool::new(false)), busy_public: Arc::new(AtomicBool::new(false)), rx_window: (Instant::now(), 0), request_from: None, rx_penalty: HashMap::new(), rx_good: HashSet::new(),
        vote_log: VoteLog::open(None, "", "0", false).0, file_high: 0, sync_gate: SyncGate::default(), catching_up: false, stopping: false, withheld_logged: None, halted: None, seen_votes: VoteMemory::default(), known_voters: (String::new(), HashSet::new()), warned_no_finality: false, left_branch: None, test_network: false, mining: false, peer_heights: Default::default(), appends: Default::default(), unsaved: Default::default(), store: None, totals: Default::default(), loaded_votes: Default::default() };
    d.open_store();

    // node-to-node transport (p2p.rs): mode from --p2p-encryption, else the rules, else "prefer" (the legacy network only)
    {
        let (mode, warning) = match crate::p2p::resolve_mode(o.get("p2p-encryption").map(|s| s.as_str()), &d.rules) { Ok(x) => x, Err(e) => { d.write_(&format!("P2P ENCRYPTION SETTING INVALID: {} (node not starting)", e)); crate::own_console::exit(3); } };
        if let Some(w) = warning { d.write_(&w); }
        let secret = match crate::p2p::load_or_create_key(d.data.as_ref().map(|v| v.join("noise-key.json")).as_deref()) { Ok(k) => k, Err(e) => { d.write_(&format!("NOISE KEY: {} (node not starting)", e)); crate::own_console::exit(3); } };
        let (mut pins, broken) = crate::p2p::PinStore::load(d.data.as_ref().map(|v| v.join("peer-ids.json")), local_time());
        if let Some(b) = broken { d.write_(&b); }
        for (id, url) in &peer_entries { if let Some(id) = id { if is_address(id) { pins.pin_explicit(url, id, local_time()); } else { d.write_(&format!("--peers: '{}' is not an identity address; {} is not pinned", id, url)); } } }
        let local = crate::p2p::Local::new(&d.identity, secret, &d.z.root);
        d.write_(&format!("p2p encryption: {} ({})", mode.as_str(), crate::p2p::PATTERN));
        crate::p2p::install(crate::p2p::Context { mode, local, pins: Mutex::new(pins), names, name: d.name.clone(), encrypted: AtomicU64::new(0), plain: AtomicU64::new(0), refused: AtomicU64::new(0) });
    }
    // the first clock measurement, over the transport just installed and before the chain is read with now_()
    if let Some(y) = clock_measure(&peers) { clock_ok = true; take_clock(&mut d.clock, y, &clock_file, &d.name); }
    for w in bridge.warnings() { d.write_(&w); }
    // finality v2 depth rule override (operator decision only; see README): switch to any heavier chain, even below the last
    // final block or, without v2 finality, below tip - E
    d.z.allow_deep_reorg = o.get("allow-deep-reorg").map(|k| k != "0").unwrap_or(false);
    d.z.checkpoint = o.get("finality-checkpoint").filter(|h| lower_hex(h, 64)).cloned();
    d.test_network = entry.test;
    d.mining = mine;
    for n in &entry.notes { d.write_(n); }
    // the checkpoint (or the decision to start without one) is kept in join.json, so that later starts know it
    let mut own_record = read_record.clone();
    if entry.pin.is_some() || (entry.from_genesis && entry.network.is_some()) {
        let mut r = record.take().unwrap_or_default();
        let before = r.clone();
        if let Some(p) = &entry.pin { r.checkpoint = Some((p.height, p.hash.clone())); } else { r.from_genesis = true; }
        d.left_branch = r.left.clone();
        if let Some(l) = &r.left { d.write_(&format!("note: this node gave up a branch at block {} {} for the checkpoint; see entryCheckpoint in /status", l["height"], l["tip"].as_str().unwrap_or(""))); }
        if r != before { if let Some(Err(e)) = d.data.as_ref().map(|v| r.save(v)) { refuse(e); } own_record = Some(r); }
    }
    if let (Some(v), Some(f)) = (&d.data, folder) {
        match f.started(&read_record, &read_rules, own_record, own_rules, &d.identity.address) {
            Some(ours) => crate::own_folders::renew_as(v, noted, &ours.digest()),
            None if foreign => refuse("FOLDER CHANGED: somebody wrote into this folder while the node started".into()),
            None => {}
        }
    }
    if let Some(f) = &chain_file {
        match crate::chain_file::check(f) {
            Ok(crate::chain_file::Checked::Fine) => {}
            Ok(crate::chain_file::Checked::Ended) => d.write_(&format!("WARNING: the last line of {} had no end (a crash?); the block in it is whole and kept", f.display())),
            Ok(crate::chain_file::Checked::Cut { offset, bytes, kept }) => d.write_(&format!("WARNING: CHAIN FILE: the last line of {} was not whole (a crash while it was written?): {} bytes cut off at byte {}, kept in {}. The block is fetched again from peers", f.display(), bytes, offset, kept.display())),
            Err(e) => { d.write_(&format!("{} (node not starting)", e)); crate::own_console::exit(3); }
        }
    }
    // a halt of an earlier run, or the decision about it, read before the chain: a decided checkpoint limits the chain from its first block on
    let mut halt_unreadable = None;
    if d.z.config.finality_v2_height.is_some() {
        if let Some(f) = d.file_(HALT_FILE) {
            match crate::chain_file::Halt::load(&f) {
                Ok(mut h) => {
                    // whoever made the folder can have written the decision: the halt stands, and the operator decides with --finality-checkpoint
                    if let Some(h) = h.as_mut().filter(|h| foreign && h.resolved.is_some()) { h.resolved = None; d.write_("the decision about a halt in this folder does not count (--check-entry)"); }
                    if d.z.checkpoint.is_none() { d.z.checkpoint = h.as_ref().and_then(|h| h.resolved.clone()); }
                    d.stored_halt = h;
                }
                Err(e) => halt_unreadable = Some(e),
            }
        }
    }
    if let Some(c) = &d.z.checkpoint { d.write_(&format!("finality checkpoint (operator decision): following only chains with block {}", &c[..12])); }
    if d.z.allow_deep_reorg { d.write_("WARNING: --allow-deep-reorg is on: the finality v2 depth rule is lifted"); }
    // chain, finality, envelopes and service records are reloaded from disk
    let t0 = Instant::now();
    // The finality file is read BEFORE the chain and verified the moment the finalized block is loaded: finding the members needs the state before that block,
    // and that state is in memory only at that moment. If it were checked after the whole chain is loaded and finality is more than 300 blocks behind the tip
    // (e.g. the second signing node has been down for days), the state would be pruned and finality FORGOTTEN: the node could accept a fork
    // going below the finalized block (seen on the live network: finality 3592 showed as 0 with the tip at 5350).
    let file_lock: Option<(String, Vec<Value>)> = d.file_("kilit.json").and_then(|k| std::fs::read_to_string(k).ok()).and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .map(|k| (k["ozet"].as_str().unwrap_or("").to_string(), k["imzalar"].as_array().cloned().unwrap_or_default()));
    let mut finality_loaded = false;
    // entry checkpoint: if the chain file has its block, only that chain is loaded. If not, the file is from before the checkpoint was
    // reached: it is loaded as it is, and from then on only the checkpoint's chain is taken
    let mut late_pin = entry.pin.clone();
    // the file is read line by line, here and below: it can be larger than the memory. `check` has read it, so an error now is the disk's
    let unreadable = |d: &Node, e: std::io::Error| -> ! { d.write_(&format!("the chain file cannot be read: {} (node not starting)", e)); crate::own_console::exit(3) };
    let stored = chain_file.as_ref().filter(|f| f.exists());
    if let (Some(f), Some(mut p)) = (stored, late_pin.clone()) {
        match crate::pin::path_in_file(f, p.height, &p.hash) { Ok(Some(path)) => { p.learn(path); d.z.pin = Some(p); late_pin = None; } Ok(None) => {} Err(e) => unreadable(&d, e) }
    }
    // blocks this node verified before (verified.rs) go in without computing their RandomX value again
    let mut verified = match verified_part(&d, o.get("recheck").map(|k| k != "0").unwrap_or(false)) { Ok(v) => v, Err(e) => unreadable(&d, e) };
    if let (Some(f), Some(store)) = (stored, d.store.clone()) {
        let now_ = d.now_();
        let (mut refused, mut aside) = (crate::chain_file::Refused::default(), crate::pin::Aside::default());
        let (mut lines, mut count) = (match crate::chain_file::Lines::open(f) { Ok(l) => l, Err(e) => unreadable(&d, e) }, 0);
        loop {
            let (n, offset, line_) = match lines.read() { Ok(Some(l)) => l, Ok(None) => break, Err(e) => unreadable(&d, e) };
            count = n + 1;
            let Ok(b) = serde_json::from_str::<Value>(line_) else { continue };
            let taken = store.loading(offset, line_, || match verified.as_mut() { Some(v) => v.add(&mut d.z, n, &b, now_), None => d.z.add_block(&b, now_) });
            if let Err(why) = taken { refused.note(n + 1, &b, why, b["onceki"].as_str().and_then(|p| d.z.height_of(p)), d.height()); aside.note(&b, why, b["onceki"].as_str().and_then(|p| d.z.work_of(p)), d.z.own_work(&b)); }
            else { d.totals.borrow_mut().follow(&d.z, Some(&b)); d.note_votes(&b); }
            d.file_high = d.file_high.max(height_of(&b).unwrap_or(0));
            if !finality_loaded { if let Some((hash_, sigs)) = &file_lock { if d.z.blocks.contains_key(hash_) {
                finality_loaded = true;
                for i in sigs { d.add_sig(hash_, i["adres"].as_str().unwrap_or(""), i["imza"].as_str().unwrap_or(""), None); }
            } } }
        }
        if let Some(m) = refused.warning(d.height()) { d.write_(&m); }
        if verified.is_some() && count > 0 { d.write_(&format!("chain file: {} lines read, the proof of work of {} blocks computed, {} ms", count, d.z.rx_checks.get(), t0.elapsed().as_millis())); }
        d.verified = verified;
        // the file also holds the branch this node followed until now (the checkpoint is new, and its block came as a side branch)
        if !d.z.awaits_pin() { if let Some(l) = aside.left(d.z.work_at(&d.z.tip)) { d.branch_left(l); } }
        if let Some(m) = d.verified.as_mut().and_then(|v| v.write()) { d.write_(&m); }          // after the branch is out of the file, before any refusal below
    } else { d.verified = verified; }
    if let Some(p) = late_pin {
        if d.height() >= p.height { refuse(format!("{} {}", d.name, crate::join::conflict(&p, d.height()))); }
        d.z.pin = Some(p.following(&d.z.tip));
    }
    if d.z.awaits_pin() { d.write_("the checkpoint block is not in this node's chain yet; the node does not mine until it is"); }
    if !finality_loaded { if let Some((hash_, sigs)) = &file_lock { for i in sigs { d.add_sig(hash_, i["adres"].as_str().unwrap_or(""), i["imza"].as_str().unwrap_or(""), None); } } }
    d.load_envelopes();
    d.load_service_file();

    if d.z.config.finality_v2_height.is_some() {
        let (log, say) = VoteLog::open(d.data.as_deref(), &d.identity.address, &d.z.root, o.get("finality-vote-now").map(|k| k != "0").unwrap_or(false));
        d.vote_log = log;
        for m in say { d.write_(&m); }
    }
    d.check_stored_halt();
    if let Some(e) = halt_unreadable {
        d.write_(&format!("CONFLICTING FINALITY: a halt is stored, but {}. Mining and finality signing are STOPPED until the file is repaired, or removed deliberately", e));
        d.halted = Some(e);
    }
    d.load_vote_log();
    d.write_(&crate::version::line());
    d.report_ignored();
    d.warn_start();
    d.write_(&format!("ready {} kind=rust address={} reward={} height={} finality={} sites={} load={} ms", d.self_addr, &d.identity.address[24..36], &d.reward[24..36], d.height(), d.z.finalized_height, d.sites.len(), t0.elapsed().as_millis()));
    tip_height.store(d.height(), Ordering::Relaxed);
    // threads polling peers: tip (catches missed broadcasts and late joining), finality votes, clock, missing sites and mailboxes, discovery
    {
        let (main1, peers1, busy1, root1, set1) = (main_.clone(), common_peers.clone(), d.busy.clone(), d.z.root.clone(), peer_set.clone());
        let (self_addr1, name1, heights1) = (self_addr.clone(), d.name.clone(), d.peer_heights.clone());
        let v2_set = d.z.config.finality_v2_height.is_some();
        if v2_set { resync_run::start(main_.clone(), peer_set.clone(), d.busy.clone(), chain_file.clone(), d.store.clone()); }
        // a node of another network cannot be a peer: every peer in the list (including those given with --peers) is polled now and then; if the network name in its rules
        // does not match ours, it is removed from the list. Blocks cannot be added anyway because of the root; this avoids useless traffic and reveals a wrong setup early.
        {
            let (peers0, set0, my_rules, name0, notes0, tip0) = (common_peers.clone(), peer_set.clone(), d.rules.clone(), d.name.clone(), d.rule_notes.clone(), tip_height.clone());
            std::thread::spawn(move || {
                let mut first_ = true;
                loop {
                    std::thread::sleep(Duration::from_secs(if first_ { 1 } else { 15 }));
                    first_ = false;
                    // under "require" a peer that turned out to be a plain (old) node is dropped
                    if let Some(ctx) = crate::p2p::context() {
                        for e in ctx.pins.lock().unwrap().refused_plain() {
                            let mut set = set0.lock().unwrap();
                            if set.contains(&e) { set.remove(&e); *peers0.lock().unwrap() = set.all(); println!("{} {} PEER DROPPED (plain peer, p2p encryption required): {}", clock_text(), name0, e); }
                        }
                    }
                    let list: Vec<String> = peers0.lock().unwrap().clone();
                    notes0.lock().unwrap().keep(&list);
                    for e in list {
                        // compared, never adopted. Over the encrypted transport; a plain answer counts only for a peer that never completed a
                        // handshake: a node of another network cannot (the network is in the prologue), nor can an old peer
                        let k = match rules_to_compare(&e, 2000) { Some(k) => k, None => continue };
                        // as they apply at the tip now: a difference that starts above it is only shown, until the tip gets there
                        let verdict = crate::rules::compare(&my_rules, &k, tip0.load(Ordering::Relaxed));
                        for line_ in notes0.lock().unwrap().set(&e, &verdict) { println!("{} {} PEER WARNING: {}", clock_text(), name0, line_); }
                        if let crate::rules::Verdict::Drop(why) = verdict {
                            { let mut set = set0.lock().unwrap(); set.remove(&e); *peers0.lock().unwrap() = set.all(); }
                            trusted_peers().lock().unwrap().retain(|x| *x != e);
                            println!("{} {} PEER REMOVED ({} [{}]", clock_text(), name0, why, e);
                        }
                    }
                }
            });
        }
        std::thread::spawn(move || {
            let mut r = Rng::new_();
            let (mut behind, mut turns) = (handover::Behind::default(), Turns::new(set1.lock().unwrap().settings.drop_after_ms));
            loop {
                std::thread::sleep(Duration::from_millis(2500));
                let list = peers1.lock().unwrap().clone();
                let peer = match turns.next_(&list, &mut r, Instant::now()) { Some(e) => e, None => continue };
                let (answer, slow) = peer_tip(&peer, turns.all_mute).map_or((None, false), |(t, slow)| (Some(t), slow));
                let tip = match answer.as_ref().and_then(|t| t["tepe"].as_str().map(String::from)) { Some(t) => { set1.lock().unwrap().mark_ok(&peer, local_time()); if slow { turns.slow(&peer, Instant::now()); } else { turns.spoke(&peer); } t } None => { turns.silent(&peer, Instant::now()); continue } };
                // while blocks are being downloaded our own final is expected to be behind: no comparison
                if v2_set && !busy1.load(Ordering::SeqCst) {
                    let id = crate::p2p::context().and_then(|c| c.pins.lock().unwrap().pinned_id(&peer).map(String::from));
                    let _ = main1.send(Event::FinalClaim { peer: peer.clone(), id, claim: answer.as_ref().and_then(crate::final_claims::parse) });
                }
                if let Some(h) = answer.as_ref().and_then(height_of) { heights1.lock().unwrap().insert(peer.clone(), (h, Instant::now())); }
                // the other direction: the peer lacks blocks of ours, and may not be able to fetch them
                let mine = make_request(&main1, "GET", "/tip", Vec::new()).and_then(|r| serde_json::from_slice::<Value>(&r.body).ok()).unwrap_or(Value::Null);
                let heights = (answer.as_ref().and_then(height_of).unwrap_or(0), height_of(&mine).unwrap_or(0));
                let known = !busy1.load(Ordering::SeqCst) && mine["tepe"].as_str().map_or(false, |o| o != tip && o != root1) && (tip == root1 || ask(&main1, Query::BlockKnown(tip.clone())));
                if behind.seen(&peer, &tip, known, heights, Instant::now()) {
                    let (m, l, p, a, n) = (main1.clone(), peers1.clone(), peer.clone(), self_addr1.clone(), name1.clone());
                    std::thread::spawn(move || handover::start(m, l, p, a, &n));
                }
                if tip == root1 { continue; }
                if busy1.load(Ordering::SeqCst) { continue; }
                if turns.awaited(&peer).map_or(false, |h| ask(&main1, Query::BlockKnown(h))) { turns.served(&peer, Instant::now()); }
                if ask(&main1, Query::BlockKnown(tip.clone())) { continue; }
                if !turns.may_fetch(&list, &peer, Instant::now()) { continue; }
                let came = block_of(&peer, &tip).map(|b| serve_block(&main1, b, Some(peer.clone())));
                turns.asked(&peer, &tip, came.as_ref().map(|w| w.as_deref()), Instant::now());
            }
        });
        if d.finality_on && d.z.config.finality_v2_height.is_some() {
            // finality vote quarantine: ask the peers for their tips and for this identity's votes until votes are allowed again
            let (main2, peers2, me) = (main_.clone(), common_peers.clone(), d.identity.address.clone());
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(10));
                if !ask(&main2, Query::VoteQuarantine) { continue; }
                let list = peers2.lock().unwrap().clone();
                let (mut tips, mut votes) = (Vec::new(), Vec::new());
                for e in list {
                    // an answer is both: the votes and the tip (a peer without /votes-of does not count)
                    match peer_json(&format!("{}/votes-of?voter={}", e, me), 3000) { Some(Value::Array(held)) => votes.extend(held.into_iter().take(64)), _ => continue }
                    if let Some(t) = peer_json(&format!("{}/tip", e), 3000) { if let (Some(h), Some(y)) = (t["tepe"].as_str(), height_of(&t)) { tips.push((e.clone(), h.to_string(), y)); } }
                }
                if main2.send(Event::VoteSync { tips, votes }).is_err() { return; }
            });
        }
        if d.finality_on {
            let (main2, peers2, busy2, finality_height2, tip2) = (main_.clone(), common_peers.clone(), d.busy.clone(), finality_height.clone(), tip_height.clone());
            std::thread::spawn(move || {
                let mut r = Rng::new_();
                loop {
                    std::thread::sleep(Duration::from_millis(2000));
                    let peer = match pick(&peers2, &mut r) { Some(e) => e, None => continue };
                    let list = peer_json(&format!("{}/finality-votes?after={}", peer, finality_height2.load(Ordering::Relaxed)), 3000).and_then(|v| v.as_array().cloned()).unwrap_or_default();
                    votes_from(&main2, &peer, &list, &busy2, &tip2, |h| block_of(&peer, h));
                }
            });
        }
        let (main3, peers3) = (main_.clone(), common_peers.clone());
        let first_measure = clock_ok;
        std::thread::spawn(move || { let mut measured = first_measure; loop { std::thread::sleep(Duration::from_secs(if measured { 20 } else { 1 })); let l = peers3.lock().unwrap().clone(); if l.is_empty() { continue; } if let Some(y) = clock_measure(&l) { measured = true; let _ = main3.send(Event::Clock(y.0, y.1)); } } });
        offers::follow_takes(main_.clone(), common_peers.clone(), Duration::from_secs(number("peer-interval", 20).max(1) as u64));
        // fill in missing pages and mailboxes from peers: a node that joined late or was down catches up this way
        let (main4, peers4, interval, rpc4) = (main_.clone(), common_peers.clone(), number("peer-interval", 20).max(1) as u64, bridge.clone());
        std::thread::spawn(move || {
            let mut r = Rng::new_();
            // mail reconciliation memory: this bucket of this peer was checked in this state (not asked again until it changes); records that could not be stored are not requested again
            let (mut checked, mut rejected): (HashMap<(String, &'static str, usize), String>, HashSet<String>) = (HashMap::new(), HashSet::new());
            let mut boards = HashMap::new();
            loop {
                std::thread::sleep(Duration::from_secs(interval));
                let peer = match pick(&peers4, &mut r) { Some(e) => e, None => continue };
                // missed mail and messages: first a short fingerprint; if equal, nothing else is asked
                let from_us = |path_: &str| -> Value { make_request(&main4, "GET", path_, Vec::new()).and_then(|y| serde_json::from_slice::<Value>(&y.body).ok()).unwrap_or(Value::Null) };
                if let Some(them) = peer_json(&format!("{}/mail-summary", peer), 3000) {
                    let us = from_us("/mail-summary");
                    let different: Vec<&'static str> = ["mail", "zarf"].into_iter().filter(|t| them[*t].is_array() && them[*t] != us[*t] && checked.get(&(peer.clone(), *t, ALL_BUCKETS)) != Some(&diff_trace(&them[*t], &us[*t]))).collect();
                    let (ok, bucket_map) = if different.is_empty() { (Value::Null, Value::Null) } else { (peer_json(&format!("{}/mail-summary?bucket=1", peer), 3000).unwrap_or(Value::Null), from_us("/mail-summary?bucket=1")) };
                    for kind in different {
                        let mut everything = ok[kind]["kova"].is_array();      // were all differing buckets checked (if so, the bucket summary for this kind is not asked again until either side changes)
                        for bucket in 0..16usize {
                            let o = &ok[kind]["kova"][bucket];
                            if !o.is_array() || *o == bucket_map[kind]["kova"][bucket] { continue; }
                            let (key, trace) = ((peer.clone(), kind, bucket), diff_trace(o, &bucket_map[kind]["kova"][bucket]));
                            if checked.get(&key) == Some(&trace) { continue; }
                            let identity_path = format!("/mail-ids?kind={}&bucket={:x}", kind, bucket);
                            let theirs = match peer_json(&format!("{}{}", peer, identity_path), 5000).and_then(|v| v.as_array().cloned()) { Some(l) => l, None => { everything = false; continue; } };
                            let list = |v: &Value| -> HashSet<String> { v.as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
                            let our = list(&from_us(&identity_path));
                            let missing: Vec<String> = theirs.iter().filter_map(|x| x.as_str()).filter(|k| lower_hex(k, 16) && !our.contains(*k) && !rejected.contains(*k)).map(String::from).take(2000).collect();
                            let (mut done, mut tried) = (missing.len() < 2000, Vec::new());
                            for part in missing.chunks(40) {
                                let logs = match peer_json(&format!("{}/mail-fetch?kind={}&k={}", peer, kind, part.join(",")), 8000).and_then(|v| v.as_array().cloned()) { Some(l) => l, None => { done = false; break; } };
                                if logs.len() < part.len() { done = false; }           // partial reply: the rest in the next round
                                for x in logs {
                                    if let Some(k) = x["k"].as_str() { tried.push(k.to_string()); }
                                    let body = object(vec![("etiket", Some(x["etiket"].clone())), ("zarf", Some(x["zarf"].clone())), ("zaman", Some(x["zaman"].clone())), ("damga", x.get("damga").cloned()), ("kimden", Some(json!(peer)))]);
                                    make_request(&main4, "POST", if kind == "mail" { "/mail" } else { "/envelope" }, body.to_string().into_bytes());
                                }
                            }
                            if !tried.is_empty() {            // a record that was served but did not get stored here (no stamp, mailbox full, expired) is not requested again
                                let now_ours = list(&from_us(&identity_path));
                                if rejected.len() > 200_000 { rejected.clear(); }
                                for k in tried { if !now_ours.contains(&k) { rejected.insert(k); } }
                            }
                            if done { if checked.len() > 20_000 { checked.clear(); } checked.insert(key, trace); } else { everything = false; }
                        }
                        if everything { checked.insert((peer.clone(), kind, ALL_BUCKETS), diff_trace(&them[kind], &from_us("/mail-summary")[kind])); }
                    }
                }
                let own = |m: &str, p: &str, b: Vec<u8>| make_request(&main4, m, p, b).and_then(|y| serde_json::from_slice(&y.body).ok());
                offers::catch_up(&peer, &mut boards, &own);
                let ours: HashMap<String, i64> = make_request(&main4, "GET", "/sites", Vec::new()).and_then(|y| serde_json::from_slice::<Value>(&y.body).ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().map(|x| (x["sahip"].as_str().unwrap_or("").to_string(), x["surum"].as_i64().unwrap_or(0))).collect();
                for x in peer_json(&format!("{}/sites", peer), 3000).and_then(|v| v.as_array().cloned()).unwrap_or_default() {
                    let owner = x["sahip"].as_str().unwrap_or("");
                    if ours.get(owner).copied().unwrap_or(0) >= x["surum"].as_i64().unwrap_or(0) || !lower_hex(owner, 88) { continue; }
                    if let Some(y) = peer_json(&format!("{}/site/{}", peer, owner), 8000) { make_request(&main4, "POST", "/site", json!({ "beyan": y["beyan"], "kimden": peer }).to_string().into_bytes()); }
                }
                for b in peer_json(&format!("{}/mailboxes-stamped", peer), 3000).and_then(|v| v.as_array().cloned()).unwrap_or_default() {
                    make_request(&main4, "POST", "/mailbox-of", object(vec![("beyan", Some(b["beyan"].clone())), ("damga", b.get("damga").cloned()), ("kimden", Some(json!(peer)))]).to_string().into_bytes());
                }
                if rpc4.open_() {            // name binds: those we lack or that are newer are taken after verifying them ourselves
                    let ours: HashMap<String, i64> = make_request(&main4, "GET", "/binds", Vec::new()).and_then(|y| serde_json::from_slice::<Value>(&y.body).ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().map(|x| (x["isim"].as_str().unwrap_or("").to_string(), x["zaman"].as_i64().unwrap_or(0))).collect();
                    // signed tombstones FIRST, so a replayed old binding that the peer still lists is already refused (a node joining later gets both)
                    for x in peer_json(&format!("{}/bind-tombs", peer), 3000).and_then(|v| v.as_array().cloned()).unwrap_or_default() {
                        if let Ok(t) = tomb_decode(&x) { if ask(&main4, Query::TombFresh(t.key(), t.time_)) { apply_unbind(&main4, &rpc4, &x, Some(peer.clone())); } }
                    }
                    for x in peer_json(&format!("{}/binds", peer), 3000).and_then(|v| v.as_array().cloned()).unwrap_or_default() {
                        let (name_, time_) = (x["isim"].as_str().unwrap_or("").to_string(), x["zaman"].as_i64().unwrap_or(0));
                        let address = x["adres"].as_str().and_then(crate::services::read_address).unwrap_or_default();
                        // cheap check first (tombstones, age): a record the node would refuse anyway costs no read of the other network
                        if ours.get(&name_).copied().unwrap_or(0) < time_ && ask(&main4, Query::BindFresh(name_, address, time_)) { apply_bind(&main4, &rpc4, &x, Some(peer.clone())); }
                    }
                }
            }
        });
        // DISCOVERY: nodes learn about each other from their peers. Knowing a single peer is enough; the rest is found by asking the network.
        // A new address is not added immediately: it is probed first (is it up) and its rules are compared with ours (a node of another network is not added).
        // In the same round the peer's pending txs are fetched too: a tx missed while down catches up this way.
        let (main5, peers5, candidates5, self_addr5, rules5, interval5) = (main_.clone(), common_peers.clone(), candidates.clone(), self_addr.clone(), d.rules.clone(), number("discovery-interval", 30).max(1) as u64);
        let (set5, seeds5, anchors_file5, name5, tip5) = (peer_set.clone(), seeds.clone(), anchors_file.clone(), d.name.clone(), tip_height.clone());
        std::thread::spawn(move || {
            if !discovery_on { return; }
            let mut r = Rng::new_();
            let Some(ctx5) = crate::p2p::context() else { return };
            let mut discovery = discovery::Discovery::new(known_file.as_ref().map(|f| crate::peers::Known::load(f, local_time())).unwrap_or_default(), anchors_named);
            let report = |peer: &str| { peer_http("POST", &format!("{}/peer", peer), Some(&json!({ "kimden": self_addr5 }).to_string()), 2000); };
            let beginning = peers5.lock().unwrap().clone();
            for peer in beginning { report(&peer); }
            let mut first_ = true;
            loop {
                std::thread::sleep(Duration::from_secs(if first_ { 1 } else { interval5 }));
                first_ = false;
                let peer = pick(&peers5, &mut r);
                let theirs: Vec<String> = peer.as_ref().and_then(|peer| peer_json(&format!("{}/peers", peer), 3000)).and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().filter_map(|x| x.as_str().map(String::from)).take(20).collect();
                let announced = std::mem::take(&mut *candidates5.lock().unwrap());
                let fits = |k: &Value| crate::rules::may_admit(&rules5, k, tip5.load(Ordering::Relaxed));
                let around = discovery::Around { ctx: ctx5, set: &*set5, seeds: &seeds5, own: &self_addr5, fits: &fits, now: &local_time, pause_ms: crate::peers::KNOWN_PAUSE_ROUNDS * 1000 * interval5 as i64 };
                discovery.round(&around, theirs, announced, |n| (r.next_() % n as u64) as usize, |u| { let all = set5.lock().unwrap().all(); *peers5.lock().unwrap() = all; if let Some(u) = u { report(u); } });
                // found peers that stopped answering leave (the --peers given by the operator stay); the anchors are saved
                {
                    let mut set = set5.lock().unwrap();
                    let silent = set.silent(local_time());
                    for u in &silent { set.remove(u); println!("{} {} peer dropped (no answer for {} s): {}", clock_text(), name5, set.settings.drop_after_ms / 1000, u); }
                    if !silent.is_empty() { *peers5.lock().unwrap() = set.all(); }
                    let anchors = set.anchors(2);
                    let answered: Vec<(String, String, i64)> = set.outgoing().iter().filter_map(|e| Some((e.url.clone(), e.group.clone(), e.last_ok_ms?))).collect();
                    let refused: Vec<String> = set.refused.iter().cloned().collect();
                    drop(set);
                    let known = &mut discovery.known;
                    let mut changed = known.learn(&answered, local_time());
                    for u in &refused { changed |= known.forget(u); }
                    if changed { if let Some(f) = &known_file { known.save(f); } }
                    if !anchors.is_empty() { if let Some(f) = &anchors_file5 { if crate::peers::load_anchors(f) != anchors { crate::peers::save_anchors(f, &anchors); } } }
                }
                if let Some(peer) = peer {
                    let ours: HashSet<String> = make_request(&main5, "GET", "/pending", Vec::new()).and_then(|y| serde_json::from_slice::<Value>(&y.body).ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default().iter().map(|t| t["imza"].to_string()).collect();
                    for t in peer_json(&format!("{}/pending", peer), 3000).and_then(|v| v.as_array().cloned()).unwrap_or_default() {
                        if !ours.contains(&t["imza"].to_string()) { make_request(&main5, "POST", "/tx", json!({ "tx": t, "kimden": peer }).to_string().into_bytes()); }
                    }
                }
            }
        });
    }

    // name bridge: owners of bound names are re-read periodically (--bind-renew, default 600 s; the first round runs a few seconds after startup).
    //  - a definite answer that the signer no longer holds the name (other owner, address record changed, expired, gone): the bind is dropped (tombstone kept)
    //  - the network could not be read, or the reply was malformed, or the endpoints disagree: the bind is kept but counted as a failure;
    //    after --bind-fail-limit (6) failures in a row it is suspended (not resolved, sends refused, record kept) until a read succeeds again
    //  - a bind read from the disk does not resolve until a check has read its owner; without a bridge that is never
    // ACCEPTED WINDOW: between two rounds a transfer on the other network is not yet seen; messages, mail and payments sent to the name in that time
    // (at most one interval, 600 s by default) still go to the previous holder's JJ address. /bind/<name> shows the last successful verification time.
    if bridge.open_() {
        let rpc = bridge.clone();
        let (main6, interval6) = (main_.clone(), number("bind-renew", 600).max(1) as u64);
        std::thread::spawn(move || { let mut wait = interval6.min(5); loop {
            std::thread::sleep(Duration::from_secs(wait));
            wait = interval6;
            // pending owner tombstones (could not be verified when they arrived): retried; still unreadable -> pending again
            let (g, a) = mpsc::channel();
            if main6.send(Event::TombsPendingTake { response: g }).is_ok() { for x in a.recv().unwrap_or_default() { apply_unbind(&main6, &rpc, &x, None); } }
            for x in make_request(&main6, "GET", "/binds?full=1", Vec::new()).and_then(|y| serde_json::from_slice::<Value>(&y.body).ok()).and_then(|v| v.as_array().cloned()).unwrap_or_default() {
                let (name_, owner) = (x["bag"]["isim"].as_str().unwrap_or("").to_string(), x["sahip"].as_str().unwrap_or("").to_string());
                let _ = match check_owner(&rpc, &name_, &owner) {
                    Ok(Verdict::Owner) => main6.send(Event::BindChecked { name_, owner, ok: true }),
                    Ok(_) => main6.send(Event::Unbind { name_, owner }),
                    Err(_) => main6.send(Event::BindChecked { name_, owner, ok: false }),
                };
            }
        } });
    }
    // miner endpoint: --stratum 1 (port + 20) or --stratum <port>. Accepts connections only from this computer.
    if let Some(k) = o.get("stratum") {
        let gateway = if k == "1" { port + 20 } else { k.parse().unwrap_or(port + 20) };
        match TcpListener::bind(("127.0.0.1", gateway)) {
            Ok(listener) => { d.write_(&format!("miner endpoint 127.0.0.1:{}", gateway)); let main_ = main_.clone(); std::thread::spawn(move || { let mut session = 0u64; for b in listener.incoming().flatten() { session += 1; let (a, n) = (main_.clone(), session); std::thread::spawn(move || miner_connection(b, a, n)); } }); }
            Err(e) => d.write_(&format!("cannot open miner endpoint: {}", e)),
        }
    }
    // built-in miner: if the chain's rules have RandomX and the node mines. --mining-thread N (default 1; 0: external miners only).
    // --mine-only-idle 1: mining stands still while mouse or keyboard are in use (node/miners.rs).
    // --rate sets the total attempts-per-second limit at RandomX height (split among the threads); the default 3000 sets no limit.
    // All threads this computer can use are there from the start, also when the node does not mine now: POST /mine switches mining on and off and sets
    // the number (`Node::switch_mining`). One that is not wanted sleeps and holds no memory for mining.
    let n = number("mining-thread", 1).clamp(0, 64) as u64;
    let only_idle = o.get("mine-only-idle").map_or(false, |k| k != "0");
    miners::set(Some(n), Some(only_idle));
    if only_idle && !miners::knows_idle() { d.write_("--mine-only-idle: this system does not tell when the computer is idle; mining does not wait"); }
    if d.z.config.randomx_height.is_some() {
        for seq in 0..n.max(miners::cores()) { let main_ = main_.clone(); std::thread::spawn(move || builtin_miner(main_, rate as f64, seq)); }
        if o.get("mine-low-priority").map(|k| k != "0").unwrap_or(false) { MINE_LOW_PRIORITY.store(true, Ordering::Relaxed); }
        if mine && n > 0 { d.write_(&format!("built-in miner: {} threads, lowest priority{} (runs from RandomX height on)", n, if MINE_LOW_PRIORITY.load(Ordering::Relaxed) { ", quarter rate while the computer is in use" } else { "" })); }
    }
    ready.store(true, Ordering::SeqCst);
    // main loop: events, timed jobs and mining
    let mut candidate: Option<(Value, Option<i64>, String, ((usize, usize), usize), u64)> = None;      // (block, work, for which tip, for which queue, next nonce)
    let (mut last_tick, mut random, startup) = (Instant::now(), Rng::new_(), Instant::now());
    let (mut last_bind, mut last_cleanup, mut last_mail) = (Instant::now(), Instant::now(), Instant::now());
    let cleanup_interval = Duration::from_secs(if number("cleanup-interval", 0) != 0 { number("cleanup-interval", 0) as u64 } else { 300 });
    let mut last_store = Instant::now();
    loop {
        // blocks a failing disk did not take: tried again also when no new block comes
        if !d.unsaved.is_empty() && last_store.elapsed() > Duration::from_secs(5) { last_store = Instant::now(); d.store_blocks(); }
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(Event::Request { method, path_, body, who, plain_net, response }) => {
                let y = if method == "GET" { d.stored_blocks(&path_) } else { None };
                let y = y.unwrap_or_else(|| { d.request_from = who; d.request_plain = plain_net; let y = d.request(&method, &path_, &body); d.request_from = None; d.request_plain = false; Answer::Now(y) });
                let _ = response.send(y);
                if d.stopping {
                    d.store_blocks();
                    d.write_("stopping, as asked by a program on this computer");
                    std::thread::sleep(Duration::from_millis(300));      // the answer goes out; nothing is written meanwhile, the files belong to this loop
                    std::process::exit(0);
                }
            }
            Ok(Event::Block { block, sender, fetched_from, propagate, response }) => {
                let r = d.block_arrived_inner(&block, sender.as_deref(), propagate, false, fetched_from.is_some());
                if let Some(p) = fetched_from { if r.as_deref() == Some("ignored-branch") || block["hash"].as_str().map_or(false, |h| d.z.is_ignored(h)) { d.refuse_peer(&p, "served blocks of an ignored branch"); } }
                if let Some(c) = response { let _ = c.send(r); } }
            Ok(Event::Sig { hash_, address, sig, sender }) => d.add_sig(&hash_, &address, &sig, sender.as_deref()),
            Ok(Event::Query { what, response }) => { let _ = response.send(match what {
                Query::VoteQuarantine => d.vote_quarantine(),
                Query::BlockKnown(h) => d.z.blocks.contains_key(&h), Query::StateKnown(h) => d.z.states.contains_key(&h) || d.z.is_ignored(&h),          // the child of an ignored block is refused: a sync need not go further back
                Query::BindFresh(name_, address, time_) => bind_fresh(time_, d.binds.get(&name_).map(|b| b.time_), d.tomb_time(&name_, &address), Some((d.now_(), d.bind_max_age))).is_ok(),
                Query::BindHeld(name_, address, time_) => d.binds.get(&name_).map(|b| b.address == address && b.time_ == time_).unwrap_or(false),
                Query::TombFresh(key, time_) => tomb_fresh(time_, d.bind_signed_tombs.get(&key).map(|x| x.0), Some(d.now_())).is_ok(),
            }); }
            Ok(Event::VoteSync { tips, votes }) => d.vote_sync(&tips, &votes),
            Ok(Event::FileEntry(inner)) => { d.put_file(&inner); }
            Ok(Event::Bind { log, sender, response }) => { let _ = response.send(d.bind_put(&log, sender.as_deref(), false)); }
            Ok(Event::Unbind { name_, owner }) => {
                if d.binds.get(&name_).map(|b| b.owner == owner).unwrap_or(false) {
                    // tombstone: the removal time (or the record's own time if that is later); a record not newer than it is refused from now on
                    let removed = d.binds.remove(&name_).map(|b| b.time_).unwrap_or(0);
                    let tomb = d.now_().max(removed);
                    d.bind_tombs.insert(name_.clone(), tomb);
                    d.add("hizmet.jsonl", &json!({ "t": "bag-sil", "isim": name_, "zaman": tomb }));
                    d.write_(&format!("name bind dropped (owner changed, expired or gone) {}", name_));
                }
            }
            Ok(Event::Tomb { log, sender, response }) => { let _ = response.send(d.tomb_put(&log, sender.as_deref(), false)); }
            Ok(Event::TombPending { log }) => {           // newest per key; at most 1000 kept (not applied, not spread, not written to disk)
                if let Ok(t) = tomb_decode(&log) {
                    let key = t.key();
                    let newer = d.bind_pending_tombs.get(&key).and_then(|p| p["zaman"].as_i64()).map(|p| p < t.time_).unwrap_or(true);
                    if newer && (d.bind_pending_tombs.len() < 1000 || d.bind_pending_tombs.contains_key(&key)) { d.bind_pending_tombs.insert(key, log); }
                }
            }
            Ok(Event::TombsPendingTake { response }) => { let _ = response.send(std::mem::take(&mut d.bind_pending_tombs).into_values().collect()); }
            Ok(Event::BindChecked { name_, owner, ok }) => {
                let (now_, limit) = (d.now_(), d.bind_fail_limit);
                let note = match d.binds.get_mut(&name_).filter(|b| b.owner == owner) {
                    Some(b) if ok => { let was = b.failures >= limit; b.failures = 0; b.checked = Some(now_); if was { Some("verified again, no longer suspended") } else { None } }
                    Some(b) => { b.failures = b.failures.saturating_add(1); if b.failures == limit { Some("suspended (its network could not be read)") } else if b.failures == 1 { Some("could not be verified (its network could not be read); kept") } else { None } }
                    None => None,
                };
                if let Some(n) = note { d.write_(&format!("name bind {} {}", name_, n)); }
            }
            Ok(Event::MiningJob { reward, response }) => { let _ = response.send(if !reward.is_empty() { d.mining_job(&reward) } else if d.mining && !miners::waiting() { let own = d.reward.clone(); d.mining_job(&own) } else { None }); }
            Ok(Event::MiningResult { no, nonce, response }) => { let _ = response.send(d.mining_result(no, nonce)); }
            Ok(Event::Clock(y, answers)) => {
                take_clock(&mut d.clock, (y, answers), &clock_file, &d.name);
                clock_ok = true;
            }
            Ok(Event::Path { peer, path }) => if let Some(p) = d.z.pin.as_mut() { match path {
                Some(l) => p.learn(l),
                None => { let why = format!("its chain does not contain the checkpoint block {} {}", p.height, &p.hash[..12]); d.refuse_peer(&peer, &why); }
            } },
            Ok(Event::Read(f)) => f(&d.z),
            Ok(Event::ResyncWant(g)) => { let _ = g.send(d.resync_want()); }
            Ok(Event::Say(t)) => d.write_(&t),
            Ok(Event::ResyncNote(t)) => d.resync_note(&t),
            Ok(Event::Resynced(f, g)) => { let _ = g.send(d.adopt(*f)); }
            Ok(Event::RefusePeer(p, why)) => d.refuse_peer(&p, &why),
            Ok(Event::SyncFloor(p)) => { if d.peers.lock().unwrap().contains(&p) { d.sync_floor.insert(p, Instant::now()); } }
            Ok(Event::FinalClaim { peer, id, claim }) => {
                if d.peers.lock().unwrap().contains(&peer) { if let Some(l) = d.final_claims.seen(&d.z, &peer, id.as_deref(), claim, local_time()) { d.write_(&format!("PEER WARNING: {}", l)); } }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
        if let Some(m) = d.store.as_ref().and_then(|s| s.warning()) { d.write_(&m); }
        finality_height.store(d.z.finalized_height, Ordering::Relaxed);
        tip_height.store(d.height(), Ordering::Relaxed);
        if last_bind.elapsed() > Duration::from_secs(5) { last_bind = Instant::now(); d.reward_bind(); d.check_peer_warnings(); let l = d.peers.lock().unwrap().clone(); d.final_claims.keep(&l); d.sync_floor.retain(|p, t| l.contains(p) && t.elapsed() < Duration::from_secs(600)); d.warn_start(); }
        if last_cleanup.elapsed() > cleanup_interval { last_cleanup = Instant::now(); d.clean_files(); d.check_site_stake(); }
        if last_mail.elapsed() > Duration::from_secs(3600) {           // mail older than a month is dropped
            last_mail = Instant::now();
            let t = local_time();
            d.mails.retain(|_, l| { l.retain(|x| t.saturating_sub(x.time_) < MONTH); !l.is_empty() });
            d.mail_bytes = d.mails.values().flat_map(|l| l.iter()).map(|x| x.envelope["icerik"].as_str().map(|s| s.len()).unwrap_or(0)).sum();
        }
        // a node whose clock has not been measured against peers does not timestamp blocks: a future-stamped block from a skewed node disturbs the difficulty (waits at most 10 s)
        // a clock beyond the correction cap (ClockGuard) stops block production until it is fixed
        if !d.mining || miners::waiting() { candidate = None; continue; }
        if d.halted.is_some() || !d.clock.may_produce() || d.z.awaits_pin() || last_tick.elapsed() < Duration::from_millis(50) || (!clock_ok && startup.elapsed() < Duration::from_secs(10)) { continue; }
        // mining: in small slices; the candidate is renewed when the tip or the pending txs change
        let passed = last_tick.elapsed().as_millis() as u64;
        last_tick = Instant::now();
        if d.z.rx_on(d.height() + 1) { candidate = None; continue; }          // at RandomX height the main loop does not mine: built-in miner threads and external miners do
        let now_ = d.now_();
        let queued = (d.z.queue_mark(), d.z.pending_votes.len() + d.z.pending_evidence.len());       // a new vote renews the candidate too
        if candidate.as_ref().map(|(_, _, tip, queue, _)| *tip != d.z.tip || *queue != queued).unwrap_or(true) {
            let (b, work) = d.z.candidate(&d.reward, 200, now_);
            candidate = Some((b, work, d.z.tip.clone(), queued, random.next_() % 1_000_000_000));
        }
        let (b, work, _, _, nonce) = candidate.as_mut().unwrap();
        if work.is_some() { b["zaman"] = d.z.next_time(&d.z.tip, now_).into(); }        // the block carries the time it was found
        let probe = (rate * passed / 1000).clamp(1, rate);
        let was_found = find_work(b, *work, d.difficulty, *nonce, probe);
        *nonce += probe;
        if was_found.is_some() {
            let b = candidate.take().unwrap().0;
            match d.block_arrived(&b, None, true) {
                None => { d.mined += 1; d.write_(&format!("mined block {} {}", b["yukseklik"], &b["hash"].as_str().unwrap_or("")[..10])); }
                Some(n) => d.write_(&format!("MINED BLOCK REJECTED: {} height {}", n, b["yukseklik"])),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::{self, Padding};
    /// The missing files of a site are fetched from the node that sent it, so its address has to be one; a name with anything else in it is not looked up
    #[test]
    fn files_are_fetched_from_the_address_of_a_node_only() {
        let ask = |from: Value| {
            let (main_, events) = mpsc::channel();
            std::thread::spawn(move || for e in events { if let Event::Request { response, .. } = e { let _ = response.send(Answer::Now(j(599, json!({ "eksik": [{ "ozet": "00", "boy": 1 }], "kimden": from.clone() })))); } });
            String::from_utf8(make_request(&main_, "POST", "/site", Vec::new()).unwrap().body).unwrap()
        };
        for from in [json!("http://127.0.0.1:1/x"), json!("http://a.example"), json!("a.example:1"), json!("http://a.example:1/file"), json!(7), Value::Null] { assert!(ask(from.clone()).contains("broken"), "{from}"); }
        assert!(ask(json!("http://127.0.0.1:1")).contains("missing-file"));
        // the operator writes his own peers as he likes
        let own = "http://a_node.localhost:1";
        assert!(ask(json!(own)).contains("broken"));
        trusted_peers().lock().unwrap().push(own.into());
        assert!(ask(json!(own)).contains("missing-file"));
        assert!(ask(json!(format!("{own}/x"))).contains("broken"));
        trusted_peers().lock().unwrap().retain(|e| e != own);
    }
    /// Padded envelopes (format 1) keep the four canonical fields, so the canonical-form check takes them unchanged; the
    /// default node limits take the largest padded mail and message the wallet writes by default.
    #[test]
    fn padded_envelopes_pass_the_canonical_check_and_fit_the_limits() {
        let (_, mailbox) = wallet::derive_mailbox(&[7u8; 64], 0);
        for (padding, limit) in [(Padding::mail(), &MAIL_ENVELOPE_CHARS), (Padding::message(), &MESSAGE_ENVELOPE_CHARS)] {
            for n in [0usize, 250, 251, 1018, 4090, 9_000, 9_994, 60_000, 199_994] {
                if n + 6 > padding.max { continue; }
                let z = wallet::seal_envelope_with(&"x".repeat(n), &mailbox, &padding).unwrap();
                assert!(envelope_canonical(&z), "padded envelope of {n} bytes fails the canonical check");
                let chars = z["icerik"].as_str().unwrap().len();
                assert_eq!(chars, 2 * padding.padded_size(n));
                assert!(chars <= limit.load(Ordering::Relaxed), "padded envelope of {n} bytes ({chars} chars) is over the node limit");
            }
        }
    }

    // ---- a node without a data directory, peers or a run loop: requests are handed to it directly
    pub(super) fn test_node(main_: mpsc::Sender<Event>) -> Node {
        let rules = json!({});
        Node { z: Chain::new_(Config::from_rules(&rules, 1)), name: "t".into(), self_addr: "http://127.0.0.1:1".into(), port: 1, peers: Default::default(), candidates: Default::default(), rules, difficulty: 1, data: None,
            peer_set: Arc::new(Mutex::new(PeerSet::new(PeerSettings::default(), Default::default()))), tip_seen: (String::new(), Instant::now()), stall_warn_ms: 600_000, peer_warnings: Vec::new(), rule_notes: Default::default(), final_claims: crate::final_claims::Claims::new(120_000), ignored_notes: VecDeque::new(), start_warned: None, stored_halt: None, verified: None, resync_last: None, rules_on_disk: false, sync_floor: HashMap::new(),
            finality_on: true, finality_min: 3, identity: Identity::new_(), reward: "0".repeat(88), faucet: false, sigs: HashMap::new(), early: Default::default(), member_sets: HashMap::new(), sig_order: VecDeque::new(), signed_by_me: HashMap::new(), clock: ClockGuard::new(0), clock_offset: 0, mined: 0,
            envelopes: HashMap::new(), envelope_seen: HashSet::new(), mailboxes: BTreeMap::new(), mails: HashMap::new(), mail_seen: HashSet::new(), mail_bytes: 0, offers: Default::default(), takes: Default::default(), orphans: Default::default(),
            sites: BTreeMap::new(), memory_files: HashMap::new(), pending_files: HashMap::new(), site_request: 0, request_plain: false, file_hold: 900_000, binds: BTreeMap::new(), bridge_on: false, bind_tombs: BTreeMap::new(), bind_signed_tombs: BTreeMap::new(), bind_pending_tombs: BTreeMap::new(), bind_fail_limit: 6, bind_max_age: 0,
            gateway_requests: Vec::new(), gateway_key: "k".into(), gateway_wait: 120_000, mining_jobs: HashMap::new(), mining_last: HashMap::new(), mining_counter: 0, main_, busy: Default::default(), busy_public: Default::default(), rx_window: (Instant::now(), 0), request_from: None, rx_penalty: HashMap::new(), rx_good: HashSet::new(),
            vote_log: VoteLog::open(None, "", "0", false).0, file_high: 0, sync_gate: SyncGate::default(), catching_up: false, stopping: false, withheld_logged: None, halted: None, seen_votes: VoteMemory::default(), known_voters: (String::new(), HashSet::new()), warned_no_finality: false, left_branch: None, test_network: false, mining: false, peer_heights: Default::default(), appends: Default::default(), unsaved: Default::default(), store: None, totals: Default::default(), loaded_votes: Default::default() }
    }
    const SEC: fn(u64) -> Duration = Duration::from_secs;
    fn list_of(l: &str) -> Vec<String> { l.split(' ').map(String::from).collect() }
    /// who is asked in the next round, in order of the names
    fn round(t: &mut Turns, l: &[String], r: &mut Rng, now: Instant) -> String {
        t.round.clear();
        let mut x = Vec::new();
        while x.is_empty() || !t.round.is_empty() { x.push(t.next_(l, r, now).unwrap()); }
        x.sort();
        x.join(" ")
    }
    /// One network sends more announcements than are taken; another one is heard all the same
    #[test]
    fn an_announcement_counts_for_the_network_it_came_from() {
        let mut d = test_node(mpsc::channel().0);
        for i in 0..80 { d.request_from = Some([8, 8, i, 1].into()); d.add_candidate(&format!("http://h{i}.example:1")); }
        d.request_from = Some([9, 9, 9, 9].into());
        d.add_candidate("http://honest.example:1");
        let l = d.candidates.lock().unwrap();
        assert_eq!((l.len(), l.last().map(|a| (a.url.as_str(), a.by.as_str()))), (crate::peers::ANNOUNCED, Some(("http://honest.example:1", "v4:9.9"))));
    }
    #[test]
    fn the_own_address_in_other_letters_is_no_candidate() {
        let mut d = test_node(mpsc::channel().0);
        d.self_addr = "http://own.example:1".into();
        for u in ["http://OWN.example:1", "http://own.example:01", "http://other.example:1"] { d.add_candidate(u); }
        assert_eq!(d.candidates.lock().unwrap().iter().map(|a| a.url.as_str()).collect::<Vec<_>>(), ["http://other.example:1"]);
    }
    #[test]
    fn every_peer_is_asked_once_before_any_is_asked_again() {
        let (mut t, mut r, now) = (Turns::new(600_000), Rng(7), Instant::now());
        assert_eq!(t.next_(&[], &mut r, now), None);
        let l = list_of("a b c");
        let mut firsts = HashSet::new();
        for i in 0..200 {
            if i == 100 { for _ in 0..3 { t.asked("a", "h", None, now); } }       // a pause is for blocks: the tip is asked for all the same
            let round: Vec<String> = (0..3).map(|_| t.next_(&l, &mut r, now).unwrap()).collect();
            assert_eq!(round.iter().collect::<HashSet<_>>().len(), 3, "{:?}", round);
            firsts.insert(round[0].clone());
        }
        assert_eq!(firsts.len(), 3, "the order is made by chance");
        // a peer that left is not asked; a new one comes with the next round
        t.next_(&l, &mut r, now);
        assert!((0..20).all(|_| t.next_(&l[..1], &mut r, now).as_deref() == Some("a")));
        let two = list_of("a d");
        assert!((0..2).map(|_| t.next_(&two, &mut r, now).unwrap()).collect::<Vec<_>>().contains(&two[1]));
        assert!(t.about.contains_key("a"));
        t.next_(&two[1..], &mut r, now);
        assert!(!t.about.contains_key("a"), "a peer that left the list is forgotten");
    }
    #[test]
    fn a_peer_that_does_not_serve_its_tip_is_left_out_for_a_while() {
        let now = Instant::now();
        let at = |s: u64| now + SEC(s);
        let l = list_of("x good");
        for (drop_after, pauses) in [(600, [0, 60, 120, 120, 120]), (4, [0, 1, 1, 1, 1]), (400, [0, 60, 100, 100, 100])] {
            let mut t = Turns::new(drop_after * 1000);
            let mut s = 0;
            for pause in pauses {
                t.served("good", at(s));
                assert!(t.may_fetch(&l, "x", at(s)));
                t.asked("x", "h", None, at(s));
                t.spoke("x");       // naming a tip ends no pause
                assert!(t.may_fetch(&l, "good", at(s)) && (pause == 0 || !t.may_fetch(&l, "x", at(s + pause) - Duration::from_millis(1))), "{drop_after} {pause}");
                s += pause;
                assert!(t.may_fetch(&l, "x", at(s)), "{drop_after} {pause}");
            }
            // a long time without a miss, and the next one is a first one again
            t.asked("x", "h", None, at(s + 1000));
            assert!(t.may_fetch(&l, "x", at(s + 1000)));
        }
    }
    #[test]
    fn what_comes_of_asking_for_a_block() {
        let (now, l) = (Instant::now(), list_of("x good"));
        // after one miss: is x in a pause after this?
        let paused = |came: Option<Option<&str>>| { let mut t = Turns::new(600_000); t.served("good", now); t.asked("x", "h", None, now); t.asked("x", "h", came, now); (!t.may_fetch(&l, "x", now), t.about["x"].missed) };
        assert_eq!(paused(None), (true, 2), "it did not come");
        for why in ["hash", "bad-pow", "settled", "time-far-ahead"] { assert_eq!(paused(Some(Some(why))), (true, 2), "refused: {why}"); }
        assert_eq!(paused(Some(None)), (false, 0), "a good one starts anew");
        for why in ["time-ahead", "closed", "exists", "unknown-parent"] { assert_eq!(paused(Some(Some(why))), (false, 1), "{why} says nothing about the peer"); }
        // the chain below it is fetched: its block is remembered, and when it is here, the peer has served it
        let mut t = Turns::new(600_000);
        t.asked("x", "h", None, now);
        t.asked("x", "tip", Some(Some("unknown-parent")), now);
        assert_eq!((t.awaited("x").as_deref(), t.awaited("good")), (Some("tip"), None));
        t.served("x", now);
        assert_eq!((t.awaited("x"), t.about["x"].missed), (None, 0));
    }
    /// Slow is not mute: the only peer that gives good blocks is asked in every round, and a quick one that lies does not lose its pause for it
    #[test]
    fn a_slow_peer_of_use_beside_a_quick_liar() {
        let (l, now) = (list_of("liar slow"), Instant::now());
        let (mut t, mut r) = (Turns::new(600_000), Rng(7));
        t.served("slow", now);
        for i in 0..5 {
            t.spoke("liar");
            t.asked("liar", "h", None, now + SEC(i));
            t.slow("slow", now + SEC(i));
            assert_eq!(round(&mut t, &l, &mut r, now + SEC(i)), "liar slow");
        }
        assert!(!t.may_fetch(&l, "liar", now + SEC(5)));
        // it gave nothing good for three minutes: now it is left alone
        t.slow("slow", now + SEC(180));
        assert_eq!(round(&mut t, &l, &mut r, now + SEC(181)), "liar");
        // another one of use, which is asked as well: the slow one can wait
        for (quick, all) in [(true, "liar"), (false, "liar slow")] {
            let mut t = Turns::new(600_000);
            t.spoke("liar");
            for p in ["liar", "slow"] { t.served(p, now); }
            if !quick { for _ in 0..2 { t.silent("liar", now); } }
            for _ in 0..2 { t.slow("slow", now); }
            if !quick { t.spoke("liar"); }
            assert_eq!(round(&mut t, &l, &mut r, now), all);
        }
        // one tip that does not come after slow ones is still one, two are not
        let mut t = Turns::new(600_000);
        t.served("slow", now);
        for _ in 0..2 { t.slow("slow", now); }
        for all in ["liar slow", "liar"] {
            t.spoke("liar");
            t.silent("slow", now);
            assert_eq!(round(&mut t, &l, &mut r, now), all);
        }
        // the block comes after the tip, in the same turn. Beside another one of use it changes nothing
        for (other, all) in [(false, "liar slow"), (true, "liar")] {
            let mut t = Turns::new(600_000);
            t.spoke("liar");
            if other { t.served("liar", now); }
            for _ in 0..2 { t.slow("slow", now); }
            assert_eq!(round(&mut t, &l, &mut r, now), "liar");
            t.asked("slow", "h", Some(None), now);
            assert_eq!(round(&mut t, &l, &mut r, now), all);
        }
        // the other one gave a good block once, and is in its own pause for blocks since then
        let mut t = Turns::new(600_000);
        for p in ["liar", "slow"] { t.served(p, now); }
        for _ in 0..2 { t.asked("liar", "h", None, now); }
        for _ in 0..2 { t.slow("slow", now); }
        assert_eq!(round(&mut t, &l, &mut r, now), "liar slow");
        // nobody is of use, as in a node that gets its blocks unasked: the slow one is left alone; also if it is mute in between
        for mute in [false, true] {
            let mut t = Turns::new(600_000);
            t.spoke("liar");
            t.slow("slow", now);
            assert_eq!(round(&mut t, &l, &mut r, now), "liar slow");
            if mute { t.silent("slow", now); } else { t.slow("slow", now); }
            assert_eq!(round(&mut t, &l, &mut r, now), "liar");
        }
        // all are slow or mute: all are asked, and with more time, until one is quick again
        let mut t = Turns::new(600_000);
        for _ in 0..3 { t.slow("slow", now); t.silent("liar", now); }
        assert!(round(&mut t, &l, &mut r, now) == "liar slow" && t.all_mute);
        t.slow("slow", now);
        assert!(round(&mut t, &l, &mut r, now) == "liar slow" && t.all_mute);
        t.spoke("slow");
        assert!(!t.all_mute && t.about["liar"].ask_from.is_none());
    }
    #[test]
    fn a_paused_peer_is_asked_when_no_other_is_of_use() {
        let (mut t, now, l) = (Turns::new(600_000), Instant::now(), list_of("paused other"));
        for _ in 0..2 { t.asked("paused", "h", None, now); }
        assert!(t.may_fetch(&l, "paused", now), "of the other one nothing is known");
        t.spoke("other");
        assert!(t.may_fetch(&l, "paused", now), "it names a tip");
        for why in ["unknown-parent", "time-ahead", "exists"] { t.asked("other", "h", Some(Some(why)), now); }
        assert!(t.may_fetch(&l, "paused", now), "it names new blocks that nobody can take");
        t.served("other", now);
        assert!(!t.may_fetch(&l, "paused", now), "it gave a good one");
        t.silent("other", now);
        assert!(!t.may_fetch(&l, "paused", now), "one lost answer changes nothing");
        t.silent("other", now);
        assert!(t.may_fetch(&l, "paused", now), "it does not answer");
        t.spoke("other");
        assert!(!t.may_fetch(&l, "paused", now));
        // it was of use, but not lately. The pause of the other one is a new one
        t.asked("paused", "h", None, now + SEC(170));
        assert!(!t.may_fetch(&l, "paused", now + SEC(179)) && t.may_fetch(&l, "paused", now + SEC(180)));
        // both were of use and are in a pause: the one whose pause ends first
        let (mut t, l) = (Turns::new(600_000), list_of("a b"));
        for (p, s) in [("a", 0), ("b", 1)] { t.served(p, now); for _ in 0..2 { t.asked(p, "h", None, now + SEC(s)); } }
        assert!(t.may_fetch(&l, "a", now + SEC(1)) && !t.may_fetch(&l, "b", now + SEC(1)));
        t.asked("a", "h", None, now + SEC(2));
        assert!(!t.may_fetch(&l, "a", now + SEC(2)) && t.may_fetch(&l, "b", now + SEC(2)));
    }
    #[test]
    fn a_block_from_far_ahead_is_told_from_a_clock_that_is_behind() {
        let mut d = test_node(mpsc::channel().0);
        d.z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1 }), 1));
        let limit = d.z.ahead_limit(1);
        let mut says = |ahead: i64, fetched: bool| {
            let (mut b, work) = d.z.candidate(&"a".repeat(88), 200, local_time() + ahead);
            find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
            d.block_arrived_inner(&b, None, false, false, fetched)
        };
        assert_eq!(says(limit + limit / 2, true).as_deref(), Some("time-ahead"));
        assert_eq!(says(limit * 3, true).as_deref(), Some("time-far-ahead"));
        assert_eq!(says(limit * 3, false).as_deref(), Some("time-ahead"), "whoever pushes a block is told the rule");
    }
    #[test]
    fn only_an_ipv6_address_stands_in_brackets() {
        // the last identity of an address is the one that is pinned, and a word without one takes none away
        let id = |p: &str| super::peer_entries(p).0.into_iter().map(|(i, u)| (i.unwrap_or_default(), u)).collect::<Vec<_>>();
        assert_eq!(id("http://a:1,A@http://a:1,B@http://a:1/,http://a:1,C@http://b:1"), [("B".to_string(), "http://a:1".to_string()), ("C".into(), "http://b:1".into())]);
        for u in ["http://1.2.3.4:80", "http://node.example:80", "http://[2001:db8::1]:80"] { assert!(is_peer_address(u), "{u}"); }
        for u in ["http://[1.2.3.4]:80", "http://[node.example]:80", "http://[2001:db8::1:80", "http://a]b:80", "http://[[2001:db8::1]]:80"] { assert!(!is_peer_address(u), "{u}"); }
    }
    #[test]
    fn a_list_of_votes_is_read_without_waiting_and_not_further_than_needed() {
        let hash = |n: usize| format!("{n:064x}");
        let who: Vec<Identity> = (0..3).map(|_| Identity::new_()).collect();
        let sig = |i: usize, n: usize| json!({ "adres": who[i].address, "imza": who[i].sign_(format!("kilit|{}", hash(n)).as_bytes()) });
        let entry = |n: usize, sigs: Vec<Value>| json!({ "ozet": hash(n), "yukseklik": n, "imzalar": sigs });
        // which blocks were asked for, and whose signatures for which block went on. `have`: is here; `gives`: the peer gives it, and it goes into the chain
        let read = |list: &[Value], have: &[usize], gives: &[usize], not_now: &[usize]| {
            let (mut asked, mut passed) = (Vec::new(), Vec::new());
            read_votes(list, 2, |h| have.iter().any(|n| hash(*n) == h), |h, n| { let n = n as usize; assert_eq!(h, hash(n)); if not_now.contains(&n) { return None; } asked.push(n); Some(gives.contains(&n)) },
                |h, a, _| passed.push((usize::from_str_radix(h, 16).unwrap(), who.iter().position(|w| w.address == a).unwrap())));
            (asked, passed)
        };
        // the lowest block first. It does not come: no other one is asked for. All signatures go on, also those of the missing blocks
        let list = [entry(9, vec![sig(0, 9)]), entry(8, vec![sig(1, 8)]), entry(7, vec![sig(2, 7)])];
        assert_eq!(read(&list, &[8], &[], &[]), (vec![7], vec![(9, 0), (8, 1), (7, 2)]));
        assert_eq!(read(&list, &[8], &[9, 7], &[]).0, [7, 9]);
        // not now is no answer of the peer: the others are still asked for
        assert_eq!(read(&list, &[], &[7], &[9, 8]).0, [7]);
        assert_eq!(read(&list, &[], &[9], &[7, 8]).0, [9]);
        // four entries of a list, also when some of them say nothing
        let long: Vec<Value> = (0..3).map(|_| json!({ "ozet": "x" })).chain([entry(5, vec![]), entry(4, vec![sig(0, 4)])]).collect();
        assert_eq!(read(&long, &[], &[5, 4], &[]), (vec![5], vec![]));
        // one signature of each signer, and only so many signers; after a false one, or something that is none, nothing more is read or asked for
        assert_eq!(read(&[entry(3, vec![sig(0, 3), sig(0, 3), sig(0, 3), sig(1, 3), sig(2, 3)])], &[3], &[], &[]).1, [(3, 0), (3, 1)]);
        for bad in [json!({ "adres": who[1].address, "imza": "0".repeat(128) }), sig(1, 2), json!(0)] {
            assert_eq!(read(&[entry(3, vec![sig(0, 3), bad, sig(2, 3)]), entry(2, vec![sig(0, 2)])], &[], &[], &[]), (vec![], vec![(3, 0)]));
        }
    }
    #[test]
    fn a_mute_peer_is_left_out_unless_all_are_mute() {
        let (mut t, mut r, now, l) = (Turns::new(600_000), Rng(7), Instant::now(), list_of("a b c"));
        t.silent("a", now);
        assert_eq!(round(&mut t, &l, &mut r, now), "a b c", "one lost answer is forgiven");
        t.spoke("a");
        t.silent("a", now);
        assert_eq!(round(&mut t, &l, &mut r, now), "a b c", "with an answer between them they are not two in a row");
        for _ in 0..5 { t.silent("a", now); }
        assert_eq!((round(&mut t, &l, &mut r, now + SEC(59)), round(&mut t, &l, &mut r, now + SEC(60))), ("b c".into(), "a b c".into()), "a minute, however often");
        // naming no tip is no block that was not given, and the other way round
        t.asked("b", "h", None, now);
        assert_eq!((t.about["a"].missed, t.about["b"].mute), (0, 0));
        // one that speaks ends no pause of another
        t.spoke("b");
        assert_eq!(round(&mut t, &l, &mut r, now), "b c");
        // our own line is gone, and comes back: nobody keeps a pause, the first one that speaks neither
        for p in ["a", "b", "c"] { for _ in 0..3 { t.silent(p, now); } }
        assert_eq!(round(&mut t, &l, &mut r, now), "a b c", "all are mute");
        t.spoke("b");
        assert_eq!(round(&mut t, &l, &mut r, now), "a b c");
        assert!(t.about.values().all(|a| a.mute == 0));
    }
    #[test]
    fn the_limit_for_pushed_blocks_follows_the_rules() {
        let of = |k: Value| push_limit(&Config::from_rules(&k, 1));
        let params = |l: &[(i64, i64)]| json!(l.iter().map(|(h, v)| json!({ "height": h, "values": { "blockMaxBytes": v } })).collect::<Vec<_>>());
        assert_eq!(of(json!({})), BODY, "no largest block in the rules");
        assert_eq!(of(json!({ "params": params(&[(0, 5_000_000)]) })), BODY, "a value without blockLimitHeight is not in force");
        assert_eq!(of(json!({ "blockLimitHeight": 5 })), 1_004_096, "the default");
        assert_eq!(of(json!({ "blockLimitHeight": 5, "params": params(&[(0, 10_000)]) })), BODY, "never below 256 KB");
        assert_eq!(of(json!({ "blockLimitHeight": 50, "params": params(&[(0, 3_000_000), (40, 2_000_000), (60, 2_500_000)]) })), 2_504_096, "what was before blockLimitHeight does not count, what comes later does");
        assert_eq!(of(json!({ "blockLimitHeight": 1, "params": params(&[(9, 100_000_000)]) })), 9 * 1024 * 1024);
        // the largest block of the rules fits into the request that carries it
        let text = json!({ "blok": "b".repeat(1_000_000), "kimden": format!("http://{}:65535", "n".repeat(253)) }).to_string();
        BLOCK_BODY.store(of(json!({ "blockLimitHeight": 1 })), Ordering::Relaxed);
        for port in ["main", "public"] {
            assert_eq!(http(port, "POST", "/block", &[("Host", "127.0.0.1:7801")], &text).2, 1, "{port}: reaches the node");
            assert_eq!(http(port, "POST", "/block", &[("Host", "127.0.0.1:7801")], &" ".repeat(1_004_097)).2, 0, "{port}: one byte too many");
        }
        BLOCK_BODY.store(BODY, Ordering::Relaxed);
    }
    #[test]
    fn a_port_that_cannot_be_opened_is_explained() {
        let held = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let used = port_trouble(port, &TcpListener::bind(("127.0.0.1", port)).unwrap_err());
        assert!(used.starts_with(&format!("cannot open port {}: another program", port)), "{used}");
        let denied = port_trouble(7801, &std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert!(denied.starts_with("cannot open port 7801: ") && !denied.contains("another program") && denied.contains("excludedportrange") == cfg!(windows), "{denied}");
    }
    #[test]
    fn a_pushed_block_over_the_limit_is_named_in_the_log_once_in_ten_minutes() {
        let (mut b, t) = (BigBlocks::default(), Instant::now());
        let first = b.note(300_000, BODY, t).unwrap();
        assert!(first.contains("300000 bytes") && first.contains("the limit is 262144") && !first.contains("more since"), "{first}");
        for s in 1..600 { assert_eq!(b.note(300_000, BODY, t + Duration::from_secs(s)), None); }
        assert!(b.note(400_000, BODY, t + Duration::from_secs(600)).unwrap().contains("(599 more since the last line)"));
    }
    /// The height and the work of a block are read as validation reads them, also in another spelling (valid below strictBlockHeight)
    #[test]
    fn a_height_in_another_spelling_meets_the_same_limits() {
        let mut d = test_node(mpsc::channel().0);
        let rules = json!({ "timedHeight": 1, "initialWork": 1, "randomxHeight": 1, "randomxInitialWork": 1 });
        d.z = Chain::new_(Config::from_rules(&rules, 1));
        let (b, _) = d.z.candidate(&d.reward, 10, local_time());
        let with = |h: Value, i: Value| { let mut b = b.clone(); b["yukseklik"] = h; b["is"] = i; b["hash"] = json!("a".repeat(64)); b };
        for b in [with(json!(1), json!(1)), with(json!(1.0), json!(1)), with(json!(1), json!(1.0))] { assert!(d.rx_needed(&b), "{b}: its proof of work costs a RandomX computation"); }
        for h in [json!(9_000_000), json!(9_000_000.0)] { assert_eq!(d.block_arrived_inner(&with(h, json!(1)), None, false, false, false).as_deref(), Some("height"), "above any plausible height"); }
        // the same as without the limit only for a block that the chain looks at
        assert_ne!(d.block_arrived_inner(&with(json!(1.0), json!(1)), None, false, false, false).as_deref(), Some("height"));
    }
    pub(super) fn post(d: &mut Node, path_: &str, body: Value) -> Value { serde_json::from_slice(&d.request("POST", path_, body.to_string().as_bytes()).body).unwrap() }

    // ---- finality signatures (POST /finality and peers' /finality-votes both end in add_sig)
    /// a node whose chain starts with these members (message score 1), and the first block, not added yet
    fn node_with_members(n: usize) -> (Node, Vec<Identity>, Value) {
        let mut d = test_node(mpsc::channel().0);
        let members: Vec<Identity> = (0..n).map(|_| Identity::new_()).collect();
        let root = d.z.root.clone();
        let mut state = (*d.z.states[&root]).clone();
        for m in &members { state.score.entry("mesaj").or_default().insert(m.address.clone(), 1.0); }
        d.z.states.insert(root, Arc::new(state));
        let (mut b, work) = d.z.candidate(&d.reward, 200, local_time());
        find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
        (d, members, b)
    }
    fn sig_body(who: &Identity, h: &str) -> Value { json!({ "ozet": h, "adres": who.address, "imza": who.sign_(format!("kilit|{}", h).as_bytes()) }) }
    fn false_sig(who: &Identity, h: &str) -> Value { json!({ "ozet": h, "adres": who.address, "imza": who.sign_(b"another text") }) }
    fn signers(d: &Node, h: &str) -> Vec<String> { d.sigs.get(h).map(|l| l.iter().map(|x| x.0.clone()).collect()).unwrap_or_default() }

    #[test]
    fn a_prober_reads_its_list_and_hands_in_a_record_over_http() {
        use crate::probes::{self, Outcome, View};
        let mut d = test_node(mpsc::channel().0);
        let p = crate::wallet::account_from_seed([7; 32]);
        let rules = json!({ "feeHeight": 1, "scoreHeight": 1, "proberSetHeight": 1, "proberRecordHeight": 2, "probers": [p.address] });
        d.z = Chain::new_(Config::from_rules(&rules, 1));
        d.rules = rules;
        let path_ = format!("/probe-list/{}", p.address);
        assert!(public_allowed("GET", &path_) && !public_allowed("GET", "/live") && !public_allowed("POST", "/mine") && !public_allowed("POST", "/miner") && !public_allowed("POST", "/stop"), "the live page's data stays on this computer");
        let view = |d: &mut Node| View::from_json(&serde_json::from_slice(&d.request("GET", &path_, b"").body).unwrap()).unwrap();
        let mine = |d: &mut Node| { let (mut b, work) = d.z.candidate(&d.reward, 200, local_time()); find_work(&mut b, work, 1, 0, u64::MAX).unwrap(); d.z.add_block(&b, i64::MAX).unwrap(); };
        assert_eq!(view(&mut d), View { height: 1, compact: false, mined: 0, waiting: 0, nodes_max: 5000, nodes: vec![] });
        mine(&mut d);
        let round = [Outcome { address: d.identity.address.clone(), work: "mesaj", success: true }];
        let v = view(&mut d);
        assert!(v.compact);
        let tx = probes::write(&p, &v, &round, v.mined, None).0.unwrap();
        assert_eq!(post(&mut d, "/tx", json!({ "tx": tx })), json!({ "sonuc": null }));
        assert_eq!((view(&mut d).mined, view(&mut d).waiting), (0, 1));
        mine(&mut d);
        assert_eq!(view(&mut d), View { height: 3, compact: true, mined: 1, waiting: 0, nodes_max: 5000, nodes: vec![d.identity.address.clone()] });
        assert_eq!(d.metrics()["denemeIslemi"], 1);
        // the live page: the blocks this node found, and what a peer says about its height
        let own = |d: &Node| (d.live()["mined"].clone(), d.live()["best"].clone(), d.live()["answering"].clone());
        assert_eq!(own(&d), (json!(d.height()), Value::Null, json!(0)));
        assert!(d.live()["earned"].as_i64().unwrap() > 0 && d.live()["blocks"][0]["paid"].as_i64().unwrap() > 0);
        d.peers.lock().unwrap().push("http://192.0.2.1:7801".into());
        for p in ["http://192.0.2.1:7801", "http://192.0.2.2:7801"] { d.peer_heights.lock().unwrap().insert(p.into(), (900, Instant::now())); }
        assert_eq!((own(&d).1, own(&d).2), (json!(900), json!(1)), "only what a peer of ours says counts");
        assert_eq!(d.request("GET", "/probe-list/x", b"").code_, 404);
    }
    #[test]
    fn a_false_finality_signature_does_not_keep_the_real_one_out() {
        let (mut d, m, b) = node_with_members(4);
        let h = b["hash"].as_str().unwrap().to_string();
        assert_eq!(d.block_arrived(&b, None, false), None);
        for x in &m { post(&mut d, "/finality", false_sig(x, &h)); }
        for x in &m[..3] { post(&mut d, "/finality", sig_body(x, &h)); }
        assert_eq!(d.z.finalized_height, 1, "three of four members signed");
        assert_eq!(signers(&d, &h).len(), 3);
    }
    #[test]
    fn only_members_signatures_are_kept_for_a_known_block() {
        let (mut d, m, b) = node_with_members(4);
        let h = b["hash"].as_str().unwrap().to_string();
        assert_eq!(d.block_arrived(&b, None, false), None);
        for _ in 0..50 { post(&mut d, "/finality", sig_body(&Identity::new_(), &h)); }
        post(&mut d, "/finality", sig_body(&m[0], &h));
        post(&mut d, "/finality", sig_body(&m[0], &h));
        assert_eq!(signers(&d, &h), vec![m[0].address.clone()]);
        assert_eq!(d.z.finalized_height, 0);
        // a member's signature that comes after the block is final is still kept (peers are served all of them)
        for x in &m[1..] { post(&mut d, "/finality", sig_body(x, &h)); }
        assert_eq!((d.z.finalized_height, signers(&d, &h).len()), (1, 4));
    }
    #[test]
    fn signatures_that_arrive_before_their_block_count_once_it_arrives() {
        let (mut d, m, b) = node_with_members(4);
        let h = b["hash"].as_str().unwrap().to_string();
        for x in &m { post(&mut d, "/finality", false_sig(x, &h)); }
        for _ in 0..300 { post(&mut d, "/finality", sig_body(&Identity::new_(), &h)); }
        for x in &m[..3] { post(&mut d, "/finality", sig_body(x, &h)); }
        assert_eq!(d.z.finalized_height, 0);
        assert_eq!(d.block_arrived(&b, None, false), None);
        assert_eq!(d.z.finalized_height, 1, "three of four members signed before the block came");
        assert_eq!(signers(&d, &h).len(), 3, "the others are dropped when the block arrives");
    }
    #[test]
    fn what_a_peer_says_about_votes_reaches_the_node() {
        for syncing in [false, true] {
            let (mut d, m, b) = node_with_members(4);
            let h = b["hash"].as_str().unwrap().to_string();
            let far = "9".repeat(64);
            let sigs: Vec<Value> = m[..3].iter().map(|x| { let s = sig_body(x, &h); json!({ "adres": s["adres"], "imza": s["imza"] }) }).collect();
            // the highest first, as a node sends them; the far one is not given
            let list = [json!({ "ozet": far, "yukseklik": 9, "imzalar": [] }), json!({ "ozet": h, "yukseklik": 1, "imzalar": sigs })];
            let (main_, events) = mpsc::channel();
            let (block, first) = (b.clone(), h.clone());
            let peer = std::thread::spawn(move || {
                let asked = Mutex::new(Vec::new());
                votes_from(&main_, "http://192.0.2.1:7801", &list, &AtomicBool::new(syncing), &AtomicI64::new(0), |x| { asked.lock().unwrap().push(x.to_string()); (x == first).then(|| block.clone()) });
                asked.into_inner().unwrap()
            });
            let mut before = 0;         // signatures that came before the block
            for e in events { match e {
                Event::Sig { hash_, address, sig, sender } => { if d.z.blocks.contains_key(&h) { panic!("the votes stood behind the block"); } before += 1; d.add_sig(&hash_, &address, &sig, sender.as_deref()); }
                Event::Query { what: Query::BlockKnown(x), response } => { let _ = response.send(d.z.blocks.contains_key(&x)); }
                Event::Block { block, response, .. } => { let r = d.block_arrived(&block, None, false); let _ = response.unwrap().send(r); }
                _ => panic!("another event"),
            } }
            let asked = peer.join().unwrap();
            assert_eq!((before, d.z.finalized_height, signers(&d, &h).len()), (3, 1, 3));
            // while blocks are being fetched, the far one is left for later, and the one that attaches is not
            assert_eq!(asked, if syncing { vec![h.clone()] } else { vec![h.clone(), far] });
        }
    }
    #[test]
    fn a_node_sends_no_more_signatures_than_are_read() {
        let (mut d, m, b) = node_with_members(4);
        let h = b["hash"].as_str().unwrap().to_string();
        assert_eq!(d.block_arrived(&b, None, false), None);
        for x in &m { post(&mut d, "/finality", sig_body(x, &h)); }
        assert_eq!(d.z.finalized_height, 1);
        let count = |d: &mut Node| { let l: Value = serde_json::from_slice(&d.request("GET", "/finality-votes", b"").body).unwrap(); l[0]["imzalar"].as_array().unwrap().len() };
        assert_eq!(count(&mut d), 4);
        let one = d.sigs[&h][0].clone();
        d.sigs.insert(h.clone(), vec![one; SIGNATURES_LISTED + 1]);
        assert_eq!(count(&mut d), SIGNATURES_LISTED);
    }
    /// The members of the block are not the members at this node's tip (it is behind): their signatures are kept like anyone's and judged
    /// when the block arrives.
    #[test]
    fn early_signatures_of_members_this_node_does_not_know_yet_count_too() {
        let (mut d, m, b) = node_with_members(4);
        let h = b["hash"].as_str().unwrap().to_string();
        let (root, with_members) = (d.z.root.clone(), d.z.states[&d.z.root].clone());
        d.z.states.insert(root.clone(), Arc::new(State::empty()));
        for x in &m { post(&mut d, "/finality", sig_body(x, &h)); }
        d.z.states.insert(root, with_members);
        d.member_sets.clear();
        assert_eq!(d.block_arrived(&b, None, false), None);
        assert_eq!((d.z.finalized_height, signers(&d, &h).len()), (1, 4));
    }
    #[test]
    fn made_up_block_hashes_do_not_push_out_members_signatures() {
        let (mut d, m, b) = node_with_members(4);
        let h = b["hash"].as_str().unwrap().to_string();
        for x in &m[..3] { post(&mut d, "/finality", sig_body(x, &h)); }
        let stranger = Identity::new_();
        for i in 0..5100 { post(&mut d, "/finality", sig_body(&stranger, &sha(&i.to_string()))); }
        assert_eq!(d.block_arrived(&b, None, false), None);
        assert_eq!(d.z.finalized_height, 1);
    }
    #[test]
    fn only_checked_member_signatures_are_relayed() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = format!("http://{}", listener.local_addr().unwrap());
        crate::p2p::install(crate::p2p::Context { mode: crate::p2p::Mode::Off, local: crate::p2p::Local::new(&Identity::new_(), [7; 32], "r"), pins: Mutex::new(crate::p2p::PinStore::new(None)), names: Default::default(), name: "t".into(), encrypted: AtomicU64::new(0), plain: AtomicU64::new(0), refused: AtomicU64::new(0) });
        let (got, relayed) = mpsc::channel::<String>();
        std::thread::spawn(move || for mut c in listener.incoming().flatten() {
            let _ = c.set_read_timeout(Some(Duration::from_millis(300)));
            let (mut text, mut part) = (Vec::new(), [0u8; 4096]);
            while let Ok(n) = c.read(&mut part) { if n == 0 { break; } text.extend_from_slice(&part[..n]); if text.ends_with(b"}") { break; } }
            let _ = c.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}");
            if got.send(String::from_utf8_lossy(&text).to_string()).is_err() { return; }
        });
        let (mut d, m, b) = node_with_members(4);
        d.peers.lock().unwrap().push(peer);
        let (h, stranger) = (b["hash"].as_str().unwrap().to_string(), Identity::new_());
        // before the block: one member; after it: another one
        for x in [false_sig(&m[1], &h), sig_body(&stranger, &h), sig_body(&m[0], &h)] { post(&mut d, "/finality", x); }
        assert_eq!(d.block_arrived(&b, None, false), None);
        for x in [false_sig(&m[2], &h), sig_body(&Identity::new_(), &h), sig_body(&m[1], &h)] { post(&mut d, "/finality", x); }
        let mut seen = Vec::new();
        while let Ok(t) = relayed.recv_timeout(Duration::from_millis(1500)) { if t.starts_with("POST /finality ") { seen.push(t.split("\r\n\r\n").nth(1).and_then(|x| serde_json::from_str::<Value>(x).ok()).unwrap()); } }
        let mut from: Vec<&str> = seen.iter().map(|x| x["adres"].as_str().unwrap()).collect();
        from.sort();
        let mut want = vec![m[0].address.as_str(), m[1].address.as_str()];
        want.sort();
        assert_eq!(from, want);
        assert!(seen.iter().all(|x| crate::chain::sig_valid(x["adres"].as_str().unwrap(), x["imza"].as_str().unwrap(), format!("kilit|{}", h).as_bytes())));
    }

    // ---- mail time
    const TAG: &str = "0123456789abcdef01234567";
    fn mail(i: u32) -> Value { json!({ "icerik": format!("{:08x}", i) }) }
    fn mail_time(d: &Node) -> i64 { d.mails[TAG][0].time_ }
    #[test]
    fn mail_dated_in_the_future_gets_the_time_it_arrived() {
        for ahead in [5.0 * 60_000.0, 366.0 * 86_400_000.0, 1e300] {
            let (mut d, before) = (test_node(mpsc::channel().0), local_time());
            let body = json!({ "etiket": TAG, "zarf": mail(1), "zaman": before as f64 + ahead, "kimden": "http://127.0.0.1:9" });
            assert_eq!(post(&mut d, "/mail", body)["tamam"], true, "a sender's clock that is ahead does not lose the mail");
            assert!((before..=local_time()).contains(&mail_time(&d)), "{} ms ahead: stored as {}", ahead, mail_time(&d));
        }
    }
    #[test]
    fn one_stamp_is_worth_one_envelope() {
        type Text = fn(&str, &Value) -> String;
        for (path_, old, text, bits) in [("/mail", "mail", mail_stamp_text as Text, MAIL_BITS), ("/envelope", "zarf", message_stamp_text as Text, MESSAGE_BITS)] {
            let mut d = test_node(mpsc::channel().0);
            d.rules = json!({ "feeHeight": 1 });
            assert!(d.strict());
            let z = json!({ "gecici": format!("{}{}", SPKI_X, "ab".repeat(32)), "iv": "01".repeat(12), "etiket": "02".repeat(16), "icerik": "abcd" });
            let mut send = |z: &Value, stamp: u64| post(&mut d, path_, json!({ "etiket": TAG, "zarf": z, "damga": stamp }));
            // the first form, over the content alone, counts for nothing
            let first_form = (0u64..).find(|n| { let ok = |t: String| crate::chain::work_ok(&sha(&format!("{}|{}", t, n)), bits); ok(format!("{}|{}|{}", old, TAG, sha("abcd"))) && !ok(text(TAG, &z)) }).unwrap();
            assert_eq!(send(&z, first_form)["hata"], "stamp", "{}", path_);
            // one stamp and 500 envelopes with the same content: one is stored. (Another envelope can meet the stamp by chance, once in 2^bits)
            let stamp = crate::wallet::prepare_stamp(&text(TAG, &z), bits);
            assert_eq!(send(&z, stamp)["tamam"], true, "{}", path_);
            let by_chance = |z: &Value| crate::services::stamp_ok(&text(TAG, z), Some(&json!(stamp)), bits);
            let mut tried = 0;
            for n in 0..499u32 {
                let mut other = z.clone();
                match n % 3 { 0 => other["iv"] = json!(format!("{:024x}", n)), 1 => other["gecici"] = json!(format!("{}{:064x}", SPKI_X, n)), _ => other["etiket"] = json!(format!("{:032x}", n)) }
                if by_chance(&other) { continue; }
                tried += 1;
                assert_eq!(send(&other, stamp)["hata"], "stamp", "{} {}", path_, n);
            }
            let mut without = z.clone();
            without.as_object_mut().unwrap().remove("iv");
            if !by_chance(&without) { assert_eq!(send(&without, stamp)["hata"], "stamp", "{}", path_); }
            assert!(tried > 480);
            // the order in which the fields arrive does not matter
            assert_eq!(text(TAG, &json!({ "icerik": z["icerik"], "etiket": z["etiket"], "iv": z["iv"], "gecici": z["gecici"] })), text(TAG, &z));
            assert_eq!(d.mail_count() + d.envelope_count(), 1, "{}", path_);
        }
    }
    /// What a node stored before, with a stamp of the first form, is still there after a start and is given out
    #[test]
    fn stored_mail_with_the_first_stamp_stays_readable() {
        let mut d = test_node(mpsc::channel().0);
        d.rules = json!({ "feeHeight": 1 });
        let z = json!({ "gecici": format!("{}{}", SPKI_X, "ab".repeat(32)), "iv": "01".repeat(12), "etiket": "02".repeat(16), "icerik": "abcd" });
        let stamp = crate::wallet::prepare_stamp(&format!("mail|{}|{}", TAG, sha("abcd")), MAIL_BITS);
        d.load_services(&format!("{}\n", json!({ "t": "mail", "e": TAG, "zarf": z, "zaman": local_time() - 1000, "d": stamp })));
        assert_eq!(d.mail_count(), 1);
        let l: Value = serde_json::from_slice(&d.request("GET", &format!("/mail/{}", TAG), b"").body).unwrap();
        assert_eq!(l[0]["zarf"], z);
    }
    #[test]
    fn mail_and_messages_dated_before_all_time_are_expired() {
        for path_ in ["/mail", "/envelope"] {
            let mut d = test_node(mpsc::channel().0);
            let r = post(&mut d, path_, json!({ "etiket": TAG, "zarf": mail(1), "zaman": -1e300, "kimden": "http://127.0.0.1:9" }));
            assert_eq!(r["hata"], "expired", "{}", path_);
            assert_eq!(d.mail_count() + d.envelope_count(), 0);
        }
    }
    /// The time is no part of what makes two copies the same mail: nodes that stored different times still see one record.
    #[test]
    fn copies_with_different_times_stay_the_same_mail() {
        let (mut a, mut b) = (test_node(mpsc::channel().0), test_node(mpsc::channel().0));
        let earlier = local_time() - 86_400_000;
        assert_eq!(post(&mut a, "/mail", json!({ "etiket": TAG, "zarf": mail(1), "zaman": local_time() + 3_600_000, "kimden": "http://127.0.0.1:9" }))["tamam"], true);
        assert_eq!(post(&mut b, "/mail", json!({ "etiket": TAG, "zarf": mail(1), "zaman": earlier, "kimden": "http://127.0.0.1:9" }))["tamam"], true);
        assert_eq!(mail_time(&b), earlier, "a time in the past is kept, so the month does not start again at every node");
        assert_eq!(a.mail_ids("mail"), b.mail_ids("mail"));
        // the copy a hands out is not stored again by b
        let ids: HashSet<u64> = a.mail_ids("mail").into_iter().collect();
        let mut copy = a.serve_mail("mail", &ids)[0].clone();
        copy["kimden"] = "http://127.0.0.1:9".into();
        assert_eq!(post(&mut b, "/mail", copy)["tamam"], true);
        assert_eq!((b.mail_count(), mail_time(&b)), (1, earlier));
    }
    #[test]
    fn mail_stored_with_a_future_time_expires_a_month_after_the_first_start() {
        let dir = std::env::temp_dir().join(format!("jj-mail-time-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("hizmet.jsonl");
        std::fs::write(&file, format!("{}\n", json!({ "t": "mail", "e": TAG, "zarf": mail(1), "zaman": local_time() + 366 * 86_400_000 }))).unwrap();
        let load = || { let mut d = test_node(mpsc::channel().0); d.data = Some(dir.clone()); d.load_service_file(); d };
        let before = local_time();
        let first = mail_time(&load());
        assert!((before..=local_time()).contains(&first), "stored as {}", first);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(mail_time(&load()), first, "the month does not start again at every start");
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 2, "corrected once");
        // the same file a month later
        let later = std::fs::read_to_string(&file).unwrap().replace(&first.to_string(), &(first - MONTH).to_string());
        std::fs::write(&file, later).unwrap();
        let mut d = load();
        assert_eq!((d.mail_count(), d.mail_bytes), (0, 0));
        // and a peer that still has it under a later time does not bring it back
        post(&mut d, "/mail", json!({ "etiket": TAG, "zarf": mail(1), "zaman": local_time(), "kimden": "http://127.0.0.1:9" }));
        assert_eq!(d.mail_count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// a service file that cannot be written: the node goes on and says so in /status; chain_add and the others go through the same `add`
    #[test]
    fn a_file_that_cannot_be_written_is_in_status_and_the_node_goes_on() {
        let dir = std::env::temp_dir().join(format!("jj-disk-warning-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("zincir.jsonl")).unwrap();                 // a folder in the place of the file
        let mut d = test_node(mpsc::channel().0);
        let status = |d: &mut Node| -> Value { serde_json::from_slice(&d.request("GET", "/status", b"").body).unwrap() };
        d.data = Some(dir.clone());
        assert!(status(&mut d).get("diskWarnings").is_none());
        d.add("zincir.jsonl", &json!({}));
        d.add("zincir.jsonl", &json!({}));
        let w = status(&mut d)["diskWarnings"].clone();
        assert!(w[0].as_str().unwrap().contains("cannot write zincir.jsonl") && w[0].as_str().unwrap().contains("2 lines not stored") && !w.to_string().contains("jj-disk-warning"), "{w}");
        std::fs::remove_dir(dir.join("zincir.jsonl")).unwrap();
        d.add("zincir.jsonl", &json!({}));
        assert!(status(&mut d).get("diskWarnings").is_none() && std::fs::read_to_string(dir.join("zincir.jsonl")).unwrap() == "{}\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- data files on a failing disk, after a crash, and while they are replaced
    fn data_dir(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("jj-data-files-{}-{}", name, std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    fn names(d: &PathBuf) -> Vec<String> { let mut l: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); l.sort(); l }
    fn mine(d: &Node, who: &str) -> Value { let (mut b, work) = d.z.candidate(who, 200, local_time()); find_work(&mut b, work, 1, 0, u64::MAX).unwrap(); b }
    /// the chain a node without peers has after a restart
    fn reloaded(dir: &PathBuf) -> Chain {
        crate::chain_file::check(&dir.join("zincir.jsonl")).unwrap();
        let mut z = Chain::new_(Config::from_rules(&json!({}), 1));
        for l in std::fs::read_to_string(dir.join("zincir.jsonl")).unwrap().lines() { let _ = z.add_block(&serde_json::from_str(l).unwrap(), local_time()); }
        z
    }
    #[test]
    fn blocks_a_full_disk_did_not_take_are_written_when_it_works_again() {
        let dir = data_dir("missed");
        let (file, away) = (dir.join("zincir.jsonl"), dir.join("away"));
        let mut d = test_node(mpsc::channel().0);
        d.data = Some(dir.clone());
        let (me, other) = (d.reward.clone(), Identity::new_().address);
        for _ in 0..3 { let b = mine(&d, &me); assert_eq!(d.block_arrived(&b, None, false), None); }
        std::fs::rename(&file, &away).unwrap(); std::fs::create_dir(&file).unwrap();                 // nothing can be written now
        // a block that is the tip for a moment, and a branch beside it that wins: both arrive while the disk fails
        let (a, b) = (mine(&d, &me), mine(&d, &other));
        for x in [&a, &b] { assert_eq!(d.block_arrived(x, None, false), None); }
        for _ in 0..4 { let b = mine(&d, &me); assert_eq!(d.block_arrived(&b, None, false), None); }
        std::fs::remove_dir(&file).unwrap(); std::fs::rename(&away, &file).unwrap();
        let last = mine(&d, &me); assert_eq!(d.block_arrived(&last, None, false), None);
        assert_eq!(d.height(), 9);
        let z = reloaded(&dir);
        assert_eq!((z.height_at(&z.tip), &z.tip, z.blocks.len()), (9, &d.z.tip, 10), "the file alone, without a peer, gives the whole chain, side block included");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// a node that keeps its blocks in the chain file of `dir`, with a cache of two blocks
    fn node_on_disk(dir: &PathBuf) -> Node { let mut d = test_node(mpsc::channel().0); d.data = Some(dir.clone()); d.z.config.state_depth = Some(2); d.open_store(); d.z.config.state_depth = None; d }
    fn mined(d: &mut Node, n: usize, who: &str) -> Vec<Value> { (0..n).map(|_| { let b = mine(d, who); assert_eq!(d.block_arrived(&b, None, false), None); b }).collect() }
    fn h(b: &Value) -> &str { b["hash"].as_str().unwrap() }
    /// what a deep resync brings: the chain `new`, which leaves ours after `fork` blocks, verified in a chain of its own and written to the next chain file
    fn found(dir: &PathBuf, new: &[Value], fork: usize) -> resync_run::Found {
        let mut y = Chain::new_(Config::from_rules(&json!({}), 1));
        let mut file = resync_run::NewChain::create(&dir.join("zincir.jsonl")).unwrap();
        for b in new { y.add_block(b, i64::MAX).unwrap(); file.add(b).unwrap(); }
        let branch = crate::chain::Branch { blocks: new[fork..].to_vec(), states: new[fork..].iter().map(|b| (h(b).to_string(), y.states[h(b)].clone())).collect() };
        resync_run::Found { verified: crate::resync::Verified { branch, fork: fork as i64, tip: fin::Checkpoint::new(new.len() as i64, &y.tip), claim: None }, goal: crate::resync::Goal::Claim, file: Some(file), peer: "http://127.0.0.1:9".into() }
    }
    /// Another chain is adopted while two blocks wait for the disk: the file, the places of the blocks, what waits and the totals change together.
    #[test]
    fn after_another_chain_was_adopted_every_block_is_found_in_the_new_file() {
        let dir = data_dir("adopt");
        let file = dir.join("zincir.jsonl");
        let mut d = node_on_disk(&dir);
        let (me, other) = (d.reward.clone(), Identity::new_().address);
        let mut own = mined(&mut d, 8, &me);
        let mut rival = test_node(mpsc::channel().0);
        for b in &own[..3] { rival.z.add_block(b, i64::MAX).unwrap(); }
        let new: Vec<Value> = own[..3].iter().cloned().chain(mined(&mut rival, 9, &other)).collect();
        let away = dir.join("away");
        std::fs::rename(&file, &away).unwrap(); std::fs::create_dir(&file).unwrap();
        own.extend(mined(&mut d, 2, &me));
        std::fs::remove_dir(&file).unwrap(); std::fs::rename(&away, &file).unwrap();
        assert_eq!(d.store.as_ref().unwrap().size().1, 2);
        assert!(d.adopt(found(&dir, &new, 3)).is_ok());
        assert_eq!((d.z.tip.as_str(), d.unsaved.is_empty()), (h(&new[11]), true));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), new.iter().map(|b| format!("{b}\n")).collect::<String>());
        let last = mined(&mut d, 1, &me);
        for b in new.iter().chain(&own).chain(&last) { assert_eq!(d.z.block(h(b)).as_deref(), Some(b), "height {}", b["yukseklik"]); }
        let s = d.store.clone().unwrap();
        assert_eq!((s.size().0, s.size().1, s.warning()), (13, 7, None), "the branch that was left has no line any more and stays in memory");
        let z = reloaded(&dir);
        assert_eq!((&z.tip, z.blocks.len()), (&d.z.tip, 13));
        assert_eq!(d.metrics()["kazanAdres"], 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// The new file cannot take the old one's place: the node follows the new chain and still has every block
    #[test]
    fn if_the_chain_file_cannot_be_replaced_no_block_is_lost_from_sight() {
        let dir = data_dir("adopt-fails");
        let mut d = node_on_disk(&dir);
        let (me, other) = (d.reward.clone(), Identity::new_().address);
        let own = mined(&mut d, 6, &me);
        let mut rival = test_node(mpsc::channel().0);
        for b in &own[..2] { rival.z.add_block(b, i64::MAX).unwrap(); }
        let new: Vec<Value> = own[..2].iter().cloned().chain(mined(&mut rival, 7, &other)).collect();
        let f = found(&dir, &new, 2);
        let (file, away) = (dir.join("zincir.jsonl"), dir.join("away"));
        std::fs::rename(&file, &away).unwrap(); std::fs::create_dir_all(file.join("x")).unwrap();          // a folder there that is not empty
        assert!(d.adopt(f).is_ok());
        std::fs::remove_dir_all(&file).unwrap(); std::fs::rename(&away, &file).unwrap();
        assert_eq!(d.z.tip, h(&new[8]));
        for b in new.iter().chain(&own) { assert_eq!(d.z.block(h(b)).as_deref(), Some(b)); }
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// `/block`, `/blocks` and `/chain` give the same bytes from the file as from memory, and are read by the asking thread, not by the node
    #[test]
    fn stored_blocks_are_served_from_the_file_by_the_connection() {
        let dir = data_dir("serve");
        let (mut d, mut m) = (node_on_disk(&dir), test_node(mpsc::channel().0));
        let me = d.reward.clone();
        let l = mined(&mut d, 12, &me);
        for b in &l { assert_eq!(m.block_arrived(b, None, false), None); }
        for path_ in [format!("/block/{}", h(&l[2])), format!("/blocks/{}", h(&l[9])), format!("/blocks/{}", h(&l[0])), "/chain".into(), format!("/block/{}", "0".repeat(64)), format!("/blocks/{}?x=1", "0".repeat(64)), "/block/x".into()] {
            let (a, b) = (d.request("GET", &path_, b""), m.request("GET", &path_, b""));
            assert_eq!((a.code_, a.kind, a.extra, String::from_utf8(a.body).unwrap()), (b.code_, b.kind, b.extra, String::from_utf8(b.body).unwrap()), "{path_}");
            if let Some(y) = d.stored_blocks(&path_) { let known = !path_.contains("0000"); assert_eq!(matches!(y, Answer::Later(_)), known, "{path_}"); }
        }
        assert_eq!(d.request("GET", &format!("/blocks/{}", h(&l[9])), b"").body, json!(l[..10].iter().rev().collect::<Vec<_>>()).to_string().into_bytes());
        // a block that cannot be read back: not served, in /status, and the run ends above it
        let text = std::fs::read_to_string(dir.join("zincir.jsonl")).unwrap();
        std::fs::write(dir.join("zincir.jsonl"), text.replacen("\"yukseklik\":5,", "\"yukseklik\":6,", 1)).unwrap();
        let get = |d: &mut Node, p: &str, i: usize| d.request("GET", &format!("/{p}/{}", h(&l[i])), b"");
        assert_eq!((get(&mut d, "block", 4).code_, get(&mut d, "blocks", 4).code_, get(&mut d, "block", 5).code_), (404, 404, 200));
        assert_eq!(serde_json::from_slice::<Vec<Value>>(&get(&mut d, "blocks", 8).body).unwrap().len(), 4);
        let st: Value = serde_json::from_slice(&d.request("GET", "/status", b"").body).unwrap();
        assert!(st["diskWarnings"][0].as_str().unwrap().contains("cannot read back 1 blocks from zincir.jsonl"), "{}", st["diskWarnings"]);
        mined(&mut d, 1, &me);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_reward_address_is_read_or_refused() {
        let own = Identity::new_().address;
        let written = write_address(&own).unwrap();
        assert_eq!((reward_address(&own), reward_address(&written)), (Some(own.clone()), Some(own)));
        assert!(["", "jj1nonsense", &written[..61], "302a"].iter().all(|a| reward_address(a).is_none()));
    }
    #[test]
    fn only_the_key_stops_the_node() {
        let mut d = test_node(mpsc::channel().0);
        let send = |d: &mut Node, method: &str, v: Value| d.request(method, "/stop", v.to_string().as_bytes()).code_;
        for (method, v) in [("POST", json!({})), ("POST", json!({ "anahtar": "" })), ("POST", json!({ "anahtar": "x" })), ("GET", json!({ "anahtar": "k" }))] { assert!(send(&mut d, method, v) >= 400 && !d.stopping); }
        assert!(send(&mut d, "POST", json!({ "anahtar": "k" })) == 200 && d.stopping);
    }
    #[test]
    fn mining_is_switched_with_the_key_and_kept_for_the_next_start() {
        let mut d = test_node(mpsc::channel().0);
        let dir = std::env::temp_dir().join(format!("jj-switch-{}", hex::encode(&crate::services::random32()[..6])));
        std::fs::create_dir_all(&dir).unwrap();
        d.data = Some(dir.clone());
        let send = |d: &mut Node, v: Value| { let r = d.request("POST", "/mine", v.to_string().as_bytes()); (r.code_, serde_json::from_slice::<Value>(&r.body).unwrap()) };
        let own = Identity::new_().address;
        // without the key, or with an address that is none, nothing changes and nothing is written
        for v in [json!({ "on": true }), json!({ "on": true, "anahtar": "x" }), json!({ "anahtar": "k" }), json!({ "anahtar": "k", "on": 1 }), json!({ "anahtar": "k", "on": true, "reward": "jj1nonsense" }), json!({ "anahtar": "k", "on": true, "threads": 0 }), json!({ "anahtar": "k", "on": true, "onlyIdle": "yes" })] {
            assert!(send(&mut d, v.clone()).0 >= 400, "{v}");
            assert!(!d.mining && !dir.join("join.json").exists(), "{v}");
        }
        let (code, v) = send(&mut d, json!({ "anahtar": "k", "on": true, "reward": write_address(&own).unwrap() }));
        assert_eq!((code, &v["mining"], d.mining, &d.reward), (200, &json!(true), true, &own));
        let kept = |k: &str| crate::join::Record::load(&dir).unwrap().unwrap().node.into_iter().find(|x| x.0 == k).map(|x| x.1);
        assert_eq!((kept("mine"), kept("reward")), (Some("1".into()), Some(own.clone())));
        assert_eq!(send(&mut d, json!({ "anahtar": "k", "on": false })).1["mining"], false);
        assert_eq!((d.mining, kept("mine"), kept("reward")), (false, Some("0".into()), Some(own)), "switched off, the address stays");
        let (code, v) = send(&mut d, json!({ "anahtar": "k", "threads": 1, "onlyIdle": false }));
        assert_eq!((code, &v["miner"]["threads"], &v["miner"]["onlyIdle"], &v["miner"]["on"]), (200, &json!(1), &json!(false), &json!(false)));
        assert_eq!((kept("mining-thread"), kept("mine-only-idle")), (Some("1".into()), Some("0".into())));
        let read = |d: &mut Node, method: &str, path_: &str, v: Value| { let r = d.request(method, path_, v.to_string().as_bytes()); (r.code_, String::from_utf8(r.body).unwrap()) };
        assert!(read(&mut d, "POST", "/miner", json!({ "anahtar": "k" })).1.contains("onlyIdle"));
        assert_eq!(read(&mut d, "POST", "/miner", json!({})).0, 403);
        // others may read these: they do not say what computer this is or whether somebody is at it
        for p in ["/live", "/status"] { let (code, t) = read(&mut d, "GET", p, json!({})); assert!(code == 200 && !t.contains("onlyIdle") && !t.contains("cores"), "{p}"); }
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// blocks found and JJ paid for them, per miner, against what the live page shows
    fn same_earnings(z: &Chain, t: &mut totals::Totals) {
        let mut l: BTreeMap<String, (i64, i64)> = BTreeMap::new();
        for h in z.path_(&z.tip) { let b = z.block(&h).unwrap(); let m = b["kazan"].as_str().unwrap(); let x = l.entry(m.into()).or_default(); x.0 += 1; x.1 += b["odeme"][m].as_i64().unwrap_or(0); }
        for (m, (n, paid)) in &l {
            let (blocks, mined, earned) = t.live(z, m, 5);
            assert_eq!((mined, earned), (*n, *paid), "{m}");
            assert!(blocks.len() <= 5 && blocks[0]["height"] == z.height_at(&z.tip));
        }
        assert_eq!((t.live(z, "nobody", 5).1, t.live(z, "nobody", 5).2), (0, 0));
    }
    fn metrics_from_scratch(z: &Chain) -> Value {
        let path_ = z.path_(&z.tip);
        let short = |a: &str| write_address(a).map(|j| if j.chars().count() > 20 { format!("{}…{}", j.chars().take(10).collect::<String>(), j.chars().skip(j.chars().count() - 6).collect::<String>()) } else { j }).unwrap_or_default();
        let (mut kind, mut day): (BTreeMap<String, i64>, BTreeMap<i64, [i64; 4]>) = (BTreeMap::new(), BTreeMap::new());
        let (mut fee, mut burned, mut printed) = (0i64, 0i64, 0f64);
        let (mut miners, mut last_miners): (HashSet<String>, HashSet<String>) = (HashSet::new(), HashSet::new());
        let (mut last_blocks, mut times): (Vec<Value>, Vec<i64>) = (Vec::new(), Vec::new());
        for (seq, h) in path_.iter().enumerate() {
            let (b, value) = (&z.blocks[h], z.block(h).unwrap());
            let miner = value["kazan"].as_str().unwrap_or("").to_string();
            let txs = value["txler"].as_array().unwrap();
            printed += value["odeme"].as_object().map(|o| o.values().filter_map(|v| full(Some(v))).sum::<i64>() as f64).unwrap_or(0.0);
            let g = b.time_().map(|z| z.div_euclid(86_400_000));
            if let Some(g) = g { day.entry(g).or_insert([0; 4])[0] += 1; }
            if let Some(z) = b.time_() { if times.len() <= 100 { times.push(z); } }
            for t in txs {
                let tr = t["tur"].as_str().unwrap_or("?");
                *kind.entry(tr.to_string()).or_insert(0) += 1;
                if tr == "para" || tr == "devir" || tr == "isim-niyet" { fee += full(t.get("ucret")).unwrap_or(0); }
                if tr == "isim" { burned += t["isim"].as_str().filter(|i| !i.is_empty()).map(crate::chain::name_price).unwrap_or(0); }
                if let Some(g) = g { let k = day.entry(g).or_insert([0; 4]); if tr == "deneme" { k[2] += 1; } else if tr == "para" || tr == "isim" || tr == "devir" { k[1] += 1; } if tr == "isim" { k[3] += 1; } }
            }
            if !miner.is_empty() { if seq < 1000 { last_miners.insert(miner.clone()); } miners.insert(miner.clone()); }
            if seq < 15 { last_blocks.push(json!({ "yukseklik": b.height_field, "zaman": b.time_(), "kazan": short(&miner), "islem": txs.len(), "is": b.work() })); }
        }
        let last_day = day.keys().next_back().copied().unwrap_or(0);
        let days: Vec<Value> = (0..14).rev().map(|k| { let g = last_day - k; let v = day.get(&g).copied().unwrap_or([0; 4]); json!({ "gun": g * 86_400_000, "blok": v[0], "islem": v[1], "deneme": v[2], "isim": v[3] }) }).collect();
        let interval = if times.len() >= 2 { (times[0] - times[times.len() - 1]) as f64 / (times.len() - 1) as f64 } else { 0.0 };
        json!({ "islemTurleri": kind, "gercekIslem": kind.get("para").copied().unwrap_or(0) + kind.get("isim").copied().unwrap_or(0) + kind.get("devir").copied().unwrap_or(0),
            "denemeIslemi": kind.get("deneme").copied().unwrap_or(0), "toplamUcret": fee, "yakilan": burned, "basilan": printed as i64 - fee,
            "kazanAdres": miners.len(), "kazanAdresSon1000": last_miners.len(), "gunler": days, "sonBloklar": last_blocks, "blokAraligi": interval as i64 })
    }
    /// The running totals against that count: while the chain grows over days, over reorgs of 1 to 1400 blocks, with payments, names, probes and several miners
    #[test]
    fn the_totals_are_the_count_over_all_blocks_whatever_way_the_tip_took() {
        let who: Vec<crate::wallet::Account> = (1..5).map(|n| wallet::account_from_seed([n; 32])).collect();
        let rules = json!({ "timedHeight": 1, "initialWork": 16, "blockTime": 600_000, "probers": [who[0].address], "transferHeight": 1 });
        let mut z = Chain::new_(Config::from_rules(&rules, 1));
        let (mut t, mut seen, mut names) = (totals::Totals::default(), 0, 0);
        assert_eq!(t.json(&z), metrics_from_scratch(&z));
        let mut grow = |z: &mut Chain, t: &mut totals::Totals, parent: String, n: usize, slow: i64, often: usize| {
            let mut at = parent;
            for i in 0..n {
                let m = &who[(i / 7 + n) % 4];
                let (s, height, time) = (z.states[&at].clone(), z.height_at(&at) + 1, z.blocks.get(&at).and_then(|b| b.time_()).unwrap_or(1_760_000_000_000) + 600_000 + slow);
                let mut txs = vec![];
                let (p, seq) = (&who[0], |a: &crate::wallet::Account, k: i64| s.seq.get(&a.address).copied().unwrap_or(0) + k);
                if i % 3 == 0 { txs.push(p.signed(vec![("tur", json!("deneme")), ("gon", json!(p.address)), ("dugum", json!(m.address)), ("is", json!("mesaj")), ("basari", json!(true)), ("sira", json!(seq(p, 0)))])); }
                let a = &who[1];
                if i % 5 == 0 && s.balance.get(&a.address).copied().unwrap_or(0) > 40 * UNIT {
                    txs.push(a.signed(vec![("tur", json!("para")), ("gon", json!(a.address)), ("al", json!(p.address)), ("miktar", json!(1000 + i)), ("ucret", json!(MIN_FEE)), ("sira", json!(seq(a, 0)))]));
                    names += 1;
                    if i % 2 == 0 { txs.push(a.signed(vec![("tur", json!("isim")), ("gon", json!(a.address)), ("isim", json!(format!("somelongname{}", names))), ("sira", json!(seq(a, 1)))])); }
                }
                let fees: i64 = txs.iter().map(crate::chain::tx_fee).sum();
                let pay: Map<String, Value> = crate::chain::payouts_sorted(&s, &z.config, height, &m.address, fees).into_iter().map(|(k, v)| (k, json!(v))).collect();
                let work = z.next_work(&at) as i64;
                let mut b = json!({ "yukseklik": height, "onceki": at, "kazan": m.address, "zorluk": 1, "txler": txs, "odeme": pay, "nonce": 0, "zaman": time, "is": work });
                find_work(&mut b, Some(work), 1, 0, u64::MAX).unwrap();
                z.add_block(&b, i64::MAX).unwrap();
                at = b["hash"].as_str().unwrap().to_string();
                t.follow(z, if i % 2 == 0 { Some(&b) } else { None });
                if i % often == 0 || i + 1 == n { assert_eq!(t.json(z), metrics_from_scratch(z), "height {height}"); same_earnings(z, t); seen += 1; }
            }
        };
        z.config.state_depth = Some(10_000);
        let root = z.tip.clone();
        grow(&mut z, &mut t, root, 1600, 0, 100);
        for (back, more) in [(1, 2), (3, 5), (40, 45), (350, 360), (1400, 1420)] {
            let (from, before) = (z.path_(&z.tip)[back].clone(), z.tip.clone());
            grow(&mut z, &mut t, from, more, 0, 60);
            assert!(!z.is_ancestor(&before, &z.tip), "a reorg of {back} blocks");
        }
        // a tip far below the last one (finality can choose a branch with fewer blocks), and back up
        for back in [700, 600, 0] { let top = z.tip.clone(); z.tip = z.path_(&top)[back].clone(); assert_eq!(t.json(&z), metrics_from_scratch(&z), "{back} blocks down"); same_earnings(&z, &mut t); if back == 600 { z.tip = top; } }
        assert!(seen > 40 && t.json(&z)["yakilan"].as_i64().unwrap() > 0);
    }
    /// Replaced, not overwritten: a second name of the old file still shows the old content, so there is no moment with half a file.
    #[test]
    fn files_that_matter_are_replaced_in_one_step() {
        let dir = data_dir("replace");
        let linked = |name: &str, text: &str| { std::fs::write(dir.join(name), text).unwrap(); std::fs::hard_link(dir.join(name), dir.join(format!("{name}.old"))).unwrap(); };
        let (mut d, m, b) = node_with_members(4);
        d.data = Some(dir.clone());
        let twice = format!("{0}\n{0}\n", envelope_line(1));
        linked("zarflar.jsonl", &twice);
        linked("kilit.json", "earlier");
        d.load_envelopes();
        assert_eq!(std::fs::read_to_string(dir.join("zarflar.jsonl")).unwrap(), twice[..twice.len() / 2], "the envelope that was there twice is there once");
        let h = b["hash"].as_str().unwrap().to_string();
        assert_eq!(d.block_arrived(&b, None, false), None);
        for x in &m { post(&mut d, "/finality", sig_body(x, &h)); }
        assert!(std::fs::read_to_string(dir.join("kilit.json")).unwrap().contains(&h));
        let old = ["zarflar.jsonl.old", "kilit.json.old"].map(|f| std::fs::read_to_string(dir.join(f)).unwrap());
        assert_eq!(old, [twice, "earlier".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// loads both record files of `dir`: (envelopes, mails, node)
    fn with_records(dir: &PathBuf) -> (usize, usize, Node) {
        let mut d = test_node(mpsc::channel().0);
        d.data = Some(dir.clone());
        d.load_envelopes(); d.load_service_file();
        (d.envelope_count(), d.mail_count(), d)
    }
    fn envelope_line(n: u32) -> String { json!({ "e": TAG, "z": mail(n), "t": local_time() }).to_string() }
    fn mail_line(n: u32) -> String { json!({ "t": "mail", "e": TAG, "zarf": mail(n), "zaman": local_time() - 1000 }).to_string() }
    #[test]
    fn a_torn_last_record_is_cut_off_and_kept_and_the_next_one_is_not_lost() {
        let dir = data_dir("torn-records");
        let lines = [("zarflar.jsonl", envelope_line(1), envelope_line(2), envelope_line(3)), ("hizmet.jsonl", mail_line(1), mail_line(2), mail_line(3))];
        for (f, one, two, _) in &lines { std::fs::write(dir.join(f), format!("{one}\n{}", &two[..30])).unwrap(); }
        let (e, m, d) = with_records(&dir);
        assert_eq!((e, m), (1, 1));
        for (f, _, two, three) in &lines {
            let kept = names(&dir).into_iter().find(|n| n.starts_with(&format!("{f}.torn-"))).unwrap_or_else(|| panic!("{f}: the cut-off bytes are kept: {:?}", names(&dir)));
            assert_eq!(std::fs::read_to_string(dir.join(kept)).unwrap(), two[..30]);
            d.add(f, &serde_json::from_str(three).unwrap());
        }
        let (e, m, _) = with_records(&dir);
        assert_eq!((e, m), (2, 2), "the record written after the crash is there");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_damaged_record_costs_only_itself() {
        let dir = data_dir("damaged-records");
        for (f, l) in [("zarflar.jsonl", [envelope_line(1), envelope_line(2), envelope_line(3), envelope_line(4)]), ("hizmet.jsonl", [mail_line(1), mail_line(2), mail_line(3), mail_line(4)])] {
            let mut bytes = Vec::new();
            for (i, x) in l.iter().enumerate() { match i { 1 => bytes.extend_from_slice(&x.as_bytes()[9..]), 2 => { bytes.extend_from_slice(&x.as_bytes()[..5]); bytes.push(0xff); bytes.extend_from_slice(&x.as_bytes()[6..]); } _ => bytes.extend_from_slice(x.as_bytes()) } bytes.push(b'\n'); }
            std::fs::write(dir.join(f), &bytes).unwrap();
        }
        let (e, m, _) = with_records(&dir);
        assert_eq!((e, m), (2, 2), "the two whole records of each file");
        assert!(names(&dir).contains(&"zarflar.jsonl.damaged".to_string()) && names(&dir).contains(&"hizmet.jsonl.damaged".to_string()), "the damaged files are kept: {:?}", names(&dir));
        let before = names(&dir);
        let (e, m, _) = with_records(&dir);
        assert_eq!((e, m, names(&dir)), (2, 2, before), "nothing left to say at the next start");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- requests from web pages
    /// one raw HTTP request to a port of a node (main, gateway or public): (status, response header block, requests the node itself got)
    pub(super) fn http(port: &str, method: &str, path_: &str, headers: &[(&str, &str)], body: &str) -> (u16, String, usize) {
        let (main_, events) = mpsc::channel();
        let to_node = main_.clone();
        let node = std::thread::spawn(move || {
            let (mut d, mut n) = (test_node(to_node), 0);
            while let Ok(Event::Request { method, path_, body, response, .. }) = events.recv() { if method.is_empty() { break; } n += 1; let _ = response.send(Answer::Now(d.request(&method, &path_, &body))); }
            n
        });
        let mut text = format!("{} {} HTTP/1.1\r\ncontent-length: {}\r\n", method, path_, body.len());
        for (k, v) in headers { text.push_str(&format!("{}: {}\r\n", k, v)); }
        let mut s = crate::p2p::Duplex::new(format!("{}\r\n{}", text, body).into_bytes());
        serve_http(&mut s, &main_, port == "gateway", port == "public", 0, &AtomicBool::new(true), &Arc::new(BridgeConfig::default()), None, true, true);
        let _ = main_.send(Event::Request { method: String::new(), path_: String::new(), body: Vec::new(), who: None, plain_net: true, response: mpsc::channel().0 });
        let out = String::from_utf8_lossy(&s.output).to_string();
        (out.split(' ').nth(1).and_then(|x| x.parse().ok()).unwrap_or(0), out.split("\r\n\r\n").next().unwrap_or("").to_lowercase(), node.join().unwrap())
    }
    #[test]
    fn the_largest_prober_record_fits_into_a_request() {
        let most = crate::chain::PARAMS.iter().find(|p| p.0 == "proberNodesMax").unwrap().3;
        let record = json!({ "tur": crate::probes::KIND, "sonuc": "a".repeat(crate::probes::size_limit(most) as usize) });
        let body = json!({ "tx": record, "kimden": format!("http://{}:65535", "n".repeat(253)) }).to_string();
        for port in ["main", "public"] {
            let (code_, _, reached) = http(port, "POST", "/tx", &[("Host", "127.0.0.1:7801")], &body);
            assert_eq!((code_, reached), (200, 1), "{}", port);
            assert_eq!(http(port, "POST", "/tx", &[("Host", "127.0.0.1:7801")], &" ".repeat(TX_BODY + 1)).0, 400, "{}", port);
            // the larger body is for prober records only
            let other = |n: usize| { let empty = json!({ "tx": { "tur": "para", "x": "" } }).to_string().len(); json!({ "tx": { "tur": "para", "x": "a".repeat(n - empty) } }).to_string() };
            for route in ["/tx", "/tx?x=1"] {
                let (code_, _, reached) = http(port, "POST", route, &[("Host", "127.0.0.1:7801")], &other(TX_BODY_OTHER + 1));
                if port == "main" || route == "/tx" { assert_eq!((code_, reached), (400, 0), "{} {}", port, route); }
            }
            assert_eq!(http(port, "POST", "/tx", &[("Host", "127.0.0.1:7801")], &other(TX_BODY_OTHER)).2, 1, "{}", port);
        }
    }
    const POSTS: [&str; 22] = ["/mine", "/miner", "/stop", "/wallet-requests", "/peer", "/block", "/vote", "/evidence", "/finality", "/tx", "/pay", "/file", "/site", "/mailbox-of", "/mail", "/envelope", "/bind", "/unbind", "/wallet-result", "/tip", "/tx?x=1", "/no-such"];
    #[test]
    fn a_web_page_cannot_post_to_the_main_port() {
        let pages: [&[(&str, &str)]; 6] = [
            &[("Host", "127.0.0.1:7801"), ("Origin", "http://page.example"), ("Referer", "http://page.example/x.html")],
            &[("Host", "127.0.0.1:7801"), ("Origin", "null")],                                                          // a sandboxed page, /s/<name>/ on this port included
            &[("Host", "127.0.0.1:7801"), ("Referer", "http://page.example/")],
            &[("Host", "127.0.0.1:7801"), ("Origin", "http://name.jj.localhost:7811")],                                 // a site on the gateway
            &[("Host", "page.example:7801"), ("Origin", "http://page.example:7801")],                                   // DNS rebinding: the page's own name points to this computer
            &[("Host", "127.0.0.1:7801"), ("Origin", "http://127.0.0.1:7801"), ("Referer", "http://page.example/")],
        ];
        for path_ in POSTS { for h in pages { let (code_, _, reached) = http("main", "POST", path_, h, "{\"kimden\":\"http://127.0.0.1:9\"}"); assert_eq!((code_, reached), (403, 0), "{} {:?}", path_, h); } }
        // the node's own pages post nothing but the bridge page's /bind
        for path_ in POSTS.iter().filter(|p| **p != "/bind") { assert_eq!(http("main", "POST", path_, &[("Host", "127.0.0.1:7801"), ("Origin", "http://127.0.0.1:7801")], "{}").0, 403, "{}", path_); }
    }
    #[test]
    fn programs_and_the_nodes_own_pages_still_reach_the_node() {
        for path_ in POSTS.iter().filter(|p| !["/bind", "/unbind", "/pay", "/wallet-requests", "/wallet-result", "/mine", "/miner", "/stop"].contains(*p)) {
            // a peer may reach this node under any host name
            for host in ["127.0.0.1:7801", "node.example:7801"] { let (code_, _, reached) = http("main", "POST", path_, &[("Host", host)], "{}"); assert!(code_ != 403 && reached == 1, "{} {}", path_, code_); }
        }
        for (host, origin) in [("127.0.0.1:7801", "http://127.0.0.1:7801"), ("localhost:7801", "http://localhost:7801"), ("[::1]:7801", "http://[::1]:7801")] {
            let referer = format!("{}/bridge", origin);
            assert_eq!(http("main", "POST", "/bind", &[("Host", host), ("Origin", origin), ("Referer", &referer)], "{\"bag\":{}}").0, 400, "the bridge page at {}", origin);
        }
        assert_eq!(http("main", "POST", "/bind", &[("Host", "127.0.0.1:7801")], "{\"bag\":{}}").0, 400);
        // the gateway has its own rule (a site's own page only), and the public port serves anyone
        let (_, _, reached) = http("gateway", "POST", "/.jj/cuzdan", &[("Host", "a.jj.localhost:7811"), ("Origin", "http://a.jj.localhost:7811")], "{\"is\":\"kimlik\"}");
        assert_eq!(reached, 1);
        assert_eq!(http("public", "POST", "/tx", &[("Host", "node.example"), ("Origin", "http://page.example")], "{}").0, 200);
    }
    #[test]
    fn a_web_page_cannot_read_the_operators_address_or_balances() {
        for path_ in ["/status", "/confirmed", "/status?x=1"] {
            for port in ["main", "public"] {
                let (code_, head, _) = http(port, "GET", path_, &[("Host", "127.0.0.1:7801")], "");
                assert_eq!(code_, 200, "{} {}", port, path_);
                assert!(!head.contains("access-control-allow-origin"), "{} {}", port, path_);
            }
            // DNS rebinding: to the browser such a page is of the same origin, so only the host name tells
            assert_eq!(http("main", "GET", path_, &[("Host", "page.example:7801")], "").0, 403, "{}", path_);
            for host in ["localhost:7801", "[::1]:7801", "192.168.1.5:7801"] { assert_eq!(http("main", "GET", path_, &[("Host", host)], "").0, 200, "{} {}", host, path_); }
            assert_eq!(http("main", "GET", path_, &[], "").0, 200);
        }
        for path_ in ["/tip", "/rules", "/pending", "/name-list"] { let (code_, head, _) = http("main", "GET", path_, &[("Host", "127.0.0.1:7801")], ""); assert!(code_ == 200 && head.contains("access-control-allow-origin: *"), "{}", path_); }
        assert!(http("gateway", "GET", "/.jj/ag", &[("Host", "127.0.0.1:7811")], "").1.contains("access-control-allow-origin: *"), "the home page reads the network status from another origin");
    }
    #[test]
    fn the_time_of_a_plain_answer_grows_with_its_size() {
        let (s, public, local) = (Duration::from_secs, Duration::from_secs(PUBLIC_STEP), Duration::from_secs(LOCAL_STEP));
        assert_eq!(time_to_answer(0, public, PLAIN_MOST), s(10));
        assert_eq!(time_to_answer(1 << 20, public, PLAIN_MOST), s(10 + 128));
        assert_eq!(time_to_answer(1 << 30, public, PLAIN_MOST), PLAIN_MOST);
        // the largest file with its head comes whole over the slowest line, on every port
        for step in [public, local] { assert_eq!(time_to_answer(FILE_LIMIT + 1000, step, PLAIN_MOST), step + s(640)); }
        // and an answer announces its head and its body, before the first byte of it
        struct Call { input: std::io::Cursor<Vec<u8>>, out: usize, announced: Vec<(usize, usize)> }
        impl Read for Call { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.input.read(b) } }
        impl Write for Call { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.out += b.len(); Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
        impl Caller for Call { fn answer(&mut self, bytes: usize) { self.announced.push((self.out, bytes)); } }
        let (main_, events) = mpsc::channel();
        std::thread::spawn(move || for e in events { if let Event::Request { response, .. } = e { let _ = response.send(Answer::Now(Reply { code_: 200, kind: "x".into(), body: vec![b'x'; 100_000], extra: vec![] })); } });
        let mut c = Call { input: std::io::Cursor::new(b"GET /tip HTTP/1.0\r\n\r\n".to_vec()), out: 0, announced: vec![] };
        serve_http(&mut c, &main_, false, true, 0, &AtomicBool::new(true), &Default::default(), None, true, true);
        assert!(c.out > 100_000 && c.announced == [(0, c.out)], "{:?}, {} written", c.announced, c.out);
    }
}

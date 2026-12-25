//! Encrypted, authenticated node-to-node transport (design gap 3d; design note core-notlar/NOISE-DESIGN.md).
//!
//!   pattern  : Noise_XX_25519_ChaChaPoly_SHA256 (snow 0.10.3), the only one: no negotiation, nothing else is accepted
//!   prologue : "jj-noise/1|<network root hash>", so nodes of different networks fail the handshake
//!   binding  : the node's ed25519 identity signs "JJ noise static\n<root>\n<static public key hex>"; { id, sig } travels in
//!              handshake messages 2 and 3 (already encrypted there). The receiver checks the signature against the static key
//!              the handshake itself proved, so a binding copied from another node, or signed for another network, is refused.
//!   carriage : on the same port as plain HTTP, by HTTP/1.1 Upgrade: "GET /p2p" with "Upgrade: jj-noise/1". A new node answers 101
//!              and the Noise frames follow on that socket; an old node answers 404 (403 on its public port) at once.
//!   frames   : 2-byte big-endian length + bytes, at most 65,535 bytes; handshake messages at most 1,024 bytes and 5 seconds in all;
//!              after the handshake the plain HTTP/1.0 request, then the response, each as data frames ended by an empty frame.
//!              Both sides rekey (Noise REKEY) every REKEY_EVERY frames in each direction.
//!   time     : each part of an exchange (upgrade answer and handshake; request; answer) has one end for all of it, on both sides (`Timed`):
//!              the timeout of a socket bounds a single read only, and bytes that come one at a time would never let it run out.
//!   modes    : --p2p-encryption off|prefer|require. A network created by this binary writes "p2pEncryption": "require" into its
//!              rules, so new networks never fall back to plain. "prefer" is for the legacy network during migration only: under
//!              "prefer" an ACTIVE attacker who answers 404 in a peer's place gets plain HTTP to a peer this node has never spoken
//!              Noise with (first contact). Once a peer completed a handshake its identity and static key are pinned and a 404
//!              from it is refused as a downgrade.
//!   pins     : URL -> identity and identity -> static key, kept in peer-ids.json across restarts; a known identity that shows
//!              another static key is refused and logged. There is NO key rotation in v1: a node that loses noise-key.json must
//!              be unpinned by hand on its peers (delete its entries from their peer-ids.json), or wait 30 days without contact.
use crate::chain::sig_valid;
use crate::services::{is_address, random32, Identity};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const PATTERN: &str = "Noise_XX_25519_ChaChaPoly_SHA256";
pub const UPGRADE: &str = "jj-noise/1";
/// hard maximum of one frame (the 2-byte length cannot say more)
pub const MAX_FRAME: usize = 65_535;
/// plaintext per data frame (frame minus the 16-byte tag)
pub const MAX_PLAIN: usize = MAX_FRAME - 16;
/// largest handshake message; the real ones are 32, about 330 and about 290 bytes
pub const HANDSHAKE_MAX_MSG: usize = 1024;
/// largest binding payload
pub const BINDING_MAX: usize = 512;
/// the whole handshake (three messages) must finish within this
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// both sides rekey after this many frames in each direction
pub const REKEY_EVERY: u64 = 64;
/// largest tunnelled request and response (the plain limits are 9 MB bodies and 32 MB responses)
pub const REQUEST_LIMIT: usize = 10 * 1024 * 1024;
pub const RESPONSE_LIMIT: usize = 32 * 1024 * 1024;
/// a URL that answered like an old node is used in plain for this long under "prefer", then the upgrade is tried again
pub const PLAIN_RETRY_MS: i64 = 3_600_000;
/// a pin without any successful contact for this long is forgotten
pub const PIN_EXPIRY_MS: i64 = 30 * 86_400_000;

fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }
fn clock_text() -> String { let s = (now_ms() / 1000) % 86400; format!("{:02}:{:02}:{:02}", s / 3600, s % 3600 / 60, s % 60) }
fn bad(what: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, what) }

// ---------------------------------------------------------------- mode
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode { Off, Prefer, Require }
impl Mode {
    pub fn parse(s: &str) -> Option<Mode> { match s { "off" => Some(Mode::Off), "prefer" => Some(Mode::Prefer), "require" => Some(Mode::Require), _ => None } }
    pub fn as_str(&self) -> &'static str { match self { Mode::Off => "off", Mode::Prefer => "prefer", Mode::Require => "require" } }
}
/// The mode: the --p2p-encryption option, else the rules' "p2pEncryption", else "prefer" (the legacy network, whose rules
/// predate the key). Err for an unknown value. The second value is a warning when the option is weaker than the rules.
pub fn resolve_mode(option: Option<&str>, rules: &Value) -> Result<(Mode, Option<String>), String> {
    let from_rules = match rules.get("p2pEncryption") { None => None, Some(v) => Some(v.as_str().and_then(Mode::parse).ok_or_else(|| format!("rules: p2pEncryption must be off, prefer or require, not {}", v))?) };
    let from_option = match option { None => None, Some(s) => Some(Mode::parse(s).ok_or_else(|| format!("--p2p-encryption must be off, prefer or require, not '{}'", s))?) };
    let mode = from_option.or(from_rules).unwrap_or(Mode::Prefer);
    let warning = match (from_option, from_rules) { (Some(o), Some(r)) if o < r => Some(format!("P2P ENCRYPTION WEAKENED: --p2p-encryption {} although the rules say {}", o.as_str(), r.as_str())), _ => None };
    Ok((mode, warning))
}

// ---------------------------------------------------------------- frames
pub fn write_frame<W: Write>(w: &mut W, data: &[u8]) -> io::Result<()> {
    if data.len() > MAX_FRAME { return Err(bad("frame too large")); }
    let mut f = Vec::with_capacity(2 + data.len());
    f.extend_from_slice(&(data.len() as u16).to_be_bytes());
    f.extend_from_slice(data);
    w.write_all(&f)
}
/// one frame; refused if its length is over `max`
pub fn read_frame<R: Read>(r: &mut R, max: usize) -> io::Result<Vec<u8>> {
    let mut h = [0u8; 2];
    r.read_exact(&mut h)?;
    let n = u16::from_be_bytes(h) as usize;
    if n > max { return Err(bad("frame over the limit")); }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b)?;
    Ok(b)
}
/// Splits a byte buffer into frames (the parser the fuzz target drives). Err on a truncated or oversized frame.
pub fn parse_frames(mut buf: &[u8], max: usize) -> Result<Vec<&[u8]>, &'static str> {
    let mut out = Vec::new();
    while !buf.is_empty() {
        if buf.len() < 2 { return Err("truncated header"); }
        let n = u16::from_be_bytes([buf[0], buf[1]]) as usize;
        if n > max { return Err("frame over the limit"); }
        if buf.len() < 2 + n { return Err("truncated frame"); }
        out.push(&buf[2..2 + n]);
        buf = &buf[2 + n..];
    }
    Ok(out)
}

// ---------------------------------------------------------------- binding
pub fn prologue(root: &str) -> Vec<u8> { format!("{}|{}", UPGRADE, root).into_bytes() }
/// the text the identity signs: binds the Noise static key to the identity on one network
pub fn binding_text(root: &str, static_public: &[u8]) -> String { format!("JJ noise static\n{}\n{}", root, hex::encode(static_public)) }
pub fn make_binding(identity: &Identity, root: &str, static_public: &[u8]) -> Vec<u8> {
    json!({ "id": identity.address, "sig": identity.sign_(binding_text(root, static_public).as_bytes()) }).to_string().into_bytes()
}
/// The identity a binding proves for `remote_static` on this network; Err names the reason.
pub fn check_binding(payload: &[u8], root: &str, remote_static: &[u8]) -> Result<String, &'static str> {
    if payload.is_empty() { return Err("no-binding"); }
    if payload.len() > BINDING_MAX { return Err("binding-too-large"); }
    let v: Value = serde_json::from_slice(payload).map_err(|_| "binding-malformed")?;
    let o = v.as_object().ok_or("binding-malformed")?;
    if o.len() != 2 { return Err("binding-malformed"); }
    let (id, sig) = match (o.get("id").and_then(|x| x.as_str()), o.get("sig").and_then(|x| x.as_str())) { (Some(a), Some(b)) => (a, b), _ => return Err("binding-malformed") };
    if !is_address(id) { return Err("binding-malformed"); }
    if remote_static.len() != 32 { return Err("no-static-key"); }
    if !sig_valid(id, sig, binding_text(root, remote_static).as_bytes()) { return Err("binding-signature"); }
    Ok(id.to_string())
}

// ---------------------------------------------------------------- local keys
/// this node's Noise static key and its binding
pub struct Local { secret: [u8; 32], pub public: [u8; 32], pub root: String, pub binding: Vec<u8>, pub id: String }
impl Local {
    pub fn new(identity: &Identity, secret: [u8; 32], root: &str) -> Local {
        let public = x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(secret)).to_bytes();
        Local { secret, public, root: root.to_string(), binding: make_binding(identity, root, &public), id: identity.address.clone() }
    }
}
/// noise-key.json { "secret": hex }: read, or created with a fresh key. Like kimlik.json it is never printed.
pub fn load_or_create_key(path: Option<&Path>) -> Result<[u8; 32], String> {
    let Some(p) = path else { return Ok(random32()) };
    if p.exists() {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(p).map_err(|e| e.to_string())?).map_err(|_| "noise-key.json is broken".to_string())?;
        return v["secret"].as_str().and_then(|h| hex::decode(h).ok()).and_then(|b| b.try_into().ok()).ok_or_else(|| "noise-key.json is broken".to_string());
    }
    let k = random32();
    crate::chain_file::create(p, json!({ "secret": hex::encode(k) }).to_string().as_bytes()).map_err(|e| e.to_string())?;
    Ok(k)
}

// ---------------------------------------------------------------- handshake and channel
/// what the handshake proved about the other side
#[derive(Clone, Debug, PartialEq)]
pub struct Peer { pub id: String, pub static_key: [u8; 32], pub handshake_hash: Vec<u8> }
pub struct Channel { t: snow::TransportState, sent: u64, received: u64 }

fn builder<'a>(local: &'a Local, prologue_: &'a [u8]) -> Result<snow::Builder<'a>, &'static str> {
    let params: snow::params::NoiseParams = PATTERN.parse().map_err(|_| "params")?;
    snow::Builder::new(params).local_private_key(&local.secret).map_err(|_| "key")?.prologue(prologue_).map_err(|_| "prologue")
}
fn finish(hs: snow::HandshakeState, payload: &[u8], root: &str) -> Result<(Channel, Peer), &'static str> {
    let remote: [u8; 32] = hs.get_remote_static().and_then(|k| k.try_into().ok()).ok_or("no-static-key")?;
    let id = check_binding(payload, root, &remote)?;
    let hash = hs.get_handshake_hash().to_vec();
    let t = hs.into_transport_mode().map_err(|_| "transport")?;
    Ok((Channel { t, sent: 0, received: 0 }, Peer { id, static_key: remote, handshake_hash: hash }))
}
fn hs_read<R: Read>(r: &mut R, deadline: Instant) -> Result<Vec<u8>, &'static str> {
    let m = read_frame(r, HANDSHAKE_MAX_MSG).map_err(|e| if e.kind() == io::ErrorKind::InvalidData { "handshake-message-too-large" } else { "handshake-io" })?;
    if Instant::now() > deadline { return Err("handshake-timeout"); }
    Ok(m)
}
/// Initiator side of XX. The caller sets the socket timeouts; `deadline` bounds the whole handshake.
pub fn initiate<S: Read + Write>(s: &mut S, local: &Local) -> Result<(Channel, Peer), &'static str> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let p = prologue(&local.root);
    let mut hs = builder(local, &p)?.build_initiator().map_err(|_| "build")?;
    let mut buf = vec![0u8; HANDSHAKE_MAX_MSG];
    let n = hs.write_message(&[], &mut buf).map_err(|_| "handshake")?;                 // -> e
    write_frame(s, &buf[..n]).map_err(|_| "handshake-io")?;
    let m = hs_read(s, deadline)?;                                                       // <- e, ee, s, es + binding
    let mut payload = vec![0u8; HANDSHAKE_MAX_MSG];
    let k = hs.read_message(&m, &mut payload).map_err(|_| "handshake-decrypt")?;
    let theirs = payload[..k].to_vec();
    let n = hs.write_message(&local.binding, &mut buf).map_err(|_| "handshake")?;       // -> s, se + binding
    // check theirs before sending ours: a responder with a bad binding learns nothing about us
    let remote: [u8; 32] = hs.get_remote_static().and_then(|k| k.try_into().ok()).ok_or("no-static-key")?;
    check_binding(&theirs, &local.root, &remote)?;
    write_frame(s, &buf[..n]).map_err(|_| "handshake-io")?;
    finish(hs, &theirs, &local.root)
}
/// Responder side of XX.
pub fn respond<S: Read + Write>(s: &mut S, local: &Local) -> Result<(Channel, Peer), &'static str> {
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let p = prologue(&local.root);
    let mut hs = builder(local, &p)?.build_responder().map_err(|_| "build")?;
    let mut buf = vec![0u8; HANDSHAKE_MAX_MSG];
    let mut payload = vec![0u8; HANDSHAKE_MAX_MSG];
    let m = hs_read(s, deadline)?;                                                       // <- e
    let k = hs.read_message(&m, &mut payload).map_err(|_| "handshake-decrypt")?;
    if k != 0 { return Err("handshake-payload"); }
    let n = hs.write_message(&local.binding, &mut buf).map_err(|_| "handshake")?;       // -> e, ee, s, es + binding
    write_frame(s, &buf[..n]).map_err(|_| "handshake-io")?;
    let m = hs_read(s, deadline)?;                                                       // <- s, se + binding
    let k = hs.read_message(&m, &mut payload).map_err(|_| "handshake-decrypt")?;
    let theirs = payload[..k].to_vec();
    finish(hs, &theirs, &local.root)
}
impl Channel {
    pub fn send_frame<W: Write>(&mut self, w: &mut W, plain: &[u8]) -> io::Result<()> {
        if plain.len() > MAX_PLAIN { return Err(bad("plaintext too large for one frame")); }
        let mut c = vec![0u8; plain.len() + 16];
        let n = self.t.write_message(plain, &mut c).map_err(|_| bad("encrypt"))?;
        write_frame(w, &c[..n])?;
        self.sent += 1;
        if self.sent % REKEY_EVERY == 0 { self.t.rekey_outgoing(); }
        Ok(())
    }
    pub fn recv_frame<R: Read>(&mut self, r: &mut R) -> io::Result<Vec<u8>> {
        let c = read_frame(r, MAX_FRAME)?;
        if c.len() < 16 { return Err(bad("frame shorter than a tag")); }
        let mut p = vec![0u8; c.len()];
        let n = self.t.read_message(&c, &mut p).map_err(|_| bad("decrypt"))?;
        p.truncate(n);
        self.received += 1;
        if self.received % REKEY_EVERY == 0 { self.t.rekey_incoming(); }
        Ok(p)
    }
    /// a whole message: data frames, then an empty frame
    pub fn send_message<W: Write>(&mut self, w: &mut W, data: &[u8]) -> io::Result<()> {
        for chunk in data.chunks(MAX_PLAIN) { self.send_frame(w, chunk)?; }
        self.send_frame(w, &[])?;
        w.flush()
    }
    /// a whole message of at most `max` bytes; `deadline` bounds the time
    pub fn recv_message<R: Read>(&mut self, r: &mut R, max: usize, deadline: Instant) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            if Instant::now() > deadline { return Err(io::Error::new(io::ErrorKind::TimedOut, "message deadline")); }
            let f = self.recv_frame(r)?;
            if f.is_empty() { return Ok(out); }
            if out.len() + f.len() > max { return Err(bad("message over the limit")); }
            out.extend_from_slice(&f);
        }
    }
    pub fn frames(&self) -> (u64, u64) { (self.sent, self.received) }
}

// ---------------------------------------------------------------- policy: pins, downgrade rules
/// how the peer answered the upgrade
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer { Upgraded, OldPeer, Failed }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinState { None, Same, OtherIdentity, ChangedKey }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Encrypted, Plain, Refuse(&'static str) }
/// The downgrade rules (NOISE-DESIGN.md section 5). A broken handshake never falls back to plain.
pub fn decide(mode: Mode, answer: Answer, pin: PinState) -> Action {
    match answer {
        Answer::Failed => Action::Refuse("handshake-failed"),
        Answer::Upgraded => match pin {
            PinState::None | PinState::Same => Action::Encrypted,
            PinState::OtherIdentity => Action::Refuse("identity-mismatch"),
            PinState::ChangedKey => Action::Refuse("static-key-changed"),
        },
        Answer::OldPeer => match (mode, pin) {
            (Mode::Off, _) => Action::Plain,
            (Mode::Require, PinState::None) => Action::Refuse("plain-peer"),
            (Mode::Prefer, PinState::None) => Action::Plain,
            (_, _) => Action::Refuse("downgrade"),          // it spoke Noise before, so it is not an old node; it stays in the peer list
        },
    }
}
/// What to try first for a URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan { Plain, Noise }

#[derive(Clone, Debug, PartialEq)]
struct Pin { id: String, seen: i64 }
#[derive(Clone, Debug, PartialEq)]
struct KeyPin { key: String, seen: i64 }
/// Pins (URL -> identity, identity -> static key) with their last contact, kept across restarts; and, in memory, the URLs
/// known to be plain peers.
#[derive(Default, Debug)]
pub struct PinStore { urls: BTreeMap<String, Pin>, keys: BTreeMap<String, KeyPin>, plain_until: HashMap<String, i64>, refused_plain: HashMap<String, i64>, path: Option<PathBuf> }
/// One key for one host and port, in whatever letters they are written: an answer to another spelling is held to the same pin
fn pin_key(url: &str) -> String { format!("http://{}", crate::names::server(url)) }
impl PinStore {
    pub fn new(path: Option<PathBuf>) -> PinStore { PinStore { path, ..Default::default() } }
    /// peer-ids.json; a broken file is ignored (Err says so), never trusted in part
    pub fn load(path: Option<PathBuf>, now: i64) -> (PinStore, Option<String>) {
        let mut s = PinStore::new(path.clone());
        let Some(p) = path else { return (s, None) };
        let Ok(text) = std::fs::read_to_string(&p) else { return (s, None) };
        let parsed = (|| -> Option<()> {
            let v: Value = serde_json::from_str(&text).ok()?;
            let mut urls = BTreeMap::new();
            for (u, x) in v["pins"].as_object()? { let id = x["id"].as_str().filter(|a| is_address(a))?.to_string(); let pin = Pin { id, seen: x["seen"].as_i64()? };
                // two spellings from an older file: the later contact
                let k = pin_key(u);
                if urls.get(&k).map_or(true, |x: &Pin| x.seen < pin.seen) { urls.insert(k, pin); } }
            let mut keys = BTreeMap::new();
            for (id, x) in v["keys"].as_object()? { let k = x["key"].as_str().filter(|k| k.len() == 64 && hex::decode(k).is_ok())?.to_string(); if !is_address(id) { return None; } keys.insert(id.clone(), KeyPin { key: k, seen: x["seen"].as_i64()? }); }
            s.urls = urls; s.keys = keys; Some(())
        })();
        if parsed.is_none() { return (PinStore::new(Some(p.clone())), Some(format!("peer-ids.json is broken and was ignored: {}", p.display()))); }
        s.prune(now);
        (s, None)
    }
    pub fn save(&self) -> bool {
        let Some(p) = &self.path else { return true };
        let pins: serde_json::Map<String, Value> = self.urls.iter().map(|(u, x)| (u.clone(), json!({ "id": x.id, "seen": x.seen }))).collect();
        let keys: serde_json::Map<String, Value> = self.keys.iter().map(|(i, x)| (i.clone(), json!({ "key": x.key, "seen": x.seen }))).collect();
        crate::chain_file::replace(p, json!({ "pins": pins, "keys": keys }).to_string().as_bytes()).is_ok()
    }
    pub fn prune(&mut self, now: i64) {
        self.urls.retain(|_, x| now - x.seen <= PIN_EXPIRY_MS);
        self.keys.retain(|_, x| now - x.seen <= PIN_EXPIRY_MS);
    }
    pub fn pinned(&self, url: &str, now: i64) -> bool { self.urls.get(&pin_key(url)).map(|x| now - x.seen <= PIN_EXPIRY_MS).unwrap_or(false) }
    pub fn pinned_id(&self, url: &str) -> Option<&str> { self.urls.get(&pin_key(url)).map(|x| x.id.as_str()) }
    pub fn pin_state(&self, url: &str, id: &str, key: &[u8; 32], now: i64) -> PinState {
        if let Some(k) = self.keys.get(id).filter(|k| now - k.seen <= PIN_EXPIRY_MS) { if k.key != hex::encode(key) { return PinState::ChangedKey; } }
        match self.urls.get(&pin_key(url)).filter(|x| now - x.seen <= PIN_EXPIRY_MS) { None => PinState::None, Some(x) if x.id == id => PinState::Same, Some(_) => PinState::OtherIdentity }
    }
    /// pins an explicit `id@URL` given by the operator (no static key yet: the first handshake records it)
    pub fn pin_explicit(&mut self, url: &str, id: &str, now: i64) { self.urls.insert(pin_key(url), Pin { id: id.to_string(), seen: now }); }
    pub fn forget(&mut self, url: &str) { self.urls.remove(&pin_key(url)); }
    /// a successful handshake: pins URL -> identity and identity -> key; true if anything new was learned
    pub fn record(&mut self, url: &str, id: &str, key: &[u8; 32], now: i64) -> bool {
        let new = self.urls.get(&pin_key(url)).map(|x| x.id != id).unwrap_or(true) || self.keys.get(id).map(|k| k.key != hex::encode(key)).unwrap_or(true);
        self.urls.insert(pin_key(url), Pin { id: id.to_string(), seen: now });
        self.keys.insert(id.to_string(), KeyPin { key: hex::encode(key), seen: now });
        self.plain_until.remove(&pin_key(url));
        self.refused_plain.remove(&pin_key(url));
        new
    }
    pub fn plan(&self, url: &str, mode: Mode, now: i64) -> Plan {
        match mode {
            Mode::Off => Plan::Plain,
            Mode::Require => Plan::Noise,
            Mode::Prefer => if self.plain_until.get(&pin_key(url)).map(|&t| t > now).unwrap_or(false) && !self.pinned(url, now) { Plan::Plain } else { Plan::Noise },
        }
    }
    /// the peer answered like an old node: the action, with its side effects (plain memory, refused list)
    pub fn on_old_peer(&mut self, url: &str, mode: Mode, now: i64) -> Action {
        let pin = if self.pinned(url, now) { PinState::Same } else { PinState::None };
        let a = decide(mode, Answer::OldPeer, pin);
        match a {
            Action::Plain => { self.plain_until.insert(pin_key(url), now + PLAIN_RETRY_MS); }
            Action::Refuse("plain-peer") => { self.refused_plain.insert(pin_key(url), now); }
            _ => {}
        }
        a
    }
    /// URLs refused as plain peers under "require" (the node drops them from its peer list)
    pub fn refused_plain(&self) -> Vec<String> { self.refused_plain.keys().cloned().collect() }
}

// ---------------------------------------------------------------- node context and the client side
pub struct Context { pub mode: Mode, pub local: Local, pub pins: Mutex<PinStore>, pub names: crate::names::Names, pub name: String, pub encrypted: AtomicU64, pub plain: AtomicU64, pub refused: AtomicU64 }
static CONTEXT: OnceLock<Context> = OnceLock::new();
pub fn install(c: Context) -> bool { CONTEXT.set(c).is_ok() }
pub fn context() -> Option<&'static Context> { CONTEXT.get() }
impl Context {
    pub fn log(&self, m: &str) { println!("{} {} {}", clock_text(), self.name, m); }
    pub fn status(&self) -> Value {
        json!({ "mode": self.mode.as_str(), "encrypted": self.encrypted.load(Ordering::Relaxed), "plain": self.plain.load(Ordering::Relaxed), "refused": self.refused.load(Ordering::Relaxed) })
    }
}
pub enum Outcome { Response(Vec<u8>), Plain, Refused }
/// A socket with one end for everything that is read from it and written to it. The socket's own timeout bounds a single read only: a peer that sends one
/// byte just before each of them runs out would hold an exchange open for hours, and with it the thread that waits. Here the timeout of every read and
/// write is cut to the time that is left, and at the end nothing more is read or written.
pub struct Timed { s: TcpStream, step: Duration, until: Instant, read: Option<Duration>, write: Option<Duration> }
impl Timed {
    /// at most `step` for one read or write, and all of them over by `until`
    pub fn new(s: TcpStream, step: Duration, until: Instant) -> Timed { Timed { s, step, until, read: None, write: None } }
    /// the next part of the exchange, with a step and an end of its own
    pub fn limit(&mut self, step: Duration, until: Instant) { self.step = step; self.until = until; }
    /// the socket, with the timeouts of its last read and write
    pub fn into_inner(self) -> TcpStream { self.s }
    fn left(&self) -> io::Result<Duration> {
        match self.until.checked_duration_since(Instant::now()).map(|l| l.min(self.step)) { Some(l) if !l.is_zero() => Ok(l), _ => Err(io::Error::new(io::ErrorKind::TimedOut, "the time for this exchange is over")) }
    }
}
impl Read for Timed {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let l = self.left()?;
        if self.read != Some(l) { self.s.set_read_timeout(Some(l))?; self.read = Some(l); }
        self.s.read(b)
    }
}
/// So much is given to the system at once: what the slowest line takes in one second. Windows takes a write of any size as a whole, whether the other side
/// reads or not: the answer would lie in the memory of the system for as long as a slow reader likes, and no end would apply to it. And once its buffer is
/// full, it returns only when the whole piece has gone out, so a piece must need less than the shortest step we use (2 s, when a block is passed on)
const PIECE: usize = SLOWEST_LINE as usize;
impl Write for Timed {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let l = self.left()?;
        if self.write != Some(l) { self.s.set_write_timeout(Some(l))?; self.write = Some(l); }
        self.s.write(&b[..b.len().min(PIECE)])
    }
    fn flush(&mut self) -> io::Result<()> { self.s.flush() }
}
/// The slowest line over which something large is still sent to its end, in bytes a second: the time for sending grows with the size. It is the end
/// that grows; one write still has to move something within its step. It holds for the sending only: when the last piece is with the system, the time for
/// the answer begins, and what the system still holds has to go out within that time
pub const SLOWEST_LINE: u64 = 8 * 1024;
/// How long sending `bytes` may take at most, beyond `least`
pub fn time_to_send(bytes: usize, least: Duration) -> Duration { least + Duration::from_secs(bytes as u64 / SLOWEST_LINE) }
/// the upgrade request a node sends
pub fn upgrade_request(host: &str) -> String { format!("GET /p2p HTTP/1.1\r\nHost: {}\r\nConnection: Upgrade\r\nUpgrade: {}\r\n\r\n", host, UPGRADE) }
pub const UPGRADE_RESPONSE: &str = "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: jj-noise/1\r\n\r\n";
/// How a response head answers an upgrade: 101 with our Upgrade token, an old node (404 on its main port, 403 on its public port:
/// it does not know /p2p), or a failure. Any other code says nothing about the age of the node: 429 is a node whose connection limit
/// is reached, 503 one that is still opening.
pub fn classify_upgrade_answer(head: &str) -> Answer {
    let mut lines = head.lines();
    let status: u16 = lines.next().and_then(|l| l.split_whitespace().nth(1)).and_then(|c| c.parse().ok()).unwrap_or(0);
    if status == 101 {
        let up = head.lines().skip(1).any(|l| l.split_once(':').map(|(a, v)| a.trim().eq_ignore_ascii_case("upgrade") && v.trim().eq_ignore_ascii_case(UPGRADE)).unwrap_or(false));
        return if up { Answer::Upgraded } else { Answer::Failed };
    }
    if status == 404 || status == 403 { Answer::OldPeer } else { Answer::Failed }
}
/// Sends one HTTP request to `url` (http://host:port) over Noise. Plain: the peer is an old node and the rules allow plain HTTP
/// (the caller then sends it in plain); Refused: nothing may be sent to it now (logged and counted).
/// Time: `duration` to connect; the upgrade answer HANDSHAKE_TIMEOUT and then the handshake HANDSHAKE_TIMEOUT; sending twice `duration` (more for a large
/// request); the answer twice `duration`. Each is an end for the whole part (`Timed`), not for one read; one read has `duration`, 5 s at most before the request.
pub fn request(ctx: &Context, address: &SocketAddr, host: &str, url: &str, request_: &[u8], duration: Duration) -> Outcome { request_until(ctx, address, host, url, request_, duration, None) }
/// `whole`: the end of everything together. Without one each part has its own, and a peer that needs most of each takes far longer than `duration`
pub fn request_until(ctx: &Context, address: &SocketAddr, host: &str, url: &str, request_: &[u8], duration: Duration, whole: Option<Instant>) -> Outcome {
    let within = |d: Duration| { let end = Instant::now() + d; whole.map_or(end, |w| w.min(end)) };
    let refuse = |why: &str| { ctx.refused.fetch_add(1, Ordering::Relaxed); ctx.log(&format!("P2P REFUSED {} ({})", url, why)); Outcome::Refused };
    let Ok(s) = TcpStream::connect_timeout(address, within(duration).saturating_duration_since(Instant::now())) else { return Outcome::Refused };
    let mut s = Timed::new(s, duration.min(HANDSHAKE_TIMEOUT), within(HANDSHAKE_TIMEOUT));
    if s.write_all(upgrade_request(host).as_bytes()).is_err() { return Outcome::Refused; }
    // the answer head, byte by byte up to its blank line (no Noise byte may be consumed), at most 4 KB
    let mut head = Vec::new();
    let mut one = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 4096 { return refuse("answer head too large"); }
        match s.read(&mut one) { Ok(1) => head.push(one[0]), _ => break }
    }
    let answer = if head.ends_with(b"\r\n\r\n") { classify_upgrade_answer(&String::from_utf8_lossy(&head)) } else { Answer::Failed };
    let now = now_ms();
    match answer {
        Answer::OldPeer => {
            let a = ctx.pins.lock().unwrap().on_old_peer(url, ctx.mode, now);
            match a { Action::Plain => { ctx.plain.fetch_add(1, Ordering::Relaxed); Outcome::Plain } Action::Refuse("downgrade") => refuse("P2P DOWNGRADE REFUSED: a pinned peer answered like an old node"), Action::Refuse(w) => refuse(w), Action::Encrypted => Outcome::Refused }
        }
        Answer::Failed => if head.is_empty() { Outcome::Refused } else { refuse("bad upgrade answer") },
        Answer::Upgraded => {
            s.limit(duration.min(HANDSHAKE_TIMEOUT), within(HANDSHAKE_TIMEOUT));
            let (mut ch, peer) = match initiate(&mut s, &ctx.local) { Ok(x) => x, Err(e) => return refuse(e) };
            {
                let mut pins = ctx.pins.lock().unwrap();
                match decide(ctx.mode, Answer::Upgraded, pins.pin_state(url, &peer.id, &peer.static_key, now)) {
                    Action::Encrypted => { if pins.record(url, &peer.id, &peer.static_key, now) { pins.save(); } }
                    Action::Refuse(w) => { drop(pins); return refuse(w); }
                    Action::Plain => return Outcome::Refused,
                }
            }
            s.limit(duration, within(time_to_send(request_.len(), duration * 2)));
            if ch.send_message(&mut s, request_).is_err() { return Outcome::Refused; }
            let end = within(duration * 2);
            s.limit(duration, end);
            match ch.recv_message(&mut s, RESPONSE_LIMIT, end) {
                Ok(r) => { ctx.encrypted.fetch_add(1, Ordering::Relaxed); Outcome::Response(r) }
                Err(_) => Outcome::Refused,
            }
        }
    }
}

/// An in-memory duplex: reads a request, collects the response (the server side runs the plain HTTP handler on it).
pub struct Duplex { input: io::Cursor<Vec<u8>>, pub output: Vec<u8> }
impl Duplex { pub fn new(input: Vec<u8>) -> Duplex { Duplex { input: io::Cursor::new(input), output: Vec::new() } } }
impl Read for Duplex { fn read(&mut self, b: &mut [u8]) -> io::Result<usize> { self.input.read(b) } }
impl Write for Duplex { fn write(&mut self, b: &[u8]) -> io::Result<usize> { self.output.extend_from_slice(b); Ok(b.len()) } fn flush(&mut self) -> io::Result<()> { Ok(()) } }

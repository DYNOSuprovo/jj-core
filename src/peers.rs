//! Peer selection against eclipse attacks (design gap 3e; ideas from Bitcoin Core's address manager, simplified). No consensus effect.
//!
//!   outgoing : peers this node chose (--peers, anchors, addresses read from a peer's /peers, seeds). At least `min_outgoing`
//!              (8) when that many are available, at most `max_outgoing`, and those found by the node come from distinct
//!              network groups: /16 for IPv4, /32 for IPv6. A loopback, private or link-local address is a group of its own
//!              (per address), so a test network on one machine is not squeezed into one group.
//!   incoming : peers that announced themselves to this node (POST with `kimden`). They are used like any peer (polled, sent
//!              blocks) but sit in their own `max_incoming` slots and never fill or block an outgoing slot, so an attacker who
//!              floods announcements cannot take over the peers this node picked.
//!   fixed    : the --peers given by the operator: always kept (never dropped for silence) and exempt from the group rule.
//!   anchors  : the last 2 outgoing peers that answered are saved (anchors.json in the data directory) and tried first on restart.
//!   seeds    : addresses from the rules (`seeds`), the list built into the program (`join`) and/or the --seeds option; as many as wanted.
//!              They are the fallback source whenever the node has fewer outgoing peers than `min_outgoing`.
//!   known    : outgoing peers that ever answered under the same rules (known-peers.json in the data directory, `Known`): the other fallback
//!              source, so that a network outlives its seeds. Announced addresses never get in, or a flood of them could.
//!   warnings : no new block for a long time; all outgoing peers in one group (shown in /status `peerWarnings` and logged).
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;

/// Peer selection settings (node options; see node.rs usage).
#[derive(Clone, Debug)]
pub struct PeerSettings {
    pub min_outgoing: usize,
    pub max_outgoing: usize,
    pub max_incoming: usize,
    /// one discovered outgoing peer per network group (--peer-groups 0 turns it off)
    pub groups: bool,
    /// a non-fixed peer that has not answered for this long is dropped (ms)
    pub drop_after_ms: i64,
}
impl Default for PeerSettings {
    fn default() -> Self { PeerSettings { min_outgoing: 8, max_outgoing: 16, max_incoming: 16, groups: true, drop_after_ms: 600_000 } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin { Outgoing, Incoming }

/// Network group of an address: "v4:a.b" (/16), "v6:xxxx:xxxx" (/32); a local, private or link-local address is its own group.
pub fn group_of_ip(ip: &IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            if a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || (o[0] == 100 && (o[1] & 0xC0) == 64) { format!("local:{}:{}", a, port) } else { format!("v4:{}.{}", o[0], o[1]) }
        }
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() { return group_of_ip(&IpAddr::V4(v4), port); }
            let s = a.segments();
            if a.is_loopback() || a.is_unspecified() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80 { format!("local:[{}]:{}", a, port) } else { format!("v6:{:x}:{:x}", s[0], s[1]) }
        }
    }
}
/// host and port of `http://host:port`. Only an IPv6 address stands in brackets, and they do not belong to the host
pub(crate) fn host_port(url: &str) -> Option<(String, u16)> {
    let server = url.strip_prefix("http://")?.split('/').next()?;
    let (host, port) = server.rsplit_once(':')?;
    let host = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        Some(inner) => {
            // of a link-local address: the number of the network card, `fe80::1%5`
            let (ip, zone) = match inner.split_once('%') { Some((ip, zone)) => (ip, Some(zone)), None => (inner, None) };
            ip.parse::<std::net::Ipv6Addr>().ok()?;
            if zone.map_or(false, |z| z.is_empty() || z.len() > 9 || !z.bytes().all(|c| c.is_ascii_digit())) { return None; }
            inner
        }
        None if host.contains(|c| c == '[' || c == ']') => return None,
        None => host,
    };
    Some((host.to_string(), port.parse().ok()?))
}
/// Group of a peer URL. An IP literal is grouped directly; `localhost` is local. Any other name is not looked up here
/// (`group_at`): it is its own group, `name:`, and no peer this node chose may have that one (`PeerSet::check`).
pub fn group_of(url: &str) -> String {
    let Some((host, port)) = host_port(url) else { return format!("bad:{}", url) };
    if let Ok(ip) = host.parse::<IpAddr>() { return group_of_ip(&ip, port); }
    if host.eq_ignore_ascii_case("localhost") { return format!("local:localhost:{}", port); }
    format!("name:{}:{}", host, port)
}
/// Group of a peer URL whose address is known already
pub fn group_at(url: &str, address: &SocketAddr) -> String {
    match host_port(url) { Some((host, port)) if host.eq_ignore_ascii_case("localhost") => format!("local:localhost:{}", port), _ => group_of_ip(&address.ip(), address.port()) }
}
fn no_address(group: &str) -> bool { group.starts_with("name:") || group.starts_with("bad:") }
/// The group to look at before the name is looked up: that of an address, and none ("") for a name, which may stand for another address than last time
pub fn group_before(url: &str) -> String { Some(group_of(url)).filter(|g| !no_address(g)).unwrap_or_default() }

/// So many merely announced addresses of one host are looked at in a round
pub const PER_HOST: usize = 2;
/// So many of the others are kept for the next round
pub const LEFT: usize = 100;
/// So many announcements are taken between two rounds
pub const ANNOUNCED: usize = 50;
/// An address that somebody announced, and the network group of the one who did (`group_of_ip`): anybody can write any address, but not come from everywhere
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Announced { pub url: String, pub by: String }
/// Takes an announcement into the list for the next round. When the list is full, the sender group with the most entries gives up its newest one for a newcomer
/// of a group that has fewer, so one network can not fill the list for the others. That is all it does: whoever is in the same network as a flood shares its
/// place, and senders in fifty networks still close the list
pub fn announce(list: &mut Vec<Announced>, new: Announced) {
    if list.contains(&new) { return; }
    if list.len() >= ANNOUNCED {
        let of = |by: &str| list.iter().filter(|a| a.by == by).count();
        let Some(most) = list.iter().map(|a| a.by.clone()).max_by_key(|by| of(by)) else { return };
        if of(&most) <= of(&new.by) + 1 { return; }
        let last = list.iter().rposition(|a| a.by == most).unwrap();
        list.remove(last);
    }
    list.push(new);
}
/// By turns: the first of every sender group, then the second of each, and so on. In each group chance decides (`chance(n)`: a number below n)
fn by_turns(mut all: Vec<Announced>, mut chance: impl FnMut(usize) -> usize) -> Vec<Announced> {
    for i in (1..all.len()).rev() { all.swap(i, chance(i + 1)); }
    let mut turn: HashMap<String, usize> = HashMap::new();
    let mut l: Vec<(usize, Announced)> = all.into_iter().map(|a| { let n = turn.entry(a.by.clone()).or_default(); *n += 1; (*n, a) }).collect();
    l.sort_by_key(|x| x.0);
    l.into_iter().map(|x| x.1).collect()
}
/// The addresses to look at in one round, each once, with the ways it could come in. Those that this node found come first, and one that is announced as well
/// stays one that was found: whoever announces an address must not be able to keep it out of the outgoing places. Of one host only the first `PER_HOST` that were
/// merely announced: that makes it harder to send this node to many ports of a third one. The host is taken as it is written, so somebody who has many names for one
/// machine is not held up by this. A test network on one machine is not squeezed. Second: those that have to wait for another round, `LEFT` at most; an
/// honest node may announce itself only once.
fn once_each(found: Vec<String>, announced: Vec<Announced>, good: impl Fn(&str) -> bool) -> (Vec<(String, Vec<Origin>)>, Vec<Announced>) {
    let (mut out, mut left): (Vec<(String, Vec<Origin>)>, Vec<Announced>) = Default::default();
    let mut at: HashMap<(String, u16), usize> = HashMap::new();
    let mut of_host: HashMap<String, usize> = HashMap::new();
    let local = |host: &str| host == "localhost" || host.parse::<IpAddr>().map_or(false, |ip| group_of_ip(&ip, 0).starts_with("local:"));
    for (url, by) in found.into_iter().map(|u| (u, None)).chain(announced.into_iter().map(|a| (a.url, Some(a.by)))) {
        let origin = if by.is_some() { Origin::Incoming } else { Origin::Outgoing };
        if !good(&url) { continue; }
        // the same address can be written in several ways
        let Some((host, port)) = host_port(&url) else { continue };
        let host = host.to_ascii_lowercase();
        match at.entry((host.clone(), port)) {
            std::collections::hash_map::Entry::Occupied(i) => { let l = &mut out[*i.get()].1; if !l.contains(&origin) { l.push(origin); } }
            std::collections::hash_map::Entry::Vacant(v) => {
                if origin == Origin::Incoming && !local(&host) { let n = of_host.entry(host).or_default(); if *n >= PER_HOST { if left.len() < LEFT { let a = Announced { url, by: by.unwrap_or_default() }; if !left.contains(&a) { left.push(a); } } continue; } *n += 1; }
                v.insert(out.len());
                out.push((url, vec![origin]));
            }
        }
    }
    (out, left)
}
/// The addresses of the next round (`once_each`). `waiting`: those left over from the last one; they come in again, with the newly announced ones, and it then holds
/// those that have to wait now. `known`: is it a peer already? Those announced are taken by turns of their senders, so that whoever sends many of one host, or
/// many hosts, holds up himself and not the others; `chance(n)`: a number below n, for the order of the addresses of one sender
pub fn next_round(found: Vec<String>, announced: Vec<Announced>, waiting: &mut Vec<Announced>, known: impl Fn(&str) -> bool, chance: impl FnMut(usize) -> usize, good: impl Fn(&str) -> bool) -> Vec<(String, Vec<Origin>)> {
    let all: Vec<Announced> = announced.into_iter().chain(waiting.drain(..)).filter(|a| !known(&a.url)).collect();
    let (now, later) = once_each(found, by_turns(all, chance), good);
    *waiting = later;
    now
}

#[derive(Clone, Debug)]
pub struct Entry { pub url: String, pub origin: Origin, pub group: String, pub added_ms: i64, pub last_ok_ms: Option<i64> }

/// The peer set: outgoing and incoming peers with their groups. `all()` is the list the node polls and sends to.
#[derive(Clone, Debug, Default)]
pub struct PeerSet {
    pub entries: Vec<Entry>, pub fixed: HashSet<String>, pub settings: PeerSettings,
    /// addresses that served blocks of an ignored branch: not admitted again until a restart; at most REFUSED_PEERS, oldest out
    pub refused: VecDeque<String>,
    /// a peer taken in by its name keeps the address it was judged by until it leaves (names.rs)
    pub names: crate::names::Names,
}
pub const REFUSED_PEERS: usize = 256;
const QUIET_MS: i64 = 120_000;
/// The same host and port, in whatever letters: a name announced in capitals is no second peer
pub fn same(a: &str, b: &str) -> bool { a == b || crate::names::server(a) == crate::names::server(b) }
/// The saved anchors to begin with: those with an address, and those given by a name, which have to be looked up first
pub fn split_anchors(saved: Vec<String>, not: impl Fn(&str) -> bool) -> (Vec<String>, Vec<String>) { saved.into_iter().filter(|a| !not(a)).partition(|a| !group_before(a).is_empty()) }
impl PeerSet {
    /// `names`: those that every request to a peer uses
    pub fn new(settings: PeerSettings, names: crate::names::Names) -> Self { PeerSet { entries: Vec::new(), fixed: HashSet::new(), settings, refused: VecDeque::new(), names } }
    /// operator-given peers (--peers): outgoing, kept, exempt from the group rule and the outgoing limit
    pub fn add_fixed(&mut self, url: &str, group: String, now_ms: i64) {
        if self.contains(url) { return; }
        self.fixed.insert(url.to_string());
        self.entries.push(Entry { url: url.to_string(), origin: Origin::Outgoing, group, added_ms: now_ms, last_ok_ms: None });
    }
    /// a saved anchor: nobody has asked it yet, so it counts as silent until it answers
    pub fn add_anchor(&mut self, url: &str, group: String, now_ms: i64) {
        if self.admit(url, Origin::Outgoing, group, now_ms).is_ok() { if let Some(e) = self.entries.last_mut() { e.last_ok_ms = None; } }
    }
    pub fn contains(&self, url: &str) -> bool { self.entries.iter().any(|e| same(&e.url, url)) }
    pub fn all(&self) -> Vec<String> { self.entries.iter().map(|e| e.url.clone()).collect() }
    pub fn outgoing(&self) -> Vec<&Entry> { self.entries.iter().filter(|e| e.origin == Origin::Outgoing).collect() }
    pub fn incoming(&self) -> Vec<&Entry> { self.entries.iter().filter(|e| e.origin == Origin::Incoming).collect() }
    /// Could `url` (in `group`) be admitted with this origin? Err names the reason. One that announced itself can still become a chosen one, by the
    /// same rules as any other address: else whoever is announced to first would never remember that peer (`Known`), nor count it as outgoing.
    pub fn check(&self, url: &str, origin: Origin, group: &str) -> Result<(), &'static str> {
        if self.entries.iter().any(|e| same(&e.url, url) && (e.origin == Origin::Outgoing || origin == Origin::Incoming)) { return Err("known"); }
        if self.refused.iter().any(|u| same(u, url)) { return Err("refused"); }
        match origin {
            Origin::Incoming => if self.incoming().len() >= self.settings.max_incoming { return Err("incoming-full") },
            Origin::Outgoing => {
                // which group it is in is not known, so the group rule could not hold
                if no_address(group) { return Err("no-address"); }
                let found = self.outgoing().iter().filter(|e| !self.fixed.contains(&e.url)).count();
                if found >= self.settings.max_outgoing { return Err("outgoing-full"); }
                if self.settings.groups && self.outgoing().iter().any(|e| e.group == group) { return Err("same-group"); }
            }
        }
        Ok(())
    }
    /// the first of `origins` with which it could be admitted
    pub fn place(&self, url: &str, origins: &[Origin], group: &str) -> Option<Origin> { origins.iter().copied().find(|o| self.check(url, *o, group).is_ok()) }
    pub fn admit(&mut self, url: &str, origin: Origin, group: String, now_ms: i64) -> Result<(), &'static str> {
        self.check(url, origin, &group)?;
        self.entries.retain(|e| !same(&e.url, url));          // it was incoming until now
        self.entries.push(Entry { url: url.to_string(), origin, group, added_ms: now_ms, last_ok_ms: Some(now_ms) });
        Ok(())
    }
    /// `admit` for a peer that was asked at `address`: its group is that of the address, and as long as it is a peer it is reached there and nowhere else. If its
    /// name has moved to another address, it falls silent and leaves (`quiet`), and is judged anew
    pub fn admit_at(&mut self, url: &str, origins: &[Origin], address: SocketAddr, now_ms: i64) -> Result<(), &'static str> {
        let group = group_at(url, &address);
        let origin = self.place(url, origins, &group).ok_or("no-place")?;
        self.admit(url, origin, group, now_ms)?;
        self.names.pin(url, address);
        Ok(())
    }
    /// The operator's own peers that are given by a name. They are not pinned: they never leave, so a new address must be able to reach them, and their group
    /// follows it (`set_group`)
    pub fn fixed_named(&self) -> Vec<String> { self.fixed.iter().filter(|u| group_before(u).is_empty()).cloned().collect() }
    /// Those held to an address that have not answered for two minutes: their names may have moved
    pub fn quiet(&self, now_ms: i64) -> Vec<(String, Origin, SocketAddr)> {
        self.entries.iter().filter(|e| !self.fixed.contains(&e.url) && group_before(&e.url).is_empty() && now_ms - e.last_ok_ms.unwrap_or(e.added_ms) >= QUIET_MS)
            .filter_map(|e| Some((e.url.clone(), e.origin, self.names.pinned(&e.url)?))).collect()
    }
    pub fn set_group(&mut self, url: &str, group: String) { if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) { e.group = group; } }
    pub fn remove(&mut self, url: &str) { self.entries.retain(|e| !same(&e.url, url)); self.fixed.retain(|u| !same(u, url)); self.names.unpin(url); }
    /// `urls` in the order in which this node trusts them to say something true: the operator's --peers, then peers it chose itself, then peers
    /// that announced themselves; those not in the set are left out
    pub fn by_trust(&self, urls: &[String]) -> Vec<String> {
        let rank = |e: &Entry| if self.fixed.contains(&e.url) { 0 } else if e.origin == Origin::Outgoing { 1 } else { 2 };
        let mut l: Vec<&Entry> = self.entries.iter().filter(|e| urls.contains(&e.url)).collect();
        l.sort_by_key(|e| rank(e));
        l.into_iter().map(|e| e.url.clone()).collect()
    }
    /// removes a peer (also a fixed one) and does not admit its address again
    pub fn refuse(&mut self, url: &str) {
        self.remove(url);
        if self.refused.iter().any(|u| u == url) { return; }
        self.refused.push_back(url.to_string());
        if self.refused.len() > REFUSED_PEERS { self.refused.pop_front(); }
    }
    pub fn mark_ok(&mut self, url: &str, now_ms: i64) { if let Some(e) = self.entries.iter_mut().find(|e| e.url == url) { e.last_ok_ms = Some(now_ms); } }
    /// non-fixed peers silent for longer than drop_after_ms (since their last answer, or since they were added)
    pub fn silent(&self, now_ms: i64) -> Vec<String> {
        self.entries.iter().filter(|e| !self.fixed.contains(&e.url) && now_ms - e.last_ok_ms.unwrap_or(e.added_ms) > self.settings.drop_after_ms).map(|e| e.url.clone()).collect()
    }
    pub fn needs_outgoing(&self) -> bool { self.outgoing().len() < self.settings.min_outgoing }
    /// Seeds to try now: only while outgoing peers are too few; those that are not outgoing peers yet, in the given order. One that announced itself is tried
    pub fn seed_fallback(&self, seeds: &[String]) -> Vec<String> {
        if !self.needs_outgoing() { return Vec::new(); }
        seeds.iter().filter(|s| !self.outgoing().iter().any(|e| e.url == **s)).cloned().collect()
    }
    /// the outgoing peers to keep as anchors: the `n` that answered most recently
    pub fn anchors(&self, n: usize) -> Vec<String> {
        let mut l: Vec<(&i64, &String)> = self.outgoing().into_iter().filter_map(|e| e.last_ok_ms.as_ref().map(|t| (t, &e.url))).collect();
        l.sort_by(|a, b| b.0.cmp(a.0).then(a.1.cmp(b.1)));
        l.into_iter().take(n).map(|(_, u)| u.clone()).collect()
    }
    /// warnings for /status and the log
    pub fn warnings(&self, since_last_block_ms: Option<i64>, stall_ms: i64) -> Vec<String> {
        let mut w = Vec::new();
        if let Some(s) = since_last_block_ms.filter(|&s| s > stall_ms) { w.push(format!("no new block for {} s", s / 1000)); }
        let out = self.outgoing();
        let groups: HashSet<&str> = out.iter().map(|e| e.group.as_str()).collect();
        if out.len() >= 2 && groups.len() == 1 { w.push(format!("all {} outgoing peers are in one network group ({})", out.len(), out[0].group)); }
        w
    }
}

/// Seed list: the rules' `seeds` array and the --seeds option (comma-separated), valid http://host:port addresses, no duplicates.
pub fn seed_list(rules: &serde_json::Value, option: Option<&str>) -> Vec<String> {
    let from_rules = rules.get("seeds").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for s in from_rules.iter().filter_map(|v| v.as_str().map(String::from)).chain(option.unwrap_or("").split(',').map(|s| s.trim().trim_end_matches('/').to_string())) {
        if host_port(&s).is_some() && !out.contains(&s) { out.push(s); }
    }
    out
}

/// anchors.json: a JSON array of peer URLs (at most 2 used)
pub fn load_anchors(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok()).unwrap_or_default().into_iter().filter(|u| host_port(u).is_some()).take(2).collect()
}
pub fn save_anchors(path: &Path, anchors: &[String]) -> bool {
    std::fs::write(path, serde_json::to_string(anchors).unwrap_or_else(|_| "[]".into())).is_ok()
}

/// At most this many addresses are remembered, and this many of one network group
pub const KNOWN_PEERS: usize = 256;
pub const KNOWN_PER_GROUP: usize = 4;
/// Forgotten when it has not answered for this long
pub const KNOWN_FOR_MS: i64 = 30 * 86_400_000;
/// Only one that has been silent for this long makes room for a new one: whoever finds many addresses pushes out nobody who is there
pub const KNOWN_FIRM_MS: i64 = 3 * 86_400_000;
/// How many are asked in one round of the discovery, and for how many rounds one that did not answer is left alone (10 rounds: 5 minutes)
pub const KNOWN_PER_ROUND: usize = 5;
pub const KNOWN_PAUSE_ROUNDS: i64 = 10;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownPeer { pub url: String, pub group: String, pub last_ms: i64, tried_ms: i64 }
/// The peers this node remembers. Only addresses; what they say is checked again each time, like everything a peer says.
#[derive(Clone, Debug, Default)]
pub struct Known { pub peers: Vec<KnownPeer> }
impl Known {
    /// `peers`: address, group and time of the last answer of the outgoing peers. True: worth writing down
    pub fn learn(&mut self, peers: &[(String, String, i64)], now_ms: i64) -> bool {
        let before = self.peers.len();
        // a time from the future (the clock was set back) counts as now
        for k in &mut self.peers { k.last_ms = k.last_ms.min(now_ms); k.tried_ms = k.tried_ms.min(now_ms); }
        self.peers.retain(|k| now_ms - k.last_ms <= KNOWN_FOR_MS);
        let mut changed = self.peers.len() != before;
        for (url, group, last) in peers {
            let last = (*last).min(now_ms);
            if now_ms - last > KNOWN_FOR_MS { continue; }
            if let Some(k) = self.peers.iter_mut().find(|k| k.url == *url) {
                // not at every answer: the file would be written all the time
                if last - k.last_ms >= 3_600_000 { changed = true; k.last_ms = last; }
                if k.group != *group { changed = true; k.group = group.clone(); }
                continue;
            }
            let same = |k: &KnownPeer| k.group == *group;
            let full = if self.peers.iter().filter(|k| same(k)).count() >= KNOWN_PER_GROUP { Some(true) } else if self.peers.len() >= KNOWN_PEERS { Some(false) } else { None };
            if let Some(in_group) = full {
                let old = self.peers.iter().enumerate().filter(|(_, k)| (!in_group || same(k)) && now_ms - k.last_ms > KNOWN_FIRM_MS).min_by_key(|(_, k)| k.last_ms).map(|(i, _)| i);
                match old { Some(i) => { self.peers.remove(i); } None => continue }
            }
            self.peers.push(KnownPeer { url: url.clone(), group: group.clone(), last_ms: last, tried_ms: 0 });
            changed = true;
        }
        changed
    }
    /// Those to ask now, while there are too few outgoing peers: not in the set, the one longest left alone first
    pub fn to_try(&mut self, set: &PeerSet, now_ms: i64, pause_ms: i64) -> Vec<String> {
        if !set.needs_outgoing() { return Vec::new(); }
        let mut l: Vec<&mut KnownPeer> = self.peers.iter_mut().filter(|k| now_ms - k.tried_ms >= pause_ms && set.check(&k.url, Origin::Outgoing, &group_before(&k.url)).is_ok()).collect();
        l.sort_by_key(|k| (k.tried_ms, std::cmp::Reverse(k.last_ms)));
        l.into_iter().take(KNOWN_PER_ROUND).map(|k| { k.tried_ms = now_ms; k.url.clone() }).collect()
    }
    /// Its name had no address, or not in time: that was no try. It may be tried in the next round, behind those that were not tried for longer
    pub fn not_tried(&mut self, url: &str, now_ms: i64, pause_ms: i64) { if let Some(k) = self.peers.iter_mut().find(|k| k.url == url) { k.tried_ms = k.tried_ms.min(now_ms - pause_ms); } }
    pub fn forget(&mut self, url: &str) -> bool { let n = self.peers.len(); self.peers.retain(|k| k.url != url); self.peers.len() != n }
    /// A file that cannot be read is an empty one: the seeds are there too. No name is looked up here; its group is the one it had, only for the
    /// limit of each group
    pub fn load(path: &Path, now_ms: i64) -> Known {
        let v: serde_json::Value = std::fs::read(path).ok().filter(|b| b.len() < 1_000_000).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let l: Vec<(String, String, i64)> = v["peers"].as_array().into_iter().flatten().take(KNOWN_PEERS).filter_map(|p| { let u = p["url"].as_str().filter(|u| host_port(u).is_some())?; let g = group_of(u); let g = if no_address(&g) { p["group"].as_str().unwrap_or(&g).to_string() } else { g }; Some((u.to_string(), g, crate::chain::full(p.get("last"))?)) }).collect();
        let mut k = Known::default();
        k.learn(&l, now_ms);
        k
    }
    pub fn save(&self, path: &Path) -> bool {
        let v = serde_json::json!({ "version": 1, "peers": self.peers.iter().map(|k| serde_json::json!({ "url": k.url, "last": k.last_ms, "group": k.group })).collect::<Vec<_>>() });
        crate::chain_file::replace_private(path, v.to_string().as_bytes()).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// announced by one sender
    fn sent(l: Vec<String>) -> Vec<Announced> { by("x", l) }
    fn by(who: &str, l: Vec<String>) -> Vec<Announced> { l.into_iter().map(|url| Announced { url, by: who.into() }).collect() }
    #[test]
    fn whoever_announces_many_holds_up_only_himself() {
        let of_host = |host: &str, n: std::ops::Range<usize>| n.map(|p| format!("http://{host}:{p}")).collect::<Vec<_>>();
        // the list between two rounds is full of the addresses of one sender: another one still gets in, and he himself does not
        let mut list = Vec::new();
        for a in by("flood", (0..80).map(|i| format!("http://h{i}.example:1")).collect()) { announce(&mut list, a); }
        assert_eq!(list.len(), ANNOUNCED);
        let honest = Announced { url: "http://h.example:7803".into(), by: "honest".into() };
        for _ in 0..2 { announce(&mut list, honest.clone()); }
        assert_eq!((list.len(), list.iter().filter(|a| **a == honest).count()), (ANNOUNCED, 1));
        // every place taken by somebody else: nobody has more than the newcomer would have
        let mut full: Vec<Announced> = (0..ANNOUNCED).flat_map(|i| by(&format!("g{i}"), vec![format!("http://g{i}.example:1")])).collect();
        announce(&mut full, honest.clone());
        assert!(full.len() == ANNOUNCED && !full.contains(&honest));
        // a steady flood of ports of the honest one's own host, in every round as many as are taken. It announces itself once, and is looked at in the first round,
        // whatever chance says; also if the flood names the same address
        for first in [0, 1] {
            for seed in 0..50usize {
                let (mut waiting, mut n) = (by("flood", of_host("h.example", 100..200)), seed);
                let mut l = by("flood", of_host("h.example", 1..ANNOUNCED));
                if first == 1 { l.insert(0, Announced { by: "flood".into(), ..honest.clone() }); }
                l.push(honest.clone());
                let now = next_round(vec![], l, &mut waiting, |_| false, |m| { n = (n * 31 + 7) % 65_521; n % m }, |_| true);
                assert!(now.len() == PER_HOST && now.iter().any(|x| x.0 == honest.url), "{seed}: {now:?}");
                assert_eq!(waiting.len(), LEFT);
            }
        }
        // three senders beside it: it is one of the first four, looked at or first among those that wait
        let mut waiting = Vec::new();
        let mut l: Vec<Announced> = ["a", "b", "c"].iter().enumerate().flat_map(|(i, g)| by(g, of_host("h.example", 100 * i..100 * i + 60))).collect();
        l.push(honest.clone());
        let seen = next_round(vec![], l, &mut waiting, |_| false, |m| m / 2, |_| true);
        assert!(seen.iter().any(|x| x.0 == honest.url) || waiting[..2].contains(&honest));
    }
    #[test]
    fn an_announced_address_stays_one_that_was_found() {
        let v = |l: &[&str]| l.iter().map(|u| u.to_string()).collect::<Vec<_>>();
        let l = once_each(v(&["http://seed.example:80", "http://b.example:1", "http://seed.example:80"]), sent(v(&["http://c.example:1", "http://SEED.example:080", "bad"])), |u| u != "bad").0;
        assert_eq!(l, vec![("http://seed.example:80".to_string(), vec![Origin::Outgoing, Origin::Incoming]), ("http://b.example:1".into(), vec![Origin::Outgoing]), ("http://c.example:1".into(), vec![Origin::Incoming])]);
        let (seed, both) = (&l[0].0, &l[0].1);
        let mut s = PeerSet::new(PeerSettings { max_incoming: 1, max_outgoing: 1, ..Default::default() }, Default::default());
        s.admit("http://x.example:1", Origin::Incoming, "x".into(), 0).unwrap();
        assert_eq!((s.place(seed, both, "g"), s.place(&l[2].0, &l[2].1, "g")), (Some(Origin::Outgoing), None), "the incoming places are taken");
        // of one host two that were only announced; those that were found, and a network on one machine, have no such limit
        let many = |host: &str| (1..=5).map(|p| format!("http://{host}:{p}")).collect::<Vec<_>>();
        let n = |found: Vec<String>, announced: Vec<String>| once_each(found, sent(announced), |_| true).0.len();
        assert_eq!((n(vec![], many("h.example")), n(vec![], many("8.8.8.8")), n(many("h.example"), vec![]), n(vec![], many("127.0.0.1"))), (2, 2, 5, 5));
        assert_eq!(n(many("h.example")[..3].to_vec(), many("h.example")), 5, "the found ones do not count");
        // the others wait, and are not kept without end
        assert_eq!(once_each(vec![], sent(many("h.example")), |_| true).1, sent(many("h.example")[2..].to_vec()));
        let flood: Vec<String> = (1..=500).map(|p| format!("http://h.example:{p}")).collect();
        assert_eq!(once_each(vec![], sent(flood), |_| true).1.len(), LEFT);
        // the same address, announced by a flood and by the node itself: both wait, so it keeps the turn of the one with fewer
        let two = |who: &str| by(who, vec!["http://h.example:7803".into()]);
        let left = once_each(vec![], [sent(v(&["http://h.example:1", "http://h.example:2"])), two("flood"), two("honest"), two("flood")].concat(), |_| true).1;
        assert_eq!(left, [two("flood"), two("honest")].concat());
        // announced once, all five are looked at: two, two and one; one that is a peer by then is not
        for (peer, rounds) in [("", [2, 2, 1, 0]), ("http://h.example:3", [2, 2, 0, 0])] {
            let (mut waiting, mut new, mut seen) = (Vec::new(), sent(many("h.example")), Vec::new());
            for n in rounds {
                let l = next_round(vec![], std::mem::take(&mut new), &mut waiting, |u| u == peer, |n| n / 2, |_| true);
                assert_eq!(l.len(), n);
                seen.extend(l.into_iter().map(|x| x.0));
            }
            seen.sort();
            assert_eq!(seen, many("h.example").into_iter().filter(|u| u != peer).collect::<Vec<_>>());
        }
        // beside new ones of its host in every round, one that waits gets its turn when chance brings it to the front
        let (mut waiting, old) = (sent(many("h.example")), many("h.example"));
        let new = sent(v(&["http://h.example:11", "http://h.example:12"]));
        let l = next_round(vec![], new, &mut waiting, |_| false, |n| if n == 7 { 0 } else { n - 1 }, |_| true);
        assert!(l.iter().any(|x| old.contains(&x.0)), "{l:?}");
        // a spelling that nobody can use does not stand for the good one
        assert_eq!(once_each(vec![], sent(v(&["http://[c.example]:1", "http://c.example:1"])), |_| true).0, vec![("http://c.example:1".to_string(), vec![Origin::Incoming])]);
        // a seed that announced itself is still tried
        let mut s = PeerSet::new(PeerSettings::default(), Default::default());
        s.admit(seed, Origin::Incoming, "g".into(), 0).unwrap();
        assert_eq!(s.seed_fallback(&[seed.clone()]), [seed.clone()]);
        s.admit(seed, Origin::Outgoing, "g".into(), 0).unwrap();
        assert!(s.seed_fallback(&[seed.clone()]).is_empty());
        // no outgoing place, but an incoming one: it comes in as announced
        let mut s = PeerSet::new(PeerSettings { max_outgoing: 1, ..Default::default() }, Default::default());
        s.admit("http://y.example:1", Origin::Outgoing, "y".into(), 0).unwrap();
        assert_eq!(s.place(seed, both, "g"), Some(Origin::Incoming));
    }
}

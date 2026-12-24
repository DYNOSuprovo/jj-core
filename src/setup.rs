//! First run: `jjnet setup`, or `jjnet` without arguments at a terminal on a computer without a JJ data directory. Asks which network, which
//! folder and whether to mine, shows what is checked, and starts the node.
//!
//! - In a browser: a page of this program (`assets/setup`), served on 127.0.0.1 only, on a free port, and closed once the node runs. The
//!   address carries a key in its fragment, which a browser never sends along. The key works once: the page exchanges it for a session
//!   token. Every request must carry the right Host (a foreign name pointed at 127.0.0.1 is refused), and everything but the static
//!   files must be a POST with our own Origin and the token. The page loads nothing from anywhere else.
//! - Without a browser or display (or with `--terminal`): the same questions in the terminal.
//!
//! All texts are in `assets/setup/texts.json`, in English and Turkish. This file names them by key, with values; the page shows them in the chosen
//! language, the terminal in English.
//!
//! Neither asks for a password or the 24 words: the wallet is separate (`jjnet create --network <name>`).
use crate::join::{self, Checkpoint, Entry, NetworkState, Record, Trust};
use crate::rules;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, IsTerminal, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn home_dir() -> PathBuf { std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).map(PathBuf::from).unwrap_or_else(|_| ".".into()) }
/// the JJ folder of this user: JJ_DATA, or JJ in the home folder
pub fn jj_dir() -> PathBuf { std::env::var("JJ_DATA").map(PathBuf::from).unwrap_or_else(|_| home_dir().join("JJ")) }
/// Does `jjnet` without arguments open the setup? Only for a person at a terminal who has no JJ folder; everyone else gets the help text,
/// as before.
pub fn first_run() -> bool { std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && !jj_dir().exists() }
/// the folder the setup proposes: the one `jjnet mine` uses, or the next free name beside it
fn proposed_dir() -> PathBuf {
    let free = |p: &PathBuf| std::fs::read_dir(p).map_or(!p.exists(), |mut l| l.next().is_none());
    std::iter::once("zincir".to_string()).chain((2..100).map(|n| format!("zincir-{}", n))).map(|n| jj_dir().join(n)).find(free).unwrap_or_else(|| jj_dir().join("new"))
}
fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

// ---------------------------------------------------------------- what the user chose, and what follows from it
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Kind { #[default] Catalogue, Rules, New }
#[derive(Debug, Clone, Default)]
pub struct Choice {
    pub kind: Kind,
    /// Catalogue: the entry's name. New: the name of the new network.
    pub network: String,
    pub rules_hash: String,
    /// text of a rules file
    pub rules_file: String,
    /// http://host:port, separated by commas or spaces
    pub peers: String,
    pub from_genesis: bool,
    /// New: seconds per block
    pub block_time: String,
    pub dir: String,
    pub mine: bool,
}
/// the texts of the page: key -> [English, Turkish], with {0}, {1} ... for the values
pub const TEXTS: &str = include_str!("../assets/setup/texts.json");
/// a text in English, for the terminal
pub fn english(key: &str, values: &[String]) -> String {
    static T: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let mut t = T.get_or_init(|| serde_json::from_str(TEXTS).expect("checked by tests/setup_page.rs"))[key][0].as_str().unwrap_or(key).to_string();
    for (i, v) in values.iter().enumerate() { t = t.replace(&format!("{{{}}}", i), v); }
    t
}
/// why it cannot go on (a key of `TEXTS` and its values), and which field to look at. detail: in English, for the window of the program only
#[derive(Debug, PartialEq)]
pub struct Problem { pub field: &'static str, pub key: &'static str, pub values: Vec<String>, pub detail: Option<String> }
impl Problem { fn detail(mut self, d: impl std::fmt::Display) -> Problem { self.detail = Some(d.to_string()); self } }
fn wrong(field: &'static str, key: &'static str, values: &[&str]) -> Problem { Problem { field, key, values: values.iter().map(|v| v.to_string()).collect(), detail: None } }
fn problem<T>(field: &'static str, key: &'static str, values: &[&str]) -> Result<T, Problem> { Err(wrong(field, key, values)) }
/// one line of "what is checked": the keys of its heading and its text. warn: something the user should know
#[derive(Debug, Clone, PartialEq)]
pub struct Check { pub what: &'static str, pub key: &'static str, pub values: Vec<String>, pub warn: bool }
#[derive(Debug)]
pub struct Plan {
    pub dir: PathBuf,
    pub port: u16,
    /// the network's rules; None for a new network, whose rules the node makes from the options
    pub rules: Option<Value>,
    pub record: Record,
    pub options: HashMap<String, String>,
    pub checks: Vec<Check>,
}
impl Plan {
    pub fn command(&self) -> String { format!("jjnet node --data \"{}\"", self.dir.display()) }
    /// creates the folder with the rules and join.json; the node does the rest
    pub fn write(&self) -> Result<(), Problem> {
        let cannot = |e: String| wrong("dir", "p_dir_bad", &[]).detail(e);
        std::fs::create_dir_all(&self.dir).map_err(|e| dir_problem(&e))?;
        if let Some(k) = &self.rules { std::fs::write(self.dir.join("rules.json"), rules::canonical(k)).map_err(|e| cannot(e.to_string()))?; }
        self.record.save(&self.dir).map_err(cannot)
    }
}
fn read_peers(text: &str) -> Result<Vec<String>, Problem> {
    let mut l: Vec<String> = Vec::new();
    for p in text.split(|c: char| c == ',' || c.is_whitespace()).filter(|p| !p.is_empty()) {
        let p = p.trim_end_matches('/');
        let url = if p.starts_with("http://") { p.to_string() } else { format!("http://{}", p) };
        if !crate::node::is_peer_address(&url) { return problem("peers", "p_peer_bad", &[&p.escape_default().to_string()]); }
        if !l.contains(&url) { l.push(url); }
    }
    if l.len() > 16 { return problem("peers", "p_peer_many", &[]); }
    Ok(l)
}
/// the system's own message is in the system's language, so it goes to the window, not to the page
fn dir_problem(e: &std::io::Error) -> Problem { wrong("dir", match e.kind() { std::io::ErrorKind::PermissionDenied => "p_dir_denied", _ => "p_dir_bad" }, &[]).detail(e) }
fn read_dir(text: &str) -> Result<PathBuf, Problem> {
    let t = text.trim().trim_matches('"');
    let dir = match t.strip_prefix('~') { Some(r) if r.is_empty() || r.starts_with(['/', '\\']) => home_dir().join(r.trim_start_matches(['/', '\\'])), _ => PathBuf::from(t) };
    if t.is_empty() || !dir.is_absolute() { return problem("dir", "p_dir_whole", &[]); }
    if dir.is_file() { return problem("dir", "p_dir_file", &[]); }
    match std::fs::read_dir(&dir) {
        Ok(mut l) => if l.next().is_some() { return problem("dir", "p_dir_used", &[]); },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(dir_problem(&e)),
    }
    Ok(dir)
}
/// the first free pair of ports (the node's API and, 10 above it, the site gateway)
fn free_port() -> Result<u16, Problem> {
    let free = |p: u16| TcpListener::bind(("127.0.0.1", p)).is_ok();
    (7801..=7981).step_by(20).find(|p| free(*p) && free(*p + 10)).ok_or(wrong("", "p_ports", &[]))
}
/// Checks a choice and says what the node will do. Writes nothing. `fetch` reads a peer's public rules.
pub fn plan(trust: &Trust, c: &Choice, fetch: &dyn Fn(&str) -> Option<Value>) -> Result<Plan, Problem> {
    let mut peers = read_peers(&c.peers)?;
    let mut checks: Vec<Check> = Vec::new();
    let mut line = |what, key, values: &[&str], warn| checks.push(Check { what, key, values: values.iter().map(|v| v.to_string()).collect(), warn });
    let mut options: HashMap<String, String> = HashMap::new();
    let (mut rules, mut entry) = (None, Entry::default());
    let dir;
    if c.kind == Kind::New {
        let name = c.network.trim();
        if !join::name_ok(name) { return problem("network", "p_name", &[]); }
        if trust.networks.iter().any(|n| n.name == name) { return problem("network", "p_name_taken", &[]); }
        let seconds = match c.block_time.trim().parse::<u32>() { Ok(s) if (1..=3600).contains(&s) => s, _ => return problem("blockTime", "p_seconds", &[]) };
        dir = read_dir(&c.dir)?;
        peers.clear();
        options.insert("network".into(), name.into());
        options.insert("block-time".into(), seconds.to_string());
        line("w_network", "c_new_network", &[name], false);
        line("w_rules", "c_new_rules", &[&seconds.to_string()], false);
        if !c.mine { line("w_blocks", "c_new_still", &[], true); }
    } else {
        let hash = c.rules_hash.trim().to_lowercase();
        let (hash, sources, field) = if c.kind == Kind::Catalogue {
            let n = match trust.open(&c.network) { Ok(n) => n, Err(e) => return Err(wrong("network", "p_network_unknown", &[]).detail(e)) };
            let all: Vec<String> = peers.iter().chain(n.seeds.iter().filter(|s| !peers.contains(s))).cloned().collect();
            (n.rules_hash.clone(), all, "network")
        } else {
            if hash.is_empty() && c.rules_file.is_empty() { return problem("rulesHash", "p_hash_none", &[]); }
            if !hash.is_empty() && !join::hash_ok(&hash) { return problem("rulesHash", "p_hash_bad", &[]); }
            if peers.is_empty() { return problem("peers", "p_peer_none", &[]); }
            (hash, peers.clone(), "rulesHash")
        };
        dir = read_dir(&c.dir)?;
        // the rules: from the file, or from a peer; with a hash only exactly the file it names
        let k: Value = if !c.rules_file.is_empty() {
            let k: Value = match serde_json::from_str::<Value>(&c.rules_file) { Ok(k) if k.is_object() => k, _ => return problem("rulesFile", "p_file_bad", &[]) };
            if !hash.is_empty() && rules::hash(&k) != hash { return problem("rulesFile", "p_file_other", &[&rules::hash(&k), &hash]); }
            let answers: Vec<Value> = sources.iter().filter_map(|s| fetch(s)).collect();
            let fits = |x: &Value| !matches!(rules::compare(&k, x, 0), rules::Verdict::Drop(_));
            if !answers.is_empty() && !answers.iter().any(fits) { return problem("peers", "p_peer_other_rules", &[]); }
            line("w_rules", if hash.is_empty() { "c_file_compare" } else { "c_file_ok" }, &[&rules::hash(&k)], false);
            if answers.is_empty() { line("w_nodes", "c_no_answer", &[], true); }
            k
        } else {
            let mut other = None;
            let mut found = None;
            for s in &sources {
                let Some(k) = fetch(s) else { continue };
                if k.is_object() && rules::hash(&k) == hash { found = Some((k, s)); break; }
                other = Some((rules::hash(&k), s));
            }
            match (found, other) {
                (Some((k, s)), _) => { line("w_rules", "c_rules_read", &[s, &hash], false); k }
                (None, Some((h, s))) => return problem(field, "p_rules_wrong", &[s, &h, &hash]),
                (None, None) => return problem(if c.kind == Kind::Catalogue { "network" } else { "peers" }, "p_no_answer", &[]),
            }
        };
        if let Err(e) = crate::chain::Config::from_rules(&k, 16).check_params() { return Err(wrong(field, "p_rules_unfit", &[]).detail(e)); }
        entry = match join::entry(trust, &join::Given { rules: &k, file: None, from_genesis: c.from_genesis, record: None, chain_exists: false, now_ms: now_ms() }) { Ok(e) => e, Err(e) if e.starts_with("CHECKPOINT MISSING") => return Err(wrong("fromGenesis", "p_checkpoint_none", &[]).detail(e)), Err(e) => return Err(wrong(field, "p_rules_name", &[]).detail(e)) };
        let name = entry.network.clone().unwrap_or_else(|| rules::network(&k).to_string());
        if name.is_empty() { line("w_network", "c_network_unnamed", &[], false); } else { line("w_network", "c_network", &[&name], false); }
        if entry.test { line("w_coins", "c_test", &[], false); }
        match &entry.pin {
            Some(p) => line("w_checkpoint", "c_checkpoint", &[&p.height.to_string(), &p.hash], false),
            None if entry.test && !entry.from_genesis => line("w_checkpoint", "c_test_start", &[], true),
            None => line("w_checkpoint", "c_no_checkpoint", &[], true),
        }
        if let Some(days) = entry.old_days { line("w_checkpoint", "c_checkpoint_old", &[&days.to_string()], true); }
        line("w_blocks", "c_blocks", &[], false);
        rules = Some(k);
    }
    let port = free_port()?;
    line("w_access", "c_access", &[&port.to_string()], false);
    line("w_mining", if c.mine { "c_mining_on" } else { "c_mining_off" }, &[], false);
    line("w_folder", "c_folder", &[&dir.display().to_string()], false);
    let record = Record { checkpoint: entry.pin.as_ref().map(|p| (p.height, p.hash.clone())), from_genesis: entry.from_genesis && entry.network.is_some(),
        left: None, node: [("port", port.to_string()), ("mine", (c.mine as u8).to_string()), ("mining-thread", crate::node::half_the_cores().to_string())].into_iter()
            // a new network has no rules file before its node has run once: whoever starts it from the folder alone has to make the same network
            .chain(["network", "block-time"].into_iter().filter_map(|k| Some((k, options.get(k).filter(|_| c.kind == Kind::New)?.clone()))))
            .chain((!peers.is_empty()).then(|| ("peers", peers.join(",")))).map(|(k, v)| (k.to_string(), v)).collect() };
    options.insert("data".into(), dir.to_string_lossy().into_owned());
    record.fill(&mut options);
    Ok(Plan { dir, port, rules, record, options, checks })
}
/// the catalogue as the page shows it
fn catalogue(trust: &Trust) -> Vec<Value> {
    trust.networks.iter().map(|n| {
        let c = n.checkpoint.as_ref().and_then(|t| Checkpoint::verify(t, trust).ok()).filter(|c| c.network == n.name && c.rules == n.rules_hash);
        json!({ "name": n.name, "label": n.label, "state": n.state.text(), "open": n.state == NetworkState::Open, "test": n.test, "freeStart": n.free_start, "checkpoint": c.map(|c| json!({ "height": c.height, "date": c.date })) })
    }).collect()
}

// ---------------------------------------------------------------- the page
const HEADERS: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\nCache-Control: no-store\r\nConnection: close\r\n";
/// after this many wrong keys or tokens the setup closes
pub const WRONG_KEYS: u32 = 20;
#[derive(Debug, Default, Clone)]
pub struct Request { pub method: String, pub path: String, pub headers: Vec<(String, String)>, pub body: Vec<u8> }
impl Request {
    /// None if the header is missing or given more than once
    fn header(&self, name: &str) -> Option<&str> { let mut l = self.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(name)); let v = l.next()?; l.next().is_none().then_some(v.1.as_str()) }
}
pub struct Answer { pub code: u16, pub kind: &'static str, pub body: Vec<u8> }
fn answer(code: u16, v: Value) -> Answer { Answer { code, kind: "application/json; charset=utf-8", body: v.to_string().into_bytes() } }
fn refused(code: u16, why: &str) -> Answer { answer(code, json!({ "refused": why })) }
fn show(p: &Problem) -> Answer {
    if let Some(d) = &p.detail { println!("{}", d); }
    answer(200, json!({ "problem": { "field": p.field, "key": p.key, "values": p.values } }))
}
/// compares without stopping at the first difference
fn same(a: &str, b: &str) -> bool { a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0 }

/// The node that was started, as the page shows it
pub struct Started { pub options: HashMap<String, String>, pub port: u16, pub dir: String, pub command: String }
/// The setup page's server, apart from the sockets
pub struct Page {
    trust: Trust,
    port: u16,
    /// one-time key of the address; None once used
    key: Option<String>,
    token: Option<String>,
    wrong: u32,
    pub started: Option<Started>,
    /// the user closed the setup, or too many wrong keys came
    pub closed: bool,
    /// the page has seen the node running
    pub seen: bool,
    fetch: fn(&str) -> Option<Value>,
}
impl Page {
    pub fn new(trust: Trust, port: u16, fetch: fn(&str) -> Option<Value>) -> Page {
        Page { trust, port, key: Some(hex::encode(crate::services::random32())), token: None, wrong: 0, started: None, closed: false, seen: false, fetch }
    }
    pub fn address(&self) -> String { format!("http://127.0.0.1:{}/#{}", self.port, self.key.as_deref().unwrap_or("")) }
    pub fn handle(&mut self, q: &Request) -> Answer {
        let me = format!("127.0.0.1:{}", self.port);
        if q.header("host") != Some(me.as_str()) { return refused(403, "host"); }
        if q.method == "GET" {
            let (kind, body): (_, &[u8]) = match q.path.as_str() {
                "/" => ("text/html; charset=utf-8", include_bytes!("../assets/setup/page.html")),
                "/page.css" => ("text/css; charset=utf-8", include_bytes!("../assets/setup/page.css")),
                "/page.js" => ("text/javascript; charset=utf-8", include_bytes!("../assets/setup/page.js")),
                "/texts.json" => ("application/json; charset=utf-8", TEXTS.as_bytes()),
                "/fonts/instrument-serif.woff2" => ("font/woff2", include_bytes!("../assets/setup/fonts/instrument-serif.woff2")),
                "/fonts/jetbrains-mono.woff2" => ("font/woff2", include_bytes!("../assets/setup/fonts/jetbrains-mono.woff2")),
                "/fonts/OFL.txt" => ("text/plain; charset=utf-8", include_bytes!("../assets/setup/fonts/OFL.txt")),
                _ => return refused(404, "path"),
            };
            return Answer { code: 200, kind, body: body.to_vec() };
        }
        if q.method != "POST" { return refused(405, "method"); }
        if q.header("origin") != Some(format!("http://{}", me).as_str()) || q.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("sec-fetch-site") && v != "same-origin") { return refused(403, "origin"); }
        if !q.header("content-type").map_or(false, |t| t.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json")) { return refused(415, "type"); }
        let Ok(b) = serde_json::from_slice::<Value>(&q.body) else { return refused(400, "json") };
        if self.closed { return refused(403, "closed"); }
        if q.path == "/api/open" {
            let given = b["key"].as_str().unwrap_or("");
            if !self.key.as_deref().map_or(false, |k| same(k, given)) { return self.wrong_key(if self.key.is_none() { "used" } else { "key" }); }
            self.key = None;
            let token = hex::encode(crate::services::random32());
            self.token = Some(token.clone());
            return answer(200, json!({ "token": token }));
        }
        if !matches!((self.token.as_deref(), q.header("x-jj-token")), (Some(t), Some(g)) if same(t, g)) { return self.wrong_key("token"); }
        match q.path.as_str() {
            "/api/info" => answer(200, json!({ "networks": catalogue(&self.trust), "dir": proposed_dir().to_string_lossy(), "started": self.started.is_some() })),
            "/api/check" | "/api/start" => {
                if self.started.is_some() { return refused(409, "started"); }
                let t = |k: &str| b[k].as_str().unwrap_or("").to_string();
                let kind = match b["kind"].as_str() { Some("catalogue") => Kind::Catalogue, Some("rules") => Kind::Rules, Some("new") => Kind::New, _ => return refused(400, "kind") };
                let c = Choice { kind, network: t("network"), rules_hash: t("rulesHash"), rules_file: t("rulesFile"), peers: t("peers"), from_genesis: b["fromGenesis"] == true, block_time: t("blockTime"), dir: t("dir"), mine: b["mine"] == true };
                let p = match plan(&self.trust, &c, &self.fetch) { Ok(p) => p, Err(p) => return show(&p) };
                if q.path == "/api/start" {
                    if let Err(p) = p.write() { return show(&p); }
                    self.started = Some(Started { options: p.options.clone(), port: p.port, dir: p.dir.display().to_string(), command: p.command() });
                }
                answer(200, json!({ "checks": p.checks.iter().map(|c| json!({ "what": c.what, "key": c.key, "values": c.values, "warn": c.warn })).collect::<Vec<_>>() }))
            }
            "/api/state" => {
                let Some(n) = &self.started else { return refused(409, "not-started") };
                let s = crate::client::get_json(&format!("http://127.0.0.1:{}/status", n.port));
                self.seen |= s.is_some();
                answer(200, json!({ "port": n.port, "dir": n.dir, "command": n.command, "node": s.map(|s| json!({ "rulesHash": s["rulesHash"], "checkpoint": s["entryCheckpoint"], "test": s["testNetwork"].is_string() })) }))
            }
            "/api/close" => { self.closed = self.started.is_none(); answer(200, json!({})) }
            _ => refused(404, "path"),
        }
    }
    fn wrong_key(&mut self, why: &str) -> Answer {
        self.wrong += 1;
        if self.wrong >= WRONG_KEYS && self.started.is_none() { self.closed = true; }
        refused(403, why)
    }
}
/// one request of at most 8 KB of headers and 1 MB of body, read within 10 seconds
fn read_request(s: &mut TcpStream) -> Option<Request> {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let (mut buffer, mut part, until) = (Vec::new(), [0u8; 4096], Instant::now() + Duration::from_secs(10));
    let end = loop {
        if let Some(i) = buffer.windows(4).position(|w| w == b"\r\n\r\n") { break i; }
        if buffer.len() > 8192 || Instant::now() > until { return None; }
        match s.read(&mut part) { Ok(n) if n > 0 => buffer.extend_from_slice(&part[..n]), _ => return None }
    };
    let head = std::str::from_utf8(&buffer[..end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let headers = lines.filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))).collect();
    let mut q = Request { method, path, headers, body: buffer[end + 4..].to_vec() };
    let n = match q.header("content-length") { Some(n) => n.parse::<usize>().ok().filter(|n| *n <= 1 << 20)?, None => 0 };
    while q.body.len() < n {
        if Instant::now() > until { return None; }
        match s.read(&mut part) { Ok(k) if k > 0 => q.body.extend_from_slice(&part[..k]), _ => return None }
    }
    q.body.truncate(n);
    Some(q)
}
/// Serves the page until `stop` says so; `last` is the time of the last request. One thread per connection, at most 16 at once.
pub fn serve(listener: TcpListener, page: Arc<Mutex<Page>>, last: Arc<Mutex<Instant>>, mut stop: impl FnMut() -> bool) {
    let _ = listener.set_nonblocking(true);
    let open = Arc::new(());
    while !stop() {
        let Ok((mut s, _)) = listener.accept() else { std::thread::sleep(Duration::from_millis(30)); continue };
        if Arc::strong_count(&open) > 16 { continue; }
        let (page, last, held) = (page.clone(), last.clone(), open.clone());
        std::thread::spawn(move || {
            let _held = held;
            let _ = s.set_nonblocking(false);
            let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
            let Some(q) = read_request(&mut s) else { return };
            let a = page.lock().unwrap().handle(&q);
            *last.lock().unwrap() = Instant::now();
            let head = format!("HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{}\r\n", a.code, if a.code == 200 { "OK" } else { "Refused" }, a.kind, a.body.len(), HEADERS);
            let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&a.body));
        });
    }
}
/// Is there a browser to open? Not over SSH, and on Linux only with a display.
fn has_browser() -> bool {
    let set = |k: &str| std::env::var_os(k).map_or(false, |v| !v.is_empty());
    !set("SSH_CONNECTION") && (cfg!(any(windows, target_os = "macos")) || set("DISPLAY") || set("WAYLAND_DISPLAY"))
}
fn open_browser(url: &str) -> bool {
    use std::process::{Command, Stdio};
    // the full path: a program of this name next to ours is not started
    #[cfg(windows)]
    let (program, first) = (crate::services::system_folder().join("rundll32.exe"), ["url.dll,FileProtocolHandler"]);
    #[cfg(not(windows))]
    let (program, first): (&str, [&str; 0]) = (if cfg!(target_os = "macos") { "open" } else { "xdg-open" }, []);
    Command::new(program).args(first).arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
}

/// `jjnet setup [--terminal] [--no-open]`. Runs the node at the end, so it returns only when nothing was started.
pub fn run(trust: &Trust, a: &[String]) {
    let has = |x: &str| a.iter().any(|y| y == x);
    let options = if has("--terminal") || !(has("--no-open") || has_browser()) {
        if !std::io::stdin().is_terminal() { eprintln!("jjnet setup asks questions and needs a terminal or a browser. To start a node without questions, see: jjnet help"); crate::own_console::exit(2); }
        terminal(trust, &mut std::io::stdin().lock(), &mut std::io::stdout(), &crate::node::read_rules)
    } else { browser(trust, !has("--no-open")) };
    match options { Some(o) => {
        note(&o);
        crate::node::run_with(o, trust)
    }, None => { println!("Nothing was started."); crate::own_console::wait(); } }
}
/// a double-click later has to find this node (`double_click`); without the note it only opens the setup again
fn note(o: &HashMap<String, String>) {
    if let Some(d) = o.get("data") {
        let noted = crate::own_folders::list().map_or(Ok(()), |l| crate::own_folders::made(&l, std::path::Path::new(d)));
        if let Err(e) = noted.and_then(|_| crate::double_click::remember(&jj_dir(), std::path::Path::new(d))) { println!("The folder of this node could not be noted for a later double-click: {}", e); }
    }
}
/// For the picture: the setup in the browser, without starting the node. Its folder, or None if the page was closed. The page goes on in this program
/// until it has seen the node running.
pub fn ask_in_browser(trust: &Trust) -> Option<std::path::PathBuf> {
    let o = browser(trust, true)?;
    note(&o);
    o.get("data").map(Into::into)
}
fn browser(trust: &Trust, open: bool) -> Option<HashMap<String, String>> {
    let listener = match TcpListener::bind(("127.0.0.1", 0)) { Ok(l) => l, Err(e) => { eprintln!("The setup page cannot be opened: {}. Try: jjnet setup --terminal", e); return None; } };
    let page = Page::new(trust.clone(), listener.local_addr().ok()?.port(), crate::node::read_rules);
    let address = page.address();
    println!("JJ setup\n\n  {}\n", address);
    println!("{} It works once, on this computer only.\nCtrl+C cancels.\n", if open { "Your browser opens this address. If it does not, copy it into a browser." } else { "Open this address in a browser." });
    if open && !open_browser(&address) { println!("No browser could be started."); }
    let (page, last) = (Arc::new(Mutex::new(page)), Arc::new(Mutex::new(Instant::now())));
    let (p2, l2) = (page.clone(), last.clone());
    // closed when the user closed it, 5 s after the page saw the node running, 2 minutes after the start, or after half an hour without a request
    let (mut since, mut running) = (None::<Instant>, None::<Instant>);
    let stop = move || {
        let Ok(p) = p2.try_lock() else { return false };
        if p.started.is_some() { since.get_or_insert_with(Instant::now); }
        if p.seen { running.get_or_insert_with(Instant::now); }
        p.closed || running.map_or(false, |t| t.elapsed() > Duration::from_secs(5)) || since.map_or(false, |t| t.elapsed() > Duration::from_secs(120)) || (since.is_none() && l2.lock().unwrap().elapsed() > Duration::from_secs(1800))
    };
    let server = { let page = page.clone(); std::thread::spawn(move || serve(listener, page, last, stop)) };
    loop {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(n) = &page.lock().unwrap().started { return Some(n.options.clone()); }
        if server.is_finished() { println!("The setup page is closed."); return None; }
    }
}

fn tell(out: &mut dyn Write, p: &Problem) { let _ = writeln!(out, "\n{}{}", english(p.key, &p.values), p.detail.as_ref().map(|d| format!("\n{}", d)).unwrap_or_default()); }
/// The same questions in a terminal. None: the user gave up (end of input, or "q").
pub fn terminal(trust: &Trust, input: &mut dyn BufRead, out: &mut dyn Write, fetch: &dyn Fn(&str) -> Option<Value>) -> Option<HashMap<String, String>> {
    let mut ask = |out: &mut dyn Write, question: &str, otherwise: &str| -> Option<String> {
        let _ = write!(out, "{}{}: ", question, if otherwise.is_empty() { String::new() } else { format!(" [{}]", otherwise) });
        let _ = out.flush();
        let mut s = String::new();
        if input.read_line(&mut s).ok()? == 0 || s.trim() == "q" { return None; }
        Some(if s.trim().is_empty() { otherwise.to_string() } else { s.trim().to_string() })
    };
    let open: Vec<&join::Network> = trust.networks.iter().filter(|n| n.state == NetworkState::Open).collect();
    let (join_no, new_no) = (open.len() + 1, open.len() + 2);
    let _ = writeln!(out, "JJ setup (q: quit)");
    loop {
        let _ = writeln!(out, "\nWhich network?");
        if open.is_empty() { let _ = writeln!(out, "  There is no public JJ network yet, so there is none to choose here."); }
        for (i, n) in open.iter().enumerate() { let _ = writeln!(out, "  {}  {} ({})", i + 1, n.label, n.name); }
        let _ = writeln!(out, "  {}  Join with a rules hash or a rules file\n  {}  Start a private test network\n", join_no, new_no);
        let mut c = Choice::default();
        let n: usize = match ask(out, "Number", "")?.parse() { Ok(n) if (1..=new_no).contains(&n) => n, _ => continue };
        if n == new_no {
            c.kind = Kind::New;
            c.network = ask(out, "Name of the new network", "test-1")?;
            c.block_time = ask(out, "Seconds per block", "60")?;
        } else if n == join_no {
            c.kind = Kind::Rules;
            let x = ask(out, "Rules hash, or path of the rules file", "")?;
            if join::hash_ok(&x.to_lowercase()) { c.rules_hash = x; } else {
                match std::fs::read_to_string(x.trim_matches('"')) { Ok(t) => c.rules_file = t, Err(_) => { let _ = writeln!(out, "\nThis is not a rules hash, and not a file that can be read."); continue; } }
            }
            c.peers = ask(out, "Addresses of nodes you trust (http://host:port)", "")?;
        } else { c.network = open[n - 1].name.clone(); }
        c.dir = ask(out, "Folder for the data", &proposed_dir().to_string_lossy())?;
        c.mine = ask(out, "Mine on this computer (y/n)", if c.kind == Kind::New { "y" } else { "n" })?.to_lowercase().starts_with('y');
        let mut p = plan(trust, &c, fetch);
        if let Some(e) = p.as_ref().err().filter(|e| e.field == "fromGenesis") {
            let _ = writeln!(out, "\n{}\n", english(e.key, &e.values));
            if !ask(out, "Start from the first block and trust your peers to show the right chain? Write yes", "no")?.eq_ignore_ascii_case("yes") { continue; }
            c.from_genesis = true;
            p = plan(trust, &c, fetch);
        }
        let p = match p { Ok(p) => p, Err(e) => { tell(out, &e); continue; } };
        let _ = writeln!(out);
        for c in &p.checks { let _ = writeln!(out, "  {:<11} {}{}", english(c.what, &[]), if c.warn { "! " } else { "" }, english(c.key, &c.values)); }
        let _ = writeln!(out);
        if !ask(out, "Start the node (y/n)", "y")?.to_lowercase().starts_with('y') { continue; }
        match p.write() {
            Ok(()) => { let _ = writeln!(out, "\nNext time: {}\nCtrl+C stops the node.\n", p.command()); return Some(p.options); }
            Err(e) => tell(out, &e),
        }
    }
}

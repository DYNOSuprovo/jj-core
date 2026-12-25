//! JJ PROBER (same job as the original JavaScript prober, built into the one program): sends unannounced probe work to nodes and writes
//! the results to the chain as signed transactions: one per result, or one per round where the rules have `proberRecordHeight` (`probes`). A node's score comes from here; a node whose score is above the threshold gets that work's share, and a node with a message score joins block finality.
//!   mesaj : leaves a real envelope, asks for it back
//!   site  : picks a page on the network and asks "what is this page's hash" with a random salt (impossible to answer without the page).
//!           Publishes its own probe page and refreshes it now and then, so the work can be measured even when the network has no pages.
//!   isim  : asks for a name registered on the chain; a node that names the correct owner gets the name share (not measured if the network has no names)
//!   mail  : leaves an encrypted mail at one node; a few rounds later asks ALL nodes for it (measures both storage and propagation)
//! Usage: jjnet prober --nodes http://127.0.0.1:7801,http://127.0.0.1:7802 --key <file> [--interval 900] [--mail-wait 4] [--exit-with-parent]
//!        --interval: seconds between two rounds. On a network without finality v2 set 300 (docs/PROBERS.md, "Interval")
//!        jjnet prober --key <file> --address      only prints the prober's address (to be put in rules.json)
//! The key file has the same format as the JavaScript prober's ({ gizli: PKCS8 hex }); its content is never printed anywhere.
use crate::client::request;
use crate::wallet::{prepare_stamp, account_from_seed, derive_mailbox, open_mail, write_mail, site_manifest, Account};
use crate::services::{base64_encode, mail_stamp_text, message_stamp_text, file_hash, random32, site_proof, Identity, MAIL_BITS, MESSAGE_BITS};
use crate::probes::{self, Answer, Outbox, View};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use x25519_dalek::StaticSecret;

/// seconds between two rounds without --interval (docs/PROBERS.md, "Interval": what it means for scores, membership and the size of the chain)
pub const DEFAULT_INTERVAL: f64 = 900.0;

fn now_() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }
fn clock() -> String { let s = now_() / 1000 % 86400; format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) }
fn get_json(url: &str, ms: u64) -> Option<Value> {
    let (code_, g) = request("GET", url, None, ms)?;
    if (200..300).contains(&code_) { serde_json::from_slice(&g).ok() } else { None }
}
fn get_binary(url: &str, ms: u64) -> Option<Vec<u8>> {
    let (code_, g) = request("GET", url, None, ms)?;
    if (200..300).contains(&code_) { Some(g) } else { None }
}
fn send_(url: &str, body: &Value, ms: u64) -> (u16, Value) {
    match request("POST", url, Some(&body.to_string()), ms) { Some((k, g)) => (k, serde_json::from_slice(&g).unwrap_or(Value::Null)), None => (0, Value::Null) }
}
fn random_hex(byte: usize) -> String { hex::encode(&random32()[..byte.min(32)]) }
fn random_order(count_: usize) -> usize { (u64::from_le_bytes(random32()[..8].try_into().unwrap()) % count_.max(1) as u64) as usize }
/// text for a URL: every byte other than letters, digits and - . _ ~ becomes %XX
fn escape(s: &str) -> String {
    s.bytes().map(|c| if c.is_ascii_alphanumeric() || b"-._~".contains(&c) { (c as char).to_string() } else { format!("%{:02X}", c) }).collect()
}
fn probe_page() -> Vec<u8> {
    format!("<!doctype html><meta charset=\"utf-8\"><title>JJ probe page</title>\n<body style=\"margin:0;background:#1A0D2E;color:#e9e4f5;font:16px/1.6 system-ui,sans-serif;display:grid;place-items:center;min-height:100vh\">\n<div style=\"max-width:34em;padding:2em;border-left:2px solid #D97706\"><h1 style=\"font-weight:300;margin:0 0 .4em\">JJ probe page</h1>\n<p>This page does not live on a server; it lives on the nodes of the JJ network. The prober refreshes it now and then and asks every node\n\"do you really hold this page\"; a node that holds it gets the site share.</p>\n<p style=\"color:#8d86a0\">refreshed: {} · {}</p></div></body>", now_(), random_hex(6)).into_bytes()
}

/// seconds between two looks at the node while a round is not in the chain yet (only with `proberRecordHeight` in the rules)
const LOOK: f64 = 5.0;

struct Outcome { url: String, address: String, work: &'static str, success: bool }
struct Pending { kind: i64, tag: String, text: String }
struct Prober {
    k: Account, nodes: Vec<String>, mail_wait: i64,
    known: HashMap<String, String>,                    // url -> node identity address (so the score can drop even when it is unreachable)
    pages: HashMap<String, Vec<u8>>, page_order: VecDeque<String>,   // file hash -> content (verified), at most 12
    mail_secret: StaticSecret, mail_public: String, mail_queue: VecDeque<Pending>,
    seq: Option<i64>, kind: i64, last_page: i64,
    /// rounds on their way into the chain, the network's name, and whether the next block takes records (only with `proberRecordHeight`)
    outbox: Outbox, network: Option<String>, compact: bool,
}
impl Prober {
    fn one_kind(&mut self) {
        let mut states: HashMap<String, Value> = HashMap::new();
        for url in &self.nodes {
            if let Some(d) = get_json(&format!("{}/status", url), 2500) { if let Some(a) = d["adres"].as_str() { self.known.insert(url.clone(), a.to_string()); } states.insert(url.clone(), d); }
        }
        let open_ = match self.nodes.iter().find(|u| states.contains_key(*u)) { Some(u) => u.clone(), None => return };
        let mut result: Vec<Outcome> = Vec::new();
        // on a network with the fee rule, envelopes and mail need a work stamp
        let stamped = |url: &str| states.get(url).map(|d| d["kural"]["feeHeight"].as_f64().unwrap_or(0.0) != 0.0).unwrap_or(false);
        let known = self.known.clone();
        let add = |result: &mut Vec<Outcome>, url: &str, work: &'static str, success: bool| { if let Some(address) = known.get(url) { result.push(Outcome { url: url.to_string(), address: address.clone(), work, success }); } };

        // ---- message
        for url in &self.nodes {
            let mut success = false;
            if states.contains_key(url) {
                let (tag, r) = (random_hex(12), [random32(), random32()].concat());
                let content = base64_encode(&r[..48]);
                let mut g = json!({ "etiket": tag, "zarf": { "icerik": content } });
                if stamped(url) { g["damga"] = json!(prepare_stamp(&message_stamp_text(&tag, &g["zarf"]), MESSAGE_BITS)); }
                if send_(&format!("{}/envelope", url), &g, 2500).1["tamam"] == true {
                    std::thread::sleep(Duration::from_millis(200));
                    success = get_json(&format!("{}/envelope/{}", url, tag), 2500).and_then(|l| l.as_array().map(|l| l.iter().any(|z| z["icerik"] == content.as_str()))).unwrap_or(false);
                }
            }
            add(&mut result, url, "mesaj", success);
        }
        // ---- site: refresh the probe page now and then; pick a page from the network; ask every node for its salted hash
        if self.kind - self.last_page >= 30 {
            let inner = probe_page();
            let manifest = site_manifest(&self.k, &[("index.html".to_string(), inner.clone())], now_());
            if send_(&format!("{}/site", open_), &json!({ "beyan": manifest, "icerik": base64_encode(&inner) }), 5000).1["tamam"] == true { self.last_page = self.kind; }
        }
        let list = get_json(&format!("{}/sites", open_), 3000).and_then(|l| l.as_array().cloned()).unwrap_or_default();
        if !list.is_empty() {
            let s = &list[random_order(list.len())];
            let hashes = s["ozetler"].as_array().cloned().unwrap_or_default();
            if let Some(hash_) = (!hashes.is_empty()).then(|| hashes[random_order(hashes.len())].as_str().unwrap_or("").to_string()).filter(|o| !o.is_empty()) {      // a random file of the site
                if !self.pages.contains_key(&hash_) {
                    for url in &self.nodes {
                        let inner = if states.contains_key(url) { get_binary(&format!("{}/file/{}", url, hash_), 8000) } else { None };
                        if let Some(inner) = inner.filter(|inner| file_hash(inner) == hash_) {
                            self.pages.insert(hash_.clone(), inner); self.page_order.push_back(hash_.clone());
                            if self.page_order.len() > 12 { if let Some(old) = self.page_order.pop_front() { self.pages.remove(&old); } }
                            break;
                        }
                    }
                }
                if let Some(inner) = self.pages.get(&hash_) {
                    for url in &self.nodes {
                        let salt = random_hex(16);
                        let c = if states.contains_key(url) { get_json(&format!("{}/site-proof/{}?salt={}", url, hash_, salt), 6000) } else { None };
                        let expected = site_proof(inner, &salt);
                        add(&mut result, url, "site", expected.is_some() && c.as_ref().and_then(|c| c["kanit"].as_str()) == expected.as_deref());
                    }
                }
            }
        }
        // ---- mail: leave one at a node this round; ask all nodes for the one left mail_wait rounds ago
        let openings: Vec<&String> = self.nodes.iter().filter(|u| states.contains_key(*u)).collect();
        let target = openings.get((self.kind as usize) % states.len().max(1)).map(|u| (*u).clone());
        let (text, tag) = (random_hex(12), random_hex(12));
        if let Some(target) = target {
            if let Some(envelope) = write_mail(&self.k, &self.mail_public, "deneme", &text, now_()) {
                let mut g = json!({ "etiket": tag, "zarf": envelope });
                if stamped(&target) { g["damga"] = json!(prepare_stamp(&mail_stamp_text(&tag, &envelope), MAIL_BITS)); }
                if send_(&format!("{}/mail", target), &g, 4000).1["tamam"] == true { self.mail_queue.push_back(Pending { kind: self.kind, tag, text }); }
            }
        }
        while self.mail_queue.front().map(|m| self.kind - m.kind >= self.mail_wait).unwrap_or(false) {
            let m = self.mail_queue.pop_front().unwrap();
            for url in &self.nodes {
                let l = if states.contains_key(url) { get_json(&format!("{}/mail/{}", url, m.tag), 4000) } else { None };
                let var = l.and_then(|l| l.as_array().map(|l| l.iter().any(|x| open_mail(&x["zarf"], &self.mail_secret).map(|a| a.text == m.text).unwrap_or(false)))).unwrap_or(false);
                add(&mut result, url, "mail", var);
            }
            if self.compact { break; }                   // a record has one mail result per node; the next mail is asked for in the next round
        }
        // ---- name: ask every node about a name registered on the chain; a node that names the correct owner gets the name share
        let names_ = get_json(&format!("{}/name-list", open_), 3000).and_then(|l| l.as_array().cloned()).unwrap_or_default();
        if !names_.is_empty() {
            let name = escape(names_[random_order(names_.len())].as_str().unwrap_or(""));
            let correct = get_json(&format!("{}/name/{}", open_, name), 3000).and_then(|d| d["sahip"].as_str().map(|s| s.to_string()));
            if let Some(correct) = correct {
                for url in &self.nodes {
                    let c = if states.contains_key(url) { get_json(&format!("{}/name/{}", url, name), 3000) } else { None };
                    add(&mut result, url, "isim", c.as_ref().and_then(|c| c["sahip"].as_str()) == Some(correct.as_str()));
                }
            }
        }
        // ---- write the results to the chain
        let rules = get_json(&format!("{}/rules", open_), 3000);
        if let Some(k) = rules.as_ref().filter(|k| k["proberRecordHeight"].as_i64().unwrap_or(0) != 0) {
            self.network = k["network"].as_str().filter(|a| !a.is_empty()).map(String::from);
            self.outbox.depth = k["stateDepth"].as_i64();
            self.report(&result);
            if !self.outbox.push(result.into_iter().map(|o| probes::Outcome { address: o.address, work: o.work, success: o.success }).collect()) { println!("{} prober WARNING: {} rounds wait for the chain; the oldest is given up", clock(), probes::WAITING); }
            return self.hand_over();
        }
        if self.seq.is_none() || self.kind % 10 == 0 { if let Some(s) = get_json(&format!("{}/seq/{}", open_, self.k.address), 3000).and_then(|s| s["sira"].as_i64()) { self.seq = Some(s); } }
        let mut seq = match self.seq { Some(s) => s, None => return };
        // the network name is read from the node's rules (on a named network a tx carries the network name); if the rules cannot be fetched, this round is not written
        let network: Option<String> = match rules { Some(k) => k.get("network").and_then(|v| v.as_str()).filter(|a| !a.is_empty()).map(String::from), None => return };
        for s in &result {
            let tx = self.k.signed(crate::wallet::add_network(vec![("tur", json!("deneme")), ("gon", json!(self.k.address)), ("dugum", json!(s.address)), ("is", json!(s.work)), ("basari", json!(s.success)), ("sira", json!(seq))], network.as_deref()));
            let (code_, data) = send_(&format!("{}/tx", open_), &json!({ "tx": tx }), 3000);
            if code_ == 200 && data.get("sonuc") == Some(&Value::Null) { seq += 1; self.seq = Some(seq); } else { self.seq = None; break; }
        }
        self.report(&result);
    }
    /// the round in the prober's own log
    fn report(&self, result: &[Outcome]) {
        let remaining: Vec<String> = result.iter().filter(|s| !s.success).map(|s| format!("{} {}", &s.url[s.url.len().saturating_sub(4)..], s.work)).collect();
        if !remaining.is_empty() { println!("{} prober FAILED: {}", clock(), remaining.join(", ")); }
        else if self.kind % 20 == 0 { println!("{} prober {} probes ok ({} nodes)", clock(), result.len(), self.nodes.len()); }
    }
    /// Sends what waits in the outbox, as far as the first node that answers can take it now. The node is not trusted with more than it is
    /// otherwise: a record names its list by a digest, so a wrong list makes a record the chain refuses, not results for other nodes.
    fn hand_over(&mut self) {
        let k = &self.k;
        let mut answered = false;
        let view = self.nodes.iter().find_map(|u| { let v = get_json(&format!("{}/probe-list/{}", u, k.address), 3000)?; answered = true; Some((u.clone(), View::from_json(&v)?)) });
        let Some((url, view)) = view else {
            if answered { println!("{} prober WARNING: no node says what a record needs; update the node", clock()); }
            return;
        };
        self.compact = view.compact;
        let notes = self.outbox.step(k, &view, self.network.as_deref(), |tx| {
            let (code_, data) = send_(&format!("{}/tx", url), &json!({ "tx": tx }), 3000);
            match (code_, data.get("sonuc")) { (200, Some(Value::Null)) => Answer::Taken, (200, Some(Value::String(why))) => Answer::Refused(why.clone()), _ => Answer::Unknown }
        });
        for n in notes { println!("{} prober WARNING: {}", clock(), n); }
    }
    /// waits for the next round, and meanwhile follows what is not in the chain yet
    fn wait(&mut self, interval: Duration) {
        let (end, look) = (Instant::now() + interval, Duration::from_secs_f64((interval.as_secs_f64() / 3.0).clamp(0.5, LOOK)));
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() { return; }
            std::thread::sleep(if self.outbox.is_empty() { left } else { left.min(look) });
            if !self.outbox.is_empty() && Instant::now() < end { self.hand_over(); }
        }
    }
}

pub fn run(o: HashMap<String, String>) {
    let path_ = match o.get("key") { Some(y) => y.clone(), None => { eprintln!("usage: jjnet prober --nodes <url,url> --key <file> [--interval 900] | --key <file> --address"); std::process::exit(1); } };
    let identity = match Identity::from_file(Path::new(&path_)) { Ok(k) => k, Err(e) => { eprintln!("ERROR: {}", e); std::process::exit(1); } };
    let k = account_from_seed(identity.seed());
    if o.contains_key("address") { println!("{}", k.address); return; }
    // --exit-with-parent: the prober exits when the launching program closes (stdin pipe closes); tests start it this way
    if o.contains_key("exit-with-parent") { std::thread::spawn(|| { let mut t = [0u8; 64]; while matches!(std::io::Read::read(&mut std::io::stdin(), &mut t), Ok(n) if n > 0) {} std::process::exit(0); }); }
    let nodes: Vec<String> = o.get("nodes").map(|d| d.split(',').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect()).unwrap_or_default();
    let number = |name: &str, v: f64| o.get(name).and_then(|x| x.parse::<f64>().ok()).filter(|x| *x > 0.0).unwrap_or(v);
    let interval = Duration::from_millis((number("interval", DEFAULT_INTERVAL) * 1000.0) as u64);
    let (mail_secret, mail_public) = derive_mailbox(&random32(), 0);            // new on every start, only for probe mails
    println!("{} prober started, address {} nodes {}", clock(), &k.address[24..36], nodes.len());
    let mut d = Prober { k, nodes, mail_wait: number("mail-wait", 4.0) as i64, known: HashMap::new(), pages: HashMap::new(), page_order: VecDeque::new(), mail_secret, mail_public, mail_queue: VecDeque::new(), seq: None, kind: 0, last_page: -1_000_000_000, outbox: Outbox::default(), network: None, compact: false };
    loop { d.one_kind(); d.kind += 1; d.wait(interval); }
}

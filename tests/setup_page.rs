// The first-run setup (src/setup.rs): who may talk to the page (key, Host, Origin, token), what a choice leads to, and the same questions in a
// terminal. Nothing here starts a node or opens a browser.
// Run: cargo test --release --test setup_page
mod common;
use common::{checkpoint, trust, Dir, Key};
use jj_core::join::{Record, Trust};
use jj_core::setup::{english, plan, serve, terminal, Answer, Choice, Kind, Page, Request, TEXTS, WRONG_KEYS};
use std::collections::{BTreeMap, BTreeSet};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const PORT: u16 = 40_123;
const GOOD: &str = "http://192.0.2.1:7801";
const EVIL: &str = "http://192.0.2.66:7801";
fn rules() -> Value { json!({ "timedHeight": 1, "blockTime": 1000, "p2pEncryption": "require", "network": "join-1", "strictBlockHeight": 1, "feeHeight": 1 }) }
fn altered() -> Value { let mut r = rules(); r["p2pEncryption"] = json!("off"); r }
/// what the nodes at these addresses answer; nothing goes over the network
fn fetch(url: &str) -> Option<Value> { match url { GOOD => Some(rules()), EVIL => Some(altered()), _ => None } }
fn page() -> Page { Page::new(Trust::shipped(), PORT, fetch) }
fn key_of(p: &Page) -> String { p.address().split_once('#').unwrap().1.to_string() }
fn post(path: &str, token: &str, body: Value) -> Request {
    let h = [("Host", "127.0.0.1:40123"), ("Origin", "http://127.0.0.1:40123"), ("Sec-Fetch-Site", "same-origin"), ("Content-Type", "application/json"), ("X-JJ-Token", token)];
    Request { method: "POST".into(), path: path.into(), headers: h.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), body: body.to_string().into_bytes() }
}
fn set(q: &mut Request, name: &str, v: Option<&str>) { q.headers.retain(|(k, _)| k != name); if let Some(v) = v { q.headers.push((name.into(), v.into())); } }
fn json_of(a: &Answer) -> Value { serde_json::from_slice(&a.body).unwrap() }
fn open(p: &mut Page) -> String { let k = key_of(p); json_of(&p.handle(&post("/api/open", "", json!({ "key": k }))))["token"].as_str().unwrap().to_string() }

// ---------------------------------------------------------------- who may talk to the page
#[test]
fn the_key_of_the_address_works_once() {
    let mut p = page();
    let k = key_of(&p);
    assert!(p.address().starts_with("http://127.0.0.1:40123/#") && k.len() == 64 && k != key_of(&page()), "a fragment, new every time");
    let a = p.handle(&post("/api/open", "", json!({ "key": "0".repeat(64) })));
    assert_eq!((a.code, json_of(&a)["refused"].clone()), (403, json!("key")));
    for q in ["/api/info", "/api/check", "/api/start", "/api/state", "/api/close"] { for t in ["", k.as_str()] { assert_eq!(p.handle(&post(q, t, json!({}))).code, 403, "{q} without a token"); } }
    let t = open(&mut p);
    assert_ne!(t, k);
    assert_eq!(p.handle(&post("/api/info", &t, json!({}))).code, 200);
    let a = p.handle(&post("/api/open", "", json!({ "key": k })));
    assert_eq!((a.code, json_of(&a)["refused"].clone()), (403, json!("used")));
    assert_eq!(p.handle(&post("/api/info", &t, json!({}))).code, 200, "the open page goes on");
}
#[test]
fn another_host_or_origin_is_refused() {
    let mut p = page();
    let t = open(&mut p);
    let mut code = |name: &str, v: Option<&str>| { let mut q = post("/api/info", &t, json!({})); set(&mut q, name, v); p.handle(&q).code };
    for h in [None, Some("localhost:40123"), Some("evil.example:40123"), Some("127.0.0.1"), Some("127.0.0.1:40124"), Some("127.0.0.1:40123.evil.example")] { assert_eq!(code("Host", h), 403, "Host {h:?}"); }
    for o in [None, Some("null"), Some("http://evil.example"), Some("http://localhost:40123"), Some("https://127.0.0.1:40123"), Some("http://127.0.0.1:40124"), Some("http://127.0.0.1")] { assert_eq!(code("Origin", o), 403, "Origin {o:?}"); }
    for s in ["cross-site", "same-site", "none"] { assert_eq!(code("Sec-Fetch-Site", Some(s)), 403, "{s}"); }
    assert_eq!(code("Sec-Fetch-Site", None), 200, "an older browser does not send it");
    // a form of another site cannot send JSON
    for c in [None, Some("text/plain"), Some("application/x-www-form-urlencoded")] { assert_eq!(code("Content-Type", c), 415, "{c:?}"); }
    // a header given twice is not read as either
    let mut q = post("/api/info", &t, json!({})); q.headers.push(("host".into(), "evil.example".into()));
    assert_eq!(p.handle(&q).code, 403);
    // the static page too answers only to its own name, and nothing is done by a GET
    let get = |path: &str, host: &str| Request { method: "GET".into(), path: path.into(), headers: vec![("Host".into(), host.into())], body: Vec::new() };
    assert_eq!((p.handle(&get("/", "127.0.0.1:40123")).code, p.handle(&get("/", "evil.example:40123")).code), (200, 403));
    for path in ["/api/info", "/api/start", "/../Cargo.toml", "/page.js?x"] { assert_eq!(p.handle(&get(path, "127.0.0.1:40123")).code, 404, "{path}"); }
    let mut q = post("/api/info", &t, json!({})); q.method = "PUT".into();
    assert_eq!(p.handle(&q).code, 405);
}
#[test]
fn guessing_closes_the_setup() {
    let mut p = page();
    let k = key_of(&p);
    for _ in 0..WRONG_KEYS { assert!(!p.closed); p.handle(&post("/api/open", "", json!({ "key": "x" }))); }
    assert!(p.closed);
    assert_eq!(json_of(&p.handle(&post("/api/open", "", json!({ "key": k }))))["refused"], "closed", "the right key no longer helps");
    let mut p = page();
    let t = open(&mut p);
    assert!(p.handle(&post("/api/close", &t, json!({}))).code == 200 && p.closed);
}
#[test]
fn the_page_loads_nothing_from_elsewhere_and_asks_for_no_secret() {
    let mut p = page();
    let mut all = String::new();
    for path in ["/", "/page.css", "/page.js", "/texts.json"] {
        let a = p.handle(&Request { method: "GET".into(), path: path.into(), headers: vec![("Host".into(), "127.0.0.1:40123".into())], body: Vec::new() });
        all += &String::from_utf8(a.body).unwrap();
    }
    assert!(!all.contains("https://") && !all.contains("type=\"password\"") && !all.contains("innerHTML"));
    for (i, _) in all.match_indices("http://") { assert!(["http://203.0.113.5:7801", "http://127.0.0.1:"].iter().any(|u| all[i..].starts_with(u)), "{}", &all[i..i + 40]); }
    for f in ["instrument-serif.woff2", "jetbrains-mono.woff2", "OFL.txt"] {
        assert_eq!(p.handle(&Request { method: "GET".into(), path: format!("/fonts/{f}"), headers: vec![("Host".into(), "127.0.0.1:40123".into())], body: Vec::new() }).code, 200, "{f}");
    }
    assert!(include_str!("../assets/setup/fonts/OFL.txt").contains("SIL OPEN FONT LICENSE Version 1.1"));
}
#[test]
fn over_a_socket() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let page = Arc::new(Mutex::new(Page::new(Trust::shipped(), port, fetch)));
    let p2 = page.clone();
    let server = std::thread::spawn(move || serve(l, page.clone(), Arc::new(Mutex::new(Instant::now())), move || page.lock().unwrap().closed));
    let send = |text: &str| { let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap(); s.write_all(text.as_bytes()).unwrap(); let mut o = String::new(); let _ = s.read_to_string(&mut o); o };
    let a = send(&format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
    for h in ["HTTP/1.1 200 OK", "default-src 'none'", "frame-ancestors 'none'", "no-store", "nosniff", "Referrer-Policy: no-referrer"] { assert!(a.contains(h), "{h}"); }
    assert!(!a.to_lowercase().contains("access-control-allow"));
    assert!(send(&format!("GET / HTTP/1.1\r\nHost: evil.example:{port}\r\n\r\n")).starts_with("HTTP/1.1 403"));
    assert_eq!(send(&format!("POST /api/open HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 99999999\r\n\r\n")), "", "too large: no answer");
    p2.lock().unwrap().closed = true;
    server.join().unwrap();
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err(), "closed after use");
}

// ---------------------------------------------------------------- what a choice leads to
fn choice(kind: Kind, d: &Dir) -> Choice { Choice { kind, dir: d.0.join("node").to_string_lossy().into(), network: "join-1".into(), block_time: "60".into(), ..Choice::default() } }
fn field(t: &Trust, c: &Choice) -> &'static str { plan(t, c, &fetch).map(|_| "none").unwrap_or_else(|p| p.field) }
#[test]
fn only_the_rules_with_the_given_hash_are_taken() {
    let d = Dir::new("plan-hash");
    let t = Trust::shipped();
    let c = Choice { rules_hash: jj_core::rules::hash(&rules()), peers: format!("{EVIL}, 192.0.2.1:7801"), ..choice(Kind::Rules, &d) };
    // one lying node does not stop the honest one
    let p = plan(&t, &c, &fetch).unwrap();
    assert_eq!(p.rules, Some(rules()));
    assert!(p.checks.iter().any(|c| c.what == "w_checkpoint" && c.warn && c.key == "c_no_checkpoint"), "says that there is no checkpoint");
    assert!(!d.0.join("node").exists(), "a check writes nothing");
    let e = plan(&t, &Choice { peers: EVIL.into(), ..c.clone() }, &fetch).unwrap_err();
    assert!(e.field == "rulesHash" && e.key == "p_rules_wrong" && e.values.contains(&jj_core::rules::hash(&altered())), "{e:?}");
    assert_eq!(field(&t, &Choice { peers: "http://192.0.2.9:1".into(), ..c.clone() }), "peers", "nobody answers");
    for (f, c) in [("peers", Choice { peers: "".into(), ..c.clone() }), ("peers", Choice { peers: "https://a:1".into(), ..c.clone() }), ("peers", Choice { peers: "a".into(), ..c.clone() }), ("rulesHash", Choice { rules_hash: "ab".into(), ..c.clone() }), ("rulesHash", Choice { rules_hash: "".into(), ..c.clone() })] { assert_eq!(field(&t, &c), f); }
    // a rules file: with the hash it must fit, and the nodes must follow the same rules
    let f = Choice { rules_hash: String::new(), rules_file: rules().to_string(), peers: GOOD.into(), ..c.clone() };
    assert_eq!(plan(&t, &f, &fetch).unwrap().rules, Some(rules()));
    assert_eq!(field(&t, &Choice { rules_file: altered().to_string(), ..c.clone() }), "rulesFile");
    assert_eq!(field(&t, &Choice { rules_file: "[]".into(), ..f.clone() }), "rulesFile");
    assert_eq!(field(&t, &Choice { peers: EVIL.into(), ..f.clone() }), "peers");
    assert!(plan(&t, &Choice { peers: "192.0.2.9:1".into(), ..f }, &fetch).unwrap().checks.iter().any(|c| c.what == "w_nodes" && c.warn));
}
#[test]
fn a_known_network_needs_its_checkpoint_here_too() {
    let d = Dir::new("plan-known");
    let (k, r) = (Key::throwaway(), rules());
    let c = choice(Kind::Catalogue, &d);
    let without = trust("join-1", &r, &[GOOD], None, &[&k]);
    let e = plan(&without, &c, &fetch).unwrap_err();
    assert!(e.field == "fromGenesis" && e.key == "p_checkpoint_none" && e.detail.as_ref().unwrap().starts_with("CHECKPOINT MISSING"), "{e:?}");
    let p = plan(&without, &Choice { from_genesis: true, ..c.clone() }, &fetch).unwrap();
    assert!(p.record.from_genesis && p.record.checkpoint.is_none());
    // joining the same network by its hash is no way around it
    let by_hash = Choice { rules_hash: jj_core::rules::hash(&r), peers: GOOD.into(), ..choice(Kind::Rules, &d) };
    assert_eq!(field(&without, &by_hash), "fromGenesis");
    let file = k.file(&checkpoint("join-1", &r, 900, &"a".repeat(64), "2026-12-01"));
    let with = trust("join-1", &r, &[GOOD], Some(&file), &[&k]);
    for c in [&c, &by_hash] { assert_eq!(plan(&with, c, &fetch).unwrap().record.checkpoint, Some((900, "a".repeat(64)))); }
    // its seeds serve wrong rules, or nobody answers; unknown; a new network with its name
    assert!(plan(&trust("join-1", &r, &[EVIL], Some(&file), &[&k]), &c, &fetch).unwrap_err().key == "p_rules_wrong");
    assert_eq!(field(&trust("join-1", &r, &[], Some(&file), &[&k]), &c), "network");
    assert_eq!(field(&Trust::shipped(), &c), "network");
    assert_eq!(field(&with, &choice(Kind::New, &d)), "network");
}
#[test]
fn a_new_network_and_the_folder() {
    let d = Dir::new("plan-new");
    let t = Trust::shipped();
    let c = Choice { mine: true, ..choice(Kind::New, &d) };
    let p = plan(&t, &c, &fetch).unwrap();
    p.write().unwrap();
    let o = |k: &str| p.options[k].as_str();
    assert_eq!((o("network"), o("block-time"), o("mine"), o("data"), o("port")), ("join-1", "60", "1", c.dir.as_str(), p.port.to_string().as_str()));
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(64);
    assert_eq!((o("mining-thread"), p.options.len()), ((cores / 2).max(1).to_string().as_str(), 6), "half the cores");
    assert_eq!(Record::load(&d.0.join("node")), Ok(Some(p.record.clone())));
    assert!(!d.0.join("node/rules.json").exists(), "the node makes the rules from the options");
    // started from the folder alone (a double-click after a setup that was cut short) the first run makes the same network, not one without a name
    let mut alone = std::collections::HashMap::from([("data".to_string(), c.dir.clone())]);
    Record::load(&d.0.join("node")).unwrap().unwrap().fill(&mut alone);
    assert_eq!(alone, p.options);
    // the folder is not empty now; a wallet or another node in it is never touched
    assert_eq!(field(&t, &c), "dir");
    for dir in ["", "node", "./node"] { assert_eq!(field(&t, &Choice { dir: dir.into(), ..c.clone() }), "dir", "{dir}"); }
    std::fs::write(d.0.join("f"), "").unwrap();
    assert_eq!(field(&t, &Choice { dir: d.0.join("f").to_string_lossy().into(), ..c.clone() }), "dir");
    let fresh = Choice { dir: d.0.join("other").to_string_lossy().into(), ..c };
    for n in ["", "A", "a b", &"a".repeat(33)] { assert_eq!(field(&t, &Choice { network: n.into(), ..fresh.clone() }), "network", "{n}"); }
    for s in ["", "0", "3601", "1.5", "-1"] { assert_eq!(field(&t, &Choice { block_time: s.into(), ..fresh.clone() }), "blockTime", "{s}"); }
}
#[test]
fn the_page_checks_then_starts_once() {
    let d = Dir::new("page-start");
    let mut p = page();
    let t = open(&mut p);
    let dir = d.0.join("node");
    let mut body = json!({ "kind": "rules", "rulesHash": jj_core::rules::hash(&rules()), "peers": EVIL, "dir": dir.to_string_lossy(), "mine": false });
    let a = json_of(&p.handle(&post("/api/start", &t, body.clone())));
    assert_eq!(a["problem"]["field"], "rulesHash");
    assert!(p.started.is_none() && !dir.exists(), "nothing is written when a check fails, also without /api/check before");
    body["peers"] = json!(GOOD);
    assert!(json_of(&p.handle(&post("/api/check", &t, body.clone())))["checks"].as_array().unwrap().len() >= 6);
    assert!(p.started.is_none() && !dir.exists());
    assert_eq!(p.handle(&post("/api/state", &t, json!({}))).code, 409);
    assert_eq!(p.handle(&post("/api/start", &t, body.clone())).code, 200);
    let n = p.started.as_ref().unwrap();
    assert_eq!((n.options["peers"].as_str(), n.options["mine"].as_str(), n.options.len()), (GOOD, "0", 5));
    assert_eq!(std::fs::read_to_string(dir.join("rules.json")).unwrap(), rules().to_string());
    assert_eq!(p.handle(&post("/api/start", &t, body)).code, 409, "once");
    assert_eq!(p.handle(&post("/api/check", &t, json!({ "kind": "x" }))).code, 409);
}

// ---------------------------------------------------------------- the terminal
fn talk(t: &Trust, lines: &[&str]) -> (Option<std::collections::HashMap<String, String>>, String) {
    let mut out = Vec::new();
    let r = terminal(t, &mut (lines.join("\n") + "\n").as_bytes(), &mut out, &fetch);
    (r, String::from_utf8(out).unwrap())
}
#[test]
fn the_same_questions_in_a_terminal() {
    let d = Dir::new("terminal");
    let dir = d.0.join("node").to_string_lossy().to_string();
    let hash = jj_core::rules::hash(&rules());
    let (o, out) = talk(&Trust::shipped(), &["", "7", "1", "nonsense", "1", &hash, EVIL, &dir, "n", "1", &hash, GOOD, &dir, "n", "y"]);
    let o = o.unwrap();
    assert!(out.contains("There is no public JJ network yet") && out.contains("not a rules hash") && out.contains("Wrong rules, refused.") && out.contains("Next time: jjnet node --data"), "{out}");
    assert_eq!((o["peers"].as_str(), o["mine"].as_str(), o["data"].as_str()), (GOOD, "0", dir.as_str()));
    assert!(d.0.join("node/rules.json").exists());
    // giving up, and the end of the input
    for l in [&["q"][..], &["2", "q"], &["2"], &[]] { assert!(talk(&Trust::shipped(), l).0.is_none()); }
    let low = out.to_lowercase();
    assert!(!low.contains("password") && !low.contains("24 words"));
    // a known network without a checkpoint: only a written "yes"
    let (k, dir2) = (Key::throwaway(), d.0.join("second").to_string_lossy().to_string());
    let t = trust("join-1", &rules(), &[GOOD], None, &[&k]);
    let (o, out) = talk(&t, &["1", &dir2, "n", "y", "q"]);
    assert!(o.is_none() && out.contains("There is no valid signed checkpoint") && !d.0.join("second").exists(), "{out}");
    assert!(talk(&t, &["1", &dir2, "n", "yes", "y"]).0.is_some());
    assert!(Record::load(&d.0.join("second")).unwrap().unwrap().from_genesis);
}

// ---------------------------------------------------------------- the two languages
fn texts() -> BTreeMap<String, [String; 2]> { serde_json::from_str(TEXTS).unwrap() }
/// every quoted word in `source` that has the form of a text key
fn quoted(source: &str) -> BTreeSet<String> {
    source.split(['"', '\'']).filter(|w| !w.is_empty() && w.len() < 30 && w.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')).map(String::from).collect()
}
#[test]
fn every_text_is_there_in_both_languages() {
    let t = texts();
    let marks = |s: &str| (0..10).filter(|i| s.contains(&format!("{{{i}}}"))).collect::<Vec<_>>();
    for (k, [en, tr]) in &t {
        assert!(!en.trim().is_empty() && !tr.trim().is_empty(), "{k}");
        assert_eq!(marks(en), marks(tr), "{k}: the same values in both");
        assert!(en.contains('{') || en != tr, "{k}: not translated");
        assert!(en.chars().all(|c| !"ğışİĞŞ".contains(c)) || k == "language", "{k}: English");
    }
    // Turkish written without its letters would show up here
    let tr: String = t.values().map(|x| x[1].as_str()).collect();
    for c in "ğıİşçöüŞÇÖÜ".chars().filter(|c| !"İŞÇÖÜ".contains(*c)) { assert!(tr.contains(c), "{c}"); }
    // every key the program and the page name exists, and none is left over
    let (html, js) = (include_str!("../assets/setup/page.html"), include_str!("../assets/setup/page.js"));
    let rust = include_str!("../src/setup.rs");
    for k in quoted(rust).iter().filter(|k| ["c_", "p_", "w_"].iter().any(|p| k.starts_with(p))) { assert!(t.contains_key(k), "setup.rs: {k}"); }
    for a in ["data-t=\"", "data-p=\"", "data-a=\""] { for k in html.split(a).skip(1).map(|x| x.split('"').next().unwrap()) { assert!(t.contains_key(k), "page.html: {k}"); } }
    let used: BTreeSet<String> = [quoted(rust), quoted(html), quoted(js)].into_iter().flatten().collect();
    for k in t.keys() { assert!(used.contains(k) || (k.starts_with("s_") && k.ends_with("_text") && used.contains(k.trim_end_matches("_text"))), "nobody shows {k}"); }
    for k in used.iter().filter(|k| k.starts_with("s_") || k.starts_with("q_") || k.starts_with("run_") || k.starts_with("net_")) { assert!(t.contains_key(k), "page.js: {k}"); }
}
#[test]
fn no_text_stands_in_the_page_itself() {
    // between two tags of the page there is only the mark; everything else comes by key. (noscript has both languages.)
    let html = include_str!("../assets/setup/page.html");
    let (before, rest) = html.split_once("<noscript>").unwrap();
    let body = format!("{}{}", before.split_once("<body").unwrap().1, rest.split_once("</noscript>").unwrap().1);
    let words: Vec<&str> = body.split('<').filter_map(|x| x.split_once('>')).map(|x| x.1.trim()).filter(|x| !x.is_empty()).collect();
    assert_eq!(words, ["JJ"]);
    for a in ["title=", "aria-label=", "alt="] { assert!(!html.contains(a), "{a}"); }
    // what the script puts in as plain text is data: a label, a path, a hash, a command
    let js = include_str!("../assets/setup/page.js");
    for l in js.lines().filter(|l| l.contains("textContent = '")) { assert!(l.contains("textContent = ''"), "{l}"); }
}
#[test]
fn what_the_program_says_to_the_page_is_keys_and_values() {
    let d = Dir::new("keys");
    let t = texts();
    let known = |k: &Value| t.contains_key(k.as_str().unwrap());
    let mut p = page();
    let token = open(&mut p);
    let mut ask = |body: Value| json_of(&p.handle(&post("/api/check", &token, body)));
    let dir = d.0.join("node").to_string_lossy().to_string();
    for body in [json!({ "kind": "new", "network": "a", "blockTime": "60", "dir": dir }), json!({ "kind": "rules", "rulesFile": rules().to_string(), "peers": "192.0.2.9:1", "dir": dir }), json!({ "kind": "rules", "rulesHash": jj_core::rules::hash(&rules()), "peers": GOOD, "dir": dir, "mine": true })] {
        for c in ask(body)["checks"].as_array().unwrap() { assert!(known(&c["what"]) && known(&c["key"]) && c.get("text").is_none(), "{c}"); }
    }
    for body in [json!({ "kind": "new", "dir": dir }), json!({ "kind": "new", "network": "a", "blockTime": "60", "dir": "x" }), json!({ "kind": "rules", "peers": GOOD, "dir": dir }), json!({ "kind": "catalogue", "network": "x", "dir": dir }),
        json!({ "kind": "rules", "rulesFile": "{\"finalityV2Height\":5}", "peers": "192.0.2.9:1", "dir": dir }), json!({ "kind": "new", "network": "a", "blockTime": "60", "dir": std::env::current_exe().unwrap().to_string_lossy() })] {
        let e = ask(body.clone())["problem"].clone();
        assert!(known(&e["key"]) && e["values"].is_array() && e.as_object().unwrap().len() == 3, "{body}: {e}");
    }
    assert_eq!(english("p_peer_bad", &["x".into()]), "'x' is not a node address. It looks like http://203.0.113.5:7801");
}
#[test]
fn an_old_checkpoint_says_what_to_do() {
    let d = Dir::new("old");
    let (k, r) = (Key::throwaway(), rules());
    let old = k.file(&checkpoint("join-1", &r, 900, &"a".repeat(64), "2020-01-01"));
    let p = plan(&trust("join-1", &r, &[GOOD], Some(&old), &[&k]), &choice(Kind::Catalogue, &d), &fetch).unwrap();
    let c = p.checks.iter().find(|c| c.key == "c_checkpoint_old").unwrap();
    assert!(c.warn && c.values[0].parse::<i64>().unwrap() > 2000);
    assert!(english(c.key, &c.values).contains("Get a newer release") && texts()["c_checkpoint_old"][1].contains("yeni sürüm"));
}

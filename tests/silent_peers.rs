// Peers that name a tip, and votes, and never give the block: each request for it costs the full wait. The honest peer beside them must still be asked often.
// Run: cargo test --release --test silent_peers   (about 2 minutes)
use jj_core::client::get_json;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TIP: &str = "ab";
/// when this one was asked for the block of its tip; how often for its votes, and for a block of a vote
#[derive(Default)]
struct Asked { tips: Mutex<Vec<Instant>>, refused: bool, tip_block: Mutex<Vec<Instant>>, votes: AtomicUsize, vote_block: AtomicUsize }
impl Asked { fn times(&self) -> Vec<Instant> { self.tip_block.lock().unwrap().clone() } }
fn liar() -> (String, Arc<Asked>) { liar_(false) }
/// `refused`: it gives something for the block of its tip at once, which no node takes
fn liar_(refused: bool) -> (String, Arc<Asked>) {
    let asked = Arc::new(Asked { refused, ..Default::default() });
    let a = asked.clone();
    (fake(move |s| { answer(s, &a); }), asked)
}
fn fake(answer: impl Fn(TcpStream) + Clone + Send + 'static) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || for s in l.incoming().flatten() { let f = answer.clone(); std::thread::spawn(move || f(s)); });
    url
}
fn answer(mut s: TcpStream, a: &Asked) -> Option<()> {
    let mut first = String::new();
    BufReader::new(s.try_clone().ok()?).read_line(&mut first).ok()?;
    let path = first.split(' ').nth(1)?.to_string();
    let v = if path == "/tip" { a.tips.lock().unwrap().push(Instant::now()); json!({ "tepe": TIP.repeat(32), "yukseklik": 10_000_000 }) }
        else if path.starts_with("/finality-votes") { a.votes.fetch_add(1, Ordering::SeqCst); Value::Array((0..50).map(|i| json!({ "ozet": format!("{i:064x}"), "imzalar": [] })).collect()) }
        else if path.starts_with("/block/") {
            if path.contains(TIP) { a.tip_block.lock().unwrap().push(Instant::now()); if a.refused { return give(&mut s, &json!({ "hash": TIP.repeat(32) }).to_string()); } } else { a.vote_block.fetch_add(1, Ordering::SeqCst); }
            std::thread::sleep(Duration::from_secs(30)); // the connection stays open, and nothing comes
            return None;
        } else { return write!(s, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").ok(); }.to_string();
    give(&mut s, &v)
}
fn give(s: &mut TcpStream, v: &str) -> Option<()> { write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", v.len(), v).ok() }
/// A peer that names a tip of its own and the rules `rules`, and has no blocks; nothing at all while `on` is false
fn talker(rules: String, on: Arc<AtomicBool>) -> String {
    fake(move |mut s| {
        let mut first = String::new();
        let _ = BufReader::new(s.try_clone().unwrap()).read_line(&mut first);
        let v = if first.contains(" /tip ") { json!({ "tepe": TIP.repeat(32), "yukseklik": 10_000_000 }).to_string() } else if first.contains(" /rules ") { rules.clone() } else { String::new() };
        if v.is_empty() || !on.load(Ordering::SeqCst) { let _ = write!(s, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"); } else { give(&mut s, &v); }
    })
}
fn rules_of(node: &str) -> String { get_json(&format!("{node}/rules")).expect("the node's rules").to_string() }
fn has(node: &str, peer: &str) -> bool { get_json(&format!("{node}/peers")).and_then(|l| l.as_array().cloned()).unwrap_or_default().iter().any(|p| p == peer) }
fn announce(node: &str, url: &str) { jj_core::client::request("POST", &format!("{node}/peer"), Some(&json!({ "kimden": url }).to_string()), 10_000).expect("the node answers"); }
/// Below the range from which the system gives out ports by itself, and another part of it for each process; the gateway takes the port ten above
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let base = 12_000 + (std::process::id() % 200) as u16 * 40;
    for _ in 0..20 {
        let i = NEXT.fetch_add(1, Ordering::SeqCst) % 20;
        let p = base + i % 10 + i / 10 * 20;
        if [p, p + 10].iter().all(|p| TcpListener::bind(("127.0.0.1", *p)).is_ok()) { return p; }
    }
    panic!("no free port from {base} to {}", base + 39)
}
struct Net { dir: PathBuf, nodes: Vec<Child> }
impl Drop for Net {
    fn drop(&mut self) {
        for n in &mut self.nodes { let _ = n.kill(); let _ = n.wait(); }
        if std::thread::panicking() {
            for f in std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().map_or(false, |e| e == "out")) {
                let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap_or_default()).into_owned();
                let lines: Vec<&str> = text.lines().collect();
                println!("---- {}\n{}", f.display(), lines[lines.len().saturating_sub(40)..].join("\n"));
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Net {
    fn new(name: &str) -> Net {
        let dir = std::env::temp_dir().join(format!("jj-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Net { dir, nodes: Vec::new() }
    }
    fn start(&mut self, name: &str, more: &[&str]) -> String {
        let port = free_port();
        let out = std::fs::File::create(self.dir.join(format!("{name}.out"))).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.args(["node", "--p2p-encryption", "off", "--difficulty", "8", "--port", &port.to_string(), "--data"]).arg(self.dir.join(name)).args(more);
        self.nodes.push(c.env("LOCALAPPDATA", &self.dir).env("XDG_STATE_HOME", &self.dir).stdin(Stdio::null()).stdout(out.try_clone().unwrap()).stderr(out).spawn().unwrap());
        format!("http://127.0.0.1:{port}")
    }
}
/// None: no answer, or not ready yet
fn height(url: &str) -> Option<i64> { get_json(&format!("{url}/tip")).and_then(|t| t["yukseklik"].as_i64()) }
fn until(what: &str, seconds: u64, f: impl Fn() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed().as_secs() < seconds, "waited {seconds} s for: {what}"); std::thread::sleep(Duration::from_millis(200)); } }

#[test]
fn several_liars_do_not_keep_a_node_from_the_honest_chain() {
    let mut n = Net::new("silent");
    let honest = n.start("h", &["--discovery", "0", "--block-time", "1"]);
    until("the honest node has blocks", 60, || height(&honest) >= Some(5));
    std::fs::create_dir_all(n.dir.join("v")).unwrap();
    std::fs::copy(n.dir.join("h").join("rules.json"), n.dir.join("v").join("rules.json")).unwrap();
    let liars: Vec<_> = (0..4).map(|i| liar_(i == 0)).collect();
    let peers = liars.iter().map(|l| l.0.clone()).chain([honest.clone()]).collect::<Vec<_>>().join(",");
    // nobody knows the address of this node, so blocks come to it only when it asks
    let node = n.start("v", &["--discovery", "0", "--peers", &peers, "--mine", "0"]);
    until("the node opens", 30, || height(&node).is_some());
    until("every liar was asked for its tip twice", 120, || liars.iter().all(|l| l.1.times().len() >= 2));
    std::thread::sleep(Duration::from_secs(3)); // the last one of them still holds the node
    // from here on a round costs 2.5 s for each of the five, and no wait for a block that does not come
    let (start, h0, n0) = (Instant::now(), height(&honest).expect("the honest node answers"), height(&node).expect("the node answers"));
    let (mut looks, mut behind) = (0, 0);
    while start.elapsed() < Duration::from_secs(30) {
        if let (Some(h), Some(v)) = (height(&honest), height(&node)) { looks += 1; behind = behind.max(h - v); }
        std::thread::sleep(Duration::from_millis(500));
    }
    let (h1, n1) = (height(&honest).expect("the honest node answers"), height(&node).expect("the node answers"));
    assert!(looks >= 10 && h1 >= h0 + 10 && n1 >= n0 + 5, "{looks} looks, honest {h0} to {h1}, node {n0} to {n1}");
    println!("at most {behind} blocks behind; honest {h0} to {h1}, node {n0} to {n1}");
    for (_, a) in &liars {
        let t = a.times();
        // the first failure is forgiven, the second one is not
        // its tip is asked for all the same: it goes on counting as one that answers
        assert!(t.len() >= 2 && a.tips.lock().unwrap().iter().any(|x| *x > t[1] + Duration::from_secs(5)), "not asked for its tip any more");
        assert!(t.windows(2).skip(1).all(|w| w[1] - w[0] >= Duration::from_secs(55)), "asked again after {:?}", t.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
    }
    // votes: after the first block that does not come, the others of that list are not asked for
    let (blocks, lists) = (liars.iter().map(|l| l.1.vote_block.load(Ordering::SeqCst)).sum::<usize>(), liars.iter().map(|l| l.1.votes.load(Ordering::SeqCst)).sum::<usize>());
    assert!(lists >= 3 && blocks <= lists, "{lists} lists, {blocks} blocks");
}

/// Four peers name their tip each time, and take five seconds over it: whoever answers at once is asked in between all the same, and the slow ones still count
#[test]
fn peers_that_name_their_tip_slowly_do_not_hold_the_others_up() {
    let mut n = Net::new("slow");
    let named = |pause: u64| {
        let times = Arc::new(Mutex::new(Vec::new()));
        let t = times.clone();
        (fake(move |mut s| {
            let mut first = String::new();
            let _ = BufReader::new(s.try_clone().unwrap()).read_line(&mut first);
            if !first.contains(" /tip ") { let _ = write!(s, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"); return; }
            t.lock().unwrap().push(Instant::now());
            // a little all the time: no single read waits for long
            let v = json!({ "tepe": TIP.repeat(32), "yukseklik": 0 }).to_string();
            if write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", v.len()).is_err() { return; }
            for part in v.as_bytes().chunks(v.len() / 9) { std::thread::sleep(Duration::from_millis(pause)); if s.write_all(part).is_err() { return; } }
        }), times)
    };
    let (slow, quick): (Vec<_>, _) = ((0..4).map(|_| named(500)).collect(), named(0));
    let peers = slow.iter().map(|s| s.0.clone()).chain([quick.0.clone()]).collect::<Vec<_>>().join(",");
    let node = n.start("n", &["--discovery", "0", "--block-time", "1", "--mine", "0", "--peers", &peers]);
    until("the node opens", 30, || height(&node).is_some());
    until("every slow one was asked twice", 120, || slow.iter().all(|s| s.1.lock().unwrap().len() >= 2));
    std::thread::sleep(Duration::from_secs(6)); // the last one of them still holds the node
    let start = Instant::now();
    std::thread::sleep(Duration::from_secs(25));
    // by turns it would be once in 32 seconds
    let asked = quick.1.lock().unwrap().iter().filter(|t| **t > start).count();
    assert!(asked >= 4, "asked {asked} times in 25 s");
    assert_eq!(get_json(&format!("{node}/live")).unwrap()["answering"], json!(5));
}

/// A peer that is the only one of any use is asked again at once, however often it failed: an address where nobody answers beside it changes nothing
#[test]
fn the_only_useful_peer_is_asked_again_in_the_next_round() {
    let mut n = Net::new("useful");
    let (useful, asked) = liar();
    // it takes the connection and says nothing; kept to the end, so that nobody else gets its port
    let mute = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead = format!("http://{}", mute.local_addr().unwrap());
    let node = n.start("n", &["--discovery", "0", "--block-time", "1", "--mine", "0", "--peers", &format!("{useful},{dead}")]);
    until("the node opens", 30, || height(&node).is_some());
    until("asked four times", 90, || asked.times().len() >= 4);
    let gaps: Vec<_> = asked.times().windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.iter().all(|g| *g < Duration::from_secs(30)), "{gaps:?}");
    // and it still counts as one that answers
    assert_eq!(get_json(&format!("{node}/live")).unwrap()["answering"], json!(1));
}

/// Anybody can announce addresses where nobody answers. Whoever is announced after them is still asked soon
#[test]
fn addresses_that_do_not_answer_do_not_hold_up_the_next_one() {
    let mut n = Net::new("announced");
    let node = n.start("n", &["--block-time", "1", "--mine", "0", "--discovery-interval", "2"]);
    until("the node opens", 30, || height(&node).is_some());
    // they take the connection and say nothing
    let mute: Vec<TcpListener> = (0..40).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
    for m in &mute { announce(&node, &format!("http://{}", m.local_addr().unwrap())); }
    let last = TcpListener::bind("127.0.0.1:0").unwrap();
    last.set_nonblocking(true).unwrap();
    announce(&node, &format!("http://{}", last.local_addr().unwrap()));
    until("the address announced last is asked", 30, || last.accept().is_ok());
}

/// A peer names one address twenty times: it is not asked by ten threads at once
#[test]
fn an_address_named_many_times_is_asked_once() {
    let mut n = Net::new("many");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let a = asked.clone();
    let mute = fake(move |s| { a.lock().unwrap().push(Instant::now()); std::thread::sleep(Duration::from_secs(10)); drop(s); });
    let list = json!(vec![mute; 20]).to_string();
    let peer = fake(move |mut s| {
        let mut first = String::new();
        let _ = BufReader::new(s.try_clone().unwrap()).read_line(&mut first);
        let (code, v) = if first.contains(" /peers") { ("200 OK", list.as_str()) } else { ("404 Not Found", "") };
        let _ = write!(s, "HTTP/1.1 {code}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}", v.len());
    });
    n.start("n", &["--block-time", "1", "--mine", "0", "--discovery-interval", "2", "--peers", &peer]);
    until("the address is asked", 60, || !asked.lock().unwrap().is_empty());
    std::thread::sleep(Duration::from_secs(2));
    let t = asked.lock().unwrap().clone();
    assert_eq!(t.iter().filter(|x| **x - t[0] < Duration::from_millis(1000)).count(), 1);
}

/// All places for announced peers are taken, and somebody announces the seed again and again: it still comes in, as one that the node chose itself
#[test]
fn an_announced_seed_still_comes_in() {
    let mut n = Net::new("seed");
    // the seed needs the node's rules, and the node is told the seed at its start
    let (rules, on) = (Arc::new(Mutex::new(String::new())), Arc::new(AtomicBool::new(false)));
    let (r, o) = (rules.clone(), on.clone());
    let seed = fake(move |mut s| {
        let mut first = String::new();
        let _ = BufReader::new(s.try_clone().unwrap()).read_line(&mut first);
        let v = if first.contains(" /tip ") { json!({ "tepe": TIP.repeat(32), "yukseklik": 1 }).to_string() } else if first.contains(" /rules ") { r.lock().unwrap().clone() } else { String::new() };
        if v.is_empty() || !o.load(Ordering::SeqCst) { let _ = write!(s, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"); } else { give(&mut s, &v); }
    });
    let node = n.start("n", &["--block-time", "1", "--mine", "0", "--discovery-interval", "3", "--max-incoming", "1", "--seeds", &seed]);
    until("the node opens", 30, || height(&node).is_some());
    *rules.lock().unwrap() = rules_of(&node);
    let first = talker(rules_of(&node), Arc::new(AtomicBool::new(true)));
    announce(&node, &first);
    until("the place for announced peers is taken", 30, || has(&node, &first));
    // it stands in the list of announced addresses in every round
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(4) { announce(&node, &seed); std::thread::sleep(Duration::from_millis(200)); }
    on.store(true, Ordering::SeqCst);
    until("the seed is a peer", 30, || { announce(&node, &seed); has(&node, &seed) });
    assert!(has(&node, &first), "and not in the place of the other one");
}

/// A peer that names a tip and has no blocks is still one that answers: it is not dropped
#[test]
fn a_peer_without_blocks_is_not_dropped() {
    let mut n = Net::new("kept");
    let node = n.start("n", &["--block-time", "1", "--mine", "0", "--discovery-interval", "1", "--peer-drop", "8"]);
    until("the node opens", 30, || height(&node).is_some());
    let on = Arc::new(AtomicBool::new(true));
    let peer = talker(rules_of(&node), on.clone());
    announce(&node, &peer);
    until("it is a peer", 30, || has(&node, &peer));
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) { assert!(has(&node, &peer), "dropped after {:?}", t.elapsed()); std::thread::sleep(Duration::from_millis(500)); }
    // and one that says nothing is
    on.store(false, Ordering::SeqCst);
    until("it is dropped", 40, || !has(&node, &peer));
}

/// A peer votes for blocks whose chain the node does not have, and gives what is below them one by one, each after two seconds. The search takes its time; the
/// node goes on asking for votes meanwhile, and in the end it has the chain
#[test]
fn votes_for_blocks_without_a_chain_do_not_hold_the_node() {
    let mut n = Net::new("orphans");
    let other = n.start("o", &["--discovery", "0", "--block-time", "1"]);
    until("the other chain has blocks", 90, || height(&other) >= Some(14));
    let (mut chain, mut hash) = (Vec::new(), get_json(&format!("{other}/tip")).unwrap()["tepe"].as_str().unwrap().to_string());
    while let Some(b) = get_json(&format!("{other}/block/{hash}")).filter(|b| b["yukseklik"].as_i64() > Some(0)) {
        let below = b["onceki"].as_str().unwrap().to_string();
        chain.push((hash, b));
        hash = below;
    }
    let top = chain[0].1["yukseklik"].as_i64();
    assert!(chain.len() >= 10, "{} blocks", chain.len());
    std::fs::create_dir_all(n.dir.join("v")).unwrap();
    std::fs::copy(n.dir.join("o").join("rules.json"), n.dir.join("v").join("rules.json")).unwrap();
    let lists = Arc::new(Mutex::new(Vec::new()));
    let l = lists.clone();
    let votes = Value::Array(chain.iter().step_by(2).map(|(h, b)| json!({ "ozet": h, "yukseklik": b["yukseklik"], "imzalar": [] })).collect()).to_string();
    let peer = fake(move |mut s| {
        let mut line = String::new();
        let _ = BufReader::new(s.try_clone().unwrap()).read_line(&mut line);
        let v = if line.contains(" /finality-votes") { l.lock().unwrap().push(Instant::now()); Some(votes.clone()) }
            else { chain.iter().position(|(h, _)| line.contains(&format!("/block/{h} "))).map(|i| { if i > 0 { std::thread::sleep(Duration::from_secs(2)); } chain[i].1.to_string() }) };
        let _ = match v {
            Some(v) => write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{v}", v.len()),
            None => write!(s, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"),
        };
    });
    let node = n.start("v", &["--discovery", "0", "--mine", "0", "--peers", &peer]);
    until("the node opens", 30, || height(&node).is_some());
    until("it has the chain", 90, || height(&node) == top);
    let lists = lists.lock().unwrap();
    let gaps: Vec<_> = lists.windows(2).map(|w| w[1] - w[0]).collect();
    println!("until it had the chain, between two lists: {gaps:?}");
    assert!(gaps.len() >= 3 && gaps.iter().all(|g| *g < Duration::from_secs(12)), "{gaps:?}");
}

// Peers that name a tip, and votes, and never give the block: each request for it costs the full wait. The honest peer beside them must still be asked often.
// Run: cargo test --release --test silent_peers   (about 2 minutes)
use jj_core::client::get_json;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TIP: &str = "ab";
/// when this one was asked for the block of its tip; how often for its votes, and for a block of a vote
#[derive(Default)]
struct Asked { tip_block: Mutex<Vec<Instant>>, votes: AtomicUsize, vote_block: AtomicUsize }
impl Asked { fn times(&self) -> Vec<Instant> { self.tip_block.lock().unwrap().clone() } }
fn liar() -> (String, Arc<Asked>) {
    let asked = Arc::new(Asked::default());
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
    let v = if path == "/tip" { json!({ "tepe": TIP.repeat(32), "yukseklik": 10_000_000 }) }
        else if path.starts_with("/finality-votes") { a.votes.fetch_add(1, Ordering::SeqCst); Value::Array((0..50).map(|i| json!({ "ozet": format!("{i:064x}"), "imzalar": [] })).collect()) }
        else if path.starts_with("/block/") {
            if path.contains(TIP) { a.tip_block.lock().unwrap().push(Instant::now()); } else { a.vote_block.fetch_add(1, Ordering::SeqCst); }
            std::thread::sleep(Duration::from_secs(30)); // the connection stays open, and nothing comes
            return None;
        } else { return write!(s, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").ok(); }.to_string();
    write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", v.len(), v).ok()
}
/// Below the range from which the system gives out ports by itself, and another part of it for each process; the gateway takes the port ten above
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    loop {
        let p = 12_000 + (std::process::id() % 400) as u16 * 20 + NEXT.fetch_add(1, Ordering::SeqCst) % 10;
        if [p, p + 10].iter().all(|p| TcpListener::bind(("127.0.0.1", *p)).is_ok()) { return p; }
    }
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
    let liars: Vec<_> = (0..4).map(|_| liar()).collect();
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
        assert!(t.windows(2).skip(1).all(|w| w[1] - w[0] >= Duration::from_secs(55)), "asked again after {:?}", t.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>());
    }
    // votes: after the first block that does not come, the others of that list are not asked for
    let (blocks, lists) = (liars.iter().map(|l| l.1.vote_block.load(Ordering::SeqCst)).sum::<usize>(), liars.iter().map(|l| l.1.votes.load(Ordering::SeqCst)).sum::<usize>());
    assert!(lists >= 3 && blocks <= lists, "{lists} lists, {blocks} blocks");
}

/// A peer that is the only one of any use is asked again at once, however often it failed: an address where nobody answers beside it changes nothing
#[test]
fn the_only_useful_peer_is_asked_again_in_the_next_round() {
    let mut n = Net::new("useful");
    let (useful, asked) = liar();
    let dead = { let l = TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://{}", l.local_addr().unwrap()) };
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
    let announce = |url: &str| jj_core::client::request("POST", &format!("{node}/peer"), Some(&json!({ "kimden": url }).to_string()), 10_000).expect("the node answers");
    // they take the connection and say nothing
    let mute: Vec<TcpListener> = (0..40).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
    for m in &mute { announce(&format!("http://{}", m.local_addr().unwrap())); }
    let last = TcpListener::bind("127.0.0.1:0").unwrap();
    last.set_nonblocking(true).unwrap();
    announce(&format!("http://{}", last.local_addr().unwrap()));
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

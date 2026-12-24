// Peers that name a tip, and votes, and never give the block: each request for it costs the full wait. The honest peer beside them must still be asked often.
// Run: cargo test --release --test silent_peers   (about 80 s)
use jj_core::client::get_json;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TIP: &str = "ab";
/// how often this one was asked for the block of its tip, for its votes, and for a block of a vote
#[derive(Default)]
struct Asked { tip_block: AtomicUsize, votes: AtomicUsize, vote_block: AtomicUsize }
fn liar() -> (String, Arc<Asked>) {
    let (l, asked) = (TcpListener::bind("127.0.0.1:0").unwrap(), Arc::new(Asked::default()));
    let (url, a) = (format!("http://{}", l.local_addr().unwrap()), asked.clone());
    std::thread::spawn(move || for s in l.incoming().flatten() { let a = a.clone(); std::thread::spawn(move || answer(s, &a)); });
    (url, asked)
}
fn answer(mut s: TcpStream, a: &Asked) -> Option<()> {
    let mut first = String::new();
    BufReader::new(s.try_clone().ok()?).read_line(&mut first).ok()?;
    let path = first.split(' ').nth(1)?.to_string();
    let v = if path == "/tip" { json!({ "tepe": TIP.repeat(32), "yukseklik": 10_000_000 }) }
        else if path.starts_with("/finality-votes") { a.votes.fetch_add(1, Ordering::SeqCst); Value::Array((0..50).map(|i| json!({ "ozet": format!("{i:064x}"), "imzalar": [] })).collect()) }
        else if path.starts_with("/block/") {
            (if path.contains(TIP) { &a.tip_block } else { &a.vote_block }).fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(30)); // the connection stays open, and nothing comes
            return None;
        } else { return write!(s, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").ok(); }.to_string();
    write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", v.len(), v).ok()
}
struct Net { dir: PathBuf, nodes: Vec<Child> }
impl Drop for Net { fn drop(&mut self) { for n in &mut self.nodes { let _ = n.kill(); let _ = n.wait(); } let _ = std::fs::remove_dir_all(&self.dir); } }
impl Net {
    fn start(&mut self, name: &str, more: &[&str]) -> String {
        let port = loop { // the gateway takes the port ten above
            let p = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
            if p < 65_000 && [p, p + 10].iter().all(|p| TcpListener::bind(("127.0.0.1", *p)).is_ok()) { break p; }
        };
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.args(["node", "--p2p-encryption", "off", "--difficulty", "8", "--port", &port.to_string(), "--data"]).arg(self.dir.join(name)).args(more);
        self.nodes.push(c.env("LOCALAPPDATA", &self.dir).env("XDG_STATE_HOME", &self.dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
        format!("http://127.0.0.1:{port}")
    }
}
fn height(url: &str) -> i64 { get_json(&format!("{url}/tip")).and_then(|t| t["yukseklik"].as_i64()).unwrap_or(-1) }
fn until(what: &str, seconds: u64, f: impl Fn() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed().as_secs() < seconds, "waited {seconds} s for: {what}"); std::thread::sleep(Duration::from_millis(200)); } }

#[test]
fn several_liars_do_not_keep_a_node_from_the_honest_chain() {
    let dir = std::env::temp_dir().join(format!("jj-silent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("v")).unwrap();
    let mut n = Net { dir, nodes: Vec::new() };
    let honest = n.start("h", &["--discovery", "0", "--block-time", "1"]);
    until("the honest node has blocks", 60, || height(&honest) >= 5);
    std::fs::copy(n.dir.join("h").join("rules.json"), n.dir.join("v").join("rules.json")).unwrap();
    let liars: Vec<_> = (0..4).map(|_| liar()).collect();
    let peers = liars.iter().map(|l| l.0.clone()).chain([honest.clone()]).collect::<Vec<_>>().join(",");
    // nobody knows the address of this node, so blocks come to it only when it asks
    let node = n.start("v", &["--discovery", "0", "--peers", &peers, "--mine", "0"]);
    until("the node opens", 30, || height(&node) >= 0);
    let of = |f: fn(&Asked) -> &AtomicUsize| liars.iter().map(|l| f(&l.1).load(Ordering::SeqCst)).collect::<Vec<_>>();
    until("every liar was asked for its tip once", 90, || of(|a| &a.tip_block).iter().all(|c| *c > 0));
    std::thread::sleep(Duration::from_secs(7)); // the last one of them still holds the node, and a second try belongs to the same request
    until("the honest chain", 15, || height(&node) >= height(&honest) - 6);
    let (before, start, mut behind) = (of(|a| &a.tip_block), Instant::now(), 0);
    while start.elapsed() < Duration::from_secs(15) { behind = behind.max(height(&honest) - height(&node)); std::thread::sleep(Duration::from_millis(500)); }
    assert_eq!(of(|a| &a.tip_block), before, "no liar is asked again so soon");
    assert!(behind <= 12, "{behind} blocks behind"); // blocks come about once a second, and the node asks every 2.5 s
    // votes: after the first block that does not come, the others of that list are not asked for (a request may be tried twice)
    let (lists, blocks) = (of(|a| &a.votes).iter().sum::<usize>(), of(|a| &a.vote_block).iter().sum::<usize>());
    assert!(lists >= 3 && blocks <= 2 * lists, "{lists} lists, {blocks} blocks");
}

/// Anybody can announce addresses where nobody answers. Whoever is announced after them is still asked soon
#[test]
fn addresses_that_do_not_answer_do_not_hold_up_the_next_one() {
    let dir = std::env::temp_dir().join(format!("jj-announced-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut n = Net { dir, nodes: Vec::new() };
    let node = n.start("n", &["--block-time", "1", "--mine", "0", "--discovery-interval", "2"]);
    until("the node opens", 30, || height(&node) >= 0);
    let announce = |url: &str| jj_core::client::request("POST", &format!("{node}/peer"), Some(&json!({ "kimden": url }).to_string()), 10_000).expect("the node answers");
    // they take the connection and say nothing
    let mute: Vec<TcpListener> = (0..40).map(|_| TcpListener::bind("127.0.0.1:0").unwrap()).collect();
    for m in &mute { announce(&format!("http://{}", m.local_addr().unwrap())); }
    let last = TcpListener::bind("127.0.0.1:0").unwrap();
    last.set_nonblocking(true).unwrap();
    announce(&format!("http://{}", last.local_addr().unwrap()));
    until("the address announced last is asked", 30, || last.accept().is_ok());
}

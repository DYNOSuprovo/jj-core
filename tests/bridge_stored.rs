// Names of other networks that a node reads from its own disk: they resolve only after their owner was read again since the start.
// A real node, the real wallet, a model of the read endpoint, and a data folder into which somebody put lines of their own.
// Run: cargo test --release --test bridge_stored
use jj_core::bridge::bind_text;
use jj_core::client::request;
use jj_core::services::{write_address, Identity};
use secp256k1::{Message, PublicKey, Secp256k1, SecretKey};
use serde_json::{json, Value};
use sha3::{Digest, Keccak256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const NAME: &str = "somebody.x";
const T: i64 = 1_765_500_000_000;
fn keccak(v: &[u8]) -> [u8; 32] { Keccak256::digest(v).into() }
fn key(n: u8) -> SecretKey { SecretKey::from_slice(&[n; 32]).unwrap() }
fn owner(k: &SecretKey) -> String { format!("0x{}", hex::encode(&keccak(&PublicKey::from_secret_key(&Secp256k1::new(), k).serialize_uncompressed()[1..])[12..])) }
/// the line of the service file: `NAME` belongs to `to`, signed by `k`; `beside`: the owner that the line names beside the record
fn line(k: &SecretKey, to: &str, beside: &str) -> String {
    let jj1 = write_address(to).unwrap();
    let text = bind_text(NAME, &jj1, T);
    let hash = keccak(format!("\x19Ethereum Signed Message:\n{}{}", text.len(), text).as_bytes());
    let (id, rs) = Secp256k1::new().sign_ecdsa_recoverable(&Message::from_slice(&hash).unwrap(), k).serialize_compact();
    json!({ "t": "bag", "kayit": { "isim": NAME, "adres": jj1, "zaman": T, "imza": format!("0x{}{:02x}", hex::encode(rs), 27 + id.to_i32()) }, "sahip": beside }).to_string() + "\n"
}
/// the read endpoint of the other network: says who holds the name, or answers nothing useful
fn endpoint(holder: Arc<Mutex<Option<String>>>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        let mut b = [0u8; 8192];
        let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
        let mut seen = String::new();
        while !(seen.contains("eth_call") && seen.contains("latest")) { match s.read(&mut b) { Ok(n) if n > 0 => seen += &String::from_utf8_lossy(&b[..n]), _ => break } }
        let a = match &*holder.lock().unwrap() { Some(o) => json!({ "jsonrpc": "2.0", "id": 1, "result": format!("0x{:0>64}", &o[2..]) }), None => json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32000, "message": "busy" } }) }.to_string();
        let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", a.len(), a).as_bytes());
    });
    url
}
struct Node { p: Child, dir: PathBuf, url: String }
impl Drop for Node { fn drop(&mut self) { let _ = self.p.kill(); let _ = self.p.wait(); let _ = std::fs::remove_dir_all(&self.dir); } }
impl Node {
    fn start(name: &str, stored: &str, more: &[&str]) -> Node {
        let dir = std::env::temp_dir().join(format!("jj-bridge-stored-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("node")).unwrap();
        std::fs::create_dir_all(dir.join("wallet")).unwrap();
        std::fs::write(dir.join("node").join("hizmet.jsonl"), stored).unwrap();
        std::fs::write(dir.join("node").join("rules.json"), json!({ "network": "bridge-stored-1", "networkSigHeight": 1, "difficulty": 4, "timedHeight": 1, "initialWork": 2, "feeHeight": 1, "strictBlockHeight": 1 }).to_string()).unwrap();
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
        let p = Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["node", "--discovery", "0", "--mine", "0", "--bind-renew", "1", "--port", &port, "--data"]).arg(dir.join("node")).args(more)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let n = Node { p, dir, url: format!("http://127.0.0.1:{port}") };
        n.until("the node answers", || n.get("/status").0 == 200);
        assert_eq!(n.get("/status").1["bagSayisi"], 1, "the line was read");
        let (ok, t) = n.wallet(&["create", "--network", "bridge-stored-1"], "throwaway password\nthrowaway password\n");
        assert!(ok, "{t}");
        n
    }
    fn until(&self, what: &str, f: impl Fn() -> bool) { let t = Instant::now(); while !f() { assert!(t.elapsed().as_secs() < 60, "not in time: {what}"); std::thread::sleep(Duration::from_millis(100)); } }
    fn get(&self, path: &str) -> (u16, Value) { request("GET", &format!("{}{}", self.url, path), None, 5000).map(|(c, b)| (c, serde_json::from_slice(&b).unwrap_or(Value::Null))).unwrap_or((0, Value::Null)) }
    fn bind(&self) -> (u16, Value) { self.get(&format!("/bind/{NAME}")) }
    fn wallet(&self, args: &[&str], input: &str) -> (bool, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.args(args).env("JJ_DATA", self.dir.join("wallet")).env_remove("JJ_INPUT").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if args[0] != "create" { c.args(["--node", &self.url]); }
        let mut p = c.spawn().unwrap();
        let _ = p.stdin.take().unwrap().write_all(input.as_bytes());
        let o = p.wait_with_output().unwrap();
        (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr))
    }
    /// neither the node nor the wallet gives the address away as the name's
    fn refuses(&self, to: &str) {
        let (code, b) = self.bind();
        assert_eq!((code, b["durum"].as_str(), b["hata"].as_str()), (503, Some("denetlenmedi"), Some("unchecked")), "{b}");
        assert!(b["adres"].is_null() && b["jj"].is_null(), "{b}");
        assert_eq!(self.get(&format!("/binds-by-address/{to}")).1, json!([]), "nor is it shown as a sender's name");
        for a in [vec!["send", NAME, "1"], vec!["msg-send", NAME, "hello"], vec!["mail-send", NAME, "a", "b"], vec!["resolve", NAME]] {
            let (ok, t) = self.wallet(&a, "throwaway password\nyes\n");
            assert!(!ok && t.contains("this name's binding could not be checked now") && t.contains("Nothing was sent") && !t.contains(&write_address(to).unwrap()), "{a:?}: {t}");
        }
    }
}

#[test]
fn a_stored_name_does_not_resolve_on_a_node_without_that_network() {
    let to = Identity::new_().address;
    let n = Node::start("off", &line(&key(7), &to, &owner(&key(7))), &[]);
    n.refuses(&to);
    std::thread::sleep(Duration::from_secs(3));
    n.refuses(&to);
}
#[test]
fn a_stored_name_resolves_only_after_its_owner_was_read() {
    let (to, holder) = (Identity::new_().address, Arc::new(Mutex::new(None)));
    let n = Node::start("read", &line(&key(7), &to, &owner(&key(7))), &["--polygon-rpc", &endpoint(holder.clone()), "--bind-fail-limit", "1000"]);
    // failed checks are no check
    n.until("two checks failed", || n.bind().1["basarisiz"].as_i64() >= Some(2));
    n.refuses(&to);
    *holder.lock().unwrap() = Some(owner(&key(7)));
    n.until("the owner was read", || n.bind().0 == 200);
    assert_eq!((n.bind().1["adres"].as_str(), n.bind().1["durum"].as_str()), (Some(to.as_str()), Some("dogrulandi")));
    assert_eq!(n.get(&format!("/binds-by-address/{to}")).1, json!([NAME]));
    // once it was read, an outage does not take the name away at once
    *holder.lock().unwrap() = None;
    n.until("a check failed", || n.bind().1["durum"] == "dogrulanamiyor");
    assert_eq!((n.bind().0, n.bind().1["adres"].as_str()), (200, Some(to.as_str())));
}
/// Whoever writes into the folder can sign a record with a key of their own and put the true holder's address beside it. The check must ask about the one who signed
#[test]
fn the_owner_of_a_stored_name_is_who_signed_it() {
    let (to, holder) = (Identity::new_().address, Arc::new(Mutex::new(Some(owner(&key(9))))));
    let n = Node::start("signed", &line(&key(7), &to, &owner(&key(9))), &["--polygon-rpc", &endpoint(holder)]);
    if n.bind().0 != 404 { n.refuses(&to); }
    n.until("the planted name is dropped, or taken for true", || n.bind().0 != 503);
    assert_eq!(n.bind().0, 404, "{}", n.bind().1);
}

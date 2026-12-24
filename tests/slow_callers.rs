// A caller that sends a byte now and then: the node ends the connection when the time for that part is over, however the bytes come.
// One node runs for some seconds on a free port of 127.0.0.1, in a temporary folder.
// Run: cargo test --release --test slow_callers   (about 15 s)
use jj_core::p2p;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Node { p: Child, dir: PathBuf, port: u16 }
impl Drop for Node { fn drop(&mut self) { let _ = self.p.kill(); let _ = self.p.wait(); let _ = std::fs::remove_dir_all(&self.dir); } }
impl Node {
    fn said(&self) -> String { std::fs::read_to_string(self.dir.join("node.txt")).unwrap_or_default() }
}
fn node() -> Node {
    let dir = std::env::temp_dir().join(format!("jj-slow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // a port whose gateway port (10 above) is free too; not from the range that the system gives to connections
    let port = (0..10u16).map(|i| 24_020 + (std::process::id() % 400) as u16 * 40 + i).find(|p| [*p, *p + 10].iter().all(|p| TcpListener::bind(("127.0.0.1", *p)).is_ok())).expect("a free port");
    let out = std::fs::File::create(dir.join("node.txt")).unwrap();
    let p = Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["node", "--p2p-encryption", "require", "--difficulty", "8", "--discovery", "0", "--block-time", "1", "--port", &port.to_string(), "--data"]).arg(dir.join("d"))
        .env("LOCALAPPDATA", &dir).env("XDG_STATE_HOME", &dir).stdin(Stdio::null()).stdout(out.try_clone().unwrap()).stderr(out).spawn().unwrap();
    let mut n = Node { p, dir, port };
    let t = Instant::now();
    while upgrade(port).is_none() {
        let ended = n.p.try_wait().unwrap();
        assert!(ended.is_none() && t.elapsed() < Duration::from_secs(60), "the node did not open ({:?}):\n{}", ended, n.said());
        std::thread::sleep(Duration::from_millis(300));
    }
    n
}
/// connects and asks for the node-to-node upgrade; the socket once the node has said yes
fn upgrade(port: u16) -> Option<TcpStream> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    s.write_all(p2p::upgrade_request("x").as_bytes()).ok()?;
    let (mut head, mut one) = (Vec::new(), [0u8; 1]);
    while !head.ends_with(b"\r\n\r\n") { if s.read(&mut one).ok()? == 0 { return None; } head.push(one[0]); }
    (p2p::classify_upgrade_answer(&String::from_utf8_lossy(&head)) == p2p::Answer::Upgraded).then_some(s)
}
/// how long the node keeps a connection on which `bytes` come, one every `gap`; None: longer than `most`
fn kept(mut s: TcpStream, bytes: &[u8], gap: Duration, most: Duration) -> Option<Duration> {
    s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let (t, mut sent, mut next) = (Instant::now(), 0, Instant::now());
    while t.elapsed() < most {
        if sent < bytes.len() && Instant::now() >= next {
            if s.write_all(&bytes[sent..sent + 1]).is_err() { return Some(t.elapsed()); }
            sent += 1;
            next += gap;
        }
        match s.read(&mut [0u8; 64]) {
            Ok(0) => return Some(t.elapsed()),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return Some(t.elapsed()),
        }
    }
    None
}

#[test]
fn a_caller_that_sends_a_byte_now_and_then_does_not_keep_its_connection() {
    let n = node();
    let limit = p2p::HANDSHAKE_TIMEOUT + Duration::from_secs(3);
    // The first message of the handshake: 32 bytes are announced, and one comes every second. No single read of the node runs out (5 s each);
    // with an end for single reads only, the connection stays for the 34 s that the bytes take
    let mut first = vec![0u8, 32];
    first.extend([7u8; 32]);
    let took = kept(upgrade(n.port).expect("the node takes the upgrade"), &first, Duration::from_secs(1), Duration::from_secs(20));
    assert!(took.map_or(false, |t| t < limit), "kept for {:?}; the handshake has {:?}\n{}", took, p2p::HANDSHAKE_TIMEOUT, n.said());
    // one that sends nothing at all goes as before
    let took = kept(upgrade(n.port).expect("the node takes the upgrade"), &[], Duration::from_secs(1), Duration::from_secs(20));
    assert!(took.map_or(false, |t| t < limit), "a silent caller was kept for {:?}", took);
    // and the node is still there for the next caller
    assert!(upgrade(n.port).is_some(), "{}", n.said());
}

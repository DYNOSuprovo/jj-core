// A caller that sends a byte now and then: the node ends the connection when the time for that part is over, however the bytes come. And an honest caller on
// a slow line still gets the time that a part has. A node runs for each test, some seconds on free ports of 127.0.0.1, in a temporary folder.
// Run: cargo test --release --test slow_callers   (about 50 s)
use jj_core::p2p;
use jj_core::services::Identity;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

struct Node { p: Child, dir: PathBuf, port: u16, public: u16 }
impl Drop for Node { fn drop(&mut self) { let _ = self.p.kill(); let _ = self.p.wait(); let _ = std::fs::remove_dir_all(&self.dir); } }
impl Node {
    fn said(&self) -> String { std::fs::read_to_string(self.dir.join("node.txt")).unwrap_or_default() }
}
fn node() -> Node {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let no = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("jj-slow-{}-{}", std::process::id(), no));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // ports of this process and this test, below the range from which the system takes ports for connections; the gateway takes the one ten above
    let base = 24_000 + (std::process::id() % 200) as u16 * 40;
    let (port, public) = (base + 20 + no % 10, base + no % 10);
    for p in [port, port + 10, public] { assert!(TcpListener::bind(("127.0.0.1", p)).is_ok(), "port {p} is taken"); }
    let out = std::fs::File::create(dir.join("node.txt")).unwrap();
    let p = Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["node", "--p2p-encryption", "require", "--difficulty", "8", "--discovery", "0", "--block-time", "1", "--public-ip", "127.0.0.1"])
        .args(["--public-port", &public.to_string(), "--port", &port.to_string(), "--data"]).arg(dir.join("d"))
        .env("LOCALAPPDATA", &dir).env("XDG_STATE_HOME", &dir).stdin(Stdio::null()).stdout(out.try_clone().unwrap()).stderr(out).spawn().unwrap();
    let mut n = Node { p, dir, port, public };
    let t = Instant::now();
    while upgrade(port).is_none() || upgrade(public).is_none() {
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
fn a_handshake_that_comes_slowly_does_not_keep_its_connection() {
    let n = node();
    let (five, s) = (p2p::HANDSHAKE_TIMEOUT, Duration::from_secs);
    // The first message of the handshake: 32 bytes are announced, and one comes every second. No single read of the node runs out (5 s each);
    // with an end for single reads only, the connection stays for the 34 s that the bytes take
    let mut first = vec![0u8, 32];
    first.extend([7u8; 32]);
    let took = kept(upgrade(n.port).expect("the node takes the upgrade"), &first, s(1), s(20));
    assert!(took.map_or(false, |t| t > five - s(1) && t < five + s(3)), "kept for {:?}; the handshake has {:?}\n{}", took, five, n.said());
    // one that sends nothing at all goes as before
    let took = kept(upgrade(n.port).expect("the node takes the upgrade"), &[], s(1), s(20));
    assert!(took.map_or(false, |t| t > five - s(1) && t < five + s(3)), "a silent caller was kept for {:?}", took);
    // and the node is still there for the next caller
    assert!(upgrade(n.port).is_some(), "{}", n.said());
}
#[test]
fn a_request_has_its_own_time_and_no_more() {
    let n = node();
    let me = p2p::Local::new(&Identity::new_(), [9; 32], "0");      // the root of a network without a name
    let s = Duration::from_secs;
    // An honest caller on a slow line: the handshake at once, the request six seconds later. That is past the time of the handshake and within the time
    // of a request (20 s on the public port): it is answered
    let mut c = upgrade(n.public).expect("the node takes the upgrade on its public port");
    let (mut ch, _) = p2p::initiate(&mut c, &me).unwrap_or_else(|e| panic!("handshake: {e}\n{}", n.said()));
    std::thread::sleep(s(6));
    ch.send_message(&mut c, b"GET /tip HTTP/1.0\r\nHost: x\r\n\r\n").expect("the connection is still there");
    c.set_read_timeout(Some(s(10))).unwrap();
    let answer = ch.recv_message(&mut c, 1 << 20, Instant::now() + s(10)).unwrap_or_else(|e| panic!("no answer to a request that came after 6 s: {e}\n{}", n.said()));
    assert!(String::from_utf8_lossy(&answer).contains("\"tepe\""), "{}", String::from_utf8_lossy(&answer));
    // A caller whose request comes one byte a second (a frame of 1000 bytes is announced): gone when the time of a request is over, not when the bytes are
    let mut c = upgrade(n.public).unwrap();
    p2p::initiate(&mut c, &me).unwrap();
    let mut frame = vec![3u8, 232];
    frame.extend([0u8; 1000]);
    let took = kept(c, &frame, s(1), s(40));
    assert!(took.map_or(false, |t| t > s(16) && t < s(26)), "kept for {:?}; a request on the public port has 20 s\n{}", took, n.said());
}
#[test]
fn a_plain_request_that_comes_slowly_does_not_keep_its_connection() {
    let (n, s) = (node(), Duration::from_secs);
    // one byte a second, the last one after 19 s, and then nothing: the read that waits for the next one ends with the time of the request (20 s),
    // not with its own five seconds
    let c = TcpStream::connect(("127.0.0.1", n.public)).unwrap();
    let took = kept(c, &b"GET /tip HTTP/1.0\r\nHost: x\r\n\r\n"[..20], s(1), s(40));
    assert!(took.map_or(false, |t| t > s(16) && t < s(23)), "kept for {:?}; a request on the public port has 20 s\n{}", took, n.said());
}

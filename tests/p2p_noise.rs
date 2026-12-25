// Node-to-node transport (DESIGN-GAPS 3d, core-notlar/NOISE-DESIGN.md): Noise XX handshake, published test vectors, the
// identity binding, tampered bindings, frames and rekeying, the downgrade rules, pinning, the mode setting and the client side
// against an old (plain) server and a new one. In process over loopback TCP; no node is started.
// Run: cargo test --release --test p2p_noise
use jj_core::p2p::{self, Action, Answer, Context, Local, Mode, Outcome, PinState, PinStore, Plan, MAX_FRAME, MAX_PLAIN, PATTERN, REKEY_EVERY};
use jj_core::services::Identity;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicU64;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const ROOT: &str = "0";                 // root hash of the unnamed test network
const T: i64 = 1_800_000_000_000;

fn local(id: &Identity, k: u8, root: &str) -> Local { Local::new(id, [k; 32], root) }
fn pair() -> (TcpStream, TcpStream) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let (b, _) = l.accept().unwrap();
    for s in [&a, &b] { s.set_read_timeout(Some(Duration::from_secs(3))).unwrap(); }
    (a, b)
}
/// runs a handshake between two locals; (initiator result, responder result)
fn handshake(i: Local, r: Local) -> (Result<(p2p::Channel, p2p::Peer), &'static str>, Result<(p2p::Channel, p2p::Peer), &'static str>, TcpStream, TcpStream) {
    let (mut a, mut b) = pair();
    let (a2, b2) = (a.try_clone().unwrap(), b.try_clone().unwrap());
    let t = std::thread::spawn(move || { let x = p2p::respond(&mut b, &r); (x, b) });
    let x = p2p::initiate(&mut a, &i);
    let (y, _) = t.join().unwrap();
    (x, y, a2, b2)
}

// ------------------------------------------------------------------ handshake and transport
#[test]
fn xx_handshake_proves_both_identities_and_carries_messages_with_rekeying() {
    let (ia, ib) = (Identity::new_(), Identity::new_());
    let (x, y, mut a, mut b) = handshake(local(&ia, 1, ROOT), local(&ib, 2, ROOT));
    let ((mut ca, pa), (mut cb, pb)) = (x.unwrap(), y.unwrap());
    assert_eq!(pa.id, ib.address, "the initiator learned the responder's identity");
    assert_eq!(pb.id, ia.address, "the responder learned the initiator's identity");
    assert_eq!(pa.handshake_hash, pb.handshake_hash);
    assert_eq!(pa.static_key, local(&ib, 2, ROOT).public);
    // messages of every size class, both directions; 5 MB is 81 frames, past the rekey point (64)
    let sizes = [0usize, 1, MAX_PLAIN - 1, MAX_PLAIN, MAX_PLAIN + 1, 3 * MAX_PLAIN, 5 * 1024 * 1024];
    let deadline = || Instant::now() + Duration::from_secs(30);
    let t = std::thread::spawn(move || {
        for &n in &sizes { let m = cb.recv_message(&mut b, 8 * 1024 * 1024, deadline()).unwrap(); assert_eq!(m.len(), n); assert!(m.iter().enumerate().all(|(i, &v)| v == (i % 251) as u8)); cb.send_message(&mut b, &m).unwrap(); }
        cb.frames()
    });
    for &n in &sizes {
        let m: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
        ca.send_message(&mut a, &m).unwrap();
        assert_eq!(ca.recv_message(&mut a, 8 * 1024 * 1024, deadline()).unwrap(), m, "{n} bytes back");
    }
    let (sent, received) = t.join().unwrap();
    assert!(sent > REKEY_EVERY && received > REKEY_EVERY, "both directions went past a rekey: {sent} / {received}");
}

#[test]
fn only_the_one_pattern_is_used() {
    assert_eq!(PATTERN, "Noise_XX_25519_ChaChaPoly_SHA256");
    assert_eq!(p2p::prologue("abc"), b"jj-noise/1|abc");
}

/// The published Noise test vector for this pattern (cacophony, as shipped with snow 0.10.3): same handshake hash and
/// ciphertexts from the same fixed keys.
#[test]
fn noise_test_vector_for_xx_25519_chachapoly_sha256() {
    let f: Value = serde_json::from_str(&std::fs::read_to_string("tests/vectors/noise_xx_25519_chachapoly_sha256.json").unwrap()).unwrap();
    let v = &f["vector"];
    assert_eq!(v["protocol_name"], PATTERN);
    let h = |k: &str| hex::decode(v[k].as_str().unwrap()).unwrap();
    let (ip, is, ie, rp, rs, re) = (h("init_prologue"), h("init_static"), h("init_ephemeral"), h("resp_prologue"), h("resp_static"), h("resp_ephemeral"));
    let params: snow::params::NoiseParams = PATTERN.parse().unwrap();
    let mut i = snow::Builder::new(params.clone()).local_private_key(&is).unwrap().prologue(&ip).unwrap().fixed_ephemeral_key_for_testing_only(&ie).build_initiator().unwrap();
    let mut r = snow::Builder::new(params).local_private_key(&rs).unwrap().prologue(&rp).unwrap().fixed_ephemeral_key_for_testing_only(&re).build_responder().unwrap();
    let msgs = v["messages"].as_array().unwrap();
    let (mut buf, mut out) = (vec![0u8; 65535], vec![0u8; 65535]);
    for (k, m) in msgs.iter().take(3).enumerate() {
        let (payload, ct) = (hex::decode(m["payload"].as_str().unwrap()).unwrap(), hex::decode(m["ciphertext"].as_str().unwrap()).unwrap());
        let (w, rd) = if k % 2 == 0 { (&mut i, &mut r) } else { (&mut r, &mut i) };
        let n = w.write_message(&payload, &mut buf).unwrap();
        assert_eq!(buf[..n], ct[..], "handshake message {k}");
        let n = rd.read_message(&ct, &mut out).unwrap();
        assert_eq!(out[..n], payload[..]);
    }
    assert_eq!(hex::encode(i.get_handshake_hash()), v["handshake_hash"].as_str().unwrap());
    let (mut ti, mut tr) = (i.into_transport_mode().unwrap(), r.into_transport_mode().unwrap());
    for (k, m) in msgs.iter().enumerate().skip(3) {
        let (payload, ct) = (hex::decode(m["payload"].as_str().unwrap()).unwrap(), hex::decode(m["ciphertext"].as_str().unwrap()).unwrap());
        let (w, rd) = if k % 2 == 0 { (&mut ti, &mut tr) } else { (&mut tr, &mut ti) };
        let n = w.write_message(&payload, &mut buf).unwrap();
        assert_eq!(buf[..n], ct[..], "transport message {k}");
        let n = rd.read_message(&ct, &mut out).unwrap();
        assert_eq!(out[..n], payload[..]);
    }
}

// ------------------------------------------------------------------ the binding
#[test]
fn binding_text_and_check() {
    let id = Identity::new_();
    let l = local(&id, 3, ROOT);
    assert_eq!(p2p::binding_text(ROOT, &l.public), format!("JJ noise static\n0\n{}", hex::encode(l.public)));
    assert_eq!(p2p::check_binding(&l.binding, ROOT, &l.public), Ok(id.address.clone()));
    let b: Value = serde_json::from_slice(&l.binding).unwrap();
    assert_eq!(b.as_object().unwrap().keys().collect::<Vec<_>>(), ["id", "sig"]);
}

#[test]
fn tampered_bindings_are_refused() {
    let (id, other) = (Identity::new_(), Identity::new_());
    let l = local(&id, 3, ROOT);
    let theirs = local(&other, 4, ROOT);
    let b: Value = serde_json::from_slice(&l.binding).unwrap();
    let sig = b["sig"].as_str().unwrap().to_string();
    let flipped = format!("{}{}", if &sig[..1] == "0" { "1" } else { "0" }, &sig[1..]);
    let with = |v: Value| v.to_string().into_bytes();
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("bad signature", with(json!({ "id": id.address, "sig": flipped })), "binding-signature"),
        ("binding copied from another node (another static key)", theirs.binding.clone(), "binding-signature"),
        ("identity claimed by someone else", with(json!({ "id": other.address, "sig": sig })), "binding-signature"),
        ("signed for another network", local(&id, 3, "ab".repeat(32).as_str()).binding, "binding-signature"),
        ("extra field", with(json!({ "id": id.address, "sig": sig, "x": 1 })), "binding-malformed"),
        ("missing sig", with(json!({ "id": id.address })), "binding-malformed"),
        ("id not an address", with(json!({ "id": "abc", "sig": sig })), "binding-malformed"),
        ("not JSON", b"{".to_vec(), "binding-malformed"),
        ("not an object", with(json!([1, 2])), "binding-malformed"),
        ("empty", Vec::new(), "no-binding"),
        ("too large", vec![b' '; 600], "binding-too-large"),
    ];
    for (what, payload, why) in cases { assert_eq!(p2p::check_binding(&payload, ROOT, &l.public), Err(why), "{what}"); }
    assert_eq!(p2p::check_binding(&l.binding, ROOT, &[0u8; 31]), Err("no-static-key"));
}

#[test]
fn a_handshake_with_a_bad_binding_or_another_network_fails_on_both_sides() {
    let (ia, ib) = (Identity::new_(), Identity::new_());
    // the responder presents a binding copied from another node: the initiator refuses before sending its own
    let mut r = local(&ib, 2, ROOT);
    r.binding = local(&Identity::new_(), 9, ROOT).binding;
    let (x, y, _, _) = handshake(local(&ia, 1, ROOT), r);
    assert_eq!(x.err(), Some("binding-signature"));
    assert!(y.is_err(), "the responder never gets the initiator's binding");
    // the initiator's binding names another identity's key: the responder refuses
    let mut i = local(&ia, 1, ROOT);
    i.binding = local(&ia, 7, ROOT).binding;
    let (x, y, _, _) = handshake(i, local(&ib, 2, ROOT));
    assert!(x.is_ok(), "the initiator finished its side");
    assert_eq!(y.err(), Some("binding-signature"));
    // different networks (prologue): the handshake itself fails
    let (x, y, _, _) = handshake(local(&ia, 1, ROOT), local(&ib, 2, &"cd".repeat(32)));
    assert_eq!(x.err(), Some("handshake-decrypt"));
    assert!(y.is_err());
}

// ------------------------------------------------------------------ frames
#[test]
fn frame_parser_limits() {
    assert_eq!(p2p::parse_frames(&[], MAX_FRAME), Ok(vec![]));
    assert_eq!(p2p::parse_frames(&[0, 0], MAX_FRAME), Ok(vec![&[][..]]));
    assert_eq!(p2p::parse_frames(&[0, 2, 7, 8, 0, 1, 9], MAX_FRAME), Ok(vec![&[7u8, 8][..], &[9u8][..]]));
    assert_eq!(p2p::parse_frames(&[0], MAX_FRAME), Err("truncated header"));
    assert_eq!(p2p::parse_frames(&[0, 3, 1, 2], MAX_FRAME), Err("truncated frame"));
    assert_eq!(p2p::parse_frames(&[4, 1, 0, 0], 1024), Err("frame over the limit"));
    let mut w = Vec::new();
    assert!(p2p::write_frame(&mut w, &vec![0u8; MAX_FRAME + 1]).is_err(), "nothing over 65,535 bytes is written");
    p2p::write_frame(&mut w, &vec![1u8; 2000]).unwrap();
    assert!(p2p::read_frame(&mut std::io::Cursor::new(w.clone()), 1024).is_err(), "read_frame enforces its maximum");
    assert_eq!(p2p::read_frame(&mut std::io::Cursor::new(w), MAX_FRAME).unwrap().len(), 2000);
}

#[test]
fn tampered_replayed_reordered_or_cut_frames_are_refused() {
    let (ia, ib) = (Identity::new_(), Identity::new_());
    let (x, y, _, _) = handshake(local(&ia, 1, ROOT), local(&ib, 2, ROOT));
    let ((mut ca, _), (mut cb, _)) = (x.unwrap(), y.unwrap());
    // collect three encrypted frames in memory
    let mut wire = Vec::new();
    for m in [b"first".as_slice(), b"second", b"third"] { ca.send_frame(&mut wire, m).unwrap(); }
    let frames: Vec<Vec<u8>> = p2p::parse_frames(&wire, MAX_FRAME).unwrap().into_iter().map(|f| f.to_vec()).collect();
    let framed = |f: &[u8]| { let mut v = Vec::new(); p2p::write_frame(&mut v, f).unwrap(); v };
    // a flipped bit (a fresh channel pair, so only the flip differs)
    {
        let (x, y, _, _) = handshake(local(&ia, 1, ROOT), local(&ib, 2, ROOT));
        let ((mut s1, _), (mut r1, _)) = (x.unwrap(), y.unwrap());
        let mut w = Vec::new();
        s1.send_frame(&mut w, b"payload").unwrap();
        w[5] ^= 1;
        assert!(r1.recv_frame(&mut std::io::Cursor::new(w)).is_err(), "flipped bit");
    }
    // in order: fine; then a replay of the first and the third before the second are refused
    assert_eq!(cb.recv_frame(&mut std::io::Cursor::new(framed(&frames[0]))).unwrap(), b"first");
    assert!(cb.recv_frame(&mut std::io::Cursor::new(framed(&frames[0]))).is_err(), "replayed frame");
    let (x, y, _, _) = handshake(local(&ia, 1, ROOT), local(&ib, 2, ROOT));
    let ((mut c1, _), (mut c2, _)) = (x.unwrap(), y.unwrap());
    let mut w2 = Vec::new();
    for m in [b"a".as_slice(), b"b"] { c1.send_frame(&mut w2, m).unwrap(); }
    let f2: Vec<Vec<u8>> = p2p::parse_frames(&w2, MAX_FRAME).unwrap().into_iter().map(|f| f.to_vec()).collect();
    assert!(c2.recv_frame(&mut std::io::Cursor::new(framed(&f2[1]))).is_err(), "reordered frame");
    // a frame shorter than a tag, and a stream cut in the middle of a message
    assert!(cb.recv_frame(&mut std::io::Cursor::new(framed(&[1, 2, 3]))).is_err());
    let (x, y, _, _) = handshake(local(&ia, 1, ROOT), local(&ib, 2, ROOT));
    let ((mut c3, _), (mut c4, _)) = (x.unwrap(), y.unwrap());
    let mut w3 = Vec::new();
    c3.send_message(&mut w3, &vec![5u8; 3 * MAX_PLAIN]).unwrap();
    w3.truncate(w3.len() - 100);
    assert!(c4.recv_message(&mut std::io::Cursor::new(w3), 1 << 24, Instant::now() + Duration::from_secs(5)).is_err());
    // a message over the receiver's limit
    let (x, y, _, _) = handshake(local(&ia, 1, ROOT), local(&ib, 2, ROOT));
    let ((mut c5, _), (mut c6, _)) = (x.unwrap(), y.unwrap());
    let mut w4 = Vec::new();
    c5.send_message(&mut w4, &vec![5u8; 100_000]).unwrap();
    assert!(c6.recv_message(&mut std::io::Cursor::new(w4), 50_000, Instant::now() + Duration::from_secs(5)).is_err());
}

#[test]
fn oversized_or_slow_handshake_messages_are_refused() {
    let l = local(&Identity::new_(), 2, ROOT);
    // a first message over the handshake limit
    let mut w = Vec::new();
    p2p::write_frame(&mut w, &vec![0u8; 2000]).unwrap();
    struct Rw(std::io::Cursor<Vec<u8>>, Vec<u8>);
    impl Read for Rw { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.0.read(b) } }
    impl Write for Rw { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.1.extend_from_slice(b); Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
    assert_eq!(p2p::respond(&mut Rw(std::io::Cursor::new(w), Vec::new()), &l).err(), Some("handshake-message-too-large"));
    // garbage, a payload in message 1, nothing at all
    let mut g = Vec::new(); p2p::write_frame(&mut g, &[7u8; 32]).unwrap();
    assert!(p2p::respond(&mut Rw(std::io::Cursor::new(g), Vec::new()), &l).is_err());
    assert_eq!(p2p::respond(&mut Rw(std::io::Cursor::new(Vec::new()), Vec::new()), &l).err(), Some("handshake-io"));
    // a peer that stops after the upgrade: the socket timeout ends the handshake
    let (_a, mut b) = pair();
    b.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let t0 = Instant::now();
    assert!(p2p::respond(&mut b, &l).is_err());
    assert!(t0.elapsed() < p2p::HANDSHAKE_TIMEOUT);
}

// ------------------------------------------------------------------ downgrade rules
#[test]
fn downgrade_rules_table() {
    use Action::*;
    use Answer::*;
    for mode in [Mode::Off, Mode::Prefer, Mode::Require] {
        for pin in [PinState::None, PinState::Same, PinState::OtherIdentity, PinState::ChangedKey] {
            assert_eq!(p2p::decide(mode, Failed, pin), Refuse("handshake-failed"), "a broken handshake never falls back to plain");
            let up = p2p::decide(mode, Upgraded, pin);
            match pin {
                PinState::None | PinState::Same => assert_eq!(up, Encrypted),
                PinState::OtherIdentity => assert_eq!(up, Refuse("identity-mismatch")),
                PinState::ChangedKey => assert_eq!(up, Refuse("static-key-changed")),
            }
        }
    }
    assert_eq!(p2p::decide(Mode::Prefer, OldPeer, PinState::None), Plain, "prefer: an unknown old peer is used in plain");
    for pin in [PinState::Same, PinState::OtherIdentity, PinState::ChangedKey] { assert_eq!(p2p::decide(Mode::Prefer, OldPeer, pin), Refuse("downgrade"), "a pinned peer is never used in plain"); }
    assert_eq!(p2p::decide(Mode::Require, OldPeer, PinState::None), Refuse("plain-peer"));
    assert_eq!(p2p::decide(Mode::Require, OldPeer, PinState::Same), Refuse("downgrade"), "it spoke Noise before: not an old node, so it is refused now but stays a peer");
    assert_eq!(p2p::decide(Mode::Off, OldPeer, PinState::None), Plain);
}

#[test]
fn plan_and_old_peer_memory() {
    let url = "http://127.0.0.1:7801";
    let mut s = PinStore::new(None);
    assert_eq!(s.plan(url, Mode::Off, T), Plan::Plain);
    assert_eq!(s.plan(url, Mode::Require, T), Plan::Noise);
    assert_eq!(s.plan(url, Mode::Prefer, T), Plan::Noise, "prefer tries Noise first");
    assert_eq!(s.on_old_peer(url, Mode::Prefer, T), Action::Plain);
    assert_eq!(s.plan(url, Mode::Prefer, T + 1), Plan::Plain, "remembered as plain");
    assert_eq!(s.plan(url, Mode::Prefer, T + p2p::PLAIN_RETRY_MS + 1), Plan::Noise, "after an hour the upgrade is tried again");
    // require: refused and listed for dropping
    assert_eq!(s.on_old_peer("http://127.0.0.1:7802", Mode::Require, T), Action::Refuse("plain-peer"));
    assert_eq!(s.refused_plain(), ["http://127.0.0.1:7802"]);
    // a pinned peer that seems to answer like an old node is not put on the list of peers to drop
    let known = "http://127.0.0.1:7803";
    s.record(known, &Identity::new_().address, &[7; 32], T);
    assert_eq!(s.on_old_peer(known, Mode::Require, T), Action::Refuse("downgrade"));
    assert_eq!(s.refused_plain(), ["http://127.0.0.1:7802"]);
    // pinned: a 404 is a downgrade, and the plain memory never applies to it
    s.record(url, &Identity::new_().address, &[1; 32], T);
    assert!(s.refused_plain().iter().all(|u| u != url));
    assert_eq!(s.plan(url, Mode::Prefer, T + 2), Plan::Noise);
    assert_eq!(s.on_old_peer(url, Mode::Prefer, T + 3), Action::Refuse("downgrade"));
    assert_eq!(s.plan(url, Mode::Prefer, T + 4), Plan::Noise);
}

// ------------------------------------------------------------------ pinning
#[test]
fn pins_identities_and_static_keys_and_keeps_them_across_restarts() {
    let (a, b) = (Identity::new_().address, Identity::new_().address);
    let (u1, u2) = ("http://10.0.0.1:7803", "http://10.0.0.2:7803");
    let mut s = PinStore::new(None);
    assert_eq!(s.pin_state(u1, &a, &[1; 32], T), PinState::None);
    assert!(s.record(u1, &a, &[1; 32], T));
    assert!(!s.record(u1, &a, &[1; 32], T + 1), "nothing new");
    assert_eq!(s.pin_state(u1, &a, &[1; 32], T), PinState::Same);
    assert_eq!(s.pin_state(u1, &b, &[2; 32], T), PinState::OtherIdentity, "another identity at a pinned URL");
    assert_eq!(s.pin_state(u2, &a, &[9; 32], T), PinState::ChangedKey, "a known identity with another static key, at any URL (no rotation in v1)");
    assert_eq!(s.pin_state(u2, &a, &[1; 32], T), PinState::None, "the same identity and key moved to a new URL is fine");
    // expiry: 30 days without contact
    assert_eq!(s.pin_state(u1, &a, &[9; 32], T + p2p::PIN_EXPIRY_MS + 2), PinState::None);
    // explicit id@URL from --peers
    s.pin_explicit(u2, &b, T);
    assert_eq!(s.pin_state(u2, &a, &[1; 32], T), PinState::OtherIdentity);
    // persisted
    let dir = std::env::temp_dir().join(format!("jj-pins-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("peer-ids.json");
    let mut s = PinStore::new(Some(f.clone()));
    s.record(u1, &a, &[1; 32], T);
    assert!(s.save());
    let (l, warn) = PinStore::load(Some(f.clone()), T + 10);
    assert!(warn.is_none());
    assert_eq!(l.pin_state(u1, &a, &[1; 32], T + 10), PinState::Same);
    assert_eq!(l.pin_state(u1, &a, &[2; 32], T + 10), PinState::ChangedKey, "a changed static key is refused after a restart too");
    assert!(l.pinned(u1, T + 10));
    let (l, _) = PinStore::load(Some(f.clone()), T + p2p::PIN_EXPIRY_MS + 100);
    assert!(!l.pinned(u1, T + p2p::PIN_EXPIRY_MS + 100), "expired pins are dropped at load");
    // a broken file is ignored as a whole, with a warning
    std::fs::write(&f, r#"{"pins":{"http://x:1":{"id":"nonsense","seen":1}},"keys":{}}"#).unwrap();
    let (l, warn) = PinStore::load(Some(f.clone()), T);
    assert!(warn.unwrap().contains("broken") && !l.pinned("http://x:1", T));
    std::fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ mode setting
#[test]
fn mode_comes_from_the_option_then_the_rules_then_prefer() {
    let r = |v: Value| v;
    assert_eq!(p2p::resolve_mode(None, &r(json!({}))).unwrap(), (Mode::Prefer, None), "the legacy network (rules without the key)");
    assert_eq!(p2p::resolve_mode(None, &r(json!({ "p2pEncryption": "require" }))).unwrap().0, Mode::Require, "a new network");
    assert_eq!(p2p::resolve_mode(Some("require"), &r(json!({}))).unwrap().0, Mode::Require);
    let (m, w) = p2p::resolve_mode(Some("off"), &r(json!({ "p2pEncryption": "require" }))).unwrap();
    assert_eq!(m, Mode::Off);
    assert!(w.unwrap().contains("WEAKENED"), "weakening the rules is allowed (tests, rollback) but logged");
    assert!(p2p::resolve_mode(Some("maybe"), &r(json!({}))).is_err());
    assert!(p2p::resolve_mode(None, &r(json!({ "p2pEncryption": 1 }))).is_err());
}

// ------------------------------------------------------------------ upgrade answers and the client side
#[test]
fn upgrade_request_and_answers() {
    assert_eq!(p2p::upgrade_request("h:1"), "GET /p2p HTTP/1.1\r\nHost: h:1\r\nConnection: Upgrade\r\nUpgrade: jj-noise/1\r\n\r\n");
    assert_eq!(p2p::classify_upgrade_answer(p2p::UPGRADE_RESPONSE), Answer::Upgraded);
    assert_eq!(p2p::classify_upgrade_answer("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n"), Answer::Failed, "101 to something else");
    // what today's node answers to GET /p2p: 404 on its main port, 403 on its public port
    assert_eq!(p2p::classify_upgrade_answer("HTTP/1.1 404 Status\r\ncontent-type: application/json; charset=utf-8\r\ncontent-length: 15\r\nconnection: close\r\n\r\n"), Answer::OldPeer);
    assert_eq!(p2p::classify_upgrade_answer("HTTP/1.1 403 Status\r\n\r\n"), Answer::OldPeer);
    assert_eq!(p2p::classify_upgrade_answer("HTTP/1.1 503 Status\r\n\r\n"), Answer::Failed, "a node still opening is not an old node");
    for busy in ["429 Status", "408 Status", "400 Status"] { assert_eq!(p2p::classify_upgrade_answer(&format!("HTTP/1.1 {busy}\r\ncontent-length: 0\r\n\r\n")), Answer::Failed, "{busy}: a busy node is not an old node"); }
    assert_eq!(p2p::classify_upgrade_answer("garbage"), Answer::Failed);
}

fn ctx(mode: Mode, k: u8) -> Context {
    Context { mode, local: local(&Identity::new_(), k, ROOT), pins: Mutex::new(PinStore::new(None)), names: Default::default(), name: "test".into(), encrypted: AtomicU64::new(0), plain: AtomicU64::new(0), refused: AtomicU64::new(0) }
}
/// a server for one connection: `old` answers 404 like today's node; otherwise the upgrade and an echo of the request
fn server(old: bool, l: Option<Local>) -> std::net::SocketAddr {
    let lis = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = lis.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut s, _) = lis.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut head = Vec::new(); let mut one = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") { if s.read(&mut one).unwrap_or(0) == 0 { return; } head.push(one[0]); }
        if old { let _ = s.write_all(b"HTTP/1.1 404 Status\r\ncontent-length: 15\r\nconnection: close\r\n\r\n{\"hata\":\"none\"}"); return; }
        let l = l.unwrap();
        s.write_all(p2p::UPGRADE_RESPONSE.as_bytes()).unwrap();
        let Ok((mut ch, _)) = p2p::respond(&mut s, &l) else { return };
        let req = ch.recv_message(&mut s, 1 << 20, Instant::now() + Duration::from_secs(10)).unwrap();
        let body = format!("{{\"echo\":{}}}", req.len());
        ch.send_message(&mut s, format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{}", body.len(), body).as_bytes()).unwrap();
    });
    a
}
#[test]
fn client_against_old_and_new_servers() {
    let req = b"GET /tip HTTP/1.0\r\nHost: x\r\n\r\n";
    let d = Duration::from_secs(5);
    // prefer + old server: plain (the caller then sends it in plain), remembered
    let c = ctx(Mode::Prefer, 1);
    let a = server(true, None);
    let url = format!("http://{}", a);
    assert!(matches!(p2p::request(&c, &a, &a.to_string(), &url, req, d), Outcome::Plain));
    assert_eq!(c.pins.lock().unwrap().plan(&url, Mode::Prefer, jj_now()), Plan::Plain);
    // require + old server: refused, listed for dropping
    let c = ctx(Mode::Require, 1);
    let a = server(true, None);
    let url = format!("http://{}", a);
    assert!(matches!(p2p::request(&c, &a, &a.to_string(), &url, req, d), Outcome::Refused));
    assert_eq!(c.pins.lock().unwrap().refused_plain(), [url.clone()]);
    // new server: the response comes back through Noise, and the peer is pinned
    let c = ctx(Mode::Require, 1);
    let srv_id = Identity::new_();
    let a = server(false, Some(local(&srv_id, 5, ROOT)));
    let url = format!("http://{}", a);
    match p2p::request(&c, &a, &a.to_string(), &url, req, d) { Outcome::Response(r) => assert!(String::from_utf8_lossy(&r).ends_with(&format!("{{\"echo\":{}}}", req.len()))), _ => panic!("no response") }
    assert_eq!(c.pins.lock().unwrap().pinned_id(&url), Some(srv_id.address.as_str()));
    // the same URL now answers like an old node: a downgrade, refused even under prefer
    let c2 = Context { mode: Mode::Prefer, ..ctx(Mode::Prefer, 1) };
    c2.pins.lock().unwrap().record(&url, &srv_id.address, &local(&srv_id, 5, ROOT).public, jj_now());
    let old = server(true, None);
    assert!(matches!(p2p::request(&c2, &old, &old.to_string(), &url, req, d), Outcome::Refused));
    // the same identity with another static key: refused
    let c3 = ctx(Mode::Require, 1);
    c3.pins.lock().unwrap().record("http://elsewhere:1", &srv_id.address, &[3; 32], jj_now());
    let a = server(false, Some(local(&srv_id, 5, ROOT)));
    assert!(matches!(p2p::request(&c3, &a, &a.to_string(), &format!("http://{}", a), req, d), Outcome::Refused));
}
fn jj_now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 }

// ------------------------------------------------------------------ time: one end for a whole part of an exchange, not for one read
/// A server for one connection that behaves until `stage` and then: "head", "handshake", "answer": sends one byte every `gap`, in the upgrade answer, in its
/// handshake message, in its answer (no single read of the one who asks runs out; only an end for the whole part stops it) · "silent": says nothing after the
/// request for the upgrade · "steady": an honest large answer, one of its ten frames every `gap` · "late": an honest peer on a slow line, whose upgrade
/// answer comes after 3.5 s and whose handshake message 3 s after that. The flag: the stage was reached.
struct Late(TcpStream, Duration);       // its first write comes that much later
impl Read for Late { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.0.read(b) } }
impl Write for Late {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { std::thread::sleep(std::mem::take(&mut self.1)); self.0.write(b) }
    fn flush(&mut self) -> std::io::Result<()> { self.0.flush() }
}
fn stage_server(stage: &'static str, gap: Duration, l: Local) -> (std::net::SocketAddr, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    let lis = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = lis.local_addr().unwrap();
    let reached = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = reached.clone();
    std::thread::spawn(move || {
        let (mut s, _) = lis.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut head = Vec::new(); let mut one = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") { if s.read(&mut one).unwrap_or(0) == 0 { return; } head.push(one[0]); }
        let reach = || flag.store(true, std::sync::atomic::Ordering::SeqCst);
        let slowly = |s: &mut dyn Write, bytes: &[u8]| for b in bytes { if s.write_all(&[*b]).is_err() { return; } std::thread::sleep(gap); };
        if stage == "silent" { reach(); return std::thread::sleep(Duration::from_secs(8)); }
        if stage == "head" { reach(); return slowly(&mut s, p2p::UPGRADE_RESPONSE.as_bytes()); }
        if stage == "late" { std::thread::sleep(Duration::from_millis(3500)); }
        s.write_all(p2p::UPGRADE_RESPONSE.as_bytes()).unwrap();
        if stage == "handshake" {
            let _ = p2p::read_frame(&mut s, 1024);                  // the first message of the one who asks
            let mut f = vec![1u8, 44];                              // a frame of 300 bytes is announced
            f.extend([0u8; 300]);
            reach();
            return slowly(&mut s, &f);
        }
        let mut s = Late(s, Duration::from_secs(if stage == "late" { 3 } else { 0 }));
        let Ok((mut ch, _)) = p2p::respond(&mut s, &l) else { return };
        if ch.recv_message(&mut s, 1 << 20, Instant::now() + Duration::from_secs(10)).is_err() { return; }
        reach();
        if stage == "late" { let _ = ch.send_message(&mut s, b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}"); return; }
        if stage == "steady" {
            if ch.send_frame(&mut s, format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", 10 * 60_000).as_bytes()).is_err() { return; }
            for _ in 0..10 { std::thread::sleep(gap); if ch.send_frame(&mut s, &[7u8; 60_000]).is_err() { return; } }
            let _ = ch.send_frame(&mut s, &[]);
            return;
        }
        let mut f = vec![3u8, 232];                                 // a frame of 1000 bytes is announced
        f.extend([0u8; 1000]);
        slowly(&mut s, &f)
    });
    (a, reached)
}
#[test]
fn each_part_of_a_request_has_one_end() {
    use std::sync::atomic::Ordering::SeqCst;
    let run = |stage: &'static str, d: Duration, gap: Duration| std::thread::spawn(move || {
        let c = ctx(Mode::Require, 1);
        let (a, reached) = stage_server(stage, gap, local(&Identity::new_(), 5, ROOT));
        let t0 = Instant::now();
        let out = p2p::request(&c, &a, &a.to_string(), &format!("http://{}", a), b"GET /tip HTTP/1.0\r\nHost: x\r\n\r\n", d);
        (out, t0.elapsed(), reached.load(SeqCst), c.refused.load(SeqCst))
    });
    // One read has a second; from the slow peers a byte comes every 150 ms, so no read ever runs out. The upgrade answer and the handshake have five seconds
    // each, the answer twice the duration. With an end for single reads only they would take as long as their bytes: 12 s (80 bytes), 45 s (302), 150 s (1002).
    // A peer that says nothing is given up after one read, long before the end of the part.
    let (d, gap, five, ms) = (Duration::from_secs(1), Duration::from_millis(150), p2p::HANDSHAKE_TIMEOUT, Duration::from_millis);
    // stage, at least, at most, refusals that are logged (a handshake that failed is one; an answer that did not come is none)
    let slow = [("head", five - ms(1000), five + ms(2000), 1), ("handshake", five - ms(1000), five + ms(2000), 1), ("answer", d * 2 - ms(300), d * 2 + ms(2000), 0), ("silent", d - ms(300), d + ms(2000), 0)];
    let running: Vec<_> = slow.iter().map(|x| run(x.0, d, gap)).collect();
    // an honest large answer that takes longer than the duration, and less than twice: it comes whole
    let steady = run("steady", Duration::from_secs(2), Duration::from_millis(250));
    // an honest peer on a slow line: 3.5 s until its upgrade answer and 3 s more until its handshake message. Each has its own five seconds
    let late = run("late", Duration::from_secs(4), gap);
    for ((stage, least, most, logged), t) in slow.into_iter().zip(running) {
        let (out, took, reached, refused) = t.join().unwrap();
        assert!(reached, "{stage}: the peer never came to it");
        assert!(matches!(out, Outcome::Refused), "{stage}: no answer may come of it");
        assert!(took >= least && took < most, "{stage}: {took:?}, between {least:?} and {most:?}");
        assert_eq!(refused, logged, "{stage}: it ended in another part");
    }
    match late.join().unwrap() { (Outcome::Response(r), took, ..) => assert!(r.ends_with(b"{}") && took > Duration::from_secs(6), "{took:?}"), (_, took, ..) => panic!("a slow honest handshake was cut off after {took:?}") }
    match steady.join().unwrap() { (Outcome::Response(r), took, _, _) => assert!(r.len() > 600_000 && took > Duration::from_secs(2), "{} bytes in {took:?}", r.len()), (_, took, ..) => panic!("the large answer was cut off after {took:?}") }
}
#[test]
fn a_timed_socket_carries_everything_and_ends_on_time() {
    // a handshake and a message of several frames pass as over the socket itself
    let (ia, ib) = (Identity::new_(), Identity::new_());
    let (la, lb) = (local(&ia, 1, ROOT), local(&ib, 2, ROOT));
    let (a, mut b) = pair();
    let t = std::thread::spawn(move || {
        let (mut cb, _) = p2p::respond(&mut b, &lb).unwrap();
        let m = cb.recv_message(&mut b, 1 << 20, Instant::now() + Duration::from_secs(20)).unwrap();
        cb.send_message(&mut b, &m).unwrap();
    });
    let mut a = p2p::Timed::new(a, Duration::from_secs(3), Instant::now() + Duration::from_secs(20));
    let (mut ca, pa) = p2p::initiate(&mut a, &la).unwrap();
    assert_eq!(pa.id, ib.address);
    let m: Vec<u8> = (0..3 * MAX_PLAIN + 7).map(|i| (i % 251) as u8).collect();
    ca.send_message(&mut a, &m).unwrap();
    assert_eq!(ca.recv_message(&mut a, 1 << 20, Instant::now() + Duration::from_secs(20)).unwrap(), m);
    t.join().unwrap();
    // after its end nothing is read or written, although the other side is there; the next part has an end of its own
    let (a, mut b) = pair();
    let mut a = p2p::Timed::new(a, Duration::from_secs(3), Instant::now());
    assert_eq!(a.write(b"x").map_err(|e| e.kind()).err(), Some(std::io::ErrorKind::TimedOut));
    assert_eq!(a.read(&mut [0u8; 1]).map_err(|e| e.kind()).err(), Some(std::io::ErrorKind::TimedOut));
    a.limit(Duration::from_secs(3), Instant::now() + Duration::from_secs(3));
    a.write_all(b"x").unwrap();
    let mut one = [0u8; 1];
    b.read_exact(&mut one).unwrap();
    assert_eq!(&one, b"x");
    // however much there is to write, the system gets no more at once than the slowest line takes in a second
    assert_eq!(a.write(&vec![0; 1 << 20]).unwrap() as u64, p2p::SLOWEST_LINE);
    // the step bounds one read: nothing comes, and the read ends after the step, long before the end
    a.limit(Duration::from_millis(200), Instant::now() + Duration::from_secs(30));
    let t0 = Instant::now();
    assert!(a.read(&mut one).is_err());
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    // sending something large gets more time, by the slowest line that is still served
    let d = Duration::from_secs(4);
    assert_eq!((p2p::time_to_send(0, d), p2p::time_to_send(8191, d), p2p::time_to_send(10 * 1024 * 1024, d)), (d, d, d + Duration::from_secs(1280)));
}
#[test]
fn a_timed_socket_stops_writing_to_a_peer_that_reads_too_little() {
    // what became of the writing, and after how long. `reads`: how often the peer takes 16 KB; None: never
    let write = |reads: Option<Duration>, step: Duration, end: Duration| {
        let (a, mut b) = pair();
        std::thread::spawn(move || match reads {
            Some(every) => { let mut part = vec![0u8; 16 * 1024]; loop { std::thread::sleep(every); if b.read(&mut part).unwrap_or(0) == 0 { return; } } }
            None => { std::thread::sleep(Duration::from_secs(20)); drop(b); }
        });
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut a = p2p::Timed::new(a, step, Instant::now() + end);
            let (t0, block) = (Instant::now(), [0u8; 4096]);
            let mut failed = false;
            while !failed && t0.elapsed() < Duration::from_secs(12) { failed = a.write_all(&block).is_err(); }
            let _ = tx.send((failed, t0.elapsed()));
        });
        rx.recv_timeout(Duration::from_secs(15)).expect("the writer is held")
    };
    // the peer reads nothing: once nothing more fits between the two, a write ends after its step
    let (failed, took) = write(None, Duration::from_millis(500), Duration::from_secs(30));
    assert!(failed && took < Duration::from_secs(6), "{failed} {took:?}");
    // the peer takes a little all the time, so every write moves something within its step: only the end stops the writing
    let (failed, took) = write(Some(Duration::from_millis(50)), Duration::from_secs(2), Duration::from_secs(3));
    assert!(failed && took > Duration::from_millis(2500) && took < Duration::from_secs(8), "{failed} {took:?}");
}

// ------------------------------------------------------------------ fast stand-in for fuzz/fuzz_targets/p2p_frames.rs
#[test]
fn parsers_survive_random_input() {
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x };
    let l = local(&Identity::new_(), 7, ROOT);
    struct Rw(std::io::Cursor<Vec<u8>>, Vec<u8>);
    impl Read for Rw { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.0.read(b) } }
    impl Write for Rw { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.1.extend_from_slice(b); Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }
    for _ in 0..5000 {
        let n = (next() % 200) as usize;
        let mut data: Vec<u8> = (0..n).map(|_| next() as u8).collect();
        if next() % 3 == 0 && n >= 2 { let k = (n - 2) as u16; data[0] = (k >> 8) as u8; data[1] = k as u8; }      // a well-formed length now and then
        if let Ok(frames) = p2p::parse_frames(&data, MAX_FRAME) {
            let mut again = Vec::new();
            for f in &frames { p2p::write_frame(&mut again, f).unwrap(); }
            assert_eq!(again, data);
        }
        assert!(p2p::respond(&mut Rw(std::io::Cursor::new(data.clone()), Vec::new()), &l).is_err());
        let _ = p2p::check_binding(&data, ROOT, &[9; 32]);
        let _ = p2p::classify_upgrade_answer(&String::from_utf8_lossy(&data));
    }
}
/// An old answer to a request under another spelling is a downgrade as well; as a plain peer the operator's own entry would be dropped
#[test]
fn a_pin_holds_in_whatever_letters_the_address_is_written() {
    let (id, now) = (Identity::new_().address, 1_000_000);
    let mut s = PinStore::new(None);
    s.record("http://peer.example:7803", &id, &[7; 32], now);
    for u in ["http://PEER.example:7803", "http://peer.example:07803"] {
        assert!(matches!(s.on_old_peer(u, Mode::Require, now), Action::Refuse("downgrade")), "{u}");
        assert!(s.refused_plain().is_empty() && s.pinned_id(u) == Some(id.as_str()));
    }
    // one without a pin, and its handshake under the other spelling
    assert!(matches!(s.on_old_peer("http://OLD.example:1", Mode::Require, now), Action::Refuse("plain-peer")));
    s.record("http://old.example:1", &id, &[7; 32], now);
    assert!(s.refused_plain().is_empty());
    // a file with two spellings: the later contact counts
    let f = std::env::temp_dir().join(format!("jj-pins-{}.json", std::process::id()));
    let other = Identity::new_().address;
    std::fs::write(&f, serde_json::json!({ "pins": { "http://A.example:1": { "id": id, "seen": now }, "http://a.example:1": { "id": other, "seen": now - 1 } }, "keys": {} }).to_string()).unwrap();
    let (s, broken) = PinStore::load(Some(f.clone()), now);
    let _ = std::fs::remove_file(&f);
    assert!(broken.is_none() && s.pinned_id("http://a.example:1") == Some(id.as_str()));
}

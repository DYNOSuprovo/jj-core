// A keystore made in a window (`words`, then `create` with them), and one that belongs to a single network.
// Run: cargo test --release --test keystore_network
mod common;
use common::went_well;
use jj_core::services::write_address;
use jj_core::wallet::{account, new_mnemonic, open_keystore, seed};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const PASSWORD: &str = "test-password-1";
struct Dir(PathBuf);
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
impl Dir {
    fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-keystore-{}-{}", name, std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); Dir(d) }
    fn file(&self) -> PathBuf { self.0.join("k.json") }
}
/// the program as a window calls it: one record on stdin. -> (went well, all it wrote)
fn run(d: &Dir, command: &[&str], options: Value, words: Option<&str>) -> (bool, String) {
    let mut sec = json!({ "keystore": d.file().to_string_lossy() });
    for (k, v) in options.as_object().unwrap() { sec[k] = v.clone(); }
    let mut record = json!({ "parola": PASSWORD, "kalan": command, "sec": sec });
    if let Some(w) = words { record["words"] = json!(w); }
    let mut p = Command::new(env!("CARGO_BIN_EXE_jjnet")).env("JJ_DATA", &d.0).env("JJ_INPUT", "json").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    p.stdin.take().unwrap().write_all(record.to_string().as_bytes()).unwrap();
    let o = p.wait_with_output().unwrap();
    (went_well(o.status), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}
/// a node of which only the network's name matters; also: the paths it was asked for
fn node(rules: Value) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (at, asked) = (format!("http://{}", l.local_addr().unwrap()), Arc::new(Mutex::new(Vec::new())));
    let seen = asked.clone();
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        let mut b = [0u8; 4096];
        let n = s.read(&mut b).unwrap_or(0);
        let path = String::from_utf8_lossy(&b[..n]).split(' ').nth(1).unwrap_or("").to_string();
        let body = if path == "/rules" { rules.to_string() } else { "{}".into() };
        seen.lock().unwrap().push(path);
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
    });
    (at, asked)
}

#[test]
fn a_window_makes_a_keystore_from_words_it_showed() {
    let d = Dir::new("make");
    let new = || { let (ok, w) = run(&d, &["words"], json!({}), None); assert!(ok, "{w}"); w.trim().to_string() };
    let (w, other) = (new(), new());
    assert!(w.split(' ').count() == 24 && w != other);
    assert!(!d.file().exists(), "the words alone make no keystore");
    // nothing is made from words that are none, from fewer than 24, or for a network that has no such name
    let twelve = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    for bad in [twelve, "one two", &w.replacen(' ', " x ", 1)] { assert!(!run(&d, &["create"], json!({}), Some(bad)).0 && !d.file().exists(), "{bad}"); }
    assert!(!run(&d, &["create"], json!({ "network": "../x" }), Some(&w)).0 && !d.file().exists());

    let (ok, out) = run(&d, &["create"], json!({ "network": "a-test-1" }), Some(&w));
    assert!(ok && !out.contains(&w), "the words are not written again: {ok}");
    let k: Value = serde_json::from_str(&std::fs::read_to_string(d.file()).unwrap()).unwrap();
    assert_eq!((k["network"].as_str(), open_keystore(&k, PASSWORD).unwrap()), (Some("a-test-1"), w.clone()));
    assert!(out.contains(&write_address(&account(&seed(&w, ""), 0).address).unwrap()));
    let before = std::fs::read(d.file()).unwrap();
    assert!(!run(&d, &["create"], json!({}), Some(&other)).0);
    assert_eq!(std::fs::read(d.file()).unwrap(), before, "never overwritten");
    // the words of a keystore that exists are not given to a program
    let (ok, out) = run(&d, &["mnemonic"], json!({}), None);
    assert!(!ok && !out.contains(&w));
}
#[test]
fn words_are_no_option_and_not_for_a_terminal_command() {
    let d = Dir::new("option");
    let w = new_mnemonic();
    let o = Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["words"]).env("JJ_DATA", &d.0).env_remove("JJ_INPUT").stdin(Stdio::null()).output().unwrap();
    assert!(!went_well(o.status) && o.stdout.is_empty());
    // given as an option they are not used: the keystore gets words of its own
    let (ok, out) = run(&d, &["create"], json!({ "words": w }), None);
    assert!(ok, "{out}");
    let k: Value = serde_json::from_str(&std::fs::read_to_string(d.file()).unwrap()).unwrap();
    assert!(k["network"].is_null() && open_keystore(&k, PASSWORD).unwrap() != w);
}
#[test]
fn a_keystore_of_one_network_is_refused_on_another() {
    let d = Dir::new("other");
    assert!(run(&d, &["create"], json!({ "network": "a-test-1" }), Some(&new_mnemonic())).0);
    let to = write_address(&account(&[7u8; 64], 0).address).unwrap();
    for rules in [json!({ "network": "b-test-1" }), json!({ "network": "a-test-10" }), json!({ "network": "" }), json!({})] {
        let (at, asked) = node(rules.clone());
        for command in [vec!["balance"], vec!["send", &to, "1"], vec!["name-register", "alice"], vec!["msg-send", &to, "x"]] {
            let (ok, out) = run(&d, &command, json!({ "node": at }), None);
            assert!(!ok && out.contains("OTHER NETWORK"), "{rules} {command:?}: {out}");
        }
        assert!(!asked.lock().unwrap().iter().any(|p| p.starts_with("/tx") || p.starts_with("/envelope") || p.starts_with("/balance")), "{rules}: {asked:?}");
    }
    let (at, asked) = node(json!({ "network": "a-test-1" }));
    assert!(!run(&d, &["balance"], json!({ "node": at }), None).1.contains("OTHER NETWORK"));
    assert!(asked.lock().unwrap().len() > 1, "its own network: the command goes on");
    // needs no node: the address is the same everywhere
    assert!(run(&d, &["address", "0"], json!({ "node": "http://127.0.0.1:1" }), None).0);
    // a keystore without a mark is for a chain without a name; on a named network it is refused before the password is used, and told how to make one
    let e = Dir::new("plain");
    assert!(run(&e, &["create"], json!({}), Some(&new_mnemonic())).0);
    let before = asked.lock().unwrap().len();
    for command in [vec!["balance"], vec!["send", &to, "1"], vec!["msg-send", &to, "x"]] {
        let (ok, out) = run(&e, &command, json!({ "node": at }), None);
        assert!(!ok && out.contains("OTHER NETWORK") && out.contains("create --network a-test-1"), "{command:?}: {out}");
    }
    assert!(!asked.lock().unwrap()[before..].iter().any(|p| p.starts_with("/tx") || p.starts_with("/envelope") || p.starts_with("/balance")));
    for rules in [json!({ "network": "" }), json!({})] { assert!(!run(&e, &["balance"], json!({ "node": node(rules).0 }), None).1.contains("OTHER NETWORK")); }
    assert!(run(&e, &["address", "0"], json!({ "node": at }), None).0, "needs no node");
}

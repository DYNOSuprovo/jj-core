// Shared by join_rules.rs and setup_page.rs: throwaway keys, made at run time, and checkpoint files signed with them.
#![allow(dead_code)]
use ed25519_dalek::{Signer, SigningKey};
use jj_core::join::{Checkpoint, Trust, NAMESPACE};
use jj_core::services::base64_encode;
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::path::PathBuf;

pub struct Key(SigningKey);
fn part(b: &[u8]) -> Vec<u8> { [&(b.len() as u32).to_be_bytes()[..], b].concat() }
impl Key {
    pub fn throwaway() -> Key { Key(SigningKey::from_bytes(&jj_core::services::random32())) }
    fn blob(&self) -> Vec<u8> { [part(b"ssh-ed25519"), part(self.0.verifying_key().as_bytes())].concat() }
    /// as in a .pub file
    pub fn line(&self) -> String { format!("ssh-ed25519 {} test", base64_encode(&self.blob())) }
    /// what `ssh-keygen -Y sign -n <space>` writes (PROTOCOL.sshsig); `ssh_keygen_makes_the_same_format` checks the format against the real tool
    pub fn sign(&self, text: &str, space: &str) -> String {
        let tail = |last: &[u8]| [part(space.as_bytes()), part(b""), part(b"sha512"), part(last)].concat();
        let sig = self.0.sign(&[b"SSHSIG".to_vec(), tail(&Sha512::digest(text))].concat()).to_bytes();
        armor(&[b"SSHSIG\0\0\0\x01".to_vec(), part(&self.blob()), tail(&[part(b"ssh-ed25519"), part(&sig)].concat())].concat())
    }
    pub fn file(&self, c: &Checkpoint) -> String { c.text() + &self.sign(&c.text(), NAMESPACE) }
}
pub fn armor(blob: &[u8]) -> String {
    let b64 = base64_encode(blob);
    let lines: Vec<&str> = b64.as_bytes().chunks(70).map(|c| std::str::from_utf8(c).unwrap()).collect();
    format!("-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n", lines.join("\n"))
}
pub fn checkpoint(network: &str, rules: &Value, height: i64, hash: &str, date: &str) -> Checkpoint {
    Checkpoint { network: network.into(), rules: jj_core::rules::hash(rules), height, hash: hash.into(), date: date.into() }
}
/// no network, and these lists of keys
pub fn keys(release: &[&Key], checkpoint: &[&Key]) -> Trust {
    let lines = |k: &[&Key]| k.iter().map(|k| k.line()).collect();
    Trust { networks: Vec::new(), release_keys: lines(release), checkpoint_keys: lines(checkpoint) }
}
/// a catalogue with one open network; `keys`: its checkpoint keys
pub fn trust(name: &str, rules: &Value, seeds: &[&str], checkpoint: Option<&str>, keys: &[&Key]) -> Trust {
    let text = json!({ "networks": [{ "name": name, "label": "Test network", "state": "open", "rulesHash": jj_core::rules::hash(rules), "seeds": seeds, "checkpoint": checkpoint }] }).to_string();
    let lines: Vec<String> = keys.iter().map(|k| k.line()).collect();
    Trust::parse(&text, &[], &lines.iter().map(|l| l.as_str()).collect::<Vec<_>>()).unwrap()
}
/// Did the program do it? `false` is for a program that says no and ends with a code of its own (1, 2 or 3). One that crashed or panicked said nothing: that is no answer, and the test fails
pub fn went_well(s: std::process::ExitStatus) -> bool {
    match s.code() { Some(0) => true, Some(1..=3) => false, _ => panic!("the program crashed: {s}") }
}
/// A port for a node of a test. The node opens its sites ten ports higher, so both are free now, and no other test of this program gets one of them. They lie below
/// the ports that a system gives to connections: one of those can be taken at any moment, also by a test that only asks a node
pub fn node_port() -> u16 {
    static GIVEN: std::sync::Mutex<Vec<u16>> = std::sync::Mutex::new(Vec::new());
    let mut given = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let r = jj_core::services::random32();
        let port = 10_000 + u16::from_le_bytes([r[0], r[1]]) % 20_000;
        let free = |p: u16| !given.contains(&p) && std::net::TcpListener::bind(("127.0.0.1", p)).is_ok();
        if free(port) && free(port + 10) { given.extend([port, port + 10]); return port; }
    }
}
/// a temporary folder, removed at the end
pub struct Dir(pub PathBuf);
impl Dir { pub fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-join-{}-{}", std::process::id(), name)); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); Dir(d) } }
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

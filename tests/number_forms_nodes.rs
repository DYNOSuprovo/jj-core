// Numbers in other spellings between running nodes: a chain with a block whose height is written `4.0` (valid below strictBlockHeight) syncs like
// any other. Two real nodes on free ports of 127.0.0.1, for some seconds. The rules themselves: tests/number_forms.rs.
// Run: cargo test --release --test number_forms_nodes
use jj_core::chain::{find_work, Chain, Config};
use serde_json::{json, Value};

/// the next block of `z`, empty; `change` edits it before the proof of work
fn block(z: &Chain, change: impl FnOnce(&mut Value)) -> Value {
    let (mut b, work) = z.candidate("m", 0, 0);
    b["zaman"] = json!(1_700_000_000_000i64 + (z.height_at(&z.tip) + 1) * 60_000);
    change(&mut b);
    find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
    b
}
struct Node(std::process::Child);
impl Drop for Node { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }
/// A chain with a block whose height is written `4.0` (valid below the strict form). A node that starts later loads it from its peer like any other
#[test]
fn a_chain_with_a_number_in_another_spelling_syncs() {
    let dir = std::env::temp_dir().join(format!("jj-number-forms-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let rules = json!({ "timedHeight": 1, "blockTime": 60_000, "initialWork": 2 });
    let mut z = Chain::new_(Config::from_rules(&rules, 1));
    let mut lines = String::new();
    for h in 1..=7 {
        let b = block(&z, |b| if h == 4 { b["yukseklik"] = json!(4.0); });
        z.add_block(&b, i64::MAX).unwrap();
        lines += &(b.to_string() + "\n");
    }
    assert!(lines.contains("\"yukseklik\":4.0,"));
    let free = || (0..).map(|i| 22_000 + (std::process::id() % 400) as u16 * 2 + i * 23 % 900).find(|p| [*p, p + 10].iter().all(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())).unwrap();
    let start = |name: &str, port: u16, peers: &str| {
        let d = dir.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("rules.json"), rules.to_string()).unwrap();
        if peers.is_empty() { std::fs::write(d.join("zincir.jsonl"), &lines).unwrap(); }
        let log = std::fs::File::create(dir.join(format!("{}.log", name))).unwrap();
        Node(std::process::Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["node", "--mine", "0", "--discovery", "0", "--difficulty", "1", "--peer-interval", "1", "--peers", peers, "--port", &port.to_string(), "--data"]).arg(&d).stdin(std::process::Stdio::null()).stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap())
    };
    let height = |port: u16| jj_core::client::get_json(&format!("http://127.0.0.1:{}/tip", port)).and_then(|t| t["yukseklik"].as_i64()).unwrap_or(-1);
    let until = |port: u16| (0..150).any(|_| { std::thread::sleep(std::time::Duration::from_millis(200)); height(port) == 7 });
    let first = free();
    let _one = start("one", first, "");
    let loaded = until(first);
    let second = free();
    let _two = start("two", second, &format!("http://127.0.0.1:{}", first));
    let synced = loaded && until(second);
    let log = std::fs::read_to_string(dir.join("two.log")).unwrap_or_default();
    drop((_one, _two));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(loaded, "the first node reads its own file");
    assert!(synced, "the second node did not get there:\n{}", log);
}

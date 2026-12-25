// Swaps against coins of value are not open (src/wallet_cli.rs, `open_coin`; the conditions are in PROTOCOL.md, "Locked swaps"). Nothing a user can type,
// set or put into a file lifts that. The real program, with a real keystore and well-made texts and files. Also: who can read the files of a swap.
// Run: cargo test --release --test swap_gate
mod common;
use jj_core::chain::{sha, UNIT};
use jj_core::deal::{Ask, Deal, Kept, COUNTERPARTS};
use jj_core::wallet::{account, account_from_seed, new_mnemonic, seed, write_keystore, Account};
use serde_json::{json, Map};
use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const PASSWORD: &str = "throwaway password";
struct Setup { dir: PathBuf, me: Account, listener: TcpListener }
impl Drop for Setup { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }
fn setup(name: &str) -> Setup {
    let dir = std::env::temp_dir().join(format!("jj-swap-gate-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("takas")).unwrap();
    let words = new_mnemonic();
    std::fs::write(dir.join("cuzdan.json"), write_keystore(&words, PASSWORD, 1).unwrap().to_string()).unwrap();
    Setup { dir, me: account(&seed(&words, ""), 0), listener: TcpListener::bind("127.0.0.1:0").unwrap() }
}
impl Setup {
    /// a JJ node and a Nimiq node at an address where nobody must ever knock
    fn url(&self) -> String { format!("http://{}", self.listener.local_addr().unwrap()) }
    fn run(&self, args: &[&str], json_input: bool) -> (bool, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.env("JJ_DATA", &self.dir).env_remove("JJ_INPUT").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut input = format!("{PASSWORD}\nyes\nyes\n");
        if json_input {
            let at = args.iter().position(|a| a.starts_with("--")).unwrap_or(args.len());
            let options: Map<String, _> = args[at..].chunks(2).map(|o| (o[0][2..].to_string(), json!(o.get(1).copied().unwrap_or("")))).collect();
            input = json!({ "parola": PASSWORD, "kalan": &args[..at], "sec": options }).to_string();
            c.env("JJ_INPUT", "json");
        } else { c.args(args); }
        let mut p = c.spawn().unwrap();
        let _ = p.stdin.take().unwrap().write_all(input.as_bytes());
        let o = p.wait_with_output().unwrap();
        (common::went_well(o.status), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    /// refused for the right reason, and neither of the two nodes was asked anything
    fn closed(&self, args: &[&str]) {
        self.listener.set_nonblocking(true).unwrap();
        for j in [false, true] {
            let (ok, t) = self.run(args, j);
            assert!(!ok && t.contains("not open yet"), "{:?}: {}", args, t);
            assert!(self.listener.accept().is_err(), "{:?}: a node was asked", args);
        }
    }
}
fn ask(buyer: &Account, coin: &str) -> Ask { Ask { network: "".into(), buyer: buyer.address.clone(), jj: 5 * UNIT, coin: coin.into(), other: 100_000, pays_from: "NQ7700000000000000000000000000000001".into(), until: 4_000_000_000_000, nonce: sha("n") } }
fn deal(a: &Ask, seller: &Account) -> Deal { Deal { ask: a.clone(), seller: seller.address.clone(), receives_at: "NQ7700000000000000000000000000000001".into(), lock: sha("l"), hash: sha("h") } }

#[test]
fn nothing_opens_swaps_against_coins_of_value() {
    for real in COUNTERPARTS.iter().filter(|c| !c.test) { closed_against(real.coin); }
    assert!(COUNTERPARTS.iter().filter(|c| !c.test).count() >= 2, "the list has real coins, so this test tries them");
}
fn closed_against(coin: &str) {
    let s = setup(coin);
    let (url, them) = (s.url(), account_from_seed([7; 32]));
    let (from_them, from_me) = (ask(&them, coin), ask(&s.me, coin));
    let (request, answer) = (from_them.text(&them), deal(&from_me, &them).text(&them));
    // options that exist, and names somebody might hope for
    let node = ["--node", url.as_str(), "--nimiq", url.as_str(), "--xrp", url.as_str()];
    for extra in [&[][..], &["--account", "0"], &["--fee", "1"], &["--hours", "6"], &["--force", "1"], &["--yes", "1"], &["--real", "1"], &["--coin", "NIM-test"], &["--test", "1"], &["--allow", coin], &["--watch", "1"]] {
        for command in [&["swap-ask", "5", coin, "70"][..], &["swap-lock", &request], &["swap-pay", &answer]] { s.closed(&[command, &node, extra].concat()); }
    }
    // the files of swaps, as if they had been begun: the buyer's before and after paying, the seller's with a claim that was shown
    let paid = json!({ "pay": { "hash": sha("x"), "bytes": "00", "lock": "NQ7700000000000000000000000000000001", "end": 1 } }).as_object().unwrap().clone();
    let claim = json!({ "seen": true, "open": true, "coin": "NIM-test", "claim": { "lock": "NQ7700000000000000000000000000000001", "value": 1 } }).as_object().unwrap().clone();
    let files = [
        Kept { ask: from_me.clone(), deal: None, salt: None, notes: Map::new() },
        Kept { ask: from_me.clone(), deal: Some(deal(&from_me, &them)), salt: None, notes: paid },
        Kept { ask: from_them.clone(), deal: Some(deal(&from_them, &s.me)), salt: Some(sha("s")), notes: claim },
    ];
    for k in &files {
        let p = s.dir.join("takas").join("any-name.json");
        std::fs::write(&p, k.json().to_string()).unwrap();
        s.closed(&[&["swaps"][..], &node].concat());
        s.closed(&[&["swaps"][..], &node, &["--watch", "1"]].concat());
        // swap-pay finds the request in the file, and still refuses
        s.closed(&[&["swap-pay", &answer][..], &node].concat());
        std::fs::remove_file(&p).unwrap();
    }
}

/// After a restart the program names the open swaps before it asks for the password, so that whoever does not have it at hand knows what is at stake
#[test]
fn open_swaps_are_named_before_the_password() {
    let s = setup("named");
    let them = account_from_seed([7; 32]);
    let a = ask(&them, "NIM-test");
    std::fs::write(s.dir.join("takas").join("x-seller.json"), Kept { ask: a.clone(), deal: Some(deal(&a, &s.me)), salt: Some(sha("s")), notes: Map::new() }.json().to_string()).unwrap();
    // the JJ node says its rules, without them no keystore is opened; nobody listens at port 1
    let node = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", node.local_addr().unwrap());
    std::thread::spawn(move || for mut c in node.incoming().flatten() {
        let _ = std::io::Read::read(&mut c, &mut [0u8; 4096]);
        let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
    });
    for (node, asks) in [(at.as_str(), true), ("http://127.0.0.1:1", false)] {
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.args(["swaps", "--node", node, "--nimiq", "http://127.0.0.1:1"]).env("JJ_DATA", &s.dir).env_remove("JJ_INPUT").stdin(Stdio::null());
        let o = c.output().unwrap();
        let t = String::from_utf8_lossy(&o.stdout);
        let (named, asked) = (t.find("Open swaps that wait for your password"), t.find("Keystore password"));
        assert!(!common::went_well(o.status) && named.is_some() && asked.is_some() == asks && asked.map_or(true, |a| named.unwrap() < a), "{node}: {}", t);
        assert!(t.contains("5,00 JJ against 1 NIM-test") && t.contains("cannot be seen now"), "{}", t);
    }
    assert!(s.dir.join("takas").join("x-seller.json").exists());
}
/// On a JJ network without a name nothing new begins, and that is said before the password. What is open there still goes on (the test above: `swaps` asks for it)
#[test]
fn no_offer_and_no_new_swap_on_a_network_without_a_name() {
    let s = setup("unnamed");
    let them = account_from_seed([7; 32]);
    let node = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", node.local_addr().unwrap());
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let heard = asked.clone();
    std::thread::spawn(move || for mut c in node.incoming().flatten() {
        let mut b = [0u8; 4096];
        let n = std::io::Read::read(&mut c, &mut b).unwrap_or(0);
        heard.lock().unwrap().push(String::from_utf8_lossy(&b[..n]).lines().next().unwrap_or("").to_string());
        let _ = c.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
    });
    let (request, mine) = (ask(&them, "NIM-test"), ask(&s.me, "NIM-test"));
    std::fs::write(s.dir.join("takas").join("x-buyer.json"), Kept { ask: mine.clone(), deal: None, salt: None, notes: Map::new() }.json().to_string()).unwrap();
    let (request, answer, maker) = (request.text(&them), deal(&mine, &them).text(&them), them.address.clone());
    let commands = [&["swap-ask", "5", "NIM-test", "70"][..], &["swap-lock", &request], &["swap-pay", &answer], &["offer-post", "sell", "5", "NIM-test", "70"], &["offer-post", "buy", "5", "NIM-test", "70"], &["offer-take", &maker]];
    for c in commands {
        for j in [false, true] {
            let (ok, t) = s.run(&[c, &["--node", &at, "--nimiq", "http://127.0.0.1:1"]].concat(), j);
            assert!(!ok && t.contains("has no name") && !t.contains("password"), "{c:?}: {t}");
        }
    }
    assert!(asked.lock().unwrap().iter().all(|l| l.starts_with("GET /rules ")), "only the rules were asked for: {:?}", asked.lock().unwrap());
    assert_eq!(std::fs::read_dir(s.dir.join("takas")).unwrap().count(), 1, "no file of a new swap");
}
#[test]
fn a_file_that_cannot_be_read_stops_the_program() {
    let s = setup("broken");
    std::fs::write(s.dir.join("takas").join("x.json"), "{}").unwrap();
    let (ok, t) = s.run(&["swaps", "--node", &s.url()], false);
    assert!(!ok && t.contains("Do not delete it"), "{}", t);
}

/// Files with keys and secrets belong to their user alone, whatever the umask; also if a file of that name was open to others before
#[test]
fn private_files_are_private() {
    let s = setup("mode");
    let p = s.dir.join("secret.json");
    std::fs::write(&p, "old").unwrap();
    jj_core::chain_file::replace_private(&p, b"new").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"new");
    let q = s.dir.join("key.json");
    jj_core::chain_file::create(&q, b"key").unwrap();
    assert!(jj_core::chain_file::create(&q, b"other").is_err(), "never overwritten");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for f in [&p, &q] { assert_eq!(std::fs::metadata(f).unwrap().permissions().mode() & 0o777, 0o600, "{}", f.display()); }
    }
    jj_core::chain_file::remove_private(&p).unwrap();
    assert!(!p.exists());
    let left: Vec<_> = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).filter(|n| n.contains("secret")).collect();
    assert!(left.is_empty(), "{:?}", left);
}

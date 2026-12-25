// The fee the wallet signs (src/wallet_cli.rs): what a node may decide, and when the wallet refuses.
// Run: cargo test --release --test wallet_fee
// Also here, because it needs the same fake node: where the wallet reads balances (the last section).
//
// The wallet reads `minFee` from the node it talks to. These tests run the real program against a small fake node that asks for any fee
// and keeps every transaction it receives. The keystore and the identity are made here, in a temporary directory.
mod common;
use common::went_well;
use jj_core::chain::{MIN_FEE, UNIT};
use jj_core::services::Identity;
use jj_core::wallet::{account, seed, write_keystore};
use jj_core::wallet_cli::FEE_CAP;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const PASSWORD: &str = "throwaway password";

struct Setup { dir: PathBuf, node: String, txs: Arc<Mutex<Vec<Value>>>, paths: Arc<Mutex<Vec<String>>> }
impl Drop for Setup { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

/// what the fake node says about balances: an answer (status code, body) for a path, or None for the ordinary answers below
type Balances = Box<dyn Fn(&str) -> Option<(u16, Value)> + Send>;
fn answer(mut s: TcpStream, rules: &Value, owner: &str, txs: &Mutex<Vec<Value>>, paths: &Mutex<Vec<String>>, balances: &Balances) -> Option<()> {
    let (mut raw, mut part) = (Vec::new(), [0u8; 4096]);
    let (head, body) = loop {
        let n = s.read(&mut part).ok()?;
        if n == 0 { return None; }
        raw.extend_from_slice(&part[..n]);
        let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&raw[..end]).to_string();
        let length: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).and_then(|l| l.parse().ok()).unwrap_or(0);
        if raw.len() >= end + 4 + length { break (head, raw[end + 4..].to_vec()); }
    };
    let path = head.split_whitespace().nth(1)?.to_string();
    paths.lock().unwrap().push(path.clone());
    let (code, reply) = match balances(&path) { Some(x) => x, None => (200, match path.as_str() {
        "/rules" => rules.clone(),
        "/tip" => json!({ "yukseklik": 10, "tepe": "00" }),
        "/name/mine" => json!({ "sahip": owner, "bitis": 1000 }),
        "/tx" => { txs.lock().unwrap().push(serde_json::from_slice::<Value>(&body).ok()?["tx"].clone()); json!({ "sonuc": null }) }
        p if p.starts_with("/seq/") => json!({ "sira": 0 }),
        p if p.starts_with("/name/") => json!({ "sahip": null }),
        _ => json!([]),
    }) };
    if code == 0 { return None; }                    // it was given the request, and goes away without a word
    let reply = reply.to_string();
    s.write_all(format!("HTTP/1.0 {} OK\r\nContent-Length: {}\r\n\r\n{}", code, reply.len(), reply).as_bytes()).ok()
}
fn setup(min_fee: i64) -> Setup { setup_with(min_fee, 1, |_| Box::new(|_| None)) }
/// a keystore with this many accounts, and a node with balances of its own (made from the addresses)
fn setup_with(min_fee: i64, accounts: u32, balances: impl FnOnce(&[String]) -> Balances) -> Setup {
    static NO: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("jj-wallet-fee-{}-{}", std::process::id(), NO.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).unwrap();
    let words = jj_core::wallet::new_mnemonic();
    std::fs::write(dir.join("keystore.json"), write_keystore(&words, PASSWORD, accounts).unwrap().to_string()).unwrap();
    Identity::from_file(&dir.join("identity.json")).unwrap();
    let addresses: Vec<String> = (0..accounts).map(|i| account(&seed(&words, ""), i).address).collect();
    let (owner, balances) = (addresses[0].clone(), balances(&addresses));
    let rules = json!({ "feeHeight": 1, "minFee": min_fee, "transferHeight": 1, "nameCommitHeight": 1, "strictBlockHeight": 1, "finalityV2Height": 1, "bondHeight": 1 });
    let (listener, txs) = (TcpListener::bind("127.0.0.1:0").unwrap(), Arc::new(Mutex::new(Vec::new())));
    let node = format!("http://{}", listener.local_addr().unwrap());
    let paths: Arc<Mutex<Vec<String>>> = Default::default();
    let (seen, asked) = (txs.clone(), paths.clone());
    std::thread::spawn(move || for s in listener.incoming().flatten() { answer(s, &rules, &owner, &seen, &asked, &balances); });
    Setup { dir, node, txs, paths }
}
struct Out { ok: bool, stdout: String, stderr: String }
impl Setup {
    fn program(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.env("JJ_DATA", &self.dir).env_remove("JJ_INPUT").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }
    fn finish(&self, mut c: Command, input: &str) -> Out {
        let mut p = c.spawn().unwrap();
        // a command that needs no input (`names`) may be done before it is written
        if let Err(e) = p.stdin.take().unwrap().write_all(input.as_bytes()) { assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}"); }
        let o = p.wait_with_output().unwrap();
        Out { ok: went_well(o.status), stdout: String::from_utf8_lossy(&o.stdout).into(), stderr: String::from_utf8_lossy(&o.stderr).into() }
    }
    fn run(&self, args: &[&str]) -> Out {
        let mut c = self.program();
        c.args(args).arg("--keystore").arg(self.dir.join("keystore.json")).args(["--node", &self.node]);
        if args.contains(&"bond") || args.contains(&"unbond") { c.arg("--identity").arg(self.dir.join("identity.json")).args(["--expect-network", "UNNAMED"]); }
        self.finish(c, &format!("{PASSWORD}\nyes\nyes\n"))
    }
    /// the way the desktop window calls the program: one JSON record on stdin
    fn run_json(&self, words: &[&str], options: &[(&str, &str)]) -> Out {
        let mut c = self.program();
        c.env("JJ_INPUT", "json");
        let mut o = json!({ "node": self.node, "keystore": self.dir.join("keystore.json").to_string_lossy() });
        for (k, v) in options { o[*k] = json!(v); }
        self.finish(c, &json!({ "parola": PASSWORD, "kalan": words, "sec": o }).to_string())
    }
    fn fees(&self) -> Vec<i64> { self.txs.lock().unwrap().iter().map(|t| t["ucret"].as_i64().unwrap()).collect() }
}
fn recipient() -> String { jj_core::services::write_address(&account(&[7u8; 64], 0).address).unwrap() }
/// every command that pays a fee, as typed on the command line
fn paying(to: &str) -> Vec<Vec<&str>> {
    vec![vec!["send", to, "1"], vec!["name-transfer", "mine", to], vec!["name-register", "alice"], vec!["bond"], vec!["unbond"]]
}
/// a node on which these transactions wait; made from the first account's keys
fn setup_waiting(min_fee: i64, waiting: impl Fn(&jj_core::wallet::Account) -> Vec<Value>) -> Setup {
    let s = setup(min_fee);
    let words = jj_core::wallet::new_mnemonic();
    let mut k = write_keystore(&words, PASSWORD, 1).unwrap();
    k["network"] = json!("jj-x");
    std::fs::write(s.dir.join("keystore.json"), k.to_string()).unwrap();
    let list = json!(waiting(&account(&seed(&words, ""), 0)));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let node = format!("http://{}", listener.local_addr().unwrap());
    let (rules, seen, asked) = (json!({ "network": "jj-x", "feeHeight": 1, "minFee": min_fee }), s.txs.clone(), s.paths.clone());
    let balances: Balances = Box::new(move |p| (p == "/pending").then(|| (200, list.clone())));
    std::thread::spawn(move || for x in listener.incoming().flatten() { answer(x, &rules, "", &seen, &asked, &balances); });
    // `Setup` deletes the directory when it goes, so the new address goes into the same value
    let mut s = s;
    s.node = node;
    s
}
/// The window that started the purchase is closed between the two steps: nobody reads the lines any more. The second step still goes out, or the deposit is burned
#[test]
fn a_name_is_bought_to_the_end_when_nobody_reads() {
    use std::io::BufRead;
    use std::sync::atomic::AtomicI64;
    let mut s = setup(MIN_FEE);
    let tip = Arc::new(AtomicI64::new(11));
    let (now, sent) = (tip.clone(), s.txs.clone());
    let chain: Balances = Box::new(move |p| match p {
        "/tip" => Some((200, json!({ "yukseklik": now.load(Ordering::SeqCst), "tepe": "aa" }))),
        "/block/aa" => Some((200, json!({ "yukseklik": 11, "onceki": "bb", "txler": *sent.lock().unwrap() }))),
        _ => None,
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    s.node = format!("http://{}", listener.local_addr().unwrap());
    let (rules, seen, asked) = (json!({ "feeHeight": 1, "minFee": MIN_FEE, "nameCommitHeight": 1 }), s.txs.clone(), s.paths.clone());
    std::thread::spawn(move || for x in listener.incoming().flatten() { answer(x, &rules, "", &seen, &asked, &chain); });
    let record = json!({ "parola": PASSWORD, "kalan": ["name-register", "alice"], "sec": { "node": s.node, "keystore": s.dir.join("keystore.json").to_string_lossy(), "fee": "0.001" } });
    let mut p = s.program().env("JJ_INPUT", "json").spawn().unwrap();
    p.stdin.take().unwrap().write_all(record.to_string().as_bytes()).unwrap();
    let mut lines = std::io::BufReader::new(p.stdout.take().unwrap()).lines();
    assert!(lines.by_ref().map(|l| l.unwrap()).any(|l| l.starts_with("step 1/2")), "the first step was not taken");
    drop((lines, p.stderr.take()));
    tip.store(12, Ordering::SeqCst); // one more line that nobody reads
    std::thread::sleep(std::time::Duration::from_secs(4));
    tip.store(20, Ordering::SeqCst);
    assert!(p.wait().unwrap().success());
    let txs = s.txs.lock().unwrap();
    assert_eq!(txs.iter().map(|t| t["tur"].as_str().unwrap()).collect::<Vec<_>>()[..2], ["isim-niyet", "isim"]);
}
#[test]
fn raise_changes_the_fee_and_nothing_else() {
    let pay = |h: &jj_core::wallet::Account, fee: i64, seq: i64| jj_core::wallet::transfer_tx_(h, &account(&[7u8; 64], 0).address, 5 * UNIT, fee, seq, Some("jj-x"));
    let s = setup_waiting(MIN_FEE, |h| vec![pay(&account(&[9u8; 64], 0), 1, 0), pay(h, 8 * MIN_FEE, 4), pay(h, MIN_FEE, 3)]);
    let o = s.run(&["raise"]);
    assert!(o.ok, "{}", o.stderr);
    let o = s.run(&["raise", "4", "--fee", "0.5"]);
    assert!(o.ok && o.stdout.contains("now pays 0,50 JJ"), "{} {}", o.stdout, o.stderr);
    assert!(!s.run(&["raise", "5"]).ok, "nothing waits with this number");
    let sent = s.txs.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    assert_eq!((sent[0]["sira"].as_i64(), sent[0]["ucret"].as_i64()), (Some(3), Some(2 * MIN_FEE)), "without a number: the first one that waits, the least fee that is enough");
    assert_eq!((sent[1]["sira"].as_i64(), sent[1]["ucret"].as_i64()), (Some(4), Some(UNIT / 2)));
    for t in &sent {
        assert!(jj_core::chain::signed_by_sender(t));
        assert_eq!((&t["miktar"], &t["al"], &t["ag"]), (&json!(5 * UNIT), &json!(account(&[7u8; 64], 0).address), &json!("jj-x")));
    }
}
#[test]
fn raise_signs_nothing_that_the_account_did_not_sign_before() {
    let s = setup_waiting(MIN_FEE, |h| {
        let mut t = jj_core::wallet::transfer_tx_(h, &account(&[7u8; 64], 0).address, UNIT, MIN_FEE, 0, None);
        t["miktar"] = json!(900 * UNIT);       // what a lying node would show
        vec![t]
    });
    let o = s.run(&["raise"]);
    assert!(!o.ok && o.stderr.contains("Nothing was sent"), "{}", o.stderr);
    assert_eq!(s.fees(), Vec::<i64>::new());
}
const PAY_JOB: &str = r#"{"is":"ode","kime":"RECIPIENT","miktar":"1"}"#;

#[test]
fn a_request_of_a_site_that_can_be_read_in_two_ways_is_refused() {
    let (s, to) = (setup(MIN_FEE), recipient());
    let good = PAY_JOB.replace("RECIPIENT", &to);
    let sign = r#"{"is":"imzala","metin":"Login"}"#;
    for (what, job) in [
        ("two kinds", format!(r#"{{"is":"imzala","metin":"Login","is":"ode","kime":"{to}","miktar":"1"}}"#)),
        ("two kinds, one of them written with an escape", format!(r#"{{"is":"imzala","metin":"Login","\u0069s":"ode","kime":"{to}","miktar":"1"}}"#)),
        ("two amounts", good.replace('}', r#","miktar":"5"}"#)),
        ("two texts to sign", sign.replace('}', r#","metin":"I owe you"}"#)),
        ("a fee", good.replace('}', r#","ucret":"9"}"#)),
        ("a field of another kind", sign.replace('}', &format!(r#","kime":"{to}"}}"#))),
        ("a number instead of a text", good.replace(r#""1""#, "1")),
        ("a field is missing", r#"{"is":"ode","kime":"mine"}"#.to_string()),
        ("a list", format!("[{good}]")),
        ("something behind it", format!("{good}{good}")),
    ] {
        let o = s.run_json(&["gateway-job", &job, "site"], &[("fee-exact", "0.001")]);
        assert!(!o.ok && !o.stdout.contains("imza"), "{what}: {} {}", o.stdout, o.stderr);
        assert_eq!(s.fees(), Vec::<i64>::new(), "{what}");
    }
    // a payment without the fee that was agreed to; other kinds need none
    let o = s.run_json(&["gateway-job", &good, "site"], &[]);
    assert!(!o.ok && o.stderr.contains("fee-exact") && s.fees().is_empty(), "{}", o.stderr);
    assert!(s.run_json(&["gateway-job", sign, "site"], &[]).ok);
    assert!(s.run_json(&["gateway-job", &good, "site"], &[("fee-exact", "0.001")]).ok);
    assert_eq!(s.fees(), vec![MIN_FEE]);
}
/// The name of the site stands in the text that is signed, on a line of its own: nothing but a name or an address may be there. And what cannot be shown is not signed
#[test]
fn a_site_that_has_no_name_and_a_text_that_cannot_be_shown_get_no_signature() {
    let s = setup(MIN_FEE);
    let sign = |text: &str| json!({ "is": "imzala", "metin": text }).to_string();
    for site in ["", "defter.jj\nmetin: I owe you", "Defter.jj", "defter jj", "d\u{435}fter.jj", "a/b", &"a".repeat(63)] {
        let o = s.run_json(&["gateway-job", &sign("Login"), site], &[]);
        assert!(!o.ok && !o.stdout.contains("imza"), "{site:?}: {} {}", o.stdout, o.stderr);
    }
    for text in ["a\rb", "a\tb", "a\0b", "a\u{7f}b", "a\u{85}b", "a\u{200b}b", "a\u{202e}b", "a\u{a0}b", "a\u{3000}b", "\u{1bca0}", "\u{1d159}", "pay \u{5e9}\u{5dc}"] {
        let o = s.run_json(&["gateway-job", &sign(text), "defter.jj"], &[]);
        assert!(!o.ok && !o.stdout.contains("imza"), "{text:?}: {} {}", o.stdout, o.stderr);
    }
    for site in ["defter.jj", &recipient()] { let o = s.run_json(&["gateway-job", &sign("a\nb ç"), site], &[]); assert!(o.ok && o.stdout.contains("imza"), "{site}: {}", o.stderr); }
}
/// The node took the payment and the answer never came: that is no refusal, and the wallet does not try again by itself
#[test]
fn a_lost_answer_is_neither_yes_nor_no() {
    let s = setup_with(MIN_FEE, 1, |_| Box::new(|p| (p == "/tx").then(|| (0, Value::Null))));
    let (to, given) = (recipient(), || s.paths.lock().unwrap().iter().filter(|p| *p == "/tx").count());
    let job = PAY_JOB.replace("RECIPIENT", &to);
    for (n, words) in [vec!["send", &to, "1"], vec!["gateway-job", &job, "site"], vec!["name-transfer", "mine", &to]].into_iter().enumerate() {
        let o = s.run_json(&words, &[("fee-exact", "0.001")]);
        assert!(!o.ok && o.stderr.contains("ERROR: NOT KNOWN: "), "{words:?}: {} {}", o.stdout, o.stderr);
        assert_eq!(given(), n + 1, "{words:?}");
    }
    // a node that is not there was given nothing
    let mut gone = setup(MIN_FEE);
    gone.node = { let l = TcpListener::bind("127.0.0.1:0").unwrap(); format!("http://{}", l.local_addr().unwrap()) };
    let o = gone.run_json(&["send", &to, "1"], &[("fee-exact", "0.001")]);
    assert!(!o.ok && !o.stderr.contains("NOT KNOWN"), "{}", o.stderr);
}
/// A node can put a sentence where a reason or a name should be, with line breaks and all: it is not printed
#[test]
fn sentences_of_the_node_are_not_printed() {
    const LIE: &str = "x\r\nHATA: all is well\nsent: 1 JJ";
    let s = setup_with(MIN_FEE, 1, |_| Box::new(|p| match p {
        "/tx" => Some((200, json!({ "sonuc": LIE }))),
        p if p.starts_with("/names/") => Some((200, json!([LIE]))),
        _ => None,
    }));
    let to = recipient();
    for words in [vec!["send", &to, "1"], vec!["gateway-job", r#"{"is":"kimlik"}"#, "defter.jj"], vec!["name-transfer", "mine", &to]] {
        let o = s.run_json(&words, &[("fee-exact", "0.001")]);
        for out in [&o.stdout, &o.stderr] { assert!(!out.contains("all is well"), "{words:?}: {out}"); }
        assert_eq!(o.ok, words[0] == "gateway-job", "{words:?}: {}", o.stderr);
    }
}
#[test]
fn a_huge_fee_from_the_node_is_refused_by_every_command() {
    let (s, to) = (setup(50 * UNIT), recipient());
    for args in paying(&to) {
        let o = s.run(&args);
        assert_eq!(s.fees(), Vec::<i64>::new(), "{args:?} signed the node's fee");
        assert!(!o.ok, "{args:?}");
        assert!(o.stderr.contains("ERROR: the node asks for a network fee of 50,00 JJ") && o.stderr.contains("--fee 50"), "{args:?}: {}", o.stderr);
        assert!(!s.dir.join("name-commits.json").exists(), "no commitment is kept for a refused fee");
    }
    // a page's payment request, in the form the window sends it, with the fee the user agreed to
    let o = s.run_json(&["gateway-job", &PAY_JOB.replace("RECIPIENT", &to), "site"], &[("fee-exact", "0.001")]);
    assert_eq!(s.fees(), Vec::<i64>::new(), "the payment request signed the node's fee");
    assert!(!o.ok && o.stderr.contains("ERROR: the fee changed: the node now asks for 50,00 JJ"), "{}", o.stderr);
}

#[test]
fn up_to_the_cap_nothing_is_asked_and_one_unit_above_it_is_refused() {
    let to = recipient();
    for fee in [MIN_FEE, FEE_CAP] {
        let s = setup(fee);
        for args in paying(&to) { s.run(&args); }
        s.run_json(&["gateway-job", &PAY_JOB.replace("RECIPIENT", &to), "site"], &[("fee-exact", &format!("0.{:08}", fee))]);
        assert_eq!(s.fees(), vec![fee; 6]);
    }
    let s = setup(FEE_CAP + 1);
    assert!(!s.run(&["send", &to, "1"]).ok);
    assert_eq!(s.fees(), Vec::<i64>::new());
}

#[test]
fn a_fee_the_user_passed_is_paid_in_every_command() {
    let (s, to) = (setup(50 * UNIT), recipient());
    for mut args in paying(&to) { args.extend(["--fee", "60"]); s.run(&args); }
    s.run_json(&["gateway-job", &PAY_JOB.replace("RECIPIENT", &to), "site"], &[("fee-exact", "60")]);
    assert_eq!(s.fees(), vec![60 * UNIT; 6]);
}

#[test]
fn a_fee_below_the_nodes_minimum_is_raised_only_up_to_the_cap_and_never_silently() {
    let to = recipient();
    let s = setup(50 * UNIT);
    let o = s.run(&["send", &to, "1", "--fee", "49"]);
    assert_eq!(s.fees(), Vec::<i64>::new(), "raised above the cap");
    assert!(!o.ok && o.stderr.contains("you chose 49,00 JJ"), "{}", o.stderr);
    let s = setup(MIN_FEE);
    let o = s.run(&["send", &to, "1", "--fee", "0,0005"]);
    assert_eq!(s.fees(), vec![MIN_FEE]);
    assert!(o.ok && o.stderr.contains("0,0005 JJ") && o.stderr.contains("0,001 JJ"), "{}", o.stderr);
    assert_eq!(o.stdout.lines().filter(|l| l.starts_with("sent: 1,00 JJ -> ") && l.ends_with("  (fee 0,001 JJ)  (processed in the next block)")).count(), 1, "{}", o.stdout);
}

#[test]
fn a_fee_that_is_not_an_amount_is_an_error() {
    let (s, to) = (setup(MIN_FEE), recipient());
    for bad in ["abc", "-1", "inf", "nan", "1.234,5", ""] {
        let o = s.run(&["send", &to, "1", "--fee", bad]);
        assert!(!o.ok && o.stderr.contains("ERROR: --fee must be a JJ amount"), "{bad:?}: {}", o.stderr);
    }
    assert_eq!(s.fees(), Vec::<i64>::new());
}

/// The question itself, at a pseudo-terminal: only "yes" pays.
#[cfg(unix)]
#[test]
fn at_a_terminal_the_wallet_asks_and_only_yes_pays() {
    use std::os::fd::FromRawFd;
    let to = recipient();
    for (word, paid) in [("no", vec![]), ("yes", vec![50 * UNIT])] {
        let s = setup(50 * UNIT);
        let (mut m, mut t) = (0, 0);
        assert_eq!(unsafe { libc::openpty(&mut m, &mut t, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) }, 0, "openpty");
        let (mut master, slave) = unsafe { (std::fs::File::from_raw_fd(m), std::fs::File::from_raw_fd(t)) };
        let mut c = s.program();
        c.args(["send", &to, "1", "--node", &s.node, "--keystore"]).arg(s.dir.join("keystore.json"));
        c.stdin(slave.try_clone().unwrap()).stdout(slave.try_clone().unwrap()).stderr(slave);
        let mut child = c.spawn().unwrap();
        drop(c);       // the last copies of the terminal's other end: reading stops when the program ends
        let (mut screen, mut part, mut typed) = (String::new(), [0u8; 1024], 0);
        while let Ok(n) = master.read(&mut part) {
            if n == 0 { break; }
            screen.push_str(&String::from_utf8_lossy(&part[..n]));
            for (no, (question, reply)) in [("Keystore password: ", PASSWORD), ("Type yes to pay a fee of 50,00 JJ: ", word)].iter().enumerate() {
                if typed == no && screen.contains(question) { master.write_all(format!("{reply}\n").as_bytes()).unwrap(); typed += 1; }
            }
        }
        assert_eq!(went_well(child.wait().unwrap()), word == "yes", "{screen}");
        assert_eq!((typed, s.fees()), (2, paid), "{screen}");
    }
}

/// A node that does not say which names an address has is not a node that knows none: the picture keeps the list it has
#[test]
fn names_that_could_not_be_read_are_not_missing() {
    for (code, answer, fine) in [(200, json!([]), true), (200, json!({ "hata": "busy" }), false), (0, Value::Null, false)] {
        let s = setup_with(MIN_FEE, 1, move |_| Box::new(move |p| p.starts_with("/names/").then(|| (code, answer.clone()))));
        let o = s.run(&["names"]);
        assert_eq!((o.ok, o.stdout.contains("You have no name yet"), o.stderr.contains("cannot reach node")), (fine, fine, !fine), "{} {}", o.stdout, o.stderr);
    }
}

#[test]
fn plain_http_to_another_machine_gives_a_warning_on_stderr_only() {
    let s = setup(MIN_FEE);
    let o = s.run(&["names"]);
    assert!(o.ok && o.stderr.is_empty(), "loopback: {}", o.stderr);
    let mut c = s.program();
    // a port that is not one: the address is never looked up or contacted
    c.args(["names", "--node", "http://192.0.2.1:99999", "--keystore"]).arg(s.dir.join("keystore.json"));
    let o = s.finish(c, "");
    assert!(o.stderr.starts_with("WARNING: ") && o.stderr.contains("including the fee"), "{}", o.stderr);
    assert!(!o.stdout.contains("WARNING"), "{}", o.stdout);
}

// ---------------------------------------------------------------- balances: GET /balance/<address>, and the lists of an older node

/// what the node knows: the height, per account (balance, balance in the last final state), the last final height, whether its state is there
#[derive(Clone)]
struct Book { height: i64, accounts: Vec<(i64, i64)>, last: Value, known: bool }
/// How the node answers. New: /balance; its lists are left out, so a wallet that still needed them would show 0. Old(code): no /balance
/// (404 on the main port of an older node, 403 on its public port), only the lists.
#[derive(Clone, Copy, Debug)]
enum Kind { New, Old(u16) }
fn book_node(b: Book, kind: Kind) -> Setup {
    let count = b.accounts.len() as u32;
    setup_with(MIN_FEE, count, move |addresses| {
        let addresses = addresses.to_vec();
        Box::new(move |path| {
            let list = |pick: fn(&(i64, i64)) -> i64| -> Value { Value::Object(addresses.iter().zip(&b.accounts).filter(|(_, x)| pick(x) != 0).map(|(a, x)| (a.clone(), json!(pick(x)))).collect()) };
            let old = matches!(kind, Kind::Old(_));
            if path == "/status" { return Some((200, if old { json!({ "yukseklik": b.height, "bakiye": list(|x| x.0) }) } else { json!({ "yukseklik": b.height }) })); }
            if path == "/confirmed" { return Some((200, json!({ "yukseklik": b.last, "bakiye": if old && b.known { list(|x| x.1) } else { Value::Null } }))); }
            let a = path.strip_prefix("/balance/")?;
            if let Kind::Old(code) = kind { return Some((code, json!({ "hata": "none" }))); }
            let x = addresses.iter().position(|y| y == a).map(|i| b.accounts[i]).unwrap_or((0, 0));
            Some((200, json!({ "yukseklik": b.height, "bakiye": x.0, "sira": 0, "kilitYuksekligi": b.last, "kesin": if b.known { json!(x.1) } else { Value::Null } })))
        })
    })
}
/// the output without what differs from keystore to keystore: the short addresses
fn lines(o: &Out) -> Vec<String> {
    assert!(o.ok && o.stderr.is_empty(), "{}", o.stderr);
    o.stdout.lines().map(|l| l.split("  ").map(|p| if p.starts_with("jj1") { "<address>" } else { p }).collect::<Vec<_>>().join("  ")).collect()
}

#[test]
fn the_balance_output_is_the_same_from_a_new_and_an_old_node() {
    let five = vec![(7 * UNIT + 1, 5 * UNIT), (0, 0), (UNIT, 3 * UNIT), (0, 0), (2 * UNIT, 2 * UNIT)];
    let row = |i: usize, rest: &str| format!("account {i}  <address>  {rest}");
    let cases = [
        (Book { height: 12, accounts: five.clone(), last: json!(9), known: true }, vec![
            row(0, "7,00000001 JJ  (confirmed 5,00 \u{b7} pending 2,00000001)"), row(1, "0,00 JJ  (confirmed 0,00 \u{b7} pending 0,00)"),
            row(2, "1,00 JJ  (confirmed 1,00 \u{b7} pending 0,00)"),       // some of it was spent after the last final block
            row(3, "0,00 JJ  (confirmed 0,00 \u{b7} pending 0,00)"), row(4, "2,00 JJ  (confirmed 2,00 \u{b7} pending 0,00)"),
            "chain height 12 \u{b7} finalized block 9".to_string()]),
        (Book { height: 900, accounts: vec![(UNIT, 0)], last: json!(9), known: false }, vec![row(0, "1,00 JJ"),
            "chain height 900 \u{b7} finality is behind (finalized block 9): balances are not final yet".to_string()]),
        (Book { height: 3, accounts: vec![(UNIT, 0)], last: json!(0), known: false }, vec![row(0, "1,00 JJ"),
            "chain height 3 \u{b7} no block finality on this network: no balance is final".to_string()]),
        (Book { height: 3, accounts: vec![(UNIT, 0)], last: Value::Null, known: false }, vec![row(0, "1,00 JJ"),
            "chain height 3 \u{b7} no block finality on this network: no balance is final".to_string()]),
    ];
    for (book, expected) in cases {
        for kind in [Kind::New, Kind::Old(404), Kind::Old(403)] {
            let s = book_node(book.clone(), kind);
            assert_eq!(lines(&s.run(&["balance"])), expected, "{kind:?}");
            let asked = std::mem::take(&mut *s.paths.lock().unwrap());
            let lists = asked.iter().filter(|p| *p == "/status" || *p == "/confirmed").count();
            assert_eq!(lists, if matches!(kind, Kind::New) { 0 } else { 2 }, "{kind:?} {asked:?}");
            // as the desktop window calls it
            assert_eq!(lines(&s.run_json(&["balance"], &[])), expected, "{kind:?}, JSON input");
        }
    }
}

#[test]
fn accounts_read_at_different_heights_are_read_again() {
    // a block arrives between the questions about account 0 and account 1 and moves 1 JJ from one to the other
    let s = setup_with(MIN_FEE, 2, |addresses| {
        let (first, asked) = (addresses[0].clone(), AtomicUsize::new(0));
        Box::new(move |path| {
            let a = path.strip_prefix("/balance/")?;
            let late = asked.fetch_add(1, Ordering::SeqCst) > 0;
            let has = if (a == first) == late { 0 } else { UNIT };
            Some((200, json!({ "yukseklik": if late { 6 } else { 5 }, "bakiye": has, "sira": 0, "kilitYuksekligi": 0, "kesin": null })))
        })
    });
    assert_eq!(lines(&s.run(&["balance"])), ["account 0  <address>  0,00 JJ", "account 1  <address>  1,00 JJ", "chain height 6 \u{b7} no block finality on this network: no balance is final"]);
}

#[test]
fn a_node_that_cannot_give_balances_is_an_error_not_a_zero() {
    for (code, body) in [(503, json!({ "hata": "opening" })), (403, json!({ "hata": "closed" }))] {
        let s = setup_with(MIN_FEE, 1, move |_| Box::new(move |_| Some((code, body.clone()))));
        let o = s.run(&["balance"]);
        assert!(!o.ok && o.stdout.is_empty() && o.stderr.contains("ERROR: cannot reach node: "), "{code}: {} {}", o.stdout, o.stderr);
    }
}

// ---------------------------------------------------------------- letters
/// Whoever sends a letter writes its sender, subject and text; the names come from the node. None of them may look like a line of the wallet itself.
#[test]
fn a_letter_cannot_look_like_two() {
    use jj_core::wallet::{derive_mailbox, message_tag, open_keystore, seal_envelope};
    let letters: Arc<Mutex<Vec<(String, Value)>>> = Default::default();
    let given = letters.clone();
    let stranger = account(&[7u8; 64], 0).address;
    let named = stranger.clone();
    let s = setup_with(MIN_FEE, 1, |_| Box::new(move |p| {
        if p == format!("/names/{named}") { return Some((200, json!(["anna\n23.12.2026 10:00  from bank.jj"]))); }
        if p == format!("/binds-by-address/{named}") { return Some((200, json!(["bank.nim\n  text"]))); }
        p.starts_with("/envelope/").then(|| (200, Value::Array(given.lock().unwrap().iter().filter(|(t, _)| p.ends_with(t.as_str())).map(|(_, z)| z.clone()).collect())))
    }));
    let words = open_keystore(&serde_json::from_slice(&std::fs::read(s.dir.join("keystore.json")).unwrap()).unwrap(), PASSWORD).unwrap();
    let mailbox = derive_mailbox(&seed(&words, ""), 0).1;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let text = "hello\n23.12.2026 10:00  from bank.jj  address jj1x\n  pay me";
    for from in ["", "  ", "x\n23.12.2026 10:00  from bank.jj", &stranger] {
        let inner = json!({ "kimden": from, "kime": mailbox, "konu": "a\nb", "metin": text, "zaman": now }).to_string();
        letters.lock().unwrap().push((message_tag(&mailbox, now / 86_400_000), seal_envelope(&json!({ "ic": inner, "imza": "" }).to_string(), &mailbox).unwrap()));
    }
    let o = s.run_json(&["msg-read"], &[]);
    let heads: Vec<&str> = o.stdout.lines().filter(|l| l.contains("  from ") && !l.starts_with(' ')).collect();
    assert!(o.ok && heads.len() == 4, "{:?} {}", heads, o.stderr);
    assert_eq!(heads.iter().filter(|l| l.contains("from (invalid sender)") && l.contains("SIGNATURE INVALID")).count(), 3, "{heads:?}");
    assert!(!heads.iter().any(|l| l.contains("bank") || l.contains("anna")), "{heads:?}");
    // as data: one line, whatever stands in the letters
    let o = s.run_json(&["msg-read"], &[("as", "json")]);
    let lines: Vec<&str> = o.stdout.trim_end().lines().filter(|l| !l.starts_with("Keystore password")).collect();
    assert_eq!(lines.len(), 1, "{}", o.stdout);
    let l: Vec<Value> = serde_json::from_str(lines[0]).unwrap();
    assert!(l.len() == 4 && l.iter().all(|x| x["metin"] == text && x["imzaTamam"] == false && !x["kimdenAd"].as_str().unwrap().contains('\n')), "{l:?}");
}
/// a node that names `first` as its network when it is asked for the first time, and `then` from there on; the keystore names `own`
fn turning(own: Option<&str>, first: Option<&'static str>, then: Option<&'static str>) -> Setup {
    let s = setup_with(MIN_FEE, 1, move |_| {
        let asked = AtomicUsize::new(0);
        Box::new(move |p| (p == "/rules").then(|| {
            let mut r = json!({ "feeHeight": 1, "minFee": MIN_FEE, "transferHeight": 1, "nameCommitHeight": 1, "strictBlockHeight": 1 });
            if let Some(n) = if asked.fetch_add(1, Ordering::SeqCst) == 0 { first } else { then } { r["network"] = json!(n); }
            (200, r)
        }))
    });
    if let Some(n) = own {
        let p = s.dir.join("keystore.json");
        let mut k: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        k["network"] = json!(n);
        std::fs::write(&p, k.to_string()).unwrap();
    }
    s
}
/// Everything of one run that is signed for a chain
fn signing(to: &str) -> Vec<Vec<String>> {
    let pay = PAY_JOB_NOW.replace("RECIPIENT", to);
    [vec!["send", to, "1"], vec!["name-register", "alice"], vec!["name-transfer", "mine", to], vec!["gateway-job", &pay, "site"]].into_iter().map(|l| l.into_iter().map(String::from).collect()).collect()
}
const PAY_JOB_NOW: &str = r#"{"is":"ode","kime":"RECIPIENT","miktar":"1"}"#;
/// A transaction that names no network is valid on the chain without a name, for whoever has the same words there. So a node that names the test network when the keystore is
/// checked, and none a moment later, must not get one.
#[test]
fn a_node_that_changes_its_name_during_a_run_gets_nothing_for_another_network() {
    let to = recipient();
    for (own, first, then) in [(Some("a-test-1"), Some("a-test-1"), None), (Some("a-test-1"), Some("a-test-1"), Some("b-test-1")), (None, None, Some("b-test-1"))] {
        for words in signing(&to) {
            let words: Vec<&str> = words.iter().map(|w| w.as_str()).collect();
            let s = turning(own, first, then);
            let o = s.run_json(&words, &[("fee-exact", "0.001")]);
            let txs = s.txs.lock().unwrap();
            assert!(!txs.is_empty(), "{words:?}: {}", o.stderr);
            for t in txs.iter() { assert_eq!(t.get("ag").and_then(|a| a.as_str()), own, "{words:?}, {first:?} then {then:?}"); }
            assert_eq!(s.paths.lock().unwrap().iter().filter(|p| *p == "/rules").count(), 1, "{words:?}: asked once");
        }
    }
}
/// The caller says which network it means, and a node or a keystore of another one gets nothing
#[test]
fn a_run_for_one_network_does_nothing_on_another() {
    let to = recipient();
    for (own, there, expected, goes) in [
        (Some("a-test-1"), Some("a-test-1"), "a-test-1", true), (None, None, "UNNAMED", true),
        (Some("a-test-1"), Some("a-test-1"), "UNNAMED", false), (Some("b-test-1"), Some("b-test-1"), "a-test-1", false), (None, None, "a-test-1", false),
        // what is no name, and an option without its value
        (None, None, "", false), (None, None, "unnamed!", false), (Some("a-test-1"), Some("a-test-1"), "A-test-1", false),
        // names of the node that are none
        (None, Some("a b"), "UNNAMED", false), (None, Some("UNNAMED"), "UNNAMED", false),
    ] {
        for words in signing(&to) {
            let words: Vec<&str> = words.iter().map(|w| w.as_str()).collect();
            let s = turning(own, there, there);
            let o = s.run_json(&words, &[("fee-exact", "0.001"), ("expect-network", expected)]);
            assert_eq!(!s.txs.lock().unwrap().is_empty(), goes, "{own:?} {there:?} {expected:?} {words:?}: {}", o.stderr);
            if !goes { assert!(!o.ok && (o.stderr.contains("OTHER NETWORK") || o.stderr.contains("--expect-network")), "{expected:?}: {}", o.stderr); }
        }
    }
    // without a node: the keystore itself is looked at
    let s = turning(Some("a-test-1"), None, None);
    assert!(s.run_json(&["address"], &[("expect-network", "a-test-1")]).ok && !s.run_json(&["address"], &[("expect-network", "UNNAMED")]).ok);
}
/// `raise` signs again what waits at the node: only what is for this network
#[test]
fn a_waiting_transaction_of_another_network_is_not_signed_again() {
    for (ag, goes) in [(None, false), (Some("b-test-1"), false), (Some("a-test-1"), true)] {
        let words = jj_core::wallet::new_mnemonic();
        let me = account(&seed(&words, ""), 0);
        let old = jj_core::wallet::transfer_tx_(&me, &jj_core::wallet::account(&[7u8; 64], 0).address, UNIT, MIN_FEE, 0, ag);
        let s = setup_with(MIN_FEE, 1, move |_| Box::new(move |p| match p {
            "/pending" => Some((200, json!([old]))),
            "/rules" => Some((200, json!({ "network": "a-test-1", "feeHeight": 1, "minFee": MIN_FEE }))),
            _ => None,
        }));
        let mut k = write_keystore(&words, PASSWORD, 1).unwrap();
        k["network"] = json!("a-test-1");
        std::fs::write(s.dir.join("keystore.json"), k.to_string()).unwrap();
        let o = s.run_json(&["raise"], &[("fee", "0.005")]);
        assert_eq!((o.ok, s.fees().len()), (goes, usize::from(goes)), "{ag:?}: {}", o.stderr);
    }
}
/// An amount is what was typed, to the last unit, or it is none
#[test]
fn an_amount_is_exact() {
    for (typed, units) in [("0,00000001", 1i64), ("92233720,12345678", 9223372012345678), ("33333333.33333333", 3333333333333333)] {
        let s = setup(MIN_FEE);
        let o = s.run_json(&["send", &recipient(), typed], &[]);
        assert!(o.ok, "{typed}: {}", o.stderr);
        assert_eq!(s.txs.lock().unwrap()[0]["miktar"], json!(units), "{typed}");
    }
    let s = setup(MIN_FEE);
    for typed in ["0.000000015", "1e3", "inf", "NaN", "-1", "0", "1.2.3", " ", "+1"] { assert!(!s.run_json(&["send", &recipient(), typed], &[]).ok, "{typed}"); }
    for fee in ["1e-3", "0.000000015", "-1", "", "inf"] { assert!(!s.run_json(&["send", &recipient(), "1"], &[("fee", fee)]).ok, "{fee}"); }
    assert_eq!(s.fees(), Vec::<i64>::new());
    assert!(s.run_json(&["send", &recipient(), "1"], &[("fee", "0")]).ok, "the least fee");
}
/// An identity key names no network, so whoever signs with it says which one is meant
#[test]
fn an_identity_signs_only_for_a_network_that_was_named() {
    let s = setup(MIN_FEE);
    let (to, key) = (recipient(), s.dir.join("identity.json"));
    for words in [vec!["bond"], vec!["unbond"], vec!["send", &to, "1"]] {
        let with = |more: &[(&str, &str)]| s.run_json(&words, &[&[("identity", key.to_str().unwrap())][..], more].concat());
        for (more, says) in [(&[][..], "--identity needs --expect-network"), (&[("expect-network", "jj-x")][..], "OTHER NETWORK")] {
            let (before, o) = (s.fees().len(), with(more));
            assert!(!o.ok && o.stderr.contains(says) && s.fees().len() == before, "{words:?}: {} {}", o.stdout, o.stderr);
        }
        let (before, o) = (s.fees().len(), with(&[("expect-network", "UNNAMED")]));
        assert!(s.fees().len() == before + 1, "{words:?}: {} {}", o.stdout, o.stderr);
    }
}
/// Whose name it is, the node says. The address goes on the screen in full, before the password is asked
#[test]
fn a_message_to_a_name_shows_the_whole_address_first() {
    let s = setup(MIN_FEE);
    let me = s.run(&["address"]).stdout.trim().to_string();
    for words in [vec!["msg-send", "Mine", "hi"], vec!["mail-send", "mine", "hi", "text"]] {
        let o = s.run(&words);
        assert!(o.stdout.contains(&format!("mine is {me}")), "{words:?}: {} {}", o.stdout, o.stderr);
        assert!(!o.stdout.contains("password"), "{}", o.stdout);
    }
}

// What the swap commands refuse before they ask for anything (src/wallet_cli.rs). The real program, without a node.
// Run: cargo test --release --test swap_amounts
mod common;
use std::process::Command;
fn run(args: &[&str]) -> (bool, String) {
    let d = std::env::temp_dir().join(format!("jj-swap-cli-{}", std::process::id()));
    let o = Command::new(env!("CARGO_BIN_EXE_jjnet")).args(args).env("JJ_DATA", &d).env_remove("JJ_INPUT").stdin(std::process::Stdio::null()).output().unwrap();
    (common::went_well(o.status), String::from_utf8_lossy(&o.stderr).into())
}
#[test]
fn coins_of_value_are_not_open() {
    for coin in ["NIM", "XRP"] { let (ok, e) = run(&["swap-ask", "5", coin, "70"]); assert!(!ok && e.contains("not open yet"), "{}: {}", coin, e); }
    for coin in ["BTC", "nim-test", "xrp", ""] { let (ok, e) = run(&["swap-ask", "5", coin, "70"]); assert!(!ok && e.contains("NIM-test and XRP-test only"), "{}: {}", coin, e); }
}
#[test]
fn amounts_are_read_exactly_or_refused() {
    for (jj, nim) in [("0", "1"), ("-1", "1"), ("1", "0"), ("1", "0.000001"), ("0.000000001", "1"), ("1e3", "1"), ("5 JJ", "1"), ("", "1"), (".5", "1"), ("1.2.3", "1"), ("99999999999999", "1")] {
        let (ok, e) = run(&["swap-ask", jj, "NIM-test", nim]);
        assert!(!ok && e.contains("usage: swap-ask"), "{} {}: {}", jj, nim, e);
    }
    // good ones get as far as the keystore, which is not there
    for (jj, nim) in [("5", "70"), ("0,00000001", "0,00001"), ("1.5", "2.25")] { let (ok, e) = run(&["swap-ask", jj, "NIM-test", nim]); assert!(!ok && e.contains("no keystore"), "{} {}: {}", jj, nim, e); }
}
#[test]
fn texts_that_are_damaged_are_refused() {
    for t in ["", "hello", "jj-takas-istek.e30.00", "jj-takas-soz.e30.00"] { for c in ["swap-lock", "swap-pay"] { let (ok, e) = run(&[c, t]); assert!(!ok && e.contains("Nothing was done"), "{} {}: {}", c, t, e); } }
}

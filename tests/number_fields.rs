// The numbers of blocks and transactions are read in one way: `chain::full` (and `chain::height_of`), as validation reads them. `as_i64` gives
// nothing for `5.0`, which is valid below strictBlockHeight, so code that uses it can stop at a block that the chain has taken.
// A source-level guard, like the one for calls to peers in src/node/peer_http.rs.
// Run: cargo test --release --test number_fields
use std::path::Path;

const FIELDS: [&str; 10] = ["yukseklik", "zaman", "is", "nonce", "zorluk", "miktar", "ucret", "sira", "damga", "depozito"];
/// (file, field, how often, why this one is right)
const ALLOWED: &[(&str, &str, usize, &str)] = &[
    ("src/chain.rs", "zorluk", 3, "any number at or above the difficulty below strictBlockHeight, an integer in the strict form"),
    ("src/chain.rs", "nonce", 1, "the strict form itself"),
    ("src/chain.rs", "sira", 1, "compared as a double with the state's number"),
    ("src/probes.rs", "sira", 1, "a record has one spelling only"),
    ("src/prober.rs", "sira", 1, "the answer of /seq, written by a node"),
    ("src/node.rs", "zaman", 8, "times of mail, messages and bindings"),
    ("src/node.rs", "is", 1, "the job of the node's own miner threads"),
    ("src/bridge.rs", "zaman", 2, "the time of a binding"),
    ("src/wallet_cli.rs", "sira", 5, "the answer of /seq, written by a node"),
    ("src/wallet.rs", "zaman", 1, "the time in a mail"),
    ("src/wallet_cli.rs", "miktar", 1, "the amount in JJ that a page asks for"),
    ("src/bin/wallet-tool.rs", "miktar", 1, "input of a test tool"),
    ("src/bin/wallet-tool.rs", "ucret", 1, "input of a test tool"),
    ("src/bin/wallet-tool.rs", "sira", 1, "input of a test tool"),
    ("src/bin/wallet-tool.rs", "zaman", 1, "input of a test tool"),
    ("src/bin/rx-chain-test.rs", "yukseklik", 1, "blocks the tool has just made"),
    ("src/bin/rx-chain-test.rs", "is", 1, "blocks the tool has just made"),
    ("src/bin/rx-chain-test.rs", "nonce", 2, "blocks the tool has just made"),
];
/// how often `field` is read with as_i64, as_u64 or as_f64, as `x["field"].as_..` or `x.get("field")` with `?.as_..` or `.and_then(|v| v.as_..)`
fn direct(code: &str, field: &str) -> usize {
    let name = format!("\"{}\"", field);
    code.match_indices(&name).filter(|(at, _)| {
        let rest = &code[at + name.len()..];
        let Some(rest) = rest.strip_prefix(']').or(rest.strip_prefix(')')) else { return false };
        let rest = rest.strip_prefix('?').unwrap_or(rest);
        let read = |s: &str| ["as_i64", "as_u64", "as_f64"].iter().any(|x| s.starts_with(x));
        if let Some(r) = rest.strip_prefix(".and_then(") { return r.starts_with("Value::as_") || r.strip_prefix('|').and_then(|r| r.split_once("| ")).and_then(|(_, r)| r.split_once('.')).map_or(false, |(v, r)| v.len() < 3 && read(r)); }
        rest.strip_prefix('.').map_or(false, read)
    }).count()
}
fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() { let p = e.unwrap().path(); if p.is_dir() { files(&p, out); } else if p.extension().map_or(false, |x| x == "rs") { out.push(p); } }
}
#[test]
fn block_and_transaction_numbers_are_read_in_one_way() {
    assert_eq!(["b[\"is\"].as_i64()", "b.get(\"is\")?.as_u64()", "b.get(\"is\").and_then(|v| v.as_f64())", "full(b.get(\"is\"))", "b[\"is\"].as_str()"].map(|x| direct(x, "is")), [1, 1, 1, 0, 0]);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = Vec::new();
    files(&root.join("src"), &mut all);
    all.sort();
    let mut wrong = Vec::new();
    for f in all {
        let name = f.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(&f).unwrap().replace("\r\n", "\n");
        let code: String = text.split("\n#[cfg(test)]\nmod tests").next().unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for field in FIELDS {
            let (n, allowed) = (direct(&code, field), ALLOWED.iter().find(|a| a.0 == name && a.1 == field).map_or(0, |a| a.2));
            if n != allowed { wrong.push(format!("{}: \"{}\" is read directly {} times, {} allowed", name, field, n, allowed)); }
        }
    }
    assert!(wrong.is_empty(), "use chain::full or chain::height_of, or say in ALLOWED why not:\n{}", wrong.join("\n"));
}

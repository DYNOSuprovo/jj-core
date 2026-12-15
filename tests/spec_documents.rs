// The documents name what the code has: the tables of src/wire.rs in PROTOCOL.md; parameters, rules keys and error names in docs/SPECIFICATION.md.
// Run: cargo test --release --test spec_documents
use jj_core::chain::PARAMS;
use jj_core::wire;
use std::collections::BTreeSet;

fn read(p: &str) -> String { std::fs::read_to_string(format!("{}/{}", env!("CARGO_MANIFEST_DIR"), p)).unwrap().replace("\r\n", "\n") }
/// everything that stands between backquotes; a `|` inside a table is written `\|`
fn quoted(text: &str) -> BTreeSet<String> { text.lines().flat_map(|l| l.split('`').skip(1).step_by(2).map(|x| x.replace("\\|", "|")).collect::<Vec<_>>()).collect() }
/// the words that match `keep` in the string literals of a source file
fn literals(source: &str, keep: impl Fn(&str) -> bool) -> BTreeSet<String> {
    source.lines().filter(|l| !l.trim_start().starts_with("//")).flat_map(|l| l.split('"').skip(1).step_by(2)).filter(|x| keep(x)).map(String::from).collect()
}

#[test]
fn every_fixed_name_is_in_protocol_md() {
    let names = quoted(&read("PROTOCOL.md"));
    let mut missing = Vec::new();
    for (table, l) in [("TX_KINDS", wire::TX_KINDS), ("FINALITY_RECORD_KINDS", wire::FINALITY_RECORD_KINDS), ("PROBE_WORK_KINDS", wire::PROBE_WORK_KINDS), ("SIGNED_TEXTS", wire::SIGNED_TEXTS), ("STAMP_TEXTS", wire::STAMP_TEXTS), ("GATEWAY_JOBS", wire::GATEWAY_JOBS),
        ("GATEWAY_PATHS", wire::GATEWAY_PATHS), ("GATEWAY_API", wire::GATEWAY_API), ("GATEWAY_VALUES", wire::GATEWAY_VALUES), ("DATA_FIELDS", wire::DATA_FIELDS), ("DATA_FILES", wire::DATA_FILES), ("SUPERVISOR_CONFIG", wire::SUPERVISOR_CONFIG), ("LEGACY_RULE_KEYS", wire::LEGACY_RULE_KEYS)] {
        for (name, _) in l { if !names.contains(&name.replace('\n', "\\n")) { missing.push(format!("{} {:?}", table, name)); } }
    }
    assert!(missing.is_empty(), "not in PROTOCOL.md: {:#?}", missing);
}
#[test]
fn every_parameter_is_in_both_documents_with_its_default_and_range() {
    for (file, unit_first) in [("docs/SPECIFICATION.md", false), ("PROTOCOL.md", true)] {
        let text = read(file);
        for (name, default, lo, hi) in PARAMS {
            let row = text.lines().find(|l| l.starts_with(&format!("| `{}` | {} |", name, default))).unwrap_or_else(|| panic!("{}: no row for {} with default {}", file, name, default));
            let range = row.split('|').nth(if unit_first { 4 } else { 3 }).unwrap().trim();
            assert!(range.starts_with(&format!("{} to {}", lo, hi)) || (lo == hi && range == format!("{} only", lo)), "{}: {} has range {}, the code {} to {}", file, name, range, lo, hi);
        }
    }
}
#[test]
fn every_rules_key_and_error_name_is_in_the_specification() {
    let text = read("docs/SPECIFICATION.md");
    let names = quoted(&text);
    let chain = read("src/chain.rs");
    // the keys that Config::from_rules reads
    let body = &chain[chain.find("pub fn from_rules").unwrap()..chain.find("fn v2_start").unwrap()];
    let keys: BTreeSet<String> = body.split("height(\"").skip(1).chain(body.split("k.get(\"").skip(1)).map(|x| x.split('"').next().unwrap().to_string()).collect();
    assert!(keys.len() > 25, "{:?}", keys);
    let missing: Vec<&String> = keys.iter().filter(|k| !names.contains(*k)).collect();
    assert!(missing.is_empty(), "rules keys that are not in the specification: {:?}", missing);
    // error names of transactions (as `tx_name` in chain.rs lists them), records and blocks
    let list = &chain[chain.find("fn tx_name").unwrap()..chain.find("pub struct Chain {").unwrap()];
    let mut errors: BTreeSet<String> = list.split('"').skip(1).step_by(2).filter(|x| !x.starts_with("tx")).map(String::from).collect();
    errors.extend(literals(&read("src/finality.rs"), |x| x.starts_with("oy-") || x.starts_with("kanit-") || x == "oylar-format"));
    errors.extend(["hash", "height", "too-large", "oylar-height", "rules", "bad-pow", "unknown-parent", "time-behind", "time-ahead", "payouts", "v2-start", "settled", "network"].map(String::from));
    // never reported: the voter of a kanit stands once in the record, and every block is a checkpoint; the last one is a file name
    for x in ["kanit-voter", "oy-checkpoint", "oy-kaydi.jsonl"] { errors.remove(x); }
    let missing: Vec<&String> = errors.iter().filter(|e| !names.contains(*e)).collect();
    assert!(errors.len() > 40 && missing.is_empty(), "error names that are not in the specification: {:?}", missing);
}

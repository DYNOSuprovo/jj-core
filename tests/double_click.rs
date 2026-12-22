// What a double-click does (src/double_click.rs), on folders as the setup leaves them. That it happens only in a window of our own is
// tested in src/own_console.rs; that scripts and terminals see the help text as before, in tests/join_program.rs.
// Run: cargo test --release --test double_click
mod common;
use common::Dir;
use jj_core::double_click::{decide, nodes, remember, running, Then, ELSEWHERE};
use jj_core::{join::Record, rules};
use serde_json::{json, Value};
use std::path::Path;

fn rules_of(network: &str) -> Value { json!({ "timedHeight": 1, "blockTime": 60000, "network": network }) }
fn made(dir: &Path, network: &str, port: u16) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("rules.json"), rules_of(network).to_string()).unwrap();
    Record { node: vec![("port".into(), port.to_string()), ("mine".into(), "0".into())], ..Default::default() }.save(dir).unwrap();
}
fn nobody(_: &str) -> Option<Value> { None }
fn ask(jj: &Path, typed: &str, fetch: &dyn Fn(&str) -> Option<Value>) -> (Then, String) {
    let mut out = Vec::new();
    let then = decide(&nodes(jj), &mut typed.as_bytes(), &mut out, fetch);
    (then, String::from_utf8(out).unwrap())
}

#[test]
fn without_a_node_the_setup_opens() {
    let d = Dir::new("dc-none");
    let jj = d.0.join("JJ");
    assert_eq!(ask(&jj, "", &nobody), (Then::Setup, String::new()), "no JJ folder");
    // a wallet, and a node somebody started by hand, whose options nobody wrote down
    std::fs::create_dir_all(jj.join("zincir")).unwrap();
    std::fs::write(jj.join("cuzdan.json"), "{}").unwrap();
    std::fs::write(jj.join("zincir/rules.json"), rules_of("a").to_string()).unwrap();
    assert_eq!(ask(&jj, "", &nobody).0, Then::Setup);
    // a join.json a node wrote for its checkpoint, without the setup
    Record { from_genesis: true, ..Default::default() }.save(&jj.join("zincir")).unwrap();
    assert_eq!(ask(&jj, "", &nobody).0, Then::Setup);
}
#[test]
fn one_node_comes_back_unless_it_runs() {
    let d = Dir::new("dc-one");
    let (jj, dir) = (d.0.join("JJ"), d.0.join("JJ/zincir"));
    made(&dir, "a", 7821);
    let (then, out) = ask(&jj, "", &nobody);
    assert_eq!(then, Then::Start(dir));
    assert!(out.contains("until you close this window") && out.contains("Bu pencereyi kapatana kadar"), "{out}");
    let hash = rules::hash(&rules_of("a"));
    let (then, out) = ask(&jj, "", &|u| { assert_eq!(u, "http://127.0.0.1:7821/status"); Some(json!({ "rulesHash": hash })) });
    assert!(then == Then::Nothing && out.contains("runs already") && out.contains("zaten çalışıyor"), "{out}");
    // something else on that port is not this node
    assert!(matches!(ask(&jj, "", &|_| Some(json!({ "rulesHash": "0" }))).0, Then::Start(_)));
}
#[test]
fn several_nodes_are_a_question() {
    let d = Dir::new("dc-many");
    let (jj, a, b) = (d.0.join("JJ"), d.0.join("JJ/zincir"), d.0.join("JJ/zincir-2"));
    made(&a, "net-a", 7801);
    made(&b, "net-b", 7821);
    let (then, out) = ask(&jj, "x\n0\n9\n2\n", &nobody);
    assert_eq!(then, Then::Start(b));
    assert!(out.contains("1  net-a") && out.contains("2  net-b") && out.contains("Hangi düğüm?"), "{out}");
    assert_eq!(ask(&jj, "3\n", &nobody).0, Then::Setup);
    assert_eq!(ask(&jj, "", &nobody).0, Then::Nothing, "the window was closed");
    let hash = rules::hash(&rules_of("net-a"));
    let (then, out) = ask(&jj, "1\n", &|u| Some(json!({ "rulesHash": if u.contains(":7801/") { hash.as_str() } else { "" } })));
    assert!(then == Then::Nothing && out.matches("(runs / çalışıyor)").count() == 1, "{out}");
}
#[test]
fn a_node_in_a_folder_elsewhere_is_found_again() {
    let d = Dir::new("dc-else");
    let (jj, far) = (d.0.join("JJ"), d.0.join("another disk/node"));
    made(&far, "a", 7801);
    for _ in 0..2 { remember(&jj, &far).unwrap(); }
    assert_eq!(nodes(&jj).iter().map(|k| k.dir.clone()).collect::<Vec<_>>(), [far.clone()], "noted once");
    // one in the JJ folder needs no note
    let near = jj.join("zincir");
    made(&near, "a", 7821);
    remember(&jj, &near).unwrap();
    assert_eq!(serde_json::from_str::<Vec<String>>(&std::fs::read_to_string(jj.join(ELSEWHERE)).unwrap()).unwrap(), [far.to_string_lossy()]);
    assert_eq!(nodes(&jj).len(), 2);
    // moved or deleted since, or a note that cannot be read: the others are still there
    std::fs::remove_dir_all(&far).unwrap();
    assert!(nodes(&jj).len() == 1 && ask(&jj, "", &nobody).0 == Then::Start(near.clone()));
    std::fs::write(jj.join(ELSEWHERE), "{").unwrap();
    assert_eq!(nodes(&jj).len(), 1);
    // a broken join.json is no reason to offer a new setup: the node says what is wrong
    std::fs::write(near.join("join.json"), "{").unwrap();
    assert_eq!(ask(&jj, "", &nobody).0, Then::Start(near));
}
#[test]
fn the_window_says_that_the_node_runs() {
    let line = running(&json!({ "yukseklik": 3104, "testNetwork": jj_core::join::TEST_NETWORK }));
    for x in ["Your node runs, block 3104.", "coins have no value", "To stop it, close this window.", "Düğümün çalışıyor, blok 3104.", "paraların değeri yok", "Durdurmak için"] { assert!(line.contains(x), "{line}"); }
    assert!(!running(&json!({ "yukseklik": 1 })).contains("value"));
}

// The program version (src/version.rs, build.rs): what it says about a build, what a peer can claim, and that it stays away from
// consensus and the rules hash.
// Run: cargo test --release --test version
use jj_core::version::{line, status, token, Claims, BUILD, COMMIT, PROGRAM};
use serde_json::json;

#[test]
fn a_build_says_where_it_comes_from() {
    assert_eq!(PROGRAM, env!("CARGO_PKG_VERSION"));
    assert!(line().starts_with(&format!("jjnet {} (", PROGRAM)));
    assert!(token().starts_with(&format!("{}+", PROGRAM)) && token().len() <= 64);
    assert_eq!(status()["program"], PROGRAM);
    match BUILD {
        "no-git" => { assert_eq!(COMMIT, ""); assert!(status()["commit"].is_null() && line().contains("without git metadata")); }
        "export" | "working-tree" => {
            assert!(COMMIT.len() == 40 && COMMIT.bytes().all(|c| c.is_ascii_hexdigit()));
            assert!(status()["commit"] == COMMIT && line().contains(COMMIT));
            assert_eq!(BUILD == "working-tree", line().contains("local changes are not detected"));
        }
        other => panic!("unknown build kind {other}"),
    }
}

#[test]
fn peer_versions_are_bounded_claims_of_current_peers() {
    let (a, b, c, d) = ("http://a:1".to_string(), "http://b:1".to_string(), "http://c:1".to_string(), "http://d:1".to_string());
    let mut l = Claims::default();
    l.heard(&a, &json!({ "saat": 1, "version": token() }));
    l.heard(&b, &json!({ "saat": 1 }));                                          // a release from before the field
    l.heard(&c, &json!({ "saat": 1, "version": "0.9.0" }));
    assert_eq!(l.of(&[a.clone(), b.clone(), d]), json!({ a.clone(): token(), b: null }), "d never answered, c is no peer any more");
    for bad in [json!(""), json!("x".repeat(65)), json!("1.0 <script>"), json!("1.0\nALERT"), json!("1.0\u{202e}"), json!(7), json!({ "a": 1 })] {
        l.heard(&a, &json!({ "version": bad }));
        assert_eq!(l.of(&[a.clone()]), json!({ a.clone(): null }), "{bad}");
    }
    for i in 0..5000 { l.heard(&format!("http://h{i}:1"), &json!({ "version": "1" })); }
    let all: Vec<String> = (0..5000).map(|i| format!("http://h{i}:1")).collect();
    assert!(l.of(&all).as_object().unwrap().len() <= 1000);
}

/// Only the node's HTTP answers and `jjnet --version` read the version; consensus and the rules never do.
#[test]
fn the_version_is_used_nowhere_else() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut todo, mut users) = (vec![src.clone()], Vec::new());
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()) {
            if e.is_dir() { todo.push(e); continue; }
            let text = std::fs::read_to_string(&e).unwrap();
            if ["version::", "CARGO_PKG_VERSION", "JJ_COMMIT", "JJ_BUILD"].iter().any(|w| text.contains(w)) { users.push(e.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/")); }
        }
    }
    users.sort();
    assert_eq!(users, ["bin/jjnet.rs", "node.rs", "version.rs"]);
}

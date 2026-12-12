// Site manifest rules, NEAR web4-style on-chain sites (TEST-PLAN.md section 2 "NEAR web4", FEATURES F168, F198-F202, F214).
// Public API only: services::{verify_site, site_proof, parse_percent, file_hash, content_type} and the limits.
// No node, no network, no disk. A manifest is { govde, imza }; govde = JSON { tur:'site', sahip, surum, dosyalar } signed by sahip.
// Run: cargo test --release --test site_rules            known defects: cargo test --release --test site_rules -- --ignored
use jj_core::services::{content_type, file_hash, parse_percent, site_proof, verify_site, FILE_LIMIT, SITE_FILE_COUNT, SITE_LIMIT};
use jj_core::wallet::{account_from_seed, site_manifest, Account};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------- helpers (each integration test file is its own crate)
const HTML: &str = "text/html; charset=utf-8";
const HASH: &str = "4e922d4a3e281d3bcc178ca708c302861f2e6f2c9b387b6c6986a56e5cd92cfe";

fn acct(n: u8) -> Account { account_from_seed([n; 32]) }
fn entry(size: i64) -> Value { json!({ "ozet": HASH, "boy": size, "tur": HTML }) }
/// signs an arbitrary govde JSON with `signer`
fn signed(signer: &Account, body: &Value) -> Value {
    let text = body.to_string();
    json!({ "govde": text, "imza": signer.sign_(text.as_bytes()) })
}
fn body(owner: &Account, files: Map<String, Value>, version: i64) -> Value {
    json!({ "tur": "site", "sahip": owner.address, "surum": version, "dosyalar": Value::Object(files) })
}
/// a manifest of `files`, owned and signed by `owner`
fn manifest(owner: &Account, files: Map<String, Value>) -> Value { signed(owner, &body(owner, files, 1)) }
fn files(list: &[(&str, Value)]) -> Map<String, Value> { list.iter().map(|(p, v)| (p.to_string(), v.clone())).collect() }
/// index.html plus one more file at `path`
fn with_path(path: &str) -> Map<String, Value> { files(&[("index.html", entry(10)), (path, entry(10))]) }
fn err(m: &Value) -> Option<&'static str> { verify_site(m).err() }

// ---------------------------------------------------------------- owner and signature (F198)
#[test]
fn valid_manifest_is_accepted_and_read_back() {
    let a = acct(1);
    let m = site_manifest(&a, &[("index.html".to_string(), b"<h1>hi</h1>".to_vec()), ("css/s.css".to_string(), b"h1{}".to_vec())], 7);
    let s = match verify_site(&m) { Ok(s) => s, Err(e) => panic!("valid manifest rejected: {}", e) };
    assert_eq!(s.owner, a.address);
    assert_eq!(s.version, 7);
    assert_eq!(s.files.len(), 2);
    let css = s.files.iter().find(|f| f.path_ == "css/s.css").expect("css file listed");
    assert_eq!(css.hash_, file_hash(b"h1{}"));
    assert_eq!(css.height, 4);
    assert_eq!(css.kind, "text/css; charset=utf-8");
}

#[test]
fn manifest_signed_by_someone_else_is_not_owner() {
    let (a, b) = (acct(1), acct(2));
    // body says the owner is A, B signs it
    assert_eq!(err(&signed(&b, &body(&a, with_path("x.html"), 1))), Some("not-owner"));
    // A signs, then the body is changed (one more file listed): the signature no longer matches
    let good = manifest(&a, with_path("x.html"));
    let mut g: Value = serde_json::from_str(good["govde"].as_str().unwrap()).unwrap();
    g["dosyalar"]["evil.js"] = entry(10);
    assert_eq!(err(&json!({ "govde": g.to_string(), "imza": good["imza"] })), Some("not-owner"));
    // A signs, the version is raised by someone else
    let mut g2: Value = serde_json::from_str(good["govde"].as_str().unwrap()).unwrap();
    g2["surum"] = json!(2);
    assert_eq!(err(&json!({ "govde": g2.to_string(), "imza": good["imza"] })), Some("not-owner"));
    // no signature, an empty one, a non-hex one, a signature over a different text
    let text = good["govde"].as_str().unwrap();
    assert_eq!(err(&json!({ "govde": text })), Some("not-owner"));
    assert_eq!(err(&json!({ "govde": text, "imza": "" })), Some("not-owner"));
    assert_eq!(err(&json!({ "govde": text, "imza": "zz".repeat(64) })), Some("not-owner"));
    assert_eq!(err(&json!({ "govde": text, "imza": a.sign_(b"something else") })), Some("not-owner"));
    // upper-case hex of the valid signature (one signature, one encoding)
    assert_eq!(err(&json!({ "govde": text, "imza": good["imza"].as_str().unwrap().to_uppercase() })), Some("not-owner"));
    assert!(verify_site(&good).is_ok());
}

#[test]
fn broken_manifest_shapes_are_rejected() {
    let a = acct(1);
    let ok_files = files(&[("index.html", entry(10))]);
    let mut cases: Vec<Value> = vec![json!({}), json!({ "govde": 5 }), json!({ "govde": "not json", "imza": "" })];
    let bodies = [
        json!({ "tur": "kutu", "sahip": a.address, "surum": 1, "dosyalar": ok_files }),
        json!({ "sahip": a.address, "surum": 1, "dosyalar": ok_files }),
        json!({ "tur": "site", "sahip": "jj1notanaddress", "surum": 1, "dosyalar": ok_files }),
        json!({ "tur": "site", "sahip": a.address.to_uppercase(), "surum": 1, "dosyalar": ok_files }),
        json!({ "tur": "site", "sahip": a.address, "surum": 0, "dosyalar": ok_files }),
        json!({ "tur": "site", "sahip": a.address, "surum": -1, "dosyalar": ok_files }),
        json!({ "tur": "site", "sahip": a.address, "surum": 1.5, "dosyalar": ok_files }),
        json!({ "tur": "site", "sahip": a.address, "surum": "1", "dosyalar": ok_files }),
        json!({ "tur": "site", "sahip": a.address, "dosyalar": ok_files }),
        json!({ "tur": "site", "sahip": a.address, "surum": 1 }),
        json!({ "tur": "site", "sahip": a.address, "surum": 1, "dosyalar": ["index.html"] }),
    ];
    for b in bodies.iter() { cases.push(signed(&a, b)); }
    for (i, m) in cases.iter().enumerate() { assert_eq!(err(m), Some("broken"), "case {}: {}", i, m); }
}

#[test]
fn legacy_single_file_manifest_is_still_valid() {
    // F199: { ozet, boy } without dosyalar = one index.html
    let a = acct(1);
    let m = signed(&a, &json!({ "tur": "site", "sahip": a.address, "surum": 3, "ozet": HASH, "boy": 9 }));
    let s = match verify_site(&m) { Ok(s) => s, Err(e) => panic!("legacy manifest rejected: {}", e) };
    assert_eq!(s.files.len(), 1);
    assert_eq!((s.files[0].path_.as_str(), s.files[0].hash_.as_str(), s.files[0].height, s.files[0].kind.as_str()), ("index.html", HASH, 9, HTML));
    // an empty ozet is not a legacy manifest
    assert_eq!(err(&signed(&a, &json!({ "tur": "site", "sahip": a.address, "surum": 3, "ozet": "", "boy": 9 }))), Some("broken"));
}

// ---------------------------------------------------------------- file count and index.html (F200)
#[test]
fn index_html_is_required() {
    let a = acct(1);
    assert_eq!(err(&manifest(&a, Map::new())), Some("no-index"));
    assert_eq!(err(&manifest(&a, files(&[("main.html", entry(10))]))), Some("no-index"));
    assert_eq!(err(&manifest(&a, files(&[("Index.html", entry(10))]))), Some("no-index"));
    assert_eq!(err(&manifest(&a, files(&[("index.htm", entry(10))]))), Some("no-index"));
    assert_eq!(err(&manifest(&a, files(&[("sub/index.html", entry(10))]))), Some("no-index"));
    assert!(verify_site(&manifest(&a, files(&[("index.html", entry(10))]))).is_ok());
}

#[test]
fn at_most_500_files() {
    let a = acct(1);
    assert_eq!(SITE_FILE_COUNT, 500);
    let mut f = files(&[("index.html", entry(1))]);
    for i in 1..SITE_FILE_COUNT { f.insert(format!("f{}.txt", i), entry(1)); }
    assert_eq!(f.len(), 500);
    assert!(verify_site(&manifest(&a, f.clone())).is_ok(), "500 files must be accepted");
    f.insert("one-more.txt".into(), entry(1));
    assert_eq!(err(&manifest(&a, f.clone())), Some("too-many-files"));
    // without index.html and over the count: the count is reported
    f.remove("index.html");
    f.insert("two-more.txt".into(), entry(1));
    assert_eq!(err(&manifest(&a, f)), Some("too-many-files"));
}

// ---------------------------------------------------------------- path rules (F201)
#[test]
fn path_rules_table() {
    let a = acct(1);
    let bad = [
        "..", ".", "", "../x.html", "../../x.html", "a/../x.html", "a/..", "./x.html", "a/./x.html", "a/.",
        "/x.html", "/index.html", "//x.html", "a//x.html", "a/", "a/b/",
        "a\\x.html", "..\\x.html", "\\x.html", "a\\..\\x.html",
    ];
    for p in bad { assert_eq!(err(&manifest(&a, with_path(p))), Some("yol"), "path {:?} must be rejected", p); }
    // encoded forms are plain file names at the manifest level: the server decodes the URL once and compares with these names,
    // so "%2e%2e/x" names a folder called "%2e%2e" and can never be reached as "..". Dots that are not exactly "." or ".." are names too.
    let good = ["x.html", "a/b/c.html", "%2e%2e/x.html", "..%2fx.html", "%5c..%5cx.html", "...", "a/.../b", ".well-known/x.json", "..x", "x..", ".hidden", "a b.txt", "ü/ğ.html"];
    for p in good { assert!(verify_site(&manifest(&a, with_path(p))).is_ok(), "path {:?} must be accepted", p); }
}

#[test]
fn path_length_is_counted_in_utf16_units() {
    let a = acct(1);
    let p200 = "a".repeat(200);
    assert!(verify_site(&manifest(&a, with_path(&p200))).is_ok());
    assert_eq!(err(&manifest(&a, with_path(&"a".repeat(201)))), Some("yol"));
    // 200 two-byte UTF-8 characters are 200 UTF-16 units: accepted
    assert!(verify_site(&manifest(&a, with_path(&"é".repeat(200)))).is_ok());
    // 100 emoji = 200 UTF-16 units (accepted), 101 = 202 (rejected)
    assert!(verify_site(&manifest(&a, with_path(&"😀".repeat(100)))).is_ok());
    assert_eq!(err(&manifest(&a, with_path(&"😀".repeat(101)))), Some("yol"));
}

// ---------------------------------------------------------------- file entry fields and size limits (F202)
#[test]
fn file_entry_fields() {
    let a = acct(1);
    let one = |e: Value| manifest(&a, files(&[("index.html", e)]));
    for e in [
        json!({ "ozet": HASH.to_uppercase(), "boy": 1, "tur": HTML }),
        json!({ "ozet": &HASH[..63], "boy": 1, "tur": HTML }),
        json!({ "ozet": format!("{}0", HASH), "boy": 1, "tur": HTML }),
        json!({ "ozet": "g".repeat(64), "boy": 1, "tur": HTML }),
        json!({ "boy": 1, "tur": HTML }),
        json!({ "ozet": HASH, "tur": HTML }),
        json!({ "ozet": HASH, "boy": 1 }),
        json!({ "ozet": HASH, "boy": 0, "tur": HTML }),
        json!({ "ozet": HASH, "boy": -1, "tur": HTML }),
        json!({ "ozet": HASH, "boy": 1.5, "tur": HTML }),
        json!({ "ozet": HASH, "boy": "1", "tur": HTML }),
        json!({ "ozet": HASH, "boy": 1, "tur": 5 }),
        json!({ "ozet": HASH, "boy": 1, "tur": "x".repeat(81) }),
        json!({ "ozet": HASH, "boy": 1, "tur": "ü".repeat(81) }),
    ] { assert_eq!(err(&one(e.clone())), Some("boy"), "entry {} must be rejected", e); }
    // the length limit is 80 UTF-16 units; since #8 the type must also be a plain `type/subtype`
    assert!(verify_site(&one(json!({ "ozet": HASH, "boy": 1, "tur": format!("text/{}", "x".repeat(75)) }))).is_ok());
    assert_eq!(err(&one(json!({ "ozet": HASH, "boy": 1, "tur": "x".repeat(80) }))), Some("content-type"));
    assert_eq!(err(&one(json!({ "ozet": HASH, "boy": 1, "tur": "" }))), Some("content-type"));
}

#[test]
fn file_limit_5_mb_at_limit_and_one_over() {
    let a = acct(1);
    assert_eq!(FILE_LIMIT, 5 * 1024 * 1024);
    assert!(verify_site(&manifest(&a, files(&[("index.html", entry(FILE_LIMIT as i64))]))).is_ok());
    assert_eq!(err(&manifest(&a, files(&[("index.html", entry(FILE_LIMIT as i64 + 1))]))), Some("boy"));
    assert_eq!(err(&manifest(&a, files(&[("index.html", entry(1)), ("big.bin", entry(FILE_LIMIT as i64 + 1))]))), Some("boy"));
    // a size far past the limit (and past 2^53) is rejected, not wrapped
    assert_eq!(err(&manifest(&a, files(&[("index.html", entry(i64::MAX))]))), Some("boy"));
    assert_eq!(err(&manifest(&a, files(&[("index.html", json!({ "ozet": HASH, "boy": 1e300, "tur": HTML }))]))), Some("boy"));
}

#[test]
fn site_limit_30_mb_at_limit_and_one_over() {
    let a = acct(1);
    assert_eq!(SITE_LIMIT, 30 * 1024 * 1024);
    assert_eq!(SITE_LIMIT % FILE_LIMIT, 0);
    let mut f = files(&[("index.html", entry(FILE_LIMIT as i64))]);
    for i in 1..SITE_LIMIT / FILE_LIMIT { f.insert(format!("part{}.bin", i), entry(FILE_LIMIT as i64)); }
    assert_eq!(f.len(), 6);
    assert!(verify_site(&manifest(&a, f.clone())).is_ok(), "exactly 30 MB must be accepted");
    f.insert("one-byte.bin".into(), entry(1));
    assert_eq!(err(&manifest(&a, f.clone())), Some("boy"));
    // the same total over many small files
    let mut g = files(&[("index.html", entry(1))]);
    let each = (SITE_LIMIT / 400) as i64;
    for i in 0..399 { g.insert(format!("s{}.bin", i), entry(each)); }
    let total: i64 = 1 + 399 * each;
    assert!(total <= SITE_LIMIT as i64);
    let rest = SITE_LIMIT as i64 - total;
    if rest > 0 { g.insert("rest.bin".into(), entry(rest)); }
    assert!(verify_site(&manifest(&a, g.clone())).is_ok(), "small files adding up to exactly 30 MB must be accepted");
    g.insert("over.bin".into(), entry(1));
    assert_eq!(err(&manifest(&a, g)), Some("boy"));
}

#[test]
// fixed in #8: a content type with control characters is refused with "content-type"
fn content_type_with_control_characters_is_rejected() {
    let a = acct(1);
    for t in ["text/html\r\nx-injected: 1", "text/html\r\n\r\n<script>alert(1)</script>", "text/html\nx: 1", "text/html\u{0}"] {
        assert_eq!(err(&manifest(&a, files(&[("index.html", json!({ "ozet": HASH, "boy": 1, "tur": t }))]))), Some("content-type"), "tur {:?} must be rejected", t);
    }
}

// ---------------------------------------------------------------- content type from the extension (F173; the wallet writes it into the manifest)
#[test]
fn content_type_table() {
    for (p, t) in [
        ("index.html", HTML), ("a.HTM", HTML), ("app.js", "text/javascript; charset=utf-8"), ("m.mjs", "text/javascript; charset=utf-8"),
        ("s.css", "text/css; charset=utf-8"), ("logo.png", "image/png"), ("p.JPG", "image/jpeg"), ("i.svg", "image/svg+xml"), ("w.wasm", "application/wasm"),
        ("x.json", "application/json; charset=utf-8"), ("blob.xyz", "application/octet-stream"), ("LICENSE", "application/octet-stream"), ("noext.", "application/octet-stream"),
        ("archive.tar.gz", "application/octet-stream"), ("page.html.exe", "application/octet-stream"),
    ] { assert_eq!(content_type(p), t, "{}", p); }
}

// ---------------------------------------------------------------- site proof (F214 / F122)
#[test]
fn site_proof_known_values() {
    // sha256(salt bytes || content), computed independently
    assert_eq!(site_proof(b"hello jj", "00112233445566778899aabbccddeeff").as_deref(), Some("960d5021c6555b86258a2ddd8f3d78654628eaec19ffae9d36637fc20476276b"));
    assert_eq!(site_proof(b"", &"ff".repeat(32)).as_deref(), Some("af9613760f72635fbdb44a5a0a63c39f12af30f950a6ee5c971be188e89c4051"));
    // an empty salt is the plain file hash (the node's /site-proof endpoint refuses salts shorter than 16 hex)
    assert_eq!(site_proof(b"hello jj", "").as_deref(), Some(HASH));
    assert_eq!(file_hash(b"hello jj"), HASH);
    // the salt changes the proof; a node that only stores the hash cannot answer
    assert_ne!(site_proof(b"hello jj", "00112233445566778899aabbccddeeff"), site_proof(b"hello jj", "00112233445566778899aabbccddeefe"));
    assert_ne!(site_proof(b"hello jj", "00112233445566778899aabbccddeeff"), site_proof(b"hello jJ", "00112233445566778899aabbccddeeff"));
}

#[test]
fn site_proof_rejects_a_salt_that_is_not_hex() {
    assert_eq!(site_proof(b"x", "zz"), None);
    assert_eq!(site_proof(b"x", "abc"), None);          // odd length
    assert_eq!(site_proof(b"x", "00 11"), None);
    assert_eq!(site_proof(b"x", "0x00"), None);
}

// ---------------------------------------------------------------- percent decoding of URL paths (F168)
#[test]
fn parse_percent_table() {
    let valid: &[(&str, &str)] = &[
        ("", ""), ("abc", "abc"), ("a%20b", "a b"), ("%2e%2e", ".."), ("%2E%2e", ".."), ("%2e%2e%2f", "../"), ("..%2fx", "../x"),
        ("%2f", "/"), ("%5c", "\\"), ("%5C", "\\"), ("%00", "\u{0}"), ("+", "+"), ("%2B", "+"), ("%25", "%"),
        // decoded once only: double encoding stays encoded
        ("%252e%252e", "%2e%2e"), ("%25252e", "%252e"),
        // UTF-8
        ("%C3%BC", "ü"), ("%c3%bc", "ü"), ("ü", "ü"), ("%F0%9F%98%80", "😀"), ("%E2%80%AE", "\u{202e}"),
    ];
    for (i, o) in valid { assert_eq!(parse_percent(i).as_deref(), Some(*o), "{:?}", i); }
    let invalid = [
        "%", "%2", "a%", "a%2", "%zz", "%g0", "%0g", "%%", "100%", "%%41",
        // a '%' followed by a multi-byte character must not panic (slice inside a character)
        "%ü", "%aü", "a%ü",
        // not UTF-8 after decoding
        "%C3", "%FF", "%80", "%C3%28", "%ED%A0%80",
        // overlong UTF-8 forms of '.', '/' and '\': refused, so they can never turn into a path separator
        "%C0%AE", "%C0%AE%C0%AE", "%C0%AF", "%E0%80%AE", "%F0%80%80%AE", "%C1%9C", "%C0%80",
    ];
    for i in invalid { assert_eq!(parse_percent(i), None, "{:?}", i); }
}

#[test]
#[ignore = "known defect: parse_percent hands the two characters after '%' to u8::from_str_radix, which accepts a leading '+': \"%+1\" decodes to byte 0x01 instead of being refused"]
fn parse_percent_rejects_a_sign_after_percent() {
    for i in ["%+1", "%+f", "a%+ab"] { assert_eq!(parse_percent(i), None, "{:?}", i); }
}

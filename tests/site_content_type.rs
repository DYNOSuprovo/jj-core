//! A site file's content type ends up in an HTTP response header. A manifest must not be able to smuggle line breaks or
//! other control characters into it (header injection; it could push the path-based gateway's sandbox policy into the
//! body). Run: cargo test --release --test site_content_type
use jj_core::services::{content_type, verify_site};
use jj_core::wallet::{account_from_seed, Account};
use serde_json::{json, Value};

const HASH: &str = "4e922d4a3e281d3bcc178ca708c302861f2e6f2c9b387b6c6986a56e5cd92cfe";

fn owner() -> Account { account_from_seed([7; 32]) }
/// a one-file site manifest whose index.html has content type `t`, signed by its owner
fn manifest_with_type(t: &str) -> Value {
    let a = owner();
    let body = json!({ "tur": "site", "sahip": a.address, "surum": 1, "dosyalar": { "index.html": { "ozet": HASH, "boy": 10, "tur": t } } }).to_string();
    json!({ "govde": body, "imza": a.sign_(body.as_bytes()) })
}

#[test]
fn content_type_with_line_breaks_or_control_characters_is_rejected() {
    for t in [
        "text/html\r\nx-injected: 1",
        "text/html\r\n\r\n<script>alert(1)</script>",
        "text/html\nx: 1",
        "text/html\rx: 1",
        "text/html\u{0}",
        "text/html\t; charset=utf-8",
        "text/html; charset=utf-8\r\ncontent-security-policy: default-src *",
    ] {
        assert!(verify_site(&manifest_with_type(t)).is_err(), "content type {:?} must be rejected", t);
    }
}

#[test]
fn content_type_must_be_type_slash_subtype_with_token_parameters() {
    for t in ["", "html", "text/", "/html", "text/html extra", "text/html;", "text/html; charset", "text/html; charset=utf 8", "text html/plain", "text/html,text/plain", "\"text/html\""] {
        assert!(verify_site(&manifest_with_type(t)).is_err(), "content type {:?} must be rejected", t);
    }
}

#[test]
fn ordinary_content_types_are_accepted() {
    // every type the wallet writes for a file extension, plus common hand-written forms
    let mut types: Vec<String> = ["index.html", "a.js", "a.mjs", "a.css", "a.png", "a.jpg", "a.svg", "a.wasm", "a.json", "a.xyz", "a.txt", "a.woff2", "a.mp4"]
        .iter().map(|p| content_type(p).to_string()).collect();
    types.extend(["text/html;charset=utf-8", "text/plain; charset=UTF-8", "image/svg+xml", "application/vnd.api+json", "font/woff2"].iter().map(|s| s.to_string()));
    for t in types {
        assert!(verify_site(&manifest_with_type(&t)).is_ok(), "content type {:?} must be accepted", t);
    }
}

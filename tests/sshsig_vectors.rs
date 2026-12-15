// Fixed signatures made with the real `ssh-keygen -Y sign` (tests/vectors/sshsig.json), so that our own reader of that format (src/sshsig.rs) is
// checked everywhere, also where no ssh-keygen is installed. The keys were thrown away; only public data is in the file.
use jj_core::services::{base64_decode, base64_encode};
use jj_core::sshsig::{public_key, verify, Refusal, BEGIN, END};
use serde_json::Value;

fn v() -> Value { serde_json::from_str(include_str!("vectors/sshsig.json")).unwrap() }
fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap().to_string() }
fn check(sig: &str, message: &str, space: &str, key: &str) -> Result<(), Refusal> { verify(sig, message.as_bytes(), space, &[key.to_string()]) }
/// the bytes inside the armor, and back
fn open(sig: &str) -> Vec<u8> {
    let t: String = sig.trim().strip_prefix(BEGIN).unwrap().strip_suffix(END).unwrap().split_whitespace().collect();
    base64_decode(&t)
}
fn close(b: &[u8]) -> String { format!("{}\n{}\n{}\n", BEGIN, base64_encode(b), END) }

#[test]
fn the_real_signature_is_accepted() {
    let v = v();
    let (good, m, n, k) = (s(&v, "good"), s(&v, "message"), s(&v, "namespace"), s(&v, "key"));
    assert_eq!(check(&good, &m, &n, &k), Ok(()));
    assert_eq!(check(&good.replace('\n', "\r\n"), &m, &n, &k), Ok(()), "line ends of the armor do not matter");
    assert_eq!(verify(&good, m.as_bytes(), &n, &[s(&v, "otherKey"), k]), Ok(()), "one of several keys");
}
#[test]
fn another_namespace_key_text_or_kind_is_refused() {
    let v = v();
    let (good, m, n, k) = (s(&v, "good"), s(&v, "message"), s(&v, "namespace"), s(&v, "key"));
    assert_eq!(check(&s(&v, "otherNamespace"), &m, &n, &k), Err(Refusal::OtherPurpose("other-purpose".into())));
    assert_eq!(check(&s(&v, "otherNamespace"), &m, "other-purpose", &k), Ok(()), "the same signature counts for its own purpose");
    assert_eq!(check(&s(&v, "signedByOtherKey"), &m, &n, &k), Err(Refusal::OtherKey(public_key(&s(&v, "otherKey")).unwrap())));
    assert_eq!(verify(&good, m.as_bytes(), &n, &[]), Err(Refusal::OtherKey(public_key(&k).unwrap())), "no key listed: nothing is accepted");
    assert_eq!(check(&good, m.trim_end(), &n, &k), Err(Refusal::Changed), "the last line end is part of the text");
    assert_eq!(check(&s(&v, "rsa"), &m, &n, &k), Err(Refusal::Broken), "only Ed25519");
}
/// Cut anywhere, with one byte more, or with any byte changed, the signature is refused, and the reader does not panic.
#[test]
fn a_truncated_or_changed_signature_is_refused() {
    let v = v();
    let (good, m, n, k) = (s(&v, "good"), s(&v, "message"), s(&v, "namespace"), s(&v, "key"));
    let b = open(&good);
    assert_eq!(check(&close(&b), &m, &n, &k), Ok(()), "opening and closing the armor changes nothing");
    for l in 0..b.len() { assert_eq!(check(&close(&b[..l]), &m, &n, &k), Err(Refusal::Broken), "cut to {l} bytes"); }
    assert_eq!(check(&close(&[&b[..], &[0]].concat()), &m, &n, &k), Err(Refusal::Broken), "a byte behind the end");
    for i in 0..b.len() { let mut c = b.clone(); c[i] ^= 1; assert!(check(&close(&c), &m, &n, &k).is_err(), "byte {i} changed"); }
    // a length field that claims more than there is
    for i in 10..b.len().saturating_sub(4) { let mut c = b.clone(); c[i..i + 4].copy_from_slice(&[0xff; 4]); assert!(check(&close(&c), &m, &n, &k).is_err(), "length at {i}"); }
    for l in [1, 30, 60, good.len() / 2, good.len() - 3] { assert_eq!(check(&good[..l], &m, &n, &k), Err(Refusal::Broken), "text cut to {l} characters"); }
}

//! Service rules: address encoding (jj1...), work stamps, site manifests, mailbox manifests, node identity.
use crate::chain::{full, sig_valid, work_ok, sha};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

/// node-local limit (not a chain rule): work stamp difficulty for messages, mail and mailbox registration
pub const MESSAGE_BITS: i64 = 18;
pub const MAIL_BITS: i64 = 19;
pub const MAILBOX_BITS: i64 = 18;
pub const FILE_LIMIT: usize = 5 * 1024 * 1024;
pub const SITE_LIMIT: usize = 30 * 1024 * 1024;
pub const SITE_FILE_COUNT: usize = 500;
const SPKI: &str = "302a300506032b6570032100";
const PKCS8: &str = "302e020100300506032b657004220420";

fn lower_hex(s: &str) -> bool {
    s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
/// is this an 88-char on-chain address (ed25519 public key)
pub fn is_address(s: &str) -> bool {
    s.len() == 88 && s.starts_with(SPKI) && lower_hex(s)
}

// ---------------------------------------------------------------- address encoding: jj1... (Bech32m, BIP-350)
const ALPHABET: &[u8] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const M: u32 = 0x2bc830a3;
const GENERATOR: [u32; 5] = [0x3b6a57b2, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3];
fn polynomial(d: &[u8]) -> u32 {
    let mut c: u32 = 1;
    for &x in d {
        let b = c >> 25;
        c = ((c & 0x1ffffff) << 5) ^ x as u32;
        for (i, u) in GENERATOR.iter().enumerate() { if (b >> i) & 1 == 1 { c ^= u; } }
    }
    c
}
fn prefix(h: &str) -> Vec<u8> {
    h.bytes().map(|c| c >> 5).chain([0]).chain(h.bytes().map(|c| c & 31)).collect()
}
fn bits_to_target(data: &[u8], source: u32, target: u32, padding: bool) -> Option<Vec<u8>> {
    let (mut acc, mut bit, mut s, max_) = (0u32, 0u32, Vec::new(), (1u32 << target) - 1);
    for &v in data {
        if (v as u32) >> source != 0 { return None; }
        acc = (acc << source) | v as u32;
        bit += source;
        while bit >= target { bit -= target; s.push(((acc >> bit) & max_) as u8); }
        acc &= (1 << bit) - 1;
    }
    if padding { if bit > 0 { s.push(((acc << (target - bit)) & max_) as u8); } } else if bit >= source || ((acc << (target - bit)) & max_) != 0 { return None; }
    Some(s)
}
/// 88-char on-chain address -> jj1...
pub fn write_address(inner: &str) -> Option<String> {
    if !is_address(inner) { return None; }
    let mut data = vec![0u8];
    data.extend(bits_to_target(&hex::decode(&inner[24..]).ok()?, 8, 5, true)?);
    let mut d = prefix("jj");
    d.extend_from_slice(&data);
    d.extend_from_slice(&[0; 6]);
    let s = polynomial(&d) ^ M;
    data.extend((0..6).map(|i| ((s >> (5 * (5 - i))) & 31) as u8));
    Some(format!("jj1{}", data.iter().map(|&v| ALPHABET[v as usize] as char).collect::<String>()))
}
/// jj1... -> 88-char on-chain address; None if invalid (one wrong character breaks the checksum)
pub fn read_address(text: &str) -> Option<String> {
    let text = text.trim();
    // BIP-173: only printable ASCII; case folding is ASCII-only (a non-ASCII letter such as U+212A KELVIN SIGN must not fold into the charset)
    if text.len() > 90 || !text.bytes().all(|c| (33..=126).contains(&c)) { return None; }
    if text != text.to_ascii_lowercase() && text != text.to_ascii_uppercase() { return None; }
    let m = text.to_ascii_lowercase();
    let i = m.rfind('1')?;
    if i < 1 || i + 7 > m.len() { return None; }
    let prefix_ = &m[..i];
    if prefix_.bytes().any(|c| !(33..=126).contains(&c)) { return None; }
    let data: Vec<u8> = m[i + 1..].bytes().map(|c| ALPHABET.iter().position(|&h| h == c).map(|p| p as u8)).collect::<Option<_>>()?;
    let mut d = prefix(prefix_);
    d.extend_from_slice(&data);
    if polynomial(&d) != M || prefix_ != "jj" || data.first() != Some(&0) { return None; }
    let b = bits_to_target(&data[1..data.len() - 6], 5, 8, false)?;
    if b.len() != 32 { return None; }
    Some(format!("{}{}", SPKI, hex::encode(b)))
}

// ---------------------------------------------------------------- work stamp
/// the fields of a mail or message envelope, in the order in which `envelope_digest` writes them
pub const ENVELOPE_FIELDS: [&str; 4] = ["gecici", "iv", "etiket", "icerik"];
/// sha256 of the whole envelope as compact JSON, its fields in the order above and missing ones left out. JSON keeps the fields apart, so two different
/// envelopes never have the same text.
fn envelope_digest(z: &Value) -> String {
    let fields: serde_json::Map<String, Value> = ENVELOPE_FIELDS.iter().filter_map(|k| z.get(*k).map(|v| (k.to_string(), v.clone()))).collect();
    sha(&Value::Object(fields).to_string())
}
/// What the stamp of a mail and of a message is made over. It covers the whole envelope: a stamp over `icerik` alone would fit any number of envelopes
/// that differ only in `iv` or `gecici`, and each of them is a record of its own for the nodes. `2`: the first form (`mail|<tag>|sha256(icerik)`) did that.
pub fn mail_stamp_text(tag: &str, envelope: &Value) -> String { format!("mail2|{}|{}", tag, envelope_digest(envelope)) }
pub fn message_stamp_text(tag: &str, envelope: &Value) -> String { format!("zarf2|{}|{}", tag, envelope_digest(envelope)) }
/// does the hash of `what|stamp` start with `bit` zero bits (stamp: non-negative integer)
pub fn stamp_ok(what: &str, stamp: Option<&Value>, bit: i64) -> bool {
    match full(stamp) { Some(d) if d >= 0 => work_ok(&sha(&format!("{}|{}", what, d)), bit), _ => false }
}

// ---------------------------------------------------------------- site manifest
pub struct SiteFile { pub path_: String, pub hash_: String, pub height: usize, pub kind: String }
pub struct Site { pub owner: String, pub version: i64, pub files: Vec<SiteFile> }
/// A site file's content type is written into an HTTP header when the file is served, so only the plain form is allowed:
/// `type/subtype` with optional `; name=value` parameters, all made of token characters. No spaces except one after `;`, and
/// no line breaks or other control characters: these would let a site add its own response headers (for example to remove
/// the sandbox policy of the path-based gateway).
pub fn content_type_ok(t: &str) -> bool {
    let token = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&c));
    if t.is_empty() || t.len() > 80 { return false; }
    let mut parts = t.split(';');
    let media = parts.next().unwrap_or("");
    match media.split_once('/') { Some((a, b)) if token(a) && token(b) => {}, _ => return false }
    parts.all(|p| match p.strip_prefix(' ').unwrap_or(p).split_once('=') { Some((k, v)) => token(k) && token(v), None => false })
}

/// Site manifest: the file list signed by the owner ({ govde, imza }; govde = JSON { tur:'site', sahip, surum, dosyalar })
pub fn verify_site(manifest: &Value) -> Result<Site, &'static str> {
    let body = manifest["govde"].as_str().ok_or("broken")?;
    let g: Value = serde_json::from_str(body).map_err(|_| "broken")?;
    let (owner, version) = match (g["sahip"].as_str(), full(g.get("surum"))) { (Some(s), Some(n)) if g["tur"] == "site" && is_address(s) && n >= 1 => (s.to_string(), n), _ => return Err("broken") };
    let single;       // the old single-file manifest is still valid
    let files = match g["dosyalar"].as_object() {
        Some(d) => d,
        None if g["ozet"].as_str().map(|o| !o.is_empty()).unwrap_or(false) => { single = serde_json::json!({ "index.html": { "ozet": g["ozet"], "boy": g["boy"], "tur": "text/html; charset=utf-8" } }); single.as_object().unwrap() }
        None => return Err("broken"),
    };
    if files.is_empty() || files.len() > SITE_FILE_COUNT || !files.contains_key("index.html") { return Err(if files.len() > SITE_FILE_COUNT { "too-many-files" } else { "no-index" }); }
    let (mut list, mut total) = (Vec::new(), 0usize);
    for (path_, x) in files {
        if path_.encode_utf16().count() > 200 || path_.starts_with('/') || path_.contains('\\') || path_.split('/').any(|b| b.is_empty() || b == "." || b == "..") { return Err("yol"); }
        let (hash_, height, kind) = match (x["ozet"].as_str(), full(x.get("boy")), x["tur"].as_str()) {
            (Some(o), Some(b), Some(t)) if o.len() == 64 && lower_hex(o) && b >= 1 && b as usize <= FILE_LIMIT && t.encode_utf16().count() <= 80 => {
                if !content_type_ok(t) { return Err("content-type"); }
                (o.to_string(), b as usize, t.to_string())
            }
            _ => return Err("boy"),
        };
        total += height;
        list.push(SiteFile { path_: path_.clone(), hash_, height, kind });
    }
    if total > SITE_LIMIT { return Err("boy"); }
    if !sig_valid(&owner, manifest["imza"].as_str().unwrap_or(""), body.as_bytes()) { return Err("not-owner"); }
    Ok(Site { owner, version, files: list })
}
/// "Does the node really hold the file": hash of the file with a random salt
pub fn site_proof(content: &[u8], salt_hex: &str) -> Option<String> {
    let mut h = Sha256::new();
    h.update(hex::decode(salt_hex).ok()?);
    h.update(content);
    Some(hex::encode(h.finalize()))
}
pub fn file_hash(content: &[u8]) -> String {
    hex::encode(Sha256::digest(content))
}

// ---------------------------------------------------------------- mailbox manifest
/// -> (owner, version). Manifest: { govde, imza }; govde = JSON { tur:'kutu', sahip, kutu, surum }
pub fn verify_mailbox_manifest(manifest: &Value) -> Result<(String, i64), &'static str> {
    let body = manifest["govde"].as_str().ok_or("broken")?;
    let g: Value = serde_json::from_str(body).map_err(|_| "broken")?;
    let mailbox = g["kutu"].as_str().unwrap_or("");
    let (owner, version) = match (g["sahip"].as_str(), full(g.get("surum"))) { (Some(s), Some(n)) if g["tur"] == "kutu" && is_address(s) && (80..=100).contains(&mailbox.len()) && lower_hex(mailbox) && n >= 1 => (s.to_string(), n), _ => return Err("broken") };
    if let Some(c) = g.get("caps") { if caps_of(c).is_none() { return Err("broken"); } }      // optional; when present, well formed
    if sig_valid(&owner, manifest["imza"].as_str().unwrap_or(""), body.as_bytes()) { Ok((owner, version)) } else { Err("not-owner") }
}
/// `caps` of a mailbox manifest body: at most 8 names of 1-16 lower-case letters or digits. None if malformed.
fn caps_of(c: &Value) -> Option<Vec<String>> {
    let l = c.as_array()?;
    if l.len() > 8 { return None; }
    l.iter().map(|x| x.as_str().filter(|s| (1..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())).map(String::from)).collect()
}
/// What a mailbox manifest announces it supports (`caps`: "epoch1" epoch keys and daily mail tags, "pad1" padding format 1).
/// Empty for an older manifest without the field (or one that does not verify).
pub fn mailbox_caps(manifest: &Value) -> Vec<String> {
    manifest["govde"].as_str().and_then(|b| serde_json::from_str::<Value>(b).ok()).and_then(|g| g.get("caps").and_then(caps_of)).unwrap_or_default()
}

// ---------------------------------------------------------------- helpers
/// decodes base64 (lenient like Node's Buffer.from(x, 'base64'): skips unknown characters, stops at '=')
pub fn base64_decode(s: &str) -> Vec<u8> {
    let (mut o, mut acc, mut bit) = (Vec::with_capacity(s.len() * 3 / 4), 0u32, 0u32);
    for c in s.bytes() {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, b'=' => break, _ => continue };
        acc = (acc << 6) | v as u32;
        bit += 6;
        if bit >= 8 { bit -= 8; o.push((acc >> bit) as u8); acc &= (1 << bit) - 1; }
    }
    o
}
/// encodes bytes as base64 (when sending files to a node)
pub fn base64_encode(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len().div_ceil(3) * 4);
    for p in b.chunks(3) {
        let n = (p[0] as u32) << 16 | (*p.get(1).unwrap_or(&0) as u32) << 8 | *p.get(2).unwrap_or(&0) as u32;
        o.push(A[(n >> 18) as usize & 63] as char);
        o.push(A[(n >> 12) as usize & 63] as char);
        o.push(if p.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if p.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    o
}
/// content type to send to the browser, from the file name's extension
pub fn content_type(path_: &str) -> &'static str {
    const M: &str = "text/html; charset=utf-8";
    match path_.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "html" | "htm" => M, "css" => "text/css; charset=utf-8", "js" | "mjs" => "text/javascript; charset=utf-8", "json" | "map" => "application/json; charset=utf-8",
        "txt" | "md" => "text/plain; charset=utf-8", "xml" => "application/xml", "svg" => "image/svg+xml", "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif",
        "webp" => "image/webp", "avif" => "image/avif", "ico" => "image/x-icon", "woff" => "font/woff", "woff2" => "font/woff2", "ttf" => "font/ttf", "otf" => "font/otf",
        "mp3" => "audio/mpeg", "ogg" => "audio/ogg", "wav" => "audio/wav", "mp4" => "video/mp4", "webm" => "video/webm", "wasm" => "application/wasm", "pdf" => "application/pdf",
        "webmanifest" => "application/manifest+json", _ => "application/octet-stream",
    }
}
/// decodes a URL path (such as %20); None if invalid
pub fn parse_percent(s: &str) -> Option<String> {
    let (b, mut o, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        if b[i] == b'%' {
            // exactly two hex digits: from_str_radix alone would also take a sign ("%+1")
            let h = s.get(i + 1..i + 3)?;
            if !h.bytes().all(|c| c.is_ascii_hexdigit()) { return None; }
            o.push(u8::from_str_radix(h, 16).ok()?); i += 3;
        } else { o.push(b[i]); i += 1; }
    }
    String::from_utf8(o).ok()
}

// ---------------------------------------------------------------- node identity (hot key; holds no funds, unrelated to the wallet mnemonic)
// Everything that jjnet calls in advapi32.dll itself; all but the first are called by the C++ code (picture/tray.h and RandomX), which
// is why they are here without a caller. All of it goes through "raw-dylib", as in windows-sys, and not through the advapi32.lib of the Windows SDK: that one
// writes the library's name in capitals, the linker then makes two tables for the one library that is loaded late (build.rs), and drops one. A call of a
// function in the dropped one ends the program. A function that is missing here is an error of the linker (tests/delay_load.rs reads the finished file).
#[cfg(windows)]
#[link(name = "advapi32", kind = "raw-dylib")]
#[allow(dead_code)]
extern "system" {
    fn SystemFunction036(buffer: *mut u8, height: u32) -> u8;
    fn RegGetValueW(key: isize, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> i32;
    fn RegSetKeyValueW(key: isize, sub: *const u16, name: *const u16, kind: u32, data: *const u8, size: u32) -> i32;
    fn RegDeleteKeyValueW(key: isize, sub: *const u16, name: *const u16) -> i32;
    fn OpenProcessToken(process: isize, access: u32, token: *mut isize) -> i32;
    fn LookupPrivilegeValueA(system: *const u8, name: *const u8, id: *mut u8) -> i32;
    fn AdjustTokenPrivileges(token: isize, none: i32, new: *const u8, size: u32, old: *mut u8, needed: *mut u32) -> i32;
}
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, length: u32) -> u32;
    fn SetDefaultDllDirectories(flags: u32) -> i32;
}
/// The folder of Windows itself (C:\Windows\System32), asked of Windows and not of the environment
#[cfg(windows)]
pub fn system_folder() -> std::path::PathBuf {
    let mut b = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(b.as_mut_ptr(), b.len() as u32) } as usize;
    assert!(n > 0 && n < b.len(), "Windows does not name its own folder");
    <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&b[..n]).into()
}
/// The first thing jjnet does: from here on libraries are loaded from the folder of Windows only, not from the one jjnet.exe lies in (build.rs says the same for those loaded before)
pub fn system_libraries_only() {
    #[cfg(windows)]
    if unsafe { SetDefaultDllDirectories(0x800) } == 0 { eprintln!("ERROR: Windows did not limit the folders that libraries are loaded from. Nothing was started."); std::process::exit(4); }
}
/// 32 random bytes from the operating system
pub fn random32() -> [u8; 32] {
    let mut b = [0u8; 32];
    #[cfg(windows)]
    unsafe { assert!(SystemFunction036(b.as_mut_ptr(), 32) != 0, "could not get random bytes from the operating system"); }
    #[cfg(not(windows))]
    { use std::io::Read; std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("could not get random bytes"); }
    b
}
pub struct Identity { key: SigningKey, pub address: String }
impl Identity {
    fn from_seed(seed: [u8; 32]) -> Identity {
        let key = SigningKey::from_bytes(&seed);
        let address = format!("{}{}", SPKI, hex::encode(key.verifying_key().to_bytes()));
        Identity { key, address }
    }
    pub fn new_() -> Identity {
        Identity::from_seed(random32())
    }
    /// Reads the file if it exists, otherwise generates and writes it (`kimlik.json` format: { gizli: PKCS8 hex }). Its content is never printed anywhere.
    pub fn from_file(path_: &Path) -> Result<Identity, String> {
        if path_.exists() {
            let v: Value = serde_json::from_str(&std::fs::read_to_string(path_).map_err(|e| e.to_string())?).map_err(|_| "identity file is broken".to_string())?;
            let g = v["gizli"].as_str().ok_or("identity file is broken")?;
            if g.len() != 96 || !g.starts_with(PKCS8) { return Err("identity file is not in the expected format".into()); }
            let seed: [u8; 32] = hex::decode(&g[32..]).ok().and_then(|b| b.try_into().ok()).ok_or("identity file is broken")?;
            return Ok(Identity::from_seed(seed));
        }
        let seed = random32();
        crate::chain_file::create(path_, serde_json::json!({ "gizli": format!("{}{}", PKCS8, hex::encode(seed)) }).to_string().as_bytes()).map_err(|e| e.to_string())?;
        Ok(Identity::from_seed(seed))
    }
    pub fn sign_(&self, message: &[u8]) -> String {
        hex::encode(self.key.sign(message).to_bytes())
    }
    /// the key's 32-byte seed (to sign wallet txs with the same key: prober); never printed anywhere
    pub fn seed(&self) -> [u8; 32] {
        self.key.to_bytes()
    }
}

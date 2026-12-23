//! NAME BRIDGE: binds a name from another network to a JJ address. Networks: Ethereum (.eth, ENS), Base (.base.eth, Basenames), Kaia (.kaia, Kaia Name Service),
//! Unstoppable Domains (Polygon and Ethereum) and Solana (.sol, Solana Name Service).
//! A Solana wallet signs differently (ed25519, the address cannot be recovered from the signature): the record also carries the signer address and the signature is checked against it.
//! Scheme (same pattern as the mailbox signature):
//!   1) the name owner signs this text with their own wallet: "JJ baglama / isim / adres / zaman" (the wallet's "sign message" dialog, EIP-191);
//!   2) the node recovers the signer address from the signature and reads the name's CURRENT address from Ethereum; if they match, the binding is valid;
//!   3) if the name changes hands the binding drops (the owner is re-read periodically).
//! For ENS-style names (.eth, .base.eth, .kaia) "owns" means: the registry owner (for a wrapped .eth name the NameWrapper's owner) AND the address
//! record both point to the signer, and the name has not expired at its registrar. UD and .sol names: the registry owner (they do not expire).
//! Every read goes to all configured endpoints of that network; an answer counts only when a majority of them agree (`majority`).
//! A failed, malformed or unexpected reply is "unreadable" (unknown), never "no such name": the node keeps the binding and counts the failure.
//! Nothing is written to the chain, no Ethereum gas is paid, no money moves. The same signature method works for every name system
//! with Ethereum-style addresses; only the "read the name's address" part is written separately for each.
use crate::services::{read_address, base64_decode};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use secp256k1::ecdsa::{RecoverableSignature, RecoveryId};
use secp256k1::{Message, PublicKey, Secp256k1, SecretKey};
use serde_json::{json, Value};
use sha2::Sha256;
use sha3::{Digest, Keccak256};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// ENS registry (Ethereum mainnet). Source: docs.ens.domains/learn/deployments
pub const ENS_REGISTRY: &str = "0x00000000000C2E074eC69A0dFb2997BA6C7d2e1e";
/// Unstoppable Domains registries (name = ERC-721 token, token id = the name's namehash).
/// Source: `uns-config.json` in UD's published `@unstoppabledomains/resolution` package (version 0.9.11);
/// the Ethereum addresses also match the "resolve-domains" page on docs.unstoppabledomains.com.
pub const UD_POLYGON: &str = "0xa9a6A3626993D487d2Dbda3173cf58cA1a9D9e9f";
pub const UD_ETHEREUM: &str = "0x049aba7510f45BA5b64ea9E658E342F904DB358D";
/// legacy .crypto registry (CNS, Ethereum)
pub const UD_ETHEREUM_OLD: &str = "0xD1E5b0FF1287aA9f9A268759062E4Ab08b9Dacbe";

/// Basenames registry (Base mainnet; same layout as ENS). Source: github.com/base/basenames README, "Base Mainnet"
pub const BASE_REGISTRY: &str = "0xb94704422c2a1e396835a571837aa5ae53285a95";
/// Kaia Name Service registry (Kaia mainnet, chain 8217; same layout as ENS). Source: the KNS app; verified on chain.
pub const KAIA_REGISTRY: &str = "0x0892ed3424851d2Bab4aC1091fA93C9851Eb5d7D";
/// ENS .eth base registrar (ERC-721, `nameExpires(uint256 labelhash)`) and NameWrapper (ERC-1155, `ownerOf(uint256 node)`), Ethereum mainnet.
/// Source: docs.ens.domains/learn/deployments; checked on chain 12.12.2026: ENS registry `owner(namehash("eth"))` is the base registrar,
/// `nameExpires(labelhash("vitalik"))` answers a date in 2049, the NameWrapper's `name()` is "NameWrapper".
pub const ENS_BASE_REGISTRAR: &str = "0x57f1887a8BF19b14fC0dF6Fd9B2acc9Af147eA85";
pub const ENS_NAME_WRAPPER: &str = "0xD4416b13d2b3a9aBae7AcD5D6C2BbDBE25686401";
/// Basenames base registrar (Base mainnet; ENS-style `nameExpires(uint256 labelhash)`). Source: github.com/base/basenames README, "Base Mainnet";
/// checked on chain 12.12.2026: Basenames registry `owner(namehash("base.eth"))` is this contract and `nameExpires(labelhash("jesse"))` answers a date.
/// Basenames has no NameWrapper: the registry owner is the holder.
pub const BASE_REGISTRAR: &str = "0x03c4738Ee98aE44591e1A4A4F3CaB6641d95DD9a";
/// Kaia Name Service base registrar for the .klay root (ENS-style `nameExpires(uint256 labelhash)`). No public deployment list was available:
/// found on chain 12.12.2026 as the KNS registry's `owner(namehash("klay"))`; its `nameExpires` answers dates for registered labels (0 for unknown ones)
/// and `ownerOf` reverts for expired ones, as in the ENS base registrar. Not known: whether KNS has a NameWrapper-like contract;
/// if a name's registry owner is such a contract, the binding is refused as not-owner (fails closed).
pub const KAIA_REGISTRAR: &str = "0x0345b51bd06b0993a6b56890308f5830f04f9498";
/// An answer that cannot be trusted (network error, malformed or unexpected reply, endpoints disagree): the binding is NOT dropped.
pub const UNREADABLE: &str = "unreadable";

pub fn keccak(v: &[u8]) -> [u8; 32] {
    Keccak256::digest(v).into()
}
/// Hash signed in a wallet's "sign message" dialog (EIP-191): keccak("\x19Ethereum Signed Message:\n" + length + message)
pub fn eth_message_hash(message: &str) -> [u8; 32] {
    let mut v = format!("\x19Ethereum Signed Message:\n{}", message.len()).into_bytes();
    v.extend_from_slice(message.as_bytes());
    keccak(&v)
}
fn public_address(a: &PublicKey) -> String {
    format!("0x{}", hex::encode(&keccak(&a.serialize_uncompressed()[1..])[12..]))
}
/// Signer's Ethereum address recovered from the signature (0x + 40 lowercase hex). Signature: 65 bytes (r, s, v), hex with or without 0x.
/// Half the secp256k1 group order. A signature with s above it is the "high-S" twin of a valid one (EIP-2); wallets never make it, so it is refused.
const SECP256K1_HALF_N: [u8; 32] = [0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
                                    0x5d, 0x57, 0x6e, 0x73, 0x57, 0xa4, 0x50, 0x1d, 0xdf, 0xe9, 0x2f, 0x46, 0x68, 0x1b, 0x20, 0xa0];
pub fn eth_signer(message: &str, sig_hex: &str) -> Option<String> {
    let b = hex::decode(sig_hex.strip_prefix("0x").unwrap_or(sig_hex)).ok()?;
    if b.len() != 65 { return None; }
    if b[32..64] > SECP256K1_HALF_N[..] { return None; }         // high-S (malleable) signature
    let v = match b[64] { 27 | 28 => b[64] - 27, 0 | 1 => b[64], _ => return None };
    let sig = RecoverableSignature::from_compact(&b[..64], RecoveryId::from_i32(v as i32).ok()?).ok()?;
    let hash_ = Message::from_slice(&eth_message_hash(message)).ok()?;
    Some(public_address(&Secp256k1::new().recover_ecdsa(&hash_, &sig).ok()?))
}
/// (for tests) Ethereum address of a secret key
pub fn eth_address(secret_hex: &str) -> Option<String> {
    let g = SecretKey::from_slice(&hex::decode(secret_hex.strip_prefix("0x").unwrap_or(secret_hex)).ok()?).ok()?;
    Some(public_address(&PublicKey::from_secret_key(&Secp256k1::new(), &g)))
}
/// (for tests) signs a message the way a wallet does: 0x + r + s + v (27/28)
pub fn eth_sign(secret_hex: &str, message: &str) -> Option<String> {
    let g = SecretKey::from_slice(&hex::decode(secret_hex.strip_prefix("0x").unwrap_or(secret_hex)).ok()?).ok()?;
    let (no, rs) = Secp256k1::new().sign_ecdsa_recoverable(&Message::from_slice(&eth_message_hash(message)).ok()?, &g).serialize_compact();
    Some(format!("0x{}{:02x}", hex::encode(rs), 27 + no.to_i32()))
}

// ---------------------------------------------------------------- .eth names (ENS)
fn parts_ok(parts: &[&str]) -> bool {
    parts.iter().all(|p| (1..=63).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
}
/// Accepted .eth name: lowercase letters, digits, hyphen; at least two labels; at most 100 characters. (No special-character names; .base.eth is read separately.)
pub fn is_eth_name(name_: &str) -> bool {
    let parts: Vec<&str> = name_.split('.').collect();
    name_.len() <= 100 && parts.len() >= 2 && parts.last() == Some(&"eth") && !name_.ends_with(".base.eth") && parts_ok(&parts)
}
/// .base.eth name (Basenames): read from the registry on Base
pub fn is_base_name(name_: &str) -> bool {
    let parts: Vec<&str> = name_.split('.').collect();
    name_.len() <= 100 && parts.len() >= 3 && name_.ends_with(".base.eth") && parts_ok(&parts)
}
/// .kaia name (Kaia Name Service). The on-chain root is .klay; KNS shows the same name as .kaia. JJ uses one spelling, .kaia (so two spellings never become two identities).
pub fn is_kaia_name(name_: &str) -> bool {
    let parts: Vec<&str> = name_.split('.').collect();
    name_.len() <= 100 && parts.len() >= 2 && parts.last() == Some(&"kaia") && parts_ok(&parts)
}
/// The name's node hash in ENS (EIP-137 "namehash")
pub fn ens_namehash(name_: &str) -> [u8; 32] {
    let mut d = [0u8; 32];
    for tag in name_.rsplit('.').filter(|e| !e.is_empty()) {
        let mut v = d.to_vec();
        v.extend_from_slice(&keccak(tag.as_bytes()));
        d = keccak(&v);
    }
    d
}
fn selector(sig: &str) -> String {
    hex::encode(&keccak(sig.as_bytes())[..4])
}

// ---------------------------------------------------------------- reading Ethereum (JSON-RPC, eth_call)
fn parse_parts(v: &[u8]) -> Option<Vec<u8>> {
    let (mut o, mut i) = (Vec::new(), 0usize);
    loop {
        let last_ = v.get(i..)?.windows(2).position(|w| w == b"\r\n")? + i;
        let height = usize::from_str_radix(String::from_utf8_lossy(&v[i..last_]).split(';').next()?.trim(), 16).ok()?;
        if height == 0 { return Some(o); }
        let start = last_ + 2;
        o.extend_from_slice(v.get(start..start + height)?);
        i = start + height + 2;
    }
}
/// sends JSON to an http:// or https:// URL (empty body = read only: GET), returns the response body
pub(crate) fn send_json(url: &str, body: &str, duration_ms: u64) -> Option<Vec<u8>> {
    let (safe, remaining) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) { (Some(k), _) => (true, k), (_, Some(k)) => (false, k), _ => return None };
    let (server, path_) = match remaining.find('/') { Some(i) => (&remaining[..i], &remaining[i..]), None => (remaining, "/") };
    let name = server.split(':').next()?;
    let target = if server.contains(':') { server.to_string() } else { format!("{}:{}", server, if safe { 443 } else { 80 }) };
    let duration = Duration::from_millis(duration_ms);
    let tcp = TcpStream::connect_timeout(&target.to_socket_addrs().ok()?.next()?, duration).ok()?;
    tcp.set_read_timeout(Some(duration)).ok()?;
    tcp.set_write_timeout(Some(duration)).ok()?;
    let request = format!("{} {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/json\r\nUser-Agent: jj-node\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", if body.is_empty() { "GET" } else { "POST" }, path_, server, body.len(), body);
    let mut response = Vec::new();
    let mut buffer = [0u8; 8192];
    if safe {
        let mut b = native_tls::TlsConnector::new().ok()?.connect(name, tcp).ok()?;
        b.write_all(request.as_bytes()).ok()?;
        loop { match b.read(&mut buffer) { Ok(0) | Err(_) => break, Ok(n) => response.extend_from_slice(&buffer[..n]) } }
    } else {
        let mut b = tcp;
        b.write_all(request.as_bytes()).ok()?;
        loop { match b.read(&mut buffer) { Ok(0) | Err(_) => break, Ok(n) => response.extend_from_slice(&buffer[..n]) } }
    }
    let separator = response.windows(4).position(|w| w == b"\r\n\r\n")?;
    let start = String::from_utf8_lossy(&response[..separator]).to_ascii_lowercase();
    let body = response[separator + 4..].to_vec();
    if start.contains("transfer-encoding: chunked") { parse_parts(&body) } else { Some(body) }
}
/// Classifies one JSON-RPC `eth_call` answer. Ok(Some(hex)): a result (lowercase hex without 0x) · Ok(None): the call reverted ·
/// Err: anything else (an error that is not a revert, no result, a result that is not hex): unknown, never "no such name".
pub fn parse_eth_call(v: &Value) -> Result<Option<String>, &'static str> {
    if let Some(r) = v.get("result").filter(|r| !r.is_null()) {
        let h = r.as_str().and_then(|r| r.strip_prefix("0x")).ok_or(UNREADABLE)?;
        if h.len() % 2 != 0 || !h.bytes().all(|c| c.is_ascii_hexdigit()) { return Err(UNREADABLE); }
        return Ok(Some(h.to_ascii_lowercase()));
    }
    let e = &v["error"];
    let reverted = e["code"].as_i64() == Some(3) || e["message"].as_str().map(|m| m.to_lowercase().contains("revert")).unwrap_or(false);
    if reverted { Ok(None) } else { Err(UNREADABLE) }
}
/// Reads a contract from ONE endpoint (spends nothing). Same answers as `parse_eth_call`; Err also when the endpoint cannot be reached.
fn eth_read_one(rpc: &str, to: &str, data: &str) -> Result<Option<String>, &'static str> {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "eth_call", "params": [{ "to": to, "data": format!("0x{}", data) }, "latest"] }).to_string();
    let v: Value = send_json(rpc, &request, 8000).and_then(|g| serde_json::from_slice(&g).ok()).ok_or(UNREADABLE)?;
    parse_eth_call(&v)
}
/// Majority of the endpoints' answers: an answer counts only when MORE than half of ALL configured endpoints gave exactly that answer
/// (one endpoint: its answer; two: both must agree; three: two of three). Failed answers count against the majority. Otherwise "unreadable".
pub fn majority<T: PartialEq + Clone>(answers: &[Result<T, &'static str>]) -> Result<T, &'static str> {
    let n = answers.len();
    for a in answers.iter().flatten() {
        if answers.iter().filter(|b| b.as_ref().ok() == Some(a)).count() * 2 > n { return Ok(a.clone()); }
    }
    Err(UNREADABLE)
}
/// Runs the same read against every endpoint of a network (in parallel, so one hanging endpoint costs one timeout) and takes the majority.
fn ask_all<T: PartialEq + Clone + Send>(rpcs: &[String], read: impl Fn(&str) -> Result<T, &'static str> + Sync) -> Result<T, &'static str> {
    match rpcs.len() {
        0 => Err("bridge-off"),
        1 => majority(&[read(&rpcs[0])]),
        _ => {
            let answers: Vec<Result<T, &'static str>> = std::thread::scope(|s| {
                let read = &read;
                let handles: Vec<_> = rpcs.iter().map(|r| s.spawn(move || read(r))).collect();
                handles.into_iter().map(|h| h.join().unwrap_or(Err(UNREADABLE))).collect()
            });
            majority(&answers)
        }
    }
}
/// Reads a contract from all endpoints of a network; the majority answer (see `parse_eth_call` for its meaning).
fn eth_read(rpcs: &[String], to: &str, data: &str) -> Result<Option<String>, &'static str> {
    ask_all(rpcs, |r| eth_read_one(r, to, data))
}
/// A 32-byte word holding an address. Ok(Some(0x + 40 lowercase hex)) · Ok(None): zero (no address) · Err: not a 32-byte word, or its upper 12 bytes are set
pub fn word_address(w: &str) -> Result<Option<String>, &'static str> {
    if w.len() != 64 || !w.bytes().all(|c| c.is_ascii_hexdigit()) || !w[..24].bytes().all(|x| x == b'0') { return Err(UNREADABLE); }
    if w[24..].bytes().all(|x| x == b'0') { Ok(None) } else { Ok(Some(format!("0x{}", w[24..].to_ascii_lowercase()))) }
}
/// A 32-byte word holding a number (an expiry time in seconds). Larger than u64: u64::MAX. Err: not a 32-byte word.
pub fn word_u64(w: &str) -> Result<u64, &'static str> {
    if w.len() != 64 || !w.bytes().all(|c| c.is_ascii_hexdigit()) { return Err(UNREADABLE); }
    if !w[..48].bytes().all(|x| x == b'0') { return Ok(u64::MAX); }
    u64::from_str_radix(&w[48..], 16).map_err(|_| UNREADABLE)
}
/// Reads an address-valued function. `revert_is_none`: a revert means "nothing" (ERC-721 ownerOf of a token that does not exist, a resolver without
/// an address); otherwise a revert is unexpected (registries and the NameWrapper never revert on these reads) and counts as unreadable.
fn read_address_call(rpcs: &[String], to: &str, data: &str, revert_is_none: bool) -> Result<Option<String>, &'static str> {
    match eth_read(rpcs, to, data)? { Some(w) => word_address(&w), None if revert_is_none => Ok(None), None => Err(UNREADABLE) }
}
/// Outcome of checking whether a name belongs to a signer today
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// the name belongs to the signer (ENS-style: registry owner AND address record are the signer, and the name has not expired)
    Owner,
    /// the name exists but someone else holds it (or its address record points elsewhere)
    NotOwner,
    /// no such name, or no address record
    NoName,
    /// the name's registration has expired (ENS-style names only)
    Expired,
}
/// An ENS-style name system: registry (owner, resolver), base registrar (expiry) and, for ENS, the NameWrapper
pub struct EnsStyle { pub registry: &'static str, pub registrar: &'static str, pub wrapper: Option<&'static str>, pub root: &'static str }
pub const ENS: EnsStyle = EnsStyle { registry: ENS_REGISTRY, registrar: ENS_BASE_REGISTRAR, wrapper: Some(ENS_NAME_WRAPPER), root: "eth" };
pub const BASENAMES: EnsStyle = EnsStyle { registry: BASE_REGISTRY, registrar: BASE_REGISTRAR, wrapper: None, root: "base.eth" };
pub const KNS: EnsStyle = EnsStyle { registry: KAIA_REGISTRY, registrar: KAIA_REGISTRAR, wrapper: None, root: "klay" };
/// The label registered at the base registrar: the one right before the root ("a.b.eth" -> "b", "x.base.eth" -> "x"). A subname's expiry is its
/// registered parent's: when that expires, the parent can be registered again by someone else, who controls all names under it.
pub fn registrar_label<'a>(chain_name: &'a str, root: &str) -> Option<&'a str> {
    chain_name.strip_suffix(root)?.strip_suffix('.')?.rsplit('.').next().filter(|l| !l.is_empty())
}
/// Whether an expiry time (seconds) has passed. 0 (never registered at the registrar) counts as expired.
pub fn is_expired(expires: u64, now_secs: u64) -> bool { expires <= now_secs }
fn now_secs() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }
/// Checks an ENS-style name (`chain_name` in its on-chain spelling) for a signer: registry owner (through the NameWrapper if wrapped), expiry, address record.
/// A definite "no" is returned as soon as it is known; any unreadable step makes the whole answer unreadable.
pub fn ens_style_check(rpcs: &[String], system: &EnsStyle, chain_name: &str, signer: &str, now: u64) -> Result<Verdict, &'static str> {
    let node_ = hex::encode(ens_namehash(chain_name));
    let label = registrar_label(chain_name, system.root).ok_or("name")?;
    // 1) who holds the name: the registry owner; a wrapped name is held by the NameWrapper, whose ERC-1155 owner is the real holder (0 when the wrapped name expired)
    let mut owner = match read_address_call(rpcs, system.registry, &format!("{}{}", selector("owner(bytes32)"), node_), false)? { Some(o) => o, None => return Ok(Verdict::NoName) };
    if let Some(wrapper) = system.wrapper.filter(|w| w.eq_ignore_ascii_case(&owner)) {
        owner = match read_address_call(rpcs, wrapper, &format!("{}{}", selector("ownerOf(uint256)"), node_), false)? { Some(o) => o, None => return Ok(Verdict::NoName) };
    }
    if owner != signer { return Ok(Verdict::NotOwner); }
    // 2) expiry at the base registrar (the registry keeps an expired name's records until it is registered again, so only this tells)
    let expires = match eth_read(rpcs, system.registrar, &format!("{}{}", selector("nameExpires(uint256)"), hex::encode(keccak(label.as_bytes()))))? { Some(w) => word_u64(&w)?, None => return Err(UNREADABLE) };
    if is_expired(expires, now) { return Ok(Verdict::Expired); }
    // 3) the address record: registry -> resolver -> addr(bytes32)
    let resolver = match read_address_call(rpcs, system.registry, &format!("{}{}", selector("resolver(bytes32)"), node_), false)? { Some(r) => r, None => return Ok(Verdict::NoName) };
    Ok(match read_address_call(rpcs, &resolver, &format!("{}{}", selector("addr(bytes32)"), node_), true)? { None => Verdict::NoName, Some(a) if a == signer => Verdict::Owner, Some(_) => Verdict::NotOwner })
}
/// Ethereum address a .eth name points to (0x + 40 lowercase hex): its address record only (for the test tool; binding uses `check_owner`).
/// Ok(None): no such name or no address set · Err: unreadable (network error or malformed reply; the binding is NOT dropped in this case)
pub fn ens_address(rpcs: &[String], name_: &str) -> Result<Option<String>, &'static str> {
    ens_like_address(rpcs, ENS_REGISTRY, name_)
}
/// address a .base.eth name points to (read from Base)
pub fn base_address(rpcs: &[String], name_: &str) -> Result<Option<String>, &'static str> {
    ens_like_address(rpcs, BASE_REGISTRY, name_)
}
/// address a .kaia name points to (read from Kaia; queried on chain with the .klay spelling)
pub fn kaia_address(rpcs: &[String], name_: &str) -> Result<Option<String>, &'static str> {
    ens_like_address(rpcs, KAIA_REGISTRY, &kaia_chain_name(name_))
}
/// .kaia name -> its on-chain spelling under the .klay root
pub fn kaia_chain_name(name_: &str) -> String { format!("{}.klay", name_.strip_suffix(".kaia").unwrap_or(name_)) }
/// A name's address from an ENS-style registry: the registry gives the resolver, the resolver gives the address.
pub fn ens_like_address(rpcs: &[String], registry: &str, name_: &str) -> Result<Option<String>, &'static str> {
    let node_ = hex::encode(ens_namehash(name_));
    let resolver = match read_address_call(rpcs, registry, &format!("{}{}", selector("resolver(bytes32)"), node_), false)? { Some(c) => c, None => return Ok(None) };
    read_address_call(rpcs, &resolver, &format!("{}{}", selector("addr(bytes32)"), node_), true)
}

// ---------------------------------------------------------------- Unstoppable Domains names (.polygon, .crypto, .x, .nft, .wallet ...)
/// Suffixes reserved for other name systems: these are never sent to the UD reader (they have, or will get, their own reader).
const RESERVED_SUFFIXES: [&str; 11] = ["eth", "jj", "nim", "sol", "near", "btc", "ton", "lens", "base", "kaia", "klay"];
/// Text that may be a UD name: lowercase letters, digits, hyphen; at least two labels; at most 100 characters; suffix not reserved.
/// No suffix list is kept (UD sells hundreds of suffixes, a list would go stale): the registry tells whether the name exists.
pub fn is_ud_name(name_: &str) -> bool {
    let parts: Vec<&str> = name_.split('.').collect();
    name_.len() <= 100 && parts.len() >= 2 && !RESERVED_SUFFIXES.contains(parts.last().unwrap_or(&"")) && parts_ok(&parts)
}
/// Owner of a UD name (0x + 40 lowercase hex). Order as in the UD docs: Polygon first, then Ethereum (new registry, then the legacy .crypto registry).
/// For a name moved to Polygon, the Ethereum owner is the bridge contract; asking Polygon first finds the real owner.
/// Ok(None): no such name (the ERC-721 reverts, or answers zero) · Err: unreadable (network error, malformed reply; the binding is NOT dropped in this case).
/// Without Ethereum endpoints only Polygon is checked.
pub fn ud_owner(polygon_rpcs: &[String], eth_rpcs: &[String], name_: &str) -> Result<Option<String>, &'static str> {
    if polygon_rpcs.is_empty() { return Err("bridge-off"); }
    let data = format!("{}{}", selector("ownerOf(uint256)"), hex::encode(ens_namehash(name_)));
    if let Some(a) = read_address_call(polygon_rpcs, UD_POLYGON, &data, true)? { return Ok(Some(a)); }
    if !eth_rpcs.is_empty() {
        if let Some(a) = read_address_call(eth_rpcs, UD_ETHEREUM, &data, true)? { return Ok(Some(a)); }
        if name_.ends_with(".crypto") { return read_address_call(eth_rpcs, UD_ETHEREUM_OLD, &data, true); }
    }
    Ok(None)
}

// ---------------------------------------------------------------- .sol names (Solana Name Service)
/// Name program and the .sol root account (Solana mainnet). Source: SNS's own library `sns-sdk`, `constants.ts`
/// (NAME_PROGRAM_ID, ROOT_DOMAIN_ACCOUNT, HASH_PREFIX); verified against the official source and the live network.
pub const SOL_NAME_PROGRAM: &str = "namesLPneVptA9Z5rqUDD9tMTWEJwofgaYwp8cawRkX";
pub const SOL_ROOT: &str = "58PwtjSDuFHuUkYjH9BYnnQKHfwo9reZhC2zMJv9JPkx";
const SOL_PREFIX: &str = "SPL Name Service";
const B58: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
/// Solana address encoding (base58)
pub fn b58_encode(v: &[u8]) -> String {
    let zero = v.iter().take_while(|b| **b == 0).count();
    let mut digits: Vec<u8> = Vec::new();
    for &b in v {
        let mut in_hand = b as u32;
        for d in digits.iter_mut() { in_hand += (*d as u32) << 8; *d = (in_hand % 58) as u8; in_hand /= 58; }
        while in_hand > 0 { digits.push((in_hand % 58) as u8); in_hand /= 58; }
    }
    let mut s = "1".repeat(zero);
    s.extend(digits.iter().rev().map(|d| B58[*d as usize] as char));
    s
}
pub fn b58_decode(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() || s.len() > 90 { return None; }
    let zero = s.bytes().take_while(|b| *b == b'1').count();
    let mut byte: Vec<u8> = Vec::new();
    for c in s.bytes() {
        let mut in_hand = B58.iter().position(|x| *x == c)? as u32;
        for b in byte.iter_mut() { in_hand += (*b as u32) * 58; *b = (in_hand & 0xff) as u8; in_hand >>= 8; }
        while in_hand > 0 { byte.push((in_hand & 0xff) as u8); in_hand >>= 8; }
    }
    let mut o = vec![0u8; zero];
    o.extend(byte.iter().rev());
    Some(o)
}
fn sol_key(s: &str) -> Option<[u8; 32]> {
    b58_decode(s)?.try_into().ok()
}
/// Accepted .sol name: one label + .sol (no subdomains for now); lowercase letters, digits, hyphen
pub fn is_sol_name(name_: &str) -> bool {
    let parts: Vec<&str> = name_.split('.').collect();
    name_.len() <= 100 && parts.len() == 2 && parts[1] == "sol" && parts_ok(&parts)
}
/// Solana "program derived address": seeds + bump counter + program + fixed text are hashed; the first result NOT on the curve is taken
fn sol_program_address(seeds: &[&[u8]], program: &[u8; 32]) -> Option<[u8; 32]> {
    for counter in (0..=255u8).rev() {
        let mut h = Sha256::new();
        for t in seeds { h.update(t); }
        h.update([counter]);
        h.update(program);
        h.update(b"ProgramDerivedAddress");
        let o: [u8; 32] = h.finalize().into();
        if VerifyingKey::from_bytes(&o).is_err() { return Some(o); }
    }
    None
}
/// Registry account of a .sol name (base58): hash("SPL Name Service" + name), no class (32 zeros), parent = .sol root
pub fn sol_name_account(name_: &str) -> Option<String> {
    let name = name_.strip_suffix(".sol")?;
    let hash_: [u8; 32] = Sha256::digest(format!("{}{}", SOL_PREFIX, name).as_bytes()).into();
    let (program, root) = (sol_key(SOL_NAME_PROGRAM)?, sol_key(SOL_ROOT)?);
    Some(b58_encode(&sol_program_address(&[&hash_, &[0u8; 32], &root], &program)?))
}
/// Owner in a `getAccountInfo` answer for a .sol name account. Registry account header: parent (32 bytes), owner (32), class (32).
/// Ok(None): the account does not exist (no such name) · Err: anything unexpected (no result, not owned by the name program, short or foreign data):
/// unknown, never "no such name".
pub fn sol_record_owner(v: &Value) -> Result<Option<String>, &'static str> {
    let result = v.get("result").filter(|r| r.is_object()).ok_or(UNREADABLE)?;
    let value = result.get("value").ok_or(UNREADABLE)?;
    if value.is_null() { return Ok(None); }
    if value["owner"].as_str() != Some(SOL_NAME_PROGRAM) || value["data"][1].as_str() != Some("base64") { return Err(UNREADABLE); }
    let data = base64_decode(value["data"][0].as_str().ok_or(UNREADABLE)?);
    let root = sol_key(SOL_ROOT).ok_or(UNREADABLE)?;
    if data.len() < 96 || data[..32] != root[..] { return Err(UNREADABLE); }
    Ok(Some(b58_encode(&data[32..64])))
}
/// Owner of a .sol name (Solana address, base58), majority of the configured endpoints.
/// Ok(None): no such name · Err: unreadable (the binding is NOT dropped in this case).
/// For a tokenized name (held as an NFT) the recorded owner is the token program; the real owner is not read here, so such a name cannot be bound.
pub fn sol_owner(rpcs: &[String], name_: &str) -> Result<Option<String>, &'static str> {
    let account = sol_name_account(name_).ok_or("name")?;
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "getAccountInfo", "params": [account, { "encoding": "base64" }] }).to_string();
    ask_all(rpcs, |rpc| {
        let v: Value = send_json(rpc, &request, 8000).and_then(|g| serde_json::from_slice(&g).ok()).ok_or(UNREADABLE)?;
        sol_record_owner(&v)
    })
}
/// Whether a Solana wallet "sign message" signature (ed25519 over the text bytes; signature as 128 hex chars) belongs to this address
pub fn sol_sig_valid(address: &str, message: &str, sig_hex: &str) -> bool {
    let verify_ = || -> Option<bool> {
        let key = VerifyingKey::from_bytes(&sol_key(address)?).ok()?;
        let sig: [u8; 64] = hex::decode(sig_hex.strip_prefix("0x").unwrap_or(sig_hex)).ok()?.try_into().ok()?;
        Some(key.verify_strict(message.as_bytes(), &Signature::from_bytes(&sig)).is_ok())      // strict: refuses weak (small-order) keys and R
    };
    verify_().unwrap_or(false)
}
/// (for tests) Solana address of a secret seed
pub fn sol_address(secret_hex: &str) -> Option<String> {
    let t: [u8; 32] = hex::decode(secret_hex).ok()?.try_into().ok()?;
    Some(b58_encode(&SigningKey::from_bytes(&t).verifying_key().to_bytes()))
}
/// (for tests) signs a message the way a Solana wallet does: 128 hex chars
pub fn sol_sign(secret_hex: &str, message: &str) -> Option<String> {
    let t: [u8; 32] = hex::decode(secret_hex).ok()?.try_into().ok()?;
    Some(hex::encode(SigningKey::from_bytes(&t).sign(message.as_bytes()).to_bytes()))
}

// ---------------------------------------------------------------- which names, whose
// Deliberately absent: names that will live natively on the JJ network are not bridged from their old contract
// (that would only move them from one pocket to the other). The bridge is only for names on OTHER networks.
/// Names the bridge recognizes: .eth (ENS), .base.eth (Basenames), .kaia (Kaia Name Service), .sol (Solana Name Service) and Unstoppable Domains names
pub fn is_bridge_name(name_: &str) -> bool {
    is_eth_name(name_) || is_base_name(name_) || is_kaia_name(name_) || is_sol_name(name_) || is_ud_name(name_)
}
/// The bridge's read endpoints, several per network allowed (`--eth-rpc a,b,c`). A network with none counts as off; the node never queries it.
/// `eth_rpc`: Ethereum (.eth names; UD names held on Ethereum) · `polygon_rpc`: Polygon (UD names)
/// `base_rpc`: Base (.base.eth names) · `kaia_rpc`: Kaia (.kaia names) · `sol_rpc`: Solana (.sol names)
#[derive(Clone, Default)]
pub struct BridgeConfig { pub eth_rpc: Vec<String>, pub polygon_rpc: Vec<String>, pub base_rpc: Vec<String>, pub kaia_rpc: Vec<String>, pub sol_rpc: Vec<String> }
impl BridgeConfig {
    pub fn open_(&self) -> bool { [&self.eth_rpc, &self.polygon_rpc, &self.base_rpc, &self.kaia_rpc, &self.sol_rpc].iter().any(|l| !l.is_empty()) }
    /// Startup warnings: a network read through a single endpoint trusts that endpoint alone (it can lie or be down).
    pub fn warnings(&self) -> Vec<String> {
        [("eth-rpc", &self.eth_rpc), ("polygon-rpc", &self.polygon_rpc), ("base-rpc", &self.base_rpc), ("kaia-rpc", &self.kaia_rpc), ("sol-rpc", &self.sol_rpc)].iter()
            .filter(|(_, l)| l.len() == 1)
            .map(|(o, _)| format!("WARNING name bridge: --{} has a single endpoint; this node trusts it alone for those names (a lying or broken endpoint decides). Give several, comma-separated: a result counts when most of them agree.", o))
            .collect()
    }
}
/// Parses an endpoint option value: comma-separated http:// or https:// URLs (others are ignored), duplicates removed, order kept.
pub fn endpoints(value: &str) -> Vec<String> {
    let mut o: Vec<String> = Vec::new();
    for u in value.split(',').map(str::trim).filter(|u| u.starts_with("http://") || u.starts_with("https://")) {
        if !o.iter().any(|x| x == u) { o.push(u.to_string()); }
    }
    o
}
/// Whether the name belongs to this signer today (see `Verdict`).
/// Err("bridge-off") no read endpoint given for that network · Err("unreadable") network error, malformed reply or endpoints disagree
/// (the binding is NOT dropped in this case) · Err("name") not a bridge name.
pub fn check_owner(config: &BridgeConfig, name_: &str, signer: &str) -> Result<Verdict, &'static str> {
    let simple = |owner: Option<String>| match owner { None => Verdict::NoName, Some(s) if s == signer => Verdict::Owner, Some(_) => Verdict::NotOwner };
    let need = |l: &Vec<String>| if l.is_empty() { Err("bridge-off") } else { Ok(()) };
    if is_base_name(name_) { need(&config.base_rpc)?; ens_style_check(&config.base_rpc, &BASENAMES, name_, signer, now_secs()) }
    else if is_eth_name(name_) { need(&config.eth_rpc)?; ens_style_check(&config.eth_rpc, &ENS, name_, signer, now_secs()) }
    else if is_sol_name(name_) { need(&config.sol_rpc)?; Ok(simple(sol_owner(&config.sol_rpc, name_)?)) }
    else if is_kaia_name(name_) { need(&config.kaia_rpc)?; ens_style_check(&config.kaia_rpc, &KNS, &kaia_chain_name(name_), signer, now_secs()) }
    else if is_ud_name(name_) { need(&config.polygon_rpc)?; Ok(simple(ud_owner(&config.polygon_rpc, &config.eth_rpc, name_)?)) }
    else { Err("name") }
}

// ---------------------------------------------------------------- binding freshness and state (node service data, not consensus)
/// Default largest age of a NEW binding record: 0 = off. An age limit would make nodes disagree (a node that has held a binding for months keeps it,
/// a node joining later refuses it) and would force honest owners to re-sign. Replays are stopped by shared signed tombstones instead (see below).
/// The node option --bind-max-age D (days) can still turn a limit on.
pub const BIND_MAX_AGE_MS: i64 = 0;
/// A record may be dated at most this far in the future (a future-dated record must not lock out later changes).
pub const BIND_FUTURE_MS: i64 = 600_000;
/// Consecutive failed re-checks after which a binding is suspended (with the default 600 s re-check interval about one hour).
pub const BIND_FAIL_LIMIT: u32 = 6;
/// Whether a binding record with signed time `time_` may replace what the node holds for that name.
/// `current`: time of the binding held now · `tombstone`: the latest tombstone covering this record (local automatic drop, signed owner tombstone
/// for the name, or signed JJ tombstone for the name and this record's JJ address; the caller takes the largest).
/// `clock`: Some((now, max_age_ms)) for records arriving now (from a wallet or a peer); None when reloading the node's own file (no clock checks).
/// Errors: "time" (dated in the future) · "old-version" (not newer than the binding held) · "tombstone" (not newer than the last removal) · "too-old".
pub fn bind_fresh(time_: i64, current: Option<i64>, tombstone: Option<i64>, clock: Option<(i64, i64)>) -> Result<(), &'static str> {
    if let Some((now, _)) = clock { if time_ > now + BIND_FUTURE_MS { return Err("time"); } }
    if current.map(|c| c >= time_).unwrap_or(false) { return Err("old-version"); }
    if tombstone.map(|t| t >= time_).unwrap_or(false) { return Err("tombstone"); }
    if let Some((now, max_age)) = clock { if max_age > 0 && time_ < now - max_age { return Err("too-old"); } }
    Ok(())
}
/// State of a held binding from its count of consecutive failed re-checks
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindState {
    /// the last check read the owner and it matched
    Verified,
    /// the last check(s) could not read the network, an earlier one since the node's start did; still resolved and shown
    Unverified,
    /// read from this node's disk and not verified since its start: not resolved, sends refused, record kept; Verified when a read succeeds
    Unchecked,
    /// `limit` checks in a row failed: not resolved, sends refused, record kept; back to Verified when a read succeeds
    Suspended,
}
pub fn bind_state(failures: u32, limit: u32) -> BindState {
    if failures == 0 { BindState::Verified } else if failures < limit.max(1) { BindState::Unverified } else { BindState::Suspended }
}
impl BindState {
    /// code used in the node's JSON answers
    pub fn code(&self) -> &'static str { match self { BindState::Verified => "dogrulandi", BindState::Unverified => "dogrulanamiyor", BindState::Unchecked => "denetlenmedi", BindState::Suspended => "askida" } }
}

// ---------------------------------------------------------------- signed tombstones (removal of a binding; node service data, not consensus)
// A tombstone says "bindings for this name with a time up to T are invalid". It is stored in hizmet.jsonl and spread exactly like binding
// records (broadcast POST /unbind, peers poll GET /bind-tombs, a node joining later receives them with the bindings). Per key, tombstones only move
// forward: an older one never replaces a newer one. A binding record is accepted only if its time is newer than every tombstone that covers it.
// WHO MAY CREATE ONE (forging one must not drop someone else's binding):
//  1) the name's CURRENT external owner: signs unbind_text(name, T) with the same wallet scheme as the bind (EIP-191 / Solana ed25519 with `imzalayan`).
//     Every node that receives it verifies on the external network, at acceptance, that the signer holds the name now (check_owner == Owner:
//     registry owner + address record + not expired). Covers every binding of the name up to T, whatever JJ address it points to. Key: the name.
//     That owner could rebind or re-point the name anyway, so this gives them nothing new over other people's bindings; an old owner's tombstone
//     presented after a transfer fails the owner check. T may be at most BIND_FUTURE_MS ahead (it can delay a later owner by at most that long).
//     Unverifiable (network down, malformed reply, endpoints disagree) = unknown: the node keeps it PENDING, does not apply or spread it, and retries.
//  2) the JJ address a binding points to: signs unbind_text_jj(name, jj1, T) with its JJ key and attaches the binding record it removes (`bag`:
//     same name, pointing to that JJ address, time <= T). It is SCOPED: it covers only bindings of that name that point to that same JJ address
//     (key: "name|address"), so a JJ key holder can refuse to be the target of a name (its own binding) but never drop or block a binding that
//     points elsewhere. (An unscoped JJ form would let a former target, or anyone who signs a record for a name pointing at itself, wipe the owner's
//     current binding to another address.) Acceptance also needs the attached record to be genuine NOW: either the node holds exactly that binding
//     (already verified), or the record's signer is verified as the name's current owner on the external network (unreadable -> pending).
//     Without that rule anyone could mint unlimited JJ keys and flood every node with tombstones for arbitrary names; with it, a tombstone
//     exists only for a binding a real owner actually made to that JJ address.
// The node's own automatic drop (a definite "no" on re-check) stays a LOCAL tombstone: it is not signed, not spread; every peer re-verifies itself.
/// Text the name's external owner signs to remove its bindings up to `time_`
pub fn unbind_text(name_: &str, time_: i64) -> String {
    format!("JJ bag-sil\nisim: {}\nzaman: {}", name_, time_)
}
/// Text the bound JJ address signs (JJ key, ed25519 over these bytes) to remove the bindings of `name_` that point to it, up to `time_`
pub fn unbind_text_jj(name_: &str, jj1: &str, time_: i64) -> String {
    format!("JJ bag-sil\nisim: {}\nadres: {}\nzaman: {}", name_, jj1, time_)
}
/// Who signed a tombstone: the external owner (Ethereum-style 0x address or Solana base58; must be verified as the current owner on the external
/// network before the tombstone is applied) or a JJ address (88 hex; already verified by its signature, scoped to bindings pointing to it)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TombBy {
    /// signer: the external owner's address (must be the current owner)
    Owner(String),
    /// address: the JJ address that signed (88 hex) · bind_signer, bind_time: the attached binding record's external signer and time
    Jj { address: String, bind_signer: String, bind_time: i64 },
}
pub struct Tomb { pub name_: String, pub time_: i64, pub by: TombBy }
impl Tomb {
    /// storage key: the name (owner tombstone) or "name|JJ address" (JJ tombstone)
    pub fn key(&self) -> String { match &self.by { TombBy::Owner(_) => self.name_.clone(), TombBy::Jj { address, .. } => tomb_key_jj(&self.name_, address) } }
    /// whether this tombstone covers a binding of its name with this time pointing to this JJ address
    pub fn covers(&self, bind_time: i64, bind_address: &str) -> bool {
        bind_time <= self.time_ && match &self.by { TombBy::Owner(_) => true, TombBy::Jj { address, .. } => address == bind_address }
    }
}
pub fn tomb_key_jj(name_: &str, address: &str) -> String { format!("{}|{}", name_, address) }
/// Decodes a tombstone record and checks its signature. Owner form: { isim, zaman, imza [, imzalayan for .sol] }.
/// JJ form: { isim, adres: "jj1...", zaman, imza (JJ key), bag: the binding record it removes }. Whether an Owner signer (or, JJ form, the attached
/// record's signer) holds the name now is checked SEPARATELY (`check_owner`).
pub fn tomb_decode(log: &Value) -> Result<Tomb, &'static str> {
    let name_ = log["isim"].as_str().filter(|i| is_bridge_name(i)).ok_or("name")?;
    let time_ = log["zaman"].as_f64().filter(|z| z.fract() == 0.0 && *z > 0.0 && *z < 9e15).ok_or("time")? as i64;
    let sig = log["imza"].as_str().unwrap_or("");
    let by = if let Some(jj1) = log.get("adres").filter(|a| !a.is_null()) {
        let jj1 = jj1.as_str().ok_or("address")?;
        let address = read_address(jj1).ok_or("address")?;
        if !crate::chain::sig_valid(&address, sig, unbind_text_jj(name_, jj1, time_).as_bytes()) { return Err("sig"); }
        let b = bind_decode(&log["bag"]).map_err(|_| "bind")?;
        if b.name_ != name_ || b.address != address || b.time_ > time_ { return Err("bind"); }
        TombBy::Jj { address, bind_signer: b.signer, bind_time: b.time_ }
    } else {
        let text = unbind_text(name_, time_);
        TombBy::Owner(if is_sol_name(name_) {
            let a = log["imzalayan"].as_str().filter(|a| sol_sig_valid(a, &text, sig)).ok_or("sig")?;
            b58_encode(&sol_key(a).ok_or("sig")?)
        } else { eth_signer(&text, sig).ok_or("sig")? })
    };
    Ok(Tomb { name_: name_.to_string(), time_, by })
}
/// Whether a tombstone with time `time_` may be stored under its key. `current`: time of the tombstone held under that key (forward only).
/// `now`: Some for tombstones arriving now (not more than BIND_FUTURE_MS ahead); None when reloading the node's own file.
/// Errors: "time" (dated in the future) · "old-version" (not newer than the one held).
pub fn tomb_fresh(time_: i64, current: Option<i64>, now: Option<i64>) -> Result<(), &'static str> {
    if let Some(now) = now { if time_ > now + BIND_FUTURE_MS { return Err("time"); } }
    if current.map(|c| c >= time_).unwrap_or(false) { return Err("old-version"); }
    Ok(())
}

// ---------------------------------------------------------------- binding record
/// Text signed by the name owner. Shown as-is in the wallet dialog.
pub fn bind_text(name_: &str, jj1: &str, time_: i64) -> String {
    format!("JJ baglama\nisim: {}\nadres: {}\nzaman: {}", name_, jj1, time_)
}
pub struct Bind { pub name_: String, pub address: String, pub time_: i64, pub signer: String }
/// Decodes a binding record ({ isim, adres: "jj1...", zaman, imza }) and finds the signer's Ethereum address.
/// For a .sol name the record also has `imzalayan` (Solana address); the signature is checked against it (ed25519 cannot recover the address).
/// Whether the signer owns the name is checked SEPARATELY (`check_owner`).
pub fn bind_decode(log: &Value) -> Result<Bind, &'static str> {
    let name_ = log["isim"].as_str().filter(|i| is_bridge_name(i)).ok_or("name")?;
    let jj1 = log["adres"].as_str().ok_or("address")?;
    let address = read_address(jj1).ok_or("address")?;
    let time_ = log["zaman"].as_f64().filter(|z| z.fract() == 0.0 && *z > 0.0 && *z < 9e15).ok_or("time")? as i64;
    let (text, sig) = (bind_text(name_, jj1, time_), log["imza"].as_str().unwrap_or(""));
    let signer = if is_sol_name(name_) {
        let a = log["imzalayan"].as_str().filter(|a| sol_sig_valid(a, &text, sig)).ok_or("sig")?;
        b58_encode(&sol_key(a).ok_or("sig")?)
    } else { eth_signer(&text, sig).ok_or("sig")? };
    Ok(Bind { name_: name_.to_string(), address, time_, signer })
}

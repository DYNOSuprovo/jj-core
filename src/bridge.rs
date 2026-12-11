//! NAME BRIDGE: binds a name from another network to a JJ address. Networks: Ethereum (.eth, ENS), Base (.base.eth, Basenames), Kaia (.kaia, Kaia Name Service),
//! Unstoppable Domains (Polygon and Ethereum) and Solana (.sol, Solana Name Service).
//! A Solana wallet signs differently (ed25519, the address cannot be recovered from the signature): the record also carries the signer address and the signature is checked against it.
//! Scheme (same pattern as the mailbox signature):
//!   1) the name owner signs this text with their own wallet: "JJ baglama / isim / adres / zaman" (the wallet's "sign message" dialog, EIP-191);
//!   2) the node recovers the signer address from the signature and reads the name's CURRENT address from Ethereum; if they match, the binding is valid;
//!   3) if the name changes hands the binding drops (the owner is re-read periodically).
//! Nothing is written to the chain, no Ethereum gas is paid, no money moves. The same signature method works for every name system
//! with Ethereum-style addresses; only the "read the name's address" part is written separately for each.
use crate::services::{read_address, base64_decode};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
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
pub fn eth_signer(message: &str, sig_hex: &str) -> Option<String> {
    let b = hex::decode(sig_hex.strip_prefix("0x").unwrap_or(sig_hex)).ok()?;
    if b.len() != 65 { return None; }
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
fn send_json(url: &str, body: &str, duration_ms: u64) -> Option<Vec<u8>> {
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
/// Reads a contract (spends nothing). Ok(Some(hex)): response · Ok(None): the contract reverted · Err: network unreachable
fn eth_read(rpc: &str, to: &str, data: &str) -> Result<Option<String>, &'static str> {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "eth_call", "params": [{ "to": to, "data": format!("0x{}", data) }, "latest"] }).to_string();
    let v: Value = send_json(rpc, &request, 8000).and_then(|g| serde_json::from_slice(&g).ok()).ok_or("unreadable")?;
    let rejected_it = v["error"]["code"].as_i64() == Some(3) || v["error"]["message"].as_str().map(|m| m.to_lowercase().contains("revert")).unwrap_or(false);
    match v["result"].as_str() { Some(r) => Ok(Some(r.strip_prefix("0x").unwrap_or(r).to_string())), None if rejected_it => Ok(None), None => Err("unreadable") }
}
/// Ethereum address a .eth name points to (0x + 40 lowercase hex).
/// Ok(None): no such name or no address set · Err: Ethereum unreadable (network error; the binding is NOT dropped in this case)
pub fn ens_address(rpc: &str, name_: &str) -> Result<Option<String>, &'static str> {
    ens_like_address(rpc, ENS_REGISTRY, name_)
}
/// address a .base.eth name points to (read from Base)
pub fn base_address(rpc: &str, name_: &str) -> Result<Option<String>, &'static str> {
    ens_like_address(rpc, BASE_REGISTRY, name_)
}
/// address a .kaia name points to (read from Kaia; queried on chain with the .klay spelling)
pub fn kaia_address(rpc: &str, name_: &str) -> Result<Option<String>, &'static str> {
    ens_like_address(rpc, KAIA_REGISTRY, &format!("{}.klay", name_.strip_suffix(".kaia").unwrap_or(name_)))
}
/// A name's address from an ENS-style registry: the registry gives the resolver, the resolver gives the address.
pub fn ens_like_address(rpc: &str, log: &str, name_: &str) -> Result<Option<String>, &'static str> {
    let node_ = hex::encode(ens_namehash(name_));
    let address_get = |response: Option<String>| response.filter(|c| c.len() == 64 && c[..24].bytes().all(|x| x == b'0') && c[24..].bytes().any(|x| x != b'0')).map(|c| format!("0x{}", c[24..].to_lowercase()));
    let resolver = match address_get(eth_read(rpc, log, &format!("{}{}", selector("resolver(bytes32)"), node_))?) { Some(c) => c, None => return Ok(None) };
    Ok(address_get(eth_read(rpc, &resolver, &format!("{}{}", selector("addr(bytes32)"), node_))?))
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
/// Ok(None): no such name · Err: network unreadable (the binding is NOT dropped in this case). Without `eth_rpc` only Polygon is checked.
pub fn ud_owner(polygon_rpc: &str, eth_rpc: Option<&str>, name_: &str) -> Result<Option<String>, &'static str> {
    let data = format!("{}{}", selector("ownerOf(uint256)"), hex::encode(ens_namehash(name_)));
    let address_get = |response: Option<String>| response.filter(|c| c.len() == 64 && c[..24].bytes().all(|x| x == b'0') && c[24..].bytes().any(|x| x != b'0')).map(|c| format!("0x{}", c[24..].to_lowercase()));
    if let Some(a) = address_get(eth_read(polygon_rpc, UD_POLYGON, &data)?) { return Ok(Some(a)); }
    if let Some(rpc) = eth_rpc {
        if let Some(a) = address_get(eth_read(rpc, UD_ETHEREUM, &data)?) { return Ok(Some(a)); }
        if name_.ends_with(".crypto") { return Ok(address_get(eth_read(rpc, UD_ETHEREUM_OLD, &data)?)); }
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
/// Owner of a .sol name (Solana address, base58). Registry account header: parent (32 bytes), owner (32), class (32).
/// Ok(None): no such name · Err: Solana unreadable (the binding is NOT dropped in this case).
/// For a tokenized name (held as an NFT) the recorded owner is the token program; the real owner is not read here, so such a name cannot be bound.
pub fn sol_owner(rpc: &str, name_: &str) -> Result<Option<String>, &'static str> {
    let account = sol_name_account(name_).ok_or("name")?;
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "getAccountInfo", "params": [account, { "encoding": "base64" }] }).to_string();
    let v: Value = send_json(rpc, &request, 8000).and_then(|g| serde_json::from_slice(&g).ok()).ok_or("unreadable")?;
    let result = v.get("result").filter(|r| r.is_object()).ok_or("unreadable")?;
    let value = &result["value"];
    if value.is_null() { return Ok(None); }
    if value["owner"].as_str() != Some(SOL_NAME_PROGRAM) { return Ok(None); }
    let data = base64_decode(value["data"][0].as_str().unwrap_or(""));
    if data.len() < 96 || Some(&data[..32]) != sol_key(SOL_ROOT).as_ref().map(|k| &k[..]) { return Ok(None); }
    Ok(Some(b58_encode(&data[32..64])))
}
/// Whether a Solana wallet "sign message" signature (ed25519 over the text bytes; signature as 128 hex chars) belongs to this address
pub fn sol_sig_valid(address: &str, message: &str, sig_hex: &str) -> bool {
    let verify_ = || -> Option<bool> {
        let key = VerifyingKey::from_bytes(&sol_key(address)?).ok()?;
        let sig: [u8; 64] = hex::decode(sig_hex.strip_prefix("0x").unwrap_or(sig_hex)).ok()?.try_into().ok()?;
        Some(key.verify(message.as_bytes(), &Signature::from_bytes(&sig)).is_ok())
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
/// The bridge's read endpoints. A network that is not given counts as off; the node never queries it.
/// `eth_rpc`: Ethereum (.eth names; UD names held on Ethereum) · `polygon_rpc`: Polygon (UD names)
/// `base_rpc`: Base (.base.eth names) · `kaia_rpc`: Kaia (.kaia names) · `sol_rpc`: Solana (.sol names)
#[derive(Clone, Default)]
pub struct BridgeConfig { pub eth_rpc: Option<String>, pub polygon_rpc: Option<String>, pub base_rpc: Option<String>, pub kaia_rpc: Option<String>, pub sol_rpc: Option<String> }
impl BridgeConfig {
    pub fn open_(&self) -> bool { self.eth_rpc.is_some() || self.polygon_rpc.is_some() || self.base_rpc.is_some() || self.kaia_rpc.is_some() || self.sol_rpc.is_some() }
}
/// Whether the name belongs to this address today. Ok(Some(true)) yes · Ok(Some(false)) someone else's · Ok(None) no such name
/// Err("bridge-off") no read endpoint given for that network · Err("unreadable") network error (the binding is NOT dropped in this case)
pub fn is_owner(config: &BridgeConfig, name_: &str, address: &str) -> Result<Option<bool>, &'static str> {
    if is_base_name(name_) { Ok(base_address(config.base_rpc.as_deref().ok_or("bridge-off")?, name_)?.map(|s| s == address)) }
    else if is_eth_name(name_) { Ok(ens_address(config.eth_rpc.as_deref().ok_or("bridge-off")?, name_)?.map(|s| s == address)) }
    else if is_sol_name(name_) { Ok(sol_owner(config.sol_rpc.as_deref().ok_or("bridge-off")?, name_)?.map(|s| s == address)) }
    else if is_kaia_name(name_) { Ok(kaia_address(config.kaia_rpc.as_deref().ok_or("bridge-off")?, name_)?.map(|s| s == address)) }
    else if is_ud_name(name_) { Ok(ud_owner(config.polygon_rpc.as_deref().ok_or("bridge-off")?, config.eth_rpc.as_deref(), name_)?.map(|s| s == address)) }
    else { Err("name") }
}

// ---------------------------------------------------------------- binding record
/// Text signed by the name owner. Shown as-is in the wallet dialog.
pub fn bind_text(name_: &str, jj1: &str, time_: i64) -> String {
    format!("JJ baglama\nisim: {}\nadres: {}\nzaman: {}", name_, jj1, time_)
}
pub struct Bind { pub name_: String, pub address: String, pub time_: i64, pub signer: String }
/// Decodes a binding record ({ isim, adres: "jj1...", zaman, imza }) and finds the signer's Ethereum address.
/// For a .sol name the record also has `imzalayan` (Solana address); the signature is checked against it (ed25519 cannot recover the address).
/// Whether the signer owns the name is checked SEPARATELY (`is_owner`).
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

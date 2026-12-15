//! Signatures made with `ssh-keygen -Y sign` (format: PROTOCOL.sshsig in the OpenSSH source), Ed25519 keys only. Used for signed
//! checkpoints (join.rs), so that a maintainer needs no tool of ours to sign and anyone can check the same file with ssh-keygen.
use crate::services::{base64_decode, base64_encode};
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256, Sha512};

pub const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
pub const END: &str = "-----END SSH SIGNATURE-----";
const MAGIC: &[u8] = b"SSHSIG";
const KIND: &[u8] = b"ssh-ed25519";

/// strict: what does not encode back to the same text is not base64 (the decoder of services.rs skips unknown characters)
fn base64(text: &str) -> Option<Vec<u8>> { let b = base64_decode(text); (!b.is_empty() && base64_encode(&b) == text).then_some(b) }
/// the next length-prefixed field of an SSH blob
fn field<'a>(b: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let v = b.get(4..4usize.checked_add(n)?)?;
    *b = &b[4 + n..];
    Some(v)
}
/// `ssh-ed25519` and 32 (a key) or 64 (a signature) bytes, and nothing after them
fn ed25519<const N: usize>(mut b: &[u8]) -> Option<[u8; N]> {
    if field(&mut b)? != KIND { return None; }
    let v = field(&mut b)?.try_into().ok()?;
    b.is_empty().then_some(v)
}
/// The key of a public key line as in a .pub file: `ssh-ed25519 <base64> [comment]`. None for any other kind of key.
pub fn public_key(line: &str) -> Option<[u8; 32]> {
    let mut w = line.split_whitespace();
    if w.next()?.as_bytes() != KIND { return None; }
    ed25519(&base64(w.next()?)?)
}
/// Why a signature does not count
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// damaged, or another kind of signature
    Broken,
    /// made with this key, which is not among those asked for
    OtherKey([u8; 32]),
    /// made for this namespace
    OtherPurpose(String),
    /// the text or the signature was changed
    Changed,
}
/// Is `armor` a signature of `message` under `namespace` by one of `keys` (public key lines)?
pub fn verify(armor: &str, message: &[u8], namespace: &str, keys: &[String]) -> Result<(), Refusal> {
    let broken = || Refusal::Broken;
    let inner = armor.trim().strip_prefix(BEGIN).and_then(|x| x.strip_suffix(END)).ok_or_else(broken)?;
    let blob = base64(&inner.split_whitespace().collect::<String>()).ok_or_else(broken)?;
    let mut b = blob.strip_prefix(MAGIC).and_then(|b| b.strip_prefix(&1u32.to_be_bytes())).ok_or_else(broken)?;
    let mut next = || field(&mut b);
    let (Some(key), Some(space), Some(reserved), Some(hash), Some(sig)) = (next(), next(), next(), next(), next()) else { return Err(broken()) };
    if !b.is_empty() || !reserved.is_empty() { return Err(broken()); }
    let (key, sig): ([u8; 32], [u8; 64]) = (ed25519(key).ok_or_else(broken)?, ed25519(sig).ok_or_else(broken)?);
    if !keys.iter().any(|k| public_key(k) == Some(key)) { return Err(Refusal::OtherKey(key)); }
    if space != namespace.as_bytes() { return Err(Refusal::OtherPurpose(String::from_utf8_lossy(space).escape_default().to_string())); }
    let digest = match hash { b"sha512" => Sha512::digest(message).to_vec(), b"sha256" => Sha256::digest(message).to_vec(), _ => return Err(broken()) };
    let mut signed = MAGIC.to_vec();
    for part in [space, reserved, hash, &digest[..]] { signed.extend((part.len() as u32).to_be_bytes()); signed.extend(part); }
    VerifyingKey::from_bytes(&key).map_err(|_| broken())?.verify_strict(&signed, &Signature::from_bytes(&sig)).map_err(|_| Refusal::Changed)
}

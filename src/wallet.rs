//! Core of the JJ wallet. Gives the SAME results as the original JavaScript wallet and prototype (envelope included):
//! the same 24 words give the same address, a keystore written by one opens in the other, a message encrypted by one is read by the other.
//!   24 words : BIP39 (English list, 256 bits of randomness + 8-bit checksum)
//!   seed     : PBKDF2-HMAC-SHA512, 2048 rounds
//!   key      : SLIP-0010 ed25519, path m/44'/19018'/<account>'/0'/0'  (19018 is PROVISIONAL, not registered)
//!   keystore : the 24 words encrypted with a password (scrypt + AES-256-GCM); addresses stay in clear
//!   envelope : X25519 + HKDF-SHA256 ("jj-zarf") + AES-256-GCM; mail and messages go inside, with the sender's signature;
//!              the plaintext is padded to size buckets (format 1, see seal_envelope); older unpadded envelopes still open
//! SECRET RULE: the 24 words and the password are never written to the command line, to a file (unencrypted) or to a log.
use zeroize::Zeroize;
use crate::services::{is_address, file_hash, content_type, random32};
use crate::chain::{sig_valid, work_ok, sha, name_commit_hash};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use ed25519_dalek::{Signer, SigningKey};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256, Sha512};
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;
use x25519_dalek::{PublicKey as MailboxPublic, StaticSecret};

pub const COIN: u32 = 19018;
const SPKI_ED: &str = "302a300506032b6570032100";
const SPKI_X: &str = "302a300506032b656e032100";

// ---------------------------------------------------------------- 24 words (BIP39)
pub fn word_list() -> &'static Vec<&'static str> {
    static LIST: OnceLock<Vec<&'static str>> = OnceLock::new();
    LIST.get_or_init(|| {
        let l: Vec<&'static str> = include_str!("../assets/bip39-english.txt").lines().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        assert!(l.len() == 2048 && sha(&(l.join("\n") + "\n")) == "2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda", "bip39-english.txt is not the official BIP39 list");
        l
    })
}
/// random bytes (16-32) -> words
pub fn from_mnemonic(byte: &[u8]) -> Option<String> {
    if ![16, 20, 24, 28, 32].contains(&byte.len()) { return None; }
    let checksum = Sha256::digest(byte);
    let mut bit: Vec<u8> = byte.iter().flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1)).collect();
    bit.extend(checksum.iter().flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1)).take(byte.len() / 4));
    let l = word_list();
    Some(bit.chunks(11).map(|g| l[g.iter().fold(0usize, |s, b| (s << 1) | *b as usize)]).collect::<Vec<_>>().join(" "))
}
/// words -> random bytes; error on an unknown word or a bad checksum
pub fn to_bytes_(mnemonic: &str) -> Result<Vec<u8>, &'static str> {
    let k: Vec<String> = mnemonic.trim().to_lowercase().split_whitespace().map(String::from).collect();
    if ![12, 15, 18, 21, 24].contains(&k.len()) { return Err("wrong number of words"); }
    let l = word_list();
    let mut bit: Vec<u8> = Vec::with_capacity(k.len() * 11);
    for w in &k { let i = l.iter().position(|x| x == w).ok_or("a word is not in the list")?; bit.extend((0..11).rev().map(|n| ((i >> n) & 1) as u8)); }
    let data_bits = k.len() * 11 * 32 / 33;
    let byte: Vec<u8> = bit[..data_bits].chunks(8).map(|b| b.iter().fold(0u8, |s, x| (s << 1) | x)).collect();
    if from_mnemonic(&byte).as_deref() != Some(k.join(" ").as_str()) { return Err("the words do not match (bad checksum)"); }
    Ok(byte)
}
pub fn new_mnemonic() -> String {
    from_mnemonic(&random32()).unwrap()
}
pub fn seed(mnemonic: &str, extra_password: &str) -> [u8; 64] {
    let (mut k, salt): (String, String) = (mnemonic.nfkd().collect(), format!("mnemonic{}", extra_password).nfkd().collect());
    let mut o = [0u8; 64];
    pbkdf2::pbkdf2::<Hmac<Sha512>>(k.as_bytes(), salt.as_bytes(), 2048, &mut o).expect("pbkdf2");
    k.zeroize();
    o
}

// ---------------------------------------------------------------- key derivation (SLIP-0010, ed25519: hardened steps only)
pub(crate) fn hmac512(key: &[u8], parts: &[&[u8]]) -> [u8; 64] {
    let mut m = <Hmac<Sha512> as Mac>::new_from_slice(key).expect("hmac");
    for p in parts { m.update(p); }
    m.finalize().into_bytes().into()
}
pub fn path_(no: u32) -> String {
    format!("m/44'/{}'/{}'/0'/0'", COIN, no)
}
pub fn derive_(seed: &[u8], path_: &str) -> Result<[u8; 32], &'static str> {
    let mut i = hmac512(b"ed25519 seed", &[seed]);
    for p in path_.split('/').skip(1) {
        let n: u32 = p.strip_suffix('\'').and_then(|x| x.parse().ok()).ok_or("every step of an ed25519 path must be hardened")?;
        let (k, z) = (i[..32].to_vec(), i[32..].to_vec());
        i = hmac512(&z, &[&[0u8], &k, &(n | 0x8000_0000).to_be_bytes()]);
    }
    Ok(i[..32].try_into().unwrap())
}
/// The key that the secrets of swaps are made with (`swap_run::secret`): a branch of its own, so that a secret, which everybody sees in the end, says nothing
/// about any other key.
pub fn swap_secrets_key(seed: &[u8; 64]) -> [u8; 32] { hmac512(seed, &[b"jj takas sirri"])[..32].try_into().unwrap() }
/// An account: signing key and its 88-character on-chain address
pub struct Account { key: SigningKey, pub address: String, pub no: u32 }
impl Account {
    pub fn sign_(&self, message: &[u8]) -> String {
        hex::encode(self.key.sign(message).to_bytes())
    }
    /// writes the fields in the given order and signs them: { ...fields, imza }
    pub fn signed(&self, fields: Vec<(&str, Value)>) -> Value {
        let mut t: Map<String, Value> = fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let sig = self.sign_(Value::Object(t.clone()).to_string().as_bytes());
        t.insert("imza".into(), sig.into());
        Value::Object(t)
    }
    /// the same transaction with another fee, signed again
    pub fn with_fee(&self, t: &Value, fee: i64) -> Value {
        let fields = t.as_object().map(|o| o.iter().filter(|(k, _)| *k != "imza").map(|(k, v)| (k.as_str(), if k == "ucret" { json!(fee) } else { v.clone() })).collect());
        self.signed(fields.unwrap_or_default())
    }
}
/// account straight from a key seed, not from 24 words (the prober's hot key)
pub fn account_from_seed(seed: [u8; 32]) -> Account {
    let key = SigningKey::from_bytes(&seed);
    let address = format!("{}{}", SPKI_ED, hex::encode(key.verifying_key().to_bytes()));
    Account { key, address, no: 0 }
}
pub fn account(seed: &[u8], no: u32) -> Account {
    let key = SigningKey::from_bytes(&derive_(seed, &path_(no)).expect("path"));
    let address = format!("{}{}", SPKI_ED, hex::encode(key.verifying_key().to_bytes()));
    Account { key, address, no }
}

// ---------------------------------------------------------------- keystore: the 24 words encrypted with a password; addresses in clear
/// scrypt cost written by write_keystore (and by the original JavaScript wallet). open_keystore takes the cost from the file,
/// so it refuses anything above these: a hostile keystore could otherwise ask for gigabytes of memory or hours of work.
pub const KEYSTORE_SCRYPT_N: u64 = 32768;
pub const KEYSTORE_SCRYPT_R: u64 = 8;
pub const KEYSTORE_SCRYPT_P: u64 = 1;
fn keystore_key(password: &str, salt: &[u8], n: u64, r: u32, p: u32) -> Result<[u8; 32], &'static str> {
    if n < 2 || !n.is_power_of_two() { return Err("keystore is broken"); }
    let config = scrypt::Params::new(n.trailing_zeros() as u8, r, p, 32).map_err(|_| "keystore is broken")?;
    let (password, mut o): (String, [u8; 32]) = (password.nfkc().collect(), [0u8; 32]);
    scrypt::scrypt(password.as_bytes(), salt, &config, &mut o).map_err(|_| "keystore is broken")?;
    Ok(o)
}
/// Keystore record (same format as the `cuzdan.json` written by the original JavaScript wallet)
pub fn write_keystore(mnemonic: &str, password: &str, count_: u32) -> Result<Value, &'static str> {
    to_bytes_(mnemonic)?;
    let r = random32();
    let (salt, iv) = (&r[..16], &r[16..28]);
    let cipher = Aes256Gcm::new_from_slice(&keystore_key(password, salt, KEYSTORE_SCRYPT_N, KEYSTORE_SCRYPT_R as u32, KEYSTORE_SCRYPT_P as u32)?).map_err(|_| "cipher")?;
    let c = cipher.encrypt(Nonce::from_slice(iv), mnemonic.as_bytes()).map_err(|_| "cipher")?;
    let (data, tag) = c.split_at(c.len() - 16);
    let t = seed(mnemonic, "");
    Ok(json!({ "surum": 1, "ag": "JJ", "yol": "m/44'/19018'/N'/0'/0'", "kdf": { "ad": "scrypt", "N": KEYSTORE_SCRYPT_N, "r": KEYSTORE_SCRYPT_R, "p": KEYSTORE_SCRYPT_P, "tuz": hex::encode(salt) },
        "sifre": { "ad": "aes-256-gcm", "iv": hex::encode(iv), "veri": hex::encode(data), "etiket": hex::encode(tag) }, "adresler": (0..count_).map(|i| account(&t, i).address).collect::<Vec<_>>() }))
}
/// -> the 24 words; error if the password is wrong
pub fn open_keystore(keystore: &Value, password: &str) -> Result<String, &'static str> {
    let b = |v: &Value| v.as_str().and_then(|x| hex::decode(x).ok()).ok_or("keystore is broken");
    let k = &keystore["kdf"];
    let (n, r, p) = (k["N"].as_u64().ok_or("keystore is broken")?, k["r"].as_u64().ok_or("keystore is broken")?, k["p"].as_u64().ok_or("keystore is broken")?);
    if n > KEYSTORE_SCRYPT_N || r > KEYSTORE_SCRYPT_R || p > KEYSTORE_SCRYPT_P { return Err("keystore scrypt cost is above what the wallet writes (N 32768, r 8, p 1)"); }
    let key = zeroize::Zeroizing::new(keystore_key(password, &b(&k["tuz"])?, n, r as u32, p as u32)?);
    let (iv, mut data) = (b(&keystore["sifre"]["iv"])?, b(&keystore["sifre"]["veri"])?);
    data.extend(b(&keystore["sifre"]["etiket"])?);
    if iv.len() != 12 { return Err("keystore is broken"); }
    let open_ = Aes256Gcm::new_from_slice(&key[..]).map_err(|_| "keystore is broken")?.decrypt(Nonce::from_slice(&iv), data.as_ref()).map_err(|_| "wrong password")?;
    String::from_utf8(open_).map_err(|_| "wrong password")
}

// ---------------------------------------------------------------- mailbox and encrypted envelope
/// always the same mailbox from the 24 words: (secret, 88-character form of the public key)
pub fn derive_mailbox(seed: &[u8], no: u32) -> (StaticSecret, String) {
    let g: [u8; 32] = hmac512(b"jj posta kutusu", &[seed, no.to_string().as_bytes()])[..32].try_into().unwrap();
    let secret = StaticSecret::from(g);
    let open_ = mailbox_public_of(&secret);
    (secret, open_)
}
fn decode_mailbox_public(h: &str) -> Option<MailboxPublic> {
    let b: [u8; 32] = hex::decode(h.strip_prefix(SPKI_X)?).ok()?.try_into().ok()?;
    Some(MailboxPublic::from(b))
}
/// Lower-case hex only (what every wallet writes): one envelope has exactly one spelling, so a node or a reader that tells
/// records apart by their text cannot be fed a re-spelled copy of the same envelope.
fn canonical_hex(h: &str) -> Option<Vec<u8>> {
    if h.len() % 2 != 0 || !h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) { return None; }
    hex::decode(h).ok()
}
/// The envelope's fields in their only accepted form: gecici = X25519 SPKI prefix + 32 bytes, iv 12 bytes, etiket exactly 16 bytes
/// (the icerik/etiket boundary is fixed), icerik any length; all lower-case hex. None if any field is missing or not in that form.
fn envelope_fields(z: &Value) -> Option<(MailboxPublic, [u8; 12], Vec<u8>, [u8; 16])> {
    let field = |name: &str| z[name].as_str().and_then(canonical_hex);
    let g = z["gecici"].as_str()?;
    let key: [u8; 32] = canonical_hex(g.strip_prefix(SPKI_X)?)?.try_into().ok()?;
    let iv: [u8; 12] = field("iv")?.try_into().ok()?;
    let tag: [u8; 16] = field("etiket")?.try_into().ok()?;
    Some((MailboxPublic::from(key), iv, field("icerik")?, tag))
}
fn envelope_key(common: &[u8]) -> [u8; 32] {
    let mut o = [0u8; 32];
    Hkdf::<Sha256>::new(None, common).expand(b"jj-zarf", &mut o).expect("hkdf");
    o
}
// ---- envelope padding (format 1)
// AES-GCM keeps the plaintext length, so an unpadded envelope tells every node how long the mail or message is. The text is
// therefore padded before encryption:
//   plaintext = 0xFF, 0x01 (format), text length (u32 big-endian), text (UTF-8), zero bytes up to the padded size
// The padded size is the smallest bucket that holds the 6-byte header and the text (256 B, 1 KB, 4 KB, 16 KB, 64 KB, then
// multiples of 64 KB), never more than the envelope limit of the kind (above it the text is sealed with no extra padding and
// the node refuses it, as before). 0xFF never starts UTF-8 text and an older envelope always holds UTF-8 text, so the first
// byte tells the two forms apart: no field is added and the node's canonical-form check (four fields) is unchanged.
//
// These sizes are wallet and node SETTINGS, not consensus parameters (chain Params / rules file): envelopes never enter the
// chain, the values only trade privacy against bandwidth and storage, and two nodes with different settings still agree on
// every block. The opener reads the length from the prefix and does not check the bucket, so the sender's choice of buckets
// binds no reader; a node with a lower limit only relays fewer large envelopes.
/// Default padding buckets in bytes (format header included); past the last one, sizes grow in steps of PAD_STEP.
pub const PAD_BUCKETS: [usize; 5] = [256, 1024, 4096, 16 * 1024, 64 * 1024];
pub const PAD_STEP: usize = 64 * 1024;
/// Default largest encrypted body (icerik, in bytes) a node takes for a mail (POST /mail). Node setting: --mail-envelope-max.
pub const MAIL_ENVELOPE_MAX: usize = 200_000;
/// Default largest encrypted body (icerik, in bytes) a node takes for a message (POST /envelope). Node setting: --message-envelope-max.
pub const MESSAGE_ENVELOPE_MAX: usize = 10_000;
/// Whether a wallet pads by default. OFF until the clients are migrated (MAINNET-READINESS stage 4): wallets older than
/// format 1 cannot open a padded envelope. Later, a recipient that advertises support in its mailbox manifest will be padded
/// for regardless of this default. The CLI turns it on per command with --pad.
pub const PADDING_DEFAULT_ON: bool = false;
const PAD_MARK: u8 = 0xFF;
const PAD_FORMAT: u8 = 1;
const PAD_HEADER: usize = 6;
/// Padding settings of a wallet: the defaults above, or an override (all fields public).
#[derive(Clone, Debug)]
pub struct Padding { pub buckets: Vec<usize>, pub step: usize, pub max: usize }
impl Padding {
    pub fn mail() -> Self { Padding { buckets: PAD_BUCKETS.to_vec(), step: PAD_STEP, max: MAIL_ENVELOPE_MAX } }
    pub fn message() -> Self { Padding { max: MESSAGE_ENVELOPE_MAX, ..Self::mail() } }
    /// Padded plaintext size (header included) for a text of `n` bytes.
    pub fn padded_size(&self, n: usize) -> usize {
        let need = PAD_HEADER + n;
        let step = self.step.max(1);
        let bucket = self.buckets.iter().copied().filter(|&b| b >= need).min().unwrap_or_else(|| need.div_ceil(step) * step);
        bucket.min(self.max).max(need)
    }
}
/// The padded plaintext of `text` (format 1). None if the text is longer than a u32 length can say.
pub fn pad_text(text: &str, padding: &Padding) -> Option<Vec<u8>> {
    let n = u32::try_from(text.len()).ok()?;
    let mut p = Vec::with_capacity(padding.padded_size(text.len()));
    p.extend_from_slice(&[PAD_MARK, PAD_FORMAT]);
    p.extend_from_slice(&n.to_be_bytes());
    p.extend_from_slice(text.as_bytes());
    p.resize(padding.padded_size(text.len()), 0);
    Some(p)
}
/// The text of a decrypted envelope: format 1 (padded) or the older form (the UTF-8 text itself). Padded form: the format
/// byte must be 1, the length must fit, and every padding byte must be zero (one plaintext has one padded form).
pub fn unpad_text(p: Vec<u8>) -> Option<String> {
    if p.first() != Some(&PAD_MARK) { return String::from_utf8(p).ok(); }
    if p.len() < PAD_HEADER || p[1] != PAD_FORMAT { return None; }
    let n = u32::from_be_bytes(p[2..6].try_into().ok()?) as usize;
    let end = PAD_HEADER.checked_add(n).filter(|&e| e <= p.len())?;
    if p[end..].iter().any(|&b| b != 0) { return None; }
    String::from_utf8(p[PAD_HEADER..end].to_vec()).ok()
}
/// Encrypts text to the recipient's mailbox: { gecici, iv, etiket, icerik }; padded with the default mail settings when
/// PADDING_DEFAULT_ON, otherwise in the older unpadded form (readable by every wallet).
pub fn seal_envelope(text: &str, mailbox_public: &str) -> Option<Value> {
    if !PADDING_DEFAULT_ON { return seal_bytes(text.as_bytes(), mailbox_public); }
    seal_envelope_with(text, mailbox_public, &Padding::mail())
}
/// Encrypts text to the recipient's mailbox: { gecici, iv, etiket, icerik }. Only the mailbox owner can open it.
/// Refuses a low-order mailbox key (RFC 7748 section 6.1): its shared secret is all zero and the envelope key would be public.
pub fn seal_envelope_with(text: &str, mailbox_public: &str, padding: &Padding) -> Option<Value> {
    seal_bytes(&pad_text(text, padding)?, mailbox_public)
}
/// Seals the given plaintext bytes as they are (no padding). Public for tests of the older form and of malformed padding.
pub fn seal_bytes(plain: &[u8], mailbox_public: &str) -> Option<Value> {
    let (r1, r2) = (random32(), random32());
    let temporary = StaticSecret::from(r1);
    let common = temporary.diffie_hellman(&decode_mailbox_public(mailbox_public)?);
    if !common.was_contributory() { return None; }
    let c = Aes256Gcm::new_from_slice(&envelope_key(common.as_bytes())).ok()?.encrypt(Nonce::from_slice(&r2[..12]), plain).ok()?;
    let (content, tag) = c.split_at(c.len() - 16);
    Some(json!({ "gecici": format!("{}{}", SPKI_X, hex::encode(MailboxPublic::from(&temporary).as_bytes())), "iv": hex::encode(&r2[..12]), "etiket": hex::encode(tag), "icerik": hex::encode(content) }))
}
/// Opens an envelope written by seal_envelope, or an older unpadded one (the original JavaScript wallet and older Rust wallets).
/// Every field must be in its canonical form (envelope_fields) and the ephemeral key must not be of low order (all-zero shared secret).
pub fn open_envelope(z: &Value, secret: &StaticSecret) -> Option<String> {
    let (ephemeral, iv, mut data, tag) = envelope_fields(z)?;
    let common = secret.diffie_hellman(&ephemeral);
    if !common.was_contributory() { return None; }
    data.extend_from_slice(&tag);
    unpad_text(Aes256Gcm::new_from_slice(&envelope_key(common.as_bytes())).ok()?.decrypt(Nonce::from_slice(&iv), data.as_ref()).ok()?)
}
/// the 88-character public form of a mailbox secret (what derive_mailbox returns as its second value)
pub fn mailbox_public_of(secret: &StaticSecret) -> String {
    format!("{}{}", SPKI_X, hex::encode(MailboxPublic::from(secret).as_bytes()))
}
pub fn mail_tag(mailbox_public: &str) -> String {
    sha(&format!("jj-mail|{}", mailbox_public))[..24].to_string()
}
pub fn message_tag(mailbox_public: &str, day: i64) -> String {
    sha(&format!("jj-mesaj|{}|{}", mailbox_public, day))[..24].to_string()
}
/// "this is my encrypted mailbox" manifest: { govde, imza }
pub fn mailbox_manifest(h: &Account, mailbox_public: &str, version: i64) -> Value {
    let body = json!({ "tur": "kutu", "sahip": h.address, "kutu": mailbox_public, "surum": version }).to_string();
    json!({ "imza": h.sign_(body.as_bytes()), "govde": body })
}
// ---------------------------------------------------------------- epoch mailbox keys and daily mail tags (design gap 3b, step 1)
// The old mailbox key ("jj posta kutusu" label) never changes, so a stolen device key opens every mail ever sent to it, and its
// mail tag is the same forever. A mailbox now has one key per epoch, derived from the seed with a NEW label, announced in the
// mailbox manifest (`kutu` holds the current epoch key; `caps` says "epoch1" and "pad1"). The old key and its tag keep working:
// the reader always also reads mail_tag(old key) with the old secret, and senders to a manifest without `caps` behave as before.
//
// HONEST NOTE: the epoch keys come from the seed, so a wallet restored from its 24 words re-derives every past epoch key and
// opens old mail. There is NO forward secrecy against a seed leak. What epochs give: a device that keeps only epoch keys (not the
// seed) and deletes an epoch key after its retention period no longer holds what opens that epoch's mail, so a leak of the
// device's keys exposes at most the epochs still held (current and previous). Real forward secrecy needs one-time prekeys,
// which is a later step. The daily tag is derived from the public epoch key, so anyone who reads the manifest can compute it:
// it only stops one tag from naming the same mailbox for its whole life; a tag no outsider can link is a later step too.
//
// Epoch length, 30 days (EPOCH_MS; a wallet setting, not consensus: senders take the key from the manifest and never compute an
// epoch). Why 30 days: nodes keep mail for 30 days, so at most two epoch keys are live at a time and a reader polls at most two;
// a new epoch costs one stamped manifest that every node stores and relays, so shorter epochs multiply that load and the time
// senders spend on a stale manifest; and a leaked device key exposes at most one epoch plus the retention period (about 60
// days of mail) instead of the mailbox's whole life.
pub const DAY_MS: i64 = 86_400_000;
pub const EPOCH_MS: i64 = 30 * DAY_MS;
/// How long an epoch key is kept after its epoch ends (wallet setting). 30 days = the nodes' mail lifetime: by then every mail
/// sealed to that key has expired from the nodes, even one sent from a stale manifest at the very end of the epoch.
pub const KEY_RETENTION_MS: i64 = 30 * DAY_MS;
/// Capabilities a mailbox manifest can announce in `caps`: epoch keys and daily mail tags; padding format 1.
pub const CAP_EPOCH: &str = "epoch1";
pub const CAP_PAD: &str = "pad1";
/// what this wallet supports and announces
pub const OWN_CAPS: [&str; 2] = [CAP_EPOCH, CAP_PAD];
const EPOCH_LABEL: &[u8] = b"jj mailbox epoch";

pub fn epoch_of(time_ms: i64, epoch_ms: i64) -> i64 { time_ms.div_euclid(epoch_ms.max(1)) }
/// the mailbox key of one epoch: HMAC-SHA512("jj mailbox epoch", seed || "<account>|<epoch>")[..32]; same seed, same keys
pub fn derive_epoch_mailbox(seed: &[u8], no: u32, epoch: i64) -> (StaticSecret, String) {
    let g: [u8; 32] = hmac512(EPOCH_LABEL, &[seed, format!("{}|{}", no, epoch).as_bytes()])[..32].try_into().unwrap();
    let secret = StaticSecret::from(g);
    let public = mailbox_public_of(&secret);
    (secret, public)
}
/// daily mail tag of an epoch mailbox (day = UNIX days); the older constant tag is mail_tag
pub fn mail_tag_day(mailbox_public: &str, day: i64) -> String {
    sha(&format!("jj-mail-day|{}|{}", mailbox_public, day))[..24].to_string()
}
/// mailbox manifest with capabilities: { govde: { tur, sahip, kutu, surum, caps }, imza }. Without caps it is mailbox_manifest.
pub fn mailbox_manifest_caps(h: &Account, mailbox_public: &str, version: i64, caps: &[&str]) -> Value {
    let body = json!({ "tur": "kutu", "sahip": h.address, "kutu": mailbox_public, "surum": version, "caps": caps }).to_string();
    json!({ "imza": h.sign_(body.as_bytes()), "govde": body })
}

/// A recipient's mailbox as its manifest announces it: the key to seal to and what it supports.
#[derive(Clone, Debug, PartialEq)]
pub struct RecipientBox { pub mailbox: String, pub caps: Vec<String> }
impl RecipientBox {
    /// from a /mailbox-of answer; None unless it verifies and is signed by `owner`
    pub fn from_manifest(manifest: &Value, owner: &str) -> Option<Self> {
        let (signer, _) = crate::services::verify_mailbox_manifest(manifest).ok()?;
        if signer != owner { return None; }
        let g: Value = serde_json::from_str(manifest["govde"].as_str()?).ok()?;
        Some(RecipientBox { mailbox: g["kutu"].as_str()?.to_string(), caps: crate::services::mailbox_caps(manifest) })
    }
    pub fn epochs(&self) -> bool { self.caps.iter().any(|c| c == CAP_EPOCH) }
    pub fn pads(&self) -> bool { self.caps.iter().any(|c| c == CAP_PAD) }
    /// the tag a mail to this mailbox goes under on `day`: daily for an epoch mailbox, the constant older tag otherwise
    pub fn mail_tag(&self, day: i64) -> String { if self.epochs() { mail_tag_day(&self.mailbox, day) } else { mail_tag(&self.mailbox) } }
    /// Padding for a mail or message to this mailbox: always when the recipient announces "pad1", whatever the local default;
    /// otherwise only if the sender turned it on (`local`). `kind` is Padding::mail() or Padding::message().
    pub fn padding(&self, kind: Padding, local: bool) -> Option<Padding> { if self.pads() || local { Some(kind) } else { None } }
}

/// The epoch keys a device holds (the "device copy"): epoch -> secret. Built from the seed for the epochs still within
/// retention; an epoch key is deleted by `retire` once its mail has been fetched and the retention period has passed. Only a
/// seed restore (derive_epoch_mailbox) brings it back (see the honest note above). A caller that stores it must encrypt it.
#[derive(Clone, Debug)]
pub struct EpochKeyring { pub no: u32, pub epoch_ms: i64, pub retention_ms: i64, keys: std::collections::BTreeMap<i64, [u8; 32]>, pub fetched_until: i64 }
impl EpochKeyring {
    pub fn empty(no: u32, epoch_ms: i64, retention_ms: i64) -> Self { EpochKeyring { no, epoch_ms: epoch_ms.max(1), retention_ms: retention_ms.max(0), keys: Default::default(), fetched_until: i64::MIN } }
    /// the keys a device needs at `now`: the current epoch and every earlier one whose retention has not passed
    pub fn from_seed(seed: &[u8], no: u32, now: i64, epoch_ms: i64, retention_ms: i64) -> Self {
        let mut k = Self::empty(no, epoch_ms, retention_ms);
        let current = epoch_of(now, k.epoch_ms);
        let mut e = current;
        while e == current || k.epoch_end(e) + k.retention_ms > now { k.add_from_seed(seed, e); e -= 1; }
        k
    }
    pub fn add_from_seed(&mut self, seed: &[u8], epoch: i64) {
        let g: [u8; 32] = hmac512(EPOCH_LABEL, &[seed, format!("{}|{}", self.no, epoch).as_bytes()])[..32].try_into().unwrap();
        self.keys.insert(epoch, g);
    }
    pub fn epoch_start(&self, e: i64) -> i64 { e * self.epoch_ms }
    pub fn epoch_end(&self, e: i64) -> i64 { (e + 1) * self.epoch_ms }
    pub fn epochs(&self) -> Vec<i64> { self.keys.keys().copied().collect() }
    pub fn secret(&self, epoch: i64) -> Option<StaticSecret> { self.keys.get(&epoch).map(|g| StaticSecret::from(*g)) }
    pub fn public(&self, epoch: i64) -> Option<String> { self.secret(epoch).map(|s| mailbox_public_of(&s)) }
    /// the current epoch's (secret, public), derived on the spot if it is not held yet requires the seed: None then
    pub fn current(&self, now: i64) -> Option<(i64, StaticSecret, String)> {
        let e = epoch_of(now, self.epoch_ms);
        self.secret(e).map(|s| { let p = mailbox_public_of(&s); (e, s, p) })
    }
    /// The tags to read at `now` with the key of each held epoch: the daily tags of the days the key can have been used and the
    /// nodes still keep (from the day before the epoch started, through its retention, within the last `keep_days` days), and the
    /// constant older tag (an older sender files every mail there). (tag, epoch)
    pub fn tags_to_read(&self, now: i64, keep_days: i64) -> Vec<(String, i64)> {
        let today = now.div_euclid(DAY_MS);
        let mut out = Vec::new();
        for (&e, _) in &self.keys {
            let public = self.public(e).unwrap();
            let first = (self.epoch_start(e).div_euclid(DAY_MS) - 1).max(today - keep_days);
            let last = (self.epoch_end(e) + self.retention_ms).div_euclid(DAY_MS).min(today);
            for day in first..=last { out.push((mail_tag_day(&public, day), e)); }
            out.push((mail_tag(&public), e));
        }
        out
    }
    /// opens a mail with whichever held key fits
    pub fn open_mail(&self, envelope: &Value) -> Option<MailItem> { self.keys.values().find_map(|g| open_mail(envelope, &StaticSecret::from(*g))) }
    /// every held key's secret (for messages and other readers)
    pub fn secrets(&self) -> Vec<(i64, StaticSecret)> { self.keys.iter().map(|(&e, g)| (e, StaticSecret::from(*g))).collect() }
    /// all mail up to `now` has been fetched
    pub fn mark_fetched(&mut self, now: i64) { self.fetched_until = self.fetched_until.max(now); }
    /// Deletes the keys of epochs that ended more than `retention_ms` ago, once mail was fetched after that point. The current
    /// epoch's key is never deleted. Returns the deleted epochs.
    pub fn retire(&mut self, now: i64) -> Vec<i64> {
        let current = epoch_of(now, self.epoch_ms);
        let gone: Vec<i64> = self.keys.keys().copied().filter(|&e| e < current && self.epoch_end(e) + self.retention_ms <= now && self.fetched_until >= self.epoch_end(e) + self.retention_ms).collect();
        for e in &gone { self.keys.remove(e); }
        gone
    }
}

/// Site manifest: the file list signed by the owner ({ govde, imza }); files are given as (path, content)
pub fn site_manifest(h: &Account, files: &[(String, Vec<u8>)], version: i64) -> Value {
    let list: Map<String, Value> = files.iter().map(|(path_, inner)| (path_.clone(), json!({ "ozet": file_hash(inner), "boy": inner.len(), "tur": content_type(path_) }))).collect();
    let body = json!({ "tur": "site", "sahip": h.address, "surum": version, "dosyalar": list }).to_string();
    json!({ "imza": h.sign_(body.as_bytes()), "govde": body })
}
/// Mail or message: carries the sender's signature inside; the node can read neither the content nor the sender.
/// The signed inner record names the recipient's mailbox (`kime`), so a recipient cannot re-seal a signed mail to a third party
/// and have it shown there as addressed to them ("surreptitious forwarding").
pub fn write_mail(h: &Account, mailbox_public: &str, subject: &str, text: &str, time_: i64) -> Option<Value> {
    let padding = Padding::mail();
    write_mail_padded(h, mailbox_public, subject, text, time_, if PADDING_DEFAULT_ON { Some(&padding) } else { None })
}
/// write_mail with padding (Some) or the older unpadded form (None).
pub fn write_mail_padded(h: &Account, mailbox_public: &str, subject: &str, text: &str, time_: i64, padding: Option<&Padding>) -> Option<Value> {
    match padding {
        Some(p) => write_mail_with(h, mailbox_public, subject, text, time_, p),
        None => {
            let to = format!("{}{}", SPKI_X, hex::encode(decode_mailbox_public(mailbox_public)?.as_bytes()));
            let inner = json!({ "kimden": h.address, "kime": to, "konu": subject, "metin": text, "zaman": time_ }).to_string();
            seal_bytes(json!({ "ic": inner, "imza": h.sign_(inner.as_bytes()) }).to_string().as_bytes(), mailbox_public)
        }
    }
}
/// write_mail with the given padding settings (a message uses Padding::message(): its node limit is lower).
pub fn write_mail_with(h: &Account, mailbox_public: &str, subject: &str, text: &str, time_: i64, padding: &Padding) -> Option<Value> {
    let to = format!("{}{}", SPKI_X, hex::encode(decode_mailbox_public(mailbox_public)?.as_bytes()));      // canonical form, as the recipient computes it
    let inner = json!({ "kimden": h.address, "kime": to, "konu": subject, "metin": text, "zaman": time_ }).to_string();
    seal_envelope_with(&json!({ "ic": inner, "imza": h.sign_(inner.as_bytes()) }).to_string(), mailbox_public, padding)
}
/// An opened mail or message.
///   sig_ok : the sender's signature over the inner record holds, and the record does not name another recipient
///   to_me  : the signed record names the opener's own mailbox. False for the older format without `kime` (written by older
///            wallets): those still open and their signature still counts, but nothing proves they were addressed to this mailbox.
pub struct MailItem { pub sender: String, pub subject: String, pub text: String, pub time_: i64, pub sig_ok: bool, pub to_me: bool }
pub fn open_mail(envelope: &Value, secret: &StaticSecret) -> Option<MailItem> {
    let p: Value = serde_json::from_str(&open_envelope(envelope, secret)?).ok()?;
    let inner = p["ic"].as_str()?;
    let g: Value = serde_json::from_str(inner).ok()?;
    let sender = g["kimden"].as_str().unwrap_or("").to_string();
    let signed = is_address(&sender) && sig_valid(&sender, p["imza"].as_str().unwrap_or(""), inner.as_bytes());
    let (to_me, other_recipient) = match g.get("kime") {
        None => (false, false),                                        // older format: recipient not named
        Some(k) => { let me = k.as_str() == Some(mailbox_public_of(secret).as_str()); (me, !me) }
    };
    Some(MailItem { sender, subject: g["konu"].as_str().unwrap_or("").to_string(), text: g["metin"].as_str().unwrap_or("").to_string(), time_: g["zaman"].as_i64().unwrap_or(0), sig_ok: signed && !other_recipient, to_me: signed && to_me })
}

// ---------------------------------------------------------------- work stamp and transactions
/// the first n for which the hash of `what|n` starts with `bit` zero bits (a short computation against spam)
pub fn prepare_stamp(what: &str, bit: i64) -> u64 {
    (0u64..).find(|n| work_ok(&sha(&format!("{}|{}", what, n)), bit)).unwrap()
}
/// On a named network appends the network name to the tx (before signing). On an unnamed network adds nothing.
pub fn add_network<'a>(mut fields: Vec<(&'a str, Value)>, network: Option<&str>) -> Vec<(&'a str, Value)> {
    if let Some(a) = network { fields.push(("ag", json!(a))); }
    fields
}
pub fn transfer_tx_(h: &Account, get_json: &str, amount: i64, fee: i64, seq: i64, network: Option<&str>) -> Value {
    h.signed(add_network(vec![("tur", json!("para")), ("gon", json!(h.address)), ("al", json!(get_json)), ("miktar", json!(amount)), ("ucret", json!(fee)), ("sira", json!(seq))], network))
}
pub fn name_tx(h: &Account, name_: &str, seq: i64, network: Option<&str>) -> Value {
    h.signed(add_network(vec![("tur", json!("isim")), ("gon", json!(h.address)), ("isim", json!(name_)), ("sira", json!(seq))], network))
}
pub fn transfer_tx(h: &Account, name_: &str, get_json: &str, fee: i64, seq: i64, network: Option<&str>) -> Value {
    h.signed(add_network(vec![("tur", json!("devir")), ("gon", json!(h.address)), ("isim", json!(name_)), ("al", json!(get_json)), ("ucret", json!(fee)), ("sira", json!(seq))], network))
}
/// Bonded finality membership (from `bondHeight` on): `uye-ol` locks the network's `bondAmount` for this identity, `uye-cik` starts the
/// unbonding. The sender must be the identity that signs the node's votes.
pub fn bond_tx(h: &Account, fee: i64, seq: i64, network: Option<&str>) -> Value { member_tx(h, "uye-ol", fee, seq, network) }
pub fn unbond_tx(h: &Account, fee: i64, seq: i64, network: Option<&str>) -> Value { member_tx(h, "uye-cik", fee, seq, network) }
fn member_tx(h: &Account, kind: &str, fee: i64, seq: i64, network: Option<&str>) -> Value {
    h.signed(add_network(vec![("tur", json!(kind)), ("gon", json!(h.address)), ("sira", json!(seq)), ("ucret", json!(fee))], network))
}
/// Random salt for a name commitment: 16 bytes as 32 lowercase hex chars
pub fn new_name_salt() -> String {
    hex::encode(&random32()[..16])
}
/// Name commitment (`isim-niyet`, commit-reveal rule): carries only the hash of name, salt and sender, and locks `deposit` (counted toward
/// the price at the reveal, excess refunded; burned if not revealed in time). The fee goes to the miner.
pub fn name_commit_tx(h: &Account, name_: &str, salt: &str, deposit: i64, fee: i64, seq: i64, network: Option<&str>) -> Value {
    h.signed(add_network(vec![("tur", json!("isim-niyet")), ("gon", json!(h.address)), ("ozet", json!(name_commit_hash(name_, salt, &h.address))), ("depozito", json!(deposit)), ("sira", json!(seq)), ("ucret", json!(fee))], network))
}
/// Name reveal: a name registration carrying the salt of an earlier commitment (needed for a new name under the commit-reveal rule)
pub fn name_reveal_tx(h: &Account, name_: &str, salt: &str, seq: i64, network: Option<&str>) -> Value {
    h.signed(add_network(vec![("tur", json!("isim")), ("gon", json!(h.address)), ("isim", json!(name_)), ("sira", json!(seq)), ("tuz", json!(salt))], network))
}
/// What `name-register` does with a name, decided from the node's /name/<name> answer (it names an owner while the name is live or in grace)
#[derive(Debug, PartialEq)]
pub enum NameAction {
    /// free: register (in two steps under the commit-reveal rule)
    Register,
    /// ours (live or in grace): plain renewal, no commitment needed
    Renew,
    /// someone else's: no commitment is written (it would not be refunded); free from block `free_from`
    Taken { owner: String, expiry: i64, free_from: i64 },
}
pub fn name_register_action(record: &Value, me: &str) -> NameAction {
    match record["sahip"].as_str() {
        None => NameAction::Register,
        Some(o) if o == me => NameAction::Renew,
        Some(o) => {
            let expiry = record["bitis"].as_i64().unwrap_or(0);
            NameAction::Taken { owner: o.to_string(), expiry, free_from: record["ekSureSonu"].as_i64().unwrap_or(expiry) + 1 }
        }
    }
}

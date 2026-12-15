// JJ site and mail helpers for the end-to-end test suites. Node built-ins only.
//   site manifest   : the owner signs the file list of a site ({ tur: 'site', sahip, surum, dosyalar }).
//   mailbox         : an x25519 key derived from the wallet seed; its public key is announced in a signed manifest.
//   mail / message  : JSON signed by the sender, sealed to the mailbox key (x25519 + HKDF-SHA256 "jj-zarf" + AES-256-GCM),
//                     the plaintext padded to size buckets (format 1).
// Signed/hashed texts, HKDF/HMAC labels and JSON keys are protocol bytes and keep their original spelling.
//
// Signed manifests keep the wire shape { govde, imza }.
import { createHash, createHmac, createPrivateKey, createPublicKey, createCipheriv, createDecipheriv, diffieHellman, generateKeyPairSync, hkdfSync, randomBytes, sign, verify } from 'node:crypto';

const sha = (b) => createHash('sha256').update(b).digest('hex');
const ADDRESS = /^302a300506032b6570032100[0-9a-f]{64}$/;
const publicKeyOf = (hex) => createPublicKey({ key: Buffer.from(hex, 'hex'), format: 'der', type: 'spki' });
const sigOk = (body, address, sig) => { if (typeof sig !== 'string' || !/^[0-9a-f]{128}$/.test(sig) || !ADDRESS.test(address || '')) return false; try { return verify(null, Buffer.from(body), publicKeyOf(address), Buffer.from(sig, 'hex')); } catch { return false; } };
const signed = (w, body) => ({ govde: body, imza: sign(null, Buffer.from(body), w.privateKey).toString('hex') });

// ---------------- envelope (sealed box)
// Padding (format 1, same as src/wallet.rs): plaintext = 0xFF, 0x01, text length (u32 BE), text, zero bytes up to the bucket
// (256 B, 1 KB, 4 KB, 16 KB, 64 KB, then 64 KB steps; never over `max`: mail 200,000, message 10,000). `unseal` also opens
// the older unpadded form (the UTF-8 text itself).
export const PAD_BUCKETS = [256, 1024, 4096, 16384, 65536], PAD_STEP = 65536, MAIL_ENVELOPE_MAX = 200000, MESSAGE_ENVELOPE_MAX = 10000;
export function padText(text, max = MAIL_ENVELOPE_MAX) {
  const t = Buffer.from(text, 'utf8'), need = 6 + t.length;
  const size = Math.max(need, Math.min(max, PAD_BUCKETS.find((b) => b >= need) ?? Math.ceil(need / PAD_STEP) * PAD_STEP));
  const p = Buffer.alloc(size);
  p[0] = 0xff; p[1] = 1; p.writeUInt32BE(t.length, 2); t.copy(p, 6);
  return p;
}
export function unpadText(p) {
  if (p[0] !== 0xff) return new TextDecoder('utf-8', { fatal: true }).decode(p);
  if (p.length < 6 || p[1] !== 1) throw new Error('padding format');
  const end = 6 + p.readUInt32BE(2);
  if (end > p.length || p.subarray(end).some((b) => b !== 0)) throw new Error('padding');
  return new TextDecoder('utf-8', { fatal: true }).decode(p.subarray(6, end));
}
// sealBytes seals the plaintext as it is (older form, or a hand-made padded plaintext)
export function sealBytes(plain, mailboxPublicHex) {
  const ephemeral = generateKeyPairSync('x25519');
  const secret = diffieHellman({ privateKey: ephemeral.privateKey, publicKey: publicKeyOf(mailboxPublicHex) });
  const key = Buffer.from(hkdfSync('sha256', secret, Buffer.alloc(0), 'jj-zarf', 32));
  const iv = randomBytes(12), c = createCipheriv('aes-256-gcm', key, iv);
  const content = Buffer.concat([c.update(plain), c.final()]);
  return { gecici: ephemeral.publicKey.export({ type: 'spki', format: 'der' }).toString('hex'), iv: iv.toString('hex'), etiket: c.getAuthTag().toString('hex'), icerik: content.toString('hex') };
}
/** what a work stamp of a mail or message covers: the whole envelope, its fields in this order (PROTOCOL.md, "Work-stamp inputs") */
export const envelopeDigest = ({ gecici, iv, etiket, icerik }) => sha(JSON.stringify({ gecici, iv, etiket, icerik }));
export const seal = (text, mailboxPublicHex, max = MAIL_ENVELOPE_MAX) => sealBytes(padText(text, max), mailboxPublicHex);
export function unseal(z, mailboxPrivate) {
  const secret = diffieHellman({ privateKey: mailboxPrivate, publicKey: publicKeyOf(z.gecici) });
  const key = Buffer.from(hkdfSync('sha256', secret, Buffer.alloc(0), 'jj-zarf', 32));
  const d = createDecipheriv('aes-256-gcm', key, Buffer.from(z.iv, 'hex'));
  d.setAuthTag(Buffer.from(z.etiket, 'hex'));
  return unpadText(Buffer.concat([d.update(Buffer.from(z.icerik, 'hex')), d.final()]));
}

// ---------------- site manifest
const H = 'text/html; charset=utf-8', TYPES = { html: H, htm: H, css: 'text/css; charset=utf-8', js: 'text/javascript; charset=utf-8', mjs: 'text/javascript; charset=utf-8', json: 'application/json; charset=utf-8', map: 'application/json; charset=utf-8',
  txt: 'text/plain; charset=utf-8', md: 'text/plain; charset=utf-8', xml: 'application/xml', svg: 'image/svg+xml', png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', avif: 'image/avif', ico: 'image/x-icon',
  woff: 'font/woff', woff2: 'font/woff2', ttf: 'font/ttf', otf: 'font/otf', mp3: 'audio/mpeg', ogg: 'audio/ogg', wav: 'audio/wav', mp4: 'video/mp4', webm: 'video/webm', wasm: 'application/wasm', pdf: 'application/pdf', webmanifest: 'application/manifest+json' };
export const fileType = (path) => TYPES[(String(path).split('.').pop() || '').toLowerCase()] || 'application/octet-stream';
// content: a single Buffer (served as index.html) or { 'index.html': Buffer, 'css/style.css': Buffer, ... }
export function siteManifest(w, content, version) {
  const map = Buffer.isBuffer(content) ? { 'index.html': content } : content, files = {};
  for (const [path, data] of Object.entries(map)) files[path] = { ozet: sha(data), boy: data.length, tur: fileType(path) };
  return signed(w, JSON.stringify({ tur: 'site', sahip: w.address, surum: version, dosyalar: files }));
}

// ---------------- mailbox
const X25519_PKCS8 = Buffer.from('302e020100300506032b656e04220420', 'hex');
const mailboxFromSecret = (secret32) => { const k = createPrivateKey({ key: Buffer.concat([X25519_PKCS8, secret32]), format: 'der', type: 'pkcs8' }); return { privateKey: k, publicKey: createPublicKey(k).export({ type: 'spki', format: 'der' }).toString('hex') }; };
// same seed + index -> always the same mailbox
export const deriveMailbox = (seedBytes, index = 0) => mailboxFromSecret(createHmac('sha512', 'jj posta kutusu').update(seedBytes).update(String(index)).digest().subarray(0, 32));
export const mailboxManifest = (w, mailboxPublic, version = 1) => signed(w, JSON.stringify({ tur: 'kutu', sahip: w.address, kutu: mailboxPublic, surum: version }));
export function verifyMailboxManifest(manifest) {
  let body; try { body = JSON.parse(manifest.govde); } catch { return { ok: false, reason: 'malformed' }; }
  if (body.tur !== 'kutu' || !ADDRESS.test(body.sahip || '') || !/^[0-9a-f]{80,100}$/.test(body.kutu || '') || !Number.isSafeInteger(body.surum) || body.surum < 1) return { ok: false, reason: 'malformed' };
  return sigOk(manifest.govde, body.sahip, manifest.imza) ? { ok: true, body } : { ok: false, reason: 'not-owner' };
}
export const mailTag = (mailboxPublic) => sha('jj-mail|' + mailboxPublic).slice(0, 24);
// epoch mailboxes (same as src/wallet.rs derive_epoch_mailbox / mail_tag_day): one key per 30-day epoch from the seed, announced
// with caps ["epoch1", "pad1"]; mail goes under a daily tag derived from the epoch key
export const EPOCH_MS = 30 * 86400000;
export const epochOf = (ms = Date.now()) => Math.floor(ms / EPOCH_MS);
export const deriveEpochMailbox = (seedBytes, index = 0, epoch = epochOf()) => mailboxFromSecret(createHmac('sha512', 'jj mailbox epoch').update(seedBytes).update(index + '|' + epoch).digest().subarray(0, 32));
export const mailTagDay = (mailboxPublic, day) => sha('jj-mail-day|' + mailboxPublic + '|' + day).slice(0, 24);
// messages use the same sealing as mail; they travel under a daily tag
export const messageTag = (mailboxPublic, day) => sha('jj-mesaj|' + mailboxPublic + '|' + day).slice(0, 24);
export const today = () => Math.floor(Date.now() / 86400000);

// ---------------- mail
export function writeMail(sender, mailboxPublic, { subject, text }) {
  const inner = JSON.stringify({ kimden: sender.address, konu: String(subject), metin: String(text), zaman: Date.now() });
  return seal(JSON.stringify({ ic: inner, imza: sign(null, Buffer.from(inner), sender.privateKey).toString('hex') }), mailboxPublic);
}
export function openMail(envelope, mailboxPrivate) {    // -> { from, subject, text, time, signatureOk }; null if it cannot be opened
  try {
    const p = JSON.parse(unseal(envelope, mailboxPrivate)), g = JSON.parse(p.ic);
    return { from: g.kimden, subject: g.konu, text: g.metin, time: g.zaman, signatureOk: ADDRESS.test(g.kimden || '') && sigOk(p.ic, g.kimden, p.imza) };
  } catch { return null; }
}

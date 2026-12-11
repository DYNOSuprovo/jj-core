// JJ wallet keys for the end-to-end test suites: 24-word mnemonic -> seed -> ed25519 account, and the
// password-encrypted keystore file. Node built-ins only. Test use only: never point it at a real keystore.
//   mnemonic : BIP39 (English list in bip39-english.txt, 256-bit entropy + 8-bit checksum)
//   seed     : PBKDF2-HMAC-SHA512, 2048 rounds, salt "mnemonic" + passphrase (BIP39)
//   account  : SLIP-0010 ed25519, path m/44'/19018'/<index>'/0'/0'
//   keystore : mnemonic encrypted with scrypt (N=32768, r=8, p=1) + AES-256-GCM; addresses stored in clear.
// The keystore JSON keys (surum, ag, yol, kdf.ad, sifre, adresler, ...) are read by the Rust wallet and stay unchanged.
//
import { createHash, createHmac, pbkdf2Sync, randomBytes, scryptSync, createCipheriv, createDecipheriv, createPrivateKey, createPublicKey } from 'node:crypto';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const WORDS = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'bip39-english.txt'), 'utf8').trim().split(/\r?\n/);
if (WORDS.length !== 2048 || createHash('sha256').update(WORDS.join('\n') + '\n').digest('hex') !== '2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda')
  throw new Error('bip39-english.txt is not the official BIP39 English list');

export const COIN_TYPE = 19018;
export const derivationPath = (index = 0) => `m/44'/${COIN_TYPE}'/${index}'/0'/0'`;

// ---- mnemonic (BIP39)
export function mnemonicFromEntropy(bytes) {
  if (![16, 20, 24, 28, 32].includes(bytes.length)) throw new Error('entropy must be 128-256 bits');
  const checksum = createHash('sha256').update(bytes).digest();
  const bits = [...bytes].map((b) => b.toString(2).padStart(8, '0')).join('') + [...checksum].map((b) => b.toString(2).padStart(8, '0')).join('').slice(0, bytes.length / 4);
  return bits.match(/.{11}/g).map((g) => WORDS[parseInt(g, 2)]).join(' ');
}
export function entropyFromMnemonic(words) {          // throws on an unknown word or a bad checksum
  const k = words.trim().toLowerCase().split(/\s+/);
  if (![12, 15, 18, 21, 24].includes(k.length)) throw new Error('wrong word count');
  const bits = k.map((w) => { const i = WORDS.indexOf(w); if (i < 0) throw new Error('word not in the list'); return i.toString(2).padStart(11, '0'); }).join('');
  const dataBits = k.length * 11 * 32 / 33, bytes = Buffer.from(bits.slice(0, dataBits).match(/.{8}/g).map((b) => parseInt(b, 2)));
  if (mnemonicFromEntropy(bytes) !== k.join(' ')) throw new Error('checksum mismatch');
  return bytes;
}
export const newMnemonic = () => mnemonicFromEntropy(randomBytes(32));
export const seed = (words, passphrase = '') => pbkdf2Sync(Buffer.from(words.normalize('NFKD')), Buffer.from(('mnemonic' + passphrase).normalize('NFKD')), 2048, 64, 'sha512');

// ---- key derivation (SLIP-0010 ed25519: hardened steps only)
export function derive(seedBytes, path) {
  let I = createHmac('sha512', 'ed25519 seed').update(seedBytes).digest(), k = I.subarray(0, 32), c = I.subarray(32);
  for (const p of path.split('/').slice(1)) {
    if (!/^\d+'$/.test(p)) throw new Error("every ed25519 path step must be hardened (end with ')");
    const i = Buffer.alloc(4); i.writeUInt32BE((parseInt(p, 10) | 0x80000000) >>> 0);
    I = createHmac('sha512', c).update(Buffer.concat([Buffer.alloc(1), k, i])).digest(); k = I.subarray(0, 32); c = I.subarray(32);
  }
  return { secret: k, chainCode: c };
}
const ED25519_PKCS8 = Buffer.from('302e020100300506032b657004220420', 'hex');
export function keyFromSecret(secret32) {             // same shape as protocol.mjs wallet()
  const k = createPrivateKey({ key: Buffer.concat([ED25519_PKCS8, secret32]), format: 'der', type: 'pkcs8' });
  return { privateKey: k, address: createPublicKey(k).export({ type: 'spki', format: 'der' }).toString('hex') };
}
export const account = (seedBytes, index = 0) => ({ ...keyFromSecret(derive(seedBytes, derivationPath(index)).secret), index, path: derivationPath(index) });

// ---- keystore
const KDF = { N: 32768, r: 8, p: 1 };
const keystoreKey = (password, salt, k = KDF) => scryptSync(Buffer.from(password.normalize('NFKC')), salt, 32, { ...k, maxmem: 128 * 1024 * 1024 });
export function writeKeystore(file, words, password, count = 5) {
  entropyFromMnemonic(words);
  const salt = randomBytes(16), iv = randomBytes(12), c = createCipheriv('aes-256-gcm', keystoreKey(password, salt), iv);
  const data = Buffer.concat([c.update(words, 'utf8'), c.final()]), s = seed(words);
  const keystore = { surum: 1, ag: 'JJ', yol: derivationPath('N'), kdf: { ad: 'scrypt', ...KDF, tuz: salt.toString('hex') }, sifre: { ad: 'aes-256-gcm', iv: iv.toString('hex'), veri: data.toString('hex'), etiket: c.getAuthTag().toString('hex') },
    adresler: Array.from({ length: count }, (_, i) => account(s, i).address) };
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, JSON.stringify(keystore, null, 2), { flag: 'wx' });     // never overwrites an existing file
  return keystore;
}
export const readKeystore = (file) => JSON.parse(readFileSync(file, 'utf8'));
export function openKeystore(file, password) {        // -> mnemonic; throws on a wrong password
  const k = readKeystore(file), d = createDecipheriv('aes-256-gcm', keystoreKey(password, Buffer.from(k.kdf.tuz, 'hex'), { N: k.kdf.N, r: k.kdf.r, p: k.kdf.p }), Buffer.from(k.sifre.iv, 'hex'));
  d.setAuthTag(Buffer.from(k.sifre.etiket, 'hex'));
  try { return Buffer.concat([d.update(Buffer.from(k.sifre.veri, 'hex')), d.final()]).toString('utf8'); } catch { throw new Error('wrong password'); }
}

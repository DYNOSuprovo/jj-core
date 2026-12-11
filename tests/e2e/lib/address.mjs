// JJ human-readable address (jj1...) for the end-to-end test suites. Node built-ins only.
// Format: Bech32m (BIP-350), prefix "jj", version 0 (q = plain account) + 32-byte ed25519 public key, 6-char checksum.
// On chain the address is the 88-hex SPKI DER public key; the two forms convert one-to-one.
//

const CHARSET = 'qpzry9x8gf2tvdw0s3jn54khce6mua7l', CONST = 0x2bc830a3, GEN = [0x3b6a57b2, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3];
function polymod(values) {
  let c = 1;
  for (const x of values) { const b = c >>> 25; c = ((c & 0x1ffffff) << 5) ^ x; for (let i = 0; i < 5; i++) if ((b >> i) & 1) c ^= GEN[i]; }
  return c;
}
const hrpExpand = (h) => [...h].map((c) => c.charCodeAt(0) >> 5).concat(0, [...h].map((c) => c.charCodeAt(0) & 31));

export function bech32mEncode(hrp, data) {
  const s = polymod(hrpExpand(hrp).concat(data, [0, 0, 0, 0, 0, 0])) ^ CONST;
  return hrp + '1' + data.concat([0, 1, 2, 3, 4, 5].map((i) => (s >> (5 * (5 - i))) & 31)).map((v) => CHARSET[v]).join('');
}
export function bech32mDecode(text) {              // -> { hrp, data }; throws if invalid
  if (text.length > 90) throw new Error('too long');
  if (text !== text.toLowerCase() && text !== text.toUpperCase()) throw new Error('mixed case');
  const m = text.toLowerCase(), i = m.lastIndexOf('1');
  if (i < 1) throw new Error('no prefix'); if (i + 7 > m.length) throw new Error('too short');
  const hrp = m.slice(0, i); for (const c of hrp) if (c.charCodeAt(0) < 33 || c.charCodeAt(0) > 126) throw new Error('invalid prefix character');
  const data = [...m.slice(i + 1)].map((c) => { const v = CHARSET.indexOf(c); if (v < 0) throw new Error('invalid character: ' + c); return v; });
  if (polymod(hrpExpand(hrp).concat(data)) !== CONST) throw new Error('checksum mismatch (a character is wrong or missing)');
  return { hrp, data: data.slice(0, -6) };
}
export function convertBits(data, from, to, pad) {     // 8-bit bytes <-> 5-bit groups
  let acc = 0, bits = 0; const out = [], max = (1 << to) - 1;
  for (const v of data) {
    if (v < 0 || v >> from) throw new Error('value out of range');
    acc = (acc << from) | v; bits += from;
    while (bits >= to) { bits -= to; out.push((acc >> bits) & max); }
    acc &= (1 << bits) - 1;
  }
  if (pad) { if (bits) out.push((acc << (to - bits)) & max); } else if (bits >= from || ((acc << (to - bits)) & max)) throw new Error('bad padding');
  return out;
}

const HRP = 'jj', DER = '302a300506032b6570032100';
export function writeAddress(chainAddress) {          // 88-hex chain address -> jj1...
  if (!/^302a300506032b6570032100[0-9a-f]{64}$/.test(chainAddress || '')) throw new Error('chain address format is wrong');
  return bech32mEncode(HRP, [0].concat(convertBits([...Buffer.from(chainAddress.slice(24), 'hex')], 8, 5, true)));
}
export function readAddress(text) {                   // jj1... -> 88-hex chain address; throws if invalid
  const { hrp, data } = bech32mDecode(String(text).trim());
  if (hrp !== HRP) throw new Error('not a JJ address');
  if (data[0] !== 0) throw new Error('unknown address type');
  const b = convertBits(data.slice(1), 5, 8, false); if (b.length !== 32) throw new Error('wrong address length');
  return DER + Buffer.from(b).toString('hex');
}
export const addressValid = (text) => { try { readAddress(text); return true; } catch { return false; } };

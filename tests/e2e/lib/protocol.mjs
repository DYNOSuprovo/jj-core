// JJ protocol helpers for the end-to-end test suites: keys, transaction builders, signing, block hash,
// proof-of-work checks, work stamps, finality votes, and a small in-memory reference chain (ReferenceChain)
// that applies the same transaction and block rules as the original JavaScript prototype.
// Node built-ins only (Node 21.7+ recommended; no npm packages).
//
// PROTOCOL BYTES ARE FROZEN. Everything that is signed, hashed or sent to the Rust node keeps the original
// (Turkish) wire spelling: JSON keys and their order (tur, gon, al, miktar, ucret, sira, imza, odul, damga,
// isim, yukseklik, onceki, kazan, nonce, zorluk, txler, odeme, zaman, is, ...), transaction kind values
// ("para", "isim", "devir", "bag", "deneme"), and signed texts ("kilit|" + hash). Only JS identifiers and
// comments are English.
//
import { createHash, hash as oneShotHash, generateKeyPairSync, createPublicKey, sign as edSign, verify as edVerify } from 'node:crypto';

// ---------------------------------------------------------------- constants
export const UNIT = 100_000_000;                 // 1 JJ = 100,000,000 base units (8 decimals)
export const WORK_SHARE = { mesaj: 2000, site: 1500, mail: 1000, isim: 500 };   // per ten-thousand; keys are protocol work kinds
export const HALVING = 2_102_400, TAIL_REWARD = UNIT / 2, SCORE_THRESHOLD = 0.6;
export const NAME_RE = /^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$/, NAME_YEAR = 525_600;
export const MIN_FEE = 100_000, TX_SIZE = 700, BIND_BITS = 20, MESSAGE_BITS = 18, MAIL_BITS = 19, MAILBOX_BITS = 18;
export const BLOCK_TIME = 60_000, WINDOW = 20, AHEAD_LIMIT = 2 * 3600_000, AHEAD_NARROW = 180_000;

// one-shot hash (Node 21.7+) is faster than createHash; the result is identical
const sha = oneShotHash ? (s) => oneShotHash('sha256', s) : (s) => createHash('sha256').update(s).digest('hex');
export const hash = sha;

export function blockReward(height) {
  const halvings = Math.floor(height / HALVING);
  if (halvings >= 4) return TAIL_REWARD;
  return (5 * UNIT) / 2 ** halvings;
}

// ---------------------------------------------------------------- keys and signatures
// Address = ed25519 public key as SPKI DER hex (88 lowercase hex chars). Signature = 128 lowercase hex chars.
export function wallet() {
  const k = generateKeyPairSync('ed25519');
  return { privateKey: k.privateKey, address: k.publicKey.export({ type: 'spki', format: 'der' }).toString('hex') };
}
const publicKeyOf = (hex) => createPublicKey({ key: Buffer.from(hex, 'hex'), format: 'der', type: 'spki' });
const body = (t) => { const { imza: _sig, ...rest } = t; return JSON.stringify(rest); };   // signed text = tx JSON without `imza`
export const sign = (t, w) => ({ ...t, imza: edSign(null, Buffer.from(body(t)), w.privateKey).toString('hex') });

const ADDRESS_STRICT_RE = /^302a300506032b6570032100[0-9a-f]{64}$/, SIG_RE = /^[0-9a-f]{128}$/;
// Strict signature rules (same as Rust verify_strict): canonical encodings (y < p) and neither the public key
// nor the signature's R point may be of small order.
const ED_P = 2n ** 255n - 19n;
const edMod = (a) => ((a % ED_P) + ED_P) % ED_P;
const edPow = (b, e) => { let r = 1n; b = edMod(b); while (e > 0n) { if (e & 1n) r = (r * b) % ED_P; b = (b * b) % ED_P; e >>= 1n; } return r; };
const edInv = (a) => edPow(a, ED_P - 2n);
const ED_D = edMod(-121665n * edInv(121666n));
function edDecode(hex) {                           // decodes a point; null for invalid or non-canonical encodings
  const b = Buffer.from(hex, 'hex'), signBit = b[31] >> 7; b[31] &= 0x7f;
  let y = 0n; for (let i = 31; i >= 0; i--) y = (y << 8n) | BigInt(b[i]);
  if (y >= ED_P) return null;
  const x2 = edMod((y * y - 1n) * edInv(ED_D * y * y + 1n));
  let x = edPow(x2, (ED_P + 3n) / 8n);
  if (edMod(x * x - x2) !== 0n) x = edMod(x * edPow(2n, (ED_P - 1n) / 4n));
  if (edMod(x * x - x2) !== 0n) return null;
  if (x === 0n && signBit) return null;
  if (Number(x & 1n) !== signBit) x = ED_P - x;
  return [x, y];
}
const ED_L = 2n ** 252n + 27742317777372353535851937790883648493n;
function edAdd([X1, Y1, Z1, T1], [X2, Y2, Z2, T2]) {      // extended coordinates, a = -1 (complete formula)
  const A = edMod((Y1 - X1) * (Y2 - X2)), B = edMod((Y1 + X1) * (Y2 + X2)), C = edMod(2n * ED_D * T1 * T2), D = edMod(2n * Z1 * Z2);
  const E = B - A, F = D - C, G = D + C, H = B + A;
  return [edMod(E * F), edMod(G * H), edMod(F * G), edMod(E * H)];
}
const edExtended = ([x, y]) => [x, y, 1n, edMod(x * y)];
function edMul(P, k) { let R = [0n, 1n, 1n, 0n], Q = P; while (k > 0n) { if (k & 1n) R = edAdd(R, Q); Q = edAdd(Q, Q); k >>= 1n; } return R; }
function edEncode([X, Y, Z]) {
  const zi = edInv(Z), x = edMod(X * zi), y = edMod(Y * zi);
  const b = Buffer.alloc(32); let v = y; for (let i = 0; i < 32; i++) { b[i] = Number(v & 255n); v >>= 8n; }
  if (x & 1n) b[31] |= 0x80;
  return b.toString('hex');
}
// The 8 small-order points (8-torsion subgroup), found once at load time: for a valid Q, T = [L]Q lies in it.
const SMALL_ORDER = (() => {
  for (let y = 2n; y < 200n; y++) {
    const h = Buffer.alloc(32); let v = y; for (let i = 0; i < 32; i++) { h[i] = Number(v & 255n); v >>= 8n; }
    const Q = edDecode(h.toString('hex')); if (!Q) continue;
    const T = edMul(edExtended(Q), ED_L), T4 = edMul(T, 4n);
    if (edMod(T4[0]) === 0n && edMod(T4[1] - T4[2]) === 0n) continue;       // T is not of order 8, try another Q
    const set = new Set();
    for (let k = 0n; k < 8n; k++) set.add(edEncode(edMul(T, k)));
    for (const e of [...set]) { const P = edDecode(e); if (P && P[0] === 0n) { const b = Buffer.from(e, 'hex'); b[31] |= 0x80; set.add(b.toString('hex')); } }
    return set;
  }
  throw new Error('small-order points not found');
})();
const canonicalY = (hex) => { const b = Buffer.from(hex, 'hex'); b[31] &= 0x7f; let y = 0n; for (let i = 31; i >= 0; i--) y = (y << 8n) | BigInt(b[i]); return y < ED_P; };
export function sigStrict(address, sig) {
  const A = address.slice(24), R = sig.slice(0, 64);
  return canonicalY(A) && canonicalY(R) && !SMALL_ORDER.has(A) && !SMALL_ORDER.has(R);
}
export const smallOrderPoints = () => [...SMALL_ORDER];
export const sigFormatOk = (address, sig) => typeof address === 'string' && typeof sig === 'string' && ADDRESS_STRICT_RE.test(address) && SIG_RE.test(sig);
const verifiedCache = new Map();               // key: the full signed text, so the same signature is not verified twice
const txSigOk = (t, address) => {
  if (!sigFormatOk(address, t.imza)) return false;
  const b = body(t), key = address + '|' + t.imza + '|' + b;
  if (verifiedCache.has(key)) return verifiedCache.get(key);
  let ok = false; try { ok = sigStrict(address, t.imza) && edVerify(null, Buffer.from(b), publicKeyOf(address), Buffer.from(t.imza, 'hex')); } catch {}
  if (verifiedCache.size > 200000) verifiedCache.clear();
  verifiedCache.set(key, ok); return ok;
};

// ---------------------------------------------------------------- transaction builders (field order is protocol)
export const transferTx = (w, to, amount, fee, seq) => sign({ tur: 'para', gon: w.address, al: to, miktar: amount, ucret: fee, sira: seq }, w);
export const probeTx = (w, node, work, success, seq) => sign({ tur: 'deneme', gon: w.address, dugum: node, is: work, basari: success, sira: seq }, w);
export const namePrice = (name) => [500, 100, 20, 5, 1][Math.min(name.length, 5) - 1] * UNIT;     // 1 char 500 JJ ... 5+ chars 1 JJ
export const nameTx = (w, name, seq) => sign({ tur: 'isim', gon: w.address, isim: name, sira: seq }, w);
export const nameTransferTx = (w, name, to, fee, seq) => sign({ tur: 'devir', gon: w.address, isim: name, al: to, ucret: fee, sira: seq }, w);
// name commit-reveal (rules nameCommitHeight): the commitment carries sha256("JJ isim|" + name + "|" + salt + "|" + sender), salt = 32 lowercase hex chars,
// and locks a deposit (counted toward the price at the reveal, excess refunded; burned if not revealed within 1440 blocks).
// The reveal is a name registration carrying the salt. The ReferenceChain below does not implement this rule (it follows the chain without nameCommitHeight).
export const nameCommitHash = (name, salt, sender) => sha('JJ isim|' + name + '|' + salt + '|' + sender);
export const nameCommitTx = (w, name, salt, deposit, fee, seq) => sign({ tur: 'isim-niyet', gon: w.address, ozet: nameCommitHash(name, salt, w.address), depozito: deposit, sira: seq, ucret: fee }, w);
export const nameRevealTx = (w, name, salt, seq) => sign({ tur: 'isim', gon: w.address, isim: name, sira: seq, tuz: salt }, w);
export const txFee = (t) => (t.tur === 'para' || t.tur === 'devir' ? t.ucret : 0);      // fee paid to the block miner
// reward binding: a node identity names the wallet that receives its service share. `stamped` adds a work stamp (`damga`).
export const bindTx = (w, rewardAddress, seq, stamped) => { const t = { tur: 'bag', gon: w.address, odul: rewardAddress, sira: seq }; if (stamped) for (t.damga = 0; !workOk(sha(JSON.stringify(t)), BIND_BITS); t.damga++); return sign(t, w); };
// finality (lock) vote: signature over the text "kilit|" + block hash
export const finalitySig = (w, blockHashHex) => ({ adres: w.address, imza: edSign(null, Buffer.from('kilit|' + blockHashHex), w.privateKey).toString('hex') });

// ---------------------------------------------------------------- work stamps and proof of work
export const stampOk = (text, stamp, bits) => Number.isSafeInteger(stamp) && stamp >= 0 && workOk(sha(text + '|' + stamp), bits);
export function findStamp(text, bits) { for (let n = 0; ; n++) if (workOk(sha(text + '|' + n), bits)) return n; }
// block hash: `zaman` and `is` only exist under the timed rule; undefined keys drop out of the JSON
export const blockHash = (b) => sha(JSON.stringify({ y: b.yukseklik, o: b.onceki, k: b.kazan, n: b.nonce, z: b.zorluk, t: b.txler.map((x) => x.imza), d: b.odeme, s: b.zaman, i: b.is }));
export const workOk = (h, difficultyBits) => { let bits = 0; for (const c of h) { const v = parseInt(c, 16); if (v === 0) { bits += 4; continue; } bits += Math.clz32(v) - 28; break; } return bits >= difficultyBits; };
const TWO_256 = 1n << 256n;
export const workEnough = (h, expectedWork) => BigInt('0x' + h) * BigInt(expectedWork) < TWO_256;

// ---------------------------------------------------------------- reference chain (rules)
const ALLOWED_FIELDS = { para: ['tur', 'gon', 'al', 'miktar', 'ucret', 'sira', 'imza'], deneme: ['tur', 'gon', 'dugum', 'is', 'basari', 'sira', 'imza'], bag: ['tur', 'gon', 'odul', 'sira', 'damga', 'imza'], isim: ['tur', 'gon', 'isim', 'sira', 'imza'], devir: ['tur', 'gon', 'isim', 'al', 'ucret', 'sira', 'imza'] };
const ADDRESS_RE = /^[0-9a-f]{88}$/;
export const feeRuleOn = (s, cfg) => !!cfg.feeHeight && (s.height || 0) >= cfg.feeHeight;

// Internal state. Score keys are protocol work kinds; key order matters for payout order (and so the block hash).
const emptyState = () => ({ balance: {}, seq: {}, score: { mesaj: {}, site: {}, mail: {}, isim: {} }, supply: 0, rewardAddress: {}, names: {}, height: 0 });
const copyState = (s) => ({ balance: { ...s.balance }, seq: { ...s.seq }, supply: s.supply, rewardAddress: { ...s.rewardAddress }, names: { ...s.names }, height: s.height || 0, score: Object.fromEntries(Object.entries(s.score).map(([k, v]) => [k, { ...v }])) });

// Applies tx `t` to state `s`; returns null on success or a reason code (English, same codes as the Rust core).
export function applyTx(s, t, cfg) {
  if (!t || typeof t !== 'object') return 'sig';
  const strict = feeRuleOn(s, cfg);
  if (strict) { const allowed = ALLOWED_FIELDS[t.tur]; if (!allowed) return 'kind'; if (Object.keys(t).some((k) => !allowed.includes(k)) || JSON.stringify(t).length > TX_SIZE) return 'format'; }
  if (!txSigOk(t, t.gon)) return 'sig';
  if ((s.seq[t.gon] || 0) !== t.sira) return 'seq';
  if (t.tur === 'para') {
    if (!Number.isSafeInteger(t.miktar) || t.miktar <= 0 || !Number.isSafeInteger(t.ucret) || t.ucret < 0) return 'amount';
    if (strict && !ADDRESS_RE.test(t.al || '')) return 'recipient';
    if (strict && t.ucret < (cfg.minFee ?? MIN_FEE)) return 'fee';
    if ((s.balance[t.gon] || 0) < t.miktar + t.ucret) return 'balance';
    s.balance[t.gon] -= t.miktar + t.ucret; s.balance[t.al] = (s.balance[t.al] || 0) + t.miktar;
  } else if (t.tur === 'deneme') {
    if (!cfg.probers.includes(t.gon)) return 'unauthorized';
    if (!(t.is in s.score)) return 'work';
    if (strict && (!ADDRESS_RE.test(t.dugum || '') || typeof t.basari !== 'boolean')) return 'format';
    const p = s.score[t.is][t.dugum] ?? (cfg.scoreHeight && (s.height || 0) >= cfg.scoreHeight ? 0.5 : 0.7);
    s.score[t.is][t.dugum] = p * 0.9 + (t.basari ? 0.1 : 0);
  } else if (t.tur === 'bag') {
    if (!/^[0-9a-f]{88}$/.test(t.odul || '')) return 'reward';
    if (strict && !(Number.isSafeInteger(t.damga) && t.damga >= 0 && workOk(sha(body(t)), BIND_BITS))) return 'stamp';
    (s.rewardAddress ??= {})[t.gon] = t.odul;
  } else if (t.tur === 'isim') {
    if (typeof t.isim !== 'string' || !NAME_RE.test(t.isim)) return 'name-format';
    const h = s.height || 0, rec = s.names?.[t.isim], live = rec && rec.expiry >= h, price = namePrice(t.isim);
    if (live && rec.owner !== t.gon) return 'name-taken';
    if ((s.balance[t.gon] || 0) < price) return 'balance';
    s.balance[t.gon] -= price; s.supply -= price;
    (s.names ??= {})[t.isim] = { owner: t.gon, expiry: (live ? rec.expiry : h) + NAME_YEAR };
  } else if (t.tur === 'devir') {
    const h = s.height || 0; if (!(cfg.transferHeight && h >= cfg.transferHeight)) return 'kind';
    if (typeof t.isim !== 'string' || !NAME_RE.test(t.isim) || !ADDRESS_RE.test(t.al || '')) return 'format';
    if (!Number.isSafeInteger(t.ucret) || t.ucret < (cfg.minFee ?? MIN_FEE)) return 'fee';
    const rec = s.names?.[t.isim]; if (!rec || rec.expiry < h || rec.owner !== t.gon) return 'name-owner';
    if ((s.balance[t.gon] || 0) < t.ucret) return 'balance';
    s.balance[t.gon] -= t.ucret; s.names[t.isim] = { owner: t.al, expiry: rec.expiry };
  } else return 'kind';
  s.seq[t.gon] = t.sira + 1;
  return null;
}
// Block payout list: everyone computes it the same way from the state. Insertion order is part of the block hash.
export function computePayouts(s, height, miner, fees) {
  const total = blockReward(height), out = {};
  let paid = 0;
  for (const [work, perTenThousand] of Object.entries(WORK_SHARE)) {
    const eligible = Object.entries(s.score[work]).filter(([, p]) => p >= SCORE_THRESHOLD).sort(([a], [b]) => (a < b ? -1 : 1));
    const scoreSum = eligible.reduce((acc, [, p]) => acc + p, 0), pool = Math.floor(total * perTenThousand / 10000);
    if (!scoreSum) continue;
    for (const [address, p] of eligible) { const m = Math.floor(pool * p / scoreSum), to = s.rewardAddress?.[address] || address; if (m) { out[to] = (out[to] || 0) + m; paid += m; } }
  }
  out[miner] = (out[miner] || 0) + (total - paid) + fees;
  return out;
}

// In-memory reference chain (port of the prototype's `Dugum`). Used by suites to mine blocks locally, check
// tx/block acceptance and finality locks without a running node.
// Blocks keep their protocol field names (yukseklik, onceki, kazan, zorluk, txler, odeme, nonce, zaman, is, hash).
export class ReferenceChain {
  constructor(options) {
    this.config = { difficulty: 10, probers: [], lockMembers: [], ...options };
    this.blocks = new Map(); this.states = new Map([['0', emptyState()]]);
    this.heights = new Map([['0', 0]]); this.totalWork = new Map([['0', 0]]); this.tip = '0'; this.locks = new Map(); this.pending = [];
    this.stateOrder = []; this.lockHeight = 0; this.lockTip = null;
  }
  state() { return this.states.get(this.tip); }
  now() { return this.config.now ? this.config.now() : Date.now(); }
  timed(height) { return !!this.config.timedHeight && height >= this.config.timedHeight; }
  // expected work for a block on top of `prev`: total work of the last window intervals scaled to their duration
  nextWork(prev) {
    const initial = this.config.initialWork ?? 2 ** this.config.difficulty, target = this.config.blockTime ?? BLOCK_TIME, N = this.config.window ?? WINDOW, l = [];
    for (let x = prev; x !== '0' && l.length <= N; x = this.blocks.get(x).onceki) { const b = this.blocks.get(x); if (b.zaman === undefined) break; l.push(b); }
    if (l.length < 4) return initial;
    const n = l.length - 1, span = Math.max(n * target / 4, Math.min(n * target * 4, l[0].zaman - l[n].zaman));
    let sum = 0; for (let i = 0; i < n; i++) sum += l[i].is;
    return Math.max(16, Math.round(sum * target / span));
  }
  nextTime(prev) { const p = this.blocks.get(prev); return Math.max(this.now(), p && p.zaman !== undefined ? p.zaman + 1 : 0); }
  path(h) { const out = []; for (let x = h; x !== '0'; x = this.blocks.get(x).onceki) out.push(x); return out; }
  addTx(t) {
    if (this.queueTip !== this.tip || this.queueLen !== this.pending.length) { this.queueState = copyState(this.state()); this.queueState.height = this.heights.get(this.tip) + 1; this.pending = this.pending.filter((x) => !applyTx(this.queueState, x, this.config)); this.queueTip = this.tip; this.queueLen = this.pending.length; }
    const r = applyTx(this.queueState, t, this.config); if (!r) { this.pending.push(t); this.queueLen++; } return r;
  }
  mine(miner, maxTx = 50) {
    const s = copyState(this.state()), chosen = []; let fees = 0; s.height = this.heights.get(this.tip) + 1;
    for (const t of this.pending) { if (chosen.length >= maxTx) break; if (!applyTx(s, t, this.config)) { chosen.push(t); fees += txFee(t); } }
    const height = this.heights.get(this.tip) + 1;
    const payouts = computePayouts(this.state(), height, miner, fees);
    const b = { yukseklik: height, onceki: this.tip, kazan: miner, zorluk: this.config.difficulty, txler: chosen, odeme: payouts, nonce: 0 };
    if (this.timed(height)) { b.zaman = this.nextTime(this.tip); b.is = this.nextWork(this.tip); }
    for (;;) { const h = blockHash(b); if (b.is !== undefined ? workEnough(h, b.is) : workOk(h, b.zorluk)) { b.hash = h; return b; } b.nonce++; }
  }
  accept(b) {
    if (this.blocks.has(b.hash)) return 'exists';
    if (blockHash(b) !== b.hash) return 'hash';
    const timed = this.timed(b.yukseklik);
    if (!timed) { if (b.zaman !== undefined || b.is !== undefined) return 'rules'; if (b.zorluk < this.config.difficulty || !workOk(b.hash, b.zorluk)) return 'bad-pow'; }
    const before = this.states.get(b.onceki); if (!before) return 'unknown-parent';
    if (b.yukseklik !== this.heights.get(b.onceki) + 1) return 'height';
    if (timed) {
      if (!Number.isSafeInteger(b.zaman) || !Number.isSafeInteger(b.is)) return 'rules';
      const parent = this.blocks.get(b.onceki);
      if (parent && parent.zaman !== undefined && b.zaman <= parent.zaman) return 'time-behind';
      const ahead = this.config.timeHeight && b.yukseklik >= this.config.timeHeight ? (this.config.aheadLimit ?? AHEAD_NARROW) : AHEAD_LIMIT;
      if (b.zaman > this.now() + ahead) return 'time-ahead';
      if (b.is !== this.nextWork(b.onceki) || !workEnough(b.hash, b.is)) return 'bad-pow';
    }
    const s = copyState(before); s.height = b.yukseklik; let fees = 0;
    for (const t of b.txler) { const r = applyTx(s, t, this.config); if (r) return 'tx-' + r; fees += txFee(t); }
    const correct = computePayouts(before, b.yukseklik, b.kazan, fees), sorted = (o) => JSON.stringify(Object.entries(o).sort(([x], [y]) => (x < y ? -1 : 1)));
    if (sorted(correct) !== sorted(b.odeme)) return 'payouts';
    let minted = 0;
    for (const [a, m] of Object.entries(correct)) { s.balance[a] = (s.balance[a] || 0) + m; minted += m; }
    s.supply += minted - fees;
    this.blocks.set(b.hash, b); this.states.set(b.hash, s); this.heights.set(b.hash, b.yukseklik); this.stateOrder.push([b.yukseklik, b.hash]); this.totalWork.set(b.hash, this.totalWork.get(b.onceki) + (timed ? b.is : 2 ** b.zorluk));
    if (this.totalWork.get(b.hash) > this.totalWork.get(this.tip) && this.isLocked(b.hash)) this.switchTip(b.hash);
    this.prune();
    return null;
  }
  // states below the highest lock (or stateDepth blocks under the tip) are dropped; blocks are kept
  prune() {
    const floor = Math.max(this.heights.get(this.tip) - (this.config.stateDepth ?? 300), this.lockHeight);
    while (this.stateOrder.length && this.stateOrder[0][0] < floor) this.states.delete(this.stateOrder.shift()[1]);
    if (floor > 0) this.states.delete('0');
  }
  isAncestor(a, descendant) { let x = descendant; const ha = this.heights.get(a); while (x !== '0' && this.heights.get(x) > ha) x = this.blocks.get(x).onceki; return x === a; }
  isLocked(h) { return !this.lockTip || this.isAncestor(this.lockTip, h); }
  switchTip(h) {
    const nb = this.blocks.get(h);
    if (nb.onceki === this.tip) {
      const included = new Set(nb.txler.map((t) => t.imza)); this.tip = h;
      if (included.size) this.pending = this.pending.filter((t) => !included.has(t.imza));
      return;
    }
    const oldPath = new Set(this.path(this.tip)), newPath = new Set(this.path(h));
    const back = [...oldPath].filter((x) => !newPath.has(x)).flatMap((x) => this.blocks.get(x).txler);   // txs of the dropped fork return to the queue
    const included = new Set([...newPath].flatMap((x) => this.blocks.get(x).txler.map((t) => t.imza)));
    this.tip = h;
    this.pending = [...back, ...this.pending].filter((t) => !included.has(t.imza));
  }
  // finality lock: more than 2/3 of lockMembers sign "kilit|" + hash
  lock(h, sigs) {
    const text = 'kilit|' + h, valid = new Set();
    for (const { adres: address, imza: sig } of sigs) {
      if (!this.config.lockMembers.includes(address) || !sigFormatOk(address, sig)) continue;
      try { if (sigStrict(address, sig) && edVerify(null, Buffer.from(text), publicKeyOf(address), Buffer.from(sig, 'hex'))) valid.add(address); } catch {}
    }
    if (valid.size * 3 <= this.config.lockMembers.length * 2 || !this.blocks.has(h)) return false;
    this.locks.set(h, true);
    if (this.heights.get(h) > this.lockHeight) { this.lockHeight = this.heights.get(h); this.lockTip = h; }
    if (!this.isAncestor(h, this.tip)) this.switchTip(h);
    return true;
  }
}

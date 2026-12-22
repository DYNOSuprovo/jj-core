// Peer-to-peer robustness test (TEST-PLAN.md 3b, FEATURES.md "PR 4"; ideas from bitcoin/bitcoin test/functional/p2p_*.py, no code copied).
// Rust nodes on this machine, ONLY ports 7740-7779 (nodes 7740-7749, their site gateways 7750-7759, public port 7761, probe counters 7762-7763
// and 7773-7776, miner endpoint 7770, fake peers 7771-7772, standalone stratum 7778; 7779 is kept closed as the "dead" address). Temporary folder; no outside network.
//   1) internal port: every body limit at the limit and one byte over (F085/F132), header limit, broken JSON -> "broken" (F133),
//      truncated / idle / garbage requests; remaining public-port GET/POST allow list (F136); mail and envelope limits and dedup (F223, F227)
//   2) 503 {"hata":"opening"} while the node is still opening, /time answers meanwhile (F131)
//   3) peer flooding: hundreds of /peer announcements; the candidate list is bounded and recovers
//   4) sync from scratch: a node with an empty folder downloads a 500-block chain (made by the test, with transfers) and ends identical
//   5) a peer that lies about its tip (height 10,000,000, never serves the block, malformed chunked replies, a 5000-entry /peers list)
//   6) eclipse: a node connected only to an attacker follows the attacker's valid but lighter chain (served with chunked encoding, F151);
//      when an honest peer appears it moves to the honest chain
//   7) late joining node with block push impossible gets the site and the stamped mailbox announcement by polling (F121/F159, F110/F160);
//      100 pending txs per sender (F081)
//   8) miner endpoint (node --stratum and the standalone stratum binary): getjob (F286), "Unknown job" (F288), 64 KB line limit (F291)
// Lines marked KNOWN DEFECT are real findings; they are printed and not counted as failures.
// Usage: node tests/e2e/p2p-robustness-test.mjs   (needs target/release/node and target/release/stratum: cargo build --release)
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomBytes, createHash } from 'node:crypto';
import net from 'node:net';
import http from 'node:http';
import { wallet, transferTx, findStamp, hash, ReferenceChain, UNIT, MIN_FEE, MAILBOX_BITS } from './lib/protocol.mjs';
import { waitUntil } from './lib/wait.mjs';
import { siteManifest, deriveMailbox, mailboxManifest } from './lib/mailbox.mjs';
import { writeAddress } from './lib/address.mjs';
import { joinArgs } from './lib/rules.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), STRATUM = bin('stratum');
const temp = mkdtempSync(join(tmpdir(), 'jj-p2p-robustness-')), procs = new Map(), servers = [], sockets = [];
let passed = 0, failed = 0, known = 0;
const check = (name, cond, extra = '') => { if (cond) { passed++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
// cond = the CORRECT behaviour. While the defect is present it prints KNOWN DEFECT (not a failure); once fixed it counts as ok.
const knownDefect = (name, cond, why, extra = '') => { if (cond) { passed++; console.log('  ok     ' + name + '  (was a known defect; it passes now: remove the mark)'); } else { known++; console.log('  KNOWN DEFECT  ' + name + '  -> ' + why + (extra ? '  ' + extra : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const u = (port) => 'http://127.0.0.1:' + port;
const hex = (n) => randomBytes(n).toString('hex');
const sha = (b) => createHash('sha256').update(b).digest('hex');
const kb = (n) => (n >= 1048576 ? (n / 1048576) + ' MB' : (n / 1024) + ' KB');
const get = async (url, timeout = 5000) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(timeout) }); return r.ok ? await r.json() : null; } catch { return null; } };
const getBuf = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return r.ok ? Buffer.from(await r.arrayBuffer()) : null; } catch { return null; } };
const timedGet = async (url, timeout = 5000) => { const t0 = Date.now(); const j = await get(url, timeout); return { j, ms: Date.now() - t0 }; };
const status = async (url, options = {}) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000), ...options }); await r.arrayBuffer(); return r.status; } catch { return 0; } };
const post = async (url, body, timeout = 10000) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(timeout) }); return { code: r.status, ...(await r.json()) }; } catch (e) { return { code: 0, hata: String(e) }; } };
const until = async (cond, ms, step = 300) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return Date.now() - t; await sleep(step); } return -1; };
const dirOf = (port) => join(temp, 'd' + port);
// Nodes run with --p2p-encryption off: the fake peers below (liar, eclipse attacker, sentinels) speak plain HTTP like an old node,
// and this suite tests plain peer handling. The Noise transport has its own suite (p2p-encryption-test.mjs).
const start = (port, options) => { mkdirSync(dirOf(port), { recursive: true }); const p = spawn(NODE, ['--port', String(port), '--name', 'n' + port, '--data', dirOf(port), '--difficulty', '8', '--p2p-encryption', 'off', ...options], { stdio: 'ignore' }); procs.set(port, p); return p; };
const stop = async (port) => { procs.get(port)?.kill(); procs.delete(port); await sleep(700); };
const ready = (port) => until(async () => !!(await get(u(port) + '/tip')), 30000);
const tip = (port) => get(u(port) + '/tip');

// raw TCP request: writes `data` (string, Buffer or a list of them), optionally half-closes, resolves when the node closes the connection.
// { code, json, bytes (reply size), ms, timedOut }
function raw(port, data, { end = false, timeout = 15000 } = {}) {
  return new Promise((resolve) => {
    const t0 = Date.now(), parts = []; let done = false;
    const s = net.connect(port, '127.0.0.1');
    const finish = (timedOut) => {
      if (done) return; done = true; clearTimeout(timer); s.destroy();
      const buf = Buffer.concat(parts), i = buf.indexOf('\r\n\r\n'), head = i >= 0 ? buf.subarray(0, i).toString('latin1') : '';
      let json = null; try { json = JSON.parse(buf.subarray(i + 4).toString()); } catch {}
      resolve({ code: +(head.split(' ')[1] || 0), json, bytes: buf.length, ms: Date.now() - t0, timedOut });
    };
    const timer = setTimeout(() => finish(true), timeout);
    s.on('connect', () => { for (const p of [].concat(data)) s.write(p); if (end) s.end(); });
    s.on('data', (d) => parts.push(d));
    s.on('error', () => {});
    s.on('close', () => finish(false));
  });
}
const request = (method, path, body = null) => { const b = body == null ? Buffer.alloc(0) : Buffer.isBuffer(body) ? body : Buffer.from(body); return Buffer.concat([Buffer.from(`${method} ${path} HTTP/1.1\r\nHost: 127.0.0.1\r\n${body == null ? '' : `Content-Length: ${b.length}\r\n`}\r\n`), b]); };
const padded = (n) => Buffer.from('{}' + ' '.repeat(n - 2));                         // valid JSON of exactly n bytes
const headOnly = (method, path, length) => `${method} ${path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: ${length}\r\n\r\n`;
const headerBlock = (total) => { const a = 'GET /tip HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pad: ', z = '\r\n\r\n'; return a + 'a'.repeat(total - a.length - z.length) + z; };

// minimal HTTP/1.0 server for fake peers (the node asks with HTTP/1.0 and reads until the connection closes)
function fakePeer(port, handler) {
  const srv = net.createServer((s) => {
    sockets.push(s); s.on('error', () => {});
    let buf = Buffer.alloc(0);
    const onData = (d) => {
      buf = Buffer.concat([buf, d]); const i = buf.indexOf('\r\n\r\n'); if (i < 0) return;
      const head = buf.subarray(0, i).toString('latin1'), len = +(head.match(/content-length:\s*(\d+)/i)?.[1] || 0);
      if (buf.length < i + 4 + len) return;
      s.off('data', onData);
      const [method, path] = head.split('\r\n')[0].split(' ');
      handler({ method, path, body: buf.subarray(i + 4, i + 4 + len).toString() }, s);
    };
    s.on('data', onData);
  });
  srv.listen(port, '127.0.0.1'); servers.push(srv); return srv;
}
const send = (s, code, obj) => { const b = Buffer.from(typeof obj === 'string' ? obj : JSON.stringify(obj)); s.end(Buffer.concat([Buffer.from(`HTTP/1.1 ${code} X\r\ncontent-type: application/json\r\ncontent-length: ${b.length}\r\nconnection: close\r\n\r\n`), b])); };
// chunked reply in random pieces with chunk extensions (exactly the header text the node looks for: "transfer-encoding: chunked")
const sendChunked = (s, obj) => {
  const b = Buffer.from(JSON.stringify(obj)), out = [Buffer.from('HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n')];
  for (let i = 0; i < b.length;) { const n = Math.min(b.length - i, 1 + Math.floor(Math.random() * 97)); out.push(Buffer.from(n.toString(16) + (Math.random() < 0.5 ? ';x=1' : '') + '\r\n'), b.subarray(i, i + n), Buffer.from('\r\n')); i += n; }
  out.push(Buffer.from('0\r\n\r\n')); s.end(Buffer.concat(out));
};
const BAD_CHUNKED = ['zz\r\n{}\r\n0\r\n\r\n', 'fffffffffffffffe\r\n{"tepe":1}\r\n0\r\n\r\n', 'ffffffffffffffffffff\r\n{}\r\n0\r\n\r\n', '40\r\n{"tepe":"x"}\r\n', '5\r\n{"tep', '-1\r\n{}\r\n0\r\n\r\n', '\r\n\r\n', '3\r\n{}\r\n0\r\n\r\n'];
const sendBadChunked = (s, n) => s.end('HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n' + BAD_CHUNKED[n % BAD_CHUNKED.length]);
// counts the probes (/tip) the node sends to an announced address; answers 404 so the address never becomes a peer
function sentinel(port) { const x = { hits: 0 }; x.srv = http.createServer((q, r) => { if (q.url.startsWith('/tip')) x.hits++; r.writeHead(404); r.end(); }).listen(port, '127.0.0.1'); servers.push(x.srv); return x; }
const closeServer = (srv) => new Promise((r) => { try { srv.close(() => r()); } catch { r(); } setTimeout(r, 500); });

// a valid chain made in this process (same rules as a node started with --block-time 1 --difficulty 8), blocks spaced exactly 1 s
const RULES = { timedHeight: 1, blockTime: 1000, window: 20, initialWork: 256, scoreHeight: 1 };
function makeChain(n, miner, payee, startTime) {
  let clock = startTime;
  const rc = new ReferenceChain({ difficulty: 8, ...RULES, now: () => clock }), blocks = [];
  for (let i = 0; i < n; i++) {
    if (payee && i >= 5 && i % 10 === 0) { const r = rc.addTx(transferTx(miner, payee.address, UNIT, 0, rc.state().seq[miner.address] || 0)); if (r) throw new Error('reference chain refused its own tx: ' + r); }
    const b = rc.mine(miner.address), r = rc.accept(b);
    if (r) throw new Error('reference chain refused its own block: ' + r);
    blocks.push(b); clock += 1000;
  }
  return blocks;
}

// line-delimited JSON client for the miner endpoint
function stratumClient(port) {
  const s = net.connect(port, '127.0.0.1'), lines = [], waiters = new Set(); let buf = '', closed = false;
  const opened = new Promise((r) => { s.on('connect', r); s.on('close', r); });
  s.on('data', (d) => { buf += d; let i; while ((i = buf.indexOf('\n')) >= 0) { let v = null; try { v = JSON.parse(buf.slice(0, i)); } catch {} lines.push(v); buf = buf.slice(i + 1); } for (const w of [...waiters]) w(); });
  s.on('error', () => {}); s.on('close', () => { closed = true; for (const w of [...waiters]) w(); });
  const waitFor = (pred, timeout) => new Promise((resolve) => {
    let over = false; const finish = (v) => { if (over) return; over = true; clearTimeout(t); waiters.delete(look); resolve(v); };
    const look = () => { const v = lines.find(pred); if (v) finish(v); else if (closed) finish(null); };
    const t = setTimeout(() => finish(null), timeout); waiters.add(look); look();
  });
  return {
    call: async (obj, timeout = 6000) => { await opened; if (closed) return null; s.write(JSON.stringify(obj) + '\n'); return waitFor((v) => v && v.id === obj.id, timeout); },
    write: async (x) => { await opened; if (!closed) s.write(x); },
    closedWithin: (ms) => new Promise((resolve) => { const t0 = Date.now(); const iv = setInterval(() => { if (closed || Date.now() - t0 > ms) { clearInterval(iv); resolve(closed ? Date.now() - t0 : -1); } }, 50); }),
    lines, close: () => s.destroy(), get closed() { return closed; },
  };
}
const portOpen = (port) => new Promise((r) => { const s = net.connect(port, '127.0.0.1', () => { s.destroy(); r(true); }); s.on('error', () => r(false)); });

const [N1, LOADING, P, H, S, V, E, A, LJ, R] = [7740, 7741, 7742, 7743, 7744, 7745, 7746, 7747, 7748, 7749];
const [PUB, LIST1, LIST26, MINER_PORT, LIAR, MAL, SA, SB, SC, SD, STRATUM_PORT, DEAD] = [7761, 7762, 7763, 7770, 7771, 7772, 7773, 7774, 7775, 7776, 7778, 7779];

try {
  // ---------------------------------------------------------------- shared honest chain: H loads 500 blocks made here, then keeps mining
  const hw = wallet(), hx = wallet(), H_BLOCKS = 500;
  const t0 = Date.now(), hChain = makeChain(H_BLOCKS, hw, hx, Date.now() - (H_BLOCKS + 40) * 1000);
  mkdirSync(dirOf(H), { recursive: true });
  writeFileSync(join(dirOf(H), 'rules.json'), JSON.stringify(RULES));
  writeFileSync(join(dirOf(H), 'zincir.jsonl'), hChain.map((b) => JSON.stringify(b)).join('\n') + '\n');
  console.log(`made a ${H_BLOCKS}-block chain with ${Math.floor((H_BLOCKS - 5) / 10)} transfers in ${Date.now() - t0} ms`);
  start(H, ['--rate', '400', '--discovery-interval', '2', '--reward', hw.address]);
  start(N1, ['--block-time', '1', '--rate', '4000', '--public-port', String(PUB), '--public-ip', '127.0.0.1']);
  await ready(H); await ready(N1);
  const hLoaded = await tip(H);
  check(`H loaded the ${H_BLOCKS}-block chain from disk and mines on top (height ${hLoaded?.yukseklik})`, hLoaded?.yukseklik >= H_BLOCKS && !!(await get(u(H) + '/block/' + hChain[H_BLOCKS - 1].hash)), JSON.stringify(hLoaded));
  const hRules = await get(u(H) + '/rules');

  // ---------------------------------------------------------------- 1) internal port
  console.log('1) malformed, oversized and truncated requests on the internal port');
  const idle = raw(N1, [], { timeout: 20000 });                                              // sends nothing
  const stalled = raw(N1, 'POST /peer HTTP/1.1\r\nHost: x\r\nContent-Length: 1000\r\n\r\n{"kimden":', { timeout: 20000 });     // body never completed
  const LIMITS = [['/mail', 600 * 1024], ['/file', 9 * 1024 * 1024], ['/site', 9 * 1024 * 1024], ['/peer', 256 * 1024], ['/envelope', 256 * 1024], ['/block', 256 * 1024], ['/mailbox-of', 256 * 1024]];
  for (const [path, limit] of LIMITS) {
    const at = await raw(N1, request('POST', path, padded(limit)), { timeout: 30000 });
    const over = await raw(N1, headOnly('POST', path, limit + 1));
    check(`POST ${path}: a ${kb(limit)} body is read and handled (${at.code} ${JSON.stringify(at.json)}); ${limit + 1} bytes -> 400 "too-large"`, at.code > 0 && at.json?.hata !== 'too-large' && over.code === 400 && over.json?.hata === 'too-large', JSON.stringify([at.code, at.json, over.code, over.json]));
  }
  const getOver = await raw(N1, headOnly('GET', '/status', 256 * 1024 + 1));
  check('GET with a 256 KB + 1 Content-Length -> 400 "too-large"', getOver.code === 400 && getOver.json?.hata === 'too-large', JSON.stringify([getOver.code, getOver.json]));
  // /tx: up to 8 KB, and up to 48 KB for a prober record only (tests in src/node.rs)
  const [tx8, tx8p, tx48p] = [await raw(N1, request('POST', '/tx', padded(8192))), await raw(N1, request('POST', '/tx', padded(8193))), await raw(N1, headOnly('POST', '/tx', 48 * 1024 + 1))];
  check('POST /tx: 8192 bytes are handled; 8193 bytes that are no prober record, and any 49153 bytes -> "too-large"', tx8.code > 0 && tx8.json?.hata !== 'too-large' && tx8p.json?.hata === 'too-large' && tx48p.json?.hata === 'too-large', JSON.stringify([tx8, tx8p, tx48p]));
  const viaQuery = await raw(N1, request('POST', '/tx?via=query', padded(8193)));
  check('#33 the 8 KB /tx limit also holds with a query string (POST /tx?via=query, 8193 bytes -> "too-large")', viaQuery.json?.hata === 'too-large', JSON.stringify([viaQuery.code, viaQuery.json]));
  const [h16, h16p, h40] = [await raw(N1, headerBlock(16384)), await raw(N1, headerBlock(16385)), await raw(N1, headerBlock(40000))];
  check('a header block of exactly 16384 bytes is accepted (GET /tip -> 200)', h16.code === 200, JSON.stringify(h16));
  check('#34 a header block of 16385 bytes is refused (connection closed, no reply)', h16p.bytes === 0 && !h16p.timedOut, `reply ${h16p.code} ${JSON.stringify(h16p)}`);
  check('a 40000-byte header block is refused: the node closes the connection without a reply', h40.bytes === 0 && !h40.timedOut, JSON.stringify(h40));
  const broken = [['/tx', '{"tx":'], ['/mail', 'not json'], ['/block', '{"blok":{"a":1,}}'], ['/peer', Buffer.from([0x7b, 0x22, 0xff, 0xfe, 0x22, 0x3a, 0x31, 0x7d])], ['/envelope', '{"etiket":"00"'], ['/bind', '{']];
  const rb = await Promise.all(broken.map(([p, b]) => raw(N1, request('POST', p, b))));
  check('F133 broken JSON bodies get 400 "broken" (' + broken.map((x) => x[0]).join(', ') + '; /peer with invalid UTF-8)', rb.every((r) => r.code === 400 && r.json?.hata === 'broken'), JSON.stringify(rb.map((r) => [r.code, r.json])));
  const empty = await raw(N1, request('POST', '/peer', ''));
  check('an empty POST body counts as {} (POST /peer, Content-Length 0 -> 200)', empty.code === 200 && empty.json?.tamam === true, JSON.stringify(empty));
  const garbage = Buffer.concat([randomBytes(3000).map((b) => (b === 13 || b === 10 ? 32 : b)), Buffer.from('\r\n\r\n')]);
  const [bare, noVersion, junk] = [await raw(N1, '\r\n\r\n'), await raw(N1, 'GET /tip\r\n\r\n'), await raw(N1, garbage)];
  check('requests without method/path, without HTTP version or with a binary request line still get an answer (404 / 200 / any)', bare.code === 404 && noVersion.code === 200 && junk.code > 0, JSON.stringify([bare.code, noVersion.code, junk.code]));
  const cut = await raw(N1, 'POST /peer HTTP/1.1\r\nHost: x\r\nContent-Length: 1000\r\n\r\n{"kimden":', { end: true });
  check(`a body shorter than its Content-Length, then end of stream: closed without a reply (${cut.ms} ms)`, cut.bytes === 0 && !cut.timedOut && cut.ms < 3000, JSON.stringify(cut));
  console.log('  F136 public port: the rest of the allow list');
  const addr = wallet().address, h64 = hex(32), tag24 = hex(12);
  const publicGets = ['/metrics', '/metrics.json', '/time', '/confirmed', '/binds', '/sites', '/mailboxes', '/mailboxes-stamped', '/mail-summary', '/mail-summary?bucket=1', '/mail-ids?kind=mail&bucket=0', '/mail-fetch?kind=zarf&k=' + '0'.repeat(16),
    '/block/' + h64, '/bind/test.eth', '/name/abc', '/names/' + addr, '/seq/' + addr, '/mail/' + tag24, '/envelope/' + tag24, '/file/' + h64, '/site/' + addr, '/site-proof/' + h64 + '?salt=' + hex(16), '/mailbox-of/' + addr, '/binds-by-address/' + addr];
  const pg = []; for (const p of publicGets) pg.push(await status(u(PUB) + p));          // one at a time: the public port allows 8 connections per address
  check(`${publicGets.length} public GET paths pass the public port (200 or 404, never 403)`, pg.every((c) => c === 200 || c === 404), JSON.stringify(publicGets.map((p, i) => [p.split('?')[0].slice(0, 20), pg[i]]).filter((x) => x[1] === 403 || x[1] === 0)));
  const publicPosts = ['/peer', '/block', '/finality', '/tx', '/file', '/site', '/mailbox-of', '/mail', '/envelope'];
  const pp = []; for (const p of publicPosts) pp.push(await status(u(PUB) + p, { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' }));
  check(`the ${publicPosts.length} node-to-node POST paths pass the public port (not 403)`, pp.every((c) => c > 0 && c !== 403), JSON.stringify(publicPosts.map((p, i) => [p, pp[i]])));
  const shut = []; for (const p of ['/s/abc/', '/wallet-requests', '/chain', '/bridge']) shut.push(await status(u(PUB) + p));
  check('control: /s/<site>/, /wallet-requests, /chain, /bridge stay closed on the public port (403)', shut.every((c) => c === 403), JSON.stringify(shut));

  console.log('  mail and message limits on one tag');
  const tagE = hex(12), envs = Array.from({ length: 205 }, () => ({ etiket: tagE, zarf: { iv: hex(12), icerik: hex(30) } }));
  const re = []; for (let i = 0; i < envs.length; i += 25) re.push(...await Promise.all(envs.slice(i, i + 25).map((z) => post(u(N1) + '/envelope', z))));
  const storedE = (await get(u(N1) + '/envelope/' + tagE)) || [];
  check(`205 different messages to one tag: all answered ok, exactly 200 stored (${storedE.length})`, re.every((r) => r.tamam === true) && storedE.length === 200, JSON.stringify(re.filter((r) => !r.tamam).slice(0, 2)));
  const tagM = hex(12), mails = Array.from({ length: 501 }, () => ({ etiket: tagM, zarf: { iv: hex(12), icerik: hex(40) } }));
  const rm = []; for (let i = 0; i < mails.length; i += 50) rm.push(...await Promise.all(mails.slice(i, i + 50).map((m) => post(u(N1) + '/mail', m))));
  const storedM = (await get(u(N1) + '/mail/' + tagM)) || [];
  check(`F227 501 different mails to one tag: 500 stored, one "mailbox-full" (${rm.filter((r) => r.tamam).length} ok, ${rm.filter((r) => r.hata === 'mailbox-full').length} full)`, rm.filter((r) => r.tamam).length === 500 && rm.filter((r) => r.hata === 'mailbox-full').length === 1 && storedM.length === 500);
  const tagD = hex(12), iv = hex(12), prefix32 = hex(16), m1 = { etiket: tagD, zarf: { iv, icerik: prefix32 + hex(20) } }, m2 = { etiket: tagD, zarf: { iv, icerik: prefix32 + hex(20) } };
  const d1 = [await post(u(N1) + '/mail', m1), await post(u(N1) + '/mail', m1)];
  const count = async (t, z) => ((await get(u(N1) + '/mail/' + t)) || []).filter((x) => x.zarf?.icerik === z.icerik).length;
  check('F223 the same mail twice: both answered ok, stored once', d1.every((r) => r.tamam) && (await count(tagD, m1.zarf)) === 1, JSON.stringify(d1));
  const d2 = await post(u(N1) + '/mail', m2);
  check('#35 a DIFFERENT mail that only shares tag, iv and the first 32 content characters is stored too', d2.tamam === true && (await count(tagD, m2.zarf)) === 1 && (await count(tagD, m1.zarf)) === 1, `reply ${JSON.stringify(d2)}`);
  const tagF = hex(12), prefix48 = hex(24), z1 = { etiket: tagF, zarf: { icerik: prefix48 + hex(10) } }, z2 = { etiket: tagF, zarf: { icerik: prefix48 + hex(10) } };
  await post(u(N1) + '/envelope', z1); await post(u(N1) + '/envelope', z2);
  const storedF = (await get(u(N1) + '/envelope/' + tagF)) || [];
  check('#35 a DIFFERENT message that only shares the tag and the first 48 content characters is stored too', storedF.some((x) => x.icerik === z2.zarf.icerik) && storedF.some((x) => x.icerik === z1.zarf.icerik), `stored ${storedF.length}`);

  const [ri, rs] = await Promise.all([idle, stalled]);
  check(`an idle connection is closed after the read timeout without a reply (${ri.ms} ms)`, ri.bytes === 0 && !ri.timedOut && ri.ms >= 8000 && ri.ms < 15000, JSON.stringify(ri));
  check(`a connection that never completes its body is closed after the read timeout without a reply (${rs.ms} ms)`, rs.bytes === 0 && !rs.timedOut && rs.ms >= 8000 && rs.ms < 15000, JSON.stringify(rs));
  const alive = await timedGet(u(N1) + '/tip');
  check(`after all of it the node answers at once (${alive.ms} ms) and keeps mining`, !!alive.j && alive.ms < 1000 && procs.get(N1).exitCode === null && await waitUntil(async () => (await tip(N1))?.yukseklik > alive.j.yukseklik, { most: 120 }));
  await stop(N1);

  // ---------------------------------------------------------------- 2) 503 while opening
  console.log('2) 503 while the node is still opening');
  start(LOADING, ['--peers', u(DEAD), '--mine', '0']);      // no rules on disk, no --block-time: the legacy join asks the (dead) peer for ~5 s, then opens; with --rules-hash it would not start
  let saw503 = null, timeWhileOpening = null, readyAt = -1; const tl0 = Date.now();
  while (Date.now() - tl0 < 30000) {
    const [s, t] = await Promise.all([raw(LOADING, `GET /status HTTP/1.1\r\nHost: 127.0.0.1:${LOADING}\r\n\r\n`, { timeout: 3000 }), raw(LOADING, 'GET /time HTTP/1.1\r\nHost: x\r\n\r\n', { timeout: 3000 })]);
    if (s.code === 503) { saw503 ??= s.json; if (t.code === 200 && typeof t.json?.saat === 'number') timeWhileOpening = t.json; }
    if (s.code === 200) { readyAt = Date.now() - tl0; break; }
    await sleep(100);
  }
  check('F131 while still opening, the node answers 503 {"hata":"opening"}', saw503?.hata === 'opening', JSON.stringify(saw503));
  check('/time answers 200 even while the node is opening', !!timeWhileOpening);
  check(`the node finishes opening and answers 200 (${readyAt} ms)`, readyAt > 0);
  await stop(LOADING);

  // ---------------------------------------------------------------- 3) peer flooding
  console.log('3) peer flooding: hundreds of /peer announcements');
  start(P, ['--block-time', '1', '--mine', '0', '--discovery-interval', '6']);
  await ready(P);
  const [sa, sb, sc, sd] = [sentinel(SA), sentinel(SB), sentinel(SC), sentinel(SD)];
  await post(u(P) + '/peer', { kimden: u(SA) });
  const ta = await until(async () => sa.hits > 0, 20000, 50);         // a discovery round just ran (it drained the candidate list)
  const dead = []; for (let a = 1; a <= 2; a++) for (let b = 1; b <= 200; b++) dead.push(`http://127.0.${a}.${b}:${DEAD}`);
  const tb0 = Date.now(); let slowest = 0, refused = 0;
  const announce = async (k) => { const t = Date.now(); const r = await post(u(P) + '/peer', { kimden: k }); slowest = Math.max(slowest, Date.now() - t); if (!r.tamam) refused++; };
  await announce(u(SC));                                                   // first in the list
  for (let i = 0; i < dead.length; i += 50) await Promise.all(dead.slice(i, i + 50).map(announce));
  await announce(u(SB));                                                   // 402nd in the same round
  const burst = Date.now() - tb0;
  const tc = await until(async () => sc.hits > 0, 20000, 50);
  await sleep(2500);
  check(`${dead.length + 2} announcements in ${burst} ms right after a discovery round; every one answered (slowest ${slowest} ms)`, ta >= 0 && refused === 0 && slowest < 2000, `refused ${refused}`);
  check('the first address announced was probed in the next round', tc >= 0);
  check('the candidate list is bounded: an address announced after 400 others in the same round was dropped, never probed', sb.hits === 0 && burst < 4000, `probes ${sb.hits}, burst ${burst} ms`);
  check('no dead or unanswering address entered the peer list', JSON.stringify(await get(u(P) + '/peers')) === '[]', JSON.stringify(await get(u(P) + '/peers')));
  await post(u(P) + '/peer', { kimden: u(SD) });
  const td = await until(async () => sd.hits > 0, 20000, 100);
  check(`after the flood a newly announced address is probed again (${td} ms): the list recovered`, td >= 0);
  await stop(P);
  for (const x of [sa, sb, sc, sd]) await closeServer(x.srv);

  // ---------------------------------------------------------------- 4) sync from scratch
  console.log('4) sync from scratch');
  start(S, ['--peers', u(H), ...await joinArgs(u(H)), '--mine', '0', '--discovery-interval', '2']);
  await ready(S);
  const ts = await until(async () => { const [a, b] = await Promise.all([tip(H), tip(S)]); return a && b && b.yukseklik >= H_BLOCKS && a.tepe === b.tepe; }, 90000);
  check(`a node with an empty folder synced the ${H_BLOCKS}+ block chain from its peer (${(ts / 1000).toFixed(1)} s)`, ts >= 0, JSON.stringify([await tip(H), await tip(S)]));
  let same = false, sameDetail = '';
  for (let i = 0; i < 15 && !same; i++) {
    const [a, b] = await Promise.all([get(u(H) + '/chain', 20000), get(u(S) + '/chain', 20000)]);
    same = !!a && !!b && a.length >= H_BLOCKS && JSON.stringify(a) === JSON.stringify(b); sameDetail = `${a?.length} vs ${b?.length} blocks`;
    if (!same) await sleep(400);
  }
  check(`its chain is identical to the peer's, block for block (${sameDetail})`, same, sameDetail);
  const [bh, bs] = [(await get(u(H) + '/status'))?.bakiye?.[hx.address], (await get(u(S) + '/status'))?.bakiye?.[hx.address]];
  check(`the transfers inside the chain gave the same balance on both (${bh / UNIT} JJ)`, bh > 0 && bh === bs, JSON.stringify([bh, bs]));
  await stop(S);

  // ---------------------------------------------------------------- 5) a peer that lies about its tip
  console.log('5) a peer that lies about its tip (height 10,000,000, never serves the block)');
  const FAKE_TIP = hex(32), firstListed = sentinel(LIST1), lateListed = sentinel(LIST26);
  const liarPeers = [u(LIST1), ...Array.from({ length: 24 }, (_, i) => `http://127.0.3.${i + 1}:${DEAD}`), u(LIST26), ...Array.from({ length: 5000 }, (_, i) => `http://127.${4 + (i >> 8)}.0.${(i & 255) + 1}:${DEAD}`)];
  let liarTips = 0, liarBlocks = 0, badChunkedServed = 0, chunkedServed = 0;
  fakePeer(LIAR, (q, s) => {
    const p = q.path.split('?')[0];
    if (p === '/rules') return send(s, 200, hRules);
    if (p === '/time') return send(s, 200, { saat: Date.now() });
    // the malformed reply comes first: the node holds its poll on the never-answered /block/ request, so only a couple of /tip
    // polls reach the liar in the measured window, and the check below needs the malformed replies to have actually been served
    if (p === '/tip') { const n = liarTips++; if (n % 3 === 0) { return sendBadChunked(s, badChunkedServed++); } if (n % 3 === 1) { chunkedServed++; return sendChunked(s, { tepe: FAKE_TIP, yukseklik: 10_000_000 }); } return send(s, 200, { tepe: FAKE_TIP, yukseklik: 10_000_000 }); }
    if (p.startsWith('/block/')) { liarBlocks++; return; }                       // never answers: the socket is held open
    if (p === '/peers') return send(s, 200, liarPeers);
    if (p === '/finality-votes' || p === '/pending' || p === '/sites' || p === '/mailboxes-stamped') return send(s, 200, []);
    return send(s, 404, { hata: 'none' });
  });
  start(V, ['--peers', `${u(H)},${u(LIAR)}`, ...await joinArgs(u(H)), '--mine', '0', '--discovery-interval', '2', '--address', u(DEAD)]);     // unreachable own address: H cannot push blocks to V, V catches up only by polling
  await ready(V);
  await until(async () => (await tip(V))?.yukseklik >= H_BLOCKS, 60000);
  const hv0 = (await tip(H)).yukseklik, lat = []; let maxV = 0; const tv0 = Date.now();
  while (Date.now() - tv0 < 25000) { const r = await timedGet(u(V) + '/tip'); lat.push(r.ms); maxV = Math.max(maxV, r.j?.yukseklik ?? 0); await sleep(500); }
  const vh = await until(async () => { const [a, b] = await Promise.all([tip(H), tip(V)]); return a && b && b.yukseklik >= a.yukseklik - 3 && !!(await get(u(H) + '/block/' + b.tepe)); }, 20000);
  const [hEnd, vEnd] = [await tip(H), await tip(V)];
  check(`with the lying peer next to it, V kept following the honest chain by polling (H ${hv0}->${hEnd?.yukseklik}, V ->${vEnd?.yukseklik}; liar asked ${liarTips} tips, ${liarBlocks} blocks)`, vh >= 0 && vEnd?.yukseklik >= hv0 + 10, JSON.stringify([hEnd, vEnd]));
  check('V never took the lying height', maxV < 1_000_000, String(maxV));
  check(`V's main port stayed responsive (slowest /tip ${Math.max(...lat)} ms over 25 s)`, Math.max(...lat) < 1000);
  check(`from the liar's 5026-entry /peers list only the first 20 are probed (entry 1 probed ${firstListed.hits}x, entry 26 never)`, firstListed.hits > 0 && lateListed.hits === 0, JSON.stringify([firstListed.hits, lateListed.hits]));
  const vPeers = (await get(u(V) + '/peers')) || [];
  check('V\'s peer list stayed {H, liar}', vPeers.length === 2 && vPeers.includes(u(H)) && vPeers.includes(u(LIAR)), JSON.stringify(vPeers));
  check(`malformed chunked replies did not take the node down (${Math.min(badChunkedServed, BAD_CHUNKED.length)} of the ${BAD_CHUNKED.length} malformed kinds served, ${chunkedServed} valid chunked replies)`, procs.get(V).exitCode === null && badChunkedServed >= 1 && chunkedServed >= 1);
  await stop(V);
  for (const x of [firstListed, lateListed]) await closeServer(x.srv);

  // ---------------------------------------------------------------- 6) eclipse
  console.log('6) eclipse: a node that knows only an attacker');
  const mw = wallet(), malChain = makeChain(100, mw, null, Date.now() - 700 * 1000), malBy = new Map(malChain.map((b) => [b.hash, b])), malTip = malChain[malChain.length - 1];
  let malChunked = 0;
  fakePeer(MAL, (q, s) => {
    const p = q.path.split('?')[0];
    if (p === '/rules') return send(s, 200, hRules);
    if (p === '/time') return send(s, 200, { saat: Date.now() });
    if (p === '/tip') { malChunked++; return sendChunked(s, { tepe: malTip.hash, yukseklik: malTip.yukseklik }); }
    if (p.startsWith('/block/')) { const b = malBy.get(p.slice(7)); if (!b) return send(s, 404, { hata: 'none' }); malChunked++; return sendChunked(s, b); }
    if (p === '/peers' || p === '/finality-votes' || p === '/pending' || p === '/sites' || p === '/mailboxes-stamped') return send(s, 200, []);     // hides every other node
    return send(s, 404, { hata: 'none' });
  });
  start(E, ['--peers', u(MAL), ...await joinArgs(u(H)), '--mine', '0', '--discovery-interval', '2', '--address', u(DEAD)]);
  await ready(E);
  const te = await until(async () => (await tip(E))?.tepe === malTip.hash, 60000);
  check(`eclipsed: E, knowing only the attacker, took the attacker's valid 100-block chain (${(te / 1000).toFixed(1)} s); every reply was chunked with chunk extensions (F151, ${malChunked} replies)`, te >= 0 && malChunked >= 100, JSON.stringify(await tip(E)));
  await post(u(E) + '/peer', { kimden: u(H) });                          // the honest node announces itself
  const tf = await until(async () => { const [a, b] = await Promise.all([tip(H), tip(E)]); return a && b && b.yukseklik >= a.yukseklik - 3 && !!(await get(u(H) + '/block/' + b.tepe)); }, 60000);
  check(`an honest peer appeared: E moved to the honest (heavier) chain (${(tf / 1000).toFixed(1)} s)`, tf >= 0, JSON.stringify([await tip(H), await tip(E)]));
  const [hc, ec] = [await get(u(H) + '/chain', 20000), await get(u(E) + '/chain', 20000)];
  check('E\'s chain is now block for block the honest chain; no attacker block left on it', !!hc && !!ec && ec.length >= H_BLOCKS && JSON.stringify(ec) === JSON.stringify(hc.slice(0, ec.length)) && !ec.some((b) => malBy.has(b.hash)), `${ec?.length} / ${hc?.length}`);
  check('E learned the honest node as a peer', ((await get(u(E) + '/peers')) || []).includes(u(H)));
  await stop(E);
  await stop(H);

  // ---------------------------------------------------------------- 7) late joining node (polling only)
  console.log('7) a late joining node gets sites and mailboxes by polling');
  const ow = wallet();
  start(A, ['--block-time', '1', '--fee-height', '1', '--rate', '4000', '--reward', ow.address]);
  await ready(A);
  await until(async () => (await get(u(A) + '/status'))?.bakiye?.[ow.address] >= 2 * UNIT, 60000);
  const files = { 'index.html': Buffer.from('<h1>late join ' + hex(8) + '</h1>'), 'style.css': Buffer.from('h1{color:#0D9488}/*' + hex(8) + '*/') };
  const man = siteManifest(ow, files, Date.now());
  const up = await Promise.all(Object.values(files).map((c) => post(u(A) + '/file', { icerik: c.toString('base64'), beyan: man })));
  const sp = await post(u(A) + '/site', { beyan: man });
  const mbOwner = wallet(), mb = deriveMailbox(randomBytes(64), 0), mman = mailboxManifest(mbOwner, mb.publicKey, 1), mstamp = findStamp('kutu|' + hash(JSON.stringify(mman)), MAILBOX_BITS);
  const mr = await post(u(A) + '/mailbox-of', { beyan: mman, damga: mstamp });
  const aPeers = await get(u(A) + '/peers');
  check('A (fee rule on) stored a 2-file site and a stamped mailbox announcement while it had no peers (nothing could be pushed)', up.every((r) => r.ozet) && sp.tamam === true && mr.tamam === true && JSON.stringify(aPeers) === '[]', JSON.stringify([up, sp, mr, aPeers]));
  start(LJ, ['--peers', u(A), ...await joinArgs(u(A)), '--mine', '0', '--peer-interval', '2', '--discovery-interval', '2']);
  await ready(LJ);
  const tj = await until(async () => { const s = await get(u(LJ) + '/site/' + ow.address); const ms = (await get(u(LJ) + '/mailboxes-stamped')) || []; return s?.beyan?.govde === man.govde && ms.some((x) => x.beyan?.govde === mman.govde && x.damga === mstamp); }, 60000);
  check(`F121/F110 the late node got the site manifest and the stamped mailbox announcement by polling (${(tj / 1000).toFixed(1)} s)`, tj >= 0, JSON.stringify([await get(u(LJ) + '/sites'), await get(u(LJ) + '/mailboxes-stamped')]));
  const lf = await Promise.all(Object.values(files).map((c) => getBuf(u(LJ) + '/file/' + sha(c))));
  check('the late node holds both site files byte for byte (fetched from the peer that served the manifest)', Object.values(files).every((c, i) => lf[i]?.equals(c)), JSON.stringify(lf.map((b) => b?.length)));
  const lm = await get(u(LJ) + '/mailbox-of/' + mbOwner.address);
  check('the late node serves the mailbox announcement (GET /mailbox-of/<owner>)', lm?.govde === mman.govde && lm?.imza === mman.imza);
  console.log('  F081 pending txs per sender');
  await stop(A);                                                            // no miner left: the queue cannot drain
  const seq0 = (await get(u(LJ) + '/seq/' + ow.address))?.sira ?? 0, to = wallet();
  let acc = 0, firstBad = null;
  for (let i = 0; i < 100; i++) { const r = await post(u(LJ) + '/tx', { tx: transferTx(ow, to.address, 1, MIN_FEE, seq0 + i) }); if (r.sonuc === null) acc++; else firstBad ??= r; }
  const r101 = await post(u(LJ) + '/tx', { tx: transferTx(ow, to.address, 1, MIN_FEE, seq0 + 100) });
  check(`F081 100 pending txs from one sender are accepted (${acc}); the 101st -> "queue-per-sender"`, acc === 100 && r101.sonuc === 'queue-per-sender', JSON.stringify([firstBad, r101]));
  await stop(LJ);

  // ---------------------------------------------------------------- 8) miner endpoint
  console.log('8) miner endpoint (node --stratum) and the standalone stratum program');
  const sw = wallet();
  start(R, ['--block-time', '3', '--randomx-height', '1', '--randomx-initial-work', '16', '--mine', '0', '--stratum', String(MINER_PORT)]);
  await ready(R); await until(() => portOpen(MINER_PORT), 15000);
  const runStratumChecks = async (port, label, login) => {
    const c = stratumClient(port);
    const nl = label === 'node' ? await c.call({ id: 1, jsonrpc: '2.0', method: 'getjob', params: {} }) : null;
    if (label === 'node') check(`${label}: getjob before login -> "Not logged in"`, nl?.error?.message === 'Not logged in', JSON.stringify(nl));
    const lg = await c.call({ id: 2, jsonrpc: '2.0', method: 'login', params: { login, pass: 'x', agent: 'p2p-robustness' } }), job = lg?.result?.job;
    check(`${label}: login returns a RandomX job (76-byte blob, seed hash, job id)`, lg?.result?.status === 'OK' && /^[0-9a-f]{152}$/.test(job?.blob || '') && /^[0-9a-f]{64}$/.test(job?.seed_hash || '') && !!job?.job_id, JSON.stringify(lg));
    const gj = await c.call({ id: 3, jsonrpc: '2.0', method: 'getjob', params: { id: lg?.result?.id } });
    check(`${label}: F286 getjob returns the current job`, /^[0-9a-f]{152}$/.test(gj?.result?.blob || '') && !!gj?.result?.job_id && gj?.result?.height === job?.height, JSON.stringify(gj));
    const uj = await c.call({ id: 4, jsonrpc: '2.0', method: 'submit', params: { id: lg?.result?.id, job_id: '987654321', nonce: '00000000', result: '00'.repeat(32) } });
    check(`${label}: F288 a result for a job never issued -> "Unknown job"`, uj?.error?.message === 'Unknown job', JSON.stringify(uj));
    const bad = await c.call({ id: 5, jsonrpc: '2.0', method: 'submit', params: { job_id: job?.job_id, nonce: 'zz' } }), um = await c.call({ id: 6, jsonrpc: '2.0', method: 'mine-for-me', params: {} });
    check(`${label}: malformed submit -> "Malformed submit"; unknown method -> "Unknown method"`, bad?.error?.message === 'Malformed submit' && um?.error?.message === 'Unknown method', JSON.stringify([bad, um]));
    const big = await c.call({ id: 7, jsonrpc: '2.0', method: 'keepalived', params: { pad: 'x'.repeat(60 * 1024) } });
    check(`${label}: a 60 KB line (under the 64 KB limit) is still answered`, big?.result?.status === 'KEEPALIVED', JSON.stringify(big)?.slice(0, 200));
    c.close();
    const f = stratumClient(port); await f.write('x'.repeat(70 * 1024));
    const closedIn = await f.closedWithin(5000);
    check(`${label}: F291 a 70 KB line without a newline -> the connection is closed (${closedIn} ms), no reply`, closedIn >= 0 && f.lines.length === 0);
    const again = stratumClient(port), lg2 = await again.call({ id: 8, jsonrpc: '2.0', method: 'login', params: { login, pass: 'x' } }); again.close();
    check(`${label}: the endpoint still serves new miners afterwards`, lg2?.result?.status === 'OK', JSON.stringify(lg2));
  };
  await runStratumChecks(MINER_PORT, 'node', writeAddress(sw.address));
  await stop(R);
  const st = spawn(STRATUM, ['--port', String(STRATUM_PORT)], { stdio: 'ignore' }); procs.set('stratum', st);
  const sOpen = await until(() => portOpen(STRATUM_PORT), 15000);
  check('the standalone stratum program opened its port', sOpen >= 0);
  if (sOpen >= 0) await runStratumChecks(STRATUM_PORT, 'stratum', 'any-login');
} catch (e) { failed++; console.log('  FAIL   unexpected error: ' + e.stack); }
finally {
  for (const p of procs.values()) p.kill();
  for (const s of sockets) s.destroy();
  for (const s of servers) try { s.close(); } catch {}
  await sleep(800);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
  console.log(`\n${passed} ok, ${failed} failed` + (known ? ` (${known} known defects, not counted)` : ''));
  process.exit(failed ? 1 : 0);
}

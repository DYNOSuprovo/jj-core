// Sync and RandomX attack test (Rust nodes on this machine, ports 7967-7969, attacker servers 7990-7992; does not touch the live network).
// In this test the attacker server runs on 127.0.0.1. Since a node with a public port never connects to private network addresses, the test nodes
// run without a public port; in reality the attacker server is on the internet (a public address), and what the node does is the same.
//   1) a server that says "get the missing blocks from me" and then drips its answer: the node's sync must not stop
//   2) a server serving a never-ending fake chain: the node must give up at once
//   3) a consistent fake chain at a made-up height (far ahead): the node must not follow it down
//   4) wearing the node out with RandomX checks of blocks whose proof of work is fake but otherwise look valid: the node must not wear out
// Usage: node tests/e2e/attack-sync.mjs
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomBytes } from 'node:crypto';
import net from 'node:net';
import http from 'node:http';
import { wallet, blockHash } from './lib/protocol.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node');
const tmp = mkdtempSync(join(tmpdir(), 'jj-attack-sync-')), procs = [], servers = [];
let passed = 0, failed = 0;
// P(X <= k) for X ~ Binomial(n, p)
const binomialCdf = (k, n, p) => { let sum = 0, term = Math.pow(1 - p, n); for (let i = 0; i <= k; i++) { sum += term; term *= ((n - i) / (i + 1)) * (p / (1 - p)); } return Math.min(1, sum); };
const check = (name, cond, extra = '') => { if (cond) { passed++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const [M, S] = [7967, 7968];
const u = (port) => 'http://127.0.0.1:' + port;
const get = async (url, timeout = 4000) => { const t0 = Date.now(); try { const r = await fetch(url, { signal: AbortSignal.timeout(timeout) }); return { j: r.ok ? await r.json() : null, ms: Date.now() - t0 }; } catch { return { j: null, ms: Date.now() - t0 }; } };
const postPublic = (body, source) => new Promise((resolve) => { const b = Buffer.from(JSON.stringify(body)); const q = http.request({ host: '127.0.0.1', port: 7987, path: '/block', method: 'POST', localAddress: source, agent: false, headers: { 'content-type': 'application/json', 'content-length': b.length } }, (res) => { const p = []; res.on('data', (d) => p.push(d)); res.on('end', () => { try { resolve(res.statusCode === 429 ? { sonuc: 'limit-429' } : JSON.parse(Buffer.concat(p))); } catch { resolve(null); } }); }); q.on('error', () => resolve(null)); q.setTimeout(10000, () => { q.destroy(); resolve(null); }); q.end(b); });
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(20000) }); return await r.json(); } catch { return null; } };
const height = async (port) => (await get(u(port) + '/tip')).j?.yukseklik ?? -1;
const until = async (cond, timeout) => { const t = Date.now(); while (Date.now() - t < timeout) { if (await cond()) return Date.now() - t; await sleep(400); } return -1; };
// Nodes run with --p2p-encryption off: the attacker servers speak plain HTTP like an old node (see p2p-encryption-test.mjs for Noise).
const start = (port, extra) => { const d = join(tmp, 'v' + port); mkdirSync(d, { recursive: true }); const s = spawn(NODE, ['--port', String(port), '--name', 'd' + port, '--data', d, '--difficulty', '8', '--block-time', '1', '--randomx-height', '3', '--randomx-initial-work', '40', '--discovery-interval', '2', '--p2p-encryption', 'off', ...extra], { stdio: 'ignore' }); procs.push(s); return s; };
const w = wallet();
const fakeBlock = (prev, h, extra = {}) => { const b = { yukseklik: h, onceki: prev, kazan: w.address, nonce: randomBytes(3).readUIntBE(0, 3), txler: [], odeme: { [w.address]: 1 }, zaman: Date.now(), is: 40, ...extra }; b.hash = blockHash(b); return b; };
// is S keeping up with M: over a period, while M advances, does S advance too
// "S kept syncing": both chains grew, and S then reaches M's measured tip within 5 s. A single snapshot of the gap is not
// used: M mines about one block per second on CI and S polls every 2.5 s, so the gap at one instant is noise, not a fault.
async function keepsUp(ms) {
  const [m0, s0] = [await height(M), await height(S)]; await sleep(ms);
  const [m1, s1] = [await height(M), await height(S)];
  const t = Date.now(); let caught = false;
  while (Date.now() - t < 5000) { if ((await height(S)) >= m1) { caught = true; break; } await sleep(250); }
  return { m0, s0, m1, s1, caughtUpMs: caught ? Date.now() - t : null, ok: m1 > m0 && s1 > s0 && caught };
}

try {
  start(M, ['--reward', w.address, '--public-port', '7987', '--public-ip', '127.0.0.1']);      // attack 4 comes through M's public port (as in reality)
  await until(async () => (await height(M)) >= 6, 90000);
  start(S, ['--peers', u(M), '--mine', '0', '--address', 'http://127.0.0.1:7999']);      // S announces itself with an unreachable address: M cannot push blocks to it, S catches up only by syncing
  const first = await until(async () => (await height(S)) >= (await height(M)) - 1 && (await height(S)) > 0, 60000);
  check(`follower node S caught up with M (${(first / 1000).toFixed(1)} s, height ${await height(S)})`, first >= 0);

  console.log('1) a server that drips its answer');
  let dripRequests = 0; const dripSockets = [];
  const drip = net.createServer((s) => { dripRequests++; dripSockets.push(s); s.on('error', () => {}); s.once('data', () => { s.write('HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{'); const t = setInterval(() => { if (s.destroyed) return clearInterval(t); s.write(' '); }, 1500); s.on('close', () => clearInterval(t)); }); });
  drip.listen(7990, '127.0.0.1'); servers.push(drip);
  const t1 = (await get(u(S) + '/tip')).j;
  const r1 = await post(u(S) + '/block', { blok: fakeBlock(randomBytes(32).toString('hex'), (t1?.yukseklik || 0) + 3), kimden: 'http://127.0.0.1:7990' });
  console.log('  node response: ' + JSON.stringify(r1));
  await sleep(1000);
  const y1 = await keepsUp(25000);
  check(`with the dripping server present, S kept syncing (M ${y1.m0}->${y1.m1}, S ${y1.s0}->${y1.s1}; ${dripRequests} requests to the server)`, y1.ok, JSON.stringify(y1));
  drip.close(); for (const s of dripSockets) s.destroy();

  console.log('2) never-ending fake chain');
  let endlessRequests = 0;
  const endless = http.createServer((q, c) => { endlessRequests++; const h = (q.url.split('/').pop() || ''); const b = fakeBlock(randomBytes(32).toString('hex'), base2 - endlessRequests); c.writeHead(200, { 'content-type': 'application/json' }); c.end(JSON.stringify({ ...b, hash: h })); });
  endless.listen(7991, '127.0.0.1'); servers.push(endless);
  await sleep(6000);       // so the previous attack is given up
  // 2a: made-up height (one million)
  const r2a = await post(u(S) + '/block', { blok: fakeBlock(randomBytes(32).toString('hex'), 1e6), kimden: 'http://127.0.0.1:7991' });
  check('a block at height one million was rejected directly', r2a?.sonuc === 'height', JSON.stringify(r2a));
  // 2b: plausible height (tip + 5), but every time the server returns a random block that does not match the requested hash
  const base2 = (await height(S)) + 5; endlessRequests = 0;
  const r2 = await post(u(S) + '/block', { blok: fakeBlock(randomBytes(32).toString('hex'), base2 + 1), kimden: 'http://127.0.0.1:7991' });
  const y2 = await keepsUp(15000);
  console.log(`  node response: ${JSON.stringify(r2)}; ${endlessRequests} requests reached the fake server`);
  check(`on the endless fake chain the node gave up at once (${endlessRequests} requests) and kept syncing`, endlessRequests <= 3 && y2.ok, JSON.stringify(y2));
  endless.close();

  console.log('3) consistent fake chain that does not connect to ours (600 blocks ahead, 2600 blocks deep)');
  const tipS = (await get(u(S) + '/tip')).j;
  const AHEAD = 600, chain = new Map(); let top = null;      // within the ceiling (tip + 600), but a consistent fake chain that never connects to ours below
  { let prev = randomBytes(32).toString('hex'); for (let y = tipS.yukseklik - 2000; y <= tipS.yukseklik + AHEAD; y++) { const b = fakeBlock(prev, y); chain.set(b.hash, b); prev = b.hash; top = b; } }
  let consistentRequests = 0;
  const consistent = http.createServer((q, c) => { consistentRequests++; const b = chain.get(q.url.split('/').pop()); if (!b) { c.writeHead(404); return c.end('{}'); } c.writeHead(200, { 'content-type': 'application/json' }); c.end(JSON.stringify(b)); });
  consistent.listen(7992, '127.0.0.1'); servers.push(consistent);
  const r3 = await post(u(S) + '/block', { blok: top, kimden: 'http://127.0.0.1:7992' });
  const y3 = await keepsUp(15000);
  console.log(`  node response: ${JSON.stringify(r3)}; ${consistentRequests} requests reached the fake server`);
  check(`the fake chain was given up once the floor was passed (${consistentRequests} requests; from tip+600 down to tip-300, at most ~900) and sync continued`, consistentRequests <= AHEAD + 320 && y3.ok, JSON.stringify(y3));
  consistent.close();

  console.log('4) forcing RandomX checks with fake proof-of-work blocks');
  // honest miner H: knows M only through its public port and pushes the blocks it mines to M's public port (from 127.0.0.1). M cannot reach H (private address):
  // H's blocks reach M only through this push. While the attack runs, we measure how many seconds H's blocks take to reach M.
  const H = 7969, hx = wallet();
  start(H, ['--reward', hx.address, '--peers', 'http://127.0.0.1:7987']);
  await until(async () => (await height(H)) >= (await height(M)) - 1, 60000);
  const watch = (ms) => { const seen = new Map(), t0 = Date.now(); return (async () => {
    while (Date.now() - t0 < ms) { const t = (await get(u(H) + '/tip')).j; if (t?.tepe && !seen.has(t.tepe)) seen.set(t.tepe, { t: Date.now(), reached: -1 });
      for (const [h, x] of seen) if (x.reached < 0 && (await get(u(M) + '/block/' + h, 2000)).j) x.reached = Date.now() - x.t;
      await sleep(250); }
    await sleep(5000); for (const [h, x] of seen) if (x.reached < 0 && (await get(u(M) + '/block/' + h, 2000)).j) x.reached = Date.now() - x.t;
    const l = [...seen.values()]; return { count: l.length, missing: l.filter((x) => x.reached < 0).length, longest: Math.max(0, ...l.map((x) => x.reached)) }; })(); };
  const before0 = await watch(20000);
  console.log(`  without attack: H mined ${before0.count} blocks, ${before0.missing} did not reach M, longest ${before0.longest} ms`);
  let t4 = (await get(u(M) + '/tip')).j, d4 = (await get(u(M) + '/status')).j;
  const refresh = setInterval(async () => { const t = (await get(u(M) + '/tip')).j, d = (await get(u(M) + '/status')).j; if (t && d) { t4 = t; d4 = d; } }, 2000);
  const block4 = () => fakeBlock(t4.tepe, t4.yukseklik + 1, { is: d4.gerekenIs, nonce: randomBytes(4).readUInt32BE(0), zaman: Date.now() });
  const baseH0 = await height(M); await sleep(40000); const baseline = (await height(M)) - baseH0;      // blocks in 40 s without attack
  const before4 = await height(M), start4 = Date.now(); let latency = 0, samples = 0; const answers4 = {};
  const poller = (async () => { while (Date.now() - start4 < 40000) { const r = await get(u(M) + '/tip', 8000); latency = Math.max(latency, r.ms); samples++; await sleep(300); } })();
  let sent = 0, seq4 = 0; const pickSource = () => '127.0.0.' + (120 + (seq4++ % 16));      // 16 attacker addresses
  const attacker = async () => { while (Date.now() - start4 < 40000) { const r = await postPublic({ blok: block4() }, pickSource()); sent++; const n = r ? String(r.sonuc) : 'no-answer'; answers4[n] = (answers4[n] || 0) + 1; } };
  const h4 = watch(40000);
  await Promise.all([poller, ...Array.from({ length: 32 }, attacker)]);
  clearInterval(refresh);
  const after4 = await height(M), reach = await h4;
  console.log(`  under attack: H mined ${reach.count} blocks, ${reach.missing} did not reach M, longest ${reach.longest} ms`);
  check("during the attack the honest miner's blocks reached M within 5 s", reach.count > 0 && reach.missing === 0 && reach.longest < 5000, JSON.stringify(reach));
  console.log(`  ${sent} fake blocks sent in 40 s; answers ${JSON.stringify(answers4)}; longest main-port response ${latency} ms; M height ${before4}->${after4}`);
  check('fake proof-of-work blocks did not wear the node out (main port answered within 1 s)', latency < 1000, String(latency));
  // Block counts in a 40 s window are Poisson-distributed, so a raw "at least 70 %" comparison fails by chance now and then.
  // The claim stays the same (the attack must not push the mining rate below 70 % of normal); it fails only when the data
  // show that with confidence: given n = baseline + attack blocks, the attack count is Binomial(n, 0.7 / 1.7) at the 70 %
  // boundary, and the check fails if P(count <= observed) < 0.05 (a healthy node, at ~100 % of normal, trips this far less than 1 % of the time). A real drop (e.g. 46 -> 20) still fails.
  const underAttack = after4 - before4, pAt70 = binomialCdf(underAttack, baseline + underAttack, 0.7 / 1.7);
  check(`during the attack M kept its mining rate: no significant drop below 70 % (${baseline} blocks in 40 s without attack, ${underAttack} under attack; p = ${pAt70.toFixed(4)})`, underAttack >= baseline * 0.7 || pAt70 >= 0.05, `${before4}->${after4}`);
  check('no fake block was accepted', !('null' in answers4), JSON.stringify(answers4));
} catch (e) { failed++; console.log('  FAIL   unexpected error: ' + e.stack); }
finally {
  for (const s of procs) s.kill();
  for (const s of servers) try { s.close(); } catch {}
  await sleep(800);
  try { rmSync(tmp, { recursive: true, force: true }); } catch {}
  console.log(`\nresult: ${passed} ok, ${failed} failed`);
  process.exit(failed ? 1 : 0);
}

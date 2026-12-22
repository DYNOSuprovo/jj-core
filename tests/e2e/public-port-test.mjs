// Public port test (Rust nodes, on this machine, ports 7961-7962 and public port 7981, temporary folder; does not touch the live network).
// The public port binds only to 127.0.0.1 (--public-ip): nothing is opened to the internet during the test.
// Checks: only the allowed endpoints pass the public port; the wallet gateway, faucet and bridge are closed; a node that knows
// only the public port (like one behind a home router, which cannot be reached itself) catches up with the chain and gets its
// tx through; per-address limit and slow connections are cut; the node does not connect to reported private network addresses.
// Usage: node tests/e2e/public-port-test.mjs   (needs target/release/node; build with cargo build --release)
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import net from 'node:net';
import { wallet, transferTx, UNIT } from './lib/protocol.mjs';
import { joinArgs } from './lib/rules.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node');
const temp = mkdtempSync(join(tmpdir(), 'jj-public-port-test-')), procs = new Map();
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const status = async (url, options = {}) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000), ...options }); return r.status; } catch { return 0; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(4000) }); return await r.json(); } catch { return null; } };
const u = (port) => 'http://127.0.0.1:' + port;
const start = (port, options) => { const k = join(temp, 'v' + port); mkdirSync(k, { recursive: true }); const p = spawn(NODE, ['--port', String(port), '--name', 'd' + port, '--data', k, '--faucet', '1', '--discovery-interval', '2', '--difficulty', '8', '--rate', '4000', ...options], { stdio: 'ignore' }); procs.set(port, p); return p; };
const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return Date.now() - t; await sleep(400); } return -1; };
const ready = (port) => until(async () => !!(await get(u(port) + '/tip')), 30000);
const [A, B, PUB] = [7961, 7962, 7981];      // 7971 and 7972 are the nodes' site gateways (port + 10)
const postOpts = (body) => ({ method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });

try {
  const w = wallet(), x = wallet();
  // A mines and has the public port open; B knows only A's PUBLIC port and does not mine. A cannot reach B (B's address is private: never a candidate).
  start(A, ['--block-time', '1', '--reward', w.address, '--public-port', String(PUB), '--public-ip', '127.0.0.1']); await ready(A);
  check('public port open: /tip answers', !!(await get(u(PUB) + '/tip')));
  check('a node without the option has no public port (7982 closed)', (await status(u(7982) + '/tip')) === 0);

  console.log('1) what passes the public port');
  await until(async () => (await get(u(A) + '/status'))?.bakiye?.[w.address] >= 6 * UNIT, 60000);
  const closed = [
    ['faucet (POST /pay)', await status(u(PUB) + '/pay', postOpts({ al: x.address, miktar: UNIT }))],
    ['wallet gateway request list', await status(u(PUB) + '/wallet-requests', postOpts({ anahtar: 'x' }))],
    ['wallet gateway result', await status(u(PUB) + '/wallet-result', postOpts({ anahtar: 'x', no: '1' }))],
    ['bridge page', await status(u(PUB) + '/bridge')],
    ['name bind (POST /bind)', await status(u(PUB) + '/bind', postOpts({ bag: {} }))],
    ['unknown method (PUT /tip)', await status(u(PUB) + '/tip', { method: 'PUT' })],
    ['unknown endpoint', await status(u(PUB) + '/no-such-endpoint')],
    ['full chain dump (GET /chain)', await status(u(PUB) + '/chain')],
  ];
  check('closed endpoints return 403 on the public port: ' + closed.map((k) => k[0]).join(', '), closed.every((k) => k[1] === 403), JSON.stringify(closed));
  const open = await Promise.all(['/tip', '/rules', '/status', '/peers', '/pending', '/finality-votes', '/name-list'].map((p) => status(u(PUB) + p)));
  check('node-to-node read endpoints are open on the public port', open.every((k) => k === 200), JSON.stringify(open));
  const faucet = await post(u(A) + '/pay', { al: x.address, miktar: UNIT });
  check('the faucet still answers on the main port (this machine only) (the node\'s own account is empty: "balance")', faucet && 'sonuc' in faucet, JSON.stringify(faucet));

  console.log('2) a node that cannot be reached (like one behind a home router)');
  start(B, ['--peers', u(PUB), ...await joinArgs(u(A)), '--mine', '0']); await ready(B);
  const es = await until(async () => { const [a, b] = [await get(u(A) + '/tip'), await get(u(B) + '/tip')]; return a && b && a.yukseklik > 5 && Math.abs(a.yukseklik - b.yukseklik) <= 1; }, 60000);
  check(`B, knowing only the public port, caught up with the chain (${(es / 1000).toFixed(1)} s)`, es >= 0, JSON.stringify([await get(u(A) + '/tip'), await get(u(B) + '/tip')]));
  const seq = (await get(u(A) + '/seq/' + w.address))?.sira ?? 0;
  const t = transferTx(w, x.address, 2 * UNIT, 0, seq), r = await post(u(B) + '/tx', { tx: t });
  const ts = await until(async () => (await get(u(A) + '/status'))?.bakiye?.[x.address] >= 2 * UNIT, 40000);
  check(`a tx given to B reached A through the public port and went into a block (${(ts / 1000).toFixed(1)} s)`, r && r.sonuc === null && ts >= 0, JSON.stringify([r, (await get(u(A) + '/status'))?.bakiye?.[x.address]]));
  await sleep(6000);
  check("A did not put B's private address in its peer list (it does not try to connect to it)", !((await get(u(A) + '/peers')) || []).includes(u(B)), JSON.stringify(await get(u(A) + '/peers')));

  console.log('3) probing the internal network');
  for (const k of ['http://192.168.1.1:80', 'http://10.0.0.5:8080', 'http://127.0.0.1:7962', 'http://localhost:7962', 'http://169.254.1.1:80', 'http://[::1]:7962']) await post(u(PUB) + '/peer', { kimden: k });
  await sleep(6000);
  check('private network addresses reported from outside did not enter the peer list', ((await get(u(A) + '/peers')) || []).length === 0, JSON.stringify(await get(u(A) + '/peers')));

  console.log('4) limits');
  const t0 = Date.now(); let refused = 0, passed = 0;
  for (let round = 0; round < 6 && refused === 0; round++) { const s = await Promise.all(Array.from({ length: 300 }, () => status(u(PUB) + '/tip'))); refused += s.filter((k) => k !== 200).length; passed += s.filter((k) => k === 200).length; }
  check(`very fast requests from one address were limited (${passed} passed, ${refused} refused, ${((Date.now() - t0) / 1000).toFixed(1)} s)`, refused > 0 && passed > 0);
  check('while the limit is hit, the main port (this machine) is not affected', !!(await get(u(A) + '/tip')));
  const ds = await until(async () => (await status(u(PUB) + '/tip')) === 200, 15000);
  check(`after the limit period the public port answers again (${(ds / 1000).toFixed(1)} s)`, ds >= 0);
  const slow = await new Promise((done) => { const b0 = Date.now(); const s = net.connect(PUB, '127.0.0.1', () => s.write('GET /tip HTTP/1.1\r\nhost: x\r\n')); s.on('close', () => done(Date.now() - b0)); s.on('error', () => {}); setTimeout(() => { s.destroy(); done(-1); }, 12000); });
  check(`a connection that never finishes its request was cut (${(slow / 1000).toFixed(1)} s)`, slow > 3000 && slow < 9000, String(slow));
  const large = await status(u(PUB) + '/tx', postOpts({ tx: { tur: 'para', dolgu: 'x'.repeat(20000) } }));
  check('an oversized request was refused', large !== 200, String(large));
  const last = await until(async () => { const [a, b] = [await get(u(A) + '/tip'), await get(u(B) + '/tip')]; return a && b && Math.abs(a.yukseklik - b.yukseklik) <= 1; }, 30000);
  check('after all this B is still on the same tip as A', last >= 0, JSON.stringify([await get(u(A) + '/tip'), await get(u(B) + '/tip')]));
} finally {
  for (const p of procs.values()) p.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

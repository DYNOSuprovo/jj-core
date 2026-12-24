// End-to-end test of a RandomX chain (Rust nodes + the test miner; free ports, also for the miner endpoint; temporary folder; never touches a live network).
// The chain starts with the RandomX rule from the first block. The nodes do not mine themselves: blocks come from miners connected to the miner endpoint.
// Usage: node tests/e2e/mining-test.mjs [version=1]
import { spawn } from 'node:child_process';
import net from 'node:net';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet, transferTx, UNIT } from './lib/protocol.mjs';
import { writeAddress } from './lib/address.mjs';
import { joinArgs } from './lib/rules.mjs';
import { freePorts, started } from './lib/ports.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), MINER = bin('miner-test');
const VERSION = process.argv[2] || '1', temp = mkdtempSync(join(tmpdir(), 'jj-mining-test-')), processes = new Map();
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(5000) }); return await r.json(); } catch { return null; } };
const u = (port) => 'http://127.0.0.1:' + port;
const start = (port, options) => { const dir = join(temp, 'd' + port); mkdirSync(dir, { recursive: true }); const p = spawn(NODE, ['--port', String(port), '--name', 'n' + port, '--data', dir, '--discovery-interval', '2', '--difficulty', '8', ...options], { stdio: 'ignore' }); processes.set(port, p); return p; };
const until = async (condition, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await condition()) return Date.now() - t; await sleep(400); } return -1; };
const ready = (port) => started(processes.get(port), port, async () => !!(await get(u(port) + '/tip')));
// runs the test miner: (exit code, output)
const mine = (blocks, login) => new Promise((resolve) => { const p = spawn(MINER, ['127.0.0.1:' + MINERS, String(blocks), login], { stdio: ['ignore', 'pipe', 'pipe'] }); let out = ''; p.stdout.on('data', (d) => { out += d; }); p.stderr.on('data', (d) => { out += d; }); p.on('exit', (code) => resolve({ code, output: out })); processes.set('miner' + Math.random(), p); });
// sends one raw line to the miner endpoint, returns the first reply
const rawRequest = (line) => new Promise((resolve) => { const s = net.connect(MINERS, '127.0.0.1'); let buf = ''; s.on('data', (d) => { buf += d; if (buf.includes('\n')) { s.destroy(); try { resolve(JSON.parse(buf.split('\n')[0])); } catch { resolve(null); } } }); s.on('error', () => resolve(null)); s.on('connect', () => s.write(JSON.stringify(line) + '\n')); setTimeout(() => { s.destroy(); resolve(null); }, 5000); });
const failures = (out) => out.split('\n').filter((l) => /FAIL|panicked/.test(l)).join(' | ').slice(0, 300);
const [A, B, C, MINERS] = await freePorts(4);

try {
  console.log('RandomX v' + VERSION);
  const k1 = wallet(), k2 = wallet(), k3 = wallet(), x = wallet();
  start(A, ['--block-time', '3', '--randomx-height', '1', '--randomx-version', VERSION, '--randomx-initial-work', '16', '--randomx-epoch', '4', '--randomx-lag', '1', '--mine', '0', '--stratum', String(MINERS)]); await ready(A);
  start(B, ['--peers', u(A), ...await joinArgs(u(A)), '--mine', '0']); await ready(B);
  const rulesB = await get(u(B) + '/rules');
  check('the second node learned the RandomX rule from its peer', rulesB?.randomxHeight === 1 && String(rulesB?.randomxVersion) === VERSION, JSON.stringify(rulesB));
  const bad = await rawRequest({ id: 1, jsonrpc: '2.0', method: 'login', params: { login: 'invalid-address', pass: 'x' } });
  check('a miner with an invalid reward address is not let in', !!bad?.error && !bad?.result, JSON.stringify(bad));

  // one miner, reward address in jj1 form
  const r1 = await mine(8, writeAddress(k1.address));
  check('the miner connected to the node\'s miner endpoint and mined 8 blocks', r1.code === 0, failures(r1.output));
  const s1 = await until(async () => { const [a, b] = [await get(u(A) + '/tip'), await get(u(B) + '/tip')]; return a?.yukseklik >= 8 && a.tepe === b?.tepe; }, 20000);
  const z1 = await get(u(A) + '/chain') || [];
  check(`the second node verified the RandomX blocks and reached the same tip (height ${z1.length})`, s1 >= 0);
  check('the block rewards went to the address the miner gave at login', z1.length >= 8 && z1.every((b) => b.kazan === k1.address) && (await get(u(B) + '/status'))?.bakiye?.[k1.address] > 0);

  // a transaction + two miners at once (one with a jj1 address, the other with the 88-character address)
  const t = transferTx(k1, x.address, UNIT, 0, 0), rt = await post(u(B) + '/tx', { tx: t });
  const [r2, r3] = await Promise.all([mine(5, writeAddress(k2.address)), mine(5, k3.address)]);
  check('two miners mined at the same time and both found their blocks', r2.code === 0 && r3.code === 0, failures(r2.output + r3.output));
  await until(async () => (await get(u(A) + '/tip'))?.tepe === (await get(u(B) + '/tip'))?.tepe, 15000);
  const z2 = await get(u(B) + '/chain') || [], count = (w) => z2.filter((b) => b.kazan === w.address).length;
  check(`the chain has blocks from all three miners (${count(k1)}, ${count(k2)}, ${count(k3)})`, count(k2) >= 5 && count(k3) >= 5 && count(k1) >= 8);
  check('the payment given to the second node went into a mined block and shows on both nodes', rt?.sonuc === null && (await get(u(A) + '/status'))?.bakiye?.[x.address] === UNIT && (await get(u(B) + '/status'))?.bakiye?.[x.address] === UNIT, JSON.stringify(rt));
  const keys = new Set(z2.map((b) => Math.max(0, b.yukseklik <= 5 ? 0 : Math.floor((b.yukseklik - 2) / 4) * 4)));
  check(`the RandomX key changed ${keys.size} times along the chain and verification kept going`, keys.size >= 4);

  // the node itself can also mine with RandomX (without the miner program)
  const w3 = wallet();
  start(C, ['--peers', u(A), ...await joinArgs(u(A)), '--reward', w3.address, '--rate', '100']); await ready(C);
  const cs = await until(async () => ((await get(u(A) + '/chain')) || []).filter((b) => b.kazan === w3.address).length >= 2, 120000);
  check(`the third node mined blocks with RandomX by itself and the others accepted them (${(cs / 1000).toFixed(0)} s)`, cs >= 0);

  // the second node restarts: it loads the RandomX chain from disk and verifies it again
  const before = (await get(u(B) + '/tip')).yukseklik;
  processes.get(B).kill(); await sleep(800);
  const t0 = Date.now(); start(B, ['--mine', '0']); await ready(B);
  const after = (await get(u(B) + '/tip'))?.yukseklik;
  check(`after a restart the second node re-verified ${after} RandomX blocks from disk (${((Date.now() - t0) / 1000).toFixed(1)} s)`, after >= before);
} finally {
  for (const p of processes.values()) p.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

// Network test (Rust nodes, on this machine, free ports, temporary folder; does not touch the live network):
// do nodes find each other by themselves, does the network go on when the node everyone knows stops, does a tx missed
// while a node was down catch up, how much traffic is there.
// Usage: node tests/e2e/network-test.mjs   (needs target/release/node; build with cargo build --release)
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet, transferTx, UNIT } from './lib/protocol.mjs';
import { joinArgs } from './lib/rules.mjs';
import { freePorts, started } from './lib/ports.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node');
const temp = mkdtempSync(join(tmpdir(), 'jj-network-test-')), procs = new Map();
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(4000) }); return await r.json(); } catch { return null; } };
const u = (port) => 'http://127.0.0.1:' + port;
const start = (port, options) => { const k = join(temp, 'v' + port); mkdirSync(k, { recursive: true }); const p = spawn(NODE, ['--port', String(port), '--name', 'd' + port, '--data', k, '--discovery-interval', '2', '--difficulty', '8', '--rate', '4000', ...options], { stdio: 'ignore' }); procs.set(port, p); return p; };
const stop = async (port) => { procs.get(port)?.kill(); procs.delete(port); await sleep(700); };
const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return Date.now() - t; await sleep(400); } return -1; };
const ready = (port) => started(procs.get(port), port, async () => !!(await get(u(port) + '/tip')));
const [A, B, C, F, G] = await freePorts(5);

try {
  const w = wallet(), x = wallet();
  // A mines (reward to w); B and C know only A and do not mine
  start(A, ['--block-time', '1', '--reward', w.address]); await ready(A);
  start(B, ['--peers', u(A), ...await joinArgs(u(A)), '--mine', '0']); start(C, ['--peers', u(A), ...await joinArgs(u(A)), '--mine', '0']); await ready(B); await ready(C);
  const bs = await until(async () => { const [b, c] = [await get(u(B) + '/peers'), await get(u(C) + '/peers')]; return b?.includes(u(C)) && c?.includes(u(B)) && (await get(u(A) + '/peers'))?.length === 2; }, 30000);
  check(`B and C, knowing only A, found each other; A learned both too (${(bs / 1000).toFixed(1)} s)`, bs >= 0, JSON.stringify([await get(u(A) + '/peers'), await get(u(B) + '/peers'), await get(u(C) + '/peers')]));
  await until(async () => (await get(u(B) + '/status'))?.bakiye?.[w.address] >= 6 * UNIT, 60000);
  // made-up and dead addresses are reported: they must not be added
  await post(u(C) + '/peer', { kimden: 'http://127.0.0.1:1' }); await post(u(C) + '/peer', { kimden: 'http://127.0.0.1:7999/other/path' }); await post(u(C) + '/peer', { kimden: 'ftp://example' });
  await sleep(5000);
  check('dead and malformed addresses did not enter the peer list', JSON.stringify((await get(u(C) + '/peers') || []).sort()) === JSON.stringify([u(A), u(B)].sort()), JSON.stringify(await get(u(C) + '/peers')));

  // the node everyone knows (A, the only miner) stops. A tx is given to B; there is no miner, the tx waits.
  await stop(A);
  const t = transferTx(w, x.address, UNIT, 0, 0), r = await post(u(B) + '/tx', { tx: t });
  const waiting = async (port) => ((await get(u(port) + '/pending')) || []).some((y) => y.imza === t.imza);
  const cs = await until(() => waiting(C), 15000);
  check('while A is down, a tx given to B also reached C (B and C know each other)', r?.sonuc === null && cs >= 0, JSON.stringify(r) + ' C queue: ' + JSON.stringify(((await get(u(C) + '/pending')) || []).map((y) => y.tur + ':' + y.gon?.slice(24, 30))));
  // new node F knows only C: it takes the pending tx from its peer
  start(F, ['--peers', u(C), ...await joinArgs(u(C)), '--mine', '0']); await ready(F);
  const fs = await until(() => waiting(F), 30000);
  check(`F, joining later, took the pending tx from its peer (${(fs / 1000).toFixed(1)} s)`, fs >= 0, 'F queue: ' + JSON.stringify(((await get(u(F) + '/pending')) || []).map((y) => y.tur + ':' + y.gon?.slice(24, 30))));
  console.log('         (pending in the queue: ' + ((await get(u(F) + '/pending')) || []).map((y) => y.tur).join(', ') + ')');
  // A starts again, knowing only F: it gets the tx it missed while down and puts it in a block
  start(A, ['--peers', u(F), '--reward', w.address]); await ready(A);
  const as = await until(async () => (await get(u(B) + '/status'))?.bakiye?.[x.address] === UNIT && (await get(u(C) + '/status'))?.bakiye?.[x.address] === UNIT, 60000);
  check(`restarted A got the tx it missed from its peer and put it in a block; the payment showed on B and C (${(as / 1000).toFixed(1)} s)`, as >= 0, `A pending ${(await get(u(A) + '/status'))?.bekleyen}`);
  const hs = await until(async () => (await Promise.all([A, B, C, F].map((k) => get(u(k) + '/peers')))).every((l) => l?.length === 3), 30000);
  check('all four nodes know each other (3 peers each)', hs >= 0, JSON.stringify(await Promise.all([A, B, C, F].map(async (k) => (await get(u(k) + '/peers'))?.length))));

  // traffic: what an idle (non-mining) node sends and receives in a minute
  const t0 = (await get(u(C) + '/status')).trafik; await sleep(30000); const t1 = (await get(u(C) + '/status')).trafik;
  const kb = ((t1.giden - t0.giden + t1.gelen - t0.gelen) / 1024) * 2;
  check(`traffic measured: node C (3 peers, one block per second) sent and received ${kb.toFixed(0)} KB per minute`, kb > 0);

  // B (the first contact node) stops too: the rest go on with the newcomer G; G knows only F
  await stop(B);
  start(G, ['--peers', u(F), ...await joinArgs(u(F)), '--mine', '0']); await ready(G);
  const height0 = (await get(u(A) + '/tip')).yukseklik;
  const gs = await until(async () => { const [a, g, c] = [await get(u(A) + '/tip'), await get(u(G) + '/tip'), await get(u(C) + '/tip')]; return a.yukseklik > height0 + 5 && g?.tepe === a.tepe && c?.tepe === a.tepe; }, 60000);
  check(`B stopped too; the newcomer G caught up, A, C and G move on the same tip (${(gs / 1000).toFixed(1)} s)`, gs >= 0, JSON.stringify(await Promise.all([A, C, F, G].map(async (k) => (await get(u(k) + '/tip'))?.yukseklik))));
  check('G also learned nodes other than F', ((await get(u(G) + '/peers')) || []).length >= 3, JSON.stringify(await get(u(G) + '/peers')));
} finally {
  for (const p of procs.values()) p.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

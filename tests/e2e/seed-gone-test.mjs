// The seed is gone for good (src/peers.rs, `Known`). Part 1: two nodes that found each other through it stay in step, find each other again after a break
// in the line that lasted longer than a silent peer is kept, and one that is started again gets back in. Part 2: two nodes at home, neither reachable from
// outside, one of them open to the other: `--peers` names both the seed and that one.
// Usage: node tests/e2e/seed-gone-test.mjs   (about 1 minute; program: target/release/jjnet, or JJNET)
import { spawn } from 'node:child_process';
import net from 'node:net';
import { mkdtempSync, writeFileSync, mkdirSync, rmSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { waitUntil } from './lib/wait.mjs';
const EXE = process.env.JJNET || join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-seed-gone-')), SEED = 8260, A = 8261, B = 8262, LINE_A = 8263, LINE_B = 8264, OPEN = 8265, u = (p) => 'http://127.0.0.1:' + p, NOWHERE = u(9);
let ok = 0, failed = 0, part = 'a';
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
/** null also while the node is still opening: then it answers with 503 and a reason, not with what was asked for */
const get = async (p, path) => { try { const r = await fetch(u(p) + path); return r.ok ? await r.json() : null; } catch { return null; } };
const height = async (p) => (await get(p, '/tip'))?.yukseklik ?? -1;
const same = async () => { const [a, b] = [await get(A, '/tip'), await get(B, '/tip')]; return !!a?.tepe && a.tepe === b?.tepe; };
/** both have found `n` more blocks than A has now, and are on one tip */
const goOn = async (n, most) => { const to = await height(A) + n; return waitUntil(async () => await height(A) >= to && await same(), { most }); };
const state = async () => JSON.stringify([await get(A, '/tip'), await get(B, '/tip'), await get(A, '/peers'), await get(B, '/peers')]);
// the way to each node: what the others know is the address of its line, which can be cut
let open = true;
const lines = [[LINE_A, A], [LINE_B, B]].map(([from, to]) => { const s = net.createServer((a) => { if (!open) return a.destroy(); const b = net.connect(to, '127.0.0.1'); for (const [x, y] of [[a, b], [b, a]]) { x.pipe(y); x.on('error', () => y.destroy()); x.on('close', () => y.destroy()); } }); s.listen(from, '127.0.0.1'); return s; });
const rules = JSON.stringify({ network: 'seed-gone-test', networkSigHeight: 1, p2pEncryption: 'require', difficulty: 8, timedHeight: 1, blockTime: 1000, window: 20, initialWork: 2000, feeHeight: 1, strictBlockHeight: 1 });
const run = new Map(), folder = (port) => join(temp, part + port);
const start = (port, extra) => { const d = folder(port); mkdirSync(d, { recursive: true }); writeFileSync(join(d, 'rules.json'), rules); const p = spawn(EXE, ['node', '--port', String(port), '--name', 'n' + port, '--data', d, '--peer-interval', '1', '--discovery-interval', '1', '--peer-drop', '4', '--rate', '4000', ...extra]); p.log = ''; for (const s of [p.stdout, p.stderr]) s.on('data', (x) => { p.log += x; }); p.gone = new Promise((r) => p.on('exit', r)); run.set(port, p); };
const stop = async (port) => { run.get(port).kill(); await run.get(port).gone; };
const known = (port) => { try { return JSON.parse(readFileSync(join(folder(port), 'known-peers.json'))).peers.map((p) => p.url); } catch { return []; } };
const startA = () => start(A, ['--mine', '1', '--seeds', `${NOWHERE},${u(SEED)}`, '--address', u(LINE_A)]);
const startB = () => start(B, ['--mine', '0', '--seeds', `${NOWHERE},${u(SEED)}`, '--address', u(LINE_B)]);
try {
  console.log('1. two nodes that can be reached');
  start(SEED, ['--mine', '0']);
  startA(); startB();
  check('they find each other through the second of two seeds', await waitUntil(async () => (await get(A, '/peers'))?.includes(u(LINE_B)) && (await get(B, '/peers'))?.includes(u(LINE_A)) && await same(), { most: 60 }), await state());
  check('and write it down', await waitUntil(() => known(A).includes(u(LINE_B)) && known(B).includes(u(LINE_A)), { most: 20 }), JSON.stringify([known(A), known(B)]));
  await stop(SEED);
  check('the seed is killed: they stay in step', await goOn(8, 60), await state());
  open = false;
  check('the line between them breaks, and each gives the other up', await waitUntil(async () => (await get(A, '/peers'))?.length === 0 && (await get(B, '/peers'))?.length === 0, { most: 40 }), await state());
  open = true;
  check('the line is back: they find each other without a seed and are in step', await waitUntil(async () => (await get(A, '/peers'))?.length > 0, { most: 40 }) && await goOn(4, 60), await state());
  await stop(B);
  await waitUntil(async () => (await get(A, '/peers'))?.length === 0, { most: 40 });
  // the anchors are only the last two that answered; in a larger network they can both be gone
  rmSync(join(folder(B), 'anchors.json'), { force: true });
  startB();
  check('one that was off is started again: it gets back in without a seed', await waitUntil(async () => (await get(B, '/peers'))?.includes(u(LINE_A)), { most: 40 }) && await goOn(4, 60), await state() + run.get(B).log.slice(-600));
  await stop(A); await stop(B);

  console.log('2. two nodes at home, one opened for the other');
  part = 'b';
  start(SEED, ['--mine', '0']);
  await waitUntil(async () => !!(await get(SEED, '/tip')), { most: 30 });
  const id = async (port) => (await get(port, '/status')).adres, seedPeer = `${await id(SEED)}@${u(SEED)}`;
  const miner = (mines) => start(A, ['--mine', mines ? '1' : '0', '--peers', seedPeer, '--address', NOWHERE, '--public-port', String(OPEN), '--public-ip', '127.0.0.1']);
  miner(true);
  await waitUntil(async () => !!(await get(A, '/tip')), { most: 30 });
  const opened = `${await id(A)}@${u(OPEN)}`;
  const other = (mines) => start(B, ['--mine', mines ? '1' : '0', '--peers', `${seedPeer},${opened}`, '--address', NOWHERE]);
  other(false);
  check('both follow', await waitUntil(async () => await height(B) >= 3 && await same(), { most: 60 }), await state());
  await stop(SEED);
  check('the seed is killed: they stay in step', await goOn(6, 60), await state());
  await stop(B); other(false);
  check('the one that is not open is started again and gets back in', await waitUntil(async () => await height(B) > 0, { most: 30 }) && await goOn(4, 60), await state());
  // the other way round: the blocks of the one that nobody can reach
  await stop(A); await stop(B); miner(false); other(true);
  await waitUntil(async () => await height(A) > 0, { most: 30 });
  check('its blocks reach the open one', await goOn(6, 60), await state());
} finally {
  for (const s of lines) s.close();
  for (const p of run.values()) p.kill();
  await Promise.all([...run.values()].map((p) => p.gone));
  try { rmSync(temp, { recursive: true, force: true }); } catch { /* a file may still be open on Windows */ }
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

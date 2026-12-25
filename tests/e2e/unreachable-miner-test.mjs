// A miner that nobody can reach from outside (at home, behind a router) and a seed that misses blocks: the miner hands them over (src/node/handover.rs).
// The miner names an address at which nobody answers, so the seed cannot fetch anything from it, as behind a router.
// Usage: node tests/e2e/unreachable-miner-test.mjs   (about 5 minutes; program: target/release/jjnet, or JJNET)
import { spawn } from 'node:child_process';
import net from 'node:net';
import { mkdtempSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { waitUntil } from './lib/wait.mjs';
const EXE = process.env.JJNET || join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-unreachable-')), SEED = 8250, MINER = 8251, WAY = 8252, u = (p) => 'http://127.0.0.1:' + p;
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
/** null also while the node is still opening: then it answers with 503 and a reason, not with what was asked for */
const tip = async (p) => { try { const r = await fetch(u(p) + '/tip'); return r.ok ? await r.json() : null; } catch { return null; } };
const same = async () => { const [a, b] = [await tip(SEED), await tip(MINER)]; return !!a?.tepe && a.tepe === b?.tepe; };
const rulesOf = (blockTime) => JSON.stringify({ network: 'unreachable-test', networkSigHeight: 1, difficulty: 8, timedHeight: 1, blockTime, window: 20, initialWork: 2000, feeHeight: 1, strictBlockHeight: 1 });
// the miner's way to the seed, which can be cut while both run on
let open = true;
const sockets = new Set();
const way = net.createServer((a) => {
  if (!open) return a.destroy();
  const b = net.connect(SEED, '127.0.0.1');
  for (const s of [a, b]) { sockets.add(s); s.on('error', () => {}); s.on('close', () => { a.destroy(); b.destroy(); sockets.delete(s); }); }
  a.pipe(b); b.pipe(a);
}).listen(WAY, '127.0.0.1');
const cut = () => { open = false; for (const s of sockets) s.destroy(); };
const run = new Map();
let rules = rulesOf(2000), part = 'a';
const start = (port, extra) => { const d = join(temp, part + port); mkdirSync(d, { recursive: true }); writeFileSync(join(d, 'rules.json'), rules); const p = spawn(EXE, ['node', '--port', String(port), '--name', 'n' + port, '--data', d, ...extra]); p.log = ''; p.stdout.on('data', (x) => { p.log += x; }); p.stderr.on('data', (x) => { p.log += x; }); p.gone = new Promise((r) => p.on('exit', r)); run.set(port, p); };
const seed = () => start(SEED, ['--mine', '0']);
const miner = (mines) => start(MINER, ['--mine', mines ? '1' : '0', '--rate', '8000', '--peers', u(WAY), '--address', 'http://127.0.0.1:9']);
try {
  seed();
  miner(true);
  check('the seed follows the miner', await waitUntil(async () => (await tip(SEED))?.yukseklik >= 3 && await same(), { most: 60 }));
  // what happened on a test network on 17.12.2026: nobody restarted anything, a single block was lost on the way
  const h0 = (await tip(MINER)).yukseklik;
  cut();
  check('a block is lost on the way, both nodes run on', await waitUntil(async () => (await tip(MINER)).yukseklik > h0, { most: 60 }));
  open = true;
  const lost = (await tip(MINER)).yukseklik;
  check('the seed gets it afterwards and follows again', await waitUntil(async () => (await tip(SEED))?.yukseklik > lost && await same(), { most: 120 }), JSON.stringify([await tip(SEED), await tip(MINER)]));
  // and no further block comes that could tell the miner about it
  cut();
  const h1 = (await tip(MINER)).yukseklik;
  await waitUntil(async () => (await tip(MINER)).yukseklik >= h1 + 2, { most: 60 });
  run.get(MINER).kill(); await run.get(MINER).gone;
  open = true;
  miner(false);
  check('the seed gets the last blocks of a miner that has stopped mining', await waitUntil(async () => (await tip(MINER))?.yukseklik >= h1 + 2 && await same(), { least: 2, most: 120 }), JSON.stringify([await tip(SEED), await tip(MINER)]));
  run.get(MINER).kill(); await run.get(MINER).gone;
  miner(true);
  await waitUntil(async () => !!(await tip(MINER)), { most: 30 });
  for (const [what, blocks] of [['one block', 1], ['several blocks', 6]]) {
    run.get(SEED).kill(); await run.get(SEED).gone;
    const before = (await tip(MINER)).yukseklik;
    check(`the miner finds ${what} while the seed is away`, await waitUntil(async () => (await tip(MINER))?.yukseklik >= before + blocks, { most: 90 }), JSON.stringify([before, await tip(MINER), 'work needed', (await (await fetch(u(MINER) + '/status')).json())?.gerekenIs]) + run.get(MINER).log.slice(-1500));
    const gap = (await tip(MINER)).yukseklik;
    seed();
    check('the seed has them afterwards and follows again', await waitUntil(async () => (await tip(SEED))?.yukseklik > gap && await same(), { most: 120 }), JSON.stringify([await tip(SEED), await tip(MINER)]));
  }
  check('the miner says so in its log', /handed over \d+ missing blocks/.test(run.get(MINER).log), run.get(MINER).log.slice(-400));
  // more than a node goes back step by step (300), and a seed that has nothing yet: in two parts, with a pause of a minute between them
  for (const p of run.values()) p.kill();
  await Promise.all([...run.values()].map((p) => p.gone));
  rules = rulesOf(150); part = 'b';
  cut();
  miner(true);
  check('a miner alone, 350 blocks', await waitUntil(async () => (await tip(MINER))?.yukseklik >= 350, { most: 240 }), JSON.stringify(await tip(MINER)));
  run.get(MINER).kill(); await run.get(MINER).gone;
  open = true;
  seed(); miner(false);
  check('an empty seed gets them all', await waitUntil(async () => (await tip(SEED))?.yukseklik >= 350 && await same(), { most: 180 }), JSON.stringify([await tip(SEED), await tip(MINER)]) + run.get(MINER).log.slice(-600));
} finally {
  way.close(); cut();
  for (const p of run.values()) p.kill();
  await Promise.all([...run.values()].map((p) => p.gone));
  try { rmSync(temp, { recursive: true, force: true }); } catch { /* a file may still be open on Windows */ }
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

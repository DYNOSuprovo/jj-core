// A miner that nobody can reach from outside (at home, behind a router) and a seed that misses blocks: the miner hands them over (src/node/handover.rs).
// The miner names an address at which nobody answers, so the seed cannot fetch anything from it, as behind a router.
// Usage: node tests/e2e/unreachable-miner-test.mjs   (about 60 s; program: target/release/jjnet, or JJNET)
import { spawn } from 'node:child_process';
import { mkdtempSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { waitUntil } from './lib/wait.mjs';
const EXE = process.env.JJNET || join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-unreachable-')), SEED = 8250, MINER = 8251, u = (p) => 'http://127.0.0.1:' + p;
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const tip = async (p) => { try { return await (await fetch(u(p) + '/tip')).json(); } catch { return null; } };
const same = async () => { const [a, b] = [await tip(SEED), await tip(MINER)]; return !!a?.tepe && a.tepe === b?.tepe; };
const rules = JSON.stringify({ network: 'unreachable-test', networkSigHeight: 1, difficulty: 8, timedHeight: 1, blockTime: 2000, window: 20, initialWork: 2000, feeHeight: 1, strictBlockHeight: 1 });
const run = new Map();
const start = (port, extra) => { const d = join(temp, 'n' + port); mkdirSync(d, { recursive: true }); writeFileSync(join(d, 'rules.json'), rules); const p = spawn(EXE, ['node', '--port', String(port), '--name', 'n' + port, '--data', d, ...extra]); p.log = ''; p.stdout.on('data', (x) => { p.log += x; }); p.stderr.on('data', (x) => { p.log += x; }); p.gone = new Promise((r) => p.on('exit', r)); run.set(port, p); };
const seed = () => start(SEED, ['--mine', '0']);
try {
  seed();
  start(MINER, ['--mine', '1', '--rate', '8000', '--peers', u(SEED), '--address', 'http://127.0.0.1:9']);
  check('the seed follows the miner', await waitUntil(async () => (await tip(SEED))?.yukseklik >= 3 && await same(), { most: 60 }));
  for (const [what, blocks] of [['one block', 1], ['several blocks', 6]]) {
    run.get(SEED).kill(); await run.get(SEED).gone;
    const before = (await tip(MINER)).yukseklik;
    check(`the miner finds ${what} while the seed is away`, await waitUntil(async () => (await tip(MINER)).yukseklik >= before + blocks, { most: 90 }));
    const gap = (await tip(MINER)).yukseklik;
    seed();
    check('the seed has them afterwards and follows again', await waitUntil(async () => (await tip(SEED))?.yukseklik > gap && await same(), { most: 120 }), JSON.stringify([await tip(SEED), await tip(MINER)]));
  }
  check('the miner says so in its log', /handed over \d+ missing blocks/.test(run.get(MINER).log), run.get(MINER).log.slice(-400));
} finally {
  for (const p of run.values()) p.kill();
  await Promise.all([...run.values()].map((p) => p.gone));
  try { rmSync(temp, { recursive: true, force: true }); } catch { /* a file may still be open on Windows */ }
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

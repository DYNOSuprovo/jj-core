// A node that was off for a long time comes back by itself (sync_chain in src/node.rs), over a line like the one between a home and a rented server: 60 ms
// each way, and now and then a connection that breaks. On 21.12.2026 a node on such a line needed more than two minutes for 476 blocks and said nothing.
// Usage: node tests/e2e/catch-up-test.mjs   (about 3 minutes; program: target/release/jjnet, or JJNET)
import { spawn } from 'node:child_process';
import net from 'node:net';
import { mkdtempSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { waitUntil } from './lib/wait.mjs';
const EXE = process.env.JJNET || join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-catch-up-')), MINER = 8255, HOME = 8256, LINE = 8257, u = (p) => 'http://127.0.0.1:' + p, DELAY = 60, BREAKS = 40;
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
/** null also while the node is still opening: then it answers with 503 and a reason, not with what was asked for */
const tip = async (p) => { try { const r = await fetch(u(p) + '/tip'); return r.ok ? await r.json() : null; } catch { return null; } };
const height = async (p) => (await tip(p))?.yukseklik ?? -1;
// the line: every piece arrives DELAY ms later, and every BREAKS-th connection breaks off
let connections = 0, broken = 0;
const line = net.createServer((a) => {
  if (++connections % BREAKS === 0) { broken++; return setTimeout(() => a.destroy(), DELAY); }
  const b = net.connect(MINER, '127.0.0.1');
  for (const [from, to] of [[a, b], [b, a]]) { from.on('data', (d) => setTimeout(() => { if (!to.destroyed) to.write(d); }, DELAY)); from.on('end', () => setTimeout(() => to.end(), DELAY)); from.on('error', () => to.destroy()); }
}).listen(LINE, '127.0.0.1');
const rules = JSON.stringify({ network: 'catch-up-test', networkSigHeight: 1, difficulty: 8, timedHeight: 1, blockTime: 150, window: 20, initialWork: 1000, feeHeight: 1, strictBlockHeight: 1 });
const run = new Map();
const start = (port, extra) => { const d = join(temp, 'n' + port); mkdirSync(d, { recursive: true }); writeFileSync(join(d, 'rules.json'), rules); const p = spawn(EXE, ['node', '--port', String(port), '--name', 'n' + port, '--data', d, ...extra]); p.log = ''; p.stdout.on('data', (x) => { p.log += x; }); p.stderr.on('data', (x) => { p.log += x; }); p.gone = new Promise((r) => p.on('exit', r)); run.set(port, p); };
const stop = async (port) => { run.get(port).kill(); await run.get(port).gone; };
const home = () => start(HOME, ['--mine', '0', '--peers', u(LINE), '--address', 'http://127.0.0.1:9']);
try {
  start(MINER, ['--mine', '1', '--rate', '8000']);
  home();
  check('the node at home follows', await waitUntil(async () => (await height(HOME)) >= 10, { most: 90 }));
  await stop(HOME);
  const off = await height(MINER);
  check('it is off while 700 blocks are found', await waitUntil(async () => (await height(MINER)) >= off + 700, { most: 300 }), String(await height(MINER)));
  await stop(MINER);
  start(MINER, ['--mine', '0']);
  await waitUntil(async () => !!(await tip(MINER)), { most: 30 });
  const begun = Date.now(), before = connections;
  home();
  const back = await waitUntil(async () => { const [a, b] = [await tip(MINER), await tip(HOME)]; return !!a?.tepe && a.tepe === b?.tepe; }, { most: 90 });
  check(`it comes back by itself (${Math.round((Date.now() - begun) / 1000)} s, ${connections - before} connections)`, back, JSON.stringify([await tip(MINER), await tip(HOME)]) + run.get(HOME).log.slice(-700));
  check('and says so in its log', /behind .*fetching/.test(run.get(HOME).log), run.get(HOME).log.slice(-700));
} finally {
  line.close();
  for (const p of run.values()) p.kill();
  await Promise.all([...run.values()].map((p) => p.gone));
  try { rmSync(temp, { recursive: true, force: true }); } catch { /* a file may still be open on Windows */ }
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

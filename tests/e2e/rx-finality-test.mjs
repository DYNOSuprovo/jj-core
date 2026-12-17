// Does block finality work before and after the switch to RandomX: two Rust nodes (ports 7884-7885), a prober, temporary folder. Never touches a live network.
// A small copy of a live network's history: membership and finality are set up with the old method (SHA-256), the chain switches to RandomX
// at a given height, and finality must keep going.
// Usage: node tests/e2e/rx-finality-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';
import { waitUntil } from './lib/wait.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), JJNET = bin('jjnet');
const temp = mkdtempSync(join(tmpdir(), 'jj-rx-finality-')), proberKey = join(temp, 'deneyici.json'), processes = new Map(), outputs = new Map();
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const D = (port) => 'http://127.0.0.1:' + port;
const until = async (condition, s) => { for (let i = 0; i < s * 4; i++) { if (await condition()) return true; await sleep(250); } return false; };
const SWITCH = 45;
// the prober is the Rust one (`jjnet prober`); with --address it creates the key file if needed and prints the prober's address
const proberAddress = spawnSync(JJNET, ['prober', '--key', proberKey, '--address'], { encoding: 'utf8' }).stdout.trim();
const start = (port, peer, reward) => {
  const p = spawn(NODE, ['--port', String(port), '--name', 'f' + port, '--peers', D(peer), '--difficulty', '12', '--rate', '3000', '--prober', proberAddress, '--finality-min', '2', '--reward', reward, '--data', join(temp, 'd' + port),
    '--block-time', '1', '--randomx-height', String(SWITCH), '--randomx-initial-work', '40'], { stdio: ['ignore', 'pipe', 'pipe'] });
  p.stdout.on('data', (d) => outputs.set(port, (outputs.get(port) || '') + d)); p.stderr.on('data', (d) => outputs.set(port, (outputs.get(port) || '') + d));
  processes.set(port, p); return p;
};
const [A, B] = [7884, 7885], w1 = wallet(), w2 = wallet();

try {
  start(A, B, w1.address); start(B, A, w2.address);
  const bound = await until(async () => { const a = await get(D(A) + '/status'), c = await get(D(B) + '/status'); return a?.bag === w1.address && c?.bag === w2.address; }, 40);
  check('both nodes wrote their reward bind to the chain (in blocks mined the old way)', bound);
  const pr = spawn(JJNET, ['prober', '--nodes', D(A) + ',' + D(B), '--key', proberKey, '--interval', '2'], { stdio: 'ignore' }); processes.set('prober', pr);
  let a = null, c = null;
  await until(async () => { a = await get(D(A) + '/status'); c = await get(D(B) + '/status'); return a?.uye && c?.uye && a.kilitYuksekligi >= 4 && c.kilitYuksekligi >= 4; }, 60);
  check(`before the switch: both nodes are finality members, blocks get finalized (height ${a?.yukseklik}, finalized ${a?.kilitYuksekligi}, switch height ${SWITCH})`, !!a?.uye && !!c?.uye && a.kilitYuksekligi >= 4 && a.yukseklik < SWITCH, `member ${a?.uye}/${c?.uye}`);
  const passed = await until(async () => (await get(D(A) + '/tip'))?.yukseklik >= SWITCH + 3, 120);
  check('the chain passed the RandomX height', passed, JSON.stringify(await get(D(A) + '/tip')));
  // 45 seconds after the switch: the finalized height must follow right behind the chain, both nodes must stay on the same tip
  let reads = 0, behind = 0, apart = 0, mostBehind = 0;
  for (let i = 0; i < 30; i++) {
    await sleep(1500);      // fixed wait: one reading every 1.5 s
    const x = await get(D(A) + '/status'), y = await get(D(B) + '/status');
    reads++; if (!x || !y) { apart++; continue; }
    const gap = x.yukseklik - x.kilitYuksekligi; mostBehind = Math.max(mostBehind, gap);
    if (gap > 3 || y.yukseklik - y.kilitYuksekligi > 3) behind++;
    if (Math.abs(x.yukseklik - y.yukseklik) > 2) apart++;
  }
  await waitUntil(async () => { a = await get(D(A) + '/status'); c = await get(D(B) + '/status'); return a?.kilitYuksekligi > SWITCH + 5 && c?.kilitYuksekligi > SWITCH + 5; }, { most: 90 });
  check(`finality keeps going after the switch: in ${behind} of ${reads} reads finality was more than 3 blocks behind (at most ${mostBehind}); height ${a?.yukseklik}, finalized ${a?.kilitYuksekligi}`, behind <= 2 && a?.kilitYuksekligi > SWITCH + 5 && c?.kilitYuksekligi > SWITCH + 5);
  check('both nodes are still finality members after the switch and move together', !!a?.uye && !!c?.uye && apart === 0, `member ${a?.uye}/${c?.uye}, apart ${apart}`);
  const chain = (await get(D(A) + '/chain')) || [], rx = chain.filter((b) => b.yukseklik >= SWITCH), miners = new Set(rx.map((b) => b.kazan));
  check(`both nodes mined RandomX blocks (${rx.length} blocks); rewards go to both wallets`, miners.size === 2 && a?.bakiye?.[w1.address] > 0 && a?.bakiye?.[w2.address] > 0, `${miners.size} miners`);
  check('in RandomX blocks the service share goes to the wallet of the node that did not mine the block', rx.some((b) => (b.kazan === w1.address && b.odeme?.[w2.address] > 0) || (b.kazan === w2.address && b.odeme?.[w1.address] > 0)));
  // one node restarts: it loads the RandomX chain and the finality state from disk, finality keeps going
  processes.get(B).kill(); await sleep(1200);
  const aloneHeight = (await get(D(A) + '/status'))?.yukseklik;
  start(B, A, w2.address);
  const back = await until(async () => { const x = await get(D(A) + '/status'), y = await get(D(B) + '/status'); return x && y && y.uye && x.tepe === y.tepe && x.kilitYuksekligi > aloneHeight + 3 && y.kilitYuksekligi > aloneHeight + 3; }, 90);
  const last = await get(D(B) + '/status');
  check(`the restarted node loaded the RandomX chain from disk, finality moved on again (height ${last?.yukseklik}, finalized ${last?.kilitYuksekligi})`, back, `height while alone ${aloneHeight}`);
  const bad = [A, B].map((p) => (outputs.get(p) || '').split('\n').filter((s) => /MINED BLOCK REJECTED|panicked/.test(s)).length);
  check('no rejected mined block and no crash in the node logs', bad[0] + bad[1] === 0, JSON.stringify(bad));
} finally {
  for (const p of processes.values()) p.kill();
  await sleep(700);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

// Deep resync on real nodes (src/resync.rs, src/node/resync_run.rs). Runs only in .github/workflows/long-e2e.yml (about 12 minutes), not in ci.yml.
// Four member nodes A B C D (8140-8143, gateways 8150-8153). A B C are linked directly; D and A reach each other only through small TCP links in
// this process (8160, 8161). Test-chain values: E = 100, L = 100, K = 2, stateDepth 30, one block per second, so W = 2E = 200 blocks or seconds.
//   1. A cut longer than stateDepth, shorter than W: A B C (3 of 4) go on finalizing, D mines alone. After the merge D cannot sync block by
//      block; it warns about A's final, loads A's chain as a whole, adopts it without a restart, and its chain file holds that chain.
//   2. A cut longer than W: D refuses, with a warning and without a halt. A halt stored on disk stops D at the next start; with
//      --finality-checkpoint on the chain of the others D loads it, follows it, and the decision is kept for later starts.
// Usage: node tests/e2e/finality-v2-resync-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';
import { waitUntil } from './lib/wait.mjs';
import { pinFinalityStart } from './lib/finality-start.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), JJNET = bin('jjnet');
const temp = mkdtempSync(join(tmpdir(), 'jj-finality-v2-resync-')), proberKey = join(temp, 'deneyici.json'), processes = new Map(), outputs = new Map();
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const need = (name, condition, detail) => { check(name, condition, detail); if (!condition) throw new Error('stopping: the later checks need "' + name + '"'); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const until = async (condition, s) => { const end = Date.now() + s * 1000; while (Date.now() < end) { if (await condition()) return true; await sleep(500); } return false; };
const U = (port) => 'http://127.0.0.1:' + port;

const E = 100, W = 2 * E, DEPTH = 30;
const [A, B, C, D] = [8140, 8141, 8142, 8143], ALL = [A, B, C, D], [A_TO_D, D_TO_A] = [8160, 8161];
const NAMES = new Map([[A, 'A'], [B, 'B'], [C, 'C'], [D, 'D']]);
const PEERS = { [A]: [B, C, A_TO_D], [B]: [A, C], [C]: [A, B], [D]: [D_TO_A] };

const servers = [], sockets = new Set();
let linked = true;
const link = (port, target) => new Promise((resolve, reject) => {
  const server = net.createServer((c) => {
    if (!linked) { c.destroy(); return; }
    const up = net.connect(target, '127.0.0.1');
    for (const [s, other] of [[c, up], [up, c]]) { sockets.add(s); s.on('error', () => other.destroy()); s.on('close', () => sockets.delete(s)); }
    c.pipe(up); up.pipe(c);
  });
  server.on('error', reject);
  server.listen(port, '127.0.0.1', () => resolve(port));
  servers.push(server);
});
const cut = () => { linked = false; for (const s of sockets) s.destroy(); };
const heal = () => { linked = true; };

const proberAddress = spawnSync(JJNET, ['prober', '--key', proberKey, '--address'], { encoding: 'utf8' }).stdout?.trim();
const rewards = new Map(ALL.map((p) => [p, wallet().address]));
const dir = (port) => join(temp, 'd' + port);
const start = (port, extra = []) => {
  const p = spawn(NODE, ['--port', String(port), '--name', NAMES.get(port), '--peers', PEERS[port].map(U).join(','), '--difficulty', '12', '--rate', '3000', '--prober', proberAddress,
    '--data', dir(port), '--reward', rewards.get(port), '--block-time', '1', '--finality-epoch-blocks', String(E), '--finality-inactivity-blocks', String(E), '--finality-span-epochs', '2',
    '--state-depth', String(DEPTH), '--discovery', '0', ...extra], { stdio: ['ignore', 'pipe', 'pipe'] });
  for (const s of [p.stdout, p.stderr]) s.on('data', (d) => outputs.set(port, (outputs.get(port) || '') + d));
  processes.set(port, p);
};
const stop = async (ports) => { for (const p of ports) { processes.get(p)?.kill(); processes.delete(p); } await sleep(1500); };
const status = (ports) => Promise.all(ports.map((p) => get(U(p) + '/status')));
const log = (port) => outputs.get(port) || '';
const fin = (s) => s?.finalityV2?.final?.height ?? -1;
const top = (s) => s?.yukseklik ?? -1;
const brief = (st) => JSON.stringify(st.map((s) => s && { height: s.yukseklik, tip: s.tepe?.slice(0, 8), final: fin(s), halted: s.finalityV2?.halted, resync: s.finalityV2?.resync?.text }));
/** the block of a node's chain at one height */
const blockAt = async (port, height) => {
  let h = (await get(U(port) + '/tip'))?.tepe;
  for (;;) {
    const l = h && await get(U(port) + '/blocks/' + h);
    if (!Array.isArray(l) || !l.length) return null;
    const b = l.find((x) => x.yukseklik === height);
    if (b) return b;
    if (l.at(-1).yukseklik < height) return null;
    h = l.at(-1).onceki;
  }
};
const onDisk = (port) => readFileSync(join(dir(port), 'zincir.jsonl'), 'utf8').trim().split('\n').map((l) => JSON.parse(l));
const sameChain = (st) => st.every((s) => s?.tepe) && Math.abs(fin(st[0]) - fin(st.at(-1))) <= 3;
/** D's final block is on A's chain */
const follows = async () => { const f = (await get(U(D) + '/tip'))?.final; return !!f && (await blockAt(A, f.height))?.hash === f.hash; };

try {
  await Promise.all([link(A_TO_D, D), link(D_TO_A, A)]);
  for (const p of ALL) start(p);
  let st = [];
  await until(async () => (await status(ALL)).every(Boolean), 40);
  processes.set('prober', spawn(JJNET, ['prober', '--nodes', ALL.map(U).join(','), '--key', proberKey, '--interval', '2'], { stdio: 'ignore' }));
  const pin = await pinFinalityStart({ ports: ALL, members: ALL, get, url: U, dataDir: dir, stop, start: (p) => start(p) });
  need('the start block is set and the nodes run again', pin !== null);
  const up = await until(async () => { st = await status(ALL); return st.every((s) => fin(s) >= pin.H + 3 && s.finalityV2.epochSetSize === 4); }, 150);
  need(`start: four members, finality on every node (finals ${st.map(fin)})`, up, brief(st));
  const run = await get(U(A) + '/blocks/' + st[0].tepe);
  check(`/blocks: a run of linked blocks, highest first (${run?.length})`, run?.length > 10 && run[0].hash === st[0].tepe && run.every((b, i) => i === 0 || (run[i - 1].onceki === b.hash && run[i - 1].yukseklik === b.yukseklik + 1)));

  // ---- 1. longer than stateDepth, shorter than W
  cut();
  await sleep(2000);
  st = await status(ALL);
  const c0 = Math.max(...st.map(top)), t0 = Date.now();
  const apart = await until(async () => { st = await status(ALL); return top(st[3]) > c0 + DEPTH + 5 && fin(st[0]) > c0 + DEPTH; }, W - 50);
  need(`cut 1: A B C go on finalizing (final ${fin(st[0])}) and D mines more than stateDepth blocks alone (${c0} -> ${top(st[3])}, ${Math.round((Date.now() - t0) / 1000)} s)`, apart && fin(st[3]) <= c0 + 1, brief(st));
  const pid = processes.get(D).pid;
  heal();
  const followed = await until(async () => { st = await status(ALL); return fin(st[3]) > c0 + DEPTH && await follows(); }, 90);
  check(`merge 1: D follows the finalized chain (finals ${st.map(fin)})`, followed && processes.get(D).pid === pid, brief(st));
  check('merge 1: D warned about A\'s final first, naming the peer', /PEER WARNING: .*8161.*claims final block/.test(log(D)));
  check('merge 1: by a deep resync over Noise, started and finished', /DEEP RESYNC: started from http:\/\/127\.0\.0\.1:8161 \(identity [0-9a-f]{88}\)/.test(log(D)) && /DEEP RESYNC: \d+ blocks above height \d+ taken from/.test(log(D)), log(D).split('\n').filter((l) => /RESYNC/.test(l)).join(' | '));
  check('merge 1: /status says so, nobody halted', /taken from/.test(st[3]?.finalityV2?.resync?.text ?? '') && st.every((s) => !s?.finalityV2?.halted), brief(st));
  const disk = onDisk(D);
  check('merge 1: the chain file is one chain from block 1 on, and no second version is left', disk[0].yukseklik === 1 && disk.slice(0, c0 + DEPTH).every((b, i) => i === 0 || b.onceki === disk[i - 1].hash) && !existsSync(join(dir(D), 'zincir.jsonl.new')));
  await stop([D]);
  start(D);
  const again = await until(async () => { st = await status(ALL); return fin(st[3]) > c0 + DEPTH + 10 && sameChain(st) && await follows(); }, 60);
  check(`merge 1: after a restart D is on the same chain and goes on (finals ${st.map(fin)})`, again, brief(st));

  // ---- 2. longer than W
  cut();
  await sleep(2000);
  st = await status(ALL);
  const c1 = Math.max(...st.map(top));
  await waitUntil(async () => { st = await status(ALL); return fin(st[0]) > c1 + DEPTH && top(st[3]) > c1 + DEPTH; }, { least: W + 20, most: W + 140 });
  need(`cut 2: more than W later A B C finalize (${fin(st[0])}), D is alone (${c1} -> ${top(st[3])})`, fin(st[0]) > c1 + DEPTH && top(st[3]) > c1 + DEPTH, brief(st));
  const before = log(D).length;
  heal();
  const refused = await until(async () => /DEEP RESYNC: refused, .*--finality-checkpoint/.test(log(D).slice(before)), 90);
  st = await status(ALL);
  check('merge 2: D refuses the chain of the others, with a warning that names the way around', refused, log(D).slice(before).split('\n').filter((l) => /RESYNC/.test(l)).join(' | '));
  check('merge 2: nobody halts, D stays on its own chain', st.every((s) => s?.finalityV2 && !s.finalityV2.halted) && fin(st[3]) <= c1 + 1, brief(st));

  // a halt stored by an earlier run: in force at the next start
  await stop([D]);
  const haltFile = join(dir(D), 'finality-halt.json');
  writeFileSync(haltFile, JSON.stringify({ reason: 'conflicting finals (test)', fork: c1, time: Date.now(), resolved: null }) + '\n');
  start(D);
  await until(async () => { st = await status([D]); return !!st[0]; }, 30);
  const h = top(st[0]);
  await sleep(8000);
  st = await status([D]);
  check('a stored halt: D does not mine after the restart and says why', /conflicting finals \(test\)/.test(st[0]?.finalityV2?.halted ?? '') && top(st[0]) === h && /stored halt, not decided/.test(log(D)), brief(st));
  // the operator decides for the chain of the others
  const chosen = await blockAt(A, c1 + 5);
  need('a block of the other chain above the fork', !!chosen);
  await stop([D]);
  start(D, ['--finality-checkpoint', chosen.hash]);
  const resolved = await until(async () => { st = await status(ALL); return st[3]?.finalityV2 && !st[3].finalityV2.halted && await follows() && fin(st[3]) > c1 + DEPTH; }, 120);
  check(`checkpoint: D loads the chain with the named block and follows it (finals ${st.map(fin)})`, resolved && /ordered by --finality-checkpoint/.test(log(D)), brief(st));
  check('checkpoint: the decision is stored', JSON.parse(readFileSync(haltFile, 'utf8')).resolved === chosen.hash);
  await stop([D]);
  start(D);
  const kept = await until(async () => { st = await status(ALL); return st[3]?.finalityV2 && !st[3].finalityV2.halted && st[3].finalityV2.checkpoint === chosen.hash && await follows(); }, 60);
  check('checkpoint: a later start without the option keeps the decision and does not halt', kept, brief(st));

  const bad = ALL.map((p) => log(p).split('\n').filter((s) => /MINED BLOCK REJECTED|panicked|PEER REMOVED|CHAIN FILE/.test(s)));
  check('logs: no rejected own block, no crash, no peer removed', bad.every((l) => l.length === 0), JSON.stringify(bad.map((l) => l.slice(0, 3))));
} catch (e) {
  failed++; console.log('  FAIL   ' + (e?.stack || e));
} finally {
  for (const p of processes.values()) p.kill();
  for (const s of sockets) s.destroy();
  for (const s of servers) s.close();
  await sleep(700);
  if (failed) for (const p of ALL) console.log(`\n---- last log lines of ${NAMES.get(p)}\n` + log(p).split('\n').slice(-60).join('\n'));
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

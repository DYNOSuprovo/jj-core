// Finality v2 after a partition LONGER than E, on real nodes. Runs only in .github/workflows/long-e2e.yml (about 8 minutes), not in ci.yml.
// Five member nodes A B C D I (8110-8114, gateways 8120-8124). A B C are linked directly. D and I reach A, and A reaches them, only
// through small TCP links in this process (8130-8133); cutting the links makes three sides without stopping any node:
//   {A,B,C}: 3 of 5, they mine          {D}: mines alone          {I}: --mine 0, so its tip stays at the cut
// Every node runs with --discovery 0. Test-chain values: E = 40, L = 40, K = 2, stateDepth 30, one block per second;
// finality v2 starts from a block of the running chain at a future height H (lib/finality-start.mjs).
//
// What the rules say (src/finality.rs, README "--allow-deep-reorg"):
//   1. During the cut nobody finalizes at first: 3 of 5 is not more than 2/3. Members without a vote record for L blocks leave the
//      epoch set, one per epoch here. Then A B C are more than 2/3 of a later set, and a link spanning more than K epochs counts with its
//      target epoch's set only: finality returns on their side, marked RECOVERY. D alone never finalizes.
//   2. Links back, no restart. I: its fork point is within E of its own tip, so the normal depth rule applies and it follows A B C, through
//      the RECOVERY final. D: the fork is deeper than E, and the exception (a higher final, none of the new finals RECOVERY) does NOT hold,
//      so D stays on its own chain. D has no final of its own above the cut, so there are no conflicting finals: nobody may halt.
//      (D may load A's chain as a whole, src/resync.rs; that does not change the rule. Or it refuses to, because its own last final is older than
//      W = 2E by then. Both give the same result here; finality-v2-resync-test.mjs shows the case that is followed.)
//   3. The operator's way out for D: restart with the chain file removed, identity and vote log kept. D loads the chain of A B C, all five
//      agree, the two lost members return to the epoch set, finals are plain "kilit" again, and no vote log holds a slashable pair.
// CONFLICTING FINALITY would need finals on two sides; it is an error everywhere in this test.
// Usage: node tests/e2e/finality-v2-long-partition-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, readFileSync, existsSync } from 'node:fs';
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
const temp = mkdtempSync(join(tmpdir(), 'jj-finality-v2-long-')), proberKey = join(temp, 'deneyici.json'), processes = new Map(), outputs = new Map();
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const U = (port) => 'http://127.0.0.1:' + port;
/** waits until the condition holds; the limit is wall-clock time, because the requests inside can be slow */
const until = async (condition, s) => { const end = Date.now() + s * 1000; while (Date.now() < end) { if (await condition()) return true; await sleep(250); } return false; };

const E = 40;
let H = 0;                                        // finalityV2Height, set once the start block is known
const [A, B, C, D, I] = [8110, 8111, 8112, 8113, 8114];
const ALL = [A, B, C, D, I], SIDE = [A, B, C];
const NAMES = new Map([[A, 'A'], [B, 'B'], [C, 'C'], [D, 'D'], [I, 'I']]);

// ---- the links that can be cut
const servers = [], sockets = new Set();
let linked = true;
/** a TCP link from `port` to the node on `target`; while the network is cut every connection is closed at once */
const link = (port, target) => new Promise((resolve, reject) => {
  const server = net.createServer((c) => {
    if (!linked) { c.destroy(); return; }
    const up = net.connect(target, '127.0.0.1');
    for (const [s, other] of [[c, up], [up, c]]) {
      sockets.add(s);
      s.on('error', () => other.destroy());
      s.on('close', () => sockets.delete(s));
    }
    c.pipe(up); up.pipe(c);
  });
  server.on('error', reject);
  server.listen(port, '127.0.0.1', () => resolve(port));
  servers.push(server);
});
const cut = () => { linked = false; for (const s of sockets) s.destroy(); };
const heal = () => { linked = true; };

const [A_TO_D, D_TO_A, A_TO_I, I_TO_A] = [8130, 8131, 8132, 8133];
const PEERS = { [A]: [B, C, A_TO_D, A_TO_I], [B]: [A, C], [C]: [A, B], [D]: [D_TO_A], [I]: [I_TO_A] };
const proberAddress = spawnSync(JJNET, ['prober', '--key', proberKey, '--address'], { encoding: 'utf8' }).stdout?.trim();
const rewards = new Map(ALL.map((p) => [p, wallet().address]));
const start = (port, mine) => {
  const p = spawn(NODE, ['--port', String(port), '--name', NAMES.get(port), '--peers', PEERS[port].map(U).join(','), '--difficulty', '12', '--rate', '3000', '--prober', proberAddress,
    '--data', join(temp, 'd' + port), '--reward', rewards.get(port), '--block-time', '1', '--finality-epoch-blocks', String(E),
    '--finality-inactivity-blocks', String(E), '--finality-span-epochs', '2', '--state-depth', '30', '--discovery', '0', ...(mine ? [] : ['--mine', '0'])], { stdio: ['ignore', 'pipe', 'pipe'] });
  for (const s of [p.stdout, p.stderr]) s.on('data', (d) => outputs.set(port, (outputs.get(port) || '') + d));
  processes.set(port, p);
};
const status = (ports) => Promise.all(ports.map((p) => get(U(p) + '/status')));
const fin = (s) => s?.finalityV2?.final?.height ?? -1;
const top = (s) => s?.yukseklik ?? -1;
/** the lock mark of one height on a node's chain: open, kilit or recovery */
const mark = async (port, h) => (await get(U(port) + '/confirmed?h=' + h))?.finalityV2?.lock ?? null;
const agree = (st) => st.every((s) => s?.tepe && s.tepe === st[0].tepe);
const notHalted = (st) => st.every((s) => s?.finalityV2 && !s.finalityV2.halted);
const voteLog = (port) => { const f = join(temp, 'd' + port, 'oy-kaydi.jsonl'); return existsSync(f) ? readFileSync(f, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l).oy) : []; };
const parseVote = (text) => { const [, , ht, , hs] = text.split('|'); return { ht: +ht, hs: +hs }; };
const brief = (st) => JSON.stringify(st.map((s) => s && { height: s.yukseklik, final: fin(s), lock: s.finalityV2?.finalLock, set: s.finalityV2?.epochSetSize, halted: s.finalityV2?.halted }));
const need = (name, condition, detail) => { check(name, condition, detail); if (!condition) throw new Error('stopping: the later checks need "' + name + '"'); };

try {
  await Promise.all([link(A_TO_D, D), link(D_TO_A, A), link(A_TO_I, I), link(I_TO_A, A)]);
  for (const p of ALL) start(p, p !== I);
  let st = [];
  await until(async () => (await status(ALL)).every(Boolean), 40);
  processes.set('prober', spawn(JJNET, ['prober', '--nodes', ALL.map(U).join(','), '--key', proberKey, '--interval', '2'], { stdio: 'ignore' }));
  const stop = async (ports) => { for (const p of ports) { processes.get(p)?.kill(); processes.delete(p); } await sleep(1000); };
  const pin = await pinFinalityStart({ ports: ALL, members: ALL, get, url: U, dataDir: (p) => join(temp, 'd' + p), stop, start: (p) => start(p, p !== I) });
  need('the start block is set and the nodes run again', pin !== null);
  H = pin.H;
  const up = await until(async () => { st = await status(ALL); return st.every((s) => s?.finalityV2?.active && fin(s) >= H + 2 && s.finalityV2.epochSetSize === 5); }, 240);
  need(`start: five members, v2 finality on every node (finals ${st.map(fin)})`, up, brief(st));

  // ---- 1. the cut, until A B C have a RECOVERY final and D's own branch is deeper than E
  cut();
  await sleep(2000);                                                     // what was already under way arrives
  st = await status(ALL);
  const c0 = Math.max(...st.map(top)), h1 = c0 + 5;                      // h1: a height that only exists after the cut
  console.log(`cut at height ${c0}, finals ${st.map(fin)}`);
  let recovered = null;
  const ready = await until(async () => { st = await status(ALL); if (!recovered && await mark(A, h1) === 'recovery') recovered = fin(st[0]); return recovered !== null && top(st[3]) > c0 + E + 5; }, 600);
  need(`cut: A B C finalize again through RECOVERY (final ${recovered}) and D mined more than E blocks alone (height ${top(st[3])})`, ready, brief(st));
  const marks = await Promise.all(SIDE.map((p) => mark(p, h1)));
  check(`cut: A B C all show height ${h1} as "recovery" (${marks})`, marks.every((m) => m === 'recovery'));
  check(`cut: finality stalled for at least E first (${c0} -> ${recovered})`, recovered - c0 >= E);
  check(`cut: the lost members leave the epoch set (size ${st[0]?.finalityV2?.epochSetSize} of 5)`, st[0]?.finalityV2?.epochSetSize < 5);
  check(`cut: D alone finalizes nothing above the cut (final ${fin(st[3])})`, fin(st[3]) >= 0 && fin(st[3]) <= c0);
  check(`cut: I has not moved (height ${top(st[4])})`, top(st[4]) >= 0 && top(st[4]) <= c0);
  check('cut: D is on another branch than A B C', st[3]?.tepe !== st[0]?.tepe && await mark(D, h1) === 'open');
  const dBefore = top(st[3]), aBefore = fin(st[0]);

  // ---- 2. the links are back; no node is restarted
  heal();
  const followed = await until(async () => { st = await status(ALL); return st[4]?.tepe && st[4].tepe === st[0]?.tepe && fin(st[4]) >= recovered; }, 90);
  check(`merge: I follows A B C through the RECOVERY final (heights ${top(st[4])} and ${top(st[0])}, I shows "${await mark(I, h1)}")`, followed && await mark(I, h1) === 'recovery', brief(st));
  // D polls a peer every 2.5 s and gets every new block pushed: 30 s are time enough to switch, if it would
  await waitUntil(async () => { st = await status(ALL); return top(st[3]) > dBefore && fin(st[0]) > aBefore; }, { least: 30, most: 150 });
  check(`merge: D stays on its own chain, RECOVERY finality is not followed below tip - E (height ${dBefore} -> ${top(st[3])}, final ${fin(st[3])})`,
    top(st[3]) > dBefore && fin(st[3]) <= c0 && await mark(D, h1) === 'open', brief(st));
  check(`merge: A B C keep their chain and go on finalizing (final ${aBefore} -> ${fin(st[0])})`, fin(st[0]) > aBefore && await mark(A, h1) === 'recovery', brief(st));
  check('merge: no conflicting finals, so no node halts', notHalted(st), brief(st));

  // ---- 3. the operator resyncs D: same identity and vote log, the chain from its peer (no mining, so it starts no chain of its own)
  processes.get(D).kill(); processes.delete(D);
  await sleep(1500);
  const votesBefore = voteLog(D).length;
  rmSync(join(temp, 'd' + D, 'zincir.jsonl'));
  start(D, false);
  const resynced = await until(async () => { st = await status(ALL); return agree(st) && fin(st[3]) >= recovered; }, 120);
  check(`resync: D is on the chain of the others (finals ${st.map(fin)})`, resynced, brief(st));
  const back = await until(async () => { st = await status(ALL); return agree(st) && st.every((s) => s.finalityV2?.epochSetSize === 5 && s.finalityV2.member && s.finalityV2.finalLock === 'kilit' && fin(s) > recovered); }, 360);
  check(`resync: D and I are members again, all five agree, finals are "kilit" (finals ${st.map(fin)})`, back, brief(st));
  check(`resync: D votes again (${votesBefore} -> ${voteLog(D).length} votes)`, voteLog(D).length > votesBefore);
  check('resync: no node halted, vote logs ok', notHalted(st) && st.every((s) => s.finalityV2.voteLog === 'ok'), brief(st));

  for (const p of ALL) {
    const v = voteLog(p).map(parseVote).sort((a, b) => a.ht - b.ht || a.hs - b.hs);
    const doubles = v.length - new Set(v.map((x) => x.ht)).size, surround = v.some((a) => v.some((b) => a.hs < b.hs && b.ht < a.ht));
    check(`${NAMES.get(p)}: the vote log (${v.length} votes) has no double and no surrounding vote`, v.length > 3 && doubles === 0 && !surround, `doubles ${doubles}, surround ${surround}`);
  }
  const bad = ALL.map((p) => (outputs.get(p) || '').split('\n').filter((s) => /CONFLICTING FINALITY|finality evidence against|MINED BLOCK REJECTED|panicked/.test(s)));
  check('logs: no conflicting finality, no evidence, no rejected own block, no crash', bad.every((l) => l.length === 0), JSON.stringify(bad.map((l) => l.slice(0, 3))));
} catch (e) {
  failed++; console.log('  FAIL   ' + (e?.stack || e));
} finally {
  for (const p of processes.values()) p.kill();
  for (const s of sockets) s.destroy();
  for (const s of servers) s.close();
  await sleep(700);
  if (failed) for (const p of ALL) console.log(`\n---- last log lines of ${NAMES.get(p)}\n` + (outputs.get(p) || '').split('\n').slice(-60).join('\n'));
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

// Finality v2 under partitions (ports 7743-7749): four member nodes A B C D (7743-7746) and three relay nodes X Y Z (7747-7749)
// that do not mine and are not probed. Direct link A-B; X joins {A,B} and C, Y joins C and D, Z joins {A,B} and D. Every node runs
// with --discovery 0, so its peer list stays exactly --peers (the first discovery round would otherwise copy the relays' peer
// lists within a second and connect the members directly), and killing relays cuts the network:
//   2/2  {A,B} | {C,D}: kill X and Z (Y keeps C-D)          3/1  {A,B,C} | {D}: kill Y and Z (X keeps A,B-C)
// Small test-chain values: E = 40, L = 40, K = 2, stateDepth 30, one block per second; finality v2 starts from a block of the
// running chain at a future height H (lib/finality-start.mjs); partitions last
// well under E blocks. Scenarios:
//   1. 2/2 for less than E: no side finalizes (2 of 4 < 2/3), blocks keep flowing; after the merge finality resumes on one
//      chain and all agree.
//   2. 3/1: the 3 side keeps finalizing; D rejoins, follows, and its vote log stays free of double and surrounding votes.
//   3. Equivocation: a second vote of member A at a target height A already voted, signed with A's key (read from its data
//      dir), is posted to B: B builds the evidence, it enters a block, and A is out of the set from the epoch the rules give.
// Usage: node tests/e2e/finality-v2-partition-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, readFileSync, existsSync } from 'node:fs';
import { createPrivateKey, createPublicKey, sign as edSign } from 'node:crypto';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';
import { waitUntil } from './lib/wait.mjs';
import { pinFinalityStart } from './lib/finality-start.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), JJNET = bin('jjnet');
const temp = mkdtempSync(join(tmpdir(), 'jj-finality-v2-partition-')), proberKey = join(temp, 'deneyici.json'), processes = new Map(), outputs = new Map();
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', body: JSON.stringify(body), headers: { 'content-type': 'application/json' }, signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const D = (port) => 'http://127.0.0.1:' + port;
const until = async (condition, s) => { for (let i = 0; i < s * 4; i++) { if (await condition()) return true; await sleep(250); } return false; };

const E = 40;
let H = 0;                                        // finalityV2Height, set once the start block is known
const [A, B, C, Dd, X, Y, Z] = [7743, 7744, 7745, 7746, 7747, 7748, 7749];
const MEMBERS = [A, B, C, Dd];
const PEERS = { [A]: [B, X, Z], [B]: [A, X, Z], [C]: [X, Y], [Dd]: [Y, Z], [X]: [A, B, C], [Y]: [C, Dd], [Z]: [A, B, Dd] };
const proberAddress = spawnSync(JJNET, ['prober', '--key', proberKey, '--address'], { encoding: 'utf8' }).stdout.trim();
const rewards = new Map(MEMBERS.map((p) => [p, wallet().address]));
const start = (port) => {
  const relay = !MEMBERS.includes(port);
  const args = ['--port', String(port), '--name', 'p' + port, '--peers', PEERS[port].map(D).join(','), '--difficulty', '12', '--rate', '3000', '--prober', proberAddress,
    '--data', join(temp, 'd' + port), '--block-time', '1', '--finality-epoch-blocks', String(E),
    '--finality-inactivity-blocks', String(E), '--finality-span-epochs', '2', '--state-depth', '30', '--discovery', '0'];
  if (relay) args.push('--mine', '0'); else args.push('--reward', rewards.get(port));
  const p = spawn(NODE, args, { stdio: ['ignore', 'pipe', 'pipe'] });
  p.stdout.on('data', (d) => outputs.set(port, (outputs.get(port) || '') + d)); p.stderr.on('data', (d) => outputs.set(port, (outputs.get(port) || '') + d));
  processes.set(port, p); return p;
};
const stop = async (ports) => { for (const p of ports) { processes.get(p)?.kill(); processes.delete(p); } await sleep(800); };
const status = (ports) => Promise.all(ports.map((p) => get(D(p) + '/status')));
const fin = (s) => s?.finalityV2?.final?.height ?? -1;
const voteLog = (port) => { const f = join(temp, 'd' + port, 'oy-kaydi.jsonl'); return existsSync(f) ? readFileSync(f, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l).oy) : []; };
/** precondition of a cut: no member of `a` lists a member of `b` as a peer (and back), and their tips diverge within seconds */
const cutIsReal = async (name, a, b) => {
  const lists = await Promise.all([...a, ...b].map((p) => get(D(p) + '/peers')));
  const crossing = [...a, ...b].map((p, i) => [p, (lists[i] || []).filter((u) => (a.includes(p) ? b : a).map(D).includes(u))]).filter(([, l]) => l.length);
  check(`${name}: precondition, no member lists a member of the other side as a peer`, lists.every(Boolean) && crossing.length === 0, JSON.stringify(crossing));
  const apart = await until(async () => { const [x, y] = await Promise.all([get(D(a[0]) + '/tip'), get(D(b[0]) + '/tip')]); return !!(x && y && x.tepe !== y.tepe); }, 10);
  check(`${name}: precondition, the two sides' tips diverge within 10 s`, apart);
  return crossing.length === 0 && apart;
};
/**
 * The height of the last block that the chains of `a` and `b` have in common. After a cut a side may still finalize up to there: the votes for those blocks
 * can have arrived before it. It must never finalize a block of its own. How far the finals were behind at the cut is chance, so nothing is compared with that.
 */
const lastCommon = async (a, b) => {
  const chain = async (port) => { const l = []; for (let h = (await get(D(port) + '/tip'))?.tepe; h && l.length < 3 * E;) { const x = await get(D(port) + '/block/' + h); if (!x) break; l.push(x); h = x.onceki; } return l; };
  const [x, y] = [await chain(a), new Set((await chain(b)).map((k) => k.hash))];
  return x.find((k) => y.has(k.hash))?.yukseklik ?? -1;
};
const parseVote = (text) => { const [, root, ht, t, hs, s] = text.split('|'); return { root, ht: +ht, t, hs: +hs, s }; };

try {
  for (const p of [X, Y, Z, ...MEMBERS]) start(p);
  await until(async () => (await status([...MEMBERS, X, Y, Z])).every((s) => s), 30);
  const pr = spawn(JJNET, ['prober', '--nodes', MEMBERS.map(D).join(','), '--key', proberKey, '--interval', '2'], { stdio: 'ignore' }); processes.set('prober', pr);
  const pin = await pinFinalityStart({ ports: [X, Y, Z, ...MEMBERS], members: MEMBERS, get, url: D, dataDir: (p) => join(temp, 'd' + p), stop, start });
  if (!pin) throw new Error('the start block could not be set');
  H = pin.H;
  let st = [];
  const up = await until(async () => { st = await status(MEMBERS); return st.every((s) => s?.finalityV2?.active && fin(s) >= H + 3 && s.finalityV2.epochSetSize === 4); }, 70);
  check(`start: four members, v2 finality on every node (finals ${st.map(fin)})`, up, JSON.stringify(st.map((s) => s?.finalityV2)));

  // ---- 1. a 2/2 partition shorter than E
  await stop([X, Z]);
  if (!await cutIsReal('2/2', [A, B], [C, Dd])) throw new Error('the 2/2 partition did not form; the partition checks would be meaningless');
  const cut = await status(MEMBERS), f0 = Math.max(...cut.map(fin)), h0 = cut.map((s) => s?.yukseklik ?? 0);
  // Both sides must keep producing; how fast is luck (18 s give about 11 blocks on each side, and 2 have been seen). So: at least 18 s, then until every node
  // has 3 more blocks. Not longer than E - 8 blocks on the faster side, because a partition of E blocks or more is another case (RECOVERY).
  await sleep(18_000);
  let during = [];
  const grown = () => during.map((s, i) => (s?.yukseklik ?? h0[i]) - h0[i]);
  await until(async () => { during = await status(MEMBERS); return grown().every((n) => n >= 3) || Math.max(...grown()) >= E - 8; }, 120);
  check(`2/2: blocks keep flowing on both sides (heights ${h0} -> ${during.map((s) => s?.yukseklik)})`, grown().every((n) => n >= 3),
    JSON.stringify(during.map((s, i) => ({ port: MEMBERS[i], halted: s?.finalityV2?.halted, clock: s?.clockWarning, disk: s?.diskWarnings, log: (outputs.get(MEMBERS[i]) || '').split('\n').slice(-4) }))));
  const fork = await lastCommon(A, C);
  check(`2/2: no side finalizes a block of its own (last common block ${fork}, finals ${during.map(fin)})`, fork > 0 && during.every((s) => fin(s) <= fork && s.yukseklik > fork));
  check('2/2: the two sides are on different tips', during[0]?.tepe !== during[2]?.tepe);
  start(X); start(Z);
  const merged = await until(async () => { st = await status(MEMBERS); return st.every((s) => s && s.tepe === st[0].tepe && fin(s) >= f0 + 3); }, 50);
  check(`after the merge finality resumes on one chain, all four agree (finals ${st.map(fin)}, tips ${new Set(st.map((s) => s?.tepe)).size})`, merged);
  check('no CONFLICTING FINALITY after the 2/2 partition', MEMBERS.every((p) => !/CONFLICTING FINALITY/.test(outputs.get(p) || '')));

  // ---- 2. a 3/1 partition
  await stop([Y, Z]);
  if (!await cutIsReal('3/1', [A, B, C], [Dd])) throw new Error('the 3/1 partition did not form; the partition checks would be meaningless');
  const cut3 = await status(MEMBERS), f3 = Math.max(...cut3.map(fin));
  let during3 = [];
  await waitUntil(async () => { during3 = await status(MEMBERS); return during3.slice(0, 3).every((s) => fin(s) >= f3 + 5); }, { least: 15, most: 120 });
  check(`3/1: the side of three keeps finalizing (final ${f3} -> ${during3.slice(0, 3).map(fin)})`, during3.slice(0, 3).every((s) => fin(s) >= f3 + 5));
  const fork3 = await lastCommon(A, Dd);
  check(`3/1: D alone does not (last common block ${fork3}, final ${fin(during3[3])})`, fork3 > 0 && fin(during3[3]) <= fork3);
  start(Y); start(Z);
  const back = await until(async () => { st = await status(MEMBERS); return st.every((s) => s && s.tepe === st[0].tepe) && fin(st[3]) > fin(during3[0]); }, 40);
  check(`3/1: D rejoins and follows the finalized chain (D final ${fin(st[3])}, others ${fin(st[0])})`, back);
  const dv = voteLog(Dd).map(parseVote);
  const heights = dv.map((v) => v.ht), doubles = heights.length - new Set(heights).size;
  const surrounds = dv.some((a) => dv.some((b) => a.hs < b.hs && b.ht < a.ht));
  check(`3/1: D's vote log (${dv.length} votes) has no double and no surrounding vote, and is ok in /status`, dv.length > 3 && doubles === 0 && !surrounds && st[3]?.finalityV2?.voteLog === 'ok', `doubles ${doubles}, surround ${surrounds}`);
  const moreVotes = await until(async () => voteLog(Dd).length > dv.length, 20);
  check('3/1: D votes again on the shared chain after rejoining', moreVotes);

  // ---- 3. equivocation by member A
  const keyHex = JSON.parse(readFileSync(join(temp, 'd' + A, 'kimlik.json'), 'utf8')).gizli;
  const privateKey = createPrivateKey({ key: Buffer.from(keyHex, 'hex'), format: 'der', type: 'pkcs8' });
  const address = createPublicKey(privateKey).export({ type: 'spki', format: 'der' }).toString('hex');
  const mine = voteLog(A);
  const last = parseVote(mine[mine.length - 1]);
  const other = 'ab'.repeat(32) === last.t ? 'cd'.repeat(32) : 'ab'.repeat(32);
  const text = `kilit2|${last.root}|${last.ht}|${other}|${last.hs}|${last.s}`;
  const r = await post(D(B) + '/vote', { adres: address, oy: text, imza: edSign(null, Buffer.from(text), privateKey).toString('hex') });
  check('the second vote of A (same target height, another target) is posted to B', r !== null, JSON.stringify(r));
  // Evidence in block b counts at the first snapshot H + kE at or above b, which gives the set of epoch k + 1, starting one E later: up to
  // 2E blocks in all. So this waits for that height, not for a number of seconds.
  const evidenceBlock = async () => {
    let h = (await get(D(B) + '/tip'))?.tepe;
    for (let i = 0; h && i < 3 * E; i++) { const x = await get(`${D(B)}/block/${h}`); if (!x || x.yukseklik < H) return null; if (x.oylar?.some((k) => k.tur === 'kanit')) return x.yukseklik; h = x.onceki; }
    return null;
  };
  let at = null;
  await until(async () => (at = await evidenceBlock()) !== null, 30);
  check(`the evidence entered a block (height ${at})`, at !== null);
  const epoch = Math.ceil((at - H) / E) + 1, from = H + epoch * E;
  const tooEarly = [];
  const reached = await until(async () => {
    st = await status([B, C, Dd]);
    for (const s of st) if (s?.finalityV2?.epoch < epoch && s.finalityV2.epochSetSize !== 4) tooEarly.push([s.yukseklik, s.finalityV2.epochSetSize]);
    return [...st, await get(D(A) + '/status')].every((s) => s?.finalityV2?.epoch >= epoch);
  }, 4 * E);
  const sa = await get(D(A) + '/status');
  check(`A left the set of epoch ${epoch}, from height ${from} on (heights ${st.map((s) => s?.yukseklik)}, set sizes ${st.map((s) => s?.finalityV2?.epochSetSize)}, A member ${sa?.finalityV2?.member})`,
    reached && tooEarly.length === 0 && st.every((s) => s.finalityV2.epochSetSize === 3) && sa?.finalityV2?.member === false, JSON.stringify({ reached, tooEarly, a: sa?.finalityV2 }));
  check('B logged the evidence', /finality evidence against/.test(outputs.get(B) || ''));
  const fAfter = fin(st[0]);
  const still = await until(async () => { const x = await get(D(B) + '/status'); return fin(x) >= fAfter + 3; }, 30);
  check('finality goes on with the three remaining members', still);
  const bad = MEMBERS.map((p) => (outputs.get(p) || '').split('\n').filter((s) => /MINED BLOCK REJECTED|panicked/.test(s)).length);
  check('no rejected mined block and no crash in the member logs', bad.every((x) => x === 0), JSON.stringify(bad));
} finally {
  for (const p of processes.values()) p.kill();
  await sleep(700);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

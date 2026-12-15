// Where a joining node gets its rules (src/rules.rs; Rust nodes on this machine, ports 7755-7758 and 7760, gateways 7765-7768 and 7770, temporary
// folder; does not touch the live network). A (7755) makes the named network "rules-1". Then:
//   J (7756)  joins it: with neither a rules file nor --rules-hash it must not start; with a wrong hash neither; with the hash from
//             A's /status it starts, writes exactly A's rules and follows A; started again it needs no option
//   X (7757)  same network name (so its Noise handshake with the others works) but an altered rules.json
//   V (7758)  has A's rules as a file and peers A and X: it must drop X and keep A
//   W (7760)  has A's rules plus a change from a height H ahead: V keeps it with a warning until the tip reaches H, then drops it
// Usage: node tests/e2e/rules-source-test.mjs   (needs target/release/node; build with cargo build --release)
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { rulesHash } from './lib/rules.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const NODE = join(ROOT, 'target', 'release', 'node' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-rules-source-')), procs = new Map(), logs = new Map();
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
const u = (port) => 'http://127.0.0.1:' + port;
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return Date.now() - t; await sleep(400); } return -1; };
const dir = (port) => { const d = join(temp, 'v' + port); mkdirSync(d, { recursive: true }); return d; };
const start = (port, options) => {
  const p = spawn(NODE, ['--port', String(port), '--name', 'r' + port, '--data', dir(port), '--difficulty', '8', '--discovery-interval', '2', ...options], { stdio: ['ignore', 'pipe', 'pipe'] });
  logs.set(port, ''); for (const s of [p.stdout, p.stderr]) s.on('data', (x) => logs.set(port, logs.get(port) + x));
  p.done = new Promise((c) => p.on('close', (code) => c(code)));
  procs.set(port, p); return p;
};
const stop = async (port) => { procs.get(port)?.kill(); procs.delete(port); await sleep(700); };
const ready = (port) => until(async () => !!(await get(u(port) + '/tip')), 30000);
const exitOf = (p) => Promise.race([p.done, sleep(30000).then(() => 'still-running')]);
const [A, J, X, V, W] = [7755, 7756, 7757, 7758, 7760];

try {
  start(A, ['--network', 'rules-1', '--block-time', '1']); check('A made the network', (await ready(A)) >= 0);
  const file = readFileSync(join(dir(A), 'rules.json'), 'utf8'), h = await rulesHash(u(A));
  check('/status rulesHash is the SHA-256 of the canonical rules.json, and the start log prints it', h === createHash('sha256').update(JSON.stringify(JSON.parse(file))).digest('hex') && logs.get(A).includes('rules hash: ' + h), h);

  console.log('joining');
  const join_ = ['--peers', u(A), '--mine', '0'], noRules = () => !existsSync(join(dir(J), 'rules.json'));
  for (const [what, options] of [['with --network', ['--network', 'rules-1', ...join_]], ['without --network', join_]]) {
    const code = await exitOf(start(J, options));
    check(`${what}, without rules or hash: not started, the message names both options`, code === 3 && /RULES MISSING/.test(logs.get(J)) && /rules\.json/.test(logs.get(J)) && /--rules-hash/.test(logs.get(J)) && noRules(), `exit ${code} ${logs.get(J).slice(-300)}`);
    await stop(J);
  }
  const wrong = await exitOf(start(J, ['--network', 'rules-1', '--rules-hash', '0'.repeat(64), ...join_]));
  check('a wrong hash: not started, nothing written', wrong === 3 && /RULES HASH MISMATCH/.test(logs.get(J)) && noRules(), `exit ${wrong} ${logs.get(J).slice(-300)}`);
  await stop(J);
  const follows = async () => { const t = await get(u(A) + '/tip'); return t?.yukseklik > 2 && !!(await get(u(J) + '/block/' + t.tepe)); };
  start(J, ['--network', 'rules-1', '--rules-hash', h, ...join_]);
  check('the right hash: J starts and follows A', (await ready(J)) >= 0 && (await until(follows, 40000)) >= 0, logs.get(J).slice(-300));
  check('J wrote exactly A\'s rules', !noRules() && readFileSync(join(dir(J), 'rules.json'), 'utf8') === file);
  await stop(J);
  start(J, ['--network', 'rules-1', ...join_]);
  check('started again, J uses its own file', (await ready(J)) >= 0 && (await rulesHash(u(J))) === h);

  console.log('a peer with altered rules');
  writeFileSync(join(dir(X), 'rules.json'), JSON.stringify({ ...JSON.parse(file), blockTime: 2000 }));
  writeFileSync(join(dir(V), 'rules.json'), file);
  start(X, ['--mine', '0']); check('X started with the altered file', (await ready(X)) >= 0 && (await rulesHash(u(X))) !== h);
  start(V, ['--network', 'rules-1', '--mine', '0', '--peers', `${u(X)},${u(A)}`]); await ready(V);
  const dropped = await until(async () => { const l = await get(u(V) + '/peers'); return l && !l.includes(u(X)); }, 40000);
  check('V dropped X, logged why, and kept A', dropped >= 0 && /PEER REMOVED \(other rules\)/.test(logs.get(V)) && (await get(u(V) + '/peers')).includes(u(A)), JSON.stringify(await get(u(V) + '/peers')) + logs.get(V).slice(-300));

  console.log('a peer with a planned change');
  const H = (await get(u(V) + '/tip')).yukseklik + 60, warnings = async () => ((await get(u(V) + '/status'))?.peerWarnings || []).join(' | ');
  writeFileSync(join(dir(W), 'rules.json'), JSON.stringify({ ...JSON.parse(file), params: [{ height: H, values: { blockMaxTxs: 900 } }] }));
  start(W, ['--mine', '0', '--peers', u(V)]); await ready(W);
  const note = `${u(W)}: peer announces rules from height ${H} that this node does not have`;
  const warned = await until(async () => ((await get(u(V) + '/peers')) || []).includes(u(W)) && (await warnings()).includes(note), 45000);
  check(`before height ${H} V took W as a peer and shows the warning`, warned >= 0 && (await get(u(V) + '/tip')).yukseklik < H, await warnings());
  check('W shows the reverse', (await until(async () => ((await get(u(W) + '/status'))?.peerWarnings || []).some((x) => x.includes(`this node has rules from height ${H} that the peer does not announce`)), 30000)) >= 0);
  const reached = await until(async () => (await get(u(V) + '/tip'))?.yukseklik >= H, 240000);
  const gone = await until(async () => { const l = await get(u(V) + '/peers'); return l && !l.includes(u(W)) && l.includes(u(A)); }, 40000);
  check(`once the tip reached ${H} V dropped W and the warning went away`, reached >= 0 && gone >= 0 && !(await warnings()).includes(note), await warnings());
  check('the warning was logged once', logs.get(V).split('PEER WARNING: ' + note).length === 2);
  check('V kept its own rules', (await rulesHash(u(V))) === h && readFileSync(join(dir(V), 'rules.json'), 'utf8') === file);
} finally {
  for (const p of procs.values()) p.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

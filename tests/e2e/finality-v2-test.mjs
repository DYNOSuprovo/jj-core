// Finality v2 on three Rust nodes (ports 7740-7742), a prober, a temporary folder. Never touches a live network.
// The chain starts without finality v2. Once the prober has scored the three node identities, the rules get a block S of the chain
// (finalityV2Start) and a future H (finalityV2Height) and the nodes restart (lib/finality-start.mjs), so the first epoch set has three
// members, from the state at S. From H on the nodes sign v2 votes, gossip them
// (POST /vote), include them in blocks, and finality v2 must advance: /status shows it, /confirmed shows the kilit height.
// Usage: node tests/e2e/finality-v2-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, readFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';
import { pinFinalityStart } from './lib/finality-start.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), JJNET = bin('jjnet');
const temp = mkdtempSync(join(tmpdir(), 'jj-finality-v2-')), proberKey = join(temp, 'deneyici.json'), processes = new Map(), outputs = new Map();
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const D = (port) => 'http://127.0.0.1:' + port;
const until = async (condition, s) => { for (let i = 0; i < s * 4; i++) { if (await condition()) return true; await sleep(250); } return false; };
let H = 0;                                        // finalityV2Height, set once the start block is known
const proberAddress = spawnSync(JJNET, ['prober', '--key', proberKey, '--address'], { encoding: 'utf8' }).stdout.trim();
const PORTS = [7740, 7741, 7742];
const start = (port, reward) => {
  const peers = PORTS.filter((p) => p !== port).map(D).join(',');
  const p = spawn(NODE, ['--port', String(port), '--name', 'v' + port, '--peers', peers, '--difficulty', '12', '--rate', '3000', '--prober', proberAddress,
    '--reward', reward, '--data', join(temp, 'd' + port), '--block-time', '1'], { stdio: ['ignore', 'pipe', 'pipe'] });
  p.stdout.on('data', (d) => outputs.set(port, (outputs.get(port) || '') + d)); p.stderr.on('data', (d) => outputs.set(port, (outputs.get(port) || '') + d));
  processes.set(port, p); return p;
};

try {
  const rewards = new Map(PORTS.map((p) => [p, wallet().address]));
  for (const port of PORTS) start(port, rewards.get(port));
  await until(async () => (await Promise.all(PORTS.map((p) => get(D(p) + '/status')))).every((s) => s), 20);
  const pr = spawn(JJNET, ['prober', '--nodes', PORTS.map(D).join(','), '--key', proberKey, '--interval', '2'], { stdio: 'ignore' }); processes.set('prober', pr);
  const stop = async (ports) => { for (const p of ports) { processes.get(p)?.kill(); processes.delete(p); } await sleep(1000); };      // fixed wait: the programs end
  const pin = await pinFinalityStart({ ports: PORTS, members: PORTS, get, url: D, dataDir: (p) => join(temp, 'd' + p), stop, start: (p) => start(p, rewards.get(p)) });
  if (!pin) throw new Error('the start block could not be set');
  H = pin.H;
  const rules = await get(D(PORTS[0]) + '/rules');
  check(`the nodes run with finalityV2Height ${H} and start block ${pin.S.height}`, rules?.finalityV2Height === H && rules?.finalityV2Start?.hash === pin.S.hash, JSON.stringify(rules));
  const before = await get(D(PORTS[0]) + '/status');
  check('below H finality v2 is not active yet', before?.yukseklik >= H - 1 || before?.finalityV2?.active === false, JSON.stringify(before?.finalityV2));
  let st = [];
  const reached = await until(async () => {
    st = await Promise.all(PORTS.map((p) => get(D(p) + '/status')));
    return st.every((s) => s?.finalityV2?.active && s.finalityV2.final.height >= H + 3);
  }, 150);
  const v = st.map((s) => s?.finalityV2);
  check(`all three nodes reach a v2 final from votes (finals ${v.map((x) => x?.final?.height)}, justified ${v.map((x) => x?.justified?.height)})`, reached);
  check('each node is a member of the epoch set, the set has three members', v.every((x) => x?.member && x.epochSetSize === 3), JSON.stringify(v.map((x) => [x?.member, x?.epochSetSize])));
  check('no RECOVERY, no halt, vote logs ok', v.every((x) => x && !x.recovery && !x.halted && x.voteLog === 'ok'), JSON.stringify(v.map((x) => [x?.recovery, x?.halted, x?.voteLog])));
  const c = await get(D(PORTS[0]) + '/confirmed?h=' + (H + 1));
  check(`/confirmed: kilit height ${c?.yukseklik}, block ${H + 1} shows "kilit"`, c?.yukseklik >= H + 1 && c?.finalityV2?.lock === 'kilit', JSON.stringify(c));
  const open = await get(D(PORTS[0]) + '/confirmed?h=' + ((st[0]?.yukseklik ?? 0) + 5));
  check('a block above the tip shows "open"', open?.finalityV2?.lock === 'open', JSON.stringify(open?.finalityV2));
  const logs = PORTS.map((p) => join(temp, 'd' + p, 'oy-kaydi.jsonl'));
  check('every node keeps a vote log on disk', logs.every((f) => existsSync(f) && readFileSync(f, 'utf8').trim().split('\n').length >= 3));
  const bad = PORTS.map((p) => (outputs.get(p) || '').split('\n').filter((s) => /MINED BLOCK REJECTED|panicked|CONFLICTING FINALITY/.test(s)).length);
  check('no rejected mined block, no crash, no halt in the logs', bad.every((x) => x === 0), JSON.stringify(bad));
} finally {
  for (const p of processes.values()) p.kill();
  await sleep(700);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

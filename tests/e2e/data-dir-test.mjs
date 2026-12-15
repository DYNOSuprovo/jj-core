// What a node does at start with a damaged or incomplete data directory (src/chain_file.rs, src/rules.rs), and the warning of a chain that starts
// finality at block 1. One node at a time on port 8170 (gateway 8180), no peers. Usage: node tests/e2e/data-dir-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, readFileSync, writeFileSync, existsSync, readdirSync, renameSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-data-dir-')), data = join(temp, 'd'), chain = join(data, 'zincir.jsonl'), rules = join(data, 'rules.json');
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (path) => { try { const r = await fetch('http://127.0.0.1:8170' + path, { signal: AbortSignal.timeout(3000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const until = async (f, s) => { for (let i = 0; i < s * 5; i++) { if (await f()) return true; await sleep(200); } return false; };
const reward = wallet().address;
const running = new Set();
const start = (dir, extra = []) => {
  const n = { out: '', code: null, p: spawn(bin('node'), ['--port', '8170', '--name', 'n', '--difficulty', '8', '--rate', '3000', '--reward', reward, '--data', dir, '--discovery', '0', ...extra], { stdio: ['ignore', 'pipe', 'pipe'] }) };
  for (const s of [n.p.stdout, n.p.stderr]) s.on('data', (d) => { n.out += d; });
  n.p.on('exit', (c) => { n.code = c; running.delete(n); });
  running.add(n);
  return n;
};
const stop = async (n) => { n.p.kill(); await until(async () => !running.has(n), 5); await sleep(300); };
const height = async () => (await get('/tip'))?.yukseklik ?? -1;
/** a start that must fail: exit code 3 and its output */
const refused = async (dir, extra) => { const n = start(dir, extra); await until(async () => n.code !== null, 20); const r = { code: n.code, out: n.out }; if (n.code === null) await stop(n); return r; };

try {
  let n = start(data, ['--block-time', '1']);
  check('a new chain grows', await until(async () => await height() >= 8, 60));
  await stop(n);
  const whole = readFileSync(chain, 'utf8').trim().split('\n');

  // 1. the last line was being written when the process died
  const last = Buffer.byteLength(whole.slice(0, -1).join('\n') + '\n');
  writeFileSync(chain, whole.slice(0, -1).join('\n') + '\n' + whole.at(-1).slice(0, 50));
  n = start(data);
  const up = await until(async () => await height() >= whole.length + 1, 40);
  check('torn last line: the node starts and goes on', up, n.out.slice(-600));
  check('torn last line: said loudly, with file and offset', n.out.includes('WARNING: CHAIN FILE') && n.out.includes(`cut off at byte ${last}`) && n.out.includes('zincir.jsonl'));
  check('torn last line: the cut bytes are kept', readFileSync(join(data, 'zincir.jsonl.torn-' + last), 'utf8') === whole.at(-1).slice(0, 50));
  await stop(n);
  const now = readFileSync(chain, 'utf8').trim().split('\n');
  check('torn last line: every line of the file is a block again, linked', now.map((l) => JSON.parse(l)).every((b, i, l) => i === 0 || b.onceki === l[i - 1].hash));

  // 2. damage in the middle
  const broken = now.map((l, i) => i === 3 ? l.slice(0, -5) : l).join('\n') + '\n', at = Buffer.byteLength(now.slice(0, 3).join('\n') + '\n');
  writeFileSync(chain, broken);
  let r = await refused(data);
  check(`damaged middle: the node does not start (exit code ${r.code})`, r.code === 3);
  check('damaged middle: file, offset and the command are named', r.out.includes('CHAIN FILE DAMAGED') && r.out.includes(`at byte ${at}`) && r.out.includes('jjnet repair-chain --data'), r.out.slice(-600));
  check('damaged middle: nothing was changed', readFileSync(chain, 'utf8') === broken);
  const rep = spawnSync(bin('jjnet'), ['repair-chain', '--data', data], { encoding: 'utf8' });
  check('repair-chain keeps the good part and puts the damaged file aside', rep.status === 0 && readFileSync(chain, 'utf8') === now.slice(0, 3).join('\n') + '\n' && readFileSync(join(data, 'zincir.jsonl.damaged'), 'utf8') === broken, rep.stdout + rep.stderr);
  n = start(data);
  check('repair-chain: the node starts from the good part', await until(async () => await height() >= 4, 40), n.out.slice(-600));
  await stop(n);

  // 3. the chain without its rules
  renameSync(rules, rules + '.away');
  r = await refused(data);
  check(`no rules.json beside a chain: the node does not start (exit code ${r.code})`, r.code === 3 && r.out.includes('RULES MISSING') && r.out.includes('has a chain'), r.out.slice(-600));
  check('no rules.json: none was made up', !existsSync(rules));
  renameSync(rules + '.away', rules);
  // a node that starts with no rules at all (the legacy default) writes them with its first block, so it can start again
  const bare = join(temp, 'bare');
  n = start(bare);
  check('a bare chain grows', await until(async () => await height() >= 2, 60), n.out.slice(-600));
  await stop(n);
  check('a bare chain has its rules beside it', readFileSync(join(bare, 'rules.json'), 'utf8') === '{}', readdirSync(bare).join(' '));
  n = start(bare);
  check('a bare chain starts again', await until(async () => await height() >= 2, 30), n.out.slice(-600));
  await stop(n);

  // 4. finality from block 1
  n = start(join(temp, 'one'), ['--block-time', '1', '--finality-v2-height', '1']);
  let st = null;
  await until(async () => { st = await get('/status'); return st?.finalityV2; }, 30);
  check('finalityV2Height 1: runs, with a warning in the log and in /status', /WARNING: finalityV2Height is 1/.test(n.out) && /start without finality v2/.test(st?.finalityV2?.startWarning ?? ''), JSON.stringify(st?.finalityV2));
  await stop(n);

  // 5. RandomX: what this node verified before is not computed again at the next start; a file it did not write is (src/verified.rs)
  const rx = join(temp, 'rx'), rxChain = join(rx, 'zincir.jsonl'), said = (n) => (/chain file: (\d+) lines read, the proof of work of (\d+) blocks computed/.exec(n.out) ?? []).slice(1).map(Number);
  n = start(rx, ['--block-time', '1', '--randomx-height', '1', '--randomx-initial-work', '16']);
  check('a RandomX chain grows', await until(async () => await height() >= 6, 90), n.out.slice(-600));
  await stop(n);
  const restarted = async (extra = []) => { const before = readFileSync(rxChain, 'utf8').trim().split('\n').length; const n = start(rx, ['--mine', '0', ...extra]); await until(async () => await height() >= 1, 60); await stop(n); return { before, lines: said(n)[0], computed: said(n)[1], out: n.out }; };
  let s = await restarted();
  check(`first start after it: all ${s.before} blocks are verified`, s.lines === s.before && s.computed === s.before, s.out.slice(-600));
  s = await restarted();
  check('next start: none of them again', s.lines === s.before && s.computed === 0 && /were verified by this node before/.test(s.out), s.out.slice(-600));
  s = await restarted(['--recheck']);
  check('--recheck: all of them', s.computed === s.before, s.out.slice(-600));
  writeFileSync(rxChain, readFileSync(rxChain, 'utf8').replace(/,/, ', '));
  s = await restarted();
  check('a file with other bytes: all of them, and the log says why', s.computed === s.before && s.out.includes('not the one this node verified'), s.out.slice(-600));
} catch (e) {
  failed++; console.log('  FAIL   ' + (e?.stack || e));
} finally {
  for (const n of running) n.p.kill();
  await sleep(500);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

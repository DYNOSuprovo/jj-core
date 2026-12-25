// The offer board (src/offers.rs): three nodes on this computer, the third joins late and reads the chain first. Offers travel, are refused for the right
// reason, are listed by the wallet, and a cancellation reaches every node.
// Usage: node tests/e2e/offers-test.mjs   (about 90 s; program: target/release/jjnet, or JJNET)
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, writeFileSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
const EXE = process.env.JJNET || join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-offers-')), PW = 'throwaway password', PORT = [8240, 8241, 8242], url = (i) => `http://127.0.0.1:${PORT[i]}`;
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** null also while the node is still opening: then it answers with 503 and a reason, not with what was asked for */
const get = async (i, p) => { try { const r = await fetch(url(i) + p); return r.ok ? await r.json() : null; } catch { return null; } };
const until = async (f, seconds) => { for (let i = 0; i < seconds * 2; i++) { if (await f()) return true; await sleep(500); } return false; };
const dir = (n) => { const d = join(temp, n); mkdirSync(d, { recursive: true }); return d; };
const wallet = (who, i, ...args) => { const r = spawnSync(EXE, [...args, ...(i < 0 ? [] : ['--node', url(i)])], { env: { ...process.env, JJ_DATA: dir(who) }, input: PW + '\n' + PW + '\n', encoding: 'utf8', timeout: 120000 }); return { good: r.status === 0, text: r.stdout + r.stderr }; };
const rules = JSON.stringify({ network: 'offers-test', networkSigHeight: 1, difficulty: 8, timedHeight: 1, blockTime: 3000, window: 20, initialWork: 2000, feeHeight: 1, strictBlockHeight: 1, swapHeight: 1 });
const started = [];
const node = (i, reward) => {
  const d = dir('node' + i);
  writeFileSync(join(d, 'rules.json'), rules);
  const mine = reward ? ['--mine', '1', '--reward', reward, '--rate', '20000'] : ['--mine', '0'];
  started.push(spawn(EXE, ['node', '--port', String(PORT[i]), '--name', 'offers-' + i, '--data', d, ...mine, ...(i ? ['--peers', url(0)] : []), '--peer-interval', '2', '--discovery', '0'], { env: { ...process.env, JJ_DATA: d }, stdio: 'ignore' }));
};
const count = async (i) => (await get(i, '/offers'))?.offers?.length;
try {
  for (const w of ['seller', 'buyer']) wallet(w, -1, 'create', '--network', 'offers-test');
  const seller = JSON.parse(readFileSync(join(temp, 'seller', 'cuzdan.json'))).adresler[0];
  const rich = async (i) => ((await get(i, '/balance/' + seller))?.bakiye ?? 0) > 20e8;
  node(0, seller); node(1);
  check('the seller has JJ on both nodes', await until(async () => await rich(0) && await rich(1), 90));
  for (const [who, args] of [['seller', ['sell', '10', 'NIM-test', '140', '--least', '2']], ['seller', ['sell', '5', 'XRP-test', '20', '--slot', '1']], ['buyer', ['buy', '5', 'NIM-test', '65']]]) { const r = wallet(who, 0, 'offer-post', ...args); check('posted: ' + args.join(' '), r.good, r.text); }
  const much = wallet('seller', 0, 'offer-post', 'sell', '9000000', 'XRP-test', '20', '--slot', '2');
  check('more JJ than the address holds: refused', !much.good && much.text.includes('not enough JJ'), much.text);
  const real = wallet('seller', 0, 'offer-post', 'sell', '1', 'XRP', '20');
  check('against a coin of value: refused', !real.good && real.text.includes('not open yet'), real.text);
  check('the other node has the three offers', await until(async () => (await count(1)) === 3, 60));
  node(2);
  check('a node that joined late has them', await until(async () => (await count(2)) === 3, 150), String(await count(2)));
  const list = wallet('buyer', 2, 'offers');
  check('the wallet lists them', list.good && ['10,00 JJ for 140 NIM-test (14 for 1 JJ), 2,00 JJ or more', '5,00 JJ for 20 XRP-test (4 for 1 JJ), only as a whole', '5,00 JJ for 65 NIM-test (13 for 1 JJ)'].every((x) => list.text.includes(x)), list.text);
  check('one coin only, if asked', !wallet('buyer', 2, 'offers', 'XRP-test').text.includes('NIM-test'));
  check('cancelled', wallet('seller', 0, 'offer-cancel').good);
  check('gone on all three nodes', await until(async () => (await Promise.all([0, 1, 2].map(count))).every((n) => n === 2), 60));
} finally {
  for (const p of started) p.kill();
  await sleep(1000);
  try { rmSync(temp, { recursive: true, force: true }); } catch { /* a file may still be open on Windows */ }
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

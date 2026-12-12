// Test faucet (POST /pay) security: the node pays from the JJ it mined itself, so a web page must never be able to trigger it.
// Rust nodes on this machine, ports 7680-7681, temporary folder; does not touch any live network.
// Checked: the faucet is off unless the node runs with --faucet 1; when it is on, a cross-site POST from a browser
// (text/plain, no preflight; the browser adds Origin and usually Referer) is refused and pays nothing; a tool without
// those headers can still use it.
// Usage: node tests/e2e/faucet-test.mjs   (needs target/release/node; build with cargo build --release)
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet, UNIT } from './lib/protocol.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const NODE = join(ROOT, 'target', 'release', 'node' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-faucet-')), procs = [];
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
const u = (port) => 'http://127.0.0.1:' + port;
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
// raw POST with chosen headers; returns { status, body }
const send = async (url, body, headers) => {
  try { const r = await fetch(url, { method: 'POST', headers, body, signal: AbortSignal.timeout(4000) }); let j = null; try { j = await r.json(); } catch {} return { status: r.status, body: j }; }
  catch (e) { return { status: 0, body: null, error: String(e) }; }
};
const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return true; await sleep(400); } return false; };
const start = (port, options) => {
  const dir = join(temp, 'v' + port); mkdirSync(dir, { recursive: true });
  const p = spawn(NODE, ['--port', String(port), '--name', 'f' + port, '--data', dir, '--block-time', '2', '--difficulty', '8', '--rate', '4000', ...options], { stdio: 'ignore' });
  procs.push(p); return p;
};
// the node's own (mining) balance: the faucet can only pay once the node has mined something
const minedEnough = (port) => until(async () => ((await get(u(port) + '/tip'))?.yukseklik ?? 0) >= 3, 60000);
// how many txs pay `address`: in the queue plus in the last 30 blocks (blocks come every ~2 s here, so a paid tx may already be mined)
const pendingTo = async (port, address) => {
  let n = ((await get(u(port) + '/pending')) || []).filter((t) => t?.al === address).length;
  let h = (await get(u(port) + '/tip'))?.tepe;
  for (let i = 0; i < 30 && h; i++) { const blk = await get(u(port) + '/block/' + h); if (!blk) break; n += (blk.txler || []).filter((t) => t?.al === address).length; h = blk.onceki; }
  return n;
};
const JSON_HEADERS = { 'content-type': 'application/json' };
// what a page on another site can send without a preflight: a "simple" POST with a text/plain body
const BROWSER_HEADERS = { 'content-type': 'text/plain;charset=UTF-8', origin: 'http://attacker.example', referer: 'http://attacker.example/page.html' };

const [OFF, ON] = [7680, 7681];
try {
  start(OFF, []);
  start(ON, ['--faucet', '1']);
  check('both nodes mined a few blocks', (await minedEnough(OFF)) && (await minedEnough(ON)));

  const a = wallet(), b = wallet(), c = wallet(), d = wallet();
  const off = await send(u(OFF) + '/pay', JSON.stringify({ al: a.address, miktar: UNIT }), JSON_HEADERS);
  await sleep(500);
  check('the faucet is off by default: /pay is refused and nothing is paid', off.status === 403 && (await pendingTo(OFF, a.address)) === 0, JSON.stringify(off));

  const page = await send(u(ON) + '/pay', JSON.stringify({ al: b.address, miktar: UNIT }), BROWSER_HEADERS);
  await sleep(500);
  check('faucet on: a cross-site text/plain POST from a page (Origin + Referer) is refused and pays nothing', page.status === 403 && (await pendingTo(ON, b.address)) === 0, JSON.stringify(page));

  const originOnly = await send(u(ON) + '/pay', JSON.stringify({ al: c.address, miktar: UNIT }), { 'content-type': 'text/plain', origin: 'null' });
  const refererOnly = await send(u(ON) + '/pay', JSON.stringify({ al: c.address, miktar: UNIT }), { 'content-type': 'application/x-www-form-urlencoded', referer: 'http://attacker.example/' });
  await sleep(500);
  check('faucet on: Origin alone (even "null" from a sandboxed page) or Referer alone is refused', originOnly.status === 403 && refererOnly.status === 403 && (await pendingTo(ON, c.address)) === 0, JSON.stringify([originOnly, refererOnly]));

  const tool = await send(u(ON) + '/pay', JSON.stringify({ al: d.address, miktar: UNIT }), JSON_HEADERS);
  check('faucet on: a tool without browser headers is paid', tool.status === 200 && tool.body && tool.body.sonuc === null && (await until(async () => (await pendingTo(ON, d.address)) === 1, 5000)), JSON.stringify(tool));
} finally {
  for (const p of procs) p.kill();
  await sleep(700);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
  console.log(`\n${ok} ok, ${failed} failed`);
  process.exit(failed ? 1 : 0);
}

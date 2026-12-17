// Rust nodes side by side (target/release/node). Does not touch the live network: runs with a COPY of a chain
// (optional, from JJ_TEST_CHAIN) and with a fresh test chain, in a temporary folder, on its own ports (7871-7876).
// Usage: node tests/e2e/node-test.mjs
//   JJ_TEST_CHAIN=<dir>  optional: a directory holding zincir.jsonl and rules.json (or the older kural.json), and
//                        optionally kilit.json. Without it, part 1 is skipped.
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, copyFileSync, existsSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet, transferTx, UNIT } from './lib/protocol.mjs';
import { joinArgs } from './lib/rules.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node');
const CHAIN_FILES = ['zincir.jsonl', 'rules.json', 'kural.json', 'kilit.json'];
const temp = mkdtempSync(join(tmpdir(), 'jj-node-test-')), procs = [];
let ok = 0, failed = 0, skipped = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const skip = (name) => { skipped++; console.log('  skip   ' + name); };
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(4000) }); return await r.json(); } catch { return null; } };
const u = (port) => 'http://127.0.0.1:' + port;
const folder = (name) => { const k = join(temp, name); mkdirSync(k, { recursive: true }); return k; };
function start(port, name, options) {
  const p = spawn(NODE, ['--port', String(port), '--name', name, '--data', folder(name), '--faucet', '1', ...options], { stdio: ['ignore', 'pipe', 'pipe'] });
  p.log = ''; p.stdout.on('data', (d) => { p.log += d; }); p.stderr.on('data', (d) => { p.log += d; });
  procs.push(p); return p;
}
const ready = async (port, ms = 60000) => { const t = Date.now(); while (Date.now() - t < ms) { if (await get(u(port) + '/tip')) return true; await sleep(200); } return false; };
const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return Date.now() - t; await sleep(400); } return -1; };
const same = (a, b) => JSON.stringify(Object.entries(a || {}).sort()) === JSON.stringify(Object.entries(b || {}).sort());
const copyChain = (from, name) => { for (const f of CHAIN_FILES) if (existsSync(join(from, f))) copyFileSync(join(from, f), join(folder(name), f)); };

try {
  // ---------- 1) copy of a real chain: node A holds it, node B syncs from A
  const PART1 = ['node A opens with the chain copy', 'node B downloads and verifies the chain from A', 'supply, balances and name count are the same',
    'node B follows the finality lock from its peer', 'on restart a node reloads the finality lock from its file', 'a fresh node C syncs the chain only from B'];
  const live = process.env.JJ_TEST_CHAIN;
  if (live && existsSync(join(live, 'zincir.jsonl'))) {
    console.log('chain copy (' + live + ')');
    copyChain(live, 'node-a');
    start(7871, 'node-a', ['--mine', '0']);
    check('node A opened with the chain copy', await ready(7871, 240000));
    const a0 = await get(u(7871) + '/status');
    // no --rules-hash here: JJ_TEST_CHAIN is the legacy network, whose nodes join this way (src/rules.rs)
    start(7872, 'node-b', ['--peers', u(7871), '--mine', '0']);
    await ready(7872);
    const ms = await until(async () => (await get(u(7872) + '/tip'))?.tepe === a0.tepe, 180000);
    const b = await get(u(7872) + '/status');
    check(`node B downloaded and verified ${a0.yukseklik} blocks from A (${(ms / 1000).toFixed(1)} s)`, ms >= 0 && b.tepe === a0.tepe, `B height ${b?.yukseklik}`);
    check('supply, balances and name count are the same', b.arz === a0.arz && same(b.bakiye, a0.bakiye) && b.isimSayisi === a0.isimSayisi, `${b.arz} / ${a0.arz}`);
    const ls = await until(async () => (await get(u(7872) + '/status'))?.kilitYuksekligi === a0.kilitYuksekligi, 20000);
    check(`node B followed the finality lock from its peer (A's lock height ${a0.kilitYuksekligi})`, ls >= 0, `B ${(await get(u(7872) + '/status'))?.kilitYuksekligi}`);
    // restart: does a node reload the lock file from its own folder (also when the lock is far below the tip)
    if (existsSync(join(live, 'kilit.json'))) {
      const fileLock = JSON.parse(readFileSync(join(live, 'kilit.json'), 'utf8')).yukseklik;
      copyChain(live, 'node-k');
      start(7876, 'node-k', ['--mine', '0']);
      await ready(7876, 240000);
      const kd = await get(u(7876) + '/status'), kk = await get(u(7876) + '/confirmed');
      check(`on restart the node reloaded the finality lock from its file (file ${fileLock}, tip ${kd?.yukseklik})`, fileLock > 0 && kd?.kilitYuksekligi === fileLock && kk?.yukseklik === fileLock, `node ${kd?.kilitYuksekligi}`);
    } else skip(PART1[4] + ' (no kilit.json in JJ_TEST_CHAIN)');
    // a fresh node takes the chain only from B (which itself synced it)
    start(7873, 'node-c', ['--mine', '0', '--peers', u(7872)]);
    await ready(7873);
    const cs = await until(async () => (await get(u(7873) + '/tip'))?.tepe === a0.tepe, 90000);
    check(`a fresh node C synced ${a0.yukseklik} blocks only from B`, cs >= 0, `C height ${(await get(u(7873) + '/tip'))?.yukseklik}`);
    for (const p of procs.splice(0)) p.kill();
    await sleep(800);
  } else {
    console.log('JJ_TEST_CHAIN not set (or it has no zincir.jsonl): part 1 skipped');
    for (const name of PART1) skip(name);
  }

  // ---------- 2) fresh chain: two nodes mine together
  console.log('fresh test chain');
  const reward = wallet(), w = wallet(), x = wallet();
  start(7874, 'node-d', ['--block-time', '2', '--difficulty', '12', '--fee-height', '1', '--finality-min', '2', '--peers', u(7875)]);
  await ready(7874);
  let e = start(7875, 'node-e', ['--peers', u(7874), ...await joinArgs(u(7874)), '--reward', reward.address, '--difficulty', '12']);
  check('node E took the rules from node D and opened', await ready(7875) && (await get(u(7875) + '/rules'))?.timedHeight === 1);
  const ys = await until(async () => { const [d, r] = [await get(u(7874) + '/tip'), await get(u(7875) + '/tip')]; return d && r && d.yukseklik >= 14 && d.tepe === r.tepe; }, 120000);
  const chain = await get(u(7874) + '/chain') || [], minedByE = chain.filter((b) => b.kazan === reward.address).length;
  check(`both nodes met on the same chain (height ${chain.length})`, ys >= 0);
  check(`both mined blocks (E ${minedByE}, D ${chain.length - minedByE}); each accepted the other's blocks`, minedByE > 0 && chain.length - minedByE > 0);
  // tx enters at D, shows up at E
  const paid = await post(u(7874) + '/pay', { al: w.address, miktar: 5 * UNIT });
  const s1 = await until(async () => (await get(u(7875) + '/status'))?.bakiye?.[w.address] === 5 * UNIT, 60000);
  check('a payment given to node D shows in the balance on node E', paid?.sonuc === null && s1 >= 0, JSON.stringify(paid));
  // tx enters at E, shows up at D
  const t = transferTx(w, x.address, UNIT, 100000, 0), r1 = await post(u(7875) + '/tx', { tx: t });
  const s2 = await until(async () => (await get(u(7874) + '/status'))?.bakiye?.[x.address] === UNIT, 60000);
  check('a tx given to node E shows in the balance on node D', r1?.sonuc === null && s2 >= 0, JSON.stringify(r1));
  // E needs that block too: as long as the tx waits there, the broken copy is refused as a replacement that pays too little, before its signature is looked at
  await until(async () => (await get(u(7875) + '/status'))?.bakiye?.[x.address] === UNIT, 60000);
  const r2 = await post(u(7875) + '/tx', { tx: transferTx(w, x.address, UNIT, 100000, 7) }), r3 = await post(u(7875) + '/tx', { tx: { ...t, imza: t.imza + 'zz' } });
  check('node rejected a tx with a wrong sequence number and one with a broken signature', r2?.sonuc === 'seq' && r3?.sonuc === 'sig', `${r2?.sonuc} ${r3?.sonuc}`);
  check('node gives the next sequence number correctly', (await get(u(7875) + '/seq/' + w.address))?.sira === 1);
  // a fresh node syncs only from E (short chain)
  start(7876, 'node-f', ['--mine', '0', '--peers', u(7875), ...await joinArgs(u(7875))]);
  await ready(7876);
  const fs = await until(async () => { const [f, r] = [await get(u(7876) + '/tip'), await get(u(7875) + '/tip')]; return f && r && f.yukseklik >= r.yukseklik - 1 && f.yukseklik > 10; }, 60000);
  check('a fresh node F synced the chain only from node E', fs >= 0, `F height ${(await get(u(7876) + '/tip'))?.yukseklik}`);
  // node E stops and starts again: the chain comes back from disk
  const before = (await get(u(7875) + '/tip')).yukseklik;
  e.kill(); await sleep(800);
  e = start(7875, 'node-e', ['--reward', reward.address, '--difficulty', '12', '--mine', '0']);       // starts without peers: all it sees is on disk
  await ready(7875);
  const after = (await get(u(7875) + '/tip'))?.yukseklik;
  check(`node E reloaded the chain from disk after a restart (height ${after})`, after >= before - 1 && after > 10, `before ${before}`);
  const errors = procs.map((p) => p.log.split('\n').filter((l) => /REJECTED|panicked|Error/.test(l)).slice(0, 2).join(' | ')).filter(Boolean);
  check('no errors in the node logs', errors.length === 0, errors.join(' || ').slice(0, 400));
} finally {
  for (const p of procs) p.kill();
  await sleep(500);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed` + (skipped ? `, ${skipped} skipped` : ''));
process.exit(failed ? 1 : 0);

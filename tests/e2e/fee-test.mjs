// Fee and stake test (Rust node, on this machine, a free port, temporary folder; does not touch the live network).
// Checks: (1) is the site stake required continuously: when the stake is withdrawn the site is suspended, when it returns
//             the site reopens, and the files are not deleted;
//         (2) with a full queue the higher payer gets in, the cheapest leaves, and an invalid tx cannot push anyone out;
//         (3) the block builder puts the higher-fee tx first.
// Usage: node tests/e2e/fee-test.mjs   (needs target/release/node; build with cargo build --release)
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet, transferTx, nameTx, UNIT, MIN_FEE } from './lib/protocol.mjs';
import { siteManifest } from './lib/mailbox.mjs';
import { freePorts } from './lib/ports.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node');
const temp = mkdtempSync(join(tmpdir(), 'jj-fee-test-')), data = join(temp, 'v');
let ok = 0, failed = 0, proc = null;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
const get = async (p) => { try { const r = await fetch(U + p, { signal: AbortSignal.timeout(5000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (p, body) => { try { const r = await fetch(U + p, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(5000) }); return await r.json(); } catch { return null; } };
const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return Date.now() - t; await sleep(300); } return -1; };
const [PORT] = await freePorts(1), U = 'http://127.0.0.1:' + PORT;
const COMMON = ['--port', String(PORT), '--name', 'fee', '--data', data, '--difficulty', '8', '--rate', '4000', '--fee-height', '1', '--site-grace', '5', '--cleanup-interval', '1'];
const start = async (extra) => { mkdirSync(data, { recursive: true }); proc = spawn(NODE, [...COMMON, ...extra], { stdio: 'ignore' }); await until(async () => proc.exitCode !== null || !!(await get('/tip')), 60000); if (proc.exitCode !== null) throw new Error(`the node did not start (exit code ${proc.exitCode})`); };
const stop = async () => { proc?.kill(); proc = null; await sleep(900); };
const balance = async (w) => (await get('/status'))?.bakiye?.[w.address] || 0;
const seq = async (w) => (await get('/seq/' + w.address))?.sira ?? 0;
const pay = async (w, to, amount, fee = MIN_FEE) => post('/tx', { tx: transferTx(w, to.address, amount, fee, await seq(w)) });
const page = async (w) => { try { return await (await fetch(`${U}/s/${w.address}/`, { signal: AbortSignal.timeout(5000) })).text(); } catch { return ''; } };
const suspended = async (w) => ((await get('/sites')) || []).find((x) => x.sahip === w.address)?.askida;
const site = (w, text, version) => { const content = Buffer.from(`<h1>${text}</h1>`); return post('/site', { beyan: siteManifest(w, content, version), icerik: content.toString('base64') }); };

try {
  const w = wallet(), s = Array.from({ length: 7 }, () => wallet()), empty = wallet();
  await start(['--block-time', '1', '--reward', w.address]);
  await until(async () => (await balance(w)) >= 40 * UNIT, 90000);
  for (const x of s) { await pay(w, x, 3 * UNIT); await sleep(150); }
  const fs = await until(async () => (await Promise.all(s.map(balance))).every((b) => b >= 3 * UNIT), 60000);
  check(`3 JJ each reached the seven test accounts (${(fs / 1000).toFixed(1)} s)`, fs >= 0);

  console.log('1) site stake');
  const y0 = await site(empty, 'empty account', 1), y1 = await site(s[0], 'staked', 1);
  check('an address without stake cannot publish a site; one holding 3 JJ can', y0?.hata === 'no-quota' && y1?.tamam === true, JSON.stringify([y0, y1]));
  await sleep(2500);
  check('while the stake stays, the site is online', (await suspended(s[0])) === false);
  // old hole: after publishing, the JJ is moved to another address
  const withdraw = await pay(s[0], w, 3 * UNIT - MIN_FEE);
  const ss = await until(async () => (await suspended(s[0])) === true, 60000);
  check(`stake withdrawn: site suspended (${(ss / 1000).toFixed(1)} s; grace 5 blocks)`, withdraw?.sonuc === null && ss >= 0, JSON.stringify(await get('/sites')));
  check('the suspended site\'s record and file are kept (not deleted); a new version cannot be published', ((await get('/sites')) || []).some((x) => x.sahip === s[0].address && x.dosya === 1) && (await site(s[0], 'again', 2))?.hata === 'no-quota');
  const sp = await page(s[0]);
  check('while suspended, visitors see the "site is suspended" page, not the content', sp.includes('suspended') && !sp.includes('staked'), sp.slice(0, 120));
  await pay(w, s[0], 1 * UNIT);
  const rs = await until(async () => (await suspended(s[0])) === false, 60000);
  check(`stake returned: the site reopened by itself, content in place (${(rs / 1000).toFixed(1)} s)`, rs >= 0 && (await page(s[0])).includes('staked'));
  // moving the same JJ between addresses: the stake is withdrawn again right after the site reopened; no new grace period
  await pay(s[0], w, 1 * UNIT - MIN_FEE);
  await until(async () => (await balance(s[0])) === 0, 40000);
  const h0 = (await get('/tip')).yukseklik, ts = await until(async () => (await suspended(s[0])) === true, 60000), h1 = (await get('/tip')).yukseklik;
  check(`stake withdrawn again: no new grace period, site suspended again within ${h1 - h0} blocks (the first time it waited more than 5 blocks)`, ts >= 0 && h1 - h0 <= 3, JSON.stringify([h0, h1, ts]));
  // a name counts in place of the first 1 JJ: an account with a name but no JJ left
  const nt = await post('/tx', { tx: nameTx(s[1], 'stake-test', await seq(s[1])) });
  await until(async () => (await get('/name/stake-test'))?.sahip === s[1].address, 40000);
  await pay(s[1], w, (await balance(s[1])) - MIN_FEE);
  await until(async () => (await balance(s[1])) === 0, 40000);
  const y2 = await site(s[1], 'named', 1); await sleep(9000);
  check('an account with a name publishes a site without holding JJ, and it stays online', nt?.sonuc === null && y2?.tamam === true && (await suspended(s[1])) === false, JSON.stringify([nt, y2, await balance(s[1])]));

  console.log('2) full queue');
  await stop(); await start(['--mine', '0', '--queue-limit', '4']);
  const low = [];
  for (const x of [s[2], s[3], s[4], s[5]]) low.push(await pay(x, w, UNIT / 10));
  const q1 = await pay(s[6], w, UNIT / 10);
  check('queue full (4 txs); a fifth with the same fee was not taken', low.every((r) => r?.sonuc === null) && q1?.sonuc === 'queue-full' && (await get('/pending')).length === 4, JSON.stringify([low, q1]));
  const fake = transferTx(s[6], w.address, UNIT / 10, 100 * MIN_FEE, await seq(s[6])); fake.imza = fake.imza.replace(/^../, fake.imza.startsWith('00') ? '11' : '00');
  const q2 = await post('/tx', { tx: fake }), p2 = await get('/pending');
  check('a high-fee tx with a broken signature pushed nobody out of the queue', q2?.sonuc !== null && p2.length === 4 && [s[2], s[3], s[4], s[5]].every((x) => p2.some((t) => t.gon === x.address)), JSON.stringify(q2));
  const q3 = await pay(s[6], w, UNIT / 10, 5 * MIN_FEE), p3 = await get('/pending');
  check('the one paying five times the fee got in; the latest cheapest tx left; queue still 4', q3?.sonuc === null && p3.length === 4 && p3.some((t) => t.gon === s[6].address) && !p3.some((t) => t.gon === s[5].address) && p3.some((t) => t.gon === s[2].address), JSON.stringify([q3, p3.map((t) => t.ucret)]));

  console.log('3) order in the block');
  // pending txs are not kept across a restart: while the node mines, right after a new block, four cheap txs and LAST one expensive tx are sent
  await stop(); await start(['--block-time', '6', '--reward', w.address]);
  const height0 = (await get('/tip')).yukseklik;
  await until(async () => (await get('/tip')).yukseklik > height0, 60000);
  const height1 = (await get('/tip')).yukseklik;
  for (const x of [s[2], s[3], s[4], s[5]]) await pay(x, w, UNIT / 10);
  await pay(s[6], w, UNIT / 10, 5 * MIN_FEE);
  let block = null;
  await until(async () => { const c = await get('/chain'); block = (c || []).find((b) => b.yukseklik > height1 && (b.txler || []).length >= 1); return !!block; }, 90000);
  const fees = (block?.txler || []).map((t) => t.ucret);
  check(`the block builder put the latest but higher-fee tx first (block ${block?.yukseklik}, fee order ${fees.map((f) => f / MIN_FEE).join(', ')})`, !!block && block.txler.length >= 2 && block.txler[0].gon === s[6].address && fees.every((f, i) => i === 0 || f <= fees[i - 1]), JSON.stringify(fees));
} catch (e) { failed++; console.log('  FAIL   ' + (e.stack || e.message)); } finally {
  proc?.kill(); await sleep(700);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

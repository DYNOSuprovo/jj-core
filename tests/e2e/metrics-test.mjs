// Network metrics test (Rust node, port 7877 and public port 7987, temporary folder; does not touch the live network).
// Checks: do the /metrics.json numbers agree with the node's own status and with each other; does the page open; does it
// also pass the public port.
// Usage: node tests/e2e/metrics-test.mjs [--screenshot page.png]
//   JJ_TEST_CHAIN=<dir>  a directory holding a copy of a real chain (zincir.jsonl and rules.json or the older kural.json,
//                        optionally kilit.json). Without it the node starts on an empty chain and the checks on chain
//                        contents are skipped.
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, copyFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node');
const temp = mkdtempSync(join(tmpdir(), 'jj-metrics-test-'));
let ok = 0, failed = 0, skipped = 0, proc = null;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const skip = (name) => { skipped++; console.log('  skip   ' + name); };
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(8000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const [PORT, PUB] = [7877, 7987], u = (k) => 'http://127.0.0.1:' + k;
const screenshot = process.argv.includes('--screenshot') ? process.argv[process.argv.indexOf('--screenshot') + 1] : '';

try {
  const live = process.env.JJ_TEST_CHAIN, data = join(temp, 'v');
  const haveChain = !!live && existsSync(join(live, 'zincir.jsonl'));
  mkdirSync(data, { recursive: true });
  if (haveChain) { for (const f of ['zincir.jsonl', 'rules.json', 'kural.json', 'kilit.json']) if (existsSync(join(live, f))) copyFileSync(join(live, f), join(data, f)); }
  else console.log('JJ_TEST_CHAIN not set (or it has no zincir.jsonl): empty chain, checks on chain contents skipped');
  proc = spawn(NODE, ['--port', String(PORT), '--name', 'metrics', '--data', data, '--mine', '0', '--public-port', String(PUB), '--public-ip', '127.0.0.1'], { stdio: 'ignore' });
  const t0 = Date.now(); while (Date.now() - t0 < 240000 && !(await get(u(PORT) + '/tip'))) await sleep(500);
  const [o, st] = [await get(u(PORT) + '/metrics.json'), await get(u(PORT) + '/status')];
  check('metrics endpoint answers', !!o && !!st, JSON.stringify(o).slice(0, 200));
  const CONTENT = ['blocks, JJ in circulation and name count match the node status', 'minted - burned = in circulation', 'account count matches the balances in the status',
    'last 14 days: 14 rows, daily block total does not exceed the chain height', 'real txs = payments + names + name transfers; probe txs counted apart',
    'last 15 blocks in order down from the tip', 'mining address count and mining power make sense'];
  if (o && st && haveChain) {
    check(`blocks, JJ in circulation and name count match the node status (block ${o.yukseklik}, names ${o.isim})`, o.yukseklik === st.yukseklik && o.arz === st.arz && o.isim === st.isimSayisi && o.kesin === st.kilitYuksekligi, JSON.stringify([o.yukseklik, st.yukseklik, o.arz, st.arz, o.isim, st.isimSayisi, o.kesin, st.kilitYuksekligi]));
    check(`minted - burned = in circulation (${(o.basilan / o.birim).toFixed(2)} - ${(o.yakilan / o.birim).toFixed(2)} = ${(o.arz / o.birim).toFixed(2)} JJ)`, o.basilan - o.yakilan === o.arz, JSON.stringify([o.basilan, o.yakilan, o.arz]));
    check(`account count matches the balances in the status (${o.hesap})`, o.hesap === Object.values(st.bakiye || {}).filter((m) => m > 0).length);
    const days = o.gunler || [];
    check(`last 14 days: 14 rows, daily block total does not exceed the chain height (${days.reduce((a, x) => a + x.blok, 0)})`, days.length === 14 && days.reduce((a, x) => a + x.blok, 0) <= o.yukseklik && days.every((x) => x.blok >= 0 && x.islem >= 0 && x.deneme >= 0 && x.isim >= 0));
    const kinds = o.islemTurleri || {};
    check(`real txs = payments + names + name transfers (${o.gercekIslem}); probe txs counted apart (${o.denemeIslemi})`, o.gercekIslem === (kinds.para || 0) + (kinds.isim || 0) + (kinds.devir || 0) && o.denemeIslemi === (kinds.deneme || 0) + (kinds.denemeler || 0));
    const lb = o.sonBloklar || [];
    check('last 15 blocks in order down from the tip', lb.length === 15 && lb[0].yukseklik === o.yukseklik && lb.every((b, i) => i === 0 || b.yukseklik === lb[i - 1].yukseklik - 1));
    check(`mining address count and mining power make sense (${o.kazanAdresSon1000} addresses, ${o.kazmaGucu.toFixed(1)} hashes/s)`, o.kazanAdres >= 1 && o.kazanAdresSon1000 >= 1 && o.kazanAdresSon1000 <= o.kazanAdres && o.kazmaGucu > 0);
  } else if (!haveChain) for (const name of CONTENT) skip(name);
  const page = await fetch(u(PORT) + '/metrics').then((r) => r.text()).catch(() => '');
  check('metrics page opens', page.includes('<title>JJ') && page.includes('/metrics.json'));
  const code = async (p) => { try { return (await fetch(u(PUB) + p, { signal: AbortSignal.timeout(4000) })).status; } catch { return 0; } };
  check('metrics also open on the public port; the bridge page stays closed', (await code('/metrics')) === 200 && (await code('/metrics.json')) === 200 && (await code('/bridge')) === 403);
  if (screenshot) {
    // optional: headless Microsoft Edge on Windows writes two screenshots (wide and narrow)
    const edge = ['C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe', 'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe'].find(existsSync);
    if (edge) { for (const [suffix, size] of [['', '1600,1750'], ['-narrow', '420,2600']]) spawnSync(edge, ['--headless=new', '--mute-audio', '--hide-scrollbars', '--virtual-time-budget=6000', '--window-size=' + size, '--user-data-dir=' + join(temp, 'edge' + suffix), '--screenshot=' + screenshot.replace(/\.png$/, suffix + '.png'), u(PORT) + '/metrics'], { timeout: 60000 }); console.log('  screenshot written: ' + screenshot); }
    else console.log('  no Edge found, no screenshot');
  }
} catch (e) { failed++; console.log('  FAIL   ' + e.message); } finally {
  proc?.kill(); await sleep(700);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed` + (skipped ? `, ${skipped} skipped` : ''));
process.exit(failed ? 1 : 0);

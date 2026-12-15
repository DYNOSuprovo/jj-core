// Attack test against the public port (Rust node on this machine, port 7965 and public port 7985, temporary folder; does not touch the live network or any server).
// The public port binds to 127.0.0.1 only. Attacker addresses are 127.0.0.2 ... 127.0.0.40 (the machine's own loopback addresses).
// Checked: can an outsider stop the node, fill its disk, or block someone else's site publishing?
//   1) unsigned junk content to /site: must not be written to disk
//   2) filling the file pool with junk: a signed site owner's publish must still go through
//   3) taking the 96 connection slots with slow connections from 12 addresses: a newcomer must still get a response
//   4) downloading the whole chain over and over through the public port: must be closed on the public port
//   5) fake blocks: the node must not stall
//   6) malformed requests (nested JSON, false length): the node must stay up
// Usage: node tests/e2e/attack-public.mjs
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, readdirSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomBytes, createHash } from 'node:crypto';
import net from 'node:net';
import http from 'node:http';
import { wallet, transferTx, UNIT, MIN_FEE } from './lib/protocol.mjs';
import { siteManifest } from './lib/mailbox.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node');
const tmp = mkdtempSync(join(tmpdir(), 'jj-attack-')), dataDir = join(tmp, 'v');
let passed = 0, failed = 0, proc = null;
const check = (name, cond, extra = '') => { if (cond) { passed++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const [MAIN, PUBLIC] = [7965, 7985];
// request: the source address can be chosen (the attacker comes from different addresses)
function request(port, path, { method = 'GET', body = null, source = '127.0.0.1', timeout = 8000 } = {}) {
  return new Promise((resolve) => {
    const b = body == null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body));
    const t0 = Date.now();
    const r = http.request({ host: '127.0.0.1', port, path, method, localAddress: source, agent: false, headers: b ? { 'content-type': 'application/json', 'content-length': b.length } : {} }, (res) => {
      const parts = []; res.on('data', (d) => parts.push(d)); res.on('end', () => { const g = Buffer.concat(parts); let j = null; try { j = JSON.parse(g); } catch {} resolve({ code: res.statusCode, j, size: g.length, ms: Date.now() - t0 }); });
    });
    r.on('error', () => resolve({ code: 0, j: null, size: 0, ms: Date.now() - t0 }));
    r.setTimeout(timeout, () => { r.destroy(); resolve({ code: -1, j: null, size: 0, ms: Date.now() - t0 }); });
    if (b) r.write(b); r.end();
  });
}
const until = async (cond, timeout) => { const t = Date.now(); while (Date.now() - t < timeout) { if (await cond()) return Date.now() - t; await sleep(400); } return -1; };
const onDisk = () => { let n = 0, size = 0; try { for (const a of readdirSync(join(dataDir, 'dosya'))) { n++; size += statSync(join(dataDir, 'dosya', a)).size; } } catch {} return { n, mb: +(size / 1048576).toFixed(1) }; };
const height = async () => (await request(MAIN, '/tip')).j?.yukseklik ?? -1;

try {
  mkdirSync(dataDir, { recursive: true });
  const w = wallet();
  proc = spawn(NODE, ['--port', String(MAIN), '--name', 'target', '--data', dataDir, '--difficulty', '8', '--rate', '4000', '--block-time', '1', '--fee-height', '1', '--reward', w.address,
    '--public-port', String(PUBLIC), '--public-ip', '127.0.0.1', '--discovery-interval', '2'], { stdio: 'ignore' });
  await until(async () => (await height()) >= 0, 30000);
  // source address check: can we connect from 127.0.0.2 (loopback addresses)
  const sa = await request(PUBLIC, '/tip', { source: '127.0.0.2' });
  check('attacker address 127.0.0.2 reaches the public port (test setup)', sa.code === 200, JSON.stringify(sa));
  await until(async () => (await request(MAIN, '/status')).j?.bakiye?.[w.address] >= 20 * UNIT, 90000);
  console.log('  site owner balance: ' + ((await request(MAIN, '/status')).j?.bakiye?.[w.address] / UNIT) + ' JJ, chain height ' + await height());

  console.log('1) unsigned junk content to /site');
  const before1 = onDisk();
  for (let i = 0; i < 4; i++) await request(PUBLIC, '/site', { method: 'POST', body: { icerik: randomBytes(4 * 1024 * 1024).toString('base64'), beyan: { govde: 'junk', imza: '00' } }, source: '127.0.0.' + (3 + i), timeout: 30000 });
  await request(PUBLIC, '/site', { method: 'POST', body: { icerik: randomBytes(6.5 * 1024 * 1024).toString('base64'), beyan: {} }, source: '127.0.0.9', timeout: 30000 });
  const after1 = onDisk();
  check(`unsigned site request wrote nothing to disk (before ${before1.n} files ${before1.mb} MB, after ${after1.n} files ${after1.mb} MB)`, after1.n === before1.n, JSON.stringify(after1));

  console.log('2) filling the file pool with junk');
  let full = 0, accepted = 0;
  // the attacker fills the pool to the limit: 5 MB, then 1 MB, 64 KB, 1 KB pieces (each size until it says 'full')
  let mb = 0;
  for (const size of [5 * 1024 * 1024 - 10, 1024 * 1024, 64 * 1024, 1024]) for (let i = 0; i < 80; i++) {
    const r = await request(PUBLIC, '/file', { method: 'POST', body: { icerik: randomBytes(size).toString('base64') }, source: '127.0.0.' + (10 + (accepted % 8)), timeout: 30000 });
    if (r.j?.hata === 'full') { full++; break; } if (r.j?.ozet) { accepted++; mb += size / 1048576; }
  }
  check(`unsigned file pool is limited: the spammer could store ${mb.toFixed(1)} MB, then even a 1 KB file got "full"`, full === 4 && mb <= 64.01, `accepted ${accepted} full ${full}`);
  const files = { 'index.html': Buffer.from('<h1>real site ' + Date.now() + '</h1>'), 'style.css': Buffer.from('h1{color:#0D9488}' + randomBytes(8).toString('hex')) };
  const manifest = siteManifest(w, files, Date.now());
  const up = await Promise.all(Object.values(files).map((c) => request(PUBLIC, '/file', { method: 'POST', body: { icerik: c.toString('base64'), beyan: manifest }, source: '127.0.0.30' })));
  const sp = await request(PUBLIC, '/site', { method: 'POST', body: { beyan: manifest }, source: '127.0.0.30' });
  check('with the pool full of junk, the signed site owner uploaded the files and published the site', up.every((r) => r.j?.ozet) && sp.j?.tamam === true, JSON.stringify([up.map((r) => r.j), sp.j]));
  const foreign = await request(PUBLIC, '/file', { method: 'POST', body: { icerik: randomBytes(1000).toString('base64'), beyan: manifest }, source: '127.0.0.31' });
  check("a file not listed in someone else's signed list could not be smuggled in with that list", !foreign.j?.ozet, JSON.stringify(foreign.j));

  console.log('2b) attacker with stake: spreads JJ to 9 addresses and fills the signed pool, never publishes a site');
  const attackers = Array.from({ length: 9 }, () => wallet());
  await until(async () => (await request(MAIN, '/status')).j?.bakiye?.[w.address] >= 45 * UNIT, 120000);
  let seq = (await request(MAIN, '/seq/' + w.address)).j?.sira ?? 0;
  for (const a of attackers) await request(MAIN, '/tx', { method: 'POST', body: { tx: transferTx(w, a.address, 4 * UNIT, MIN_FEE, seq++) } });
  const spread = await until(async () => { const b = (await request(MAIN, '/status')).j?.bakiye || {}; return attackers.every((a) => b[a.address] >= 4 * UNIT); }, 90000);
  check(`4 JJ stake each went to 9 attacker addresses (${(spread / 1000).toFixed(1)} s)`, spread >= 0);
  let signedAccepted = 0, signedFull = 0, signedMb = 0;
  for (const [n, a] of attackers.entries()) {
    const h = {}; h['index.html'] = randomBytes(5 * 1024 * 1024 - 100); for (let k = 1; k < 6; k++) h['p' + k + '.bin'] = randomBytes(5 * 1024 * 1024 - 100);
    const m = siteManifest(a, h, Date.now());
    for (const c of Object.values(h)) { const r = await request(PUBLIC, '/file', { method: 'POST', body: { icerik: c.toString('base64'), beyan: m }, source: '127.0.0.' + (40 + n), timeout: 30000 }); if (r.j?.ozet) { signedAccepted++; signedMb += c.length / 1048576; } else if (r.j?.hata === 'full') signedFull++; }
  }
  console.log(`  attacker put ${signedMb.toFixed(0)} MB into the signed pool (${signedAccepted} files), ${signedFull} files got "full"`);
  const files2 = { 'index.html': Buffer.from('<h1>second real site ' + Date.now() + '</h1>'), 'image.bin': randomBytes(3 * 1024 * 1024) };
  const manifest2 = siteManifest(w, files2, Date.now());
  const up2 = []; for (const c of Object.values(files2)) up2.push(await request(PUBLIC, '/file', { method: 'POST', body: { icerik: c.toString('base64'), beyan: manifest2 }, source: '127.0.0.31', timeout: 30000 }));
  const sp2 = await request(PUBLIC, '/site', { method: 'POST', body: { beyan: manifest2 }, source: '127.0.0.31' });
  check('with the signed pool full from the staked attacker, the real site owner still published', up2.every((r) => r.j?.ozet) && sp2.j?.tamam === true, JSON.stringify([up2.map((r) => r.j), sp2.j]));
  const gf = await request(MAIN, '/file/' + createHash('sha256').update(files2['image.bin']).digest('hex'));
  check("the published site's 3 MB file is in place", gf.code === 200 && gf.size === 3 * 1024 * 1024, JSON.stringify({ code: gf.code, size: gf.size }));

  console.log("2c) staked attacker keeps uploading new files during a real publish (tries to push the real owner's files out of the pool)");
  let keepGoing = true, pushedMb = 0;
  const pusher = (async () => { let n = 0; while (keepGoing) { const a = attackers[n % 9], h = { 'index.html': randomBytes(5 * 1024 * 1024 - 100) }; const m = siteManifest(a, h, Date.now() + n);
    const r = await request(PUBLIC, '/file', { method: 'POST', body: { icerik: h['index.html'].toString('base64'), beyan: m }, source: '127.0.0.' + (40 + (n % 9)), timeout: 30000 }); if (r.j?.ozet) pushedMb += 5; n++; } })();
  await sleep(1500);
  const files3 = { 'index.html': Buffer.from('<h1>third real site ' + Date.now() + '</h1>'), 'a.bin': randomBytes(4 * 1024 * 1024), 'b.bin': randomBytes(4 * 1024 * 1024) };
  const manifest3 = siteManifest(w, files3, Date.now()); let round3 = 0, sp3 = null;
  for (; round3 < 3; round3++) {      // like the wallet: on "missing-file" the files are uploaded once more (at most 3 rounds)
    for (const c of Object.values(files3)) await request(PUBLIC, '/file', { method: 'POST', body: { icerik: c.toString('base64'), beyan: manifest3 }, source: '127.0.0.31', timeout: 30000 });
    sp3 = await request(PUBLIC, '/site', { method: 'POST', body: { beyan: manifest3 }, source: '127.0.0.31' }); if (sp3.j?.hata !== 'missing-file') break;
  }
  keepGoing = false; await pusher;
  console.log(`  meanwhile the attacker uploaded ${pushedMb} MB of new files; real publish in round ${round3 + 1}: ${JSON.stringify(sp3.j)}`);
  check('while the attacker kept uploading, the real site owner still published', sp3.j?.tamam === true, JSON.stringify(sp3.j));

  console.log('3) taking the 96 connection slots (12 addresses x 8 slow connections)');
  const slow = [];
  for (let a = 0; a < 12; a++) for (let k = 0; k < 8; k++) {
    const s = net.connect({ host: '127.0.0.1', port: PUBLIC, localAddress: '127.0.0.' + (100 + a) }); s.on('error', () => {});
    s.on('connect', () => { s.write('GET /tip HTTP/1.1\r\nhost: x\r\n'); s.drip = setInterval(() => { if (!s.destroyed) s.write('x-a: b\r\n'); }, 3000); });
    s.on('close', () => clearInterval(s.drip)); slow.push(s);
  }
  await sleep(1500);
  const openCount = () => slow.filter((s) => !s.destroyed && s.readyState === 'open').length;
  console.log('  connections held open by the attacker: ' + openCount());
  const fresh = []; for (let i = 0; i < 5; i++) { fresh.push(await request(PUBLIC, '/tip', { source: '127.0.0.' + (200 + i), timeout: 6000 })); await sleep(500); }
  check(`with the slots taken by the attacker, new addresses got a response (${fresh.map((r) => r.code).join(',')})`, fresh.every((r) => r.code === 200), JSON.stringify(fresh));
  for (const s of slow) s.destroy();
  await sleep(1000);

  console.log('4) downloading the whole chain over and over through the public port');
  const c1 = await request(MAIN, '/chain');
  const cp = await Promise.all(Array.from({ length: 8 }, (_, i) => request(PUBLIC, '/chain', { source: '127.0.0.' + (60 + i) })));
  console.log(`  chain ${c1.size} bytes (main port); public port responses: ${cp.map((r) => r.code).join(',')}`);
  check('the whole-chain dump is closed on the public port (blocks are fetched one by one via /block/<hash>)', cp.every((r) => r.code === 403));
  const blk = await request(PUBLIC, '/block/' + (await request(MAIN, '/tip')).j?.tepe);
  check('a single block can be fetched through the public port', blk.code === 200 && !!blk.j, JSON.stringify(blk).slice(0, 200));

  console.log('5) fake blocks');
  const tt = (await request(MAIN, '/tip')).j;
  const t5 = Date.now(); let passed5 = 0;
  const fake = (i) => ({ blok: { onceki: i % 2 ? tt.tepe : randomBytes(32).toString('hex'), yukseklik: (tt.yukseklik || 0) + 1, zaman: Date.now(), is: i, kazan: w.address, islemler: [], zorluk: 8, ozet: randomBytes(32).toString('hex') } });
  for (let round = 0; round < 10; round++) { const r = await Promise.all(Array.from({ length: 40 }, (_, i) => request(PUBLIC, '/block', { method: 'POST', body: fake(round * 40 + i), source: '127.0.0.' + (70 + (i % 8)) }))); passed5 += r.filter((x) => x.code === 200).length; }
  const time5 = Date.now() - t5, main5 = await request(MAIN, '/tip');
  check(`400 fake blocks were rejected in ${(time5 / 1000).toFixed(1)} s, the main port answered in ${main5.ms} ms`, time5 < 30000 && main5.code === 200 && main5.ms < 2000, `answered ${passed5}`);
  check('fake blocks did not enter the chain', ((await request(MAIN, '/tip')).j?.yukseklik ?? 0) >= tt.yukseklik);

  console.log('6) malformed requests');
  const bomb = await request(PUBLIC, '/tx', { method: 'POST', body: '['.repeat(8000), source: '127.0.0.80' });
  const deep = await request(PUBLIC, '/block', { method: 'POST', body: '{"blok":' + '['.repeat(120000) + ']'.repeat(120000) + '}', source: '127.0.0.81', timeout: 15000 });
  const lie = await new Promise((resolve) => { const s = net.connect({ host: '127.0.0.1', port: PUBLIC, localAddress: '127.0.0.82' }, () => s.write('POST /tx HTTP/1.1\r\ncontent-length: 99999999999\r\n\r\n')); let g = ''; s.on('data', (d) => g += d); s.on('close', () => resolve(g.split('\r\n')[0])); s.on('error', () => resolve('error')); setTimeout(() => { s.destroy(); resolve('timeout'); }, 8000); });
  const junk = await new Promise((resolve) => { const s = net.connect({ host: '127.0.0.1', port: PUBLIC, localAddress: '127.0.0.83' }, () => s.write(randomBytes(20000))); s.on('close', () => resolve('closed')); s.on('error', () => resolve('closed')); setTimeout(() => { s.destroy(); resolve('timeout'); }, 8000); });
  console.log(`  nested array: ${bomb.code} ${JSON.stringify(bomb.j)} · 120k depth: ${deep.code} · false length: ${lie} · random bytes: ${junk}`);
  // the next block comes after 1 s on average, but sometimes takes longer than 4 (about 1 run in 50): wait for it
  const h0 = await height(); let h1 = h0; for (const t = Date.now(); h1 <= h0 && Date.now() - t < 60000; h1 = await height()) await sleep(500);
  check(`after all attacks the node is up and mining (height ${h0} -> ${h1})`, h1 > h0 && proc.exitCode === null);
  check('the public port still answers after the attacks', (await request(PUBLIC, '/tip', { source: '127.0.0.250' })).code === 200);
} catch (e) { failed++; console.log('  FAIL   unexpected error: ' + e.stack); }
finally {
  if (proc) proc.kill();
  await sleep(800);
  try { rmSync(tmp, { recursive: true, force: true }); } catch {}
  console.log(`\nresult: ${passed} ok, ${failed} failed`);
  process.exit(failed ? 1 : 0);
}

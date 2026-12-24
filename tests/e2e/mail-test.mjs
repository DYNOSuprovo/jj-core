// Mail reconciliation test (Rust nodes on this computer, free ports, temporary folder; never touches a live network):
// does a node that was down fetch the mail and messages it missed from a peer, does the work stamp travel along, is a record that cannot be taken
// not requested again and again, does an envelope's lifetime not restart as it passes from node to node, does a restarted node store the same envelope twice.
// Usage: node tests/e2e/mail-test.mjs
import { spawn } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomBytes } from 'node:crypto';
import { findStamp, MESSAGE_BITS, MAIL_BITS } from './lib/protocol.mjs';
import { envelopeDigest } from './lib/mailbox.mjs';
import { joinArgs } from './lib/rules.mjs';
import { freePorts, started } from './lib/ports.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const JJNET = join(ROOT, 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-mail-test-')), processes = new Map();
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(6000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(8000) }); return { code: r.status, ...(await r.json()) }; } catch (e) { return { code: 0, hata: String(e) }; } };
const u = (port) => 'http://127.0.0.1:' + port;
const dirOf = (port) => join(temp, 'd' + port);
const start = (port, options) => { mkdirSync(dirOf(port), { recursive: true }); const p = spawn(JJNET, ['node', '--port', String(port), '--name', 'n' + port, '--data', dirOf(port), '--discovery-interval', '2', '--peer-interval', '2', '--difficulty', '8', '--rate', '4000', ...options], { stdio: 'ignore' }); processes.set(port, p); };
const stop = async (port) => { processes.get(port)?.kill(); processes.delete(port); await sleep(700); };
const until = async (condition, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await condition()) return Date.now() - t; await sleep(300); } return -1; };
const ready = (port) => started(processes.get(port), port, async () => !!(await get(u(port) + '/tip')));
const hex = (n) => randomBytes(n).toString('hex');
// wire records keep their protocol keys: etiket (tag), zarf (envelope), icerik (content), damga (stamp)
const newMail = (stamped, size = 60) => { const tag = hex(12), envelope = { iv: hex(12), icerik: hex(Math.ceil(size / 2)) }; return { etiket: tag, zarf: envelope, ...(stamped ? { damga: findStamp('mail2|' + tag + '|' + envelopeDigest(envelope), MAIL_BITS) } : {}) }; };
const newEnvelope = (stamped, tag = hex(12)) => { const envelope = { iv: hex(12), icerik: hex(40) }; return { etiket: tag, zarf: envelope, ...(stamped ? { damga: findStamp('zarf2|' + tag + '|' + envelopeDigest(envelope), MESSAGE_BITS) } : {}) }; };
const hasMail = async (port, m) => ((await get(u(port) + '/mail/' + m.etiket)) || []).some((x) => x.zarf?.icerik === m.zarf.icerik);
const hasEnvelope = async (port, z) => ((await get(u(port) + '/envelope/' + z.etiket)) || []).some((x) => x.icerik === z.zarf.icerik);
const hasAll = async (port, mails, envelopes) => (await Promise.all([...mails.map((m) => hasMail(port, m)), ...envelopes.map((z) => hasEnvelope(port, z))])).every(Boolean);
const fingerprint = (port) => get(u(port) + '/mail-summary');
const traffic = async (port) => { const t = (await get(u(port) + '/status'))?.trafik; return t ? t.giden + t.gelen : 0; };
const envelopeLines = (port, z) => readFileSync(join(dirOf(port), 'zarflar.jsonl'), 'utf8').split('\n').filter(Boolean).map((s) => JSON.parse(s)).filter((x) => x.z?.icerik === z.zarf.icerik);
const [A, B, C, D, E] = await freePorts(5);

try {
  // ---------- part 1: a network with fees (stamps required). A's disk holds a large old mail without a stamp: B cannot take it.
  console.log('stamped network (A mines, B and C do not)');
  const oldMail = newMail(false, 300000);
  mkdirSync(dirOf(A), { recursive: true });
  writeFileSync(join(dirOf(A), 'hizmet.jsonl'), JSON.stringify({ t: 'mail', e: oldMail.etiket, zarf: oldMail.zarf, zaman: Date.now() - 3600000 }) + '\n');
  start(A, ['--block-time', '1', '--fee-height', '1']); await ready(A);
  start(B, ['--peers', u(A), ...await joinArgs(u(A)), '--mine', '0']); await ready(B);
  check('A loaded the old unstamped mail from its disk', await hasMail(A, oldMail));
  check('unstamped mail and messages are not accepted on this network (it requires a stamp)', (await post(u(A) + '/mail', newMail(false))).hata === 'stamp' && (await post(u(A) + '/envelope', newEnvelope(false))).hata === 'stamp');

  const firstM = [newMail(true), newMail(true)], firstZ = [newEnvelope(true), newEnvelope(true)];
  for (const m of firstM) await post(u(A) + '/mail', m);
  for (const z of firstZ) await post(u(A) + '/envelope', z);
  const y1 = await until(() => hasAll(B, firstM, firstZ), 15000);
  check(`with both up, mail and messages given to A reached B (${(y1 / 1000).toFixed(1)} s)`, y1 >= 0);

  await stop(B);
  const missedM = [], missedZ = [], shared = hex(12);
  for (let i = 0; i < 5; i++) missedM.push(newMail(true));
  for (let i = 0; i < 6; i++) missedZ.push(newEnvelope(true, i < 3 ? shared : undefined));       // three to the same mailbox
  let accepted = 0;
  for (const m of missedM) accepted += (await post(u(A) + '/mail', m)).tamam ? 1 : 0;
  for (const z of missedZ) accepted += (await post(u(A) + '/envelope', z)).tamam ? 1 : 0;
  check('while B was down A took 5 mails and 6 messages', accepted === 11, 'accepted ' + accepted);

  start(B, ['--peers', u(A), '--mine', '0']); await ready(B);
  check('right after B starts it does not have what it missed yet (only the old ones on its disk)', !(await hasMail(B, missedM[0])) && !(await hasEnvelope(B, missedZ[0])) && await hasMail(B, firstM[0]));
  const y2 = await until(() => hasAll(B, missedM, missedZ), 40000);
  check(`the restarted B fetched the 5 mails and 6 messages it missed from A (${(y2 / 1000).toFixed(1)} s)`, y2 >= 0, JSON.stringify([await fingerprint(A), await fingerprint(B)]));
  const [fa, fb] = [await fingerprint(A), await fingerprint(B)];
  check('the message fingerprints of A and B match; B has one mail fewer (the unstamped one)', JSON.stringify(fa?.zarf) === JSON.stringify(fb?.zarf) && fa?.mail?.[0] === fb?.mail?.[0] + 1 && !(await hasMail(B, oldMail)), JSON.stringify([fa, fb]));

  // a record that cannot be taken (300 KB) must not be requested again every round: B's traffic stays small over 14 seconds
  await sleep(6000);            // let the first round (where it downloaded that mail once and rejected it) finish
  const t0 = await traffic(B); await sleep(14000); const t1 = await traffic(B);
  check(`the 300 KB mail that cannot be taken is not requested again and again (B sent and received ${((t1 - t0) / 1024).toFixed(0)} KB in 14 s)`, t1 - t0 < 250 * 1024, `${t1 - t0} bytes`);

  // C only knows B: what B got by reconciliation also reaches C (with its stamps)
  start(C, ['--peers', u(B), ...await joinArgs(u(B)), '--mine', '0']); await ready(C);
  const y3 = await until(() => hasAll(C, [...firstM, ...missedM], [...firstZ, ...missedZ]), 40000);
  check(`C, joining later, got everything from B; the stamp travelled from B to C (${(y3 / 1000).toFixed(1)} s)`, y3 >= 0, JSON.stringify([await fingerprint(B), await fingerprint(C)]));
  check('the fingerprints of B and C match', JSON.stringify(await fingerprint(B)) === JSON.stringify(await fingerprint(C)), JSON.stringify([await fingerprint(B), await fingerprint(C)]));
  const [za, zb, zc] = [envelopeLines(A, missedZ[0]), envelopeLines(B, missedZ[0]), envelopeLines(C, missedZ[0])];
  check('the time a message was first seen travelled unchanged from node to node (its lifetime does not restart)', za.length === 1 && zb.length === 1 && zc.length === 1 && za[0].t === zb[0].t && zb[0].t === zc[0].t && Number.isSafeInteger(zc[0].d), JSON.stringify([za[0]?.t, zb[0]?.t, zc[0]?.t]));

  // an expired record is not accepted from a peer
  const expiredM = { ...newMail(true), kimden: u(A), zaman: Date.now() - 31 * 86400000 }, expiredZ = { ...newEnvelope(true), kimden: u(A), zaman: Date.now() - 8 * 86400000 };
  check('expired mail and messages are not accepted from a peer', (await post(u(B) + '/mail', expiredM)).hata === 'expired' && (await post(u(B) + '/envelope', expiredZ)).hata === 'expired');
  // a future time is pulled back to now
  const futureZ = { ...newEnvelope(true), kimden: u(A), zaman: Date.now() + 5 * 86400000 };
  await post(u(B) + '/envelope', futureZ);
  check('the time of a future-dated message from a peer was pulled back to now', envelopeLines(B, futureZ)[0]?.t <= Date.now() + 1000, String(envelopeLines(B, futureZ)[0]?.t));

  // a restarted node does not store the same envelope a second time
  const before = (await get(u(B) + '/status')).zarf;
  await stop(B); start(B, ['--peers', u(A), '--mine', '0']); await ready(B);
  await post(u(B) + '/envelope', missedZ[1]); await post(u(B) + '/envelope', firstZ[0]);
  await sleep(1500);
  check('given the same message again, the restarted B did not store it a second time', (await get(u(B) + '/status')).zarf === before && ((await get(u(B) + '/envelope/' + missedZ[1].etiket)) || []).filter((x) => x.icerik === missedZ[1].zarf.icerik).length === 1, `before ${before} after ${(await get(u(B) + '/status'))?.zarf}`);
  for (const p of [A, B, C]) await stop(p);

  // ---------- part 2: a network without fees, many records. 800 messages (~50 per bucket: requested piece by piece) and 4 large mails (reply size limit).
  console.log('many records (D mines, E does not; no stamps required)');
  start(D, ['--block-time', '1']); await ready(D);
  start(E, ['--peers', u(D), ...await joinArgs(u(D)), '--mine', '0']); await ready(E);
  await sleep(1500); await stop(E);
  const manyZ = [], manyM = [], mailboxes = Array.from({ length: 8 }, () => hex(12));
  for (let i = 0; i < 800; i++) manyZ.push(newEnvelope(false, mailboxes[i % 8]));
  for (let i = 0; i < 4; i++) manyM.push(newMail(false, 350000));
  let accepted2 = 0;
  for (let i = 0; i < manyZ.length; i += 40) accepted2 += (await Promise.all(manyZ.slice(i, i + 40).map((z) => post(u(D) + '/envelope', z)))).filter((r) => r.tamam).length;
  for (const m of manyM) accepted2 += (await post(u(D) + '/mail', m)).tamam ? 1 : 0;
  check('while E was down D took 800 messages and 4 large mails', accepted2 === 804 && (await get(u(D) + '/status')).zarf === 800, 'accepted ' + accepted2);
  start(E, ['--peers', u(D), '--mine', '0']); await ready(E);
  const e0 = await traffic(E);
  const y4 = await until(async () => JSON.stringify(await fingerprint(D)) === JSON.stringify(await fingerprint(E)) && (await get(u(E) + '/status'))?.zarf === 800, 90000);
  const e1 = await traffic(E);
  check(`E caught up on the 800 messages and 4 large mails from D (${(y4 / 1000).toFixed(1)} s, ${((e1 - e0) / 1024).toFixed(0)} KB)`, y4 >= 0 && await hasAll(E, manyM, [manyZ[0], manyZ[399], manyZ[799]]), JSON.stringify([await fingerprint(D), await fingerprint(E)]));
  // traffic once in sync: with equal fingerprints reconciliation only asks for the short summary
  const s0 = await traffic(E); await sleep(12000); const s1 = await traffic(E);
  check(`once in sync E sent and received ${((s1 - s0) / 1024).toFixed(0)} KB in 12 s (the id lists are not fetched again)`, s1 - s0 < 120 * 1024, `${s1 - s0} bytes`);
} finally {
  for (const p of processes.values()) p.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

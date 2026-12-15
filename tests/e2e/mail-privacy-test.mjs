// Mail privacy test (Rust nodes on this computer, ports 7600-7602 and their gateways 7610-7612, temporary folder; never touches a live network).
// Two test wallets (test mnemonics and test passwords written by ./lib/keystore.mjs) send mail and messages with the Rust wallet (jjnet).
// Then:
//   - the plaintext (subject, body, message) appears in no file of either node's data folder, in no node log and in no JSON body
//     a node serves (to wallets or to peers: /mail, /envelope, /mail-summary, /mail-ids, /mail-fetch, /mailboxes, /status ...);
//     the sender's and recipient's addresses appear in no stored mail or message record;
//   - an envelope tampered with in transit is not shown to the recipient as valid; a forged sender shows "SIGNATURE INVALID";
//   - mail or messages put under the wrong mailbox tag do not show up in the recipient's list;
//   - on a strict-fee chain unstamped / wrongly stamped mail, messages and mailbox announcements are rejected;
//   - mail and message size limits (limit accepted, limit + 1 rejected), malformed tags rejected;
//   - the same envelope replayed (to the same node, to the peer, as a peer) is stored once;
//   - a mailbox announcement cannot be replaced by someone else's signature or by an older version;
//   - a mailbox tag holds at most 500 mails (separate node without fees).
// Lines marked KNOWN DEFECT are real findings that are not counted as failures (see tests/envelope_security.rs and core-notlar/TEST-PLAN.md).
// Usage: node tests/e2e/mail-privacy-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, readFileSync, readdirSync, statSync, openSync, closeSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { randomBytes, sign as edSign } from 'node:crypto';
import { findStamp, stampOk, hash, wallet, MESSAGE_BITS, MAIL_BITS, MAILBOX_BITS } from './lib/protocol.mjs';
import { newMnemonic, seed, account, writeKeystore } from './lib/keystore.mjs';
import { seal, envelopeDigest, deriveMailbox, deriveEpochMailbox, mailboxManifest, verifyMailboxManifest, mailTag, mailTagDay, messageTag, today, writeMail, openMail } from './lib/mailbox.mjs';
import { writeAddress } from './lib/address.mjs';
import { joinArgs } from './lib/rules.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const JJNET = join(ROOT, 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const temp = mkdtempSync(join(tmpdir(), 'jj-mail-privacy-')), processes = new Map(), logs = new Map();
let ok = 0, failed = 0, defects = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
// a real finding: the assertion is kept; while the defect is present it is printed, not counted as a failure; once fixed it counts as ok
const knownDefect = (name, defectPresent, detail = '') => { if (defectPresent) { defects++; console.log('  KNOWN DEFECT  ' + name + (detail ? '  -> ' + detail : '')); } else { ok++; console.log('  ok     ' + name + ' (known defect fixed)'); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const getText = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(8000) }); return { code: r.status, text: await r.text() }; } catch (e) { return { code: 0, text: '' }; } };
const get = async (url) => { const r = await getText(url); if (r.code !== 200) return null; try { return JSON.parse(r.text); } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(15000) }); const t = await r.text(); let j = {}; try { j = JSON.parse(t); } catch {} return { code: r.status, ...j }; } catch (e) { return { code: 0, hata: String(e) }; } };
const u = (port) => 'http://127.0.0.1:' + port;
const dirOf = (port) => join(temp, 'd' + port);
const start = (port, options) => {
  mkdirSync(dirOf(port), { recursive: true });
  // the log goes to a file outside the data folder (a pipe could fill up while spawnSync blocks this process)
  const log = join(temp, 'log' + port + '.txt'), fd = openSync(log, 'a');
  const p = spawn(JJNET, ['node', '--port', String(port), '--name', 'n' + port, '--data', dirOf(port), '--discovery-interval', '2', '--peer-interval', '2', '--difficulty', '8', '--rate', '4000', ...options], { stdio: ['ignore', fd, fd] });
  closeSync(fd);
  logs.set(port, log);
  processes.set(port, p);
};
const until = async (condition, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await condition()) return Date.now() - t; await sleep(300); } return -1; };
const ready = (port) => until(async () => !!(await get(u(port) + '/tip')), 30000);
const hex = (n) => randomBytes(n).toString('hex');
const flipHex = (h, i = 0) => { const b = Buffer.from(h, 'hex'); b[i] ^= 1; return b.toString('hex'); };
const jsonLines = (file) => { try { return readFileSync(file, 'utf8').split('\n').filter(Boolean).map((s) => { try { return JSON.parse(s); } catch { return {}; } }); } catch { return []; } };
const filesUnder = (dir) => { const out = []; const walk = (d) => { for (const n of readdirSync(d)) { const p = join(d, n); if (statSync(p).isDirectory()) walk(p); else out.push(p); } }; try { walk(dir); } catch {} return out; };
// the forms a plaintext could take in a file or a body: UTF-8, hex, and base64 at the three byte alignments
const forms = (s) => { const b = Buffer.from(s, 'utf8'); return [s, b.toString('hex'), ...[0, 1, 2].map((k) => b.subarray(k).toString('base64').replace(/=+$/, '').slice(0, -4))]; };
const leaks = (haystack, needles) => needles.filter((n) => forms(n).some((f) => f.length >= 8 && haystack.includes(f)));
const [P, Q, R] = [7600, 7601, 7602];          // P: strict-fee chain (--fee-height 1), mines; Q: its peer; R: a separate chain without fees

try {
  // ---------------------------------------------------------------- setup: two nodes, two Rust wallets
  console.log('setup: strict-fee node P, peer Q, two test wallets');
  start(P, ['--block-time', '1', '--fee-height', '1']);
  check('node P started', (await ready(P)) >= 0);
  start(Q, ['--peers', u(P), ...await joinArgs(u(P)), '--mine', '0']);
  check('node Q started', (await ready(Q)) >= 0);
  const PW = 'test-password-' + hex(4);
  const words = { a: newMnemonic(), b: newMnemonic() };
  const keystore = (k) => join(temp, k + '.json');
  writeKeystore(keystore('a'), words.a, PW, 2); writeKeystore(keystore('b'), words.b, PW, 2);
  const rc = (k, ...args) => { const r = spawnSync(JJNET, [...args, '--keystore', keystore(k), '--node', u(P)], { input: PW + '\n' + PW + '\n', encoding: 'utf8', timeout: 120000 }); return { code: r.status, output: (r.stdout || '') + (r.stderr || '') }; };
  // the Rust wallet announces its current epoch mailbox (caps epoch1, pad1); mail to it goes under today's daily tag
  const A = { acc: account(seed(words.a), 0), mb: deriveEpochMailbox(seed(words.a), 0) }, B = { acc: account(seed(words.b), 0), mb: deriveEpochMailbox(seed(words.b), 0) };
  A.jj = writeAddress(A.acc.address); B.jj = writeAddress(B.acc.address);
  const [tagA, tagB] = [mailTagDay(A.mb.publicKey, today()), mailTagDay(B.mb.publicKey, today())];
  const msgTagsB = [today(), today() - 1].map((d) => messageTag(B.mb.publicKey, d));
  const oa = rc('a', 'mailbox-open'), ob = rc('b', 'mailbox-open');
  const mbOf = async (port, w) => { const m = await get(u(port) + '/mailbox-of/' + w.acc.address); const v = m && verifyMailboxManifest(m); return v?.ok ? v.body : null; };
  check('both wallets announced their mailbox on the strict chain (stamped by the Rust wallet)', oa.code === 0 && ob.code === 0 && (await mbOf(P, A))?.kutu === A.mb.publicKey && (await mbOf(P, B))?.kutu === B.mb.publicKey, (oa.output + ob.output).slice(-300));

  // ---------------------------------------------------------------- 1. mail and messages through the Rust wallet
  console.log('1) mail and messages between the two wallets');
  const SECRET = { subject: 'privacy-subject-' + hex(6), body: 'privacy-body-' + hex(6), message: 'privacy-message-' + hex(6), replySubject: 'privacy-reply-subject-' + hex(6), replyBody: 'privacy-reply-body-' + hex(6) };
  const s1 = rc('a', 'mail-send', B.jj, SECRET.subject, SECRET.body);
  const s2 = rc('a', 'msg-send', B.jj, SECRET.message);
  const s3 = rc('b', 'mail-send', A.jj, SECRET.replySubject, SECRET.replyBody);
  check('a sent b a mail and a message, b sent a a mail (stamped by the wallet, accepted by the strict node)', s1.code === 0 && s2.code === 0 && s3.code === 0, (s1.output + s2.output + s3.output).slice(-300));
  // mail-read output: a header line "<time>  from <name>  address jj1...[  (SIGNATURE INVALID)]", then "  subject: ...", then the text indented
  const shownMail = (out) => { const l = out.split(/\r?\n/), r = []; for (let i = 0; i < l.length; i++) if (/^\S.*  from /.test(l[i])) r.push({ header: l[i], subject: (l[i + 1] || '').replace(/^  subject: /, ''), invalid: /\(SIGNATURE INVALID\)/.test(l[i]) }); return r; };
  const rb = rc('b', 'mail-read'), mb = rc('b', 'msg-read'), ra = rc('a', 'mail-read');
  const bList = shownMail(rb.output);
  check('b reads the mail from a (subject and body), signature valid', rb.code === 0 && bList.length === 1 && bList[0].subject === SECRET.subject && !bList[0].invalid && rb.output.includes(SECRET.body), rb.output.slice(-300));
  check('b reads the message from a; a reads the reply', mb.code === 0 && mb.output.includes(SECRET.message) && !/SIGNATURE INVALID/.test(mb.output) && ra.output.includes(SECRET.replySubject) && ra.output.includes(SECRET.replyBody), (mb.output + ra.output).slice(-300));
  const recordsP = (await get(u(P) + '/mail/' + tagB)) || [];
  const genuine = recordsP.find((x) => openMail(x.zarf, B.mb.privateKey)?.subject === SECRET.subject);
  const genuineMsg = (await Promise.all(msgTagsB.map((t) => get(u(P) + '/envelope/' + t)))).flatMap((l, i) => (l || []).map((z) => ({ etiket: msgTagsB[i], zarf: z }))).find((x) => openMail(x.zarf, B.mb.privateKey)?.text === SECRET.message);
  check('the stored mail and message open with b\'s mailbox key (reference helper)', !!genuine && !!genuineMsg);
  const yQ = await until(async () => ((await get(u(Q) + '/mail/' + tagB)) || []).some((x) => x.zarf?.icerik === genuine?.zarf.icerik) && ((await get(u(Q) + '/envelope/' + genuineMsg?.etiket)) || []).some((z) => z.icerik === genuineMsg?.zarf.icerik), 20000);
  check(`the mail and the message reached the peer Q (${(yQ / 1000).toFixed(1)} s)`, yQ >= 0);

  // ---------------------------------------------------------------- 2. tampering in transit, forged sender, wrong mailbox
  console.log('2) tampered, forged and misaddressed envelopes');
  const mailStamp = (tag, z) => findStamp('mail2|' + tag + '|' + envelopeDigest(z), MAIL_BITS);
  const zarfStamp = (tag, z) => findStamp('zarf2|' + tag + '|' + envelopeDigest(z), MESSAGE_BITS);
  const g = genuine.zarf, other = seal('x', B.mb.publicKey);
  const tampered = [
    ['icerik', { ...g, icerik: flipHex(g.icerik, 0) }],
    ['icerik (last byte)', { ...g, icerik: flipHex(g.icerik, g.icerik.length / 2 - 1) }],
    ['iv', { ...g, iv: flipHex(g.iv, 5) }],
    ['etiket', { ...g, etiket: flipHex(g.etiket, 15) }],
    ['gecici', { ...g, gecici: other.gecici }],
  ];
  const tamperReplies = [];
  for (const [, z] of tampered) tamperReplies.push(await post(u(P) + '/mail', { etiket: tagB, zarf: z, damga: mailStamp(tagB, z) }));
  check('the node relays tampered envelopes it cannot check (it cannot read them): no error', tamperReplies.every((r) => r.tamam === true), JSON.stringify(tamperReplies));
  // forged sender: an attacker who knows b's public mailbox key claims to be a, signs with his own key
  const attacker = wallet(), FORGED = 'privacy-forged-' + hex(6);
  const inner = JSON.stringify({ kimden: A.acc.address, konu: FORGED, metin: 'forged body', zaman: Date.now() });
  const forged = seal(JSON.stringify({ ic: inner, imza: edSign(null, Buffer.from(inner), attacker.privateKey).toString('hex') }), B.mb.publicKey);
  check('a forged mail is accepted by the node (it cannot tell)', (await post(u(P) + '/mail', { etiket: tagB, zarf: forged, damga: mailStamp(tagB, forged) })).tamam === true);
  // wrong mailbox: sealed to a's mailbox but filed under b's tag; and b's mail filed under a random tag; and a message to a under b's message tag
  const WRONG = { mail: 'privacy-wrong-mail-' + hex(6), misfiled: 'privacy-misfiled-' + hex(6), msg: 'privacy-wrong-msg-' + hex(6) };
  const toA = writeMail(attacker, A.mb.publicKey, { subject: WRONG.mail, text: 'sealed to a, filed under b' });
  const misfiled = writeMail(attacker, B.mb.publicKey, { subject: WRONG.misfiled, text: 'sealed to b, filed under a random tag' }), randomTag = hex(12);
  const msgToA = writeMail(attacker, A.mb.publicKey, { subject: '', text: WRONG.msg });
  const wr = [await post(u(P) + '/mail', { etiket: tagB, zarf: toA, damga: mailStamp(tagB, toA) }), await post(u(P) + '/mail', { etiket: randomTag, zarf: misfiled, damga: mailStamp(randomTag, misfiled) }),
    await post(u(P) + '/envelope', { etiket: msgTagsB[0], zarf: msgToA, damga: zarfStamp(msgTagsB[0], msgToA) })];
  check('misaddressed mail and messages are accepted by the node (it cannot tell)', wr.every((r) => r.tamam === true), JSON.stringify(wr));
  const rb2 = rc('b', 'mail-read'), mb2 = rc('b', 'msg-read'), list2 = shownMail(rb2.output);
  check('none of the tampered envelopes is shown to b: the genuine mail is shown exactly once', list2.filter((m) => m.subject === SECRET.subject).length === 1 && !list2.find((m) => m.subject === SECRET.subject).invalid, rb2.output.slice(-400));
  check('the forged mail is shown with "SIGNATURE INVALID"', list2.filter((m) => m.subject === FORGED).length === 1 && list2.find((m) => m.subject === FORGED).invalid, rb2.output.slice(-400));
  check('b\'s list holds only the genuine and the forged mail (2 entries)', list2.length === 2, JSON.stringify(list2.map((m) => m.subject)));
  check('mail sealed to another mailbox but filed under b\'s tag, and b\'s mail under another tag, do not show up for b', !rb2.output.includes(WRONG.mail) && !rb2.output.includes(WRONG.misfiled));
  check('a message sealed to another mailbox under b\'s message tag does not show up for b', mb2.code === 0 && !mb2.output.includes(WRONG.msg) && mb2.output.includes(SECRET.message), mb2.output.slice(-300));
  const underB = (await get(u(P) + '/mail/' + tagB)) || [];
  const tamperedStored = underB.filter((x) => tampered.some(([, z]) => z.icerik === x.zarf?.icerik && z.iv === x.zarf?.iv && z.etiket === x.zarf?.etiket && z.gecici === x.zarf?.gecici));
  check('every tampered record the node stored fails to open with b\'s key (reference helper)', tamperedStored.every((x) => openMail(x.zarf, B.mb.privateKey) === null) && underB.filter((x) => openMail(x.zarf, B.mb.privateKey) !== null).length === 2, `stored ${tamperedStored.length}, opening ${underB.filter((x) => openMail(x.zarf, B.mb.privateKey) !== null).length}`);

  // ---------------------------------------------------------------- 3. stamps on the strict chain
  console.log('3) stamps required on the strict-fee chain');
  const newMail = () => { const z = seal('stamp test ' + hex(4), B.mb.publicKey); return { etiket: hex(12), zarf: z }; };
  const m0 = newMail(), text0 = 'mail2|' + m0.etiket + '|' + envelopeDigest(m0.zarf);
  check('unstamped mail is rejected ("stamp")', (await post(u(P) + '/mail', m0)).hata === 'stamp');
  const wrongContent = findStamp('mail2|' + m0.etiket + '|' + envelopeDigest({ ...m0.zarf, icerik: m0.zarf.icerik + '00' }), MAIL_BITS);
  if (!stampOk(text0, wrongContent, MAIL_BITS)) check('mail with a stamp made for other content is rejected', (await post(u(P) + '/mail', { ...m0, damga: wrongContent })).hata === 'stamp');
  const wrongTag = findStamp('mail2|' + hex(12) + '|' + envelopeDigest(m0.zarf), MAIL_BITS);
  if (!stampOk(text0, wrongTag, MAIL_BITS)) check('mail with a stamp made for another tag is rejected', (await post(u(P) + '/mail', { ...m0, damga: wrongTag })).hata === 'stamp');
  let weak = 0; while (!(stampOk(text0, weak, MESSAGE_BITS) && !stampOk(text0, weak, MAIL_BITS))) weak++;
  check(`mail with an ${MESSAGE_BITS}-bit stamp (message work, not mail work) is rejected`, (await post(u(P) + '/mail', { ...m0, damga: weak })).hata === 'stamp');
  const good0 = findStamp(text0, MAIL_BITS);
  const badTypes = await Promise.all([String(good0), -1, good0 + 0.5, null, [good0], { n: good0 }].map((d) => post(u(P) + '/mail', { ...m0, damga: d })));
  check('a stamp that is not a non-negative integer is rejected (string, -1, fraction, null, array, object)', badTypes.every((r) => r.hata === 'stamp'), JSON.stringify(badTypes.map((r) => r.hata)));
  check('control: the same mail with the right stamp is accepted', (await post(u(P) + '/mail', { ...m0, damga: good0 })).tamam === true);
  const copies = [{ iv: hex(12) }, { gecici: other.gecici }, { etiket: hex(16) }, { iv: undefined }].map((x) => ({ ...m0, zarf: { ...m0.zarf, ...x }, damga: good0 }));
  check('the stamp of a mail fits no other envelope with the same content', (await Promise.all(copies.map((m) => post(u(P) + '/mail', m)))).every((r) => r.hata === 'stamp') && ((await get(u(P) + '/mail/' + m0.etiket)) || []).length === 1);
  const z0 = newMail(), ztext = 'zarf2|' + z0.etiket + '|' + envelopeDigest(z0.zarf);
  check('an unstamped message is rejected ("stamp")', (await post(u(P) + '/envelope', z0)).hata === 'stamp');
  const zMailStamp = findStamp('mail2|' + z0.etiket + '|' + envelopeDigest(z0.zarf), MAIL_BITS);
  if (!stampOk(ztext, zMailStamp, MESSAGE_BITS)) check('a message with a mail stamp (other prefix) is rejected', (await post(u(P) + '/envelope', { ...z0, damga: zMailStamp })).hata === 'stamp');
  check('control: the same message with the right stamp is accepted', (await post(u(P) + '/envelope', { ...z0, damga: findStamp(ztext, MESSAGE_BITS) })).tamam === true);
  check('the stamp of a message fits no other envelope with the same content', (await post(u(P) + '/envelope', { ...z0, zarf: { ...z0.zarf, iv: hex(12) }, damga: findStamp(ztext, MESSAGE_BITS) })).hata === 'stamp' && ((await get(u(P) + '/envelope/' + z0.etiket)) || []).length === 1);
  // mailbox announcements: a third wallet c
  const C = { acc: wallet(), mb: deriveMailbox(randomBytes(64), 0) };
  const manC = mailboxManifest(C.acc, C.mb.publicKey, 1), kutuText = (m) => 'kutu|' + hash(JSON.stringify(m));
  check('an unstamped mailbox announcement is rejected ("stamp")', (await post(u(P) + '/mailbox-of', { beyan: manC })).hata === 'stamp');
  const otherMan = mailboxManifest(C.acc, C.mb.publicKey, 2), otherStamp = findStamp(kutuText(otherMan), MAILBOX_BITS);
  if (!stampOk(kutuText(manC), otherStamp, MAILBOX_BITS)) check('a mailbox announcement with the stamp of another announcement is rejected', (await post(u(P) + '/mailbox-of', { beyan: manC, damga: otherStamp })).hata === 'stamp');
  let weakK = 0; while (!(stampOk(kutuText(manC), weakK, MAILBOX_BITS - 2) && !stampOk(kutuText(manC), weakK, MAILBOX_BITS))) weakK++;
  check(`a mailbox announcement with a ${MAILBOX_BITS - 2}-bit stamp is rejected`, (await post(u(P) + '/mailbox-of', { beyan: manC, damga: weakK })).hata === 'stamp');
  check('the rejected announcements were not stored', (await getText(u(P) + '/mailbox-of/' + C.acc.address)).code !== 200);
  check('control: with the right stamp the announcement is stored', (await post(u(P) + '/mailbox-of', { beyan: manC, damga: findStamp(kutuText(manC), MAILBOX_BITS) })).tamam === true && (await mbOf(P, C))?.kutu === C.mb.publicKey);

  // ---------------------------------------------------------------- 4. size limits and malformed tags
  console.log('4) size limits');
  const sized = (n) => { const tag = hex(12); return { etiket: tag, zarf: { gecici: other.gecici, iv: hex(12), etiket: hex(16), icerik: 'ab'.repeat(Math.floor(n / 2)) + (n % 2 ? 'a' : '') } }; };
  const big = sized(400000), tooBig = sized(400001);
  const rBig = await post(u(P) + '/mail', { ...big, damga: mailStamp(big.etiket, big.zarf) });
  const rTooBig = await post(u(P) + '/mail', { ...tooBig, damga: mailStamp(tooBig.etiket, tooBig.zarf) });
  check('mail at the limit (400,000 characters of content) is accepted', rBig.tamam === true && ((await get(u(P) + '/mail/' + big.etiket)) || []).length === 1, JSON.stringify(rBig));
  check('mail one character over the limit (400,001) is rejected ("invalid") even with a valid stamp', rTooBig.hata === 'invalid' && ((await get(u(P) + '/mail/' + tooBig.etiket)) || []).length === 0, JSON.stringify(rTooBig));
  const zBig = sized(20000), zTooBig = sized(20001);
  const rzBig = await post(u(P) + '/envelope', { ...zBig, damga: zarfStamp(zBig.etiket, zBig.zarf) });
  const rzTooBig = await post(u(P) + '/envelope', { ...zTooBig, damga: zarfStamp(zTooBig.etiket, zTooBig.zarf) });
  check('a message at the limit (20,000 characters) is accepted, one over (20,001) is rejected ("invalid")', rzBig.tamam === true && rzTooBig.hata === 'invalid', JSON.stringify([rzBig, rzTooBig]));
  const badTags = [hex(12).slice(1), hex(12) + 'a', hex(12).toUpperCase().replace(/^[0-9]/, 'A'), 'g'.repeat(24), ''];
  const rTags = await Promise.all(badTags.map((t) => post(u(P) + '/mail', { etiket: t, zarf: m0.zarf, damga: 0 })));
  const rZTags = await Promise.all(badTags.map((t) => post(u(P) + '/envelope', { etiket: t, zarf: z0.zarf, damga: 0 })));
  check('a tag that is not 24 lower-case hex characters is rejected ("invalid") for mail and messages', rTags.every((r) => r.hata === 'invalid') && rZTags.every((r) => r.hata === 'invalid'), JSON.stringify([...rTags, ...rZTags].map((r) => r.hata)));

  // ---------------------------------------------------------------- 5. replay
  console.log('5) replay of the same envelope');
  const gStamp = mailStamp(tagB, genuine.zarf), mStamp = zarfStamp(genuineMsg.etiket, genuineMsg.zarf);
  const replays = [
    await post(u(P) + '/mail', { etiket: tagB, zarf: genuine.zarf, damga: gStamp }), await post(u(Q) + '/mail', { etiket: tagB, zarf: genuine.zarf, damga: gStamp }),
    await post(u(P) + '/mail', { etiket: tagB, zarf: genuine.zarf, damga: gStamp, kimden: u(Q), zaman: genuine.zaman }),
    await post(u(P) + '/envelope', { etiket: genuineMsg.etiket, zarf: genuineMsg.zarf, damga: mStamp }), await post(u(Q) + '/envelope', { etiket: genuineMsg.etiket, zarf: genuineMsg.zarf, damga: mStamp }),
    await post(u(P) + '/envelope', { etiket: genuineMsg.etiket, zarf: genuineMsg.zarf, damga: mStamp, kimden: u(Q), zaman: Date.now() }),
  ];
  await sleep(2500);
  // copies of the same envelope: all four fields equal (the tampered copies sent earlier share icerik and iv but are other records, #35)
  const same = (x, z) => ['gecici', 'iv', 'etiket', 'icerik'].every((k) => x?.[k] === z?.[k]);
  const countMail = async (port, z) => ((await get(u(port) + '/mail/' + tagB)) || []).filter((x) => same(x.zarf, z)).length;
  const countMsg = async (port) => ((await get(u(port) + '/envelope/' + genuineMsg.etiket)) || []).filter((z) => z.icerik === genuineMsg.zarf.icerik).length;
  const diskMail = (port, z) => jsonLines(join(dirOf(port), 'hizmet.jsonl')).filter((x) => x.t === 'mail' && same(x.zarf, z)).length;
  const diskMsg = (port) => jsonLines(join(dirOf(port), 'zarflar.jsonl')).filter((x) => x.z?.icerik === genuineMsg.zarf.icerik).length;
  check('replays are answered without error (the sender is not told whether it was new)', replays.every((r) => r.tamam === true), JSON.stringify(replays));
  check('the replayed mail is stored once on P and once on Q (memory and disk)', (await countMail(P, genuine.zarf)) === 1 && (await countMail(Q, genuine.zarf)) === 1 && diskMail(P, genuine.zarf) === 1 && diskMail(Q, genuine.zarf) === 1,
    JSON.stringify([await countMail(P, genuine.zarf), await countMail(Q, genuine.zarf), diskMail(P, genuine.zarf), diskMail(Q, genuine.zarf)]));
  check('the replayed message is stored once on P and once on Q (memory and disk)', (await countMsg(P)) === 1 && (await countMsg(Q)) === 1 && diskMsg(P) === 1 && diskMsg(Q) === 1, JSON.stringify([await countMsg(P), await countMsg(Q), diskMsg(P), diskMsg(Q)]));
  const rb3 = rc('b', 'mail-read');
  check('after the replays b still sees the mail once', shownMail(rb3.output).filter((m) => m.subject === SECRET.subject).length === 1, rb3.output.slice(-300));
  // the stamp covers tag and content but not the iv, and the node tells mails apart by the raw iv text: a re-spelled iv
  // (upper case: same bytes, still opens; or an invalid iv) replays the SAME stamped mail without new work
  const reCased = { ...genuine.zarf, iv: genuine.zarf.iv.toUpperCase() }, junkIv = { ...genuine.zarf, iv: genuine.zarf.iv + '00' };
  const rv = [await post(u(P) + '/mail', { etiket: tagB, zarf: reCased, damga: gStamp }), await post(u(P) + '/mail', { etiket: tagB, zarf: junkIv, damga: gStamp })];
  const sameContent = ((await get(u(P) + '/mail/' + tagB)) || []).filter((x) => x.zarf?.icerik === genuine.zarf.icerik && (x.zarf?.iv === reCased.iv || x.zarf?.iv === junkIv.iv)).length;
  const rb4 = rc('b', 'mail-read'), shownTimes = shownMail(rb4.output).filter((m) => m.subject === SECRET.subject).length;
  check('#12 the same stamped mail with a re-spelled iv is not stored again (one stamp, one stored copy)', reCased.iv !== genuine.zarf.iv && sameContent === 0,
    `replies ${JSON.stringify(rv.map((r) => r.tamam ?? r.hata))}; re-spelled copies stored on P: ${sameContent}; b sees the mail ${shownTimes} times`);
  check('#12 b does not see the same mail twice after a re-cased iv replay', rb4.code === 0 && shownTimes === 1, `shown ${shownTimes} times`);

  // ---------------------------------------------------------------- 6. mailbox announcement cannot be replaced (identity of the mailbox)
  console.log('6) mailbox announcement: other signer, older version');
  const current = await get(u(P) + '/mailbox-of/' + A.acc.address), curVersion = JSON.parse(current.govde).surum;
  const attackerMan = (() => { const govde = JSON.stringify({ tur: 'kutu', sahip: A.acc.address, kutu: C.mb.publicKey, surum: curVersion + 1000 }); return { govde, imza: edSign(null, Buffer.from(govde), attacker.privateKey).toString('hex') }; })();
  const rAtt = await post(u(P) + '/mailbox-of', { beyan: attackerMan, damga: findStamp(kutuText(attackerMan), MAILBOX_BITS) });
  check('an announcement for a\'s address signed by someone else is rejected ("not-owner"); a\'s mailbox is unchanged', rAtt.hata === 'not-owner' && (await mbOf(P, A))?.kutu === A.mb.publicKey, JSON.stringify(rAtt));
  const olderA = mailboxManifest(A.acc, deriveMailbox(seed(words.a), 5).publicKey, 1);
  const rOld = await post(u(P) + '/mailbox-of', { beyan: olderA, damga: findStamp(kutuText(olderA), MAILBOX_BITS) });
  check('an older version of a\'s own announcement does not replace the newer one (answered "ok" without storing)', rOld.tamam === true && (await mbOf(P, A))?.kutu === A.mb.publicKey && (await mbOf(Q, A))?.kutu === A.mb.publicKey, JSON.stringify(rOld));

  // ---------------------------------------------------------------- 7. no plaintext anywhere on the nodes
  console.log('7) plaintext search: disks, logs, served JSON');
  await sleep(2500);           // let the last broadcasts land on Q
  const plain = [SECRET.subject, SECRET.body, SECRET.message, SECRET.replySubject, SECRET.replyBody, FORGED, WRONG.mail, WRONG.misfiled, WRONG.msg];
  const marked = { iv: hex(12), icerik: Buffer.from('privacy-sentinel').toString('hex') }, sentinel = await post(u(P) + '/mail', { etiket: tagB, zarf: marked, damga: mailStamp(tagB, marked) });
  await sleep(1500);
  const diskHits = [];
  let fileCount = 0, sentinelSeen = false;
  for (const port of [P, Q]) for (const f of filesUnder(dirOf(port))) {
    fileCount++;
    const data = readFileSync(f).toString('latin1');
    if (data.includes(Buffer.from('privacy-sentinel').toString('hex'))) sentinelSeen = true;
    for (const n of leaks(data, plain)) diskHits.push(f.slice(temp.length) + ': ' + n);
  }
  check(`the search can see stored records (a sentinel mail's hex content was found on disk; ${fileCount} files searched)`, sentinel.tamam === true && sentinelSeen);
  check('no subject, body or message text (UTF-8, hex or base64) in any file of either node', diskHits.length === 0, diskHits.slice(0, 5).join(' | '));
  const logText = [P, Q].map((p) => { try { return readFileSync(logs.get(p), 'utf8'); } catch { return ''; } }).join('\n');
  check(`no plaintext in the node logs (${logText.length} bytes of log)`, leaks(logText, plain).length === 0, leaks(logText, plain).join(','));
  const bodies = [];
  for (const port of [P, Q]) {
    const paths = ['/mail/' + tagA, '/mail/' + tagB, ...msgTagsB.map((t) => '/envelope/' + t), '/mail-summary', '/mail-summary?bucket=1', '/mailboxes', '/mailboxes-stamped', '/status', '/metrics', '/metrics.json', '/pending', '/peers', '/sites',
      '/mailbox-of/' + A.acc.address, '/mailbox-of/' + B.acc.address];
    for (const kind of ['mail', 'zarf']) {
      const ids = [];
      for (let bucket = 0; bucket < 16; bucket++) { const l = await get(u(port) + `/mail-ids?kind=${kind}&bucket=${bucket.toString(16)}`); paths.push(`/mail-ids?kind=${kind}&bucket=${bucket.toString(16)}`); ids.push(...(l || [])); }
      for (let i = 0; i < ids.length; i += 40) paths.push(`/mail-fetch?kind=${kind}&k=${ids.slice(i, i + 40).join(',')}`);
    }
    for (const p of paths) bodies.push({ port, path: p, ...(await getText(u(port) + p)) });
  }
  const fetched = bodies.filter((b) => b.path.startsWith('/mail-fetch'));
  check('the reconciliation bodies peers fetch (/mail-fetch) were read and carry the stored records', fetched.length >= 4 && fetched.some((b) => b.text.includes(genuine.zarf.icerik)) && fetched.some((b) => b.text.includes(genuineMsg.zarf.icerik)), `${fetched.length} bodies`);
  const bodyHits = bodies.flatMap((b) => leaks(b.text, plain).map((n) => `${b.port}${b.path.slice(0, 40)}: ${n}`));
  check(`no plaintext in any JSON body the nodes serve (${bodies.length} bodies: mail, envelope, summary, ids, fetch, mailboxes, status ...)`, bodyHits.length === 0, bodyHits.slice(0, 5).join(' | '));
  // addresses: the node stores and serves the envelope only; the sender and the recipient address are inside, encrypted
  const addressForms = [A.acc.address, B.acc.address, A.jj, B.jj, A.acc.address.slice(24), B.acc.address.slice(24)];
  const mailBodies = bodies.filter((b) => /^\/(mail\/|envelope\/|mail-fetch)/.test(b.path));
  const storedRecords = [P, Q].flatMap((port) => [...jsonLines(join(dirOf(port), 'hizmet.jsonl')).filter((x) => x.t === 'mail'), ...jsonLines(join(dirOf(port), 'zarflar.jsonl'))].map((x) => JSON.stringify(x)));
  const addrHits = [...mailBodies.map((b) => b.text), ...storedRecords].filter((t) => addressForms.some((a) => t.includes(a) || t.includes(Buffer.from(a).toString('hex'))));
  check(`no sender or recipient address in the stored or served mail and message records (${mailBodies.length} bodies, ${storedRecords.length} records)`, addrHits.length === 0 && storedRecords.length >= 4, addrHits[0]?.slice(0, 200));

  // ---------------------------------------------------------------- 8. per-mailbox limit (F222) on a separate chain without fees (no stamps: 501 mails stay cheap)
  console.log('8) 500 mails per mailbox tag');
  for (const p of [P, Q]) { processes.get(p)?.kill(); processes.delete(p); }
  start(R, ['--block-time', '1']);
  check('node R (no fees) started', (await ready(R)) >= 0);
  const fullTag = hex(12), fullMails = Array.from({ length: 501 }, (_, i) => ({ etiket: fullTag, zarf: { iv: hex(12), icerik: hex(20) + i.toString(16).padStart(4, '0') } }));
  const fullReplies = [];
  for (let i = 0; i < 500; i += 50) fullReplies.push(...(await Promise.all(fullMails.slice(i, i + 50).map((m) => post(u(R) + '/mail', m)))));
  const r501 = await post(u(R) + '/mail', fullMails[500]);
  check('a mailbox tag takes 500 mails; the 501st is rejected ("mailbox-full")', fullReplies.filter((r) => r.tamam === true).length === 500 && r501.hata === 'mailbox-full' && ((await get(u(R) + '/mail/' + fullTag)) || []).length === 500,
    `accepted ${fullReplies.filter((r) => r.tamam === true).length}, 501st ${JSON.stringify(r501)}`);
  check('another mailbox tag is not affected by a full one', (await post(u(R) + '/mail', { etiket: hex(12), zarf: { iv: hex(12), icerik: hex(20) } })).tamam === true);
} catch (e) {
  failed++; console.log('  FAIL   the suite stopped: ' + (e?.stack || e));
} finally {
  for (const p of processes.values()) p.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed${defects ? `, ${defects} known defect(s)` : ''}`);
process.exit(failed ? 1 : 0);

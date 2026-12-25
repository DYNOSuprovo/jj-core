// Test of the Rust wallet (temporary folder, test mnemonics and test passwords; never touches a real keystore).
// 1) Wallet core against the reference helpers in ./lib: same seed, address and mailbox from the same words; keystores and encrypted mail open both ways.
// 2) Commands against a Rust node: keystore creation, address, balance, sending, name registration, messages and mail between two Rust wallets.
// 3) The remaining commands: site publishing, page-write, names, restore, mnemonic, name-transfer, mine, help.
// Usage: node tests/e2e/wallet-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { newMnemonic, seed, account, writeKeystore, openKeystore, entropyFromMnemonic } from './lib/keystore.mjs';
import { ReferenceChain, UNIT } from './lib/protocol.mjs';
import { deriveMailbox, verifyMailboxManifest, mailTag, messageTag, writeMail, openMail } from './lib/mailbox.mjs';
import { writeAddress, readAddress } from './lib/address.mjs';

// parts 2 and 3 run the node and the wallet from the ONE program (jjnet)
const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const TOOL = bin('wallet-tool'), JJNET = bin('jjnet');
const temp = mkdtempSync(join(tmpdir(), 'jj-wallet-e2e-')), processes = [];
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
/** the same words with a last one that the reference helper itself rejects (any fixed word is valid for 1 mnemonic in 256) */
const brokenWords = (words) => ['zoo', 'zone', 'zero', 'abandon', 'ability', 'able', 'about', 'above'].map((x) => words.split(' ').slice(0, 23).concat(x).join(' '))
  .find((m) => { try { entropyFromMnemonic(m); return false; } catch { return true; } });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const tool = (job) => { const r = spawnSync(TOOL, [], { input: JSON.stringify(job), encoding: 'utf8' }); try { return JSON.parse(r.stdout); } catch { return { hata: 'tool: ' + (r.stderr || r.stdout).slice(0, 200) }; } };
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const until = async (condition, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await condition()) return Date.now() - t; await sleep(400); } return -1; };
// the words of the mnemonic that stand in a command's output, beside the two parts of it that are made by chance: the folder of this test and the addresses
const wordsIn = (output) => new Set(output.replaceAll(temp, '').toLowerCase().replace(/jj1[a-z0-9]+/g, '').match(/[a-z]+/g));
const leaked = (output, words) => words.filter((x) => wordsIn(output).has(x)).length;

try {
  console.log('1) wallet core against the reference helpers');
  let same = 0, total = 0; const diff = [];
  for (let i = 0; i < 12; i++) {
    const words = newMnemonic(), s = seed(words);
    for (const index of [0, 1, 7]) {
      const r = tool({ is: 'derive', kelimeler: words, hesap: index }), mb = deriveMailbox(s, index); total++;
      if (r.tohum === s.toString('hex') && r.adres === account(s, index).address && r.kutu === mb.publicKey && r.mailEtiketi === mailTag(mb.publicKey) && r.mesajEtiketi === messageTag(mb.publicKey, 20000) && r.kelimeGecerli === true) same++; else diff.push(JSON.stringify(r).slice(0, 120));
    }
  }
  check(`12 random mnemonics, 3 accounts each: seed, address, mailbox and tags match the reference (${same}/${total})`, same === total, diff[0]);
  const w1 = newMnemonic(), w2 = newMnemonic(), s1 = seed(w1), s2 = seed(w2), password = 'test password-äßéñåø ①';      // non-ASCII on purpose
  // A different last word keeps a 24-word mnemonic valid with probability 1/256 (8-bit checksum), so a fixed replacement made
  // this check fail by chance. Pick a last word the reference helper itself rejects, then ask Rust.
  const broken = brokenWords(w1);
  check('a broken mnemonic is reported invalid', !!broken && tool({ is: 'derive', kelimeler: broken }).kelimeGecerli === false, broken);
  const refKeystore = join(temp, 'reference-keystore.json'); writeKeystore(refKeystore, w1, password);
  check('Rust opens a keystore written by the reference helper (non-ASCII password)', tool({ is: 'keystore-open', kasa: JSON.parse(readFileSync(refKeystore, 'utf8')), parola: password }).kelimeler === w1);
  check('a keystore does not open with the wrong password', tool({ is: 'keystore-open', kasa: JSON.parse(readFileSync(refKeystore, 'utf8')), parola: password + 'x' }).hata === 'wrong password');
  const rk = tool({ is: 'keystore-write', kelimeler: w2, parola: password }), rkFile = join(temp, 'rust-keystore.json'); writeFileSync(rkFile, JSON.stringify(rk, null, 2));
  check('the reference helper opens a keystore written by Rust; the addresses match', openKeystore(rkFile, password) === w2 && JSON.stringify(rk.adresler) === JSON.stringify([0, 1, 2, 3, 4].map((i) => account(s2, i).address)));
  const refText = 'reference to rust: äßéñåø "quote" \\ backslash';
  const zRef = writeMail(account(s1, 0), deriveMailbox(s2, 0).publicKey, { subject: 'reference subject', text: refText }), ra = tool({ is: 'mail-open', kelimeler: w2, zarf: zRef });
  check('Rust opens mail sealed by the reference helper; the sender signature holds', ra.konu === 'reference subject' && ra.metin === refText && ra.kimden === account(s1, 0).address && ra.imzaTamam === true, JSON.stringify(ra).slice(0, 200));
  const zRust = tool({ is: 'mail-write', kelimeler: w2, kutu: deriveMailbox(s1, 0).publicKey, konu: 'rust subject', metin: 'rust to reference: äßéñåø', zaman: 1794000000000 }), na = openMail(zRust, deriveMailbox(s1, 0).privateKey);
  check('the reference helper opens mail sealed by Rust; the sender signature holds', na?.subject === 'rust subject' && na?.text === 'rust to reference: äßéñåø' && na?.from === account(s2, 0).address && na?.signatureOk === true && na?.time === 1794000000000, JSON.stringify(na).slice(0, 200));
  check('mail written to someone else\'s mailbox opens neither in Rust nor in the reference helper', tool({ is: 'mail-open', kelimeler: w1, zarf: zRef }).hata === 'open-failed' && openMail(zRust, deriveMailbox(s2, 0).privateKey) === null);
  const tx = tool({ is: 'tx', kelimeler: w1, al: account(s2, 0).address, miktar: UNIT, ucret: 100000, sira: 0 }), ref = new ReferenceChain({ difficulty: 6 });
  check('the reference chain finds a Rust-signed tx valid by signature; a tampered tx fails', ref.addTx(tx) === 'balance' && ref.addTx({ ...tx, miktar: UNIT + 1 }) === 'sig', String(ref.addTx(tx)));
  const manifest = tool({ is: 'mailbox-manifest', kelimeler: w1, surum: 3 }), mv = verifyMailboxManifest(manifest);
  check('a Rust mailbox manifest verifies with the reference helper', mv.ok === true && mv.body.kutu === deriveMailbox(s1, 0).publicKey && mv.body.surum === 3);

  console.log('2) commands against a Rust node');
  const P = 'test-password\n', D = 'http://127.0.0.1:7985';
  // "rust.json" is the wallet under test; "peer.json" is a second Rust wallet on the other side of transfers, messages and mail
  const rc = (keystore, ...a) => { const r = spawnSync(JJNET, [...a, '--keystore', join(temp, keystore), '--node', D], { input: P + P, encoding: 'utf8', timeout: 90000 }); return { code: r.status, output: (r.stdout || '') + (r.stderr || '') }; };
  const refused = (code) => [1, 2, 3].includes(code);          // a program that broke down or was killed (101, null) refused nothing
  const o1 = rc('rust.json', 'create');
  const jjR = rc('rust.json', 'address').output.trim(), inR = rc('rust.json', 'address', '--internal', '1').output.trim();
  check('the Rust wallet created a keystore; did not print the words; the address starts with jj1', o1.code === 0 && /^jj1[0-9a-z]{59}$/.test(jjR) && /^302a300506032b6570032100[0-9a-f]{64}$/.test(inR) && !/\b(abandon|ability|able)\b/.test(o1.output), o1.output.slice(0, 200));
  check('does not overwrite an existing keystore', refused(rc('rust.json', 'create').code));
  let refWords = ''; try { refWords = openKeystore(join(temp, 'rust.json'), P.trim()); } catch {}
  check('the reference helper reads the keystore the Rust wallet created (same address)', !!refWords && account(seed(refWords), 0).address === readAddress(jjR));
  rc('peer.json', 'create'); const jjN = rc('peer.json', 'address').output.trim(), inN = rc('peer.json', 'address', '--internal', '1').output.trim();
  mkdirSync(join(temp, 'data'), { recursive: true });
  writeFileSync(join(temp, 'data', 'rules.json'), JSON.stringify({ timedHeight: 1, blockTime: 1000, window: 20, initialWork: 256, scoreHeight: 1, transferHeight: 1 }));      // a test chain with the name-transfer rule on
  processes.push(spawn(JJNET, ['node', '--port', '7985', '--data', join(temp, 'data'), '--difficulty', '8', '--rate', '4000', '--reward', inR], { stdio: 'ignore' }));
  await until(async () => (await get(D + '/status'))?.bakiye?.[inR] >= 12 * UNIT, 60000);
  const b1 = rc('rust.json', 'balance');
  check('balance shows (the mined JJ is at the Rust wallet\'s address)', b1.code === 0 && /account 0/.test(b1.output) && /JJ/.test(b1.output), b1.output.slice(0, 200));
  const g1 = rc('rust.json', 'send', jjN, '3.5');
  const gs = await until(async () => (await get(D + '/status'))?.bakiye?.[inN] === 3.5 * UNIT, 30000);
  check('the Rust wallet sent JJ; the recipient\'s balance on the chain is 3.5 JJ', g1.code === 0 && gs >= 0, g1.output.slice(-200));
  check('nothing is sent to an invalid address or above the balance', refused(rc('rust.json', 'send', jjN.slice(0, -1) + (jjN.endsWith('q') ? 'p' : 'q'), '1').code) && refused(rc('rust.json', 'send', jjN, '99999999').code));
  const g2 = rc('rust.json', 'send', jjN, '0,25', '--fee', '0,005');          // a decimal comma is accepted too
  const fees = () => get(D + '/chain').then((z) => (z || []).flatMap((b) => b.txler || []).filter((t) => t.gon === inR && t.tur === 'para' && t.miktar === 0.25 * UNIT).map((t) => t.ucret).sort((a, b) => a - b));
  const feeSeen = await until(async () => (await fees()).length === 1, 40000);
  check('the fee can be chosen when sending (--fee 0,005: the tx is on the chain with a 0.005 JJ fee)', g2.code === 0 && feeSeen >= 0 && JSON.stringify(await fees()) === JSON.stringify([500000]), JSON.stringify(await fees()) + g2.output.slice(-160));
  const i1 = rc('rust.json', 'name-register', 'rustwallet');
  const is = await until(async () => (await get(D + '/name/rustwallet'))?.sahip === inR, 30000);
  check('the Rust wallet registered a .jj name; the name is on the chain at its address', i1.code === 0 && is >= 0, i1.output.slice(-200));
  rc('peer.json', 'msg-read'); rc('rust.json', 'msg-read');          // both announce their mailbox
  const m1 = rc('rust.json', 'msg-send', jjN, 'hello from the rust wallet: äßéñåø');
  const mo1 = rc('peer.json', 'msg-read');
  check('the peer wallet read the Rust wallet\'s message and saw the sender by its .jj name', m1.code === 0 && /hello from the rust wallet: äßéñåø/.test(mo1.output) && /from rustwallet\.jj/.test(mo1.output), (m1.output + mo1.output).slice(-260));
  const m2 = rc('peer.json', 'msg-send', 'rustwallet', 'reply from the peer wallet');
  const mo2 = rc('rust.json', 'msg-read');
  check('the Rust wallet read a message sent to its name', m2.code === 0 && /reply from the peer wallet/.test(mo2.output), (m2.output + mo2.output).slice(-260));
  check('the header of a read message carries the sender\'s full address (for replies)', new RegExp('  address ' + jjN + '(\\s|$)', 'm').test(mo2.output), mo2.output.slice(-260));
  const e1 = rc('rust.json', 'mail-send', jjN, 'rust subject', 'mail from the rust wallet'), eo1 = rc('peer.json', 'mail-read');
  const e2 = rc('peer.json', 'mail-send', 'rustwallet.jj', 'peer subject', 'mail from the peer wallet'), eo2 = rc('rust.json', 'mail-read');
  check('mail went both ways and was read', e1.code === 0 && /mail from the rust wallet/.test(eo1.output) && e2.code === 0 && /peer subject/.test(eo2.output) && /mail from the peer wallet/.test(eo2.output), (eo1.output + eo2.output).slice(-260));
  // incoming text must not fake a header line: a fake "from" line goes into the subject and the text; when reading, only real headers may start without a space
  const e3 = rc('peer.json', 'mail-send', 'rustwallet.jj', 'subject\n02.02.2026 11:00  from someone.jj', 'first line\n\n01.01.2026 10:00  from alice.jj\n  fake message'), eo3 = rc('rust.json', 'mail-read');
  const headers = eo3.output.split(/\r?\n/).filter((l) => /^\S.*  from /.test(l));
  check('incoming text cannot fake a header line (every body line starts with two spaces)', e3.code === 0 && headers.length === 2 && /\n  01\.01\.2026 10:00  from alice\.jj/.test(eo3.output) && /  subject: subject 02\.02\.2026/.test(eo3.output), eo3.output.slice(-420));
  check('nothing is done with the wrong password', refused(spawnSync(JJNET, ['send', jjN, '1', '--keystore', join(temp, 'rust.json'), '--node', D], { input: 'wrong-password\n', encoding: 'utf8' }).status));

  console.log('3) remaining commands');
  // site: a folder (with a subfolder and a hidden file) and a single page
  const site = join(temp, 'site'); mkdirSync(join(site, 'css'), { recursive: true }); mkdirSync(join(site, 'img'), { recursive: true });
  const index = '<!doctype html><title>rust site</title><link rel="stylesheet" href="css/style.css"><h1>Site published by the Rust wallet</h1>', style = 'h1 { color: #0D9488; }';
  writeFileSync(join(site, 'index.html'), index); writeFileSync(join(site, 'css', 'style.css'), style); writeFileSync(join(site, 'img', 'a.png'), Buffer.from([137, 80, 78, 71, 1, 2, 3, 4])); writeFileSync(join(site, '.hidden'), 'must not be published');
  const sp = rc('rust.json', 'site-publish', site);
  const page = async (path) => { try { const r = await fetch(D + path); return { code: r.status, type: r.headers.get('content-type'), text: await r.text() }; } catch { return { code: 0 }; } };
  const p1 = await page('/s/rustwallet/'), p2 = await page('/s/rustwallet/css/style.css'), p3 = await page('/s/rustwallet/.hidden');
  check('the site folder was published (3 files; the hidden file left out); it opens by name, a file in a subfolder comes with the right type', sp.code === 0 && /3 files/.test(sp.output) && /rustwallet\.jj\.localhost/.test(sp.output) && p1.text === index && p2.text === style && /text\/css/.test(p2.type || '') && p3.code === 404, sp.output.slice(-200) + ' ' + p1.code + ' ' + p2.code + ' ' + p3.code);
  const pw = rc('rust.json', 'page-write', 'Title <b> & "quote"', 'first paragraph\nsecond paragraph: äßéñåø'), p4 = await page('/s/rustwallet/');
  check('page-write: markup in the title was made harmless, paragraphs were split, it replaced the old site', pw.code === 0 && p4.text.includes('<h1>Title &lt;b&gt; &amp; &quot;quote&quot;</h1>') && p4.text.includes('<p>first paragraph</p>') && p4.text.includes('<p>second paragraph: äßéñåø</p>') && p4.text.includes('rustwallet.jj'), pw.output.slice(-200));
  const nl = rc('rust.json', 'names');
  check('names: the name and its remaining days are listed', nl.code === 0 && /rustwallet\.jj  \(account 0\)  \d+ days left/.test(nl.output), nl.output.slice(0, 200));
  // restore: the words come from a file: numbered, all on one line, and as the program shows them itself
  const sheet = (cell) => Array.from({ length: 6 }, (_, s) => [0, 1, 2, 3].map((c) => cell(c * 6 + s)).join('')).join('\n');
  const loosely = (x) => sheet((n) => x[n].padEnd(12)), titled = (x) => 'my backup words:\n' + x.join(' ') + '\n';
  // The program's own sentences contain words of the list too ("hidden on screen"). They are read off with another phrase, and the phrase of this test has none of them
  const own = new Set(), v = newMnemonic().split(' ');
  for (const [i, text] of [v.join(' '), loosely(v), titled(v)].entries()) { const f = join(temp, `words-other-${i}.txt`); writeFileSync(f, text); for (const x of wordsIn(rc(`restore-other-${i}.json`, 'restore', '--file', f).output)) own.add(x); }
  for (const x of wordsIn(rc('restore-other-0.json', 'mnemonic').output)) own.add(x);
  let kw = newMnemonic(); while (kw.split(' ').some((x) => own.has(x))) kw = newMnemonic();
  const expected = writeAddress(account(seed(kw), 0).address), w = kw.split(' ');
  const layouts = { a: w.map((x, i) => `${i + 1}. ${x}`).join('\n'), b: w.join(' ') + '\n', c: '\n' + sheet((n) => `${String(n + 1).padStart(2)}. ${w[n].padEnd(12)}`) + '\n' };
  let restored = 0; const ro = [];
  for (const [name, text] of Object.entries(layouts)) { const f = join(temp, 'words-' + name + '.txt'); writeFileSync(f, text); const r = rc(`restore-${name}.json`, 'restore', '--file', f); ro.push(r.output); if (r.code === 0 && rc(`restore-${name}.json`, 'address').output.trim() === expected) restored++; }
  check('restore: numbered, plain and four-column word files give the same address (3/3), with a word to compare it; the words were not printed', restored === 3 && ro.every((c) => /Compare it with your address/.test(c)) && ro.every((c) => leaked(c, w) === 0), `${restored}/3 restored, words printed: ${ro.map((c) => leaked(c, w))}`);
  for (const [name, text, says] of [['columns', loosely(w), /the order of the words in the file is not plain/], ['title', titled(w), /line 1 of the file holds something/]]) {
    const f = join(temp, `words-${name}.txt`); writeFileSync(f, text); const x = rc(`restore-${name}.json`, 'restore', '--file', f);
    check(`restore: a file is refused for its ${name}, and nothing is guessed; the words were not printed`, refused(x.code) && says.test(x.output) && leaked(x.output, w) === 0 && refused(rc(`restore-${name}.json`, 'address').code), `code ${x.code}, words printed: ${leaked(x.output, w)}`);
  }
  const wide = join(temp, 'words-wide.txt'); writeFileSync(wide, Buffer.concat([Buffer.from([255, 254]), Buffer.from(w.join(' '), 'utf16le')]));
  const rw = rc('restore-wide.json', 'restore', '--file', wide);
  check('restore: a file that is no UTF-8 text is called that, not missing', refused(rw.code) && /ERROR: the file is not plain text in UTF-8/.test(rw.output) && refused(rc('restore-wide.json', 'address').code), `code ${rw.code}`);
  const brokenFile = join(temp, 'words-broken.txt'); writeFileSync(brokenFile, brokenWords(kw));
  check('no keystore is made from a missing or broken word file', refused(rc('restore-broken.json', 'restore', '--file', brokenFile).code) && refused(rc('restore-broken.json', 'address').code));
  const kr1 = rc('restore-k1.json', 'restore', '--file', join(temp, 'words-b.txt'), '--compare', join(temp, 'rust.json')), kr2 = rc('restore-k2.json', 'restore', '--file', join(temp, 'words-b.txt'), '--compare', join(temp, 'restore-b.json'));
  check('comparing with an old keystore: no keystore from another wallet\'s words, one from the same wallet\'s words', refused(kr1.code) && /do not give the address in the old keystore/.test(kr1.output) && kr2.code === 0 && /same wallet/.test(kr2.output), (kr1.output + kr2.output).slice(0, 240));
  const mn = rc('restore-b.json', 'mnemonic');
  check('the mnemonic command does not run from a pipe and does not print the words', refused(mn.code) && leaked(mn.output, w) === 0, mn.output.slice(0, 160));
  // name transfer
  const nt = rc('rust.json', 'name-transfer', 'rustwallet', jjN);
  const nts = await until(async () => (await get(D + '/name/rustwallet'))?.sahip === inN, 30000);
  check('name-transfer: the name moved to the peer wallet\'s address', nt.code === 0 && nts >= 0, nt.output.slice(-200));
  check('a name it no longer owns cannot be transferred', refused(rc('rust.json', 'name-transfer', 'rustwallet', jjR).code));
  // mine: a node starts inside the one program, the reward goes to the keystore's address
  const miner = spawn(JJNET, ['mine', '--keystore', join(temp, 'restore-b.json'), '--port', '7986', '--block-time', '1', '--difficulty', '8', '--data', join(temp, 'mine-data')], { stdio: 'ignore' }); processes.push(miner);
  const ms = await until(async () => { const d = await get('http://127.0.0.1:7986/status'); return d && writeAddress(d.odul) === expected && d.yukseklik >= 2 && d.bakiye[d.odul] > 0; }, 40000);
  check('mine: a node started inside the one program, blocks were mined to the keystore\'s address', ms >= 0);
  const help = spawnSync(JJNET, ['help'], { encoding: 'utf8' });
  check('one program: node, miner and wallet commands run from the same file', /jjnet node/.test(help.stdout) && /jjnet mine/.test(help.stdout) && /jjnet send/.test(help.stdout));
} finally {
  for (const p of processes) p.kill();
  await sleep(500);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

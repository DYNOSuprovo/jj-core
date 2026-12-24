// WALLET GATEWAY test: a site (a small mail page) asks the wallet for a job; neither the key nor the password ever reaches the site or the node.
// One Rust node (a free port, site gateway 10 higher), temporary folder, test keystores and a test password. Never touches a live network or a real keystore.
// A small "wallet agent" here stands in for the desktop wallet window: it reads pending requests, runs the wallet (jjnet gateway-job) with the test password, leaves the result.
// Usage: node tests/e2e/gateway-test.mjs               runs the checks
//        node tests/e2e/gateway-test.mjs --keep-open   sets up, the agent approves every request by itself, prints the address and stays up
//                                                      (to look at the page in a browser; Ctrl+C to quit)
// The job names (kimlik, mail-oku, mail-gonder, ode, imzala), the request/result JSON keys, the status values (bekliyor, tamam, red, yok),
// the gateway error codes and the paths /.jj/cuzdan, /.jj/imza are a contract with pages already published on the network: they stay as they are.
import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { freePorts, started } from './lib/ports.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const JJNET = join(ROOT, 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const KEEP_OPEN = process.argv.includes('--keep-open'), [PORT] = await freePorts(1), SP = PORT + 10, D = 'http://127.0.0.1:' + PORT, PASSWORD = 'test-password';
// the reason the desktop wallet window sends when the user says no; pages may compare it, so the test agent sends the same word
const REJECTED = 'reddedildi';
const temp = mkdtempSync(join(tmpdir(), 'jj-gateway-test-')), data = join(temp, 'data'), processes = [];
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(8000) }); return { code: r.status, body: await r.json() }; } catch { return { code: 0, body: null }; } };
const until = async (condition, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await condition()) return Date.now() - t; await sleep(300); } return -1; };
const rc = (keystore, ...a) => { const r = spawnSync(JJNET, [...a, '--keystore', join(temp, keystore), '--node', D], { input: PASSWORD + '\n' + PASSWORD + '\n', encoding: 'utf8', timeout: 90000 }); return { code: r.status, output: (r.stdout || '') + (r.stderr || '') }; };
// a request to the site gateway the way a browser makes it: with host and origin headers
const gateway = (method, path, body, host, origin) => new Promise((resolve) => {
  const g = body === undefined ? '' : JSON.stringify(body);
  const r = http.request({ host: '127.0.0.1', port: SP, path, method, headers: { host, ...(origin ? { origin } : {}), 'content-type': 'application/json', 'content-length': Buffer.byteLength(g) } }, (res) => {
    let s = ''; res.on('data', (x) => { s += x; }); res.on('end', () => { let v = null; try { v = JSON.parse(s); } catch {} resolve({ code: res.statusCode, body: v, text: s, type: res.headers['content-type'] }); });
  });
  r.on('error', () => resolve({ code: 0, body: null, text: '' })); r.end(g);
});
const key = () => readFileSync(join(data, 'kapi-anahtari.txt'), 'utf8').trim();      // the node writes the gateway key here (data-dir file name)
const pending = async () => (await post(D + '/wallet-requests', { anahtar: key() })).body || [];
// The window writes the job anew from the fields it showed, as they came: a number stays a number and a field that is missing stays missing (only a mail may have no subject); the wallet takes no others, and a payment only with the fee that was agreed to
const FIELDS = { kimlik: [], 'mail-oku': [], 'mail-gonder': ['kime', 'konu', 'metin'], ode: ['kime', 'miktar'], imzala: ['metin'] };
const job = (is) => JSON.stringify(Object.fromEntries([['is', is.is], ...(FIELDS[is.is] || []).map((f) => [f, is[f] ?? (f === 'konu' ? '' : undefined)])]));
const FEE = '0.001';
// WALLET AGENT (what the desktop wallet window does): takes pending requests; if approved, runs the wallet with the password and leaves the result with the node
async function agent(keystore, { password = PASSWORD, reject = false } = {}) {
  const l = await pending();
  for (const k of l) {
    if (reject) { await post(D + '/wallet-result', { anahtar: key(), no: k.no, red: REJECTED }); continue; }
    const r = spawnSync(JJNET, [], { env: { ...process.env, JJ_INPUT: 'json' }, input: JSON.stringify({ parola: password, kalan: ['gateway-job', job(k.is), k.site], sec: { node: D, ...(k.is.is === 'ode' ? { 'fee-exact': FEE } : {}), keystore: join(temp, keystore) } }), encoding: 'utf8', timeout: 90000 });
    const output = (r.stdout || '') + (r.stderr || ''), error = (output.match(/^ERROR: (.*)$/m) || [])[1];
    let result = null; try { result = JSON.parse((r.stdout || '').trim().split('\n').pop()); } catch {}
    await post(D + '/wallet-result', error || !result ? { anahtar: key(), no: k.no, red: error || 'the wallet did not answer' } : { anahtar: key(), no: k.no, sonuc: result });
  }
  return l;
}
// a small mail page that uses the wallet gateway helper (stands in for a real published mail site)
const MAIL_PAGE = `<!doctype html>
<html lang="en"><meta charset="utf-8"><title>JJ mail</title>
<h1><b>JJ</b> mail</h1>
<p><button id="who">Who am I</button> <button id="read">Read mail</button></p>
<pre id="out"></pre>
<script src="/.jj/cuzdan.js"></script>
<script>
  const show = (v) => { document.getElementById('out').textContent = typeof v === 'string' ? v : JSON.stringify(v, null, 2); };
  const run = (job) => jj.istek(job).then(show, (e) => show('error: ' + e.message));
  document.getElementById('who').onclick = () => run({ is: 'kimlik' });
  document.getElementById('read').onclick = () => run({ is: 'mail-oku' });
</script>
</html>
`;

try {
  // ---- setup: two keystores (Alice: owner and user of the site; Bob: receives mail), one node, a published mail site
  rc('alice.json', 'create'); rc('bob.json', 'create');
  const jjA = rc('alice.json', 'address').output.trim(), inA = rc('alice.json', 'address', '--internal', '1').output.trim(), jjB = rc('bob.json', 'address').output.trim();
  mkdirSync(data, { recursive: true });
  writeFileSync(join(data, 'rules.json'), JSON.stringify({ timedHeight: 1, blockTime: 1000, window: 20, initialWork: 256, scoreHeight: 1, transferHeight: 1 }));
  processes.push(spawn(JJNET, ['node', '--port', String(PORT), '--data', data, '--difficulty', '8', '--rate', '4000', '--reward', inA, '--gateway-wait', KEEP_OPEN ? '120' : '15'], { stdio: 'ignore' }));
  await started(processes.at(-1), PORT, async () => (await get(D + '/status'))?.bakiye?.[inA] >= 12e8, 60000);
  const siteDir = join(temp, 'mail-site'); mkdirSync(siteDir, { recursive: true }); writeFileSync(join(siteDir, 'index.html'), MAIL_PAGE);
  const published = rc('alice.json', 'site-publish', siteDir);
  rc('alice.json', 'mailbox-open'); rc('bob.json', 'mailbox-open');
  const HOST = `${jjA}.localhost:${SP}`, ORIGIN = 'http://' + HOST, ask = (job) => gateway('POST', '/.jj/cuzdan', job, HOST, ORIGIN), poll = (no, host = HOST) => gateway('GET', '/.jj/cuzdan/' + no, undefined, host);
  const finished = async (no) => { let s = null; await until(async () => { s = (await poll(no)).body; return s?.durum !== 'bekliyor'; }, 30000); return s; };
  const inB = rc('bob.json', 'address', '--internal', '1').output.trim(), balance = async (address) => (await get(D + '/status'))?.bakiye?.[address] ?? 0;
  const verify = async (g, host = HOST) => (await gateway('POST', '/.jj/imza', g, host, 'http://' + host)).body;

  if (KEEP_OPEN) {
    rc('bob.json', 'mail-send', jjA, 'Welcome', 'This mail is stored on the JJ network, encrypted. The page can open it only after the wallet window takes your password.');
    console.log(`site is live: ${published.output.trim().split('\n').pop()}\nADDRESS ${ORIGIN}/\nBob's address (to write mail to): ${jjB}\nthe agent approves every request by itself; Ctrl+C to quit`);
    for (;;) { await agent('alice.json'); await sleep(500); }
  }

  console.log('page and gateway');
  const page = await gateway('GET', '/', undefined, HOST), js = await gateway('GET', '/.jj/cuzdan.js', undefined, HOST);
  check('the mail site was published; it opens at its own address on the gateway and loads the wallet helper', published.code === 0 && page.code === 200 && /JJ<\/b> mail/.test(page.text) && /\/\.jj\/cuzdan\.js/.test(page.text), published.output.slice(-200));
  check('the gateway helper (/.jj/cuzdan.js) is served', js.code === 200 && /window\.jj/.test(js.text) && /javascript/.test(js.type || ''));

  console.log('identity');
  const k1 = await ask({ is: 'kimlik' });
  const waiting = (await post(D + '/wallet-requests', { anahtar: key() })).body;
  check('the site left a request; the wallet side sees it with the site\'s name and owner', k1.code === 200 && /^[0-9a-f]{32}$/.test(k1.body?.no || '') && waiting?.length === 1 && waiting[0].site === jjA && waiting[0].sahip === inA && waiting[0].is.is === 'kimlik', JSON.stringify(waiting));
  check('the site cannot see a result before the wallet answers (waiting)', (await poll(k1.body.no)).body?.durum === 'bekliyor');
  await agent('alice.json');
  const s1 = await finished(k1.body.no);
  check('once approved the site learned the user\'s address (no password needed)', s1?.durum === 'tamam' && s1.sonuc.adres === inA && s1.sonuc.jj === jjA, JSON.stringify(s1));

  console.log('mail');
  const g1 = await ask({ is: 'mail-gonder', kime: jjB, konu: 'hello from the gateway', metin: 'this mail was written on the page, the wallet encrypted it: äßéñåø' });
  await agent('alice.json');
  const sg = await finished(g1.body.no), bo = rc('bob.json', 'mail-read');
  check('the site sent mail: the wallet encrypted it and left it on the network; the recipient read it with their own wallet', sg?.durum === 'tamam' && sg.sonuc.tamam === true && /hello from the gateway/.test(bo.output) && /the wallet encrypted it: äßéñåø/.test(bo.output), JSON.stringify(sg) + bo.output.slice(-160));
  rc('bob.json', 'mail-send', jjA, 'reply', 'reply from bob to alice');
  const o1 = await ask({ is: 'mail-oku' });
  await agent('alice.json');
  const so = await finished(o1.body.no), m = so?.sonuc?.mailler?.[0];
  check('the site read the inbox: the wallet opened it, the page got the plain text and the sender', so?.durum === 'tamam' && m?.konu === 'reply' && m?.metin === 'reply from bob to alice' && m?.imzaTamam === true && typeof m?.kimdenAd === 'string' && m?.kimdenJj === jjB && so.sonuc.adres === inA, JSON.stringify(so).slice(0, 300));
  const onNode = JSON.stringify(await get(D + '/status')) + JSON.stringify((await post(D + '/wallet-requests', { anahtar: key() })).body);
  check('the node\'s status holds neither the gateway key nor the password', !onNode.includes(key()) && !onNode.includes(PASSWORD));

  console.log('payment');
  const b0 = await balance(inB), pay = await ask({ is: 'ode', kime: jjB, miktar: '2,5', extra: 'extra field' }), seen = (await pending())[0]?.is;
  check('payment request: the wallet side sees only the recipient and the amount in one normalized form', pay.code === 200 && JSON.stringify(seen) === JSON.stringify({ is: 'ode', kime: jjB, miktar: '2.5' }), JSON.stringify(seen));
  await agent('alice.json');
  const spay = await finished(pay.body.no), went = await until(async () => (await balance(inB)) - b0 === 2.5e8, 20000);
  check('once approved the payment went on the chain: the recipient\'s balance grew by exactly 2.5 JJ', spay?.durum === 'tamam' && spay.sonuc.tamam === true && spay.sonuc.alici === inB && spay.sonuc.aliciJj === jjB && spay.sonuc.miktar === 2.5e8 && went >= 0, JSON.stringify(spay));
  const b1 = await balance(inB), pRej = await ask({ is: 'ode', kime: jjB, miktar: 1 }); await agent('alice.json', { reject: true });
  const spRej = await finished(pRej.body.no), pBad = await ask({ is: 'ode', kime: jjB, miktar: 1 }); await agent('alice.json', { password: 'wrong-password' });
  const spBad = await finished(pBad.body.no); await sleep(2500);
  check('a rejected payment and one with the wrong password did not go out', spRej?.durum === 'red' && spRej.neden === REJECTED && spBad?.durum === 'red' && /password/.test(String(spBad.neden)) && (await balance(inB)) === b1, JSON.stringify([spRej, spBad]));
  const tooMuch = await ask({ is: 'ode', kime: jjB, miktar: Math.floor((await balance(inA)) / 1e8) + 1000 }); await agent('alice.json');
  const sTooMuch = await finished(tooMuch.body.no), nobody = await ask({ is: 'ode', kime: 'no-such-person', miktar: 1 }); await agent('alice.json');
  check('a payment above the balance and one to a recipient that does not exist: rejected with the reason', sTooMuch?.durum === 'red' && /balance/.test(String(sTooMuch.neden)) && (await finished(nobody.body.no))?.durum === 'red', JSON.stringify(sTooMuch));
  const broken = [{ is: 'ode', kime: jjB, miktar: 0 }, { is: 'ode', kime: jjB, miktar: -3 }, { is: 'ode', kime: jjB, miktar: '1.123456789' }, { is: 'ode', kime: jjB, miktar: 'five' }, { is: 'ode', kime: jjB, miktar: '1e3' }, { is: 'ode', kime: '', miktar: 1 }, { is: 'ode', kime: jjB }, { is: 'ode', kime: 'x'.repeat(101), miktar: 1 }, { is: 'ode', kime: jjB, miktar: '99999999999999999999' }];
  let brokenRejected = 0; for (const b of broken) if ((await ask(b)).body?.hata === 'odeme') brokenRejected++;
  check('broken payment requests (zero, negative, too many decimals, text, no recipient, overflowing number) are turned away at the gateway', brokenRejected === broken.length && (await pending()).length === 0, `${brokenRejected}/${broken.length}`);

  console.log('signature');
  const sig = await ask({ is: 'imzala', metin: 'login code: 4f9a äßéñåø' }); await agent('alice.json');
  const ssig = await finished(sig.body.no), i1 = ssig?.sonuc || {}, OTHER2 = `${jjB}.localhost:${SP}`;
  const d1 = await verify({ adres: i1.adres, metin: i1.metin, imza: i1.imza });
  check('the site had a text signed; the node confirmed the signature belongs to this account and this site', ssig?.durum === 'tamam' && i1.adres === inA && i1.jj === jjA && i1.site === jjA && /^[0-9a-f]{128}$/.test(i1.imza || '') && d1?.gecerli === true, JSON.stringify(ssig) + JSON.stringify(d1));
  const d2 = await verify({ adres: i1.adres, metin: i1.metin + '.', imza: i1.imza }), d3 = await verify({ adres: inB, metin: i1.metin, imza: i1.imza }), d4 = await verify({ adres: i1.adres, metin: i1.metin, imza: i1.imza }, OTHER2), d5 = await verify({ adres: i1.adres, metin: i1.metin, imza: i1.imza, site: i1.site }, OTHER2), d6 = await verify({});
  check('the signature is invalid for a changed text, another account or another site; with the site name given it verifies from another site too', d2?.gecerli === false && d3?.gecerli === false && d4?.gecerli === false && d5?.gecerli === true && d6?.gecerli === false, JSON.stringify([d2, d3, d4, d5, d6]));
  const seq = (await get(`${D}/seq/${inA}`))?.sira, tx = { tur: 'para', gon: inA, al: inB, miktar: 5e8, ucret: 0, sira: seq }, b2 = await balance(inB);
  const st = await ask({ is: 'imzala', metin: JSON.stringify(tx) }); await agent('alice.json');
  const sst = await finished(st.body.no), fakeTx = await post(D + '/tx', { tx: { ...tx, imza: sst?.sonuc?.imza } }); await sleep(2500);
  check('a site cannot get a transfer signed through the sign job (the node does not take that signature as a tx; no money moves)', sst?.durum === 'tamam' && fakeTx.body && fakeTx.body.sonuc != null && (await balance(inB)) === b2, JSON.stringify(fakeTx.body));
  check('an empty or too long text cannot be signed', (await ask({ is: 'imzala' })).body?.hata === 'imza-metni' && (await ask({ is: 'imzala', metin: '  ' })).body?.hata === 'imza-metni' && (await ask({ is: 'imzala', metin: 'x'.repeat(2001) })).body?.hata === 'imza-metni' && (await pending()).length === 0);

  console.log('rejections and error paths');
  const y1 = await ask({ is: 'mail-oku' }); await agent('alice.json', { password: 'wrong-password' });
  const sy = await finished(y1.body.no);
  check('with the wrong password nothing was done, the site got the reason', sy?.durum === 'red' && /password/.test(String(sy.neden)), JSON.stringify(sy));
  const r1 = await ask({ is: 'mail-gonder', kime: jjB, konu: 'must-not-arrive', metin: 'will be rejected' }); await agent('alice.json', { reject: true });
  const sr = await finished(r1.body.no);
  check('when the user rejects, the mail does not go out', sr?.durum === 'red' && sr.neden === REJECTED && !/must-not-arrive/.test(rc('bob.json', 'mail-read').output));
  const a1 = await ask({ is: 'mail-gonder', kime: 'no-such-person', konu: 'x', metin: 'y' }); await agent('alice.json');
  check('sending to a recipient that does not exist: rejected with the reason', (await finished(a1.body.no))?.durum === 'red');
  check('a job not on the list and a broken request are not accepted', (await ask({ is: 'send', kime: jjB, miktar: 5 })).body?.hata === 'is' && (await ask({ is: 'mnemonic' })).body?.hata === 'is' && (await ask({})).body?.hata === 'is');

  console.log('security');
  const OTHER = `${jjB}.localhost:${SP}`;
  const c1 = await gateway('POST', '/.jj/cuzdan', { is: 'kimlik' }, HOST, 'http://' + OTHER), c2 = await gateway('POST', '/.jj/cuzdan', { is: 'kimlik' }, HOST);
  check('another site\'s page cannot leave a request in this site\'s name (wrong or missing origin)', c1.code === 403 && c1.body?.hata === 'kaynak' && c2.code === 403 && ((await post(D + '/wallet-requests', { anahtar: key() })).body).length === 0, JSON.stringify(c1.body));
  const p1 = await ask({ is: 'mail-oku' });
  check('another site cannot ask for the result of this site\'s request', (await poll(p1.body.no, OTHER)).code === 404 && (await poll(p1.body.no)).body?.durum === 'bekliyor');
  const w403 = (await post(D + '/wallet-requests', { anahtar: 'wrong' })).code, w0 = (await post(D + '/wallet-requests', {})).code;
  check('the key is not taken from an address', (await fetch(`${D}/wallet-requests?key=${key()}`).then((r) => r.status).catch(() => 0)) === 404 && (await post(`${D}/wallet-requests?key=${key()}`, {})).code === 403);
  const fake = await post(D + '/wallet-result', { anahtar: 'wrong', no: p1.body.no, sonuc: { mailler: [{ konu: 'fake' }] } });
  check('without the key or with a wrong key requests cannot be read and no fake result can be left', w403 === 403 && w0 === 403 && fake.code === 403 && (await poll(p1.body.no)).body?.durum === 'bekliyor');
  await ask({ is: 'kimlik' }); await ask({ is: 'kimlik' });
  check('a site can keep at most three requests waiting', (await ask({ is: 'kimlik' })).body?.hata === 'cok-istek');
  const bare = await gateway('POST', '/.jj/cuzdan', { is: 'kimlik' }, `127.0.0.1:${SP}`, `http://127.0.0.1:${SP}`);
  check('no request can be left from an address without a site name (the bare gateway)', bare.code === 404, JSON.stringify(bare.body));
  console.log('         (waiting for the unanswered request to time out, 16 s)');
  await sleep(16500);
  const zs = (await poll(p1.body.no)).body;
  check('an unanswered request counts as rejected once it times out; room opens for a new request', zs?.durum === 'red' && zs.neden === 'zaman-asimi' && (await ask({ is: 'kimlik' })).code === 200, JSON.stringify(zs));
} finally {
  for (const p of processes) p.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

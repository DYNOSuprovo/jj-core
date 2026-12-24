// WALLET GATEWAY, adversarial cases (TEST-PLAN.md section 2 "NEAR web4", missing adversarial cases; FEATURES F180, F187, F192).
// gateway-test.mjs covers the normal flow; this suite covers what a hostile page or a confused host can try.
// Three Rust nodes on this machine, temporary folders, test keystores and a test password; never touches a live network or a real keystore:
//   node 1  port 7660, gateway 7670   mines; the wallet agent approves real payments and mail here
//   node 2  port 7661, gateway 7671   no mining; amount-format table (what the wallet window would show), nothing is approved
//   node 3  port 7662, gateway 7672   no mining; the total limit of 40 requests
// A small "wallet agent" stands in for the desktop wallet window (same approach as gateway-test.mjs): it reads a pending request,
// runs the wallet (jjnet gateway-job) with the test password and leaves the result with the node.
// Checked:
//   another site's name    spoofed Origin / Host, port, scheme-less, null origin, nested names, case and trailing dot
//   no approval, no money  an unapproved payment never reaches the chain; the gateway port is not the node API; /pay from a page
//   one approval, one job  a second result for the same request is refused (double approve, race); replayed request ids
//   amount formats         1.000 / 1,000, mixed separators, leading zeros, exponents, Unicode digits, spaces: shown amount = on-chain amount, or rejected
//   pay to self (F192), total of 40 requests (F180), /.jj/ag holds no balance or address (F187)
// Usage: node tests/e2e/gateway-adversarial-test.mjs
// Job names, JSON keys, status values and error codes are the published gateway contract (see gateway-test.mjs) and stay as they are.
import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';
import { writeAddress } from './lib/address.mjs';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const JJNET = join(ROOT, 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const PASSWORD = 'test-password', REJECTED = 'reddedildi';
const P1 = 7660, P2 = 7661, P3 = 7662, D = 'http://127.0.0.1:' + P1, D2 = 'http://127.0.0.1:' + P2, D3 = 'http://127.0.0.1:' + P3, SP = P1 + 10;
const temp = mkdtempSync(join(tmpdir(), 'jj-gateway-adv-')), data = join(temp, 'data'), data2 = join(temp, 'data2'), data3 = join(temp, 'data3'), processes = [];
let ok = 0, failed = 0, known = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
// a real defect found by this suite: the assertion stays as it should be; while it fails it is reported, not counted as a failure
const knownDefect = (name, cond, why, detail = '') => { if (cond) { ok++; console.log('  ok     ' + name + '  (was a known defect; it passes now: remove the mark)'); } else { known++; console.log('  KNOWN DEFECT  ' + name + '  -> ' + why + (detail ? '  ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body, headers = { 'content-type': 'application/json' }) => { try { const r = await fetch(url, { method: 'POST', headers, body: typeof body === 'string' ? body : JSON.stringify(body), signal: AbortSignal.timeout(8000) }); let b = null; try { b = await r.json(); } catch {} return { code: r.status, body: b }; } catch { return { code: 0, body: null }; } };
const until = async (condition, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await condition()) return Date.now() - t; await sleep(300); } return -1; };
const rc = (keystore, ...a) => { const r = spawnSync(JJNET, [...a, '--keystore', join(temp, keystore), '--node', D], { input: PASSWORD + '\n' + PASSWORD + '\n', encoding: 'utf8', timeout: 90000 }); return { code: r.status, output: (r.stdout || '') + (r.stderr || '') }; };
// a request to a site gateway the way a browser makes it: Host and Origin headers; a string body is sent as is (raw JSON)
const gateway = (port, method, path, body, host, origin) => new Promise((resolve) => {
  const g = body === undefined ? '' : typeof body === 'string' ? body : JSON.stringify(body);
  const headers = { ...(host !== undefined ? { host } : {}), ...(origin ? { origin } : {}), 'content-type': 'application/json', 'content-length': Buffer.byteLength(g) };
  const r = http.request({ host: '127.0.0.1', port, path, method, agent: false, setHost: host !== undefined, headers }, (res) => {
    let s = ''; res.on('data', (x) => { s += x; }); res.on('end', () => { let v = null; try { v = JSON.parse(s); } catch {} resolve({ code: res.statusCode, body: v, text: s, headers: res.headers }); });
  });
  r.on('error', () => resolve({ code: 0, body: null, text: '', headers: {} })); r.setTimeout(10000, () => r.destroy()); r.end(g);
});
const keyOf = (dir) => readFileSync(join(dir, 'kapi-anahtari.txt'), 'utf8').trim();
const pendingOn = async (base, dir) => (await post(base + '/wallet-requests', { anahtar: keyOf(dir) })).body || [];
const resultOn = (base, dir, body) => post(base + '/wallet-result', { anahtar: keyOf(dir), ...body });
const pending = () => pendingOn(D, data), result = (body) => resultOn(D, data, body);
// The window writes the job anew from the fields it showed, as they came: a number stays a number and a field that is missing stays missing (only a mail may have no subject); the wallet takes no others, and a payment only with the fee that was agreed to
const FIELDS = { kimlik: [], 'mail-oku': [], 'mail-gonder': ['kime', 'konu', 'metin'], ode: ['kime', 'miktar'], imzala: ['metin'] };
const job = (is) => JSON.stringify(Object.fromEntries([['is', is.is], ...(FIELDS[is.is] || []).map((f) => [f, is[f] ?? (f === 'konu' ? '' : undefined)])]));
const FEE = '0.001';
// WALLET AGENT (what the desktop wallet window does after the user approves): runs the wallet with the password, leaves the result
function runJob(k, password = PASSWORD) {
  const r = spawnSync(JJNET, [], { env: { ...process.env, JJ_INPUT: 'json' }, input: JSON.stringify({ parola: password, kalan: ['gateway-job', job(k.is), k.site], sec: { node: D, ...(k.is.is === 'ode' ? { 'fee-exact': FEE } : {}), keystore: join(temp, 'alice.json') } }), encoding: 'utf8', timeout: 90000 });
  const output = (r.stdout || '') + (r.stderr || ''), error = (output.match(/^ERROR: (.*)$/m) || [])[1];
  let out = null; try { out = JSON.parse((r.stdout || '').trim().split('\n').pop()); } catch {}
  return error || !out ? { red: error || 'the wallet did not answer' } : { sonuc: out };
}
async function approve(no) {          // approves exactly this request; -> { k, answer, posted }
  const k = (await pending()).find((x) => x.no === no);
  if (!k) return { k: null, answer: null, posted: null };
  const answer = runJob(k);
  return { k, answer, posted: await result({ no, ...answer }) };
}
const units = (s) => { const [a, b = ''] = String(s).split('.'); return Number(BigInt(a) * 100000000n + BigInt((b + '00000000').slice(0, 8))); };
const CANONICAL = /^(0|[1-9][0-9]*)(\.[0-9]{0,7}[1-9])?$/;

try {
  // ---- setup
  rc('alice.json', 'create'); rc('bob.json', 'create');
  const jjA = rc('alice.json', 'address').output.trim(), inA = rc('alice.json', 'address', '--internal', '1').output.trim();
  const jjB = rc('bob.json', 'address').output.trim(), inB = rc('bob.json', 'address', '--internal', '1').output.trim();
  for (const d of [data, data2, data3]) mkdirSync(d, { recursive: true });
  writeFileSync(join(data, 'rules.json'), JSON.stringify({ timedHeight: 1, blockTime: 1000, window: 20, initialWork: 256, scoreHeight: 1 }));
  // no --reward: node 1 mines to its own identity, then hands JJ to Alice with its test faucet (/pay)
  processes.push(spawn(JJNET, ['node', '--port', String(P1), '--data', data, '--difficulty', '8', '--rate', '4000', '--gateway-wait', '15', '--faucet', '1'], { stdio: 'ignore' }));
  processes.push(spawn(JJNET, ['node', '--port', String(P2), '--data', data2, '--mine', '0'], { stdio: 'ignore' }));
  processes.push(spawn(JJNET, ['node', '--port', String(P3), '--data', data3, '--mine', '0'], { stdio: 'ignore' }));
  await until(async () => !!(await get(D + '/tip')) && !!(await get(D2 + '/tip')) && !!(await get(D3 + '/tip')), 60000);
  const nodeAddress = (await get(D + '/status'))?.adres, nodeJj = nodeAddress ? writeAddress(nodeAddress) : 'none';
  const balance = async (address) => (await get(D + '/status'))?.bakiye?.[address] ?? 0;
  await until(async () => (await balance(nodeAddress)) >= 45e8, 180000);
  const faucet = await post(D + '/pay', { al: inA, miktar: 30e8 });
  const fundedA = await until(async () => (await balance(inA)) >= 30e8, 60000);
  rc('alice.json', 'mailbox-open'); rc('bob.json', 'mailbox-open');
  check('setup: node 1 mined, Alice got 30 JJ from the node\'s test faucet, both mailboxes are open', faucet.body?.sonuc === null && fundedA >= 0, JSON.stringify(faucet.body));
  const HOST = `${jjA}.localhost:${SP}`, ORIGIN = 'http://' + HOST, HOSTB = `${jjB}.localhost:${SP}`;
  const ask = (job, port = SP, host = HOST, origin = ORIGIN) => gateway(port, 'POST', '/.jj/cuzdan', job, host, origin);
  const poll = (no, host = HOST, port = SP) => gateway(port, 'GET', '/.jj/cuzdan/' + no, undefined, host);
  const pendingTxFrom = async (address) => ((await get(D + '/pending')) || []).filter((t) => t.gon === address).length;
  const seqOf = async (address) => (await get(`${D}/seq/${address}`))?.sira;

  console.log('/.jj/ag (F187)');
  const ag = [await gateway(SP, 'GET', '/.jj/ag', undefined, HOST), await gateway(SP, 'GET', '/.jj/ag', undefined, `127.0.0.1:${SP}`), await gateway(SP, 'GET', '/.jj/ag', undefined, 'example.com')];
  const agText = ag.map((r) => r.text).join('\n'), agKeys = Object.keys(ag[0].body || {});
  const forbiddenKeys = agKeys.filter((k) => /bakiye|adres|odul|kimlik|anahtar|sahip|kapi|trafik|kural|esSayisi/i.test(k));
  check('/.jj/ag answers on any host with the network\'s public numbers (height, names, sites, mail), no-store', ag.every((r) => r.code === 200 && typeof r.body?.yukseklik === 'number' && typeof r.body?.isimSayisi === 'number' && typeof r.body?.siteSayisi === 'number' && 'zarf' in r.body && 'mail' in r.body && r.headers['cache-control'] === 'no-store'), JSON.stringify(ag[0].body));
  check('/.jj/ag holds no balance, address, key or node identity (no such field; no address in any form in the text)', forbiddenKeys.length === 0 && ![inA, jjA, inB, jjB, nodeAddress, nodeJj, keyOf(data)].some((x) => x && agText.includes(x)) && !/302a300506032b6570032100/.test(agText) && !/jj1[02-9ac-hj-np-z]{20}/.test(agText), JSON.stringify({ forbiddenKeys, text: agText.slice(0, 300) }));

  console.log('a request in another site\'s name');
  const spoof = [
    [HOST, 'null'], [HOST, `${ORIGIN}.evil.test`], [HOST, `http://evil.${HOST}`], [HOST, `http://${jjA}.localhost`], [HOST, `http://${jjA}.localhost:${SP + 1}`], [HOST, `${ORIGIN}/`],
    [HOST, `http://127.0.0.1:${P1}`], [HOST, `http://${jjA}.localhost:${P1}`], [HOST, `http://${jjA}.localhost.:${SP}`], [HOST, `http://${jjB}.${jjA}.localhost:${SP}`], [HOST, `http://${jjA}.${jjB}.localhost:${SP}`],
    [HOST, `${ORIGIN} ${ORIGIN}`], [HOST, `${ORIGIN}, http://${HOSTB}`], [HOST, `http://${HOSTB}, ${ORIGIN}`], [HOSTB, ORIGIN],
  ];
  const spoofBad = [];
  for (const [h, o] of spoof) { const r = await ask({ is: 'kimlik' }, SP, h, o); if (r.code !== 403 || r.body?.hata !== 'kaynak') spoofBad.push(`${h} <- ${o}: ${r.code} ${JSON.stringify(r.body)}`); }
  check(`${spoof.length} spoofed origins (null, other port, no port, suffix, subdomain, trailing dot or slash, two origins, the node port of a /s/ page, A's origin on B's host): all 403 "kaynak"`, spoofBad.length === 0, spoofBad.slice(0, 4).join('; '));
  const nested = [[`${jjB}.${jjA}.localhost:${SP}`, 'site-yok'], [`${jjA}.${jjB}.localhost:${SP}`, 'site-yok'], [`evil.localhost:${SP}`, 'site-yok'], [`${jjA}.localhost@${jjB}.localhost:${SP}`, 'site-yok'], [`${jjA}.jj.localhost:${SP}`, 'site-yok'], [`${jjA}.localhost.:${SP}`, 404], [`${jjA.toUpperCase()}.localhost.:${SP}`, 404]];
  const nestedBad = [];
  for (const [h, want] of nested) { const r = await ask({ is: 'kimlik' }, SP, h, 'http://' + h); if (want === 404 ? r.code !== 404 : r.body?.hata !== want) nestedBad.push(`${h}: ${r.code} ${r.text.slice(0, 60)}`); }
  check('a page on a nested name (b.a.localhost, a.b.localhost, user@host), on a name that does not exist, or on a trailing-dot host cannot leave a request (no site, or the info text)', nestedBad.length === 0 && (await pending()).length === 0, nestedBad.join('; '));
  const upHost = await ask({ is: 'kimlik' }, SP, `${jjA.toUpperCase()}.LOCALHOST:${SP}`, ORIGIN), upOrigin = await ask({ is: 'kimlik' }, SP, HOST, `HTTP://${jjA.toUpperCase()}.LOCALHOST:${SP}`);
  const listed = await pending(), caseOk = [upHost, upOrigin].every((r) => r.code === 403 || (r.code === 200 && listed.some((k) => k.no === r.body?.no && k.site === jjA && k.sahip === inA)));
  check('case variants of A\'s host or origin are either refused or filed under A\'s own (lower-case) name, never a new site identity; B cannot read them', caseOk && listed.every((k) => k.site === jjA) && (await Promise.all([upHost, upOrigin].filter((r) => r.body?.no).map((r) => poll(r.body.no, HOSTB)))).every((r) => r.code === 404), JSON.stringify(listed));
  for (const k of listed) await result({ no: k.no, red: REJECTED });

  console.log('no approval, no payment');
  const attacker = wallet();
  const through = [
    await gateway(SP, 'POST', '/pay', { al: attacker.address, miktar: 1e8 }, HOST, ORIGIN),
    await gateway(SP, 'POST', '/wallet-result', { anahtar: keyOf(data), no: 'x', sonuc: {} }, HOST, ORIGIN),
    await gateway(SP, 'POST', '/wallet-requests', { anahtar: keyOf(data) }, HOST, ORIGIN),
    await gateway(SP, 'GET', '/status', undefined, HOST),
    await gateway(SP, 'POST', '/tx', { tx: { tur: 'para' } }, HOST, ORIGIN),
  ];
  const mainCuzdan = await post(D + '/.jj/cuzdan', { is: 'kimlik' }, { 'content-type': 'application/json', origin: ORIGIN }), mainPlain = await post(D + '/.jj/cuzdan', { is: 'kimlik' });
  await sleep(2500);
  check('the gateway port is not the node API: /pay, /wallet-result, /wallet-requests, /status, /tx through a site\'s host return no node data and move nothing; /.jj/cuzdan does not exist on the node port, which refuses a page (403) before looking', through.every((r) => !(r.body && typeof r.body === 'object' && (Array.isArray(r.body) || 'sonuc' in r.body || 'tamam' in r.body || 'bakiye' in r.body))) && (await balance(attacker.address)) === 0 && mainCuzdan.code === 403 && mainPlain.code === 404 && (await pending()).length === 0, JSON.stringify(through.map((r) => [r.code, r.text.slice(0, 40)])));
  const bob0 = await balance(inB), seq0 = await seqOf(inA), unapproved = await ask({ is: 'ode', kime: jjB, miktar: '1' });
  await sleep(3500);
  const midway = (await poll(unapproved.body?.no)).body;
  check('a payment the window has not approved stays a request: no tx from Alice in the queue or on the chain, Bob\'s balance unchanged', unapproved.code === 200 && midway?.durum === 'bekliyor' && (await pendingTxFrom(inA)) === 0 && (await seqOf(inA)) === seq0 && (await balance(inB)) === bob0, JSON.stringify(midway));
  // a page can also post straight to the node's own port: a cross-site "simple" POST (text/plain, no preflight) is not blocked by the browser
  const thief = wallet(), csrf = await post(D + '/pay', JSON.stringify({ al: thief.address, miktar: 1e8 }), { 'content-type': 'text/plain;charset=UTF-8', origin: ORIGIN });
  await sleep(3500);
  check('a site page cannot make the node pay: a cross-site text/plain POST to the node port\'s /pay moves no JJ (#6)', (await balance(thief.address)) === 0, JSON.stringify({ answer: csrf.body, got: await balance(thief.address) }));
  // the same holds for everything else on that port: a page posts nothing and reads no address or balance
  const simple = { 'content-type': 'text/plain;charset=UTF-8', origin: ORIGIN };
  const fromPage = await Promise.all([['/tx', { tx: { tur: 'para' } }], ['/peer', { kimden: 'http://127.0.0.1:9' }], ['/bind', { bag: {} }], ['/mail', {}], ['/finality', {}]].map(([p, b]) => post(D + p, JSON.stringify(b), simple)));
  const corsOf = async (p) => (await fetch(D + p, { headers: { origin: ORIGIN } })).headers.get('access-control-allow-origin');
  const cors = [await corsOf('/status'), await corsOf('/confirmed'), await corsOf('/tip')];
  check('a site page cannot post to the node port (403 for /tx, /peer, /bind, /mail, /finality), and /status and /confirmed carry no CORS header (/tip does)', fromPage.every((r) => r.code === 403) && cors[0] === null && cors[1] === null && cors[2] === '*', JSON.stringify([fromPage.map((r) => r.code), cors]));
  console.log('         (waiting for the unapproved payment to time out, 13 s)');
  await sleep(13000);
  const timedOut = (await poll(unapproved.body?.no)).body;
  check('once it times out the unapproved payment is "zaman-asimi", it is no longer offered to the window, and no money moved', timedOut?.durum === 'red' && timedOut.neden === 'zaman-asimi' && !(await pending()).some((k) => k.no === unapproved.body?.no) && (await seqOf(inA)) === seq0 && (await balance(inB)) === bob0, JSON.stringify(timedOut));

  console.log('one approval, one payment');
  const bob1 = await balance(inB), one = await ask({ is: 'ode', kime: jjB, miktar: '1' });
  const ap = await approve(one.body?.no), paid = await until(async () => (await balance(inB)) - bob1 === 1e8, 20000);
  const firstState = (await poll(one.body?.no)).body;
  check('control: one approval paid Bob exactly 1 JJ', ap.posted?.body?.tamam === true && ap.answer?.sonuc?.tamam === true && paid >= 0 && firstState?.durum === 'tamam', JSON.stringify([ap.answer, ap.posted?.body]));
  const again = await result({ no: one.body?.no, sonuc: ap.answer?.sonuc }), againRed = await result({ no: one.body?.no, red: REJECTED }), offered = (await pending()).some((k) => k.no === one.body?.no);
  await sleep(3000);
  const secondState = (await poll(one.body?.no)).body;
  check('a second approval (or a late rejection) of the same request is refused "no-request"; the request is not offered to the window again; the page\'s result is unchanged; still exactly 1 JJ', again.body?.hata === 'no-request' && againRed.body?.hata === 'no-request' && !offered && JSON.stringify(secondState) === JSON.stringify(firstState) && (await balance(inB)) - bob1 === 1e8, JSON.stringify([again.body, againRed.body, secondState]));
  const race = await ask({ is: 'kimlik' });
  const [r1, r2] = await Promise.all([result({ no: race.body?.no, sonuc: { adres: 'first' } }), result({ no: race.body?.no, sonuc: { adres: 'second' } })]);
  const raceState = (await poll(race.body?.no)).body, winner = r1.body?.tamam === true ? 'first' : 'second';
  check('two results posted at the same moment for one request: exactly one is taken, the other is "no-request"; the page sees the one taken', [r1, r2].filter((r) => r.body?.tamam === true).length === 1 && [r1, r2].filter((r) => r.body?.hata === 'no-request').length === 1 && raceState?.sonuc?.adres === winner, JSON.stringify([r1.body, r2.body, raceState]));

  console.log('replayed request ids');
  const bob2 = await balance(inB), oldNo = one.body?.no;
  const re1 = await ask({ is: 'ode', kime: jjB, miktar: '1', no: oldNo }), re2 = await gateway(SP, 'POST', '/.jj/cuzdan/' + oldNo, { is: 'ode', kime: jjB, miktar: '1' }, HOST, ORIGIN);
  const reState = re1.body?.no ? (await poll(re1.body.no)).body : null, oldState = (await poll(oldNo)).body;
  check('the page sends the same payment again (even naming the old request id): it gets a new id that waits for a new approval; the old approval is not reused; POST to /.jj/cuzdan/<id> is refused', re1.code === 200 && /^[0-9a-f]{32}$/.test(re1.body?.no || '') && re1.body.no !== oldNo && reState?.durum === 'bekliyor' && oldState?.durum === 'tamam' && re2.body?.hata === 'yol' && (await pending()).length === 1, JSON.stringify([re1.body, reState, re2.body]));
  await result({ no: re1.body?.no, red: REJECTED }); await sleep(2500);
  check('after the replayed request is rejected Bob\'s balance is unchanged', (await balance(inB)) === bob2);
  const subject = 'replay-check-' + Date.now(), mailReq = await ask({ is: 'mail-gonder', kime: jjB, konu: subject, metin: 'sent once' });
  const am = await approve(mailReq.body?.no), mailAgain = await result({ no: mailReq.body?.no, sonuc: am.answer?.sonuc });
  const inbox = rc('bob.json', 'mail-read').output, copies = inbox.split(subject).length - 1;
  check('an approved mail goes out once; a second result for the same request is refused and no second mail appears', am.answer?.sonuc?.tamam === true && mailAgain.body?.hata === 'no-request' && copies === 1, JSON.stringify({ answer: am.answer, again: mailAgain.body, copies }));

  console.log('amount formats: shown amount = on-chain amount, or rejected');
  // node 2: what the wallet window would show for each amount a page can send; nothing here is approved
  const H2 = `${jjA}.localhost:${P2 + 10}`, ask2 = (job) => gateway(P2 + 10, 'POST', '/.jj/cuzdan', job, H2, 'http://' + H2);
  const raw = (m) => `{"is":"ode","kime":"${jjB}","miktar":${m}}`;
  // [amount as sent, the only amount the window may show (null: must be refused), must it be accepted]
  const table = [
    ['"1,000"', '1', true], ['"1.000"', '1', true], ['"0007.50"', '7.5', true], ['"0007,50"', '7.5', true], ['"  2,5  "', '2.5', true], ['".5"', '0.5', true], ['"5."', '5', true], ['"0,050"', '0.05', true],
    ['"0,00000001"', '0.00000001', true], ['"92233720368.54775807"', '92233720368.54775807', true], ['" 1"', '1', false],
    ['1e3', '1000', false], ['2.5e-1', '0.25', false], ['1E0', '1', false], ['1.10', '1.1', false], ['7', '7', true], ['0.5', '0.5', true],
    ['"1,000.5"', null], ['"1.000,5"', null], ['"1,000,000"', null], ['"1.000.000"', null], ['"1 000"', null], ['"1 000"', null], ['"1 000"', null], ['"1_000"', null], ['"1\'000"', null],
    ['"١٢"', null], ['"１"', null], ['"𝟏"', null], ['"१"', null], ['"0x10"', null], ['"+1"', null], ['"-1"', null], ['"Infinity"', null], ['"NaN"', null],
    ['"."', null], ['","', null], ['""', null], ['" "', null], ['"1​"', null], ['"1\\n2"', null], ['"000"', null], ['"0,000000001"', null], ['"1e3"', null], ['"1E-2"', null],
    ['"92233720368.54775808"', null], ['"9007199254740993"', null], ['1e400', null], ['-0', null], ['0.30000000000000004', null], ['1e-9', null], ['true', null], ['null', null], ['[1]', null], ['{"v":1}', null],
  ];
  const amountBad = [];
  for (const [sent, want, must] of table) {
    const r = await ask2(raw(sent)), shown = r.code === 200 ? (await pendingOn(D2, data2)).find((k) => k.no === r.body?.no)?.is?.miktar : undefined;
    if (r.code === 200) await resultOn(D2, data2, { no: r.body.no, red: REJECTED });
    if (want === null) { if (r.code === 200) amountBad.push(`${sent} was accepted as ${shown}`); continue; }
    if (r.code !== 200) { if (must) amountBad.push(`${sent} was refused (${r.code} ${JSON.stringify(r.body)})`); continue; }
    if (shown !== want || !CANONICAL.test(shown || '')) amountBad.push(`${sent} shown as ${shown}, expected ${want}`);
  }
  check(`${table.length} amount forms: the window is shown one canonical amount (comma and dot are both the decimal mark; leading zeros dropped); thousands separators, mixed marks, exponents in text, Unicode digits, inner spaces, overflow and non-numbers are refused`, amountBad.length === 0, amountBad.join('; '));
  // node 1: approve a few and compare what was shown with what reached the chain
  const onChain = [];
  for (const sent of ['"1,000"', '"0,050"', '"0,00000001"', '".5"']) {
    const before = await balance(inB), r = await ask(raw(sent)), shown = (await pending()).find((k) => k.no === r.body?.no)?.is?.miktar;
    const a = await approve(r.body?.no), moved = shown ? await until(async () => (await balance(inB)) - before === units(shown), 20000) : -1;
    await sleep(1500);
    const delta = (await balance(inB)) - before;
    if (!shown || a.answer?.sonuc?.miktar !== units(shown) || delta !== units(shown) || moved < 0) onChain.push(`${sent}: shown ${shown}, wallet sent ${a.answer?.sonuc?.miktar}, Bob got ${delta}`);
  }
  check('approved amounts "1,000", "0,050", "0,00000001", ".5": the units the wallet sent and Bob\'s balance change equal the amount the window showed', onChain.length === 0, onChain.join('; '));

  console.log('pay to self (F192)');
  const seqSelf = await seqOf(inA), selfBad = [];
  for (const kime of [jjA, inA, jjA.toUpperCase(), `  ${jjA}  `]) {
    const r = await ask({ is: 'ode', kime, miktar: '1' }), a = await approve(r.body?.no), s = (await poll(r.body?.no)).body;
    if (r.code !== 200 || s?.durum !== 'red' || a.answer?.sonuc) selfBad.push(`${kime.slice(0, 12)}: ${JSON.stringify(s)}`);
    else if (kime === jjA && !/own account/.test(String(s.neden))) selfBad.push(`reason: ${s.neden}`);
  }
  await sleep(2500);
  check('a payment to the payer\'s own account (jj1, 88-hex, upper case, with spaces) is refused by the wallet with the reason; no tx is sent', selfBad.length === 0 && (await seqOf(inA)) === seqSelf && (await pendingTxFrom(inA)) === 0, selfBad.join('; '));

  console.log('total of 40 requests (F180)');
  // node 3: any valid address is a site name on the gateway; 14 sites x up to 3 requests
  const sites = Array.from({ length: 15 }, () => writeAddress(wallet().address)), H3 = (s) => `${s}.localhost:${P3 + 10}`;
  const ask3 = (s) => gateway(P3 + 10, 'POST', '/.jj/cuzdan', { is: 'kimlik' }, H3(s), 'http://' + H3(s));
  let accepted = 0;
  for (let i = 0; i < 13; i++) for (let j = 0; j < 3; j++) if ((await ask3(sites[i])).code === 200) accepted++;
  const fortieth = await ask3(sites[13]), over1 = await ask3(sites[13]), over2 = await ask3(sites[14]);
  const all = await pendingOn(D3, data3), perSite = Math.max(...sites.map((s) => all.filter((k) => k.site === s).length));
  check('13 sites x 3 requests and one more fill the gateway to 40; the 41st is 429 "cok-istek" even from a site with nothing waiting; the window sees exactly 40', accepted === 39 && fortieth.code === 200 && over1.code === 429 && over1.body?.hata === 'cok-istek' && over2.code === 429 && over2.body?.hata === 'cok-istek' && all.length === 40 && perSite <= 3, JSON.stringify({ accepted, fortieth: fortieth.code, over1: over1.body, over2: over2.body, listed: all.length }));
} catch (e) {
  failed++; console.log('  FAIL   the suite stopped: ' + (e?.stack || e));
} finally {
  for (const p of processes) p.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
if (known) console.log(`\n(${known} known defect${known === 1 ? '' : 's'} reported above, not counted as failures)`);
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

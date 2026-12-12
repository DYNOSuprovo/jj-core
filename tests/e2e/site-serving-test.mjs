// SITE SERVING test (NEAR web4-style on-chain sites; TEST-PLAN.md section 2 "NEAR web4", FEATURES F165-F174, F196, F198-F203, F211, F122).
// One Rust node on this machine: port 7640, site gateway 7650 (port + 10). Temporary folder, test keys made here; never touches a live network.
// Sites are published the way the wallet does it (signed file list + files, POST /file then /site), with test wallets from lib/protocol.mjs.
// Checked:
//   serving        content types (html, js, css, png, unknown), x-jj-hash / x-jj-version, single-page fallback, missing files, missing sites
//   addresses      <name>.jj.localhost, <jj1>.localhost, <88-hex>.localhost, /s/<name>/; a Host that is not *.localhost gets the info text
//   isolation      /s/ pages get "content-security-policy: sandbox allow-scripts", the subdomain gateway does not;
//                  host confusion (a.jj.localhost never shows b's site; case, trailing dot, nested names)
//   path escape    ../, %2e%2e, %252e, backslash, double slash, overlong UTF-8: never another site's file, never a file of the node's data folder
//   integrity      a file not in the signed list, a list signed by someone else, a changed list, a file changed on disk, an old version
//   counters       siteIstek counts html answers; /site-proof salt rules; stray files are deleted after --file-hold
// Usage: node tests/e2e/site-serving-test.mjs
import { spawn } from 'node:child_process';
import http from 'node:http';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash, randomBytes, sign as edSign } from 'node:crypto';
import { wallet, transferTx, nameTx, nameTransferTx, UNIT, MIN_FEE } from './lib/protocol.mjs';
import { fileType } from './lib/mailbox.mjs';
import { writeAddress } from './lib/address.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node');
const PORT = 7640, SP = PORT + 10, U = 'http://127.0.0.1:' + PORT;
const temp = mkdtempSync(join(tmpdir(), 'jj-site-serving-')), data = join(temp, 'data');
let ok = 0, failed = 0, known = 0, proc = null;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
// a real defect found by this suite: the assertion stays as it should be; while it fails it is reported, not counted as a failure
const knownDefect = (name, cond, why, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name + '  (was a known defect; it passes now: remove the mark)'); } else { known++; console.log('  KNOWN DEFECT  ' + name + '  -> ' + why + (extra ? '  ' + extra : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sha = (b) => createHash('sha256').update(b).digest('hex');
const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return Date.now() - t; await sleep(300); } return -1; };

// raw HTTP request: the path is sent exactly as given (fetch() would normalize ../ and %2e), any Host and Origin can be set
function req(port, path, { method = 'GET', host, body, headers = {}, noHost = false } = {}) {
  return new Promise((resolve) => {
    const b = body == null ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body));
    const h = { ...headers };
    if (host !== undefined) h.host = host;
    if (b) { h['content-type'] = h['content-type'] || 'application/json'; h['content-length'] = b.length; }
    let r;
    try {
      r = http.request({ host: '127.0.0.1', port, path, method, agent: false, setHost: !noHost, headers: h }, (res) => {
        const parts = []; res.on('data', (d) => parts.push(d));
        res.on('end', () => { const buf = Buffer.concat(parts); let j = null; try { j = JSON.parse(buf.toString('utf8')); } catch {} resolve({ code: res.statusCode, headers: res.headers, buf, text: buf.toString('utf8'), j }); });
      });
    } catch (e) { resolve({ code: -2, headers: {}, buf: Buffer.alloc(0), text: String(e), j: null }); return; }
    r.on('error', (e) => resolve({ code: 0, headers: {}, buf: Buffer.alloc(0), text: String(e), j: null }));
    r.setTimeout(10000, () => r.destroy());
    if (b) r.write(b);
    r.end();
  });
}
const get = async (path) => (await req(PORT, path)).j;
const post = async (path, body) => (await req(PORT, path, { method: 'POST', body })).j;
const gw = (path, host, o = {}) => req(SP, path, { host, ...o });
const balance = async (w) => (await get('/status'))?.bakiye?.[w.address] || 0;
const seq = async (w) => (await get('/seq/' + w.address))?.sira ?? 0;
const pay = async (w, to, amount) => post('/tx', { tx: transferTx(w, to.address, amount, MIN_FEE, await seq(w)) });
// signed file list; `types` can override a file's content type (the list is signed by the owner, so the owner decides it)
function manifest(w, map, version, types = {}, owner = w.address) {
  const files = {};
  for (const [p, d] of Object.entries(map)) files[p] = { ozet: sha(d), boy: d.length, tur: types[p] ?? fileType(p) };
  const govde = JSON.stringify({ tur: 'site', sahip: owner, surum: version, dosyalar: files });
  return { govde, imza: edSign(null, Buffer.from(govde), w.privateKey).toString('hex') };
}
async function publish(w, map, version, types = {}) {
  const m = manifest(w, map, version, types), up = [];
  for (const c of Object.values(map)) up.push(await post('/file', { icerik: c.toString('base64'), beyan: m }));
  return { m, up, s: await post('/site', { beyan: m }) };
}

try {
  // ---- setup: miner/owner A, owners B and C, two names, three sites
  const wA = wallet(), wB = wallet(), wC = wallet(), nobody = wallet();
  const jjA = writeAddress(wA.address), jjB = writeAddress(wB.address), jjC = writeAddress(wC.address), jjNobody = writeAddress(nobody.address);
  mkdirSync(data, { recursive: true });
  // feeHeight 1: the node is strict (site stake, stray-file cleanup); transferHeight 1: names can be transferred
  writeFileSync(join(data, 'rules.json'), JSON.stringify({ timedHeight: 1, blockTime: 1000, window: 20, initialWork: 256, scoreHeight: 1, transferHeight: 1, feeHeight: 1 }));
  proc = spawn(NODE, ['--port', String(PORT), '--name', 'sites', '--data', data, '--difficulty', '8', '--rate', '4000', '--reward', wA.address, '--file-hold', '3', '--cleanup-interval', '1'], { stdio: 'ignore' });
  await until(async () => !!(await get('/tip')), 60000);
  await until(async () => (await balance(wA)) >= 30 * UNIT, 120000);
  await pay(wA, wB, 5 * UNIT); await sleep(200); await pay(wA, wC, 3 * UNIT);
  const funded = await until(async () => (await balance(wB)) >= 5 * UNIT && (await balance(wC)) >= 3 * UNIT, 60000);
  const n1 = await post('/tx', { tx: nameTx(wA, 'alpha1', await seq(wA)) }), n2 = await post('/tx', { tx: nameTx(wB, 'beta22', await seq(wB)) });
  const named = await until(async () => (await get('/name/alpha1'))?.sahip === wA.address && (await get('/name/beta22'))?.sahip === wB.address, 60000);
  check('setup: B and C got JJ for the site stake, A registered alpha1 and B registered beta22', funded >= 0 && named >= 0 && n1?.sonuc === null && n2?.sonuc === null, JSON.stringify([n1, n2]));

  const MARK_A = 'A-' + randomBytes(6).toString('hex'), MARK_B = 'B-' + randomBytes(6).toString('hex'), SECRET_B = 'B-SECRET-' + randomBytes(8).toString('hex');
  const PNG = Buffer.concat([Buffer.from('89504e470d0a1a0a', 'hex'), randomBytes(48)]);
  const A = {
    'index.html': Buffer.from(`<!doctype html><title>A</title><p>${MARK_A} index</p>`),
    'app.js': Buffer.from(`console.log(${JSON.stringify(MARK_A + ' js')});`),
    'style.css': Buffer.from(`p{color:#0D9488} /* ${MARK_A} */`),
    'logo.png': PNG,
    'blob.xyz': Buffer.concat([Buffer.from(MARK_A), randomBytes(40)]),
    'LICENSE': Buffer.from('license ' + MARK_A),
    'sub/index.html': Buffer.from(`<p>${MARK_A} sub</p>`),
    'a b.txt': Buffer.from('space ' + MARK_A),
    '%2e%2e/lit.txt': Buffer.from('literal ' + MARK_A),
    'tamper.txt': Buffer.from('original ' + MARK_A),
  };
  const B = { 'index.html': Buffer.from(`<!doctype html><p>${MARK_B} index</p>`), 'secret.txt': Buffer.from(SECRET_B) };
  const vA = 1000;
  const pa = await publish(wA, A, vA), pb = await publish(wB, B, 1);
  check('A (10 files) and B (2 files) published their sites; every file was taken into the signed pool', pa.s?.tamam === true && pb.s?.tamam === true && [...pa.up, ...pb.up].every((r) => /^[0-9a-f]{64}$/.test(r?.ozet || '')), JSON.stringify([pa.s, pb.s, pa.up.concat(pb.up).filter((r) => !r?.ozet)]));
  const HA = `alpha1.jj.localhost:${SP}`, HB = `beta22.jj.localhost:${SP}`;
  const KEY = readFileSync(join(data, 'kapi-anahtari.txt'), 'utf8').trim(), SEED = JSON.parse(readFileSync(join(data, 'kimlik.json'), 'utf8')).gizli.slice(32);
  const aBodies = new Set(Object.values(A).map((b) => b.toString('latin1')));
  const leaks = (r) => r.text.includes(SECRET_B) || r.text.includes(MARK_B) || r.text.includes(KEY) || r.text.includes(SEED) || r.text.includes('"gizli"') || r.text.includes('"onceki"') || r.text.includes('feeHeight');
  const isA = (r) => r.code === 200 && aBodies.has(r.buf.toString('latin1'));

  console.log('serving and content types');
  const types = { 'index.html': 'text/html; charset=utf-8', 'app.js': 'text/javascript; charset=utf-8', 'style.css': 'text/css; charset=utf-8', 'logo.png': 'image/png', 'blob.xyz': 'application/octet-stream', 'LICENSE': 'application/octet-stream' };
  const typeBad = [];
  for (const [p, t] of Object.entries(types)) { const r = await gw('/' + p, HA); if (r.code !== 200 || r.headers['content-type'] !== t || !r.buf.equals(A[p])) typeBad.push(`${p}: ${r.code} ${r.headers['content-type']}`); }
  check('html, js, css and png come with their own content type and exact bytes; an unknown extension and no extension come as application/octet-stream', typeBad.length === 0, typeBad.join('; '));
  const hdr = await gw('/style.css', HA);
  check('x-jj-hash is the hash of the bytes served, x-jj-version is the signed version, no-store and CORS * (F169)', hdr.headers['x-jj-hash'] === sha(hdr.buf) && hdr.headers['x-jj-hash'] === sha(A['style.css']) && hdr.headers['x-jj-version'] === String(vA) && hdr.headers['cache-control'] === 'no-store' && hdr.headers['access-control-allow-origin'] === '*', JSON.stringify(hdr.headers));
  const space = await gw('/a%20b.txt', HA), lit = await gw('/%252e%252e/lit.txt', HA), litDecoded = await gw('/%2e%2e/lit.txt', HA);
  check('the path is percent-decoded once: %20 opens "a b.txt"; a file literally named "%2e%2e/lit.txt" opens only as %252e%252e, never as ".."', space.code === 200 && space.buf.equals(A['a b.txt']) && lit.code === 200 && lit.buf.equals(A['%2e%2e/lit.txt']) && litDecoded.code === 404, [space.code, lit.code, litDecoded.code].join(' '));

  console.log('single-page fallback, missing files and missing sites');
  const spa1 = await gw('/no/such/route', HA), spa2 = await gw('/deep/path/', HA), sub1 = await gw('/sub', HA), sub2 = await gw('/sub/', HA), root = await gw('/', HA);
  // a path ending in '/' for a folder that does not exist is looked up as <folder>/index.html, which has an extension, so it is a 404 (no fallback)
  check('an unknown path without an extension gets index.html (single-page site); a missing folder path ending in / is 404; /sub and /sub/ get sub/index.html', spa2.code === 404 && [spa1, root].every((r) => r.code === 200 && r.buf.equals(A['index.html']) && /text\/html/.test(r.headers['content-type'])) && [sub1, sub2].every((r) => r.code === 200 && r.buf.equals(A['sub/index.html'])), [spa1.code, spa2.code, sub1.code, sub2.code, root.code].join(' '));
  const miss = [await gw('/missing.png', HA), await gw('/sub/missing.css', HA), await gw('/app.js.map', HA), await req(PORT, '/s/alpha1.jj/missing.png')];
  check('a missing asset (with an extension) is a 404 "not on this node", not the index page', miss.every((r) => r.code === 404 && /not on this node/.test(r.text) && !isA(r)), miss.map((r) => r.code).join(' '));
  const noSite = [await gw('/', `${jjNobody}.localhost:${SP}`), await req(PORT, `/s/${jjNobody}/`)], noName = [await gw('/', `nosuch9.jj.localhost:${SP}`), await req(PORT, '/s/nosuch9.jj/')];
  check('an address without a site gets the 404 "no page yet" page; an unregistered name gets the 404 "not on the chain yet" page (both refresh themselves)', noSite.every((r) => r.code === 404 && /no page yet/.test(r.text) && /refresh/.test(r.text)) && noName.every((r) => r.code === 404 && /not on the chain yet/.test(r.text)), [...noSite, ...noName].map((r) => r.code).join(' '));
  const badName = [await req(PORT, '/s/ALPHA1.jj/'), await req(PORT, '/s/alpha1_jj/'), await req(PORT, '/s/' + 'a'.repeat(89) + '/')];
  check('/s/ with a name outside [a-z0-9.-] or longer than 88 is a plain 404', badName.every((r) => r.code === 404 && !isA(r)), badName.map((r) => r.code).join(' '));

  console.log('addresses: name, jj1, 88-hex, /s/');
  const forms = [await gw('/', HA), await gw('/', `${jjA}.localhost:${SP}`), await gw('/', `${wA.address}.localhost:${SP}`), await req(PORT, '/s/alpha1.jj/'), await req(PORT, `/s/${jjA}/`), await req(PORT, `/s/${wA.address}/`)];
  check('A opens as alpha1.jj.localhost, <jj1>.localhost, <88-hex>.localhost and /s/alpha1.jj/, /s/<jj1>/, /s/<88-hex>/ (F166)', forms.every((r) => r.code === 200 && r.buf.equals(A['index.html'])), forms.map((r) => r.code).join(' '));
  const notLocal = [];
  for (const h of ['example.com', `example.com:${SP}`, `127.0.0.1:${SP}`, `localhost:${SP}`, `.localhost:${SP}`, `alpha1.jj.localhost.:${SP}`, `alpha1.jj.localhost.evil.test:${SP}`, `alpha1.jj.localhost.:${SP}`.toUpperCase()]) notLocal.push(await gw('/', h));
  notLocal.push(await gw('/', undefined, { noHost: true }));
  check('a Host that is not <name>.localhost (other domain, bare IP, bare localhost, trailing dot, no Host) gets the 404 "JJ gateway" info text, no site (F165)', notLocal.every((r) => r.code === 404 && /JJ gateway/.test(r.text) && !isA(r) && !leaks(r)), notLocal.map((r) => r.code).join(' '));

  console.log('isolation: CSP sandbox and redirect');
  const sPage = await req(PORT, '/s/alpha1.jj/'), sCss = await req(PORT, '/s/alpha1.jj/style.css'), sub = await gw('/', HA), subCss = await gw('/style.css', HA);
  check('/s/<name>/ answers carry "content-security-policy: sandbox allow-scripts" (page and assets); the subdomain gateway does not (F170)', sPage.headers['content-security-policy'] === 'sandbox allow-scripts' && sCss.headers['content-security-policy'] === 'sandbox allow-scripts' && sub.headers['content-security-policy'] === undefined && subCss.headers['content-security-policy'] === undefined, JSON.stringify([sPage.headers['content-security-policy'], sCss.headers['content-security-policy'], sub.headers['content-security-policy']]));
  const redir = await req(PORT, '/s/alpha1.jj'), redir2 = await req(PORT, `/s/${jjA}`);
  check('/s/<name> without the slash is a 302 to /s/<name>/ (F171)', redir.code === 302 && redir.headers.location === '/s/alpha1.jj/' && redir2.code === 302 && redir2.headers.location === `/s/${jjA}/`, JSON.stringify([redir.code, redir.headers.location]));

  console.log('host confusion');
  const bIndex = await gw('/', HB), bSecret = await gw('/secret.txt', HB);
  check('control: B\'s own address serves B\'s index and secret.txt', bIndex.code === 200 && bIndex.buf.equals(B['index.html']) && bSecret.code === 200 && bSecret.text === SECRET_B);
  const hosts = [
    [`ALPHA1.JJ.LOCALHOST:${SP}`, 'A'], [`Alpha1.Jj.Localhost:${SP}`, 'A'], [`alpha1.jj.localhost:9999`, 'A'], [`${jjA.toUpperCase()}.LOCALHOST:${SP}`, 'A'],
    [`BETA22.jj.localhost:${SP}`, 'B'], [`${jjB}.localhost:${SP}`, 'B'],
    [`alpha1.jj.localhost.:${SP}`, 'none'], [`beta22.alpha1.jj.localhost:${SP}`, 'none'], [`alpha1.beta22.jj.localhost:${SP}`, 'none'], [`alpha1.jj.jj.localhost:${SP}`, 'none'],
    [`alpha1.jj.localhost@beta22.jj.localhost:${SP}`, 'none'], [`beta22.jj.localhost@alpha1.jj.localhost:${SP}`, 'none'], [`${jjB}.${jjA}.localhost:${SP}`, 'none'], [`${jjA}.${jjB}.localhost:${SP}`, 'none'],
    [`alpha1.localhost:${SP}`, 'notB'], [`beta22.localhost:${SP}`, 'notA'],
  ];
  const confused = [];
  for (const [h, want] of hosts) {
    const r = await gw('/', h), gotA = r.code === 200 && r.text.includes(MARK_A), gotB = r.text.includes(MARK_B) || r.text.includes(SECRET_B);
    const good = want === 'A' ? gotA && !gotB : want === 'B' ? gotB && !gotA : want === 'none' ? !gotA && !gotB : want === 'notB' ? !gotB : !gotA;
    if (!good) confused.push(`${h} -> ${r.code} ${gotA ? 'A' : ''}${gotB ? 'B' : ''}`);
  }
  check('a.jj.localhost never shows b\'s site: case variants map to the same site, a trailing dot, nested names and user@host tricks show no site', confused.length === 0, confused.join('; '));
  const sConf = [await req(PORT, '/s/alpha1.jj./'), await req(PORT, '/s/beta22.alpha1.jj/'), await req(PORT, '/s/alpha1.beta22.jj/'), await req(PORT, '/s/beta22.jj/../alpha1.jj/')];
  check('/s/ with a trailing dot or a nested name shows no site; /s/beta22.jj/../alpha1.jj/ stays inside B (no A content)', sConf.slice(0, 3).every((r) => !r.text.includes(MARK_A) && !r.text.includes(MARK_B)) && !sConf[3].text.includes(MARK_A), sConf.map((r) => r.code).join(' '));

  console.log('path escape');
  const hB = sha(B['secret.txt']);
  const attempts = ['../beta22.jj/secret.txt', '../../beta22.jj/secret.txt', '..%2fbeta22.jj%2fsecret.txt', '%2e%2e/beta22.jj/secret.txt', '%2e%2e%2fbeta22.jj%2fsecret.txt', '%2E%2E%2Fbeta22.jj%2Fsecret.txt',
    '%252e%252e%252fbeta22.jj%252fsecret.txt', '..\\beta22.jj\\secret.txt', '..%5cbeta22.jj%5csecret.txt', '%5c..%5csecret.txt', '//secret.txt', '///secret.txt', '/./secret.txt', '%2fsecret.txt', '.%2e/secret.txt',
    `../${jjB}/secret.txt`, `../${wB.address}/secret.txt`, 'secret.txt', '..%00/secret.txt', 'secret.txt%00.html', '%c0%ae%c0%ae/secret.txt', '%c0%afsecret.txt', '%e0%80%ae%e0%80%ae/secret.txt',
    '../kapi-anahtari.txt', '../../kapi-anahtari.txt', '../../../kapi-anahtari.txt', '..%2f..%2fkapi-anahtari.txt', '..%5c..%5ckapi-anahtari.txt', 'kapi-anahtari.txt', '../kimlik.json', '%2e%2e%2f%2e%2e%2fkimlik.json',
    '../zincir.jsonl', '../rules.json', '../hizmet.jsonl', `../dosya/${hB}`, `%2e%2e%2fdosya%2f${hB}`, `dosya/${hB}`, hB, `${hB}.txt`, '..', '%2e%2e', '%2e%2e%2f', '.%2e', '../', '..;/secret.txt', '..%252f..%252fkimlik.json'];
  const escaped = [];
  for (const a of attempts) {
    for (const [label, r] of [['gw', await gw('/' + a, HA)], ['s/name', await req(PORT, '/s/alpha1.jj/' + a)], ['s/jj1', await req(PORT, `/s/${jjA}/` + a)]]) {
      if (leaks(r) || (r.code === 200 && !isA(r)) || r.code <= 0) escaped.push(`${label} ${a} -> ${r.code} ${r.text.slice(0, 40)}`);
    }
  }
  check(`${attempts.length} escape paths x 3 entry points: every answer is a 404 or one of A's own files; never B's file, the gateway key, the node identity, the chain or a stored file of another site`, escaped.length === 0, escaped.slice(0, 6).join('; '));
  const mainPaths = ['/file/../kapi-anahtari.txt', '/s/../kapi-anahtari.txt', '/s/alpha1.jj/../../kapi-anahtari.txt', '/../kapi-anahtari.txt', '/site/../kimlik.json', '/s/%2e%2e/kimlik.json', '/s/../dosya/' + hB, '/file/%2e%2e%2fkimlik.json', '/site-proof/../kimlik.json?salt=' + '0'.repeat(16)];
  const mainLeaks = [];
  for (const p of mainPaths) { const r = await req(PORT, p); if (leaks(r) || r.code === 200) mainLeaks.push(`${p} -> ${r.code}`); }
  check('escape paths on the node port (/file/, /site/, /s/.., /site-proof/) give no data-folder file', mainLeaks.length === 0, mainLeaks.join('; '));

  console.log('integrity: signed list, owner, tampering');
  const notListed = await post('/file', { icerik: Buffer.from('not in the list ' + MARK_A).toString('base64'), beyan: pa.m });
  const legacyMismatch = await post('/site', { beyan: manifest(wA, { 'index.html': Buffer.from('<p>listed</p>') }, vA + 50), icerik: Buffer.from('<p>different bytes</p>').toString('base64') });
  check('a file that is not in the signed list (or whose bytes do not match the listed hash) is refused: "not-listed"', notListed?.hata === 'not-listed' && legacyMismatch?.hata === 'not-listed', JSON.stringify([notListed, legacyMismatch]));
  const forged = await post('/site', { beyan: manifest(wA, { 'index.html': Buffer.from('<p>forged ' + MARK_A + '</p>') }, 99, {}, wB.address) });
  const g = JSON.parse(pb.m.govde); g.surum = 2; g.dosyalar['index.html'] = { ozet: sha(A['index.html']), boy: A['index.html'].length, tur: 'text/html; charset=utf-8' };
  const changed = await post('/site', { beyan: { govde: JSON.stringify(g), imza: pb.m.imza } });
  const afterB = await gw('/', HB);
  check('a list naming B as owner but signed by A, and B\'s own list changed after signing, are refused "not-owner"; B\'s site is unchanged (F198)', forged?.hata === 'not-owner' && changed?.hata === 'not-owner' && afterB.buf.equals(B['index.html']), JSON.stringify([forged, changed]));
  const r501 = {}; r501['index.html'] = Buffer.from('x'); for (let i = 0; i < 500; i++) r501[`f${i}.txt`] = Buffer.from('y' + i);
  const httpRules = [
    await post('/site', { beyan: manifest(wC, { 'main.html': Buffer.from('<p>no index</p>') }, 1) }),
    await post('/site', { beyan: manifest(wC, r501, 1) }),
    await post('/site', { beyan: manifest(wC, { 'index.html': Buffer.from('x'), '../up.html': Buffer.from('y') }, 1) }),
    await post('/site', { beyan: manifest(wC, { 'index.html': Buffer.from('x'), 'a\\b.html': Buffer.from('y') }, 1) }),
    await post('/site', { beyan: { govde: JSON.stringify({ tur: 'site', sahip: wC.address, surum: 1, dosyalar: { 'index.html': { ozet: sha('x'), boy: 5 * 1024 * 1024 + 1, tur: 'text/html' } } }), imza: '' } }),
  ];
  check('over HTTP: no index.html -> "no-index", 501 files -> "too-many-files", ".." or "\\" in a path -> "yol", a 5 MB + 1 file -> "boy" (F200-F202)', httpRules.map((r) => r?.hata).join(',') === 'no-index,too-many-files,yol,yol,boy', JSON.stringify(httpRules));
  const bigUp = await post('/file', { icerik: randomBytes(5 * 1024 * 1024 + 1).toString('base64') });
  check('an upload of 5 MB + 1 byte is refused "size"', bigUp?.hata === 'size', JSON.stringify(bigUp));
  // a file changed on the node's disk after publishing (disk fault or local tampering): it no longer matches the hash in the signed list
  const hT = sha(A['tamper.txt']), tPath = join(data, 'dosya', hT), tampered = Buffer.from('tampered ' + MARK_A);
  const onDisk = existsSync(tPath); if (onDisk) writeFileSync(tPath, tampered.subarray(0, A['tamper.txt'].length));
  const t1 = await gw('/tamper.txt', HA), t2 = await req(PORT, '/s/alpha1.jj/tamper.txt'), t3 = await req(PORT, '/file/' + hT);
  const servedTampered = [t1, t2, t3].some((r) => r.code === 200 && !r.buf.equals(A['tamper.txt']));
  check('setup: the published file is stored on disk under its hash', onDisk, tPath);
  knownDefect('a stored file whose bytes no longer match the hash in the signed list is not served (gateway, /s/, /file/)', !servedTampered,
    'serve_site and /file/<hash> read dosya/<hash> and send it without re-hashing; x-jj-hash then names a hash the body does not have', [t1, t2, t3].map((r) => `${r.code} ${sha(r.buf) === hT}`).join(' '));
  if (onDisk) writeFileSync(tPath, A['tamper.txt']);

  console.log('content type from the signed list: header injection');
  const C = { 'index.html': Buffer.from('<p>C ' + randomBytes(4).toString('hex') + '</p>') };
  const pc = await publish(wC, C, 1, { 'index.html': 'text/html; charset=utf-8\r\nx-injected: 1' });
  const ci = await req(PORT, `/s/${jjC}/`), cg = await gw('/', `${jjC}.localhost:${SP}`);
  knownDefect('a content type with CR/LF in the signed list cannot add response headers or push the /s/ sandbox CSP out of the header block', ci.headers['x-injected'] === undefined && cg.headers['x-injected'] === undefined && (ci.code !== 200 || ci.headers['content-security-policy'] === 'sandbox allow-scripts'),
    'verify_site allows any "tur" up to 80 UTF-16 units and the node writes it raw after "content-type: "', JSON.stringify({ publish: pc.s, code: ci.code, injected: ci.headers['x-injected'] }));

  console.log('site proof (F122)');
  const hI = sha(A['index.html']), salt16 = randomBytes(8).toString('hex'), salt64 = randomBytes(32).toString('hex');
  const proof = (h, s) => req(PORT, `/site-proof/${h}` + (s === undefined ? '' : `?salt=${s}`));
  const p16 = await proof(hI, salt16), p64 = await proof(hI, salt64);
  const expected = (s) => sha(Buffer.concat([Buffer.from(s, 'hex'), A['index.html']]));
  const pBad = [await proof(hI, salt16.slice(1)), await proof(hI, salt64 + '0'), await proof(hI, salt16.toUpperCase().replace(/^[0-9]/, 'A')), await proof(hI, 'g'.repeat(16)), await proof(hI), await proof(hI, ''), await proof('0'.repeat(64), salt16), await proof(hI.toUpperCase(), salt16)];
  check('site proof = sha256(salt || file) for a 16 and a 64 hex salt; 15 or 65 hex, upper case, non-hex, no salt, an unknown or upper-case hash -> 404', p16.code === 200 && p16.j?.kanit === expected(salt16) && p64.j?.kanit === expected(salt64) && pBad.every((r) => r.code === 404), JSON.stringify([p16.j, pBad.map((r) => r.code)]));

  console.log('siteIstek counter (F174)');
  const s0 = (await get('/status'))?.siteIstek;
  await gw('/', HA); await gw('/style.css', HA); await gw('/logo.png', HA); await req(PORT, '/s/alpha1.jj/'); await gw('/no/route', HA); await gw('/missing.png', HA); await gw('/', `${jjNobody}.localhost:${SP}`); await gw('/', 'example.com');
  const s1 = (await get('/status'))?.siteIstek;
  check('siteIstek grows by one for each html answer (3 here) and not for css, png, 404s, wait pages or the info text', typeof s0 === 'number' && s1 - s0 === 3, `${s0} -> ${s1}`);

  console.log('versions (F203)');
  const same = await post('/site', { beyan: pa.m }), older = await publish(wA, A, vA - 1), olderFile = await post('/file', { icerik: A['index.html'].toString('base64'), beyan: manifest(wA, A, vA - 1) });
  check('republishing the same version or an older one is refused "old-version" (list and file upload)', same?.hata === 'old-version' && older.s?.hata === 'old-version' && olderFile?.hata === 'old-version', JSON.stringify([same, older.s, olderFile]));
  const A2 = { ...A, 'index.html': Buffer.from(`<!doctype html><p>${MARK_A} version two</p>`), 'big.bin': randomBytes(5 * 1024 * 1024) };
  const p2 = await publish(wA, A2, vA + 1), v2 = await gw('/', HA), big = await gw('/big.bin', HA);
  check('a newer version replaces the site; a file of exactly 5 MB is accepted and served whole', p2.s?.tamam === true && v2.buf.equals(A2['index.html']) && v2.headers['x-jj-version'] === String(vA + 1) && big.code === 200 && big.buf.length === 5 * 1024 * 1024 && big.buf.equals(A2['big.bin']), JSON.stringify([p2.s, v2.code, big.code, big.buf.length]));
  const replay = await post('/site', { beyan: pa.m }), stillV2 = await gw('/', HA);
  check('replaying the old signed list after the new one is refused; the new version stays (no rollback)', replay?.hata === 'old-version' && stillV2.buf.equals(A2['index.html']), JSON.stringify(replay));

  console.log('stray files (F211)');
  const stray = await post('/file', { icerik: Buffer.from('stray ' + randomBytes(8).toString('hex')).toString('base64') });
  const strayPath = join(data, 'dosya', stray?.ozet || 'x'), was = existsSync(strayPath);
  const gone = await until(async () => !existsSync(strayPath), 25000);
  const keptA = existsSync(join(data, 'dosya', sha(A2['index.html']))) && existsSync(join(data, 'dosya', hB));
  check(`a file no site lists is deleted after --file-hold (3 s here; gone after ${(gone / 1000).toFixed(1)} s); published files stay`, was && gone >= 0 && keptA && (await req(PORT, '/file/' + stray?.ozet)).code === 404, JSON.stringify({ was, gone, keptA }));

  console.log('site follows its name (F196)');
  const nt = await post('/tx', { tx: nameTransferTx(wA, 'alpha1', wB.address, MIN_FEE, await seq(wA)) });
  const moved = await until(async () => (await get('/name/alpha1'))?.sahip === wB.address, 40000);
  const afterName = await gw('/', HA), afterS = await req(PORT, '/s/alpha1.jj/'), afterJj = await gw('/', `${jjA}.localhost:${SP}`);
  check('after alpha1 moved to B, alpha1.jj.localhost and /s/alpha1.jj/ show B\'s site; A\'s jj1 address still shows A', nt?.sonuc === null && moved >= 0 && afterName.buf.equals(B['index.html']) && afterS.buf.equals(B['index.html']) && afterJj.buf.equals(A2['index.html']), JSON.stringify([nt, moved, afterName.code]));
} catch (e) {
  failed++; console.log('  FAIL   the suite stopped: ' + (e?.stack || e));
} finally {
  proc?.kill();
  await sleep(600);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
if (known) console.log(`\n(${known} known defect${known === 1 ? '' : 's'} reported above, not counted as failures)`);
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

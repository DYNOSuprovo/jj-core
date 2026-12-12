// NAME BRIDGE test: binding a .eth name to a JJ address with a wallet signature (Rust nodes, ports 7971-7973, temporary folder; does not touch the live network).
// Instead of Ethereum, a MOCK read endpoint running inside this test is used (port 7990): the test decides who owns which name,
// so "the name changed hands" and "Ethereum cannot be read" are tested too. Reading from real Ethereum is tested separately at the end (read only).
// Usage: node tests/e2e/bridge-test.mjs [--live]     (--live: at the end, reads vitalik.eth from real Ethereum; needs internet)
import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';
import { writeAddress } from './lib/address.mjs';
import { siteManifest } from './lib/mailbox.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), TOOL = bin('bridge-tool'), WALLET = bin('wallet');
const tmp = mkdtempSync(join(tmpdir(), 'jj-bridge-test-')), procs = new Map();
let passed = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { passed++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(12000) }); return await r.json(); } catch { return null; } };
const u = (port) => 'http://127.0.0.1:' + port;
const tool = (...a) => spawnSync(TOOL, a, { encoding: 'utf8' }).stdout.trim();
const start = (port, options) => { const d = join(tmp, 'v' + port); mkdirSync(d, { recursive: true }); const s = spawn(NODE, ['--port', String(port), '--name', 'd' + port, '--data', d, '--discovery-interval', '2', '--peer-interval', '2', '--difficulty', '8', '--mine', '0', ...options], { stdio: 'ignore' }); procs.set(port, s); return s; };
const until = async (cond, timeout) => { const t = Date.now(); while (Date.now() - t < timeout) { if (await cond()) return Date.now() - t; await sleep(300); } return -1; };
const ready = (port) => until(async () => !!(await get(u(port) + '/tip')), 30000);
// requests a path with a given host name (for the site gateway): { code, text }
const viaGateway = (port, host, path) => new Promise((resolve) => { const r = http.request({ host: '127.0.0.1', port, path, headers: { host } }, (c) => { let m = ''; c.on('data', (d) => { m += d; }); c.on('end', () => resolve({ code: c.statusCode, text: m })); }); r.on('error', () => resolve({ code: 0, text: '' })); r.end(); });

// ---- mock Ethereum read endpoint: table = ENS node hash -> the name's address
const table = new Map(); let online = true, reads = 0;
const REGISTRY = '0x00000000000c2e074ec69a0dfb2997ba6c7d2e1e', pad = (address) => '0x' + address.replace(/^0x/, '').toLowerCase().padStart(64, '0');
const mock = http.createServer((req, res) => {
  let g = ''; req.on('data', (d) => { g += d; }); req.on('end', () => {
    if (!online) { req.socket.destroy(); return; }
    reads++;
    const [{ to, data }] = JSON.parse(g).params, node = data.slice(10), owner = table.get(node);
    const result = to.toLowerCase() === REGISTRY ? pad(owner ? '0x00000000000000000000000000000000000000c0' : '0x0') : pad(owner || '0x0');       // registry: resolver address · resolver: the name's address
    res.writeHead(200, { 'content-type': 'application/json' }); res.end(JSON.stringify({ jsonrpc: '2.0', id: 1, result }));
  });
}).listen(7990, '127.0.0.1');
const setOwner = (name, address) => { const d = tool('node', name); address ? table.set(d, address) : table.delete(d); };
const [A, B, C] = [7971, 7972, 7973], RPC = 'http://127.0.0.1:7990';

try {
  const selftest = spawnSync(TOOL, ['selftest'], { encoding: 'utf8' });
  check('signature and name hash rules match known sample values', selftest.status === 0, selftest.stdout.split('\n').filter((l) => /FAIL/.test(l)).join(' | '));
  const [s1, a1] = tool('gen').split(' '), [s2, a2] = tool('gen').split(' ');      // two test Ethereum wallets
  const w1 = wallet(), w2 = wallet(), j1 = writeAddress(w1.address), j2 = writeAddress(w2.address);
  setOwner('test.eth', a1); setOwner('second.eth', a1);
  start(A, ['--eth-rpc', RPC, '--bind-renew', '2']); await ready(A);
  start(B, ['--peers', u(A), '--eth-rpc', RPC, '--bind-renew', '2']); start(C, ['--peers', u(A)]); await ready(B); await ready(C);
  // A pushes a new binding only to peers it already knows. B lists A at start, but A learns about B only when B announces
  // itself, so wait for that before binding; otherwise the push misses B and the spread check measures the poll interval.
  const known = await until(async () => { const p = await get(u(A) + '/peers'); return Array.isArray(p) && p.some((x) => String(x).includes(':' + B)); }, 20000);
  check(`A knows B as a peer before the binding is sent (${(known / 1000).toFixed(1)} s)`, known >= 0, JSON.stringify(await get(u(A) + '/peers')));
  const signed = (secret, name, jj, time) => JSON.parse(tool('sign', secret, name, jj, String(time)));
  const t0 = Date.now();

  console.log('binding');
  const r1 = await post(u(A) + '/bind', { bag: signed(s1, 'test.eth', j1, t0) });
  const k1 = await get(u(A) + '/bind/test.eth');
  check("the name's owner signed with their wallet: test.eth is bound to the JJ address", r1?.tamam === true && k1?.adres === w1.address && k1?.jj === j1 && k1?.sahip === a1, JSON.stringify(r1));
  const bs = await until(async () => (await get(u(B) + '/bind/test.eth'))?.adres === w1.address, 15000);
  check(`the binding spread to the second node; it read and verified the name's owner itself (${(bs / 1000).toFixed(1)} s)`, bs >= 0);
  check("a binding signed with someone else's wallet was rejected", (await post(u(A) + '/bind', { bag: signed(s2, 'test.eth', j2, t0 + 1) }))?.hata === 'not-owner');
  const tampered = { ...signed(s1, 'test.eth', j1, t0 + 2), adres: j2 };
  check('a binding whose address was changed after signing was rejected', (await post(u(A) + '/bind', { bag: tampered }))?.hata === 'not-owner');
  check('a binding for a name that does not exist on Ethereum was rejected', (await post(u(A) + '/bind', { bag: signed(s1, 'no-such-name.eth', j1, t0) }))?.hata === 'no-name');
  check('a non-.eth name and a malformed name were rejected', (await post(u(A) + '/bind', { bag: signed(s1, 'test.near', j1, t0) }))?.hata === 'name' && (await post(u(A) + '/bind', { bag: signed(s1, 'Test.eth', j1, t0) }))?.hata === 'name');
  check('a binding with a broken signature and one dated in the future were rejected', (await post(u(A) + '/bind', { bag: { ...signed(s1, 'test.eth', j1, t0 + 3), imza: '0x1234' } }))?.hata === 'sig' && (await post(u(A) + '/bind', { bag: signed(s1, 'second.eth', j1, t0 + 3600000) }))?.hata === 'time');
  check('on a node without an Ethereum read endpoint the bridge is off; it does not take spread bindings either', (await post(u(C) + '/bind', { bag: signed(s1, 'test.eth', j1, t0 + 4) }))?.hata === 'bridge-off' && (await get(u(C) + '/bind/test.eth')) === null);

  console.log('site by name');
  const page = Buffer.from('<!doctype html><title>eth</title><h1>test.eth on JJ</h1>');
  const sp = await post(u(A) + '/site', { beyan: siteManifest(w1, page, 1), icerik: page.toString('base64') });
  const ks = await until(async () => (await viaGateway(B + 10, 'test.eth.localhost', '/')).text === page.toString(), 15000);
  check("a site opens by .eth name: test.eth.localhost on the second node's gateway", sp?.tamam === true && ks >= 0, JSON.stringify(sp));
  check('a site opens by .eth name on the path gateway too (/s/test.eth/)', await (async () => { try { return (await (await fetch(u(A) + '/s/test.eth/')).text()) === page.toString(); } catch { return false; } })());

  console.log('changes');
  await post(u(A) + '/bind', { bag: signed(s1, 'test.eth', j2, t0 + 10) });
  const ys = await until(async () => (await get(u(B) + '/bind/test.eth'))?.adres === w2.address, 15000);
  check('the owner pointed the name to another JJ address with a newer signature; it changed on both nodes', ys >= 0 && (await get(u(A) + '/bind/test.eth'))?.adres === w2.address);
  await post(u(A) + '/bind', { bag: signed(s1, 'test.eth', j1, t0 + 5) });
  check('resending an older signature did not revert the binding', (await get(u(A) + '/bind/test.eth'))?.adres === w2.address);
  await post(u(A) + '/bind', { bag: signed(s1, 'second.eth', j1, t0 + 11) });
  await until(async () => (await get(u(B) + '/bind/second.eth'))?.adres === w1.address, 15000);       // let the second node verify and take it too; the outage comes after
  // Ethereum cannot be read: bindings must stay
  online = false; await sleep(7000);
  check('while Ethereum cannot be read (outage) bindings did not drop', (await get(u(A) + '/bind/test.eth'))?.adres === w2.address && (await get(u(B) + '/bind/second.eth'))?.adres === w1.address);
  check('during the outage a new binding was not accepted (could not be verified)', (await post(u(A) + '/bind', { bag: signed(s1, 'second.eth', j2, t0 + 12) }))?.hata === 'unreadable');
  online = true;
  // the name changes hands: test.eth is now in the second wallet
  setOwner('test.eth', a2);
  const ds = await until(async () => (await get(u(A) + '/bind/test.eth')) === null && (await get(u(B) + '/bind/test.eth')) === null, 20000);
  check(`when the name changed hands the binding dropped by itself on both nodes (${(ds / 1000).toFixed(1)} s)`, ds >= 0);
  check("the site of the name that changed hands no longer opens; the same owner's other name stays", (await viaGateway(A + 10, 'test.eth.localhost', '/')).code === 404 && (await get(u(A) + '/bind/second.eth'))?.adres === w1.address);
  check("the old owner's old signature no longer passes; the new owner can bind", (await post(u(A) + '/bind', { bag: signed(s1, 'test.eth', j1, t0 + 20) }))?.hata === 'not-owner' && (await post(u(A) + '/bind', { bag: signed(s2, 'test.eth', j1, t0 + 21) }))?.tamam === true);

  console.log('messages and mail (with the wallet program)');
  {
    const P = 'test-password\n';
    const cli = (keystore, node, ...a) => { const r = spawnSync(WALLET, [...a, '--keystore', join(tmp, keystore), '--node', node], { input: P + P, encoding: 'utf8', timeout: 90000 }); return { code: r.status, out: (r.stdout || '') + (r.stderr || '') }; };
    cli('alice.json', u(A), 'create'); cli('bob.json', u(A), 'create');
    const jjAlice = cli('alice.json', u(A), 'address').out.trim().split(/\s+/).find((x) => x.startsWith('jj1')), jjBob = cli('bob.json', u(A), 'address').out.trim().split(/\s+/).find((x) => x.startsWith('jj1'));
    setOwner('mail.eth', a1);
    const bg = await post(u(A) + '/bind', { bag: signed(s1, 'mail.eth', jjAlice, Date.now()) });
    await until(async () => !!(await get(u(B) + '/bind/mail.eth')), 15000);
    cli('alice.json', u(A), 'msg-read'); cli('bob.json', u(B), 'msg-read');          // both announce their mailbox on the network
    await until(async () => (await get(u(B) + '/mailboxes'))?.length >= 2 && (await get(u(A) + '/mailboxes'))?.length >= 2, 15000);
    const m1 = cli('bob.json', u(B), 'msg-send', 'mail.eth', 'hi, found you by your eth name');
    check('a JJ user messaged a .eth name (the wallet resolved the name to the JJ address)', bg?.tamam === true && m1.code === 0 && /message sent/.test(m1.out), m1.out.slice(-200));
    await sleep(1500);
    const o1 = cli('alice.json', u(A), 'msg-read');
    check("the .eth name's owner read the message in their own wallet (from the other node)", /hi, found you by your eth name/.test(o1.out), o1.out.slice(-200));
    const m2 = cli('alice.json', u(A), 'msg-send', jjBob, 'hello, this is mail.eth');
    await sleep(1500);
    const o2 = cli('bob.json', u(B), 'msg-read');
    check('the person coming with .eth messaged a JJ user; the recipient sees the sender by name', m2.code === 0 && /hello, this is mail\.eth/.test(o2.out) && /from mail\.eth \(/.test(o2.out), o2.out.slice(-220));
    const m3 = cli('bob.json', u(B), 'mail-send', 'mail.eth', 'test subject', 'mail to an eth name');
    await sleep(1500);
    const o3 = cli('alice.json', u(A), 'mail-read');
    check('mail to a .eth name was delivered and read', m3.code === 0 && /test subject/.test(o3.out) && /mail to an eth name/.test(o3.out), (m3.out + o3.out).slice(-220));
    const m4 = cli('bob.json', u(B), 'msg-send', 'unbound-name.eth', 'must not arrive');
    check('no message is sent to a .eth name not bound to JJ, and the reason is given', m4.code !== 0 && /not bound to JJ/.test(m4.out), m4.out.slice(-200));
    check('the names bound to an address can be queried', JSON.stringify(await get(u(B) + '/binds-by-address/' + (await get(u(B) + '/bind/mail.eth'))?.adres)) === '["mail.eth"]');
  }

  console.log('persistence');
  procs.get(A).kill(); await sleep(800);
  start(A, ['--eth-rpc', RPC, '--bind-renew', '2']); await ready(A);
  const d = await get(u(A) + '/status');
  check('after the node restarted, bindings came back from disk (the dropped binding did not)', d?.bagSayisi === 3 && d?.kopru === true && (await get(u(A) + '/bind/test.eth'))?.sahip === a2 && (await get(u(A) + '/bind/second.eth'))?.adres === w1.address, `binding count ${d?.bagSayisi}`);
  console.log(`         (the mock read endpoint was asked ${reads} times)`);

  if (process.argv.includes('--live')) {
    console.log('real Ethereum (read only)');
    const v = spawnSync(TOOL, ['read', 'https://ethereum-rpc.publicnode.com', 'vitalik.eth'], { encoding: 'utf8', timeout: 40000 }).stdout.trim();
    check('vitalik.eth was read from real Ethereum and gave its known address', v === '0xd8da6bf26964af9d7eed9e03e53415d37aa96045', v);
  }
} finally {
  for (const s of procs.values()) s.kill();
  mock.close();
  await sleep(600);
  try { rmSync(tmp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${passed} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

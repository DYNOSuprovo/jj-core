// Name bridge, .base.eth (Basenames, Base network) and .kaia (Kaia Name Service) names: Rust nodes on this machine, free ports,
// mock Base and mock Kaia read endpoints, temporary folder. Does not touch the live network.
// Usage: node tests/e2e/bridge-base-kaia-test.mjs [--live]      (--live: also reads one well-known name each from real Base and Kaia)
import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';
import { writeAddress } from './lib/address.mjs';
import { joinArgs } from './lib/rules.mjs';
import { freePorts, started } from './lib/ports.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), TOOL = bin('bridge-tool');
const [A, B, C, BASE, KAIA] = await freePorts(5);
const tmp = mkdtempSync(join(tmpdir(), 'jj-bridge-bk-test-')), procs = new Map();
let passed = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { passed++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const post = async (url, body) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(15000) }); return await r.json(); } catch { return null; } };
const u = (port) => 'http://127.0.0.1:' + port;
const tool = (...a) => spawnSync(TOOL, a, { encoding: 'utf8' }).stdout.trim();
const start = (port, options) => { const d = join(tmp, 'v' + port); mkdirSync(d, { recursive: true }); const s = spawn(NODE, ['--port', String(port), '--name', 'd' + port, '--data', d, '--discovery-interval', '2', '--peer-interval', '2', '--difficulty', '8', '--mine', '0', ...options], { stdio: 'ignore' }); procs.set(port, s); return s; };
const until = async (cond, timeout) => { const t = Date.now(); while (Date.now() - t < timeout) { if (await cond()) return Date.now() - t; await sleep(300); } return -1; };
const ready = (port) => started(procs.get(port), port, async () => !!(await get(u(port) + '/tip')));

// ---- mock read endpoints (ENS layout): the registry answers "who owns this name" (owner) and "who is its resolver" (resolver), the resolver answers
// "what is its address", the base registrar answers "when does the registration expire" (nameExpires(labelhash)).
// Table: "network|name hash" -> address (address record and, unless overridden in `registrant`, registry owner). If the registry or registrar address
// is wrong the answer is empty (expiry 0 = expired): if the node does not ask the right contract, the test fails.
const REGISTRY = { base: '0xb94704422c2a1e396835a571837aa5ae53285a95', kaia: '0x0892ed3424851d2bab4ac1091fa93c9851eb5d7d' }, RESOLVER = '0x' + 'c0'.repeat(20);
const REGISTRAR = { base: '0x03c4738ee98ae44591e1a4a4f3cab6641d95dd9a', kaia: '0x0345b51bd06b0993a6b56890308f5830f04f9498' }, SEL_OWNER = '02571be3', FUTURE = Math.floor(Date.now() / 1000) + 365 * 86400;
const pad = (address) => '0x' + address.replace(/^0x/, '').toLowerCase().padStart(64, '0');
const table = new Map(), registrant = new Map(), expired = new Set(), online = { base: true, kaia: true }, reads = { base: 0, kaia: 0 };
const server = (net, port) => http.createServer((req, res) => {
  let g = ''; req.on('data', (d) => { g += d; }); req.on('end', () => {
    if (!online[net]) { req.socket.destroy(); return; }
    reads[net]++;
    const [{ to, data }] = JSON.parse(g).params, target = to.toLowerCase(), sel = data.slice(2, 10), id = data.slice(10), k = net + '|' + id;
    const result = target === REGISTRY[net] ? (sel === SEL_OWNER ? (registrant.get(k) || table.get(k) || '0x0') : (table.has(k) ? RESOLVER : '0x0'))
      : target === RESOLVER ? (table.get(k) || '0x0')
      : target === REGISTRAR[net] ? (expired.has(k) ? '0x1' : '0x' + FUTURE.toString(16))
      : '0x0';
    res.writeHead(200, { 'content-type': 'application/json' }); res.end(JSON.stringify({ jsonrpc: '2.0', id: 1, result: pad(result) }));
  });
}).listen(port, '127.0.0.1');
const mocks = [server('base', BASE), server('kaia', KAIA)];
// on-chain spelling: .base.eth as is; a .kaia name lives under the .klay root on chain
const setAddress = (net, chainName, address) => { const k = net + '|' + tool('node', chainName); address ? table.set(k, address) : table.delete(k); registrant.delete(k); };
const setRegistrant = (net, chainName, address) => registrant.set(net + '|' + tool('node', chainName), address);
const expire = (net, label) => expired.add(net + '|' + tool('label', label));      // the registered label (the one right before the root)
const BRPC = 'http://127.0.0.1:' + BASE, KRPC = 'http://127.0.0.1:' + KAIA;

try {
  const selftest = spawnSync(TOOL, ['selftest'], { encoding: 'utf8' });
  check('name rules (which name goes to which reader) and known sample values match', selftest.status === 0, selftest.stdout.split('\n').filter((l) => /FAIL/.test(l)).join(' | '));
  const [s1, a1] = tool('gen').split(' '), [s2, a2] = tool('gen').split(' ');      // two test Ethereum-type wallets
  const w1 = wallet(), w2 = wallet(), j1 = writeAddress(w1.address), j2 = writeAddress(w2.address);
  const signed = (secret, name, jj, time) => JSON.parse(tool('sign', secret, name, jj, String(time)));
  const t0 = Date.now();
  setAddress('base', 'example.base.eth', a1);
  setAddress('kaia', 'example.klay', a1);
  setAddress('kaia', 'only-under-kaia-root.kaia', a1);                               // a record under the .kaia root on chain: the node must NOT ask there

  start(A, ['--base-rpc', BRPC, '--kaia-rpc', KRPC, '--bind-renew', '2']); await ready(A);
  start(B, ['--peers', u(A), ...await joinArgs(u(A)), '--base-rpc', BRPC, '--kaia-rpc', KRPC, '--bind-renew', '2']); start(C, ['--peers', u(A), ...await joinArgs(u(A)), '--base-rpc', BRPC]); await ready(B); await ready(C);
  // A pushes a new binding only to peers it already knows; A learns about B only when B announces itself. Wait for that,
  // so the spread check below measures the push, not the poll interval.
  const known = await until(async () => { const p = await get(u(A) + '/peers'); return Array.isArray(p) && p.some((x) => String(x).includes(':' + B)); }, 20000);
  check(`A knows B as a peer before the binding is sent (${(known / 1000).toFixed(1)} s)`, known >= 0, JSON.stringify(await get(u(A) + '/peers')));
  check('on a node given a read endpoint the bridge is on', (await get(u(A) + '/status'))?.kopru === true && (await get(u(C) + '/status'))?.kopru === true);

  console.log('.base.eth');
  const r1 = await post(u(A) + '/bind', { bag: signed(s1, 'example.base.eth', j1, t0) });
  const k1 = await get(u(A) + '/bind/example.base.eth');
  check("the name's owner signed with their wallet: example.base.eth is bound to the JJ address", r1?.tamam === true && k1?.adres === w1.address && k1?.jj === j1 && k1?.sahip === a1, JSON.stringify(r1));
  const bs = await until(async () => (await get(u(B) + '/bind/example.base.eth'))?.adres === w1.address, 15000);
  check(`the binding reached the other node (it read Base itself, ${(bs / 1000).toFixed(1)} s)`, bs >= 0);
  check("a binding signed with someone else's wallet was rejected", (await post(u(A) + '/bind', { bag: signed(s2, 'example.base.eth', j2, t0 + 1) }))?.hata === 'not-owner');
  check('a .base.eth name not in the registry was rejected', (await post(u(A) + '/bind', { bag: signed(s1, 'no-such-name.base.eth', j1, t0) }))?.hata === 'no-name');
  check('the .base.eth name was asked from Base, not Ethereum (bound although no Ethereum endpoint was given); a plain .eth name is off on this node', (await post(u(A) + '/bind', { bag: signed(s1, 'example.eth', j1, t0) }))?.hata === 'bridge-off');

  console.log('.kaia');
  const r2 = await post(u(A) + '/bind', { bag: signed(s1, 'example.kaia', j1, t0 + 2) });
  check('example.kaia was bound (the node asked the chain with the .klay spelling)', r2?.tamam === true && (await get(u(A) + '/bind/example.kaia'))?.sahip === a1, JSON.stringify(r2));
  check('a record that exists only under the .kaia root on chain did not count (no-name)', (await post(u(A) + '/bind', { bag: signed(s1, 'only-under-kaia-root.kaia', j1, t0) }))?.hata === 'no-name');
  check('the .klay spelling is not accepted (one identity: .kaia)', (await post(u(A) + '/bind', { bag: signed(s1, 'example.klay', j1, t0) }))?.hata === 'name' && (await get(u(A) + '/bind/example.klay')) === null);
  check('a node without a Kaia read endpoint does not bind a .kaia name (bridge-off) but knows the .base.eth name', (await post(u(C) + '/bind', { bag: signed(s1, 'example.kaia', j1, t0 + 3) }))?.hata === 'bridge-off' && (await until(async () => (await get(u(C) + '/bind/example.base.eth'))?.sahip === a1, 15000)) >= 0);
  const page = async (port, name) => fetch(u(port) + '/s/' + name + '/').then((r) => r.text()).catch(() => '');
  check('the site address resolves to the owner for both names ("not on the chain yet" page for an unbound name)', /has no page yet/.test(await page(A, 'example.base.eth')) && /has no page yet/.test(await page(A, 'example.kaia')) && /not on the chain yet/.test(await page(A, 'unbound.kaia')), (await page(A, 'example.kaia')).slice(-160));

  console.log('registry owner and expiry');
  setAddress('base', 'expired.base.eth', a1); expire('base', 'expired');
  setAddress('kaia', 'expired.klay', a1); expire('kaia', 'expired');
  check('an expired .base.eth and an expired .kaia name (records still on chain) are not bound (expired); the registrar was asked on each network', (await post(u(A) + '/bind', { bag: signed(s1, 'expired.base.eth', j1, Date.now()) }))?.hata === 'expired' && (await post(u(A) + '/bind', { bag: signed(s1, 'expired.kaia', j1, Date.now()) }))?.hata === 'expired');
  setAddress('base', 'moved.base.eth', a1);
  const mb = await post(u(A) + '/bind', { bag: signed(s1, 'moved.base.eth', j1, Date.now()) });
  setRegistrant('base', 'moved.base.eth', a2);                                        // the registry owner changed; the address record still says a1
  const md = await until(async () => (await get(u(A) + '/bind/moved.base.eth')) === null, 15000);
  check(`the .base.eth registry owner changed while the address record was unchanged: the binding dropped (${(md / 1000).toFixed(1)} s)`, mb?.tamam === true && md >= 0, JSON.stringify(mb));
  setAddress('kaia', 'held.klay', a1); setRegistrant('kaia', 'held.klay', a2);
  check('a .kaia name whose registry owner is someone else is not bound by the address record holder (not-owner)', (await post(u(A) + '/bind', { bag: signed(s1, 'held.kaia', j1, Date.now()) }))?.hata === 'not-owner');

  console.log('owner change and outage');
  online.kaia = false;
  await sleep(6000);
  check('while Kaia cannot be read the existing binding did not drop', (await get(u(A) + '/bind/example.kaia'))?.adres === w1.address && (await get(u(B) + '/bind/example.kaia'))?.adres === w1.address);
  check('during the outage a new .kaia binding was not accepted (unreadable); .base.eth was not affected', (await post(u(A) + '/bind', { bag: signed(s1, 'example.kaia', j2, Date.now()) }))?.hata === 'unreadable' && (await get(u(A) + '/bind/example.base.eth'))?.adres === w1.address);
  online.kaia = true;
  setAddress('kaia', 'example.klay', a2);                                            // the .kaia name moved to another wallet
  setAddress('base', 'example.base.eth', null);                                      // the .base.eth record was deleted (expired)
  const ds = await until(async () => (await get(u(A) + '/bind/example.kaia')) === null && (await get(u(B) + '/bind/example.kaia')) === null && (await get(u(A) + '/bind/example.base.eth')) === null && (await get(u(B) + '/bind/example.base.eth')) === null, 25000);
  check(`when the name changed hands or its record was deleted the binding dropped on both nodes (${(ds / 1000).toFixed(1)} s)`, ds >= 0);
  check("the old owner's signature no longer passes; the new owner can bind", (await post(u(A) + '/bind', { bag: signed(s1, 'example.kaia', j1, Date.now()) }))?.hata === 'not-owner' && (await post(u(A) + '/bind', { bag: signed(s2, 'example.kaia', j2, Date.now()) }))?.tamam === true);
  console.log(`         (the mock Base was asked ${reads.base} times, the mock Kaia ${reads.kaia} times)`);

  if (process.argv.includes('--live')) {
    console.log('real Base and Kaia (read only)');
    const read = (command, rpc, name) => spawnSync(TOOL, [command, rpc, name], { encoding: 'utf8', timeout: 60000 }).stdout.trim();
    const b = read('read-base', 'https://base-rpc.publicnode.com', 'jesse.base.eth');
    check(`jesse.base.eth was read from real Base (${b})`, /^0x[0-9a-f]{40}$/.test(b), b);
    check('a name that does not exist on real Base: none', read('read-base', 'https://base-rpc.publicnode.com', 'jj-net-no-such-name-2026.base.eth') === 'none');
    const k = read('read-kaia', 'https://public-en.node.kaia.io', 'kns.kaia');
    check(`kns.kaia was read from real Kaia (${k})`, /^0x[0-9a-f]{40}$/.test(k), k);
    check('a name that does not exist on real Kaia: none', read('read-kaia', 'https://public-en.node.kaia.io', 'jj-net-no-such-name-2026.kaia') === 'none');
  }
} finally {
  for (const s of procs.values()) s.kill();
  for (const t of mocks) t.close();
  await sleep(600);
  try { rmSync(tmp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${passed} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

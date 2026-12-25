// Name bridge, .sol names (Solana Name Service): Rust nodes on this machine, free ports, mock Solana read endpoint, temporary folder.
// A Solana wallet signature is ed25519: the record carries the signer address, the node verifies the signature against it, then reads the name's owner from Solana. Does not touch the live network.
// Usage: node tests/e2e/bridge-sol-test.mjs [--live]      (--live: also reads a well-known name from real Solana)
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
const [A, B, C, MOCK] = await freePorts(4);
const tmp = mkdtempSync(join(tmpdir(), 'jj-bridge-sol-test-')), procs = new Map();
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

// ---- mock Solana: getAccountInfo(name account). Table: name account -> { program, parent, owner }. Record: parent (32 bytes) + owner (32) + class (32).
const NAME_PROGRAM = 'namesLPneVptA9Z5rqUDD9tMTWEJwofgaYwp8cawRkX', ROOT_SOL = '58PwtjSDuFHuUkYjH9BYnnQKHfwo9reZhC2zMJv9JPkx', OTHER = '11111111111111111111111111111111';
const bytes = (address) => Buffer.from(tool('b58-hex', address), 'hex');
const table = new Map(); let online = true, reads = 0;
const mock = http.createServer((req, res) => {
  let g = ''; req.on('data', (d) => { g += d; }); req.on('end', () => {
    if (!online) { req.socket.destroy(); return; }
    reads++;
    const rq = JSON.parse(g), k = rq.method === 'getAccountInfo' ? table.get(rq.params[0]) : null;
    const value = k ? { data: [Buffer.concat([bytes(k.parent), bytes(k.owner), Buffer.alloc(32)]).toString('base64'), 'base64'], executable: false, lamports: 1, owner: k.program, rentEpoch: 0 } : null;
    res.writeHead(200, { 'content-type': 'application/json' }); res.end(JSON.stringify({ jsonrpc: '2.0', id: rq.id, result: { context: { slot: 1 }, value } }));
  });
}).listen(MOCK, '127.0.0.1');
const setOwner = (name, owner, extra = {}) => { const h = tool('sol-account', name); owner ? table.set(h, { program: NAME_PROGRAM, parent: ROOT_SOL, owner, ...extra }) : table.delete(h); };
const SRPC = 'http://127.0.0.1:' + MOCK;

try {
  const selftest = spawnSync(TOOL, ['selftest'], { encoding: 'utf8' });
  check('address encoding, name account (the example from the SNS docs) and signature match known values', selftest.status === 0, selftest.stdout.split('\n').filter((l) => /FAIL/.test(l)).join(' | '));
  const [s1, a1] = tool('gen-sol').split(' '), [s2, a2] = tool('gen-sol').split(' ');      // two test Solana wallets
  const w1 = wallet(), w2 = wallet(), j1 = writeAddress(w1.address), j2 = writeAddress(w2.address);
  const signed = (secret, name, jj, time, ...extra) => JSON.parse(tool('sign-sol', secret, name, jj, String(time), ...extra));
  const t0 = Date.now();
  setOwner('example.sol', a1);
  setOwner('other-program.sol', a1, { program: OTHER });      // an account of another program at the name's address: unexpected (cannot happen on the real network)
  setOwner('other-root.sol', a1, { parent: OTHER });          // a record whose parent is not the .sol root: unexpected (the root is part of the address)

  start(A, ['--sol-rpc', SRPC, '--bind-renew', '2']); await ready(A);
  start(B, ['--peers', u(A), ...await joinArgs(u(A)), '--sol-rpc', SRPC, '--bind-renew', '2']); start(C, ['--peers', u(A), ...await joinArgs(u(A))]); await ready(B); await ready(C);
  // A pushes a new binding only to peers it already knows; A learns about B only when B announces itself. Wait for that,
  // so the spread check below measures the push, not the poll interval.
  const known = await until(async () => { const p = await get(u(A) + '/peers'); return Array.isArray(p) && p.some((x) => String(x).includes(':' + B)); }, 20000);
  check(`A knows B as a peer before the binding is sent (${(known / 1000).toFixed(1)} s)`, known >= 0, JSON.stringify(await get(u(A) + '/peers')));

  console.log('binding');
  const r1 = await post(u(A) + '/bind', { bag: signed(s1, 'example.sol', j1, t0) });
  const k1 = await get(u(A) + '/bind/example.sol');
  check("the name's owner signed with a Solana wallet: example.sol is bound to the JJ address", r1?.tamam === true && k1?.adres === w1.address && k1?.jj === j1 && k1?.sahip === a1, JSON.stringify(r1) + ' ' + JSON.stringify(k1));
  const bs = await until(async () => (await get(u(B) + '/bind/example.sol'))?.adres === w1.address, 15000);
  check(`the binding reached the other node (it verified the signature and read Solana itself, ${(bs / 1000).toFixed(1)} s)`, bs >= 0);
  check("a binding signed with someone else's wallet was rejected (not-owner)", (await post(u(A) + '/bind', { bag: signed(s2, 'example.sol', j2, t0 + 1) }))?.hata === 'not-owner');
  check("if someone else signs and writes the owner's address, the signature does not match (sig)", (await post(u(A) + '/bind', { bag: signed(s2, 'example.sol', j2, t0 + 1, a1) }))?.hata === 'sig');
  const stolen = signed(s1, 'example.sol', j1, t0 + 2); stolen.adres = j2;
  check("the owner's signature cannot be moved to another JJ address (the signed text changes, the signature does not match)", (await post(u(A) + '/bind', { bag: stolen }))?.hata === 'sig');
  const missing = signed(s1, 'example.sol', j1, t0 + 2); delete missing.imzalayan;
  check('a .sol record without a signer address was rejected', (await post(u(A) + '/bind', { bag: missing }))?.hata === 'sig');
  check('a name that does not exist on Solana was rejected (no-name)', (await post(u(A) + '/bind', { bag: signed(s1, 'no-such-name.sol', j1, t0) }))?.hata === 'no-name');
  check('an account not owned by the name program, or not under the .sol root, is an unexpected reply: not bound (unreadable, never "no such name")', (await post(u(A) + '/bind', { bag: signed(s1, 'other-program.sol', j1, t0) }))?.hata === 'unreadable' && (await post(u(A) + '/bind', { bag: signed(s1, 'other-root.sol', j1, t0) }))?.hata === 'unreadable');
  check('a subname (a.b.sol) and upper case were rejected (name)', (await post(u(A) + '/bind', { bag: signed(s1, 'sub.example.sol', j1, t0) }))?.hata === 'name' && (await post(u(A) + '/bind', { bag: signed(s1, 'Example.sol', j1, t0) }))?.hata === 'name');
  check('a node without a Solana read endpoint does not bind a .sol name (bridge-off)', (await post(u(C) + '/bind', { bag: signed(s1, 'example.sol', j1, t0 + 3) }))?.hata === 'bridge-off');
  const page = async (port, name) => fetch(u(port) + '/s/' + name + '/').then((r) => r.text()).catch(() => '');
  check('the site address of a .sol name resolves to its owner ("not on the chain yet" page for an unbound name)', /has no page yet/.test(await page(A, 'example.sol')) && /not on the chain yet/.test(await page(A, 'unbound.sol')), (await page(A, 'example.sol')).slice(-160));
  const bp = await fetch(u(A) + '/bridge').then((r) => r.text()).catch(() => '');
  check('the binding page has a Solana wallet button', /bindSol/.test(bp) && /signMessage/.test(bp));

  console.log('restart, owner change and outage');
  procs.get(B).kill(); await sleep(1200);
  start(B, ['--peers', u(A), '--sol-rpc', SRPC, '--bind-renew', '2']); await ready(B);
  check('the restarted node loaded the .sol binding from disk and it resolves once its owner was read again', (await until(async () => { const b = await get(u(B) + '/bind/example.sol'); return b?.sahip === a1 && b.durum === 'dogrulandi'; }, 15000)) >= 0);
  online = false;
  await sleep(6000);
  check('while Solana cannot be read the existing binding did not drop', (await get(u(A) + '/bind/example.sol'))?.adres === w1.address && (await get(u(B) + '/bind/example.sol'))?.adres === w1.address);
  check('during the outage a new binding was not accepted (unreadable)', (await post(u(A) + '/bind', { bag: signed(s1, 'example.sol', j2, Date.now()) }))?.hata === 'unreadable');
  online = true;
  setOwner('example.sol', a2);                                                         // the name moved to another wallet
  const ds = await until(async () => (await get(u(A) + '/bind/example.sol')) === null && (await get(u(B) + '/bind/example.sol')) === null, 25000);
  check(`when the name changed hands the binding dropped on both nodes (${(ds / 1000).toFixed(1)} s)`, ds >= 0);
  check("the old owner's signature no longer passes; the new owner can bind", (await post(u(A) + '/bind', { bag: signed(s1, 'example.sol', j1, Date.now()) }))?.hata === 'not-owner' && (await post(u(A) + '/bind', { bag: signed(s2, 'example.sol', j2, Date.now()) }))?.tamam === true);
  console.log(`         (the mock Solana was asked ${reads} times)`);

  if (process.argv.includes('--live')) {
    console.log('real Solana (read only)');
    const read = (name) => spawnSync(TOOL, ['read-sol', 'https://solana-rpc.publicnode.com', name], { encoding: 'utf8', timeout: 60000 }).stdout.trim();
    const b = read('bonfida.sol');
    check(`bonfida.sol was read from real Solana (owner ${b})`, /^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(b), b);
    check('a name that does not exist on real Solana: none', read('jj-net-no-such-name-2026.sol') === 'none');
  }
} finally {
  for (const s of procs.values()) s.kill();
  mock.close();
  await sleep(600);
  try { rmSync(tmp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${passed} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

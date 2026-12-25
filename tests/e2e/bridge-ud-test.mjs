// Name bridge, Unstoppable Domains names (.polygon, .crypto, .x ...): Rust nodes on this machine, free ports,
// mock Polygon and mock Ethereum read endpoints, temporary folder. Does not touch the live network.
// Usage: node tests/e2e/bridge-ud-test.mjs [--live]      (--live: also reads a well-known name from real Polygon and Ethereum)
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
const NODE = bin('node'), TOOL = bin('bridge-tool'), WALLET = bin('wallet');
const [A, B, C, POLYGON, ETHEREUM] = await freePorts(5);
const tmp = mkdtempSync(join(tmpdir(), 'jj-bridge-ud-test-')), procs = new Map();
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

// ---- mock read endpoints. Table: "registry address|token id" -> owner. With no record the contract reverts (as on the real network).
const UD_POLYGON = '0xa9a6a3626993d487d2dbda3173cf58ca1a9d9e9f', UD_ETHEREUM = '0x049aba7510f45ba5b64ea9e658e342f904db358d', UD_LEGACY = '0xd1e5b0ff1287aa9f9a268759062e4ab08b9dacbe', ENS = '0x00000000000c2e074ec69a0dfb2997ba6c7d2e1e', ENS_REGISTRAR = '0x57f1887a8bf19b14fc0df6fd9b2acc9af147ea85', RESOLVER = '0x00000000000000000000000000000000000000c0';
const pad = (address) => '0x' + address.replace(/^0x/, '').toLowerCase().padStart(64, '0');
const table = new Map(), online = { polygon: true, ethereum: true }, reads = { polygon: 0, ethereum: 0 };
const server = (net, port) => http.createServer((req, res) => {
  let g = ''; req.on('data', (d) => { g += d; }); req.on('end', () => {
    if (!online[net]) { req.socket.destroy(); return; }
    reads[net]++;
    const [{ to, data }] = JSON.parse(g).params, target = to.toLowerCase(), id = data.slice(10);
    let answer;
    if (net === 'ethereum' && target === ENS) answer = { result: pad(data.slice(2, 10) === '02571be3' ? (table.get('ens|' + id) || '0x0') : table.has('ens|' + id) ? RESOLVER : '0x0') };     // owner(node) · resolver(node)
    else if (net === 'ethereum' && target === ENS_REGISTRAR) answer = { result: pad((Math.floor(Date.now() / 1000) + 365 * 86400).toString(16)) };       // nameExpires: not expired
    else if (net === 'ethereum' && target === RESOLVER) answer = { result: pad(table.get('ens|' + id) || '0x0') };
    else { const owner = table.get(net + '|' + target + '|' + id); answer = owner ? { result: pad(owner) } : { error: { code: 3, message: 'execution reverted: ERC721: invalid token ID' } }; }
    res.writeHead(200, { 'content-type': 'application/json' }); res.end(JSON.stringify({ jsonrpc: '2.0', id: 1, ...answer }));
  });
}).listen(port, '127.0.0.1');
const mocks = [server('polygon', POLYGON), server('ethereum', ETHEREUM)];
const setOwner = (net, registry, name, address) => { const k = net + '|' + registry + '|' + tool('node', name); address ? table.set(k, address) : table.delete(k); };
const PRPC = 'http://127.0.0.1:' + POLYGON, ERPC = 'http://127.0.0.1:' + ETHEREUM;

try {
  const selftest = spawnSync(TOOL, ['selftest'], { encoding: 'utf8' });
  check('name hash and name rule match the examples from the UD docs', selftest.status === 0, selftest.stdout.split('\n').filter((l) => /FAIL/.test(l)).join(' | '));
  const [s1, a1] = tool('gen').split(' '), [s2, a2] = tool('gen').split(' ');      // two test Ethereum wallets
  const w1 = wallet(), w2 = wallet(), j1 = writeAddress(w1.address), j2 = writeAddress(w2.address), BRIDGE_CONTRACT = '0x' + 'ab'.repeat(20);
  const signed = (secret, name, jj, time) => JSON.parse(tool('sign', secret, name, jj, String(time)));
  const t0 = Date.now();
  setOwner('polygon', UD_POLYGON, 'example.polygon', a1);
  setOwner('ethereum', UD_ETHEREUM, 'old.x', a1);                                    // a name that exists only on Ethereum
  setOwner('ethereum', UD_LEGACY, 'legacy.crypto', a1);                              // a name in the legacy .crypto registry
  setOwner('ethereum', UD_ETHEREUM, 'moved.nft', BRIDGE_CONTRACT); setOwner('polygon', UD_POLYGON, 'moved.nft', a1);     // a name moved to Polygon
  table.set('ens|' + tool('node', 'test.eth'), a1);

  start(A, ['--polygon-rpc', PRPC, '--eth-rpc', ERPC, '--bind-renew', '2']); await ready(A);
  start(B, ['--peers', u(A), ...await joinArgs(u(A)), '--polygon-rpc', PRPC, '--eth-rpc', ERPC, '--bind-renew', '2']); start(C, ['--peers', u(A), ...await joinArgs(u(A)), '--eth-rpc', ERPC]); await ready(B); await ready(C);
  // A pushes a new binding only to peers it already knows; A learns about B only when B announces itself. Wait for that,
  // so the spread check below measures the push, not the poll interval.
  const known = await until(async () => { const p = await get(u(A) + '/peers'); return Array.isArray(p) && p.some((x) => String(x).includes(':' + B)); }, 20000);
  check(`A knows B as a peer before the binding is sent (${(known / 1000).toFixed(1)} s)`, known >= 0, JSON.stringify(await get(u(A) + '/peers')));

  console.log('binding');
  const r1 = await post(u(A) + '/bind', { bag: signed(s1, 'example.polygon', j1, t0) });
  const k1 = await get(u(A) + '/bind/example.polygon');
  check("the name's owner signed with their wallet: example.polygon is bound to the JJ address", r1?.tamam === true && k1?.adres === w1.address && k1?.jj === j1 && k1?.sahip === a1, JSON.stringify(r1));
  const bs = await until(async () => (await get(u(B) + '/bind/example.polygon'))?.adres === w1.address, 15000);
  check(`the binding reached the other node (it read Polygon itself, ${(bs / 1000).toFixed(1)} s)`, bs >= 0);
  check("a binding signed with someone else's wallet was rejected", (await post(u(A) + '/bind', { bag: signed(s2, 'example.polygon', j2, t0 + 1) }))?.hata === 'not-owner');
  check('a name not in the registry was rejected', (await post(u(A) + '/bind', { bag: signed(s1, 'no-such-name.polygon', j1, t0) }))?.hata === 'no-name');
  check('suffixes reserved for other systems (.near, .nim) and a malformed name were rejected; an Ethereum-signed .sol record was rejected on the signature', (await post(u(A) + '/bind', { bag: signed(s1, 'example.near', j1, t0) }))?.hata === 'name' && (await post(u(A) + '/bind', { bag: signed(s1, 'example.sol', j1, t0) }))?.hata === 'sig' && (await post(u(A) + '/bind', { bag: signed(s1, 'example.nim', j1, t0) }))?.hata === 'name' && (await post(u(A) + '/bind', { bag: signed(s1, 'Example.polygon', j1, t0) }))?.hata === 'name');
  const r2 = await post(u(A) + '/bind', { bag: signed(s1, 'old.x', j1, t0 + 2) });
  check('a UD name that exists only on Ethereum was bound (not on Polygon, then Ethereum was checked)', r2?.tamam === true && (await get(u(A) + '/bind/old.x'))?.sahip === a1, JSON.stringify(r2));
  const r3 = await post(u(A) + '/bind', { bag: signed(s1, 'legacy.crypto', j1, t0 + 3) });
  check('a name in the legacy .crypto registry was bound', r3?.tamam === true && (await get(u(A) + '/bind/legacy.crypto'))?.sahip === a1, JSON.stringify(r3));
  const r4 = await post(u(A) + '/bind', { bag: signed(s1, 'moved.nft', j1, t0 + 4) });
  check('for a name moved to Polygon the real owner was found (the Ethereum owner is the bridge contract)', r4?.tamam === true && (await get(u(A) + '/bind/moved.nft'))?.sahip === a1, JSON.stringify(r4));
  check('a node without a Polygon read endpoint does not bind a UD name (bridge-off) but binds a .eth name', (await post(u(C) + '/bind', { bag: signed(s1, 'example.polygon', j1, t0 + 5) }))?.hata === 'bridge-off' && (await post(u(C) + '/bind', { bag: signed(s1, 'test.eth', j1, t0 + 5) }))?.tamam === true, JSON.stringify(await get(u(C) + '/status').then((d) => d?.kopru)));
  check('the .eth path is intact: A took the same .eth name by reading it itself', (await until(async () => (await get(u(A) + '/bind/test.eth'))?.sahip === a1, 15000)) >= 0);
  const page = async (port, name) => fetch(u(port) + '/s/' + name + '/').then((r) => r.text()).catch(() => '');
  check('the site address of a UD name resolves to its owner ("not on the chain yet" page for an unbound name)', /has no page yet/.test(await page(A, 'example.polygon')) && /not on the chain yet/.test(await page(A, 'unbound.polygon')), (await page(A, 'example.polygon')).slice(-160));

  console.log('messages (Rust wallet)');
  {
    const P = 'test-password\n';
    const cli = (keystore, node, ...a) => { const r = spawnSync(WALLET, [...a, '--keystore', join(tmp, keystore), '--node', node], { input: P + P, encoding: 'utf8', timeout: 90000 }); return { code: r.status, out: (r.stdout || '') + (r.stderr || '') }; };
    cli('alice.json', u(A), 'create'); cli('bob.json', u(A), 'create');
    const jjAlice = cli('alice.json', u(A), 'address').out.trim().split(/\s+/).find((x) => x.startsWith('jj1'));
    setOwner('polygon', UD_POLYGON, 'mail.wallet', a1);
    const bg = await post(u(A) + '/bind', { bag: signed(s1, 'mail.wallet', jjAlice, Date.now()) });
    await until(async () => !!(await get(u(B) + '/bind/mail.wallet')), 15000);
    cli('alice.json', u(A), 'msg-read'); cli('bob.json', u(B), 'msg-read');          // both announce their mailbox on the network
    await until(async () => (await get(u(B) + '/mailboxes'))?.length >= 2 && (await get(u(A) + '/mailboxes'))?.length >= 2, 15000);
    const m1 = cli('bob.json', u(B), 'msg-send', 'mail.wallet', 'hi, found you by your UD name');
    await sleep(1500);
    const o1 = cli('alice.json', u(A), 'msg-read');
    check("a JJ user messaged a UD name; the name's owner read it from the other node", bg?.tamam === true && m1.code === 0 && /hi, found you by your UD name/.test(o1.out), (m1.out + ' | ' + o1.out).slice(-260));
    const m2 = cli('bob.json', u(B), 'msg-send', 'unbound-name.polygon', 'must not arrive');
    check('no message is sent to a UD name not bound to JJ, and the reason is given', m2.code !== 0 && /not bound to JJ/.test(m2.out), m2.out.slice(-200));
  }

  console.log('owner change and outage');
  online.polygon = false;
  await sleep(6000);
  check('while Polygon cannot be read the existing bindings did not drop', (await get(u(A) + '/bind/example.polygon'))?.adres === w1.address && (await get(u(B) + '/bind/example.polygon'))?.adres === w1.address);
  check('during the outage a new UD binding was not accepted (unreadable)', (await post(u(A) + '/bind', { bag: signed(s1, 'mail.wallet', j2, Date.now()) }))?.hata === 'unreadable');
  online.polygon = true;
  setOwner('polygon', UD_POLYGON, 'example.polygon', a2);                            // the name changed hands
  const ds = await until(async () => (await get(u(A) + '/bind/example.polygon')) === null && (await get(u(B) + '/bind/example.polygon')) === null, 20000);
  check(`when the name changed hands the binding dropped on both nodes (${(ds / 1000).toFixed(1)} s)`, ds >= 0);
  check("the old owner's signature no longer passes; the new owner can bind", (await post(u(A) + '/bind', { bag: signed(s1, 'example.polygon', j1, Date.now()) }))?.hata === 'not-owner' && (await post(u(A) + '/bind', { bag: signed(s2, 'example.polygon', j2, Date.now()) }))?.tamam === true);
  check('the other bindings are in place (names that did not change hands did not drop)', (await get(u(A) + '/bind/old.x'))?.sahip === a1 && (await get(u(A) + '/bind/moved.nft'))?.sahip === a1 && (await get(u(A) + '/bind/legacy.crypto'))?.sahip === a1);
  console.log(`         (the mock Polygon was asked ${reads.polygon} times, the mock Ethereum ${reads.ethereum} times)`);

  if (process.argv.includes('--live')) {
    console.log('real Polygon and Ethereum (read only)');
    const read = (name) => spawnSync(TOOL, ['read-ud', 'https://polygon-bor-rpc.publicnode.com', 'https://ethereum-rpc.publicnode.com', name], { encoding: 'utf8', timeout: 60000 }).stdout.trim();
    const v = read('brad.crypto');
    check('brad.crypto was read from the real network and gave the known address from the UD docs', v === '0x8aad44321a86b170879d7a244c1e8d360c99dda8', v);
    check('a name that does not exist on the real network: none', read('jj-net-no-such-name-2026.polygon') === 'none');
  }
} finally {
  for (const s of procs.values()) s.kill();
  for (const t of mocks) t.close();
  await sleep(600);
  try { rmSync(tmp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${passed} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

// NAME BRIDGE test: binding a .eth name to a JJ address with a wallet signature (Rust nodes, ports 7971-7973, temporary folder; does not touch the live network).
// Instead of Ethereum, a MOCK read endpoint running inside this test is used (port 7990): the test decides who owns which name,
// so "the name changed hands" and "Ethereum cannot be read" are tested too. Reading from real Ethereum is tested separately at the end (read only).
// The mock answers the ENS registry (owner, resolver), the NameWrapper (ownerOf), the .eth base registrar (nameExpires) and the resolver (addr):
// a binding needs the registry owner AND the address record to be the signer and the name not expired.
// Usage: node tests/e2e/bridge-test.mjs [--live]     (--live: at the end, reads vitalik.eth from real Ethereum; needs internet)
import { spawn, spawnSync } from 'node:child_process';
import { sign as edSign } from 'node:crypto';
import http from 'node:http';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { wallet } from './lib/protocol.mjs';
import { writeAddress } from './lib/address.mjs';
import { siteManifest } from './lib/mailbox.mjs';
import { joinArgs } from './lib/rules.mjs';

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

// ---- mock Ethereum read endpoint: table = ENS node hash -> { addr (address record), owner (registry owner), wrapped (registry owner is the NameWrapper) }
// expired = label hashes whose registration has expired (the registry keeps their records, as on the real network). mode 'short': a malformed reply.
const table = new Map(), expired = new Set(); let online = true, reads = 0, mode = 'ok';
const REGISTRY = '0x00000000000c2e074ec69a0dfb2997ba6c7d2e1e', REGISTRAR = '0x57f1887a8bf19b14fc0df6fd9b2acc9af147ea85', WRAPPER = '0xd4416b13d2b3a9abae7acd5d6c2bbdbe25686401';
const RESOLVER = '0x00000000000000000000000000000000000000c0', SEL_OWNER = '02571be3', FUTURE = Math.floor(Date.now() / 1000) + 365 * 86400;
const pad = (address) => '0x' + address.replace(/^0x/, '').toLowerCase().padStart(64, '0');
const mock = http.createServer((req, res) => {
  let g = ''; req.on('data', (d) => { g += d; }); req.on('end', () => {
    if (!online) { req.socket.destroy(); return; }
    reads++;
    const [{ to, data }] = JSON.parse(g).params, target = to.toLowerCase(), sel = data.slice(2, 10), arg = data.slice(10), r = table.get(arg);
    let result;
    if (mode === 'short') result = '0x1234';
    else if (target === REGISTRY) result = pad(sel === SEL_OWNER ? (r ? (r.wrapped ? WRAPPER : r.owner) : '0x0') : (r ? RESOLVER : '0x0'));      // owner(node) · resolver(node)
    else if (target === WRAPPER) result = pad(r?.wrapped ? r.owner : '0x0');                                                                     // ownerOf(uint256(node))
    else if (target === REGISTRAR) result = pad((expired.has(arg) ? 1 : FUTURE).toString(16));                                                     // nameExpires(labelhash)
    else result = pad(target === RESOLVER ? (r?.addr || '0x0') : '0x0');                                                                          // addr(node)
    res.writeHead(200, { 'content-type': 'application/json' }); res.end(JSON.stringify({ jsonrpc: '2.0', id: 1, result }));
  });
}).listen(7990, '127.0.0.1');
// address: the name's address record and (unless extra.registrant) its registry owner. extra.wrapped: the name is wrapped (registry owner = NameWrapper).
const setOwner = (name, address, extra = {}) => { const d = tool('node', name); address ? table.set(d, { addr: address, owner: extra.registrant || address, wrapped: !!extra.wrapped }) : table.delete(d); };
const expire = (name) => expired.add(tool('label', name.split('.').slice(-2)[0]));
const raw = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return { code: r.status, body: await r.json().catch(() => null) }; } catch { return { code: 0, body: null }; } };
const [A, B, C, D] = [7971, 7972, 7973, 7974], RPC = 'http://127.0.0.1:7990';       // D: a node joining later (signed tombstones)

try {
  const selftest = spawnSync(TOOL, ['selftest'], { encoding: 'utf8' });
  check('signature and name hash rules match known sample values', selftest.status === 0, selftest.stdout.split('\n').filter((l) => /FAIL/.test(l)).join(' | '));
  const [s1, a1] = tool('gen').split(' '), [s2, a2] = tool('gen').split(' ');      // two test Ethereum wallets
  const w1 = wallet(), w2 = wallet(), j1 = writeAddress(w1.address), j2 = writeAddress(w2.address);
  setOwner('test.eth', a1); setOwner('second.eth', a1);
  start(A, ['--eth-rpc', RPC, '--bind-renew', '2']); await ready(A);
  start(B, ['--peers', u(A), ...await joinArgs(u(A)), '--eth-rpc', RPC, '--bind-renew', '2']); start(C, ['--peers', u(A), ...await joinArgs(u(A))]); await ready(B); await ready(C);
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
  const uv = await get(u(A) + '/bind/test.eth');
  check('during the outage the binding is shown as unverified, with the time of its last successful verification', uv?.durum === 'dogrulanamiyor' && typeof uv?.dogrulama === 'number' && uv.dogrulama <= Date.now(), JSON.stringify(uv));
  // still down: after 6 failed re-checks in a row (--bind-renew 2) the bindings are suspended: not resolved (503 without the address), record kept
  const su = await until(async () => (await raw(u(A) + '/bind/test.eth')).body?.durum === 'askida' && (await raw(u(B) + '/bind/second.eth')).body?.durum === 'askida', 25000);
  const sr = await raw(u(A) + '/bind/test.eth');
  check(`after 6 failed re-checks in a row the bindings were suspended on both nodes (${(su / 1000).toFixed(1)} s): /bind answers 503 without the address, the record is kept`, su >= 0 && sr.code === 503 && sr.body?.adres === undefined && sr.body?.zaman === t0 + 10, JSON.stringify(sr));
  online = true;
  const back = await until(async () => (await get(u(A) + '/bind/test.eth'))?.durum === 'dogrulandi' && (await get(u(B) + '/bind/second.eth'))?.durum === 'dogrulandi', 20000);
  check(`once Ethereum could be read again the suspended bindings were verified again and resolve (${(back / 1000).toFixed(1)} s)`, back >= 0 && (await get(u(A) + '/bind/test.eth'))?.adres === w2.address);
  // the name changes hands: test.eth is now in the second wallet
  setOwner('test.eth', a2);
  const ds = await until(async () => (await get(u(A) + '/bind/test.eth')) === null && (await get(u(B) + '/bind/test.eth')) === null, 20000);
  check(`when the name changed hands the binding dropped by itself on both nodes (${(ds / 1000).toFixed(1)} s)`, ds >= 0);
  check("the site of the name that changed hands no longer opens; the same owner's other name stays", (await viaGateway(A + 10, 'test.eth.localhost', '/')).code === 404 && (await get(u(A) + '/bind/second.eth'))?.adres === w1.address);
  check("the old owner's old signature no longer passes; the new owner can bind", (await post(u(A) + '/bind', { bag: signed(s1, 'test.eth', j1, t0 + 20) }))?.hata === 'not-owner' && (await post(u(A) + '/bind', { bag: signed(s2, 'test.eth', j1, Date.now()) }))?.tamam === true);

  console.log('registry owner, wrapped names, expiry, replay after an unbind, malformed replies');
  setOwner('xfer.eth', a1);
  const xb = await post(u(A) + '/bind', { bag: signed(s1, 'xfer.eth', j1, Date.now()) });
  await until(async () => (await get(u(B) + '/bind/xfer.eth'))?.adres === w1.address, 15000);
  setOwner('xfer.eth', a1, { registrant: a2 });                                       // the registry owner changed; the address record still says a1
  const xd = await until(async () => (await get(u(A) + '/bind/xfer.eth')) === null && (await get(u(B) + '/bind/xfer.eth')) === null, 20000);
  check(`the registry owner changed while the address record still points to the old holder: the binding dropped on both nodes (${(xd / 1000).toFixed(1)} s)`, xb?.tamam === true && xd >= 0, JSON.stringify(xb));
  check('the holder of the address record alone cannot bind (the registry owner is someone else)', (await post(u(A) + '/bind', { bag: signed(s1, 'xfer.eth', j1, Date.now()) }))?.hata === 'not-owner');
  setOwner('wrapped.eth', a1, { wrapped: true });
  check('a wrapped name (registry owner = NameWrapper) is bound by the NameWrapper owner', (await post(u(A) + '/bind', { bag: signed(s1, 'wrapped.eth', j1, Date.now()) }))?.tamam === true && (await get(u(A) + '/bind/wrapped.eth'))?.sahip === a1);
  setOwner('wrapped2.eth', a2, { wrapped: true });
  table.get(tool('node', 'wrapped2.eth')).addr = a1;                                  // address record a1, wrapped and held by a2
  check('a wrapped name held by someone else is not bound by the address record holder', (await post(u(A) + '/bind', { bag: signed(s1, 'wrapped2.eth', j1, Date.now()) }))?.hata === 'not-owner');
  setOwner('lapsed.eth', a1); expire('lapsed.eth');
  check('an expired name (its records still on chain) is not bound (expired)', (await post(u(A) + '/bind', { bag: signed(s1, 'lapsed.eth', j1, Date.now()) }))?.hata === 'expired');
  setOwner('sub.lapsed.eth', a1);
  check('a subname whose registered parent expired is not bound either (sub.lapsed.eth)', (await post(u(A) + '/bind', { bag: signed(s1, 'sub.lapsed.eth', j1, Date.now()) }))?.hata === 'expired');
  setOwner('later.eth', a1);
  const lb = await post(u(A) + '/bind', { bag: signed(s1, 'later.eth', j1, Date.now()) });
  expire('later.eth');
  const ld = await until(async () => (await get(u(A) + '/bind/later.eth')) === null, 15000);
  check(`a bound name that expires is dropped at the next re-check (${(ld / 1000).toFixed(1)} s)`, lb?.tamam === true && ld >= 0);
  // replay after an unbind: the name comes back to the same holder; their older public records must not re-point it (tombstone)
  setOwner('replay.eth', a1);
  const tr = Date.now(), older = signed(s1, 'replay.eth', j1, tr);
  await post(u(A) + '/bind', { bag: older });
  await post(u(A) + '/bind', { bag: signed(s1, 'replay.eth', j2, tr + 1000) });
  setOwner('replay.eth', a2);
  await until(async () => (await get(u(A) + '/bind/replay.eth')) === null, 15000);
  setOwner('replay.eth', a1);
  const rp = await post(u(A) + '/bind', { bag: older });
  check('after an unbind, replaying an older record of the returning holder is refused (tombstone) and the name stays unbound', rp?.hata === 'tombstone' && (await get(u(A) + '/bind/replay.eth')) === null, JSON.stringify(rp));
  check('a record signed after the removal binds again', (await post(u(A) + '/bind', { bag: signed(s1, 'replay.eth', j1, Date.now()) }))?.tamam === true);
  setOwner('aged.eth', a1);
  const ag = await post(u(A) + '/bind', { bag: signed(s1, 'aged.eth', j1, Date.now() - 400 * 86400000) });
  check('an old but valid record (400 days, no tombstone) is accepted after verification on the network: there is no age limit by default', ag?.tamam === true && (await get(u(A) + '/bind/aged.eth'))?.adres === w1.address, JSON.stringify(ag));

  console.log('signed tombstones (shared)');
  const unsigned = (secret, name, time) => JSON.parse(tool('unsign', secret, name, String(time)));
  const tombsOn = async (port) => (await get(u(port) + '/bind-tombs')) || [];
  setOwner('gone.eth', a1);
  const og = signed(s1, 'gone.eth', j1, Date.now());
  await post(u(A) + '/bind', { bag: og });
  await until(async () => (await get(u(B) + '/bind/gone.eth'))?.adres === w1.address, 15000);
  const tg = Date.now() + 1000, tomb1 = unsigned(s1, 'gone.eth', tg);
  const ut = await post(u(A) + '/unbind', { bag_sil: tomb1 });
  const gd = await until(async () => (await get(u(A) + '/bind/gone.eth')) === null && (await get(u(B) + '/bind/gone.eth')) === null, 15000);
  check(`the name's current owner signed a tombstone: the binding was removed on both nodes, the tombstone spread (${(gd / 1000).toFixed(1)} s)`, ut?.tamam === true && gd >= 0 && (await tombsOn(B)).some((t) => t.isim === 'gone.eth' && t.zaman === tg), JSON.stringify(ut));
  const rg = await post(u(B) + '/bind', { bag: og });
  check('the deleted binding replayed with its old signature is refused (tombstone), the owner still holding the name', rg?.hata === 'tombstone' && (await get(u(B) + '/bind/gone.eth')) === null, JSON.stringify(rg));
  const old1 = unsigned(s1, 'gone.eth', tg - 5000);
  await post(u(A) + '/unbind', { bag_sil: old1 });
  check('an older tombstone does not replace the newer one', (await tombsOn(A)).filter((t) => t.isim === 'gone.eth').map((t) => t.zaman).join() === String(tg));
  const fg = await post(u(A) + '/unbind', { bag_sil: unsigned(s2, 'second.eth', Date.now()) });
  check('a forged tombstone (signed by a key that does not hold the name) is refused (not-owner) and the binding stays', fg?.hata === 'not-owner' && (await get(u(A) + '/bind/second.eth'))?.adres === w1.address && !(await tombsOn(A)).some((t) => t.isim === 'second.eth'), JSON.stringify(fg));
  setOwner('held.eth', a2);
  const ob = await post(u(A) + '/unbind', { bag_sil: unsigned(s1, 'held.eth', Date.now()) });
  check("a tombstone signed by a former or other holder of a name is refused (not-owner)", ob?.hata === 'not-owner', JSON.stringify(ob));
  // JJ form: the JJ address a binding points to removes its own binding (scoped: other bindings of the name are not touched)
  setOwner('target.eth', a1);
  const tb = signed(s1, 'target.eth', j2, Date.now());
  await post(u(A) + '/bind', { bag: tb });
  const jjTomb = (w, jj, time, bag) => ({ isim: 'target.eth', adres: jj, zaman: time, imza: edSign(null, Buffer.from(`JJ bag-sil\nisim: target.eth\nadres: ${jj}\nzaman: ${time}`), w.privateKey).toString('hex'), bag });
  const jf = await post(u(A) + '/unbind', { bag_sil: jjTomb(w1, j2, Date.now(), tb) });
  check('a JJ tombstone signed by another JJ key than the bound address is refused (sig) and the binding stays', jf?.hata === 'sig' && (await get(u(A) + '/bind/target.eth'))?.adres === w2.address, JSON.stringify(jf));
  const jt = await post(u(A) + '/unbind', { bag_sil: jjTomb(w2, j2, Date.now(), tb) });
  check('the bound JJ address signed a tombstone for its own binding: removed', jt?.tamam === true && (await get(u(A) + '/bind/target.eth')) === null, JSON.stringify(jt));
  const tb2 = signed(s1, 'target.eth', j1, Date.now() + 1000);
  check("the JJ tombstone is scoped: the owner can still point the name to another JJ address; the replayed record to the removed address is refused", (await post(u(A) + '/bind', { bag: tb }))?.hata === 'tombstone' && (await post(u(A) + '/bind', { bag: tb2 }))?.tamam === true);
  // a node joining later receives the tombstones together with the bindings
  start(D, ['--peers', u(A), ...await joinArgs(u(A)), '--eth-rpc', RPC, '--bind-renew', '2']); await ready(D);
  const dj = await until(async () => (await tombsOn(D)).some((t) => t.isim === 'gone.eth') && (await get(u(D) + '/bind/aged.eth'))?.adres === w1.address, 20000);
  check(`a node joining later took the signed tombstones and the bindings from its peer, including the old but valid one (${(dj / 1000).toFixed(1)} s)`, dj >= 0);
  const rd = await post(u(D) + '/bind', { bag: og });
  check('on the late node the deleted binding replayed with its old signature is refused (tombstone received from the peer)', rd?.hata === 'tombstone' && (await get(u(D) + '/bind/gone.eth')) === null, JSON.stringify(rd));
  procs.get(D).kill();
  // a malformed reply is unknown: a new binding is refused as unreadable (not no-name) and existing bindings are kept, not dropped
  mode = 'short';
  const mr = await post(u(A) + '/bind', { bag: signed(s1, 'second.eth', j2, Date.now()) });
  await sleep(5000);
  check('a malformed reply ("0x1234"): a new binding is refused as unreadable, not as no-name', mr?.hata === 'unreadable', JSON.stringify(mr));
  check('a malformed reply: the re-check kept the existing bindings (unverified, still resolved)', (await get(u(A) + '/bind/second.eth'))?.adres === w1.address && (await get(u(A) + '/bind/second.eth'))?.durum === 'dogrulanamiyor' && (await get(u(A) + '/bind/wrapped.eth'))?.sahip === a1);
  mode = 'ok';
  await until(async () => (await get(u(A) + '/bind/second.eth'))?.durum === 'dogrulandi', 10000);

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
  await until(async () => (await get(u(A) + '/bind/second.eth'))?.durum === 'dogrulandi', 20000);       // a name from the disk resolves once its owner was read again
  const d = await get(u(A) + '/status');
  check('after the node restarted, bindings came back from disk (the dropped ones did not)', d?.bagSayisi === 7 && d?.kopru === true && (await get(u(A) + '/bind/test.eth'))?.sahip === a2 && (await get(u(A) + '/bind/second.eth'))?.adres === w1.address && (await get(u(A) + '/bind/xfer.eth')) === null, `binding count ${d?.bagSayisi}`);
  setOwner('xfer.eth', a1);                                                            // xfer.eth comes back to a1; its old record (dropped before the restart) must not bind
  check('after the restart the signed tombstone came back from disk: the deleted binding replayed is refused', (await post(u(A) + '/bind', { bag: og }))?.hata === 'tombstone');
  check('after the restart a record older than the removal (read back from disk) is refused (tombstone)', (await post(u(A) + '/bind', { bag: signed(s1, 'xfer.eth', j1, t0 + 30) }))?.hata === 'tombstone');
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
